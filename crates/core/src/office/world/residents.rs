//! Each person of an office: where they are and what they look like there.

use super::{
    CastMember, Characters,
    routes::{Place, Route},
};
use crate::office::{Annex, Face, Frames, Hair, Look, Pose, Prop, Rgb, Top};

/// The teammates of an office, by their place in its team.
pub(super) const RESIDENTS: usize = 5;
/// Five at the desks and two on the sofa: whoever isn't a teammate visits.
pub(super) const PEOPLE: usize = RESIDENTS + VISITORS.len();

const VISITORS: [(&str, Look); 2] = [
    (
        "Gael",
        Look {
            woman: false,
            skin: Rgb(0xe0, 0xa0, 0x70),
            hair: Hair::Shaved,
            hair_color: Rgb(0xb8, 0xb4, 0xc8),
            face: Face::Calm,
            top: Top::TShirt,
            top_color: Rgb(0xc8, 0x3c, 0x50),
            legs_color: Rgb(0x4c, 0x4c, 0x60),
            detail_color: Rgb(0xf4, 0xf0, 0xea),
            glasses: false,
            headphones: false,
            cap: false,
            frames: Frames::Dark,
        },
    ),
    (
        "Sol",
        Look {
            woman: true,
            skin: Rgb(0xff, 0xe0, 0xc2),
            hair: Hair::Ponytail,
            hair_color: Rgb(0x4a, 0x8a, 0xd8),
            face: Face::Freckles,
            top: Top::Overalls,
            top_color: Rgb(0xe0, 0xb0, 0x30),
            legs_color: Rgb(0x50, 0x50, 0x7c),
            detail_color: Rgb(0xf4, 0xf0, 0xea),
            glasses: false,
            headphones: false,
            cap: false,
            frames: Frames::Dark,
        },
    ),
];

/// The name and look of person `who` of an office with these `teammates`.
pub(super) fn person<'a>(
    characters: &'a Characters,
    teammates: &[CastMember; RESIDENTS],
    who: usize,
) -> (&'a str, Look) {
    match teammates.get(who) {
        Some(member) => (characters.name(*member), *characters.look(*member)),
        None => VISITORS[who - RESIDENTS],
    }
}

/// The rooms joined to an office's left and right.
pub(super) const fn annexes(palette: usize) -> [Annex; 2] {
    match palette % 3 {
        0 => [Annex::Meeting, Annex::Arcade],
        1 => [Annex::Archive, Annex::Lounge],
        _ => [Annex::Meeting, Annex::Lounge],
    }
}

pub(super) struct Person {
    /// Where they are, or where they are walking to. `None` while away.
    pub(super) place: Option<Place>,
    /// The place they were at before this one.
    pub(super) last: Option<Place>,
    pub(super) at: (f32, f32),
    pub(super) route: Route,
    /// Tiles per second.
    pub(super) speed: f32,
    /// When they got here, by the office's clock.
    pub(super) since: f64,
    /// When they are ready to go somewhere else.
    pub(super) until: f64,
}

impl Person {
    pub(super) fn away() -> Self {
        Self {
            place: None,
            last: None,
            at: Place::Door.tile(),
            route: Route::default(),
            speed: 0.,
            since: 0.,
            until: 0.,
        }
    }

    pub(super) fn is_walking(&self) -> bool {
        !self.route.is_over()
    }

    /// The pose, whether it is seen from behind and mirrored, and how much
    /// nearer than their feet they count for the painting order. `stay` is
    /// how long they have been here.
    pub(super) fn appearance(
        &self,
        working: bool,
        stay: f64,
        decor: Prop,
        right: Annex,
    ) -> (Pose, bool, bool, f32) {
        if let Some((x, y)) = self.route.heading() {
            let (dx, dy) = (x - self.at.0, y - self.at.1);
            let (back, flip) = if dx.abs() > dy.abs() {
                (dx < 0., dx < 0.)
            } else {
                (dy < 0., dy > 0.)
            };
            return (Pose::Walk, back, flip, 0.5);
        }
        let drink = if stay < 3. {
            (Pose::Idle, true, false, 0.5)
        } else {
            (Pose::Drink, false, false, 0.5)
        };
        match self.place {
            Some(Place::Desk(_)) if working => (Pose::Type, true, false, 0.75),
            Some(Place::Desk(_)) => (Pose::Sit, true, false, 0.75),
            Some(Place::Sofa(_)) => (Pose::Sit, false, true, 0.8),
            Some(Place::RightAnnex) if right == Annex::Arcade => (Pose::Type, true, false, 0.8),
            Some(Place::RightAnnex) => (Pose::Sit, false, true, 0.8),
            Some(Place::LeftAnnex) => (Pose::Read, false, true, 0.5),
            Some(Place::Coffee) => drink,
            Some(Place::Decor) if decor == Prop::WaterCooler => drink,
            Some(Place::Decor) => (Pose::Idle, true, false, 0.5),
            Some(Place::Printer) if stay < 4.6 => (Pose::Idle, true, false, 0.5),
            Some(Place::Printer) => (Pose::Read, false, false, 0.5),
            Some(Place::Whiteboard) if stay < 6.2 => (Pose::Write, true, true, 0.5),
            Some(Place::Whiteboard) => (Pose::Idle, true, true, 0.5),
            // Look around.
            _ => (Pose::Idle, false, (stay / 2.4) as u64 % 2 == 1, 0.5),
        }
    }
}
