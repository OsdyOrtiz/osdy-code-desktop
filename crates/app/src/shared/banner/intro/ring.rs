//! The badge's orbit: dust, a thin rail and two comets half a lap apart.

use super::*;

/// A point around the badge, in canvas units from its center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spot {
    pub x: f32,
    pub y: f32,
    /// 1 nearest the viewer, -1 behind the raccoon.
    pub depth: f32,
}

/// The orbit of `brand/orbit.rs` at `angle` radians, opened `far` times.
pub(super) fn spot(angle: f32, far: f32) -> Spot {
    let p = orbit::position(angle / TAU, 0.);
    Spot {
        x: (p.x - 191.5) * far - 0.5,
        y: (p.y - 230.) * far + 38.,
        depth: angle.sin(),
    }
}

impl Spot {
    /// Behind the raccoon the orbit fades out, by `hidden` (0..1): nothing
    /// covers it there, and it must not show through the face.
    pub fn seen(&self, hidden: f32) -> f32 {
        if self.depth >= 0. {
            return 1.;
        }
        let rim = (self.x.hypot(self.y) - 137.) / 16.;
        lerp(1., smooth(rim.clamp(0., 1.)), hidden)
    }

    fn is_front(&self) -> bool {
        self.depth >= 0.
    }
}

pub(super) struct Ring {
    pub center: [f32; 2],
    /// Px per canvas unit.
    pub k: f32,
    /// Stroke and dot scale, 1 at the full-size header.
    pub u: f32,
    /// How much of the far arc hides behind the raccoon.
    pub hidden: f32,
    /// What its dust, rail and comets are painted with.
    pub ink: Ink,
}

impl Ring {
    pub fn at(&self, spot: &Spot) -> [f32; 2] {
        [
            self.center[0] + spot.x * self.k,
            self.center[1] + spot.y * self.k,
        ]
    }

    /// `heat` is how recently a comet passed an angle, `None` before it did.
    pub fn dust(&self, pen: &mut Pen, front: bool, heat: impl Fn(f32) -> Option<f32>) {
        let colors = [self.ink.osdy, self.ink.code];
        for i in 0..120 {
            let angle = i as f32 / 120. * TAU;
            let p = spot(angle, 1. + (noise(i, 21) - 0.5).powi(3) * 0.4);
            if p.is_front() != front {
                continue;
            }
            let Some(hot) = heat(angle) else {
                continue;
            };
            let near = 0.5 + 0.5 * p.depth;
            let side = (0.9 + 1.1 * noise(i, 22) * near + 1.2 * hot) * self.u.max(0.7);
            let alpha = (0.2 + 0.45 * near + 0.35 * hot) * p.seen(self.hidden);
            let [x, y] = self.at(&p);
            let color = mix(colors[i % 2], self.ink.flash, 0.6 * hot).opacity(alpha);
            pen.rect([x - side / 2., y - side / 2., side, side], px(0.), color);
        }
    }

    /// Two arcs, each `sweep` radians on from where `start` puts comet `n`.
    pub fn rail(&self, pen: &mut Pen, front: bool, start: impl Fn(usize) -> f32, sweep: f32) {
        const STEPS: usize = 48;
        let color = self.ink.code;
        let step = sweep / STEPS as f32;
        for n in 0..2 {
            for i in 0..STEPS {
                let angle = start(n) + i as f32 * step;
                let (p, q) = (spot(angle, 1.), spot(angle + step, 1.));
                if p.is_front() != front {
                    continue;
                }
                let alpha = (0.18 + 0.4 * (0.5 + 0.5 * p.depth)) * p.seen(self.hidden);
                let width = 1.2 * self.u.max(0.8);
                pen.segment(self.at(&p), self.at(&q), width, color.opacity(alpha));
            }
        }
    }

    /// Both comets with tails of `length` steps. `path` is comet `n` that
    /// many steps back, `None` before it set out.
    pub fn comets(
        &self,
        pen: &mut Pen,
        front: bool,
        length: usize,
        path: impl Fn(usize, usize) -> Option<Spot>,
        alpha: f32,
        flare: f32,
    ) {
        let of = |ink: Ink| [ink.cyan, ink.code];
        let (colors, glows) = (of(self.ink), of(Ink::night()));
        let seen = |p: &Spot| {
            let seen = p.seen(self.hidden) * alpha;
            (p.is_front() == front && seen > 0.01).then_some(seen)
        };
        pen.layer(|pen| {
            for (n, color) in colors.into_iter().enumerate() {
                let mut from = path(n, 0);
                for i in 1..=length {
                    let (Some(q), Some(p)) = (from, path(n, i)) else {
                        break;
                    };
                    from = Some(p);
                    let Some(seen) = seen(&p) else {
                        continue;
                    };
                    let left = 1. - i as f32 / length as f32;
                    let (a, b) = (self.at(&q), self.at(&p));
                    let glow = color.opacity(0.16 * left * seen);
                    pen.segment(a, b, 13. * left * self.u + 1., glow);
                    let core =
                        mix(color, self.ink.flash, 0.5 * left).opacity(0.9 * left * left * seen);
                    pen.segment(a, b, 4. * left * self.u + 0.4, core);
                }
            }
        });
        pen.layer(|pen| {
            for (n, glow) in glows.into_iter().enumerate() {
                let Some(head) = path(n, 0) else {
                    continue;
                };
                if let Some(seen) = seen(&head) {
                    let side = (0.8 + 0.2 * head.depth) * flare * self.u.max(0.6);
                    let at = self.at(&head);
                    pen.halo(at, 24. * side, glow, 0.8 * seen);
                    pen.disc(at, 3.2 * side, self.ink.flash.opacity(seen));
                }
            }
        });
    }
}
