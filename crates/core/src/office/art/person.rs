use super::Sprite;
use super::pixels::{dk, lt, mix, rgb, rgba};
use crate::office::{Face, Hair, Look, Pose, Rgb, Top};

const WIDTH: u32 = 34;
const HEIGHT: u32 = 46;
const FEET: (i32, i32) = (17, 41);
const GOLD: Rgb = rgb(0xf0d070);
const LINEN: Rgb = rgb(0xf4f0ea);

pub(super) fn draw(look: Look, pose: Pose, frame: u8, back: bool, flip: bool) -> Sprite {
    let mut s = Sprite::blank(WIDTH, HEIGHT, FEET);
    let f = if pose == Pose::Blink { 9 } else { frame };
    let sit = matches!(pose, Pose::Type | Pose::Sit | Pose::RaiseHand);
    let bob = i32::from((matches!(pose, Pose::Idle | Pose::Blink) || sit) && f % 2 == 1);
    let step = if pose == Pose::Walk {
        usize::from(f % 4)
    } else {
        0
    };
    let rise = if pose == Pose::Walk {
        i32::from(f % 2)
    } else {
        0
    };
    let seated_offset = if sit { 3 } else { 0 };
    let y = seated_offset + bob - rise;
    let skin = look.skin;
    let skin_dark = mix(dk(skin, 0.16), rgb(0xd04828), 0.12);
    let hair = look.hair_color;
    let hair_dark = dk(hair, 0.3);
    let top = look.top_color;
    let top_dark = dk(top, 0.24);
    let top_light = lt(top, 0.25);
    let legs = look.legs_color;
    let legs_dark = dk(legs, 0.25);
    let sleeve = if matches!(look.top, Top::TShirt | Top::Overalls) {
        skin
    } else {
        top
    };
    let sleeve_dark = if sleeve == skin { skin_dark } else { top_dark };
    let skirt = look.top == Top::Dress;

    // Hair behind the body, then legs, torso and arms.
    if look.hair == Hair::Long {
        s.rect(8, 10 + y, 17, 17, hair_dark);
        s.rect(9, 27 + y, 14, 1, hair_dark);
    }
    if look.hair == Hair::Ponytail && !back {
        s.rect(5, 10 + y, 4, 8, hair);
        s.rect(4, 12 + y, 3, 8, hair);
        s.rect(4, 18 + y, 2, 4, hair_dark);
    }
    if sit {
        s.rect(12, 33, 9, 4, if skirt { top_dark } else { legs });
        s.rect(12, 36, 9, 1, if skirt { top_dark } else { legs_dark });
    } else {
        let offset = if pose == Pose::Walk {
            [1, 0, -1, 0][step]
        } else {
            0
        };
        let (leg, shade) = if skirt {
            (skin, skin_dark)
        } else {
            (legs, legs_dark)
        };
        let shoe = rgb(0x3a2c3c);
        s.rect(12, 30, 9, 3, legs);
        for (x, lift) in [
            (12 + offset, [0, -2, 0, 0][step]),
            (17 - offset, [0, 0, 0, -2][step]),
        ] {
            s.rect(x, 32, 4, 7 + lift, leg);
            s.rect(x, 32, 1, 7 + lift, shade);
            s.rect(x, 39 + lift, 5, 2, shoe);
            s.rect(x, 39 + lift, 5, 1, lt(shoe, 0.2));
        }
        if skirt {
            s.rect(11, 30, 11, 3, top);
            s.rect(10, 33, 13, 2, top);
            s.rect(10, 34, 13, 1, top_dark);
        }
    }

    s.rect(11, 22 + y, 11, 9, top);
    s.rect(11, 22 + y, 2, 9, top_dark);
    s.rect(12, 30 + y, 9, 1, top_dark);
    s.rect(17, 23 + y, 4, 1, top_light);
    if look.woman {
        for (x, row) in [(11, 26), (21, 26), (11, 27), (21, 27)] {
            s.pixel_mut(x, row + y).fill(0);
        }
    }
    s.rect(15, 21 + y, 4, 2, skin_dark);
    if !back {
        match look.top {
            Top::Shirt => {
                s.rect(14, 22 + y, 6, 2, rgb(0xffffff));
                s.rect(16, 22 + y, 2, 1, skin_dark);
                s.rect(16, 23 + y, 2, 6, look.detail_color);
                s.rect(17, 28 + y, 1, 2, look.detail_color);
            }
            Top::Suit => {
                s.rect(14, 22 + y, 6, 5, LINEN);
                s.rect(15, 27 + y, 4, 1, LINEN);
                s.rect(16, 23 + y, 2, 5, look.detail_color);
                s.rect(13, 22 + y, 1, 5, top_light);
                s.rect(20, 22 + y, 1, 5, top_light);
                s.rect(17, 29 + y, 1, 1, GOLD);
            }
            Top::Hoodie => {
                s.rect(12, 21 + y, 10, 2, top_light);
                s.rect(15, 22 + y, 4, 1, top_dark);
                s.rect(15, 24 + y, 1, 3, LINEN);
                s.rect(18, 24 + y, 1, 3, LINEN);
                s.rect(14, 28 + y, 6, 2, top_dark);
            }
            Top::LabCoat => {
                s.rect(15, 22 + y, 4, 9, look.detail_color);
                s.rect(14, 22 + y, 1, 9, rgb(0xc8c4d8));
                s.rect(19, 22 + y, 1, 9, rgb(0xc8c4d8));
                s.rect(20, 26 + y, 1, 2, rgb(0xd04040));
            }
            Top::Overalls => {
                s.rect(13, 25 + y, 7, 6, legs);
                s.rect(13, 22 + y, 1, 3, legs);
                s.rect(19, 22 + y, 1, 3, legs);
                s.rect(15, 26 + y, 3, 2, legs_dark);
            }
            Top::Dress => {
                s.rect(14, 22 + y, 6, 1, top_light);
                s.rect(12, 29 + y, 9, 1, top_light);
            }
            Top::TShirt => {}
        }
    } else if look.top == Top::Hoodie {
        s.rect(12, 21 + y, 9, 4, top_dark);
    }

    if matches!(pose, Pose::Type | Pose::Sit) {
        if back {
            s.rect(8, 23 + y, 3, 5, top);
            s.rect(22, 23 + y, 3, 5, top);
            s.rect(8, 23 + y, 1, 5, top_dark);
        } else {
            let u = if pose == Pose::Type {
                i32::from(f % 2)
            } else {
                0
            };
            let ay = 28 + y;
            s.rect(9, 23 + y, 3, 5, top);
            s.rect(9, 23 + y, 1, 5, top_dark);
            s.rect(21, 23 + y, 3, 5, top);
            s.rect(11, ay - u, 5, 2, sleeve);
            s.rect(16, ay - u, 2, 2, skin);
            s.rect(19, ay - 1 + u, 3, 2, sleeve);
            s.rect(21, ay + u, 2, 2, skin);
        }
    } else {
        let swing = if pose == Pose::Walk {
            [1, 0, -1, 0][step]
        } else {
            0
        };
        let arm = |s: &mut Sprite, x| {
            s.rect(x, 23 + y, 3, 5, sleeve);
            s.rect(x, 23 + y, 1, 5, sleeve_dark);
            if sleeve == skin {
                s.rect(x, 23 + y, 3, 3, top);
                s.rect(x, 23 + y, 1, 3, top_dark);
            }
            s.rect(x, 28 + y, 3, 2, skin);
        };
        arm(&mut s, 8 + swing);
        if pose == Pose::RaiseHand {
            let wave = i32::from(f % 2);
            s.rect(21, 23 + y, 6, 3, top);
            s.rect(26 + wave, 13 + y, 3, 11, sleeve);
            s.rect(26 + wave, 19 + y, 3, 6, top);
            s.rect(26 + wave, 10 + y, 3, 3, skin);
            s.rect(28 + wave, 9 + y, 1, 1, skin);
        } else {
            arm(&mut s, 22 - swing);
        }
    }

    head(&mut s, look, y, back, f == 9, skin_dark, hair_dark);
    hairstyle(&mut s, look, y, back, hair_dark);
    accessories(&mut s, look, y, back, top_dark, top_light);
    outline(&s, flip)
}

fn head(
    s: &mut Sprite,
    look: Look,
    y: i32,
    back: bool,
    closed: bool,
    skin_dark: Rgb,
    hair_dark: Rgb,
) {
    let skin = look.skin;
    s.rect(10, 9 + y, 14, 12, skin);
    s.rect(11, 8 + y, 12, 1, skin);
    s.rect(11, 21 + y, 12, 1, skin_dark);
    s.rect(10, 9 + y, 2, 12, skin_dark);
    s.rect(12, 20 + y, 10, 1, mix(skin, skin_dark, 0.5));
    if back {
        return;
    }
    s.rect(8, 15 + y, 2, 3, skin_dark);
    s.rect(9, 16 + y, 1, 1, skin);
    let eye = rgb(0x2a1c34);
    for x in [14, 20] {
        if closed {
            s.rect(x, 16 + y, 2, 1, eye);
        } else {
            s.rect(x, 14 + y, 2, 3, eye);
            s.rect(x, 14 + y, 1, 1, rgb(0xffffff));
        }
    }
    let (brow_y, brow) = if look.woman {
        (13, eye)
    } else {
        (12, hair_dark)
    };
    for x in [13, 20] {
        s.rect(x, brow_y + y, 3, 1, brow);
    }
    if look.face == Face::Freckles {
        for x in [12, 14, 22] {
            s.rect(x, 18 + y, 1, 1, skin_dark);
        }
    } else {
        let blush = mix(skin, rgb(0xf06858), 0.4);
        s.rect(12, 17 + y, 2, 1, blush);
        s.rect(22, 17 + y, 1, 1, blush);
    }
    s.rect(18, 16 + y, 1, 2, skin_dark);
    let mouth = if look.woman {
        rgb(0xc83c50)
    } else {
        dk(skin, 0.5)
    };
    match look.face {
        Face::Smile => {
            s.rect(17, 19 + y, 3, 1, mouth);
            s.rect(16, 18 + y, 1, 1, mouth);
            s.rect(20, 18 + y, 1, 1, mouth);
        }
        Face::Serious => s.rect(17, 19 + y, 3, 1, mouth),
        Face::Beard => {
            s.rect(12, 18 + y, 3, 3, hair_dark);
            s.rect(12, 19 + y, 11, 3, hair_dark);
            s.rect(15, 18 + y, 7, 1, hair_dark);
            s.rect(17, 19 + y, 3, 1, rgb(0xf0b0a0));
        }
        Face::Calm | Face::Freckles => s.rect(17, 19 + y, 2, 1, mouth),
    }
}

fn hairstyle(s: &mut Sprite, look: Look, y: i32, back: bool, dark: Rgb) {
    let hair = look.hair_color;
    let light = lt(hair, 0.28);
    let mut r = |x, row, w, h, color| s.rect(x, row + y, w, h, color);
    let cap = |s: &mut Sprite| {
        s.rect(12, 5 + y, 10, 1, hair);
        s.rect(10, 6 + y, 14, 1, hair);
        s.rect(9, 7 + y, 16, 3, hair);
    };
    if look.hair == Hair::Shaved {
        let stubble = mix(look.skin, hair, 0.55);
        r(12, 6, 10, 1, stubble);
        r(10, 7, 14, 3, stubble);
        r(9, 9, 3, 5, stubble);
        if back {
            r(10, 9, 14, 7, stubble);
        }
    } else {
        if back || look.hair != Hair::Curly {
            cap(s);
        }
        let mut r = |x, row, w, h, color| s.rect(x, row + y, w, h, color);
        if back {
            r(9, 10, 16, 8, hair);
            r(10, 18, 14, 2, dark);
            r(9, 10, 2, 8, dark);
            r(15, 7, 6, 1, light);
            r(13, 8, 3, 1, light);
            match look.hair {
                Hair::Long => {
                    r(9, 18, 16, 9, hair);
                    r(10, 27, 14, 1, dark);
                    r(12, 18, 1, 9, dark);
                    r(17, 19, 1, 8, dark);
                    r(21, 18, 1, 9, dark);
                }
                Hair::Bob => {
                    r(8, 12, 18, 8, hair);
                    r(9, 20, 16, 1, dark);
                }
                Hair::Ponytail => {
                    r(15, 10, 4, 14, hair);
                    r(15, 10, 4, 1, GOLD);
                    r(15, 11, 1, 13, dark);
                }
                _ => {}
            }
        } else if look.hair != Hair::Curly {
            r(9, 10, 3, 5, hair);
            r(8, 9, 2, 5, dark);
            r(24, 9, 1, 4, hair);
            r(15, 7, 6, 1, light);
            r(13, 8, 3, 1, light);
            match look.hair {
                Hair::Short => {
                    r(11, 10, 9, 1, hair);
                    r(12, 11, 4, 1, hair);
                    r(19, 10, 5, 1, dark);
                }
                Hair::Spiky => {
                    for (x, row) in [(10, 3), (13, 1), (17, 2), (21, 3)] {
                        r(x, row + 1, 3, 5, hair);
                        r(x + 1, row, 2, 1, light);
                    }
                    r(12, 10, 3, 2, hair);
                    r(17, 10, 3, 1, hair);
                    r(21, 10, 3, 2, hair);
                }
                Hair::Bob => {
                    r(8, 10, 4, 11, hair);
                    r(8, 10, 1, 11, dark);
                    r(24, 9, 2, 11, hair);
                    r(11, 10, 13, 1, hair);
                    r(12, 11, 5, 1, hair);
                    r(8, 20, 3, 1, dark);
                }
                Hair::Long => {
                    r(8, 10, 4, 16, hair);
                    r(8, 10, 1, 16, dark);
                    r(24, 9, 2, 15, hair);
                    r(12, 10, 5, 2, hair);
                    r(20, 10, 4, 1, hair);
                }
                Hair::Ponytail => {
                    r(12, 10, 7, 1, hair);
                    r(12, 11, 3, 1, hair);
                    r(8, 9, 2, 2, GOLD);
                }
                Hair::Bun => {
                    r(14, 1, 6, 4, hair);
                    r(15, 0, 4, 1, hair);
                    r(15, 1, 3, 1, light);
                    r(14, 5, 6, 1, GOLD);
                    r(12, 10, 4, 1, hair);
                    r(19, 10, 5, 1, hair);
                }
                Hair::Curly | Hair::Shaved => {}
            }
        }
        if look.hair == Hair::Curly {
            for (x, row, w, h) in [(13, 2, 8, 1), (11, 3, 13, 2), (9, 5, 17, 3), (8, 8, 19, 2)] {
                r(x, row, w, h, hair);
            }
            if back {
                r(8, 9, 19, 10, hair);
            } else {
                r(7, 9, 5, 9, hair);
                r(24, 9, 3, 8, hair);
                r(12, 10, 12, 1, dark);
            }
            for (x, row) in [
                (13, 4),
                (18, 3),
                (22, 6),
                (10, 8),
                (16, 7),
                (9, 13),
                (25, 11),
            ] {
                r(x, row, 2, 1, light);
            }
            for (x, row) in [(15, 9), (20, 8), (11, 6), (8, 16)] {
                r(x, row, 2, 1, dark);
            }
        }
    }
}

fn accessories(s: &mut Sprite, look: Look, y: i32, back: bool, dark: Rgb, light: Rgb) {
    let mut r = |x, row, w, h, color| s.rect(x, row + y, w, h, color);
    if look.cap {
        r(10, 4, 13, 1, light);
        r(9, 5, 16, 4, look.top_color);
        r(9, 8, 16, 1, dark);
        if !back {
            r(17, 9, 11, 2, dark);
        }
    }
    if look.glasses && !back {
        let frame = rgb(0x33283c);
        for (x, row, w, h) in [
            (12, 13, 5, 1),
            (12, 17, 5, 1),
            (12, 13, 1, 5),
            (17, 14, 1, 3),
            (18, 14, 1, 1),
            (19, 13, 5, 1),
            (19, 17, 5, 1),
            (23, 13, 1, 5),
            (10, 14, 2, 1),
        ] {
            r(x, row, w, h, frame);
        }
        r(16, 14, 1, 1, rgb(0xd8f0ff));
        r(22, 14, 1, 1, rgb(0xd8f0ff));
    }
    if look.headphones {
        let band = rgb(0x33304a);
        r(11, 3, 12, 1, band);
        r(9, 4, 3, 2, band);
        r(22, 4, 3, 2, band);
        r(7, 12, 4, 6, rgb(0xe8584a));
        r(7, 12, 1, 6, rgb(0xa83a40));
        if back {
            r(24, 12, 3, 6, rgb(0xe8584a));
        }
    }
}

fn outline(s: &Sprite, flip: bool) -> Sprite {
    let (w, h) = (WIDTH as i32, HEIGHT as i32);
    let mut out = Sprite::blank(WIDTH, HEIGHT, FEET);
    let at = |x, y| {
        if (0..w).contains(&x) && (0..h).contains(&y) {
            let start = (y * w + x) as usize * 4;
            let p = &s.rgba[start..start + 4];
            (p[3] != 0).then_some(Rgb(p[0], p[1], p[2]))
        } else {
            None
        }
    };
    for y in 0..h {
        for x in 0..w {
            let color = at(x, y).or_else(|| {
                [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                    .into_iter()
                    .find_map(|(nx, ny)| at(nx, ny))
                    .map(|c| dk(c, 0.72))
            });
            if let Some(color) = color {
                out.pixel_mut(if flip { w - 1 - x } else { x }, y)
                    .copy_from_slice(&rgba(color));
            }
        }
    }
    out
}

pub(super) fn shadow() -> Sprite {
    let mut s = Sprite::blank(14, 6, (7, 3));
    let ink = [28, 16, 56, 71];
    s.paint_rect(0, 1, 14, 4, ink);
    s.paint_rect(2, 0, 10, 6, ink);
    s
}
