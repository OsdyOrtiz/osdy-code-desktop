//! Taking a database out of the server, which leaves its files.

use gentle_core::sql::scripts::{self, Secret, database_files_query, parse_names};
use gpui_kit::component::v_flex;
use gpui_kit::*;

use super::fields::line;
use super::runner::{Page, Runner, explain};
use super::state::{Using, ask_who, who};
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) struct Detach {
    database: String,
    close: bool,
    /// `None` until the server says, as `files`.
    using: Option<Using>,
    /// The paths on the server; none if this login can't see them.
    files: Option<Vec<String>>,
}

impl Detach {
    pub(super) fn new(database: String) -> Self {
        Self {
            database,
            close: false,
            using: None,
            files: None,
        }
    }

    fn what(&self) -> scripts::Detach {
        scripts::Detach {
            database: self.database.clone(),
            close_connections: self.close,
        }
    }

    fn render_files(&self) -> Div {
        let Some(files) = &self.files else {
            return line(t("Reading where its files are…"), ui::muted());
        };
        if files.is_empty() {
            let text = "This login can't see where its files are. Find out before detaching it: without them it can't be attached again.";
            return line(t(text), ui::warning()).debug_selector(|| "database-form-no-files".into());
        }
        let files = files.iter().enumerate().map(|(at, file)| {
            line(format!("• {file}"), ui::fg())
                .debug_selector(move || format!("database-form-file-{at}"))
        });
        v_flex()
            .gap_1()
            .child(line(
                t("Its files, on the server. Write down where they are:"),
                ui::muted(),
            ))
            .children(files)
    }
}

impl Page for Detach {
    fn title(&self) -> String {
        t("Detach “{name}”").replace("{name}", &self.database)
    }

    fn database(&self, _: &App) -> Option<String> {
        Some(self.database.clone())
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let database = runner.form.database.clone();
        let files = database_files_query(&database);
        runner.ask(files, window, cx, |this, set, _, _| {
            this.form.files = Some(parse_names(&set));
        });
        ask_who(runner, &database, window, cx, |form, using| {
            form.using = Some(using);
        });
    }

    fn script(&self, _: Secret, _: &App) -> Result<String, String> {
        self.what().script().map_err(explain)
    }

    fn after_cancel(&self, _: &App) -> Option<String> {
        self.what().after_cancel()
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let form = &runner.form;
        v_flex()
            .gap_3()
            .child(line(
                t("The database disappears from the server. Its files aren't deleted: to use it again, it has to be attached with them."),
                ui::fg(),
            ))
            .child(form.render_files())
            .children(who(form.using.as_ref(), form.close, cx, |form, on| {
                form.close = on;
            }))
    }
}
