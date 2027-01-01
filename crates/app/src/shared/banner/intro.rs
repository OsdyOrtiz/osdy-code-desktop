//! The openings: an empty agent's pair of comets that assemble the
//! raccoon ([`Intro::Orbit`]) and a new terminal pane's chase inside a
//! terminal window ([`Intro::Terminal`]). Both end as the plain header: badge on the left,
//! wordmark on the right, the orbit turning and the cursor pulsing. The
//! Database screen's three end as its own name (`name`).
//!
//! Every frame is a pure function of the elapsed seconds, so the caller owns
//! the clock. Approved prototypes: `design/agent-intro/03-eclipse-orbital.html`
//! and `design/agent-intro/06-travesura-en-la-terminal.html`, and those of
//! `design/database-intro/`.

use std::f32::consts::{PI, TAU};

use gpui_kit::*;

use super::{
    BADGE, BADGE_CANVAS, BADGE_LAYERS, BannerConfig, GAP, GLYPH_LAYERS, HOLD, HOP, SPACE, WORDMARK,
    WORDMARK_ASPECT, WORDMARK_CANVAS_HEIGHT, WORDMARK_CANVAS_WIDTH, cursor_breath, eyes_closed,
    glyph_edge, ink, orbit, solid_well,
};
use crate::shared::kisses::noise;
use crate::shared::ui;

mod cylinder;
mod join;
mod name;
mod pen;
mod query;
mod ring;
mod terminal;

use name::Lockup;
use pen::{Lids, Pen, moved};
use ring::{Ring, Spot, spot};
use terminal::Terminal;

/// How a pane opens: an agent with `Orbit`, a terminal with `Terminal`, and
/// the Database screen's connections with one of the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intro {
    Orbit,
    Terminal,
    Query,
    Cylinder,
    Join,
}

impl Intro {
    /// The layout box in px for a pane `width` px wide, terminal included.
    /// Stars, comets and the terminal's top edge paint outside it.
    pub fn size(self, config: BannerConfig, width: f32) -> (f32, f32) {
        if config.width() == 0. {
            return (0., 0.);
        }
        match self {
            Self::Orbit => {
                let header = Header::new(config, width);
                (header.width, header.height)
            }
            Self::Terminal => {
                let terminal = Terminal::new(config, width);
                (terminal.width, terminal.bottom())
            }
            Self::Query => query::size(config, width),
            Self::Cylinder => cylinder::size(config, width),
            Self::Join => join::size(config, width),
        }
    }

    /// The scene `elapsed` seconds after it opened; it idles past its end.
    /// Reduced motion shows the finished header, still.
    pub fn render(self, config: BannerConfig, width: f32, elapsed: f32) -> impl IntoElement {
        Scene {
            intro: self,
            config,
            width,
            elapsed,
        }
    }

    /// Seconds until the header rests.
    fn duration(self) -> f32 {
        match self {
            Self::Orbit => 2.8,
            Self::Terminal => 3.3,
            Self::Query => query::DURATION,
            Self::Cylinder => cylinder::DURATION,
            Self::Join => join::DURATION,
        }
    }
}

#[derive(IntoElement)]
struct Scene {
    intro: Intro,
    config: BannerConfig,
    width: f32,
    elapsed: f32,
}

impl RenderOnce for Scene {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            intro,
            config,
            width,
            elapsed,
        } = self;
        let (w, h) = intro.size(config, width);
        let now = Moment::new(intro.duration(), elapsed, cx.reduce_motion());
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                if w == 0. {
                    return;
                }
                // Scenes are laid out across the pane, their box centered in it.
                let origin = point(bounds.center().x - px(width / 2.), bounds.top());
                let mut pen = Pen { window, cx, origin };
                match intro {
                    Intro::Orbit => paint_orbit(&mut pen, config, width, now),
                    Intro::Terminal => terminal::paint(&mut pen, config, width, now),
                    Intro::Query => query::paint(&mut pen, config, width, now),
                    Intro::Cylinder => cylinder::paint(&mut pen, config, width, now),
                    Intro::Join => join::paint(&mut pen, config, width, now),
                }
            },
        )
        .flex_none()
        .w(px(w))
        .h(px(h))
    }
}

/// One instant of a scene.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    /// Seconds into the opening, capped at its end.
    t: f32,
    /// Seconds at rest since then.
    idle: f32,
    /// Both together.
    total: f32,
    still: bool,
}

impl Moment {
    fn new(duration: f32, elapsed: f32, still: bool) -> Self {
        let total = if still { duration } else { elapsed.max(0.) };
        let t = total.min(duration);
        Self {
            t,
            idle: total - t,
            total,
            still,
        }
    }

    /// 0..1 through the wink that comes every 4 s from `first`, else 0.
    fn wink(self, first: f32) -> f32 {
        if self.still || self.total < first {
            return 0.;
        }
        let phase = (self.total - first) % 4. / 0.7;
        if phase < 1. { phase } else { 0. }
    }

    /// The cursor's opacity once it settles at `at`.
    fn pulse(self, at: f32) -> f32 {
        let resting = self.total - at;
        if self.still || resting <= 0. {
            1.
        } else {
            cursor_breath(HOLD + resting)
        }
    }

    /// The badge's idle bob, in badge-canvas units.
    fn bob(self) -> f32 {
        8. * (TAU * self.idle / 5.).sin()
    }
}

/// Where the resting header sits, in px from the pane's left edge and the
/// scene's top.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Header {
    /// Px per banner unit.
    scale: f32,
    width: f32,
    height: f32,
    /// The badge's side and center.
    badge: f32,
    badge_at: [f32; 2],
    /// Px per wordmark-canvas unit, and the wordmark's top left.
    glyph: f32,
    word_at: [f32; 2],
}

impl Header {
    fn new(config: BannerConfig, width: f32) -> Self {
        let units = config.width();
        let scale = ((width - 48.) / units.max(1.)).clamp(1.5, 4.);
        let height = config.height() * scale;
        let left = (width - units * scale) / 2.;
        let before = if config.show_rose { BADGE + GAP } else { 0. };
        Self {
            scale,
            width: units * scale,
            height,
            badge: BADGE * scale,
            badge_at: [left + BADGE / 2. * scale, height / 2.],
            glyph: WORDMARK * scale / WORDMARK_CANVAS_WIDTH,
            word_at: [
                left + before * scale,
                (height - WORDMARK / WORDMARK_ASPECT * scale) / 2.,
            ],
        }
    }

    /// The resting cursor's left, top, width and height.
    fn cursor(&self) -> [f32; 4] {
        [
            self.word_at[0] + CURSOR[0] * self.glyph,
            self.word_at[1] + CURSOR[1] * self.glyph,
            CURSOR[2] * self.glyph,
            CURSOR[3] * self.glyph,
        ]
    }
}

/// The cursor's ink in `brand/cursor.svg`: left, top, width, height.
const CURSOR: [f32; 4] = [1013.29, 179.7, 98., 17.4];
/// The horizontal middle of each letter's ink on the wordmark canvas.
const LETTER_MIDS: [f32; 8] = [92.6, 210.4, 323.3, 435., 604.85, 717.45, 844.8, 957.05];

struct Letter {
    path: &'static str,
    mid: f32,
    color: Hsla,
}

fn letters() -> impl Iterator<Item = (usize, Letter)> {
    let (osdy, code) = (osdy(), code());
    GLYPH_LAYERS
        .into_iter()
        .flatten()
        .zip(LETTER_MIDS)
        .enumerate()
        .map(move |(i, (path, mid))| {
            let color = if i < SPACE { osdy } else { code };
            (i, Letter { path, mid, color })
        })
}

fn osdy() -> Hsla {
    ink(ui::info, 0x7aa2f7)
}
fn code() -> Hsla {
    ink(ui::purple, 0xbb9af7)
}
fn cyan() -> Hsla {
    ink(ui::teal, 0x7dcfff)
}
fn amber() -> Hsla {
    ink(ui::warning, 0xe0af68)
}
fn brow() -> Hsla {
    ink(ui::muted, 0xb4c3f8)
}
fn night() -> Hsla {
    ink(solid_well, 0x15162a)
}

/// `a` turned into `b` by `t`, channel by channel.
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (a.into(), b.into());
    Rgba {
        r: lerp(a.r, b.r, t),
        g: lerp(a.g, b.g, t),
        b: lerp(a.b, b.b, t),
        a: lerp(a.a, b.a, t),
    }
    .into()
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// How far `t` is from `a` to `b`, 0..1.
fn seg(t: f32, a: f32, b: f32) -> f32 {
    ((t - a) / (b - a)).clamp(0., 1.)
}
fn ease_out(p: f32) -> f32 {
    1. - (1. - p).powi(3)
}
fn smooth(p: f32) -> f32 {
    p * p * (3. - 2. * p)
}
/// A springy arrival with a visible overshoot, livelier than `ui::spring`.
fn bounce(p: f32) -> f32 {
    if p >= 1. {
        1.
    } else {
        1. - (-6. * p).exp() * (9. * p).cos()
    }
}

// ── Orbit ──────────────────────────────────────────────────────────────────

/// The first wink, once the header has rested a while.
const ORBIT_WINK: f32 = 5.2;
const ORBIT_CURSOR: f32 = 2.6;

/// The badge's center and px per canvas unit: big in the middle of the pane,
/// then home to the header.
fn orbit_badge(header: &Header, config: BannerConfig, width: f32, t: f32) -> ([f32; 2], f32) {
    let home = smooth(seg(t, 1.2, 1.78));
    let x = if config.show_rose {
        lerp(width / 2., header.badge_at[0], home)
    } else {
        width / 2.
    };
    let scale = header.badge / BADGE_CANVAS * lerp(1.32, 1., home);
    ([x, header.badge_at[1]], scale)
}

/// Comet `n`'s angle at `now`: fast at first, then one lap every 2.5 s.
fn orbit_angle(n: usize, now: f32) -> f32 {
    0.35 + n as f32 * PI + TAU / 2.5 * now - 3.4 * (-now / 0.5).exp()
}

/// Comet `n` spirals in from far away and stays on the badge's orbit.
fn orbit_comet(n: usize, now: f32) -> Spot {
    let mut spot = spot(orbit_angle(n, now), 1. + 9. * (-now * 3.2).exp());
    let side = if n == 0 { 1. } else { -1. };
    spot.y -= side * 430. * (-now * 3.8).exp();
    spot
}

/// 0..1 of the arrival of badge layer `i` (0 is the fur, 6 the eyes).
fn layer_arrival(i: usize, t: f32) -> f32 {
    let start = 0.84 + i as f32 * 0.05;
    seg(t, start, start + 0.55)
}

/// 0..1 of letter `i`'s flight from the orbit.
fn letter_flight(i: usize, t: f32) -> f32 {
    let start = 1.36 + i as f32 * 0.065;
    seg(t, start, start + 0.6)
}

/// Letter `i`'s center (its middle, at canvas y 94), turn and scale.
fn letter_at(header: &Header, from: [f32; 2], i: usize, p: f32) -> ([f32; 2], f32, f32) {
    let e = smooth(p);
    let side = if i.is_multiple_of(2) { 1. } else { -1. };
    let arc = (PI * e).sin() * side * 34. * header.scale / 4.;
    let to = [
        header.word_at[0] + LETTER_MIDS[i] * header.glyph,
        header.word_at[1] + 94. * header.glyph,
    ];
    (
        [lerp(from[0], to[0], e), lerp(from[1], to[1], e) - arc],
        (1. - e) * side * 0.7,
        header.glyph * lerp(0.2, 1., ease_out(p)) * (1. + 0.22 * (PI * p).sin()),
    )
}

fn paint_orbit(pen: &mut Pen, config: BannerConfig, width: f32, now: Moment) {
    let header = Header::new(config, width);
    let Moment { t, idle, total, .. } = now;
    let (center, k) = orbit_badge(&header, config, width, t);
    let [cx, cy] = center;
    let u = header.scale / 4.;
    let warp = (-t * 3.2).exp();
    let logo = config.show_rose;
    let ring = Ring {
        center,
        k,
        u,
        // The far arc only hides once there is a raccoon in front of it.
        hidden: if logo { seg(t, 0.8, 1.1) } else { 0. },
    };

    paint_stars(pen, width, cy, t, warp);

    let flash = if t > 0.82 {
        (-(t - 0.82) / 0.26).exp() * (1. - seg(t, 1.6, 2.2))
    } else {
        0.
    };
    pen.layer(|pen| {
        pen.halo(center, 230. * k, osdy(), 0.5 * flash);
        pen.halo(center, 150. * k, code(), 0.45 * flash);
    });

    // Without a badge the comets only launch the letters, then leave.
    let alone = if logo { 1. } else { 1. - seg(t, 1.2, 1.7) };
    let turned = orbit_angle(0, total) - orbit_angle(0, 0.);
    let side = |pen: &mut Pen, front: bool| {
        if logo {
            pen.layer(|pen| {
                ring.dust(pen, front, |angle| {
                    (0..2)
                        .filter_map(|n| {
                            let gap = (angle - orbit_angle(n, 0.)).rem_euclid(TAU);
                            (turned >= gap).then(|| (-((turned - gap) % TAU) / 0.4).exp())
                        })
                        .reduce(f32::max)
                });
                ring.rail(pen, front, |n| orbit_angle(n, 0.), turned.min(PI));
            });
        }
        if alone > 0. {
            let step = lerp(0.012, 0.005, seg(t, 0.8, 2.));
            let comet = |n: usize, i: usize| Some(orbit_comet(n, total - i as f32 * step));
            ring.comets(pen, front, 70, comet, alone, 1. + 1.3 * warp);
        }
    };
    side(pen, false);

    let wave = seg(t, 0.82, 1.45);
    if logo && wave > 0. && wave < 1. {
        let points: Vec<_> = (0..=72)
            .map(|i| {
                let angle = i as f32 / 72. * TAU;
                ring.at(&spot(angle, 1. + 2.2 * ease_out(wave)))
            })
            .collect();
        let color = cyan().opacity(0.6 * (1. - wave).powf(1.5));
        pen.layer(|pen| pen.polyline(&points, (4. * (1. - wave) + 0.6) * u, color));
    }

    if logo {
        let wink = now.wink(ORBIT_WINK);
        let lids = if (t > 2.24 && t < 2.66) || wink > 0. {
            Lids::Wink
        } else if eyes_closed(idle) {
            Lids::Shut
        } else {
            Lids::Open
        };
        let lift = HOP * (PI * seg(t, 2.2, 2.55)).sin();
        let body = moved(center)
            .scale(size(k, k))
            .compose(moved([0., now.bob() - lift]))
            .rotate(Radians(-0.07 * (PI * wink).sin()));
        let flash = 0.9 * (PI * seg(t, 1.4, 1.85)).sin();
        pen.face(header.badge, lids, flash, |i| {
            let p = layer_arrival(i, t);
            let off = 1. - bounce(p);
            let depth = i as f32 - 2.5;
            let grow = 1. + (0.35 + i as f32 * 0.16) * off;
            let place = body
                .compose(moved([depth * off * 86., -depth * off * 36.]))
                .scale(size(grow, grow))
                .compose(moved([-BADGE_CANVAS / 2., -BADGE_CANVAS / 2.]));
            (p > 0.).then_some((place, p * 3.2))
        });
    }
    side(pen, true);

    if !config.show_text_logo {
        return;
    }
    let from = if logo {
        [cx + 188. * k, cy - 6. * k]
    } else {
        center
    };
    for (i, letter) in letters() {
        // Three fading echoes trail each letter while it flies.
        for echo in (0..4).rev() {
            let p = letter_flight(i, t - echo as f32 * 0.03);
            if p <= 0. || (echo > 0 && p >= 1.) {
                continue;
            }
            let (at, turn, grow) = letter_at(&header, from, i, p);
            let place = moved(at)
                .rotate(Radians(turn))
                .scale(size(grow, grow))
                .compose(moved([-letter.mid, -94.]));
            let alpha = if echo > 0 { 0.12 } else { p * 4. };
            pen.glyph(&header, letter.path, place, letter.color.opacity(alpha));
            let shine = 0.6 * (PI * seg(p, 0.6, 1.)).sin();
            if echo == 0 && shine > 0.01 {
                pen.glyph(&header, letter.path, place, white().opacity(shine));
            }
        }
    }
    let grown = ease_out(seg(t, 2.36, ORBIT_CURSOR));
    if grown > 0. {
        let [x, y, w, h] = header.cursor();
        let color = amber().opacity(now.pulse(ORBIT_CURSOR));
        pen.layer(|pen| pen.rect([x, y, w * grown, h], px(0.), color));
    }
}

/// The stars streak past, slow down and go out before the header forms.
fn paint_stars(pen: &mut Pen, width: f32, cy: f32, t: f32, warp: f32) {
    let sky = seg(t, 0., 0.12) * (1. - seg(t, 1.5, 2.3));
    if sky <= 0. || width <= 0. {
        return;
    }
    let (brow, cyan) = (brow(), cyan());
    let reach = (width * 0.6).max(300.);
    pen.layer(|pen| {
        for i in 0..130 {
            let (sin, cos) = (noise(i, 1) * TAU).sin_cos();
            let far = (0.08 + 0.95 * noise(i, 2).sqrt()) * reach * (1. - 0.4 * warp);
            let (x, y) = (width / 2. + cos * far, cy + sin * far * 0.55);
            let edge = (x.min(width - x) / (width * 0.12)).clamp(0., 1.);
            let alpha = sky * (0.3 + 0.6 * noise(i, 4)) * smooth(edge);
            if alpha < 0.02 {
                continue;
            }
            let thick = 0.8 + 1.3 * noise(i, 6);
            // Its round caps keep a stopped star a dot.
            let streak = warp * 150. * noise(i, 3) + thick;
            let color = if i % 5 == 0 { cyan } else { brow };
            let end = [x + cos * streak, y + sin * streak * 0.62];
            pen.segment([x, y], end, thick, color.opacity(alpha));
        }
    });
}

#[cfg(test)]
mod tests;
