//! How the form to attach a database is drawn.

use gentle_core::sessions::relative_time_in;
use gentle_core::sql::scripts::{
    AttachTrouble, DatabaseFile, attach_trouble, folder_way, grant_commands,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::super::driver::Message;
use super::super::super::results::heading;
use super::super::fields::{check, field, labelled, line, typed};
use super::super::runner::Runner;
use super::{Attach, Browse, NOT_FOUND, Other, There};
use crate::features::usage::now_ms;
use crate::shared::i18n::{language, t};
use crate::shared::ui;

/// The height of what a folder has.
const LIST: Rems = rems(226. / 16.);

/// A line after its icon.
fn said(icon: IconName, text: impl Into<SharedString>, tone: Hsla) -> Div {
    h_flex()
        .items_start()
        .gap_2()
        .child(
            Icon::new(icon)
                .xsmall()
                .flex_none()
                .mt_0p5()
                .text_color(tone),
        )
        .child(line(text, tone).flex_1().min_w_0())
}

fn path_field(state: &Entity<InputState>, busy: bool) -> Div {
    ui::field()
        .font_family(ui::mono())
        .child(Input::new(state).appearance(false).small().disabled(busy))
}

fn files(count: usize) -> String {
    let text = if count == 1 {
        "{count} file"
    } else {
        "{count} files"
    };
    t(text).replace("{count}", &count.to_string())
}

/// What `trouble` means, in plain words.
fn meaning(trouble: AttachTrouble) -> (&'static str, &'static str) {
    match trouble {
        AttachTrouble::Denied => (
            "The server isn't allowed to open the file.",
            "Give full control of the files to the account SQL Server runs as, on the server, and try again.",
        ),
        AttachTrouble::InUse => (
            "Another program has the file open.",
            "It may be another SQL Server instance that already has it attached, an antivirus or a backup of the disk. Close it on the server and try again.",
        ),
        AttachTrouble::NotFound => (
            "The server can't find a file.",
            "One of them isn't where the script says, or the account the server runs as can't see it.",
        ),
        AttachTrouble::Newer => (
            "The database is from a newer SQL Server than this one.",
            "A database can't go back to an earlier version. Attach it on a server of its version or a later one.",
        ),
        AttachTrouble::Taken => (
            "There is already a database with that name on the server.",
            "Type another name to attach it as.",
        ),
    }
}

/// Over the server's own words, which are in `message` if nothing else shows
/// them.
fn trouble_card(trouble: AttachTrouble, commands: String, message: Option<&Message>) -> Div {
    let (title, mut what) = meaning(trouble);
    let commands = (trouble == AttachTrouble::Denied && !commands.is_empty()).then_some(commands);
    if commands.is_some() {
        what = "It often happens after detaching a database: Windows leaves its files only to who detached it. On the server, in a command prompt (cmd) as administrator, give full control to the account SQL Server runs as and try again:";
    }
    let copied = commands.clone();
    ui::card()
        .debug_selector(|| "database-form-trouble".into())
        .p_3()
        .gap_2()
        .border_color(ui::danger().opacity(0.35))
        .child(
            said(IconName::CircleAlert, t(title), ui::danger()).font_weight(FontWeight::SEMIBOLD),
        )
        .child(line(t(what), ui::fg()))
        .children(commands.map(|commands| ui::well_box().px_3().py_2().child(commands)))
        .children(copied.map(|commands| {
            let copy = Button::new("database-form-copy-commands")
                .debug_selector(|| "database-form-copy-commands".into())
                .outline()
                .xsmall()
                .icon(Icon::new(IconName::Copy))
                .label(t("Copy"))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(commands.clone()));
                });
            h_flex().child(copy)
        }))
        .children(message.map(words))
}

/// The server's own.
fn words(message: &Message) -> Div {
    v_flex()
        .text_xs()
        .text_color(ui::muted())
        .children(heading(message))
        .child(message.text.clone())
}

impl Attach {
    pub(super) fn render_fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let form = &runner.form;
        let done = form.done.is_some();
        let busy = runner.is_running() || done;
        let typed = typed(&form.path, cx);
        let main = labelled(
            t("Main file of the database (.mdf)"),
            path_field(&form.path, busy).debug_selector(|| "database-form-path".into()),
        )
        .child(line(
            t("The path is on the server's disk, not on this computer."),
            ui::muted(),
        ))
        .when(!done, |column| column.child(form.render_actions(busy, cx)));
        let owner = form.owner(&typed).filter(|_| form.is_read(cx));
        let is_read = form.answer.is_some() && form.is_read(cx) && form.browse.is_none();
        v_flex()
            .gap_3()
            .child(main)
            .children(form.browse.as_ref().map(|browse| form.render_browse(browse, cx)))
            .when(typed.is_empty() && form.browse.is_none(), |fields| {
                fields.children(form.render_recent(cx))
            })
            .children(owner.map(|name| {
                let text = t("That file is already of “{name}”, which is on this server.");
                said(IconName::CircleAlert, text.replace("{name}", name), ui::danger())
                    .debug_selector(|| "database-form-owned".into())
            }))
            .when(is_read, |fields| {
                let fields = fields.children(form.render_refused(cx));
                if form.trouble() == NOT_FOUND {
                    return fields;
                }
                fields
                    .children(form.render_others(busy, cx))
                    .when(form.lacks_log() && !done, |fields| fields.child(form.render_rebuild(cx)))
                    .child(field("Attach as", &form.name, busy))
                    .children(form.upgrade.as_ref().map(|(from, to)| {
                        let text = t("The database is from {from}. Attaching it upgrades it to {to}, this server's, and it can't be attached to an earlier one any more.");
                        let text = text.replace("{from}", from).replace("{to}", to);
                        said(IconName::TriangleAlert, text, ui::warning())
                            .debug_selector(|| "database-form-upgrade".into())
                    }))
            })
    }

    fn render_actions(&self, busy: bool, cx: &mut Context<Runner<Self>>) -> Div {
        let read = Button::new("database-form-read")
            .debug_selector(|| "database-form-read".into())
            .outline()
            .small()
            .label(t("Read the file"))
            .disabled(busy || !self.can_read(cx))
            .on_click(cx.listener(|this, _, window, cx| Self::read_file(this, window, cx)));
        let browse = Button::new("database-form-browse")
            .debug_selector(|| "database-form-browse".into())
            .outline()
            .small()
            .icon(Icon::new(IconName::Folder))
            .label(t("Browse the server"))
            .disabled(busy)
            .on_click(cx.listener(|this, _, window, cx| {
                if this.form.browse.take().is_none() {
                    let start = this.form.start();
                    return Self::open_folder(this, start, window, cx);
                }
                this.changed(window, cx);
            }));
        let reads = matches!(self.answer, Some(super::Answer::Files));
        let read_it = (reads && self.is_read(cx) && self.browse.is_none()).then(|| {
            let text = t("Read: “{name}”, {files}")
                .replace("{name}", &self.named)
                .replace("{files}", &files(self.others.len() + 1));
            said(IconName::CircleCheck, text, ui::success())
                .flex_1()
                .min_w_0()
        });
        h_flex()
            .gap_2()
            .pt_1()
            .child(read)
            .child(browse)
            .children(read_it)
    }

    /// Why the file couldn't be read, and that the rest can be typed.
    fn render_refused(&self, cx: &App) -> Option<Div> {
        let super::Answer::Refused(error) = self.answer.as_ref()? else {
            return None;
        };
        let trouble = self.trouble();
        if trouble == NOT_FOUND {
            let text = "The server can't find that file, or the account it runs as can't see it.";
            let text = said(IconName::CircleAlert, t(text), ui::danger());
            return Some(text.debug_selector(|| "database-form-not-found".into()));
        }
        let by_hand = line(
            t("Its other files couldn't be read from it: type where they are."),
            ui::warning(),
        );
        Some(
            v_flex()
                .debug_selector(|| "database-form-by-hand".into())
                .gap_2()
                .children(match (trouble, error) {
                    (Some(trouble), error) => {
                        let commands = grant_commands(&self.files(cx), &self.instance.instance);
                        Some(trouble_card(trouble, commands, error.as_ref()))
                    }
                    (None, error) => error.as_ref().map(words),
                })
                .child(by_hand),
        )
    }

    fn render_recent(&self, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        let offered = self.recent.iter();
        // Attached again from elsewhere.
        let offered = offered.filter(|one| self.owner(one.primary()).is_none());
        let rows: Vec<_> = offered
            .enumerate()
            .map(|(at, one)| {
                let path = one.primary().to_owned();
                h_flex()
                    .id(("database-form-recent", at))
                    .debug_selector(move || format!("database-form-recent-{at}"))
                    .w_full()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .bg(ui::surface())
                    .cursor_pointer()
                    .hover(|row| row.bg(ui::surface_hover()))
                    .child(
                        Icon::new(IconName::Database)
                            .small()
                            .text_color(ui::muted()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(rems(13. / 16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(one.database.clone()),
                            )
                            .child(
                                line(path.clone(), ui::muted())
                                    .truncate()
                                    .font_family(ui::mono()),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_none()
                            .items_end()
                            .child(line(
                                relative_time_in(language(), now_ms(), one.at),
                                ui::muted(),
                            ))
                            .child(line(files(one.files.len()), ui::muted())),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        Self::choose(this, path.clone(), window, cx);
                    }))
            })
            .collect();
        (!rows.is_empty()).then(|| {
            v_flex()
                .gap_1p5()
                .child(line(
                    t("Detached recently from this app, on this server"),
                    ui::muted(),
                ))
                .children(rows)
        })
    }

    fn render_others(&self, busy: bool, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        let by_hand = self.by_hand();
        if self.others.is_empty() && !by_hand {
            return None;
        }
        let add = by_hand.then(|| {
            Button::new("database-form-add-file")
                .debug_selector(|| "database-form-add-file".into())
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::Plus))
                .label(t("Add a data file"))
                .disabled(busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    let file = DatabaseFile {
                        path: String::new(),
                        is_log: false,
                    };
                    Self::add(this, file, window, cx);
                    this.changed(window, cx);
                }))
        });
        Some(
            v_flex()
                .gap_1p5()
                .child(line(
                    t("The other files the database needs, on the server"),
                    ui::muted(),
                ))
                .children(
                    self.others
                        .iter()
                        .enumerate()
                        .map(|(at, other)| other.render(at, busy)),
                )
                .children(add.map(|add| h_flex().child(add))),
        )
    }

    fn render_rebuild(&self, cx: &mut Context<Runner<Self>>) -> Div {
        let rebuild = check(
            "database-form-rebuild",
            t("Make a new log"),
            self.rebuild,
            cx,
            |form: &mut Self, on| form.rebuild = on,
        );
        ui::card()
            .p_3()
            .gap_2()
            .border_color(ui::warning().opacity(0.35))
            .child(
                div()
                    .debug_selector(|| "database-form-rebuild-box".into())
                    .self_start()
                    .child(rebuild),
            )
            .child(line(
                t("It only works if the database was closed cleanly, as detaching it does. What was only in the lost log doesn't come back, and the database can't be restored to a point in time until a full backup is made."),
                ui::warning(),
            ))
    }

    fn render_browse(&self, browse: &Browse, cx: &mut Context<Runner<Self>>) -> Div {
        if browse.refused {
            return self.render_no_folders(cx);
        }
        let way = folder_way(&browse.folder);
        // On Linux the server's own step is the root.
        let root = if self.folders.data.starts_with('/') {
            "/"
        } else {
            ""
        };
        let server = (self.connection.server.clone(), root.to_owned());
        let way = way.into_iter().filter(|(_, folder)| folder != "/");
        let steps: Vec<_> = std::iter::once(server).chain(way).collect();
        let last = steps.len() - 1;
        let steps = steps.into_iter().enumerate().map(|(at, (name, folder))| {
            h_flex()
                .when(at > 0, |step| {
                    step.child(
                        Icon::new(IconName::ChevronRight)
                            .xsmall()
                            .text_color(ui::muted()),
                    )
                })
                .child(
                    Button::new(("database-form-step", at))
                        .debug_selector(move || format!("database-form-step-{at}"))
                        .ghost()
                        .xsmall()
                        .label(name)
                        .when(at == last, |step| step.font_weight(FontWeight::SEMIBOLD))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            Self::open_folder(this, folder.clone(), window, cx);
                        })),
                )
        });
        let close = Button::new("database-form-browse-close")
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::X))
            .tooltip(t("Close"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.form.browse = None;
                this.changed(window, cx);
            }));
        let note = match &browse.found {
            None => Some("Reading the folder…"),
            Some(found) if found.is_empty() => Some("There are no folders or .mdf files here."),
            Some(_) => None,
        };
        let entries = browse.found.iter().flatten().enumerate();
        let rows: Vec<_> = entries
            .map(|(at, entry)| {
                let owner = self.owner(&entry.path).filter(|_| entry.is_file);
                let (path, is_file) = (entry.path.clone(), entry.is_file);
                let icon = if is_file {
                    IconName::File
                } else {
                    IconName::Folder
                };
                h_flex()
                    .id(("database-form-entry", at))
                    .debug_selector(move || format!("database-form-entry-{at}"))
                    .w_full()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .text_size(rems(13. / 16.))
                    .child(Icon::new(icon).small().text_color(ui::muted()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(entry.name.clone()),
                    )
                    .when(!is_file, |row| {
                        row.child(
                            Icon::new(IconName::ChevronRight)
                                .xsmall()
                                .text_color(ui::muted()),
                        )
                    })
                    .map(|row| match owner {
                        Some(name) => {
                            let text = t("already of “{name}”").replace("{name}", name);
                            row.opacity(0.6).child(line(text, ui::muted()).flex_none())
                        }
                        None => row
                            .cursor_pointer()
                            .hover(|row| row.bg(ui::surface_hover()))
                            .on_click(cx.listener(move |this, _, window, cx| match is_file {
                                true => Self::choose(this, path.clone(), window, cx),
                                false => Self::open_folder(this, path.clone(), window, cx),
                            })),
                    })
            })
            .collect();
        v_flex()
            .gap_1p5()
            .child(
                v_flex()
                    .p_1p5()
                    .gap_1()
                    .rounded_lg()
                    .bg(ui::well())
                    .child(
                        h_flex()
                            .items_start()
                            .child(h_flex().flex_1().min_w_0().flex_wrap().children(steps))
                            .child(close),
                    )
                    .child(
                        v_flex()
                            .id("database-form-folder")
                            .h(LIST)
                            .overflow_y_scroll()
                            .children(note.map(|note| line(t(note), ui::muted()).p_2()))
                            .children(rows),
                    ),
            )
            .child(line(
                t("Only the server's folders and .mdf files are shown."),
                ui::muted(),
            ))
    }

    /// Whoever can't see the folders types the path.
    fn render_no_folders(&self, cx: &mut Context<Runner<Self>>) -> Div {
        let data = self.folders.data.clone();
        let text = "This login can't see the server's folders. Type the file's whole path, ending in .mdf.";
        ui::card()
            .debug_selector(|| "database-form-no-folders".into())
            .p_3()
            .gap_2()
            .border_color(ui::warning().opacity(0.35))
            .child(said(IconName::TriangleAlert, t(text), ui::warning()))
            .when(!data.is_empty(), |card| {
                let start = Button::new("database-form-start-there")
                    .debug_selector(|| "database-form-start-there".into())
                    .outline()
                    .xsmall()
                    .label(t("Start there"))
                    .on_click({
                        let data = data.clone();
                        cx.listener(move |this, _, window, cx| {
                            let data = data.clone();
                            this.form.browse = None;
                            this.form.path.clone().update(cx, |input, cx| {
                                input.set_value(data, window, cx);
                                input.focus(window, cx);
                            });
                            this.changed(window, cx);
                        })
                    });
                card.child(
                    h_flex()
                        .gap_2()
                        .child(line(t("This server keeps its data in"), ui::muted()).flex_none())
                        .child(
                            line(data, ui::fg())
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(ui::mono()),
                        )
                        .child(start),
                )
            })
    }

    pub(super) fn render_told(
        runner: &Runner<Self>,
        cx: &mut Context<Runner<Self>>,
    ) -> Option<Div> {
        let form = &runner.form;
        if let Some(done) = &form.done {
            let text = t("“{name}” is on the server now, with {files}.")
                .replace("{name}", &done.name)
                .replace("{files}", &files(done.files));
            let backup = "Make a full backup now: the earlier ones can't be continued any more.";
            return Some(
                v_flex()
                    .debug_selector(|| "database-form-attached".into())
                    .gap_1()
                    .child(line(text, ui::fg()))
                    .when(done.rebuilt, |told| {
                        told.child(line(t(backup), ui::warning()))
                    }),
            );
        }
        if runner.is_running() {
            return None;
        }
        let trouble = (runner.errors()).find_map(|e| attach_trouble(e.number, &e.text))?;
        let commands = grant_commands(&form.files(cx), &form.instance.instance);
        Some(trouble_card(trouble, commands, None))
    }
}

impl Other {
    fn render(&self, at: usize, busy: bool) -> Div {
        let (icon, tone, text) = match self.there {
            There::Found => (IconName::CircleCheck, ui::success(), "Found"),
            There::Missing => (IconName::TriangleAlert, ui::warning(), "Not there"),
            There::Asking => (IconName::Search, ui::muted(), "Looking…"),
            There::Unknown => (IconName::CircleAlert, ui::muted(), "Not checked"),
        };
        h_flex()
            .gap_2()
            .child(
                line(t(if self.is_log { "Log" } else { "Data" }), ui::muted())
                    .w(rems(76. / 16.))
                    .flex_none(),
            )
            .child(
                path_field(&self.path, busy)
                    .debug_selector(move || format!("database-form-other-{at}"))
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                h_flex()
                    .w(rems(104. / 16.))
                    .flex_none()
                    .when(!self.asked.is_empty(), |status| {
                        status.child(said(icon, t(text), tone))
                    }),
            )
    }
}
