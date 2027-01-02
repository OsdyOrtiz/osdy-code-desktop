//! The Osdy Code banner and its animated raccoon badge.

use std::path::Path;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::shared::kisses::{noise, paint_particle};
use crate::shared::ui;

mod ink;
use ink::Ink;
pub mod intro;
#[path = "brand/orbit.rs"]
mod orbit;
#[cfg(test)]
mod painted;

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

    /// Height in unscaled banner units, of the tallest layer shown.
    fn height(self) -> f32 {
        if self.show_rose {
            BADGE
        } else if self.show_text_logo {
            WORDMARK / WORDMARK_ASPECT
        } else {
            0.
        }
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
/// welcome screen is drawn in it, and the banner takes its blue, violet and
/// amber from it on a dark ground.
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

/// Drive `reveal` linearly from 0 to 1 over this interval: the wordmark
/// types itself in and its last key lands at 1.
pub const WRITE: Duration = Duration::from_millis(1300);

const BADGE: f32 = 48.;
const BADGE_CANVAS: f32 = 384.;
/// The disc's radius there.
const DISC: f32 = 137.;
const GAP: f32 = 5.;
const WORDMARK: f32 = 122.;
const WORDMARK_CANVAS_WIDTH: f32 = 1130.;
const WORDMARK_CANVAS_HEIGHT: f32 = 229.;
const WORDMARK_ASPECT: f32 = WORDMARK_CANVAS_WIDTH / WORDMARK_CANVAS_HEIGHT;
// Shift the cursor's full-canvas layer so its ink starts at the current advance.
const CURSOR_AT: f32 = (1017.29 - 4.) / WORDMARK_CANVAS_WIDTH;
// Center of the cursor ink, relative to its left edge and the canvas midline.
const CURSOR_CENTER_X: f32 = 49. / WORDMARK_CANVAS_WIDTH;
const CURSOR_CENTER_Y: f32 = (233.42 - 45. - WORDMARK_CANVAS_HEIGHT / 2.) / WORDMARK_CANVAS_WIDTH;
const CURSOR_PERIOD: Duration = Duration::from_secs(1);
/// One idle cycle: a quick blink halfway through, then a slower wink (`_ >`).
const EYE_PERIOD: Duration = Duration::from_secs(10);
/// Where each typed glyph ends on the wordmark canvas: O s d y, the space, C o d e.
/// The last one is where the cursor glyph starts.
const GLYPH_ENDS: [f32; 9] = [
    172.97, 260.01, 384.69, 489.76, 534.86, 662.66, 781.47, 906.14, 1017.29,
];
/// When each key lands, in seconds: "Osdy ", a pause, then "Code" ending at WRITE.
const KEYSTROKES: [f32; 9] = [0.26, 0.355, 0.42, 0.49, 0.58, 1.03, 1.135, 1.215, 1.3];
/// The space after "Osdy": the cursor blinks there until "Code" starts.
const SPACE: usize = 4;
/// After the last key the raccoon hops, winks and flashes, and the cursor
/// holds still for this many seconds before it starts breathing.
const HOLD: f32 = 1.5;
const BREATH: Duration = Duration::from_millis(1400);
/// How far the landing hop lifts the badge, in badge-canvas units.
const HOP: f32 = 22.;
/// Paws and notes: one per key from the cursor, then a burst from the mouth.
const PARTICLE_LIFE: f32 = 1.4;
const BURST: usize = 6;
const BURST_AT: f32 = 0.05;
const BURST_GAP: f32 = 0.06;
/// Seconds after the last key until the last particle has faded.
const AFTERGLOW: f32 = BURST_AT + (BURST - 1) as f32 * BURST_GAP + PARTICLE_LIFE;

/// Keys typed by `now` seconds. `reveal * WRITE` can land a float step short
/// of the last key, so a key counts a tenth of a millisecond early.
fn keys_typed(now: f32) -> usize {
    KEYSTROKES.iter().filter(|at| now + 1e-4 >= **at).count()
}

/// The end of glyph `k` as a fraction of the wordmark's width.
fn glyph_edge(k: usize) -> f32 {
    (GLYPH_ENDS[k] - 4.) / WORDMARK_CANVAS_WIDTH
}

/// The cursor's advance as a fraction of the wordmark's width.
fn typed_edge(now: f32) -> f32 {
    match keys_typed(now) {
        0 => 0.,
        k => glyph_edge(k - 1),
    }
}

/// The cursor blinks before the first key and in the pause after "Osdy ",
/// and holds on while keys land.
fn typing_cursor_on(now: f32) -> bool {
    match keys_typed(now) {
        0 => cursor_on(now),
        k if k == SPACE + 1 => cursor_on(now - KEYSTROKES[SPACE]),
        _ => true,
    }
}

fn cursor_on(seconds: f32) -> bool {
    seconds % CURSOR_PERIOD.as_secs_f32() < 0.5
}

/// The cursor's opacity `seconds` after the last key: held, then a slow fade
/// in and out that starts bright and never switches off.
fn cursor_breath(seconds: f32) -> f32 {
    if seconds < HOLD {
        return 1.;
    }
    let phase = (seconds - HOLD) / BREATH.as_secs_f32();
    0.575 + 0.425 * (std::f32::consts::TAU * phase).cos()
}

/// The badge's reaction `seconds` after the last key.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Landing {
    /// 0..1 of the hop's height.
    hop: f32,
    wink: bool,
    /// 0..1 of the comet's flash.
    burst: f32,
}

impl Landing {
    /// The hop's vertical lift in badge-canvas units.
    fn lift(self) -> f32 {
        HOP * self.hop
    }
}

fn landing(seconds: f32) -> Landing {
    Landing {
        hop: if (0. ..0.45).contains(&seconds) {
            (std::f32::consts::PI * seconds / 0.45).sin()
        } else {
            0.
        },
        wink: (0.1..0.75).contains(&seconds),
        burst: if seconds >= 0. {
            (1. - seconds / 0.9).max(0.)
        } else {
            0.
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// The cursor position after this key.
    Glyph(usize),
    /// The raccoon's mouth.
    Mouth,
}

#[derive(Clone, Copy, Debug)]
struct Particle {
    /// Stable index: picks the sprite (paw or note) and the path.
    i: usize,
    from: Origin,
    /// Seconds since typing started at the particle's birth.
    born: f32,
    /// 0..1 of its life.
    age: f32,
}

/// The paws and notes alive `now` seconds into the typing.
fn particles(now: f32) -> Vec<Particle> {
    let write = WRITE.as_secs_f32();
    let keys = KEYSTROKES
        .iter()
        .enumerate()
        .map(|(k, at)| (k, Origin::Glyph(k), *at));
    let burst = (0..BURST).map(|j| {
        let born = write + BURST_AT + j as f32 * BURST_GAP;
        (KEYSTROKES.len() + j, Origin::Mouth, born)
    });
    keys.chain(burst)
        .filter_map(|(i, from, born)| {
            let age = (now - born) / PARTICLE_LIFE;
            (0. ..1.)
                .contains(&age)
                .then_some(Particle { i, from, born, age })
        })
        .collect()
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

/// The brand's own night, in every theme: the badge's disc, what is under the
/// loose raccoon, and what the openings put behind their letters.
const NIGHT: u32 = 0x15162a;
/// The raccoon's eyes, open or shut.
const EYES: u32 = 0x74cbfd;

/// The raccoon's one-color layers, bottom to top, and the artwork's own color
/// for each.
const BADGE_LAYERS: [(&str, u32); 8] = [
    ("brand/badge/disc.svg", NIGHT),
    ("brand/badge/blue-fur.svg", 0x739bfd),
    ("brand/badge/inner-ears.svg", 0x71779f),
    ("brand/badge/amber-tuft.svg", 0xe3aa69),
    ("brand/badge/brows-and-cheeks.svg", 0xb4c3f8),
    ("brand/badge/muzzle.svg", 0xc3cef9),
    ("brand/badge/nose.svg", 0x16182b),
    ("brand/badge/code-eyes.svg", EYES),
];

/// `a` turned into `b` by `t`, channel by channel.
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (a.into(), b.into());
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    Rgba {
        r: lerp(a.r, b.r),
        g: lerp(a.g, b.g),
        b: lerp(a.b, b.b),
        a: lerp(a.a, b.a),
    }
    .into()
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

/// Circular badge over a screen, static when the caller has reduced motion enabled.
pub fn badge(side: f32, still: bool) -> AnyElement {
    badge_with(side, still, false, Ink::on(ui::screen_bg()))
}

/// The badge; `landed` plays its reaction to the wordmark's last key once.
/// `around` is the ink of what leaves the disc.
fn badge_with(side: f32, still: bool, landed: bool, around: Ink) -> AnyElement {
    let side = px(side);
    let art = move || {
        div()
            .relative()
            .size(side)
            .children(BADGE_LAYERS.map(|(path, color)| layer(path, rgb(color).into())))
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
                let face = move |now: Landing| {
                    let bob = badge_bob(t) - now.lift();
                    // A mask covers the open chevron with the disc and draws the shut eye.
                    let mask = |eye: [&'static str; 2], visible: bool| {
                        div()
                            .absolute()
                            .inset_0()
                            .opacity(if visible { 1. } else { 0. })
                            .child(layer(eye[0], rgb(NIGHT).into()))
                            .child(layer(eye[1], rgb(EYES).into()))
                    };
                    // Moving their parent keeps the image and eye masks in lockstep.
                    div()
                        .absolute()
                        .inset_0()
                        .child(
                            art()
                                .top(side * (bob / BADGE_CANVAS))
                                .child(mask(
                                    [
                                        "brand/badge/eyes-closed-cover.svg",
                                        "brand/badge/eyes-closed-line.svg",
                                    ],
                                    eyes_closed(seconds) && !now.wink,
                                ))
                                .child(mask(
                                    [
                                        "brand/badge/eyes-wink-cover.svg",
                                        "brand/badge/eyes-wink-line.svg",
                                    ],
                                    winking(seconds) || now.wink,
                                )),
                        )
                        // The comet has a fixed path; only its occlusion follows the disc.
                        .child(orbit_comet(4. * t + 0.18, bob, now.burst, around))
                };
                if landed {
                    el.child(div().absolute().inset_0().with_animation(
                        "brand-badge-landing",
                        Animation::new(Duration::from_secs_f32(HOLD)),
                        move |el, t| el.child(face(landing(t * HOLD))),
                    ))
                } else {
                    el.child(face(landing(HOLD)))
                }
            },
        )
        .into_any_element()
}

fn orbit_comet(phase: f32, bob: f32, burst: f32, around: Ink) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let scale = bounds.size.width / BADGE_CANVAS;
            let glow = Ink::night();
            for i in (0..=10).rev() {
                let p = orbit::position(phase - i as f32 * 0.006, bob);
                if p.visibility == 0. {
                    continue;
                }
                let ink = comet_ink(&p, bob, around);
                let x = bounds.origin.x + scale * p.x;
                let y = bounds.origin.y + scale * p.y;
                let mut disc = |diameter: f32, color: Hsla, alpha: f32| {
                    let side = scale * diameter;
                    let at = point(x - side / 2., y - side / 2.);
                    window.paint_quad(
                        fill(
                            Bounds::new(at, size(side, side)),
                            color.opacity(alpha * p.visibility),
                        )
                        .corner_radii(side / 2.),
                    );
                };
                if i == 0 {
                    // The flash swells the halo for a moment after the last key.
                    disc(33. * (1. + 1.6 * burst), glow.code, 0.18 + 0.25 * burst);
                    disc(23. * (1. + 0.8 * burst), glow.cyan, 0.45);
                    disc(14., ink.cyan, 0.95);
                    disc(8., ink.flash, 1.);
                } else {
                    let fade = 1. - i as f32 / 11.;
                    disc(
                        5. + 8. * fade,
                        if i < 4 { ink.cyan } else { ink.code },
                        0.82 * fade,
                    );
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

/// The comet's ink where it is: over the disc, that of the night.
fn comet_ink(at: &orbit::OrbitPoint, bob: f32, around: Ink) -> Ink {
    if (at.x - 192.).hypot(at.y - 192. - bob) < DISC {
        Ink::night()
    } else {
        around
    }
}

fn cursor_glyph() -> impl IntoElement {
    svg()
        .path("brand/cursor.svg")
        .size_full()
        .text_color(night::amber())
}

/// The cursor `now` seconds into the typing; once `landed` it holds, then breathes.
fn cursor(now: f32, still: bool, landed: bool) -> AnyElement {
    if landed {
        return div()
            .size_full()
            .with_animation(
                "banner-cursor-hold",
                Animation::new(Duration::from_secs_f32(HOLD)),
                |el, t| {
                    if t < 1. {
                        return el.child(cursor_glyph());
                    }
                    el.child(div().size_full().child(cursor_glyph()).with_animation(
                        "banner-cursor",
                        Animation::new(BREATH).repeat(),
                        |el, t| el.opacity(cursor_breath(HOLD + t * BREATH.as_secs_f32())),
                    ))
                },
            )
            .into_any_element();
    }
    div()
        .size_full()
        .when(!still && !typing_cursor_on(now), |el| el.opacity(0.))
        .child(cursor_glyph())
        .into_any_element()
}

const GLYPH_LAYERS: [Option<&str>; KEYSTROKES.len()] = [
    Some("brand/glyphs/osdy-o.svg"),
    Some("brand/glyphs/osdy-s.svg"),
    Some("brand/glyphs/osdy-d.svg"),
    Some("brand/glyphs/osdy-y.svg"),
    None, // Space advances the cursor but has no ink.
    Some("brand/glyphs/code-c.svg"),
    Some("brand/glyphs/code-o.svg"),
    Some("brand/glyphs/code-d.svg"),
    Some("brand/glyphs/code-e.svg"),
];

fn visible_glyphs(now: f32) -> impl Iterator<Item = (usize, &'static str)> {
    GLYPH_LAYERS[..keys_typed(now)]
        .iter()
        .enumerate()
        .filter_map(|(k, path)| path.map(|path| (k, path)))
}

fn wordmark(scale: f32, now: f32, cursor: AnyElement) -> impl IntoElement {
    let edge = typed_edge(now);
    let width = px(WORDMARK * scale);
    let height = width / WORDMARK_ASPECT;
    div()
        .relative()
        .flex_none()
        .w(width)
        .h(height)
        // Italic glyphs can cross the advance; stack whole layers without clipping.
        .children(visible_glyphs(now).map(|(k, path)| {
            let color = if k < SPACE {
                night::blue()
            } else {
                night::violet()
            };
            layer(path, color)
        }))
        .child(
            div()
                .absolute()
                .top_0()
                .left(width * (edge - CURSOR_AT))
                .w(width)
                .h(height)
                .child(cursor),
        )
}

fn mouth_origin(config: BannerConfig, seconds_after_last_key: f32) -> Option<(f32, f32)> {
    config.particle_anchor().map(|(x, y)| {
        let lift = landing(seconds_after_last_key).lift() * BADGE / BADGE_CANVAS;
        (x, y - lift)
    })
}

/// Where a particle starts, relative to the banner's center, in unscaled units.
fn particle_origin(config: BannerConfig, particle: Particle) -> Option<(f32, f32)> {
    match particle.from {
        Origin::Mouth => mouth_origin(config, particle.born - WRITE.as_secs_f32()),
        Origin::Glyph(k) => config.show_text_logo.then(|| {
            // The wordmark sits at the right end, centered vertically.
            let left = config.width() / 2. - WORDMARK;
            (
                left + WORDMARK * (glyph_edge(k) + CURSOR_CENTER_X),
                WORDMARK * CURSOR_CENTER_Y,
            )
        }),
    }
}

/// Paws and notes rise from where they were born, sway, swell and fade,
/// like the welcome finale's but smaller.
fn paint_particles(
    window: &mut Window,
    center: Point<Pixels>,
    config: BannerConfig,
    scale: f32,
    now: f32,
) {
    for p in particles(now) {
        let Some((x, y)) = particle_origin(config, p) else {
            continue;
        };
        let side = if p.i % 2 == 0 { 1. } else { -1. };
        let (drift, rise) = match p.from {
            Origin::Glyph(_) => ((noise(p.i, 1) - 0.5) * 14., 12. + 12. * noise(p.i, 2)),
            Origin::Mouth => (side * (8. + 16. * noise(p.i, 1)), 14. + 12. * noise(p.i, 2)),
        };
        let sway = (p.age * 9. + p.i as f32).sin() * 1.8;
        let travel = 1. - (1. - p.age).powi(3);
        let grow = ui::spring((p.age * 3.).min(1.));
        let dot = (0.65 + 0.47 * noise(p.i, 3)) * (0.4 + 0.6 * grow);
        let alpha = if p.age > 0.7 { (1. - p.age) / 0.3 } else { 1. };
        let at = point(
            center.x + px((x + (drift + sway) * travel) * scale),
            center.y + px((y - rise * travel) * scale),
        );
        paint_particle(window, p.i, at, dot * scale, alpha);
    }
}

/// The particles `now` seconds into the typing; once `landed` they play on
/// until the last one fades.
fn particle_layer(config: BannerConfig, scale: f32, now: f32, landed: bool) -> AnyElement {
    let paint = move |now: f32| {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                paint_particles(window, bounds.center(), config, scale, now)
            },
        )
        .absolute()
        .inset_0()
    };
    if !landed {
        return paint(now).into_any_element();
    }
    div()
        .absolute()
        .inset_0()
        .with_animation(
            "banner-particles",
            Animation::new(Duration::from_secs_f32(AFTERGLOW)),
            move |el, t| el.child(paint(now + t * AFTERGLOW)),
        )
        .into_any_element()
}

/// The brand as the welcome shows it, which is night in every theme. Reduced
/// motion shows the completed, static art regardless of the caller's reveal
/// progress.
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
        let Self {
            config,
            scale,
            reveal,
        } = self;
        let still = cx.reduce_motion();
        let write = WRITE.as_secs_f32();
        // The typing, its paws and notes, and the landing play only with the wordmark.
        let typing = config.show_text_logo && !still;
        let landed = typing && reveal >= 1.;
        let now = if still {
            write
        } else {
            reveal.clamp(0., 1.) * write
        };
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(scale * GAP))
            .when(config.show_rose, |el| {
                el.child(badge_with(BADGE * scale, still, landed, Ink::night()))
            })
            .when(config.show_text_logo, |el| {
                el.child(wordmark(scale, now, cursor(now, still, landed)))
            })
            .when(typing, |el| {
                el.child(particle_layer(config, scale, now, landed))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{BannerConfig, banner, night, painted::Studio, read_config};
    use crate::shared::themes::{Theme, test_catalog};
    use gpui_kit::{Background, IntoElement as _, white};

    fn theme(name: &str) -> Theme {
        let mut all = test_catalog().into_iter();
        all.find(|theme| theme.name == name).expect(name)
    }

    #[test]
    fn the_welcome_keeps_the_dark_ground_ink_in_a_light_theme() {
        let (dark, light) = (theme("Mapache Neon Tokyo"), theme("Clay Light"));
        for still in [false, true] {
            let mut studio = Studio::new(still);
            for reveal in [0., 0.5, 1.] {
                let scene = move || banner(BannerConfig::default(), 2.6, reveal).into_any_element();
                let expected = studio.paint(&dark, scene);
                assert_eq!(studio.paint(&light, scene), expected, "{still} {reveal}");
                let has = |color| expected.contains(&Background::from(color));
                let inks = [night::blue(), night::violet(), night::amber()];
                assert!(reveal < 1. || inks.into_iter().all(has));
            }
        }
    }

    #[test]
    fn cursor_advances_per_key_and_reaches_its_final_position_at_write() {
        use super::{GLYPH_ENDS, KEYSTROKES, WRITE, typed_edge};
        let write = WRITE.as_secs_f32();
        assert!((KEYSTROKES[KEYSTROKES.len() - 1] - write).abs() < 1e-6);
        assert_eq!(typed_edge(0.), 0.);
        assert_eq!(typed_edge(KEYSTROKES[0] - 0.01), 0.);
        // Each keystroke advances the cursor, including the space.
        for (k, at) in KEYSTROKES.iter().enumerate() {
            let shown = (GLYPH_ENDS[k] - 4.) / 1130.;
            assert_eq!(typed_edge(*at), shown);
            assert_eq!(typed_edge(at + 0.001), shown);
        }
        assert!((typed_edge(write) - (1017.29 - 4.) / 1130.).abs() < 0.0001);
        assert_eq!(typed_edge(write + 5.), typed_edge(write));
    }

    #[test]
    fn typing_shows_exactly_the_glyph_layers_for_the_keys_typed() {
        use super::{KEYSTROKES, visible_glyphs};
        let expected = [
            (0, "brand/glyphs/osdy-o.svg"),
            (1, "brand/glyphs/osdy-s.svg"),
            (2, "brand/glyphs/osdy-d.svg"),
            (3, "brand/glyphs/osdy-y.svg"),
            (5, "brand/glyphs/code-c.svg"),
            (6, "brand/glyphs/code-o.svg"),
            (7, "brand/glyphs/code-d.svg"),
            (8, "brand/glyphs/code-e.svg"),
        ];
        assert!(visible_glyphs(0.).next().is_none());
        for (k, &at) in KEYSTROKES.iter().enumerate() {
            let before = expected.partition_point(|&(i, _)| i < k);
            let after = expected.partition_point(|&(i, _)| i <= k);
            assert!(visible_glyphs(at - 0.01).eq(expected[..before].iter().copied()));
            assert_eq!(visible_glyphs(at).collect::<Vec<_>>(), expected[..after]);
        }
    }

    #[test]
    fn every_key_particle_is_born_at_the_underscore_center() {
        use super::{GLYPH_ENDS, KEYSTROKES, Origin, SPACE, WORDMARK, particle_origin, particles};
        let config = BannerConfig::default();
        let canvas_y = |y: f32| (y - 45. - 229. / 2.) * WORDMARK / 1130.;
        let origin = |k: usize| {
            let born = particles(KEYSTROKES[k]);
            let mut from_key = born.iter().filter(|p| p.from == Origin::Glyph(k));
            let p = *from_key.next().expect("one particle for the key");
            assert_eq!(p.age, 0.);
            assert!(from_key.next().is_none());
            particle_origin(config, p).unwrap()
        };
        let (_, space_y) = origin(SPACE);
        assert!(
            (canvas_y(224.699)..=canvas_y(242.145)).contains(&space_y),
            "space particle y = {space_y}"
        );
        let left = config.width() / 2. - WORDMARK;
        for (k, &edge) in GLYPH_ENDS.iter().enumerate() {
            let (x, y) = origin(k);
            assert!((x - (left + WORDMARK * (edge - 4. + 49.) / 1130.)).abs() < 1e-5);
            assert!((y - canvas_y(233.42)).abs() < 1e-5);
        }
    }

    #[test]
    fn fourth_burst_particle_keeps_the_lifted_mouth_origin_at_birth() {
        use super::{
            BADGE, BADGE_CANVAS, BURST_AT, BURST_GAP, HOP, KEYSTROKES, Origin, WRITE, landing,
            particle_origin, particles,
        };
        let config = BannerConfig::default();
        let (anchor_x, anchor_y) = config.particle_anchor().unwrap();
        let since_last_key = BURST_AT + 3. * BURST_GAP;
        let y_at_birth = anchor_y - HOP * landing(since_last_key).hop * BADGE / BADGE_CANVAS;
        let birth = WRITE.as_secs_f32() + BURST_AT + 3. * BURST_GAP;
        for now in [birth, birth + 0.4] {
            let p = particles(now)
                .into_iter()
                .find(|p| p.i == KEYSTROKES.len() + 3)
                .expect("fourth burst particle is alive");
            assert_eq!(p.from, Origin::Mouth);
            let (x, y) = particle_origin(config, p).unwrap();
            assert_eq!(x, anchor_x);
            assert!(
                (y - y_at_birth).abs() < 1e-5,
                "expected y={y_at_birth}, got {y}"
            );
        }
    }

    #[test]
    fn the_cursor_blinks_while_waiting_and_holds_while_typing() {
        use super::{KEYSTROKES, typing_cursor_on};
        // Before the first key it blinks: on for the first half second.
        assert!(typing_cursor_on(0.));
        assert!(
            typing_cursor_on(KEYSTROKES[0] - 0.01),
            "the first key lands while it is on"
        );
        // While typing "Osdy " it stays on.
        for at in &KEYSTROKES[..5] {
            assert!(typing_cursor_on(at + 0.01));
        }
        // The pause between the words blinks, counted from the space; it is
        // shorter than half a blink, so the underscore never goes dark.
        let space = KEYSTROKES[4];
        assert!(typing_cursor_on(space + 0.1));
        assert!(typing_cursor_on(KEYSTROKES[5] - 0.01));
        // Typing "Code" holds it on again.
        for at in &KEYSTROKES[5..] {
            assert!(typing_cursor_on(at + 0.01));
        }
    }

    #[test]
    fn the_landing_hops_winks_and_flashes_once_then_rests() {
        use super::landing;
        let rest = landing(super::HOLD);
        assert_eq!((rest.hop, rest.wink, rest.burst), (0., false, 0.));
        let start = landing(0.);
        assert_eq!(start.burst, 1.);
        assert!(!start.wink);
        assert!(landing(0.2).hop > 0.9 && landing(0.2).hop <= 1.);
        assert!(landing(0.3).wink);
        assert!(!landing(0.8).wink);
        assert!(landing(0.45).burst < start.burst && landing(0.45).burst > 0.);
        assert_eq!(landing(0.9).burst, 0.);
        assert_eq!(landing(0.45).hop, 0.);
    }

    #[test]
    fn the_cursor_holds_after_landing_then_breathes_smoothly() {
        use super::{HOLD, cursor_breath};
        let hold = HOLD;
        assert_eq!(cursor_breath(0.), 1.);
        assert_eq!(cursor_breath(hold - 0.01), 1.);
        // Breathing starts bright and never switches off completely.
        assert!((cursor_breath(hold) - 1.).abs() < 0.0001);
        for i in 0..=100 {
            let alpha = cursor_breath(hold + i as f32 * 0.05);
            assert!((0.14..=1.).contains(&alpha));
        }
        assert!(cursor_breath(hold + 0.7) < 0.2);
    }

    #[test]
    fn keystrokes_and_landing_schedule_particles_with_unique_sprite_indices() {
        use super::{KEYSTROKES, Origin, PARTICLE_LIFE, WRITE, particles};
        let write = WRITE.as_secs_f32();
        assert!(particles(0.).is_empty());
        let first = particles(KEYSTROKES[0] + 0.05);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].from, Origin::Glyph(0));
        assert!((first[0].age - 0.05 / PARTICLE_LIFE).abs() < 0.0001);
        // Right after the last key: all nine keys' particles are alive or done,
        // and the last one has just left the cursor after the final glyph.
        let at_end = particles(write + 0.001);
        assert!(at_end.iter().any(|p| p.from == Origin::Glyph(8)));
        // The burst leaves the mouth after the last key.
        let burst = particles(write + 0.4);
        assert!(burst.iter().filter(|p| p.from == Origin::Mouth).count() >= 3);
        // Each particle index is unique so the sprite mix alternates.
        let mut ids: Vec<_> = burst.iter().map(|p| p.i).collect();
        ids.dedup();
        assert_eq!(ids.len(), burst.len());
        // Everything has faded long after the landing.
        assert!(particles(write + 5.).is_empty());
        for p in particles(write + 0.4) {
            assert!((0. ..1.).contains(&p.age));
        }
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
    fn a_comet_takes_the_ink_of_the_night_only_over_the_disc() {
        use super::{Ink, comet_ink, orbit::position};
        let (night, day) = (Ink::night(), Ink::on(white()));
        // At its ends the orbit leaves the disc; the near arc crosses it.
        for (phase, ink) in [(0., day), (0.5, day), (0.25, night)] {
            assert_eq!(comet_ink(&position(phase, 0.), 0., day), ink, "{phase}");
        }
        assert_eq!(comet_ink(&position(0., 0.), 0., night), night);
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
