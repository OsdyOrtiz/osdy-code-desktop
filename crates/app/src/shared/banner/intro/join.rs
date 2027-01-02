//! Three tables, two relations between their keys and a pull that leaves them
//! as one name: `design/database-intro/03-el-join.html`.

use super::name::{Head, Pose, Word};
use super::pen::place;
use super::*;

/// The raccoon shows up behind the first table and leaps onto its key.
const PEEK: f32 = 0.36;
const LEAP: f32 = 0.56;
/// It takes each cable, plugs it into the next table, and leaps over that one.
const GRAB: [f32; 2] = [0.74, 1.28];
const PLUG: [f32; 2] = [1., 1.54];
const OVER: f32 = 1.06;
/// It leans back, pulls, and the tables crash into one another.
const WIND: f32 = 1.66;
const PULL: f32 = 1.84;
const HIT: f32 = 2.;
/// The crash throws it onto its place.
const LAND: f32 = 2.8;
/// Seconds until the name rests.
pub(super) const DURATION: f32 = 3.4;
/// A glint runs along the relation this often at rest.
const GLINT: f32 = 3.;
const WINK: f32 = DURATION + 0.6;

/// From the head's center down to the raccoon's feet, in badge-canvas units.
const FEET: f32 = 92.;
/// From a plug to the middle of whoever holds it.
const REACH: f32 = 122.;

struct Table {
    name: &'static str,
    rows: [&'static str; 3],
    /// The row of its foreign key: the first one is always its own key.
    foreign: Option<usize>,
}

const TABLES: [Table; 3] = [
    Table {
        name: "osdy",
        rows: ["id", "nombre", "tipo"],
        foreign: None,
    },
    Table {
        name: "sql",
        rows: ["id", "osdy_id", "consulta"],
        foreign: Some(1),
    },
    Table {
        name: "management",
        rows: ["id", "permiso", "sql_id"],
        foreign: Some(2),
    },
];

/// The color of table `i` and of the word it becomes.
fn color(i: usize, ink: Ink) -> Hsla {
    [ink.osdy, ink.code, ink.brow][i]
}

/// The ink of the headers: with the crash they leave their tables.
fn crossing(t: f32) -> Ink {
    Ink::night().toward(ground(), seg(t, HIT + 0.05, HIT + 0.15))
}

/// The prototype's own noise: it decides where each ray of a spark points.
fn hash(i: usize, seed: usize) -> f32 {
    let wave = (i as f64 * 127.1 + seed as f64 * 311.7).sin() * 43758.5453;
    (wave - wave.floor()) as f32
}

/// A blow fading out, `since` seconds after it, at `rate` radians per second.
fn jolt(since: f32, rate: f32, fade: f32) -> f32 {
    if since <= 0. {
        0.
    } else {
        (-since * fade).exp() * (since * rate).sin()
    }
}

/// Where everything goes, in scene px.
struct Join {
    config: BannerConfig,
    lockup: Lockup,
    width: f32,
    height: f32,
    /// The tables start in a row; else, in two floors.
    wide: bool,
    /// Px per unit of the name's drawing, and of the tables'.
    z: f32,
    u: f32,
    /// A table's width and height, and those of its header and rows.
    across: f32,
    tall: f32,
    bar: f32,
    row: f32,
    foot: f32,
    /// Px per badge-canvas unit while the raccoon leaps.
    k: f32,
    /// The top left of each table, apart and after the pull.
    apart: [[f32; 2]; 3],
    joined: [[f32; 2]; 3],
    /// What each header turns into: its left, width and baseline.
    words: [[f32; 3]; 3],
    /// The relation under the name: its height, and its left and right ends.
    line: f32,
    start: f32,
    end: f32,
}

impl Join {
    fn new(config: BannerConfig, width: f32) -> Self {
        let lockup = Lockup::new(config, width);
        let (logo, text) = (config.show_rose, config.show_text_logo);
        let wide = width >= 760.;
        let z = lockup.height / 155.;
        let u = if wide {
            (width / 1170.).min(1.)
        } else {
            // As big as with the whole name, which leaves the tables their
            // room: a part of it alone takes more of a narrow pane.
            let whole = BannerConfig {
                show_rose: true,
                show_text_logo: true,
            };
            let u = Lockup::new(whole, width).height / 155.;
            if text {
                u
            } else {
                // Without the line under the name the box ends sooner.
                u.min((lockup.height + 24.) / 200.)
            }
        };
        let pick = |wide_one: f32, narrow: f32| if wide { wide_one } else { narrow } * u;
        let across = pick(230., 176.);
        let (bar, row, foot) = (pick(30., 26.), pick(27., 21.), 6. * u);
        let tall = bar + 3. * row + foot;

        let [badge, middle] = lockup.badge_at;
        let word = |from: usize, to: usize| {
            let (first, last) = (&lockup.letters[from], &lockup.letters[to]);
            [first.left, last.right - first.left, first.base]
        };
        let (words, line, start, end);
        if text {
            words = [word(0, 3), word(4, 6), word(7, 16)];
            let bottoms = lockup.letters.iter().map(|letter| letter.bottom);
            line = bottoms.fold(0., f32::max) + 7.5 * z;
            start = if logo { badge } else { words[0][0] - 16. * z };
            end = lockup.cursor[0] + lockup.cursor[2];
        } else {
            // Nothing to become: the raccoon lands on what is left of them.
            words = [[badge, 0., middle]; 3];
            (line, start, end) = (middle, badge, badge);
        }

        let center = (words[0][0] + end) / 2.;
        let (apart, joined);
        if wide {
            let span = (width * 0.93).min(1180.);
            let x = (width - span) / 2.;
            let y = lockup.height / 2. + 4. - tall / 2.;
            let left = (center - across * 1.5 + 30. * u).min(width - 20. - 3. * across);
            apart = [
                [x, y - 12. * u],
                [(width - across) / 2., y + 32. * u],
                [x + span - across, y + 6. * u],
            ];
            joined = [0., 1., 2.].map(|i| [left + i * across, y]);
        } else {
            let y = -12. * u;
            apart = [
                [width * 0.05, y],
                [width * 0.87 - across, -8. * u],
                [width * 0.42 - across / 2., 99. * u],
            ];
            joined = [
                [center - across, y],
                [center, y],
                [center - across / 2., y + tall],
            ];
        }
        Self {
            config,
            width,
            height: if text { line + 10. * z } else { lockup.height },
            lockup,
            wide,
            z,
            u,
            across,
            tall,
            bar,
            row,
            foot,
            k: pick(0.33, 0.291),
            apart,
            joined,
            words,
            line,
            start,
            end,
        }
    }

    /// The top left of table `i`: it leans back to gather strength, the pull
    /// takes it to the others and it shakes with the crash.
    fn table_at(&self, i: usize, t: f32) -> [f32; 2] {
        let u = self.u;
        let back = smooth(seg(t, WIND, PULL - 0.02));
        let q = lerp(-0.07 * back, 1., seg(t, PULL, HIT).powf(2.4));
        let plugged = if i > 0 { t - PLUG[i - 1] } else { 0. };
        let push = if i == 2 && !self.wide { -7. } else { 7. };
        let since = t - HIT;
        let [a, b] = [self.apart[i], self.joined[i]];
        [
            lerp(a[0], b[0], q)
                + push * u * jolt(plugged, 26., 12.)
                + (i as f32 - 1.) * 9. * u * jolt(since, 48., 11.),
            lerp(a[1], b[1], q) + 4. * u * jolt(since, 61. + i as f32 * 7., 11.),
        ]
    }

    /// The plug of a table's row, on its right side (1) or its left one (-1).
    fn port(&self, i: usize, row: usize, side: f32, t: f32) -> [f32; 2] {
        let [x, y] = self.table_at(i, t);
        [
            x + if side > 0. { self.across } else { 0. },
            y + self.bar + (row as f32 + 0.5) * self.row,
        ]
    }

    /// The side of table `n + 1` that cable `n` goes into.
    fn side(&self, n: usize) -> f32 {
        if n == 1 && !self.wide { 1. } else { -1. }
    }

    /// Table `i`'s header. After the crash it opens as wide as its word and
    /// ends on its baseline. That of "Management" drops before sliding under
    /// the other two, and ends as the relation.
    fn strip(&self, i: usize, t: f32) -> Strip {
        let [x, y] = self.table_at(i, t);
        let [left, width, base] = self.words[i];
        let low = i == 2;
        let late = i as f32 * 0.02;
        let (open, fall);
        if low {
            let slide = seg(t, HIT + 0.12, HIT + 0.52);
            open = lerp(ease_out(slide), bounce(slide), 0.3);
            fall = bounce(seg(t, HIT + 0.08, HIT + 0.4));
        } else {
            open = bounce(seg(t, HIT + 0.1 + late, HIT + 0.46 + late));
            fall = open;
        }
        let high = lerp(self.bar, 6. * self.z, fall.clamp(0., 1.));
        let gone = smooth(seg(t, HIT + 0.5, HIT + 0.72));
        let thin = self.thin();
        let rest = if low {
            self.line - thin / 2.
        } else {
            base - high / 2.
        };
        Strip {
            gone,
            rect: [
                lerp(x, left, open),
                lerp(lerp(y, base - high / 2., fall), rest, gone),
                lerp(self.across, width, open).max(0.),
                lerp(high, thin, gone),
            ],
        }
    }

    /// The thickness of the relation under the name.
    fn thin(&self) -> f32 {
        (1.5 * self.z).max(1.)
    }

    /// The raccoon peeks out behind the first table, leaps from key to key
    /// with the cable, and the crash throws it home.
    fn raccoon(&self, t: f32) -> Raccoon {
        let Self { k, u, wide, .. } = *self;
        let held = |i: usize, row: usize, side: f32| {
            let [x, y] = self.port(i, row, side, t);
            [x + side * REACH * k, y - FEET * k]
        };
        let out = self.side(1);
        let [first, right] = [held(0, 0, 1.), held(1, 1, -1.)];
        let [second, last] = [held(1, 0, 1.), held(2, 2, out)];
        let leap = |from: [f32; 2], to: [f32; 2], t0: f32, t1: f32, high: f32| {
            let v = seg(t, t0, t1);
            let at = [
                lerp(from[0], to[0], lerp(v, smooth(v), 0.35)),
                lerp(from[1], to[1], v) - high * 4. * v * (1. - v),
            ];
            (at, v)
        };
        let still = Raccoon {
            at: self.lockup.badge_at,
            k,
            turn: 0.,
            squash: 0.,
            look: [0., 0.],
            behind: false,
        };
        let sit = |at: [f32; 2], since: f32, look: [f32; 2]| Raccoon {
            at,
            squash: 0.28 * (-since * 14.).exp() * (since * 26.).cos(),
            look,
            ..still
        };
        let bow = |v: f32| (PI * v).sin();
        let peek = [
            self.apart[0][0] + self.across * 0.62,
            self.apart[0][1] - if wide { 60. } else { 26. } * k,
        ];

        if t < LEAP {
            let up = bounce(seg(t, PEEK, PEEK + 0.2));
            let crouch = smooth(seg(t, LEAP - 0.07, LEAP));
            let y = lerp(peek[1] + 160. * k, peek[1], up) + 10. * k * crouch;
            return Raccoon {
                at: [peek[0], y],
                turn: 0.05 * (t * 30.).sin() * (1. - crouch),
                squash: 0.14 * crouch,
                look: [lerp(-8., 9., seg(t, PEEK + 0.08, LEAP - 0.04)), 0.],
                behind: true,
                ..still
            };
        }
        if t < GRAB[0] {
            let high = if wide { 32. * k } else { 0. };
            let (at, v) = leap(peek, first, LEAP, GRAB[0], high);
            return Raccoon {
                at,
                turn: 0.25 * bow(v),
                squash: -0.12 * bow(v),
                look: [7., 6.],
                behind: v < 0.3,
                ..still
            };
        }
        if t < PLUG[0] {
            let away = GRAB[0] + 0.05;
            if t < away {
                return sit(first, t - GRAB[0], [9., 0.]);
            }
            let high = if wide { 110. } else { 56. } * k;
            let (at, v) = leap(first, right, away, PLUG[0], high);
            return Raccoon {
                at,
                turn: 0.3 * bow(v * 1.1),
                squash: -0.14 * bow(v),
                look: [9., lerp(-3., 5., v)],
                ..still
            };
        }
        if t < OVER {
            return sit(right, t - PLUG[0], [9., -6.]);
        }
        if t < GRAB[1] {
            // As high as it clears the table, without leaving the pane.
            let over = self.table_at(1, t)[1] - 88. * k;
            let roof = -50. * u + if wide { 112. } else { 150. } * k;
            let high = (right[1] + second[1]) / 2. - over.max(roof);
            let least = if wide { 20. * u } else { 0. };
            let (at, v) = leap(right, second, OVER, GRAB[1], high.max(least));
            return Raccoon {
                at,
                turn: TAU * smooth(v),
                squash: -0.1 * bow(v),
                look: [9., 3.],
                ..still
            };
        }
        if t < PLUG[1] {
            let away = GRAB[1] + 0.05;
            if t < away {
                let look = if wide { [9., 0.] } else { [0., 8.] };
                return sit(second, t - GRAB[1], look);
            }
            let high = if wide { 100. * k } else { 0. };
            let (mut at, v) = leap(second, last, away, PLUG[1], high);
            if !wide {
                // Around the table, on its outside.
                at = [
                    lerp(second[0], last[0], v.powf(1.9)),
                    lerp(second[1], last[1], ease_out(v)),
                ];
            }
            return Raccoon {
                at,
                turn: -out * 0.28 * bow(v),
                squash: -0.14 * bow(v),
                look: [if wide { 9. } else { -8. }, lerp(-3., 6., v)],
                ..still
            };
        }
        // It pulls with all its weight, and the crash squeezes it.
        let squeeze = if wide { -0.3 } else { 0.3 };
        if t < HIT {
            let pull = smooth(seg(t, WIND, PULL - 0.04));
            let crush = seg(t, PULL, HIT).powf(2.4);
            let between = if wide {
                (self.table_at(1, t)[0] + self.across + self.table_at(2, t)[0]) / 2.
            } else {
                last[0]
            };
            let look = [lerp(0., -9., seg(t, PLUG[1] + 0.04, WIND)), -3. * pull];
            let sat = sit(last, t - PLUG[1], look);
            return Raccoon {
                at: [lerp(last[0], between, crush), last[1]],
                turn: out * -0.16 * pull * (1. - crush) + 0.025 * (t * 70.).sin() * pull,
                squash: sat.squash + 0.12 * pull * (1. - crush) + squeeze * crush,
                ..sat
            };
        }
        let home = self.lockup.badge_at;
        let rest = self.lockup.badge_scale;
        if t < LAND {
            let [x, y] = self.port(2, 2, out, HIT);
            let from = [x + if wide { 0. } else { REACH * k }, y - FEET * k];
            let peak = (self.lockup.letters[0].top - 132. * k).max(-53. + 132. * k);
            let fall = seg(t, HIT + 0.44, LAND).powf(1.9);
            let x = seg(t, HIT + 0.08, LAND - 0.1);
            let roll = seg(t, HIT + 0.06, LAND - 0.02);
            let rise = ease_out(seg(t, HIT, HIT + 0.3));
            return Raccoon {
                at: [
                    lerp(from[0], home[0], lerp(x, smooth(x), 0.8)),
                    lerp(lerp(from[1], peak, rise), home[1], fall),
                ],
                k: lerp(k, rest, smooth(seg(t, HIT + 0.46, LAND))),
                turn: -TAU * lerp(roll, smooth(roll), 0.6),
                squash: squeeze * (-(t - HIT) * 18.).exp() - 0.14 * fall,
                look: [-6. * (1. - fall), 6. * fall],
                ..still
            };
        }
        let since = t - LAND;
        let settle = 1. - seg(t, DURATION - 0.15, DURATION);
        Raccoon {
            k: rest,
            squash: 0.27 * (-since * 11.).exp() * (since * 22.).cos() * settle,
            ..still
        }
    }

    /// How letter `i` is drawn, or `None` before it shows: it grows out of
    /// its header, a little too much, and a wave runs through them all when
    /// the raccoon lands. `glint` is where the light is, and how bright.
    fn letter(&self, i: usize, t: f32, glint: (f32, f32)) -> Option<Pose> {
        let letter = &self.lockup.letters[i];
        let (w, late, gap) = match letter.word {
            Word::Osdy => (0, 0.15, 0.045),
            Word::Sql => (1, 0.18, 0.045),
            Word::Management => (2, 0.25, 0.024),
        };
        let since = t - HIT - late - letter.index as f32 * gap;
        if since <= 0. {
            return None;
        }
        let strip = self.strip(w, t);
        let [x, y, width, high] = strip.rect;
        let grown = bounce(seg(since, 0., 0.38));
        let share = (letter.left - self.words[w][0]) / self.words[w][1];
        let far = (letter.mid - self.start) / (self.end - self.start);
        let settle = 1. - seg(t, DURATION - 0.12, DURATION);
        let wave = 0.13 * jolt(t - LAND - 0.28 * far, 24., 10.) * settle;
        let (at, bright) = glint;
        let near = bright * (-((letter.mid - at) / (62. * self.lockup.scale)).powi(2)).exp();
        let fresh = 0.75 * (1. - seg(since, 0., 0.26));
        let rest = letter.pose();
        Some(Pose {
            foot: [
                x + share * width,
                if strip.gone > 0. {
                    letter.base
                } else {
                    lerp(y + high / 2., letter.base, seg(since, 0., 0.12))
                },
            ],
            stretch: [
                lerp(0.55, 1., ease_out(seg(since, 0., 0.16))),
                grown * (1. - wave),
            ],
            turn: -0.1 * (1. - grown),
            color: mix(rest.color, ground().flash, fresh.max(0.55 * near)),
            ..rest
        })
    }

    /// Where the glint is along the relation, and how bright. The first one
    /// is born as the raccoon lands, and turns the cursor on.
    fn glint(&self, now: Moment) -> (f32, f32) {
        let p = if now.idle > 0. {
            seg(now.idle % GLINT, 0.9, 2.5)
        } else {
            seg(now.t, LAND + 0.02, LAND + 0.34)
        };
        let bright = if now.still {
            0.
        } else {
            (8. * p * (1. - p)).min(1.)
        };
        (lerp(self.start, self.end, p), bright)
    }

    /// The left, top, right and bottom of all it may paint on: the pane
    /// across, and the room the list leaves around the box.
    fn room(&self) -> [f32; 4] {
        let (above, below) = if self.width < 736. {
            (32., 24.)
        } else {
            (56., 40.)
        };
        [0., -above, self.width, self.height + below]
    }
}

/// A header on its way to its word.
struct Strip {
    /// 0..1 of its end.
    gone: f32,
    rect: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
struct Raccoon {
    at: [f32; 2],
    /// Px per badge-canvas unit.
    k: f32,
    turn: f32,
    squash: f32,
    look: [f32; 2],
    /// Still behind the first table.
    behind: bool,
}

/// A relation from `a` to `b`, its bend at `x`: with elbows when `form` is 1,
/// and a cable that hangs by `sag` when it is 0.
fn wire(a: [f32; 2], b: [f32; 2], x: f32, round: f32, form: f32, sag: f32) -> Vec<[f32; 2]> {
    let sign = |v: f32| if v < 0. { -1. } else { 1. };
    let down = sign(b[1] - a[1]);
    let (d1, d2) = (sign(x - a[0]), sign(b[0] - x));
    let r = round
        .min((b[1] - a[1]).abs() / 2.)
        .min((x - a[0]).abs())
        .min((b[0] - x).abs());
    let corner = |i: usize| (i as f32 / 6. * PI / 2.).sin_cos();
    // The straight stretches get points too, for the cable to bend there.
    let between = |p: [f32; 2], q: [f32; 2]| {
        (1..6).map(move |i| [0, 1].map(|c| lerp(p[c], q[c], i as f32 / 6.)))
    };
    let first = (0..=6)
        .map(corner)
        .map(|(sin, cos)| [x - d1 * r * (1. - sin), a[1] + down * r * (1. - cos)]);
    let second = (0..=6)
        .map(corner)
        .map(|(sin, cos)| [x + d2 * r * (1. - cos), b[1] - down * r * (1. - sin)]);
    let mut points = vec![a];
    points.extend(between(a, [x - d1 * r, a[1]]));
    points.extend(first);
    points.extend(between([x, a[1] + down * r], [x, b[1] - down * r]));
    points.extend(second);
    points.extend(between([x + d2 * r, b[1]], b));
    points.push(b);

    let mut along = vec![0.];
    for pair in points.windows(2) {
        let step = (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]);
        along.push(along[along.len() - 1] + step);
    }
    let whole = along[along.len() - 1].max(1e-4);
    for (p, far) in points.iter_mut().zip(along) {
        let v = far / whole;
        let hang = sag * 4. * v * (1. - v);
        *p = [
            lerp(lerp(a[0], b[0], v), p[0], form),
            lerp(lerp(a[1], b[1], v) + hang, p[1], form),
        ];
    }
    points
}

/// The layout box in px for a pane `width` px wide.
pub(super) fn size(config: BannerConfig, width: f32) -> (f32, f32) {
    let scene = Join::new(config, width);
    (scene.lockup.width, scene.height)
}

pub(super) fn paint(pen: &mut Pen, config: BannerConfig, width: f32, now: Moment) {
    let scene = Join::new(config, width);
    let [left, top, right, bottom] = scene.room();
    let origin = pen.origin;
    let corner = |x: f32, y: f32| origin + point(px(x), px(y));
    let bounds = Bounds::from_corners(corner(left, top), corner(right, bottom));
    let cx = &mut *pen.cx;
    pen.window
        .with_content_mask(Some(ContentMask { bounds }), |window| {
            scene.paint(&mut Pen { window, cx, origin }, now);
        });
}

// Most of it is painted without layers: on its own, each piece goes over
// those before it that it touches.
impl Join {
    fn paint(&self, pen: &mut Pen, now: Moment) {
        let t = now.t;
        let raccoon = self.raccoon(t);
        let (logo, text) = (self.config.show_rose, self.config.show_text_logo);
        // While it flies home it passes behind the letters.
        let flying = t > HIT + 0.12 && t < LAND;
        let head = |pen: &mut Pen| {
            if logo && t > PEEK {
                self.paint_raccoon(pen, &raccoon, now);
            }
        };
        if raccoon.behind {
            head(pen);
        }
        for n in 0..2 {
            self.paint_rope(pen, n, t, &raccoon);
        }
        if t < HIT + 0.32 {
            for i in 0..3 {
                self.paint_table(pen, i, t);
            }
        } else {
            self.paint_strips(pen, t);
        }
        let glint = self.glint(now);
        if text {
            self.paint_link(pen, t, glint);
        }
        if flying {
            head(pen);
        }
        if text {
            for (i, letter) in self.lockup.letters.iter().enumerate() {
                if let Some(pose) = self.letter(i, t, glint) {
                    name::letter(pen, letter, pose);
                }
            }
        }
        self.paint_sparks(pen, t);
        if logo {
            self.paint_dust(pen, t);
        }
        if !raccoon.behind && !flying {
            head(pen);
        }
        if text {
            self.paint_cursor(pen, now);
        }
    }

    fn paint_raccoon(&self, pen: &mut Pen, raccoon: &Raccoon, now: Moment) {
        let wink = now.wink(WINK);
        let rest = self.lockup.badge_scale;
        let head = Head {
            at: [raccoon.at[0], raccoon.at[1] + now.bob() * rest],
            scale: raccoon.k,
            rest,
            turn: raccoon.turn - 0.07 * (PI * wink).sin(),
            squash: raccoon.squash,
            look: raccoon.look,
            lids: if wink > 0. {
                Lids::Wink
            } else if eyes_closed(now.idle) {
                Lids::Shut
            } else {
                Lids::Open
            },
        };
        name::head(pen, head);
    }

    /// Cable `n` hangs from the raccoon's paws and, once plugged, jumps to
    /// its shape with elbows.
    fn paint_rope(&self, pen: &mut Pen, n: usize, t: f32, raccoon: &Raccoon) {
        let (grab, plug) = (GRAB[n], PLUG[n]);
        if t < grab || t > HIT + 0.05 {
            return;
        }
        let u = self.u;
        let side = self.side(n);
        let a = self.port(n, 0, 1., t);
        let b = self.port(n + 1, n + 1, side, t);
        // Out of both tables on the same side, it goes around.
        let around = side > 0.;
        let bend = if around {
            a[0].max(b[0]) + 18. * u
        } else {
            (a[0] + b[0]) / 2.
        };
        let slack = if around { 0.35 } else { 1. };
        let tight = smooth(seg(t, WIND, PULL - 0.02)) * slack;
        let plugged = t >= plug;
        let (to, form, sag);
        if plugged {
            let reach = b[0] + side * REACH * self.k;
            to = [lerp(reach, b[0], seg(t, plug, plug + 0.05)), b[1]];
            let set = if around {
                1.
            } else {
                bounce(seg(t, plug, plug + 0.3))
            };
            (form, sag) = (set * (1. - tight), 0.);
        } else {
            to = [raccoon.at[0], raccoon.at[1] + FEET * raccoon.k];
            form = if around {
                seg(t, grab + 0.05, grab + 0.12)
            } else {
                0.
            };
            sag = 26. * u * (PI * seg(t, grab, plug)).sin();
        }
        let mut points = wire(a, to, bend, 13. * u, form, sag);
        let shiver = tight * 2.2 * u * (t * 95.).sin();
        let last = (points.len() - 1) as f32;
        for (i, p) in points.iter_mut().enumerate() {
            p[1] += shiver * (PI * i as f32 / last).sin();
        }
        let hot = if plugged {
            (-(t - plug) * 6.).exp()
        } else {
            0.
        };
        let shown = 1. - seg(t, HIT, HIT + 0.05);
        let ink = ground();
        let line = mix(ink.cyan, ink.flash, hot.max(0.6 * tight)).opacity(shown);
        pen.polyline(&points, 7. * u, ink.cyan.opacity(0.18 * shown));
        pen.polyline(&points, 2.4 * u, line);
        pen.disc(points[points.len() - 1], 1.2 * u, line);
        pen.disc(a, 4. * u, ink.amber.opacity(shown));
        if plugged {
            let q = bounce(seg(t, plug, plug + 0.25));
            let size = [13. * u * q, 8. * u * q];
            paint_crow(pen, b, -side, size, 2.4 * u, line);
        }
    }

    /// Table `i`: a header in its color, and rows that fold from the bottom
    /// up with the crash.
    fn paint_table(&self, pen: &mut Pen, i: usize, t: f32) {
        let since = t - 0.04 - i as f32 * 0.1;
        if since <= 0. {
            return;
        }
        let Self {
            u, across, tall, ..
        } = *self;
        let table = &TABLES[i];
        let color = color(i, Ink::night());
        let p = bounce(seg(since, 0., 0.44));
        let sheet = Sheet((p != 1.).then(|| {
            let [x, y] = self.table_at(i, t);
            let lean = [-0.09, 0.054, 0.09][i];
            moved([x + across / 2., y + tall])
                .rotate(Radians(lean * (1. - p)))
                .scale(gpui_kit::size(lerp(0.5, 1., p), p.max(0.01)))
                .compose(moved([-x - across / 2., -y - tall]))
        }));
        let folds = [2., 1., 0.].map(|late| {
            let from = HIT + 0.05 + late * 0.035;
            1. - smooth(seg(t, from, from + 0.08))
        });
        let rect = self.strip(i, t).rect;
        let [x, y, w, bar] = rect;
        let open = folds[0] > 0.02;
        if open {
            let body = self.row * folds.iter().sum::<f32>() + self.foot * folds[0];
            let (h, r) = (bar + body, 9. * u);
            let shade = [x + 2. * u, y + 6. * u, w - 4. * u, h];
            sheet.fill(pen, shade, [r, r], night().opacity(0.4));
            sheet.fill(pen, [x, y, w, h], [r, r], night());
            let line = (1.4 * u).max(1.);
            sheet.edge(pen, [x, y, w, h], r, line, color.opacity(0.55));
            let mut top = y + bar;
            for (r, fold) in folds.into_iter().enumerate() {
                let high = self.row * fold;
                if fold > 0.05 {
                    self.paint_row(pen, &sheet, [i, r], [x, top, w, high], fold, t);
                }
                top += high;
            }
        }
        let r = (9. * u).min(bar / 2.);
        let flash = if t >= HIT {
            0.55 * (-9. * (t - HIT)).exp()
        } else {
            0.
        };
        let corners = [r, if open { 0. } else { r }];
        let ink = crossing(t);
        let header = mix(self::color(i, ink), ink.flash, flash);
        sheet.fill(pen, rect, corners, header);
        let shown = 1. - seg(t, HIT + 0.04, HIT + 0.14);
        if shown > 0. {
            let at = [x + 12. * u, y + bar / 2. + 0.5 * u];
            let mut face = font(ui::mono());
            face.weight = FontWeight::SEMIBOLD;
            let side = (13.5 * u).max(9.);
            sheet.text(pen, at, table.name, face, side, night().opacity(shown));
        }
    }

    /// Row `r` of table `i`, `fold` being 1 while it is open.
    fn paint_row(
        &self,
        pen: &mut Pen,
        sheet: &Sheet,
        [i, r]: [usize; 2],
        [x, y, w, h]: [f32; 4],
        fold: f32,
        t: f32,
    ) {
        let u = self.u;
        let table = &TABLES[i];
        let ink = Ink::night();
        let color = color(i, ink);
        let (own, foreign) = (r == 0, table.foreign == Some(r));
        // It lights up as its cable gets there.
        let plug = if foreign {
            PLUG[i - 1]
        } else if own && i < 2 {
            PLUG[i]
        } else {
            f32::MAX
        };
        let lit = if t > plug {
            seg(t, plug, plug + 0.06)
        } else {
            0.
        };
        let hot = lit * (-5. * (t - plug).max(0.)).exp();
        if lit > 0. {
            let alpha = (0.16 * lit + 0.5 * hot).min(1.);
            let light = mix(ink.cyan, ink.flash, 0.5 * hot).opacity(alpha);
            sheet.fill(pen, [x + 1., y, w - 2., h], [0., 0.], light);
        } else if r > 0 {
            let line = [x + 10. * u, y, w - 20. * u, u.max(0.6)];
            sheet.fill(pen, line, [0., 0.], color.opacity(0.16));
        }
        let middle = y + h / 2.;
        // What it holds is laid out as if open.
        let sheet = &sheet.folded(middle, fold);
        let mark = x + 17. * u;
        if own {
            paint_key(pen, sheet, [mark, middle], 11. * u, ink.amber);
        } else {
            let (r, color) = if foreign {
                (3.4 * u, ink.cyan)
            } else {
                (2.4 * u, color.opacity(0.4))
            };
            let dot = [mark - r, middle - r, 2. * r, 2. * r];
            sheet.fill(pen, dot, [r, r], color);
        }
        let main = own || foreign;
        let side = 12.5 * u;
        let text = side >= 7.8;
        let calm = if main {
            rgb(0xc3cef9).into()
        } else {
            night::muted()
        };
        let alpha = if text || main { 1. } else { 0.6 };
        let name = mix(calm, ink.flash, hot).opacity(alpha);
        if text {
            let at = [x + 33. * u, middle + 0.5 * u];
            let side = side.max(9.);
            sheet.text(pen, at, table.rows[r], font(ui::mono()), side, name);
        } else {
            // Too small to read: a dash as long as the name.
            let long = table.rows[r].len() as f32 * 8. * u;
            let dash = [x + 33. * u, middle - 2.4 * u, long, 4.8 * u];
            sheet.fill(pen, dash, [0., 0.], name);
        }
        let long = (26. + 22. * hash(i, r + 5)) * u;
        let value = [x + w - 14. * u - long, middle - 2. * u, long, 4. * u];
        sheet.fill(pen, value, [0., 0.], color.opacity(0.3));
    }

    /// The headers once their tables are gone.
    fn paint_strips(&self, pen: &mut Pen, t: f32) {
        let ink = ground();
        for i in 0..3 {
            let Strip { gone, rect } = self.strip(i, t);
            let stays = i == 2 && self.config.show_text_logo;
            let alpha = lerp(1., if stays { ink.line } else { 0. }, gone);
            if alpha > 0. {
                let r = rect[3] / 2. * (1. - gone);
                pen.rect(rect, px(r), color(i, ink).opacity(alpha));
            }
        }
    }

    /// The relation under the name: a key at the raccoon and a crow's foot
    /// at each column of the name.
    fn paint_link(&self, pen: &mut Pen, t: f32, (at, bright): (f32, f32)) {
        if t < LAND {
            return;
        }
        let Self {
            z,
            line: y,
            start,
            end,
            ..
        } = *self;
        let ink = ground();
        let thin = self.thin();
        let front = lerp(start, end, seg(t, LAND + 0.02, LAND + 0.34));
        // Under "Management" it already is there: it was its header.
        let [left, width, _] = self.words[2];
        for [from, to] in [[start + 6. * z, left], [left + width, end]] {
            if front > from {
                let part = [from, y - thin / 2., to.min(front) - from, thin];
                pen.rect(part, px(0.), ink.brow.opacity(ink.line));
            }
        }
        let r = 4. * z * bounce(seg(t, LAND, LAND + 0.3));
        let ring = ink.amber.opacity(0.95);
        Sheet(None).ring(pen, [start + 2. * z, y], r, 1.8 * z, ring);
        for [x, ..] in &self.words[..2] {
            let on = LAND + 0.02 + 0.32 * (x - start) / (end - start);
            let q = bounce(seg(t, on, on + 0.22));
            if q <= 0. {
                continue;
            }
            let near = bright * (-((at - x) / (26. * z)).powi(2)).exp();
            let color = mix(ink.brow, ink.flash, near).opacity(lerp(ink.crow, 1., near));
            let size = [9. * z * q, 4.6 * z * q];
            paint_crow(pen, [x + 3. * z, y], 1., size, thin * 1.1, color);
        }
        if bright <= 0.01 {
            return;
        }
        let step = 4.5 * z;
        for i in 0..14 {
            let x = at - i as f32 * step;
            if x < start + 10. * z {
                break;
            }
            let left = 1. - i as f32 / 14.;
            let color = mix(ink.cyan, ink.flash, left).opacity(bright * left.powf(1.6));
            let part = [x - step, y - thin * 0.8, step, thin * 1.6];
            pen.rect(part, px(0.), color);
        }
        paint_halo(pen, [at, y], 15. * z, Ink::night().cyan, 0.6 * bright);
        pen.disc([at, y], 2.3 * z, ink.flash.opacity(bright));
    }

    /// Those of each plug, and those of the crash.
    fn paint_sparks(&self, pen: &mut Pen, t: f32) {
        let u = self.u;
        let (ink, light) = (ground(), Ink::night());
        for (n, plug) in PLUG.into_iter().enumerate() {
            let at = self.port(n + 1, n + 1, self.side(n), t.min(HIT));
            let colors = [ink.cyan, ink.flash, light.cyan];
            paint_spark(pen, at, t - plug, 26. * u, 9, colors, n + 1);
        }
        let [_, [x1, y1], [x2, y2]] = self.joined;
        let y = y1 + self.tall / 2.;
        let second = if self.wide { [x2, y] } else { [x1, y2] };
        for (i, at) in [[x1, y], second].into_iter().enumerate() {
            // Between the tables, which are night.
            let colors = [color(i, light), light.flash, color(i, light)];
            paint_spark(pen, at, t - HIT, 52. * u, 12, colors, 7 + i);
        }
    }

    /// What the raccoon raises as it lands.
    fn paint_dust(&self, pen: &mut Pen, t: f32) {
        let p = (t - LAND) / 0.36;
        if p <= 0. || p >= 1. {
            return;
        }
        let (e, k) = (ease_out(p), self.lockup.badge_scale);
        let [x, y] = self.lockup.badge_at;
        for j in 0..8 {
            let side = if j % 2 == 1 { 1. } else { -1. };
            let n = (j / 2) as f32;
            let at = [
                x + side * (84. + (40. + 12. * n) * e) * k,
                y + (90. - n * 9. * e) * k,
            ];
            let r = (9. - n * 1.4) * k * (1. - 0.5 * e);
            pen.disc(at, r, ground().brow.opacity(0.6 * (1. - p)));
        }
    }

    /// It turns on when the first glint gets to the end.
    fn paint_cursor(&self, pen: &mut Pen, now: Moment) {
        let p = seg(now.t, LAND + 0.32, LAND + 0.54);
        if p <= 0. {
            return;
        }
        let grown = bounce(p);
        let [x, y, w, h] = self.lockup.cursor;
        let middle = y + h / 2.;
        if p < 1. {
            paint_halo(
                pen,
                [x + w / 2., middle],
                w,
                Ink::night().amber,
                0.5 * (1. - p),
            );
        }
        let bar = [x, middle - h * grown / 2., w * grown, h * grown];
        pen.rect(bar, px(0.), ground().amber.opacity(now.pulse(DURATION)));
    }
}

/// What a table is drawn on, and how it is turned and squashed, if at all.
struct Sheet(Option<TransformationMatrix>);

impl Sheet {
    /// Squashed toward `y`.
    fn folded(&self, y: f32, by: f32) -> Self {
        if by == 1. {
            return Self(self.0);
        }
        let fold = moved([0., y])
            .scale(gpui_kit::size(1., by))
            .compose(moved([0., -y]));
        Self(Some(self.0.map_or(fold, |m| m.compose(fold))))
    }

    /// The outline of a box whose corners have radius `top` and `bottom`.
    fn around(
        m: TransformationMatrix,
        [x, y, w, h]: [f32; 4],
        [top, bottom]: [f32; 2],
    ) -> Vec<[f32; 2]> {
        const STEPS: usize = 4;
        let corners = [
            ([x + top, y + top], top, 2.),
            ([x + w - top, y + top], top, 3.),
            ([x + w - bottom, y + h - bottom], bottom, 0.),
            ([x + bottom, y + h - bottom], bottom, 1.),
        ];
        let points = corners.into_iter().flat_map(|([x, y], r, turn)| {
            (0..=STEPS).map(move |i| {
                let (sin, cos) = ((turn + i as f32 / STEPS as f32) * PI / 2.).sin_cos();
                place(m, x + r * cos, y + r * sin)
            })
        });
        points.collect()
    }

    fn fill(&self, pen: &mut Pen, rect: [f32; 4], [top, bottom]: [f32; 2], color: Hsla) {
        if let Some(m) = self.0 {
            pen.polygon(&Self::around(m, rect, [top, bottom]), color);
            return;
        }
        let corners = Corners {
            top_left: px(top),
            top_right: px(top),
            bottom_right: px(bottom),
            bottom_left: px(bottom),
        };
        pen.rect(rect, corners, color);
    }

    /// A line along a box's edge, half of it on each side.
    fn edge(&self, pen: &mut Pen, rect: [f32; 4], radius: f32, line: f32, color: Hsla) {
        if let Some(m) = self.0 {
            let mut points = Self::around(m, rect, [radius; 2]);
            points.push(points[0]);
            pen.polyline(&points, line, color);
            return;
        }
        let [x, y, w, h] = rect;
        let bounds = Bounds::new(
            pen.origin + point(px(x - line / 2.), px(y - line / 2.)),
            gpui_kit::size(px(w + line), px(h + line)),
        );
        pen.window.paint_quad(quad(
            bounds,
            px(radius + line / 2.),
            transparent_black(),
            px(line),
            color,
            BorderStyle::default(),
        ));
    }

    fn ring(&self, pen: &mut Pen, [x, y]: [f32; 2], r: f32, line: f32, color: Hsla) {
        self.edge(pen, [x - r, y - r, 2. * r, 2. * r], r, line, color);
    }

    /// A line of text, its left middle at `at`. GPUI doesn't stretch glyphs:
    /// each one goes where it would be, and they fade as the sheet folds.
    fn text(
        &self,
        pen: &mut Pen,
        [x, y]: [f32; 2],
        text: &'static str,
        face: Font,
        side: f32,
        color: Hsla,
    ) {
        let m = self.0.unwrap_or_else(TransformationMatrix::unit);
        let color = color.opacity(seg(m.rotation_scale[1][1], 0.4, 0.9));
        if color.a <= 0. {
            return;
        }
        let run = TextRun {
            len: text.len(),
            font: face,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = pen
            .window
            .text_system()
            .shape_line(text.into(), px(side), &[run], None);
        let down = f32::from(line.ascent - line.descent) / 2.;
        for run in &line.runs {
            for glyph in &run.glyphs {
                let [x, y] = place(m, x + f32::from(glyph.position.x), y + down);
                let at = pen.origin + point(px(x), px(y));
                let _ = pen
                    .window
                    .paint_glyph(at, run.font_id, glyph.id, px(side), color);
            }
        }
    }
}

/// Two toes that open toward a table, from `long` px away.
fn paint_crow(
    pen: &mut Pen,
    [x, y]: [f32; 2],
    toward: f32,
    [long, open]: [f32; 2],
    line: f32,
    color: Hsla,
) {
    for side in [-open, open] {
        pen.capsule([x - toward * long, y], [x, y + side], line, color);
    }
}

fn paint_key(pen: &mut Pen, sheet: &Sheet, [x, y]: [f32; 2], side: f32, color: Hsla) {
    let bow = [x - side * 0.45, y];
    sheet.ring(pen, bow, side * 0.36, side * 0.3, color);
    for [left, top, w, h] in [
        [-0.1, -0.15, 0.95, 0.3],
        [0.34, 0., 0.18, 0.42],
        [0.66, 0., 0.18, 0.42],
    ] {
        let part = [x + left * side, y + top * side, w * side, h * side];
        sheet.fill(pen, part, [0., 0.], color);
    }
}

/// A glow with a bright middle and a long faint edge, `radius` px away: two
/// blurred discs, as [`Pen::halo`]'s one is too even for those this big.
fn paint_halo(pen: &mut Pen, [x, y]: [f32; 2], radius: f32, color: Hsla, alpha: f32) {
    if alpha <= 0.003 || radius <= 0. {
        return;
    }
    // Under the near one, the far one leaves this much less to fill.
    let near = alpha * 0.808 / (1. - 0.6 * alpha);
    for (core, blur, alpha) in [(0.475, 0.274, alpha * 0.774), (0.121, 0.115, near)] {
        let core = core * radius;
        let bounds = Bounds::new(
            pen.origin + point(px(x - core), px(y - core)),
            gpui_kit::size(px(2. * core), px(2. * core)),
        );
        let shadow = BoxShadow::new(px(0.), px(0.), color.opacity(alpha.min(1.)))
            .blur_radius(px(blur * radius));
        pen.window
            .paint_drop_shadows(bounds, Corners::all(px(core)), &[shadow]);
    }
}

/// A flash and rays that fly off and go out in 0.42 s: the rays' color, what
/// they are while hot, and their glow.
fn paint_spark(
    pen: &mut Pen,
    [x, y]: [f32; 2],
    since: f32,
    size: f32,
    rays: usize,
    [color, hot, glow]: [Hsla; 3],
    seed: usize,
) {
    if !(0. ..=0.42).contains(&since) {
        return;
    }
    let p = ease_out(since / 0.42);
    let left = 1. - since / 0.42;
    paint_halo(pen, [x, y], size * 2.6, glow, 0.75 * left * left);
    let tail = (0.3 * p).max(p - 0.4 * left);
    let line = size * 0.11 * left + 0.4;
    let color = mix(color, hot, left).opacity(left);
    for i in 0..rays {
        let angle = (i as f32 + hash(i, seed) * 0.7) / rays as f32 * TAU;
        let far = size * (0.7 + 0.9 * hash(i, seed + 1));
        let (sin, cos) = angle.sin_cos();
        let at = |p: f32| [x + cos * far * p, y + sin * far * p];
        pen.capsule(at(tail), at(p), line, color);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BannerConfig, Moment, TAU};
    use super::{
        DURATION, FEET, GLINT, GRAB, HIT, Join, LAND, LEAP, OVER, PEEK, PLUG, PULL, REACH, WIND,
        wire,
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
    const WIDTHS: [f32; 4] = [320., 360., 700., 1268.];

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.02
    }

    fn every() -> impl Iterator<Item = Join> {
        let configs = [BOTH, LOGO, TEXT];
        configs
            .into_iter()
            .flat_map(|config| WIDTHS.map(|width| Join::new(config, width)))
    }

    #[test]
    fn the_raccoon_peeks_over_the_first_table_and_lands_on_each_plug() {
        for scene in every() {
            let (k, out) = (scene.k, scene.side(1));
            let top = scene.apart[0][1];
            // Its ink ends 96 units above its center, and 70 below.
            assert!(scene.raccoon(PEEK).at[1] - 96. * k > top, "hidden at first");
            let peeking = scene.raccoon(LEAP - 0.08);
            assert!(peeking.behind && peeking.at[1] - 96. * k < top);
            for (t, table, row, side) in [
                (GRAB[0], 0, 0, 1.),
                (PLUG[0], 1, 1, -1.),
                (GRAB[1], 1, 0, 1.),
                (PLUG[1], 2, 2, out),
            ] {
                let on = scene.raccoon(t);
                let [x, y] = scene.port(table, row, side, t);
                assert!(near(on.at[0], x + side * REACH * k), "{t}");
                assert!(near(on.at[1] + FEET * k, y), "{t}");
                assert!(on.squash > 0.2, "it lands with its weight");
            }
        }
    }

    #[test]
    fn the_raccoon_never_jumps_from_one_place_to_another() {
        // The beats are where its path changes from one formula to the next.
        let beats = [GRAB[0], PLUG[0], OVER, GRAB[1], PLUG[1], WIND, PULL, LAND];
        for scene in every() {
            for t in beats.into_iter().chain([LEAP, GRAB[0] + 0.05]) {
                let (before, after) = (scene.raccoon(t - 1e-5), scene.raccoon(t + 1e-5));
                let moved = (before.at[0] - after.at[0]).hypot(before.at[1] - after.at[1]);
                // It leaves its crouch at once as it leaps.
                let crouch = if t == LEAP { 10. * scene.k } else { 0. };
                assert!(moved < crouch + 0.2, "{moved} px at {t}");
                assert!((before.k - after.k).abs() < 1e-3, "{t}");
                let turned = (before.turn - after.turn).rem_euclid(TAU);
                // It straightens up at once as it lands on the second table.
                assert!(turned.min(TAU - turned) < 0.1, "{turned} at {t}");
            }
        }
    }

    #[test]
    fn the_pull_leans_back_then_joins_the_tables_at_the_crash() {
        for scene in every() {
            let gap = |t: f32| scene.table_at(1, t)[0] - scene.table_at(0, t)[0];
            assert!(gap(PULL - 0.02) > gap(WIND), "it gathers strength");
            assert!(gap(1.9) < gap(WIND));
            assert!(near(gap(HIT), scene.across), "side by side");
            let [_, second, third] = [0, 1, 2].map(|i| scene.table_at(i, HIT));
            if scene.wide {
                assert!(near(third[0], second[0] + scene.across));
                assert!(near(third[1], second[1]));
            } else {
                assert!(near(third[1], second[1] + scene.tall));
            }
        }
    }

    #[test]
    fn a_cable_hangs_from_its_ends_and_then_takes_elbows() {
        let (a, b) = ([10., 20.], [110., 80.]);
        for (form, sag) in [(0., 0.), (0., 26.), (1., 0.), (0.5, 9.)] {
            let points = wire(a, b, 60., 13., form, sag);
            assert_eq!(points[0], a);
            let last = points[points.len() - 1];
            assert!(near(last[0], b[0]) && near(last[1], b[1]));
        }
        let hanging = wire(a, b, 60., 13., 0., 26.);
        assert!(
            hanging
                .iter()
                .any(|[x, y]| *y > 20. + (x - 10.) * 0.6 + 20.)
        );
        // With elbows each stretch is level or upright, but for the corners.
        let set = wire(a, b, 60., 13., 1., 0.);
        for pair in set.windows(2) {
            let [x, y] = [0, 1].map(|c| (pair[1][c] - pair[0][c]).abs());
            assert!(x < 0.01 || y < 0.01 || x.hypot(y) < 4.);
        }
        // Without room to bend it is still a cable.
        for p in wire(a, a, 10., 13., 1., 0.) {
            assert!(p[0].is_finite() && p[1].is_finite());
        }
    }

    #[test]
    fn each_header_becomes_its_word_and_the_last_one_the_relation() {
        for scene in every() {
            for i in 0..3 {
                let strip = scene.strip(i, HIT);
                let ([x, y], at) = (scene.table_at(i, HIT), strip.rect);
                assert_eq!((strip.gone, at), (0., [x, y, scene.across, scene.bar]));
                let end = scene.strip(i, LAND);
                let [left, width, base] = scene.words[i];
                assert_eq!(end.gone, 1.);
                // Its sides: where the word starts and ends.
                assert!(near(end.rect[0], left) && near(end.rect[2], width));
                let low = end.rect[1] + end.rect[3] / 2.;
                assert!((low - if i == 2 { scene.line } else { base }).abs() < 3. * scene.z + 0.1);
            }
        }
    }

    #[test]
    fn letters_come_out_in_turn_after_the_crash() {
        let scene = &Join::new(BOTH, 1268.);
        let shown = |t: f32| (0..17).filter(move |i| scene.letter(*i, t, (0., 0.)).is_some());
        assert_eq!(shown(HIT + 0.14).count(), 0);
        assert_eq!(shown(HIT + 0.17).collect::<Vec<_>>(), [0]);
        assert_eq!(shown(HIT + 0.26).collect::<Vec<_>>(), [0, 1, 2, 4, 5, 7]);
        assert_eq!(shown(HIT + 0.5).count(), 17);
    }

    #[test]
    fn it_ends_as_the_lockup_and_the_rest_starts_there() {
        for scene in every() {
            let end = Moment::new(DURATION, DURATION, false);
            let after = Moment::new(DURATION, DURATION + 1e-3, false);
            for now in [end, after, Moment::new(DURATION, 0.7, true)] {
                let raccoon = scene.raccoon(now.t);
                assert_eq!(raccoon.at, scene.lockup.badge_at);
                assert_eq!(raccoon.k, scene.lockup.badge_scale);
                assert_eq!((raccoon.turn, raccoon.squash), (0., 0.));
                assert_eq!((raccoon.look, raccoon.behind), ([0., 0.], false));
                let glint = scene.glint(now);
                assert_eq!(glint.1, 0., "no glint to start with");
                assert!(near(now.pulse(DURATION), 1.) && now.bob().abs() < 0.02);
                if !scene.config.show_text_logo {
                    continue;
                }
                for (i, letter) in scene.lockup.letters.iter().enumerate() {
                    let (pose, rest) = (scene.letter(i, now.t, glint).unwrap(), letter.pose());
                    assert!(near(pose.foot[0], rest.foot[0]));
                    assert_eq!(pose.foot[1], rest.foot[1]);
                    assert_eq!((pose.stretch, pose.turn), ([1., 1.], 0.));
                    assert_eq!(pose.scale, rest.scale);
                }
            }
        }
    }

    /// Each header is the night's until the crash takes it off its table.
    #[test]
    fn the_headers_change_ink_with_the_crash() {
        use super::{Ink, crossing, ground};
        use crate::shared::themes::{test_catalog, with_test_theme};
        for theme in test_catalog() {
            with_test_theme(&theme, || {
                let (night, panel) = (Ink::night(), ground());
                assert_eq!(night != panel, theme.light, "{}", theme.name);
                for (t, ink) in [
                    (HIT, night),
                    (HIT + 0.05, night),
                    (HIT + 0.15, panel),
                    (DURATION, panel),
                ] {
                    for (got, expected) in [
                        (crossing(t).osdy, ink.osdy),
                        (crossing(t).code, ink.code),
                        (crossing(t).brow, ink.brow),
                    ] {
                        assert!((got.l - expected.l).abs() < 1e-3, "{} at {t}", theme.name);
                    }
                }
            });
        }
    }

    #[test]
    fn a_glint_runs_along_the_relation_as_it_lands_and_every_three_seconds() {
        let scene = Join::new(BOTH, 1268.);
        let glint = |total: f32| scene.glint(Moment::new(DURATION, total, false));
        assert_eq!(glint(LAND), (scene.start, 0.));
        assert_eq!(glint(LAND + 0.18).1, 1.);
        for lap in [0., GLINT, 5. * GLINT] {
            let from = DURATION + lap;
            assert_eq!(glint(from + 0.8).1, 0.);
            let (at, bright) = glint(from + 1.7);
            assert!((at - (scene.start + scene.end) / 2.).abs() < 1. && bright == 1.);
            assert_eq!(glint(from + 2.6).1, 0.);
        }
        // The letters over it light up as it passes.
        let lit = |i: usize, total: f32| {
            let on = scene.letter(i, DURATION, glint(total)).unwrap();
            on.color.l - scene.lockup.letters[i].color().l
        };
        let passes = |i: usize| (0..320).any(|step| lit(i, DURATION + step as f32 / 100.) > 0.03);
        assert!((0..17).all(passes));
        assert!((0..17).all(|i| lit(i, DURATION + 0.5).abs() < 1e-3));
    }

    #[test]
    fn nothing_leaves_the_pane_at_its_sides_nor_reaches_the_list() {
        for scene in every() {
            let Join {
                config,
                width,
                across,
                tall,
                foot,
                ..
            } = scene;
            let [left, top, right, bottom] = scene.room();
            assert_eq!((left, right), (0., width));
            let what = format!("{config:?} at {width}");
            for step in 0..=340 {
                let t = step as f32 / 100.;
                if t <= HIT {
                    for i in 0..3 {
                        let [x, y] = scene.table_at(i, t);
                        assert!(x > 0. && x + across < width, "{what}: {i} at {t}");
                        // Only its empty foot may get lost under the list.
                        assert!(y > top && y + tall - foot < bottom, "{what}: {i} at {t}");
                    }
                }
                if config.show_rose && t > PEEK {
                    // The head's ink, 116 units to each side of its center.
                    let raccoon = scene.raccoon(t);
                    let reach = 116. * raccoon.k;
                    let x = raccoon.at[0];
                    assert!(
                        x - reach > -1. && x + reach < width + 1.,
                        "{what}: {raccoon:?} at {t}"
                    );
                }
            }
            // The relation and its key, wider than the name itself.
            assert!(scene.start - 4. * scene.z > 0. && scene.end <= width - 19.9);
            assert!(scene.line + 5. * scene.z < scene.height + 0.1 || !config.show_text_logo);
        }
    }
}
