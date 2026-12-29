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
    /// Long and straight, parted in the middle, with lighter ends.
    CenterPart,
    /// Long, all on one shoulder.
    OverShoulder,
    /// Long, held by a band of the clothes' colour.
    Headband,
    /// Long curls under a braided band.
    LongCurls,
    /// Long waves with light streaks.
    Waves,
    /// A bob with a swept fringe and turned-out ends.
    SweptBob,
    /// Swept up and to one side over shaved sides.
    Quiff,
    /// Brushed up over shaved sides.
    Fade,
    /// Very short, with a high forehead.
    Crew,
    SideSwept,
    ShortWaves,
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
    /// Open, over a blouse of the detail colour.
    Blazer,
    /// A blazer with a checked skirt.
    SkirtSuit,
    /// With a brooch, a belt and striped trousers.
    Blouse,
    BeltedBlouse,
    /// With a belt of the detail colour.
    Sleeveless,
    /// Long, with thin straps.
    StrapDress,
    /// A shirt with a collar of its own colour, a tie and a belt.
    DressShirt,
    /// The same with a pen in its pocket.
    PocketShirt,
    /// The same with thin stripes.
    PinstripeShirt,
    /// Over a shirt of the detail colour.
    Pullover,
    HalfZip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Face {
    Calm,
    Smile,
    Serious,
    Freckles,
    Beard,
    /// A wide smile that shows the teeth.
    Grin,
    /// A half smile and a raised eyebrow.
    Smirk,
    /// Half-closed eyes.
    Cool,
    /// A short trimmed beard and a half smile.
    Stubble,
}

/// What the glasses are made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frames {
    #[default]
    Dark,
    Clear,
    Gold,
    Red,
    CatEye,
}

impl Frames {
    fn is_dark(&self) -> bool {
        *self == Self::Dark
    }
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
    /// The tie, a belt, or what shows under the clothes.
    pub detail_color: Rgb,
    pub glasses: bool,
    pub headphones: bool,
    pub cap: bool,
    /// How the glasses look. Dark ones aren't written, so files saved before
    /// there were others stay the same.
    #[serde(default, skip_serializing_if = "Frames::is_dark")]
    pub frames: Frames,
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
    /// Standing with a cup. Always seen from the front.
    Drink,
    /// Standing with some notes in both hands. Always seen from the front.
    Read,
    /// Standing, with a marker on the whiteboard. Always seen from behind.
    Write,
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

/// A room of [`art::ANNEX_SIZE`] tiles joined to an office. `Meeting` and
/// `Archive` open on their `y = 0` edge, `Arcade` and `Lounge` on `x = 0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Annex {
    Meeting,
    Archive,
    Arcade,
    Lounge,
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
    /// 0 idle, 1 to 3 brewing, 4 only steam.
    Coffee {
        frame: u8,
    },
    /// 0 idle, 1 to 4 as the page comes out.
    Printer {
        frame: u8,
    },
    /// Against the left wall. `drawing` is 0 or 1, and `step` goes from 0
    /// (wiped) to 6 (complete).
    Whiteboard {
        drawing: u8,
        step: u8,
    },
    /// A whole annex: floor, exposed wall and furniture, anchored at its back
    /// floor corner and painted before the people in it. `frame` is 0 while
    /// nobody uses it, 1 to 3 otherwise.
    Annex {
        room: Annex,
        frame: u8,
    },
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
