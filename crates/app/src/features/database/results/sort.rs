//! The order of a result's grid: its rows sorted by a click on a header, off
//! the window's thread as in the filter, and its columns once moved.

use std::sync::{Arc, Weak};

use gentle_core::sql::results::ResultSet;
use gpui_kit::assets::IconName;
use gpui_kit::component::table::TableState;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::filter::{Left, rearrange};
use super::super::view::DatabaseView;
use super::{Drawn, Grid};
use crate::shared::i18n::t;
use crate::shared::ui;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Sort {
    /// The result's.
    column: usize,
    descending: bool,
}

impl Sort {
    /// After a click on `column`: ascending, descending and not at all.
    fn next(now: Option<Self>, column: usize) -> Option<Self> {
        let descending = match now.filter(|now| now.column == column) {
            None => false,
            Some(now) if !now.descending => true,
            Some(_) => return None,
        };
        Some(Self { column, descending })
    }
}

/// What a grid's rows are filtered and sorted by.
#[derive(Clone, PartialEq)]
pub(in super::super) struct Arrangement {
    text: String,
    sort: Option<Sort>,
}

/// What an [`Arrangement`] makes of a result.
pub(in super::super) struct Arranged {
    left: Option<Left>,
    sorted: Option<Arc<Vec<usize>>>,
}

impl Arrangement {
    /// Not on the window's thread: it reads all the rows.
    pub(in super::super) fn of(self, set: &ResultSet) -> Arranged {
        let Self { text, sort } = self;
        Arranged {
            left: (!text.is_empty()).then(|| Left {
                rows: Arc::new(set.matching(&text)),
                text,
            }),
            sorted: sort.map(|sort| Arc::new(set.sorted(sort.column, sort.descending))),
        }
    }
}

impl Drawn {
    pub(in super::super) fn arrangement(&self, cx: &App) -> Arrangement {
        Arrangement {
            text: self.filter.text(cx),
            sort: self.grid.read(cx).delegate().sort,
        }
    }

    /// Ignore what is being found out of the rows it has.
    pub(in super::super) fn stop_arranging(&mut self) {
        self.filter.stop_looking();
        self.sorting = None;
    }
}

impl Grid {
    /// Find out again which rows are seen, and in what order.
    pub(super) fn arrange(&mut self) {
        let left = self.left.as_ref().map(|left| &left.rows);
        self.rows = match (&self.sorted, left) {
            (None, left) => left.cloned(),
            (Some(sorted), None) => Some(sorted.clone()),
            (Some(sorted), Some(left)) => {
                let stays = |at: &usize| left.binary_search(at).is_ok();
                Some(Arc::new(sorted.iter().copied().filter(stays).collect()))
            }
        };
    }

    /// Put other rows in the place of the result's, already arranged.
    pub(in super::super) fn replace(&mut self, set: Arc<ResultSet>, arranged: Arranged) {
        self.set = set;
        self.sorted = arranged.sorted;
        self.leave(arranged.left);
    }

    /// The header of the result's `column` sorts by it, and says how it is
    /// sorted. The arrow goes before a number's name, which stays over its
    /// numbers' end.
    pub(super) fn sortable(
        &self,
        header: Stateful<Div>,
        column: usize,
        name: &str,
    ) -> Stateful<Div> {
        const GROUP: &str = "database-column";
        let (view, set) = (self.view.clone(), Arc::downgrade(&self.set));
        let sort = self.sort.filter(|sort| sort.column == column);
        let (icon, tone, state) = match sort {
            None => (IconName::ChevronsUpDown, ui::faint(), None),
            Some(sort) if sort.descending => (IconName::ArrowDown, ui::fg(), Some(t("Descending"))),
            Some(_) => (IconName::ArrowUp, ui::fg(), Some(t("Ascending"))),
        };
        let arrow = div()
            .relative()
            .flex_none()
            .child(Icon::new(icon).xsmall().text_color(tone))
            .when(sort.is_none(), |arrow| {
                arrow
                    .invisible()
                    .group_hover(GROUP, |arrow| arrow.visible())
            });
        header
            .group(GROUP)
            .gap_1()
            .when(self.set.is_number(column), |header| {
                header.flex_row_reverse().justify_start()
            })
            .child(arrow)
            .role(Role::Button)
            .aria_label(t("Sort by {column}").replace("{column}", name))
            .when_some(state, |header, state| header.aria_description(state))
            .on_click(move |_, window, cx| {
                let _ = view.update(cx, |view, cx| view.turn_sort(&set, column, window, cx));
            })
    }
}

/// Keep the same cell selected once a column moved.
pub(super) fn follow_column(grid: &Entity<TableState<Grid>>, from: usize, to: usize, cx: &mut App) {
    grid.update(cx, |grid, cx| {
        let Some((row, column)) = grid.selected_cell() else {
            return;
        };
        let now = if column == from {
            to
        } else if (from..=to).contains(&column) {
            column - 1
        } else if (to..=from).contains(&column) {
            column + 1
        } else {
            return;
        };
        grid.set_selected_cell(row, now, cx);
    });
}

impl DatabaseView {
    /// A click on the header of the `column` of `set`, if it is the one shown.
    fn turn_sort(
        &mut self,
        set: &Weak<ResultSet>,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let grid = self.query().results.grid();
        if !grid.is_some_and(|grid| grid.read(cx).delegate().is_of(set)) {
            return;
        }
        self.leave_cell(true, window, cx);
        let query = self.query();
        let (id, at) = (query.id, query.results.shown);
        let Some(grid) = query.results.grid().cloned() else {
            return;
        };
        grid.update(cx, |grid, _| {
            let grid = grid.delegate_mut();
            grid.sort = Sort::next(grid.sort, column);
        });
        self.sort_rows(id, at, cx);
    }

    /// Put the rows of the result `at` of the query `id` as its grid's sort
    /// says.
    pub(in super::super) fn sort_rows(&mut self, id: usize, at: usize, cx: &mut Context<Self>) {
        let Some(drawn) = (self.query_by_id(id)).and_then(|query| query.results.drawn(at)) else {
            return;
        };
        let grid = drawn.grid.clone();
        drawn.filter.changes += 1;
        cx.notify();
        let (sort, set) = {
            let grid = grid.read(cx).delegate();
            (grid.sort, grid.set.clone())
        };
        let Some(Sort { column, descending }) = sort else {
            drawn.sorting = None;
            return put(&grid, None, cx);
        };
        // The one before, still sorting, is dropped with its answer.
        drawn.sorting = Some(cx.spawn(async move |this, cx| {
            let rows = cx.background_spawn(async move { set.sorted(column, descending) });
            let rows = Arc::new(rows.await);
            let _ = this.update(cx, |this, cx| {
                let query = this.query_by_id(id);
                if let Some(drawn) = query.and_then(|query| query.results.drawn(at)) {
                    drawn.filter.changes += 1;
                }
                put(&grid, Some(rows), cx);
                cx.notify();
            });
        }));
    }
}

fn put(grid: &Entity<TableState<Grid>>, sorted: Option<Arc<Vec<usize>>>, cx: &mut App) {
    rearrange(grid, cx, |grid| {
        grid.sorted = sorted;
        grid.arrange();
    });
}
