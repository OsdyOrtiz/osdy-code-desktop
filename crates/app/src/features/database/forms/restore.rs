use gentle_core::sql::anonymize::run;
use gentle_core::sql::scripts::{
    self, BackupFile, BackupSet, DefaultPaths, DiskTrouble, Missing, Secret, backup_files_query,
    backup_sets_query, databases_query, default_paths_query, disk_trouble, folder_of, move_files,
    parse_backup_files, parse_backup_sets, parse_default_paths, parse_names,
};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::driver::Message;
use super::fields::{check, field, labelled, line, pick, suggest, text, typed};
use super::folders::{self, Browses, Folders, Says};
use super::runner::{Page, Runner, explain};
use crate::shared::i18n::t;
use crate::shared::ui;

/// Where a file of the backup will go.
pub(super) struct Move {
    logical: String,
    pub(super) physical: Entity<InputState>,
    suggested: String,
}

pub(super) struct Restore {
    /// The one the form was opened for.
    given: Option<String>,
    pub(super) path: Entity<InputState>,
    /// The path `sets` was read from.
    read: String,
    sets: Option<Vec<BackupSet>>,
    /// Why the server couldn't open it, and its own words.
    closed: Option<(DiskTrouble, Message)>,
    position: Option<u32>,
    /// The chosen backup's, once read.
    files: Option<Vec<BackupFile>>,
    pub(super) moves: Vec<Move>,
    pub(super) target: Entity<InputState>,
    suggested: String,
    folders: Option<DefaultPaths>,
    browse: Folders,
    /// The server's; `None` until read.
    databases: Option<Vec<String>>,
    pub(super) close_connections: bool,
    /// The replaced database's name, typed to confirm.
    pub(super) confirmed: Entity<InputState>,
}

/// Only these can be restored alone; one that didn't finish, never.
fn restorable(set: &BackupSet) -> bool {
    set.kind == "Full" && !set.finished.is_empty()
}

impl Restore {
    pub(super) fn new(
        database: Option<String>,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) -> Self {
        Self {
            path: text("", "", window, cx),
            read: String::new(),
            sets: None,
            closed: None,
            position: None,
            files: None,
            moves: Vec::new(),
            target: text("", "", window, cx),
            suggested: String::new(),
            folders: None,
            browse: Folders::default(),
            databases: None,
            close_connections: false,
            confirmed: text("", "", window, cx),
            given: database,
        }
    }

    /// The name to restore as: a space before it is part of it, one after isn't.
    fn target(&self, cx: &App) -> String {
        self.target.read(cx).value().trim_end().to_owned()
    }

    /// The database the restore would replace: the one with that exact name,
    /// or else by name as most servers compare it, without case: one that is
    /// missed could be overwritten in silence.
    fn replaced(&self, cx: &App) -> Option<&String> {
        let target = self.target(cx);
        let databases = self.databases.as_ref()?;
        let named = |same: &dyn Fn(&str) -> bool| databases.iter().find(|n| same(n.trim_end()));
        named(&|name| name == target)
            .or_else(|| named(&|name| name.to_lowercase() == target.to_lowercase()))
    }

    fn chosen(&self) -> Option<&BackupSet> {
        let sets = self.sets.as_ref()?;
        sets.iter().find(|set| Some(set.position) == self.position)
    }

    fn restore(&self, cx: &App) -> scripts::Restore {
        scripts::Restore {
            target: self.target(cx),
            path: typed(&self.path, cx),
            position: self.position.unwrap_or_default(),
            moves: self
                .moves
                .iter()
                .map(|file| (file.logical.clone(), typed(&file.physical, cx)))
                .collect(),
            replace: self.replaced(cx).is_some(),
            close_connections: self.close_connections,
            no_recovery: false,
        }
    }

    /// Read which backups the file holds.
    fn read_file(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let path = typed(&runner.form.path, cx);
        if path.is_empty() {
            return;
        }
        let query = backup_sets_query(&path);
        runner.unread = None;
        runner.form.read = path.clone();
        runner.form.sets = None;
        runner.form.closed = None;
        runner.form.browse.close();
        runner.form.forget_choice();
        runner.ask_either(query, window, cx, move |this, answer, window, cx| {
            let why = match answer {
                Ok(set) => {
                    if this.form.read == path {
                        this.form.sets = Some(parse_backup_sets(&set));
                    }
                    return;
                }
                Err(why) => why,
            };
            let Some(trouble) = disk_trouble(why.number, &why.text) else {
                this.unread = Some(why.text);
                return;
            };
            if this.form.read == path {
                this.form.closed = Some((trouble, why));
                folders::ask_account(this, window, cx);
            }
        });
        runner.changed(window, cx);
    }

    fn forget_choice(&mut self) {
        self.position = None;
        self.files = None;
        self.moves.clear();
    }

    /// Choose a backup and read its files.
    fn choose(
        runner: &mut Runner<Self>,
        position: u32,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) {
        let path = runner.form.read.clone();
        let query = backup_files_query(&path, position);
        runner.unread = None;
        runner.form.forget_choice();
        runner.form.position = Some(position);
        runner.ask(query, window, cx, move |this, set, window, cx| {
            let form = &mut this.form;
            if form.read != path || form.position != Some(position) {
                return;
            }
            let files = parse_backup_files(&set);
            form.moves = files
                .iter()
                .map(|file| Move {
                    logical: file.logical.clone(),
                    physical: text("", "", window, cx),
                    suggested: String::new(),
                })
                .collect();
            form.files = Some(files);
        });
    }

    fn render_sets(&self, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        let sets = self.sets.as_ref().filter(|_| self.is_read(cx))?;
        let offered: Vec<_> = sets
            .iter()
            .filter(|set| restorable(set))
            .map(|set| {
                let text = format!(
                    "{} · {} · {} · {}",
                    set.position,
                    set.database,
                    t("Full"),
                    set.finished
                );
                (set.position, text.into())
            })
            .collect();
        let others = offered.len() < sets.len();
        let none = offered.is_empty();
        let picker = pick(
            "database-form-set".into(),
            t("Choose a backup"),
            self.position.as_ref(),
            offered,
            cx,
            |this: &mut Runner<Self>, position, window, cx| {
                Self::choose(this, position, window, cx);
            },
        );
        Some(
            labelled(t("Backup in the file"), div())
                .when(none, |column| {
                    column.child(line(
                        t("The file has no complete full backup to restore."),
                        ui::warning(),
                    ))
                })
                .when(!none, |column| {
                    column.child(
                        picker,
                    )
                })
                .when(others, |column| {
                    column.child(line(
                        t("The file has other backups that aren't offered: a differential or log one only adds to a full one restored just before, and one that didn't finish can't be used."),
                        ui::muted(),
                    ))
                }),
        )
    }

    /// Whether what was read is from the path that is typed now.
    fn is_read(&self, cx: &App) -> bool {
        !self.read.is_empty() && typed(&self.path, cx) == self.read
    }
}

impl Browses for Restore {
    const SAYS: Says = folders::BACKUPS;

    fn folders(&self) -> &Folders {
        &self.browse
    }

    fn folders_mut(&mut self) -> &mut Folders {
        &mut self.browse
    }

    fn path(&self) -> &Entity<InputState> {
        &self.path
    }

    fn query(folder: &str) -> String {
        run::backup_files_query(folder)
    }

    fn start(&self, cx: &App) -> String {
        match folder_of(&typed(&self.path, cx)) {
            folder if folder.is_empty() => self.browse.home(),
            folder => folder,
        }
    }

    fn take_file(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        Self::read_file(runner, window, cx);
    }
}

impl Page for Restore {
    const MEASURED: bool = true;

    fn title(&self) -> String {
        match &self.given {
            Some(name) => t("Restore “{name}”").replace("{name}", name),
            None => t("Restore a database").into(),
        }
    }

    fn database(&self, cx: &App) -> Option<String> {
        Some(self.target(cx))
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.ask(default_paths_query(), window, cx, |this, set, _, _| {
            let folders = parse_default_paths(&set);
            this.form.browse.home.clone_from(&folders.backup);
            this.form.folders = Some(folders);
        });
        runner.ask(databases_query(), window, cx, |this, set, _, _| {
            this.form.databases = Some(parse_names(&set));
        });
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let name = (self.given.clone())
            .or_else(|| self.chosen().map(|set| set.database.clone()))
            .unwrap_or_default();
        suggest(&self.target, &mut self.suggested, name, window, cx);
        let (Some(files), Some(folders)) = (&self.files, &self.folders) else {
            return;
        };
        let target = self.target(cx);
        let paths = move_files(files, &target, &folders.data, &folders.log);
        for (file, (_, path)) in self.moves.iter_mut().zip(paths) {
            suggest(&file.physical, &mut file.suggested, path, window, cx);
        }
    }

    fn script(&self, _: Secret, cx: &App) -> Result<String, String> {
        if typed(&self.path, cx).is_empty() {
            return Err(explain(Missing::Path));
        }
        if !self.is_read(cx) {
            return Err(t("Read the file to choose one of its backups.").into());
        }
        if self.closed.is_some() {
            // The form shows why.
            return Err(String::new());
        }
        if self.sets.is_none() {
            return Err(t("Reading the file…").into());
        }
        if self.position.is_none() {
            return Err(explain(Missing::Position));
        }
        if self.files.as_ref().is_none_or(Vec::is_empty) {
            return Err(t("Reading the backup's files…").into());
        }
        if self.databases.is_none() {
            return Err(t("Reading the server's databases…").into());
        }
        let script = self.restore(cx).script().map_err(explain)?;
        if let Some(name) = self.replaced(cx)
            && self.confirmed.read(cx).value() != *name
        {
            let text = t("Type “{name}” to confirm that it is replaced.");
            return Err(text.replace("{name}", name));
        }
        Ok(script)
    }

    fn after_cancel(&self, cx: &App) -> Option<String> {
        self.restore(cx).after_cancel()
    }

    fn if_stopped(&self, cx: &App) -> String {
        t("Stopped halfway, “{name}” may stay in the “restoring” state: nobody can use it until another restore finishes or it is deleted.")
            .replace("{name}", &self.target(cx))
    }

    fn done(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        // The database exists now: running again would replace it.
        runner.form.databases = None;
        let confirmed = runner.form.confirmed.clone();
        confirmed.update(cx, |input, cx| input.set_value("", window, cx));
        runner.ask(databases_query(), window, cx, |this, set, _, _| {
            this.form.databases = Some(parse_names(&set));
        });
    }

    fn ran(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        folders::ran(runner, window, cx);
    }

    fn told(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        folders::told(runner, &typed(&runner.form.path, cx))
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let (form, busy) = (&runner.form, runner.is_running());
        let read = Button::new("database-form-read")
            .debug_selector(|| "database-form-read".into())
            .outline()
            .small()
            .label(t("Read the file"))
            .disabled(busy || typed(&form.path, cx).is_empty())
            .on_click(cx.listener(|this, _, window, cx| Self::read_file(this, window, cx)));
        let closed = form.closed.as_ref();
        let closed = closed.filter(|_| form.is_read(cx) && !form.browse.is_open());
        let closed = closed.map(|(trouble, why)| {
            folders::trouble_card(*trouble, &form.read, &form.browse, Some(why))
        });
        let replaced = form.replaced(cx).cloned();
        let moves = form.moves.iter().enumerate().map(|(at, file)| {
            h_flex()
                .gap_2()
                .child(
                    line(file.logical.clone(), ui::muted())
                        .w(rems(140. / 16.))
                        .flex_none()
                        .truncate(),
                )
                .child(
                    ui::field()
                        .debug_selector(move || format!("move-{at}"))
                        .flex_1()
                        .min_w_0()
                        .child(
                            Input::new(&file.physical)
                                .appearance(false)
                                .small()
                                .disabled(busy),
                        ),
                )
        });
        v_flex()
            .gap_3()
            .child(
                field("Backup file", &form.path, busy)
                    .child(line(
                        t("The path is on the server's disk, not on this computer."),
                        ui::muted(),
                    ))
                    .child(line(t(folders::SHARED), ui::muted()))
                    .child(h_flex().gap_2().child(read).child(folders::button(busy, cx))),
            )
            .children(folders::render(runner, cx))
            .children(closed)
            .children(form.render_sets(cx))
            .child(field("Restore as", &form.target, busy))
            .when(!form.moves.is_empty(), |fields| {
                fields.child(
                    v_flex()
                        .gap_1()
                        .child(line(t("Where its files go, on the server"), ui::muted()))
                        .children(moves),
                )
            })
            .children(replaced.map(|name| {
                ui::card()
                    .p_3()
                    .gap_2()
                    .border_color(ui::danger().opacity(0.35))
                    .child(line(
                        t("“{name}” already exists: the restore deletes everything it holds now and puts the backup in its place. There is no undo.")
                            .replace("{name}", &name),
                        ui::danger(),
                    ))
                    .child(check(
                        "database-form-close-connections",
                        t("Close its connections first: whoever is using it is cut off"),
                        form.close_connections,
                        cx,
                        |form: &mut Self, on| form.close_connections = on,
                    ))
                    .child(field("Type the database's name to confirm", &form.confirmed, busy))
            }))
    }
}
