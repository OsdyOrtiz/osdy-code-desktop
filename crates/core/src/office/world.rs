//! Who is in each office, where they walk and what is painted, in order.

use serde::{Deserialize, Serialize};

use super::{Look, Pose, Prop, Rgb, SpriteKey, Theme, art::SCREEN_FRAMES};
use cast::PALETTES;
pub use cast::{CLOTH, HAIR, MAX_NAME, SKIN, valid_name};
use layout::{ANNEXES, Tile, cell, project};
pub use lineup::Lineup;
use people::{Crew, Team};
use residents::{annexes, person};
use routes::{Place, SEATS};

mod cast;
mod layout;
mod lineup;
mod people;
mod residents;
mod routes;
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
    /// By their number in the characters file. Only [`Self::BOSSES`] are
    /// given to new offices, but anyone can be a boss or a teammate.
    pub bosses: Vec<Look>,
    /// One per look.
    pub boss_names: Vec<String>,
    /// The teammates an office starts with, whatever task each one has. The
    /// file names them by [`Role`], in declaration order.
    pub roles: [Look; 5],
    pub role_names: [String; 5],
}

/// One of the [`Characters`], by their key in the characters file.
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

/// What each session keeps in every view of its office: its people, its
/// colours and rooms, and who has each task.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assignments(Vec<Assignment>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Assignment {
    id: String,
    lineup: Lineup,
    palette: usize,
    crew: Crew,
}

impl Assignments {
    /// Drop the closed sessions, give the new ones what is least used and
    /// everyone's tasks to someone.
    fn sync(&mut self, sessions: &[SessionState]) {
        let mut previous = std::mem::take(&mut self.0);
        previous.retain(|kept| sessions.iter().any(|state| state.id == kept.id));
        let mut bosses = Characters::BOSSES.map(|boss| {
            let theirs = previous.iter().filter(|kept| kept.lineup.boss == boss);
            theirs.count()
        });
        let mut palettes = [0; PALETTES.len()];
        for kept in &previous {
            palettes[kept.palette] += 1;
        }
        self.0.reserve(sessions.len());
        for state in sessions {
            let mut assignment = match previous.iter().position(|kept| kept.id == state.id) {
                Some(i) => previous.swap_remove(i),
                None => Assignment {
                    id: state.id.clone(),
                    lineup: Lineup {
                        boss: Characters::BOSSES[assign(&mut bosses).expect("at least one boss")],
                        teammates: Role::ALL.map(CastMember::Role),
                    },
                    palette: assign(&mut palettes).expect("at least one office palette"),
                    crew: Crew::default(),
                },
            };
            if state.started {
                assignment.crew.sync(&state.helpers);
            } else {
                assignment.crew = Crew::default();
            }
            self.0.push(assignment);
        }
    }
}

struct Office {
    id: String,
    lineup: Lineup,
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
        }
    }

    pub fn characters(&self) -> &Characters {
        &self.characters
    }

    pub fn set_characters(&mut self, characters: Characters) {
        self.characters = characters;
    }

    pub fn sync(&mut self, sessions: &[SessionState]) {
        self.sync_from(self.assignments(), sessions);
    }

    /// Like [`Self::sync`], going on from the `assignments` of another view.
    pub fn sync_from(&mut self, mut assignments: Assignments, sessions: &[SessionState]) {
        assignments.sync(sessions);
        let mut previous = std::mem::take(&mut self.offices);
        self.offices.reserve(sessions.len());
        for (state, assignment) in sessions.iter().zip(assignments.0) {
            let kept = previous.iter().position(|office| office.id == state.id);
            let mut team = match kept.map(|i| previous.swap_remove(i)) {
                Some(office) if state.started => office.team,
                _ => Team::new(phase(&state.id)),
            };
            if state.started {
                team.follow(assignment.crew);
            }
            self.offices.push(Office {
                id: assignment.id,
                lineup: assignment.lineup,
                palette: assignment.palette,
                started: state.started,
                running: state.running,
                needs_you: state.needs_you,
                team,
            });
        }
    }

    pub fn assignments(&self) -> Assignments {
        let offices = self.offices.iter().map(|office| Assignment {
            id: office.id.clone(),
            lineup: office.lineup,
            palette: office.palette,
            crew: office.team.crew().clone(),
        });
        Assignments(offices.collect())
    }

    pub fn step(&mut self, dt: f32) {
        if dt <= 0. || dt.is_nan() || self.offices.is_empty() {
            return;
        }
        let dt = dt.min(0.1);
        self.seconds += f64::from(dt);
        for office in &mut self.offices {
            if office.started {
                office.team.step(dt);
            }
        }
    }

    /// Put everyone where they are going, without animating the way.
    pub fn settle_motion(&mut self) {
        self.seconds = 0.;
        for office in &mut self.offices {
            if office.started {
                office.team.settle();
            }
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

    pub fn lineup(&self, id: &str) -> Option<Lineup> {
        self.office_index(id).map(|i| self.offices[i].lineup)
    }

    /// Each teammate takes over the task and the place of whoever had their
    /// position. Nothing changes unless they are six different people of
    /// [`Self::characters`].
    pub fn set_lineup(&mut self, id: &str, lineup: Lineup) {
        let known = |member: &CastMember| self.characters.contains(*member);
        if lineup.is_distinct()
            && lineup.slots().iter().all(known)
            && let Some(i) = self.office_index(id)
        {
            self.offices[i].lineup = lineup;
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
        let mut floors = Vec::new();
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
                let mut floor = |prop, tile| {
                    floors.push(Item {
                        key: prop_key(prop, theme, accent),
                        at: translate(at, project(tile, 0.)),
                        dimmed,
                    });
                };
                for (i, room) in annexes(office.palette).into_iter().enumerate() {
                    let place = [Place::LeftAnnex, Place::RightAnnex][i];
                    let frame = match office.team.stay(place) {
                        Some(stay) => 1 + (stay * 3.) as u64 % 3,
                        None => 0,
                    } as u8;
                    floor(Prop::Annex { room, frame }, ANNEXES[i]);
                }
                floor(Prop::Rug, (0.1, 0.8));
                office.draw(at, dimmed, &self.characters, self.seconds, &mut objects);
            }
            items.append(&mut floors);
            items.append(&mut objects);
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
            .at_work()
            .map(|(job, at)| (job.to_owned(), translate(room, project(at, -3.))))
            .collect()
    }

    /// The name and look of who has a helper's task, the same until it ends
    /// unless [`Self::set_lineup`] replaces them. `None` while nobody
    /// does: no desk or place on the sofa is free.
    pub fn helper_person(&self, id: &str, helper: &str) -> Option<(&str, Look)> {
        let office = &self.offices[self.office_index(id)?];
        let who = office.team.person_of(helper)?;
        Some(person(&self.characters, &office.lineup.teammates, who))
    }

    fn office_index(&self, id: &str) -> Option<usize> {
        self.offices.iter().position(|office| office.id == id)
    }
}

/// Something standing on an office's floor.
struct Object {
    /// The floor it takes: least x and y, then greatest.
    floor: [f32; 4],
    /// Its place in the painting order among what it shares floor with.
    depth: f32,
    item: Item,
}

impl Object {
    /// Whether it is behind `other`, as far as the floor tells.
    fn is_behind(&self, other: &Self) -> bool {
        let clear = |a: &Self, b: &Self| {
            a.floor[2] <= b.floor[0] + 0.001 || a.floor[3] <= b.floor[1] + 0.001
        };
        match (clear(self, other), clear(other, self)) {
            (true, false) => true,
            (false, true) => false,
            _ => self.depth < other.depth,
        }
    }

    /// The columns its sprite can use, in pixels.
    fn columns(&self) -> (f32, f32) {
        let [x0, y0, x1, y1] = self.floor;
        ((x0 - y1) * 16. - 11., (x1 - y0) * 16. + 11.)
    }
}

/// Back to front, so whoever walks behind a desk stays behind it.
fn paint_in_order(mut objects: Vec<Object>, items: &mut Vec<Item>) {
    fn visit(i: usize, objects: &[Object], done: &mut [bool], items: &mut Vec<Item>) {
        if std::mem::replace(&mut done[i], true) {
            return;
        }
        let (left, right) = objects[i].columns();
        for (j, other) in objects.iter().enumerate() {
            let columns = other.columns();
            if !done[j] && columns.0 < right && left < columns.1 && other.is_behind(&objects[i]) {
                visit(j, objects, done, items);
            }
        }
        items.push(objects[i].item);
    }
    objects.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    let mut done = vec![false; objects.len()];
    for i in 0..objects.len() {
        visit(i, &objects, &mut done, items);
    }
}

impl Office {
    /// Everything on the floor, back to front.
    fn draw(
        &self,
        room: (i32, i32),
        dimmed: bool,
        characters: &Characters,
        seconds: f64,
        items: &mut Vec<Item>,
    ) {
        let (theme, accent) = PALETTES[self.palette];
        let mut objects = Vec::new();
        let mut push = |key, at, floor, depth| {
            objects.push(Object {
                floor,
                depth,
                item: Item {
                    key,
                    at: translate(room, at),
                    dimmed,
                },
            });
        };
        let mut put = |prop, (x, y): Tile, (w, d): Tile, depth| {
            let key = prop_key(prop, theme, accent);
            push(key, project((x, y), 0.), [x, y, x + w, y + d], depth);
        };
        let team = &self.team;
        let (drawing, step) = team.board();
        put(Prop::BossChair, (0.9, 0.6), (0.82, 0.86), 1.8);
        put(Prop::BossDesk, (0.4, 1.8), (2., 0.9), 3.55);
        put(Prop::Plant, (0., 0.), (0.72, 0.72), 1.);
        put(Prop::Sofa, (0.2, 4.6), (2.6, 1.05), 6.4);
        let coffee = Prop::Coffee {
            frame: team.coffee(),
        };
        put(coffee, (7.03, 4.8), (0.95, 0.75), 12.83);
        let printer = Prop::Printer {
            frame: team.printer(),
        };
        put(printer, (2.15, 0.1), (0.85, 0.7), 3.25);
        let board = Prop::Whiteboard { drawing, step };
        put(board, (0.02, 2.3), (0.1, 1.55), 2.2);
        let decor = [Prop::Server, Prop::Arcade, Prop::Trophy, Prop::WaterCooler];
        let decor = decor[self.palette % decor.len()];
        put(decor, (6.05, 4.8), (0.95, 0.85), 11.85);
        let tick = (seconds * 3.) as usize;
        for (i, (x, y)) in SEATS.into_iter().enumerate() {
            let screen = team
                .screen_on(i)
                .then(|| ((tick + self.palette * DESKS + i) % usize::from(SCREEN_FRAMES)) as u8);
            put(Prop::Desk { screen }, (x, y), (1.8, 0.9), x + y + 1.35);
            // Seat depth is x + y + 2.7; paint the chair back over the sitter.
            let chair = (x + 0.4, y + 0.85);
            put(Prop::Chair, chair, (0.82, 0.86), x + y + 2.8);
        }
        let mut actor = |look, phase: f64, (x, y): Tile, (pose, back, flip, lift)| {
            let depth = x + y + lift;
            let floor = [x - 0.2, y - 0.2, x + 0.2, y + 0.2];
            let seated = matches!(pose, Pose::Type | Pose::Sit | Pose::RaiseHand);
            let at = project((x, y), if seated { 6. } else { 0. });
            if !seated {
                push(SpriteKey::Shadow, at, floor, depth - 0.001);
            }
            let time = seconds + phase;
            let (rate, count) = match pose {
                Pose::Walk => (7., 4.),
                Pose::Type => (5., 2.),
                Pose::Write => (4., 2.),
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
                floor,
                depth,
            );
        };
        let start = f64::from(phase(&self.id) % 9000) / 1000.;
        if self.started {
            let pose = if self.needs_you {
                Pose::RaiseHand
            } else if self.running || team.has_jobs() {
                Pose::Type
            } else {
                Pose::Sit
            };
            actor(
                *characters.look(self.lineup.boss),
                start,
                (1.4, 1.25),
                (pose, false, true, 0.7),
            );
        }
        let [_, right] = annexes(self.palette);
        for (who, someone) in team.visible() {
            actor(
                person(characters, &self.lineup.teammates, who).1,
                start + who as f64 * 1.3,
                someone.at,
                someone.appearance(team.is_working(who), team.stay_of(who), decor, right),
            );
        }
        paint_in_order(objects, items);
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

/// A number that tells ids apart, so offices don't all move alike.
fn phase(id: &str) -> u32 {
    id.bytes()
        .fold(0, |n, b| n.wrapping_mul(31).wrapping_add(u32::from(b)))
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
