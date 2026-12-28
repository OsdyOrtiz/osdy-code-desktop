use super::Characters;
use crate::office::{Face, Hair, Look, Rgb, Theme, Top};

pub(super) const PALETTES: [(Theme, Rgb); 8] = [
    (Theme::Night, rgb(0x58c8d0)),
    (Theme::Day, rgb(0xb83c5c)),
    (Theme::Forest, rgb(0x3c7c60)),
    (Theme::Sea, rgb(0x3a8aa8)),
    (Theme::Cherry, rgb(0xa84868)),
    (Theme::Night, rgb(0xd08830)),
    (Theme::Day, rgb(0x6858a8)),
    (Theme::Sea, rgb(0x3c8c6c)),
];

const fn rgb(hex: u32) -> Rgb {
    Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const SKIN: [Rgb; 5] = [
    rgb(0xffe0c2),
    rgb(0xf6c79b),
    rgb(0xe0a070),
    rgb(0xb8764a),
    rgb(0x8a5234),
];
const HAIR: [Rgb; 6] = [
    rgb(0x2b2230),
    rgb(0x5a3524),
    rgb(0x9a5a2c),
    rgb(0xe0a840),
    rgb(0xc8482c),
    rgb(0xb8b4c8),
];

impl Default for Characters {
    fn default() -> Self {
        let osdy = Look {
            woman: false,
            skin: SKIN[1],
            hair: Hair::Short,
            hair_color: HAIR[0],
            face: Face::Beard,
            top: Top::Suit,
            top_color: rgb(0x3c4c8c),
            legs_color: rgb(0x2c3460),
            detail_color: rgb(0xe8a030),
            glasses: false,
            headphones: false,
            cap: false,
        };
        let lisha = Look {
            woman: true,
            skin: SKIN[2],
            hair: Hair::Long,
            hair_color: HAIR[1],
            face: Face::Smile,
            top_color: rgb(0xb83c5c),
            legs_color: rgb(0x5c2440),
            detail_color: rgb(0xf0d070),
            ..osdy
        };
        let bruno = Look {
            skin: SKIN[4],
            hair: Hair::Shaved,
            face: Face::Smile,
            top_color: rgb(0x3c7c60),
            legs_color: rgb(0x28483c),
            detail_color: rgb(0xf4f0ea),
            glasses: true,
            ..osdy
        };
        let explore = Look {
            woman: true,
            skin: SKIN[3],
            hair: Hair::Curly,
            face: Face::Smile,
            top: Top::Hoodie,
            top_color: rgb(0x4aa06c),
            legs_color: rgb(0x6c5440),
            detail_color: rgb(0x4aa06c),
            ..osdy
        };
        let worker = Look {
            hair: Hair::Spiky,
            hair_color: HAIR[3],
            face: Face::Calm,
            top: Top::Overalls,
            top_color: rgb(0xf0a030),
            legs_color: rgb(0x3c68b0),
            detail_color: rgb(0xf0a030),
            headphones: true,
            ..osdy
        };
        let verify = Look {
            woman: true,
            skin: SKIN[0],
            hair: Hair::Bun,
            hair_color: HAIR[4],
            face: Face::Serious,
            top: Top::LabCoat,
            top_color: rgb(0xf0f0f8),
            legs_color: rgb(0x50507c),
            detail_color: rgb(0x58a8b8),
            glasses: true,
            ..osdy
        };
        let reviewer = Look {
            woman: true,
            skin: SKIN[4],
            hair: Hair::Bob,
            hair_color: HAIR[5],
            face: Face::Serious,
            top: Top::Shirt,
            top_color: rgb(0x8a70d0),
            legs_color: rgb(0x443458),
            detail_color: rgb(0xe8b050),
            glasses: true,
            ..osdy
        };
        let other = Look {
            skin: SKIN[2],
            hair_color: HAIR[2],
            face: Face::Freckles,
            top: Top::TShirt,
            top_color: rgb(0x58a8b8),
            legs_color: rgb(0x38586c),
            detail_color: rgb(0x58a8b8),
            cap: true,
            ..osdy
        };
        Self {
            bosses: vec![
                osdy,
                lisha,
                bruno,
                Look {
                    hair: Hair::Bob,
                    hair_color: HAIR[0],
                    skin: SKIN[0],
                    top_color: rgb(0x3a8aa8),
                    legs_color: rgb(0x284c68),
                    glasses: true,
                    ..lisha
                },
                Look {
                    hair: Hair::Spiky,
                    hair_color: HAIR[4],
                    face: Face::Freckles,
                    skin: SKIN[0],
                    top_color: rgb(0xa84868),
                    legs_color: rgb(0x5c2c44),
                    ..osdy
                },
                Look {
                    hair: Hair::Curly,
                    skin: SKIN[4],
                    top_color: rgb(0xd08830),
                    legs_color: rgb(0x6c4424),
                    ..lisha
                },
                Look {
                    hair: Hair::Short,
                    hair_color: HAIR[5],
                    skin: SKIN[1],
                    top_color: rgb(0x6858a8),
                    legs_color: rgb(0x3c3464),
                    ..bruno
                },
                Look {
                    hair: Hair::Ponytail,
                    hair_color: HAIR[3],
                    skin: SKIN[1],
                    top_color: rgb(0x3c8c6c),
                    legs_color: rgb(0x285444),
                    ..lisha
                },
            ],
            roles: [explore, worker, verify, reviewer, other],
        }
    }
}
