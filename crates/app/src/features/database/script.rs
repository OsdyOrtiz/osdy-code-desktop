//! A query's script: its editor, the `.sql` file it is saved in and running
//! it, with the question before a dangerous one.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use gentle_core::preview;
use gentle_core::sql::batches::split;
use gentle_core::sql::guard::{self, Danger, Finding};
use gentle_core::sql::scripts::{COMMIT, ROLLBACK};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{EditorState, InputEvent, Position, Rope, RopeExt as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

use super::completion;
use super::driver::{OnError, Plans};
use super::forms::confirm;
use super::library::Sent;
use super::plan::Planning;
use super::query::{LOST_CHANGES, Run};
use super::results::{Ran, Tab};
use super::view::{DatabaseView, Link, RunScript, SaveScript, ViewEvent, warn};
use crate::features::files::atomic_write;
use crate::shared::i18n::{Message, t};
use crate::shared::sql_colors;
use crate::shared::ui;

/// How a file's text is stored. SSMS writes UTF-16 with a mark; a file is
/// saved back as it was.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Encoding {
    #[default]
    Utf8,
    /// With the byte order mark.
    Utf8Marked,
    Utf16Le,
    Utf16Be,
}

/// `None` when the bytes are neither UTF-8 nor UTF-16 with its mark.
pub(super) fn decode(bytes: &[u8]) -> Option<(String, Encoding)> {
    let utf16 = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, odd) = bytes.as_chunks::<2>();
        if !odd.is_empty() {
            return None;
        }
        char::decode_utf16(pairs.iter().copied().map(unit))
            .collect::<Result<String, _>>()
            .ok()
    };
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return Some((utf16(rest, u16::from_le_bytes)?, Encoding::Utf16Le));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return Some((utf16(rest, u16::from_be_bytes)?, Encoding::Utf16Be));
    }
    let (rest, encoding) = match bytes.strip_prefix(b"\xEF\xBB\xBF") {
        Some(rest) => (rest, Encoding::Utf8Marked),
        None => (bytes, Encoding::Utf8),
    };
    // A NUL is UTF-16 without its mark, or not text at all.
    if rest.contains(&0) {
        return None;
    }
    Some((String::from_utf8(rest.to_vec()).ok()?, encoding))
}

pub(super) fn encode(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Marked => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
        Encoding::Utf16Le => [0xFEFF]
            .into_iter()
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect(),
        Encoding::Utf16Be => [0xFEFF]
            .into_iter()
            .chain(text.encode_utf16())
            .flat_map(u16::to_be_bytes)
            .collect(),
    }
}

fn read(path: &Path) -> Result<(String, Encoding), String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > preview::FILE.hard {
        return Err(t("it is too large for the editor").into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    decode(&bytes).ok_or_else(|| t("it isn't UTF-8 or UTF-16 text").into())
}

pub(super) struct Script {
    pub(super) editor: Entity<EditorState>,
    /// The text last opened or saved.
    saved: Rope,
    pub(super) file: Option<PathBuf>,
    encoding: Encoding,
    /// The text differs from `saved`; without a file, blank text loses
    /// nothing.
    pub(super) unsaved: bool,
    /// Asking where to save, or writing.
    saving: bool,
    _changes: Subscription,
}

impl Script {
    /// Of the query `id`.
    pub(super) fn new(
        id: usize,
        text: String,
        file: Option<PathBuf>,
        encoding: Encoding,
        window: &mut Window,
        cx: &mut Context<DatabaseView>,
    ) -> Self {
        let colors = preview::colors(text.len() as u64);
        let editor = cx.new(|cx| {
            let state = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false);
            let mut state = state.default_value(text);
            if colors {
                state = state.language("sql");
                sql_colors::follow(&mut state, cx);
            }
            state
        });
        completion::attach(&editor, id, window, cx);
        Self {
            saved: editor.read(cx).text().clone(),
            file,
            encoding,
            unsaved: false,
            saving: false,
            _changes: cx.subscribe(&editor, move |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(query) = this.query_by_id(id)
                {
                    query.script.refresh_unsaved(cx);
                    cx.notify();
                }
            }),
            editor,
        }
    }

    pub(super) fn is_blank(&self, cx: &App) -> bool {
        blank(self.editor.read(cx).text())
    }

    fn refresh_unsaved(&mut self, cx: &App) {
        let text = self.editor.read(cx).text();
        self.unsaved = *text != self.saved && (self.file.is_some() || !blank(text));
    }

    /// The selection when there is one, else everything, and the editor's
    /// line it starts at.
    pub(super) fn to_run(&self, cx: &App) -> (String, usize) {
        let editor = self.editor.read(cx);
        let range = editor.selected_range();
        if range.is_empty() {
            return (editor.text().to_string(), 0);
        }
        let line = editor.text().offset_to_position(range.start).line;
        (editor.selected_value().to_string(), line as usize)
    }
}

fn blank(text: &Rope) -> bool {
    text.chunks().all(|chunk| chunk.trim().is_empty())
}

/// What a finding means, with its line counted from 1 in the editor.
pub(super) fn describe(finding: &Finding, first: usize) -> String {
    let line = (first + finding.line + 1).to_string();
    let text = match &finding.danger {
        Danger::Drop(kind) => {
            t("Line {line}: DROP {kind} deletes it for good").replace("{kind}", kind)
        }
        Danger::Truncate => t("Line {line}: TRUNCATE TABLE deletes every row").into(),
        Danger::DeleteAll => t("Line {line}: DELETE without WHERE deletes every row").into(),
        Danger::UpdateAll => t("Line {line}: UPDATE without WHERE changes every row").into(),
        Danger::Unavailable => {
            t("Line {line}: the database stops being available to others, or cuts them off").into()
        }
        Danger::EndsLogBackups => {
            t("Line {line}: in SIMPLE recovery the log isn't backed up, and the database can't be restored to a moment in time").into()
        }
        Danger::Restore => t("Line {line}: RESTORE replaces what the database holds now").into(),
    };
    text.replace("{line}", &line)
}

/// The question lists this many findings and counts the rest.
const LISTED: usize = 8;

impl DatabaseView {
    pub(super) fn run_script(
        &mut self,
        _: &RunScript,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_script(None, window, cx);
    }

    /// Run the script, and with `plans` see how the server does it. The
    /// estimated ones run nothing, so there is nothing to ask.
    pub(super) fn start_script(
        &mut self,
        plans: Option<Plans>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.query();
        // Behind a diagram nobody would see what runs.
        if query.run.is_some() || self.shown_page.is_some() {
            return;
        }
        // Nor a plan, behind the connections.
        if plans.is_some() && self.picking {
            return;
        }
        let (Link::On { connection, .. }, Some(_)) = (&self.link, query.driver()) else {
            let note = Notification::info(t("Connect to a server to run the script."));
            return window.push_notification(note, cx);
        };
        let id = query.id;
        let (sql, first) = query.script.to_run(cx);
        if split(&sql).is_empty() {
            return;
        }
        if plans == Some(Plans::Estimated) {
            return self.send(id, sql, first, plans, cx);
        }
        let findings = guard::findings(&sql);
        let writes = connection.production && guard::writes(&sql);
        let loses = query.results.changes(cx) > 0;
        if findings.is_empty() && !writes && !loses {
            self.send(id, sql, first, plans, cx);
        } else {
            let mut lines = Vec::new();
            if loses {
                lines.push(t(LOST_CHANGES).to_owned());
            }
            if writes {
                lines.push(
                    t("This connection is marked as production, and the script doesn't only read.")
                        .to_owned(),
                );
            }
            self.show_changes(cx);
            self.ask_to_run(id, (sql, first, plans), &findings, lines, window, cx);
        }
    }

    pub(super) fn send(
        &mut self,
        id: usize,
        sql: String,
        first: usize,
        plans: Option<Plans>,
        cx: &mut Context<Self>,
    ) {
        let Link::On { connection, .. } = &self.link else {
            return;
        };
        let Some(query) = self.queries.iter_mut().find(|query| query.id == id) else {
            return;
        };
        let Some(driver) = query.driver().filter(|_| query.run.is_none()) else {
            return;
        };
        match plans {
            Some(plans) => driver.run_with_plans(split(&sql), plans),
            None => driver.run(split(&sql), OnError::Continue),
        }
        match plans {
            Some(_) => query.plan.start(&sql, first, query.database.as_deref()),
            None => query.plan = Planning::default(),
        }
        query.results_hidden = false;
        let estimate = plans == Some(Plans::Estimated);
        if !estimate {
            query.results.start(Ran::new(&sql, connection));
        }
        if plans.is_some() {
            query.results.tab = Tab::Plan;
        }
        let sent = Sent::now(sql, connection, query.database.as_deref());
        query.run = Some(Run {
            started: Instant::now(),
            sent: (!estimate).then_some(sent),
            first,
            stopping: false,
            plans,
        });
        cx.emit(ViewEvent::Changed);
        cx.notify();
    }

    /// Where a script of the query would run now, in words, and on which of its
    /// connections: a transaction doesn't pass to the next one. `None` while it
    /// can't run, or is on its way to another database.
    fn place(&self, id: usize) -> Option<(String, Rc<()>)> {
        let query = self.queries.iter().find(|query| query.id == id)?;
        let (Link::On { connection, .. }, true) = (&self.link, query.is_ready()) else {
            return None;
        };
        let database = query.database.as_deref().unwrap_or_default();
        let place = t("Server {server}, database {database}.")
            .replace("{server}", &connection.server)
            .replace("{database}", database);
        Some((place, query.link.as_ref()?.session.clone()))
    }

    /// Commit or undo the shown query's open transaction, on its connection. The
    /// server says whether one is still open after: a transaction can be inside
    /// another.
    pub(super) fn end_transaction(
        &mut self,
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.query().id;
        let Some((place, session)) = self.place(id) else {
            return;
        };
        let production = matches!(&self.link, Link::On { connection, .. } if connection.production);
        let (title, why, yes) = match (commit, production) {
            (true, false) => return self.run_quietly(id, COMMIT, cx),
            (true, true) => (
                "Commit the transaction?",
                "This connection is marked as production, and its changes stay for good.",
                "Commit changes",
            ),
            (false, _) => (
                "Undo the transaction?",
                "Everything done in it is lost.",
                "Undo changes",
            ),
        };
        let this = cx.weak_entity();
        confirm(
            t(title),
            vec![place, t(why).into()],
            t(yes),
            move |window, cx| {
                let _ = this.update(cx, |this, cx| {
                    // The yes was for the transaction of that connection.
                    let now = this.place(id);
                    let same = now.is_some_and(|(_, on)| Rc::ptr_eq(&on, &session));
                    let open = this.query_by_id(id).is_some_and(|query| query.open_transaction);
                    if same && open {
                        this.run_quietly(id, if commit { COMMIT } else { ROLLBACK }, cx);
                    } else {
                        let text = "Nothing was done: that transaction isn't open any more, or its query is running.";
                        warn(t(text).into(), window, cx);
                    }
                });
            },
            window,
            cx,
        );
    }

    /// Enter and Esc cancel: only the danger button runs it.
    fn ask_to_run(
        &mut self,
        id: usize,
        (sql, first, plans): (String, usize, Option<Plans>),
        findings: &[Finding],
        mut lines: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((place, session)) = self.place(id) else {
            return;
        };
        lines.extend(findings.iter().take(LISTED).map(|f| describe(f, first)));
        if findings.len() > LISTED {
            let more = (findings.len() - LISTED).to_string();
            lines.push(t("…and {count} more").replace("{count}", &more));
        }
        let (cancel, run) = (cx.focus_handle(), cx.focus_handle());
        let default = cancel.clone();
        let this = cx.weak_entity();
        let asked = place.clone();
        let send = Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                // The yes was for the place the question named.
                let now = this.place(id);
                if now.is_some_and(|(place, on)| place == asked && Rc::ptr_eq(&on, &session)) {
                    this.send(id, sql.clone(), first, plans, cx);
                } else {
                    let text = "The script didn't run: its query changed database or lost its connection while the question was open. Run it again.";
                    warn(t(text).into(), window, cx);
                }
            });
        });
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (send, by_key, run) = (send.clone(), send.clone(), run.clone());
            let focused = run.clone();
            alert
                .title(t("Run this script?"))
                .description(place.clone())
                .child(
                    v_flex()
                        .gap_1()
                        .text_sm()
                        .text_color(ui::warning())
                        .children(lines.iter().cloned()),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("database-run-cancel")
                                .debug_selector(|| "database-run-cancel".into())
                                .track_focus(&cancel)
                                .label(t("Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("database-run-anyway")
                                .debug_selector(|| "database-run-anyway".into())
                                .track_focus(&run)
                                .danger()
                                .label(t("Run anyway"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    send(window, cx);
                                }),
                        ),
                )
                // Enter anywhere in the dialog, which closes it.
                .on_ok(move |_, window, cx| {
                    if focused.is_focused(window) {
                        by_key(window, cx);
                    }
                    true
                })
        });
        window.focus(&default, cx);
    }

    pub(super) fn stop_script(&mut self, cx: &mut Context<Self>) {
        let query = self.query_mut();
        if let (Some(link), Some(run)) = (&query.link, &mut query.run) {
            link.driver.cancel();
            run.stopping = true;
            cx.notify();
        }
    }

    /// Show the cursor at the start of the editor's 0-based `line`.
    pub(super) fn go_to_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.query().script.editor.clone();
        editor.update(cx, |editor, cx| {
            editor.set_cursor_position(Position::new(line as u32, 0), window, cx);
        });
    }

    /// Put `sql` in the shown query, selected so that Run runs only it. What the
    /// editor had stays above, in its own batch: nothing is ever replaced.
    pub(super) fn insert_script(
        &mut self,
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picking = false;
        self.shown_page = None;
        let script = &self.query().script;
        let (blank, editor) = (script.is_blank(cx), script.editor.clone());
        editor.update(cx, |editor, cx| {
            let mut text = String::new();
            if !blank {
                text = editor.text().to_string();
                text.truncate(text.trim_end().len());
                text.push_str("\nGO\n\n");
            }
            let start = text.len();
            text.push_str(&sql);
            let end = text.len();
            editor.replace_all(text, window, cx);
            editor.set_selected_range(start..end, cx);
            editor.focus(window, cx);
        });
        cx.notify();
    }

    /// Where a file dialog starts.
    pub(super) fn folder(&self) -> PathBuf {
        let file = self.query().script.file.as_deref();
        file.and_then(Path::parent).unwrap_or(&self.cwd).into()
    }

    pub(super) fn open_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.query().id;
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("Open a SQL script").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.load_script(id, path, window, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn load_script(
        &mut self,
        id: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let (path, read) = cx
                .background_executor()
                .spawn(async move {
                    let read = read(&path);
                    (path, read)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match read {
                Ok((text, encoding)) => this.show_script(id, path, (text, encoding), window, cx),
                Err(error) => {
                    // What it had, or was restored with, isn't there any more.
                    if let Some(query) = this.query_by_id(id)
                        && query.script.file.as_ref() == Some(&path)
                    {
                        query.script.file = None;
                        query.script.refresh_unsaved(cx);
                        cx.notify();
                    }
                    let text = Message::with(
                        "Couldn't open {path}: {error}",
                        [("{path}", path.display().to_string()), ("{error}", error)],
                    );
                    window.push_notification(Notification::warning(text.render()), cx);
                }
            });
        })
        .detach();
    }

    /// Asked here, with the file already read: whatever was typed meanwhile
    /// counts too.
    fn show_script(
        &mut self,
        id: usize,
        path: PathBuf,
        read: (String, Encoding),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        if !query.script.unsaved {
            return self.replace_script(id, path, read, window, cx);
        }
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, path, read) = (this.clone(), path.clone(), read.clone());
            alert
                .title(t("Discard the unsaved script?"))
                .description(t("Opening another file replaces it."))
                .ok_text(t("Discard"))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.replace_script(id, path.clone(), read.clone(), window, cx);
                    });
                    true
                })
        });
    }

    fn replace_script(
        &mut self,
        id: usize,
        path: PathBuf,
        (text, encoding): (String, Encoding),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let script = Script::new(id, text, Some(path), encoding, window, cx);
        if let Some(query) = self.query_by_id(id) {
            query.script = script;
            self.picking = false;
            cx.emit(ViewEvent::Changed);
            cx.notify();
        }
    }

    pub(super) fn save_script(
        &mut self,
        _: &SaveScript,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown_page.is_some() {
            return;
        }
        let folder = self.folder();
        let query = self.query_mut();
        let (id, script) = (query.id, &mut query.script);
        let text = script.editor.read(cx).text();
        if script.saving || (script.file.is_some() && *text == script.saved) {
            return;
        }
        script.saving = true;
        if let Some(path) = script.file.clone() {
            return self.write_script(id, path, window, cx);
        }
        let picked = cx.prompt_for_new_path(&folder, Some("script.sql"));
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Ok(Ok(Some(path))) = picked else {
                    if let Some(query) = this.query_by_id(id) {
                        query.script.saving = false;
                    }
                    return;
                };
                this.write_script(id, path, window, cx);
            });
        })
        .detach();
    }

    fn write_script(
        &mut self,
        id: usize,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        let text = query.script.editor.read(cx).text().clone();
        let encoding = query.script.encoding;
        let editor = query.script.editor.entity_id();
        cx.spawn_in(window, async move |this, cx| {
            let (path, text, written) = cx
                .background_executor()
                .spawn(async move {
                    let bytes = encode(&text.to_string(), encoding);
                    let written = atomic_write(&path, |out| out.write_all(&bytes));
                    (path, text, written)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                // It may have been closed, or have another file, by now.
                let script = (this.query_by_id(id))
                    .map(|query| &mut query.script)
                    .filter(|script| script.editor.entity_id() == editor);
                if let Err(error) = written {
                    if let Some(script) = script {
                        script.saving = false;
                    }
                    let text = Message::with(
                        "Couldn't save {path}: {error}",
                        [
                            ("{path}", path.display().to_string()),
                            ("{error}", error.to_string()),
                        ],
                    );
                    return window.push_notification(Notification::warning(text.render()), cx);
                }
                if let Some(script) = script {
                    script.saving = false;
                    script.saved = text;
                    script.file = Some(path);
                    script.refresh_unsaved(cx);
                    cx.emit(ViewEvent::Changed);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
