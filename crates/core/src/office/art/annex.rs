//! The rooms joined to an office. Whoever uses one is painted over the whole
//! drawing, so nothing here stands in front of their place or their way in,
//! and only low things or empty floor touch the edge shared with the office.

use super::furniture::{chair, noise, plant, sofa};
use super::pixels::{Iso, Point, dk, lt, mix, rgb, rgba};
use super::room::{Colors, floor, side_wall};
use super::{ANNEX_SIZE, Sprite};
use crate::office::world::WALL_HEIGHT;
use crate::office::{Annex, Rgb, Theme};

const SIZE: f64 = ANNEX_SIZE as f64;
const HIGH: f64 = WALL_HEIGHT as f64;
/// The glass between an office and the room on its right is low, so it doesn't
/// reach the desks behind it.
const GLASS: f64 = 13.0;
/// One art pixel, in tiles along a wall.
const PIXEL: f64 = 1.0 / 16.0;

const DARK: Rgb = rgb(0x38344c);
const SCREEN: Rgb = rgb(0x141c34);
const PAPER: Rgb = rgb(0xfbfaf4);
const RED: Rgb = rgb(0xe8584a);
const YELLOW: Rgb = rgb(0xf0c050);
const GREEN: Rgb = rgb(0x5cb860);
const TEAL: Rgb = rgb(0x58f0c8);
const PINK: Rgb = rgb(0xf05878);
const BLUE: Rgb = rgb(0x8ab4f8);

pub(super) fn draw(room: Annex, theme: Theme, accent: Rgb, frame: u8) -> Sprite {
    let mut i = Iso(Sprite::blank(140, 130, (70, 54)));
    let c = Colors::for_theme(theme);
    base(&mut i, room, theme, &c);
    match room {
        Annex::Meeting => meeting(&mut i, &c, accent, frame),
        Annex::Archive => archive(&mut i, &c, frame),
        Annex::Arcade => arcade(&mut i, accent, frame),
        Annex::Lounge => lounge(&mut i, &c, accent, frame),
    }
    i.0.trim()
}

/// The floor and the exposed wall.
fn base(i: &mut Iso, room: Annex, theme: Theme, c: &Colors) {
    floor(i, ANNEX_SIZE, ANNEX_SIZE, c, theme);
    if room == Annex::Arcade {
        carpet(i);
    }
    let threshold = lt(c.trim, 0.3);
    if matches!(room, Annex::Meeting | Annex::Archive) {
        i.flat((0.0, 0.0), (SIZE, 0.1), 0.0, threshold);
        side_wall(i, SIZE, HIGH, c);
        let top = [
            i.point(-0.2, 0.0, HIGH),
            i.point(0.0, 0.0, HIGH),
            i.point(0.0, SIZE, HIGH),
            i.point(-0.2, SIZE, HIGH),
        ];
        i.0.polygon(&top, rgba(lt(c.trim, 0.15)));
        i.left((-0.2, 0.0), SIZE, (0.0, HIGH), c.trim);
    } else {
        i.flat((0.0, 0.0), (0.1, SIZE), 0.0, threshold);
        i.cuboid((0.0, -0.1, 0.0), (SIZE, 0.1, 5.0), c.trim);
        let pane = [
            i.point(0.0, 0.0, GLASS),
            i.point(SIZE, 0.0, GLASS),
            i.point(SIZE, 0.0, 5.0),
            i.point(0.0, 0.0, 5.0),
        ];
        i.0.polygon(&pane, [168, 224, 240, 90]);
        for k in 0..4 {
            let x = f64::from(k) * 1.31;
            i.left((x, x + PIXEL), 0.0, (5.0, GLASS), c.trim);
        }
        for x in [0.35, 1.66, 2.97] {
            let (a, b) = (i.point(x, 0.0, 6.0), i.point(x + 0.3, 0.0, 12.0));
            i.0.line(a, b, rgb(0xe4f6fa));
        }
        i.cuboid((0.0, -0.1, GLASS), (SIZE, 0.1, 1.0), c.trim);
    }
}

fn carpet(i: &mut Iso) {
    i.flat((0.0, 0.0), (SIZE, SIZE), 0.0, rgb(0x3a2c64));
    for k in 0..44 {
        let k = f64::from(k);
        let at = (noise(k + 0.3) * 3.6 + 0.2, noise(k * 1.7 + 4.0) * 3.6 + 0.2);
        let (x, y) = i.point(at.0, at.1, 0.0);
        let ink = [TEAL, PINK, YELLOW, rgb(0x7058c8)][(noise(k + 20.0) * 4.0) as usize];
        let (w, h) = if noise(k + 7.0) > 0.5 { (3, 1) } else { (2, 2) };
        i.0.rect(x as i32, y as i32, w, h, mix(ink, rgb(0x3a2c64), 0.35));
    }
}

/// A chair turned to the right (`true`) or to the left.
fn side_chair(i: &mut Iso, at: Point, c: Rgb, right: bool) {
    i.at(at, |i| {
        let stand = rgb(0x2c2838);
        i.plain_box((0.06, 0.06, 0.0), (0.44, 0.44, 1.0), stand);
        i.plain_box((0.2, 0.2, 1.0), (0.14, 0.14, 6.0), stand);
        if right {
            i.cuboid((0.0, 0.0, 7.0), (0.12, 0.56, 13.0), c);
        }
        i.cuboid((0.04, 0.0, 7.0), (0.5, 0.56, 3.0), c);
        if !right {
            i.cuboid((0.44, 0.0, 9.0), (0.12, 0.56, 11.0), c);
        }
    });
}

fn meeting(i: &mut Iso, c: &Colors, accent: Rgb, frame: u8) {
    let rug = c.rug(accent);
    i.flat((0.2, 0.45), (2.4, 3.35), 0.0, rug);
    i.flat((0.3, 0.55), (2.2, 3.15), 0.0, lt(rug, 0.22));
    i.flat((0.38, 0.63), (2.04, 2.99), 0.0, rug);

    // The meeting display.
    i.cuboid((0.0, 0.7, 17.0), (0.1, 2.5, 23.0), DARK);
    let mut screen = |span, z, c| i.right(span, 0.11, z, c);
    screen((0.78, 3.12), (19.0, 38.0), SCREEN);
    if frame == 0 {
        screen((1.7, 2.2), (25.0, 32.0), mix(accent, SCREEN, 0.3));
        screen((1.82, 2.08), (27.0, 30.0), SCREEN);
    } else {
        // The wall is seen from its far end: what grows in `y` goes left.
        screen((1.9, 2.95), (34.0, 36.0), PAPER);
        for (k, tall) in [5.0, 8.0, 6.0, 11.0].into_iter().enumerate() {
            let y = 2.7 - k as f64 * 0.28;
            let tall = tall - f64::from((frame + k as u8) % 3) * 1.5;
            screen(
                (y, y + 0.18),
                (21.0, 21.0 + tall),
                [TEAL, YELLOW, BLUE, PINK][k],
            );
        }
        for k in 0..4 {
            let z = 32.0 - f64::from(k) * 3.0;
            let ink = if k == frame { YELLOW } else { rgb(0x6878a8) };
            screen((1.45, 1.55), (z, z + 1.0), ink);
            screen((0.9 + 0.12 * f64::from(k % 2), 1.35), (z, z + 1.0), ink);
        }
    }
    i.at((-0.05, 3.2), plant);

    for y in [0.72, 1.62, 2.52] {
        side_chair(i, (0.42, y), accent, true);
    }
    // The table.
    for y in [0.95, 2.75] {
        i.plain_box((1.3, y, 0.0), (0.45, 0.2, 12.0), dk(c.wood, 0.3));
    }
    i.cuboid((1.0, 0.65, 12.0), (1.05, 2.6, 2.0), c.wood);
    i.flat((1.42, 0.8), (0.2, 2.3), 14.0, lt(c.wood, 0.2));
    i.plain_box((1.4, 1.8, 14.0), (0.26, 0.26, 2.0), DARK);
    let light = if frame % 2 == 1 { GREEN } else { rgb(0x58607c) };
    i.flat((1.48, 1.88), (0.1, 0.1), 16.0, light);
    for (x, y) in [
        (1.08, 0.85),
        (1.08, 1.7),
        (1.08, 2.65),
        (1.68, 2.7),
        (1.68, 0.9),
    ] {
        i.flat((x, y), (0.28, 0.32), 14.0, PAPER);
        i.flat((x + 0.06, y + 0.08), (0.16, 0.06), 14.0, rgb(0x8890a8));
    }
    // The notes in use lie open in front of the free place.
    i.flat((1.66, 1.65), (0.34, 0.62), 14.0, RED);
    i.flat((1.7, 1.7), (0.26, 0.24), 14.0, PAPER);
    i.flat((1.7, 1.97), (0.26, 0.24), 14.0, PAPER);
    if frame > 0 {
        let y = 1.68 + f64::from(frame) * 0.12;
        i.flat((1.74, y), (0.18, 0.08), 14.0, rgb(0x3a78d0));
    }
    for (x, y, c) in [(1.42, 1.15, accent), (1.5, 2.4, YELLOW)] {
        i.plain_box((x, y, 14.0), (0.14, 0.14, 4.0), c);
    }
    side_chair(i, (2.1, 0.75), accent, false);
    side_chair(i, (2.1, 2.62), accent, false);
    i.at((1.02, 3.05), |i| chair(i, accent, true));
}

fn archive(i: &mut Iso, c: &Colors, frame: u8) {
    let wood = c.cabinet;
    for (bay, tab) in [RED, YELLOW, rgb(0x58a8b8)].into_iter().enumerate() {
        let y = 0.12 + bay as f64 * 1.26;
        i.cuboid((0.0, y, 0.0), (0.5, 1.24, 39.0), wood);
        i.right((y + 0.4, y + 0.84), 0.51, (35.0, 38.0), tab);
        for shelf in 0..3 {
            let z = 2.0 + f64::from(shelf) * 11.0;
            i.right((y + 0.08, y + 1.16), 0.51, (z, z + 10.0), dk(wood, 0.55));
            if (bay + shelf as usize) % 4 == 1 {
                // Archive boxes, each with its label.
                for k in 0..2 {
                    let y = y + 0.12 + f64::from(k) * 0.52;
                    i.right((y, y + 0.46), 0.51, (z, z + 7.0), rgb(0xc8a070));
                    i.right((y, y + 0.46), 0.51, (z + 5.0, z + 7.0), rgb(0xe0bc88));
                    i.right((y + 0.13, y + 0.33), 0.51, (z + 1.0, z + 4.0), PAPER);
                }
                continue;
            }
            for k in 0..8 {
                // Folders in order: a colour per shelf, in two tones.
                let y = y + 0.1 + f64::from(k) * 0.13;
                let c = [RED, YELLOW, GREEN, rgb(0x58a8b8), rgb(0x8a70d0)]
                    [(bay * 2 + shelf as usize) % 5];
                let c = if k % 2 == 0 { c } else { dk(c, 0.2) };
                let tall = if k == 6 { 6.0 } else { 8.0 };
                i.right((y, y + 0.13), 0.51, (z, z + tall), c);
                i.right((y + 0.03, y + 0.1), 0.51, (z + 4.0, z + 6.0), lt(c, 0.7));
            }
        }
    }
    // The ladder that reaches the last shelf.
    let rail = lt(c.wood, 0.25);
    let rung = |i: &mut Iso, k: f64| {
        (
            i.point(0.95 - 0.42 * k, 2.95, 37.0 * k),
            i.point(0.95 - 0.42 * k, 3.4, 37.0 * k),
        )
    };
    for k in 1..8 {
        let (a, b) = rung(i, f64::from(k) / 8.0);
        i.0.line(a, b, dk(rail, 0.1));
    }
    let ((a, b), (d, e)) = (rung(i, 0.0), rung(i, 1.0));
    for (low, high) in [(a, d), (b, e)] {
        i.0.line(low, high, rail);
        i.0.line((low.0 + 1.0, low.1), (high.0 + 1.0, high.1), dk(rail, 0.35));
    }

    // The filing cabinet: its drawers open towards whoever stands beside it.
    let metal = rgb(0x7888a8);
    i.cuboid((1.45, 1.15, 0.0), (0.85, 1.75, 15.0), metal);
    for column in 0..2 {
        let y = 1.21 + f64::from(column) * 0.85;
        for z in [1.0, 8.0] {
            i.right((y, y + 0.78), 2.31, (z, z + 6.0), lt(metal, 0.12));
            i.right((y + 0.27, y + 0.51), 2.31, (z + 3.0, z + 4.0), DARK);
        }
    }
    if frame > 0 {
        i.plain_box((2.3, 1.25, 8.0), (0.34, 0.7, 6.0), metal);
        i.flat((2.32, 1.3), (0.28, 0.6), 14.0, DARK);
        for k in 0..4 {
            let y = 1.32 + f64::from(k) * 0.15;
            let up = if k + 1 == frame { 7.0 } else { 3.0 };
            let c = [RED, YELLOW, GREEN, rgb(0x58a8b8)][usize::from(k)];
            i.plain_box((2.36, y, 12.0), (0.2, 0.07, up), c);
        }
    }
    // On top: a lamp, an open folder and the box still to be filed.
    i.flat((1.65, 1.95), (0.5, 0.8), 15.0, YELLOW);
    i.flat((1.7, 2.0), (0.4, 0.33), 15.0, PAPER);
    i.flat((1.7, 2.38), (0.4, 0.33), 15.0, PAPER);
    for k in 0..3 {
        let x = 1.76 + f64::from(k) * 0.12;
        let ink = if k + 1 == frame { RED } else { rgb(0x8890a8) };
        i.flat((x, 2.06), (0.05, 0.22), 15.0, ink);
        i.flat((x, 2.44), (0.05, 0.22), 15.0, ink);
    }
    let brass = rgb(0xc89848);
    i.plain_box((1.6, 1.3, 15.0), (0.22, 0.22, 1.0), brass);
    i.plain_box((1.68, 1.38, 16.0), (0.07, 0.07, 6.0), brass);
    i.cuboid((1.53, 1.23, 22.0), (0.38, 0.38, 4.0), rgb(0x2f8a54));
    if frame > 0 {
        i.left((1.57, 1.87), 1.62, (21.0, 22.0), rgb(0xffe8a0));
    }
    for (at, h) in [((1.15, 3.2), 9.0), ((1.85, 3.3), 7.0)] {
        let card = rgb(0xc8a070);
        i.cuboid((at.0, at.1, 0.0), (0.6, 0.55, h), card);
        i.left((at.0 + 0.15, at.0 + 0.45), at.1 + 0.56, (2.0, 5.0), PAPER);
        i.flat((at.0, at.1 + 0.23), (0.6, 0.1), h, lt(card, 0.4));
    }
}

const ALIEN: [&str; 8] = [
    "..#.....#..",
    "...#...#...",
    "..#######..",
    ".##.###.##.",
    "###########",
    "#.#######.#",
    "#.#.....#.#",
    "...##.##...",
];

/// A pixel drawing on a wall or screen from its top left corner, each dot
/// `size` pixels wide.
fn dots(mut put: impl FnMut(Point, Point, Rgb), (x, z): Point, size: f64, rows: &[&str], c: Rgb) {
    for (row, line) in rows.iter().enumerate() {
        for (column, _) in line.bytes().enumerate().filter(|(_, b)| *b == b'#') {
            let x = x + column as f64 * size * PIXEL;
            let z = z - row as f64 * size;
            put((x, x + size * PIXEL), (z - size, z), c);
        }
    }
}

/// A 12×12 game screen whose bottom left corner is `at`: its title while
/// nobody plays.
fn game(mut put: impl FnMut(Point, Point, Rgb), (x, z): Point, frame: u8) {
    let mut r = |a: i32, up: i32, w: i32, h: i32, c| {
        let (a, up) = (x + f64::from(a) * PIXEL, z + f64::from(up));
        put((a, a + f64::from(w) * PIXEL), (up, up + f64::from(h)), c);
    };
    r(0, 0, 12, 12, SCREEN);
    if frame == 0 {
        r(2, 7, 8, 3, PINK);
        r(3, 8, 6, 1, YELLOW);
        r(3, 3, 6, 1, BLUE);
        return;
    }
    let f = i32::from(frame);
    for (row, c) in [(9, PINK), (6, YELLOW)] {
        for k in 0..3 {
            r(f - 1 + k * 4, row, 2, 2, c);
        }
    }
    r(9 - f * 2, 1, 3, 1, TEAL);
    r(10 - f * 2, 2, 1, 1, TEAL);
    r(10 - f * 2, 2 + f, 1, 2, PAPER);
}

/// A sit-down cabinet; the screen is set back so its player doesn't hide it.
fn cabinet(i: &mut Iso, x: f64, body: Rgb, trim: Rgb, frame: u8) {
    i.at((x, 1.55), |i| {
        i.cuboid((0.0, 0.0, 0.0), (0.95, 0.45, 34.0), body);
        i.left((0.04, 0.91), 0.46, (29.0, 33.0), trim);
        i.left((0.16, 0.79), 0.46, (30.0, 32.0), lt(trim, 0.6));
        i.left((0.06, 0.89), 0.46, (15.0, 28.0), rgb(0x0c1024));
        game(|span, z, c| i.left(span, 0.47, z, c), (0.1, 15.0), frame);
        i.cuboid((0.0, 0.45, 0.0), (0.95, 0.75, 13.0), body);
        i.left((0.08, 0.87), 1.21, (2.0, 10.0), dk(body, 0.4));
        i.left((0.4, 0.55), 1.21, (5.0, 8.0), YELLOW);
        i.flat((0.06, 0.6), (0.83, 0.5), 13.0, DARK);
        i.plain_box((0.2, 0.8, 13.0), (0.07, 0.07, 3.0), rgb(0xd8d4e4));
        i.plain_box((0.17, 0.77, 16.0), (0.13, 0.13, 2.0), RED);
        for (x, c) in [(0.5, YELLOW), (0.65, TEAL), (0.8, PINK)] {
            i.flat((x, 0.75), (0.1, 0.12), 13.0, c);
        }
    });
}

fn stool(i: &mut Iso, (x, y): Point, c: Rgb) {
    let steel = rgb(0x8884a0);
    i.plain_box((x - 0.18, y - 0.18, 0.0), (0.36, 0.36, 1.0), steel);
    i.plain_box((x - 0.06, y - 0.06, 1.0), (0.12, 0.12, 5.0), steel);
    i.cuboid((x - 0.24, y - 0.24, 6.0), (0.48, 0.48, 3.0), c);
}

fn arcade(i: &mut Iso, accent: Rgb, frame: u8) {
    // A neon alien, and coloured bulbs along the glass.
    let glow = if frame.is_multiple_of(2) { PINK } else { TEAL };
    i.cuboid((2.9, -0.1, GLASS + 1.0), (0.95, 0.1, 13.0), rgb(0x281c4c));
    dots(
        |span, z, c| i.left(span, 0.0, z, c),
        (3.02, GLASS + 12.0),
        1.0,
        &ALIEN,
        glow,
    );
    for k in 0..7 {
        let x = 0.12 + f64::from(k) * 0.39;
        let c = [YELLOW, PINK, TEAL][usize::from((k + frame) % 3)];
        i.left((x, x + 0.13), 0.0, (GLASS - 1.0, GLASS + 1.0), c);
    }

    // The air hockey table.
    for (x, y) in [(0.65, 0.65), (0.65, 2.0), (1.4, 0.65), (1.4, 2.0)] {
        i.plain_box((x, y, 0.0), (0.14, 0.14, 7.0), DARK);
    }
    i.cuboid((0.6, 0.6, 6.0), (1.0, 1.6, 4.0), rgb(0x3a78d0));
    i.flat((0.7, 0.7), (0.8, 1.4), 10.0, rgb(0xe4f0f8));
    i.flat((0.7, 1.36), (0.8, 0.08), 10.0, RED);
    i.flat((0.95, 0.7), (0.3, 0.12), 10.0, DARK);
    i.flat((0.95, 1.98), (0.3, 0.12), 10.0, DARK);
    i.plain_box((0.95, 0.95, 10.0), (0.16, 0.16, 2.0), RED);
    i.plain_box((1.15, 1.7, 10.0), (0.16, 0.16, 2.0), GREEN);
    i.flat((1.25, 1.15), (0.12, 0.12), 10.0, DARK);

    cabinet(i, 1.93, rgb(0x5a3aa0), RED, frame);
    cabinet(i, 2.98, rgb(0x2c7888), rgb(0xe08030), 0);
    stool(i, (2.4, 3.1), accent);
    stool(i, (3.45, 3.1), accent);
}

fn lounge(i: &mut Iso, c: &Colors, accent: Rgb, frame: u8) {
    let rug = c.rug(accent);
    i.flat((0.75, 1.55), (3.1, 2.0), 0.0, rug);
    i.flat((0.87, 1.67), (2.86, 1.76), 0.0, lt(rug, 0.3));
    i.flat((0.99, 1.79), (2.62, 1.52), 0.0, rug);

    // Books and a record player against the low wall.
    i.cuboid((0.85, 0.02, 0.0), (1.5, 0.4, 13.0), c.cabinet);
    i.left((0.93, 2.27), 0.43, (2.0, 11.0), dk(c.cabinet, 0.55));
    for k in 0..9 {
        let x = 0.96 + f64::from(k) * 0.14;
        let q = noise(f64::from(k) + 2.0);
        let ink = [RED, YELLOW, GREEN, BLUE, PAPER][(q * 5.0) as usize];
        i.left((x, x + 0.12), 0.43, (2.0, 7.0 + (q * 4.0).floor()), ink);
    }
    i.cuboid((1.55, 0.06, 13.0), (0.55, 0.32, 3.0), RED);
    i.flat((1.62, 0.1), (0.3, 0.24), 16.0, DARK);
    i.at((3.05, 0.35), plant);

    // The television, turned to the sofa and clear of whoever sits there.
    i.cuboid((1.05, 2.5, 0.0), (0.22, 0.65, 4.0), c.cabinet);
    i.cuboid((1.1, 2.38, 4.0), (0.14, 0.89, 14.0), DARK);
    // On this side what grows in `y` goes left: draw it mirrored.
    let put = |(a, b): Point, z, c| i.right((5.65 - b, 5.65 - a), 1.25, z, c);
    game(put, (2.45, 5.0), frame);

    // The lamp behind the sofa.
    let (x, y) = i.point(3.65, 2.05, 0.0);
    let (x, y) = (x as i32, y as i32);
    i.0.rect(x - 3, y - 1, 7, 2, DARK);
    i.0.rect(x, y - 34, 1, 34, DARK);
    i.0.rect(x - 4, y - 41, 9, 3, rgb(0xffe8a0));
    i.0.rect(x - 5, y - 38, 11, 4, rgb(0xf8d070));
    i.0.rect(x - 6, y - 34, 13, 2, rgb(0xe0a848));

    i.at((1.75, 2.35), |i| sofa(i, c, 2.2));
    cat(i, frame);
    // A cup on the arm, hot while somebody rests there.
    i.plain_box((3.75, 3.05, 12.0), (0.14, 0.14, 4.0), PAPER);
    if frame > 0 {
        let (x, y) = i.point(3.8, 3.1, 18.0);
        let sway = i32::from(frame % 2);
        i.0.rect(x as i32 + sway, y as i32 - 2, 1, 2, PAPER);
        i.0.rect(
            x as i32 + 1 - sway,
            y as i32 - 3 - i32::from(frame),
            1,
            2,
            PAPER,
        );
    }
}

/// Asleep on the free side of the sofa, moving only its tail.
fn cat(i: &mut Iso, frame: u8) {
    let fur = rgb(0xe8a050);
    let (x, y) = i.point(3.3, 3.0, 9.0);
    let (x, y) = (x as i32, y as i32);
    i.0.rect(x - 4, y - 5, 9, 5, fur);
    i.0.rect(x - 3, y - 6, 7, 1, lt(fur, 0.3));
    i.0.rect(x - 4, y, 9, 1, dk(fur, 0.35));
    for stripe in [0, 2, 4] {
        i.0.rect(x + stripe, y - 6, 1, 3, dk(fur, 0.25));
    }
    i.0.rect(x - 6, y - 4, 5, 4, lt(fur, 0.15));
    i.0.rect(x - 6, y - 5, 1, 1, fur);
    i.0.rect(x - 3, y - 5, 1, 1, fur);
    i.0.rect(x - 5, y - 2, 1, 1, DARK);
    i.0.rect(x - 3, y - 2, 1, 1, DARK);
    let up = i32::from(frame % 3);
    i.0.rect(x + 5, y - 2 - up, 2, 2 + up, dk(fur, 0.15));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_to_each_place_is_clear_floor() {
        let left = [(3.2, 0.3), (2.9, 2.1)];
        let right = [(0.3, 3.75), (2.4, 3.75)];
        for (room, [from, to]) in [
            (Annex::Meeting, left),
            (Annex::Archive, left),
            (Annex::Arcade, right),
            (Annex::Lounge, right),
        ] {
            let mut empty = Iso(Sprite::blank(140, 130, (70, 54)));
            base(&mut empty, room, Theme::Day, &Colors::for_theme(Theme::Day));
            for frame in 0..=3 {
                let sprite = draw(room, Theme::Day, RED, frame);
                for step in 0..=20 {
                    let k = f64::from(step) / 20.0;
                    let at = (from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k);
                    let (x, y) = empty.point(at.0, at.1, 0.0);
                    let shift = (70 - sprite.anchor.0, 54 - sprite.anchor.1);
                    let pixel = |s: &Sprite, x: i32, y: i32| {
                        let start = (y as usize * s.width as usize + x as usize) * 4;
                        s.rgba[start..start + 4].to_vec()
                    };
                    assert_eq!(
                        pixel(&sprite, x as i32 - shift.0, y as i32 - shift.1),
                        pixel(&empty.0, x as i32, y as i32),
                        "{room:?} {at:?}"
                    );
                }
            }
        }
    }
}
