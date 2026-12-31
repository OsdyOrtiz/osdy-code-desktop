//! What a diagram's tab shows: its header, the list of tables to choose from
//! and the canvas, or why there is none.

use std::ops::Range;

use gentle_core::sql::schema::Kind;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::edits::line;
use super::super::names::Names;
use super::super::view::DatabaseView;
use super::{Chosen, Diagram, Table};
use crate::shared::i18n::t;
use crate::shared::ui;

actions!(
    database_diagram,
    [PrevTable, NextTable, ShowTable, CloseTables]
);

const CONTEXT: &str = "GentleDatabaseTables";
pub(super) const SEARCH: &str = "Search tables";
/// In px at 100 %.
const ROW: f32 = 30.;

pub(in super::super) fn bind_keys(cx: &mut App) {
    // The search field has the keyboard, and its own meaning for these.
    let context = Some("GentleDatabaseTables > Input");
    cx.bind_keys([
        KeyBinding::new("up", PrevTable, context),
        KeyBinding::new("down", NextTable, context),
        KeyBinding::new("enter", ShowTable, context),
        KeyBinding::new("escape", CloseTables, context),
    ]);
}

impl Diagram {
    /// The tables the search leaves, with how many columns each has.
    fn listed(&self, cx: &App) -> Vec<(Table, usize)> {
        let written = self.search.read(cx).value();
        let typed = written.trim().to_lowercase();
        let Some(drawing) = &self.drawing else {
            return Vec::new();
        };
        let tables = drawing.schema.objects.iter();
        let mut listed: Vec<_> = tables
            .filter(|object| object.kind == Kind::Table)
            .map(|object| {
                let table = (object.schema.clone(), object.name.clone());
                (table, object.columns.len())
            })
            .filter(|((schema, name), _)| {
                format!("{schema}.{name}").to_lowercase().contains(&typed)
            })
            .collect();
        // The first is what Enter shows.
        listed.sort_by_key(|((_, name), _)| name != written.trim());
        listed
    }
}

impl DatabaseView {
    fn list_tables(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(diagram) = self.diagram_mut() else {
            return;
        };
        if std::mem::replace(&mut diagram.listing, open) == open {
            return;
        }
        diagram.cursor = 0;
        let search = diagram.search.clone();
        if open {
            search.update(cx, |search, cx| {
                search.set_value("", window, cx);
                search.focus(window, cx);
            });
        } else {
            self.focus_page(window, cx);
        }
        cx.notify();
    }

    fn move_in_tables(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.diagram().map_or(0, |d| d.listed(cx).len());
        if let Some(diagram) = self.diagram_mut().filter(|_| count > 0) {
            let step = if forward { 1 } else { count - 1 };
            diagram.cursor = (diagram.cursor + step) % count;
            let nearest = ScrollStrategy::Nearest;
            diagram.scroll.scroll_to_item(diagram.cursor, nearest);
            cx.notify();
        }
    }

    pub(in super::super) fn render_diagram(
        &self,
        diagram: &Diagram,
        cx: &mut Context<Self>,
    ) -> Div {
        let empty = |icon, text: &'static str| {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .child(Icon::new(icon).text_color(ui::faint()))
                .child(div().text_sm().text_color(ui::muted()).child(t(text)))
        };
        let body = match (&diagram.drawing, self.names(&diagram.database)) {
            (Some(drawing), _)
                if !drawing.tables.is_empty() || !drawing.schema.objects.is_empty() =>
            {
                div()
                    .flex_1()
                    .min_h_0()
                    .mx_3()
                    .mb_3()
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(ui::well())
                    .child(drawing.panel.clone())
            }
            (Some(_), _) => empty(IconName::Table, "This database has no tables.")
                .debug_selector(|| "database-diagram-empty".into()),
            (None, Some(Names::Loading | Names::Ready { .. })) => div()
                .debug_selector(|| "database-diagram-loading".into())
                .flex_1()
                .p_4()
                .child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(ui::muted())
                        .child(Spinner::new().small())
                        .child(t("Reading the tables…")),
                ),
            (None, _) => empty(IconName::CircleAlert, "The tables couldn't be read.")
                .debug_selector(|| "database-diagram-failed".into())
                .child(
                    Button::new("database-diagram-retry")
                        .debug_selector(|| "database-diagram-retry".into())
                        .outline()
                        .xsmall()
                        .label(t("Retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.ask_names_again(cx))),
                ),
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .track_focus(&diagram.focus)
            .child(self.render_diagram_header(diagram, cx))
            .when(
                diagram.drawing.is_some() && self.names_are_old(&diagram.database),
                |page| {
                    let text =
                        "The database couldn't be read again: this may not be how it is now.";
                    let retry = Button::new("database-diagram-old-retry")
                        .debug_selector(|| "database-diagram-old-retry".into())
                        .outline()
                        .xsmall()
                        .label(t("Retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.ask_names_again(cx)));
                    page.child(
                        h_flex()
                            .debug_selector(|| "database-diagram-old".into())
                            .flex_none()
                            .px_3()
                            .pb_2()
                            .gap_1p5()
                            .child(line(IconName::TriangleAlert, ui::warning(), t(text).into()))
                            .child(retry),
                    )
                },
            )
            .child(body)
    }

    fn render_diagram_header(&self, diagram: &Diagram, cx: &mut Context<Self>) -> Div {
        let ready = diagram.drawing.is_some();
        let button = |id: &'static str, label: &'static str| {
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .small()
                .label(t(label))
                .disabled(!ready)
        };
        let selected = diagram.selected.clone();
        let copy = Button::new("database-diagram-copy")
            .debug_selector(|| "database-diagram-copy".into())
            .ghost()
            .small()
            .icon(Icon::new(IconName::Copy))
            .tooltip(t("Copy as Mermaid"))
            .disabled(!ready)
            .on_click(cx.listener(|this, _, window, cx| this.copy_diagram(window, cx)));
        h_flex()
            .flex_none()
            .px_3()
            .py_2()
            .gap_1p5()
            .child(self.render_table_list(diagram, cx))
            .child(
                button("database-diagram-all", "Every table")
                    .selected(matches!(diagram.chosen, Chosen::All))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_tables(Chosen::All, window, cx);
                    })),
            )
            .child(
                button("database-diagram-related", "Related")
                    .tooltip(t("Only the selected table and the ones related to it"))
                    .selected(matches!(diagram.chosen, Chosen::Around(_)))
                    .disabled(selected.is_none())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(table) = &selected {
                            this.choose_tables(Chosen::Around(table.clone()), window, cx);
                        }
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_right()
                    .text_color(ui::muted())
                    .children(diagram.status()),
            )
            .child(copy)
    }

    fn render_table_list(&self, diagram: &Diagram, cx: &mut Context<Self>) -> impl IntoElement {
        let trigger = Button::new("database-diagram-tables")
            .debug_selector(|| "database-diagram-tables".into())
            .outline()
            .small()
            .icon(Icon::new(IconName::Search))
            .label(t("Tables…"))
            .tooltip(t("Search a table and choose which are drawn"))
            .disabled(diagram.drawing.is_none())
            .dropdown_caret(true);
        let (view, weak) = (cx.entity(), cx.weak_entity());
        Popover::new("database-diagram-list")
            .trigger(trigger)
            .open(diagram.listing)
            .track_focus(&diagram.search.focus_handle(cx))
            .on_open_change(move |open, window, cx| {
                let _ = weak.update(cx, |this, cx| this.list_tables(*open, window, cx));
            })
            .appearance(false)
            .content(move |_, _, cx| view.update(cx, |this, cx| this.render_tables(cx)))
    }

    fn render_tables(&self, cx: &mut Context<Self>) -> Div {
        let Some(diagram) = self.diagram() else {
            return div();
        };
        let count = diagram.listed(cx).len();
        let rows = uniform_list(
            "database-diagram-rows",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| this.render_table_rows(range, cx)),
        );
        // As tall as its rows, up to a dozen.
        let height = rems(ROW * count.min(12) as f32 / 16.);
        ui::island(cx)
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &PrevTable, _, cx| this.move_in_tables(false, cx)))
            .on_action(cx.listener(|this, _: &NextTable, _, cx| this.move_in_tables(true, cx)))
            .on_action(cx.listener(|this, _: &ShowTable, window, cx| {
                let Some(diagram) = this.diagram() else {
                    return;
                };
                let listed = diagram.listed(cx);
                if let Some((table, _)) = listed.into_iter().nth(diagram.cursor) {
                    this.show_table(table, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CloseTables, window, cx| {
                this.list_tables(false, window, cx);
            }))
            .w(rems(360. / 16.))
            .child(ui::search_well(&diagram.search))
            .when(count == 0, |list| {
                let text = "No table matches.";
                list.child(
                    div()
                        .px_3()
                        .pb_3()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(t(text)),
                )
            })
            .when(count > 0, |list| {
                list.child(
                    div()
                        .relative()
                        .h(height)
                        .mb(rems(6. / 16.))
                        .child(
                            rows.size_full()
                                .px(rems(6. / 16.))
                                .track_scroll(&diagram.scroll),
                        )
                        .vertical_scrollbar(&diagram.scroll),
                )
            })
    }

    fn render_table_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let Some(diagram) = self.diagram() else {
            return Vec::new();
        };
        let listed = diagram.listed(cx).into_iter().enumerate();
        let rows = listed.skip(range.start).take(range.len());
        rows.map(|(at, (table, columns))| {
            let drawn = diagram.drawn().contains(&table);
            let (turned, chosen) = (table.clone(), table.clone());
            let text = t(if columns == 1 {
                "{count} column"
            } else {
                "{count} columns"
            });
            h_flex()
                .id(("database-diagram-table", at))
                .debug_selector(move || format!("database-diagram-table-{at}"))
                .w_full()
                .h(rems(ROW / 16.))
                .px_3()
                .gap_2()
                .rounded(rems(ui::ISLAND_ROW / 16.))
                .cursor_pointer()
                .hover(|row| row.bg(ui::surface_hover()))
                .when(at == diagram.cursor, |row| row.bg(ui::surface_hover()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.show_table(chosen.clone(), window, cx);
                }))
                .child(
                    div()
                        .flex_none()
                        .debug_selector(move || format!("database-diagram-box-{at}"))
                        // Its click isn't the row's.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            Checkbox::new(("database-diagram-box", at))
                                .small()
                                .checked(drawn)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.turn_table(turned.clone(), window, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(13. / 16.))
                        .child(format!("{}.{}", table.0, table.1)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(text.replace("{count}", &columns.to_string())),
                )
        })
        .collect()
    }
}
