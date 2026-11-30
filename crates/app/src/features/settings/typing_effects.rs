//! The Appearance card for the composer's independent keystroke effects.

use gentle_core::typing_effects::{TypingEffect, TypingEffects};
use gentle_core::typing_kisses::TypingKisses;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::{SettingsView, layout::section};
use crate::shared::i18n::t;
use crate::shared::{kisses, ui};

impl SettingsView {
    pub(super) fn typing_effects_section(&self, cx: &mut Context<Self>) -> Div {
        let effects = kisses::effects(cx);
        section(IconName::Sparkles, t("Typing effects"))
            .gap_3()
            .child(div().text_xs().text_color(ui::muted()).child(t(
                "Select any combination. Effects pause when Reduce Motion is on.",
            )))
            .child({
                // The keystroke particles (paws and notes) are the main typing
                // animation, so the choice lives here with the other typing
                // effects, not down in the Theme section.
                let choice = kisses::typing(cx);
                let labels = TypingKisses::ALL.map(|choice| t(choice.label()));
                h_flex()
                    .pb_2()
                    .gap_3()
                    .child(
                        div()
                            .w(rems(120. / 16.))
                            .text_sm()
                            .text_color(ui::muted())
                            .child(t("Typing paws & notes")),
                    )
                    .child(ui::segmented(
                        "typing-paws-notes",
                        &labels,
                        TypingKisses::ALL.iter().position(|c| *c == choice),
                        cx.listener(|_, index: &usize, _, cx| {
                            kisses::set_typing(TypingKisses::ALL[*index], cx);
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::faint())
                            .child(t(choice.summary())),
                    )
            })
            .child(
                h_flex()
                    .items_stretch()
                    .flex_wrap()
                    .gap_2()
                    .children(TypingEffect::ALL.map(|effect| {
                        v_flex()
                            .flex_basis(rems(220. / 16.))
                            .flex_grow(1.)
                            .min_w_0()
                            .gap_1()
                            .p_2()
                            .rounded_lg()
                            .bg(ui::well())
                            .child(
                                Checkbox::new(("typing-effect", effect as usize))
                                    .small()
                                    .checked(effects.has(effect))
                                    .label(t(effect.label()))
                                    .on_click(cx.listener(move |this, _: &bool, _, cx| {
                                        let selected = kisses::effects(cx).toggled(effect);
                                        this.choose_typing_effects(selected, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(ui::muted())
                                    .child(t(description(effect))),
                            )
                    })),
            )
            .child(self.typing_preview.clone())
            .child(
                h_flex().justify_end().child(
                    Button::new("reset-typing-effects")
                        .outline()
                        .small()
                        .label(t("Reset"))
                        .disabled(effects.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.choose_typing_effects(TypingEffects::default(), cx);
                        })),
                ),
            )
    }

    fn choose_typing_effects(&mut self, effects: TypingEffects, cx: &mut Context<Self>) {
        // This setter only writes typingEffects, never the paws & notes preference.
        kisses::set_effects(effects, cx);
        self.typing_preview
            .update(cx, |preview, cx| preview.selection_changed(cx));
        cx.notify();
    }
}

fn description(effect: TypingEffect) -> &'static str {
    match effect {
        TypingEffect::Shake => "Gently moves the input on each keystroke.",
        TypingEffect::Glow => "Lights up the edge of the input as you type.",
        TypingEffect::Combo => "Counts consecutive keystrokes until you pause.",
        TypingEffect::Sparks => "Scatters tiny sparks from the caret.",
        TypingEffect::Ripple => "Sends a ring out from the caret.",
        TypingEffect::Pop => "Makes the letter you just typed grow and fade.",
    }
}
