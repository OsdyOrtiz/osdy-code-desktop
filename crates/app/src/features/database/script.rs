//! The pane's script: its editor, the `.sql` file it is saved in and running
//! it, with the question before a dangerous one.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use gentle_core::preview;
use gentle_core::sql::batches::{Batch, split};
use gentle_core::sql::guard::{self, Danger, Finding};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{EditorState, InputEvent, Position, Rope, RopeExt as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

use super::driver::OnError;
use super::view::{DatabaseEvent, DatabaseView, Link, Run, RunScript, SaveScript};
use crate::features::files::atomic_write;
use crate::shared::i18n::{Message, t};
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
    /// The text differs from `saved` and isn't blank.
    pub(super) unsaved: bool,
    /// Asking where to save, or writing.
    saving: bool,
    _changes: Subscription,
}

impl Script {
    pub(super) fn new(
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
            let state = if colors { state.language("sql") } else { state };
            state.default_value(text)
        });
        Self {
            saved: editor.read(cx).text().clone(),
            file,
            encoding,
            unsaved: false,
            saving: false,
            _changes: cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.script.refresh_unsaved(cx);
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
        self.unsaved = *text != self.saved && !blank(text);
    }

    /// The selection when there is one, else everything, and the editor's
    /// line it starts at.
    fn to_run(&self, cx: &App) -> (String, usize) {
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
        if self.run.is_some() {
            return;
        }
        let Link::On { connection, .. } = &self.link else {
            let note = Notification::info(t("Connect to a server to run the script."));
            return window.push_notification(note, cx);
        };
        let (sql, first) = self.script.to_run(cx);
        let batches = split(&sql);
        if batches.is_empty() {
            return;
        }
        let findings = guard::findings(&sql);
        let writes = connection.production && guard::writes(&sql);
        if findings.is_empty() && !writes {
            self.send(batches, first, cx);
        } else {
            self.ask_to_run(batches, first, &findings, writes, window, cx);
        }
    }

    fn send(&mut self, batches: Vec<Batch>, first: usize, cx: &mut Context<Self>) {
        let Link::On { driver, .. } = &self.link else {
            return;
        };
        if self.run.is_some() {
            return;
        }
        driver.run(batches, OnError::Continue);
        self.run = Some(Run {
            started: Instant::now(),
            first,
            stopping: false,
        });
        self.results.clear();
        cx.notify();
    }

    /// Enter and Esc cancel: only the danger button runs it.
    fn ask_to_run(
        &mut self,
        batches: Vec<Batch>,
        first: usize,
        findings: &[Finding],
        writes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Link::On {
            connection,
            session,
            ..
        } = &self.link
        else {
            return;
        };
        let place = t("Server {server}, database {database}.")
            .replace("{server}", &connection.server)
            .replace("{database}", &session.database);
        let mut lines = Vec::new();
        if writes {
            lines.push(
                t("This connection is marked as production, and the script doesn't only read.")
                    .to_owned(),
            );
        }
        lines.extend(findings.iter().take(LISTED).map(|f| describe(f, first)));
        if findings.len() > LISTED {
            let more = (findings.len() - LISTED).to_string();
            lines.push(t("…and {count} more").replace("{count}", &more));
        }
        let (cancel, run) = (cx.focus_handle(), cx.focus_handle());
        let default = cancel.clone();
        let this = cx.weak_entity();
        let send: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            let _ = this.update(cx, |this, cx| this.send(batches.clone(), first, cx));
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
                                    send(cx);
                                }),
                        ),
                )
                // Enter anywhere in the dialog, which closes it.
                .on_ok(move |_, window, cx| {
                    if focused.is_focused(window) {
                        by_key(cx);
                    }
                    true
                })
        });
        window.focus(&default, cx);
    }

    pub(super) fn stop_script(&mut self, cx: &mut Context<Self>) {
        if let (Link::On { driver, .. }, Some(run)) = (&self.link, &mut self.run) {
            driver.cancel();
            run.stopping = true;
            cx.notify();
        }
    }

    /// Show the cursor at the start of the editor's 0-based `line`.
    pub(super) fn go_to_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.script.editor.update(cx, |editor, cx| {
            editor.set_cursor_position(Position::new(line as u32, 0), window, cx);
        });
    }

    /// Put `sql` in the editor, selected so that Run runs only it. What the
    /// editor had stays above, in its own batch: nothing is ever replaced.
    #[allow(
        dead_code,
        reason = "the explorer (T4b) and the forms (T5, T6) call it"
    )]
    pub(super) fn insert_script(
        &mut self,
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picking = false;
        let blank = self.script.is_blank(cx);
        self.script.editor.update(cx, |editor, cx| {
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
        let file = self.script.file.as_deref();
        file.and_then(Path::parent).unwrap_or(&self.cwd).into()
    }

    pub(super) fn open_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                let _ = this.update_in(cx, |this, window, cx| this.load_script(path, window, cx));
            }
        })
        .detach();
    }

    pub(super) fn load_script(
        &mut self,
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
                Ok((text, encoding)) => this.show_script(path, text, encoding, window, cx),
                Err(error) => {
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
        path: PathBuf,
        text: String,
        encoding: Encoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.script.unsaved {
            return self.replace_script(path, text, encoding, window, cx);
        }
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, path, text) = (this.clone(), path.clone(), text.clone());
            alert
                .title(t("Discard the unsaved script?"))
                .description(t("Opening another file replaces it."))
                .ok_text(t("Discard"))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.replace_script(path.clone(), text.clone(), encoding, window, cx);
                    });
                    true
                })
        });
    }

    fn replace_script(
        &mut self,
        path: PathBuf,
        text: String,
        encoding: Encoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.script = Script::new(text, Some(path), encoding, window, cx);
        self.picking = false;
        cx.emit(DatabaseEvent::Changed);
        cx.notify();
    }

    pub(super) fn save_script(
        &mut self,
        _: &SaveScript,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.script.editor.read(cx).text();
        if self.script.saving || (self.script.file.is_some() && *text == self.script.saved) {
            return;
        }
        self.script.saving = true;
        if let Some(path) = self.script.file.clone() {
            return self.write_script(path, window, cx);
        }
        let picked = cx.prompt_for_new_path(&self.folder(), Some("script.sql"));
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Ok(Ok(Some(path))) = picked else {
                    this.script.saving = false;
                    return;
                };
                this.write_script(path, window, cx);
            });
        })
        .detach();
    }

    fn write_script(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.script.editor.read(cx).text().clone();
        let encoding = self.script.encoding;
        let editor = self.script.editor.entity_id();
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
                if let Err(error) = written {
                    this.script.saving = false;
                    let text = Message::with(
                        "Couldn't save {path}: {error}",
                        [
                            ("{path}", path.display().to_string()),
                            ("{error}", error.to_string()),
                        ],
                    );
                    return window.push_notification(Notification::warning(text.render()), cx);
                }
                // Another file may have been opened meanwhile.
                if this.script.editor.entity_id() == editor {
                    this.script.saving = false;
                    this.script.saved = text;
                    this.script.file = Some(path);
                    this.script.refresh_unsaved(cx);
                    cx.emit(DatabaseEvent::Changed);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
