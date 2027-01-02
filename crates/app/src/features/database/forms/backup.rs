use gentle_core::sql::anonymize::run;
use gentle_core::sql::scripts::{
    self, BackupKind, DefaultPaths, Secret, backup_path, can_compress, default_paths_query,
    folder_of, in_folder, parse_default_paths,
};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::fields::{check, choice, field, labelled, line, suggest, text, typed};
use super::folders::{self, Browses, Folders, Says};
use super::runner::{Page, Runner, explain};
use crate::shared::i18n::t;
use crate::shared::ui;

const KINDS: [BackupKind; 3] = [BackupKind::Full, BackupKind::Differential, BackupKind::Log];

pub(super) struct Backup {
    database: String,
    kind: BackupKind,
    pub(super) path: Entity<InputState>,
    suggested: String,
    /// `None` until the server says.
    folders: Option<DefaultPaths>,
    browse: Folders,
    copy_only: bool,
    compression: bool,
    /// The edition of the server can.
    can_compress: bool,
}

impl Backup {
    pub(super) fn new(
        database: String,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) -> Self {
        Self {
            database,
            kind: BackupKind::Full,
            path: text("", "", window, cx),
            suggested: String::new(),
            folders: None,
            browse: Folders::default(),
            copy_only: false,
            compression: false,
            can_compress: true,
        }
    }

    pub(super) fn of(self, kind: BackupKind) -> Self {
        Self { kind, ..self }
    }
}

impl Browses for Backup {
    const SAYS: Says = folders::BACKUPS;
    const TAKES_FOLDERS: bool = true;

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
        runner.changed(window, cx);
    }

    /// With the name it has, which goes on following the kind unless it was
    /// typed.
    fn take_folder(
        runner: &mut Runner<Self>,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) {
        let form = &mut runner.form;
        let path = typed(&form.path, cx);
        if let Some(folders) = form.folders.as_mut().filter(|_| path == form.suggested) {
            folders.backup = folder;
            return;
        }
        let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
        let path = in_folder(&folder, name);
        let input = form.path.clone();
        input.update(cx, |input, cx| input.set_value(path, window, cx));
    }
}

impl Page for Backup {
    const MEASURED: bool = true;

    fn title(&self) -> String {
        t("Back up “{name}”").replace("{name}", &self.database)
    }

    fn database(&self, _: &App) -> Option<String> {
        Some(self.database.clone())
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        runner.form.can_compress = runner.version().is_none_or(can_compress);
        runner.ask(default_paths_query(), window, cx, |this, set, _, _| {
            let folders = parse_default_paths(&set);
            this.form.browse.home.clone_from(&folders.backup);
            this.form.folders = Some(folders);
        });
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        if let Some(folders) = &self.folders {
            let path = backup_path(folders, &self.database, self.kind);
            suggest(&self.path, &mut self.suggested, path, window, cx);
        }
    }

    fn script(&self, _: Secret, cx: &App) -> Result<String, String> {
        scripts::Backup {
            database: self.database.clone(),
            path: typed(&self.path, cx),
            copy_only: self.copy_only,
            compression: self.compression && self.can_compress,
            kind: self.kind,
        }
        .script()
        .map_err(explain)
    }

    fn ran(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        folders::ran(runner, window, cx);
    }

    fn told(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Option<Div> {
        folders::told(runner, &typed(&runner.form.path, cx))
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let (form, busy) = (&runner.form, runner.is_running());
        let kind = choice(
            "database-form-kind",
            &[t("Full"), t("Differential"), t("Log")],
            KINDS.iter().position(|kind| *kind == form.kind),
            cx,
            |form: &mut Self, at| form.kind = KINDS[at],
        );
        v_flex()
            .gap_3()
            .child(labelled(t("Kind"), kind))
            .child(
                field("File", &form.path, busy).child(line(
                    t("The path is on the server's disk, not on this computer. A file that already exists keeps its backups and gets one more."),
                    ui::muted(),
                ))
                .child(line(t(folders::SHARED), ui::muted()))
                .child(h_flex().child(folders::button(busy, cx))),
            )
            .children(folders::render(runner, cx))
            // The server refuses it on a differential one.
            .when(form.kind != BackupKind::Differential, |fields| {
                fields.child(check(
                    "database-form-copy-only",
                    t("Copy only: the scheduled backups go on as if it hadn't been made"),
                    form.copy_only,
                    cx,
                    |form: &mut Self, on| form.copy_only = on,
                ))
            })
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .debug_selector(|| "database-form-compress".into())
                            .self_start()
                            .child(
                                check(
                                    "database-form-compression",
                                    t("Compress it"),
                                    form.compression && form.can_compress,
                                    cx,
                                    |form: &mut Self, on| form.compression = on,
                                )
                                .disabled(!form.can_compress),
                            ),
                    )
                    .when(!form.can_compress, |option| {
                        let text = "This server's edition of SQL Server can't make compressed backups. It can restore them.";
                        option.child(
                            line(t(text), ui::muted())
                                .debug_selector(|| "database-form-cannot-compress".into()),
                        )
                    }),
            )
    }
}
