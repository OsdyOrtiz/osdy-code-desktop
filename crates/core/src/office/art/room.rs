use super::Sprite;
use super::pixels::{Iso, Point, dk, lt, mix, rgb, rgba};
use crate::office::world::{OFFICE_SIZE, WALL_HEIGHT};
use crate::office::{Rgb, Theme};

pub(super) struct Colors {
    floor: [Rgb; 3],
    seam: Rgb,
    wall_left: Rgb,
    wall_right: Rgb,
    pub trim: Rgb,
    edge: Rgb,
    sky: [Rgb; 3],
    pub wood: Rgb,
    /// Darker wood, for cabinets and shelves.
    pub cabinet: Rgb,
    pub sofa: Rgb,
    pub accent: Rgb,
    pub glow: Rgb,
    light: [u8; 4],
}

impl Colors {
    pub fn for_theme(theme: Theme) -> Self {
        const DAY: Colors = Colors {
            floor: [rgb(0xd8a468), rgb(0xcf9a5e), rgb(0xe0ae74)],
            seam: rgb(0xb47e48),
            wall_left: rgb(0xf0dcc0),
            wall_right: rgb(0xdcc0a4),
            trim: rgb(0xa86a44),
            edge: rgb(0x8a5438),
            sky: [rgb(0x7cc8f0), rgb(0xa8def4), rgb(0xd8f2f4)],
            wood: rgb(0xb87444),
            cabinet: rgb(0x8c5840),
            sofa: rgb(0x3a8a8c),
            accent: rgb(0xf0b040),
            glow: rgb(0x7ce0f0),
            light: [255, 240, 180, 51],
        };
        match theme {
            Theme::Day => DAY,
            Theme::Night => Self {
                floor: [rgb(0x3c3c68), rgb(0x38385f), rgb(0x424270)],
                seam: rgb(0x2c2c50),
                wall_left: rgb(0x54508c),
                wall_right: rgb(0x423e74),
                trim: rgb(0x2a2850),
                edge: rgb(0x24224a),
                sky: [rgb(0x1c2050), rgb(0x38306c), rgb(0x7c4884)],
                wood: rgb(0x8a5a70),
                cabinet: rgb(0x5c4468),
                sofa: rgb(0xa8447c),
                accent: rgb(0x48c8d0),
                glow: rgb(0x58f0e0),
                light: [110, 220, 240, 26],
            },
            Theme::Forest => Self {
                floor: [rgb(0x8a9c80), rgb(0x84967a), rgb(0x92a488)],
                seam: rgb(0x6c7e68),
                wall_left: rgb(0xe8e4cc),
                wall_right: rgb(0xccc8ae),
                trim: rgb(0x5c6c50),
                edge: rgb(0x4a5a48),
                sky: [rgb(0xf0a878), rgb(0xf4c890), rgb(0xf8e4b4)],
                wood: rgb(0xc89860),
                cabinet: rgb(0x7c6248),
                sofa: rgb(0xc86848),
                accent: rgb(0xf0d070),
                glow: rgb(0xa0f0b0),
                light: [255, 220, 150, 51],
            },
            Theme::Sea => Self {
                floor: [rgb(0xa8c4cc), rgb(0x9cbac4), rgb(0xb8d0d4)],
                seam: rgb(0x88a8b4),
                wall_left: rgb(0xe4eef0),
                wall_right: rgb(0xc4d8e0),
                trim: rgb(0x4a7088),
                edge: rgb(0x385870),
                wood: rgb(0xd0a070),
                cabinet: rgb(0x5c7888),
                sofa: rgb(0xe08850),
                ..DAY
            },
            Theme::Cherry => Self {
                floor: [rgb(0xc89098), rgb(0xc0868e), rgb(0xd09ca4)],
                seam: rgb(0xa87078),
                wall_left: rgb(0xfae4e0),
                wall_right: rgb(0xe4c4c8),
                trim: rgb(0x8c4c60),
                edge: rgb(0x6c3c50),
                sky: [rgb(0xc8a8e0), rgb(0xf0c0d8), rgb(0xfce0dc)],
                wood: rgb(0xa86858),
                cabinet: rgb(0x7c4c5c),
                sofa: rgb(0x6878b8),
                ..DAY
            },
        }
    }

    pub fn rug(&self, accent: Rgb) -> Rgb {
        mix(accent, self.edge, 0.35)
    }
}

pub(super) fn draw(theme: Theme, accent: Rgb) -> Sprite {
    let (width, depth) = OFFICE_SIZE;
    let mut i = Iso(Sprite::blank(
        (width + depth) * 16 + 20,
        (width + depth) * 8 + WALL_HEIGHT + 24,
        ((depth * 16 + 10) as i32, (WALL_HEIGHT + 8) as i32),
    ));
    let colors = Colors::for_theme(theme);
    floor(&mut i, width, depth, &colors, theme);
    let h = f64::from(WALL_HEIGHT);
    walls(&mut i, (f64::from(width), f64::from(depth)), h, &colors);
    for x in [3.4, 5.9] {
        window(
            |span, z, c| i.left(span, 0.0, z, c),
            x,
            h,
            &colors,
            theme == Theme::Night,
        );
        let light = [
            i.point(x, 0.3, 0.0),
            i.point(x + 1.8, 0.3, 0.0),
            i.point(x + 2.6, 2.6, 0.0),
            i.point(x + 0.8, 2.6, 0.0),
        ];
        i.0.polygon(&light, colors.light);
    }
    let y = 4.0;
    window(
        |span, z, c| i.right(span, 0.0, z, c),
        y,
        h,
        &colors,
        theme == Theme::Night,
    );
    let light = [
        i.point(0.3, y, 0.0),
        i.point(0.3, y + 1.8, 0.0),
        i.point(2.6, y + 2.6, 0.0),
        i.point(2.6, y + 0.8, 0.0),
    ];
    i.0.polygon(&light, colors.light);
    picture(
        |span, z, c| i.left(span, 0.0, z, c),
        1.6,
        h,
        colors.trim,
        accent,
    );
    picture(
        |span, z, c| i.right(span, 0.0, z, c),
        2.4,
        h,
        colors.trim,
        colors.rug(accent),
    );
    i.0
}

pub(super) fn floor(i: &mut Iso, width: u32, depth: u32, c: &Colors, theme: Theme) {
    let tile = matches!(theme, Theme::Day | Theme::Sea);
    let (w, d) = (f64::from(width), f64::from(depth));
    i.left((0.0, w), d, (-9.0, 0.0), c.edge);
    i.right((0.0, d), w, (-9.0, 0.0), dk(c.edge, 0.3));
    for x in 0..width {
        for y in 0..depth {
            let at = (f64::from(x), f64::from(y));
            if tile {
                let color = if (x + y) % 2 == 1 {
                    c.floor[0]
                } else {
                    c.floor[2]
                };
                i.flat(at, (1.0, 1.0), 0.0, color);
            } else {
                for k in 0..4 {
                    let color = c.floor[((x * 5 + y * 3 + k * 7 + (x * y) % 3) % 3) as usize];
                    i.flat((at.0, at.1 + f64::from(k) / 4.0), (1.0, 0.25), 0.0, color);
                }
            }
        }
    }
    if !tile {
        for y in 0..depth {
            for k in [0, 2] {
                let row = f64::from(y) + f64::from(k) / 4.0;
                let a = i.point(0.0, row, 0.0);
                let b = i.point(w, row, 0.0);
                i.0.line(a, b, c.seam);
                for x in ((y * 3 + k * 2) % 4..width).step_by(4) {
                    let a = i.point(f64::from(x), row, 0.0);
                    let b = i.point(f64::from(x), f64::from(y) + f64::from(k + 2) / 4.0, 0.0);
                    i.0.line(a, b, c.seam);
                }
            }
        }
    }
}

fn walls(i: &mut Iso, (w, d): Point, h: f64, c: &Colors) {
    back_wall(i, w, h, c);
    side_wall(i, d, h, c);
    let a = i.point(0.0, 0.0, 0.0);
    let b = i.point(0.0, 0.0, h);
    i.0.line(a, b, dk(c.wall_right, 0.25));
    let a = i.point(-0.2, -0.2, h);
    let left = [a, i.point(w, -0.2, h), i.point(w, 0.0, h), b];
    let right = [a, b, i.point(0.0, d, h), i.point(-0.2, d, h)];
    i.0.polygon(&left, rgba(c.trim));
    i.0.polygon(&right, rgba(lt(c.trim, 0.15)));
    i.right((-0.2, 0.0), w, (0.0, h), dk(c.trim, 0.3));
    i.left((-0.2, 0.0), d, (0.0, h), c.trim);
}

/// The face of a wall along `y = 0`.
fn back_wall(i: &mut Iso, w: f64, h: f64, c: &Colors) {
    let panelling = h * 0.36;
    let line = (panelling, panelling + 1.0);
    i.left((0.0, w), 0.0, (0.0, h), c.wall_left);
    i.left((0.0, w), 0.0, (0.0, 5.0), c.trim);
    i.left((0.0, w), 0.0, line, dk(c.wall_left, 0.12));
    i.left((0.0, w), 0.0, (5.0, panelling), dk(c.wall_left, 0.06));
}

/// The face of a wall along `x = 0`.
pub(super) fn side_wall(i: &mut Iso, d: f64, h: f64, c: &Colors) {
    let panelling = h * 0.36;
    let line = (panelling, panelling + 1.0);
    i.right((0.0, d), 0.0, (0.0, h), c.wall_right);
    i.right((0.0, d), 0.0, (0.0, 5.0), dk(c.trim, 0.2));
    i.right((0.0, d), 0.0, line, dk(c.wall_right, 0.12));
    i.right((0.0, d), 0.0, (5.0, panelling), dk(c.wall_right, 0.06));
}

fn window(mut put: impl FnMut(Point, Point, Rgb), a: f64, h: f64, c: &Colors, night: bool) {
    let b = a + 1.8;
    let (low, high) = (h * 0.42, h * 0.88);
    put((a - 0.06, b + 0.06), (low - 2.0, high + 2.0), c.trim);
    let band = (high - low) / 3.0;
    for k in 0..3 {
        let row = k as f64;
        put(
            (a, b),
            (low + band * row, low + band * (row + 1.0)),
            c.sky[2 - k],
        );
    }
    let silhouette = dk(c.sky[1], if night { 0.5 } else { 0.28 });
    for (k, q) in [0.1, 0.35, 0.55, 0.75].into_iter().enumerate() {
        let x = a + (b - a) * q;
        put(
            (x, b.min(x + 0.28)),
            (low, low + 4.0 + ((k * 5) % 9) as f64),
            silhouette,
        );
    }
    if night {
        for (k, q) in [0.15, 0.3, 0.5, 0.8].into_iter().enumerate() {
            let x = a + (b - a) * q;
            let offset = (k % 3) as f64;
            put(
                (x, x + 0.05),
                (low + 4.0 + offset, low + 5.0 + offset),
                rgb(0xffd880),
            );
        }
    }
    let mid = (a + b) / 2.0;
    put((mid - 0.03, mid + 0.03), (low, high), c.trim);
    put((a - 0.1, b + 0.1), (low - 4.0, low - 2.0), lt(c.trim, 0.3));
}

fn picture(mut put: impl FnMut(Point, Point, Rgb), a: f64, h: f64, frame: Rgb, c: Rgb) {
    put((a, a + 0.9), (h * 0.45, h * 0.82), frame);
    put((a + 0.08, a + 0.82), (h * 0.49, h * 0.78), c);
    put((a + 0.2, a + 0.5), (h * 0.52, h * 0.66), lt(c, 0.5));
    put((a + 0.45, a + 0.7), (h * 0.52, h * 0.72), dk(c, 0.3));
}
