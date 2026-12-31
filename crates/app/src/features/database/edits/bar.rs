//! The line over the grid while its rows are edited, or why they can't be.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::view::DatabaseView;
use super::{Edits, Mode, Note, Read, Tone};
use crate::shared::i18n::t;
use crate::shared::ui;

impl Note {
    pub(in super::super) fn render(&self) -> Div {
        let (icon, tone) = match self.tone {
            Tone::Quiet => (IconName::Info, ui::muted()),
            Tone::Good => (IconName::CircleCheck, ui::success()),
            Tone::Warning => (IconName::TriangleAlert, ui::warning()),
            Tone::Bad => (IconName::CircleAlert, ui::danger()),
        };
        line(icon, tone, self.text.clone()).debug_selector(|| "database-edit-note".into())
    }
}

/// It wraps rather than hide its end.
pub(in super::super) fn line(icon: IconName, tone: Hsla, text: String) -> Div {
    h_flex()
        .flex_1()
        .min_w(rems(160. / 16.))
        .gap_1p5()
        .text_xs()
        .text_color(ui::fg())
        .child(Icon::new(icon).xsmall().text_color(tone))
        .child(div().flex_1().min_w_0().child(text))
}

impl DatabaseView {
    /// The button of the results' header.
    pub(in super::super) fn render_edit_toggle(&self, cx: &mut Context<Self>) -> Button {
        let mode = self.query().results.mode();
        Button::new("database-edit")
            .debug_selector(|| "database-edit".into())
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Pencil))
            .tooltip(t("Edit the rows of this result"))
            .disabled(mode.is_none())
            .loading(matches!(mode, Some(Mode::Asking { .. })))
            .selected(matches!(mode, Some(Mode::On { .. } | Mode::Refused(_))))
            .map(|button| match self.is_results_tight() {
                true => button,
                false => button.label(t("Edit")),
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_edit(window, cx)))
    }

    pub(in super::super) fn render_edit_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let row = || {
            h_flex()
                .flex_none()
                .flex_wrap()
                .px_3()
                .pb_1()
                .gap_1p5()
                .debug_selector(|| "database-edit-bar".into())
        };
        let (note, read, reading) = match self.query().results.mode()? {
            Mode::Off | Mode::Asking { .. } => return None,
            Mode::Refused(why) => {
                let text = line(IconName::Info, ui::muted(), why.clone());
                return Some(row().child(text.debug_selector(|| "database-edit-refused".into())));
            }
            Mode::On {
                note,
                read,
                reading,
            } => (note, *read, reading.is_some()),
        };
        let edits = self.edits(cx)?;
        let table = format!("{}.{}", edits.editable.schema, edits.editable.table);
        let count = edits.count();
        let ready = read == Read::Fresh && !reading;
        let about = match note {
            Some(note) => note.render(),
            None => line(
                IconName::Table,
                ui::muted(),
                t("Editing {table}. Nothing is written until you run the script.")
                    .replace("{table}", &table),
            ),
        };
        let tight = self.is_toolbar_tight();
        let button = |id: &'static str, icon| {
            Button::new(id)
                .debug_selector(move || id.into())
                .xsmall()
                .icon(Icon::new(icon))
        };
        let small = |id: &'static str, icon, label: &'static str| match tight {
            true => button(id, icon).ghost().tooltip(t(label)),
            false => button(id, icon).ghost().label(t(label)),
        };
        Some(
            row()
                .child(about)
                .when(reading, |row| row.child(Spinner::new().xsmall()))
                .when(read != Read::Fresh, |row| {
                    row.child(
                        button("database-edit-refresh", IconName::RefreshCw)
                            .label(t("Refresh"))
                            .outline()
                            .disabled(reading)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_to_refresh(window, cx);
                            })),
                    )
                })
                .child(
                    small("database-edit-add", IconName::Plus, "Add row")
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, window, cx| this.add_row(window, cx))),
                )
                .child(
                    small("database-edit-discard", IconName::Undo2, "Discard all")
                        .disabled(count == 0 || !ready)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.discard_changes(window, cx);
                        })),
                )
                .child(
                    button("database-edit-review", IconName::ListChecks)
                        .label(t("Review changes ({count})").replace("{count}", &count.to_string()))
                        .primary()
                        .disabled(!ready || count == 0 && !self.is_typing())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.review_changes(window, cx);
                        })),
                ),
        )
    }

    /// A cell has something typed that isn't its value yet.
    fn is_typing(&self) -> bool {
        let results = &self.query().results;
        (results.typing()).is_some_and(super::cell::Typing::is_change)
    }
}

/// The mark of a row, in the place of its number.
pub(in super::super) fn mark(
    edits: &Edits,
    row: gentle_core::sql::rows::Row,
) -> Option<(IconName, Hsla)> {
    use gentle_core::sql::rows::Row;
    if matches!(row, Row::Added(_)) {
        Some((IconName::Plus, ui::success()))
    } else if edits.changes.is_deleted(row) {
        Some((IconName::Trash, ui::danger()))
    } else {
        edits
            .is_changed(row)
            .then(|| (IconName::Pencil, ui::accent()))
    }
}
