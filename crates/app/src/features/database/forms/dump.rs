//! Generating a database's scripts, as Management Studio's task: which
//! objects, their structure, their data or both, and where to. It only reads.
//! What it writes can hold passwords and personal data: none of it is logged
//! nor goes to the history.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gentle_core::sql::catalog::{Kind, Node};
use gentle_core::sql::dump::{
    LeftOut, LeftOutWhy, Options, Origin as Source, Plan, objects_query, parse_objects, parse_sizes,
};
use gentle_core::usage::time::civil_from_days;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::progress::Progress as Bar;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::design::grouped;
use super::super::results::heading;
use super::super::view::{DatabaseView, Origin, warn};
use super::fields::{labelled, line};
use super::runner::confirm;
use crate::features::usage::now_ms;
use crate::shared::i18n::t;
use crate::shared::ui;

mod objects;
pub(super) mod parts;
#[cfg(test)]
pub(super) mod tests;
mod words;
mod writing;

use self::objects::{Objects, rows_of};
use self::parts::{Link, Sheet, ask, button, check, choice, close_button, room, show, size};
use self::writing::{Job, MOST_TEXT, Progress, Stopped, To, Whole, Why, write};

/// From here on it asks before writing the tables' rows.
const MANY_ROWS: u64 = 1_000_000;
const MANY_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Structure,
    Data,
    Both,
}

const WHATS: [What; 3] = [What::Structure, What::Data, What::Both];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    File,
    Editor,
    Clipboard,
}

const PLACES: [Place; 3] = [Place::File, Place::Editor, Place::Clipboard];

pub(super) struct Dumper {
    view: WeakEntity<DatabaseView>,
    link: Link,
    /// Chosen before the form was opened.
    given: Vec<Node>,
    /// `false` until the server says.
    listed: bool,
    /// Why the objects couldn't be read.
    unread: Option<String>,
    objects: Objects,
    what: What,
    options: Options,
    place: Place,
    run: Option<Run>,
    ended: Option<Ended>,
}

/// The script being written.
struct Run {
    stop: Arc<AtomicBool>,
    stopping: bool,
    started: Instant,
    /// The chosen tables, and their rows if they are known.
    tables: usize,
    about: Option<u64>,
    /// The ones that are done, and their rows.
    done: (usize, u64),
    /// The one being read.
    now: Option<(String, u64)>,
}

struct Ended {
    how: Result<Whole, Stopped>,
    place: Place,
    path: Option<PathBuf>,
    elapsed: Duration,
}

pub(super) fn open(
    view: &DatabaseView,
    database: String,
    objects: Vec<Node>,
    window: &mut Window,
    cx: &mut Context<DatabaseView>,
) -> Option<WeakEntity<Dumper>> {
    let link = Link::open::<Dumper>(view, database, window, cx)?;
    let pane = cx.weak_entity();
    let sheet = cx.new(|cx| {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("Search objects")));
        cx.subscribe_in(
            &search,
            window,
            |this: &mut Dumper, search, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = search.read(cx).value();
                    this.objects.search(&text);
                    cx.notify();
                }
            },
        )
        .detach();
        Dumper {
            view: pane,
            link,
            given: objects,
            listed: false,
            unread: None,
            objects: Objects::new(search),
            what: What::Structure,
            options: Options::default(),
            place: Place::File,
            run: None,
            ended: None,
        }
    });
    let weak = sheet.downgrade();
    show(sheet, 720., window, cx);
    Some(weak)
}

impl Sheet for Dumper {
    fn link(&mut self) -> &mut Link {
        &mut self.link
    }

    fn connection(&self) -> &Origin {
        &self.link.origin
    }

    fn title(&self) -> String {
        t("Generate scripts of “{name}”").replace("{name}", &self.link.database)
    }

    fn connected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sql = objects_query(&self.link.database);
        ask(self, sql, window, cx, |this, answer, window, cx| {
            let set = match answer {
                Ok(set) => set,
                Err(why) => {
                    this.unread = Some(why);
                    return;
                }
            };
            let found = parse_objects(&this.link.database, &set);
            this.objects.fill(found, &this.given);
            let typed = this.objects.search.read(cx).value();
            this.objects.search(&typed);
            this.listed = true;
            this.weigh(window, cx);
        });
    }

    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.run.is_none() {
            return true;
        }
        let this = cx.weak_entity();
        confirm(
            t("Stop the script and close?"),
            vec![t("What is written so far is removed.").into()],
            t("Stop and close"),
            move |window, cx| {
                let _ = this.update(cx, |this, cx| this.stop(cx));
                gpui_kit::component::WindowExt::close_dialog(window, cx);
            },
            window,
            cx,
        );
        false
    }
}

/// `2025-01-31 10:20 UTC`.
fn utc_now() -> String {
    let minutes = now_ms().div_euclid(60_000);
    let (day, minute) = (minutes.div_euclid(1440), minutes.rem_euclid(1440));
    let (year, month, day) = civil_from_days(day);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        minute / 60,
        minute % 60
    )
}

impl Dumper {
    fn plan(&self, objects: Vec<Node>) -> Plan {
        Plan {
            database: self.link.database.clone(),
            objects,
            structure: self.what != What::Data,
            data: self.what != What::Structure,
            options: Options {
                drop_existing: self.options.drop_existing && self.what != What::Data,
                ..self.options
            },
        }
    }

    /// Ask for every table's rows and size. Without them, the form goes on.
    fn weigh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sql) = self.plan(self.objects.all.clone()).sizes_query() else {
            return;
        };
        ask(self, sql, window, cx, |this, answer, _, _| {
            if let Ok(set) = answer {
                let sizes = parse_sizes(&set).into_iter();
                let sizes = sizes.map(|size| ((size.schema.clone(), size.name.clone()), size));
                this.objects.sizes = sizes.collect();
            }
        });
    }

    /// The chosen tables, whose rows are read.
    fn tables(&self) -> usize {
        let chosen = self.objects.chosen.iter();
        let tables = chosen.filter(|at| self.objects.all[**at].kind() == Kind::Table);
        if self.what == What::Structure {
            0
        } else {
            tables.count()
        }
    }

    /// What it still needs, in words.
    fn missing(&self) -> Option<&'static str> {
        if self.objects.chosen.is_empty() {
            Some("Choose at least one object.")
        } else if self.what == What::Data && self.tables() == 0 {
            Some("Only tables have data: choose at least one.")
        } else {
            None
        }
    }

    fn can_start(&self) -> bool {
        self.listed && self.link.ready().is_some() && self.run.is_none() && self.missing().is_none()
    }

    /// Why to think twice before reading so much.
    fn heavy(&self) -> Option<String> {
        if self.tables() == 0 {
            return None;
        }
        let Some((rows, bytes)) = self.objects.weight() else {
            return Some(
                t("The server didn't say how large these tables are: writing them can take long.")
                    .into(),
            );
        };
        (rows >= MANY_ROWS || bytes >= MANY_BYTES).then(|| {
            t("These tables have about {rows} and take {size} on the server: writing them can take long, and the file can be larger.")
                .replace("{rows}", &rows_of(rows))
                .replace("{size}", &size(bytes))
        })
    }

    fn ask_to_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_start() {
            return;
        }
        let Some(heavy) = self.heavy() else {
            return self.choose_file(window, cx);
        };
        let this = cx.weak_entity();
        confirm(
            t("Write a large script?"),
            vec![heavy],
            t("Write it"),
            move |window, cx| {
                let _ = this.update(cx, |this, cx| this.choose_file(window, cx));
            },
            window,
            cx,
        );
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.place != Place::File {
            return self.start(None, window, cx);
        }
        let Some(view) = self.view.upgrade() else {
            return;
        };
        let name = format!("{}.sql", self.link.database.replace(['/', '\\', ':'], "_"));
        let picked = cx.prompt_for_new_path(&view.read(cx).folder(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = picked.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.start(Some(path), window, cx);
                });
            }
        })
        .detach();
    }

    fn start(&mut self, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        // It may have changed while the file was chosen.
        let (true, Some(driver)) = (self.can_start(), self.link.ready().cloned()) else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (progress, told) = async_channel::unbounded();
        let job = Job {
            driver,
            plan: self.plan(self.objects.nodes()),
            origin: Source {
                server: self.link.origin.connection.server.clone(),
                date: utc_now(),
            },
            to: path.clone().map_or(To::Text, To::File),
            stop: stop.clone(),
            progress,
        };
        let tables = self.tables();
        let started = Instant::now();
        self.ended = None;
        self.run = Some(Run {
            stop,
            stopping: false,
            started,
            tables,
            about: self.objects.weight().map(|(rows, _)| rows),
            done: (0, 0),
            now: None,
        });
        let work = cx.background_spawn(write(job));
        let (view, place) = (self.view.clone(), self.place);
        // Until it ends, so that quitting asks.
        let at_work = (self.view.upgrade()).map(|view| view.read(cx).forms_at_work.clone());
        // It goes on without the dialog: what is written has to be removed.
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(progress) = told.recv().await {
                let _ = this.update(cx, |this, cx| this.told(progress, cx));
            }
            let how = work.await;
            drop(at_work);
            let left = how.as_ref().err().and_then(|stopped| stopped.left.clone());
            let ended = Ended {
                how,
                place,
                path,
                elapsed: started.elapsed(),
            };
            let told = this.update_in(cx, |this, window, cx| this.end(ended, window, cx));
            if let (Err(_), Some(left)) = (told, left) {
                let _ = view.update_in(cx, |_, window, cx| warn(unremoved(&left), window, cx));
            }
        })
        .detach();
        cx.notify();
    }

    fn told(&mut self, progress: Progress, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.run {
            if progress.done {
                run.done = (run.done.0 + 1, run.done.1 + progress.rows);
                run.now = None;
            } else {
                run.now = Some((progress.table, progress.rows));
            }
            cx.notify();
        }
    }

    fn end(&mut self, mut ended: Ended, window: &mut Window, cx: &mut Context<Self>) {
        self.run = None;
        let text = ended.how.as_mut().ok().and_then(|whole| whole.text.take());
        if let Some(text) = text {
            if ended.place == Place::Clipboard {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            } else {
                let focused = window.focused(cx);
                let _ = self.view.update(cx, |view, cx| {
                    view.insert_script(text, window, cx);
                });
                // The dialog is still over the editor.
                if let Some(focused) = focused {
                    window.focus(&focused, cx);
                }
            }
        }
        self.ended = Some(ended);
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.run {
            run.stopping = true;
            run.stop.store(true, Ordering::SeqCst);
            if let Some(driver) = &self.link.driver {
                driver.cancel();
            }
            cx.notify();
        }
    }
}

fn unremoved(path: &std::path::Path) -> String {
    t("The unfinished file couldn't be removed. Don't use it: {path}")
        .replace("{path}", &path.display().to_string())
}

/// Why there is no script.
fn explain(why: &Why) -> String {
    match why {
        Why::Cancelled => t("Cancelled").into(),
        Why::Server(message) => {
            let heading = heading(message).unwrap_or_default();
            format!("{heading}\n{}", message.text).trim().to_owned()
        }
        Why::Lost => t("The connection was lost.").into(),
        Why::TooLong => t("The script is larger than {size}, too much for the editor or the clipboard. Write it to a file.")
            .replace("{size}", &size(MOST_TEXT as u64)),
        Why::TooMany => t("The server's list is too long to read.").into(),
        Why::Unreadable(table, row) => {
            t("A value of {table}, in its row {row}, didn't come as it was asked for.")
                .replace("{table}", table)
                .replace("{row}", &grouped(*row))
        }
        Why::Miscounted(table) => {
            t("The rows written of {table} aren't as many as the server sent.")
                .replace("{table}", table)
        }
        Why::File(error) => t("The file couldn't be written: {error}").replace("{error}", error),
    }
}

impl Dumper {
    fn render_form(&self, cx: &mut Context<Self>) -> Div {
        let what = choice(
            "database-dump-what",
            &[t("Structure"), t("Data"), t("Structure and data")],
            WHATS.iter().position(|what| *what == self.what),
            cx,
            |this: &mut Self, at, _, _| this.what = WHATS[at],
        );
        let place = choice(
            "database-dump-place",
            &[t("A file"), t("The editor"), t("The clipboard")],
            PLACES.iter().position(|place| *place == self.place),
            cx,
            |this: &mut Self, at, _, _| this.place = PLACES[at],
        );
        let private = match self.place {
            Place::File => {
                "The file will have the tables' real data, with any password or personal data in them."
            }
            Place::Editor => {
                "The editor will have the tables' real data, with any password or personal data in them, and the assistant can read what is in the editor."
            }
            Place::Clipboard => {
                "The clipboard will have the tables' real data, with any password or personal data in them."
            }
        };
        let data = self.what != What::Structure;
        v_flex()
            .gap_3()
            .child(self.render_objects(cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_6()
                    .gap_y_3()
                    .child(labelled(t("What to script"), what))
                    .child(labelled(t("Where to"), place)),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(check(
                        "database-dump-use",
                        t("Say its database (USE): the script runs only there"),
                        self.options.use_database,
                        cx,
                        |this: &mut Self, on, _, _| this.options.use_database = on,
                    ))
                    .when(self.what != What::Data, |options| {
                        options.child(check(
                            "database-dump-drop",
                            t("Drop first what has the same names where it runs, with its rows"),
                            self.options.drop_existing,
                            cx,
                            |this: &mut Self, on, _, _| this.options.drop_existing = on,
                        ))
                    }),
            )
            .when(data, |form| {
                form.child(
                    line(t(private), ui::warning())
                        .debug_selector(|| "database-dump-private".into()),
                )
                .children(self.heavy().map(|text| line(text, ui::warning())))
            })
    }

    fn render_run(&self, run: &Run) -> Div {
        let rows = run.done.1 + run.now.as_ref().map_or(0, |(_, rows)| *rows);
        let percent = match run.about {
            Some(about) if about > 0 && run.tables > 0 => {
                // What the server says of them is only near.
                Some((rows as f32 / about as f32 * 100.).min(99.))
            }
            _ => None,
        };
        let tables = t("Tables done: {done} of {count}")
            .replace("{done}", &grouped(run.done.0 as u64))
            .replace("{count}", &grouped(run.tables as u64));
        let now = run.now.as_ref().map(|(table, rows)| {
            line(format!("{table} · {}", rows_of(*rows)), ui::muted()).truncate()
        });
        let state = t(if run.stopping {
            "Stopping…"
        } else {
            "Writing the script…"
        });
        v_flex()
            .debug_selector(|| "database-dump-progress".into())
            .gap_2()
            .children(percent.map(|percent| Bar::new("database-dump-bar").small().value(percent)))
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(ui::fg())
                    .child(Spinner::new().xsmall())
                    .child(state)
                    .when(run.tables > 0, |row| row.child(tables).child(rows_of(rows)))
                    .child(ui::format_duration(run.started.elapsed().as_secs() * 1000))
                    .child(ui::each_second()),
            )
            .children(now)
    }

    fn render_ended(&self, ended: &Ended, cx: &mut Context<Self>) -> Div {
        let head = |icon, tone, text: String| {
            h_flex()
                .items_start()
                .gap_2()
                .text_sm()
                .text_color(tone)
                .child(Icon::new(icon).small().flex_none())
                .child(div().flex_1().min_w_0().child(text))
        };
        let whole = match &ended.how {
            Ok(whole) => whole,
            Err(stopped) => {
                let (icon, tone) = match stopped.why {
                    Why::Cancelled => (IconName::Ban, ui::warning()),
                    _ => (IconName::CircleAlert, ui::danger()),
                };
                let nothing = match &stopped.left {
                    Some(path) => unremoved(path),
                    None if ended.place == Place::File => {
                        t("No file was left: a part of a script would pass for a whole one.").into()
                    }
                    None => t("Nothing was given: a part of a script would pass for a whole one.")
                        .into(),
                };
                return v_flex()
                    .debug_selector(|| "database-dump-stopped".into())
                    .gap_2()
                    .child(head(icon, tone, explain(&stopped.why)))
                    .child(line(nothing, ui::muted()))
                    .when(matches!(stopped.why, Why::TooLong), |list| {
                        list.child(
                            h_flex().child(
                                button("database-dump-to-file", "Write it to a file")
                                    .outline()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.place = Place::File;
                                        this.ask_to_start(window, cx);
                                    })),
                            ),
                        )
                    });
            }
        };
        let lacks = !whole.lacking.is_empty();
        let only_data = whole.lacking.len() == whole.without_data.len();
        let done = match (&ended.path, ended.place, lacks) {
            (Some(_), _, false) => "The script is whole in {path}",
            (Some(_), _, true) if !only_data => {
                "The script in {path} isn't whole: it lacks all or part of {tables}"
            }
            (None, Place::Clipboard, true) if !only_data => {
                "The script in the clipboard isn't whole: it lacks all or part of {tables}"
            }
            (None, _, true) if !only_data => {
                "The script in the editor isn't whole: it lacks all or part of {tables}"
            }
            (Some(_), _, true) => {
                "The script in {path} isn't whole: it doesn't have all the real data of {tables}"
            }
            (None, Place::Clipboard, false) => "The whole script is in the clipboard.",
            (None, Place::Clipboard, true) => {
                "The script in the clipboard isn't whole: it doesn't have all the real data of {tables}"
            }
            (None, _, false) => "The whole script is in the editor.",
            (None, _, true) => {
                "The script in the editor isn't whole: it doesn't have all the real data of {tables}"
            }
        };
        let path = ended.path.as_ref().map(|path| path.display().to_string());
        let done = t(done)
            .replace("{tables}", &whole.lacking.join(", "))
            .replace("{path}", &path.unwrap_or_default());
        let (selector, icon, tone) = match lacks {
            true => (
                "database-dump-lacking",
                IconName::TriangleAlert,
                ui::warning(),
            ),
            false => ("database-dump-whole", IconName::CircleCheck, ui::success()),
        };
        let took = ui::format_duration(ended.elapsed.as_millis() as u64);
        let rows: u64 = whole.tables.iter().map(|(_, rows)| rows).sum();
        let list = |id: &'static str| {
            ui::well_box()
                .id(id)
                .debug_selector(move || id.into())
                .max_h(rems(180. / 16.))
                .overflow_y_scroll()
                .px_3()
                .py_2()
                .gap_1()
        };
        let tables = whole.tables.iter().map(|(table, rows)| {
            h_flex()
                .gap_2()
                .child(div().flex_1().min_w_0().truncate().child(table.clone()))
                .child(div().flex_none().child(rows_of(*rows)))
        });
        let is_masked = |left: &&LeftOut| matches!(left.why, LeftOutWhy::Masked(_));
        let (masked, left_out): (Vec<_>, Vec<_>) = whole.left_out.iter().partition(is_masked);
        let lines = |all: Vec<&LeftOut>| {
            let lines = all.into_iter().map(words::left_out);
            lines.map(|text| div().child(text)).collect::<Vec<_>>()
        };
        v_flex()
            .debug_selector(|| "database-dump-done".into())
            .gap_3()
            .child(
                head(icon, tone, format!("{done} · {took}"))
                    .debug_selector(move || selector.into()),
            )
            // First: what isn't there is what someone has to know.
            .when(!left_out.is_empty(), |page| {
                let text = t("Not in the script ({count}), as its comments say:")
                    .replace("{count}", &grouped(left_out.len() as u64));
                page.child(
                    v_flex()
                        .gap_1()
                        .child(line(text, ui::warning()))
                        .child(list("database-dump-left-out").children(lines(left_out))),
                )
            })
            .when(!whole.kept.is_empty(), |page| {
                let text = t("Not dropped first, as the script couldn't give them back: {names}");
                let text = text.replace("{names}", &whole.kept.join(", "));
                page.child(
                    line(text, ui::warning()).debug_selector(|| "database-dump-kept".into()),
                )
            })
            .when(!masked.is_empty(), |page| {
                let text = t("This login can't read under the mask of these columns, so the script has the mask and not the real value:");
                page.child(
                    v_flex()
                        .gap_1()
                        .child(line(text, ui::warning()))
                        .child(list("database-dump-masked").children(lines(masked))),
                )
            })
            .when(!whole.tables.is_empty(), |page| {
                let text = t("Rows written, all that the server sent: {rows}")
                    .replace("{rows}", &grouped(rows));
                page.child(
                    v_flex()
                        .gap_1()
                        .child(line(text, ui::muted()))
                        .child(list("database-dump-tables").children(tables)),
                )
            })
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> Div {
        let ended = self.ended.is_some();
        h_flex()
            .gap_2()
            .child(close_button(cx))
            .child(div().flex_1())
            .map(|row| match &self.run {
                Some(run) => row.child(
                    button("database-dump-stop", "Cancel")
                        .danger()
                        .outline()
                        .icon(Icon::new(IconName::Square))
                        .disabled(run.stopping)
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                ),
                None if ended => row.child(
                    button("database-dump-again", "Generate another")
                        .ghost()
                        .disabled(self.link.ready().is_none())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ended = None;
                            cx.notify();
                        })),
                ),
                None => row.child(
                    button("database-dump-start", "Generate")
                        .primary()
                        .disabled(!self.can_start())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_to_start(window, cx);
                        })),
                ),
            })
    }
}

impl Render for Dumper {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reading = self.link.ready().is_some() && !self.listed && self.unread.is_none();
        let body = v_flex()
            .id("database-form")
            .max_h(room(window))
            .overflow_y_scroll()
            .gap_3()
            .children(self.link.render())
            .children(self.unread.as_ref().map(|error| {
                let text = t("The server didn't give what this form needs: {error}");
                line(text.replace("{error}", error), ui::danger())
            }))
            .when(reading, |body| {
                body.child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(ui::muted())
                        .child(Spinner::new().small())
                        .child(t("Reading the database's objects…")),
                )
            })
            .map(|body| match (&self.ended, &self.run) {
                (Some(ended), _) => body.child(self.render_ended(ended, cx)),
                (None, Some(run)) => body.child(self.render_run(run)),
                (None, None) if self.listed => body.child(self.render_form(cx)),
                _ => body,
            });
        let missing = self.missing();
        let missing = missing.filter(|_| self.listed && self.run.is_none() && self.ended.is_none());
        v_flex()
            .w_full()
            .gap_3()
            .child(body)
            .children(missing.map(|text| line(t(text), ui::warning())))
            .child(self.render_footer(cx))
    }
}
