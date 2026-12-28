use super::{DESKS, HelperState, Role, layout::Tile, role_of};
use crate::office::Pose;
use std::collections::VecDeque;

pub(super) const SEATS: [Tile; DESKS] = [(3.6, 0.4), (3.6, 2.6), (6., 0.4), (6., 2.6), (3.6, 4.8)];
const SOFA: [Tile; 2] = [(1., 5.35), (2., 5.35)];
const ENTRY: Tile = (3.2, 6.7);
const FRONT_AISLE: f32 = 6.5;
const EXIT_Y: f32 = 6.8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Hidden,
    Desk(usize),
    Sofa(usize),
}

pub(super) struct Helper {
    pub(super) id: String,
    pub(super) role: Role,
    pub(super) at: Tile,
    queued: bool,
    spot: Spot,
    path: VecDeque<Tile>,
}

impl Helper {
    fn new(state: &HelperState) -> Self {
        Self {
            id: state.id.clone(),
            role: role_of(&state.agent),
            at: ENTRY,
            queued: state.queued,
            spot: Spot::Hidden,
            path: VecDeque::new(),
        }
    }

    fn seat(&mut self, spot: Spot, instant: bool) {
        self.spot = spot;
        let (ax, ay) = self.at;
        match spot {
            Spot::Desk(i) => {
                let (x, y) = SEATS[i];
                let end = (x + 0.9, y + 1.05);
                if instant {
                    self.at = end;
                } else {
                    let behind = end.1 + 0.65;
                    let cross = if ax < ENTRY.0 { FRONT_AISLE } else { ay };
                    let lane = x - 0.4;
                    self.walk([
                        (ax, cross),
                        (lane, cross),
                        (lane, behind),
                        (end.0, behind),
                        end,
                    ]);
                }
            }
            Spot::Sofa(i) => {
                let end = SOFA[i];
                if instant {
                    self.at = end;
                } else {
                    self.walk([(ax, FRONT_AISLE), (end.0, FRONT_AISLE), end]);
                }
            }
            Spot::Hidden => unreachable!(),
        }
    }

    fn leave(&mut self) {
        let (ax, ay) = self.at;
        if let Spot::Desk(i) = self.spot
            && ax >= ENTRY.0 - 0.00001
        {
            let (x, y) = SEATS[i];
            let lane = x - 0.4;
            let cross = if ax > lane {
                ay.max(y + 1.05 + 0.65)
            } else {
                ay
            };
            self.walk([(ax, cross), (lane, cross), (lane, EXIT_Y)]);
        } else {
            self.walk([(ax, FRONT_AISLE), (ENTRY.0, FRONT_AISLE), (ENTRY.0, EXIT_Y)]);
        }
    }

    fn walk(&mut self, route: impl IntoIterator<Item = Tile>) {
        self.path.clear();
        let mut last = self.at;
        for next in route {
            if (next.0 - last.0).abs() > 0.00001 || (next.1 - last.1).abs() > 0.00001 {
                self.path.push_back(next);
                last = next;
            }
        }
    }

    fn step(&mut self, distance: f32) {
        if let Some(&(x, y)) = self.path.front() {
            let (dx, dy) = (x - self.at.0, y - self.at.1);
            let length = dx.hypot(dy);
            if length <= distance {
                self.at = (x, y);
                self.path.pop_front();
            } else {
                self.at.0 += dx / length * distance;
                self.at.1 += dy / length * distance;
            }
        }
    }

    pub(super) fn is_moving(&self) -> bool {
        !self.path.is_empty()
    }

    pub(super) fn appearance(&self) -> (Pose, bool, bool, f32) {
        if let Some(&(x, y)) = self.path.front() {
            let (dx, dy) = (x - self.at.0, y - self.at.1);
            let (back, flip) = if dx.abs() > dy.abs() {
                (dx < 0., dx < 0.)
            } else {
                (dy < 0., dy > 0.)
            };
            (Pose::Walk, back, flip, 0.5)
        } else if matches!(self.spot, Spot::Desk(_)) {
            (Pose::Type, true, false, 0.75)
        } else {
            (Pose::Sit, false, true, 0.8)
        }
    }
}

#[derive(Default)]
pub(super) struct Team {
    active: Vec<Helper>,
    leaving: Vec<Helper>,
}

impl Team {
    pub(super) fn sync(&mut self, roster: &[HelperState], instant: bool) {
        self.leaving
            .retain(|h| !roster.iter().any(|s| s.id == h.id));
        for mut helper in self.active.extract_if(.., |h| {
            if let Some(state) = roster.iter().find(|s| s.id == h.id) {
                h.role = role_of(&state.agent);
                h.queued = state.queued;
                false
            } else {
                true
            }
        }) {
            if helper.spot != Spot::Hidden {
                helper.leave();
                self.leaving.push(helper);
            }
        }
        for state in roster {
            if !self.active.iter().any(|h| h.id == state.id) {
                self.active.push(Helper::new(state));
            }
        }

        let mut desks = [false; DESKS];
        let mut sofa = [false; SOFA.len()];
        for helper in &self.active {
            match helper.spot {
                Spot::Desk(i) => desks[i] = true,
                Spot::Sofa(i) => sofa[i] = true,
                Spot::Hidden => (),
            }
        }
        // Keep the arrival order, even if the snapshot has reordered the team.
        for helper in &mut self.active {
            if !helper.queued && !matches!(helper.spot, Spot::Desk(_)) {
                let Some(i) = desks.iter().position(|&taken| !taken) else {
                    break;
                };
                desks[i] = true;
                if let Spot::Sofa(slot) = helper.spot {
                    sofa[slot] = false;
                }
                helper.seat(Spot::Desk(i), instant);
            }
        }
        for helper in self.active.iter_mut().filter(|h| h.spot == Spot::Hidden) {
            let Some(i) = sofa.iter().position(|&taken| !taken) else {
                break;
            };
            sofa[i] = true;
            helper.seat(Spot::Sofa(i), instant);
        }
    }

    pub(super) fn visible(&self) -> impl Iterator<Item = &Helper> {
        self.active
            .iter()
            .filter(|h| h.spot != Spot::Hidden)
            .chain(&self.leaving)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    pub(super) fn working(&self) -> usize {
        self.active
            .iter()
            .filter(|h| matches!(h.spot, Spot::Desk(_)))
            .count()
    }

    pub(super) fn settle_motion(&mut self) {
        self.leaving.clear();
        for helper in &mut self.active {
            if let Some(&end) = helper.path.back() {
                helper.at = end;
                helper.path.clear();
            }
        }
    }

    pub(super) fn screen_on(&self, desk: usize) -> bool {
        self.active
            .iter()
            .any(|h| h.spot == Spot::Desk(desk) && !h.is_moving())
    }

    pub(super) fn is_moving(&self) -> bool {
        !self.leaving.is_empty() || self.active.iter().any(Helper::is_moving)
    }

    pub(super) fn step(&mut self, dt: f32) {
        let distance = 2.1 * dt;
        for helper in &mut self.active {
            helper.step(distance);
        }
        self.leaving.retain_mut(|helper| {
            helper.step(distance);
            helper.is_moving()
        });
    }
}
