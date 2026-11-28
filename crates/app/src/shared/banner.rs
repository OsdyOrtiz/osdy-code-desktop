//! The Osdy Code banner and its animated raccoon badge.

use std::path::Path;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::shared::{themes, ui};

#[path = "brand/orbit.rs"]
mod orbit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BannerConfig {
    pub show_rose: bool,
    pub show_text_logo: bool,
}

impl Default for BannerConfig {
    fn default() -> Self {
        Self {
            show_rose: true,
            show_text_logo: true,
        }
    }
}

impl BannerConfig {
    /// Width in unscaled banner units, including the gap only when both layers show.
    pub fn width(self) -> f32 {
        match (self.show_rose, self.show_text_logo) {
            (true, true) => BADGE + GAP + WORDMARK,
            (true, false) => BADGE,
            (false, true) => WORDMARK,
            (false, false) => 0.,
        }
    }

    /// Reserve the banner's layout without loading images or asking for frames.
    pub fn placeholder(self, scale: f32) -> impl IntoElement {
        let height = if self.show_rose {
            BADGE
        } else if self.show_text_logo {
            WORDMARK / WORDMARK_ASPECT
        } else {
            0.
        };
        div().w(px(self.width() * scale)).h(px(height * scale))
    }

    /// The badge's mouth, relative to the banner's center, in unscaled units.
    pub fn particle_anchor(self) -> Option<(f32, f32)> {
        self.show_rose.then(|| {
            let x = BADGE / 2. - self.width() / 2.;
            // Mouth anchor sits below the nose at (192, 260) on the badge canvas.
            let y = (260. - BADGE_CANVAS / 2.) * (BADGE / BADGE_CANVAS);
            (x, y)
        })
    }
}

/// `<config>/banner.json`, tolerant like the launcher's own read: missing or
/// malformed fields fall back to the defaults. Its `color` picks the
/// terminal banner's palette and is ignored by the desktop.
pub fn read_config(config_home: &Path) -> BannerConfig {
    let default = BannerConfig::default();
    let Ok(raw) = std::fs::read_to_string(config_home.join("banner.json")) else {
        return default;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return default;
    };
    BannerConfig {
        show_rose: value["showRose"].as_bool().unwrap_or(default.show_rose),
        show_text_logo: value["showTextLogo"]
            .as_bool()
            .unwrap_or(default.show_text_logo),
    }
}

/// The brand's Tokyo Night palette, the same in every app theme: the
/// welcome screen is drawn in it. The banner follows the theme, except the
/// default one, where it keeps the artwork's own colors.
/// Blue and violet carry the brand, green marks finished steps and amber is
/// the small warm accent (the step counter).
pub mod night {
    use gpui_kit::{Hsla, rgb};

    /// Night blue background.
    pub fn bg() -> Hsla {
        rgb(0x1a1b26).into()
    }
    /// "Osdy" and the primary button.
    pub fn blue() -> Hsla {
        rgb(0x7aa2f7).into()
    }
    /// "Code" and the raccoon's details.
    pub fn violet() -> Hsla {
        rgb(0xbb9af7).into()
    }
    /// Checks and "Ready" chips.
    pub fn green() -> Hsla {
        rgb(0x9ece6a).into()
    }
    /// The logo's cursor and the step counter.
    pub fn amber() -> Hsla {
        rgb(0xe0af68).into()
    }
    /// Main text, a very light lavender.
    pub fn text() -> Hsla {
        rgb(0xc0caf5).into()
    }
    /// Secondary text.
    pub fn muted() -> Hsla {
        rgb(0xa9b1d6).into()
    }
    /// Tertiary text: versions, hints.
    pub fn faint() -> Hsla {
        rgb(0x737aa2).into()
    }
    /// Deep Tokyo Night purple: the see-through veil over animated scenes.
    pub fn plum() -> Hsla {
        rgb(0x1e1538).into()
    }
    /// Raised rows on the background.
    pub fn panel() -> Hsla {
        rgb(0x1f2335).into()
    }
    /// Tracks and wells.
    pub fn well() -> Hsla {
        rgb(0x292e42).into()
    }
    /// Quiet lines: rails still waiting, outlines.
    pub fn line() -> Hsla {
        rgb(0x3b4261).into()
    }
}

/// Drive `reveal` linearly from 0 to 1 over this interval.
pub const WRITE: Duration = Duration::from_millis(2600);

const BADGE: f32 = 48.;
const BADGE_CANVAS: f32 = 384.;
const GAP: f32 = 5.;
const WORDMARK: f32 = 122.;
const WORDMARK_ASPECT: f32 = 1130. / 229.;
// The cursor SVG retains the wordmark viewBox (left edge 4) and the source's
// glyph origin at x=1017.29. Move the entire layer left to meet the clip edge.
const CURSOR_AT: f32 = (1017.29 - 4.) / 1130.;
const CURSOR_PERIOD: Duration = Duration::from_secs(1);
/// One idle cycle: a quick blink halfway through, then a slower wink (`_ >`).
const EYE_PERIOD: Duration = Duration::from_secs(10);

fn cursor_edge(reveal: f32) -> f32 {
    let t = reveal.clamp(0., 1.);
    CURSOR_AT * t * t * (3. - 2. * t)
}

fn cursor_on(seconds: f32) -> bool {
    seconds % CURSOR_PERIOD.as_secs_f32() < 0.5
}

fn eyes_closed(seconds: f32) -> bool {
    (4.85..5.).contains(&(seconds % EYE_PERIOD.as_secs_f32()))
}

fn winking(seconds: f32) -> bool {
    seconds % EYE_PERIOD.as_secs_f32() >= 9.3
}

/// Vertical offset in badge-canvas units: two bobs per eye cycle.
fn badge_bob(progress: f32) -> f32 {
    8. * (2. * std::f32::consts::TAU * progress).sin()
}

/// One of `ui`'s palette reads, resolved at paint time so a theme switch repaints.
type ThemeColor = fn() -> Hsla;

/// The brand's own color in the default theme, the theme's color in any other.
fn ink(theme: ThemeColor, own: u32) -> Hsla {
    if themes::is_default() {
        rgb(own).into()
    } else {
        theme()
    }
}

/// The raccoon's one-color layers, bottom to top, with the theme color and the
/// artwork's own color. The disc and nose take the theme's well so the badge
/// reads as a darker hole.
const BADGE_LAYERS: [(&str, ThemeColor, u32); 8] = [
    ("brand/badge/disc.svg", solid_well, 0x15162a),
    ("brand/badge/blue-fur.svg", ui::info, 0x739bfd),
    ("brand/badge/inner-ears.svg", ui::faint, 0x71779f),
    ("brand/badge/amber-tuft.svg", ui::warning, 0xe3aa69),
    ("brand/badge/brows-and-cheeks.svg", ui::muted, 0xb4c3f8),
    ("brand/badge/muzzle.svg", ui::fg, 0xc3cef9),
    ("brand/badge/nose.svg", solid_well, 0x16182b),
    ("brand/badge/code-eyes.svg", ui::teal, 0x74cbfd),
];

/// The well without the glass theme's see-through alpha: the nose and the blink
/// covers must hide what sits under them.
fn solid_well() -> Hsla {
    Hsla {
        a: 1.,
        ..ui::well()
    }
}

/// One tinted layer stretched over its parent.
fn layer(path: &'static str, color: Hsla) -> impl IntoElement {
    svg()
        .path(path)
        .absolute()
        .inset_0()
        .size_full()
        .text_color(color)
}

/// Circular badge in the theme's colors, static when the caller has reduced motion enabled.
pub fn badge(side: f32, still: bool) -> AnyElement {
    let side = px(side);
    let art = move || {
        div()
            .relative()
            .size(side)
            .children(BADGE_LAYERS.map(|(path, theme, own)| layer(path, ink(theme, own))))
    };
    let badge = div().relative().flex_none().size(side);
    if still {
        return badge.child(art()).into_any_element();
    }
    badge
        .with_animation(
            "brand-badge-motion",
            Animation::new(EYE_PERIOD).repeat(),
            move |el, t| {
                let seconds = t * EYE_PERIOD.as_secs_f32();
                let bob = badge_bob(t);
                // A mask covers the open chevron with the disc and draws the shut eye.
                let mask = |eye: [&'static str; 2], visible: bool| {
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(if visible { 1. } else { 0. })
                        .child(layer(eye[0], ink(solid_well, 0x15162a)))
                        .child(layer(eye[1], ink(ui::teal, 0x74cbfd)))
                };
                // Moving their parent keeps the image and eye masks in lockstep.
                el.child(
                    art()
                        .top(side * (bob / BADGE_CANVAS))
                        .child(mask(
                            [
                                "brand/badge/eyes-closed-cover.svg",
                                "brand/badge/eyes-closed-line.svg",
                            ],
                            eyes_closed(seconds),
                        ))
                        .child(mask(
                            [
                                "brand/badge/eyes-wink-cover.svg",
                                "brand/badge/eyes-wink-line.svg",
                            ],
                            winking(seconds),
                        )),
                )
                // The comet has a fixed path; only its occlusion follows the disc.
                .child(orbit_comet(4. * t + 0.18, bob))
            },
        )
        .into_any_element()
}

fn orbit_comet(phase: f32, bob: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let scale = bounds.size.width / BADGE_CANVAS;
            let purple = ink(ui::purple, 0xbb9af7);
            let cyan = ink(ui::teal, 0x7dcfff);
            for i in (0..=10).rev() {
                let p = orbit::position(phase - i as f32 * 0.006, bob);
                if p.visibility == 0. {
                    continue;
                }
                let x = bounds.origin.x + scale * p.x;
                let y = bounds.origin.y + scale * p.y;
                let mut disc = |diameter: f32, ink: Hsla, alpha: f32| {
                    let side = scale * diameter;
                    let at = point(x - side / 2., y - side / 2.);
                    window.paint_quad(
                        fill(
                            Bounds::new(at, size(side, side)),
                            ink.opacity(alpha * p.visibility),
                        )
                        .corner_radii(side / 2.),
                    );
                };
                if i == 0 {
                    disc(33., purple, 0.18);
                    disc(23., cyan, 0.45);
                    disc(14., cyan, 0.95);
                    disc(8., white(), 1.);
                } else {
                    let fade = 1. - i as f32 / 11.;
                    disc(
                        5. + 8. * fade,
                        if i < 4 { cyan } else { purple },
                        0.82 * fade,
                    );
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

fn wordmark(scale: f32, reveal: f32, still: bool) -> impl IntoElement {
    let width = px(WORDMARK * scale);
    let height = width / WORDMARK_ASPECT;
    // Each word is a one-color layer on the full wordmark canvas, tinted by the theme.
    let word = |path: &'static str, color: Hsla| {
        svg()
            .path(path)
            .absolute()
            .top_0()
            .left_0()
            .w(width)
            .h(height)
            .text_color(color)
    };
    let reveal = if still { 1. } else { reveal };
    let edge = cursor_edge(reveal);
    let cursor = div()
        .absolute()
        .top_0()
        .left(width * (edge - CURSOR_AT))
        .w(width)
        .h(height)
        .child(
            svg()
                .path("brand/cursor.svg")
                .size_full()
                .text_color(ink(ui::warning, 0xe0af68)),
        );
    let cursor = if still || reveal < 1. {
        cursor.into_any_element()
    } else {
        cursor
            .with_animation(
                "banner-cursor",
                Animation::new(CURSOR_PERIOD).repeat(),
                |el, t| {
                    el.opacity(if cursor_on(t * CURSOR_PERIOD.as_secs_f32()) {
                        1.
                    } else {
                        0.
                    })
                },
            )
            .into_any_element()
    };
    div()
        .relative()
        .flex_none()
        .w(width)
        .h(height)
        .overflow_hidden()
        .child(
            div()
                .relative()
                .w(width * edge)
                .h(height)
                .overflow_hidden()
                .child(word("brand/wordmark-osdy.svg", ink(ui::info, 0x7aa2f7)))
                .child(word("brand/wordmark-code.svg", ink(ui::purple, 0xbb9af7))),
        )
        .child(cursor)
}

/// The brand in the theme's colors, or its own in the default theme. Reduced motion shows the completed,
/// static art regardless of the caller's reveal progress.
pub fn banner(config: BannerConfig, scale: f32, reveal: f32) -> impl IntoElement {
    Banner {
        config,
        scale,
        reveal,
    }
}

#[derive(IntoElement)]
struct Banner {
    config: BannerConfig,
    scale: f32,
    reveal: f32,
}

impl RenderOnce for Banner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let still = cx.reduce_motion();
        div()
            .flex()
            .items_center()
            .gap(px(self.scale * GAP))
            .when(self.config.show_rose, |el| {
                el.child(badge(BADGE * self.scale, still))
            })
            .when(self.config.show_text_logo, |el| {
                el.child(wordmark(self.scale, self.reveal, still))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{BannerConfig, read_config};

    #[test]
    fn cursor_moves_with_the_clip_and_lands_on_the_svg_glyph() {
        let edge = super::cursor_edge;
        assert_eq!(edge(-0.1), 0.);
        assert!(0. < edge(0.25) && edge(0.25) < edge(0.5));
        assert!(edge(0.5) < edge(0.75) && edge(0.75) < edge(1.));
        assert!((edge(1.) - (1017.29 - 4.) / 1130.).abs() < 0.0001);
        assert_eq!(edge(1.1), edge(1.));
    }

    #[test]
    fn idle_blinks_are_steps_and_repeat() {
        use super::{cursor_on, eyes_closed, winking};
        assert!(cursor_on(0.));
        assert!(cursor_on(0.49));
        assert!(!cursor_on(0.5));
        assert!(!cursor_on(0.99));
        assert!(cursor_on(1.));
        assert!(!eyes_closed(0.));
        assert!(!eyes_closed(4.84));
        assert!(eyes_closed(4.85));
        assert!(eyes_closed(4.99));
        assert!(!eyes_closed(5.));
        assert!(eyes_closed(14.9));
        assert!(!winking(4.9));
        assert!(!winking(9.29));
        assert!(winking(9.3));
        assert!(winking(9.99));
        assert!(!winking(10.));
        assert!(!eyes_closed(9.5));
    }

    #[test]
    fn badge_bob_is_gentle_and_repeats_at_the_eye_cycle_seam() {
        let bob = super::badge_bob;
        let near = |a: f32, b: f32| (a - b).abs() < 0.0001;
        assert!(near(bob(0.), 0.));
        assert!(near(bob(0.125), 8.));
        assert!(near(bob(0.375), -8.));
        for i in 0..=100 {
            let progress = i as f32 / 100.;
            assert!(bob(progress).abs() <= 8.);
            assert!(near(bob(progress), bob(progress + 0.5)));
        }
    }

    #[test]
    fn particles_track_the_badge_when_the_wordmark_is_hidden() {
        let both = BannerConfig::default();
        let badge_only = BannerConfig {
            show_text_logo: false,
            ..both
        };
        let text_only = BannerConfig {
            show_rose: false,
            ..both
        };
        let (both_x, both_y) = both.particle_anchor().unwrap();
        let (badge_x, badge_y) = badge_only.particle_anchor().unwrap();
        assert_eq!(badge_x, 0.);
        assert_eq!(both_x + (both.width() - badge_only.width()) / 2., badge_x);
        assert_eq!(both_y, badge_y);
        assert_eq!(badge_y, 8.5);
        assert_eq!(text_only.particle_anchor(), None);
    }

    #[test]
    fn config_falls_back_per_field() {
        let dir = std::env::temp_dir().join(format!("gs-banner-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("banner.json");
        assert_eq!(read_config(&dir), BannerConfig::default());
        std::fs::write(&config_path, "not JSON").unwrap();
        assert_eq!(read_config(&dir), BannerConfig::default());
        std::fs::write(
            &config_path,
            r#"{"showRose":false,"showTextLogo":1,"color":"cyan"}"#,
        )
        .unwrap();
        assert_eq!(
            read_config(&dir),
            BannerConfig {
                show_rose: false,
                show_text_logo: true
            }
        );
        std::fs::write(&config_path, r#"{"showTextLogo":false}"#).unwrap();
        assert_eq!(
            read_config(&dir),
            BannerConfig {
                show_rose: true,
                show_text_logo: false
            }
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
