//! Who works on what in an office, and what everyone does in between.

use super::{
    DESKS, HelperState,
    residents::{PEOPLE, Person, RESIDENTS},
    routes::{Place, Route, distance},
};

const SOFA: usize = 2;
/// What people do between tasks, in the order a still office shows it.
const ACTIVITIES: [Place; 9] = [
    Place::LeftAnnex,
    Place::RightAnnex,
    Place::Coffee,
    Place::Whiteboard,
    Place::Printer,
    Place::Decor,
    Place::Pause,
    Place::Sofa(0),
    Place::Sofa(1),
];

/// Walking to work and between activities, in tiles per second.
const HURRY: f32 = 1.9;
const STROLL: f32 = 1.35;
/// The least distance between two people, in tiles.
const GAP: f32 = 0.6;
/// Seconds between two looks at who can start walking.
const PLAN: f64 = 0.25;
/// How long into an activity a still office shows everyone.
const POSED: f64 = 6.;
/// How long wiping the whiteboard, and then drawing on it, takes.
const WIPE: f64 = 0.6;
const DRAW: f64 = 5.4;
/// A complete whiteboard drawing.
const DRAWN: u8 = 6;

/// A subagent, in order of arrival.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Job {
    id: String,
    queued: bool,
    /// A desk or a place on the sofa, and who has it until the job ends.
    seat: Option<(Place, usize)>,
}

/// Who has each task of a session and where. It depends on nothing a view
/// animates, so that every view of the session shows the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Crew {
    jobs: Vec<Job>,
    /// How many tasks have ended, and at which of them each person was last
    /// free and each desk last left.
    ended: u64,
    free: [u64; PEOPLE],
    left: [u64; DESKS],
}

impl Crew {
    pub(super) fn sync(&mut self, roster: &[HelperState]) {
        for job in self
            .jobs
            .extract_if(.., |job| !roster.iter().any(|state| state.id == job.id))
        {
            if let Some((place, who)) = job.seat {
                self.ended += 1;
                self.free[who] = self.ended;
                if let Place::Desk(desk) = place {
                    self.left[desk] = self.ended;
                }
            }
        }
        for state in roster {
            match self.jobs.iter_mut().find(|job| job.id == state.id) {
                Some(job) => job.queued = state.queued,
                None => self.jobs.push(Job {
                    id: state.id.clone(),
                    queued: state.queued,
                    seat: None,
                }),
            }
        }
        // Keep the arrival order, even if the snapshot has reordered the team.
        for i in 0..self.jobs.len() {
            let job = &self.jobs[i];
            if !job.queued && !matches!(job.seat, Some((Place::Desk(_), _))) {
                let desk = (0..DESKS)
                    .filter(|desk| !self.is_needed(Place::Desk(*desk)))
                    .min_by_key(|desk| self.left[*desk]);
                let Some((desk, who)) = desk.zip(self.holder(i)) else {
                    break;
                };
                self.jobs[i].seat = Some((Place::Desk(desk), who));
            }
        }
        for i in 0..self.jobs.len() {
            if self.jobs[i].seat.is_none() {
                let sofa = (0..SOFA)
                    .map(Place::Sofa)
                    .find(|place| !self.is_needed(*place));
                let Some(seat) = sofa.zip(self.holder(i)) else {
                    break;
                };
                self.jobs[i].seat = Some(seat);
            }
        }
    }

    /// Who has `job` or, if nobody does, who takes it: the teammate free for
    /// longest or, without any, a visitor.
    fn holder(&self, job: usize) -> Option<usize> {
        let holder = self.jobs[job].seat.map(|(_, who)| who);
        holder.or_else(|| {
            (0..PEOPLE)
                .filter(|who| self.goal(*who).is_none())
                .min_by_key(|who| (*who >= RESIDENTS, self.free[*who]))
        })
    }

    /// Where their task has `who`.
    fn goal(&self, who: usize) -> Option<Place> {
        self.jobs
            .iter()
            .filter_map(|job| job.seat)
            .find_map(|(seat, holder)| (holder == who).then_some(seat))
    }

    /// Whether someone's task needs `place`.
    fn is_needed(&self, place: Place) -> bool {
        self.jobs
            .iter()
            .any(|job| job.seat.is_some_and(|(seat, _)| seat == place))
    }
}

pub(super) struct Team {
    crew: Crew,
    /// The five teammates, always here, and then the visitors.
    people: [Person; PEOPLE],
    now: f64,
    next_plan: f64,
    next_stroll: f64,
    /// The whiteboard's drawing and how much of it is there.
    board: (u8, u8),
    random: u32,
}

impl Team {
    /// An empty office; the first [`Self::follow`] brings everyone.
    pub(super) fn new(seed: u32) -> Self {
        Self {
            crew: Crew::default(),
            people: std::array::from_fn(|_| Person::away()),
            now: 0.,
            next_plan: 0.,
            next_stroll: 0.,
            board: (0, DRAWN),
            random: seed,
        }
    }

    pub(super) fn crew(&self) -> &Crew {
        &self.crew
    }

    /// Send everyone where `crew` has them.
    pub(super) fn follow(&mut self, crew: Crew) {
        self.crew = crew;
        if self.people[0].place.is_none() {
            self.settle();
        } else {
            self.plan();
        }
    }

    fn is_free(&self, place: Place) -> bool {
        self.people.iter().all(|person| person.place != Some(place))
    }

    /// Whether `who` can't get to their seat until whoever has it leaves, who
    /// in turn waits for the place of `who`.
    fn is_stuck(&self, who: usize) -> bool {
        let mut at = who;
        for _ in 0..PEOPLE {
            let Some(goal) = self
                .crew
                .goal(at)
                .filter(|goal| self.people[at].place != Some(*goal))
            else {
                return false;
            };
            let Some(next) = self.people.iter().position(|p| p.place == Some(goal)) else {
                return false;
            };
            if next == who {
                return true;
            }
            at = next;
        }
        false
    }

    fn random(&mut self) -> u32 {
        self.random = self
            .random
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.random >> 16
    }

    /// `who` just got to where they were going.
    fn arrive(&mut self, who: usize) {
        let extra = f64::from(self.random() % 3000) / 1000.;
        let person = &mut self.people[who];
        if person.place == Some(Place::Door) {
            person.place = None;
        }
        let dwell = match person.place {
            // Different, so both don't empty at once.
            Some(Place::LeftAnnex) => 27.,
            Some(Place::RightAnnex) => 32.,
            Some(Place::Coffee) => 10.,
            Some(Place::Printer) => 8.5,
            Some(Place::Whiteboard) => 9.,
            Some(Place::Decor) => 7.,
            Some(Place::Sofa(_)) => 11.,
            _ => 5.,
        };
        person.since = self.now;
        person.until = self.now + dwell + extra;
    }

    /// Everyone where they are going, well into what they do there. Teammates
    /// between tasks use both annexes before anything else.
    pub(super) fn settle(&mut self) {
        let mut idle = Vec::new();
        for who in 0..PEOPLE {
            let goal = self.crew.goal(who);
            self.people[who].place = if goal.is_none() && who < RESIDENTS {
                idle.push(who);
                let place = self.people[who].place;
                place.filter(|place| ACTIVITIES.contains(place) && !self.crew.is_needed(*place))
            } else {
                goal
            };
        }
        for place in ACTIVITIES {
            let annex = matches!(place, Place::LeftAnnex | Place::RightAnnex);
            if !self.is_free(place) || self.crew.is_needed(place) {
                continue;
            }
            let lost = idle.iter().find(|who| self.people[**who].place.is_none());
            let spare = || {
                idle.iter().find(|who| {
                    let place = self.people[**who].place;
                    annex && !matches!(place, Some(Place::LeftAnnex | Place::RightAnnex))
                })
            };
            if let Some(&who) = lost.or_else(spare) {
                self.people[who].place = Some(place);
            }
        }
        for who in 0..PEOPLE {
            self.arrive(who);
            let person = &mut self.people[who];
            person.since -= POSED;
            person.until -= POSED;
            person.route = Route::default();
            person.at = person.place.unwrap_or(Place::Door).tile();
        }
        self.board.1 = DRAWN;
    }

    /// Start at most one walk, so nobody leaves in step: first to work, then
    /// out of a seat someone else needs, and then to something else to do.
    fn plan(&mut self) {
        self.next_plan = self.now + PLAN;
        let mut waiting = false;
        for who in 0..PEOPLE {
            let goal = self.crew.goal(who);
            let place = self.people[who].place;
            let to = match goal {
                None if who >= RESIDENTS && place.is_some() => Some(Place::Door),
                goal => goal,
            };
            if let Some(to) = to.filter(|to| place != Some(*to)) {
                if self.go(who, to, HURRY) {
                    return;
                }
                waiting |= goal.is_some();
            }
        }
        for who in 0..PEOPLE {
            // Two people who swap seats: one steps aside first.
            let stuck = self.is_stuck(who);
            if !stuck && (who >= RESIDENTS || self.crew.goal(who).is_some()) {
                continue;
            }
            let person = &self.people[who];
            let place = person.place;
            let in_the_way = stuck
                || place.is_some_and(|place| {
                    matches!(place, Place::Desk(_)) || self.crew.is_needed(place)
                });
            if !in_the_way && (waiting || person.is_walking()) {
                continue;
            }
            let last = person.last;
            let mut open: Vec<_> = ACTIVITIES
                .into_iter()
                .filter(|to| Some(*to) != last && self.is_free(*to) && !self.crew.is_needed(*to))
                .collect();
            let is_annex = |place: &Place| matches!(place, Place::LeftAnnex | Place::RightAnnex);
            let refill = !place.is_some_and(|place| is_annex(&place))
                && open.iter().any(is_annex)
                && self.now >= person.since + 4.;
            let bored = self.now >= person.until && self.now >= self.next_stroll;
            if !(in_the_way || refill || bored) {
                continue;
            }
            // An empty room calls first.
            if open.iter().any(is_annex) {
                open.retain(is_annex);
            }
            while !open.is_empty() {
                let to = open.swap_remove(self.random() as usize % open.len());
                if self.go(who, to, STROLL) {
                    if !in_the_way && !refill {
                        self.next_stroll = self.now + 1.6;
                    }
                    return;
                }
            }
        }
    }

    /// Send `who` to `to`, unless on the way they would run into someone.
    fn go(&mut self, who: usize, to: Place, speed: f32) -> bool {
        let person = &self.people[who];
        if !self.is_free(to) {
            return false;
        }
        let route = person
            .route
            .turned(to)
            .unwrap_or_else(|| Route::new(person.place.unwrap_or(Place::Door), to));
        let length = route.length(person.at);
        for other in self
            .people
            .iter()
            .enumerate()
            .filter_map(|(i, other)| (i != who && other.place.is_some()).then_some(other))
        {
            let time = if other.is_walking() {
                (length / speed).max(other.route.length(other.at) / other.speed)
            } else {
                length / speed
            };
            for tick in 0..=(time * 20.).ceil() as u32 {
                let time = tick as f32 / 20.;
                let mine = route.ahead(person.at, time * speed);
                if distance(mine, other.route.ahead(other.at, time * other.speed)) < GAP {
                    return false;
                }
            }
        }
        let person = &mut self.people[who];
        person.last = person.place;
        person.place = Some(to);
        person.route = route;
        person.speed = speed;
        true
    }

    pub(super) fn step(&mut self, dt: f32) {
        self.now += f64::from(dt);
        for who in 0..PEOPLE {
            let person = &mut self.people[who];
            if person.is_walking() {
                person.at = person.route.advance(person.at, person.speed * dt);
                if !person.is_walking() {
                    self.arrive(who);
                }
            }
        }
        if let Some(stay) = self.stay(Place::Whiteboard) {
            let (drawing, drawn) = &mut self.board;
            if stay < WIPE {
                *drawn = (*drawn).min((f64::from(DRAWN) * (1. - stay / WIPE)) as u8);
            } else {
                if stay - f64::from(dt) < WIPE {
                    *drawing ^= 1;
                }
                *drawn = (f64::from(DRAWN) * ((stay - WIPE) / DRAW).min(1.)) as u8;
            }
        }
        if self.now >= self.next_plan {
            self.plan();
        }
    }

    /// Everyone in the office, by number.
    pub(super) fn visible(&self) -> impl Iterator<Item = (usize, &Person)> {
        self.people
            .iter()
            .enumerate()
            .filter(|(_, person)| person.place.is_some())
    }

    /// Whether `who` is at work, at their desk.
    pub(super) fn is_working(&self, who: usize) -> bool {
        let goal = self.crew.goal(who);
        matches!(goal, Some(Place::Desk(_)))
            && self.people[who].place == goal
            && !self.people[who].is_walking()
    }

    /// The seconds `who` has been where they are.
    pub(super) fn stay_of(&self, who: usize) -> f64 {
        self.now - self.people[who].since
    }

    /// The seconds whoever uses `place` has been there.
    pub(super) fn stay(&self, place: Place) -> Option<f64> {
        self.visible()
            .find(|(_, person)| person.place == Some(place) && !person.is_walking())
            .map(|(who, _)| self.stay_of(who))
    }

    /// Who has the job `id`.
    pub(super) fn person_of(&self, id: &str) -> Option<usize> {
        let job = self.crew.jobs.iter().find(|job| job.id == id)?;
        job.seat.map(|(_, who)| who)
    }

    /// The jobs whose person is in the office, and where they are.
    pub(super) fn at_work(&self) -> impl Iterator<Item = (&str, (f32, f32))> {
        self.crew.jobs.iter().filter_map(|job| {
            let person = &self.people[job.seat?.1];
            person.place?;
            Some((job.id.as_str(), person.at))
        })
    }

    pub(super) fn has_jobs(&self) -> bool {
        !self.crew.jobs.is_empty()
    }

    pub(super) fn working(&self) -> usize {
        self.crew
            .jobs
            .iter()
            .filter(|job| matches!(job.seat, Some((Place::Desk(_), _))))
            .count()
    }

    pub(super) fn screen_on(&self, desk: usize) -> bool {
        self.crew.jobs.iter().any(|job| {
            job.seat
                .is_some_and(|(seat, who)| seat == Place::Desk(desk) && self.is_working(who))
        })
    }

    /// The coffee machine's frame.
    pub(super) fn coffee(&self) -> u8 {
        match self.stay(Place::Coffee) {
            Some(stay) if (0.4..2.6).contains(&stay) => 1 + (stay * 4.) as u8 % 3,
            Some(stay) if (2.6..5.).contains(&stay) => 4,
            _ => 0,
        }
    }

    /// The printer's frame: two pages for each visit.
    pub(super) fn printer(&self) -> u8 {
        match self.stay(Place::Printer) {
            Some(stay) if (0.4..4.4).contains(&stay) => 1 + ((stay - 0.4) * 2.) as u8 % 4,
            _ => 0,
        }
    }

    pub(super) fn board(&self) -> (u8, u8) {
        self.board
    }

    pub(super) fn is_moving(&self) -> bool {
        self.people.iter().any(Person::is_walking)
    }
}
