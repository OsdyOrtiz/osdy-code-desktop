//! The places people go to in an office and the lanes that join them.

use std::{collections::VecDeque, sync::LazyLock};

use super::{DESKS, layout::Tile};

pub(super) const SEATS: [Tile; DESKS] = [(3.6, 0.4), (3.6, 2.6), (6., 0.4), (6., 2.6), (3.6, 4.8)];

/// Where someone can stay, and the way out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Desk(usize),
    Sofa(usize),
    Coffee,
    Printer,
    Whiteboard,
    /// In front of the piece that changes from office to office.
    Decor,
    /// Standing between the desks.
    Pause,
    LeftAnnex,
    RightAnnex,
    Door,
}

impl Place {
    fn node(self) -> usize {
        match self {
            Place::Desk(i) => i,
            Place::Sofa(i) => DESKS + i,
            Place::Coffee => 7,
            Place::Printer => 8,
            Place::Whiteboard => 9,
            Place::Decor => 10,
            Place::Pause => 11,
            Place::LeftAnnex => 12,
            Place::RightAnnex => 13,
            Place::Door => 14,
        }
    }

    pub(super) fn tile(self) -> Tile {
        MAP.tiles[self.node()]
    }
}

/// The nodes after the desks: the other places, then where lanes meet.
const POINTS: [Tile; 26] = [
    (1., 5.35),
    (2., 5.35),
    (7.3, 6.05),
    (2.75, 1.55),
    (0.9, 3.),
    (6.35, 6.05),
    (2.1, 4.),
    (2.9, 9.1),
    (10.4, 6.1),
    (5.7, 7.),
    (3.2, 2.35),
    (3.2, 3.1),
    (3.2, 4.55),
    (3.2, 6.75),
    (5.7, 2.35),
    (5.7, 4.55),
    (5.7, 6.75),
    (2.1, 3.1),
    (1., 6.75),
    (2., 6.75),
    (6.35, 6.75),
    (7.3, 6.75),
    (3.2, 7.),
    (8., 6.75),
    // In front of the sofa in there, not through its arm.
    (10.4, 6.75),
    (3.2, 9.1),
];
const FIRST_LANE: usize = DESKS + POINTS.len();
const FIRST_SIDE: usize = FIRST_LANE + DESKS;
const NODES: usize = FIRST_SIDE + DESKS;

/// Which nodes are joined, besides each desk's lane, its side and its seat.
const EDGES: [(usize, usize); 32] = [
    (15, 16),
    (16, 17),
    (17, 18),
    (19, 20),
    (20, 21),
    (15, 31),
    (31, 19),
    (19, 33),
    (17, 32),
    (32, 20),
    (20, 34),
    (18, 35),
    (35, 21),
    (21, 25),
    (25, 26),
    (18, 24),
    (24, 23),
    (16, 22),
    (15, 8),
    (22, 9),
    (22, 11),
    (25, 10),
    (26, 7),
    (23, 5),
    (24, 6),
    (21, 14),
    (18, 27),
    (27, 30),
    (30, 12),
    (26, 28),
    (28, 29),
    (29, 13),
];

struct Map {
    tiles: [Tile; NODES],
    /// The node after `[from]` on the shortest way to `[to]`.
    next: [[usize; NODES]; NODES],
}

static MAP: LazyLock<Map> = LazyLock::new(|| {
    let mut tiles = [(0., 0.); NODES];
    tiles[DESKS..FIRST_LANE].copy_from_slice(&POINTS);
    let mut edges = EDGES.to_vec();
    for (i, (x, y)) in SEATS.into_iter().enumerate() {
        tiles[i] = (x + 0.9, y + 1.05);
        tiles[FIRST_LANE + i] = (x + 0.25, y + 1.95);
        tiles[FIRST_SIDE + i] = (x + 0.25, y + 1.3);
        edges.extend([(FIRST_LANE + i, FIRST_SIDE + i), (FIRST_SIDE + i, i)]);
    }
    let mut far = [[f32::INFINITY; NODES]; NODES];
    let mut next = [[0; NODES]; NODES];
    for i in 0..NODES {
        far[i][i] = 0.;
        next[i][i] = i;
    }
    for (a, b) in edges {
        let length = distance(tiles[a], tiles[b]);
        (far[a][b], far[b][a]) = (length, length);
        (next[a][b], next[b][a]) = (b, a);
    }
    for via in 0..NODES {
        for a in 0..NODES {
            for b in 0..NODES {
                let length = far[a][via] + far[via][b];
                if length < far[a][b] - 1e-4 {
                    far[a][b] = length;
                    next[a][b] = next[a][via];
                }
            }
        }
    }
    Map { tiles, next }
});

pub(super) fn distance(a: Tile, b: Tile) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// A walk along the lanes, from wherever it is now.
#[derive(Clone, Default)]
pub(super) struct Route(VecDeque<usize>);

impl Route {
    pub(super) fn new(from: Place, to: Place) -> Self {
        let mut route = Self(VecDeque::new());
        route.extend(from.node(), to.node());
        route
    }

    /// Go to `to` instead, turning at the next node.
    pub(super) fn turned(&self, to: Place) -> Option<Self> {
        let first = *self.0.front()?;
        let mut route = Self(VecDeque::from([first]));
        route.extend(first, to.node());
        Some(route)
    }

    fn extend(&mut self, mut at: usize, to: usize) {
        while at != to {
            at = MAP.next[at][to];
            self.0.push_back(at);
        }
    }

    pub(super) fn is_over(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn heading(&self) -> Option<Tile> {
        self.0.front().map(|&node| MAP.tiles[node])
    }

    pub(super) fn length(&self, mut at: Tile) -> f32 {
        self.0
            .iter()
            .map(|&node| distance(std::mem::replace(&mut at, MAP.tiles[node]), at))
            .sum()
    }

    /// Where someone at `at` is after walking `length`.
    pub(super) fn ahead(&self, at: Tile, length: f32) -> Tile {
        self.follow(at, length).0
    }

    /// Walk `length` from `at`, leaving the passed nodes behind.
    pub(super) fn advance(&mut self, at: Tile, length: f32) -> Tile {
        let (at, passed) = self.follow(at, length);
        self.0.drain(..passed);
        at
    }

    fn follow(&self, mut at: Tile, mut length: f32) -> (Tile, usize) {
        for (passed, &node) in self.0.iter().enumerate() {
            let next = MAP.tiles[node];
            let step = distance(at, next);
            if step > length {
                let part = length / step;
                return (
                    (at.0 + (next.0 - at.0) * part, at.1 + (next.1 - at.1) * part),
                    passed,
                );
            }
            length -= step;
            at = next;
        }
        (at, self.0.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACES: [Place; 15] = [
        Place::Desk(0),
        Place::Desk(1),
        Place::Desk(2),
        Place::Desk(3),
        Place::Desk(4),
        Place::Sofa(0),
        Place::Sofa(1),
        Place::Coffee,
        Place::Printer,
        Place::Whiteboard,
        Place::Decor,
        Place::Pause,
        Place::LeftAnnex,
        Place::RightAnnex,
        Place::Door,
    ];

    /// Floor taken by the furniture: `(x, y, width, depth)`.
    const FURNITURE: [(f32, f32, f32, f32); 12] = [
        (3.6, 0.4, 1.8, 0.9),
        (3.6, 2.6, 1.8, 0.9),
        (6., 0.4, 1.8, 0.9),
        (6., 2.6, 1.8, 0.9),
        (3.6, 4.8, 1.8, 0.9),
        (0.4, 1.8, 2., 0.9),
        (1.08, 0.78, 0.64, 0.68),
        (0.02, 2.3, 0.1, 1.55),
        (2.15, 0.1, 0.85, 0.7),
        (6.05, 4.8, 0.95, 0.85),
        (7.03, 4.8, 0.95, 0.75),
        (0.2, 4.6, 2.6, 0.7),
    ];

    #[test]
    fn office_routes_reach_every_place_without_crossing_furniture_or_people() {
        for from in PLACES {
            for to in PLACES {
                let route = Route::new(from, to);
                let length = route.length(from.tile());
                assert_eq!(route.ahead(from.tile(), length + 1.), to.tile());
                assert!(length < 16., "{from:?} to {to:?}: {length}");
                for k in 0..=(length * 20.) as u32 {
                    let at = route.ahead(from.tile(), k as f32 / 20.);
                    for (x, y, w, d) in FURNITURE {
                        let inside = at.0 > x && at.0 < x + w && at.1 > y && at.1 < y + d;
                        assert!(!inside, "{from:?} to {to:?} at {at:?}");
                    }
                    // Nobody stays at the door.
                    for other in &PLACES[..14] {
                        assert!(
                            *other == from || *other == to || distance(at, other.tile()) >= 0.6,
                            "{from:?} to {to:?} passes {other:?} at {at:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn office_annexes_are_entered_through_their_openings() {
        for from in PLACES {
            for (to, inside) in [
                (Place::LeftAnnex, (|t: Tile| t.1 > 7.) as fn(Tile) -> bool),
                (Place::RightAnnex, |t| t.0 > 8.),
            ] {
                if from == to {
                    continue;
                }
                let route = Route::new(from, to);
                let entry = (0..2000)
                    .map(|k| route.ahead(from.tile(), k as f32 / 100.))
                    .find(|at| inside(*at))
                    .unwrap();
                let door = if to == Place::LeftAnnex {
                    (3.2, 7.)
                } else {
                    (8., 6.75)
                };
                assert!(distance(entry, door) < 0.05, "{from:?}: {entry:?}");
            }
        }
    }
}
