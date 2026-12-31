//! What a design's tab shows: its header, the line over the grid and the
//! columns, or why there are none.

use std::ops::Range;

use gentle_core::sql::design::{Column, Design};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::edits::{Read, line};
use super::super::results::preview;
use super::super::view::DatabaseView;
use super::cell::{Cell, Field, Line};
use super::{TableDesign, words};
use crate::shared::i18n::t;
use crate::shared::ui;

/// In px at 100 %.
const ROW: f32 = 32.;
/// Under this the grid scrolls sideways, without the rows' actions.
const LEAST: f32 = 566.;
const HEAD: f32 = 26.;
const MARK: f32 = 26.;
const NULL: f32 = 48.;
const ABOUT: f32 = 118.;
const ACTS: f32 = 34.;
/// The offered types seen at once.
const OFFERED: f32 = 8.;

fn wide(width: f32) -> Div {
    div().flex_none().w(rems(width / 16.))
}

fn share(grow: f32) -> Div {
    div().flex_basis(px(0.)).flex_grow(grow).min_w_0()
}

fn is_changed(design: &TableDesign, line: Line) -> bool {
    let fields = [Field::Name, Field::Type, Field::Null, Field::Default];
    let mut cells = fields.into_iter().map(|field| Cell { line, field });
    cells.any(|cell| design.is_cell_changed(cell))
}

impl DatabaseView {
    pub(in super::super) fn render_design(
        &self,
        design: &TableDesign,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = match (&design.design, &design.failed) {
            (Some(found), _) => self.render_columns(design, found, cx),
            (None, Some(why)) if design.reading.is_none() => v_flex()
                .debug_selector(|| "database-design-failed".into())
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .px_4()
                .child(Icon::new(IconName::CircleAlert).text_color(ui::faint()))
                .child(
                    div()
                        .text_sm()
                        .text_color(ui::muted())
                        .child(t("The table's design couldn't be read.")),
                )
                .child(
                    ui::well_box()
                        .max_w(rems(36.))
                        .px_3()
                        .py_2()
                        .text_color(ui::muted())
                        .child(why.clone()),
                )
                .child(
                    Button::new("database-design-retry")
                        .debug_selector(|| "database-design-retry".into())
                        .outline()
                        .xsmall()
                        .label(t("Retry"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.refresh_design(window, cx);
                        })),
                ),
            _ => div()
                .debug_selector(|| "database-design-loading".into())
                .flex_1()
                .p_4()
                .child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(ui::muted())
                        .child(Spinner::new().small())
                        .child(t("Reading the table's design…")),
                ),
        };
        let page = v_flex()
            .flex_1()
            .min_h_0()
            .track_focus(&design.focus)
            .child(self.render_design_header(design, cx))
            .children(
                design
                    .design
                    .is_some()
                    .then(|| self.render_design_note(design)),
            )
            .child(body);
        self.design_keys(page, cx)
    }

    fn render_design_header(&self, design: &TableDesign, cx: &mut Context<Self>) -> Div {
        let count = design.count();
        let can = design.can_change();
        let typing = design.typing.as_ref().is_some_and(|typing| typing.touched);
        let tight = self.is_toolbar_tight();
        let button = |id: &'static str, icon, label: &'static str| {
            let button = Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .small()
                .icon(Icon::new(icon));
            match tight {
                true => button.tooltip(t(label)),
                false => button.label(t(label)),
            }
        };
        let name = Cell {
            line: Line::Table,
            field: Field::Name,
        };
        h_flex()
            .flex_none()
            .px_3()
            .py_2()
            .gap_1p5()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .text_size(rems(13. / 16.))
                    .child(
                        div()
                            .flex_none()
                            .text_color(ui::muted())
                            .child(format!("{}.", design.schema)),
                    )
                    .child(
                        self.render_cell(design, name, true, cx)
                            .max_w(rems(240. / 16.))
                            .h(rems(26. / 16.))
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .when(design.is_cell_changed(name), |row| {
                        row.child(self.render_undo(Line::Table, "database-design-undo-name", cx))
                    }),
            )
            .child(
                button("database-design-add", IconName::Plus, "Add column")
                    .disabled(!can)
                    .on_click(cx.listener(|this, _, window, cx| this.add_in_design(window, cx))),
            )
            .child(
                button("database-design-discard", IconName::Undo2, "Discard all")
                    .disabled(!can || count == 0)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.discard_design(window, cx);
                    })),
            )
            .child(
                Button::new("database-design-refresh")
                    .debug_selector(|| "database-design-refresh".into())
                    .small()
                    .icon(Icon::new(IconName::RefreshCw))
                    .loading(design.reading.is_some() && design.design.is_some())
                    .disabled(design.reading.is_some())
                    .map(|button| match design.state {
                        Read::Fresh => button.ghost().tooltip(t("Read the design again")),
                        _ => button.outline().label(t("Refresh")),
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.refresh_design(window, cx);
                    })),
            )
            .child(
                Button::new("database-design-review")
                    .debug_selector(|| "database-design-review".into())
                    .primary()
                    .small()
                    .icon(Icon::new(IconName::ListChecks))
                    .label(t("Review changes ({count})").replace("{count}", &count.to_string()))
                    .disabled(!can || count == 0 && !typing)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.review_design(window, cx);
                    })),
            )
    }

    fn render_design_note(&self, design: &TableDesign) -> Div {
        let about = match (&design.note, design.fixed) {
            (Some(note), _) => note.render(),
            (None, Some(what)) => line(IconName::Lock, ui::warning(), words::table(what).into())
                .debug_selector(|| "database-design-fixed".into()),
            (None, None) => line(
                IconName::Table,
                ui::muted(),
                t("Nothing changes in the table until you review the changes and run their script.")
                    .into(),
            ),
        };
        h_flex()
            .debug_selector(|| "database-design-note".into())
            .flex_none()
            .px_3()
            .pb_2()
            .child(about)
    }

    fn render_columns(&self, design: &TableDesign, found: &Design, cx: &mut Context<Self>) -> Div {
        let count = found.columns.len() + design.changes.added().count();
        let head = h_flex()
            .flex_none()
            .h(rems(HEAD / 16.))
            .px_1()
            .gap_1()
            .text_xs()
            .text_color(ui::muted())
            .child(wide(MARK))
            .child(share(1.4).px_2().child(t("Column")))
            .child(share(1.1).px_2().child(t("Type")))
            .child(wide(NULL).text_center().child("NULL"))
            .child(share(1.).px_2().truncate().child(t("Default value")))
            .child(wide(ABOUT));
        let rows = uniform_list(
            "database-design-rows",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| this.render_design_rows(range, cx)),
        );
        // On the same scroll as the rows, but never out of view.
        let acts = uniform_list(
            "database-design-acts",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| {
                let Some(design) = this.design() else {
                    return Vec::new();
                };
                let lines = design.lines().into_iter().enumerate();
                let lines = lines.skip(range.start).take(range.len());
                lines
                    .map(|(at, line)| this.render_design_act(design, at, line, cx))
                    .collect()
            }),
        );
        let columns = div()
            .id("database-design-across")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .child(
                v_flex()
                    .size_full()
                    .min_w(rems(LEAST / 16.))
                    .child(head)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(rows.size_full().track_scroll(&design.scroll)),
                    ),
            );
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .mx_3()
            .mb_3()
            .px_1()
            .pt_1()
            .flex()
            .rounded_lg()
            .overflow_hidden()
            .bg(ui::popover_bg())
            .child(columns)
            .child(
                wide(ACTS)
                    .h_full()
                    .pt(rems(HEAD / 16.))
                    .child(acts.size_full().track_scroll(&design.scroll)),
            )
            .vertical_scrollbar(&design.scroll)
    }

    fn render_design_rows(
        &self,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let Some(design) = self.design() else {
            return Vec::new();
        };
        let lines = design.lines().into_iter().enumerate();
        let lines = lines.skip(range.start).take(range.len());
        lines
            .map(|(at, line)| self.render_design_row(design, at, line, cx))
            .collect()
    }

    fn render_design_row(
        &self,
        design: &TableDesign,
        at: usize,
        line: Line,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let column = match (line, &design.design) {
            (Line::Column(at), Some(found)) => found.columns.get(at),
            _ => None,
        };
        let dropped = design.is_dropped(line);
        let added = matches!(line, Line::Added(_));
        let cell = |field| Cell { line, field };
        let mark = match (added, dropped, is_changed(design, line)) {
            (true, ..) => Some((IconName::Plus, ui::success(), "New column")),
            (_, true, _) => Some((IconName::Trash, ui::danger(), "This column is dropped")),
            (_, _, true) => Some((IconName::Pencil, ui::accent(), "Changed column")),
            _ => None,
        };
        let mark = mark.map(|(icon, tone, tip)| {
            div()
                .id("mark")
                .debug_selector(move || format!("database-design-mark-{at}"))
                .child(Icon::new(icon).xsmall().text_color(tone))
                .tooltip(move |window, cx| ui::tooltip(t(tip)).build(window, cx))
        });
        h_flex()
            .id(("database-design-row", at))
            .debug_selector(move || format!("database-design-row-{at}"))
            .w_full()
            .h(rems(ROW / 16.))
            .px_1()
            .gap_1()
            .rounded(rems(ui::ISLAND_ROW / 16.))
            .text_size(rems(13. / 16.))
            .hover(|row| row.bg(ui::surface_hover()))
            .child(wide(MARK).flex().justify_center().children(mark))
            .child(share(1.4).child(self.render_cell(design, cell(Field::Name), false, cx)))
            .child(share(1.1).child(self.render_cell(design, cell(Field::Type), false, cx)))
            .child(wide(NULL).flex().justify_center().child(self.render_null(
                design,
                cell(Field::Null),
                at,
                cx,
            )))
            .child(share(1.).child(self.render_cell(design, cell(Field::Default), false, cx)))
            .child(
                wide(ABOUT)
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(column.map(|column| marks(column, at)))
                    .child(div().flex_1())
                    .children(self.render_dependents(design, line, at)),
            )
    }

    /// Undo what a row has, or else drop its column.
    fn render_design_act(
        &self,
        design: &TableDesign,
        at: usize,
        line: Line,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let act = if is_changed(design, line) || design.is_dropped(line) {
            self.render_undo(line, "database-design-undo", cx)
        } else {
            let lock = design.drop_lock(line);
            Button::new("drop")
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::Trash))
                .disabled(lock.is_some() || !design.can_change())
                .tooltip(lock.unwrap_or_else(|| t("Drop this column").into()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.drop_in_design(line, window, cx);
                }))
        };
        h_flex()
            .id(("database-design-act", at))
            .debug_selector(move || format!("database-design-act-{at}"))
            .w_full()
            .h(rems(ROW / 16.))
            .justify_center()
            .child(act)
    }

    fn render_undo(&self, line: Line, id: &'static str, cx: &mut Context<Self>) -> Button {
        let tip = match line {
            Line::Table => "Undo the table's new name",
            _ => "Undo the changes of this column",
        };
        Button::new(id)
            .debug_selector(move || id.into())
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Undo2))
            .tooltip(t(tip))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.undo_in_design(line, window, cx);
            }))
    }

    /// One with a text, or the field over it.
    fn render_cell(
        &self,
        design: &TableDesign,
        cell: Cell,
        fits: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let field = match cell.field {
            Field::Name => "name",
            Field::Type => "type",
            Field::Null => "null",
            Field::Default => "default",
        };
        let place = match cell.line {
            Line::Table => "table".to_owned(),
            Line::Column(at) => at.to_string(),
            Line::Added(at) => format!("new-{at}"),
        };
        let name = format!("database-design-{field}-{place}");
        let selector = name.clone();
        let frame = h_flex()
            .id(SharedString::from(name))
            .debug_selector(move || selector.clone())
            .h_full()
            .min_h(rems(24. / 16.))
            .when(!fits, |frame| frame.w_full())
            .min_w_0()
            .map(|frame| if fits { frame.px_1() } else { frame.px_2() })
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(transparent_black());
        let typing = design.typing.as_ref().filter(|typing| typing.cell == cell);
        if let Some(typing) = typing {
            return frame
                .when(fits, |frame| frame.w(rems(240. / 16.)))
                .bg(ui::well())
                .border_color(ui::accent())
                // Or the grid would take the keyboard back.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(&typing.input).appearance(false).xsmall().p_0())
                .when(cell.field == Field::Type, |frame| {
                    frame.children(self.render_types(design, cx))
                });
        }
        let (text, lock) = (design.text(cell), design.lock(cell));
        let changed = design.is_cell_changed(cell);
        let bad = cell.field == Field::Type && design.bad.contains_key(&cell.line);
        let wrong = bad || design.wrong == Some(cell);
        let dropped = design.is_dropped(cell.line);
        let hint = match cell.field {
            Field::Name if text.is_empty() => Some("without a name"),
            _ => None,
        };
        let mut tip = Vec::new();
        if changed {
            let before = match design.before(cell) {
                before if before.is_empty() => t("nothing").to_owned(),
                before => before,
            };
            tip.push(t("Before: {value}").replace("{value}", &before));
        }
        tip.extend(lock.clone());
        frame
            .cursor_pointer()
            .when(cell.field != Field::Name, |frame| {
                frame.font_family(ui::mono()).text_size(ui::code_rems(12.))
            })
            .text_color(if dropped || lock.is_some() {
                ui::muted()
            } else {
                ui::fg()
            })
            .hover(|cell| cell.border_color(ui::border()))
            .when(design.cursor == Some(cell), |cell| {
                cell.border_color(ui::border_strong())
            })
            .when(changed, |cell| {
                cell.bg(ui::accent().opacity(0.14))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(dropped, |cell| {
                cell.bg(ui::danger().opacity(0.08)).line_through()
            })
            .when(wrong, |cell| cell.border_color(ui::danger()))
            .child(div().min_w_0().truncate().map(|label| match hint {
                Some(hint) => label.italic().text_color(ui::faint()).child(t(hint)),
                None => label.child(preview(&text)),
            }))
            .when(wrong, |cell| {
                cell.child(
                    Icon::new(IconName::CircleAlert)
                        .xsmall()
                        .text_color(ui::danger()),
                )
            })
            // Nothing else says that it is one.
            .when(fits && !wrong && lock.is_none(), |cell| {
                cell.child(Icon::new(IconName::Pencil).xsmall().text_color(ui::faint()))
            })
            .when(lock.is_some() && !dropped, |cell| {
                cell.child(Icon::new(IconName::Lock).xsmall().text_color(ui::faint()))
            })
            .when(!tip.is_empty(), |cell| {
                let tip = tip.join("\n");
                cell.tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_design_cell(cell, window, cx);
            }))
    }

    fn render_null(
        &self,
        design: &TableDesign,
        cell: Cell,
        at: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let lock = design.lock(cell);
        let changed = design.is_cell_changed(cell);
        let mut tip = Vec::new();
        if changed {
            tip.push(t("Before: {value}").replace("{value}", &design.before(cell)));
        }
        tip.extend(lock.clone());
        let locked = lock.is_some() || design.is_dropped(cell.line) || !design.can_change();
        h_flex()
            .id("null")
            .debug_selector(move || format!("database-design-null-{at}"))
            .justify_center()
            .size(rems(24. / 16.))
            .rounded_md()
            .border_1()
            .border_color(if design.cursor == Some(cell) {
                ui::border_strong()
            } else {
                transparent_black()
            })
            .when(changed, |cell| cell.bg(ui::accent().opacity(0.14)))
            .when(!tip.is_empty(), |cell| {
                let tip = tip.join("\n");
                cell.tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
            })
            // The box has its own click while it isn't disabled.
            .when(locked, |place| {
                place.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_design_cell(cell, window, cx);
                }))
            })
            .child(
                Checkbox::new("box")
                    .small()
                    .checked(design.is_nullable(cell.line))
                    .disabled(locked)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_design_cell(cell, window, cx);
                    })),
            )
    }

    /// What depends on a column, on demand.
    fn render_dependents(
        &self,
        design: &TableDesign,
        line: Line,
        at: usize,
    ) -> Option<impl IntoElement + use<>> {
        let (Line::Column(column), Some(found)) = (line, &design.design) else {
            return None;
        };
        let all = found.dependents(column);
        if all.is_empty() {
            return None;
        }
        let title = t("What depends on {column}").replace("{column}", &found.columns[column].name);
        let trigger = Button::new("depends")
            .debug_selector(move || format!("database-design-depends-{at}"))
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Link))
            .label(all.len().to_string())
            .tooltip(title.clone());
        let list = Popover::new(("database-design-dependents", at))
            .trigger(trigger)
            .appearance(false)
            .content(move |_, _, cx| {
                ui::island(cx)
                    .debug_selector(|| "database-design-dependents".into())
                    .w(rems(320. / 16.))
                    .max_h(rems(280. / 16.))
                    .p_3()
                    .gap_1()
                    .flex()
                    .flex_col()
                    .text_xs()
                    .child(div().text_color(ui::muted()).child(title.clone()))
                    .child(
                        v_flex()
                            .id("database-design-dependents-list")
                            .min_h_0()
                            .overflow_y_scroll()
                            .gap_1()
                            .children(
                                all.iter()
                                    .map(|one| words::dependents(std::slice::from_ref(one))),
                            ),
                    )
            });
        Some(list)
    }

    /// The types to pick from, under the open cell.
    fn render_types(&self, design: &TableDesign, cx: &mut Context<Self>) -> Option<Deferred> {
        let offered = design.offered(cx);
        let typing = design.typing.as_ref()?;
        if offered.is_empty() {
            return None;
        }
        let list = ui::island(cx)
            .debug_selector(|| "database-design-types".into())
            .occlude()
            .w(rems(220. / 16.))
            .child(
                v_flex()
                    .id("database-design-types-list")
                    .max_h(rems(OFFERED * 28. / 16.))
                    .overflow_y_scroll()
                    .p(rems(6. / 16.))
                    .children(offered.into_iter().enumerate().map(|(at, kind)| {
                        let picked = kind.clone();
                        h_flex()
                            .id(("database-design-offer", at))
                            .debug_selector(move || format!("database-design-offer-{at}"))
                            .flex_none()
                            .h(rems(26. / 16.))
                            .px_2()
                            .rounded(rems(ui::ISLAND_ROW / 16.))
                            .cursor_pointer()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(12.))
                            .text_color(ui::fg())
                            .hover(|row| row.bg(ui::surface_hover()))
                            .when(typing.offered == Some(at), |row| {
                                row.bg(ui::surface_hover())
                            })
                            // On the press: the field would lose the keyboard,
                            // and with it what was typed would be kept.
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    window.prevent_default();
                                    this.choose_type(&picked, window, cx);
                                }),
                            )
                            .child(kind)
                    })),
            );
        let under = div()
            .absolute()
            .left_0()
            .top(rems(28. / 16.))
            .child(anchored().snap_to_window_with_margin(px(8.)).child(list));
        Some(deferred(under).with_priority(1))
    }
}

/// What a column is besides its type.
fn marks(column: &Column, at: usize) -> Div {
    let mark = |name: &'static str, icon, tone, tip: String| {
        div()
            .id(name)
            .debug_selector(move || format!("database-design-{name}-{at}"))
            .flex_none()
            .child(Icon::new(icon).xsmall().text_color(tone))
            .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
    };
    let key = column.in_primary_key.then(|| {
        let tip = t("In the primary key").into();
        mark("key", IconName::KeyRound, ui::champagne(), tip)
    });
    let identity = column.identity.as_ref().map(|identity| {
        let tip = t("Identity: starts at {seed} and goes by {step}")
            .replace("{seed}", &identity.seed)
            .replace("{step}", &identity.increment);
        mark("identity", IconName::Hash, ui::muted(), tip)
    });
    let computed = column.computed.as_ref().map(|computed| {
        let tip = match &computed.definition {
            Some(definition) => t("Calculated: {definition}").replace("{definition}", definition),
            None => t("Calculated").into(),
        };
        mark("computed", IconName::SquareFunction, ui::purple(), tip)
    });
    h_flex()
        .gap_1()
        .children(key)
        .children(identity)
        .children(computed)
}
