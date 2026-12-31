//! A table's design in a tab beside the queries: its columns as the server
//! says they are, and the changes a person makes to them. Nothing is changed
//! here: `forms::design` shows what the changes can cause and the script, and
//! runs it. `cell` has what happens in a cell, `grid` draws it and `words` says
//! the warnings.
//!
//! What it asks goes on a short connection of its own whose database is
//! `master`: the queries name the table's.

use std::collections::BTreeMap;
use std::rc::Rc;

use gentle_core::sql::design::{
    BadDefault, BadName, BadType, Changes, Design, Problem, Severity, Target, Trait, Warning,
    query, script, valid_type, warnings,
};
use gentle_core::sql::library::Outcome;
use gpui_kit::*;

use super::edits::{Apart, Note, Read, Tone};
use super::forms::{confirm, open_design_changes};
use super::library::Sent;
use super::view::{DatabaseView, Origin};
use crate::shared::i18n::t;

mod cell;
mod grid;
#[cfg(test)]
pub(super) mod tests;
mod words;

pub(super) use cell::bind_keys;
use cell::{Cell, Field, Line, Typing};
pub(super) use words::{column_of, cost, grouped, template};

pub(super) const LOST_DESIGN: &str =
    "The changes to the design of a table that aren't made are lost.";

/// What stops each change of a column whatever it is, and of the table's name.
#[derive(Default)]
struct Locks {
    name: Option<Warning>,
    kind: Option<Warning>,
    null: Option<Warning>,
    default: Option<Warning>,
    drop: Option<Warning>,
}

pub(super) struct TableDesign {
    /// Tells it from the other pages.
    pub(super) id: usize,
    pub(super) database: String,
    schema: String,
    pub(super) table: String,
    pub(super) focus: FocusHandle,
    /// What the server said last.
    design: Option<Rc<Design>>,
    /// Why there is none.
    failed: Option<String>,
    /// By column.
    locks: Vec<Locks>,
    table_lock: Option<Warning>,
    /// What the table is, when none of it is changed here.
    fixed: Option<Trait>,
    changes: Changes,
    /// Types typed that aren't one: they are in the cells and not in `changes`.
    bad: BTreeMap<Line, (String, BadType)>,
    typing: Option<Typing>,
    /// The cell the keyboard is on.
    cursor: Option<Cell>,
    /// What the last review found wrong.
    wrong: Option<Cell>,
    note: Option<Note>,
    state: Read,
    /// Dropping it ignores the answer, and closes its connection.
    reading: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

/// What a change would be stopped by.
fn stopped(design: &Design, change: impl FnOnce(&mut Changes)) -> Option<Warning> {
    let mut changes = Changes::default();
    change(&mut changes);
    let found = warnings(design, &changes);
    found
        .into_iter()
        .find(|warning| warning.severity() == Severity::Blocked)
}

/// What stops a column from having any other type. One the server doesn't
/// convert to is no reason while there are others.
fn stops_types(design: &Design, column: usize) -> Option<Warning> {
    let now = &design.columns[column].declared.text;
    let name = now.split('(').next().unwrap_or_default();
    // One that only grows may be free of what stops the rest.
    let longer = [4000, 8000].map(|length| format!("{name}({length})"));
    let usual = gentle_core::sql::design::types().iter();
    let texts = longer
        .into_iter()
        .chain(usual.map(|text| (*text).to_owned()));
    let mut why = None;
    for kind in texts.filter_map(|text| valid_type(&text, &design.aliases).ok()) {
        if kind.text == *now {
            continue;
        }
        let stop = stopped(design, |changes| changes.set_type(design, column, kind))?;
        if why.is_none() || matches!(why, Some(Warning::NoConversion { .. })) {
            why = Some(stop);
        }
    }
    why
}

impl Locks {
    fn of(design: &Design, at: usize) -> Self {
        let column = &design.columns[at];
        Self {
            name: stopped(design, |changes| {
                changes.rename(design, at, &format!("{}_", column.name));
            }),
            kind: stops_types(design, at),
            null: stopped(design, |changes| {
                changes.set_nullable(design, at, !column.nullable);
            }),
            default: stopped(design, |changes| {
                changes.set_default(design, at, Some("0".into()));
            }),
            drop: stopped(design, |changes| changes.drop_column(design, at)),
        }
    }
}

impl TableDesign {
    /// Whether closing it loses something.
    pub(super) fn is_changed(&self) -> bool {
        !self.changes.is_empty()
            || !self.bad.is_empty()
            || self.typing.as_ref().is_some_and(|typing| typing.touched)
    }

    /// The changes, each column's as one.
    fn count(&self) -> usize {
        let counts = self.changes.counts();
        let more = self.bad.keys().filter(|line| match line {
            Line::Column(at) => self.changes.edit(*at).is_none(),
            _ => false,
        });
        counts.changed
            + counts.dropped
            + counts.added
            + usize::from(counts.renames_table)
            + more.count()
    }

    /// Whether it is what the server has, as far as anyone knows.
    fn can_change(&self) -> bool {
        self.design.is_some()
            && self.fixed.is_none()
            && self.reading.is_none()
            && self.state == Read::Fresh
    }

    fn say(&mut self, text: String, tone: Tone) {
        self.note = Some(Note { text, tone });
    }

    fn forget_changes(&mut self) {
        self.changes = Changes::default();
        self.bad.clear();
        self.typing = None;
        self.wrong = None;
    }

    /// Take what was just read. The same table keeps its changes: whatever was
    /// run did nothing.
    fn take(&mut self, design: Design) {
        self.failed = None;
        self.state = Read::Fresh;
        self.note = None;
        if self.design.as_deref() == Some(&design) {
            return;
        }
        self.forget_changes();
        self.cursor = None;
        self.table.clone_from(&design.table);
        self.locks = (0..design.columns.len())
            .map(|at| Locks::of(&design, at))
            .collect();
        let other = format!("{}_", design.table);
        self.table_lock = stopped(&design, |changes| changes.rename_table(&design, &other));
        let first = stopped(&design, |changes| changes.drop_column(&design, 0));
        self.fixed = match first {
            Some(Warning::Table(what)) => Some(what),
            _ => None,
        };
        self.design = Some(Rc::new(design));
    }
}

/// What the server says of the table, under the first of `names` it has.
async fn read(
    origin: Origin,
    database: String,
    schema: String,
    names: Vec<String>,
) -> Result<Design, String> {
    let apart = Apart::open(&origin, "master");
    apart.ready().await?;
    for name in names {
        let rows = apart.ask(query(&database, &schema, &name)).await?;
        if let Some(design) = Design::parse(&database, &schema, &name, &rows) {
            return Ok(design);
        }
    }
    Err(t("The server doesn't show the whole table: it may be gone or have another name, or this login may not see its definition.").into())
}

impl DatabaseView {
    pub(super) fn design(&self) -> Option<&TableDesign> {
        let id = self.shown_page?;
        self.designs.iter().find(|design| design.id == id)
    }

    fn design_mut(&mut self) -> Option<&mut TableDesign> {
        let id = self.shown_page?;
        self.design_by_id(id)
    }

    fn design_by_id(&mut self, id: usize) -> Option<&mut TableDesign> {
        self.designs.iter_mut().find(|design| design.id == id)
    }

    /// The design of a table, one tab for each.
    pub(super) fn open_design(
        &mut self,
        database: String,
        schema: String,
        table: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = |design: &&TableDesign| {
            (&design.database, &design.schema, &design.table) == (&database, &schema, &table)
        };
        if let Some(id) = self.designs.iter().find(same).map(|design| design.id) {
            return self.show_page(id, window, cx);
        }
        let id = self.next_page;
        self.next_page += 1;
        self.designs.push(TableDesign {
            id,
            database,
            schema,
            table,
            focus: cx.focus_handle(),
            design: None,
            failed: None,
            locks: Vec::new(),
            table_lock: None,
            fixed: None,
            changes: Changes::default(),
            bad: BTreeMap::new(),
            typing: None,
            cursor: None,
            wrong: None,
            note: None,
            state: Read::Fresh,
            reading: None,
            scroll: UniformListScrollHandle::new(),
        });
        self.show_page(id, window, cx);
        self.read_design(id, cx);
    }

    /// Read a design; a newer question replaces this one.
    fn read_design(&mut self, id: usize, cx: &mut Context<Self>) {
        let origin = self.origin();
        let Some(design) = self.design_by_id(id) else {
            return;
        };
        let Some(origin) = origin else {
            return;
        };
        let mut names = vec![design.table.clone()];
        // It may have the name it was being given.
        if design.state == Read::Unknown {
            names.extend(design.changes.table_name().map(str::to_owned));
        }
        let reading = read(
            origin,
            design.database.clone(),
            design.schema.clone(),
            names,
        );
        design.reading = Some(cx.spawn(async move |this, cx| {
            let found = reading.await;
            let _ = this.update(cx, |this, cx| {
                let Some(design) = this.design_by_id(id) else {
                    return;
                };
                design.reading = None;
                match found {
                    Ok(found) => design.take(found),
                    Err(why) if design.design.is_none() => design.failed = Some(why),
                    Err(why) => {
                        // What it had is no newer than before.
                        if design.state == Read::Fresh {
                            design.state = Read::Outdated;
                        }
                        let text = t("The design couldn't be read again: {error}");
                        design.say(text.replace("{error}", &why), Tone::Bad);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Read the shown one again, once agreed if that may lose changes.
    fn refresh_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_design_cell(true, window, cx);
        let Some(design) = self.design() else {
            return;
        };
        let id = design.id;
        if !design.is_changed() {
            return self.read_design(id, cx);
        }
        let this = cx.weak_entity();
        confirm(
            t("Read the design again?"),
            vec![t("If the table isn't as it was, the changes that aren't made are lost.").into()],
            t("Read it again"),
            move |_, cx| {
                let _ = this.update(cx, |this, cx| this.read_design(id, cx));
            },
            window,
            cx,
        );
    }

    /// Several changes ask first.
    fn discard_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_design_cell(true, window, cx);
        let Some(design) = self.design_mut() else {
            return;
        };
        let id = design.id;
        if design.count() <= 1 {
            design.forget_changes();
            design.note = None;
            return cx.notify();
        }
        let this = cx.weak_entity();
        confirm(
            t("Discard every change?"),
            vec![t(LOST_DESIGN).into()],
            t("Lose the changes"),
            move |_, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let Some(design) = this.design_by_id(id) {
                        design.forget_changes();
                        design.note = None;
                    }
                    cx.notify();
                });
            },
            window,
            cx,
        );
    }

    /// Asks first when it would lose changes.
    pub(super) fn close_design(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(design) = self.design_by_id(id) else {
            return;
        };
        if !design.is_changed() {
            return self.close_design_now(id, window, cx);
        }
        let this = cx.weak_entity();
        confirm(
            t("Close the design?"),
            vec![t(LOST_DESIGN).into()],
            t("Lose the changes"),
            move |window, cx| {
                let _ = this.update(cx, |this, cx| this.close_design_now(id, window, cx));
            },
            window,
            cx,
        );
    }

    fn close_design_now(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.designs.retain(|design| design.id != id);
        if self.shown_page == Some(id) {
            self.show_query(self.active, window, cx);
        }
        cx.notify();
    }

    /// Show what the changes can cause and their script, or the cell that needs
    /// something else.
    fn review_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_design_cell(true, window, cx);
        let origin = self.origin();
        let Some(tab) = self.design_mut().filter(|design| design.can_change()) else {
            return;
        };
        let (Some(design), Some(origin)) = (tab.design.clone(), origin) else {
            return;
        };
        let cell = |line, field| Cell { line, field };
        if let Some((line, (_, why))) = tab.bad.first_key_value() {
            let text = words::bad_type(&tab.name_of(*line), *why);
            tab.point_at(text, cell(*line, Field::Type));
            return cx.notify();
        }
        let at = |target| match target {
            Target::Table => Line::Table,
            Target::Column(at) => Line::Column(at),
            Target::Added(at) => Line::Added(at),
        };
        let problem = match script(&design, &tab.changes) {
            // The dialog says what blocks them.
            Ok(_) | Err(Problem::Blocked(_)) => None,
            Err(Problem::NoChanges) => return,
            Err(Problem::OtherDesign) => {
                Some((t("The changes aren't of this design. Read it again."), None))
            }
            Err(Problem::Name { of, why }) => {
                let text = match why {
                    BadName::Empty => "It needs a name.",
                    BadName::TooLong => "A name has 128 characters at most.",
                    BadName::Character => "The name has a character that a script can't carry.",
                    BadName::Repeated => "Another column has that name.",
                };
                Some((t(text), Some(cell(at(of), Field::Name))))
            }
            Err(Problem::Default { of, why }) => {
                let text = match why {
                    BadDefault::Empty => "Type a default, or leave it without one.",
                    BadDefault::NotOneValue => {
                        "The default isn't one value: check its quotes and parentheses, without comments, “;” or GO."
                    }
                };
                Some((t(text), Some(cell(at(of), Field::Default))))
            }
            Err(Problem::NothingToFillWith(at)) => Some((
                t("It needs a default to give to the rows with NULL."),
                Some(cell(Line::Column(at), Field::Default)),
            )),
            Err(Problem::NoColumnsLeft) => {
                Some((t("A table keeps at least one of the columns it has."), None))
            }
        };
        match problem {
            Some((text, Some(cell))) => tab.point_at(text.into(), cell),
            Some((text, None)) => tab.say(text.into(), Tone::Bad),
            None => {
                tab.note = None;
                tab.wrong = None;
                let (id, changes) = (tab.id, tab.changes.clone());
                let (view, connection) = (cx.weak_entity(), origin.connection.clone());
                let database = design.database.clone();
                let ended = Rc::new(
                    move |sql, outcome, elapsed, window: &mut Window, cx: &mut App| {
                        let run = Sent::past(sql, &connection, &database, elapsed);
                        let _ = view.update(cx, |this, cx| {
                            this.design_ended(id, outcome, cx);
                            this.keep_run(run, elapsed, outcome, window, cx);
                        });
                    },
                );
                open_design_changes(design, changes, ended, &origin, window, cx);
            }
        }
        cx.notify();
    }

    /// The script that made the changes of a design ended, or was lost.
    fn design_ended(&mut self, id: usize, outcome: Outcome, cx: &mut Context<Self>) {
        let failed = matches!(outcome, Outcome::Failed { .. });
        if let Some(design) = self.design_by_id(id) {
            match outcome {
                Outcome::Done { .. } => {
                    if let Some(name) = design.changes.table_name() {
                        design.table = name.to_owned();
                    }
                    design.forget_changes();
                    design.state = Read::Outdated;
                    let text = "The changes are made. This is still the design from before.";
                    design.say(t(text).into(), Tone::Warning);
                }
                Outcome::Failed { .. } => {
                    let text = "Nothing was changed in the table. The changes are still here.";
                    design.say(t(text).into(), Tone::Bad);
                }
                Outcome::Cancelled | Outcome::Lost => {
                    design.state = Read::Unknown;
                    let text = "It isn't known whether the changes were made. Read the design again to see what the server has.";
                    design.say(t(text).into(), Tone::Warning);
                }
            }
        }
        if matches!(outcome, Outcome::Done { .. }) {
            self.read_design(id, cx);
        }
        if !failed {
            self.explorer_changed(cx);
        }
        cx.notify();
    }
}
