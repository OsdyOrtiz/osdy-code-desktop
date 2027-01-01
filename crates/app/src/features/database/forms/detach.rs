//! Taking a database out of the server, which leaves its files.

use gentle_core::sql::scripts::{self, Secret, database_files_query, parse_names};
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::fields::line;
use super::runner::{Page, Runner, explain};
use super::state::{Using, ask_who, who};
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) struct Detach {
    database: String,
    /// Nobody can be using it: there is no one to ask about, nor to cut off.
    offline: bool,
    close: bool,
    /// `None` until the server says, as `files`.
    using: Option<Using>,
    /// The paths on the server; none if this login can't see them.
    files: Option<Vec<String>>,
}

impl Detach {
    pub(super) fn new(database: String, offline: bool) -> Self {
        Self {
            database,
            offline,
            close: false,
            using: None,
            files: None,
        }
    }

    fn what(&self) -> scripts::Detach {
        scripts::Detach {
            database: self.database.clone(),
            offline: self.offline,
            close_connections: self.close,
        }
    }

    /// Nothing until they are read: that is what the form says it waits for.
    fn render_files(&self) -> Option<Div> {
        let files = self.files.as_ref()?;
        if files.is_empty() {
            let text = "This login can't see where its files are. Find out before detaching it: without them it can't be attached again.";
            let warning = line(t(text), ui::warning());
            return Some(warning.debug_selector(|| "database-form-no-files".into()));
        }
        let all = files.join("\n");
        let copy = Button::new("database-form-copy-files")
            .debug_selector(|| "database-form-copy-files".into())
            .outline()
            .xsmall()
            .label(t("Copy"))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(all.clone()));
            });
        let files = files.iter().enumerate().map(|(at, file)| {
            line(format!("• {file}"), ui::fg())
                .debug_selector(move || format!("database-form-file-{at}"))
        });
        Some(
            v_flex()
                .gap_1()
                .child(line(
                    t("Its files, on the server. Write down where they are:"),
                    ui::muted(),
                ))
                .children(files)
                .child(h_flex().child(copy)),
        )
    }
}

impl Page for Detach {
    const REOPENS_FAILED: bool = true;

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
        if runner.form.offline {
            return;
        }
        ask_who(runner, &database, window, cx, |form, using| {
            form.using = Some(using);
        });
    }

    fn script(&self, _: Secret, _: &App) -> Result<String, String> {
        if self.files.is_none() {
            // Once detached, the server can't tell them.
            return Err(t("Reading where its files are…").into());
        }
        self.what().script().map_err(explain)
    }

    fn draft(&self) -> String {
        self.what().script().unwrap_or_default()
    }

    fn after_cancel(&self, _: &App) -> Option<String> {
        self.what().after_cancel()
    }

    fn still_closed(&self) -> String {
        t("“{name}” couldn't be opened to everyone again and may still be in SINGLE_USER: only one connection can use it, maybe someone else's already. Run this on the server to open it:")
            .replace("{name}", &self.database)
    }

    fn done(runner: &mut Runner<Self>, _: &mut Window, _: &mut Context<Runner<Self>>) {
        // What an earlier try left closed isn't there any more.
        runner.closed = None;
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let form = &runner.form;
        v_flex()
            .gap_3()
            .child(line(
                t("The database disappears from the server. Its files aren't deleted: to use it again, it has to be attached with them."),
                ui::fg(),
            ))
            .children(form.render_files())
            .when(!form.offline, |fields| {
                fields.children(who(
                    form.using.as_ref(),
                    form.close,
                    "While someone is using it the script fails after about 20 seconds and changes nothing.",
                    cx,
                    |form, on| form.close = on,
                ))
            })
    }
}
