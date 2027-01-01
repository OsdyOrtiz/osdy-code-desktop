//! Sharing the shown result: the clipboard, CSV and Excel.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use gentle_core::sql::results::ResultSet;
use gentle_core::sql::rows::{Changes, Row};
use gentle_core::sql::xlsx;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::view::DatabaseView;
use crate::shared::i18n::{Message, t};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Csv,
    Excel,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Excel => "xlsx",
        }
    }

    /// The file, and how many texts didn't fit in it.
    fn write(self, set: &ResultSet) -> std::io::Result<(Vec<u8>, usize)> {
        Ok(match self {
            // Excel reads accents wrong without the mark.
            Self::Csv => (format!("\u{feff}{}", set.csv()).into_bytes(), 0),
            Self::Excel => {
                let book = xlsx::workbook(set)?;
                (book.bytes, book.cut)
            }
        })
    }
}

/// A result as its grid has it.
#[derive(Clone)]
pub(super) struct Part {
    pub(super) set: Arc<ResultSet>,
    /// By their place, in the grid's order; `None`: all of them, in their own.
    pub(super) rows: Option<Arc<Vec<usize>>>,
    /// Whether a filter left only those.
    pub(super) filtered: bool,
    /// All of them, by their place, in the grid's order.
    pub(super) columns: Vec<usize>,
    /// Not written yet.
    pub(super) changes: Option<Changes>,
}

impl Part {
    /// Not on the window's thread: it copies the rows.
    pub(super) fn taken(&self) -> Cow<'_, ResultSet> {
        if let Some(changes) = &self.changes {
            return Cow::Owned(self.changed(changes));
        }
        match &self.rows {
            Some(rows) => Cow::Owned(self.set.only(rows, &self.columns)),
            None if self.columns.is_sorted() => Cow::Borrowed(&self.set),
            None => {
                let rows: Vec<_> = (0..self.set.rows.len()).collect();
                Cow::Owned(self.set.only(&rows, &self.columns))
            }
        }
    }
}

impl Part {
    /// The rows with their changes, the deleted ones out and the new ones last.
    fn changed(&self, changes: &Changes) -> ResultSet {
        let mut set = self.set.only(&[], &self.columns);
        let shown: Vec<_> = match &self.rows {
            Some(rows) => rows.iter().copied().map(Row::Shown).collect(),
            None => (0..self.set.rows.len()).map(Row::Shown).collect(),
        };
        for row in shown.into_iter().chain(changes.added()) {
            if changes.is_deleted(row) {
                continue;
            }
            let value = |column| match (changes.value(row, column), row) {
                (Some(value), _) => value.map(str::to_owned),
                (None, Row::Shown(at)) => self.set.rows[at][column].clone(),
                (None, Row::Added(_)) => None,
            };
            set.push(self.columns.iter().copied().map(value).collect());
        }
        set
    }
}

/// How long the button says "Copied".
const COPIED: Duration = Duration::from_millis(1500);

/// What of the result the file doesn't have, in words.
fn missing(Part { set, filtered, .. }: &Part, cut: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if set.truncated() {
        let text = t(if *filtered {
            "The filter only saw the first {shown} of {total} rows."
        } else {
            "Only the first {shown} of {total} rows were exported."
        });
        lines.push(
            text.replace("{shown}", &set.rows.len().to_string())
                .replace("{total}", &set.total.to_string()),
        );
    }
    if cut > 0 {
        let text = t(if cut == 1 {
            "{count} text was longer than an Excel cell and was cut."
        } else {
            "{count} texts were longer than an Excel cell and were cut."
        });
        lines.push(text.replace("{count}", &cut.to_string()));
    }
    lines
}

impl DatabaseView {
    /// Every row that is left with the headers, to paste into a spreadsheet.
    pub(super) fn copy_all(&mut self, part: Part, cx: &mut Context<Self>) {
        let text = cx.background_spawn(async move {
            let set = part.taken();
            set.tsv(0..set.rows.len(), true)
        });
        self.copied = Some(cx.spawn(async move |this, cx| {
            let text = text.await;
            let shown = this.update(cx, |this, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                this.just_copied = true;
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
            cx.background_executor().timer(COPIED).await;
            let _ = this.update(cx, |this, cx| {
                this.just_copied = false;
                cx.notify();
            });
        }));
    }

    pub(super) fn export(
        &mut self,
        part: Part,
        format: Format,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let made = move || {
            let (bytes, cut) = format.write(&part.taken()).map_err(|e| e.to_string())?;
            Ok((bytes, missing(&part, cut)))
        };
        self.save_as(format.extension(), made, window, cx);
    }

    /// Save what `made` gives, off the window's thread, in a file the person
    /// picks; with it, what the file doesn't have.
    pub(super) fn save_as(
        &mut self,
        extension: &str,
        made: impl FnOnce() -> Result<(Vec<u8>, Vec<String>), String> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.query();
        let file = query.script.file.as_ref().and_then(|file| file.file_stem());
        let name = file.map_or_else(|| query.name(), |name| name.to_string_lossy().into_owned());
        let name = format!("{name}.{extension}");
        let picked = cx.prompt_for_new_path(&self.folder(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let (path, written) = cx
                .background_executor()
                .spawn(async move {
                    let written = made().and_then(|(bytes, missing)| {
                        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                        Ok(missing)
                    });
                    (path.display().to_string(), written)
                })
                .await;
            let _ = this.update_in(cx, |_, window, cx| {
                let note = match written {
                    Ok(missing) => {
                        let saved = Message::with("Saved {path}", [("{path}", path)]).render();
                        if missing.is_empty() {
                            Notification::success(saved)
                        } else {
                            Notification::warning(format!("{saved}. {}", missing.join(" ")))
                        }
                    }
                    Err(error) => Notification::warning(
                        Message::with(
                            "Couldn't save {path}: {error}",
                            [("{path}", path), ("{error}", error)],
                        )
                        .render(),
                    ),
                };
                window.push_notification(note, cx);
            });
        })
        .detach();
    }

    /// The buttons at the end of the results' header.
    pub(super) fn render_share(&self, cx: &mut Context<Self>) -> Div {
        let shares = self.query().results.part(cx).is_some();
        let tight = self.is_results_tight();
        let button = |id: &'static str, icon, label: &'static str, tip: &'static str| {
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(t(tip))
                .disabled(!shares)
                .map(|button| match tight {
                    true => button,
                    false => button.label(label),
                })
        };
        let (icon, label) = if self.just_copied {
            (IconName::Check, t("Copied"))
        } else {
            (IconName::Copy, t("Copy"))
        };
        let export = |format| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                if let Some(part) = this.query().results.seen(cx) {
                    this.export(part, format, window, cx);
                }
            })
        };
        h_flex()
            .flex_none()
            .gap_1()
            .child(
                button(
                    "database-copy",
                    icon,
                    label,
                    "Copy every row with the headers",
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(part) = this.query().results.seen(cx) {
                        this.copy_all(part, cx);
                    }
                })),
            )
            .child(
                button(
                    "database-csv",
                    IconName::FileText,
                    "CSV",
                    "Export to a CSV file",
                )
                .on_click(export(Format::Csv)),
            )
            .child(
                button(
                    "database-excel",
                    IconName::Table,
                    "Excel",
                    "Export to an Excel workbook",
                )
                .on_click(export(Format::Excel)),
            )
    }
}
