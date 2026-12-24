//! The greeting's painted art: the raccoon and what it holds, snow and
//! fireworks. Reduced motion shows the first frame of what loops and the last
//! frame of what plays once (GPUI's animation rule), so t = 0 must look whole.

use std::f32::consts::TAU;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gentle_core::paw::PAW;
use gentle_core::whats_new::Holiday;
use gpui_kit::*;

use crate::shared::kisses::{HEART, noise, paint_particle, paint_sprite};
use crate::shared::{themes, ui};

/// Px per art unit at 100 % interface size.
const ART: f32 = 1.2;
/// The raccoon's stage, in art units.
const STAGE_W: f32 = 420.;
const STAGE_H: f32 = 300.;
/// The raccoon's head and torso, centered at the top of the stage.
const CODER: (f32, f32) = (300., 240.);
const PAW_ART: (f32, f32) = (50., 48.);
/// The paws' center line.
const PAW_Y: f32 = 204.;
/// Center of the envelope or star.
const GIFT: (f32, f32) = (STAGE_W / 2., 216.);
/// Half the envelope's width and height.
const ENVELOPE: (f32, f32) = (100., 62.);
/// Where the feet stand in the art and on the stage; he crouches onto them.
const FEET: f32 = 236.;
const LOOP_FPS: f32 = 30.;
/// Seconds of the raccoon's routine.
const ROUTINE: f32 = 8.;
/// When he winks and how long the heart floats, in the routine's seconds.
const WINK: std::ops::Range<f32> = 5.0..6.1;
const HEART_LIFE: f32 = 1.7;

// Mapache Coder, adapted from Osdy VT Studio's voxel turnaround.
// Share each image so GPUI only decodes it once.
static CODER_PNG: LazyLock<Arc<Image>> =
    LazyLock::new(|| png(include_bytes!("coder.png").as_slice()));
static PAW_PNG: LazyLock<Arc<Image>> = LazyLock::new(|| png(include_bytes!("paw.png").as_slice()));

/// The closed eye, over the whole raccoon.
static WINK_PNG: LazyLock<Arc<Image>> =
    LazyLock::new(|| png(include_bytes!("wink.png").as_slice()));

fn png(bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
}

fn ease_out(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

/// Paints in art units around `origin`, turned by `angle`.
struct Pen<'a> {
    window: &'a mut Window,
    origin: Point<Pixels>,
    scale: f32,
    angle: f32,
}

impl Pen<'_> {
    fn at(&self, (x, y): (f32, f32)) -> Point<Pixels> {
        let (sin, cos) = self.angle.sin_cos();
        self.origin
            + point(
                px((x * cos - y * sin) * self.scale),
                px((x * sin + y * cos) * self.scale),
            )
    }

    fn disc(&mut self, center: (f32, f32), radius: f32, color: Hsla) {
        let r = px(radius * self.scale);
        let at = self.at(center) - point(r, r);
        self.window
            .paint_quad(fill(Bounds::new(at, size(r * 2., r * 2.)), color).corner_radii(r));
    }

    fn poly(&mut self, points: &[(f32, f32)], color: Hsla) {
        let points: Vec<_> = points.iter().map(|p| self.at(*p)).collect();
        let mut path = PathBuilder::fill();
        path.add_polygon(&points, true);
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Hsla) {
        let mut path = PathBuilder::stroke(px(width * self.scale));
        path.move_to(self.at(from));
        path.line_to(self.at(to));
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }
}

/// The raccoon and the gift at one moment. Offsets are in stage units from
/// where they rest.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    body: (f32, f32),
    /// The raccoon's height over its drawn height, feet in place.
    stretch: f32,
    gift: (f32, f32),
    gift_scale: f32,
    /// The gift's tilt; the paws turn with it.
    tilt: f32,
    wink: bool,
    /// How far (0..1) the heart has floated, while there is one.
    heart: Option<f32>,
}

/// The value at `now` along `(second, value)` keys, easing in and out of each.
fn track(now: f32, keys: &[(f32, f32)]) -> f32 {
    let next = keys.partition_point(|key| key.0 <= now);
    if next == 0 {
        return keys[0].1;
    }
    let (start, from) = keys[next - 1];
    let Some(&(end, to)) = keys.get(next) else {
        return from;
    };
    let t = (now - start) / (end - start);
    from + (to - from) * t * t * (3. - 2. * t)
}

/// The routine at `t` (0..1). Every move starts and ends at rest, so the loop
/// has no seam and t = 0 is the plain pose reduced motion shows.
fn pose(kind: Holiday, t: f32) -> Pose {
    let now = t * ROUTINE;
    let sway = (TAU * 2. * t).sin();
    let heart = (now - WINK.start) / HEART_LIFE;
    let rest = Pose {
        body: (0., -2.5 * sway),
        stretch: 1.,
        gift: (0., 0.),
        gift_scale: 1.,
        tilt: 0.025 * sway,
        wink: WINK.contains(&now),
        heart: (0. ..1.).contains(&heart).then_some(heart),
    };
    match kind {
        Holiday::Christmas => hide_and_peek(now, rest),
        Holiday::NewYear => tugged(now, rest),
    }
}

/// He crouches behind the envelope, giggles, peeks around its side and, once
/// caught, springs back up.
fn hide_and_peek(now: f32, rest: Pose) -> Pose {
    let duck = track(
        now,
        &[
            (1.2, 0.),
            (1.6, 1.),
            (3.85, 1.),
            (4.05, -0.16),
            (4.3, 0.06),
            (4.55, 0.),
        ],
    );
    let peek = track(
        now,
        &[(2.5, 0.), (2.85, 1.), (3.7, 1.), (3.8, 1.1), (4., 0.)],
    );
    let giggle = track(now, &[(1.7, 0.), (1.8, 1.), (2.35, 1.), (2.45, 0.)]);
    // The idle sway would uncover his eyes or feet.
    let idle = 1. - duck.clamp(0., 1.);
    Pose {
        body: (55. * peek, rest.body.1 * idle),
        stretch: 1. - 0.15 * duck - 0.025 * giggle * (TAU * 3. * now).sin().powi(2),
        // Held up closer to us, it covers him from eyes to feet.
        gift: (-38. * peek, -48. * duck),
        gift_scale: 1. + 0.14 * duck,
        tilt: rest.tilt * idle + 0.03 * peek,
        ..rest
    }
}

/// The star pulls, he digs in, it lifts him off his feet, and he bounces back.
fn tugged(now: f32, rest: Pose) -> Pose {
    let tug = track(
        now,
        &[
            (1.2, 0.),
            (1.5, 0.3),
            (1.75, 0.1),
            (2.2, 1.),
            (3.3, 1.),
            (3.52, 0.),
        ],
    );
    let dig_in = track(now, &[(1.3, 0.), (1.7, 1.), (2.1, 0.)]);
    let land = track(
        now,
        &[(3.42, 0.), (3.6, 1.), (3.85, -0.3), (4.1, 0.12), (4.35, 0.)],
    );
    let dangle =
        track(now, &[(2.2, 0.), (2.5, 1.), (3., 1.), (3.3, 0.)]) * (TAU * 1.5 * (now - 2.2)).sin();
    Pose {
        body: (6. * dangle, rest.body.1 * (1. - tug) - 26. * tug),
        stretch: 1. - 0.06 * tug - 0.1 * land - 0.08 * dig_in,
        gift: (9. * dangle, 10. * land - 34. * tug),
        tilt: rest.tilt + 0.07 * dangle,
        ..rest
    }
}

/// Where a paw holds the gift, in stage units.
fn paw_center(kind: Holiday, side: f32, pose: Pose) -> (f32, f32) {
    let grip = match kind {
        Holiday::Christmas => 84.,
        Holiday::NewYear => 48.,
    };
    let (x, y) = (
        side * grip * pose.gift_scale,
        (PAW_Y - GIFT.1) * pose.gift_scale,
    );
    let (sin, cos) = pose.tilt.sin_cos();
    (
        GIFT.0 + pose.gift.0 + x * cos - y * sin,
        GIFT.1 + pose.gift.1 + x * sin + y * cos,
    )
}

/// One of the full-size drawings, in the raccoon's pose.
fn body(art: &Arc<Image>, pose: Pose) -> Img {
    let height = CODER.1 * pose.stretch;
    let top = FEET * (1. - pose.stretch) + pose.body.1;
    sprite(
        art,
        (CODER.0, height),
        (GIFT.0 + pose.body.0, top + height / 2.),
    )
    .object_fit(ObjectFit::Fill)
}

/// The little heart that leaves his temple with the wink.
fn wink_heart(age: f32) -> impl IntoElement {
    full_canvas(move |bounds, window| {
        let scale = f32::from(bounds.size.width) / STAGE_W;
        let (x, y) = (326. + 5. * (age * 7.).sin(), 62. - 40. * ease_out(age));
        let dot = 3.2 * ui::spring((age * 5.).min(1.)) * scale;
        let ink = ui::danger().opacity(((1. - age) / 0.35).min(1.));
        let center = bounds.origin + point(px(x * scale), px(y * scale));
        paint_sprite(window, &HEART, center, dot, ink, ink);
    })
}

/// `art` centered at a point of the stage.
fn sprite(art: &Arc<Image>, (w, h): (f32, f32), (x, y): (f32, f32)) -> Img {
    img(art.clone())
        .absolute()
        .left(rems((x - w / 2.) * ART / 16.))
        .top(rems((y - h / 2.) * ART / 16.))
        .w(rems(w * ART / 16.))
        .h(rems(h * ART / 16.))
}

fn envelope(pen: &mut Pen) {
    const W: f32 = ENVELOPE.0;
    const H: f32 = ENVELOPE.1;
    let crease = ui::well().alpha(0.45);
    let rect = |x: f32, y: f32| {
        [
            (x - W, y - H),
            (x + W, y - H),
            (x + W, y + H),
            (x - W, y + H),
        ]
    };
    pen.poly(&rect(3., 6.), ui::well().alpha(0.5));
    pen.poly(&rect(0., 0.), ui::champagne().alpha(1.));
    // Airmail edging along the bottom.
    for i in 0..10 {
        let x = -W + 4. + i as f32 * 20.;
        let color = if i % 2 == 0 { ui::danger() } else { ui::info() };
        pen.poly(
            &[
                (x + 4., H - 9.),
                (x + 14., H - 9.),
                (x + 10., H - 1.),
                (x, H - 1.),
            ],
            color,
        );
    }
    pen.line((-W, H), (-12., 4.), 1.5, crease);
    pen.line((W, H), (12., 4.), 1.5, crease);
    let flap = [(-W, -H), (W, -H), (0., 16.)];
    pen.poly(&flap, ui::champagne().alpha(1.));
    pen.poly(&flap, white().opacity(0.16));
    pen.line(flap[0], flap[2], 2., crease);
    pen.line(flap[1], flap[2], 2., crease);
    // Wax seal with the raccoon's paw.
    pen.disc((0., 13.), 21., ui::well().alpha(0.35));
    pen.disc((0., 11.), 20., ui::danger());
    pen.disc((0., 11.), 16., white().opacity(0.12));
    let center = pen.at((0., 11.));
    let dot = 2.3 * pen.scale;
    paint_sprite(pen.window, &PAW, center, dot, white(), white().opacity(0.6));
}

/// A five-pointed star's outline, from its top point clockwise.
fn star_points(radius: f32) -> [(f32, f32); 10] {
    std::array::from_fn(|i| {
        let r = if i % 2 == 0 { radius } else { radius * 0.48 };
        let (sin, cos) = (TAU * i as f32 / 10.).sin_cos();
        (r * sin, -r * cos)
    })
}

fn star(pen: &mut Pen, radius: f32, alpha: f32) {
    let points = star_points(radius);
    pen.poly(&points, ui::warning().opacity(alpha));
    // One lit half per point gives it facets.
    for i in (0..10).step_by(2) {
        pen.poly(
            &[(0., 0.), points[i], points[(i + 1) % 10]],
            white().opacity(0.28 * alpha),
        );
    }
}

/// The wish star's glow, behind the raccoon.
fn glow(pen: &mut Pen, t: f32) {
    let breath = 0.5 + 0.5 * (TAU * 3. * t).cos();
    for ring in 0..8 {
        pen.disc(
            (0., 0.),
            (132. - ring as f32 * 9.) * (0.94 + 0.06 * breath),
            ui::warning().opacity(0.02 + 0.02 * breath),
        );
    }
}

fn wish_star(pen: &mut Pen, t: f32) {
    star(pen, 68., 1.);
    // A ring of seven glints, without those over the face, shoulder and hint.
    for i in [1, 2, 4, 5] {
        let (sin, cos) = (TAU * (i as f32 / 7. + 0.04)).sin_cos();
        let center = (
            (92. + 14. * noise(i, 1)) * sin,
            -(82. + 14. * noise(i, 2)) * cos,
        );
        let glint = 0.5 + 0.5 * (TAU * (4. * t + noise(i, 3))).cos();
        let r = 2. + 5. * glint;
        for (dx, dy) in [(r, 0.), (0., r)] {
            pen.line(
                (center.0 - dx, center.1 - dy),
                (center.0 + dx, center.1 + dy),
                1.6,
                ui::champagne().opacity(0.3 + 0.7 * glint),
            );
        }
    }
}

fn full_canvas(paint: impl FnOnce(Bounds<Pixels>, &mut Window) + 'static) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint(bounds, window),
    )
    .absolute()
    .inset_0()
}

/// One layer of the stage, painted around the gift.
fn layer(pose: Pose, paint: impl FnOnce(&mut Pen) + 'static) -> impl IntoElement {
    full_canvas(move |bounds, window| {
        let scale = f32::from(bounds.size.width) / STAGE_W;
        let center = point(
            px((GIFT.0 + pose.gift.0) * scale),
            px((GIFT.1 + pose.gift.1) * scale),
        );
        paint(&mut Pen {
            window,
            origin: bounds.origin + center,
            scale: scale * pose.gift_scale,
            angle: pose.tilt,
        });
    })
}

/// Osdy springs up from below, holding the envelope or the wish star.
pub(super) fn raccoon(kind: Holiday) -> impl IntoElement {
    let hold = div().absolute().inset_0().with_animation(
        "holiday-hold",
        Animation::new(Duration::from_secs_f32(ROUTINE))
            .repeat()
            .with_max_fps(LOOP_FPS),
        move |el, t| {
            let pose = pose(kind, t);
            let el = match kind {
                Holiday::Christmas => el,
                Holiday::NewYear => el.child(layer(pose, move |pen| glow(pen, t))),
            };
            el.child(body(&CODER_PNG, pose))
                // Always there, so it is decoded before the first wink.
                .child(body(&WINK_PNG, pose).opacity(if pose.wink { 1. } else { 0. }))
                .child(layer(pose, move |pen| match kind {
                    Holiday::Christmas => envelope(pen),
                    Holiday::NewYear => wish_star(pen, t),
                }))
                .children(
                    [-1., 1.].map(|side| sprite(&PAW_PNG, PAW_ART, paw_center(kind, side, pose))),
                )
                .children(pose.heart.map(wink_heart))
        },
    );
    div()
        .relative()
        .flex_none()
        .w(rems(STAGE_W * ART / 16.))
        .h(rems(STAGE_H * ART / 16.))
        .child(hold)
        .with_animation(
            "holiday-arrive",
            Animation::new(Duration::from_millis(900)),
            |el, t| {
                el.opacity((t * 3.).min(1.))
                    .top(px((1. - ui::spring(t)) * 220.))
            },
        )
}

/// Snow over the whole body. Every flake falls a whole number of times per
/// loop, so the loop has no seam.
pub(super) fn snow() -> impl IntoElement {
    const FLAKES: usize = 80;
    div().absolute().inset_0().with_animation(
        "holiday-snow",
        Animation::new(Duration::from_secs(28))
            .repeat()
            .with_max_fps(LOOP_FPS),
        |el, t| {
            el.child(full_canvas(move |bounds, window| {
                // White snow would vanish on a light theme.
                let ink = if themes::palette(|p| p.light) {
                    ui::info()
                } else {
                    white()
                };
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let mut pen = Pen {
                    window,
                    origin: bounds.origin,
                    scale: 1.,
                    angle: 0.,
                };
                for i in 0..FLAKES {
                    let laps = (1 + i % 3) as f32;
                    let fall = (noise(i, 1) + laps * t).fract();
                    let sway = (TAU * (laps * 2. * t + noise(i, 2))).sin() * 14.;
                    let at = (noise(i, 3) * w + sway, fall * (h + 24.) - 12.);
                    let near = laps / 3.;
                    let color = ink.opacity(0.18 + 0.5 * near * noise(i, 4));
                    if i % 8 == 0 {
                        let r = 4. + 5. * near;
                        let turn = TAU * (t + noise(i, 5));
                        for arm in 0..3 {
                            let (sin, cos) = (turn + TAU * arm as f32 / 6.).sin_cos();
                            pen.line(
                                (at.0 - r * cos, at.1 - r * sin),
                                (at.0 + r * cos, at.1 + r * sin),
                                1.4,
                                color,
                            );
                        }
                    } else {
                        pen.disc(at, 1. + 2. * near * noise(i, 6), color);
                    }
                }
            }))
        },
    )
}

fn firework_color(i: usize) -> Hsla {
    [
        ui::warning,
        ui::purple,
        ui::teal,
        ui::danger,
        ui::info,
        ui::success,
    ][i % 6]()
}

/// One shell `age` (0..1) of its life after bursting at `center`.
fn shell(pen: &mut Pen, seed: usize, center: (f32, f32), radius: f32, age: f32) {
    if !(0. ..1.).contains(&age) {
        return;
    }
    const SPARKS: usize = 36;
    for spark in 0..SPARKS {
        let id = seed * SPARKS + spark;
        let (sin, cos) = (TAU * (spark as f32 + noise(id, 1)) / SPARKS as f32).sin_cos();
        let reach = radius * if spark % 2 == 0 { 1. } else { 0.6 };
        let color = firework_color(seed + spark % 2);
        // The head and two fading trail dots.
        for tail in 0..3 {
            let past = age - tail as f32 * 0.035;
            if past < 0. {
                continue;
            }
            let out = reach * ease_out(past);
            let at = (
                center.0 + out * cos,
                center.1 + out * sin + radius * 0.35 * past * past,
            );
            let fade = (1. - age) * (1. - tail as f32 * 0.3);
            pen.disc(
                at,
                (3.2 - tail as f32 * 0.7) * (1. - 0.4 * age),
                color.opacity(fade),
            );
        }
    }
}

/// Fireworks behind the letter, after the wish star has burst.
pub(super) fn fireworks() -> impl IntoElement {
    const PERIOD: f32 = 9.;
    const LIFE: f32 = 1.9;
    // Around the letter: x, y as fractions of the body and the start time.
    // The first two are already in the air at t = 0, the reduced-motion frame.
    const SHELLS: [(f32, f32, f32); 7] = [
        (0.10, 0.24, 8.3),
        (0.90, 0.32, 8.0),
        (0.87, 0.74, 1.2),
        (0.12, 0.66, 2.5),
        (0.50, 0.08, 3.7),
        (0.92, 0.14, 5.0),
        (0.08, 0.40, 6.4),
    ];
    let sky = div().size_full().with_animation(
        "holiday-fireworks",
        Animation::new(Duration::from_secs_f32(PERIOD))
            .repeat()
            .with_max_fps(LOOP_FPS),
        |el, t| {
            el.child(full_canvas(move |bounds, window| {
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let mut pen = Pen {
                    window,
                    origin: bounds.origin,
                    scale: 1.,
                    angle: 0.,
                };
                for (i, (x, y, start)) in SHELLS.into_iter().enumerate() {
                    let age = (t * PERIOD - start).rem_euclid(PERIOD) / LIFE;
                    shell(&mut pen, i, (x * w, y * h), w.min(h) * 0.26, age);
                }
            }))
        },
    );
    div().absolute().inset_0().child(ui::appear_after(
        "holiday-sky",
        Duration::from_millis(1100),
        0.,
        div().size_full().child(sky),
    ))
}

/// What the click sets off, once, over the letter: paws and notes leave the
/// envelope, or the star climbs and bursts.
pub(super) fn celebration(kind: Holiday) -> impl IntoElement {
    const RUN: f32 = 2.8;
    div().absolute().inset_0().with_animation(
        "holiday-celebration",
        Animation::new(Duration::from_secs_f32(RUN)),
        move |el, t| {
            if t >= 1. {
                return el;
            }
            el.child(full_canvas(move |bounds, window| match kind {
                Holiday::Christmas => flying_notes(bounds, window, t * RUN),
                Holiday::NewYear => released_star(bounds, window, t * RUN),
            }))
        },
    )
}

fn flying_notes(bounds: Bounds<Pixels>, window: &mut Window, now: f32) {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    for i in 0..18 {
        let age = (now - i as f32 * 0.05) / 1.8;
        if !(0. ..1.).contains(&age) {
            continue;
        }
        let side = if i % 4 < 2 { 1. } else { -1. };
        let travel = ease_out(age);
        let sway = (age * 9. + i as f32).sin() * 10.;
        let at = bounds.origin
            + point(
                px(w * (0.5 + side * (0.12 + 0.36 * noise(i, 1)) * travel) + sway),
                px(h * (0.62 - (0.2 + 0.38 * noise(i, 2)) * travel)),
            );
        let dot = (2.2 + 1.4 * noise(i, 3)) * (0.4 + 0.6 * ui::spring((age * 3.).min(1.)));
        paint_particle(window, i, at, dot, ((1. - age) / 0.35).min(1.));
    }
}

fn released_star(bounds: Bounds<Pixels>, window: &mut Window, now: f32) {
    const CLIMB: f32 = 0.75;
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let height = |t: f32| h * (0.66 - 0.4 * ease_out(t));
    let mut pen = Pen {
        window,
        origin: bounds.origin,
        scale: 1.,
        angle: 0.,
    };
    let climb = now / CLIMB;
    if climb < 1. {
        for i in 1..14 {
            let past = climb - i as f32 * 0.03;
            if past > 0. {
                let x = w / 2. + (noise(i, 1) - 0.5) * i as f32;
                let fade = 1. - i as f32 / 14.;
                pen.disc(
                    (x, height(past)),
                    5. * fade,
                    ui::warning().opacity(0.7 * fade),
                );
            }
        }
        pen.origin += point(px(w / 2.), px(height(climb)));
        pen.angle = climb * TAU / 5.;
        star(&mut pen, 60. - 34. * climb, 1.);
    } else {
        let center = (w / 2., height(1.));
        let age = (now - CLIMB) / 1.9;
        let flash = (1. - age * 5.).max(0.);
        pen.disc(
            center,
            90. * (1. - flash) + 20.,
            ui::warning().opacity(0.5 * flash),
        );
        shell(&mut pen, 0, center, w.min(h) * 0.62, age);
        shell(&mut pen, 7, center, w.min(h) * 0.36, age * 1.15);
    }
}

/// Slanted airmail stripes at the letter's top and bottom.
pub(super) fn ribbon(kind: Holiday) -> impl IntoElement {
    div()
        .relative()
        .w_full()
        .h(rems(8. / 16.))
        .flex_none()
        .overflow_hidden()
        .child(full_canvas(move |bounds, window| {
            let colors = match kind {
                Holiday::Christmas => [ui::danger(), ui::success()],
                Holiday::NewYear => [ui::warning(), ui::purple()],
            };
            let scale = f32::from(bounds.size.height) / 8.;
            let stripes = (f32::from(bounds.size.width) / (24. * scale)).floor() as usize;
            let mut pen = Pen {
                window,
                origin: bounds.origin,
                scale,
                angle: 0.,
            };
            for i in 0..stripes {
                let x = i as f32 * 24.;
                pen.poly(
                    &[(x + 6., 0.), (x + 20., 0.), (x + 14., 8.), (x, 8.)],
                    colors[i % 2].opacity(0.85),
                );
            }
        }))
}

/// The pixel heart that signs the letter.
pub(super) fn heart() -> impl IntoElement {
    div()
        .relative()
        .flex_none()
        .w(rems(21. / 16.))
        .h(rems(18. / 16.))
        .child(full_canvas(|bounds, window| {
            let dot = f32::from(bounds.size.width) / HEART[0].len() as f32;
            paint_sprite(
                window,
                &HEART,
                bounds.center(),
                dot,
                ui::danger(),
                ui::danger(),
            );
        }))
}

#[cfg(test)]
mod tests {
    use gentle_core::whats_new::Holiday;

    use super::{ENVELOPE, FEET, GIFT, Pose, ROUTINE, pose};

    const KINDS: [Holiday; 2] = [Holiday::Christmas, Holiday::NewYear];

    fn at(kind: Holiday, second: f32) -> Pose {
        pose(kind, second / ROUTINE)
    }

    /// Stage y of a height in the raccoon's drawing.
    fn drawn_y(pose: Pose, y: f32) -> f32 {
        FEET + pose.body.1 - (FEET - y) * pose.stretch
    }

    #[test]
    fn the_routine_starts_neutral_and_moves_without_jumps_or_a_seam() {
        for kind in KINDS {
            let neutral = Pose {
                body: (0., 0.),
                stretch: 1.,
                gift: (0., 0.),
                gift_scale: 1.,
                tilt: 0.,
                wink: false,
                heart: None,
            };
            assert_eq!(pose(kind, 0.), neutral);
            // 120 steps a second, the last one closing the loop.
            let steps = (ROUTINE * 120.) as usize;
            for i in 0..steps {
                let a = pose(kind, i as f32 / steps as f32);
                let b = pose(kind, ((i + 1) % steps) as f32 / steps as f32);
                for (a, b) in [
                    (a.body.0, b.body.0),
                    (a.body.1, b.body.1),
                    (a.gift.0, b.gift.0),
                    (a.gift.1, b.gift.1),
                    (a.stretch * 100., b.stretch * 100.),
                    (a.gift_scale * 100., b.gift_scale * 100.),
                    (a.tilt * 100., b.tilt * 100.),
                ] {
                    assert!((a - b).abs() < 5., "{kind:?} step {i}: {a} to {b}");
                }
            }
        }
    }

    #[test]
    fn the_envelope_hides_him_from_eyes_to_feet_until_one_eye_peeks_out() {
        // The eyes span y 76..115 in the drawing; the right one, x 229..269.
        for step in 0..=20 {
            let hidden = at(Holiday::Christmas, 1.6 + step as f32 * 0.1);
            let half = ENVELOPE.1 * hidden.gift_scale;
            let center = GIFT.1 + hidden.gift.1;
            assert!(center - half <= drawn_y(hidden, 76.), "eyes at {step}");
            assert!(center + half >= drawn_y(hidden, FEET), "feet at {step}");
        }
        let edge = |pose: Pose| GIFT.0 + pose.gift.0 + ENVELOPE.0 * pose.gift_scale;
        let ducked = at(Holiday::Christmas, 2.2);
        assert!(269. + ducked.body.0 < edge(ducked));
        let peeking = at(Holiday::Christmas, 3.3);
        assert!(232. + peeking.body.0 > edge(peeking));
    }

    #[test]
    fn the_star_lifts_him_off_his_feet_and_sets_him_down() {
        let up = at(Holiday::NewYear, 2.8);
        assert!(up.body.1 < -20. && up.gift.1 < up.body.1);
        // The caption sits 8 px above the stage; his ears start at y 3.
        for i in 0..800 {
            assert!(drawn_y(at(Holiday::NewYear, i as f32 / 100.), 3.) > -12.);
        }
        assert!(at(Holiday::NewYear, 3.6).stretch < 0.92, "lands squashed");
    }

    #[test]
    fn he_winks_once_standing_again_and_the_heart_outlives_the_wink() {
        for kind in KINDS {
            assert!(!at(kind, 4.9).wink && at(kind, 4.9).heart.is_none());
            let wink = at(kind, 5.5);
            assert!(wink.wink && wink.heart.is_some());
            assert_eq!((wink.stretch, wink.gift), (1., (0., 0.)));
            assert!(!at(kind, 6.3).wink && at(kind, 6.3).heart.is_some());
            assert!(at(kind, 6.8).heart.is_none());
        }
    }
}
