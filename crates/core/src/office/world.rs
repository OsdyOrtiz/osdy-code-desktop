//! Who is in each office, where they walk and what is painted, in order.

use serde::{Deserialize, Serialize};

use super::{Look, Pose, Prop, Rgb, SpriteKey, Theme, art::SCREEN_FRAMES};
use cast::PALETTES;
pub use cast::{CLOTH, HAIR, MAX_NAME, SKIN, valid_name};
use layout::{Tile, cell, project};
use people::{SEATS, Team};

mod cast;
mod layout;
mod people;
#[cfg(test)]
mod tests;

/// An office's floor, in tiles.
pub const OFFICE_SIZE: (u32, u32) = (8, 7);
/// The back walls' height, in pixels.
pub const WALL_HEIGHT: u32 = 44;
/// Subagents that can sit and work at once in an office.
pub const DESKS: usize = 5;

const SIGN_HEIGHT: i32 = WALL_HEIGHT as i32 + 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Explorer,
    Worker,
    Verifier,
    Reviewer,
    Other,
}

impl Role {
    /// In declaration order.
    pub const ALL: [Role; 5] = [
        Role::Explorer,
        Role::Worker,
        Role::Verifier,
        Role::Reviewer,
        Role::Other,
    ];
}

pub fn role_of(agent_name: &str) -> Role {
    match agent_name.strip_prefix("gentle-ai-").unwrap_or(agent_name) {
        "explore" => Role::Explorer,
        "worker" | "jd-fix-agent" => Role::Worker,
        "verify" => Role::Verifier,
        name if name.starts_with("jd-judge-") || name.starts_with("review-") => Role::Reviewer,
        _ => Role::Other,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionState {
    pub id: String,
    pub started: bool,
    pub running: bool,
    pub needs_you: bool,
    pub helpers: Vec<HelperState>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelperState {
    pub id: String,
    pub agent: String,
    pub queued: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Characters {
    pub bosses: Vec<Look>,
    /// One per boss.
    pub boss_names: Vec<String>,
    /// Indexed by [`Role`], in declaration order.
    pub roles: [Look; 5],
    pub role_names: [String; 5],
}

/// One of the [`Characters`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastMember {
    Boss(usize),
    Role(Role),
}

pub struct World {
    characters: Characters,
    offices: Vec<Office>,
    columns: usize,
    /// How far the overview is scrolled from its centre, in device pixels.
    pan: (f32, f32),
    seconds: f64,
    synced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: SpriteKey,
    /// The sprite's anchor in logical scene pixels, before applying the camera.
    pub at: (i32, i32),
    pub dimmed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Camera {
    /// Whole device pixels per logical art pixel.
    pub scale: u32,
    /// In logical art pixels; add it before scaling.
    pub origin: (i32, i32),
}

struct Office {
    id: String,
    boss: Option<usize>,
    palette: usize,
    started: bool,
    running: bool,
    needs_you: bool,
    team: Team,
}

impl World {
    pub fn new(characters: Characters) -> Self {
        Self {
            characters,
            offices: Vec::new(),
            columns: 1,
            pan: (0., 0.),
            seconds: 0.,
            synced: false,
        }
    }

    pub fn characters(&self) -> &Characters {
        &self.characters
    }

    pub fn set_characters(&mut self, characters: Characters) {
        self.characters = characters;
        let mut uses = vec![0; self.characters.bosses.len()];
        for office in &mut self.offices {
            if let Some(count) = office.boss.and_then(|i| uses.get_mut(i)) {
                *count += 1;
            } else {
                office.boss = None;
            }
        }
        for office in self
            .offices
            .iter_mut()
            .filter(|office| office.boss.is_none())
        {
            office.boss = assign(&mut uses);
        }
    }

    pub fn sync(&mut self, sessions: &[SessionState]) {
        let mut previous = std::mem::take(&mut self.offices);
        previous.retain(|office| sessions.iter().any(|state| state.id == office.id));
        let mut bosses = vec![0; self.characters.bosses.len()];
        let mut palettes = [0; PALETTES.len()];
        for office in &previous {
            if let Some(i) = office.boss {
                bosses[i] += 1;
            }
            palettes[office.palette] += 1;
        }
        self.offices.reserve(sessions.len());
        for state in sessions {
            let mut office = match previous.iter().position(|office| office.id == state.id) {
                Some(i) => previous.swap_remove(i),
                None => Office {
                    id: state.id.clone(),
                    boss: assign(&mut bosses),
                    palette: assign(&mut palettes).expect("at least one office palette"),
                    started: false,
                    running: false,
                    needs_you: false,
                    team: Team::default(),
                },
            };
            office.started = state.started;
            office.running = state.running;
            office.needs_you = state.needs_you;
            if state.started {
                office.team.sync(&state.helpers, !self.synced);
            } else {
                office.team = Team::default();
            }
            self.offices.push(office);
        }
        self.synced = true;
    }

    pub fn step(&mut self, dt: f32) {
        if dt <= 0. || dt.is_nan() || self.offices.is_empty() {
            return;
        }
        let dt = dt.min(0.1);
        self.seconds += f64::from(dt);
        for office in &mut self.offices {
            if office.team.is_moving() {
                office.team.step(dt);
            }
        }
    }

    /// Apply the end of each walk without animating or advancing the clock.
    pub fn settle_motion(&mut self) {
        self.seconds = 0.;
        for office in &mut self.offices {
            office.team.settle_motion();
        }
    }

    /// Helpers assigned a desk, including any still on their way to it.
    pub fn working_helpers(&self, id: &str) -> usize {
        self.office_index(id)
            .map_or(0, |i| self.offices[i].team.working())
    }

    pub fn is_moving(&self) -> bool {
        self.offices.iter().any(|office| office.team.is_moving())
    }

    pub fn boss(&self, id: &str) -> Option<usize> {
        self.office_index(id).and_then(|i| self.offices[i].boss)
    }

    pub fn set_boss(&mut self, id: &str, boss: usize) {
        if boss < self.characters.bosses.len()
            && let Some(i) = self.office_index(id)
        {
            self.offices[i].boss = Some(boss);
        }
    }

    /// Move the overview by device pixels. [`Self::place`] applies it, only as
    /// far as its edges and only if it doesn't fit.
    pub fn scroll(&mut self, by: (f32, f32)) {
        self.pan.0 += by.0;
        self.pan.1 += by.1;
    }

    pub fn place(&mut self, viewport: (f32, f32), focus: Option<&str>, max_scale: u32) -> Camera {
        let focus = focus.and_then(|id| self.office_index(id));
        let (columns, camera) = layout::place(
            self.offices.len(),
            viewport,
            focus,
            max_scale,
            &mut self.pan,
        );
        self.columns = columns;
        camera
    }

    pub fn hit(&self, camera: &Camera, point: (f32, f32)) -> Option<&str> {
        self.offices.iter().enumerate().find_map(|(i, office)| {
            layout::hit(camera, point, cell(i, self.columns)).then_some(office.id.as_str())
        })
    }

    pub fn draw_list(&self, focus: Option<&str>) -> Vec<Item> {
        let focus = focus.and_then(|id| self.office_index(id));
        let mut items = Vec::new();
        let mut rugs = Vec::new();
        let mut objects = Vec::new();
        for foreground in [false, true] {
            for (i, office) in self.offices.iter().enumerate() {
                if (focus == Some(i)) != foreground {
                    continue;
                }
                let at = cell(i, self.columns);
                let dimmed = !office.started || (focus.is_some() && !foreground);
                let (theme, accent) = PALETTES[office.palette];
                items.push(Item {
                    key: SpriteKey::Room { theme, accent },
                    at,
                    dimmed,
                });
                rugs.push(Item {
                    key: prop_key(Prop::Rug, theme, accent),
                    at: translate(at, project((0.1, 0.8), 0.)),
                    dimmed,
                });
                office.draw(at, dimmed, &self.characters, self.seconds, &mut objects);
            }
            items.append(&mut rugs);
            objects.sort_by(|a, b| a.0.total_cmp(&b.0));
            items.extend(objects.drain(..).map(|(_, item)| item));
        }
        items
    }

    pub fn sign(&self, id: &str) -> Option<(i32, i32)> {
        let i = self.office_index(id)?;
        Some(translate(cell(i, self.columns), (0, -SIGN_HEIGHT)))
    }

    pub fn helper_tags(&self, id: &str) -> Vec<(String, (i32, i32))> {
        let Some(i) = self.office_index(id) else {
            return Vec::new();
        };
        let room = cell(i, self.columns);
        self.offices[i]
            .team
            .visible()
            .map(|h| (h.id.clone(), translate(room, project(h.at, -3.))))
            .collect()
    }

    fn office_index(&self, id: &str) -> Option<usize> {
        self.offices.iter().position(|office| office.id == id)
    }
}

impl Office {
    fn draw(
        &self,
        room: (i32, i32),
        dimmed: bool,
        characters: &Characters,
        seconds: f64,
        objects: &mut Vec<(f32, Item)>,
    ) {
        let (theme, accent) = PALETTES[self.palette];
        let mut push = |key, at, depth| {
            let at = translate(room, at);
            objects.push((room.1 as f32 / 8. + depth, Item { key, at, dimmed }));
        };
        let mut put = |prop, at, depth| push(prop_key(prop, theme, accent), project(at, 0.), depth);
        put(Prop::BossChair, (0.9, 0.6), 1.8);
        put(Prop::BossDesk, (0.4, 1.8), 3.55);
        put(Prop::Plant, (0., 0.), 1.);
        put(Prop::Sofa, (0.2, 4.6), 6.4);
        let decor = [Prop::Server, Prop::Arcade, Prop::Trophy, Prop::WaterCooler];
        put(decor[self.palette % decor.len()], (6.6, 5.2), 12.8);
        let tick = (seconds * 3.) as usize;
        for (i, (x, y)) in SEATS.into_iter().enumerate() {
            let screen = self
                .team
                .screen_on(i)
                .then(|| ((tick + self.palette * DESKS + i) % usize::from(SCREEN_FRAMES)) as u8);
            put(Prop::Desk { screen }, (x, y), x + y + 1.35);
            // Seat depth is x + y + 2.7; paint the chair back over the sitter.
            put(Prop::Chair, (x + 0.4, y + 0.85), x + y + 2.8);
        }
        let mut actor = |look, id: &str, at: Tile, (pose, back, flip, lift)| {
            let depth = at.0 + at.1 + lift;
            let walking = pose == Pose::Walk;
            let at = project(at, if walking { 0. } else { 6. });
            if walking {
                push(SpriteKey::Shadow, at, depth);
            }
            let phase = id
                .bytes()
                .fold(0u32, |n, b| n.wrapping_mul(31).wrapping_add(u32::from(b)));
            let time = seconds + f64::from(phase % 9000) / 1000.;
            let (rate, count) = match pose {
                Pose::Walk => (7., 4.),
                Pose::Type => (5., 2.),
                _ => (1.6, 2.),
            };
            let frame = ((time * rate).floor() % count) as u8;
            push(
                SpriteKey::Person {
                    look,
                    pose,
                    frame,
                    back,
                    flip,
                },
                at,
                depth,
            );
        };
        if self.started
            && let Some(i) = self.boss
        {
            let pose = if self.needs_you {
                Pose::RaiseHand
            } else if self.running || !self.team.is_empty() {
                Pose::Type
            } else {
                Pose::Sit
            };
            actor(
                characters.bosses[i],
                &self.id,
                (1.4, 1.25),
                (pose, false, true, 0.7),
            );
        }
        for helper in self.team.visible() {
            actor(
                characters.roles[helper.role as usize],
                &helper.id,
                helper.at,
                helper.appearance(),
            );
        }
    }
}

/// What surrounds someone in the character creator, in painting order, and
/// where they stand or sit.
pub fn preview_set(pose: Pose) -> (Vec<Item>, (i32, i32)) {
    const AT: Tile = (1.9, 1.9);
    const ACCENT: Rgb = Rgb(0x58, 0x68, 0xa8);
    let theme = Theme::Day;
    let item = |key, at| Item {
        key,
        at,
        dimmed: false,
    };
    let prop = |prop, tile| item(prop_key(prop, theme, ACCENT), project(tile, 0.));
    let room = SpriteKey::Room {
        theme,
        accent: ACCENT,
    };
    let mut items = vec![item(room, (0, 0)), prop(Prop::Rug, (0.1, 0.8))];
    // Seats keep the offsets they have from their sitter in an office.
    let lift = match pose {
        Pose::Sit => {
            items.push(prop(Prop::Sofa, (AT.0 - 0.8, AT.1 - 0.75)));
            6.
        }
        Pose::Type | Pose::RaiseHand => {
            items.push(prop(Prop::BossChair, (AT.0 - 0.5, AT.1 - 0.65)));
            6.
        }
        Pose::Idle | Pose::Blink | Pose::Walk | Pose::Drink | Pose::Read | Pose::Write => {
            items.push(item(SpriteKey::Shadow, project(AT, 0.)));
            0.
        }
    };
    (items, project(AT, lift))
}

fn assign(uses: &mut [usize]) -> Option<usize> {
    let (i, count) = uses
        .iter_mut()
        .enumerate()
        .min_by_key(|(_, count)| **count)?;
    *count += 1;
    Some(i)
}

fn translate(a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
    (a.0 + b.0, a.1 + b.1)
}

fn prop_key(prop: Prop, theme: Theme, accent: Rgb) -> SpriteKey {
    SpriteKey::Prop {
        prop,
        theme,
        accent,
    }
}
