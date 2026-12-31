//! Typing over a cell with a dead key or an input method: the system tells
//! what is being composed to whoever takes text, and a grid doesn't. While its
//! rows are edited, the selected cell does: it opens with the first of it, and
//! its field goes on.

use std::ops::Range;

use gpui_kit::component::input::InputState;
use gpui_kit::*;

use super::super::view::DatabaseView;

type Field = Entity<InputState>;

impl DatabaseView {
    /// Tell the system that the selected cell takes text. To draw over the
    /// grid.
    pub(in super::super) fn take_composed_text(&self, cx: &Context<Self>) -> Option<Canvas<()>> {
        let grid = self.query().results.grid()?;
        grid.read(cx).delegate().edits.as_ref()?;
        let (focus, view) = (grid.focus_handle(cx), cx.entity());
        Some(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    // Only while the grid has the keyboard: a field has its own.
                    window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                },
            )
            .absolute()
            .size_full(),
        )
    }

    fn cell_field(&self, cx: &App) -> Option<Field> {
        let (_, _, field) = self.edits(cx)?.open.as_ref()?;
        Some(field.clone())
    }

    /// The open cell's, or the selected one's, which opens empty.
    fn field_to_type(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Field> {
        if self.cell_field(cx).is_none()
            && let Some((row, Some(column))) = self.selected_cell(cx)
        {
            self.open_cell(row, column, Some(""), window, cx);
        }
        self.cell_field(cx)
    }
}

impl EntityInputHandler for DatabaseView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.cell_field(cx)?.update(cx, |field, cx| {
            field.text_for_range(range, adjusted, window, cx)
        })
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        match self.cell_field(cx) {
            Some(field) => field.update(cx, |field, cx| {
                field.selected_text_range(ignore_disabled, window, cx)
            }),
            None => Some(UTF16Selection {
                range: 0..0,
                reversed: false,
            }),
        }
    }

    fn marked_text_range(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.cell_field(cx)?
            .update(cx, |field, cx| field.marked_text_range(window, cx))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.cell_field(cx) {
            field.update(cx, |field, cx| field.unmark_text(window, cx));
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = self.field_to_type(window, cx) {
            field.update(cx, |field, cx| {
                field.replace_text_in_range(range, text, window, cx);
            });
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = self.field_to_type(window, cx) {
            field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(range, text, selected, window, cx);
            });
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cell_field(cx)?.update(cx, |field, cx| {
            field.bounds_for_range(range, bounds, window, cx)
        })
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn accepts_text_input(&self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(edits) = self.edits(cx) else {
            return false;
        };
        let Some((row, Some(column))) = self.selected_cell(cx) else {
            return false;
        };
        let column = edits.editable.columns.get(column);
        !edits.changes.is_deleted(row)
            && column.is_some_and(|column| column.editable && column.declared != "bit")
    }
}
