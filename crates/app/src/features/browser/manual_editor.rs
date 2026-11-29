//! Entry screen for the manual draft owned by a browser tab.

use gentle_core::manual::Pairing;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::BrowserView;
use crate::shared::{i18n::t, ui};

pub(in crate::features) enum ManualEditorEvent {
    Close,
}

pub(in crate::features) struct ManualEditor {
    browser: WeakEntity<BrowserView>,
    focus: FocusHandle,
    _observe: Subscription,
}

impl EventEmitter<ManualEditorEvent> for ManualEditor {}

impl ManualEditor {
    pub(in crate::features) fn new(browser: &Entity<BrowserView>, cx: &mut Context<Self>) -> Self {
        Self {
            browser: browser.downgrade(),
            focus: cx.focus_handle(),
            _observe: cx.observe(browser, |_, _, cx| cx.notify()),
        }
    }
}

impl Focusable for ManualEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ManualEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let browser = self.browser.upgrade();
        let steps = browser
            .as_ref()
            .map_or(&[][..], |view| view.read(cx).manual_draft().steps());
        let body = div()
            .id("manual-editor-steps")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_4()
            .child(
                v_flex()
                    .gap_3()
                    .when(steps.is_empty(), |body| {
                        let label = t("No recorded steps yet.");
                        body.child(
                            div()
                                .debug_selector(|| label.into())
                                .text_color(ui::muted())
                                .child(label),
                        )
                    })
                    .children(steps.iter().map(|step| {
                        let (label, tone) = match step.pairing {
                            Pairing::Pending => (t("Pending pairing"), ui::warning()),
                            Pairing::Confirmed => (t("Confirmed pairing"), ui::success()),
                        };
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .debug_selector(|| step.instruction.clone())
                                    .text_color(ui::fg())
                                    .child(step.instruction.clone()),
                            )
                            .child(
                                div().child(ui::chip(label, tone).debug_selector(|| label.into())),
                            )
                    })),
            );
        let (backdrop, panel) = ui::screen(Some(760.));
        backdrop
            .occlude()
            .track_focus(&self.focus)
            .child(ui::pop_in(
                "manual-editor",
                panel
                    .w_full()
                    .max_w(rems(760. / 16.))
                    .child(
                        ui::screen_header()
                            .child(Icon::new(IconName::Pencil).small().text_color(ui::muted()))
                            .child(
                                div()
                                    .flex_1()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui::fg())
                                    .child(t("Edit manual")),
                            )
                            .child(
                                Button::new("manual-editor-close")
                                    .debug_selector(|| "manual-editor-close".into())
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::X))
                                    .tooltip(t("Close"))
                                    .on_click(
                                        cx.listener(|_, _, _, cx| {
                                            cx.emit(ManualEditorEvent::Close)
                                        }),
                                    ),
                            ),
                    )
                    .child(body),
            ))
    }
}
