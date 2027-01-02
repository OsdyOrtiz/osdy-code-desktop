//! The panel: the search, the groups, the list and the card of the chosen one,
//! beside the line it will be written in and never over it.

use gentle_core::sql::functions::{Card, Group, Ink, Need, Taken};
use gentle_core::sql::highlight::Part;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::design::grouped;
use super::super::results::preview;
use super::super::view::DatabaseView;
use super::{
    CONTEXT, CardDown, CardUp, CloseFunctions, NextFunction, NextGroup, Own, PrevFunction,
    PrevGroup, Spot, WriteFunction,
};
use crate::shared::i18n::t;
use crate::shared::{sql_colors, ui};

/// In px at 100 %.
const WIDTH: f32 = 880.;
const HEIGHT: f32 = 540.;
/// With less than this under the line, and more over it, it goes over.
const ROOM: f32 = 440.;
/// In a window narrower than this, the groups are a menu.
const NARROW: f32 = 840.;
const GROUPS: f32 = 188.;
const LIST: f32 = 288.;
const NARROW_LIST: f32 = 264.;
/// Between it and the window, and between it and the line.
const MARGIN: f32 = 8.;
const GAP: f32 = 6.;
/// The words of a list a card names before counting the rest.
const NAMED: usize = 7;

/// Where it goes in a window of `window`, in px at 100 %: as near the line as
/// it fits, in the editor's side of the screen when that is wide enough.
fn place(line: Bounds<f32>, editor: Bounds<f32>, window: Size<f32>) -> Bounds<f32> {
    let width = WIDTH.min(window.width - 2. * MARGIN);
    // The editor's own margins are of its panel too.
    let side = editor.origin.x - 12.;
    let fits = editor.size.width + 24. >= width + MARGIN;
    let least = if fits { side } else { MARGIN };
    let most = window.width - MARGIN - width;
    let below = window.height - MARGIN - line.bottom() - GAP;
    let above = line.origin.y - GAP - MARGIN;
    let down = below >= ROOM || below >= above;
    let height = HEIGHT.min(if down { below } else { above });
    let top = match down {
        true => line.bottom() + GAP,
        false => line.origin.y - GAP - height,
    };
    let left = (line.origin.x - 24.).max(least).min(most);
    Bounds::new(point(left, top), size(width, height))
}

fn mono(text: impl IntoElement, px_at_100: f32) -> Div {
    div()
        .font_family(ui::mono())
        .text_size(ui::code_rems(px_at_100))
        .child(text)
}

fn quiet(text: impl Into<SharedString>) -> Div {
    div().text_color(ui::muted()).child(text.into())
}

fn heading(text: &'static str) -> Div {
    quiet(t(text)).text_xs().font_weight(FontWeight::SEMIBOLD)
}

fn count(count: usize) -> String {
    t(if count == 1 {
        "{count} function"
    } else {
        "{count} functions"
    })
    .replace("{count}", &grouped(count as u64))
}

fn title(group: Option<Group>) -> &'static str {
    t(group.map_or("All of them", Group::title))
}

impl DatabaseView {
    pub(in super::super) fn render_functions(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let functions = &self.functions;
        functions.open?;
        let Spot { line, editor } = functions.spot?;
        let scale = window.rem_size() / px(16.);
        let plain = |length: Pixels| length / px(1.) / scale;
        let bounds = |b: Bounds<Pixels>| b.map(plain);
        let view = window.viewport_size().map(plain);
        let place = place(bounds(line), bounds(editor), view);
        let narrow = view.width < NARROW;
        let field = ui::field()
            .flex_1()
            .min_w_0()
            .rounded(rems(ui::ISLAND_ROW / 16.))
            .child(Icon::new(IconName::Search).xsmall().text_color(ui::muted()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&functions.input).appearance(false).small()),
            );
        let top = h_flex()
            .flex_none()
            .px_3()
            .pt_3()
            .pb_2()
            .gap_2()
            .child(field)
            .when(narrow, |top| top.child(self.render_group_menu(cx)));
        let list_width = if narrow { NARROW_LIST } else { LIST };
        let body = h_flex()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .when(!narrow, |body| body.child(self.render_groups(cx)))
            .child(
                div()
                    .flex_none()
                    .w(rems(list_width / 16.))
                    .h_full()
                    .pl(rems(if narrow { 12. } else { 6. } / 16.))
                    .pr_1p5()
                    .child(self.render_function_list(cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .ml_1()
                    .mr_3()
                    .children(functions.chosen().map(|card| self.render_card(card, cx))),
            );
        let panel = ui::island(cx)
            .debug_selector(|| "database-functions".into())
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &PrevFunction, _, cx| this.next_function(false, cx)))
            .on_action(cx.listener(|this, _: &NextFunction, _, cx| this.next_function(true, cx)))
            .on_action(cx.listener(|this, _: &PrevGroup, window, cx| {
                this.next_group(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextGroup, window, cx| {
                this.next_group(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CardUp, _, cx| this.scroll_card(false, cx)))
            .on_action(cx.listener(|this, _: &CardDown, _, cx| this.scroll_card(true, cx)))
            .on_action(cx.listener(|this, _: &WriteFunction, window, cx| {
                this.write_chosen(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseFunctions, window, cx| {
                this.close_functions(window, cx);
            }))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                // The menu of the groups is out of it.
                if this.open_menu.is_none() {
                    this.close_functions(window, cx);
                }
            }))
            .occlude()
            .w(rems(place.size.width / 16.))
            .h(rems(place.size.height / 16.))
            .flex()
            .flex_col()
            .text_size(rems(13. / 16.))
            .child(top)
            .child(body)
            .child(self.render_functions_foot());
        let at = place.origin.map(|length| px(length * scale));
        let panel = ui::popover_in("database-functions-in", panel);
        Some(deferred(anchored().position(at).child(panel)).into_any_element())
    }

    fn render_functions_foot(&self) -> Div {
        let doubt = match self.own_functions() {
            Own::Read { doubt, .. } if self.functions.group == Some(Group::Own) => doubt,
            _ => None,
        };
        let key = |keys: &'static str, does: &'static str| {
            let keys = h_flex().gap_1().children(keys.split(' ').map(ui::kbd));
            keys.flex_none().child(quiet(t(does)))
        };
        h_flex()
            .flex_none()
            .px(rems(18. / 16.))
            .pt_2()
            .pb_2p5()
            .gap_4()
            .text_xs()
            .child(
                div()
                    .debug_selector(|| "database-functions-count".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(ui::muted())
                    .child(count(self.functions.listed.len()))
                    .when_some(doubt, |text, doubt| {
                        let text = text.text_color(ui::warning());
                        text.child(format!(" · {}", t(doubt)))
                    }),
            )
            .child(key("↑ ↓", "choose"))
            .child(key("Tab", "group"))
            .child(key("↵", "write"))
            .child(key("Esc", "close"))
    }

    /// How many of `group` the search leaves, unless nobody knows.
    fn group_count(&self, group: Option<Group>) -> Option<usize> {
        let Some(group) = group else {
            return Some(self.functions.found.len());
        };
        let known = group != Group::Own || self.functions.own.is_some();
        known.then(|| self.functions.count(group))
    }

    fn render_groups(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let groups = [None].into_iter().chain(Group::ALL.map(Some));
        let rows = groups.enumerate().map(|(at, group)| {
            let chosen = group == self.functions.group;
            let count = self.group_count(group);
            let row = h_flex()
                .id(("database-functions-group", at))
                .debug_selector(move || format!("database-functions-group-{at}"))
                .flex_none()
                .min_h(rems(28. / 16.))
                .px_2()
                .py_1()
                .gap_2()
                .rounded(rems(ui::ISLAND_ROW / 16.))
                .line_height(relative(1.3))
                .cursor_pointer()
                .hover(|row| row.bg(ui::surface_hover()))
                .when(chosen, |row| {
                    row.bg(ui::selected()).font_weight(FontWeight::MEDIUM)
                })
                .when(count == Some(0), |row| row.text_color(ui::muted()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_group(group, window, cx);
                }))
                .child(div().flex_1().min_w_0().child(title(group)))
                .child(
                    quiet(count.map_or("—".into(), |count| count.to_string()))
                        .flex_none()
                        .text_xs(),
                );
            let line = (group == Some(Group::Own)).then(|| {
                let line = div().flex_none().h(px(1.)).mx_2().my_1();
                line.bg(ui::border())
            });
            v_flex().flex_none().children(line).child(row)
        });
        v_flex()
            .id("database-functions-groups")
            .flex_none()
            .w(rems(GROUPS / 16.))
            .h_full()
            .pl_3()
            .pr_1p5()
            .pb_2()
            .overflow_y_scroll()
            .children(rows)
    }

    fn render_group_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let named = |group: Option<Group>, count: Option<usize>| match count {
            Some(count) => format!("{} · {count}", title(group)),
            None => title(group).to_owned(),
        };
        let rows: Vec<_> = [None]
            .into_iter()
            .chain(Group::ALL.map(Some))
            .map(|group| (group, named(group, self.group_count(group))))
            .collect();
        let chosen = self.functions.group;
        let label = named(chosen, self.group_count(chosen));
        let view = cx.weak_entity();
        Button::new("database-functions-groups")
            .debug_selector(|| "database-functions-groups".into())
            .outline()
            .child(div().max_w(rems(170. / 16.)).truncate().child(label))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, cx| {
                let opened = cx.entity();
                let _ = view.update(cx, |this, cx| this.menu_opened(&opened, cx));
                rows.iter().cloned().fold(menu, |menu, (group, label)| {
                    let view = view.clone();
                    menu.item(PopupMenuItem::new(label).checked(group == chosen).on_click(
                        move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.choose_group(group, window, cx);
                            });
                        },
                    ))
                })
            })
    }

    fn render_function_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.functions.listed.is_empty() {
            return self.render_no_functions(cx).into_any_element();
        }
        let rows = list(
            self.functions.list.clone(),
            cx.processor(|this, at: usize, _, cx| this.render_function(at, cx)),
        );
        div()
            .relative()
            .size_full()
            .child(rows.size_full())
            .vertical_scrollbar(&self.functions.list)
            .into_any_element()
    }

    fn render_function(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(card) = (self.functions.listed.get(at)).map(|&at| &self.functions.cards[at])
        else {
            return div().into_any_element();
        };
        let typed = self.functions.input.read(cx).value();
        let mark = HighlightStyle {
            color: Some(ui::accent()),
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        let marks = card.matched(&typed).map(|range| (range, mark));
        let name = StyledText::new(card.name.clone()).with_highlights(marks);
        let what = match card.what.is_empty() {
            true => t("The database has no description of it.").to_owned(),
            false => preview(&card.what),
        };
        let chosen = at == self.functions.cursor;
        v_flex()
            .id(("database-function", at))
            .debug_selector(move || format!("database-function-{at}"))
            .w_full()
            .min_h(rems(44. / 16.))
            .px(rems(9. / 16.))
            .py_1()
            .border_1()
            .border_color(transparent_black())
            .rounded(rems(ui::ISLAND_ROW / 16.))
            .cursor_pointer()
            .hover(|row| row.bg(ui::surface_hover()))
            .when(chosen, |row| {
                row.bg(ui::surface_hover()).border_color(ui::accent())
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| this.point_at_function(at, cx)))
            .on_hover(cx.listener(|this, over: &bool, _, _| {
                if !over {
                    this.functions.pointed = None;
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.functions.cursor = at;
                this.write_chosen(window, cx);
            }))
            .child(mono(name, 12.5))
            .child(quiet(what).text_xs().line_height(relative(1.35)))
            .into_any_element()
    }

    /// Why there are none.
    fn render_no_functions(&self, cx: &mut Context<Self>) -> Div {
        let say = |text: String| {
            let text = div().w_full().font_weight(FontWeight::SEMIBOLD).child(text);
            v_flex()
                .debug_selector(|| "database-functions-none".into())
                .px_3()
                .py_6()
                .gap_2p5()
                .items_start()
                .child(text)
        };
        let typed = self.functions.input.read(cx).value();
        let typed = typed.trim();
        let own = self.functions.group == Some(Group::Own);
        let told = match self.own_functions() {
            Own::Off if own => {
                let text = "To see the functions of a database, connect to its server.";
                return say(t(text).into());
            }
            Own::Reading(database) if own => {
                let text = t("Reading the functions of {database}…");
                let text = text.replace("{database}", &database);
                return say(text).child(Spinner::new().small());
            }
            Own::Unread(database) if own => {
                let text = t("The functions of {database} couldn't be read.");
                let again = Button::new("database-functions-again")
                    .debug_selector(|| "database-functions-again".into())
                    .outline()
                    .small()
                    .label(t("Try again"))
                    .on_click(cx.listener(|this, _, _, cx| this.ask_names_again(cx)));
                return say(text.replace("{database}", &database)).child(again);
            }
            Own::Read { database, .. } if own && typed.is_empty() => {
                let text = t("{database} has no functions of its own.");
                return say(text.replace("{database}", &database));
            }
            _ => t("No function matches “{text}”").replace("{text}", &preview(typed)),
        };
        let clear = Button::new("database-functions-clear")
            .debug_selector(|| "database-functions-clear".into())
            .outline()
            .small()
            .label(t("Clear the search"))
            .on_click(cx.listener(|this, _, window, cx| {
                let input = this.functions.input.clone();
                input.update(cx, |input, cx| input.set_value("", window, cx));
                this.choose_group(None, window, cx);
            }));
        say(told)
            .child(quiet(t(
                "Try what it does: “date”, “round” or “join texts”.",
            )))
            .child(clear)
    }

    fn render_card(&self, card: &Card, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let set = sql_colors::chosen(cx).set();
        let (signature, inks) = card.signature();
        let inks = inks.into_iter().filter_map(|(range, ink)| {
            let style = match ink {
                Ink::Name => HighlightStyle {
                    color: Some(sql_colors::color(set, Part::Function, cx)),
                    font_weight: Some(FontWeight::BOLD),
                    ..HighlightStyle::default()
                },
                Ink::Bracket => ui::muted().into(),
                Ink::Text | Ink::Parameter => return None,
            };
            Some((range, style))
        });
        let signature = StyledText::new(signature).with_highlights(inks.collect::<Vec<_>>());
        let what = match card.what.is_empty() {
            true => quiet(t("The database has no description of it.")),
            false => div().child(card.what.clone()),
        };
        let parameters = match card.parameters.is_empty() {
            true => quiet(t("It takes no parameters.")),
            false => v_flex().child(heading("What it takes")).children(
                (card.parameters.iter().enumerate())
                    .map(|(at, parameter)| render_parameter(parameter, at > 0)),
            ),
        };
        let returns = h_flex()
            .items_start()
            .gap_2p5()
            .child(heading("Returns").flex_none())
            .child(
                mono(card.returns.clone(), 12.5)
                    .flex_1()
                    .min_w_0()
                    .text_color(ui::champagne()),
            );
        let example = card.example.map(|(script, result)| {
            let colors = sql_colors::highlights(script, set, cx);
            mono(StyledText::new(script).with_highlights(colors), 12.)
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(ui::well())
                .child(
                    h_flex()
                        .items_start()
                        .mt_1p5()
                        .pt_1p5()
                        .gap_2()
                        .border_t_1()
                        .border_color(ui::border())
                        .child(quiet("→").flex_none())
                        .child(div().flex_1().min_w_0().child(result)),
                )
        });
        let notes = [
            if card.table {
                t("It goes after FROM, like a table.")
            } else {
                ""
            },
            card.note,
        ];
        let notes = notes.into_iter().filter(|note| !note.is_empty());
        let since = (!card.since.is_empty())
            .then(|| t("Since SQL Server {version}").replace("{version}", card.since));
        let card = v_flex()
            .px(rems(18. / 16.))
            .py_4()
            .gap_3()
            .child(mono(signature, 13.))
            .child(what.text_sm())
            .child(parameters)
            .child(returns)
            .children(example)
            .children(notes.map(quiet))
            .children(since.map(|since| quiet(since).text_xs()));
        div()
            .relative()
            .size_full()
            .rounded(rems(ui::ISLAND_ROW / 16.))
            .bg(ui::surface())
            .overflow_hidden()
            .child(
                div()
                    .id("database-function-card")
                    .debug_selector(|| "database-function-card".into())
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.functions.card)
                    .child(card),
            )
            .vertical_scrollbar(&self.functions.card)
    }
}

fn render_parameter(parameter: &Taken, line: bool) -> Div {
    let need = match parameter.need {
        Need::Always => None,
        Need::Optional => Some("can be left out"),
        Need::Instead => Some("instead of *"),
    };
    // `day día · month mes · 6 más`, the words themselves in the text's color.
    let (mut words, mut marks) = (String::new(), Vec::new());
    for (at, word) in parameter.words.iter().enumerate() {
        if at > 0 {
            words.push_str(" · ");
        }
        if at == NAMED {
            let more = (parameter.words.len() - NAMED).to_string();
            words.push_str(&t("{count} more").replace("{count}", &more));
            break;
        }
        let start = words.len();
        words.push_str(word.word);
        marks.push((start..words.len(), HighlightStyle::from(ui::fg())));
        words.push_str(&format!(" {}", word.help));
    }
    v_flex()
        .py_1p5()
        .gap_0p5()
        .when(line, |row| {
            row.border_t_1().border_color(ui::border().opacity(0.7))
        })
        .child(
            h_flex()
                .items_start()
                .gap_2p5()
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_wrap()
                        .items_baseline()
                        .gap_x_2()
                        .child(
                            mono(parameter.name.clone(), 12.5).when(need.is_none(), |name| {
                                name.font_weight(FontWeight::SEMIBOLD)
                            }),
                        )
                        .children(need.map(|need| quiet(t(need)).text_xs())),
                )
                .child(
                    mono(parameter.kind.clone(), 12.)
                        .flex_1()
                        .min_w(rems(120. / 16.))
                        .text_right()
                        .text_color(ui::champagne()),
                ),
        )
        .children((!parameter.help.is_empty()).then_some(parameter.help))
        .children((!words.is_empty()).then(|| {
            let words = StyledText::new(words).with_highlights(marks);
            div().text_xs().text_color(ui::muted()).child(words)
        }))
}

#[cfg(test)]
mod tests {
    // Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
    use gpui_kit::{Bounds, point, size};

    use super::place;

    fn at(x: f32, y: f32, window: (f32, f32)) -> [f32; 4] {
        let line = Bounds::new(point(x, y), size(0., 20.));
        let editor = Bounds::new(point(292., 130.), size(window.0 - 310., 300.));
        let Bounds { origin, size } = place(line, editor, size(window.0, window.1));
        [origin.x, origin.y, size.width, size.height]
    }

    #[test]
    fn it_goes_beside_the_line_and_inside_the_window() {
        // Under it, on the editor's side.
        assert_eq!(at(340., 200., (1440., 900.)), [316., 226., 880., 540.]);
        assert_eq!(at(300., 200., (1440., 900.)), [280., 226., 880., 540.]);
        assert_eq!(at(1300., 200., (1440., 900.)), [552., 226., 880., 540.]);
        // Shorter, or over it where there is more room.
        assert_eq!(at(340., 320., (1440., 800.)), [316., 346., 880., 446.]);
        assert_eq!(at(340., 600., (1440., 900.)), [316., 54., 880., 540.]);
        // The editor's side is narrower than it.
        assert_eq!(at(340., 200., (1000., 900.)), [112., 226., 880., 540.]);
        assert_eq!(at(340., 200., (760., 900.)), [8., 226., 744., 540.]);
    }
}
