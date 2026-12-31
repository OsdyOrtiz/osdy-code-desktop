//! The search's panel: over the right of what is shown, as the history's.

use std::ops::Range;

use gentle_core::sql::catalog::Kind;
use gentle_core::sql::search::{MOST, What};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::design::grouped;
use super::super::explorer::icon;
use super::super::results::preview;
use super::super::view::DatabaseView;
use super::{Answer, Row, State, near, places};
use crate::shared::i18n::t;
use crate::shared::ui;

actions!(
    database_search,
    [PrevMatch, NextMatch, OpenMatch, CloseSearch]
);

const CONTEXT: &str = "GentleDatabaseSearch";
/// In px at 100 %.
const WIDTH: f32 = 480.;
const ROW: f32 = 26.;

pub(in super::super) fn bind_keys(cx: &mut App) {
    // The search field has the keyboard, and its own meaning for these.
    let context = Some("GentleDatabaseSearch > Input");
    cx.bind_keys([
        KeyBinding::new("up", PrevMatch, context),
        KeyBinding::new("down", NextMatch, context),
        KeyBinding::new("enter", OpenMatch, context),
        KeyBinding::new("escape", CloseSearch, context),
    ]);
}

/// A text with what was searched marked.
fn marked(text: String, places: Vec<Range<usize>>) -> StyledText {
    let mark = HighlightStyle {
        background_color: Some(ui::accent().opacity(0.22)),
        color: Some(ui::fg()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..HighlightStyle::default()
    };
    StyledText::new(text).with_highlights(places.into_iter().map(|place| (place, mark)))
}

fn count(one: &'static str, many: &'static str, count: usize) -> String {
    t(if count == 1 { one } else { many }).replace("{count}", &grouped(count as u64))
}

fn kind(kind: Kind) -> &'static str {
    t(match kind {
        Kind::Table => "table",
        Kind::View => "view",
        Kind::Procedure => "procedure",
        Kind::Function => "function",
        _ => "trigger",
    })
}

impl DatabaseView {
    pub(in super::super) fn render_search_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("database-search")
            .debug_selector(|| "database-search".into())
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::CodeXml))
            .selected(self.search.open)
            .tooltip(t("Search in the code"))
            .on_click(cx.listener(|this, _, window, cx| match this.search.open {
                true => this.close_search(window, cx),
                false => this.open_search(None, None, window, cx),
            }))
    }

    /// Over the right of what is shown, while it is open.
    pub(in super::super) fn render_search_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.search.open {
            return None;
        }
        let header = h_flex()
            .flex_none()
            .px(rems(10. / 16.))
            .pt(rems(10. / 16.))
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .text_size(rems(13. / 16.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("Search in the code")),
            )
            .child(div().flex_1())
            .child(self.render_searched_database(cx))
            .child(
                Button::new("database-search-close")
                    .debug_selector(|| "database-search-close".into())
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(t("Close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx))),
            );
        let panel = ui::island(cx)
            .debug_selector(|| "database-search-panel".into())
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &PrevMatch, _, cx| this.move_in_search(false, cx)))
            .on_action(cx.listener(|this, _: &NextMatch, _, cx| this.move_in_search(true, cx)))
            .on_action(cx.listener(|this, _: &OpenMatch, window, cx| {
                this.enter_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseSearch, window, cx| {
                this.close_search(window, cx);
            }))
            .occlude()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(ui::search_well(&self.search.input).flex_none())
            .child(self.render_found(cx));
        Some(
            div()
                .absolute()
                .top_0()
                .bottom_3()
                .right_3()
                .left_3()
                .flex()
                .justify_end()
                .child(
                    div()
                        .h_full()
                        .w(rems(WIDTH / 16.))
                        .max_w_full()
                        .child(ui::popover_in("database-search-in", panel)),
                ),
        )
    }

    fn render_searched_database(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = self.search.database.clone();
        let label = chosen.clone().unwrap_or_else(|| t("Database").into());
        let view = cx.weak_entity();
        Button::new("database-search-in-database")
            .debug_selector(|| "database-search-in-database".into())
            .outline()
            .xsmall()
            .icon(Icon::new(IconName::Database))
            .child(div().max_w(rems(180. / 16.)).truncate().child(label))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, window, cx| {
                let height = rems(280. / 16.).to_pixels(window.rem_size());
                let menu = menu.scrollable(true).max_h(height);
                let Some(this) = view.upgrade() else {
                    return menu;
                };
                let mut names = this.read(cx).databases.names();
                if names.is_empty() {
                    names.extend(chosen.clone());
                }
                names.into_iter().fold(menu, |menu, name| {
                    let (view, to) = (view.clone(), name.clone());
                    menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(chosen.as_ref() == Some(&name))
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.search_in(to.clone(), cx);
                                    let input = this.search.input.clone();
                                    input.update(cx, |input, cx| input.focus(window, cx));
                                });
                            }),
                    )
                })
            })
    }

    fn render_found(&self, cx: &mut Context<Self>) -> AnyElement {
        let say = |icon, text: String| {
            v_flex()
                .flex_1()
                .items_center()
                .px_4()
                .py_8()
                .gap_2()
                .child(Icon::new(icon).text_color(ui::faint()))
                .child(
                    div()
                        .text_sm()
                        .text_center()
                        .text_color(ui::muted())
                        .child(text),
                )
        };
        let answer = match &self.search.state {
            State::Idle => {
                let text = "Searches the names of objects, columns and parameters, and the code of procedures, views, functions and triggers. The text is taken as it is, without wildcards.";
                return say(IconName::CodeXml, t(text).into()).into_any_element();
            }
            State::Stopped => {
                let text = t("The search was stopped. Press Enter to search again.");
                return say(IconName::Ban, text.into())
                    .debug_selector(|| "database-search-stopped".into())
                    .into_any_element();
            }
            State::Late => {
                let text = t(
                    "The search took too long and was stopped: not everything was looked at. Press Enter to search again.",
                );
                return say(IconName::TriangleAlert, text.into())
                    .debug_selector(|| "database-search-late".into())
                    .into_any_element();
            }
            State::Failed(why) => {
                let text = t("The search failed. Press Enter to search again.");
                return say(IconName::CircleAlert, text.into())
                    .debug_selector(|| "database-search-failed".into())
                    .child(
                        ui::well_box()
                            .px_3()
                            .py_2()
                            .text_color(ui::muted())
                            .child(why.clone()),
                    )
                    .into_any_element();
            }
            State::Searching => {
                return h_flex()
                    .debug_selector(|| "database-search-searching".into())
                    .flex_1()
                    .items_start()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .text_sm()
                    .text_color(ui::muted())
                    .child(Spinner::new().small())
                    .child(div().flex_1().child(t("Searching…")))
                    .child(
                        Button::new("database-search-stop")
                            .debug_selector(|| "database-search-stop".into())
                            .ghost()
                            .xsmall()
                            .label(t("Stop"))
                            .on_click(cx.listener(|this, _, _, cx| this.stop_search(cx))),
                    )
                    .into_any_element();
            }
            State::Done(answer) => answer,
        };
        let hidden = (answer.found.hidden > 0).then(|| {
            count(
                "{count} definition wasn't searched: it is encrypted or this login can't read it.",
                "{count} definitions weren't searched: they are encrypted or this login can't read them.",
                answer.found.hidden,
            )
        });
        let note = |text: String, tone| div().text_xs().text_color(tone).child(text);
        if answer.rows.is_empty() {
            let database = self.search.database.as_deref().unwrap_or_default();
            let text = t("Nothing in {database} has “{text}”.")
                .replace("{database}", database)
                .replace("{text}", &preview(&answer.text));
            return say(IconName::Search, text)
                .debug_selector(|| "database-search-nothing".into())
                .children(hidden.map(|text| note(text, ui::warning()).text_center()))
                .into_any_element();
        }
        let found = count(
            "{count} match",
            "{count} matches",
            answer.found.matches.len(),
        );
        let objects = count("in {count} object", "in {count} objects", answer.objects());
        let more = answer.found.more.then(|| {
            t("There are more than {count}: these are the first ones. Type more to narrow it down.")
                .replace("{count}", &grouped(MOST as u64))
        });
        let summary = v_flex()
            .flex_none()
            .px_3()
            .pb_1p5()
            .gap_0p5()
            .child(note(format!("{found} {objects}"), ui::muted()))
            .children(more.map(|text| {
                note(text, ui::warning()).debug_selector(|| "database-search-more".into())
            }))
            .children(hidden.map(|text| {
                note(text, ui::warning()).debug_selector(|| "database-search-hidden".into())
            }));
        let rows = uniform_list(
            "database-search-rows",
            answer.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let Some(answer) = this.search.answer() else {
                    return Vec::new();
                };
                range
                    .map(|at| this.render_found_row(&answer, at, cx))
                    .collect::<Vec<_>>()
            }),
        );
        v_flex()
            .flex_1()
            .min_h_0()
            .child(summary)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        rows.size_full()
                            .px(rems(6. / 16.))
                            .pb(rems(6. / 16.))
                            .track_scroll(&self.search.scroll),
                    )
                    .vertical_scrollbar(&self.search.scroll),
            )
            .into_any_element()
    }

    fn render_found_row(
        &self,
        answer: &Answer,
        at: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let row = h_flex()
            .id(("database-search-row", at))
            .debug_selector(move || format!("database-search-row-{at}"))
            .w_full()
            .h(rems(ROW / 16.))
            .px_2()
            .gap_2()
            .rounded(rems(ui::ISLAND_ROW / 16.))
            .cursor_pointer()
            .hover(|row| row.bg(ui::surface_hover()))
            .when(at == self.search.cursor, |row| row.bg(ui::surface_hover()))
            .on_click(cx.listener(move |this, _, window, cx| this.open_match(at, window, cx)));
        let typed = &*answer.text;
        let label = |text: &'static str| {
            div()
                .flex_none()
                .text_xs()
                .text_color(ui::muted())
                .child(text)
        };
        let name = |name: &str, marks: bool| {
            let name = preview(name);
            let places = if marks {
                places(&name, typed)
            } else {
                Vec::new()
            };
            div()
                .min_w_0()
                .truncate()
                .text_size(rems(13. / 16.))
                .text_color(ui::fg())
                .child(marked(name, places))
        };
        let what = |at: &usize| &answer.found.matches[*at].what;
        match &answer.rows[at] {
            Row::Object { at, named } => {
                let node = &answer.found.matches[*at].node;
                let (icon, tone) = icon(node.kind(), false);
                row.child(Icon::new(icon).small().text_color(tone))
                    .child(name(&node.label(), *named).font_weight(FontWeight::MEDIUM))
                    .child(label(kind(node.kind())))
            }
            Row::Member { at } => {
                let (kind, member, marks) = match what(at) {
                    What::Column(name) => (t("column"), name.as_str(), true),
                    What::Parameter(name) => (t("parameter"), name.as_str(), true),
                    What::Code(code) => {
                        let member = code.member.as_deref().unwrap_or_default();
                        (t("in its definition"), member, false)
                    }
                    What::Name => return row,
                };
                row.pl(rems(30. / 16.))
                    .child(name(member, marks))
                    .child(label(kind))
            }
            Row::Line { at, line } => {
                let What::Code(code) = what(at) else {
                    return row;
                };
                let line = &code.lines[*line];
                let (text, places) = near(&line.text, typed);
                let whole = line.text.clone();
                row.pl(rems(22. / 16.))
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.))
                    .child(
                        div()
                            .flex_none()
                            .min_w(rems(28. / 16.))
                            .text_right()
                            .text_color(ui::faint())
                            .child(line.number.to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(ui::muted())
                            .child(marked(text, places)),
                    )
                    .tooltip(move |window, cx| ui::tooltip(whole.clone()).build(window, cx))
            }
            Row::Rest { at } => {
                let What::Code(code) = what(at) else {
                    return row;
                };
                let more = code.count.saturating_sub(code.lines.len());
                let text = if code.lines.is_empty() {
                    t("The server found it in the code.").to_owned()
                } else if more > 0 {
                    count("{count} more line", "{count} more lines", more)
                } else {
                    t("It is very long: there may be more after what was read.").to_owned()
                };
                row.pl(rems(30. / 16.))
                    .text_xs()
                    .text_color(ui::muted())
                    .child(div().min_w_0().truncate().child(text))
            }
        }
    }
}
