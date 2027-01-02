//! Taking a database out of the server, which leaves its files unless they are
//! deleted with it.

use std::path::PathBuf;
use std::rc::Rc;

use gentle_core::sql::connection::Connection;
use gentle_core::sql::library::Outcome;
use gentle_core::sql::scripts::{
    self, DatabaseFile, Secret, Seen, database_files_query, parse_database_files, parse_seen,
    seen_query,
};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::store::{self, Detached};
use super::fields::{check, field, line, text};
use super::runner::{Ended, Page, Runner, explain};
use super::state::{Using, ask_who, who};
use crate::features::usage::now_ms;
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) struct Detach {
    database: String,
    /// Nobody can be using it: there is no one to ask about, nor to cut off.
    offline: bool,
    close: bool,
    /// Its files too, for good: with its name typed.
    delete: bool,
    confirmed: Entity<InputState>,
    /// Which one it is, for deleting only that one.
    seen: Option<Seen>,
    /// `None` until the server says, as `files`.
    using: Option<Using>,
    /// On the server; none if this login can't see them.
    files: Option<Vec<DatabaseFile>>,
    /// It isn't on the server any more: there is nothing left to run.
    done: bool,
    /// Where to remember them, and through which connection.
    keep: Option<(PathBuf, Connection)>,
}

impl Detach {
    pub(super) fn new(
        database: String,
        offline: bool,
        keep: Option<(PathBuf, Connection)>,
        window: &mut Window,
        cx: &mut Context<Runner<Self>>,
    ) -> Self {
        Self {
            database,
            offline,
            close: false,
            delete: false,
            confirmed: text("", "", window, cx),
            seen: None,
            using: None,
            files: None,
            done: false,
            keep,
        }
    }

    fn what(&self) -> scripts::Detach {
        scripts::Detach {
            database: self.database.clone(),
            offline: self.offline,
            close_connections: self.close,
            delete: self.seen.clone().filter(|_| self.delete),
        }
    }

    /// Nothing until they are read: that is what the form says it waits for.
    fn render_files(&self) -> Option<Div> {
        let files = self.files.as_ref()?;
        if files.is_empty() {
            let text = match self.delete {
                true => {
                    "This login can't see where its files are. The server deletes them all the same."
                }
                false => {
                    "This login can't see where its files are. Find out before detaching it: without them it can't be attached again."
                }
            };
            let warning = line(t(text), ui::warning());
            return Some(warning.debug_selector(|| "database-form-no-files".into()));
        }
        let paths = || files.iter().map(|file| file.path.as_str());
        let all = paths().collect::<Vec<_>>().join("\n");
        let copy = Button::new("database-form-copy-files")
            .debug_selector(|| "database-form-copy-files".into())
            .outline()
            .xsmall()
            .label(t("Copy"))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(all.clone()));
            });
        let files = paths().enumerate().map(|(at, file)| {
            line(format!("• {file}"), ui::fg())
                .debug_selector(move || format!("database-form-file-{at}"))
        });
        Some(
            v_flex()
                .gap_1()
                .child(line(
                    t(match (self.delete, self.done) {
                        (false, _) => "Its files, on the server. Write down where they are:",
                        (true, false) => "Its files, which the server deletes from its disk:",
                        (true, true) => "The files it had, which the server deleted:",
                    }),
                    ui::muted(),
                ))
                .children(files)
                .child(h_flex().child(copy)),
        )
    }
}

/// What to say if nobody could open it again.
pub(super) fn still_closed(database: &str) -> String {
    t("“{name}” couldn't be opened to everyone again and may still be in SINGLE_USER: only one connection can use it, maybe someone else's already. Run this on the server to open it:")
        .replace("{name}", database)
}

/// The choice of deleting its files, and what it asks for.
fn render_delete(runner: &Runner<Detach>, cx: &mut Context<Runner<Detach>>) -> Div {
    let form = &runner.form;
    if form.offline {
        let text = "To delete its files too, bring it online first: offline, the server would take it out and leave them on the disk.";
        return line(t(text), ui::muted()).debug_selector(|| "database-form-delete-offline".into());
    }
    let (busy, confirmed) = (runner.is_running(), form.confirmed.clone());
    let check = check(
        "database-form-delete",
        t("Delete it, with its files on the server's disk"),
        form.delete,
        cx,
        |form: &mut Detach, on| form.delete = on,
    )
    .disabled(busy);
    let check = div()
        .debug_selector(|| "database-form-delete-box".into())
        .self_start()
        .child(check);
    v_flex().gap_1().child(check).when(form.delete, |fields| {
        let text = "There is no undo: without a backup, what it has is lost.";
        fields.child(line(t(text), ui::danger())).child(field(
            "Type the database's name to confirm",
            &confirmed,
            busy,
        ))
    })
}

impl Page for Detach {
    const REOPENS_FAILED: bool = true;

    fn title(&self) -> String {
        t(match self.delete {
            true => "Delete “{name}” and its files",
            false => "Detach “{name}”",
        })
        .replace("{name}", &self.database)
    }

    /// The name is typed each time the choice is made.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        if !self.delete && !self.confirmed.read(cx).value().is_empty() {
            (self.confirmed).update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn database(&self, _: &App) -> Option<String> {
        Some(self.database.clone())
    }

    fn load(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let database = runner.form.database.clone();
        let files = database_files_query(&database);
        runner.ask(files, window, cx, |this, set, _, _| {
            this.form.files = Some(parse_database_files(&set));
        });
        if runner.form.offline {
            return;
        }
        runner.ask(seen_query(&database), window, cx, |this, set, _, _| {
            this.form.seen = parse_seen(&set);
        });
        ask_who(runner, &database, window, cx, |form, using| {
            form.using = Some(using);
        });
    }

    fn script(&self, _: Secret, cx: &App) -> Result<String, String> {
        if self.done {
            // The status says it; `draft` is what ran.
            return Err(String::new());
        }
        if self.files.is_none() {
            // Once detached, the server can't tell them.
            return Err(t("Reading where its files are…").into());
        }
        if self.delete && self.seen.is_none() {
            return Err(t("Finding out which database it is…").into());
        }
        if self.delete && self.confirmed.read(cx).value() != *self.database {
            let text = t("Type “{name}” to confirm that it is deleted.");
            return Err(text.replace("{name}", &self.database));
        }
        self.what().script().map_err(explain)
    }

    /// However it ended, another try is another decision.
    fn ran(runner: &mut Runner<Self>, window: &mut Window, cx: &mut Context<Runner<Self>>) {
        let confirmed = runner.form.confirmed.clone();
        confirmed.update(cx, |input, cx| input.set_value("", window, cx));
    }

    fn draft(&self) -> String {
        if self.delete && self.seen.is_none() {
            // Not the one that only detaches it.
            return String::new();
        }
        self.what().script().unwrap_or_default()
    }

    fn after_cancel(&self, _: &App) -> Option<String> {
        self.what().after_cancel()
    }

    fn still_closed(&self) -> String {
        still_closed(&self.database)
    }

    /// Where its files are is remembered, for attaching it again.
    fn ended(&self) -> Option<Ended> {
        if self.delete {
            return None;
        }
        let (file, connection) = self.keep.clone()?;
        let files = self.files.clone().filter(|files| !files.is_empty())?;
        let database = self.database.clone();
        Some(Rc::new(move |how, _, _, _| {
            if !matches!(how, Outcome::Done { .. }) {
                return;
            }
            let detached = Detached {
                connection: connection.id.clone(),
                server: connection.server.clone(),
                database: database.clone(),
                files: files.clone(),
                at: now_ms(),
            };
            // The form still shows them if they can't be saved.
            let _ = store::keep_detached(&file, detached);
        }))
    }

    fn done(runner: &mut Runner<Self>, _: &mut Window, _: &mut Context<Runner<Self>>) {
        // What an earlier try left closed isn't there any more.
        runner.closed = None;
        runner.form.done = true;
    }

    fn fields(runner: &Runner<Self>, cx: &mut Context<Runner<Self>>) -> Div {
        let form = &runner.form;
        v_flex()
            .gap_3()
            .child(line(
                t(match form.delete {
                    true => "The database disappears from the server, and its files from the server's disk.",
                    false => "The database disappears from the server. Its files aren't deleted: to use it again, it has to be attached with them.",
                }),
                ui::fg(),
            ))
            .children(form.render_files())
            .when(!form.offline && !form.done, |fields| {
                fields.children(who(
                    form.using.as_ref(),
                    form.close,
                    match form.delete {
                        true => "While someone is using it the script fails and changes nothing.",
                        false => "While someone is using it the script fails after about 20 seconds and changes nothing.",
                    },
                    cx,
                    |form, on| form.close = on,
                ))
            })
            .when(!form.done, |fields| fields.child(render_delete(runner, cx)))
    }
}
