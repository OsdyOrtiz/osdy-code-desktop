//! The first step: where the data comes from and the name of the new database.
//! What it asks the server makes nothing there, until the person goes on.

use std::time::Duration;

use gentle_core::attachments::human_size;
use gentle_core::sql::anonymize::run::{Backup, From, Reject, Run, Start, Why, backup_files_query};
use gentle_core::sql::connection::Connection;
use gentle_core::sql::scripts::{
    FolderEntry, databases_query, default_paths_query, folder_way, parse_default_paths,
    parse_folder, parse_names,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::parts::{self, button, line, title, warned};
use super::work::Engine;
use super::{Anonymizer, words};
use crate::shared::i18n::t;
use crate::shared::ui;

/// What is typed is asked about once it is left alone.
const PAUSE: Duration = Duration::from_millis(500);
/// Over this, in bytes, nobody has measured how long it takes.
const LARGE: u64 = 100 << 30;

/// A folder of the server; empty: its drives.
pub(super) struct Browse {
    folder: String,
    /// `None` until read.
    found: Option<Vec<FolderEntry>>,
    refused: bool,
}

pub(super) struct Source {
    /// A database of the server, and not a backup.
    pub(super) live: bool,
    pub(super) path: Entity<InputState>,
    pub(super) database: Option<String>,
    pub(super) name: Entity<InputState>,
    /// The name last suggested, and one to be put in its field.
    suggested: String,
    suggests: Option<String>,
    /// The server's databases; `None` until read.
    pub(super) databases: Option<Vec<String>>,
    folder: String,
    /// Why what it offers couldn't be read.
    unread: Option<String>,
    /// What the run is about: where it reads from and the new name.
    asked: Option<(From, String)>,
    pub(super) backups: Vec<Backup>,
    position: Option<u32>,
    pub(super) start: Option<Start>,
    pub(super) reject: Option<Reject>,
    /// Why it was cut with nothing made.
    pub(super) failed: Option<Why>,
    /// The person agreed to do it in production.
    here: bool,
    browse: Option<Browse>,
    /// Of the restore, from 0 to 100.
    pub(super) percent: Option<f32>,
    _pause: Option<Task<()>>,
    _load: Option<Task<()>>,
}

/// A file's name without its folder nor its extension.
fn stem(path: &str) -> &str {
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn typed(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_owned()
}

impl Source {
    pub(super) fn new(
        window: &mut Window,
        cx: &mut Context<Anonymizer>,
    ) -> (Self, Vec<Subscription>) {
        let path = cx.new(|cx| InputState::new(window, cx));
        let name = cx.new(|cx| InputState::new(window, cx));
        let heard = [&path, &name].map(|input| {
            cx.subscribe(input, |this, input, event: &InputEvent, cx| match event {
                InputEvent::Change => this.source_changed(cx),
                InputEvent::PressEnter { .. } if input == this.source.path => this.read(cx),
                _ => {}
            })
        });
        let source = Self {
            live: false,
            path,
            database: None,
            name,
            suggested: String::new(),
            suggests: None,
            databases: None,
            folder: String::new(),
            unread: None,
            asked: None,
            backups: Vec::new(),
            position: None,
            start: None,
            reject: None,
            failed: None,
            here: false,
            browse: None,
            percent: None,
            _pause: None,
            _load: None,
        };
        (source, heard.into())
    }

    /// Whether the name changed.
    pub(super) fn sync(&mut self, window: &mut Window, cx: &mut Context<Anonymizer>) -> bool {
        if let Some(name) = self.suggests.take() {
            let untouched = self.name.read(cx).value() == self.suggested;
            self.suggested.clone_from(&name);
            if untouched {
                self.name
                    .update(cx, |input, cx| input.set_value(name, window, cx));
                return true;
            }
        }
        false
    }

    /// One that isn't taken, for a copy of `database`.
    fn suggest(&mut self, database: &str) {
        let first = format!("{database}_anonima");
        let free = |name: &String| !self.is_taken(name);
        let name = if free(&first) {
            first
        } else {
            let more = (2..).map(|at| format!("{first}_{at}"));
            more.into_iter().find(free).unwrap_or_default()
        };
        if name != self.suggested {
            self.suggests = Some(name);
        }
    }

    fn is_taken(&self, name: &str) -> bool {
        let mut all = self.databases.iter().flatten();
        all.any(|taken| taken.trim_end().to_lowercase() == name.to_lowercase())
    }

    /// The name typed, or the one that will be there.
    fn name(&self, cx: &App) -> String {
        let name = typed(&self.name, cx);
        match &self.suggests {
            Some(new) if name == self.suggested => new.clone(),
            _ => name,
        }
    }

    fn from(&self, cx: &App) -> Option<From> {
        if self.live {
            return self.database.clone().map(From::Live);
        }
        let path = typed(&self.path, cx);
        (!path.is_empty()).then_some(From::Backup(path))
    }

    fn forget(&mut self) {
        (self.asked, self.start) = (None, None);
        (self.reject, self.failed) = (None, None);
        self.backups.clear();
    }

    /// The backup to use without asking: the one chosen before the name
    /// changed.
    pub(super) fn chosen(&self) -> Option<u32> {
        let chosen = self.position?;
        let mut all = self.backups.iter();
        all.any(|one| one.position == chosen).then_some(chosen)
    }

    pub(super) fn started(&mut self, start: Start) {
        self.start = Some(start);
        let only = self
            .backups
            .iter()
            .find(|one| Some(one.position) == self.position || self.backups.len() == 1);
        if let Some(database) = only.map(|one| one.database.clone()) {
            self.suggest(&database);
        }
    }

    pub(super) fn may_start(&self, on: &Connection) -> bool {
        self.start.is_some() && (!on.production || self.here)
    }

    /// What is going to be copied, and where.
    pub(super) fn ways(&self) -> Option<(String, &str)> {
        let (from, new) = self.asked.as_ref()?;
        let from = match from {
            From::Live(name) => name.clone(),
            From::Backup(path) => {
                let only = self
                    .backups
                    .iter()
                    .find(|one| Some(one.position) == self.position || self.backups.len() == 1);
                only.map_or_else(|| stem(path).to_owned(), |one| one.database.clone())
            }
        };
        Some((from, new))
    }
}

impl Anonymizer {
    /// Of a database of the server, or of a backup.
    pub(super) fn start_from(&mut self, database: Option<String>, cx: &mut Context<Self>) {
        self.engine = None;
        self.busy = false;
        self.source.forget();
        self.source.live = database.is_some();
        if let Some(database) = database {
            self.source.suggest(&database);
            self.source.database = Some(database);
        }
        self.load(cx);
        cx.notify();
    }

    /// What its fields offer.
    fn load(&mut self, cx: &mut Context<Self>) {
        let hands = self.hands.clone();
        self.source.unread = None;
        self.source._load = Some(cx.spawn(async move |this, cx| {
            let databases = hands.query(databases_query()).await;
            let folder = hands.query(default_paths_query()).await;
            let _ = this.update(cx, |this, cx| {
                match databases {
                    Ok(rows) => this.source.databases = Some(parse_names(&rows)),
                    Err(why) => this.source.unread = Some(why),
                }
                if let Ok(rows) = folder {
                    this.source.folder = parse_default_paths(&rows).backup;
                }
                if let Some(database) = this.source.database.clone().filter(|_| this.source.live) {
                    this.source.suggest(&database);
                    this.read(cx);
                }
                cx.notify();
            });
        }));
    }

    /// Something typed isn't what the run is about any more.
    pub(super) fn source_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.record.is_some() || self.place != super::Place::Source {
            return;
        }
        let now = self
            .source
            .from(cx)
            .map(|from| (from, self.source.name(cx)));
        let Some(asked) = self.source.asked.clone() else {
            return;
        };
        if now.as_ref() == Some(&asked) {
            return;
        }
        // Nothing was made: dropping it stops what it was asking.
        self.engine = None;
        self._work = Task::ready(());
        self.busy = false;
        let same = now.is_some_and(|(from, _)| from == asked.0);
        self.source.forget();
        self.source._pause = same.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PAUSE).await;
                let _ = this.update(cx, |this, cx| this.read(cx));
            })
        });
        if !same {
            self.source.position = None;
        }
    }

    /// Asks the server what the source is, and whether it can be copied.
    pub(super) fn read(&mut self, cx: &mut Context<Self>) {
        let Some(from) = self.source.from(cx).filter(|_| self.record.is_none()) else {
            return;
        };
        if let (From::Backup(path), "") = (&from, &*self.source.name(cx)) {
            let name = stem(path).to_owned();
            self.source.suggest(&name);
        }
        let name = self.source.name(cx);
        self.source.forget();
        (self.source._pause, self.source.browse) = (None, None);
        (self.said, self.busy) = (None, false);
        self._work = Task::ready(());
        let (Some(id), Some(suffix)) = (random_run(), random_suffix()) else {
            return;
        };
        self.engine =
            Run::new(from.clone(), &name, &id, &suffix).map(|run| Engine::Run(Box::new(run)));
        self.source.asked = Some((from, name));
        self.go(cx);
    }

    pub(super) fn choose_backup(&mut self, position: u32, cx: &mut Context<Self>) {
        self.source.position = Some(position);
        if self.source.start.is_some() {
            // The run is already about another one.
            return self.read(cx);
        }
        if let Some(run) = self.engine.as_mut().and_then(Engine::run_mut) {
            run.choose(position);
            self.go(cx);
        }
    }

    pub(super) fn choose_database(&mut self, database: String, cx: &mut Context<Self>) {
        self.source.suggest(&database);
        self.source.database = Some(database);
        self.read(cx);
    }

    fn turn_live(&mut self, live: bool, cx: &mut Context<Self>) {
        if self.source.live == live || self.record.is_some() {
            return;
        }
        self.engine = None;
        self._work = Task::ready(());
        self.busy = false;
        self.source.live = live;
        self.source.forget();
        if live && self.source.database.is_some() {
            self.read(cx);
        }
        cx.notify();
    }

    fn open_folder(&mut self, folder: String, cx: &mut Context<Self>) {
        let (hands, sql) = (self.hands.clone(), backup_files_query(&folder));
        self.source.browse = Some(Browse {
            folder: folder.clone(),
            found: None,
            refused: false,
        });
        self.source._load = Some(cx.spawn(async move |this, cx| {
            let answer = hands.query(sql).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(browse) = &mut this.source.browse {
                    browse.refused = answer.is_err();
                    browse.found = Some(
                        answer.map_or_else(|_| Vec::new(), |rows| parse_folder(&folder, &rows)),
                    );
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn take_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.source.path.clone();
        input.update(cx, |input, cx| input.set_value(path, window, cx));
        self.source.browse = None;
        self.read(cx);
    }

    // Drawing.

    pub(super) fn render_source(&self, cx: &mut Context<Self>) -> AnyElement {
        let source = &self.source;
        // The temporary copy is being made, or read.
        let making = self.record.is_some();
        let choose = cx.listener(|this, at: &usize, _, cx| this.turn_live(*at == 1, cx));
        let kind = ui::segmented(
            "database-anonymize-from",
            &[t("A backup (.bak)"), t("A database of this server")],
            Some(usize::from(source.live)),
            choose,
        );
        let form = v_flex()
            .max_w(rems(750. / 16.))
            .gap_4()
            .child(h_flex().child(kind))
            .child(match source.live {
                true => self.render_database(making, cx),
                false => self.render_backup(making, cx),
            })
            .child(self.render_name(making, cx))
            .children(self.render_source_trouble())
            .children(self.render_production(making, cx))
            .children(self.render_start());
        let body = v_flex()
            .gap_4()
            .child(title(
                t("Where does the data come from?"),
                t("A new database is made with the personal data already changed. The source isn't modified."),
            ))
            .child(form);
        let may = source.may_start(&self.origin.connection) && !self.busy;
        let go = button(
            "database-anonymize-read-columns",
            if source.live {
                "Read the columns"
            } else {
                "Restore and read the columns"
            },
        )
        .primary()
        .disabled(!may)
        .on_click(cx.listener(|this, _, _, cx| this.go_on(cx)));
        let why = self.source_status();
        parts::page(
            body,
            parts::footer(
                Some(self.render_cancel(cx)),
                why,
                vec![go.into_any_element()],
            ),
        )
    }

    /// What it is doing, or what it waits for.
    fn source_status(&self) -> AnyElement {
        let source = &self.source;
        if self.stopping {
            return parts::busy(t("Stopping…").into());
        }
        if self.busy {
            let now = self.engine.as_ref().and_then(Engine::progress);
            let text = match (now, source.percent) {
                (Some(now), Some(percent)) => {
                    format!("{}… {percent:.0} %", t(now.phase.label()))
                }
                (Some(now), None) => match now.total.filter(|all| *all > 1) {
                    Some(all) => format!(
                        "{}… {}",
                        t(now.phase.label()),
                        t("{done} of {all}")
                            .replace("{done}", &parts::grouped(now.done as u64))
                            .replace("{all}", &parts::grouped(all as u64))
                    ),
                    None => format!("{}…", t(now.phase.label())),
                },
                (None, _) => t("Looking at the server").into(),
            };
            return parts::busy(text);
        }
        let waits = source.start.is_some() && !source.may_start(&self.origin.connection);
        let text = if waits {
            t("Confirm that you do it in production.")
        } else {
            ""
        };
        line(text, ui::muted()).into_any_element()
    }

    fn render_backup(&self, making: bool, cx: &mut Context<Self>) -> Div {
        let source = &self.source;
        let read = typed(&source.path, cx);
        let about = matches!(&source.asked, Some((From::Backup(path), _)) if *path == read);
        let folder = source.folder.clone();
        let start = folder_way(&folder)
            .pop()
            .map_or(String::new(), |(_, path)| path);
        let browse = button("database-anonymize-browse", "Look on the server")
            .outline()
            .icon(Icon::new(IconName::Folder))
            .disabled(making)
            .on_click(cx.listener(move |this, _, _, cx| match this.source.browse {
                Some(_) => {
                    this.source.browse = None;
                    cx.notify();
                }
                None => this.open_folder(start.clone(), cx),
            }));
        let field = v_flex()
            .gap_1p5()
            .child(line(t("Backup file"), ui::muted()))
            .child(parts::field(
                "database-anonymize-path",
                &source.path,
                making,
                true,
            ))
            .child(line(
                t("The path is on the server's disk, not on this computer."),
                ui::muted(),
            ))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("database-anonymize-read", "Read the file")
                            .outline()
                            .disabled(making || read.is_empty() || about)
                            .on_click(cx.listener(|this, _, _, cx| this.read(cx))),
                    )
                    .child(browse),
            )
            .children(
                source
                    .browse
                    .as_ref()
                    .map(|open| self.render_browse(open, cx)),
            );
        v_flex()
            .gap_4()
            .child(field)
            .children(self.render_backups(making, cx))
    }

    fn render_backups(&self, making: bool, cx: &mut Context<Self>) -> Option<Div> {
        let source = &self.source;
        if source.backups.is_empty() {
            return None;
        }
        let name = |one: &Backup| -> SharedString {
            let kind = match &one.reject {
                None => t("Full"),
                Some(why) => t(why.text()),
            };
            format!(
                "{} · {} · {kind} · {}",
                one.position, one.database, one.finished
            )
            .into()
        };
        let chosen = source
            .backups
            .iter()
            .find(|one| Some(one.position) == source.position || source.backups.len() == 1);
        let label = chosen.map_or_else(|| t("Choose a backup").into(), name);
        let all: Vec<_> = (source.backups.iter())
            .map(|one| (one.position, name(one), one.reject.is_none()))
            .collect();
        let page = cx.weak_entity();
        let pick = Button::new("database-anonymize-backup")
            .debug_selector(|| "database-anonymize-backup".into())
            .outline()
            .small()
            .label(label)
            .dropdown_caret(true)
            .disabled(making)
            .dropdown_menu(move |menu, _, _| {
                all.iter().fold(menu, |menu, (position, name, can)| {
                    let (page, position) = (page.clone(), *position);
                    menu.item(PopupMenuItem::new(name.clone()).disabled(!can).on_click(
                        move |_, _, cx| {
                            let _ = page.update(cx, |this, cx| this.choose_backup(position, cx));
                        },
                    ))
                })
            });
        let need = source.start.as_ref().and_then(|start| start.need);
        Some(
            v_flex()
                .gap_1p5()
                .child(line(t("Backup in the file"), ui::muted()))
                .child(h_flex().child(pick))
                .children(need.map(|need| {
                    let text = t("{size} once restored").replace("{size}", &human_size(need));
                    line(text, ui::muted())
                })),
        )
    }

    fn render_database(&self, making: bool, cx: &mut Context<Self>) -> Div {
        let source = &self.source;
        let label = source.database.clone();
        let label = label.unwrap_or_else(|| t("Choose the database.").into());
        let names = source.databases.clone().unwrap_or_default();
        let system = ["master", "model", "msdb", "tempdb"];
        let names: Vec<_> = (names.into_iter())
            .filter(|name| !system.contains(&name.as_str()))
            .collect();
        let page = cx.weak_entity();
        let pick = Button::new("database-anonymize-database")
            .debug_selector(|| "database-anonymize-database".into())
            .outline()
            .small()
            .icon(Icon::new(IconName::Database))
            .label(label)
            .dropdown_caret(true)
            .disabled(making)
            .dropdown_menu(move |menu, window, _| {
                let height = rems(280. / 16.).to_pixels(window.rem_size());
                let menu = menu.scrollable(true).max_h(height);
                names.iter().fold(menu, |menu, name| {
                    let (page, chosen) = (page.clone(), name.clone());
                    menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                        let name = chosen.clone();
                        let _ = page.update(cx, |this, cx| this.choose_database(name, cx));
                    }))
                })
            });
        v_flex()
            .gap_1p5()
            .child(line(t("Database"), ui::muted()))
            .child(h_flex().child(pick))
            .child(line(
                t("It is read from a snapshot of this moment, which is dropped at the end: what changes meanwhile isn't copied."),
                ui::muted(),
            ))
    }

    fn render_name(&self, making: bool, cx: &mut Context<Self>) -> Div {
        let source = &self.source;
        let name = typed(&source.name, cx);
        let taken = !making && source.is_taken(&name);
        let bad = taken.then(|| {
            let text = t("There is already a database “{name}”: choose another name. One is never replaced here.");
            line(text.replace("{name}", &name), ui::warning())
                .debug_selector(|| "database-anonymize-taken".into())
        });
        v_flex()
            .gap_1p5()
            .child(line(t("Name of the new database"), ui::muted()))
            .child(parts::field(
                "database-anonymize-name",
                &source.name,
                making,
                false,
            ))
            .children(bad)
    }

    /// Why there is nothing to start with.
    fn render_source_trouble(&self) -> Option<Div> {
        let source = &self.source;
        let text = if let Some(why) = &source.reject {
            match why {
                Reject::NoRoom { need, free } => format!(
                    "{} {}",
                    t(why.text()),
                    t("With what is left for the rest of the server, it needs {need} and there are {free} free.")
                        .replace("{need}", &human_size(*need))
                        .replace("{free}", &human_size(*free))
                ),
                _ => t(why.text()).into(),
            }
        } else if let Some(why) = &source.failed {
            words::why(why).0
        } else if let Some(why) = &source.unread {
            let text = t("The server didn't give what this form needs: {error}");
            text.replace("{error}", why)
        } else {
            return None;
        };
        Some(
            warned(text, ui::danger())
                .debug_selector(|| "database-anonymize-rejected".into())
                .children(self.render_said()),
        )
    }

    fn render_production(&self, making: bool, cx: &mut Context<Self>) -> Option<Div> {
        if !self.origin.connection.production {
            return None;
        }
        let here = Checkbox::new("database-anonymize-here")
            .small()
            .checked(self.source.here)
            .disabled(making)
            .label(t("Do it here anyway"))
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.source.here = *on;
                cx.notify();
            }));
        let text = if self.source.live {
            "This connection is production. Reading the whole database loads the server your customers use, the new one takes its disk and, while the snapshot exists, the first change to each page is slower. It is better to take a backup to a test server and do it there."
        } else {
            "This connection is production. Restoring and reading the whole database loads the server your customers use, and both copies take its disk. It is better to take the backup to a test server and do it there."
        };
        Some(
            warned(t(text), ui::warning()).child(
                div()
                    .debug_selector(|| "database-anonymize-here".into())
                    .self_start()
                    .child(here),
            ),
        )
    }

    /// What going on makes.
    fn render_start(&self) -> Option<Div> {
        let start = self.source.start.as_ref()?;
        let names = start.temporary.join("”, “");
        let text = if self.source.live {
            "To read it, two temporary databases are made: “{names}”. The snapshot has the real data as they are now, and the other one will have the real values beside the invented ones."
        } else {
            "To see the columns the backup has to be restored: it stays as “{names}”, with the real data and open only to administrators and owners of the database."
        };
        let mut lines = vec![t(text).replace("{names}", &names)];
        match (start.need, start.free) {
            (Some(need), Some(free)) => lines.push(
                t("It takes {need} on the server's disk, where there are {free} free.")
                    .replace("{need}", &human_size(need))
                    .replace("{free}", &human_size(free)),
            ),
            (Some(need), None) => lines.push(
                t("It takes {need} on the server's disk. This login can't see how much is free.")
                    .replace("{need}", &human_size(need)),
            ),
            _ => {}
        }
        lines.push(t(if self.source.live {
            "They are dropped at the end; if you cancel, you choose whether to drop them or to leave them. While they exist, they have real data: if the app closes suddenly, they stay on the server."
        } else {
            "It is dropped at the end; if you cancel, you choose whether to drop it or to leave it. While it exists, the temporary copy has the real data: if the app closes suddenly, it stays on the server."
        }).into());
        let large = start.need.is_some_and(|need| need > LARGE);
        Some(
            v_flex()
                .debug_selector(|| "database-anonymize-start".into())
                .gap_1p5()
                .child(parts::heading(t("When you go on")))
                .children(lines.into_iter().map(|text| line(text, ui::muted())))
                .when(large, |text| {
                    text.child(line(
                        t("It is a large database: it can take many hours."),
                        ui::warning(),
                    ))
                }),
        )
    }

    fn render_browse(&self, browse: &Browse, cx: &mut Context<Self>) -> Div {
        let way = folder_way(&browse.folder);
        let server = (t("Server").to_owned(), String::new());
        let steps = std::iter::once(server).chain(way).enumerate();
        let steps: Vec<_> = steps
            .map(|(at, (name, folder))| {
                Button::new(("database-anonymize-folder", at))
                    .ghost()
                    .xsmall()
                    .label(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_folder(folder.clone(), cx);
                    }))
            })
            .collect();
        let note = match &browse.found {
            None => Some("Reading the folder…"),
            Some(found) if found.is_empty() || browse.refused => Some(
                "Nothing can be seen here: the folder has no backups, it doesn't exist or this login may not look at it. You can type the file's whole path.",
            ),
            Some(_) => None,
        };
        let entries: Vec<_> = (browse.found.iter().flatten().enumerate())
            .map(|(at, entry)| {
                let (path, is_file) = (entry.path.clone(), entry.is_file);
                let icon = match is_file {
                    true => IconName::File,
                    false => IconName::Folder,
                };
                h_flex()
                    .id(("database-anonymize-entry", at))
                    .debug_selector(move || format!("database-anonymize-entry-{at}"))
                    .flex_none()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .text_sm()
                    .cursor_pointer()
                    .hover(|row| row.bg(ui::surface_hover()))
                    .child(Icon::new(icon).small().text_color(ui::muted()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(entry.name.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| match is_file {
                        true => this.take_file(path.clone(), window, cx),
                        false => this.open_folder(path.clone(), cx),
                    }))
            })
            .collect();
        v_flex()
            .p_1p5()
            .gap_1()
            .rounded_lg()
            .bg(ui::well())
            .child(h_flex().flex_wrap().children(steps))
            .child(
                v_flex()
                    .id("database-anonymize-entries")
                    .h(rems(200. / 16.))
                    .overflow_y_scroll()
                    .children(note.map(|note| line(t(note), ui::muted()).p_2()))
                    .children(entries),
            )
    }
}

/// A random GUID, which marks the databases of a run.
pub(super) fn random_run() -> Option<String> {
    let (high, low) = (getrandom::u64().ok()?, getrandom::u64().ok()?);
    let (version, variant) = (high & 0xfff, low >> 2 & 0x3fff | 0x8000);
    let (first, second) = (high >> 32, high >> 16 & 0xffff);
    let last = getrandom::u64().ok()? & 0xffff_ffff_ffff;
    Some(format!(
        "{first:08x}-{second:04x}-4{version:03x}-{variant:04x}-{last:012x}"
    ))
}

/// What the names of the temporary ones end with.
pub(super) fn random_suffix() -> Option<String> {
    Some(format!("{:08x}", getrandom::u32().ok()?))
}

/// The field's own input, for what has to look like it.
pub(super) fn input(state: &Entity<InputState>, off: bool) -> Input {
    Input::new(state).appearance(false).small().disabled(off)
}
