//! What happens in a cell: typing over it, moving on as in a spreadsheet,
//! `NULL`, and the rows that go and come.

use gentle_core::sql::rows::{Column, Row};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::*;

use super::super::results::Drawn;
use super::super::view::{DatabaseView, GRID};
use super::Tone;
use crate::shared::i18n::t;
use crate::shared::ui;

actions!(
    database_edits,
    [
        EditCell,
        SetNull,
        /// Of the row whose number is selected.
        DeleteRow,
        KeepAndDown,
        KeepAndUp,
        KeepAndNext,
        KeepAndPrevious,
        /// Only while typing over a cell; else the arrow is the text's.
        KeepAndLeft,
        KeepAndRight,
        CancelCell
    ]
);

pub(in super::super) fn bind_keys(cx: &mut App) {
    let null = if cfg!(target_os = "macos") {
        "cmd-backspace"
    } else {
        "ctrl-backspace"
    };
    let grid = Some(GRID);
    let cell = Some("GentleDatabaseGrid > Input");
    cx.bind_keys([
        KeyBinding::new("enter", EditCell, grid),
        KeyBinding::new(null, SetNull, grid),
        KeyBinding::new("delete", DeleteRow, grid),
        // The one a Mac's keyboard calls Delete.
        KeyBinding::new("backspace", DeleteRow, grid),
        KeyBinding::new("enter", KeepAndDown, cell),
        KeyBinding::new("down", KeepAndDown, cell),
        KeyBinding::new("up", KeepAndUp, cell),
        KeyBinding::new("tab", KeepAndNext, cell),
        KeyBinding::new("shift-tab", KeepAndPrevious, cell),
        KeyBinding::new("left", KeepAndLeft, cell),
        KeyBinding::new("right", KeepAndRight, cell),
        KeyBinding::new("escape", CancelCell, cell),
    ]);
}

/// Past this many characters a value doesn't fit in its cell.
const LONG: usize = 200;

/// The cell being typed in; the grid has its field.
pub(in super::super) struct Typing {
    row: Row,
    column: usize,
    /// It began by typing over the cell, not by opening it.
    over: bool,
    /// Something was typed: an empty text isn't the `NULL` it was.
    touched: bool,
    _events: Subscription,
}

impl Typing {
    pub(in super::super) fn is_change(&self) -> bool {
        self.touched
    }
}

/// Whether an empty text is a value of the column's.
fn is_text(column: &Column) -> bool {
    let kind = column.declared.split('(').next().unwrap_or_default();
    matches!(kind, "char" | "varchar" | "nchar" | "nvarchar")
}

impl DatabaseView {
    /// The row and the result's column the grid has selected.
    pub(in super::super) fn selected_cell(&self, cx: &App) -> Option<(Row, Option<usize>)> {
        let grid = self.query().results.grid()?.read(cx);
        let (row, column) = grid.selected_cell()?;
        let grid = grid.delegate();
        Some((grid.row(row)?, grid.data_column(column)))
    }

    pub(in super::super) fn edit_cell(
        &mut self,
        _: &EditCell,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.selected_cell(cx) {
            Some((row, Some(column))) => self.open_cell(row, column, None, window, cx),
            _ => cx.propagate(),
        }
    }

    /// Typing over the selected cell.
    pub(in super::super) fn type_over(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let held = key.modifiers;
        // AltGr is both, and types.
        let shortcut = held.platform || held.function || held.control != held.alt && held.control;
        let typed = (key.key_char.as_deref()).filter(|text| !text.chars().any(char::is_control));
        let focused = (self.query().results.grid())
            .is_some_and(|grid| grid.focus_handle(cx).is_focused(window));
        if shortcut || !focused || self.edits(cx).is_none() {
            return;
        }
        if let (Some(typed), Some((row, Some(column)))) = (typed, self.selected_cell(cx)) {
            cx.stop_propagation();
            self.open_cell(row, column, Some(typed), window, cx);
        }
    }

    /// Let a cell be typed in, with `typed` in place of what it had. A bit
    /// turns instead.
    pub(in super::super) fn open_cell(
        &mut self,
        row: Row,
        column: usize,
        typed: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_cell(true, window, cx);
        let Some(edits) = self.edits(cx) else {
            return;
        };
        let (Some(to), false) = (
            edits.editable.columns.get(column).cloned(),
            edits.changes.is_deleted(row),
        ) else {
            return;
        };
        if !to.editable {
            return self.say(read_only(&to, &edits.editable.table), Tone::Quiet, cx);
        }
        if !self.drawn().is_some_and(|drawn| drawn.mode.can_change()) {
            return;
        }
        let had = self.cell_value(row, column, cx);
        if to.declared == "bit" {
            let next = match (typed, had.as_deref()) {
                (Some("0"), _) => Some("0"),
                (Some("1"), _) => Some("1"),
                (Some(_), _) => return,
                (None, Some("0")) => Some("1"),
                (None, Some(_)) if to.nullable => None,
                (None, _) => Some("0"),
            };
            return self.set_cell(row, column, next.map(str::to_owned), cx);
        }
        let had = had.unwrap_or_default();
        let long = had.chars().any(char::is_control) || had.chars().count() > LONG;
        if long && typed.is_none() {
            return self.edit_in_dialog(row, column, window, cx);
        }
        let text = typed.map_or(had, str::to_owned);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        let events =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        if let Some(Drawn {
                            typing: Some(typing),
                            ..
                        }) = this.drawn()
                        {
                            typing.touched = true;
                        }
                    }
                    InputEvent::Blur => this.leave_cell(true, window, cx),
                    _ => {}
                },
            );
        let Some(drawn) = self.drawn() else {
            return;
        };
        drawn.typing = Some(Typing {
            row,
            column,
            over: typed.is_some(),
            // Composing starts with nothing.
            touched: typed.is_some_and(|text| !text.is_empty()),
            _events: events,
        });
        drawn.grid.clone().update(cx, |grid, cx| {
            if let Some(edits) = &mut grid.delegate_mut().edits {
                edits.open = Some((row, column, input.clone()));
            }
            cx.notify();
        });
        input.update(cx, |input, cx| {
            let end = input.text().len();
            input.set_selected_range(end..end, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// The value a cell shows, `None` for `NULL` and for a default.
    fn cell_value(&self, row: Row, column: usize, cx: &App) -> Option<String> {
        let grid = self.query().results.grid()?.read(cx).delegate();
        grid.current(row, column).map(str::to_owned)
    }

    fn set_cell(&mut self, row: Row, column: usize, value: Option<String>, cx: &mut Context<Self>) {
        self.edit_with(cx, |edits, set| {
            edits.change(row, |changes| changes.set(set, row, column, value));
        });
    }

    /// What was typed is the cell's from now on, if `keep`.
    pub(in super::super) fn leave_cell(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drawn) = self.drawn() else {
            return;
        };
        let Some(typing) = drawn.typing.take() else {
            return;
        };
        let grid = drawn.grid.clone();
        let Some((_, _, input)) = grid.update(cx, |grid, cx| {
            cx.notify();
            grid.delegate_mut().edits.as_mut()?.open.take()
        }) else {
            return;
        };
        if input.focus_handle(cx).is_focused(window) {
            self.focus_grid(window, cx);
        }
        if keep && typing.touched {
            let text = input.read(cx).value().to_string();
            self.keep_text(typing.row, typing.column, text, cx);
        }
        cx.notify();
    }

    /// An empty text where only a text can be empty; elsewhere, `NULL`.
    fn keep_text(&mut self, row: Row, column: usize, text: String, cx: &mut Context<Self>) {
        let column_is_text = (self.edits(cx))
            .and_then(|edits| edits.editable.columns.get(column))
            .is_some_and(is_text);
        let value = (column_is_text || !text.is_empty()).then_some(text);
        self.set_cell(row, column, value, cx);
    }

    pub(in super::super) fn cancel_cell(
        &mut self,
        _: &CancelCell,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_cell(false, window, cx);
    }

    /// Keep what was typed and go to another cell; past the end of a row, to
    /// the next one's start.
    pub(in super::super) fn keep_and_move(
        &mut self,
        down: isize,
        right: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_cell(true, window, cx);
        let Some(grid) = self.query().results.grid().cloned() else {
            return;
        };
        grid.update(cx, |grid, cx| {
            let Some((row, column)) = grid.selected_cell() else {
                return;
            };
            let columns = grid.delegate().set.columns.len();
            let rows = grid.delegate().count();
            let place = row * columns + column.saturating_sub(1);
            let place = match right {
                0 => place.checked_add_signed(down * columns as isize),
                _ => place.checked_add_signed(right),
            };
            if let Some(place) = place.filter(|place| *place < rows * columns) {
                grid.set_selected_cell(place / columns, place % columns + 1, cx);
            }
        });
    }

    /// ← and → are the text's when the cell was opened to change it.
    pub(in super::super) fn keep_or_stay(
        &mut self,
        right: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let over = (self.drawn()).is_some_and(|d| d.typing.as_ref().is_some_and(|t| t.over));
        if over {
            self.keep_and_move(0, right, window, cx);
        } else {
            cx.propagate();
        }
    }

    pub(in super::super) fn set_null(
        &mut self,
        _: &SetNull,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.selected_cell(cx) {
            Some((row, Some(column))) => self.nullify(row, column, window, cx),
            _ => cx.propagate(),
        }
    }

    pub(in super::super) fn nullify(
        &mut self,
        row: Row,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_cell(false, window, cx);
        let Some(edits) = self.edits(cx) else {
            return;
        };
        let Some(to) = edits.editable.columns.get(column).cloned() else {
            return;
        };
        if to.editable {
            self.set_cell(row, column, None, cx);
        } else {
            self.say(read_only(&to, &edits.editable.table), Tone::Quiet, cx);
        }
    }

    pub(in super::super) fn delete_selected(
        &mut self,
        _: &DeleteRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.selected_cell(cx) {
            Some((row, None)) if self.edits(cx).is_some() => self.turn_row(row, window, cx),
            _ => cx.propagate(),
        }
    }

    /// Delete a row or, when it already is, bring it back.
    pub(in super::super) fn turn_row(
        &mut self,
        row: Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_cell(false, window, cx);
        self.edit_with(cx, |edits, _| {
            let deleted = edits.changes.is_deleted(row);
            edits.change(row, |changes| match deleted {
                true => changes.undo_row(row),
                false => changes.delete(row),
            });
        });
    }

    pub(in super::super) fn undo_cell(&mut self, row: Row, column: usize, cx: &mut Context<Self>) {
        self.edit_with(cx, |edits, _| {
            edits.change(row, |changes| changes.undo_cell(row, column));
        });
    }

    pub(in super::super) fn undo_row(&mut self, row: Row, cx: &mut Context<Self>) {
        self.edit_with(cx, |edits, _| {
            edits.change(row, |changes| changes.undo_row(row));
        });
    }

    /// A row at the end, with its first cell selected.
    pub(super) fn add_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_cell(true, window, cx);
        self.edit_with(cx, |edits, _| {
            edits.changes.add();
        });
        if let Some(grid) = self.query().results.grid().cloned() {
            grid.update(cx, |grid, cx| {
                let rows = grid.delegate();
                let takes_values = |column: &usize| {
                    let edits = rows.edits.as_ref();
                    (edits.zip(rows.data_column(*column)))
                        .and_then(|(edits, at)| edits.editable.columns.get(at))
                        .is_some_and(|column| column.editable)
                };
                let first = (1..=rows.set.columns.len()).find(takes_values);
                if let Some(last) = rows.count().checked_sub(1) {
                    grid.scroll_to_row(last, cx);
                    grid.set_selected_cell(last, first.unwrap_or(1), cx);
                }
            });
        }
        self.focus_grid(window, cx);
    }

    /// For a value of several lines, or longer than its cell.
    pub(in super::super) fn edit_in_dialog(
        &mut self,
        row: Row,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_cell(true, window, cx);
        let Some(to) = (self.edits(cx)).and_then(|e| e.editable.columns.get(column).cloned())
        else {
            return;
        };
        let can = self.drawn().is_some_and(|drawn| drawn.mode.can_change());
        if !to.editable || !can {
            return;
        }
        let had = self.cell_value(row, column, cx).unwrap_or_default();
        // The field has its own line breaks.
        let crlf = had.contains("\r\n");
        let state = cx.new(|cx| TextareaState::new(window, cx).rows(10).default_value(had));
        let before = state.read(cx).value();
        let (this, field) = (cx.weak_entity(), state.clone());
        let title = to.name.clone();
        window.open_alert_dialog(cx, move |alert, window, _| {
            let (this, field, before) = (this.clone(), field.clone(), before.clone());
            alert
                .title(title.clone())
                .width(rems(560. / 16.).to_pixels(window.rem_size()))
                // Solid: the grid behind it would show through the text.
                .bg(ui::popover_bg())
                .child(
                    div()
                        .debug_selector(|| "database-cell-text".into())
                        .font_family(ui::mono())
                        .text_size(ui::code_rems(12.))
                        .child(Textarea::new(&field)),
                )
                .ok_text(t("Set the value"))
                .cancel_text(t("Cancel"))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let text = field.read(cx).value();
                    if text != before {
                        let text = match crlf {
                            true => text.replace("\r\n", "\n").replace('\n', "\r\n"),
                            false => text.to_string(),
                        };
                        let _ = this.update(cx, |this, cx| {
                            this.keep_text(row, column, text, cx);
                            this.focus_grid(window, cx);
                        });
                    }
                    true
                })
        });
        state.update(cx, |state, cx| state.focus(window, cx));
    }
}

/// Why a column takes no values.
pub(in super::super) fn read_only(column: &Column, table: &str) -> String {
    let text = match column.source {
        None => "{column} isn't a column of {table}: the query calculates it.",
        Some(_) => {
            "{column} can't be changed here: the server gives its values, it's twice in the result, or its type ({type}) can't be typed."
        }
    };
    t(text)
        .replace("{column}", &column.name)
        .replace("{table}", table)
        .replace("{type}", &column.declared)
}
