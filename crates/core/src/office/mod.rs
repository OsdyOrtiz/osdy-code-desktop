//! Osdy Office: one isometric pixel-art office per open agent session.
//!
//! [`art`] draws the sprites, [`world`] decides who is where and in what
//! order everything is painted, and [`conversation`] picks what the side panel
//! shows of a session. Positions are in tiles (32×16 px): `x` grows
//! right and down, `y` grows left and down, and heights are in pixels.

pub mod art;
pub mod conversation;
mod counts;
pub use counts::counts_text;
pub mod world;

use serde::{Deserialize, Serialize};

/// An sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hair {
    Short,
    Spiky,
    Bob,
    Long,
    Ponytail,
    Bun,
    Curly,
    Shaved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Top {
    TShirt,
    Shirt,
    Hoodie,
    Suit,
    LabCoat,
    Overalls,
    Dress,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Face {
    Calm,
    Smile,
    Serious,
    Freckles,
    Beard,
}

/// Everything the character creator can change about a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Look {
    pub woman: bool,
    pub skin: Rgb,
    pub hair: Hair,
    pub hair_color: Rgb,
    pub face: Face,
    pub top: Top,
    pub top_color: Rgb,
    pub legs_color: Rgb,
    /// The tie, or what shows under a lab coat.
    pub detail_color: Rgb,
    pub glasses: bool,
    pub headphones: bool,
    pub cap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pose {
    Idle,
    /// Idle with the eyes closed.
    Blink,
    Walk,
    /// Seated, hands on the keyboard.
    Type,
    Sit,
    /// Seated with a hand up: the session needs the user.
    RaiseHand,
}

/// Wall, floor and wood colours of an office.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Theme {
    Night,
    Day,
    Forest,
    Sea,
    Cherry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prop {
    /// The boss's desk: its front faces the viewer.
    BossDesk,
    /// A subagent's desk: its screen faces the viewer. `screen` is `None`
    /// while nobody works there, or one of [`art::SCREEN_FRAMES`] frames.
    Desk {
        screen: Option<u8>,
    },
    /// A chair seen from the front (the boss's).
    BossChair,
    /// A chair seen from behind.
    Chair,
    Sofa,
    Plant,
    Rug,
    Server,
    Arcade,
    Trophy,
    WaterCooler,
}

/// A drawing the app can cache: equal keys always draw equal pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpriteKey {
    /// The floor and back walls of an office of [`world::OFFICE_SIZE`] tiles.
    Room { theme: Theme, accent: Rgb },
    /// `accent` is the office's own colour (chairs, rug, mugs).
    Prop {
        prop: Prop,
        theme: Theme,
        accent: Rgb,
    },
    Person {
        look: Look,
        pose: Pose,
        /// 0..4 for [`Pose::Walk`], 0..2 for the others.
        frame: u8,
        /// Seen from behind.
        back: bool,
        /// Mirrored, facing left.
        flip: bool,
    },
    /// The soft shadow under someone standing.
    Shadow,
}
