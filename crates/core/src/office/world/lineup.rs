//! Who is the boss and who are the teammates of an office.

#[cfg(test)]
use super::Role;
use super::{CastMember, residents::RESIDENTS};

/// The six people of an office, each one in a single place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lineup {
    pub boss: CastMember,
    /// Whoever has a place here has its tasks.
    pub teammates: [CastMember; RESIDENTS],
}

impl Lineup {
    /// Give `member` a place: 0 is the boss's, and 1 to 5 the teammates'.
    /// Whoever had it takes the one `member` had, if any.
    pub fn assign(&mut self, member: CastMember, slot: usize) {
        let mut slots = self.slots();
        if let Some(had) = slots.iter().position(|other| *other == member) {
            slots.swap(had, slot);
        } else {
            slots[slot] = member;
        }
        *self = Self::from_slots(slots);
    }

    /// `latest` with what `edited` changed since `self`. `None` when both
    /// changed a place differently or somebody would have two.
    pub fn merge(self, edited: Self, latest: Self) -> Option<Self> {
        let (original, edited) = (self.slots(), edited.slots());
        let mut merged = latest.slots();
        for (i, slot) in merged.iter_mut().enumerate() {
            if edited[i] == original[i] {
                continue;
            }
            if *slot != original[i] && *slot != edited[i] {
                return None;
            }
            *slot = edited[i];
        }
        let merged = Self::from_slots(merged);
        merged.is_distinct().then_some(merged)
    }

    /// Whether nobody has two places.
    pub(super) fn is_distinct(self) -> bool {
        let slots = self.slots();
        (1..slots.len()).all(|i| !slots[..i].contains(&slots[i]))
    }

    pub(super) fn slots(self) -> [CastMember; RESIDENTS + 1] {
        let [a, b, c, d, e] = self.teammates;
        [self.boss, a, b, c, d, e]
    }

    fn from_slots([boss, teammates @ ..]: [CastMember; RESIDENTS + 1]) -> Self {
        Self { boss, teammates }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CastMember::{Boss, Role as Of};

    fn usual() -> Lineup {
        Lineup {
            boss: Boss(0),
            teammates: Role::ALL.map(Of),
        }
    }

    fn with(changes: &[(CastMember, usize)]) -> Lineup {
        let mut lineup = usual();
        for (member, slot) in changes {
            lineup.assign(*member, *slot);
        }
        lineup
    }

    #[test]
    fn whoever_is_already_in_the_office_swaps_places() {
        let [explorer, worker, verifier, reviewer, other] = usual().teammates;
        // A teammate is promoted and the boss takes their place.
        let promoted = Lineup {
            boss: verifier,
            teammates: [explorer, worker, Boss(0), reviewer, other],
        };
        assert_eq!(with(&[(verifier, 0)]), promoted);
        assert_eq!(with(&[(Boss(0), 3)]), promoted);
        assert_eq!(
            with(&[(other, 1)]).teammates,
            [other, worker, verifier, reviewer, explorer]
        );
        assert_eq!(with(&[(Boss(0), 0), (worker, 2)]), usual());
    }

    #[test]
    fn whoever_is_not_in_the_office_replaces_someone() {
        let [explorer, worker, verifier, reviewer, _] = usual().teammates;
        assert_eq!(
            with(&[(Boss(8), 0), (Boss(4), 5)]),
            Lineup {
                boss: Boss(8),
                teammates: [explorer, worker, verifier, reviewer, Boss(4)],
            }
        );
    }

    #[test]
    fn a_merge_keeps_what_another_window_changed_elsewhere() {
        let worker = Of(Role::Worker);
        let merge = |edited: &[_], latest: &[_]| usual().merge(with(edited), with(latest));
        assert_eq!(
            merge(&[(worker, 0)], &[(Boss(3), 5)]),
            Some(with(&[(worker, 0), (Boss(3), 5)]))
        );
        assert_eq!(merge(&[], &[(Boss(3), 5)]), Some(with(&[(Boss(3), 5)])));
        assert_eq!(merge(&[(Boss(3), 5)], &[]), Some(with(&[(Boss(3), 5)])));
        // The same change in both.
        assert_eq!(
            merge(&[(Boss(3), 5), (worker, 0)], &[(Boss(3), 5)]),
            Some(with(&[(Boss(3), 5), (worker, 0)]))
        );
    }

    #[test]
    fn a_merge_refuses_two_choices_for_a_place_and_one_person_in_two() {
        let worker = Of(Role::Worker);
        let merge = |edited: &[_], latest: &[_]| usual().merge(with(edited), with(latest));
        assert_eq!(merge(&[(Boss(3), 5)], &[(Boss(6), 5)]), None);
        assert_eq!(merge(&[(worker, 0)], &[(Boss(4), 0)]), None);
        assert_eq!(merge(&[(Boss(3), 5)], &[(Boss(3), 1)]), None);
    }
}
