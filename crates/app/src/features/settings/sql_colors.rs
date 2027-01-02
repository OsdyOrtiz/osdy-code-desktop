//! SQL colors, in Configuration › Appearance: a ready set or a color for each
//! part, for the editors of the Database screen. The choice lives in
//! `shared::sql_colors`.

use gentle_core::contrast::Rgb;
use gentle_core::sql::colors::{Set, Swatch, hard_to_read, hex, parse_hex, swatches};
use gentle_core::sql::highlight::Part;
use gentle_core::usage::stats::decimal_in;
use gpui_kit::assets::IconName;
use gpui_kit::base::Popup;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::shared::i18n::{language, t};
use crate::shared::{sql_colors, themes, ui};

const SAMPLE: &str = "SELECT SUM(5)\n'January' -- note";
const QUERY: &str = "-- Balance per customer in January
SELECT c.Name, COUNT(f.Id) AS Invoices,
       SUM(f.Balance + f.LateFee) AS Total
FROM dbo.Invoices AS f
JOIN dbo.Customers AS c ON c.Id = f.CustomerId
WHERE f.Month = 'January' AND f.Balance > 1250
GROUP BY c.Name
ORDER BY Total DESC;";

/// What its row shows of each part.
fn example(part: Part) -> &'static str {
    match part {
        Part::Keyword => "SELECT",
        Part::Text => t("'January'"),
        Part::Number => "1250",
        Part::Comment => t("-- note"),
        Part::Function => "SUM",
        Part::Name => t("dbo.Customers"),
        Part::Operator => "= + AND",
    }
}

fn to_hex(color: Hsla) -> u32 {
    let color = color.to_rgb();
    Rgb([color.r, color.g, color.b].map(f64::from)).to_hex()
}

/// Said when `color` is hard to read on the editor's ground.
fn warning(color: u32) -> Option<String> {
    let ratio = hard_to_read(color, to_hex(ui::popover_bg()))?;
    Some(
        t("Hard to read on this background: {ratio} to 1")
            .replace("{ratio}", &decimal_in(language(), ratio, 1)),
    )
}

fn warning_line(text: String) -> Div {
    h_flex()
        .gap_1p5()
        .text_xs()
        .text_color(ui::fg())
        .child(
            Icon::new(IconName::TriangleAlert)
                .xsmall()
                .text_color(ui::warning()),
        )
        .child(div().flex_1().min_w_0().child(text))
}

/// `color` with the thin edge that tells it from a ground alike.
fn swatch(color: u32, radius: f32) -> Div {
    div()
        .rounded(rems(radius / 16.))
        .bg(rgb(color))
        .border_1()
        .border_color(ui::fg().opacity(0.3))
}

pub(super) struct SqlColorsSection {
    /// The part whose color is being chosen.
    open: Option<Part>,
    /// Where its button is.
    button: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    code: Entity<InputState>,
    /// What is typed isn't a color.
    wrong: bool,
    /// What had the focus before the picker.
    before: Option<FocusHandle>,
    _events: [Subscription; 2],
}

impl SqlColorsSection {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let code = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe_in(
            &code,
            window,
            |this, code, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.type_code(&code.read(cx).value(), cx),
                InputEvent::PressEnter { .. } if !this.wrong => {
                    this.close(window, cx);
                }
                _ => {}
            },
        );
        // Or Esc would close the whole screen.
        let weak = cx.weak_entity();
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            let closed = event.keystroke.key == "escape"
                && weak
                    .update(cx, |this, cx| this.close(window, cx))
                    .unwrap_or(false);
            if closed {
                cx.stop_propagation();
            }
        });
        Self {
            open: None,
            button: Default::default(),
            code,
            wrong: false,
            before: None,
            _events: [typed, escape],
        }
    }

    fn shown(part: Part, cx: &App) -> u32 {
        to_hex(sql_colors::color(sql_colors::chosen(cx).set(), part, cx))
    }

    fn type_code(&mut self, code: &str, cx: &mut Context<Self>) {
        let Some(part) = self.open else {
            return;
        };
        let color = parse_hex(code);
        self.wrong = color.is_none();
        // The field also gets the color already there, which chooses nothing.
        if let Some(color) = color.filter(|&color| color != Self::shown(part, cx)) {
            self.pick(part, color, cx);
        }
        cx.notify();
    }

    fn pick(&mut self, part: Part, color: u32, cx: &mut Context<Self>) {
        let light = themes::palette(|p| p.light);
        sql_colors::choose(sql_colors::chosen(cx).pick(part, light, color), cx);
    }

    fn reset(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let light = themes::palette(|p| p.light);
        sql_colors::choose(sql_colors::chosen(cx).reset(part, light), cx);
        self.write_code(part, window, cx);
    }

    /// Put the part's color in the field.
    fn write_code(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        self.wrong = false;
        let text = hex(Self::shown(part, cx));
        self.code
            .update(cx, |code, cx| code.set_value(text, window, cx));
    }

    fn show(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() {
            self.before = window.focused(cx);
        }
        self.open = Some(part);
        self.write_code(part, window, cx);
        self.code.update(cx, |code, cx| {
            code.focus(window, cx);
            code.select_all(window, cx);
        });
        cx.notify();
    }

    /// Whether it was open.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.open.take().is_none() {
            return false;
        }
        match self.before.take() {
            Some(before) => before.focus(window, cx),
            None => window.blur(cx),
        }
        cx.notify();
        true
    }

    fn render_set(&self, at: usize, set: Set, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = sql_colors::chosen(cx).set() == set;
        let sample = t(SAMPLE);
        div()
            .id(("sql-set", at))
            .debug_selector(move || format!("sql-set-{at}"))
            .role(Role::RadioButton)
            .aria_label(t(set.label()))
            .flex()
            .flex_col()
            .min_w_0()
            .gap_1p5()
            .p_1p5()
            .rounded_xl()
            .border_2()
            .border_color(if selected { ui::accent() } else { ui::border() })
            .when(selected, |card| card.bg(ui::accent().opacity(0.08)))
            .cursor_pointer()
            .hover(|card| card.bg(ui::surface_hover()))
            .on_click(move |_, _, cx| sql_colors::choose(sql_colors::chosen(cx).choose(set), cx))
            .child(
                div()
                    .px_2p5()
                    .py_2()
                    .rounded_lg()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .bg(ui::popover_bg())
                    .border_1()
                    .border_color(ui::border())
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.))
                    .text_color(ui::fg())
                    .child(
                        StyledText::new(sample)
                            .with_highlights(sql_colors::highlights(sample, set, cx)),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .px(px(2.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(if selected { ui::fg() } else { ui::muted() })
                            .child(t(set.label())),
                    )
                    .when(selected, |name| {
                        name.child(Icon::new(IconName::Check).xsmall().text_color(ui::accent()))
                    }),
            )
    }

    fn render_query(&self, cx: &App) -> Div {
        let query = t(QUERY);
        let set = sql_colors::chosen(cx).set();
        let numbers: Vec<_> = (1..=query.lines().count())
            .map(|line| line.to_string())
            .collect();
        h_flex()
            .debug_selector(|| "sql-example".into())
            .mt_3()
            .py_2()
            .items_start()
            .rounded_lg()
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(ui::popover_bg())
            .border_1()
            .border_color(ui::border())
            .font_family(ui::mono())
            .text_size(ui::code_rems(12.5))
            .line_height(relative(1.5))
            .text_color(ui::fg())
            .child(
                div()
                    .flex_none()
                    .pl(rems(14. / 16.))
                    .pr_3()
                    .text_right()
                    .text_color(ui::faint())
                    .child(numbers.join("\n")),
            )
            .child(StyledText::new(query).with_highlights(sql_colors::highlights(query, set, cx)))
    }

    fn render_part(&self, at: usize, part: Part, columns: usize, cx: &mut Context<Self>) -> Div {
        let color = Self::shown(part, cx);
        let own = sql_colors::chosen(cx).is_own(part, themes::palette(|p| p.light));
        let open = self.open == Some(part);
        let name = t(part.label());
        let button = self.button.clone();
        v_flex()
            .relative()
            .child(
                h_flex()
                    .min_h(rems(36. / 16.))
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .w(rems(106. / 16.))
                            .text_sm()
                            .text_color(ui::muted())
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(12.5))
                            .text_color(rgb(color))
                            .child(example(part)),
                    )
                    .child(
                        Button::new(("sql-color", at))
                            .debug_selector(move || format!("sql-color-{at}"))
                            .flex_none()
                            .h(rems(28. / 16.))
                            .p_1()
                            .rounded_lg()
                            .bg(ui::well())
                            .border_1()
                            .border_color(if open { ui::accent() } else { ui::input() })
                            .tooltip(hex(color))
                            .accessibility_label(
                                t("Color of {part}: {color}")
                                    .replace("{part}", name)
                                    .replace("{color}", &hex(color)),
                            )
                            .child(swatch(color, 5.).w(rems(38. / 16.)).h(rems(18. / 16.)))
                            .when(open, |this| {
                                this.child(
                                    canvas(
                                        move |bounds, _, _| button.set(bounds),
                                        |_, (), _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.open == Some(part) {
                                    this.close(window, cx);
                                } else {
                                    this.show(part, window, cx);
                                }
                            })),
                    )
                    .child(div().flex_none().size_6().when(own, |slot| {
                        slot.child(
                            Button::new(("sql-reset", at))
                                .debug_selector(move || format!("sql-reset-{at}"))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Undo2))
                                .tooltip(t("Reset"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.reset(part, window, cx)
                                })),
                        )
                    })),
            )
            .children(warning(color).map(|text| {
                warning_line(text)
                    .debug_selector(move || format!("sql-warning-{at}"))
                    .pb_1p5()
            }))
            .when(open, |row| {
                // Beside its button and under the query, or, in the last
                // column, over the room the query's text leaves.
                let corner = Popup::new("sql-picker", div()).absolute();
                let corner = match at % columns + 1 < columns {
                    true => corner
                        .anchor(Anchor::TopLeft)
                        .left(relative(1.))
                        .ml_2()
                        .top(rems(if at < columns { -4. } else { -26. } / 16.)),
                    false => corner
                        .anchor(Anchor::BottomRight)
                        .right_0()
                        .top(rems(-2. / 16.)),
                };
                row.child(corner.content(self.render_picker(part, color, own, cx)))
            })
    }

    fn render_picker(
        &self,
        part: Part,
        color: u32,
        own: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let light = themes::palette(|p| p.light);
        let shades = swatches(light, to_hex(ui::fg()));
        ui::island(cx)
            .id("sql-picker")
            .debug_selector(|| "sql-picker".into())
            .role(Role::Dialog)
            .aria_label(t(part.label()))
            .occlude()
            .tab_group()
            .w(rems(292. / 16.))
            .p(rems(14. / 16.))
            .flex()
            .flex_col()
            .gap(rems(11. / 16.))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                // Its own button closes it itself.
                if !this.button.get().contains(&event.position) {
                    this.close(window, cx);
                }
            }))
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t(part.label())),
                    )
                    .child(
                        div()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(12.5))
                            .text_color(rgb(color))
                            .child(example(part)),
                    ),
            )
            .child(
                div().grid().grid_cols(8).gap_1p5().children(
                    shades
                        .into_iter()
                        .enumerate()
                        .map(|(at, shade)| self.render_swatch(at, shade, part, color, cx)),
                ),
            )
            .child(
                h_flex()
                    .gap(rems(10. / 16.))
                    .child(div().text_sm().child(t("Code")))
                    .child(
                        ui::field()
                            .flex_1()
                            .min_w_0()
                            .when(self.wrong, |field| field.border_color(ui::danger()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family(ui::mono())
                                    .child(Input::new(&self.code).appearance(false).small()),
                            )
                            .child(swatch(color, 5.).flex_none().size_4()),
                    ),
            )
            .when(self.wrong, |picker| {
                picker.child(
                    div()
                        .debug_selector(|| "sql-color-wrong".into())
                        .text_xs()
                        .text_color(ui::danger())
                        .child(t("Type 6 digits, like #7aa2f7")),
                )
            })
            .children(
                warning(color)
                    .map(|text| warning_line(text).debug_selector(|| "sql-picker-warning".into())),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("sql-picker-reset")
                            .debug_selector(|| "sql-picker-reset".into())
                            .ghost()
                            .small()
                            .label(t("Reset"))
                            .disabled(!own)
                            .on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.reset(part, window, cx)
                                }),
                            ),
                    )
                    .child(
                        Button::new("sql-picker-done")
                            .debug_selector(|| "sql-picker-done".into())
                            .primary()
                            .small()
                            .label(t("Done"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close(window, cx);
                            })),
                    ),
            )
    }

    fn render_swatch(
        &self,
        at: usize,
        shade: Swatch,
        part: Part,
        color: u32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = t(shade.shade).replace("{color}", t(shade.name));
        let label = format!("{name} {}", hex(shade.color));
        swatch(shade.color, 7.)
            .id(("sql-swatch", at))
            .debug_selector(move || format!("sql-swatch-{at}"))
            .role(Role::Button)
            .aria_label(label)
            .relative()
            .h(rems(27. / 16.))
            .cursor_pointer()
            .when(shade.color == color, |swatch| {
                swatch.child(
                    div()
                        .absolute()
                        .inset(px(-5.))
                        .rounded(rems(11. / 16.))
                        .border_2()
                        .border_color(ui::fg()),
                )
            })
            .tooltip(move |window, cx| ui::tooltip(name.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick(part, shade.color, cx);
                this.write_code(part, window, cx);
            }))
    }
}

impl Render for SqlColorsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = sql_colors::chosen(cx);
        // As the screen's own categories.
        let narrow = window.viewport_size().width < rems(820. / 16.).to_pixels(window.rem_size());
        let columns = if narrow { 1 } else { 2 };
        let about = match (chosen.set(), themes::palette(|p| p.light)) {
            (Set::Custom, false) => "These changes are for dark themes. Light ones keep their own.",
            (Set::Custom, true) => "These changes are for light themes. Dark ones keep their own.",
            _ => "Each set has colors for dark themes and for light ones.",
        };
        ui::card()
            .p_4()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Database)
                            .xsmall()
                            .text_color(ui::champagne()),
                    )
                    .child(ui::section_label(t("SQL colors")))
                    .child(div().flex_1())
                    .child(
                        Button::new("sql-reset-all")
                            .debug_selector(|| "sql-reset-all".into())
                            .ghost()
                            .small()
                            .label(t("Reset all"))
                            .disabled(chosen.is_default())
                            .on_click(|_, _, cx| sql_colors::choose(Default::default(), cx)),
                    ),
            )
            .child(
                div()
                    .mt_1p5()
                    .grid()
                    .grid_cols(columns as u16 * 2)
                    .gap_2()
                    .children(
                        Set::ALL
                            .into_iter()
                            .enumerate()
                            .map(|(at, set)| self.render_set(at, set, cx)),
                    ),
            )
            .child(self.render_query(cx))
            .child(
                div()
                    .mt(rems(10. / 16.))
                    .grid()
                    .grid_cols(columns as u16)
                    .gap_x(rems(28. / 16.))
                    .gap_y(px(2.))
                    .children(
                        Part::ALL
                            .into_iter()
                            .enumerate()
                            .map(|(at, part)| self.render_part(at, part, columns, cx)),
                    ),
            )
            .child(
                div()
                    .mt_1()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(t(about)),
            )
    }
}

#[cfg(test)]
mod tests;
