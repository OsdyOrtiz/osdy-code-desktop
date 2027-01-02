//! The cursor types `SELECT nombre FROM osdy;`, the raccoon lands on that
//! line and it opens into a table, which the cursor reads letter by letter.
//! Then the table goes, and letters, raccoon and cursor settle as the name.
//! Approved prototype: `design/database-intro/01-la-consulta.html`.

use super::*;
use name::{Head, Letter, Pose, Word};
use pen::place;

/// Seconds until the name rests.
pub(super) const DURATION: f32 = 3.25;

/// The raccoon hits the line, and the cursor dashes back over it.
const HIT: f32 = 1.;
const DASH: f32 = 0.24;
/// The line opens into the table.
const OPEN: f32 = 1.2;
/// The cursor reads, one cell after another.
const SCAN: f32 = 1.46;
const STEP: f32 = 0.058;
/// The raccoon leaps, and lands in the badge's place.
const LEAP: f32 = 2.3;
const LAND: f32 = 2.82;
/// The cursor leaves for the end of the name, and gets there.
const LAST: f32 = 2.76;
const SETTLED: f32 = 3.08;

const QUERY: &str = "SELECT nombre FROM osdy;";
/// When each of its characters is typed: uneven, slower before a word.
const KEYS: [f32; 24] = [
    0.1246, 0.1433, 0.1713, 0.194, 0.2071, 0.2213, 0.2473, 0.3041, 0.3248, 0.3499, 0.372, 0.3912,
    0.4242, 0.4545, 0.5048, 0.529, 0.5561, 0.57, 0.5951, 0.6591, 0.6911, 0.7192, 0.7498, 0.78,
];
const CELLS: usize = 10;

/// The layout box in px for a pane `width` px wide.
pub(super) fn size(config: BannerConfig, width: f32) -> (f32, f32) {
    let lockup = Lockup::new(config, width);
    (lockup.width, lockup.height)
}

/// Fast at first, a bit too far, and back.
fn back(p: f32) -> f32 {
    1. + 2.1 * (p - 1.).powi(3) + 1.1 * (p - 1.).powi(2)
}

/// The editor's line, which becomes the table, at one moment. In scene px,
/// before it tilts.
struct Sheet {
    lockup: Lockup,
    config: BannerConfig,
    width: f32,
    /// Px per unit of its own drawing, 660 units wide.
    u: f32,
    left: f32,
    right: f32,
    /// Where the cells start, past the line numbers, and their width.
    cells: f32,
    cell: f32,
    /// Where the query starts, and the width of a character.
    text: f32,
    advance: f32,
    top: f32,
    mid: f32,
    bottom: f32,
    /// In radians, around its middle.
    tilt: f32,
}

impl Sheet {
    fn new(config: BannerConfig, width: f32, t: f32) -> Self {
        let lockup = Lockup::new(config, width);
        let u = (lockup.scale / 0.44).min((width - 16.) / 660.).max(0.);
        let left = width / 2. - 330. * u;
        let open = bounce(seg(t, OPEN, OPEN + 0.38));
        let d = t - HIT;
        let hit = if d > 0. { (-d * 11.).exp() } else { 0. };
        let y = |units: f32| lockup.height / 2. + units * u;
        Self {
            config,
            width,
            u,
            left,
            right: left + 660. * u,
            cells: left + 50. * u,
            cell: 61. * u,
            text: left + 68. * u,
            advance: 21.7 * u,
            top: y(lerp(-17., -35., open) + 15. * hit * (d * 24.).cos()),
            mid: y(lerp(11., 30., open) + 5. * hit),
            bottom: y(lerp(39., 95., open) + 5. * hit),
            // Only the raccoon's weight, on its end, can tilt it.
            tilt: if d > 0. && config.show_rose {
                0.05 * (-d * 9.).exp() * (d * 27.).sin()
            } else {
                0.
            },
            lockup,
        }
    }

    /// `units` below the middle of the name.
    fn y(&self, units: f32) -> f32 {
        self.lockup.height / 2. + units * self.u
    }

    /// How much lower the tilt leaves what lies at `x`.
    fn drop(&self, x: f32) -> f32 {
        self.tilt * (x - self.width / 2.)
    }

    /// The end of the query, where the raccoon lands.
    fn perch(&self) -> f32 {
        self.text + 24.3 * self.advance
    }

    /// When the raccoon flies over `x`, on its way home: the letter there
    /// leaves. Without it they still go one by one, until the first.
    fn passing(&self, x: f32) -> f32 {
        let from = self.perch();
        let to = if self.config.show_rose {
            self.lockup.badge_at[0]
        } else {
            self.lockup.letters[0].left
        };
        let f = ((from - x) / (from - to)).clamp(0., 1.);
        LEAP + (LAND - LEAP) * (1. - (1. - f).powf(1. / 2.4))
    }

    /// The middle of cell `n`.
    fn cell_mid(&self, n: f32) -> f32 {
        self.cells + (n + 0.5) * self.cell
    }
}

/// How much of the table is left.
fn table(t: f32) -> f32 {
    1. - smooth(seg(t, LEAP, LEAP + 0.32))
}

/// The ink of what stays when the table goes: it crosses from the night to the
/// panel as the table fades.
fn crossing(t: f32) -> Ink {
    Ink::night().toward(ground(), 1. - table(t))
}

#[derive(Clone, Copy, Debug)]
struct Cursor {
    /// Its center.
    at: [f32; 2],
    length: f32,
    thick: f32,
    turn: f32,
    /// How much it glows.
    hot: f32,
}

fn cursor(sheet: &Sheet, t: f32) -> Cursor {
    let Sheet {
        u,
        top,
        mid,
        bottom,
        cells,
        ..
    } = *sheet;
    let [x, y, w, h] = sheet.lockup.cursor;
    let home = [x + w / 2., y + h / 2.];
    let (center, tall) = ((top + bottom) / 2., bottom - top);
    if t < HIT {
        let typed = KEYS.iter().take_while(|key| t >= **key).count();
        return Cursor {
            at: [
                sheet.text + (typed as f32 + 0.5) * sheet.advance,
                mid + 17. * u,
            ],
            length: 19. * u,
            thick: 5. * u,
            turn: 0.,
            hot: 0.,
        };
    }
    if t < SCAN {
        // It dashes back along the line, then stands up to read.
        let p = seg(t, HIT, HIT + DASH).powf(1.6);
        let up = smooth(seg(t, HIT + DASH - 0.02, SCAN - 0.03));
        let x = lerp(sheet.text + 24.5 * sheet.advance, cells, p);
        let line = mid + 17. * u * (1. - seg(p, 0., 0.15));
        return Cursor {
            at: [x, lerp(line, center, up) + sheet.drop(x) * (1. - up)],
            length: lerp(19. * u + 120. * u * (PI * p).sin(), tall, up),
            thick: 5. * u,
            turn: PI / 2. * up,
            hot: 0.75,
        };
    }
    let wait = smooth(seg(t, LEAP - 0.04, LEAP + 0.2));
    let p = seg(t, LAST, SETTLED);
    let go = smooth(p);
    let x = (cells + (t - SCAN) / STEP * sheet.cell).min(sheet.right);
    let d = t - SETTLED;
    let squash = if d > 0. {
        0.5 * (-d * 26.).exp() * (d * 40.).sin()
    } else {
        0.
    };
    Cursor {
        at: [
            lerp(x, home[0], go),
            lerp(lerp(center, sheet.y(40.), wait), home[1], go)
                - 64. * u * p * (1. - p) * (1. - 0.35 * p),
        ],
        length: lerp(lerp(tall, w, wait), w, go) * (1. + squash * 0.4),
        thick: lerp(5. * u, h, go) * (1. - squash),
        turn: lerp(PI / 2., -PI, go),
        hot: 0.75 * (1. - wait),
    }
}

/// The raccoon at one moment, without its idle.
#[derive(Clone, Copy, Debug)]
struct Body {
    at: [f32; 2],
    /// Px per badge-canvas unit.
    scale: f32,
    turn: f32,
    squash: f32,
}

/// It falls on the end of the line, rides the table as it opens and leaps
/// home.
fn raccoon(sheet: &Sheet, t: f32) -> Body {
    /// From the center of its canvas down to its chin.
    const CHIN: f32 = 92.;
    let u = sheet.u;
    let (home, rest) = (sheet.lockup.badge_at, sheet.lockup.badge_scale);
    let scale = 0.4 * u;
    let x = sheet.perch();
    if t < HIT {
        let p = seg(t, KEYS[23], HIT);
        let y = lerp(sheet.y(-290.), sheet.y(-17.) - CHIN * scale, p.powf(1.7));
        return Body {
            at: [x, y],
            scale,
            turn: 0.1 * (1. - p),
            squash: -0.16,
        };
    }
    if t < LEAP {
        let (d, e) = (t - HIT, t - OPEN - 0.25);
        let hop = seg(t, OPEN + 0.03, OPEN + 0.25);
        let crouch = smooth(seg(t, LEAP - 0.17, LEAP - 0.03));
        let landed = if e > 0. {
            0.14 * (-e * 15.).exp() * (e * 24.).cos()
        } else {
            0.
        };
        return Body {
            at: [
                x,
                sheet.top - CHIN * scale + sheet.drop(x) - 36. * u * hop * (1. - hop),
            ],
            scale,
            turn: 0.06 * (PI * hop).sin() + 0.05 * crouch,
            squash: 0.36 * (-d * 13.).exp() * (d * 22.).cos() + landed + 0.24 * crouch,
        };
    }
    if t < LAND {
        let p = seg(t, LEAP, LAND);
        let fly = (PI * seg(p, 0., 0.75)).sin();
        let fall = seg(p, 0.55, 1.).powi(2);
        return Body {
            at: [
                lerp(x, home[0], 1. - (1. - p).powf(2.4)),
                lerp(sheet.y(-35.) - CHIN * scale, home[1], fall) - 13. * u * fly,
            ],
            scale: lerp(scale, rest, fall) - 0.085 * u * fly,
            turn: lerp(0.05, -TAU, smooth(seg(p, 0., 0.85))),
            squash: lerp(0.1, -0.08, seg(p, 0., 0.2)),
        };
    }
    let d = t - LAND;
    Body {
        at: home,
        scale: rest,
        turn: 0.,
        squash: 0.2 * (-d * 12.).exp() * (d * 23.).cos() * (1. - seg(t, DURATION - 0.15, DURATION)),
    }
}

/// A letter, from the moment the cursor reads its cell: it's stamped there,
/// and slides into place once the raccoon flies over.
fn letter(sheet: &Sheet, letter: &Letter, t: f32) -> Option<Pose> {
    let u = sheet.u;
    let below = letter.word == Word::Management;
    let n = (letter.index + if letter.word == Word::Sql { 5 } else { 0 }) as f32;
    let d = t - SCAN - (n + 0.5) * STEP;
    if d < 0. {
        return None;
    }
    let ink = crossing(t);
    let pop = 1. + 0.38 * (1. - bounce(seg(d, 0., 0.3)));
    let leaves = sheet.passing(letter.mid) + 0.01;
    let p = seg(t, leaves, leaves + 0.4);
    let across = if p > 0. { back(p) } else { 0. };
    let up = if p > 0.25 { back(seg(p, 0.25, 1.)) } else { 0. };
    let cell = sheet.cell_mid(n);
    let scale = lerp(if below { 0.245 } else { 0.3 } * u, letter.scale, across);
    let wide = (letter.right - letter.left) / letter.scale * scale;
    let line = sheet.y(if below { 75. } else { 13. });
    let side = if letter.mid < cell { -1. } else { 1. };
    Some(Pose {
        foot: [
            lerp(cell, letter.mid, across) - wide / 2.,
            lerp(line, letter.base, up) + (pop - 1.) * if below { 17. } else { 22. } * u,
        ],
        scale,
        stretch: [pop, pop],
        turn: 0.1 * (PI * p).sin() * side,
        color: mix(letter.word.color(ink), ink.flash, 1. - seg(d, 0.02, 0.26)),
    })
}

/// Where the glow that crosses the resting name is, and how strong, 0..1.
fn sweep(lockup: &Lockup, idle: f32) -> Option<(f32, f32)> {
    let p = (idle % 5. - 2.4) / 1.1;
    let past = 90. * lockup.scale;
    let (from, to) = (
        lockup.letters[0].left - past,
        lockup.letters[6].right + past,
    );
    (p > 0. && p < 1.).then(|| (lerp(from, to, p), (PI * p).sin()))
}

pub(super) fn paint(pen: &mut Pen, config: BannerConfig, width: f32, now: Moment) {
    let sheet = Sheet::new(config, width, now.t);
    // What the screen leaves around the box. The raccoon falls in from above
    // it, and the glows would spill over the list and the panel's edges.
    let rem = f32::from(pen.window.rem_size());
    let (above, below) = if width < 46. * rem {
        (2. * rem, 1.5 * rem)
    } else {
        (3.5 * rem, 2.5 * rem)
    };
    let bounds = Bounds::new(
        pen.origin - point(px(0.), px(above)),
        gpui_kit::size(px(width), px(sheet.lockup.height + above + below)),
    );
    let origin = pen.origin;
    let cx = &mut *pen.cx;
    pen.window
        .with_content_mask(Some(ContentMask { bounds }), |window| {
            paint_scene(&mut Pen { window, cx, origin }, &sheet, now)
        });
}

fn paint_scene(pen: &mut Pen, sheet: &Sheet, now: Moment) {
    let Moment { t, idle, .. } = now;
    let BannerConfig {
        show_rose,
        show_text_logo,
    } = sheet.config;
    let bar = cursor(sheet, t);
    if table(t) > 0. {
        paint_sheet(pen, sheet, bar, t);
    }
    if show_text_logo {
        let lockup = &sheet.lockup;
        let glow = sweep(lockup, idle);
        if let Some((x, strength)) = glow {
            pen.layer(|pen| {
                for y in [0.32, 0.77] {
                    let at = [x, lockup.height * y];
                    pen.halo(at, 150. * lockup.scale, Ink::night().osdy, 0.12 * strength);
                }
            });
        }
        for one in &lockup.letters {
            let Some(mut pose) = letter(sheet, one, t) else {
                continue;
            };
            if let Some((x, _)) = glow {
                let away = (one.mid - x) / (70. * lockup.scale);
                pose.color = mix(pose.color, crossing(t).flash, 0.45 * (-away * away).exp());
            }
            name::letter(pen, one, pose);
        }
    }
    // Without a name to end, the cursor leaves with the table.
    let shown = if show_text_logo { 1. } else { table(t) };
    if shown > 0. {
        paint_cursor(pen, sheet, bar, t, shown, now.pulse(DURATION));
    }
    if !show_rose || t <= KEYS[23] {
        return;
    }
    let body = raccoon(sheet, t);
    let [x, y] = body.at;
    let u = sheet.u;
    // The dust of the blow.
    let d = t - HIT;
    if d > 0. && d < 0.34 {
        let e = ease_out(d / 0.34);
        let color = ground().brow.opacity(0.75 * (1. - d / 0.34));
        pen.layer(|pen| {
            for j in 0..10 {
                let side = if j < 5 { -1. } else { 1. };
                let (r, high) = (noise(j, 7), 4. + 16. * noise(j, 8));
                let at = [
                    x + side * (30. + (14. + 30. * r) * e) * u,
                    sheet.top - (3. + high * (e * 2.4).sin()) * u,
                ];
                pen.disc(at, (2.2 + 1.8 * r) * u * (1. - 0.6 * e), color);
            }
        });
    }
    // Its eyes follow the cursor, until both are home.
    let follow = (1. - smooth(seg(t, SETTLED - 0.02, DURATION))) * shown;
    let toward = |to: f32, from: f32| ((to - from) / (70. * u)).clamp(-1., 1.) * follow;
    let ouch = (HIT..HIT + 0.1).contains(&t) || (LAND..LAND + 0.07).contains(&t);
    let idling = sheet.lockup.head(now);
    name::head(
        pen,
        Head {
            at: [x, y + now.bob() * body.scale],
            scale: body.scale,
            // Small on the table, as big as the badge from the leap on.
            rest: if t < LEAP { body.scale } else { idling.rest },
            turn: body.turn + idling.turn,
            squash: body.squash,
            look: [9. * toward(bar.at[0], x), 6. * toward(bar.at[1], y)],
            lids: if ouch { Lids::Shut } else { idling.lids },
        },
    );
}

/// A filled rectangle under `m`.
fn slab(pen: &mut Pen, m: TransformationMatrix, [x, y, w, h]: [f32; 4], color: Hsla) {
    if w > 0. && h > 0. && color.a > 0. {
        let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
        pen.polygon(&corners.map(|[x, y]| place(m, x, y)), color);
    }
}

/// The editor's line with the query, then the table it opens into.
fn paint_sheet(pen: &mut Pen, sheet: &Sheet, bar: Cursor, t: f32) {
    let Sheet {
        width,
        u,
        left,
        right,
        cells,
        cell,
        top,
        mid,
        bottom,
        ..
    } = *sheet;
    let left_over = table(t);
    let gone = 1. - left_over;
    let center = width / 2.;
    // It grows a little as it goes, within the panel.
    let m = moved([center, mid])
        .rotate(Radians(sheet.tilt))
        .scale(gpui_kit::size(
            1. + (width / (right - left) - 1.).min(0.05) * gone,
            1. + 0.1 * gone,
        ))
        .compose(moved([-center, -mid]));
    let (night, muted) = (night(), night::muted());
    let Ink {
        osdy,
        code,
        brow,
        flash,
        ..
    } = Ink::night();

    pen.layer(|pen| {
        let reach = (width * 0.5).min(430. * u);
        let alpha = 0.2 * left_over * seg(t, 0., 0.2);
        wide_halo(pen, [center, (top + bottom) / 2.], reach, osdy, alpha);
    });
    pen.layer(|pen| {
        let wide = (right - left) * lerp(0.14, 1., ease_out(seg(t, 0., 0.16)));
        let edge = rounded([left, top, wide, bottom - top], 12. * u).map(|[x, y]| place(m, x, y));
        pen.polygon(&edge, night.opacity(left_over));
        pen.polyline(&edge, 1.4 * u, code.opacity(0.45 * left_over));
    });
    pen.layer(|pen| {
        let second = seg(t, OPEN + 0.1, OPEN + 0.25);
        let number = |y: f32| m.compose(moved([left + 25. * u, y]));
        let first = number(lerp(mid, (top + mid) / 2., second));
        character(pen, '1', 18. * u, first, muted.opacity(left_over));
        let last = number((mid + bottom) / 2.);
        character(pen, '2', 18. * u, last, muted.opacity(left_over * second));
        for (i, (ch, key)) in QUERY.chars().zip(KEYS).enumerate() {
            // The cursor, as it dashes back, flattens each against the line
            // that will divide the rows.
            let along = (i as f32 + 0.5) / 24.5;
            let d = t - HIT - DASH * (1. - along).powf(0.625);
            let tall = 1. - smooth(seg(d, 0., 0.1));
            if t < key || tall <= 0. {
                continue;
            }
            let born = 1. - seg(t, key, key + 0.12);
            let color = match i {
                0..6 | 13..18 => code,
                23 => muted,
                _ => brow,
            };
            let at = [sheet.text + (i as f32 + 0.5) * sheet.advance, mid + u];
            character(
                pen,
                ch,
                36. * u,
                m.compose(moved(at)).scale(gpui_kit::size(
                    1. + 0.5 * (1. - tall),
                    tall * (1. + 0.18 * born),
                )),
                mix(color, flash, (0.8 * born).max(seg(d, -0.05, 0.))),
            );
        }
    });
    pen.layer(|pen| {
        // The cells just read, still lit.
        for n in 0..CELLS {
            let d = t - SCAN - (n as f32 + 0.5) * STEP;
            if d > 0. && d < 0.3 {
                let last = if n + 1 == CELLS { 2. * u } else { 0. };
                let lit = [cells + n as f32 * cell, top, cell - last, bottom - top];
                let alpha = 0.3 * (1. - d / 0.3).powi(2) * left_over;
                slab(pen, m, lit, code.opacity(alpha));
            }
        }
        // The grid grows from the line in the middle, and goes outwards.
        if t > HIT {
            let hot = 1. - seg(t, OPEN + 0.1, OPEN + 0.4);
            let from = if t < HIT + DASH { bar.at[0] } else { cells };
            let thick = (1.3 + 1.7 * hot) * u;
            let color = code.opacity((0.4 + 0.6 * hot) * left_over);
            let half = (right - from) / 2.;
            let wide = half * left_over;
            for x in [from, right - wide] {
                slab(pen, m, [x, mid - thick / 2., wide, thick], color);
            }
        }
        for n in 0..CELLS {
            let starts = OPEN + 0.02 + n as f32 * 0.016;
            let p = ease_out(seg(t, starts, starts + 0.18));
            if p <= 0. {
                continue;
            }
            let x = cells + n as f32 * cell - 0.65 * u;
            let color = code.opacity(0.4 * left_over);
            for edge in [top, bottom] {
                let (a, b) = (lerp(mid, edge, gone), lerp(mid, edge, p));
                slab(pen, m, [x, a.min(b), 1.3 * u, (b - a).abs()], color);
            }
        }
    });
}

/// The cursor, with its trail while it dashes and while it reads.
fn paint_cursor(pen: &mut Pen, sheet: &Sheet, bar: Cursor, t: f32, shown: f32, pulse: f32) {
    let Sheet {
        width,
        u,
        top,
        bottom,
        ..
    } = *sheet;
    let Cursor {
        at: [x, y],
        length,
        thick,
        turn,
        hot,
    } = bar;
    let (ink, light) = (crossing(t), Ink::night());
    if hot > 0. {
        let trail = mix(light.amber, light.flash, 0.5);
        pen.layer(|pen| {
            if t < SCAN {
                let v = 1. - seg(t, HIT + DASH - 0.04, HIT + DASH + 0.06);
                let gap = 10. * u * (PI * seg(t, HIT, HIT + DASH)).sin();
                for long in [150., 90., 45.] {
                    let far = (long * u).min(sheet.right - 4. * u - x);
                    let kite = [
                        [x - length / 2., y],
                        [x, y - gap],
                        [x + far, y],
                        [x, y + gap],
                    ];
                    pen.polygon(&kite, trail.opacity(0.2 * v));
                }
                return;
            }
            let read = SCAN + CELLS as f32 * STEP;
            let v = 1. - seg(t, read, read + 0.12);
            for j in 0..16 {
                let right = x - j as f32 * 4. * u;
                let wide = (4. * u).min(right - sheet.cells);
                if wide > 0. {
                    let alpha = 0.3 * (1. - j as f32 / 16.).powi(2) * v;
                    let strip = [right - wide, top + 2. * u, wide, bottom - top - 4. * u];
                    pen.rect(strip, px(0.), trail.opacity(alpha));
                }
            }
        });
    }
    pen.layer(|pen| {
        pen.halo(
            [x, y],
            (70. * u).min(width - x),
            light.amber,
            0.4 * hot * shown,
        );
        let color = mix(ink.amber, ink.flash, hot * 0.6).opacity(pulse * shown);
        let bar = [-length / 2., -thick / 2., length, thick];
        if t >= SETTLED {
            pen.rect([x + bar[0], y + bar[1], length, thick], px(0.), color);
        } else {
            slab(pen, moved([x, y]).rotate(Radians(turn)), bar, color);
        }
    });
}

/// [`Pen::halo`], flattened to 0.24 of its height: three blurred pills that
/// add up to it, as GPUI has neither radial gradients nor oval shadows.
fn wide_halo(pen: &mut Pen, [x, y]: [f32; 2], radius: f32, color: Hsla, alpha: f32) {
    /// Half width, half height and blur, in radii, and how much of the color.
    const PILLS: [[f32; 4]; 3] = [
        [0.261, 0.0128, 0.0894, 2.572],
        [0.55, 0.0864, 0.0765, 0.328],
        [0.799, 0.0705, 0.0685, 0.198],
    ];
    if alpha <= 0.003 || radius <= 0. {
        return;
    }
    for [w, h, blur, strength] in PILLS {
        let bounds = Bounds::centered_at(
            pen.origin + point(px(x), px(y)),
            gpui_kit::size(px(2. * w * radius), px(2. * h * radius)),
        );
        let shadow = BoxShadow::new(px(0.), px(0.), color.opacity(alpha * strength))
            .blur_radius(px(blur * radius));
        pen.window
            .paint_drop_shadows(bounds, Corners::all(px(h * radius)), &[shadow]);
    }
}

/// The outline of a rounded rectangle, back to where it starts: halfway
/// along its top, so that the stroke closes on a straight side.
fn rounded([x, y, w, h]: [f32; 4], radius: f32) -> [[f32; 2]; 38] {
    const STEPS: usize = 8;
    let r = radius.min(w / 2.).min(h / 2.);
    std::array::from_fn(|i| {
        if i == 0 || i == 37 {
            return [x + w / 2., y];
        }
        let (corner, step) = ((i - 1) / (STEPS + 1), (i - 1) % (STEPS + 1));
        let (cx, cy) = [
            (x + w - r, y + r),
            (x + w - r, y + h - r),
            (x + r, y + h - r),
            (x + r, y + r),
        ][corner];
        let angle = PI / 2. * (corner as f32 - 1. + step as f32 / STEPS as f32);
        [cx + r * angle.cos(), cy + r * angle.sin()]
    })
}

/// A character of the query. Drawn from outlines because GPUI can't turn or
/// flatten text.
struct Glyph {
    ch: char,
    path: &'static str,
    svg: &'static str,
}

/// The canvas of the glyphs, in units of their font, where its em is and
/// where the middle of a line of text falls.
const GLYPH: [f32; 2] = [1233., 2048.];
const EM: f32 = 2048.;
const LINE_MIDDLE: f32 = 891.;

macro_rules! glyph {
    ($ch:literal, $outline:literal) => {
        Glyph {
            ch: $ch,
            path: concat!("intro/query/", $ch, ".svg"),
            svg: concat!(
                "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 -1600 1233 2048'><path d='",
                $outline,
                "'/></svg>"
            ),
        }
    };
}

/// From DejaVu Sans Mono (Bitstream Vera's license), what the prototype's
/// Menlo also comes from.
#[rustfmt::skip]
const GLYPHS: [Glyph; 21] = [
    glyph!('S', "M1012-1442L1012-1237Q920-1296 827.5-1326Q735-1356 641-1356Q498-1356 415-1289.5Q332-1223 332-1110Q332-1011 386.5-959Q441-907 590-872L696-848Q906-799 1002-694Q1098-589 1098-408Q1098-195 966-83Q834 29 582 29Q477 29 371 6.5Q265-16 158-61L158-276Q273-203 375.5-169Q478-135 582-135Q735-135 820-203.5Q905-272 905-395Q905-507 846.5-566Q788-625 643-657L535-682Q327-729 233-824Q139-919 139-1079Q139-1279 273.5-1399.5Q408-1520 631-1520Q717-1520 812-1500.5Q907-1481 1012-1442z"),
    glyph!('E', "M197-1493L1083-1493L1083-1323L399-1323L399-881L1053-881L1053-711L399-711L399-170L1102-170L1102 0L197 0z"),
    glyph!('L', "M215-1493L418-1493L418-170L1139-170L1139 0L215 0z"),
    glyph!('C', "M1073-53Q996-12 915 8.5Q834 29 743 29Q456 29 297.5-174Q139-377 139-745Q139-1111 298.5-1315.5Q458-1520 743-1520Q834-1520 915-1499.5Q996-1479 1073-1438L1073-1231Q999-1292 914-1324Q829-1356 743-1356Q546-1356 448-1204Q350-1052 350-745Q350-439 448-287Q546-135 743-135Q831-135 915.5-167Q1000-199 1073-260z"),
    glyph!('T', "M47-1493L1186-1493L1186-1323L719-1323L719 0L516 0L516-1323L47-1323z"),
    glyph!('n', "M1051-694L1051 0L866 0L866-694Q866-845 813-916Q760-987 647-987Q518-987 448.5-895.5Q379-804 379-633L379 0L195 0L195-1120L379-1120L379-952Q428-1048 512-1097.5Q596-1147 711-1147Q882-1147 966.5-1034.5Q1051-922 1051-694z"),
    glyph!('o', "M616-991Q476-991 404-882Q332-773 332-559Q332-346 404-236.5Q476-127 616-127Q757-127 829-236.5Q901-346 901-559Q901-773 829-882Q757-991 616-991zM616-1147Q849-1147 972.5-996Q1096-845 1096-559Q1096-272 973-121.5Q850 29 616 29Q383 29 260-121.5Q137-272 137-559Q137-845 260-996Q383-1147 616-1147z"),
    glyph!('m', "M676-1006Q710-1078 762.5-1112.5Q815-1147 889-1147Q1024-1147 1079.5-1042.5Q1135-938 1135-649L1135 0L967 0L967-641Q967-878 940.5-935.5Q914-993 844-993Q764-993 734.5-931.5Q705-870 705-641L705 0L537 0L537-641Q537-881 508.5-937Q480-993 406-993Q333-993 304.5-931.5Q276-870 276-641L276 0L109 0L109-1120L276-1120L276-1024Q309-1084 358.5-1115.5Q408-1147 471-1147Q547-1147 597.5-1112Q648-1077 676-1006z"),
    glyph!('b', "M918-559Q918-773 850-882Q782-991 649-991Q515-991 446-881.5Q377-772 377-559Q377-347 446-237Q515-127 649-127Q782-127 850-236Q918-345 918-559zM377-977Q421-1059 498.5-1103Q576-1147 678-1147Q880-1147 996-991.5Q1112-836 1112-563Q1112-286 995.5-128.5Q879 29 676 29Q576 29 499.5-14.5Q423-58 377-141L377 0L193 0L193-1556L377-1556z"),
    glyph!('r', "M1155-889Q1096-935 1035-956Q974-977 901-977Q729-977 638-869Q547-761 547-557L547 0L362 0L362-1120L547-1120L547-901Q593-1020 688.5-1083.5Q784-1147 915-1147Q983-1147 1042-1130Q1101-1113 1155-1077z"),
    glyph!('e', "M1112-606L1112-516L315-516L315-510Q315-327 410.5-227Q506-127 680-127Q768-127 864-155Q960-183 1069-240L1069-57Q964-14 866.5 7.5Q769 29 678 29Q417 29 270-127.5Q123-284 123-559Q123-827 267-987Q411-1147 651-1147Q865-1147 988.5-1002Q1112-857 1112-606zM928-660Q924-822 851.5-906.5Q779-991 643-991Q510-991 424-903Q338-815 322-659z"),
    glyph!('F', "M233-1493L1112-1493L1112-1323L436-1323L436-883L1049-883L1049-713L436-713L436 0L233 0z"),
    glyph!('R', "M760-705Q838-685 893-629.5Q948-574 1030-408L1233 0L1016 0L838-377Q761-538 699.5-584.5Q638-631 539-631L346-631L346 0L143 0L143-1493L559-1493Q805-1493 936-1382Q1067-1271 1067-1061Q1067-913 986.5-819.5Q906-726 760-705zM346-1327L346-797L567-797Q712-797 783-862Q854-927 854-1061Q854-1190 778.5-1258.5Q703-1327 559-1327z"),
    glyph!('O', "M905-745Q905-1074 837.5-1215Q770-1356 616-1356Q463-1356 395.5-1215Q328-1074 328-745Q328-417 395.5-276Q463-135 616-135Q770-135 837.5-275.5Q905-416 905-745zM1116-745Q1116-355 992.5-163Q869 29 616 29Q363 29 240-162Q117-353 117-745Q117-1136 240.5-1328Q364-1520 616-1520Q869-1520 992.5-1328Q1116-1136 1116-745z"),
    glyph!('M', "M86-1493L356-1493L614-733L874-1493L1145-1493L1145 0L958 0L958-1319L692-532L539-532L272-1319L272 0L86 0z"),
    glyph!('s', "M973-1081L973-901Q894-947 814-970Q734-993 651-993Q526-993 464.5-952.5Q403-912 403-829Q403-754 449-717Q495-680 678-645L752-631Q889-605 959.5-527Q1030-449 1030-324Q1030-158 912-64.5Q794 29 584 29Q501 29 410 11.5Q319-6 213-41L213-231Q316-178 410-151.5Q504-125 588-125Q710-125 777-174.5Q844-224 844-313Q844-441 599-490L591-492L522-506Q363-537 290-610.5Q217-684 217-811Q217-972 326-1059.5Q435-1147 637-1147Q727-1147 810-1130.5Q893-1114 973-1081z"),
    glyph!('d', "M858-977L858-1556L1042-1556L1042 0L858 0L858-141Q812-58 735.5-14.5Q659 29 559 29Q356 29 239.5-128.5Q123-286 123-563Q123-836 240-991.5Q357-1147 559-1147Q660-1147 737-1103.5Q814-1060 858-977zM317-559Q317-345 385-236Q453-127 586-127Q719-127 788.5-237Q858-347 858-559Q858-772 788.5-881.5Q719-991 586-991Q453-991 385-882Q317-773 317-559z"),
    glyph!('y', "M858-360Q812-243 741-52Q642 212 608 270Q562 348 493 387Q424 426 332 426L184 426L184 272L293 272Q374 272 420 225Q466 178 537-18L104-1120L299-1120L631-244L958-1120L1153-1120z"),
    glyph!(';', "M502-303L754-303L754-96L557 287L403 287L502-96zM489-1063L741-1063L741-760L489-760z"),
    glyph!('1', "M270-170L584-170L584-1311L246-1235L246-1419L582-1493L784-1493L784-170L1094-170L1094 0L270 0z"),
    glyph!('2', "M373-170L1059-170L1059 0L152 0L152-170Q339-367 479-518Q619-669 672-731Q772-853 807-928.5Q842-1004 842-1083Q842-1208 768.5-1279Q695-1350 567-1350Q476-1350 376-1317Q276-1284 164-1217L164-1421Q267-1470 366.5-1495Q466-1520 563-1520Q782-1520 915.5-1403.5Q1049-1287 1049-1098Q1049-1002 1004.5-906Q960-810 860-694Q804-629 697.5-514Q591-399 373-170z"),];

/// `m` takes px from the middle of the character, `side` px tall, to the
/// scene. Like [`Pen::sprite`], it's rasterized once.
fn character(pen: &mut Pen, ch: char, side: f32, m: TransformationMatrix, color: Hsla) {
    let Some(glyph) = GLYPHS.iter().find(|glyph| glyph.ch == ch) else {
        return;
    };
    if color.a <= 0. {
        return;
    }
    let dpr = pen.window.scale_factor();
    let [x, y] = [pen.origin.x, pen.origin.y].map(|v| f32::from(v) * dpr);
    let [ax, ay] = place(m, 0., 0.);
    let w = (side * GLYPH[0] / EM * dpr).round().max(1.);
    let h = (w * GLYPH[1] / GLYPH[0]).ceil();
    let left = (x + ax * dpr - w / 2.).round();
    let top = (y + ay * dpr - h / 2.).round();
    let bounds = Bounds::new(
        point(px(left / dpr), px(top / dpr)),
        gpui_kit::size(px(w / dpr), px(h / dpr)),
    );
    let k = side / EM;
    let transform = moved([x, y])
        .scale(gpui_kit::size(dpr, dpr))
        .compose(m)
        .scale(gpui_kit::size(k * GLYPH[0] / w, k * GLYPH[1] / h))
        .compose(moved([-w / 2. - left, -h * LINE_MIDDLE / GLYPH[1] - top]));
    let svg = Some(glyph.svg.as_bytes());
    let _ = pen
        .window
        .paint_svg(bounds, glyph.path.into(), svg, transform, color, pen.cx);
}

#[cfg(test)]
mod tests {
    use super::super::{BannerConfig, Moment, PI, mix};
    use super::{
        CELLS, DASH, DURATION, GLYPHS, HIT, KEYS, LAND, LAST, LEAP, OPEN, QUERY, SCAN, SETTLED,
        STEP, Sheet, Word, cursor, letter, raccoon, sweep, table,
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
        (a - b).abs() < 0.05
    }

    /// Every 10 ms of the opening.
    fn moments() -> impl Iterator<Item = f32> {
        (0..=(DURATION * 100.) as usize).map(|i| i as f32 / 100.)
    }

    #[test]
    fn the_cursor_types_the_query_one_key_after_another() {
        let sheet = Sheet::new(BOTH, 1268., 0.);
        let mut x = cursor(&sheet, 0.).at[0];
        for (i, key) in KEYS.into_iter().enumerate() {
            assert_eq!(cursor(&sheet, key - 1e-4).at[0], x, "before key {i}");
            let typed = cursor(&sheet, key).at[0];
            assert!(near(typed - x, sheet.advance), "key {i}");
            x = typed;
        }
        for ch in QUERY.chars().filter(|ch| *ch != ' ') {
            assert!(GLYPHS.iter().any(|glyph| glyph.ch == ch), "{ch:?}");
        }
    }

    #[test]
    fn the_raccoon_falls_on_the_line_and_rides_the_table_as_it_opens() {
        for width in WIDTHS {
            let at = |t: f32| {
                let sheet = Sheet::new(BOTH, width, t);
                let body = raccoon(&sheet, t);
                (body.at[1] + 92. * body.scale, sheet)
            };
            let (chin, sheet) = at(KEYS[23]);
            assert!(chin < -32., "it comes from above the screen: {chin}");
            let (chin, line) = at(HIT - 1e-4);
            assert!((chin - line.top).abs() < 0.5, "{chin} on {}", line.top);
            let (chin, table) = at(OPEN + 0.6);
            assert!(near(chin, table.top + table.drop(table.perch())));
            assert!(table.bottom - table.top > 2. * (sheet.bottom - sheet.top));
        }
        let hit = |config| Sheet::new(config, 1268., HIT + 0.05);
        assert!(hit(BOTH).tilt > 0.02);
        assert_eq!(hit(TEXT).tilt, 0., "nothing weighs on it");
    }

    #[test]
    fn letters_are_stamped_as_the_cursor_reads_their_cell() {
        for config in [BOTH, TEXT] {
            let sheet = Sheet::new(config, 1268., 2.);
            for one in &sheet.lockup.letters {
                let n = one.index + if one.word == Word::Sql { 5 } else { 0 };
                let read = SCAN + (n as f32 + 0.5) * STEP;
                assert!(letter(&sheet, one, read - 1e-3).is_none());
                let pose = letter(&sheet, one, read + 1e-3).unwrap();
                assert!(pose.stretch[0] > 1.3, "it lands big");
                let wide = (one.right - one.left) / one.scale * pose.scale;
                let middle = pose.foot[0] + wide / 2.;
                assert!((cursor(&sheet, read).at[0] - middle).abs() < 0.5);
            }
        }
        let read = SCAN + CELLS as f32 * STEP;
        assert!(read < LEAP, "all read before the table goes");
    }

    /// The table is night; what it leaves ends on the panel.
    #[test]
    fn letters_and_cursor_change_ink_as_the_table_fades() {
        use super::{Ink, crossing, ground};
        use crate::shared::themes::{test_catalog, with_test_theme};
        for theme in test_catalog() {
            with_test_theme(&theme, || {
                let (night, panel) = (Ink::night(), ground());
                assert_eq!(night != panel, theme.light, "{}", theme.name);
                assert!(near(crossing(LEAP).osdy.l, night.osdy.l));
                let half = crossing(LEAP + 0.16);
                let middle = mix(night.osdy, panel.osdy, 1. - table(LEAP + 0.16));
                assert_eq!(half.osdy, middle);
                let sheet = Sheet::new(BOTH, 1268., DURATION);
                for one in &sheet.lockup.letters {
                    let (end, rest) = (letter(&sheet, one, DURATION).unwrap(), one.pose());
                    assert!((end.color.l - rest.color.l).abs() < 1e-3);
                }
            });
        }
    }

    #[test]
    fn letters_leave_from_the_last_to_the_first_and_arrive_in_time() {
        for (config, width) in [(BOTH, 1268.), (BOTH, 360.), (TEXT, 1268.), (TEXT, 360.)] {
            let sheet = Sheet::new(config, width, LEAP);
            let (above, below) = sheet.lockup.letters.split_at(7);
            for line in [above, below] {
                let leave = line.iter().map(|one| sheet.passing(one.mid));
                let leave: Vec<_> = leave.collect();
                assert!(leave.is_sorted_by(|a, b| a > b), "{config:?}: {leave:?}");
                assert!(leave.iter().all(|t| (LEAP..LAND).contains(t)));
            }
        }
    }

    #[test]
    fn it_ends_as_the_name_at_rest() {
        for config in [BOTH, LOGO, TEXT] {
            for width in WIDTHS {
                let sheet = Sheet::new(config, width, DURATION);
                let lockup = &sheet.lockup;
                assert_eq!(table(DURATION), 0.);
                let body = raccoon(&sheet, DURATION);
                assert_eq!((body.at, body.scale), (lockup.badge_at, lockup.badge_scale));
                assert_eq!((body.turn, body.squash), (0., 0.));
                for one in &lockup.letters {
                    let (end, rest) = (letter(&sheet, one, DURATION).unwrap(), one.pose());
                    assert!(near(end.foot[0], rest.foot[0]) && near(end.foot[1], rest.foot[1]));
                    assert!(near(end.scale, rest.scale) && near(end.turn, 0.));
                    assert_eq!(end.stretch, rest.stretch);
                }
                let bar = cursor(&sheet, DURATION);
                let [x, y, w, h] = lockup.cursor;
                assert!(near(bar.at[0], x + w / 2.) && near(bar.at[1], y + h / 2.));
                assert!(near(bar.length, w) && near(bar.thick, h));
                assert!(near(bar.turn, -PI) && bar.hot == 0.);
            }
        }
    }

    #[test]
    fn nothing_jumps_between_beats_nor_into_the_rest() {
        let sheet = |t| Sheet::new(BOTH, 1268., t);
        let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1.;
        for t in [HIT + DASH, OPEN, SCAN, LEAP, LAST, LAND, SETTLED, DURATION] {
            let (before, after) = (t - 1e-4, t + 1e-4);
            let (a, b) = (cursor(&sheet(before), before), cursor(&sheet(after), after));
            assert!(close(a.at, b.at), "cursor at {t}: {a:?} {b:?}");
            let (a, b) = (
                raccoon(&sheet(before), before),
                raccoon(&sheet(after), after),
            );
            assert!(close(a.at, b.at), "raccoon at {t}: {a:?} {b:?}");
        }
        let lockup = sheet(DURATION).lockup;
        let glow = |idle| sweep(&lockup, idle);
        assert!(glow(0.).is_none() && glow(2.3).is_none() && glow(3.6).is_none());
        for lap in [0., 5., 50.] {
            let (x, strength) = glow(lap + 2.95).unwrap();
            assert!(x > lockup.letters[0].left && x < lockup.letters[6].right);
            assert!(near(strength, 1.));
        }
        // Reduced motion never gets there.
        assert_eq!(Moment::new(DURATION, 9., true).idle, 0.);
    }

    #[test]
    fn everything_stays_within_the_panel_and_off_the_list() {
        for config in [BOTH, LOGO, TEXT] {
            for width in WIDTHS {
                let below = if width < 736. { 24. } else { 40. };
                for t in moments() {
                    let sheet = Sheet::new(config, width, t);
                    let floor = sheet.lockup.height + below;
                    let inside = |from: f32, to: f32, bottom: f32, what: &str| {
                        assert!(
                            from >= -0.01 && to <= width + 0.01 && bottom <= floor,
                            "{what} at {t}, {config:?} {width}: {from}..{to}, {bottom}"
                        );
                    };
                    if table(t) > 0. {
                        // Where the screen leaves the least room, the last 2 px of
                        // its bounce is cut, as in the prototype.
                        inside(sheet.left, sheet.right, sheet.bottom - 2.5, "sheet");
                    }
                    let bar = cursor(&sheet, t);
                    let (sin, cos) = bar.turn.sin_cos();
                    let [x, y] = bar.at;
                    let half = (bar.length * cos.abs() + bar.thick * sin.abs()) / 2.;
                    let tall = (bar.length * sin.abs() + bar.thick * cos.abs()) / 2.;
                    if config.show_text_logo || table(t) > 0. {
                        inside(x - half, x + half, y + tall, "cursor");
                    }
                    if config.show_rose {
                        let body = raccoon(&sheet, t);
                        let reach = 116. * body.scale * (1. + 0.7 * body.squash);
                        let [x, y] = body.at;
                        inside(x - reach, x + reach, y + reach, "raccoon");
                    }
                    if !config.show_text_logo {
                        continue;
                    }
                    for one in &sheet.lockup.letters {
                        let Some(pose) = letter(&sheet, one, t) else {
                            continue;
                        };
                        let wide = (one.right - one.left) / one.scale * pose.scale;
                        let middle = pose.foot[0] + wide / 2.;
                        let half = wide * pose.stretch[0] / 2.;
                        inside(middle - half, middle + half, pose.foot[1], "letter");
                    }
                }
            }
        }
    }
}
