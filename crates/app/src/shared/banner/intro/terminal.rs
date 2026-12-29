//! The raccoon climbs out of the cursor, chases it over the letters, pounces
//! and rolls home, inside a terminal that stays around the header.

use super::*;

/// Where each letter's ink starts, below the top of the wordmark canvas.
const TOPS: [f32; 8] = [17., 66., 17., 67., 17., 66., 17., 66.];
/// The wordmark's baseline on its canvas.
const BASELINE: f32 = 165.;
/// The first landing, the time between two, and the pounce on the cursor.
const FIRST: f32 = 1.24;
const STEP: f32 = 0.135;
const POUNCE: f32 = FIRST + 8. * STEP + 0.06;
/// When the climb out of the hatch ends.
const OUT: f32 = 1.02;
const SETTLED: f32 = 3.1;
const WINK: f32 = 3.5;
/// The raccoon's feet, in badge-canvas units below its center.
const FEET: f32 = 92.;

/// The head's outline on the badge canvas: its dark backing without the
/// disc, traced along the edges of the badge's layers.
const HEAD: [[f32; 2]; 58] = [
    [95.2, 150.],
    [96.4, 154.],
    [97.9, 158.],
    [99.7, 162.],
    [101.9, 166.],
    [104.6, 170.],
    [103.6, 174.],
    [101.1, 178.],
    [98.8, 182.],
    [96.7, 186.],
    [94.6, 190.],
    [92.8, 194.],
    [91., 198.],
    [89.2, 202.],
    [87.3, 206.],
    [85.1, 210.],
    [78.6, 214.],
    [77.9, 218.],
    [79., 222.],
    [80.7, 226.],
    [83., 230.],
    [86.2, 234.],
    [90.8, 238.],
    [81.1, 242.],
    [82.9, 246.],
    [85.6, 250.],
    [89.1, 254.],
    [93.4, 258.],
    [98.5, 262.],
    [286.4, 262.],
    [291.4, 258.],
    [295.4, 254.],
    [298.8, 250.],
    [301.3, 246.],
    [302.8, 242.],
    [293.4, 238.],
    [297.9, 234.],
    [301.1, 230.],
    [303.3, 226.],
    [304.9, 222.],
    [305.9, 218.],
    [305.8, 214.],
    [298.9, 210.],
    [296.2, 206.],
    [294.4, 202.],
    [292.6, 198.],
    [290.8, 194.],
    [288.9, 190.],
    [287., 186.],
    [284.9, 182.],
    [282.6, 178.],
    [280.1, 174.],
    [279.3, 170.],
    [282., 166.],
    [284.3, 162.],
    [286.1, 158.],
    [287.6, 154.],
    [288.7, 150.],
];

/// The terminal around the resting header, in px from the pane's left edge
/// and the scene's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Terminal {
    header: Header,
    /// Px per unit of the frame's own drawing.
    u: f32,
    wide: bool,
    pub width: f32,
    height: f32,
    left: f32,
    /// Negative: the frame starts above the header.
    top: f32,
    bar: f32,
    /// Px per badge-canvas unit at rest and while hopping.
    k: f32,
    hop: f32,
    /// The line the hatch opens on.
    ground: f32,
}

impl Terminal {
    pub fn new(config: BannerConfig, width: f32) -> Self {
        let header = Header::new(config, width);
        let wide = width >= 640.;
        let u = if wide {
            ((width - 40.) / 900.).min(1.1)
        } else {
            (width / 400.).min(1.)
        };
        let bar = 34. * u;
        let spread = if wide { 840. * u } else { width - 20. };
        let frame = spread
            .max(header.width + 40. * u)
            .min(width - 12.)
            // A pane too narrow for the smallest header still frames it.
            .max(header.width);
        let middle = header.badge_at[1];
        let height = if config.show_rose {
            // Room for the orbit on both sides of the badge, bar included.
            (if wide { 236. * u } else { 184. * u })
                .max(bar + header.height + 14. * u)
                .max(2. * (middle + 15.5 * header.scale) - bar)
        } else {
            bar + header.height + 60. * u
        };
        let k = header.badge / BADGE_CANVAS;
        Self {
            header,
            u,
            wide,
            width: frame,
            height,
            left: (width - frame) / 2.,
            top: middle - (height + bar) / 2.,
            bar,
            k,
            hop: k * 0.8,
            ground: header.word_at[1] + 188. * header.glyph,
        }
    }

    /// Where the layout box ends: the frame and its shadow.
    pub fn bottom(&self) -> f32 {
        self.top + self.height + 14. * self.u
    }
}

/// When the raccoon is back in the badge's place.
fn home_at(config: BannerConfig) -> f32 {
    if config.show_text_logo { SETTLED } else { 1.8 }
}

/// 0..1 of its last leap, home.
fn homing(config: BannerConfig, t: f32) -> f32 {
    let from = if config.show_text_logo { POUNCE } else { OUT };
    smooth(seg(t, from, home_at(config)))
}

/// Where the raccoon touches down.
#[derive(Clone, Copy, Debug)]
struct Stop {
    t: f32,
    at: [f32; 2],
    /// How high it jumps to get here, px.
    jump: f32,
    k: f32,
}

fn stops(terminal: &Terminal, config: BannerConfig) -> Vec<Stop> {
    let Terminal {
        header,
        k,
        hop,
        ground,
        ..
    } = *terminal;
    let [left, top] = header.word_at;
    let onto = |t: f32, x: f32, y: f32, jump: f32| Stop {
        t,
        at: [left + x * header.glyph, top + y * header.glyph - FEET * hop],
        jump: jump * header.scale,
        k: hop,
    };
    let mut stops = vec![Stop {
        t: OUT,
        at: [header.badge_at[0], ground - 88. * k],
        jump: 0.,
        k,
    }];
    let mut leap = 14.;
    if config.show_text_logo {
        for (i, (x, y)) in LETTER_MIDS.into_iter().zip(TOPS).enumerate() {
            let jump = if i == 0 { 6. } else { 3.8 };
            stops.push(onto(FIRST + i as f32 * STEP, x, y, jump));
        }
        stops.push(onto(POUNCE, 1062., 178., 6.));
        leap = 24.;
    }
    stops.push(Stop {
        t: home_at(config),
        at: header.badge_at,
        jump: leap * header.scale,
        k,
    });
    stops
}

/// The raccoon at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    at: [f32; 2],
    /// Px per badge-canvas unit.
    k: f32,
    turn: f32,
    /// How much it flattens onto its feet; negative stretches it.
    squash: f32,
    /// Still coming out of the hatch.
    peeking: bool,
}

fn pose(terminal: &Terminal, config: BannerConfig, t: f32) -> Pose {
    let Terminal {
        header, k, ground, ..
    } = *terminal;
    if t < OUT {
        let up = bounce(seg(t, 0.56, 0.94));
        return Pose {
            at: [
                header.badge_at[0],
                lerp(ground + 112. * k, ground - 88. * k, up),
            ],
            k,
            turn: 0.07 * (t * 26.).sin() * seg(t, 0.6, 0.8),
            squash: 0.,
            peeking: true,
        };
    }
    let stops = stops(terminal, config);
    let next = stops.partition_point(|stop| stop.t <= t);
    let from = stops[next - 1];
    let since = t - from.t;
    let Some(to) = stops.get(next) else {
        return Pose {
            at: from.at,
            k,
            turn: 0.,
            squash: 0.12 * (-since * 14.).exp() * (since * 24.).sin(),
            peeking: false,
        };
    };
    // The last jump rolls all the way home.
    let rolls = next + 1 == stops.len();
    let p = seg(t, from.t, to.t);
    let q = if rolls { smooth(p) } else { p };
    let landed = if next > 1 { 0.26 } else { 0. };
    Pose {
        at: [
            lerp(from.at[0], to.at[0], q),
            lerp(from.at[1], to.at[1], q) - to.jump * 4. * p * (1. - p),
        ],
        k: lerp(from.k, to.k, if rolls { p.powi(3) } else { p }),
        turn: if rolls {
            -TAU * q
        } else {
            0.2 * (PI * p).sin()
        },
        squash: landed * (-since * 24.).exp() - 0.1 * (PI * p).sin(),
        peeking: false,
    }
}

/// Where the cursor stands `i` letters in, on the wordmark canvas.
fn cursor_stop(i: usize) -> f32 {
    let edge = match i {
        0 => 0.,
        i if i < SPACE => glyph_edge(i - 1),
        // The last letter of "Osdy" takes the space with it.
        i => glyph_edge(i),
    };
    edge * WORDMARK_CANVAS_WIDTH
}

/// The cursor's left, top, width and height, and its turn.
fn cursor(terminal: &Terminal, config: BannerConfig, t: f32) -> ([f32; 4], f32) {
    let Terminal {
        header,
        k,
        u,
        ground,
        ..
    } = *terminal;
    let word = header.word_at[0];
    let [_, mut y, mut w, mut h] = header.cursor();
    let thick = h;
    let (mut x, mut turn) = (word, 0.);
    let away = smooth(seg(t, 1., 1.13));
    if config.show_rose {
        let hatch = header.badge_at[0] - w / 2.;
        let to = if config.show_text_logo { word } else { hatch };
        x = lerp(hatch, to, away);
    }
    if config.show_text_logo {
        // It flees one letter ahead of the raccoon.
        let leaves = |i: usize| FIRST + i as f32 * STEP - 0.11;
        let i = (0..8).take_while(|i| t >= leaves(*i)).count();
        if i > 0 {
            let p = seg(t, leaves(i - 1), leaves(i - 1) + 0.09);
            let at = lerp(cursor_stop(i - 1), cursor_stop(i), ease_out(p));
            x = word + at * header.glyph;
            y -= (PI * p).sin() * 3. * header.scale;
        }
        if config.show_rose && t >= POUNCE {
            // Flattened by the pounce, it springs up and spins back.
            let flat = 1. - seg(t, POUNCE + 0.04, POUNCE + 0.1);
            x -= w * 0.28 * flat;
            w *= 1. + 0.56 * flat;
            h *= 1. - 0.6 * flat;
            y += thick * 0.6 * flat;
            let p = seg(t, POUNCE + 0.07, SETTLED);
            y -= 80. * header.scale * p * (1. - p);
            turn = TAU * 2. * ease_out(p);
        }
    }
    if config.show_rose {
        let open = smooth(seg(t, 0.42, 0.58)) * (1. - away);
        let half = 146. * k;
        x = lerp(x, header.badge_at[0] - half, open);
        y = lerp(y, ground - 3. * u, open);
        w = lerp(w, 2. * half, open);
        h = lerp(h, 6. * u, open);
    }
    ([x, y, w, h], turn)
}

/// Letter `i`'s height as it sprouts and gives under the raccoon's weight,
/// 1 at rest, or `None` before it shows.
fn letter_stretch(config: BannerConfig, i: usize, t: f32) -> Option<f32> {
    let since = t - FIRST - i as f32 * STEP;
    if since < -0.11 {
        return None;
    }
    if since < 0. {
        return Some(ease_out(seg(since, -0.11, 0.)));
    }
    let weight = if config.show_rose { 0.34 } else { 0.16 };
    let give = (-since * 13.).exp() * (since * 31.).cos();
    Some(1. - weight * give * (1. - homing(config, t)))
}

/// Seconds the orbit has been turning around the raccoon.
fn orbiting(config: BannerConfig, now: Moment) -> f32 {
    if now.still {
        // Half a lap: between them the comets have drawn the whole ring.
        1.25
    } else {
        now.total - home_at(config)
    }
}

pub(super) fn paint(pen: &mut Pen, config: BannerConfig, width: f32, now: Moment) {
    let terminal = Terminal::new(config, width);
    let Terminal { header, u, k, .. } = terminal;
    let Moment { t, idle, .. } = now;
    let on = seg(t, 0.24, 0.34);
    let back = homing(config, t);
    paint_frame(pen, &terminal, width, t, on);

    // The prompt, only where there is room for it before the header.
    let (r, x, thick) = if terminal.wide {
        (15. * u, terminal.left + 30. * u, 6. * u)
    } else {
        (9. * u, terminal.left + 14. * u, 4. * u)
    };
    if x + r + 12. * u < (width - header.width) / 2. {
        let y = header.badge_at[1];
        let color = cyan().opacity(on);
        pen.layer(|pen| {
            pen.capsule([x, y - r], [x + r, y], thick, color);
            pen.capsule([x + r, y], [x, y + r], thick, color);
        });
    }

    if config.show_text_logo {
        paint_letters(pen, &terminal, config, t);
    }

    let (bar, turn) = cursor(&terminal, config, t);
    let middle = [bar[0] + bar[2] / 2., bar[1] + bar[3] / 2.];
    // Without a wordmark the hatch closes for good.
    let shown = if config.show_text_logo {
        on
    } else {
        on * (1. - seg(t, 1., 1.2))
    };
    if shown > 0. {
        let waiting = t < 0.42 && !((t * 6.) as u32).is_multiple_of(2);
        let blink = if waiting { 0.35 } else { 1. };
        let alpha = shown * blink * now.pulse(SETTLED);
        let color = amber().opacity(alpha);
        pen.layer(|pen| {
            let glow = (8. * header.scale).max(bar[2] * 0.7);
            pen.halo(middle, glow, amber(), 0.34 * alpha * (1. - back));
            if t >= SETTLED {
                pen.rect(bar, px(0.), color);
            } else {
                let turned = moved(middle).rotate(Radians(turn));
                let (w, h) = (bar[2] / 2., bar[3] / 2.);
                let corners = [[-w, -h], [w, -h], [w, h], [-w, h]];
                pen.polygon(&corners.map(|[x, y]| pen::place(turned, x, y)), color);
            }
        });
    }

    if !config.show_rose || t <= 0.54 {
        return;
    }
    let ring = Ring {
        center: header.badge_at,
        k,
        u: header.scale / 4.,
        hidden: 1.,
    };
    let age = orbiting(config, now);
    paint_ring(pen, &ring, age, false);
    let pose = pose(&terminal, config, t);
    let wink = now.wink(WINK);
    let lids = if wink > 0. {
        Lids::Wink
    } else if eyes_closed(idle) {
        Lids::Shut
    } else {
        Lids::Open
    };
    // It looks around from the hatch, then keeps its eyes on the cursor.
    let look = if pose.peeking {
        [(seg(t, 0.72, 1.) * TAU).sin() * 9., 0.]
    } else {
        let toward = |to: f32, from: f32| ((to - from) / (30. * header.scale)).clamp(-1., 1.);
        [
            toward(middle[0], pose.at[0]) * 7. * (1. - back),
            toward(bar[1], pose.at[1]) * 5. * (1. - back),
        ]
    };
    // The hatch's line hides what hasn't come out yet.
    let edge = if pose.peeking {
        terminal.ground - 3. * u
    } else {
        f32::MAX
    };
    pen.above(edge, |pen| {
        // It squashes onto its feet and turns around its center.
        let body = moved([pose.at[0], pose.at[1] + now.bob() * k + FEET * pose.k])
            .scale(size(
                pose.k * (1. + pose.squash * 0.7),
                pose.k * (1. - pose.squash),
            ))
            .compose(moved([0., -FEET]))
            .rotate(Radians(pose.turn - 0.07 * (PI * wink).sin()))
            .compose(moved([-BADGE_CANVAS / 2., -BADGE_CANVAS / 2.]));
        let head = HEAD.map(|[x, y]| body.apply(point(px(x), px(y))));
        pen.layer(|pen| pen.outline(&head, night()));
        pen.face(header.badge, lids, 0., |i| {
            let m = if i == pen::EYES {
                body.compose(moved(look))
            } else {
                body
            };
            Some((m, 1.))
        });
    });
    paint_ring(pen, &ring, age, true);
}

/// The orbit `age` seconds after the raccoon got home.
fn paint_ring(pen: &mut Pen, ring: &Ring, age: f32, front: bool) {
    if age <= 0. {
        return;
    }
    let angle = |n: usize, age: f32| 0.35 + n as f32 * PI + TAU / 2.5 * age;
    let sweep = (TAU / 2.5 * age).min(PI);
    pen.layer(|pen| {
        ring.dust(pen, front, |at| {
            let lag = (angle(0, age) - at).rem_euclid(PI);
            (lag <= sweep).then(|| (-lag).exp())
        });
        ring.rail(pen, front, |n| angle(n, age), -sweep);
    });
    let comet = |n: usize, i: usize| {
        let then = age - i as f32 * 0.006;
        (then >= 0.).then(|| spot(angle(n, then), 1.))
    };
    ring.comets(pen, front, 60, comet, seg(age, 0., 0.2), 1.);
}

/// The window, opening like a tube: first a line, then its height.
fn paint_frame(pen: &mut Pen, terminal: &Terminal, width: f32, t: f32, on: f32) {
    let Terminal {
        u,
        width: w,
        height: h,
        left,
        top,
        bar,
        ..
    } = *terminal;
    let bottom = top + h;
    let middle = width / 2.;
    let sx = ease_out(seg(t, 0., 0.16));
    let sy = lerp(0.012, 1., bounce(seg(t, 0.12, 0.4)));
    let open = |[x, y, w, h]: [f32; 4]| {
        [
            middle + (x - middle) * sx,
            bottom + (y - bottom) * sy,
            w * sx,
            h * sy,
        ]
    };
    let r = 14. * u;
    let radius = px(r * sx.min(sy).min(1.));
    let (night, osdy, code) = (night(), osdy(), code());
    pen.layer(|pen| {
        let glow = (width * 0.62).min(560. * u);
        pen.halo([middle, top + h / 2.], glow, osdy, 0.22 * on);
    });
    pen.layer(|pen| {
        let shade = [left + 3. * u, top + 9. * u, w - 6. * u, h];
        pen.rect(open(shade), radius, night.opacity(0.45));
        pen.rect(open([left, top, w, h]), radius, night);
        let corners = Corners {
            top_left: radius,
            top_right: radius,
            ..Default::default()
        };
        pen.rect(open([left, top, w, bar]), corners, mix(night, code, 0.2));
        // Faint scan lines, kept inside the bottom corners.
        let mut y = top + 40. * u;
        while u > 0. && y < bottom {
            let low = (y + 1.2 * u - (bottom - r)).clamp(0., r);
            let inset = r - (r * r - low * low).sqrt();
            let line = [left + inset, y, w - 2. * inset, 1.2 * u];
            pen.rect(open(line), px(0.), osdy.opacity(0.035));
            y += 5. * u;
        }
        for (i, color) in [osdy, code, amber()].into_iter().enumerate() {
            let [x, y, ..] = open([left + (20. + i as f32 * 17.) * u, top + 17. * u, 0., 0.]);
            pen.disc([x, y], 4.8 * u * sx.min(sy), color);
        }
        let edge = 1.6 * u;
        let [x, y, w, h] = open([left, top, w, h]);
        let around = Bounds::new(
            pen.origin + point(px(x - edge / 2.), px(y - edge / 2.)),
            size(px(w + edge), px(h + edge)),
        );
        pen.window.paint_quad(quad(
            around,
            radius,
            transparent_black(),
            px(edge),
            code.opacity(0.6),
            BorderStyle::default(),
        ));
        // Text can't stretch with the frame, so it waits for it to open.
        let [x, y, ..] = open([left + 76. * u, top + 17.5 * u, 0., 0.]);
        paint_title(pen, [x, y], (12. * u).max(10.), 0.9 * seg(sy, 0.6, 1.));
    });
}

/// The window's name, its left middle at `at`.
fn paint_title(pen: &mut Pen, at: [f32; 2], side: f32, alpha: f32) {
    if alpha <= 0. {
        return;
    }
    let title = SharedString::from("Osdy Code");
    let run = TextRun {
        len: title.len(),
        font: font(ui::mono()),
        color: brow().opacity(alpha),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = pen
        .window
        .text_system()
        .shape_line(title, px(side), &[run], None);
    let height = side * 1.4;
    let origin = pen.origin + point(px(at[0]), px(at[1] - height / 2.));
    let _ = line.paint(
        origin,
        px(height),
        TextAlign::Left,
        None,
        pen.window,
        pen.cx,
    );
}

/// The letters sprout under the raccoon, still bright, and puff dust.
fn paint_letters(pen: &mut Pen, terminal: &Terminal, config: BannerConfig, t: f32) {
    let header = &terminal.header;
    let s = header.glyph;
    let [left, top] = header.word_at;
    let ground = top + BASELINE * s;
    let brow = brow();
    for (i, letter) in letters() {
        let Some(stretch) = letter_stretch(config, i, t) else {
            continue;
        };
        let since = t - FIRST - i as f32 * STEP;
        let place = moved([left, ground])
            .scale(size(s, s * stretch))
            .compose(moved([0., -BASELINE]));
        let fresh = 0.7 * (1. - seg(since, 0., 0.28));
        pen.glyph(
            header,
            letter.path,
            place,
            mix(letter.color, white(), fresh),
        );
        if !config.show_rose || since <= 0. || since >= 0.3 {
            continue;
        }
        let e = ease_out(since / 0.3);
        pen.layer(|pen| {
            for j in 0..6 {
                let side = if j < 3 { PI } else { 0. };
                let (sin, cos) = (side + (j % 3) as f32 * 0.35 - 0.35).sin_cos();
                let at = [
                    left + letter.mid * s + cos * (5. + 7. * e) * header.scale,
                    ground - header.scale - sin.abs() * 3. * header.scale * e,
                ];
                let radius = 0.55 * header.scale * (1. - e * 0.6);
                pen.disc(at, radius, brow.opacity(0.7 * (1. - since / 0.3)));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BannerConfig, Moment, TAU};
    use super::{
        FEET, FIRST, POUNCE, SETTLED, STEP, TOPS, Terminal, cursor, home_at, letter_stretch,
        orbiting, pose,
    };

    const BOTH: BannerConfig = BannerConfig {
        show_rose: true,
        show_text_logo: true,
    };
    const LOGO: BannerConfig = BannerConfig {
        show_rose: true,
        show_text_logo: false,
    };
    const TEXT: BannerConfig = BannerConfig {
        show_rose: false,
        show_text_logo: true,
    };

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn the_frame_surrounds_the_header_and_fits_above_it() {
        for width in [320., 500., 639., 640., 1000., 1600.] {
            for config in [BOTH, LOGO, TEXT] {
                let terminal = Terminal::new(config, width);
                let header = terminal.header;
                assert!(terminal.width >= header.width && terminal.width <= width - 12.);
                assert!(terminal.top + terminal.bar <= 0., "{config:?} at {width}");
                assert!(terminal.top + terminal.height >= header.height);
                assert!(terminal.top > -80., "the hero leaves 80 px above");
            }
        }
    }

    #[test]
    fn the_raccoon_hides_climbs_out_and_lands_on_every_letter() {
        let terminal = Terminal::new(BOTH, 1000.);
        let header = terminal.header;
        let hidden = pose(&terminal, BOTH, 0.55);
        assert!(hidden.peeking);
        // Its tallest ink is 96 canvas units above its center.
        assert!(hidden.at[1] - 96. * hidden.k > terminal.ground);
        assert!(pose(&terminal, BOTH, 1.).at[1] < terminal.ground);
        for (i, top) in TOPS.into_iter().enumerate() {
            let on = pose(&terminal, BOTH, FIRST + i as f32 * STEP + 1e-4);
            let feet = on.at[1] + FEET * on.k;
            assert!(!on.peeking);
            assert!((feet - (header.word_at[1] + top * header.glyph)).abs() < 0.3);
            assert!(on.squash > 0.2, "it lands with its weight");
        }
    }

    #[test]
    fn the_raccoon_ends_upright_in_the_badges_place() {
        for (config, width) in [(BOTH, 1000.), (BOTH, 320.), (LOGO, 1000.)] {
            let terminal = Terminal::new(config, width);
            let rest = pose(&terminal, config, home_at(config) + 1.5);
            assert_eq!(rest.at, terminal.header.badge_at);
            assert_eq!((rest.k, rest.turn), (terminal.k, 0.));
            assert!(rest.squash.abs() < 1e-4);
        }
    }

    #[test]
    fn the_cursor_opens_as_a_hatch_flees_ahead_and_comes_to_rest() {
        let terminal = Terminal::new(BOTH, 1000.);
        let header = terminal.header;
        let (hatch, _) = cursor(&terminal, BOTH, 0.9);
        assert!(near(hatch[2], 292. * terminal.k));
        assert!(near(hatch[0] + hatch[2] / 2., header.badge_at[0]));
        for i in 0..8 {
            let t = FIRST + i as f32 * STEP;
            let (bar, _) = cursor(&terminal, BOTH, t);
            assert!(bar[0] > pose(&terminal, BOTH, t).at[0], "letter {i}");
        }
        let (flat, _) = cursor(&terminal, BOTH, POUNCE);
        assert!(flat[3] < header.cursor()[3] / 2.);
        for config in [BOTH, TEXT] {
            let terminal = Terminal::new(config, 1000.);
            let (rest, turn) = cursor(&terminal, config, SETTLED + 0.1);
            for (at, home) in rest.into_iter().zip(terminal.header.cursor()) {
                assert!(near(at, home), "{config:?}: {rest:?}");
            }
            assert!(near(turn % TAU, 0.) || near(turn % TAU, TAU));
        }
    }

    #[test]
    fn letters_sprout_in_turn_give_and_stand() {
        for i in 0..8 {
            let landing = FIRST + i as f32 * STEP;
            assert_eq!(letter_stretch(BOTH, i, landing - 0.12), None);
            assert!(letter_stretch(BOTH, i, landing - 0.05).unwrap() < 1.);
            assert!(near(letter_stretch(BOTH, i, landing + 1e-3).unwrap(), 0.66));
            assert_eq!(letter_stretch(BOTH, i, 3.3), Some(1.));
        }
    }

    #[test]
    fn the_orbit_starts_when_the_raccoon_is_home_and_is_whole_when_still() {
        assert!(orbiting(BOTH, Moment::new(3.3, 3., false)) < 0.);
        assert!(orbiting(BOTH, Moment::new(3.3, 3.2, false)) > 0.);
        assert!(orbiting(LOGO, Moment::new(3.3, 2., false)) > 0.);
        for config in [BOTH, LOGO] {
            assert_eq!(orbiting(config, Moment::new(3.3, 0., true)), 1.25);
        }
    }
}
