use super::Sprite;
use super::pixels::{BoxStyle, Iso, dk, lt, rgb};
use super::room::Colors;
use crate::office::{Prop, Rgb, Theme};

pub(super) fn draw(prop: Prop, theme: Theme, accent: Rgb) -> Sprite {
    let colors = Colors::for_theme(theme);
    let mut i = if prop == Prop::Rug {
        Iso(Sprite::blank(400, 220, (200, 10)))
    } else {
        Iso(Sprite::blank(140, 130, (70, 70)))
    };
    match prop {
        Prop::BossDesk => desk(&mut i, &colors, accent, true, None),
        Prop::Desk { screen } => desk(&mut i, &colors, accent, false, screen),
        Prop::BossChair => chair(&mut i, accent, false),
        Prop::Chair => chair(&mut i, accent, true),
        Prop::Sofa => sofa(&mut i, &colors),
        Prop::Plant => plant(&mut i),
        Prop::Rug => rug(&mut i, colors.rug(accent)),
        Prop::Server => server(&mut i),
        Prop::Arcade => arcade(&mut i),
        Prop::Trophy => trophy(&mut i),
        Prop::WaterCooler => cooler(&mut i),
    }
    i.0.trim()
}

fn desk(i: &mut Iso, colors: &Colors, accent: Rgb, front: bool, screen: Option<u8>) {
    let c = colors.wood;
    let w = if front { 2.0 } else { 1.8 };
    for x in [0.05, w - 0.17] {
        i.plain_box((x, 0.1, 0.0), (0.12, 0.75, 13.0), dk(c, 0.3));
    }
    if front {
        i.plain_box((0.05, 0.72, 1.0), (w - 0.1, 0.1, 12.0), dk(c, 0.12));
        i.left((0.3, w - 0.3), 0.83, (4.0, 10.0), dk(c, 0.02));
    } else {
        i.plain_box((w - 0.62, 0.15, 1.0), (0.5, 0.65, 12.0), dk(c, 0.08));
        i.left((w - 0.55, w - 0.2), 0.81, (8.0, 11.0), lt(c, 0.2));
        i.left((w - 0.55, w - 0.2), 0.81, (3.0, 6.0), lt(c, 0.2));
    }
    i.cuboid((0.0, 0.0, 13.0), (w, 0.9, 2.0), c);
    let monitor = rgb(0x38344c);
    if front {
        i.plain_box((0.62, 0.42, 15.0), (0.3, 0.2, 2.0), monitor);
        i.styled_box(
            (0.42, 0.46, 17.0),
            (0.75, 0.08, 10.0),
            monitor,
            BoxStyle {
                left: Some(rgb(0x4a4662)),
                ..BoxStyle::default()
            },
        );
        i.left((0.72, 0.86), 0.55, (21.0, 24.0), colors.glow);
        i.plain_box((1.35, 0.3, 15.0), (0.16, 0.16, 4.0), rgb(0xf0ece0));
        i.plain_box((0.1, 0.3, 15.0), (0.28, 0.38, 2.0), rgb(0xf4efe2));
    } else {
        i.plain_box((0.75, 0.16, 15.0), (0.3, 0.2, 2.0), monitor);
        i.cuboid((0.4, 0.2, 17.0), (0.95, 0.08, 13.0), monitor);
        i.left((0.46, 1.29), 0.29, (18.0, 29.0), rgb(0x141c34));
        i.plain_box((0.5, 0.58, 15.0), (0.7, 0.2, 1.0), rgb(0xd8d4e4));
        i.plain_box((1.4, 0.5, 15.0), (0.14, 0.14, 4.0), accent);
        if let Some(frame) = screen {
            code_lines(i, frame);
        }
    }
}

fn noise(k: f64) -> f64 {
    (((k * 127.1).sin() * 43758.5) % 1.0 + 1.0) % 1.0
}

fn code_lines(i: &mut Iso, frame: u8) {
    let ink = [rgb(0x58f0c8), rgb(0xf0c050), rgb(0x8ab4f8), rgb(0xf08870)];
    for k in 0..5 {
        let k = f64::from(k);
        let seed = k + f64::from(frame);
        let q = noise(seed);
        let indent = (noise(seed + 9.0) * 3.0).floor() * 0.07;
        i.left(
            (0.5 + indent, 0.5 + indent + 0.12 + q * 0.45),
            0.29,
            (19.5 + k * 2.0, 20.5 + k * 2.0),
            ink[(q * 4.0) as usize],
        );
    }
}

fn chair(i: &mut Iso, c: Rgb, back: bool) {
    let stand = rgb(0x2c2838);
    i.plain_box((0.42, 0.42, 1.0), (0.16, 0.16, 7.0), stand);
    i.plain_box((0.2, 0.2, 0.0), (0.6, 0.6, 1.0), stand);
    i.cuboid((0.18, 0.18, 8.0), (0.64, 0.64, 3.0), c);
    if back {
        i.cuboid((0.18, 0.74, 11.0), (0.64, 0.12, 11.0), c);
    } else {
        i.cuboid((0.18, 0.08, 11.0), (0.64, 0.12, 16.0), c);
    }
}

fn plant(i: &mut Iso) {
    i.cuboid((0.28, 0.28, 0.0), (0.44, 0.44, 9.0), rgb(0xc8683c));
    let (x, y) = i.point(0.5, 0.5, 9.0);
    let (x, y) = (x as i32, y as i32);
    for (c, k) in [(rgb(0x1f5c44), 0), (rgb(0x2f8a54), 1), (rgb(0x5cb860), 2)] {
        i.0.rect(x - 9 + k, y - 9, 6 - k, 3, c);
        i.0.rect(x + 4, y - 11 + k, 6 - k, 3, c);
        i.0.rect(x - 7 + k, y - 16, 6 - k, 4, c);
        i.0.rect(x + 2, y - 18 + k, 6 - k, 3, c);
        i.0.rect(x - 3 + k, y - 22, 5 - k, 6, c);
        i.0.rect(x - 2, y - 14, 4 - k, 14 - k * 4, c);
    }
}

fn cooler(i: &mut Iso) {
    i.cuboid((0.25, 0.25, 0.0), (0.5, 0.5, 15.0), rgb(0xe8e8f0));
    i.styled_box(
        (0.32, 0.32, 15.0),
        (0.36, 0.36, 10.0),
        rgb(0x7cc8e8),
        BoxStyle {
            top: Some(rgb(0xb8ecf8)),
            ..BoxStyle::default()
        },
    );
    i.right((0.35, 0.5), 0.76, (8.0, 11.0), rgb(0x4a90d0));
}

fn sofa(i: &mut Iso, colors: &Colors) {
    let c = colors.sofa;
    i.cuboid((0.0, 0.0, 0.0), (2.6, 0.3, 18.0), c);
    i.cuboid((0.0, 0.3, 2.0), (2.6, 0.7, 7.0), lt(c, 0.12));
    i.cuboid((0.0, 0.1, 0.0), (0.3, 0.95, 12.0), c);
    i.cuboid((2.3, 0.1, 0.0), (0.3, 0.95, 12.0), c);
    let (a, b) = (i.point(1.3, 0.3, 9.0), i.point(1.3, 1.0, 9.0));
    i.0.line(a, b, dk(c, 0.3));
    i.plain_box((0.45, 0.32, 9.0), (0.45, 0.15, 8.0), colors.accent);
}

fn server(i: &mut Iso) {
    i.cuboid((0.0, 0.0, 0.0), (0.9, 0.8, 40.0), rgb(0x34304a));
    for k in 0..6 {
        let k = f64::from(k);
        i.left(
            (0.08, 0.82),
            0.81,
            (3.0 + k * 6.0, 7.0 + k * 6.0),
            rgb(0x181628),
        );
        for j in 0..4 {
            let j = f64::from(j);
            let c = if noise(k * 5.0 + j + j) > 0.5 {
                rgb(0x5cf0a0)
            } else {
                rgb(0x285048)
            };
            i.left(
                (0.15 + j * 0.16, 0.22 + j * 0.16),
                0.81,
                (4.0 + k * 6.0, 6.0 + k * 6.0),
                c,
            );
        }
    }
}

fn trophy(i: &mut Iso) {
    i.cuboid((0.3, 0.3, 0.0), (0.4, 0.4, 12.0), rgb(0x5a4a6c));
    i.plain_box((0.38, 0.38, 12.0), (0.24, 0.24, 3.0), rgb(0xc08020));
    i.cuboid((0.32, 0.32, 15.0), (0.36, 0.36, 7.0), rgb(0xf0c040));
}

fn arcade(i: &mut Iso) {
    i.cuboid((0.0, 0.0, 0.0), (0.95, 0.85, 38.0), rgb(0x5a3aa0));
    i.left((0.1, 0.85), 0.86, (20.0, 32.0), rgb(0x12182c));
    i.cuboid((0.0, 0.6, 14.0), (0.95, 0.4, 3.0), rgb(0xe8584a));
    i.left((0.05, 0.9), 0.86, (33.0, 37.0), rgb(0xf0c040));
    let b = 0.5;
    i.left((0.2 + b, 0.3 + b), 0.86, (27.0, 29.0), rgb(0xf0f080));
    i.left(
        (0.2 + b * 0.8, 0.5 + b * 0.8),
        0.86,
        (21.0, 22.0),
        rgb(0x58f0c8),
    );
    i.left((0.15, 0.3), 0.86, (29.0, 31.0), rgb(0xf05878));
    i.left((0.5, 0.65), 0.86, (29.0, 31.0), rgb(0xf05878));
}

fn rug(i: &mut Iso, c: Rgb) {
    let (w, d) = (2.8, 2.6);
    i.flat((0.0, 0.0), (w, d), 0.0, c);
    i.flat((0.12, 0.12), (w - 0.24, d - 0.24), 0.0, lt(c, 0.22));
    i.flat((0.24, 0.24), (w - 0.48, d - 0.48), 0.0, c);
}
