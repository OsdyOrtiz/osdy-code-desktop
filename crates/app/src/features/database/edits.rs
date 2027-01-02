//! Changing the rows of a result. The server says whether it can be done, the
//! changes stay in the grid, and `forms::changes` shows the script that writes
//! them and runs it. `cell` has what happens in a cell, `bar` the line over
//! the grid.
//!
//! What this asks the server goes on short connections of its own, to the
//! database the result came from: the query may be on another by now, and the
//! explorer's is the tree's.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use async_channel::Receiver;
use gentle_core::sql::connection::Connection;
use gentle_core::sql::library::Outcome;
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::rows::{self, Changes, Editable, Misfit, NotEditable, Problem, Row};
use gpui_kit::component::table::TableState;
use gpui_kit::*;

use super::driver::{Driver, Event, Message};
use super::filter::rearrange;
use super::forms::{RowChanges, confirm, open_changes};
use super::library::Sent;
use super::query::LOST_CHANGES;
use super::results::{Arranged, Drawn, Grid, Source};
use super::view::{DatabaseView, Origin};
use crate::shared::i18n::t;

mod bar;
mod cell;
mod compose;
#[cfg(test)]
pub(super) mod tests;

pub(super) use bar::{line, mark};
pub(super) use cell::{
    KeepAndDown, KeepAndLeft, KeepAndNext, KeepAndPrevious, KeepAndRight, KeepAndUp, Typing,
    bind_keys, read_only,
};

/// What the grid draws of the changes.
#[derive(Clone)]
pub(super) struct Edits {
    pub(super) editable: Rc<Editable>,
    pub(super) changes: Changes,
    /// The rows of the result that were ever changed: a filter keeps the ones
    /// that still are.
    touched: BTreeSet<usize>,
    /// The cell being typed in, by the result's column.
    pub(super) open: Option<(Row, usize, Entity<gpui_kit::component::input::InputState>)>,
    /// What the last script couldn't be written for.
    pub(super) wrong: Option<(Row, Option<usize>)>,
}

impl Edits {
    fn new(editable: Rc<Editable>) -> Self {
        Self {
            editable,
            changes: Changes::default(),
            touched: BTreeSet::new(),
            open: None,
            wrong: None,
        }
    }

    pub(super) fn is_changed(&self, row: Row) -> bool {
        let columns = 0..self.editable.columns.len();
        self.changes.is_deleted(row)
            || columns
                .into_iter()
                .any(|at| self.changes.value(row, at).is_some())
    }

    /// The result's rows with changes, in order.
    pub(super) fn changed(&self) -> impl Iterator<Item = usize> {
        let touched = self.touched.iter().copied();
        touched.filter(|at| self.is_changed(Row::Shown(*at)))
    }

    /// Rows changed, deleted and added.
    fn count(&self) -> usize {
        let counts = self.changes.counts();
        counts.changed + counts.deleted + counts.added
    }

    fn change(&mut self, row: Row, with: impl FnOnce(&mut Changes)) {
        with(&mut self.changes);
        if let Row::Shown(at) = row {
            self.touched.insert(at);
        }
        self.wrong = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Quiet,
    Good,
    Warning,
    Bad,
}

/// What there is to say about the changes, until something else is.
pub(super) struct Note {
    pub(super) text: String,
    pub(super) tone: Tone,
}

/// Whether the grid has what the server has.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Read {
    /// As far as anyone knows.
    Fresh,
    /// The changes were written and the rows not read again.
    Outdated,
    /// Nobody knows whether the changes were written.
    Unknown,
}

pub(super) enum Mode {
    Off,
    /// The server is asked whether it can be edited.
    Asking {
        /// Dropping it ignores the answer.
        _answer: Task<()>,
    },
    /// Why it can't.
    Refused(String),
    On {
        note: Option<Note>,
        read: Read,
        /// The rows are being read again.
        reading: Option<Task<()>>,
    },
}

impl Mode {
    fn on(note: Option<Note>, read: Read) -> Self {
        Self::On {
            note,
            read,
            reading: None,
        }
    }

    fn can_change(&self) -> bool {
        matches!(
            self,
            Self::On {
                read: Read::Fresh,
                reading: None,
                ..
            }
        )
    }
}

/// Why a result can't be edited, and what to do about it.
fn explain(why: NotEditable) -> String {
    let text = match why {
        NotEditable::SeveralTables => {
            "Its columns come from several tables. Select from only one to edit it."
        }
        NotEditable::NotATable => {
            "It doesn't come straight from a table: a view, a synonym or a function can't be edited here."
        }
        NotEditable::LinkedServer => "Its table is on another server. Connect to it to edit it.",
        NotEditable::Computed => {
            "Its columns are calculated. Select the table's own columns to edit them."
        }
        NotEditable::NoPrimaryKey => {
            "Its table has no primary key, so a row can't be told from another."
        }
        NotEditable::KeyNotShown(missing) => {
            let text = match missing.len() {
                1 => "Add the primary key's column {columns} to the SELECT to edit it.",
                _ => "Add the primary key's columns {columns} to the SELECT to edit it.",
            };
            return t(text).replace("{columns}", &missing.join(", "));
        }
        NotEditable::KeyNotExact(column) => {
            let text = "The type of the primary key's column {column} can't find its row again.";
            return t(text).replace("{column}", &column);
        }
        NotEditable::Unknown => "The server doesn't say where its columns come from.",
    };
    t(text).into()
}

/// What is wrong with a value for its column.
fn misfit(misfit: Misfit, declared: &str) -> String {
    let text = match misfit {
        Misfit::Decimals if declared == "datetime" => {
            "the third decimal of a {type} can only be 0, 3 or 7"
        }
        Misfit::Null => "it can't be NULL",
        Misfit::Format => "it isn't written as a {type}",
        Misfit::Range => "it's out of the range of a {type}, or doesn't exist",
        Misfit::Decimals => "a {type} doesn't keep that many decimals",
        Misfit::TooLong(most) => {
            let text = t("it's longer than the {count} characters it holds");
            return text.replace("{count}", &most.to_string());
        }
        Misfit::Character => "it has a character that a script can't carry",
    };
    t(text).replace("{type}", declared)
}

/// The text of a problem, and the cell or the row it is at.
fn describe(problem: Problem, editable: &Editable) -> (String, Option<(Row, Option<usize>)>) {
    let at = |text: &'static str, column: usize| {
        let name = editable.columns.get(column).map(|column| &*column.name);
        t(text).replace("{column}", name.unwrap_or_default())
    };
    match problem {
        Problem::NoChanges => (t("There is nothing to write.").into(), None),
        Problem::OtherResult => (
            t("The changes aren't of this result. Run the query again.").into(),
            None,
        ),
        Problem::ReadOnly { row, column } => (
            at("{column}: the server gives its values.", column),
            Some((row, Some(column))),
        ),
        Problem::Value {
            row,
            column,
            misfit: why,
        } => {
            let declared = (editable.columns.get(column)).map(|column| &*column.declared);
            let why = misfit(why, declared.unwrap_or_default());
            let text = at("{column}: {why}.", column).replace("{why}", &why);
            (text, Some((row, Some(column))))
        }
        Problem::Unreadable { row, column } => (
            at(
                "{column}: what the server sent isn't all text, so this row can't be found again safely.",
                column,
            ),
            Some((row, Some(column))),
        ),
        Problem::NoRow(row) => (
            t("This row isn't in the table: an outer join added it.").into(),
            Some((row, None)),
        ),
        Problem::Repeated(row) => (
            t("This is the same row of the table as another changed one.").into(),
            Some((row, None)),
        ),
    }
}

/// The first event of a connection, which has to be on `database`.
pub(super) fn check_database(now: &str, database: &str) -> Result<(), String> {
    if now == database {
        return Ok(());
    }
    let text = t("The connection opened in {now} and not in {database}, so nothing was done.");
    Err(text.replace("{now}", now).replace("{database}", database))
}

/// A connection for one question or two.
pub(super) struct Apart {
    driver: Driver,
    events: Receiver<Event>,
    database: String,
}

impl Apart {
    pub(super) fn open(origin: &Origin, database: &str) -> Self {
        let (driver, events) = origin.at(database).dial();
        Self {
            driver,
            events,
            database: database.to_owned(),
        }
    }

    /// Wait until it is where it should.
    pub(super) async fn ready(&self) -> Result<(), String> {
        match self.events.recv().await {
            Ok(Event::Connected(session)) => check_database(&session.database, &self.database),
            Ok(Event::Refused(problem) | Event::Lost(problem)) => Err(problem.detail),
            _ => Err(t("The connection failed.").into()),
        }
    }

    pub(super) async fn ask(&self, sql: String) -> Result<ResultSet, String> {
        match self.answer(sql).await {
            Some(Ok(set)) => Ok(set),
            Some(Err(message)) => Err(message.text),
            None => Err(t("The connection was lost.").into()),
        }
    }

    /// What the server says, as it says it; `None` if the connection died.
    pub(super) async fn answer(&self, sql: String) -> Option<Result<ResultSet, Message>> {
        self.driver.query(sql).recv().await.ok()
    }
}

/// Where the rows of `set` come from.
async fn find_out(apart: Apart, describe: String, set: &ResultSet) -> Result<Editable, String> {
    apart.ready().await?;
    let described = apart.ask(describe).await?;
    let key = rows::key_query(&described).map_err(explain)?;
    let key = apart.ask(key).await?;
    let editable = Editable::parse(&described, &key).map_err(explain)?;
    let names = editable.columns.iter().map(|column| &column.name);
    if names.eq(&set.columns) {
        Ok(editable)
    } else {
        Err(t("Its table has changed since. Run the query again to edit it.").into())
    }
}

impl DatabaseView {
    /// How the shown result is drawn.
    pub(super) fn drawn(&mut self) -> Option<&mut Drawn> {
        let results = &mut self.query_mut().results;
        results.drawn(results.shown)
    }

    /// How the result of `grid` is drawn, while it is still there.
    fn drawn_of(&mut self, grid: &WeakEntity<TableState<Grid>>) -> Option<&mut Drawn> {
        let id = grid.entity_id();
        let mut results = self.queries.iter_mut().map(|query| &mut query.results);
        results.find_map(|results| results.drawn_by(id))
    }

    /// Whether the server that gave the result is the one of `origin`.
    fn origin_of(&self, source: &Source) -> Result<Origin, String> {
        let origin = self.origin().filter(|origin| {
            let Connection { id, server, .. } = &origin.connection;
            (id, server) == (&source.connection, &source.server)
        });
        origin.ok_or_else(|| t("Connect to its server to edit it.").into())
    }

    pub(super) fn toggle_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drawn) = self.drawn() else {
            return;
        };
        match drawn.mode {
            Mode::Off => self.ask_to_edit(window, cx),
            Mode::On { .. } => {
                self.leave_cell(true, window, cx);
                self.lose_changes(
                    "Stop editing?",
                    |this, _, cx| this.stop_editing(cx),
                    window,
                    cx,
                );
            }
            Mode::Asking { .. } | Mode::Refused(_) => {
                drawn.mode = Mode::Off;
                cx.notify();
            }
        }
    }

    /// Ask the server whether the shown result can be edited.
    fn ask_to_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let results = &self.query().results;
        let (Some(set), source) = (results.sets.get(results.shown).cloned(), results.source())
        else {
            return;
        };
        let asked = source
            .and_then(|source| Some((rows::describe_query(&source.sql()?)?, source.clone())))
            .ok_or_else(|| {
                let text = "Only the result of one plain SELECT can be edited. Select only that one and run it.";
                t(text).to_owned()
            })
            .and_then(|(describe, source)| {
                let origin = self.origin_of(&source)?;
                Ok((describe, Apart::open(&origin, &source.database)))
            });
        let mode = match asked {
            Err(why) => Mode::Refused(why),
            Ok((describe, apart)) => {
                let grid = results.grid().map(Entity::downgrade);
                let answer = cx.spawn_in(window, async move |this, cx| {
                    let found = find_out(apart, describe, &set).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let Some(grid) = grid {
                            this.start_editing(&grid, found, window, cx);
                        }
                    });
                });
                Mode::Asking { _answer: answer }
            }
        };
        if let Some(drawn) = self.drawn() {
            drawn.mode = mode;
        }
        cx.notify();
    }

    fn start_editing(
        &mut self,
        grid: &WeakEntity<TableState<Grid>>,
        found: Result<Editable, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drawn) = self.drawn_of(grid) else {
            return;
        };
        let grid = drawn.grid.clone();
        drawn.mode = match found {
            Ok(editable) => {
                grid.update(cx, |grid, cx| {
                    grid.delegate_mut().edits = Some(Edits::new(Rc::new(editable)));
                    cx.notify();
                });
                grid.focus_handle(cx).focus(window, cx);
                Mode::on(None, Read::Fresh)
            }
            Err(why) => Mode::Refused(why),
        };
        cx.notify();
    }

    fn stop_editing(&mut self, cx: &mut Context<Self>) {
        if let Some(drawn) = self.drawn() {
            drawn.stop_editing(cx);
        }
        cx.notify();
    }

    /// Do it, once agreed if it loses changes.
    fn lose_changes(
        &mut self,
        title: &'static str,
        then: fn(&mut Self, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drawn) = self.drawn() else {
            return;
        };
        if !drawn.has_changes(cx) {
            return then(self, window, cx);
        }
        let this = cx.weak_entity();
        confirm(
            t(title),
            vec![t(LOST_CHANGES).into()],
            t("Lose the changes"),
            move |window, cx| {
                let _ = this.update(cx, |this, cx| then(this, window, cx));
            },
            window,
            cx,
        );
    }

    /// Several rows ask first.
    fn discard_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_cell(true, window, cx);
        let count = self.edits(cx).map_or(0, Edits::count);
        if count > 1 {
            self.lose_changes("Discard every change?", Self::discard_now, window, cx);
        } else {
            self.discard_now(window, cx);
        }
    }

    fn discard_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_with(cx, |edits, _| {
            *edits = Edits::new(edits.editable.clone());
        });
        self.focus_grid(window, cx);
    }

    /// The shown grid's changes.
    fn edits<'a>(&self, cx: &'a App) -> Option<&'a Edits> {
        let grid = self.query().results.grid()?.clone();
        grid.read(cx).delegate().edits.as_ref()
    }

    /// Change them, unless the rows aren't what the server has.
    fn edit_with(&mut self, cx: &mut Context<Self>, with: impl FnOnce(&mut Edits, &ResultSet)) {
        let Some(drawn) = self.drawn() else {
            return;
        };
        if let Mode::On { note, .. } = &mut drawn.mode {
            *note = None;
        }
        if !drawn.mode.can_change() {
            return cx.notify();
        }
        drawn.grid.clone().update(cx, |grid, cx| {
            let grid = grid.delegate_mut();
            if let Some(edits) = &mut grid.edits {
                with(edits, &grid.set);
            }
            cx.notify();
        });
        cx.notify();
    }

    fn say(&mut self, text: String, tone: Tone, cx: &mut Context<Self>) {
        if let Some(Drawn {
            mode: Mode::On { note, .. },
            ..
        }) = self.drawn()
        {
            *note = Some(Note { text, tone });
        }
        cx.notify();
    }

    fn focus_grid(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(grid) = self.query().results.grid() {
            grid.focus_handle(cx).focus(window, cx);
        }
    }

    /// Show the script that writes the changes, or the cell that needs another
    /// value.
    fn review_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_cell(true, window, cx);
        let can = self.drawn().is_some_and(|drawn| drawn.mode.can_change());
        let results = &self.query().results;
        let (Some(set), Some(source), Some(edits), true) = (
            results.sets.get(results.shown).cloned(),
            results.source().cloned(),
            self.edits(cx).cloned(),
            can,
        ) else {
            return;
        };
        let editable = &edits.editable;
        let written = match rows::script(editable, &set, &edits.changes) {
            Ok(written) => written,
            Err(problem) => {
                let (text, at) = describe(problem, editable);
                return self.point_at(text, at, window, cx);
            }
        };
        let (Ok(origin), Some(select), Some(grid)) = (
            self.origin_of(&source),
            source.sql(),
            self.query().results.grid().map(Entity::downgrade),
        ) else {
            let text = t("Connect to its server to edit it.");
            return self.say(text.into(), Tone::Bad, cx);
        };
        let script = written.sql;
        let (view, connection) = (cx.weak_entity(), origin.connection.clone());
        let (ended_view, ended_grid) = (view.clone(), grid.clone());
        let (database, sent) = (editable.database.clone(), script.clone());
        let page = RowChanges {
            script,
            unchecked: written.unchecked,
            unseen: written.unseen,
            table: format!("{}.{}", editable.schema, editable.table),
            database: editable.database.clone(),
            counts: edits.changes.counts(),
            on: source.database.clone(),
            select,
            written: false,
            ended: Rc::new(move |outcome, elapsed, window, cx| {
                let run = Sent::past(sent.clone(), &connection, &database, elapsed);
                let _ = ended_view.update(cx, |this, cx| {
                    this.changes_ended(&ended_grid, outcome, cx);
                    this.keep_run(run, elapsed, outcome, window, cx);
                });
            }),
            read: Rc::new(move |set, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    let text = "Written. The query ran again, so these are the server's rows.";
                    this.read_again(&grid, Ok(set), text, window, cx);
                });
            }),
        };
        open_changes(page, &origin, window, cx);
    }

    /// Say what is wrong, with its cell selected.
    fn point_at(
        &mut self,
        text: String,
        at: Option<(Row, Option<usize>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.say(text, Tone::Bad, cx);
        let (Some(grid), Some((row, column))) = (self.query().results.grid().cloned(), at) else {
            return;
        };
        grid.update(cx, |grid, cx| {
            if let Some(edits) = &mut grid.delegate_mut().edits {
                edits.wrong = Some((row, column));
            }
            if let Some(at) = grid.delegate().find(row) {
                let column = column.and_then(|column| grid.delegate().view_column(column));
                grid.set_selected_cell(at, column.unwrap_or(0), cx);
            }
            cx.notify();
        });
        self.focus_grid(window, cx);
    }

    /// The script that wrote `grid`'s changes ended, or was lost.
    fn changes_ended(
        &mut self,
        grid: &WeakEntity<TableState<Grid>>,
        outcome: Outcome,
        cx: &mut Context<Self>,
    ) {
        let Some(drawn) = self.drawn_of(grid) else {
            return;
        };
        let (text, tone, read) = match outcome {
            Outcome::Done { .. } => (
                "Written, but the grid still has the rows from before.",
                Tone::Warning,
                Read::Outdated,
            ),
            Outcome::Failed { .. } => (
                "Nothing was written. The changes are still here.",
                Tone::Bad,
                Read::Fresh,
            ),
            Outcome::Cancelled | Outcome::Lost => (
                "It isn't known whether the changes were written. Refresh to see what the server has.",
                Tone::Warning,
                Read::Unknown,
            ),
        };
        let note = Note {
            text: t(text).into(),
            tone,
        };
        drawn.mode = Mode::on(Some(note), read);
        if read == Read::Outdated {
            drawn.grid.clone().update(cx, |grid, cx| {
                if let Some(edits) = &mut grid.delegate_mut().edits {
                    *edits = Edits::new(edits.editable.clone());
                }
                cx.notify();
            });
        }
        cx.notify();
    }

    fn ask_to_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_cell(false, window, cx);
        self.lose_changes("Refresh the rows?", Self::refresh_rows, window, cx);
    }

    /// Run again the SELECT that gave the shown result, apart from the query.
    fn refresh_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let results = &self.query().results;
        let (Some(source), Some(grid)) = (results.source().cloned(), results.grid()) else {
            return;
        };
        let grid = grid.downgrade();
        let opened = self.origin_of(&source).map(|origin| {
            let sql = source.sql().unwrap_or_default();
            (sql, Apart::open(&origin, &source.database))
        });
        let (sql, apart) = match opened {
            Ok(opened) => opened,
            Err(why) => return self.say(why, Tone::Bad, cx),
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let set = async {
                apart.ready().await?;
                apart.ask(sql).await
            };
            let set = set.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.read_again(&grid, set, "These are the server's rows now.", window, cx);
            });
        });
        if let Some(Drawn {
            mode: Mode::On { reading, .. },
            ..
        }) = self.drawn()
        {
            *reading = Some(task);
        }
        cx.notify();
    }

    /// Put the rows just read in `grid`, in place of the ones it had and of
    /// their changes. With other columns it can't.
    fn read_again(
        &mut self,
        grid: &WeakEntity<TableState<Grid>>,
        set: Result<ResultSet, String>,
        done: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = grid.entity_id();
        let Some((query, at)) = self.queries.iter_mut().find_map(|query| {
            let at = query.results.place_of(id)?;
            Some((query, at))
        }) else {
            return;
        };
        let columns = &query.results.sets[at].columns;
        let set = set.and_then(|set| match set.columns == *columns {
            true => Ok(set),
            false => Err(t("The query gives other columns now: run it again.").into()),
        });
        let set = match set {
            Ok(set) => Arc::new(set),
            Err(why) => {
                if let Some(Drawn {
                    mode:
                        Mode::On {
                            note,
                            read,
                            reading,
                        },
                    ..
                }) = query.results.drawn(at)
                {
                    *reading = None;
                    // What it had is no newer than before.
                    if *read == Read::Fresh {
                        *read = Read::Outdated;
                    }
                    let text = t("The rows couldn't be read again: {error}");
                    *note = Some(Note {
                        text: text.replace("{error}", &why),
                        tone: Tone::Bad,
                    });
                }
                return cx.notify();
            }
        };
        self.replace_rows(grid, set, done, window, cx);
    }

    /// Put `set` in `grid` once it is known how its filter and its sort leave
    /// it: nobody sees, or copies, one without the other.
    fn replace_rows(
        &mut self,
        grid: &WeakEntity<TableState<Grid>>,
        set: Arc<ResultSet>,
        done: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drawn) = self.drawn_of(grid) else {
            return;
        };
        let arrangement = drawn.arrangement(cx);
        let (wanted, rows) = (arrangement.clone(), set.clone());
        let arranged = cx.background_spawn(async move { wanted.of(&rows) });
        let grid = grid.clone();
        drawn.replacing = Some(cx.spawn_in(window, async move |this, cx| {
            let arranged = arranged.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let now = this.drawn_of(&grid).map(|drawn| drawn.arrangement(cx));
                if now.as_ref() == Some(&arrangement) {
                    this.put_rows(&grid, set, arranged, done, window, cx);
                } else {
                    // Filtered or sorted in some other way meanwhile.
                    this.replace_rows(&grid, set, done, window, cx);
                }
            });
        }));
    }

    fn put_rows(
        &mut self,
        grid: &WeakEntity<TableState<Grid>>,
        set: Arc<ResultSet>,
        arranged: Arranged,
        done: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = grid.entity_id();
        let mut results = self.queries.iter_mut().map(|query| &mut query.results);
        let Some((results, at)) = results.find_map(|results| {
            let at = results.place_of(id)?;
            Some((results, at))
        }) else {
            return;
        };
        results.sets[at] = set.clone();
        let Some(drawn) = results.drawn(at) else {
            return;
        };
        drawn.stop_arranging();
        let note = Note {
            text: t(done).into(),
            tone: Tone::Good,
        };
        drawn.mode = Mode::on(Some(note), Read::Fresh);
        rearrange(&drawn.grid.clone(), cx, |grid| {
            if let Some(edits) = &mut grid.edits {
                *edits = Edits::new(edits.editable.clone());
            }
            grid.replace(set, arranged);
        });
        self.focus_grid(window, cx);
        cx.notify();
    }
}
