//! Three disks drop into a database; the raccoon pops its lid off, throws the
//! name out of it and stays inside: `design/database-intro/02-el-cilindro.html`.

use super::*;
use name::{Letter, Pose};
use pen::place;

/// Seconds until the name rests.
pub(super) const DURATION: f32 = 3.4;

/// When each disk lands, the knocks from inside, and the raccoon's beats: it
/// peeks, pops up wearing the lid, slides home, tosses the lid and catches it
/// as a ring.
const LAND: [f32; 3] = [0.24, 0.45, 0.66];
const KNOCK: [f32; 2] = [0.8, 0.93];
const PEEK: f32 = 1.02;
const POP: f32 = 1.34;
const SLIDE: f32 = 1.46;
const TOSS: f32 = 2.52;
const RING: f32 = 2.98;
/// By when the ring's jolt is over.
const CALM: f32 = RING + 0.25;
/// When the cursor comes out, and how long it flies.
const CURSOR: f32 = 2.47;
const CURSOR_FLIGHT: f32 = 0.33;

// In units of the stack, 200 tall, with x = 0 in its middle.
/// The mouth's radii, and a disk's height and the gap under it.
const RX: f32 = 91.;
const RY: f32 = 20.;
const THICK: f32 = 22.;
const GAP: f32 = 4.5;
/// The bottom of the lowest disk, and the line it all stands on.
const BASE: f32 = 177.;
const FOOT: f32 = 197.;
/// The size of the head, and how high it rests.
const HEAD: f32 = 0.655;
const REST: f32 = 66.;
/// From the rim's outer edge to its inner one.
const INNER: f32 = 0.88;

/// The layout box in px for a pane `width` px wide.
pub(super) fn size(config: BannerConfig, width: f32) -> (f32, f32) {
    let lockup = Lockup::new(config, width);
    (lockup.width, lockup.height)
}

/// What a blow leaves `d` seconds later: a swing that fades.
fn shake(d: f32, fade: f32, speed: f32) -> f32 {
    if d < 0. {
        0.
    } else {
        (-d * fade).exp() * (d * speed).cos()
    }
}

/// The "O" pushes the cylinder home, "sdySQL" follows in rhythm and
/// "Management" in a burst.
fn launch(i: usize) -> f32 {
    match i {
        0 => 1.48,
        1..7 => 1.54 + i as f32 * 0.07,
        _ => 2.01 + (i - 7) as f32 * 0.045,
    }
}

/// Longer the farther they go: all fly about as fast.
fn flight_time(i: usize) -> f32 {
    match i {
        0 => 0.3,
        1..7 => 0.24 + i as f32 * 0.018,
        _ => 0.17 + (i - 7) as f32 * 0.017,
    }
}

fn tiers() -> [Hsla; 3] {
    let ink = Ink::night();
    [ink.osdy, ink.code, ink.cyan]
}

struct Stage {
    config: BannerConfig,
    lockup: Lockup,
    width: f32,
    /// Px per unit of the stack.
    u: f32,
}

/// Where the cylinder is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stand {
    x: f32,
    zoom: f32,
    turn: f32,
    squash: f32,
}

/// The top of each disk, its height, and how much the knocks part them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stack {
    tops: [f32; 3],
    heights: [f32; 3],
    open: f32,
}

/// The raccoon, in units of the stack.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Raccoon {
    x: f32,
    y: f32,
    turn: f32,
    squash: f32,
    /// 0..1 of its lean to throw.
    aim: f32,
}

/// The third disk: shut, a hat, then the ring around the raccoon.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lid {
    x: f32,
    y: f32,
    turn: f32,
    /// Its somersault; 0 lying flat.
    roll: f32,
    zoom: f32,
    /// 0 a lid, 1 a ring.
    hole: f32,
    /// 0..1 of its toss.
    p: f32,
}

/// A piece on its way out of the mouth.
#[derive(Clone, Copy, Debug)]
struct Flight {
    at: f32,
    lasts: f32,
    from: [f32; 2],
    to: [f32; 2],
    hop: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Leg {
    p: f32,
    at: [f32; 2],
    zoom: f32,
    turn: f32,
}

impl Flight {
    fn leg(&self, t: f32) -> Leg {
        let p = seg(t, self.at, self.at + self.lasts);
        let [x, y] = [0, 1].map(|i| lerp(self.from[i], self.to[i], p));
        Leg {
            p,
            at: [x, y - self.hop * 4. * p * (1. - p)],
            zoom: lerp(0.24, 1., p.powf(1.7)),
            turn: -TAU * (1. - p).powf(1.5),
        }
    }

    fn lands(&self) -> f32 {
        self.at + self.lasts
    }
}

impl Stage {
    fn new(config: BannerConfig, width: f32) -> Self {
        let lockup = Lockup::new(config, width);
        Self {
            u: lockup.height / 200.,
            config,
            lockup,
            width,
        }
    }

    /// The letters that come out of it.
    fn launches(&self) -> std::ops::Range<usize> {
        if self.config.show_text_logo {
            0..17
        } else {
            0..0
        }
    }

    fn stand(&self, t: f32) -> Stand {
        let p = seg(t, SLIDE, SLIDE + 0.3);
        let q = smooth(p);
        let kick: f32 = self
            .launches()
            .skip(1)
            .map(|i| shake(t - launch(i), 26., 40.) * if i < 7 { 0.045 } else { 0.022 })
            .sum();
        let crouch = if t < POP {
            0.1 * seg(t, POP - 0.1, POP)
        } else {
            0.
        };
        let jolt = 0.07 * shake(t - RING, 15., 30.) * (1. - seg(t, CALM, DURATION));
        let mut stand = Stand {
            x: self.width / 2.,
            zoom: lerp(1.14, 1., q),
            turn: 0.,
            squash: kick + 0.09 * shake(t - POP, 16., 30.) + crouch + jolt,
        };
        if !self.config.show_rose {
            // Nobody lives in it: it leaves once it's empty.
            stand.zoom *= 1. - smooth(seg(t, TOSS, RING));
        } else if self.config.show_text_logo {
            // The first throw kicks it home, where it brakes.
            let d = (t - SLIDE - 0.3).max(0.);
            stand.x = lerp(stand.x, self.lockup.badge_at[0], q)
                - 7. * self.u * (-d * 11.).exp() * (d * 26.).sin();
            stand.turn = 0.11 * (TAU * p).sin() * (1. - p * 0.3)
                - 0.035 * (-d * 10.).exp() * (d * 24.).sin();
        }
        stand
    }

    /// From units of the stack to scene px.
    fn matrix(&self, stand: Stand) -> TransformationMatrix {
        let k = stand.zoom * self.u;
        moved([stand.x, FOOT * self.u])
            .rotate(Radians(stand.turn))
            .scale(gpui_kit::size(
                k * (1. + stand.squash * 0.5),
                k * (1. - stand.squash),
            ))
            .compose(moved([0., -FOOT]))
    }

    fn raccoon(&self, t: f32, idle: f32) -> Raccoon {
        let up = bounce(seg(t, PEEK, PEEK + 0.16));
        let pop = seg(t, POP, POP + 0.3);
        let aim = if self.config.show_text_logo {
            smooth(seg(t, POP + 0.06, SLIDE + 0.06))
                * (1. - smooth(seg(t, TOSS - 0.12, TOSS + 0.06)))
        } else {
            0.
        };
        let duck = smooth(seg(t, TOSS, TOSS + 0.14));
        let rise = bounce(seg(t, RING + 0.03, DURATION));
        let mut y = if t < POP {
            lerp(176., 120., up) + 9. * smooth(seg(t, POP - 0.12, POP))
        } else {
            lerp(129., 97., bounce(pop)) - 9. * (PI * pop).sin() * (1. - pop)
        };
        let nod: f32 = self
            .launches()
            .map(|i| shake(t - launch(i), 22., 38.) * if i < 7 { 5. } else { 2.5 })
            .sum();
        y += nod + 13. * duck * (1. - rise) - 9. * (PI * seg(t, TOSS - 0.02, TOSS + 0.14)).sin();
        let shiver = 0.05
            * (t * 34.).sin()
            * seg(t, TOSS - 0.16, TOSS - 0.1)
            * (1. - seg(t, TOSS - 0.03, TOSS));
        Raccoon {
            x: -13. * aim,
            y: lerp(y, REST, rise) + 8. * HEAD * (TAU * idle / 5.).sin(),
            turn: -0.13 * aim + shiver,
            squash: 0.16 * shake(t - RING - 0.03, 12., 26.) * (1. - rise),
            aim,
        }
    }

    fn lid(&self, t: f32, stack: &Stack) -> Lid {
        let seat = stack.tops[2] + stack.heights[2] / 2.;
        let flat = Lid {
            x: 0.,
            y: seat,
            turn: 0.,
            roll: 0.,
            zoom: 1.,
            hole: 0.,
            p: 0.,
        };
        if t < PEEK {
            let side = if t < 0.87 { 1. } else { -1. };
            return Lid {
                turn: stack.open * 0.03 * side,
                ..flat
            };
        }
        if t >= RING {
            return Lid { hole: 1., ..flat };
        }
        let head = self.raccoon(t, 0.);
        let lift = bounce(seg(t, PEEK, PEEK + 0.16));
        let pop = seg(t, POP, POP + 0.26);
        let hat = lerp(-40., -71., bounce(pop)) - 13. * (PI * pop).sin() * (1. - pop);
        let worn = Lid {
            x: head.x + head.turn.sin() * 71.,
            y: if t < POP {
                lerp(seat, head.y - 40., lift)
            } else {
                head.y + hat
            },
            turn: head.turn + 0.03 * lift + 0.1 * head.aim,
            ..flat
        };
        if t < TOSS {
            return worn;
        }
        let p = seg(t, TOSS, RING);
        let from = self.raccoon(TOSS, 0.).y - 71.;
        Lid {
            x: lerp(worn.x, 0., ease_out(p)),
            y: lerp(from, seat, p * p * 0.9 + p * 0.1) - 112. * p * (1. - p) * 1.6,
            turn: lerp(worn.turn, 0., ease_out(p)),
            roll: TAU * smooth(seg(p, 0.02, 0.74)),
            zoom: 1. - 0.34 * (PI * seg(p, 0., 0.8)).sin(),
            hole: smooth(seg(p, 0.25, 0.5)),
            p,
        }
    }

    fn flight(&self, at: f32, lasts: f32, to: [f32; 2], hop: f32) -> Flight {
        // It leaves from the cylinder as it was, whatever its squash.
        let stand = Stand {
            squash: 0.,
            ..self.stand(at)
        };
        Flight {
            at,
            lasts,
            from: place(self.matrix(stand), 44., 120.),
            to,
            hop: hop * self.u,
        }
    }

    /// High arcs for the first line, low ones for "Management".
    fn letter_flight(&self, i: usize) -> Flight {
        let letter = &self.lockup.letters[i];
        let hop = match i {
            0 => 96.,
            1..7 => 80. + i as f32 * 4.,
            _ => 10. + (i % 2) as f32 * 15.,
        };
        let to = [letter.mid, letter.base - 60. * letter.scale];
        self.flight(launch(i), flight_time(i), to, hop)
    }

    fn cursor_flight(&self) -> Flight {
        let [x, y, w, h] = self.lockup.cursor;
        self.flight(CURSOR, CURSOR_FLIGHT, [x + w / 2., y + h / 2.], 16.)
    }
}

/// Each blow squeezes the disks under it.
fn stack(t: f32) -> Stack {
    let knocks: f32 = KNOCK
        .iter()
        .map(|at| (-(t - at - 0.03).abs() * 24.).exp())
        .sum();
    let open = knocks * (1. - seg(t, PEEK, PEEK + 0.05));
    let mut y = BASE;
    let mut stack = Stack {
        tops: [0.; 3],
        heights: [THICK; 3],
        open,
    };
    for i in 0..3 {
        let height = &mut stack.heights[i];
        for (j, land) in LAND.iter().enumerate().skip(i) {
            let give = if j == i { 0.4 } else { 0.2 };
            *height *= 1. - give * shake(t - land, 13., 30.);
        }
        if i < 2 {
            *height *= 1. - 0.16 * shake(t - RING, 13., 30.) * (1. - seg(t, CALM, DURATION));
        }
        y -= *height;
        stack.tops[i] = y;
        y -= GAP + open * (i + 1) as f32 * 2.6;
    }
    stack
}

/// How far an ellipse's edge is from its axis at `x`.
fn arch(x: f32, [rx, ry]: [f32; 2]) -> f32 {
    ry * (1. - (x / rx).powi(2)).max(0.).sqrt()
}

/// Draws in units of `m`.
struct Brush<'a, 'b> {
    pen: &'a mut Pen<'b>,
    m: TransformationMatrix,
    /// Px per unit, for strokes and dots.
    k: f32,
    /// With the height of a mouth, only what is in front of it is drawn: the
    /// edge that hides the head, which GPUI can't clip by a curve.
    lip: Option<f32>,
}

impl Brush<'_, '_> {
    fn fill(&mut self, points: &[[f32; 2]], color: Hsla) {
        let points: Vec<_> = points
            .iter()
            .map(|[x, y]| self.m.apply(point(px(*x), px(*y))))
            .collect();
        self.pen.outline(&points, color);
    }

    /// What is between two curves from `a` to `b`.
    fn span(
        &mut self,
        [a, b]: [f32; 2],
        top: impl Fn(f32) -> f32,
        bottom: impl Fn(f32) -> f32,
        color: Hsla,
    ) {
        const STEPS: usize = 32;
        // Closer together at the ends, where an ellipse turns.
        let xs = (0..=STEPS).map(|i| {
            let along = (PI * i as f32 / STEPS as f32).cos();
            (a + b) / 2. - (b - a) / 2. * along
        });
        let edge = |x: f32| match self.lip {
            Some(y) => top(x).max(y + arch(x, [RX * INNER, RY * INNER + 0.7])),
            None => top(x),
        };
        let mut points: Vec<_> = xs.clone().map(|x| [x, edge(x)]).collect();
        if xs.clone().all(|x| edge(x) >= bottom(x)) {
            return;
        }
        points.extend(xs.rev().map(|x| [x, bottom(x).max(edge(x))]));
        self.fill(&points, color);
    }

    fn ellipse(&mut self, y: f32, radii: [f32; 2], color: Hsla) {
        let [rx, _] = radii;
        let edge = |x| arch(x, radii);
        self.span([-rx, rx], |x| y - edge(x), |x| y + edge(x), color);
    }

    /// An outline with an elliptic hole.
    fn holed(&mut self, outer: &[[f32; 2]], y: f32, radii: [f32; 2], color: Hsla) {
        let mut path = PathBuilder::fill();
        for points in [outer, &oval(y, radii, 0., TAU)] {
            let points: Vec<_> = points
                .iter()
                .map(|[x, y]| self.pen.origin + self.m.apply(point(px(*x), px(*y))))
                .collect();
            path.add_polygon(&points, true);
        }
        if let Ok(path) = path.build() {
            self.pen.window.paint_path(path, color);
        }
    }

    fn stroke(&mut self, points: &[[f32; 2]], width: f32, color: Hsla) {
        let points: Vec<_> = points.iter().map(|[x, y]| place(self.m, *x, *y)).collect();
        self.pen.polyline(&points, width * self.k, color);
    }

    fn dot(&mut self, [x, y]: [f32; 2], radius: f32, color: Hsla) {
        self.pen.disc(place(self.m, x, y), radius * self.k, color);
    }

    /// A disk `height` tall around `y`: its edge, lit on one side and in the
    /// shade on the other, and the face that shows. `roll` tips it over; only
    /// its near half with `front`.
    fn plate(&mut self, y: f32, height: f32, color: Hsla, lit: f32, lid: Option<Lid>, front: bool) {
        let (roll, hole) = lid.map_or((0., 0.), |lid| (lid.roll % TAU, lid.hole));
        let tip = (RY / RX).asin() + roll;
        let flat = roll.abs() < 1e-6;
        let ry = if flat { RY } else { RX * tip.sin().abs() };
        let half = height / 2. * if flat { 1. } else { tip.cos() };
        let near = if tip.sin() >= 0. { y - half } else { y + half };
        let (up, down) = (y - half.abs(), y + half.abs());
        let night = night();
        let round = |r: f32| [RX * r, ry * r];
        let curve = |x: f32| arch(x, round(1.));
        let rim = mix(color, white(), 0.25 + 0.6 * lit);
        if near == up {
            for (from, to, shade) in [
                (0., PI, 0.5 + 0.25 * lit),
                (0., 0.62, 0.34 + 0.25 * lit),
                (2.02, 2.62, 0.74 + 0.2 * lit),
            ] {
                let across = [RX * f32::cos(to), RX * f32::cos(from)];
                let color = mix(night, color, shade);
                self.span(across, |x| up + curve(x), |x| down + curve(x), color);
            }
        } else {
            let mut body = oval(up, round(1.), PI, PI);
            body.extend(oval(down, round(1.), 0., PI));
            let color = mix(night, color, 0.42);
            if hole > 0. {
                self.holed(&body, near, round(INNER * hole), color);
            } else {
                self.fill(&body, color);
            }
        }
        if front {
            let inner = |x| near + arch(x, round(INNER));
            self.span([-RX, RX], inner, |x| near + curve(x), rim);
            return;
        }
        if hole > 0. && self.lip.is_none() {
            // Through the hole, the far side's inner edge.
            let round_hole = round(INNER * hole);
            let inside = |x| arch(x, round_hole);
            let far = up + down - near;
            let across = [-round_hole[0], round_hole[0]];
            let color_far = mix(night, color, 0.3);
            if far > near {
                let bottom = |x| (near + inside(x)).min(far - inside(x));
                self.span(across, |x| near - inside(x), bottom, color_far);
            } else {
                let top = |x| (near - inside(x)).max(far + inside(x));
                self.span(across, top, |x| near + inside(x), color_far);
            }
            let whole = |r| oval(near, round(r), 0., TAU);
            self.holed(&whole(1.), near, round(INNER), rim);
            if hole < 1. {
                let color = mix(night, color, 0.56);
                self.holed(&whole(INNER), near, round_hole, color);
            }
            return;
        }
        self.ellipse(near, round(1.), rim);
        if self.lip.is_none() {
            let face = mix(night, color, 0.62 + 0.2 * lit);
            self.ellipse(near, round(INNER), face);
            let groove = mix(color, white(), 0.2).opacity(0.55);
            self.stroke(&oval(near, round(0.4), 0., TAU), 2., groove);
        }
    }

    /// The inside: its far wall, the dark, and the light of the data.
    fn mouth(&mut self, y: f32, color: Hsla, glow: f32) {
        let radii = [RX * INNER, RY * INNER];
        self.ellipse(y, radii, mix(night(), color, 0.34 + 0.3 * glow));
        self.span(
            [-radii[0], radii[0]],
            |x| y + 9. - arch(x, radii),
            |x| y + arch(x, radii),
            mix(night(), Ink::night().amber, 0.5 * glow),
        );
    }

    fn lid(&mut self, lid: Lid, height: f32, lit: f32, front: bool) {
        let m = self
            .m
            .compose(moved([lid.x, lid.y]))
            .rotate(Radians(lid.turn))
            .scale(gpui_kit::size(lid.zoom, lid.zoom));
        Brush {
            pen: &mut *self.pen,
            m,
            k: self.k * lid.zoom,
            lip: self.lip.map(|y| y - lid.y),
        }
        .plate(0., height, tiers()[2], lit, Some(lid), front);
    }
}

/// A glow as wide as the prototype's gradient: brighter in the middle and
/// with a longer tail than one [`Pen::halo`].
fn glow(pen: &mut Pen, center: [f32; 2], radius: f32, color: Hsla, alpha: f32) {
    pen.halo(center, radius * 0.45, color, alpha * 0.33);
    pen.halo(center, radius * 1.3, color, alpha * 0.62);
}

/// Points along an ellipse, from an angle and as far as `sweep`.
fn oval(y: f32, [rx, ry]: [f32; 2], from: f32, sweep: f32) -> Vec<[f32; 2]> {
    let steps = (sweep.abs() / TAU * 56.).ceil();
    (0..=steps as usize)
        .map(|i| {
            let (sin, cos) = (from + sweep * i as f32 / steps).sin_cos();
            [rx * cos, y + ry * sin]
        })
        .collect()
}

/// How lit the cylinder is.
struct Light {
    /// The last throw's flash.
    lit: f32,
    /// What comes out of the mouth and between the disks.
    warm: f32,
    /// The ring's flash as it lands.
    flash: f32,
}

impl Light {
    fn new(stage: &Stage, stack: &Stack, t: f32) -> Self {
        let cursor = stage.config.show_text_logo.then_some(CURSOR);
        let lit = stage
            .launches()
            .map(launch)
            .chain(cursor)
            .filter(|at| t >= *at)
            .map(|at| (-(t - at) * 15.).exp())
            .fold(0., f32::max);
        let awake = 0.55 * seg(t, PEEK, PEEK + 0.1) * (1. - seg(t, TOSS, RING));
        Self {
            lit,
            warm: lit.max(stack.open * 0.8).max(awake),
            flash: if t >= RING {
                (-(t - RING) * 9.).exp() * (1. - seg(t, CALM, DURATION))
            } else {
                0.
            },
        }
    }

    fn lid(&self, stack: &Stack) -> f32 {
        (self.lit * 0.5).max(self.flash).max(stack.open * 0.35)
    }
}

/// The two lower disks over their core, and the third while it falls.
fn paint_stack(brush: &mut Brush, stack: &Stack, light: &Light, t: f32) {
    let Stack {
        tops,
        heights,
        open,
    } = *stack;
    if t >= LAND[1] {
        // The light escapes between the disks through it.
        let without_lid = t < LAND[2] || (PEEK..RING).contains(&t);
        let top = if without_lid { tops[1] } else { tops[2] } + 2.;
        let bottom = tops[0] + 4.;
        let round = [RX * 0.96, RY];
        brush.span(
            [-round[0], round[0]],
            |x| top - arch(x, round),
            |x| bottom + arch(x, round),
            mix(night(), Ink::night().amber, light.warm),
        );
    }
    let lit = (light.lit * 0.7).max(light.flash * 0.6).max(open * 0.35);
    for (i, color) in tiers().into_iter().enumerate() {
        let fall = seg(t, LAND[i] - 0.22, LAND[i]);
        if fall == 0. || (i == 2 && t >= LAND[2]) {
            continue;
        }
        let y = tops[i] + heights[i] / 2.;
        if brush.lip.is_some() {
            brush.plate(y, heights[i], color, lit, None, false);
        } else {
            let side = if i == 1 { -1. } else { 1. };
            let wide = 1. + 0.13 * shake(t - LAND[i], 16., 30.).max(0.);
            let m = brush
                .m
                .compose(moved([0., y - 205. * (1. - fall * fall)]))
                .rotate(Radians(side * 0.13 * (1. - fall)))
                .scale(gpui_kit::size(wide, 1.));
            let k = brush.k;
            let pen = &mut *brush.pen;
            Brush {
                pen,
                m,
                k,
                lip: None,
            }
            .plate(0., heights[i], color, lit, None, false);
        }
        if open > 0.05 && i < 2 {
            let slit = oval(tops[i] - 1., [RX * 0.93, RY], 0.12, PI - 0.24);
            brush.stroke(&slit, 3., Ink::night().amber.opacity(open));
        }
    }
}

/// Beads of light around the edges: in front of every disk, and behind only
/// around the mouth, where the head covers them.
fn paint_beads(brush: &mut Brush, tops: [f32; 3], total: f32, back: bool) {
    /// The disk, where it starts, which way it goes and the seconds of a lap.
    const BEADS: [(usize, f32, f32, f32); 6] = [
        (0, 0.5, 1., 5.2),
        (0, 3.64, 1., 5.2),
        (1, 1.4, -1., 6.4),
        (1, 4.54, -1., 6.4),
        (2, 2.6, 1., 4.4),
        (2, 5.74, 1., 4.4),
    ];
    const STEP: f32 = 0.045;
    let on = seg(total, RING + 0.1, RING + 0.5);
    if on == 0. {
        return;
    }
    let bead = |(i, from, way, lap): (usize, f32, f32, f32)| {
        let angle = from + way * TAU * ((total - RING) / lap).fract();
        let round = if i < 2 { RY + 1.6 } else { RY * 0.94 };
        let at = move |a: f32| [RX * 0.94 * a.cos(), tops[i] + round * a.sin()];
        let seen = move |a: f32| {
            on * if !back {
                let edge = if i == 2 { 0.02 } else { -0.12 };
                ((a.sin() + edge) / 0.16).clamp(0., 1.)
            } else if i == 2 && a.sin() < 0. {
                0.75
            } else {
                0.
            }
        };
        (angle, at, seen)
    };
    let k = brush.k;
    let m = brush.m;
    brush.pen.layer(|pen| {
        for one in BEADS {
            let (angle, at, seen) = bead(one);
            let way = one.2;
            for n in (1..=12).rev() {
                let a = angle - way * n as f32 * STEP;
                let alpha = 0.5 * seen(a) * (1. - n as f32 / 13.);
                if alpha <= 0. {
                    continue;
                }
                let [from, to] = [a, a + way * STEP].map(|a| {
                    let [x, y] = at(a);
                    place(m, x, y)
                });
                let width = 2.6 * (1. - n as f32 / 16.) * k;
                pen.segment(from, to, width, white().opacity(alpha));
            }
        }
    });
    brush.pen.layer(|pen| {
        for one in BEADS {
            let (angle, at, seen) = bead(one);
            let alpha = seen(angle);
            if alpha > 0. {
                let [x, y] = at(angle);
                let at = place(m, x, y);
                glow(pen, at, 13. * k, tiers()[one.0], 0.75 * alpha);
                pen.disc(at, 2.5 * k, white().opacity(alpha));
            }
        }
    });
}

/// The ink a piece leaves behind, and its crumbs.
fn paint_trail(pen: &mut Pen, flight: &Flight, t: f32, color: Hsla, u: f32, seed: usize) {
    pen.layer(|pen| {
        for n in (1..=7).rev() {
            let [a, b] = [n, n - 1].map(|n| flight.leg(t - n as f32 * 0.014));
            if a.p > 0. {
                let e = 1. - n as f32 / 8.;
                let color = color.opacity(0.42 * e * e);
                pen.segment(a.at, b.at, (3. + 13. * e) * u, color);
            }
        }
    });
    let pale = mix(color, ground().flash, 0.5);
    pen.layer(|pen| {
        for n in 1..5 {
            let leg = flight.leg(t - 0.02 - n as f32 * 0.03);
            if leg.p <= 0. || leg.p >= 1. {
                continue;
            }
            let side = (4.6 - n as f32 * 0.7) * u;
            let [x, y] = [0, 1].map(|i| {
                let off = noise(seed, (n + 9 * i) as u32) - 0.5;
                leg.at[i] + off * 20. * u - side / 2.
            });
            let color = pale.opacity(1. - n as f32 / 6.);
            pen.rect([x, y, side, side], px(0.), color);
        }
    });
}

fn paint_flying(pen: &mut Pen, stage: &Stage, i: usize, flight: &Flight, t: f32) {
    let letter = &stage.lockup.letters[i];
    let thin = if i < 7 { 1. } else { 0.72 };
    paint_trail(pen, flight, t, letter.color(), stage.u * thin, i);
    name::letter(pen, letter, flying(letter, flight.leg(t)));
}

fn flying(letter: &Letter, leg: Leg) -> Pose {
    let scale = letter.scale * leg.zoom;
    Pose {
        foot: [
            leg.at[0] - (letter.right - letter.left) * leg.zoom / 2.,
            leg.at[1] + 60. * scale,
        ],
        scale,
        stretch: [1., 1.],
        turn: leg.turn,
        color: mix(letter.color(), ground().flash, 0.55 * (1. - leg.p * 0.6)),
    }
}

/// A letter `d` seconds after it landed: it gives under its weight, still
/// bright, and stands.
fn landed(letter: &Letter, d: f32) -> Pose {
    let give = 0.3 * shake(d, 13., 30.) * (1. - seg(d, 0.35, 0.6));
    Pose {
        stretch: [1. + give * 0.35, 1. - give],
        color: mix(
            letter.color(),
            ground().flash,
            0.6 * (1. - seg(d, 0., 0.22)),
        ),
        ..letter.pose()
    }
}

fn paint_head(
    pen: &mut Pen,
    stage: &Stage,
    flights: &[Flight],
    m: TransformationMatrix,
    now: Moment,
) {
    let Moment { t, idle, .. } = now;
    let head = stage.raccoon(t, idle);
    let wink = now.wink(DURATION + 1.4);
    // It looks around, follows each letter it throws, then the lid.
    let mut look = [0., 0.];
    if t < POP {
        look[0] = 9. * (seg(t, PEEK + 0.1, POP - 0.05) * TAU).sin();
    } else if flights.is_empty() {
        look[0] = 9. * (seg(t, POP + 0.4, TOSS - 0.16) * TAU).sin();
    }
    if let Some(last) = flights.iter().rfind(|flight| t >= flight.at) {
        let follow = seg(t, launch(0), launch(0) + 0.06) * (1. - seg(t, TOSS - 0.1, TOSS));
        let high = (last.leg(t).at[1] - stage.u * 100.) / (60. * stage.u);
        look[0] += 8. * follow;
        look[1] += 5. * high.clamp(-1., 1.) * follow;
    }
    look[1] -= 6. * seg(t, TOSS, TOSS + 0.08) * (1. - seg(t, RING - 0.06, RING + 0.06));
    let lids = if wink > 0. {
        Lids::Wink
    } else if eyes_closed(idle) || (RING..RING + 0.07).contains(&t) {
        Lids::Shut
    } else {
        Lids::Open
    };
    // As `name::head`, inside the cylinder's own turn and squash.
    let body = m
        .compose(moved([head.x, head.y + 92. * HEAD]))
        .scale(gpui_kit::size(
            HEAD * (1. + 0.7 * head.squash),
            HEAD * (1. - head.squash),
        ))
        .compose(moved([0., -92.]))
        .rotate(Radians(head.turn - 0.06 * (PI * wink).sin()))
        .compose(moved([-BADGE_CANVAS / 2.; 2]));
    let rest = BADGE_CANVAS * HEAD * stage.u;
    pen.face(rest, lids, 0., |i| {
        let m = if i == pen::EYES {
            body.compose(moved(look))
        } else {
            body
        };
        Some((m, 1.))
    });
}

/// What the disks and the ring raise as they land.
fn paint_dust(brush: &mut Brush, tops: [f32; 3], t: f32) {
    let blows = [
        (LAND[0], 0, BASE + 6., 1.),
        (LAND[1], 1, tops[0], 1.),
        (LAND[2], 2, tops[1], 1.),
        (RING, 4, tops[1], 0.8),
    ];
    for (at, seed, y, alpha) in blows {
        let p = (t - at) / 0.34;
        if !(0. ..=1.).contains(&p) {
            continue;
        }
        let e = ease_out(p);
        for n in 0..10 {
            let side = if n % 2 == 1 { 1. } else { -1. };
            let h = noise(n, seed);
            let rise = (3. + 30. * noise(n, seed + 5)) * e * (1. - 0.55 * e);
            let at = [side * (RX - 3. + (8. + 44. * h) * e), y + 7. - rise];
            let radius = (5. - 2.4 * h) * (1. - 0.6 * e);
            brush.dot(at, radius, ground().brow.opacity(0.75 * alpha * (1. - p)));
        }
    }
}

/// What the slide leaves behind.
fn paint_slide_dust(pen: &mut Pen, stage: &Stage, t: f32) {
    for n in 0..9 {
        let at = SLIDE + 0.03 + n as f32 * 0.024;
        let e = (t - at) / 0.26;
        if e <= 0. || e >= 1. {
            continue;
        }
        let stand = stage.stand(at);
        let rise = (5. + 12. * noise(n, 3)) * ease_out(e);
        let at = [
            stand.x + (70. * stand.zoom + 12. * e) * stage.u,
            (FOOT - 6. - rise) * stage.u,
        ];
        let radius = (3.6 - 1.5 * noise(n, 4)) * stage.u * (1. - 0.5 * e);
        pen.disc(at, radius, ground().brow.opacity(0.6 * (1. - e)));
    }
}

pub(super) fn paint(pen: &mut Pen, config: BannerConfig, width: f32, now: Moment) {
    let stage = Stage::new(config, width);
    let Moment { t, total, .. } = now;
    let u = stage.u;
    let stand = stage.stand(t);
    let m = stage.matrix(stand);
    let k = stand.zoom * u;
    let stack = stack(t);
    let lid = stage.lid(t, &stack);
    let light = Light::new(&stage, &stack, t);
    let (seated, tossed) = (t >= RING, t >= TOSS);
    let mouth = if seated { stack.tops[2] } else { stack.tops[1] };
    let flights: Vec<_> = stage.launches().map(|i| stage.letter_flight(i)).collect();
    let flying = |emerging: bool| {
        flights.iter().enumerate().filter(move |(i, flight)| {
            let out = flight.at + flight.lasts * if *i == 0 { 0.5 } else { 0.25 };
            t >= flight.at && t < flight.lands() && (t < out) == emerging
        })
    };
    // Without the raccoon it has left by the time the name rests.
    let here = stand.zoom > 0.01;

    if here {
        pen.layer(|pen| {
            let alpha = 0.24 * seg(t, 0.15, 0.5);
            let center = [stand.x, FOOT * u - 97. * k];
            glow(pen, center, 150. * k, Ink::night().osdy, alpha);
        });
        pen.layer(|pen| {
            let mut brush = Brush {
                pen,
                m,
                k,
                lip: None,
            };
            let grow = seg(t, LAND[0] - 0.2, LAND[0]);
            let shade = [RX * (0.6 + 0.46 * grow), RY * (0.7 + 0.4 * grow)];
            brush.ellipse(BASE + 4., shade, night().opacity(0.55 * grow));
            paint_stack(&mut brush, &stack, &light, t);
            if t >= PEEK && !seated {
                brush.mouth(mouth, tiers()[1], light.warm);
            }
            if tossed {
                brush.lid(lid, stack.heights[2], light.lid(&stack), false);
            }
            if seated {
                brush.mouth(mouth, tiers()[2], 0.25 * light.flash);
                paint_beads(&mut brush, stack.tops, total, true);
            }
        });
        if t >= PEEK && !seated && light.warm > 0.02 {
            let [_, edge] = place(m, 0., mouth);
            pen.above(edge, |pen| {
                pen.layer(|pen| {
                    let center = place(m, 0., mouth - 6.);
                    glow(pen, center, 95. * k, Ink::night().amber, 0.5 * light.warm);
                });
            });
        }
    }
    for (i, flight) in flying(true) {
        paint_flying(pen, &stage, i, flight, t);
    }
    if here {
        if t >= PEEK && config.show_rose {
            // Cut where the disks are, which then cover what is under the lip.
            let [_, edge] = place(m, 0., BASE);
            pen.above(edge, |pen| paint_head(pen, &stage, &flights, m, now));
            pen.layer(|pen| {
                let mut brush = Brush {
                    pen,
                    m,
                    k,
                    lip: Some(mouth),
                };
                paint_stack(&mut brush, &stack, &light, t);
                if seated {
                    brush.lid(lid, stack.heights[2], light.lid(&stack), false);
                }
            });
        }
        pen.layer(|pen| {
            let mut brush = Brush {
                pen,
                m,
                k,
                lip: None,
            };
            let overhead = tossed && !seated && lid.p > 0.74;
            if (t >= LAND[2] && !tossed) || overhead {
                brush.lid(lid, stack.heights[2], light.lid(&stack), overhead);
            }
            if seated {
                paint_beads(&mut brush, stack.tops, total, false);
            }
        });
        pen.layer(|pen| {
            let mut brush = Brush {
                pen,
                m,
                k,
                lip: None,
            };
            paint_dust(&mut brush, stack.tops, t);
            if config.show_rose && config.show_text_logo {
                paint_slide_dust(brush.pen, &stage, t);
            }
        });
    }

    // Those that landed, then those in the air, over everything.
    for (i, (letter, flight)) in stage.lockup.letters.iter().zip(&flights).enumerate() {
        let d = t - flight.lands();
        if d < 0. {
            continue;
        }
        name::letter(pen, letter, landed(letter, d));
        if d >= 0.22 || i >= 7 {
            continue;
        }
        let e = ease_out(d / 0.22);
        pen.layer(|pen| {
            for n in 0..6 {
                let side = if n % 2 == 1 { 1. } else { -1. };
                let half = (letter.right - letter.left) / 2.;
                let at = [
                    letter.mid + side * (half + (3. + 11. * noise(n, i as u32)) * e * u),
                    letter.base - (1. + 7. * noise(i, n as u32) * e) * u,
                ];
                let color = letter.color().opacity(0.7 * (1. - d / 0.22));
                pen.disc(at, 2. * u * (1. - 0.5 * e), color);
            }
        });
    }
    for (i, flight) in flying(false) {
        paint_flying(pen, &stage, i, flight, t);
    }
    if config.show_text_logo && t >= CURSOR {
        paint_cursor(pen, &stage, now);
    }
}

/// The last one out: it turns once in the air and stays breathing.
fn paint_cursor(pen: &mut Pen, stage: &Stage, now: Moment) {
    let flight = stage.cursor_flight();
    let leg = flight.leg(now.t);
    let [_, _, w, h] = stage.lockup.cursor;
    let alpha = now.pulse(DURATION);
    if leg.p < 1. {
        paint_trail(pen, &flight, now.t, ground().amber, stage.u * 0.7, 31);
    }
    let [wide, tall] = cursor_stretch(now.t - flight.lands());
    let bar = [-w / 2. * wide, -h * tall, w * wide, h * tall];
    pen.layer(|pen| {
        glow(
            pen,
            leg.at,
            w * 0.9,
            Ink::night().amber,
            0.3 * alpha * leg.zoom,
        );
        let color = ground().amber.opacity(alpha);
        let [x, foot] = [leg.at[0], leg.at[1] + h / 2.];
        if leg.p >= 1. {
            pen.rect([x + bar[0], foot + bar[1], bar[2], bar[3]], px(0.), color);
            return;
        }
        let m = moved([x, foot])
            .rotate(Radians(leg.turn))
            .scale(gpui_kit::size(leg.zoom, leg.zoom));
        let [x, y, w, h] = bar;
        let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
        pen.polygon(&corners.map(|[x, y]| place(m, x, y)), color);
    });
}

/// How the cursor gives `d` seconds after landing.
fn cursor_stretch(d: f32) -> [f32; 2] {
    let give = 0.5 * shake(d, 13., 30.) * (1. - seg(d, 0.3, 0.55));
    [1. + give * 0.5, 1. - give]
}

#[cfg(test)]
mod tests {
    use super::super::{BannerConfig, Moment, name::Lockup};
    use super::{
        CALM, CURSOR, DURATION, FOOT, GAP, KNOCK, LAND, PEEK, POP, REST, RING, RX, SLIDE, Stage,
        THICK, TOSS, cursor_stretch, flight_time, flying, landed, launch, place, stack,
    };

    const BOTH: BannerConfig = BannerConfig {
        show_rose: true,
        show_text_logo: true,
    };
    const RACCOON: BannerConfig = BannerConfig {
        show_rose: true,
        show_text_logo: false,
    };
    const NAME: BannerConfig = BannerConfig {
        show_rose: false,
        show_text_logo: true,
    };
    const WIDTHS: [f32; 4] = [320., 360., 700., 1268.];

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn each_disk_lands_squeezed_and_the_stack_settles() {
        for (i, land) in LAND.into_iter().enumerate() {
            let hit = stack(land + 1e-3);
            assert!(hit.heights[i] < 0.65 * THICK, "disk {i} gives");
            assert!(hit.heights[..i].iter().all(|height| *height < THICK));
        }
        let apart = |stack: super::Stack| stack.tops[0] - stack.tops[1] - stack.heights[1];
        for knock in KNOCK {
            assert!(apart(stack(knock + 0.03)) > GAP + 2., "a knock parts them");
        }
        let rest = stack(DURATION);
        assert!(rest.heights.into_iter().all(|height| near(height, THICK)));
        assert!(near(apart(rest), GAP));
    }

    #[test]
    fn the_raccoon_peeks_pops_up_ducks_from_the_ring_and_rests() {
        for config in [BOTH, RACCOON] {
            let stage = Stage::new(config, 1268.);
            let y = |t| stage.raccoon(t, 0.).y;
            // Its tallest ink is 96 canvas units above its center.
            assert!(y(PEEK) - 96. * super::HEAD > stack(PEEK).tops[2]);
            assert!(y(POP) < y(PEEK) - 40.);
            assert!(y(SLIDE) < y(POP) - 20.);
            assert!(y(RING) > y(TOSS - 0.2), "it ducks as the ring falls");
            let rest = stage.raccoon(DURATION, 0.);
            assert!(near(rest.y, REST));
            assert!(
                [rest.x, rest.turn, rest.squash]
                    .into_iter()
                    .all(|v| near(v, 0.))
            );
        }
    }

    #[test]
    fn the_lid_shuts_is_worn_and_comes_back_as_a_ring_without_a_jump() {
        let stage = Stage::new(BOTH, 1268.);
        let lid = |t: f32| stage.lid(t, &stack(t));
        let seat = |t: f32| stack(t).tops[2] + stack(t).heights[2] / 2.;
        assert_eq!(lid(PEEK - 0.1).y, seat(PEEK - 0.1));
        let worn = lid(2.);
        assert!(near(worn.y - stage.raccoon(2., 0.).y, -71.));
        assert_eq!((worn.hole, worn.roll), (0., 0.));
        for at in [PEEK, POP, TOSS] {
            let (before, after) = (lid(at - 1e-4), lid(at));
            assert!((before.y - after.y).abs() < 0.5, "at {at}");
            assert!((before.x - after.x).abs() < 0.1, "at {at}");
        }
        // Its blow only then squeezes what it falls on.
        assert!((lid(RING - 1e-4).y - seat(RING - 1e-4)).abs() < 0.5);
        assert!(lid(TOSS + 0.2).y < worn.y, "it goes up first");
        let ring = lid(DURATION);
        assert_eq!((ring.y, ring.hole, ring.turn), (seat(DURATION), 1., 0.));
    }

    #[test]
    fn letters_leave_the_mouth_in_order_and_land_before_the_ring() {
        for width in WIDTHS {
            for config in [BOTH, NAME] {
                let stage = Stage::new(config, width);
                for (i, letter) in stage.lockup.letters.iter().enumerate() {
                    let flight = stage.letter_flight(i);
                    assert!(i == 0 || launch(i) > launch(i - 1));
                    assert!(launch(i) > SLIDE && flight.lands() < RING);
                    let out = flight.leg(launch(i));
                    let mouth = stage.stand(launch(i));
                    assert!((out.at[0] - mouth.x).abs() < RX * mouth.zoom * stage.u);
                    assert!(out.at[1] < FOOT * stage.u && out.zoom < 0.25);
                    let home = flying(letter, flight.leg(flight.lands() + 1e-3));
                    assert!(near(home.foot[0], letter.left) && near(home.foot[1], letter.base));
                    assert!(near(home.scale, letter.scale) && near(home.turn, 0.));
                }
            }
        }
    }

    #[test]
    fn it_ends_as_the_lockup_with_the_raccoon_at_home() {
        for width in WIDTHS {
            for config in [BOTH, NAME] {
                let stage = Stage::new(config, width);
                assert_eq!(stage.lockup, Lockup::new(config, width));
                for (i, letter) in stage.lockup.letters.iter().enumerate() {
                    let since = DURATION - launch(i) - flight_time(i);
                    let (end, rest) = (landed(letter, since), letter.pose());
                    assert_eq!((end.foot, end.scale), (rest.foot, rest.scale));
                    assert!(near(end.stretch[0], 1.) && near(end.stretch[1], 1.));
                    assert!(near(end.color.l, rest.color.l) && end.turn == 0.);
                }
                let [x, y, w, h] = stage.lockup.cursor;
                let leg = stage.cursor_flight().leg(DURATION);
                assert!(near(leg.at[0], x + w / 2.) && near(leg.at[1], y + h / 2.));
                assert_eq!(
                    cursor_stretch(DURATION - CURSOR - super::CURSOR_FLIGHT),
                    [1., 1.]
                );
            }
            for config in [BOTH, RACCOON] {
                let stage = Stage::new(config, width);
                let stand = stage.stand(DURATION);
                assert!(near(stand.x, stage.lockup.badge_at[0]));
                assert!(near(stand.zoom, 1.) && near(stand.turn, 0.) && near(stand.squash, 0.));
            }
        }
        assert_eq!(Stage::new(NAME, 700.).stand(RING).zoom, 0., "it has left");
    }

    #[test]
    fn nothing_leaves_the_panel_nor_reaches_the_list() {
        for width in WIDTHS {
            let below = if width < 736. { 24. } else { 40. };
            for config in [BOTH, NAME, RACCOON] {
                let stage = Stage::new(config, width);
                for frame in 0..=340 {
                    let t = frame as f32 / 100.;
                    let m = stage.matrix(stage.stand(t));
                    // The widest it gets: the disks, and the dust of a blow.
                    let blown = |at: &f32| (*at..=at + 0.34).contains(&t);
                    let reach = match LAND.iter().chain([&RING]).rfind(|at| blown(at)) {
                        Some(at) => RX + 52. * super::ease_out((t - at) / 0.34),
                        None => RX,
                    };
                    for x in [-reach, reach] {
                        for y in [0., FOOT + 4.] {
                            let [x, y] = place(m, x, y);
                            assert!((0. ..=width).contains(&x), "{config:?} {width} {t}: {x}");
                            assert!(y <= stage.lockup.height + below, "{width} {t}: {y}");
                        }
                    }
                    if !config.show_text_logo {
                        continue;
                    }
                    for i in 0..17 {
                        let letter = &stage.lockup.letters[i];
                        let leg = stage.letter_flight(i).leg(t);
                        let wide = (letter.right - letter.left).max(letter.bottom - letter.top);
                        let half = wide * leg.zoom / 2.;
                        assert!(leg.at[0] - half >= 0. && leg.at[0] + half <= width);
                        assert!(leg.at[1] + half <= stage.lockup.height + below);
                    }
                }
            }
        }
    }

    #[test]
    fn the_rest_starts_where_the_opening_ends() {
        let close = |a: Moment, b: Moment| (a.bob() - b.bob()).abs() < 0.2;
        let end = Moment::new(DURATION, DURATION, false);
        let next = Moment::new(DURATION, DURATION + 0.01, false);
        assert!(close(end, next));
        assert!((end.pulse(DURATION) - next.pulse(DURATION)).abs() < 0.01);
        let stage = Stage::new(BOTH, 1268.);
        let last = stage.raccoon(DURATION - 0.01, 0.);
        let first = stage.raccoon(next.t, next.idle);
        assert!((last.y - first.y).abs() < 0.5 && (last.squash - first.squash).abs() < 0.01);
        let (a, b) = (stack(DURATION - 0.01), stack(DURATION));
        assert!(CALM < DURATION && (a.tops[2] - b.tops[2]).abs() < 0.1);
    }
}
