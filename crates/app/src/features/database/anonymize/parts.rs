//! What the steps are drawn with.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) use super::super::design::grouped;
use super::{Anonymizer, Place, remains};
use crate::shared::i18n::t;
use crate::shared::ui;

/// `id` is also what the tests find it by; `label`, in English.
pub(super) fn button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .small()
        .label(t(label))
}

pub(super) fn line(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_xs().text_color(color).child(text.into())
}

pub(super) fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

pub(super) fn title(text: impl Into<SharedString>, lead: impl Into<SharedString>) -> Div {
    v_flex()
        .gap_1()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(text.into()))
        .child(
            div()
                .max_w(rems(700. / 16.))
                .text_sm()
                .text_color(ui::muted())
                .child(lead.into()),
        )
}

/// A text with its icon.
pub(super) fn noted(icon: IconName, tone: Hsla, text: impl Into<SharedString>) -> Div {
    h_flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_none()
                .pt(rems(1. / 16.))
                .child(Icon::new(icon).xsmall().text_color(tone)),
        )
        .child(div().flex_1().min_w_0().text_sm().child(text.into()))
}

pub(super) fn warned(text: impl Into<SharedString>, tone: Hsla) -> Div {
    ui::card()
        .p_3()
        .gap_2()
        .border_color(tone.opacity(0.35))
        .child(noted(IconName::TriangleAlert, tone, text))
}

pub(super) fn field(id: &'static str, state: &Entity<InputState>, off: bool, code: bool) -> Div {
    ui::field()
        .debug_selector(move || id.into())
        .when(code, |field| field.font_family(ui::mono()))
        .child(super::source::input(state, off))
}

pub(super) fn busy(text: String) -> AnyElement {
    h_flex()
        .debug_selector(|| "database-anonymize-busy".into())
        .min_w_0()
        .gap_2()
        .child(Spinner::new().xsmall())
        .child(line(text, ui::muted()).min_w_0().truncate())
        .into_any_element()
}

/// The buttons under a step, and what is missing or going on between them.
pub(super) fn footer(first: Option<AnyElement>, status: AnyElement, last: Vec<AnyElement>) -> Div {
    h_flex()
        .flex_none()
        .px_4()
        .py_2p5()
        .gap_2()
        .bg(ui::surface())
        .children(first)
        .child(
            h_flex()
                .debug_selector(|| "database-anonymize-status".into())
                .flex_1()
                .min_w_0()
                .justify_end()
                .overflow_hidden()
                .child(status),
        )
        .children(last)
}

/// A step that scrolls whole.
pub(super) fn page(body: Div, footer: Div) -> AnyElement {
    v_flex()
        .flex_1()
        .min_h_0()
        .child(
            div().flex_1().min_h_0().child(
                v_flex()
                    .size_full()
                    .overflow_y_scrollbar()
                    .child(body.px_4().pt_2().pb_4()),
            ),
        )
        .child(footer)
        .into_any_element()
}

/// Side by side, or one under the other.
pub(super) fn two(narrow: bool, wide: Div, side: Div) -> Div {
    if narrow {
        return v_flex().gap_5().child(wide).child(side);
    }
    h_flex()
        .items_start()
        .gap_8()
        .child(wide.flex_1().min_w_0())
        .child(side.w(relative(0.4)).flex_none().min_w_0())
}

/// A row of a table: what it is and its number.
pub(super) fn counted(what: impl IntoElement, count: impl Into<SharedString>) -> Div {
    h_flex()
        .min_h(rems(28. / 16.))
        .gap_3()
        .text_sm()
        .child(div().flex_1().min_w_0().child(what))
        .child(div().flex_none().child(count.into()))
}

/// The number of a step, or how it is.
pub(super) fn mark(at: usize, done: bool, now: bool) -> Div {
    div()
        .flex_none()
        .size(rems(20. / 16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .text_size(rems(11. / 16.))
        .font_weight(FontWeight::SEMIBOLD)
        .border_1()
        .border_color(if now {
            ui::accent()
        } else {
            ui::border_strong()
        })
        .when(now, |mark| {
            mark.bg(ui::accent())
                .text_color(ui::ink_on(ui::screen_bg(), ui::accent()))
        })
        .map(|mark| match done {
            true => mark.child(Icon::new(IconName::Check).xsmall()),
            false => mark.child(at.to_string()),
        })
}

impl Anonymizer {
    /// Where it is, and what goes where.
    pub(super) fn render_steps(&self) -> Div {
        let row = h_flex().flex_none().px_3().pt_2().pb_1().gap_1();
        if self.is_cleaning_only() {
            return row;
        }
        let steps = [
            (Place::Source, "Source"),
            (Place::Columns, "Columns"),
            (Place::Review, "Review it"),
            (Place::Progress, "Progress"),
            (Place::Done, "Done"),
        ];
        // Only the one it is in has its name when there is no room.
        let tight = self.width < 620.;
        let all_done = self.place == Place::Done;
        let steps = steps.into_iter().enumerate().map(|(at, (place, name))| {
            let now = place == self.place;
            h_flex()
                .flex_none()
                .gap_1()
                .when(at > 0, |step| {
                    step.child(
                        Icon::new(IconName::ChevronRight)
                            .xsmall()
                            .text_color(ui::faint()),
                    )
                })
                .child(
                    h_flex()
                        .px_2()
                        .py_1()
                        .gap_2()
                        .rounded_lg()
                        .text_sm()
                        .when(now, |step| {
                            step.bg(ui::raised()).font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!now, |step| step.text_color(ui::muted()))
                        .child(mark(at + 1, place < self.place || all_done, now))
                        .when(now || !tight, |step| step.child(t(name))),
                )
        });
        let ways = self.source.ways().filter(|_| self.place != Place::Source);
        row.children(steps)
            .child(div().flex_1())
            .children(ways.filter(|_| !self.is_narrow()).map(|(from, to)| {
                line(format!("{from} → {to}"), ui::muted())
                    .min_w_0()
                    .truncate()
                    .pr_1()
            }))
    }

    pub(super) fn render_cancel(&self, cx: &mut Context<Self>) -> AnyElement {
        button("database-anonymize-cancel", "Cancel")
            .ghost()
            .on_click(cx.listener(|_, _, window, cx| {
                let page = cx.entity();
                window.defer(cx, move |window, cx| {
                    remains::ask_to_close(&page, window, cx);
                });
            }))
            .into_any_element()
    }

    /// The server's own words, which may quote a value: only here.
    pub(super) fn render_said(&self) -> Option<Div> {
        let said = self.said.clone()?;
        Some(
            v_flex()
                .gap_1()
                .child(line(t("What the server answered"), ui::muted()))
                .child(
                    ui::well_box()
                        .px_3()
                        .py_2()
                        .text_color(ui::muted())
                        .child(said),
                ),
        )
    }
}
