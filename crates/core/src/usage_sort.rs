//! Stable column ordering for the Local stats tables.

use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ascending,
    Descending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort<C> {
    pub column: C,
    pub direction: Direction,
}

impl<C: Copy + Eq> Sort<C> {
    pub fn select(previous: Option<Self>, column: C, initial: Direction) -> Self {
        let direction = match previous.filter(|sort| sort.column == column) {
            Some(sort) => match sort.direction {
                Direction::Ascending => Direction::Descending,
                Direction::Descending => Direction::Ascending,
            },
            None => initial,
        };
        Self { column, direction }
    }
}

/// Sort references, keeping incoming order for ties and original indices for row IDs.
pub fn ordered_rows<T, C: Copy>(
    rows: &[T],
    sort: Option<Sort<C>>,
    mut compare: impl FnMut(C, &T, &T) -> Ordering,
) -> Vec<(usize, &T)> {
    let mut ordered: Vec<_> = rows.iter().enumerate().collect();
    if let Some(sort) = sort {
        ordered.sort_by(|(_, a), (_, b)| {
            let ordering = compare(sort.column, a, b);
            match sort.direction {
                Direction::Ascending => ordering,
                Direction::Descending => ordering.reverse(),
            }
        });
    }
    ordered
}

pub fn cmp_text(left: &str, right: &str) -> Ordering {
    left.chars()
        .flat_map(char::to_lowercase)
        .cmp(right.chars().flat_map(char::to_lowercase))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Column {
        Name,
        Tokens,
    }

    fn ids(rows: &[(&str, u64)], sort: Option<Sort<Column>>) -> Vec<usize> {
        ordered_rows(rows, sort, |column, a, b| match column {
            Column::Name => cmp_text(a.0, b.0),
            Column::Tokens => a.1.cmp(&b.1),
        })
        .into_iter()
        .map(|(index, _)| index)
        .collect()
    }

    #[test]
    fn numeric_first_click_descends_and_second_ascends() {
        let rows = [("first", 2), ("second", 10), ("third", 5)];
        let descending = Sort::select(None, Column::Tokens, Direction::Descending);
        assert_eq!(ids(&rows, Some(descending)), [1, 2, 0]);
        let ascending = Sort::select(Some(descending), Column::Tokens, Direction::Descending);
        assert_eq!(ids(&rows, Some(ascending)), [0, 2, 1]);
    }

    #[test]
    fn text_first_click_ascends_ignoring_case_when_switching_columns() {
        let rows = [("Zulu", 2), ("alpha", 10), ("Beta", 5)];
        let numeric = Sort::select(None, Column::Tokens, Direction::Descending);
        let text = Sort::select(Some(numeric), Column::Name, Direction::Ascending);
        assert_eq!(ids(&rows, Some(text)), [1, 2, 0]);
    }

    #[test]
    fn tied_rows_stay_in_original_order_in_both_directions() {
        let rows = [("bee", 5), ("second", 2), ("BEE", 5), ("fourth", 2)];
        let descending = Sort::select(None, Column::Tokens, Direction::Descending);
        let ascending = Sort::select(Some(descending), Column::Tokens, Direction::Descending);
        assert_eq!(ids(&rows, Some(descending)), [0, 2, 1, 3]);
        assert_eq!(ids(&rows, Some(ascending)), [1, 3, 0, 2]);
        let text = Sort::select(None, Column::Name, Direction::Ascending);
        assert_eq!(ids(&rows, Some(text)), [0, 2, 3, 1]);
    }
}
