//! A local scratch field: no session, submission, or persisted text.

use std::time::{Duration, Instant};

use gentle_core::i18n::Language;
use gentle_core::typing_effects::{COMBO_BREAK, Combo, TypingEffect, TypingEffects};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::shared::i18n::{self, t};
use crate::shared::{kisses, ui};

const PLACEHOLDER: &str = "Type here to try your effects…";

#[derive(Default)]
struct PreviewMotion {
    last_hit: Option<(Instant, TypingEffects)>,
    combo: Combo,
}

impl PreviewMotion {
    fn hit(&mut self, now: Instant, selected: TypingEffects, reduce_motion: bool) {
        let selected = selected.playing(reduce_motion);
        self.last_hit = (!selected.is_empty()).then_some((now, selected));
        if selected.has(TypingEffect::Combo) {
            self.combo.hit(now);
        } else {
            self.combo = Combo::default();
        }
    }

    fn progress(
        &self,
        effect: TypingEffect,
        now: Instant,
        selected: TypingEffects,
        reduce_motion: bool,
    ) -> Option<f32> {
        let (at, at_hit) = self.last_hit?;
        if !at_hit.has(effect) || !selected.playing(reduce_motion).has(effect) {
            return None;
        }
        let life = match effect {
            TypingEffect::Shake => Duration::from_millis(140),
            TypingEffect::Glow => Duration::from_millis(220),
            TypingEffect::Combo => COMBO_BREAK,
            TypingEffect::Sparks | TypingEffect::Ripple => Duration::from_millis(520),
            TypingEffect::Pop => Duration::from_millis(320),
        };
        let elapsed = now.saturating_duration_since(at);
        (elapsed < life).then_some(elapsed.as_secs_f32() / life.as_secs_f32())
    }

    fn combo(&self, now: Instant, selected: TypingEffects, reduce_motion: bool) -> Option<u32> {
        self.progress(TypingEffect::Combo, now, selected, reduce_motion)?;
        let count = self.combo.count();
        (count >= 2).then_some(count)
    }
}

pub(super) struct TypingPreview {
    input: Entity<InputState>,
    language: Language,
    len: usize,
    letter: Option<char>,
    motion: PreviewMotion,
    _input: Subscription,
}

impl TypingPreview {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t(PLACEHOLDER)));
        let sub = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let input = input.read(cx);
            let text = input.value();
            let typed = text.len() > this.len;
            this.len = text.len();
            if !typed {
                return;
            }
            this.letter = text
                .get(..input.cursor())
                .and_then(|before| before.chars().next_back())
                .filter(|c| !c.is_whitespace());
            this.motion
                .hit(Instant::now(), kisses::effects(cx), cx.reduce_motion());
            cx.notify();
        });
        Self {
            input,
            language: i18n::language(),
            len: 0,
            letter: None,
            motion: PreviewMotion::default(),
            _input: sub,
        }
    }

    pub(super) fn selection_changed(&mut self, cx: &mut Context<Self>) {
        // Changing selection should not replay an earlier hit or streak.
        self.motion = PreviewMotion::default();
        cx.notify();
    }
}

impl Render for TypingPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        i18n::sync_placeholder(&self.input, PLACEHOLDER, &mut self.language, window, cx);
        let now = Instant::now();
        let selected = kisses::effects(cx);
        let reduce_motion = cx.reduce_motion();
        if reduce_motion {
            self.motion = PreviewMotion::default();
        }
        let progress = |effect| self.motion.progress(effect, now, selected, reduce_motion);
        let shake = progress(TypingEffect::Shake);
        let glow = progress(TypingEffect::Glow);
        let combo = self
            .motion
            .combo(now, selected, reduce_motion)
            .map(|count| {
                let age = progress(TypingEffect::Combo).unwrap_or_default();
                let fade = ((1. - age) * 2.4).min(1.);
                let settle = ui::spring((age * 6.).min(1.));
                kisses::pixel_text(
                    &format!("×{count}"),
                    2. + 0.8 * (1. - settle),
                    ui::petal().opacity(fade),
                    ui::backdrop().opacity(0.5 * fade),
                )
                .into_any_element()
            });
        let sparks = progress(TypingEffect::Sparks);
        let ripple = progress(TypingEffect::Ripple);
        let pop = progress(TypingEffect::Pop).zip(self.letter);
        let marks = sparks.is_some() || ripple.is_some() || pop.is_some();
        if shake.is_some() || glow.is_some() || combo.is_some() || marks {
            ui::request_animation_frame(window);
        }
        let offset = shake.map_or(0., |age| {
            (age * std::f32::consts::TAU * 2.).sin() * (1. - age) * 2.5
        });
        let input = self.input.clone();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .min_h(rems(18. / 16.))
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(ui::fg())
                            .child(t("Preview")),
                    )
                    .children(combo),
            )
            .child(
                div()
                    .relative()
                    .overflow_hidden()
                    .p_1()
                    .child(
                        ui::field()
                            .relative()
                            .left(px(offset))
                            .when_some(glow, |field, age| {
                                field.border_color(ui::petal().opacity(1. - age * 0.75))
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .child(Input::new(&input).appearance(false).small()),
                            ),
                    )
                    .when(marks, |stage| {
                        stage.child(
                            canvas(
                                |_, _, _| (),
                                move |_, _, window, cx| {
                                    if cx.reduce_motion() {
                                        return;
                                    }
                                    let Some(caret) = input.read(cx).prepaint_caret_geometry()
                                    else {
                                        return;
                                    };
                                    let bounds = caret.cursor_bounds();
                                    let at = point(bounds.origin.x, bounds.center().y);
                                    paint_marks(at, sparks, ripple, pop, window, cx);
                                },
                            )
                            .absolute()
                            .inset_0(),
                        )
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(t("Nothing you type here is sent or saved.")),
            )
            .when(reduce_motion, |preview| {
                preview.child(div().text_xs().text_color(ui::muted()).child(t(
                    "Preview animations are paused while Reduce Motion is on.",
                )))
            })
    }
}

fn paint_marks(
    at: Point<Pixels>,
    sparks: Option<f32>,
    ripple: Option<f32>,
    pop: Option<(f32, char)>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(age) = ripple {
        let radius = px(3. + 17. * (1. - (1. - age).powi(3)));
        let bounds = Bounds::new(at - point(radius, radius), size(radius * 2., radius * 2.));
        window.paint_quad(quad(
            bounds,
            radius,
            transparent_black(),
            px(1.5),
            ui::petal().opacity(1. - age),
            BorderStyle::default(),
        ));
    }
    if let Some(age) = sparks {
        for spread in [-1_f32, -0.5, 0., 0.5, 1.] {
            let x = spread * 24. * age;
            let y = 28. * age * age - (24. - spread.abs() * 8.) * age;
            let bounds = Bounds::new(at + point(px(x), px(y)), size(px(2.5), px(2.5)));
            window.paint_quad(fill(bounds, ui::accent().opacity(1. - age)));
        }
    }
    if let Some((age, letter)) = pop {
        let size = rems(14. / 16.).to_pixels(window.rem_size()) * (0.75 + 1.35 * age);
        let text: SharedString = letter.to_string().into();
        let run = TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: ui::petal().opacity(1. - age),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(text, size, &[run], None);
        let origin = at - point(line.width, size * 0.6);
        let _ = line.paint(origin, size * 1.2, TextAlign::Left, None, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{COMBO_BREAK, Duration, Instant, PreviewMotion, TypingEffect, TypingEffects};
    use TypingEffect::{Combo, Glow, Shake, Sparks};

    #[test]
    fn typing_preview_plays_only_effects_selected_at_the_hit_and_now() {
        let now = Instant::now();
        let selected = TypingEffects::default().toggled(Shake).toggled(Sparks);
        let mut preview = PreviewMotion::default();
        preview.hit(now, selected, false);
        assert!(preview.progress(Shake, now, selected, false).is_some());
        assert!(preview.progress(Sparks, now, selected, false).is_some());
        assert!(
            preview
                .progress(Glow, now, selected.toggled(Glow), false)
                .is_none()
        );
        assert!(
            preview
                .progress(Shake, now, selected.toggled(Shake), false)
                .is_none()
        );
        assert!(
            preview
                .progress(Sparks, now, TypingEffects::default(), false)
                .is_none()
        );
    }

    #[test]
    fn typing_preview_combo_counts_consecutive_hits_and_expires() {
        let start = Instant::now();
        let selected = TypingEffects::default().toggled(Combo);
        let mut preview = PreviewMotion::default();
        preview.hit(start, selected, false);
        assert_eq!(preview.combo(start, selected, false), None);
        let next = start + Duration::from_millis(100);
        preview.hit(next, selected, false);
        assert_eq!(preview.combo(next, selected, false), Some(2));
        let expired = next + COMBO_BREAK;
        assert_eq!(preview.combo(expired, selected, false), None);
        preview.hit(expired, selected, false);
        assert_eq!(preview.combo(expired, selected, false), None);
    }

    #[test]
    fn typing_preview_reduced_motion_suppresses_every_effect_and_drops_the_hit() {
        let now = Instant::now();
        let selected = TypingEffect::ALL
            .into_iter()
            .fold(TypingEffects::default(), TypingEffects::toggled);
        let mut preview = PreviewMotion::default();
        preview.hit(now, selected, false);
        preview.hit(now, selected, false);
        for effect in TypingEffect::ALL {
            assert!(preview.progress(effect, now, selected, false).is_some());
            assert!(preview.progress(effect, now, selected, true).is_none());
        }
        assert_eq!(preview.combo(now, selected, true), None);
        preview.hit(now, selected, true);
        for effect in TypingEffect::ALL {
            assert!(preview.progress(effect, now, selected, false).is_none());
        }
        assert_eq!(preview.combo(now, selected, false), None);
    }
}
