//! "Osdy SQL" over "Management" with the raccoon on its left: what the three
//! Database openings end as, and how they draw a letter or the head while
//! either moves. From `lockup(W, 'stack')`, `letter()` and `face()` in the
//! prototypes of `design/database-intro/`.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Word {
    Osdy,
    Sql,
    Management,
}

/// Each letter's outline and its ink, in name units: left and right within
/// its word, then top and bottom from the baseline.
const LETTERS: [(Word, &str, [f32; 4]); 17] = [
    (
        Word::Osdy,
        "brand/glyphs/osdy-o.svg",
        [18., 167.2, -142.3, 3.5],
    ),
    (
        Word::Osdy,
        "brand/glyphs/osdy-s.svg",
        [162.7, 258.1, -100.5, 3.5],
    ),
    (
        Word::Osdy,
        "brand/glyphs/osdy-d.svg",
        [259.9, 386.7, -148.2, 2.4],
    ),
    (
        Word::Osdy,
        "brand/glyphs/osdy-y.svg",
        [372.9, 497.1, -97.6, 47.],
    ),
    (
        Word::Sql,
        "brand/glyphs/sql-s.svg",
        [-2.2, 127.2, -143.3, 2.],
    ),
    (
        Word::Sql,
        "brand/glyphs/sql-q.svg",
        [135.6, 282.2, -143.6, 6.3],
    ),
    (
        Word::Sql,
        "brand/glyphs/sql-l.svg",
        [287., 396.1, -141.4, 0.],
    ),
    (
        Word::Management,
        "brand/glyphs/management-cap-m.svg",
        [1.6, 180.2, -141.4, 0.],
    ),
    (
        Word::Management,
        "brand/glyphs/management-a.svg",
        [176., 277.2, -106.7, 1.1],
    ),
    (
        Word::Management,
        "brand/glyphs/management-n.svg",
        [283.3, 393.7, -106.6, 0.],
    ),
    (
        Word::Management,
        "brand/glyphs/management-a.svg",
        [402.3, 503.6, -106.7, 1.1],
    ),
    (
        Word::Management,
        "brand/glyphs/management-g.svg",
        [513.7, 634.2, -106.3, 42.9],
    ),
    (
        Word::Management,
        "brand/glyphs/management-e.svg",
        [640.1, 744., -106.5, 2.1],
    ),
    (
        Word::Management,
        "brand/glyphs/management-m.svg",
        [750.2, 922.4, -106.6, 0.],
    ),
    (
        Word::Management,
        "brand/glyphs/management-e.svg",
        [934.7, 1038.6, -106.5, 2.1],
    ),
    (
        Word::Management,
        "brand/glyphs/management-n.svg",
        [1044.8, 1155.2, -106.6, 0.],
    ),
    (
        Word::Management,
        "brand/glyphs/management-t.svg",
        [1171.9, 1253.3, -137.7, 1.4],
    ),
];

/// The canvas of the "SQL" and "Management" glyphs: their ink starts at
/// `FOOT[0]` and stands on `FOOT[1]`. Those of "Osdy" share the wordmark's,
/// where the baseline is at `OSDY_BASE`.
const CANVAS: [f32; 2] = [184., 194.];
const FOOT: [f32; 2] = [2., 148.];
const OSDY_BASE: f32 = 165.;

/// The most px a name unit takes, in a pane with room to spare.
const LARGEST: f32 = 0.44;
/// The badge is this many units of its own canvas tall here, without the
/// disc's empty edge.
const BADGE_INK: f32 = 250.;
/// The baseline of the first line, in name units.
const BASELINE: f32 = 148.;
/// Where "SQL" starts, from the left of "Osdy".
const SQL_AT: f32 = 524.;
/// Between "Management" and the cursor, and the cursor's width and height,
/// in units of the second line.
const CURSOR_AFTER: f32 = 14.;
const CURSOR_INK: [f32; 2] = [98., 17.4];

/// The name at rest, in scene px: from the pane's left edge and the top of
/// the scene's box. All of it is placed whatever the config; what it hides is
/// left out of the width, and up to whoever draws to leave out of the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lockup {
    /// Px per name unit on the first line.
    pub scale: f32,
    pub width: f32,
    pub height: f32,
    /// The badge's center, and its px per badge-canvas unit.
    pub badge_at: [f32; 2],
    pub badge_scale: f32,
    /// "Osdy", "SQL" and "Management", in that order.
    pub letters: [Letter; 17],
    /// The cursor's left, top, width and height.
    pub cursor: [f32; 4],
}

/// One letter at rest, in scene px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Letter {
    pub word: Word,
    /// Its place in the word.
    pub index: usize,
    /// Its ink. `left` and `base` are its foot.
    pub left: f32,
    pub right: f32,
    pub mid: f32,
    pub top: f32,
    pub bottom: f32,
    pub base: f32,
    /// Px per name unit.
    pub scale: f32,
    path: &'static str,
    /// Its canvas, and its foot there.
    canvas: [f32; 2],
    foot: [f32; 2],
}

/// How a letter is drawn. Its own [`Letter::pose`] leaves it at rest.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pose {
    /// The left end of its ink on the baseline, in scene px.
    pub foot: [f32; 2],
    /// Px per name unit.
    pub scale: f32,
    /// Across from its middle and up from its baseline.
    pub stretch: [f32; 2],
    /// In radians, around its middle.
    pub turn: f32,
    pub color: Hsla,
}

/// How the raccoon's head is drawn.
#[derive(Clone, Copy, Debug)]
pub(super) struct Head {
    /// The center of its canvas, in scene px.
    pub at: [f32; 2],
    /// Px per badge-canvas unit.
    pub scale: f32,
    /// The scale it rests at, which it is rasterized for.
    pub rest: f32,
    /// In radians.
    pub turn: f32,
    /// 0 at rest; above, flat and wide on its chin; below, tall and thin.
    pub squash: f32,
    /// How far the eyes look, in badge-canvas units: 9 at most.
    pub look: [f32; 2],
    pub lids: Lids,
}

impl Lockup {
    pub fn new(config: BannerConfig, width: f32) -> Self {
        let ink = |i: usize| LETTERS[i].2;
        // Both lines are as wide: the second one, smaller, ends in the cursor.
        let block = SQL_AT + ink(6)[1] - ink(4)[0];
        let management = ink(16)[1] - ink(7)[0];
        let small = block / (management + CURSOR_AFTER + CURSOR_INK[0]);
        let second = BASELINE + 66. + 112. * small;
        let tall = second + 20. * small;
        let side = tall * 1.16;
        let before = if config.show_rose && config.show_text_logo {
            side * 1.1
        } else {
            0.
        };
        let units = if config.show_text_logo {
            before + block
        } else {
            side
        };
        let scale = ((width - 40.) / units).clamp(0., LARGEST);
        let height = side * scale;
        let left = (width - units * scale) / 2.;
        let name = [left + before * scale, (height - tall * scale) / 2.];
        let letters = std::array::from_fn(|i| {
            let (word, path, [from, to, top, bottom]) = LETTERS[i];
            let (first, x, line, grow) = match word {
                Word::Osdy => (0, 0., BASELINE, 1.),
                Word::Sql => (4, SQL_AT, BASELINE, 1.),
                Word::Management => (7, 0., second, small),
            };
            let left = name[0] + (x + (from - ink(first)[0]) * grow) * scale;
            let base = name[1] + line * scale;
            let scale = grow * scale;
            let right = left + (to - from) * scale;
            let (canvas, foot) = match word {
                Word::Osdy => (
                    [WORDMARK_CANVAS_WIDTH, WORDMARK_CANVAS_HEIGHT],
                    [from, OSDY_BASE],
                ),
                _ => (CANVAS, FOOT),
            };
            Letter {
                word,
                index: i - first,
                left,
                right,
                mid: (left + right) / 2.,
                top: base + top * scale,
                bottom: base + bottom * scale,
                base,
                scale,
                path,
                canvas,
                foot,
            }
        });
        let [w, h] = CURSOR_INK.map(|side| side * small * scale);
        Self {
            scale,
            width: units * scale,
            height,
            badge_at: [left + height / 2., height / 2.],
            badge_scale: height / BADGE_INK,
            letters,
            cursor: [
                name[0] + (management + CURSOR_AFTER) * small * scale,
                name[1] + (second - 2. - 0.3 * CURSOR_INK[1]) * scale,
                w,
                h,
            ],
        }
    }

    /// The head on its badge, with its bob, its blinks and a wink every 4 s
    /// once the scene is over.
    pub fn head(&self, now: Moment) -> Head {
        let wink = now.wink(now.t + 1.);
        let [x, y] = self.badge_at;
        Head {
            at: [x, y + now.bob() * self.badge_scale],
            scale: self.badge_scale,
            rest: self.badge_scale,
            turn: -0.07 * (PI * wink).sin(),
            squash: 0.,
            look: [0., 0.],
            lids: if wink > 0. {
                Lids::Wink
            } else if eyes_closed(now.idle) {
                Lids::Shut
            } else {
                Lids::Open
            },
        }
    }
}

impl Letter {
    pub fn color(&self) -> Hsla {
        match self.word {
            Word::Osdy => osdy(),
            Word::Sql => code(),
            Word::Management => brow(),
        }
    }

    pub fn pose(&self) -> Pose {
        Pose {
            foot: [self.left, self.base],
            scale: self.scale,
            stretch: [1., 1.],
            turn: 0.,
            color: self.color(),
        }
    }
}

pub(super) fn letter(pen: &mut Pen, letter: &Letter, pose: Pose) {
    /// From the baseline up to a letter's middle, in name units.
    const MIDDLE: f32 = 60.;
    let Pose {
        foot: [x, y],
        scale,
        stretch: [across, up],
        turn,
        color,
    } = pose;
    let half = (letter.right - letter.left) / letter.scale / 2.;
    let m = moved([x + half * scale, y - MIDDLE * scale])
        .rotate(Radians(turn))
        .compose(moved([0., MIDDLE * scale]))
        .scale(size(scale * across, scale * up))
        .compose(moved([-half - letter.foot[0], -letter.foot[1]]));
    let rest = letter.canvas[0] * letter.scale;
    pen.sprite(letter.path, letter.canvas, rest, m, color);
}

/// The head over whatever is behind it, without the badge's disc.
pub(super) fn head(pen: &mut Pen, head: Head) {
    /// From the center of the canvas down to the chin.
    const CHIN: f32 = 92.;
    let Head {
        at: [x, y],
        scale,
        rest,
        turn,
        squash,
        look,
        lids,
    } = head;
    let body = moved([x, y + CHIN * scale])
        .scale(size(scale * (1. + 0.7 * squash), scale * (1. - squash)))
        .compose(moved([0., -CHIN]))
        .rotate(Radians(turn))
        .compose(moved([-BADGE_CANVAS / 2.; 2]));
    let rest = BADGE_CANVAS * rest;
    pen.sprite(
        "brand/badge/head.svg",
        [BADGE_CANVAS; 2],
        rest,
        body,
        night(),
    );
    pen.face(rest, lids, 0., |i| {
        let place = if i == pen::EYES {
            body.compose(moved(look))
        } else {
            body
        };
        Some((place, 1.))
    });
}

/// The finished composition, as every Database opening ends.
pub(super) fn rest(pen: &mut Pen, config: BannerConfig, width: f32, now: Moment) {
    let lockup = Lockup::new(config, width);
    if config.show_rose {
        head(pen, lockup.head(now));
    }
    if config.show_text_logo {
        for one in &lockup.letters {
            letter(pen, one, one.pose());
        }
        let color = amber().opacity(now.pulse(now.t));
        pen.layer(|pen| pen.rect(lockup.cursor, px(0.), color));
    }
}
