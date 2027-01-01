use gentle_core::sql::scripts::{
    self, BackupKind, DefaultPaths, Secret, backup_path, can_compress, default_paths_query,
    parse_default_paths,
};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Disableable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::fields::{check, choice, field, labelled, line, suggest, text, typed};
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
            copy_only: false,
            compression: false,
            can_compress: true,
        }
    }

    pub(super) fn of_log(mut self) -> Self {
        self.kind = BackupKind::Log;
        self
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
            this.form.folders = Some(parse_default_paths(&set));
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
                )),
            )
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
