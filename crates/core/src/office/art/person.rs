use super::Sprite;
use super::pixels::{dk, lt, mix, rgb, rgba};
use crate::office::{Face, Frames, Hair, Look, Pose, Rgb, Top};

const WIDTH: u32 = 34;
const HEIGHT: u32 = 46;
const FEET: (i32, i32) = (17, 41);
const GOLD: Rgb = rgb(0xf0d070);
const LINEN: Rgb = rgb(0xf4f0ea);
const LEATHER: Rgb = rgb(0x4a2c24);

pub(super) fn draw(look: Look, pose: Pose, frame: u8, back: bool, flip: bool) -> Sprite {
    let back = match pose {
        Pose::Drink | Pose::Read => false,
        Pose::Write => true,
        _ => back,
    };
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
    let bare = matches!(look.top, Top::Sleeveless | Top::StrapDress);
    let sleeve = if bare || matches!(look.top, Top::TShirt | Top::Overalls) {
        skin
    } else {
        top
    };
    let sleeve_dark = if sleeve == skin { skin_dark } else { top_dark };
    let (upper, upper_dark) = if bare {
        (skin, skin_dark)
    } else {
        (top, top_dark)
    };
    let skirt = matches!(look.top, Top::Dress | Top::SkirtSuit | Top::StrapDress);
    let skirt_dark = if look.top == Top::SkirtSuit {
        legs_dark
    } else {
        top_dark
    };
    let wide = look.woman && matches!(look.top, Top::Blazer | Top::BeltedBlouse | Top::Sleeveless);

    // Hair behind the body, then legs, torso and arms.
    if look.hair == Hair::Long {
        s.rect(8, 10 + y, 17, 17, hair_dark);
        s.rect(9, 27 + y, 14, 1, hair_dark);
    }
    long_hair_behind(&mut s, look, y, back, hair_dark);
    if look.hair == Hair::Ponytail && !back {
        s.rect(5, 10 + y, 4, 8, hair);
        s.rect(4, 12 + y, 3, 8, hair);
        s.rect(4, 18 + y, 2, 4, hair_dark);
    }
    if sit {
        s.rect(12, 33, 9, 4, if skirt { skirt_dark } else { legs });
        s.rect(12, 36, 9, 1, if skirt { skirt_dark } else { legs_dark });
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
        let shoe = match look.top {
            Top::SkirtSuit => LINEN,
            Top::StrapDress => look.detail_color,
            _ => rgb(0x3a2c3c),
        };
        s.rect(12, 30, 9, 3, legs);
        for (x, lift) in [
            (12 + offset, [0, -2, 0, 0][step]),
            (17 - offset, [0, 0, 0, -2][step]),
        ] {
            s.rect(x, 32, if wide { 5 } else { 4 }, 7 + lift, leg);
            s.rect(x, 32, 1, 7 + lift, shade);
            if look.top == Top::Blouse {
                s.rect(x + 2, 32, 1, 7 + lift, lt(legs, 0.35));
            }
            s.rect(x, 39 + lift, 5, 2, shoe);
            s.rect(x, 39 + lift, 5, 1, lt(shoe, 0.2));
        }
        match look.top {
            Top::Dress => {
                s.rect(11, 30, 11, 3, top);
                s.rect(10, 33, 13, 2, top);
                s.rect(10, 34, 13, 1, top_dark);
            }
            Top::SkirtSuit => {
                s.rect(11, 30, 11, 2, legs);
                s.rect(10, 32, 13, 4, legs);
                let check = mix(legs, top, 0.55);
                for x in [11, 14, 17, 20] {
                    s.rect(x, 31, 1, 5, check);
                }
                s.rect(10, 33, 13, 1, check);
                s.rect(10, 35, 13, 1, legs_dark);
            }
            Top::StrapDress => {
                s.rect(11, 30, 11, 2, top);
                s.rect(10, 32, 13, 2, top);
                s.rect(9, 34, 15, 3, top);
                for x in [12, 16, 20] {
                    s.rect(x, 32, 1, 5, top_dark);
                }
                s.rect(9, 36, 15, 1, top_dark);
            }
            _ => {}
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
            _ => {}
        }
    } else if look.top == Top::Hoodie {
        s.rect(12, 21 + y, 9, 4, top_dark);
    }

    outfit(&mut s, look, y, back, top_dark, top_light);

    if matches!(pose, Pose::Type | Pose::Sit) {
        if back {
            s.rect(8, 23 + y, 3, 5, upper);
            s.rect(22, 23 + y, 3, 5, upper);
            s.rect(8, 23 + y, 1, 5, upper_dark);
        } else {
            let u = if pose == Pose::Type {
                i32::from(f % 2)
            } else {
                0
            };
            let ay = 28 + y;
            s.rect(9, 23 + y, 3, 5, upper);
            s.rect(9, 23 + y, 1, 5, upper_dark);
            s.rect(21, 23 + y, 3, 5, upper);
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
                s.rect(x, 23 + y, 3, 3, upper);
                s.rect(x, 23 + y, 1, 3, upper_dark);
            }
            match look.top {
                Top::PinstripeShirt => s.rect(x + 2, 23 + y, 1, 5, top_dark),
                Top::Pullover => s.rect(x, 27 + y, 3, 1, look.detail_color),
                _ => {}
            }
            s.rect(x, 28 + y, 3, 2, skin);
        };
        if pose == Pose::Read {
            s.rect(8, 23 + y, 3, 6, upper);
            s.rect(8, 23 + y, 1, 6, upper_dark);
        } else {
            arm(&mut s, 8 + swing);
        }
        if matches!(pose, Pose::Drink | Pose::Read | Pose::Write) {
            // The rest of the arm is painted by `busy_hands`.
            s.rect(22, 23 + y, 3, 5, upper);
        } else if pose == Pose::RaiseHand {
            let wave = i32::from(f % 2);
            s.rect(21, 23 + y, 6, 3, upper);
            s.rect(26 + wave, 13 + y, 3, 11, sleeve);
            s.rect(26 + wave, 19 + y, 3, 6, upper);
            s.rect(26 + wave, 10 + y, 3, 3, skin);
            s.rect(28 + wave, 9 + y, 1, 1, skin);
        } else {
            arm(&mut s, 22 - swing);
        }
    }

    head(&mut s, look, y, back, f == 9, skin_dark, hair_dark);
    hairstyle(&mut s, look, y, back, hair_dark);
    accessories(&mut s, look, y, back, top_dark, top_light);
    busy_hands(&mut s, pose, f, skin, (sleeve, sleeve_dark));
    outline(&s, flip)
}

/// The cup, notes or marker of someone standing, and the hands that hold it,
/// over the head and the hair.
fn busy_hands(s: &mut Sprite, pose: Pose, f: u8, skin: Rgb, (sleeve, dark): (Rgb, Rgb)) {
    let second = f % 2 == 1;
    match pose {
        Pose::Drink => {
            // At the chest, then at the mouth.
            let up = if second { 4 } else { 0 };
            s.rect(21, 26 - up, 3, 2 + up, sleeve);
            s.rect(20, 27 - up, 3, 2, sleeve);
            s.rect(20, 28 - up, 3, 1, dark);
            s.rect(16, 23 - up, 4, 5, rgb(0xf8f4ec));
            s.rect(16, 23 - up, 1, 5, rgb(0xb8acc4));
            s.rect(16, 27 - up, 4, 1, rgb(0xb8acc4));
            s.rect(17, 23 - up, 2, 1, rgb(0x7a4a2c));
            s.rect(19, 25 - up, 2, 3, skin);
        }
        Pose::Read => {
            let line = rgb(0x8890a8);
            s.rect(9, 28, 3, 2, sleeve);
            s.rect(22, 28, 3, 2, sleeve);
            s.rect(12, 24, 11, 10, rgb(0x38344c));
            s.rect(13, 25, 9, 8, rgb(0xfbfaf4));
            for (y, w) in [(27, 7), (29, 7), (31, 4)] {
                s.rect(14, y, w, 1, line);
            }
            if second {
                // Turning the page.
                s.rect(17, 22, 5, 9, rgb(0xfbfaf4));
                s.rect(17, 22, 1, 9, rgb(0xc8c4d8));
                s.rect(19, 24, 2, 1, line);
                s.rect(19, 26, 2, 1, line);
            }
            s.rect(11, 28, 2, 3, skin);
            s.rect(22, if second { 26 } else { 28 }, 2, 3, skin);
        }
        Pose::Write => {
            let (x, y) = if second { (27, 13) } else { (26, 16) };
            s.rect(23, 23, x - 20, 3, sleeve);
            s.rect(x, y + 3, 3, 23 - y, sleeve);
            s.rect(x + 2, y + 3, 1, 23 - y, dark);
            s.rect(x, y, 3, 3, skin);
            s.rect(x + 1, y - 4, 2, 4, rgb(0xe8584a));
            s.rect(x + 1, y - 4, 2, 1, rgb(0x38344c));
        }
        _ => {}
    }
}

/// What the newer clothes have over the plain body.
fn outfit(s: &mut Sprite, look: Look, y: i32, back: bool, dark: Rgb, light: Rgb) {
    let (top, detail, skin) = (look.top_color, look.detail_color, look.skin);
    let mut r = |x, row, w, h, color| s.rect(x, row + y, w, h, color);
    match look.top {
        Top::DressShirt | Top::PocketShirt | Top::PinstripeShirt => {
            if look.top == Top::PinstripeShirt {
                for x in [14, 16, 18, 20] {
                    r(x, 23, 1, 7, dark);
                }
            }
            if !back {
                r(14, 22, 2, 2, light);
                r(18, 22, 2, 2, light);
                r(14, 24, 1, 1, dark);
                r(19, 24, 1, 1, dark);
                r(16, 22, 2, 7, detail);
                r(17, 23, 1, 6, dk(detail, 0.25));
                r(16, 29, 1, 1, detail);
                if look.top == Top::PocketShirt {
                    r(19, 25, 2, 3, dark);
                    r(19, 24, 2, 1, rgb(0x5cd0e0));
                }
            }
            r(12, 30, 9, 1, LEATHER);
            if !back {
                r(16, 30, 2, 1, GOLD);
            }
        }
        Top::Pullover => {
            r(12, 29, 9, 1, dark);
            if !back {
                r(14, 22, 6, 1, detail);
                r(14, 23, 2, 1, detail);
                r(18, 23, 2, 1, detail);
                r(16, 23, 2, 1, light);
            }
        }
        Top::HalfZip => {
            r(12, 29, 9, 1, dark);
            r(13, 21, 8, 1, light);
            if !back {
                r(13, 22, 1, 2, light);
                r(20, 22, 1, 2, light);
                r(14, 22, 6, 1, detail);
                r(15, 23, 4, 1, detail);
                r(16, 24, 1, 4, LINEN);
            }
        }
        Top::Blazer | Top::SkirtSuit => {
            r(11, 30, 11, 1, dark);
            if back {
                r(16, 27, 1, 4, dark);
            } else {
                r(15, 23, 4, 5, detail);
                r(15, 22, 4, 1, skin);
                r(16, 23, 2, 1, skin);
                r(14, 22, 1, 4, light);
                r(19, 22, 1, 4, light);
                r(15, 26, 1, 2, light);
                r(18, 26, 1, 2, light);
                r(16, 28, 1, 2, dark);
                r(17, 28, 1, 1, GOLD);
            }
        }
        Top::Blouse => {
            if !back {
                r(14, 22, 2, 2, light);
                r(18, 22, 2, 2, light);
                r(16, 22, 2, 1, skin);
                r(16, 23, 1, 6, dark);
                r(19, 24, 2, 2, detail);
                r(19, 24, 1, 1, LINEN);
            }
            r(12, 30, 9, 1, LEATHER);
            if !back {
                r(16, 30, 2, 1, GOLD);
            }
        }
        Top::BeltedBlouse => {
            r(11, 30, 11, 1, top);
            r(12, 28, 9, 1, dark);
            if back {
                r(16, 22, 1, 6, dark);
            } else {
                r(14, 22, 2, 2, light);
                r(18, 22, 2, 2, light);
                r(16, 22, 2, 2, skin);
                r(16, 24, 1, 3, dark);
                r(17, 27, 3, 3, detail);
                r(18, 28, 1, 1, light);
                r(19, 30, 2, 4, light);
                r(19, 30, 1, 4, dark);
            }
        }
        Top::Sleeveless => {
            r(11, 22, 1, 2, skin);
            r(21, 22, 1, 2, skin);
            r(12, 29, 9, 1, detail);
            if !back {
                r(14, 22, 1, 1, GOLD);
                r(19, 22, 1, 1, GOLD);
                r(15, 23, 4, 1, GOLD);
                r(17, 24, 1, 1, GOLD);
                r(16, 29, 2, 1, GOLD);
            }
        }
        Top::StrapDress => {
            r(11, 22, 11, 2, skin);
            r(13, 22, 1, 2, top);
            r(19, 22, 1, 2, top);
            r(12, 29, 9, 1, light);
            if !back {
                r(15, 22, 4, 1, LINEN);
                r(18, 30, 1, 2, GOLD);
            }
        }
        _ => {}
    }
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
    match look.face {
        Face::Smirk | Face::Stubble => {
            s.rect(20, 12 + y, 3, 1, skin);
            s.rect(20, 11 + y, 3, 1, brow);
            s.rect(19, 12 + y, 1, 1, brow);
        }
        Face::Cool if !closed => {
            for x in [14, 20] {
                s.rect(x, 14 + y, 2, 1, skin_dark);
                s.rect(x, 15 + y, 2, 1, eye);
            }
        }
        _ => {}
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
        Face::Grin => {
            s.rect(16, 18 + y, 5, 1, rgb(0xffffff));
            s.rect(15, 18 + y, 1, 1, mouth);
            s.rect(21, 18 + y, 1, 1, mouth);
            s.rect(17, 19 + y, 3, 1, mouth);
        }
        Face::Smirk | Face::Cool => {
            s.rect(16, 19 + y, 3, 1, mouth);
            s.rect(19, 18 + y, 2, 1, mouth);
        }
        Face::Stubble => {
            let stubble = mix(skin, hair_dark, 0.75);
            s.rect(11, 17 + y, 2, 3, stubble);
            s.rect(12, 20 + y, 11, 1, stubble);
            s.rect(13, 21 + y, 9, 1, stubble);
            s.rect(22, 17 + y, 1, 3, stubble);
            s.rect(17, 20 + y, 2, 1, skin);
            s.rect(16, 18 + y, 5, 1, rgb(0xffffff));
            s.rect(15, 18 + y, 1, 1, mouth);
            s.rect(16, 19 + y, 4, 1, mouth);
            s.rect(21, 17 + y, 1, 1, mouth);
        }
        Face::Calm | Face::Freckles => s.rect(17, 19 + y, 2, 1, mouth),
    }
}

/// What falls behind the shoulders of the newer long hairstyles.
fn long_hair_behind(s: &mut Sprite, look: Look, y: i32, back: bool, dark: Rgb) {
    let mut r = |x, row, w, h| s.rect(x, row + y, w, h, dark);
    match look.hair {
        Hair::CenterPart => r(7, 10, 20, 17),
        Hair::Headband => {
            r(6, 10, 22, 14);
            r(7, 24, 20, 3);
        }
        Hair::Waves => r(6, 10, 22, 15),
        Hair::LongCurls => r(6, 10, 23, 17),
        // The shoulder on the left is on the right from behind.
        Hair::OverShoulder => r(if back { 18 } else { 6 }, 10, 10, 17),
        _ => {}
    }
}

/// The newer hairstyles. `false` for the others.
fn new_hairstyle(s: &mut Sprite, look: Look, y: i32, back: bool, dark: Rgb) -> bool {
    let hair = look.hair_color;
    let light = lt(hair, 0.28);
    let stubble = mix(look.skin, hair, 0.55);
    let mut r = |x, row, w, h, color| s.rect(x, row + y, w, h, color);
    let long = matches!(
        look.hair,
        Hair::CenterPart | Hair::OverShoulder | Hair::Headband | Hair::LongCurls | Hair::Waves
    );
    if long || look.hair == Hair::SweptBob {
        // A fuller crown, then the back of the head.
        r(13, 4, 9, 1, hair);
        r(11, 5, 13, 1, hair);
        r(9, 6, 16, 1, hair);
        r(8, 7, 18, 3, hair);
        r(14, 6, 6, 1, light);
        r(12, 7, 3, 1, light);
        if back {
            r(8, 10, 18, 10, hair);
            r(8, 10, 1, 10, dark);
        }
    }
    match look.hair {
        Hair::CenterPart => {
            let ends = lt(hair, 0.2);
            r(17, 4, 1, 5, dark);
            if back {
                r(7, 12, 20, 15, hair);
                r(7, 22, 20, 5, ends);
                for x in [7, 11, 16, 22] {
                    r(x, 12, 1, 15, dark);
                }
                r(8, 27, 18, 1, dark);
            } else {
                r(8, 10, 6, 1, hair);
                r(20, 10, 6, 1, hair);
                r(8, 11, 4, 2, hair);
                r(23, 11, 3, 2, hair);
                r(7, 13, 4, 9, hair);
                r(24, 13, 3, 9, hair);
                r(7, 22, 3, 5, ends);
                r(25, 22, 2, 5, ends);
                r(7, 11, 1, 16, dark);
                r(9, 12, 1, 9, light);
            }
        }
        Hair::OverShoulder => {
            if back {
                r(9, 18, 16, 2, dark);
                r(17, 12, 11, 13, hair);
                r(19, 25, 8, 2, hair);
                r(20, 27, 5, 1, dark);
                for x in [18, 22, 26] {
                    r(x, 14, 1, 11, dark);
                }
                r(24, 13, 1, 9, light);
            } else {
                r(8, 10, 12, 1, hair);
                r(8, 11, 7, 1, hair);
                r(8, 12, 4, 1, hair);
                r(24, 10, 2, 8, hair);
                r(6, 12, 5, 13, hair);
                r(6, 25, 4, 3, hair);
                r(6, 12, 1, 16, dark);
                r(9, 16, 1, 11, dark);
                r(8, 13, 1, 10, light);
                r(19, 7, 4, 1, light);
            }
        }
        Hair::Headband => {
            let band = lt(look.top_color, 0.12);
            if back {
                r(7, 11, 20, 13, hair);
                r(6, 20, 22, 5, hair);
                r(7, 25, 20, 2, dark);
                for x in [8, 13, 18, 24] {
                    r(x, 13, 1, 12, dark);
                }
                r(15, 12, 1, 10, light);
                r(11, 5, 12, 2, band);
            } else {
                r(8, 10, 13, 1, hair);
                r(9, 11, 7, 1, hair);
                r(23, 10, 3, 2, hair);
                r(7, 12, 4, 10, hair);
                r(6, 19, 4, 6, hair);
                r(7, 25, 3, 2, dark);
                r(24, 11, 3, 13, hair);
                r(25, 21, 3, 4, hair);
                r(7, 12, 1, 9, dark);
                r(9, 14, 1, 9, light);
                r(12, 9, 6, 1, dark);
                r(11, 5, 12, 2, band);
                r(9, 6, 3, 3, band);
                r(8, 8, 2, 4, band);
                r(23, 6, 2, 2, band);
                r(11, 5, 7, 1, lt(band, 0.4));
            }
        }
        Hair::LongCurls => {
            let braid = lt(hair, 0.55);
            for (i, row) in (9..27).step_by(3).enumerate() {
                let out = (i % 2) as i32;
                if back {
                    r(5 + out, row, 24 - 2 * out, 3, hair);
                    // Locks that swing from side to side.
                    for x in [8, 12, 16, 20, 24] {
                        r(x + 2 * out, row, 1, 2, dark);
                        r(x + 1, row + 2, 1, 1, dark);
                        r(x + 2 - 2 * out, row + 1, 1, 1, light);
                    }
                } else {
                    r(5 + out, row, 6 - out, 3, hair);
                    r(24, row, 4 + out, 3, hair);
                    r(6 + out, row, 2, 1, light);
                    r(25 + out, row, 2, 1, light);
                    r(8 - out, row + 2, 2, 1, dark);
                    r(26 - out, row + 2, 2, 1, dark);
                }
            }
            if !back {
                r(8, 10, 6, 1, hair);
                r(20, 10, 5, 1, hair);
                r(10, 11, 2, 1, hair);
                r(17, 8, 1, 2, dark);
            }
            for x in (10..25).step_by(3) {
                r(x, 6, 2, 1, braid);
                r(x + 1, 7, 2, 1, braid);
            }
        }
        Hair::Waves => {
            let streak = lt(mix(hair, rgb(0xe0a840), 0.55), 0.15);
            if back {
                r(6, 12, 22, 5, hair);
                r(7, 17, 20, 4, hair);
                r(6, 21, 22, 4, hair);
                r(8, 25, 18, 2, dark);
                for (x, row) in [(8, 13), (13, 17), (18, 14), (24, 16), (10, 21), (21, 21)] {
                    r(x, row, 1, 5, streak);
                    r(x + 2, row + 1, 1, 5, dark);
                }
            } else {
                r(18, 4, 1, 4, dark);
                r(8, 10, 7, 1, hair);
                r(8, 11, 4, 2, hair);
                r(21, 10, 5, 1, hair);
                r(24, 11, 2, 2, hair);
                r(7, 13, 4, 5, hair);
                r(6, 17, 4, 5, hair);
                r(7, 21, 4, 5, hair);
                r(24, 13, 3, 5, hair);
                r(25, 17, 3, 5, hair);
                r(24, 21, 3, 4, hair);
                r(11, 8, 1, 2, streak);
                r(9, 10, 1, 7, streak);
                r(8, 17, 1, 5, streak);
                r(9, 22, 1, 4, streak);
                r(23, 8, 1, 2, streak);
                r(25, 11, 1, 7, streak);
                r(26, 18, 1, 5, streak);
                r(7, 13, 1, 4, dark);
                r(6, 18, 1, 4, dark);
            }
        }
        Hair::SweptBob => {
            if back {
                r(7, 11, 20, 7, hair);
                r(6, 18, 22, 2, hair);
                r(5, 20, 3, 1, hair);
                r(26, 20, 3, 1, hair);
                r(8, 20, 18, 1, dark);
                for x in [11, 17, 22] {
                    r(x, 12, 1, 8, dark);
                }
            } else {
                r(8, 10, 15, 1, hair);
                r(8, 11, 10, 1, hair);
                r(8, 12, 5, 1, hair);
                r(24, 10, 3, 8, hair);
                r(24, 18, 4, 2, hair);
                r(26, 20, 3, 1, hair);
                r(7, 11, 4, 7, hair);
                r(6, 17, 5, 3, hair);
                r(5, 20, 4, 1, hair);
                r(7, 11, 1, 6, dark);
                r(14, 9, 7, 1, light);
                r(12, 10, 4, 1, light);
                r(18, 10, 5, 1, dark);
                r(9, 13, 1, 5, light);
            }
        }
        Hair::Quiff => {
            r(9, 9, 2, 6, stubble);
            r(23, 8, 2, 5, stubble);
            r(11, 2, 11, 1, hair);
            r(9, 3, 14, 1, hair);
            r(7, 4, 17, 3, hair);
            r(8, 7, 16, 1, hair);
            if back {
                r(9, 8, 16, 4, hair);
                r(9, 12, 16, 2, mix(stubble, hair, 0.5));
                r(9, 14, 16, 2, stubble);
                r(10, 16, 14, 1, stubble);
                r(10, 5, 9, 1, light);
                r(12, 7, 10, 1, dark);
            } else {
                r(7, 7, 7, 2, hair);
                r(7, 9, 4, 2, hair);
                r(14, 8, 10, 1, dark);
                r(11, 3, 8, 1, light);
                r(9, 5, 8, 1, light);
                r(8, 7, 3, 1, light);
                r(13, 6, 9, 1, dark);
            }
        }
        Hair::Fade | Hair::Crew => {
            let tall = look.hair == Hair::Fade;
            r(9, 8, 2, 6, stubble);
            r(24, 8, 1, 4, stubble);
            r(10, 7, 14, 1, hair);
            r(11, 6, 13, 1, hair);
            r(12, 5, 11, 1, hair);
            if back {
                r(9, 8, 16, 4, hair);
                r(9, 12, 16, 2, mix(stubble, hair, 0.5));
                r(9, 14, 16, 2, stubble);
                r(10, 16, 14, 1, stubble);
            } else {
                r(10, 8, 2, 2, hair);
                r(23, 8, 1, 2, hair);
            }
            if tall {
                for (x, row) in [(10, 5), (12, 3), (15, 2), (18, 3), (21, 4)] {
                    r(x, row, 3, 5, hair);
                    r(x + 1, row, 1, 2, light);
                    r(x + 2, row + 3, 1, 2, dark);
                }
                if !back {
                    r(10, 8, 14, 1, hair);
                    r(12, 9, 3, 1, hair);
                    r(18, 9, 2, 1, hair);
                }
            } else {
                for x in [12, 15, 18, 21] {
                    r(x, 5, 1, 1, light);
                    r(x + 1, 6, 1, 1, dark);
                }
            }
        }
        Hair::SideSwept => {
            r(12, 3, 9, 1, hair);
            r(10, 4, 13, 1, hair);
            r(9, 5, 15, 2, hair);
            r(8, 7, 17, 3, hair);
            if back {
                r(9, 10, 16, 7, hair);
                r(10, 17, 14, 1, dark);
                r(9, 10, 2, 7, dark);
                r(18, 5, 1, 6, dark);
                r(13, 6, 4, 1, light);
            } else {
                r(8, 10, 14, 1, hair);
                r(8, 11, 10, 1, hair);
                r(8, 12, 5, 1, hair);
                r(8, 13, 2, 2, hair);
                r(24, 10, 1, 4, hair);
                r(19, 4, 1, 2, dark);
                r(17, 6, 2, 2, dark);
                r(14, 8, 3, 1, dark);
                r(12, 6, 4, 1, light);
                r(10, 8, 3, 1, light);
                r(20, 7, 3, 1, light);
            }
        }
        Hair::ShortWaves => {
            r(9, 5, 16, 5, hair);
            for (x, row) in [(10, 4), (13, 3), (17, 3), (21, 4), (8, 7), (23, 7)] {
                r(x, row, 4, 3, hair);
                r(x + 1, row, 2, 1, light);
                r(x + 3, row + 1, 1, 2, dark);
            }
            if back {
                r(8, 10, 18, 6, hair);
                r(10, 16, 14, 2, dark);
                for (x, row) in [(10, 10), (15, 9), (20, 11), (12, 13), (18, 14), (23, 13)] {
                    r(x, row, 2, 1, light);
                    r(x, row + 1, 3, 1, dark);
                }
            } else {
                r(8, 10, 3, 5, hair);
                r(24, 10, 2, 4, hair);
                r(11, 10, 4, 1, hair);
                r(18, 10, 5, 1, hair);
                r(21, 11, 3, 1, hair);
                r(15, 7, 1, 2, dark);
                r(12, 9, 2, 1, light);
                r(19, 8, 3, 1, light);
                r(8, 12, 1, 3, dark);
            }
        }
        _ => return false,
    }
    true
}

fn hairstyle(s: &mut Sprite, look: Look, y: i32, back: bool, dark: Rgb) {
    if new_hairstyle(s, look, y, back, dark) {
        return;
    }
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
                _ => {}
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
        let frame = match look.frames {
            Frames::Dark | Frames::CatEye => rgb(0x33283c),
            Frames::Clear => rgb(0xaca8bc),
            Frames::Gold => rgb(0xb88448),
            Frames::Red => rgb(0x981c3c),
        };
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
        if look.frames == Frames::CatEye {
            r(11, 12, 4, 1, frame);
            r(21, 12, 4, 1, frame);
            r(11, 13, 1, 1, frame);
            r(24, 13, 1, 1, frame);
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
