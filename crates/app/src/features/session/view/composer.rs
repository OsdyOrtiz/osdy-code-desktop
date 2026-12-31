//! The composer: attachments, text area and its bottom bar.

use crate::shared::i18n::t;
use std::time::{Duration, Instant};

/// The focus pulse's length.
const PULSE: Duration = Duration::from_millis(460);
/// A typing particle's flight, the least time between two, and how many fly.
const PARTICLE_LIFE: Duration = Duration::from_millis(900);
const PARTICLE_GAP: Duration = Duration::from_millis(90);
const PARTICLES_MAX: usize = 10;
/// How long a keystroke shakes the composer and lights its edge.
const SHAKE: Duration = Duration::from_millis(140);
const GLOW: Duration = Duration::from_millis(220);
/// How long the combo counter stays after the last keystroke, fading out
/// over the last `COMBO_FADE` of it.
const COMBO_SHOWN: Duration = gentle_core::typing_effects::COMBO_BREAK;
const COMBO_FADE: Duration = Duration::from_millis(500);
/// A spark burst's and a ripple's life, and how many are alive at most.
const MARK_LIFE: Duration = Duration::from_millis(520);
const MARKS_MAX: usize = 16;
/// A popping letter's life.
const POP_LIFE: Duration = Duration::from_millis(320);

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputToken, Textarea};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::activity::{ChipPopoverOptions, chip_popover};
use super::dialogs::checkbox_box;
use super::{FileStrip, NARROW, TINY, file_tile, image_tile, number_badge};
use crate::features::session::SessionView;
use crate::features::session::attachments::{self, PastedText};
use crate::features::session::submit::{IMAGE_TOKEN_ID, QUOTE_TOKEN_ID, SKILL_TOKEN_ID};
use crate::shared::kisses::{noise, paint_particle, pixel_text};
use crate::shared::{paw_morph, ui};
use gentle_core::input_style::InputStyle;
use gentle_core::paw::ActionKind;
use gentle_core::transcript::format_tokens;
use gentle_core::typing_effects::{TypingEffect, TypingEffects};

// The Kit uses the global muted foreground for placeholders, so draw this
// hint separately to keep other inputs (and the composer's caret) unchanged.
fn composer_hint(hint: &'static str, elapsed: Option<Duration>) -> Div {
    let mut text = hint.to_string();
    let mut highlights = Vec::new();
    if let Some(elapsed) = elapsed
        && let Some(stem) = hint.strip_suffix('…')
    {
        use gentle_core::composer_placeholder::ellipsis_frame;
        let visible_end = ellipsis_frame(hint, elapsed).len();
        text = format!("{stem}...");
        // Hidden glyphs still occupy their full width, even in a custom font.
        if visible_end < text.len() {
            highlights.push((
                visible_end..text.len(),
                HighlightStyle {
                    color: Some(ui::faint().opacity(0.)),
                    ..Default::default()
                },
            ));
        }
    }
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .px_2()
        .text_color(ui::faint())
        .overflow_hidden()
        .child(
            div()
                .truncate()
                .child(StyledText::new(text).with_highlights(highlights)),
        )
}

impl SessionView {
    fn can_animate_composer_hint(&self, cx: &App) -> bool {
        (self.web_shown || self.canvas.is_some())
            && self.extension.dialogs.is_empty()
            && !cx.reduce_motion()
            && self.composer.read(cx).value().is_empty()
    }

    pub(super) fn step_composer_hint(
        &mut self,
        veil: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Duration> {
        use gentle_core::composer_placeholder::DOT_INTERVAL;
        if veil || !window.is_window_active() || !self.can_animate_composer_hint(cx) {
            self.composer_placeholder_since = None;
            self.composer_placeholder_tick = None;
            return None;
        }

        let elapsed = self
            .composer_placeholder_since
            .get_or_insert_with(Instant::now)
            .elapsed();
        // Unrelated redraws don't postpone the tick. Only ask again if the
        // composer actually renders, and recheck before notifying.
        if self.composer_placeholder_tick.is_none() {
            let wait = DOT_INTERVAL
                - Duration::from_millis((elapsed.as_millis() % DOT_INTERVAL.as_millis()) as u64);
            self.composer_placeholder_tick = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| {
                    this.composer_placeholder_tick = None;
                    if this.can_animate_composer_hint(cx) && this.window_active(cx) {
                        cx.notify();
                    } else {
                        this.composer_placeholder_since = None;
                    }
                });
            }));
        }
        Some(elapsed)
    }

    /// While the agent works a light runs round the composer's action
    /// button (stop, or send while you steer), just outside it, on the live
    /// overlay. Round buttons get a round lap (the orbit's corner radius
    /// clamps to a circle); Bar's framed Stop follows its corners; Prompt's
    /// words get none.
    fn action_ring(&self, style: InputStyle) -> Option<Div> {
        /// How far outside the button the light runs.
        const GAP: f32 = 3.;
        let radius = match style {
            InputStyle::Prompt => return None,
            InputStyle::Bar => rems((6. + GAP) / 16.),
            _ => rems(99.),
        };
        self.busy().then(|| {
            self.live_slots
                .slot("action-ring", move || {
                    ui::orbit(ui::petal(), radius).into_any_element()
                })
                .absolute()
                .top(px(-GAP))
                .left(px(-GAP))
                .right(px(-GAP))
                .bottom(px(-GAP))
        })
    }

    /// Prefer the session feed's window, falling back to the current model.
    pub(super) fn context_window(&self) -> Option<u64> {
        self.usage.context_window.or_else(|| {
            self.models
                .current
                .as_ref()
                .map(|model| model.context_window)
                .filter(|window| *window > 0)
        })
    }

    /// What the composer bar shows, for the phone: the picker's models, the
    /// effort control's levels (only for a model that thinks), the context
    /// ring (only while it shows) and the plan-limits windows.
    pub(crate) fn remote_composer(&self, cx: &App) -> gentle_core::remote::composer::Composer {
        use gentle_core::remote::composer::{self, Composer, Parts};

        let current = self.models.current.as_ref();
        Composer::bounded(Parts {
            models: self.ordered_models().iter().map(|model| model.wire()),
            model: current.map(|model| model.wire()),
            thinking: current.filter(|model| model.reasoning).map(|_| {
                (
                    self.models.thinking_levels.clone(),
                    self.models.thinking.clone(),
                )
            }),
            context: self
                .usage
                .context_visible(self.backend.is_ready())
                .then(|| composer::Context {
                    tokens: self.usage.context_tokens,
                    window: self.context_window(),
                    percent: self.usage.context_percent.map(|p| p.round().max(0.) as u64),
                    estimated: self.usage.context_estimated,
                }),
            compacting: self.usage.compacting,
            plan: self.remote_plan(cx),
        })
    }

    fn render_context_control(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let compacting = self.usage.compacting;
        let auto = self.usage.auto_compaction;
        let ready = self.backend.is_ready();
        let prefix = if self.usage.context_estimated {
            "~"
        } else {
            ""
        };
        let used = match self.usage.context_percent {
            Some(p) => format!("{prefix}{p:.0}%"),
            None => "–".into(),
        };
        let label = if compacting {
            t("compacting…").to_string()
        } else {
            used.clone()
        };
        let ring_rows = [
            (
                "used-tokens",
                t("Used tokens"),
                self.usage
                    .context_tokens
                    .map(|tokens| format!("{prefix}{}", format_tokens(tokens))),
            ),
            (
                "context-window",
                t("Context window"),
                self.context_window().map(format_tokens),
            ),
            (
                "usage",
                t("Usage"),
                self.usage
                    .context_percent
                    .map(|p| format!("{prefix}{p:.0}%")),
            ),
        ];
        let percent = self.usage.context_percent.unwrap_or(0.);
        let color = if percent >= 90. {
            ui::danger()
        } else if percent >= 70. {
            ui::warning()
        } else {
            ui::success()
        };
        let weak = cx.entity().downgrade();
        let options = ChipPopoverOptions::new("context-ring", IconName::Gauge, color, label)
            .title(t("Context"))
            .ring(
                match self
                    .usage
                    .ring_falling(Instant::now())
                    .filter(|_| !cx.reduce_motion())
                {
                    Some(shown) => (shown, true),
                    None => (percent as f32, false),
                },
                cx.entity(),
                self.usage.context_details_open,
                self.usage.context_ring_hovered,
                compacting,
                cx,
            );
        chip_popover(options, move |_, _| {
            let compact = weak.clone();
            let toggle = weak.clone();
            let mut rows = Vec::new();
            rows.extend(ring_rows.iter().filter_map(|(id, label, value)| {
                let value = value.clone()?;
                let selector = format!("context-ring-{id}-{value}");
                Some(
                    h_flex()
                        .text_size(rems(12. / 16.))
                        .child(div().flex_1().text_color(ui::muted()).child(*label))
                        .child(
                            div()
                                .debug_selector(move || selector.clone())
                                .font_family(ui::mono())
                                .text_color(ui::fg())
                                .child(value),
                        )
                        .into_any_element(),
                )
            }));
            rows.push(
                div()
                    .debug_selector(|| "context-ring-progress".into())
                    .w_full()
                    .h(px(5.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(ui::border_strong())
                    .when(percent > 0. && percent.is_finite(), |track| {
                        let tone = if percent >= 90. {
                            "context-progress-danger"
                        } else if percent >= 70. {
                            "context-progress-warning"
                        } else {
                            "context-progress-success"
                        };
                        track.child(
                            div()
                                .debug_selector(move || tone.into())
                                .h_full()
                                .w(relative(percent.clamp(0., 100.) as f32 / 100.))
                                .rounded_full()
                                .bg(color)
                                .child(
                                    div()
                                        .debug_selector(|| "context-progress-fill".into())
                                        .size_full(),
                                ),
                        )
                    })
                    .into_any_element(),
            );
            let advice = if percent >= 90. {
                t("Context nearly full. Compact or start a new session.")
            } else if percent >= 70. {
                t("Consider compacting or starting a new session.")
            } else {
                t("Compacting summarizes the conversation to free context.")
            };
            let instruction = t("Add what to keep with /compact <instructions>.");
            rows.push(
                v_flex()
                    .text_size(rems(12. / 16.))
                    .text_color(ui::muted())
                    .whitespace_normal()
                    .child(div().debug_selector(move || advice.into()).child(advice))
                    .child(
                        div()
                            .debug_selector(move || instruction.into())
                            .child(instruction),
                    )
                    .into_any_element(),
            );
            rows.extend(vec![
                h_flex()
                    .id("context-compact-control")
                    .debug_selector(|| "context-compact-control".into())
                    .pt_1()
                    .child(
                        Button::new("context-compact")
                            .small()
                            .primary()
                            .cursor(CursorStyle::Arrow)
                            .icon(Icon::new(IconName::ChevronsDownUp))
                            .label(if compacting {
                                t("Compacting…")
                            } else {
                                t("Compact now")
                            })
                            .loading(compacting)
                            .disabled(compacting || !ready)
                            .on_click(move |_, _, cx| {
                                let _ = compact.update(cx, |this, cx| this.compact(None, cx));
                            }),
                    )
                    .into_any_element(),
                h_flex()
                    .id("context-auto-compaction")
                    .debug_selector(|| "context-auto-compaction".into())
                    .gap_2()
                    .pt_1()
                    .cursor(CursorStyle::Arrow)
                    .text_size(rems(12. / 16.))
                    .text_color(ui::fg())
                    .when(auto.is_none() || !ready, |d| d.opacity(0.5))
                    .child(checkbox_box(auto.unwrap_or(false)))
                    .child(t("Compact automatically when nearly full"))
                    .when_some(auto.filter(|_| ready), |d, enabled| {
                        d.on_click(move |_, _, cx| {
                            let _ = toggle
                                .update(cx, |this, cx| this.set_auto_compaction(!enabled, cx));
                        })
                    })
                    .into_any_element(),
            ]);
            rows
        })
    }

    /// The strip's tiles: numbered image thumbnails, then the files in the
    /// same tile, each with its ×.
    fn render_attachments(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.attachments.is_empty() && self.files.is_empty() && self.pasted.is_empty() {
            return None;
        }
        let images: Vec<_> = self
            .attachments
            .iter()
            .enumerate()
            .map(|(ix, attachment)| {
                image_tile(
                    Some(attachment.image.clone()),
                    rems(64. / 16.),
                    rems(64. / 16.),
                )
                .debug_selector(move || format!("composer-image-{ix}"))
                .child(number_badge(ix + 1))
                .child(
                    remove_button(
                        ("attachment-remove", ix),
                        cx.listener(move |this, _, window, cx| {
                            this.remove_attachment(ix, window, cx);
                        }),
                    )
                    .debug_selector(move || format!("attachment-remove-{ix}")),
                )
            })
            .collect();
        let files = self.files.iter().enumerate().map(|(ix, file)| {
            let tip: SharedString = format!(
                "{} ({})",
                file.path.display(),
                attachments::human_size(file.bytes)
            )
            .into();
            file_tile(("file-tile", ix), &file.name, tip, FileStrip::Composer)
                .debug_selector(move || format!("composer-file-{ix}"))
                .child(
                    remove_button(
                        ("file-remove", ix),
                        cx.listener(move |this, _, _, cx| this.remove_file(ix, cx)),
                    )
                    .debug_selector(move || format!("file-remove-{ix}")),
                )
        });
        let pastes = self.pasted.iter().enumerate().map(|(ix, paste)| {
            pasted_card(ix + 1, paste).child(remove_button(
                ("pasted-remove", ix),
                cx.listener(move |this, _, window, cx| this.remove_pasted(ix, window, cx)),
            ))
        });
        Some(
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_2()
                .children(images)
                .children(files)
                .children(pastes),
        )
    }

    /// The text field; a click anywhere in it focuses the text area.
    fn render_text_field(
        &self,
        ready: bool,
        hint_elapsed: Option<Duration>,
        cx: &mut Context<Self>,
    ) -> Div {
        let weak = cx.entity().downgrade();
        let hint = t(self.composer_placeholder);
        div()
            .relative()
            .min_w_0()
            .text_size(rems(14. / 16.))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.composer
                        .update(cx, |state, cx| state.focus(window, cx));
                }),
            )
            .child(
                Textarea::new(&self.composer)
                    .appearance(false)
                    .disabled(!ready)
                    .aria_label(hint)
                    // Attachment references and quotes use the same chip;
                    // the theme's accent marks the skill the prompt invokes.
                    .token(|token, _, _| {
                        let id = token.token().id();
                        let (tint, icon) = if id.as_ref() == SKILL_TOKEN_ID {
                            (ui::accent(), IconName::Zap)
                        } else if id.as_ref() == QUOTE_TOKEN_ID {
                            (ui::info(), IconName::MessageSquare)
                        } else if id.as_ref() == IMAGE_TOKEN_ID {
                            (ui::info(), IconName::Image)
                        } else {
                            (ui::info(), IconName::FileText)
                        };
                        let chip = InputToken::new(token).icon(icon).text_color(tint);
                        if token.is_selected() {
                            chip
                        } else {
                            chip.bg(tint.opacity(0.12)).border_color(tint.opacity(0.22))
                        }
                    })
                    .on_paste(move |item, window, cx| {
                        weak.update(cx, |this, cx| this.paste_clipboard(item, window, cx))
                            .unwrap_or(false)
                    }),
            )
            .when(self.composer.read(cx).value().is_empty(), |field| {
                field.child(composer_hint(hint, hint_elapsed))
            })
    }

    /// The composer's keystroke effects that play now.
    fn typing_effects(&self, cx: &App) -> TypingEffects {
        crate::shared::kisses::effects(cx).playing(cx.reduce_motion())
    }

    /// The text grew (you typed): play the chosen keystroke effects and
    /// emit a particle from the caret. At most one particle every
    /// `PARTICLE_GAP` and `PARTICLES_MAX` alive. None when Configuration
    /// turned them off, or with reduced motion.
    pub(in crate::features::session) fn emit_typing_particle(&mut self, cx: &mut Context<Self>) {
        let len = self.composer.read(cx).value().len();
        let typed = len > self.composer_len;
        self.composer_len = len;
        if !typed {
            return;
        }
        self.emit_typing_effects(cx);
        if !crate::shared::kisses::typing(cx).plays(cx.reduce_motion()) {
            return;
        }
        self.typing_particles
            .retain(|(at, _, _)| at.elapsed() < PARTICLE_LIFE);
        let recent = self
            .typing_particles
            .last()
            .is_some_and(|(at, _, _)| at.elapsed() < PARTICLE_GAP);
        if recent || self.typing_particles.len() >= PARTICLES_MAX {
            return;
        }
        let Some(caret) = self.composer.read(cx).prepaint_caret_geometry() else {
            return;
        };
        let bounds = caret.cursor_bounds();
        let at = point(bounds.origin.x, bounds.origin.y);
        self.typing_particles
            .push((Instant::now(), at, self.particles_emitted));
        self.particles_emitted += 1;
    }

    /// One keystroke's effects: the shake and glow restart, the combo
    /// counts, and sparks or a ripple start at the caret.
    fn emit_typing_effects(&mut self, cx: &mut Context<Self>) {
        let effects = self.typing_effects(cx);
        if effects.is_empty() {
            return;
        }
        let now = Instant::now();
        let seed = self.particles_emitted;
        self.particles_emitted += 1;
        self.typing_hit = Some((now, seed));
        if effects.has(TypingEffect::Combo) {
            self.typing_combo.hit(now);
        }
        let Some(caret) = self.composer.read(cx).prepaint_caret_geometry() else {
            return;
        };
        let bounds = caret.cursor_bounds();
        let at = point(bounds.origin.x, bounds.origin.y + bounds.size.height / 2.);
        if effects.has(TypingEffect::Pop) {
            self.typing_pops
                .retain(|(born, _, _)| born.elapsed() < POP_LIFE);
            // The letter right before the caret: the one just typed.
            let state = self.composer.read(cx);
            let value = state.value();
            let letter = value
                .get(..state.cursor())
                .and_then(|before| before.chars().last())
                .filter(|c| !c.is_whitespace());
            if let Some(letter) = letter
                && self.typing_pops.len() < MARKS_MAX
            {
                // Centered on the letter, half a letter left of the caret.
                let center = point(at.x - px(4.), at.y);
                self.typing_pops.push((now, center, letter));
            }
        }
        if !(effects.has(TypingEffect::Sparks) || effects.has(TypingEffect::Ripple)) {
            return;
        }
        self.typing_marks
            .retain(|(born, _, _)| born.elapsed() < MARK_LIFE);
        if self.typing_marks.len() < MARKS_MAX {
            self.typing_marks.push((now, at, seed));
        }
    }

    /// Drop expired particles and marks and end a finished focus pulse;
    /// whether the pulse, a shake, a glow or the combo still plays (particles
    /// and marks ask for frames on the live layer instead).
    pub(super) fn composer_animating(&mut self) -> bool {
        self.typing_particles
            .retain(|(at, _, _)| at.elapsed() < PARTICLE_LIFE);
        self.typing_marks
            .retain(|(at, _, _)| at.elapsed() < MARK_LIFE);
        self.typing_pops
            .retain(|(at, _, _)| at.elapsed() < POP_LIFE);
        if self.composer_pulse.is_some_and(|at| at.elapsed() >= PULSE) {
            self.composer_pulse = None;
        }
        let hit = self
            .typing_hit
            .is_some_and(|(at, _)| at.elapsed() < GLOW.max(SHAKE));
        let combo = self
            .typing_combo
            .last()
            .is_some_and(|at| at.elapsed() < COMBO_SHOWN);
        self.composer_pulse.is_some() || hit || combo
    }

    /// How far (0 to 1) the last keystroke's `life` still has to go.
    fn hit_left(&self, life: Duration) -> f32 {
        self.typing_hit.map_or(0., |(at, _)| {
            1. - (at.elapsed().as_secs_f32() / life.as_secs_f32()).min(1.)
        })
    }

    /// The Shake effect's offset now: a few pixels in a direction picked by
    /// the keystroke, easing back to rest.
    fn shake_offset(&self, cx: &App) -> Point<Pixels> {
        let left = self.hit_left(SHAKE);
        if left <= 0. || !self.typing_effects(cx).has(TypingEffect::Shake) {
            return point(px(0.), px(0.));
        }
        let seed = self.typing_hit.map_or(0, |(_, seed)| seed);
        let angle = noise(seed, 7) * std::f32::consts::TAU;
        // Swings back and forth twice while settling.
        let swing = (left * std::f32::consts::PI * 4.).sin() * 2.5 * left;
        point(px(angle.cos() * swing), px(angle.sin() * swing))
    }

    /// The focused composer's edge: petal, brighter just after a keystroke
    /// with the Glow effect on.
    fn focused_edge(&self, cx: &App) -> Hsla {
        let glow = if self.typing_effects(cx).has(TypingEffect::Glow) {
            self.hit_left(GLOW)
        } else {
            0.
        };
        ui::petal().opacity(0.45 + 0.55 * glow)
    }

    /// The Combo effect for the agent pane's top-right corner: `×N` in the
    /// arcade pixel font, springing on each keystroke, under the cheer the
    /// streak has earned (`SUPER HIT!`, `MASTER COMBO!`…); it fades out once
    /// the streak is about to break. None below two keystrokes.
    pub(super) fn render_combo(&self, cx: &App) -> Option<Div> {
        if !self.typing_effects(cx).has(TypingEffect::Combo) {
            return None;
        }
        let count = self.typing_combo.count();
        let since = self.typing_combo.last()?.elapsed();
        if count < 2 || since >= COMBO_SHOWN {
            return None;
        }
        let fade_from = COMBO_SHOWN - COMBO_FADE;
        let alpha = if since > fade_from {
            1. - (since - fade_from).as_secs_f32() / COMBO_FADE.as_secs_f32()
        } else {
            1.
        };
        let pop = ui::spring((since.as_secs_f32() / 0.18).min(1.));
        let shadow = ui::backdrop().opacity(0.5 * alpha);
        Some(
            v_flex()
                .absolute()
                .top(rems(1.))
                .right(rems(24. / 16.))
                .items_end()
                .gap_1p5()
                .children(
                    gentle_core::typing_effects::combo_cheer(count)
                        .map(|cheer| pixel_text(cheer, 2.5, ui::warning().opacity(alpha), shadow)),
                )
                .child(pixel_text(
                    &format!("×{count}"),
                    6. + 2.5 * (1. - pop),
                    ui::petal().opacity(alpha),
                    shadow,
                )),
        )
    }

    /// Paws and notes rise from the caret, swaying and fading; sparks fall
    /// and ripples spread from it. While any are in flight, only the live
    /// layer asks for its next frame; the conversation is reused from its
    /// cache.
    fn render_typing_particles(&self, cx: &App) -> Option<Div> {
        if self.typing_particles.is_empty()
            && self.typing_marks.is_empty()
            && self.typing_pops.is_empty()
        {
            return None;
        }
        let particles = self.typing_particles.clone();
        let marks = self.typing_marks.clone();
        let pops = self.typing_pops.clone();
        let effects = self.typing_effects(cx);
        let build = move || {
            let particles = particles.clone();
            let marks = marks.clone();
            let pops = pops.clone();
            canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    let mut flying = paint_marks(window, &marks, effects);
                    flying |= paint_pops(window, cx, &pops);
                    for (born, from, i) in &particles {
                        let age = born.elapsed().as_secs_f32() / PARTICLE_LIFE.as_secs_f32();
                        if age >= 1. {
                            continue;
                        }
                        flying = true;
                        let i = *i;
                        let travel = 1. - (1. - age).powi(3);
                        let rise = 26. + 18. * noise(i, 2);
                        let drift = (noise(i, 1) * 2. - 1.) * 12.;
                        let sway = (age * 9. + i as f32).sin() * 4.;
                        let at = point(
                            from.x + px(drift * travel + sway),
                            from.y - px(rise * travel),
                        );
                        let grow = ui::spring((age * 3.).min(1.));
                        let dot = (1.1 + 0.4 * noise(i, 3)) * (0.5 + 0.5 * grow);
                        let alpha = if age > 0.55 { (1. - age) / 0.45 } else { 1. };
                        paint_particle(window, i, at, dot, alpha);
                    }
                    // Only the layer's copy paints: the slot's is invisible.
                    if flying {
                        ui::request_animation_frame(window);
                    }
                },
            )
            .absolute()
            .size_0()
            .into_any_element()
        };
        Some(
            self.live_slots
                .slot("typing-particles", build)
                .absolute()
                .size_0(),
        )
    }

    /// Play the focus pulse (none with reduced motion): frames are asked
    /// for until it's over ([`Self::composer_animating`]). Timed from
    /// `composer_pulse` rather than `with_animation`, whose progress is
    /// lost when the session view is reused from cache, which would replay
    /// the pulse on every later redraw.
    pub(in crate::features::session) fn start_composer_pulse(&mut self, cx: &mut Context<Self>) {
        if !cx.reduce_motion() {
            self.composer_pulse = Some(Instant::now());
        }
    }

    /// The composer's box (background, border, shadow), drawn as a layer
    /// behind its content. During the focus pulse it swells outward on
    /// every side and settles back along one smooth arc. Only this layer
    /// moves (it's absolute), so the text, the buttons and everything
    /// around stay put, and nothing stays bigger.
    fn composer_shell(&self, cx: &App) -> Div {
        /// How far the pulse reaches past the box, on every side.
        const REACH: f32 = 6.;
        let t = self
            .composer_pulse
            .map(|at| (at.elapsed().as_secs_f32() / PULSE.as_secs_f32()).min(1.))
            .unwrap_or(1.);
        let out = px(-REACH * (std::f32::consts::PI * ease_in_out(t)).sin());
        div()
            .absolute()
            .top(out)
            .bottom(out)
            .left(out)
            .right(out)
            .rounded_2xl()
            .border_1()
            .border_color(if self.composer_focused {
                self.focused_edge(cx)
            } else {
                ui::border()
            })
            .bg(ui::surface())
            .shadow_lg()
    }

    /// The composer in the chosen input style, and for Prompt the status
    /// strip the pane draws along its bottom edge, edge to edge.
    pub(super) fn render_composer(
        &self,
        rem_size: Pixels,
        hint_elapsed: Option<Duration>,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let input = self.composer.read(cx).value();
        let typed = input.trim();
        let empty = typed.is_empty() && self.attachments.is_empty() && self.files.is_empty();
        let ready = self.backend.is_ready();
        let style = crate::features::session::input_style::style(cx);
        let stop_now = self.stoppable() && empty;
        let send_tip = if self.transcript.running && !typed.starts_with(['!', '/']) {
            t("Queue for the next turn")
        } else {
            t("Send")
        };

        let action_button = match style {
            InputStyle::Bar => self.bar_action(stop_now, empty || !ready, send_tip, cx),
            InputStyle::Prompt => self.console_action(stop_now, empty || !ready, send_tip, cx),
            InputStyle::Soft => self.soft_action(stop_now, empty || !ready, send_tip, cx),
            _ if stop_now => Button::new("stop")
                .small()
                .danger()
                .rounded(px(999.))
                .child(div().size(rems(9. / 16.)).rounded_sm().bg(ui::well()))
                .tooltip(t("Stop ({shortcut})").replace("{shortcut}", ui::shortcut(".").as_ref()))
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                .into_any_element(),
            _ => Button::new("send")
                .small()
                .primary()
                .rounded(px(999.))
                .icon(Icon::new(IconName::ArrowUp))
                .tooltip(send_tip)
                .disabled(empty || !ready)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
                .into_any_element(),
        };

        let width = self.pane_width.get();
        let narrow = width < f32::from(rems(NARROW / 16.).to_pixels(rem_size));
        // The activity line folds every extension status (and the legacy
        // limit chips) into one chip below `TINY`.
        let collapse = width < f32::from(rems(TINY / 16.).to_pixels(rem_size));
        // When the legacy limit chips are on the activity line, the plan
        // chip has nothing to add: one number, never the same percent twice.
        let legacy_chips_shown = !collapse && !self.extension.rate_limits.is_empty();
        let isolated = self.isolated.is_some();
        let attach = Button::new("attach")
            .ghost()
            .xsmall()
            .text_color(ui::muted())
            .icon(Icon::new(IconName::Paperclip))
            .tooltip(t("Attach files or images (or paste / drop them)"))
            .disabled(!ready)
            .on_click(cx.listener(|this, _, window, cx| this.pick_attachments(window, cx)));
        let attach = (!isolated).then_some(attach);
        // The profile, model, effort and plan chips every style keeps together.
        let controls = h_flex()
            .min_w_0()
            .flex_shrink(1.)
            .gap_1p5()
            .items_center()
            .when(!isolated, |this| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .child(self.render_profile_picker(narrow, cx)),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .overflow_hidden()
                    .child(self.render_model_picker(narrow, cx)),
            )
            .when(
                self.models.current.as_ref().is_some_and(|m| m.reasoning),
                |this| this.child(self.render_effort_picker(collapse, cx)),
            )
            // The plan-limits chip keeps its width; the model picker before
            // it is the one that shrinks in a narrow pane.
            .when_some(
                self.render_plan_limits_chip(legacy_chips_shown, cx),
                |this, chip| this.child(div().flex_shrink_0().child(chip)),
            );

        // What the session spent, quiet beside the send; a narrow pane
        // leaves it out.
        let usage = (!narrow)
            .then(|| self.render_usage_chip())
            .flatten()
            .map(|chip| {
                div()
                    .debug_selector(|| "context-usage-chip".into())
                    .flex_shrink_0()
                    .child(chip)
            });
        let ring = self.usage.context_visible(ready).then(|| {
            div()
                .id("context-ring")
                .debug_selector(|| "context-ring".into())
                .relative()
                .flex_shrink_0()
                .child(self.render_context_control(cx))
                .when(self.usage.compacting, |ring| {
                    ring.child(
                        self.live_slots
                            .slot("context-compaction-orbit", || {
                                ui::paused_orbit(ui::info(), rems(99.)).into_any_element()
                            })
                            .debug_selector(|| "context-compaction-orbit".into())
                            .absolute()
                            .top(px(-2.))
                            .left(px(-2.))
                            .right(px(-2.))
                            .bottom(px(-2.)),
                    )
                })
        });
        let action = div()
            .relative()
            .flex_shrink_0()
            .child(action_button)
            .children(self.action_ring(style));
        let spacer = || div().flex_1().min_w_0();
        let row = || h_flex().w_full().min_w_0().gap_1p5().items_center();
        // The line or frame a focused composer lights up.
        let focused_edge = self.focused_edge(cx);
        let edge = |rest: Hsla| {
            if self.composer_focused {
                focused_edge
            } else {
                rest
            }
        };
        let attachments = self.render_attachments(cx);
        let text = self.render_text_field(ready, hint_elapsed, cx);
        let pad = |d: Div| if narrow { d.px_3() } else { d.px_4() };

        let mut strip = None;
        let composer = match style {
            // A floating card, its controls inside.
            InputStyle::Card => v_flex().w_full().min_w_0().gap_1p5().child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .child(self.composer_shell(cx))
                    .child(
                        pad(v_flex())
                            .relative()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .gap_2()
                            .pt_4()
                            .pb_2p5()
                            .children(attachments)
                            .child(text)
                            .child(
                                row()
                                    .children(attach)
                                    .child(controls)
                                    .child(spacer())
                                    .children(ring)
                                    .children(usage)
                                    .child(action),
                            ),
                    ),
            ),
            // Spine: the pane's dock draws the strip and its hairline (see
            // `Render for SessionView`); here the plain text, then one row:
            // flat model and effort chips, a divider, attach, and a
            // keycap send or a Stop · esc button at the end.
            InputStyle::Bar => v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .children(attachments)
                .child(div().px_1().min_h(rems(28. / 16.)).child(text))
                .child(
                    row()
                        .gap_1()
                        .child(controls)
                        .child(
                            div()
                                .flex_none()
                                .w(px(1.))
                                .h(rems(14. / 16.))
                                .mx_1()
                                .bg(ui::border()),
                        )
                        .children(attach)
                        .child(spacer())
                        .children(ring)
                        .children(usage)
                        .child(action),
                ),
            // Console: a framed `❯` line in the code font; the model,
            // spend and keys move to a status strip along the pane's
            // bottom edge, as a terminal's status line.
            InputStyle::Prompt => {
                let segment = |d: Div| {
                    d.h_full()
                        .flex()
                        .items_center()
                        .flex_none()
                        .px_2p5()
                        .border_r_1()
                        .border_color(ui::border())
                };
                strip = Some(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .h(rems(26. / 16.))
                        .flex_none()
                        .border_t_1()
                        .border_color(ui::border())
                        .bg(ui::well())
                        // Its bottom corners follow the pane's.
                        .rounded_b_xl()
                        .font_family(ui::mono())
                        .text_size(ui::code_rems(12.))
                        .text_color(ui::faint())
                        .overflow_hidden()
                        .child(
                            segment(div())
                                .rounded_bl_xl()
                                .bg(ui::accent().opacity(0.16))
                                .child(paw_morph::still(ui::code_rems(12.), ActionKind::Other)),
                        )
                        .child(segment(div()).min_w_0().flex_shrink(1.).child(controls))
                        .child(segment(div()).px_1().children(attach))
                        .child(spacer())
                        .children(ring)
                        .children(usage.map(|usage| {
                            segment(div()).px_1().border_r_0().border_l_1().child(usage)
                        }))
                        .child(segment(div()).border_r_0().border_l_1().child(action))
                        .into_any_element(),
                );
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .pl_3()
                    .pr_1()
                    .py(rems(2. / 16.))
                    .relative()
                    .rounded_md()
                    .border_1()
                    .border_color(edge(ui::border_strong()))
                    .bg(ui::well())
                    .font_family(ui::mono())
                    // On the text's first line: the text area's own top
                    // padding, then a line as tall as its lines.
                    .child(
                        div()
                            .flex_none()
                            .pt(TEXT_PAD)
                            .text_size(rems(14. / 16.))
                            .line_height(relative(TEXT_LINE))
                            .text_color(ui::accent())
                            .child("❯"),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .children(attachments)
                            .child(text),
                    )
            }
            // One rounded pill: attach, text and send on a line; the
            // model and spend in a quiet row below.
            InputStyle::Pill => v_flex()
                .w_full()
                .min_w_0()
                .gap_1p5()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_end()
                        .gap_1()
                        .px_1p5()
                        .relative()
                        .rounded(rems(22. / 16.))
                        .border_1()
                        .border_color(edge(ui::border()))
                        .bg(ui::surface())
                        // Attach and send sit centered on the last line of
                        // text: each in a box as tall as one line with the
                        // text area's padding.
                        .children(attach.map(on_text_line))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .children(attachments.map(|a| div().pt_2().child(a)))
                                .child(text),
                        )
                        .child(on_text_line(action)),
                )
                .child(
                    row()
                        .px_2()
                        .child(controls)
                        .child(spacer())
                        .children(ring)
                        .children(usage),
                ),
            // Soft (after Devin's): a rounded box, the text on top and a
            // row of quiet round controls under it, the spend, the model
            // and a filled send at its end.
            InputStyle::Soft => v_flex().w_full().min_w_0().gap_1p5().child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .px_2()
                    .pt_1p5()
                    .pb_2()
                    .gap_1()
                    .relative()
                    .rounded(rems(20. / 16.))
                    .border_1()
                    .border_color(edge(ui::border()))
                    .bg(ui::surface())
                    .children(attachments.map(|a| div().px_2p5().pt_2().child(a)))
                    .child(div().min_h(rems(56. / 16.)).child(text))
                    .child(
                        row()
                            .px_0p5()
                            .children(attach)
                            .child(spacer())
                            .children(ring)
                            .children(usage)
                            .child(controls)
                            .child(action),
                    ),
            ),
        };

        let main = v_flex()
            .w_full()
            .min_w_0()
            .max_w(rems(720. / 16.))
            .gap_1p5()
            .children(self.render_slash_menu(cx))
            .children(self.render_dialog(cx))
            .children(self.render_review_confirm(cx))
            .child(self.render_activity(rem_size, cx))
            .children(self.render_held_queue(cx))
            .child({
                // Shake moves the whole composer.
                let shake = self.shake_offset(cx);
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .left(shake.x)
                    .top(shake.y)
                    .child(composer)
            })
            .children(self.render_typing_particles(cx));
        (main.into_any_element(), strip)
    }

    /// Spine's keys: Stop as a framed button that names its key, send as a
    /// small ↵ keycap.
    fn bar_action(
        &self,
        stop: bool,
        blocked: bool,
        send_tip: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if stop {
            return h_flex()
                .id("stop")
                .h(rems(28. / 16.))
                .px_2p5()
                .gap_1p5()
                .rounded_md()
                .bg(ui::surface())
                .border_1()
                .border_color(ui::border_strong())
                .cursor_pointer()
                .hover(|s| s.bg(ui::surface_hover()))
                .tooltip(move |window, cx| {
                    Tooltip::new(
                        t("Stop (esc · {shortcut})")
                            .replace("{shortcut}", ui::shortcut(".").as_ref()),
                    )
                    .build(window, cx)
                })
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                .child(div().size(rems(8. / 16.)).rounded_sm().bg(ui::fg()))
                .child(
                    div()
                        .text_size(rems(12. / 16.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui::fg())
                        .child(t("Stop")),
                )
                .child(
                    div()
                        .font_family(ui::mono())
                        .text_size(ui::code_rems(11.))
                        .text_color(ui::faint())
                        .child("esc"),
                )
                .into_any_element();
        }
        h_flex()
            .id("send")
            .h(rems(26. / 16.))
            .min_w(rems(30. / 16.))
            .px_2()
            .justify_center()
            .rounded_md()
            .bg(ui::surface())
            .border_1()
            .border_color(ui::border_strong())
            .text_size(rems(12. / 16.))
            .tooltip(move |window, cx| Tooltip::new(send_tip).build(window, cx))
            .map(|d| {
                if blocked {
                    d.text_color(ui::faint())
                } else {
                    d.text_color(ui::muted())
                        .cursor_pointer()
                        .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
                }
            })
            .child("↵")
            .into_any_element()
    }

    /// Console's keys, as a terminal's status line names them: `esc stop`
    /// while the agent runs, else `↵ send`.
    fn console_action(
        &self,
        stop: bool,
        blocked: bool,
        send_tip: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, word) = if stop {
            ("esc", "stop")
        } else {
            ("↵", "send")
        };
        h_flex()
            .id(if stop { "stop" } else { "send" })
            .gap_1()
            .child(div().text_color(ui::muted()).child(key))
            .child(word)
            .map(|d| {
                if stop {
                    d.cursor_pointer()
                        .hover(|s| s.text_color(ui::danger()))
                        .tooltip(|window, cx| Tooltip::new(t("Stop the agent")).build(window, cx))
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                } else if blocked {
                    d.opacity(0.6)
                } else {
                    d.cursor_pointer()
                        .hover(|s| s.text_color(ui::fg()))
                        .tooltip(move |window, cx| Tooltip::new(send_tip).build(window, cx))
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
                }
            })
            .into_any_element()
    }

    /// Soft's send: a filled round button in the text color (the page
    /// color for its arrow), dimmed until there's something to send; a
    /// square while the agent runs stops it.
    fn soft_action(
        &self,
        stop: bool,
        blocked: bool,
        send_tip: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = h_flex()
            .id(if stop { "stop" } else { "send" })
            .size(rems(28. / 16.))
            .flex_none()
            .justify_center()
            .rounded_full()
            .bg(ui::fg());
        if stop {
            return button
                .cursor_pointer()
                .hover(|s| s.opacity(0.85))
                .tooltip(move |window, cx| {
                    Tooltip::new(
                        t("Stop ({shortcut})").replace("{shortcut}", ui::shortcut(".").as_ref()),
                    )
                    .build(window, cx)
                })
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                .child(div().size(rems(9. / 16.)).rounded_sm().bg(ui::screen_bg()))
                .into_any_element();
        }
        button
            .tooltip(move |window, cx| Tooltip::new(send_tip).build(window, cx))
            .map(|d| {
                if blocked {
                    d.opacity(0.3)
                } else {
                    d.cursor_pointer()
                        .hover(|s| s.opacity(0.85))
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
                }
            })
            .child(
                Icon::new(IconName::ArrowUp)
                    .small()
                    .text_color(ui::screen_bg()),
            )
            .into_any_element()
    }
}

/// The composer text area's own padding above and below its text
/// (gpui-component's multi-line padding at the default size).
const TEXT_PAD: Pixels = px(8.);
/// The text area's line height, relative to its 14 px text.
const TEXT_LINE: f32 = 1.5;

/// `element` centered on one line of the composer's text, padding
/// included: beside a text area it lines up with its line.
fn on_text_line(element: impl IntoElement) -> Div {
    div().flex_none().py(TEXT_PAD).child(
        div()
            .h(rems(14. * TEXT_LINE / 16.))
            .flex()
            .items_center()
            .child(element),
    )
}

/// The × in an attachment's top-right corner.
fn remove_button(
    id: impl Into<ElementId>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .absolute()
        .top(rems(3. / 16.))
        .right(rems(3. / 16.))
        .size(rems(18. / 16.))
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(ui::well())
        .cursor_pointer()
        .hover(|s| s.bg(ui::danger()))
        .tooltip(|window, cx| Tooltip::new(t("Remove")).build(window, cx))
        .on_click(on_click)
        .child(Icon::new(IconName::X).xsmall().text_color(ui::fg()))
}

/// Pasted text `n` waiting to be sent: a page with its first lines in tiny
/// type, then `#N` and how many lines it has.
fn pasted_card(n: usize, paste: &PastedText) -> Div {
    let lines = match paste.lines {
        1 => t("+1 line").to_string(),
        lines => t("+{count} lines").replace("{count}", &lines.to_string()),
    };
    h_flex()
        .relative()
        .flex_shrink_0()
        .h(rems(64. / 16.))
        .pl(rems(7. / 16.))
        .pr(rems(30. / 16.))
        .gap_2p5()
        .rounded_lg()
        .border_1()
        .border_color(ui::border_strong())
        .bg(ui::surface())
        .child(
            div()
                .flex_shrink_0()
                .w(rems(38. / 16.))
                .h(rems(48. / 16.))
                .p(rems(4. / 16.))
                .rounded_md()
                .overflow_hidden()
                .border_1()
                .border_color(ui::border())
                .bg(ui::well())
                .font_family(ui::mono())
                .text_size(ui::code_rems(5.))
                .line_height(ui::code_rems(6.))
                .text_color(ui::faint())
                .whitespace_nowrap()
                .child(paste.preview.clone()),
        )
        .child(
            v_flex()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Icon::new(if paste.quote {
                                IconName::MessageSquare
                            } else {
                                IconName::FileText
                            })
                            .xsmall()
                            .text_color(ui::muted()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui::fg())
                                .child(if paste.quote {
                                    t("Quote #{n}").replace("{n}", &n.to_string())
                                } else {
                                    format!("#{n}")
                                }),
                        ),
                )
                .child(
                    div()
                        .text_size(rems(11. / 16.))
                        .text_color(ui::muted())
                        .child(lines),
                ),
        )
}

/// Paint the live sparks and ripples (`marks`: when, where, number) for the
/// effects turned on; whether any is still alive.
fn paint_marks(
    window: &mut Window,
    marks: &[(Instant, Point<Pixels>, usize)],
    effects: TypingEffects,
) -> bool {
    let sparks = effects.has(TypingEffect::Sparks);
    let ripple = effects.has(TypingEffect::Ripple);
    let mut alive = false;
    for (born, at, seed) in marks {
        let age = born.elapsed().as_secs_f32() / MARK_LIFE.as_secs_f32();
        if age >= 1. {
            continue;
        }
        alive = true;
        let fade = 1. - age;
        let out = 1. - (1. - age).powi(3);
        if ripple {
            let radius = 3. + 20. * out;
            let bounds = Bounds::new(
                point(at.x - px(radius), at.y - px(radius)),
                size(px(radius * 2.), px(radius * 2.)),
            );
            window.paint_quad(quad(
                bounds,
                px(radius),
                transparent_black(),
                px(1.5),
                ui::petal().opacity(0.7 * fade),
                BorderStyle::default(),
            ));
        }
        if sparks {
            for k in 0..5 {
                let i = seed * 5 + k;
                // Up and out to either side, then gravity pulls them down.
                let angle = -std::f32::consts::PI * (0.1 + 0.8 * noise(i, 11));
                let speed = 14. + 12. * noise(i, 12);
                let x = angle.cos() * speed * out;
                let y = angle.sin() * speed * out + 30. * age * age;
                let dot = 2. + noise(i, 13);
                let color = if k % 2 == 0 {
                    ui::petal()
                } else {
                    ui::accent()
                };
                window.paint_quad(fill(
                    Bounds::new(
                        point(at.x + px(x - dot / 2.), at.y + px(y - dot / 2.)),
                        size(px(dot), px(dot)),
                    ),
                    color.opacity(fade),
                ));
            }
        }
    }
    alive
}

/// Paint the popping letters (`pops`: when, center, letter): each shrinks a
/// little, then grows past its size while it fades. Whether any is alive.
fn paint_pops(window: &mut Window, cx: &mut App, pops: &[(Instant, Point<Pixels>, char)]) -> bool {
    let base = rems(14. / 16.).to_pixels(window.rem_size());
    let font = window.text_style().font();
    let mut alive = false;
    for (born, center, letter) in pops {
        let age = born.elapsed().as_secs_f32() / POP_LIFE.as_secs_f32();
        if age >= 1. {
            continue;
        }
        alive = true;
        // Down to 60 % in the first third, then out to 220 %.
        let scale = if age < 0.3 {
            1. - 0.4 * (age / 0.3)
        } else {
            let t = (age - 0.3) / 0.7;
            0.6 + 1.6 * (1. - (1. - t).powi(2))
        };
        let alpha = if age < 0.5 { 1. } else { (1. - age) / 0.5 };
        let text: SharedString = letter.to_string().into();
        let size = base * scale;
        let run = TextRun {
            len: text.len(),
            font: font.clone(),
            color: ui::petal().opacity(alpha),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(text, size, &[run], None);
        let origin = point(center.x - line.width / 2., center.y - size * 0.6);
        let _ = line.paint(origin, size * 1.2, TextAlign::Left, None, window, cx);
    }
    alive
}
