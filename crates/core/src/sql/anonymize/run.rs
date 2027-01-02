//! A whole run (ADR-0013) as steps, for an app that connects and a person who
//! decides. Nothing here connects, has a clock or writes a file.
//!
//! [`Run::step`] says what to do now, the same until it is done:
//! [`Run::answer`] with what a batch gave, [`Run::done`] for what the app does
//! by itself, and what the person says while it [waits](Wait). Whatever goes
//! wrong is told with [`Run::fail`]: then the run looks at what it left on the
//! server and waits, and drops nothing until the person says so.
//!
//! One connection runs every [`Step::Run`], each batch in its database. The
//! steps can't be skipped: what comes next is made here from the answers, by
//! the types of [`script`](super::script).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use super::script::server::{self, Identity, Photo, Space};
use super::script::{
    Answer, Batch, Coverage, Decision, Failure, Names, Phase, Problem, Ready, Refusal, Script,
    Source,
};
use super::{ColumnId, Finding, Group, Rule, Sample, Table, classify};
use crate::sql::dump::structure::{self, Effect, NotCopied, Reader, Structure};
use crate::sql::dump::{objects_query, parse_objects};
use crate::sql::results::ResultSet;
use crate::sql::scripts::{self, BackupFile, is_system};
use crate::sql::table_script::cell;
use crate::sql::{ident, qualified};

mod asked;
mod cleanup;
mod read;
#[cfg(test)]
mod tests;

pub use asked::{Backup, Reject, backup_files_query};
pub use cleanup::{Cleanup, Is, Named, Record, Remains, What};

/// What the server refuses with when a proof fails, and never a module's own.
const REFUSED: u32 = 50_000;
/// There is no certificate for what is encrypted.
const NO_CERTIFICATE: u32 = 33_111;
/// The values of each column that stay to be shown.
const SHOWN: usize = 3;
const MASTER: &str = "master";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum From {
    /// A file on the server's disks.
    Backup(String),
    /// A database of the same server, read from a snapshot.
    Live(String),
}

/// What to do now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Then [`Run::answer`], or [`Run::fail`].
    Run(Batch),
    /// Write it on this computer, and then [`Run::done`].
    Save(Record),
    /// Take out the one of this run, and then [`Run::done`].
    Forget(String),
    /// Connect again, and then [`Run::done`]; or [`Run::fail`].
    Connect,
    Wait(Wait),
    End(End),
}

/// What waits for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait {
    /// [`Run::choose`] one of the file's backups.
    Backup(Vec<Backup>),
    /// [`Run::go_on`] makes the temporary copy.
    Start(Start),
    /// [`Run::decide`] and [`Run::include`], and then [`Run::go_on`]. With what
    /// was found and can't be with the decisions there were.
    Decide(Vec<(Problem, u64)>),
    /// [`Run::begin`] makes the new database, with all of it marked by the
    /// person; [`Run::back`] to decide again.
    Review(Review),
    /// It was cut.
    Left(Left),
}

/// What is about to be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The databases with the real data.
    pub temporary: Vec<String>,
    /// The bytes it takes, and the free ones of the disks where it goes, if the
    /// server says.
    pub need: Option<u64>,
    pub free: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub found: Vec<(Problem, u64)>,
    pub not_copied: Vec<NotCopied>,
    /// The indexes whose filter will take other rows.
    pub moved_filters: Vec<String>,
    /// As [`Start`]'s, of the new database. An estimate: it stops nothing.
    pub need: Option<u64>,
    pub free: Option<u64>,
    pub coverage: Coverage,
}

/// What a cut run has on the server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    pub why: Option<Why>,
    /// [`Run::clean`] drops the proved ones; [`Run::drop_named`], one without
    /// proof. None of the others.
    pub remains: Vec<Remains>,
    /// [`Run::retry`] can go on from there.
    pub retry: bool,
    /// The new one was checked and only has to be [opened](Cleanup::open).
    pub opens: bool,
}

/// Why it was cut, without the server's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    Failed(Failure),
    Stopped,
    Lost,
    /// The record couldn't be written: nothing goes on without it.
    Record,
    Rejected(Reject),
    /// An answer that isn't what was asked, or is cut.
    Unanswered,
    /// The new database isn't right.
    Found(Vec<(Problem, u64)>),
    /// The source changed since it was decided.
    Changed,
    Refused(Refusal),
    /// The server's disk is nearly full.
    NoRoom,
    /// The `DROP` left it there.
    StillThere,
}

/// What the app says didn't work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// The server's error, by its number.
    Error(u32),
    /// The person stopped it, and the server already undid what ran.
    Stopped,
    /// There is no connection any more.
    Lost,
    /// The app couldn't write on this computer.
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Done(Box<Report>),
    /// Nothing was made.
    Rejected(Reject),
    /// With what is still there: when it isn't empty of ours, the record stays.
    Stopped(Left),
    /// The record is of another server, or this login can't see whether its
    /// databases are there. It stays.
    OtherServer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub new: String,
    /// It still has all the real data.
    pub backup: Option<String>,
    pub columns: Vec<Decided>,
    pub not_copied: Vec<NotCopied>,
    /// The modules the server didn't create.
    pub failed: Vec<Failure>,
    /// What was found and let be.
    pub accepted: Vec<(Problem, u64)>,
    pub coverage: Coverage,
    pub times: Vec<(Phase, Duration)>,
}

/// What was done with a column and by whose decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decided {
    /// Quoted.
    pub place: String,
    pub rule: Rule,
    pub by: By,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// The person confirmed what was proposed.
    Proposal,
    /// The person chose something else, or there was no proposal.
    Person,
    /// It goes with the one its foreign key points to.
    Key,
    Server,
}

/// Where a run is, for its bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub phase: Phase,
    pub purpose: &'static str,
    /// Of what, quoted; may be empty.
    pub place: String,
    /// The batches of the phase that are done, and all of them when it is
    /// known.
    pub done: usize,
    pub total: Option<usize>,
    /// The rows of the tables that were filled, and of all.
    pub rows: (u64, u64),
}

/// What is being done with the batches it has.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    Server,
    Label,
    Backups,
    Files,
    Keys,
    Source,
    DataFiles,
    Volumes,
    Copy,
    Photo,
    /// What the restored copy is, before its options change.
    CopyIs,
    Options,
    /// Of the structure: `true` when it is read again.
    Objects(bool),
    Links(bool),
    Parts(bool),
    Describe,
    Sample,
    /// The first rows of the tables that gave few.
    First(Vec<usize>),
    Empty(Vec<(usize, Vec<usize>)>),
    Prepare,
    Room,
    Create,
    Fill,
    Drop,
    Open,
}

#[derive(Debug)]
enum State {
    Doing {
        stage: Stage,
        batches: Vec<Batch>,
        answers: Vec<ResultSet>,
    },
    Saving(Box<State>),
    /// Nothing is left but its record.
    Finishing,
    Backup,
    Start,
    Decide,
    Review,
    /// What was left is [`Run::cleanup`]'s.
    Cut,
    Ended(End),
}

/// Where it goes on after a cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Back {
    Nowhere,
    Read,
    Decide,
    Prepare,
    Review,
    /// Without the new one, with the same lists and decisions.
    Create,
    Drop,
    Open,
}

pub struct Run {
    from: From,
    new: String,
    /// The mark, and what the temporary names end with.
    run: String,
    suffix: String,
    state: State,
    server: asked::Server,
    backups: Vec<Backup>,
    backup: Option<Backup>,
    files: Vec<BackupFile>,
    need: Option<u64>,
    keys: Vec<String>,
    spaces: Vec<Space>,
    data_files: Vec<(String, String)>,
    /// What the temporary ones take for sure: a path, or a folder, and its
    /// bytes.
    takes: Vec<(String, u64)>,
    source: Option<asked::Database>,
    record: Option<Record>,
    made: Option<Identity>,
    photo: Option<Photo>,
    objects: Vec<crate::sql::catalog::Node>,
    reader: Option<Reader>,
    /// With all that asks for it, so that everything is described once.
    whole: Structure,
    structure: Structure,
    included: BTreeSet<String>,
    tables: Vec<Table>,
    findings: Vec<Vec<Finding>>,
    decisions: Vec<Vec<Option<Decision>>>,
    prepared: Vec<ResultSet>,
    found: Vec<(Problem, u64)>,
    /// What the person marked of it.
    accepted: Vec<Problem>,
    new_made: Option<Identity>,
    filled: Vec<ResultSet>,
    dropped: Vec<ResultSet>,
    /// The disk was looked at for the table that comes.
    looked: bool,
    failed: Vec<Failure>,
    times: BTreeMap<Phase, Duration>,
    back: Back,
    cleanup: Option<Cleanup>,
    /// It goes on once what it needs gone is gone.
    resuming: bool,
}

/// By hand: it has samples and answers, which are real.
impl std::fmt::Debug for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Run({:?})", self.progress().map(|now| now.phase))
    }
}

/// A batch that only asks.
fn asking(phase: Phase, purpose: &'static str, place: &str, database: &str, sql: String) -> Batch {
    Batch {
        phase,
        purpose,
        place: place.into(),
        database: database.into(),
        sql,
        answer: Answer::Rows,
        may_fail: false,
    }
}

impl Run {
    /// `run`: a random GUID; `suffix`: eight random hexadecimal digits. `None`
    /// when they aren't.
    pub fn new(from: From, new: &str, run: &str, suffix: &str) -> Option<Self> {
        let hex = |text: &str| text.bytes().all(|c| c.is_ascii_hexdigit());
        if suffix.len() != 8 || !hex(suffix) || run.len() != 36 || !hex(&run.replace('-', "")) {
            return None;
        }
        let mut run = Self {
            from,
            new: new.into(),
            run: run.into(),
            suffix: suffix.into(),
            state: State::Start,
            server: asked::Server::default(),
            backups: Vec::new(),
            backup: None,
            files: Vec::new(),
            need: None,
            keys: Vec::new(),
            spaces: Vec::new(),
            data_files: Vec::new(),
            takes: Vec::new(),
            source: None,
            record: None,
            made: None,
            photo: None,
            objects: Vec::new(),
            reader: None,
            whole: Structure::default(),
            structure: Structure::default(),
            included: BTreeSet::new(),
            tables: Vec::new(),
            findings: Vec::new(),
            decisions: Vec::new(),
            prepared: Vec::new(),
            found: Vec::new(),
            accepted: Vec::new(),
            new_made: None,
            filled: Vec::new(),
            dropped: Vec::new(),
            looked: false,
            failed: Vec::new(),
            times: BTreeMap::new(),
            back: Back::Nowhere,
            cleanup: None,
            resuming: false,
        };
        let name = run.new.trim();
        if name.is_empty() || name.encode_utf16().count() > 128 || is_system(name) {
            run.reject(Reject::Name);
        } else {
            let sql = asked::server_query(&run.new);
            run.ask(Stage::Server, "What the server is and allows", sql);
        }
        Some(run)
    }

    /// What to do now.
    pub fn step(&self) -> Step {
        match &self.state {
            State::Doing { .. } => match self.batch() {
                Some(batch) => Step::Run(batch),
                // A list without batches is finished when it is made.
                None => Step::Connect,
            },
            State::Saving(_) => match &self.record {
                Some(record) => Step::Save(record.clone()),
                None => Step::Connect,
            },
            State::Finishing => Step::Forget(self.run.clone()),
            State::Backup => Step::Wait(Wait::Backup(self.backups.clone())),
            State::Start => Step::Wait(Wait::Start(Start {
                temporary: [self.photo_name(), Some(self.copy_name())]
                    .into_iter()
                    .flatten()
                    .collect(),
                need: self.need,
                free: asked::free_for(&self.takes, &self.spaces),
            })),
            State::Decide => Step::Wait(Wait::Decide(self.found.clone())),
            State::Review => Step::Wait(Wait::Review(self.review())),
            State::Cut => match &self.cleanup {
                Some(cleanup) => self.cleaning(cleanup),
                None => Step::Connect,
            },
            State::Ended(end) => Step::End(end.clone()),
        }
    }

    fn cleaning(&self, cleanup: &Cleanup) -> Step {
        match cleanup.step() {
            Step::Wait(_) => Step::Wait(Wait::Left(cleanup.left(self.can_retry(cleanup)))),
            Step::End(_) if cleanup.is_finished() => match self.report() {
                Some(report) => Step::End(End::Done(Box::new(report))),
                None => cleanup.step(),
            },
            step => step,
        }
    }

    pub fn progress(&self) -> Option<Progress> {
        let now = match self.step() {
            Step::Run(batch) => batch,
            _ => return None,
        };
        let State::Doing {
            stage,
            batches,
            answers,
        } = &self.state
        else {
            return Some(Progress {
                phase: now.phase,
                purpose: now.purpose,
                place: now.place,
                done: 0,
                total: None,
                rows: (0, 0),
            });
        };
        let at = answers.len();
        let of_phase = |batches: &[Batch]| batches.iter().filter(|b| b.phase == now.phase).count();
        // Each of its questions is asked from the one before.
        let known = !matches!(stage, Stage::Objects(_) | Stage::Links(_) | Stage::Parts(_));
        let filling = *stage == Stage::Fill;
        let tables = self.tables.iter().filter(|_| filling);
        let tables = tables.map(|table| (qualified(&table.schema, &table.name), table.rows));
        let tables: BTreeMap<_, _> = tables.collect();
        let rows = |batches: &[Batch]| {
            let filled = batches.iter().filter(|batch| batch.phase == Phase::Fill);
            filled.filter_map(|batch| tables.get(&batch.place)).sum()
        };
        Some(Progress {
            phase: now.phase,
            purpose: now.purpose,
            done: of_phase(&batches[..at]),
            total: known.then(|| of_phase(batches)),
            rows: (rows(&batches[..at]), rows(batches)),
            place: now.place,
        })
    }

    /// The backups of the file, the one to restore among them.
    pub fn backups(&self) -> &[Backup] {
        &self.backups
    }

    /// The server's own name, and the database it is about: for a backup, the
    /// one inside it.
    pub fn about(&self) -> Option<(&str, &str)> {
        Some((&self.server.name, self.source_database()?))
    }

    fn source_database(&self) -> Option<&str> {
        match (&self.from, &self.backup) {
            (From::Live(name), _) => Some(name),
            (_, Some(backup)) => Some(&backup.database),
            _ => None,
        }
    }

    /// The tables, with at most three values of each column: they are real, and
    /// only for the screen.
    pub fn tables(&self) -> &[Table] {
        &self.tables
    }

    pub fn findings(&self) -> &[Vec<Finding>] {
        &self.findings
    }

    pub fn decisions(&self) -> &[Vec<Option<Decision>>] {
        &self.decisions
    }

    /// Whether each of [`tables`](Self::tables) is copied, with what is included
    /// until now: nothing has to be decided of the others.
    pub fn copied(&self) -> Vec<bool> {
        let made = self.structure.tables.iter();
        let made: BTreeSet<_> = made.map(|table| (&*table.schema, &*table.name)).collect();
        let tables = self.tables.iter();
        tables
            .map(|table| made.contains(&(&*table.schema, &*table.name)))
            .collect()
    }

    /// The type of each column of [`tables`](Self::tables), as SQL writes it.
    pub fn types(&self) -> Vec<Vec<String>> {
        let types = self.tables.iter().zip(&self.whole.tables);
        types
            .map(|(table, made)| {
                let kind = |column: &super::Column| {
                    let is = |own: &&structure::Column| own.name == column.name;
                    let own = made.columns.iter().find(is)?;
                    Some(type_name(&own.kind, own.max_length, column.data))
                };
                let kinds = table.columns.iter().map(kind);
                kinds.map(Option::unwrap_or_default).collect()
            })
            .collect()
    }

    /// What isn't copied as it is, with what is included until now.
    pub fn not_copied(&self) -> &[NotCopied] {
        &self.structure.not_copied
    }

    /// The bytes the lists may take and the free ones, once all is decided: to
    /// be told before they are made.
    pub fn lists_room(&self) -> Option<(u64, Option<u64>)> {
        let size = self.with_script(|script| Ok(script.lists_size())).ok()?;
        Some((size, asked::free_in(&self.server.data, &self.spaces)))
    }

    /// Whether closing the app would leave something on the server: it has to
    /// ask first.
    pub fn leaves_something(&self) -> bool {
        self.record.is_some() && !matches!(self.state, State::Ended(_))
    }

    /// The whole script, to be read and not to be run: some of it really would,
    /// and out of a run nothing knows what it makes. Only while it is reviewed.
    pub fn script(&self) -> Option<Vec<Batch>> {
        if !matches!(self.state, State::Review) {
            return None;
        }
        self.with_script(|script| {
            // As if all that was found were marked.
            let found: Vec<_> = self.found.iter().map(|(one, _)| one.clone()).collect();
            let ready = script.accept(&self.prepared, &found)?;
            let nobody = Identity {
                id: 0,
                created: String::new(),
                run: self.run.clone(),
            };
            let mut batches = script.prepare();
            batches.push(ready.create(&self.structure)?);
            batches.extend_from_slice(ready.copy(&nobody)?.batches());
            Ok(batches)
        })
        .ok()
    }

    // What the person says.

    /// One of [`Wait::Backup`], by its position.
    pub fn choose(&mut self, position: u32) {
        let chosen = self
            .backups
            .iter()
            .find(|backup| backup.position == position);
        if let (State::Backup, Some(backup)) = (&self.state, chosen.cloned()) {
            self.take_backup(backup);
        }
    }

    pub fn decide(&mut self, columns: &[ColumnId], decision: Option<&Decision>) {
        if !matches!(self.state, State::Decide) {
            return;
        }
        for id in columns {
            let column = self.decisions.get_mut(id.table);
            if let Some(column) = column.and_then(|table| table.get_mut(id.column)) {
                *column = decision.cloned();
            }
        }
    }

    /// Whether to copy, by its name, one of those that [ask](Effect::Asks).
    pub fn include(&mut self, name: &str, yes: bool) {
        if !matches!(self.state, State::Decide) {
            return;
        }
        if yes {
            self.included.insert(name.into());
        } else {
            self.included.remove(name);
        }
        self.structure = self.structure_with(&self.included);
    }

    /// Goes on from [`Wait::Start`] or [`Wait::Decide`]. The refusals are of the
    /// decisions, and then it still waits.
    pub fn go_on(&mut self) -> Result<(), Vec<Refusal>> {
        match self.state {
            State::Start => self.make_copy(),
            State::Decide => {
                self.with_script(|_| Ok(()))?;
                self.prepare();
            }
            _ => {}
        }
        Ok(())
    }

    /// Makes the new database, from [`Wait::Review`]. `accepted`: what was found
    /// and the person marked as read. Without one of them it still waits.
    pub fn begin(&mut self, accepted: &[Problem]) -> Result<(), Vec<Refusal>> {
        if !matches!(self.state, State::Review) {
            return Ok(());
        }
        self.accepted = accepted.to_vec();
        self.with_script(|script| self.ready(script).map(|_| ()))?;
        self.read_again();
        Ok(())
    }

    /// From [`Wait::Review`], to decide again.
    pub fn back(&mut self) {
        if matches!(self.state, State::Review) {
            self.state = State::Decide;
        }
    }

    /// Drops what is proved to be of the run.
    pub fn clean(&mut self) {
        if let Some(cleanup) = &mut self.cleanup {
            self.resuming = false;
            cleanup.clean();
        }
    }

    /// Drops one without proof, when `written` is its name.
    pub fn drop_named(&mut self, written: &str) -> bool {
        self.resuming = false;
        let cleanup = self.cleanup.as_mut();
        cleanup.is_some_and(|cleanup| cleanup.drop_named(written))
    }

    /// Ends and leaves it all there, with its record.
    pub fn leave(&mut self) {
        if let Some(cleanup) = &mut self.cleanup {
            cleanup.leave();
        }
    }

    /// Goes on from where it was cut, when [`Left::retry`] says so.
    pub fn retry(&mut self) {
        let Some(cleanup) = &mut self.cleanup else {
            return;
        };
        if !cleanup.is_waiting() {
            return;
        }
        match self.back {
            Back::Create => cleanup.drop_all(&[What::New]),
            Back::Drop => cleanup.drop_all(&[What::Photo, What::Copy]),
            _ => {}
        }
        self.resuming = true;
        self.resume();
    }

    // What the app says.

    /// The rows of the last [`Step::Run`], and how long it took.
    pub fn answer(&mut self, rows: &ResultSet, took: Duration) {
        if let Step::Run(batch) = self.step() {
            *self.times.entry(batch.phase).or_default() += took;
        }
        if matches!(self.state, State::Cut) {
            if let Some(cleanup) = &mut self.cleanup {
                cleanup.answer(rows);
            }
            return self.resume();
        }
        if rows.truncated() {
            return self.cut(Why::Unanswered);
        }
        if self.is_looking() {
            self.looked = true;
            if server::parse_space(rows).iter().any(Space::is_short) {
                self.cut(Why::NoRoom);
            }
            return;
        }
        self.looked = false;
        self.take(rows.clone());
    }

    /// The last [`Step`] didn't work, or the person stopped it. Of a batch,
    /// only once the server ended with it. While it waits, it stops too.
    pub fn fail(&mut self, cut: Cut) {
        match self.state {
            // A record of nothing is taken out the next time.
            State::Finishing => return self.done(),
            State::Ended(_) => return,
            _ => {}
        }
        if matches!(self.state, State::Cut) {
            if let Some(cleanup) = &mut self.cleanup {
                cleanup.fail(cut);
            }
            self.resuming = false;
            return;
        }
        let batch = match self.step() {
            Step::Run(batch) => Some(batch),
            _ => None,
        };
        let why = match (cut, batch) {
            (Cut::Error(number), Some(batch)) => {
                if self.is_looking() {
                    // Without permission it isn't known, and it goes on.
                    self.looked = true;
                    return;
                }
                if self.is_optional() {
                    return self.take(ResultSet::default());
                }
                if batch.may_fail && number != REFUSED {
                    self.failed.push(batch.failure(number));
                    return self.take(ResultSet::default());
                }
                let asks = matches!(
                    self.stage(),
                    Some(Stage::Label | Stage::Backups | Stage::Files)
                );
                if asks && number == NO_CERTIFICATE {
                    return self.reject(Reject::Encrypted);
                }
                Why::Failed(batch.failure(number))
            }
            (Cut::Lost, _) => Why::Lost,
            (Cut::Local, _) => Why::Record,
            _ => Why::Stopped,
        };
        // A list that can't be invented needs another decision.
        let refused = matches!(&why, Why::Failed(failure) if failure.number == REFUSED);
        let decide = refused && self.stage() == Some(&Stage::Prepare);
        self.cut(why);
        if decide {
            self.back = Back::Decide;
        }
    }

    /// The app did what a [`Step::Save`], a [`Step::Forget`] or a
    /// [`Step::Connect`] asks for.
    pub fn done(&mut self) {
        match std::mem::replace(&mut self.state, State::Cut) {
            State::Saving(next) => {
                self.state = *next;
                // It may have had nothing to ask.
                self.advance();
            }
            State::Finishing => {
                self.record = None;
                self.state = State::Ended(match self.report() {
                    Some(report) => End::Done(Box::new(report)),
                    None => End::Stopped(Left {
                        why: Some(Why::Unanswered),
                        ..Left::default()
                    }),
                });
            }
            State::Cut => {
                if let Some(cleanup) = &mut self.cleanup {
                    cleanup.done();
                }
                self.resume();
            }
            other => self.state = other,
        }
    }

    // The steps.

    fn stage(&self) -> Option<&Stage> {
        match &self.state {
            State::Doing { stage, .. } => Some(stage),
            _ => None,
        }
    }

    fn batch(&self) -> Option<Batch> {
        let State::Doing {
            batches, answers, ..
        } = &self.state
        else {
            return None;
        };
        let next = batches.get(answers.len())?;
        if self.is_looking() {
            let sql = server::space_query(&self.new);
            return Some(asking(
                Phase::Fill,
                "The room on the disk",
                &next.place,
                MASTER,
                sql,
            ));
        }
        Some(next.clone())
    }

    /// Before each table, the disk.
    fn is_looking(&self) -> bool {
        let State::Doing {
            stage: Stage::Fill,
            batches,
            answers,
        } = &self.state
        else {
            return false;
        };
        let next = batches.get(answers.len());
        !self.looked && next.is_some_and(|batch| batch.phase == Phase::Fill)
    }

    /// What only adds something to tell.
    fn is_optional(&self) -> bool {
        matches!(self.stage(), Some(Stage::Volumes | Stage::Room))
    }

    fn take(&mut self, rows: ResultSet) {
        if let State::Doing { answers, .. } = &mut self.state {
            answers.push(rows);
        }
        // In the lists, the first thing found stops it: the next would fail.
        if self.stage() == Some(&Stage::Prepare) {
            match self.found_in_lists() {
                None => return self.cut(Why::Unanswered),
                Some(found) if !found.is_empty() => {
                    self.found = found;
                    self.state = State::Decide;
                    return;
                }
                Some(_) => {}
            }
        }
        self.advance();
    }

    fn found_in_lists(&self) -> Option<Vec<(Problem, u64)>> {
        let State::Doing {
            batches, answers, ..
        } = &self.state
        else {
            return None;
        };
        let at = answers.len().checked_sub(1)?;
        match batches[at].phase {
            Phase::Lists => batches[at].problems(&answers[at]),
            _ => Some(Vec::new()),
        }
    }

    /// Finishes the stage once it has all its answers.
    fn advance(&mut self) {
        let whole = match &self.state {
            State::Doing {
                batches, answers, ..
            } => answers.len() == batches.len(),
            _ => false,
        };
        if !whole {
            return;
        }
        let doing = std::mem::replace(&mut self.state, State::Cut);
        if let State::Doing {
            stage,
            batches,
            answers,
        } = doing
            && self.finish(stage, &batches, answers).is_none()
        {
            self.cut(Why::Unanswered);
        }
    }

    fn go(&mut self, stage: Stage, batches: Vec<Batch>) {
        self.state = State::Doing {
            stage,
            batches,
            answers: Vec::new(),
        };
        self.advance();
    }

    /// One question before anything is made.
    fn ask(&mut self, stage: Stage, purpose: &'static str, sql: String) {
        self.go(stage, vec![asking(Phase::Ask, purpose, "", MASTER, sql)]);
    }

    /// Writes the record with `step`, and then `stage`.
    fn save(&mut self, step: Phase, stage: Stage, batches: Vec<Batch>) {
        if let Some(record) = &mut self.record {
            record.step = step;
        }
        self.state = State::Saving(Box::new(State::Doing {
            stage,
            batches,
            answers: Vec::new(),
        }));
    }

    fn reject(&mut self, why: Reject) {
        if self.record.is_some() {
            self.cut(Why::Rejected(why));
        } else {
            self.state = State::Ended(End::Rejected(why));
        }
    }

    /// `None` when an answer isn't what was asked for.
    fn finish(
        &mut self,
        stage: Stage,
        batches: &[Batch],
        mut answers: Vec<ResultSet>,
    ) -> Option<()> {
        let first = answers.first();
        match stage {
            Stage::Server => match asked::server(first?)? {
                Err(why) => self.reject(why),
                Ok(server) => {
                    self.server = server;
                    self.ask_source();
                }
            },
            Stage::Label => match asked::families(first?)? {
                1 => {
                    let sql = scripts::backup_sets_query(self.path());
                    self.ask(Stage::Backups, "The backups of the file", sql);
                }
                many => self.reject(Reject::Striped(many)),
            },
            Stage::Backups => {
                self.backups = asked::backups(first?, &self.server);
                match &self.backups[..] {
                    [] => self.reject(Reject::NotABackup),
                    [only] => self.take_backup(only.clone()),
                    _ => self.state = State::Backup,
                }
            }
            Stage::Files => {
                self.files = scripts::parse_backup_files(first?);
                if self.files.is_empty() {
                    return None;
                }
                let ([data, log], mut keys) = asked::sizes(first?);
                self.need = Some(data + log);
                let (to, logs) = (self.server.data.clone(), self.server.log.clone());
                self.takes = vec![(to, data), (logs, log)];
                keys.extend(self.backup.as_ref()?.key.clone());
                self.keys = keys;
                if self.keys.is_empty() {
                    self.ask_volumes();
                } else {
                    let sql = asked::keys_query(&self.keys);
                    self.ask(Stage::Keys, "The certificates of the backup", sql);
                }
            }
            Stage::Keys => match cell(first?.rows.first()?, 0)? {
                "0" => self.ask_volumes(),
                _ => self.reject(Reject::Encrypted),
            },
            Stage::Source => {
                let source = asked::database(first?, Some(&self.server));
                match source {
                    // It has no row.
                    None => self.reject(Reject::NoSource),
                    Some(source) => match source.reject.clone() {
                        Some(why) => self.reject(why),
                        None => {
                            self.source = Some(source);
                            let sql = asked::data_files_query(self.path());
                            self.ask(Stage::DataFiles, "The files of the source", sql);
                        }
                    },
                }
            }
            Stage::DataFiles => {
                let rows = first?.rows.iter();
                let files = rows.map(|row| Some((cell(row, 0)?.into(), cell(row, 1)?.into())));
                self.data_files = files.collect::<Option<_>>()?;
                // The snapshot's go beside them, and only take what changes
                // meanwhile: nobody knows how much.
                let paths = self.data_files.iter().map(|(_, path)| path.clone());
                self.takes = paths.map(|path| (path, 0)).collect();
                if self.data_files.is_empty() {
                    return None;
                }
                self.ask_volumes();
            }
            Stage::Volumes => {
                self.spaces = first.map(server::parse_space).unwrap_or_default();
                match asked::no_room(&self.takes, &self.spaces) {
                    Some(why) => self.reject(why),
                    None => self.state = State::Start,
                }
            }
            Stage::Copy => {
                let made = self.identity(first?)?;
                self.record.as_mut()?.copy.made = Some((made.id, made.created.clone()));
                self.made = Some(made);
                match self.photo_name() {
                    None => {
                        let name = self.copy_name();
                        let ask =
                            self.reading("What the copy is", MASTER, asked::database_query(&name));
                        self.save(Phase::Restore, Stage::CopyIs, vec![ask]);
                    }
                    Some(photo) => {
                        self.record.as_mut()?.photo = Some(Named::new(&photo));
                        let take = server::take_photo(&photo, self.path(), &self.data_files);
                        self.save(Phase::Restore, Stage::Photo, vec![take]);
                    }
                }
            }
            Stage::Photo => {
                let photo = server::parse_photo(&self.photo_name()?, first?)?;
                let record = self.record.as_mut()?;
                record.photo.as_mut()?.made = Some((photo.id, photo.created.clone()));
                record.source = Some(photo.of);
                self.photo = Some(photo);
                let (stage, batches) = self.objects(false);
                self.save(Phase::Read, stage, batches);
            }
            Stage::CopyIs => {
                let source = asked::database(first?, None)?;
                let reject = source.reject.clone();
                self.source = Some(source);
                match reject {
                    Some(why) => self.reject(why),
                    None => {
                        let options = server::after_restore(&self.copy_name(), self.made.as_ref()?);
                        self.go(Stage::Options, options);
                    }
                }
            }
            Stage::Options => {
                let (stage, batches) = self.objects(false);
                self.save(Phase::Read, stage, batches);
            }
            Stage::Objects(again) => {
                let source = self.source_name();
                self.objects = parse_objects(&source, first?);
                let links = structure::plan(&source, self.objects.clone()).query();
                let facts = structure::facts_query(&source);
                let ask = |sql| self.reading("The structure", &source, sql);
                self.go(Stage::Links(again), vec![ask(links), ask(facts)]);
            }
            Stage::Links(again) => {
                let objects = std::mem::take(&mut self.objects);
                let reader = Reader::new(&self.source_name(), objects, first?, answers.get(1)?);
                self.reader = Some(reader);
                self.read_part(again)?;
            }
            Stage::Parts(again) => {
                self.reader.as_mut()?.answer(first?);
                self.read_part(again)?;
            }
            Stage::Describe => {
                self.tables = read::tables(&self.whole, first?);
                let all = (0..self.tables.len()).collect();
                let samples = self.samples(all, true);
                self.go(Stage::Sample, samples);
            }
            Stage::Sample => {
                let most = read::sample_rows(&self.tables);
                let mut few = Vec::new();
                for (at, rows) in answers.iter().enumerate() {
                    if rows.rows.len() < most && self.tables[at].rows > 0 {
                        few.push(at);
                    } else {
                        read::take(&mut self.tables[at], rows);
                    }
                }
                let first = self.samples(few.clone(), false);
                self.go(Stage::First(few), first);
            }
            Stage::First(few) => {
                for (at, rows) in few.into_iter().zip(&answers) {
                    read::take(&mut self.tables[at], rows);
                }
                let source = self.source_name();
                let (mut silent, mut asks) = (Vec::new(), Vec::new());
                for (at, table) in self.tables.iter().enumerate() {
                    if let Some((columns, sql)) = read::empty_query(table) {
                        silent.push((at, columns));
                        let place = qualified(&table.schema, &table.name);
                        let purpose = "The columns without values";
                        asks.push(asking(Phase::Read, purpose, &place, &source, sql));
                    }
                }
                self.go(Stage::Empty(silent), asks);
            }
            Stage::Empty(silent) => {
                for ((at, columns), rows) in silent.into_iter().zip(&answers) {
                    read::mark_empty(&mut self.tables[at], &columns, rows);
                }
                self.classify();
            }
            Stage::Prepare => {
                let mut found = Vec::new();
                for (batch, rows) in batches.iter().zip(&answers) {
                    found.extend(batch.problems(rows)?);
                }
                let personal = self.with_script(|script| Ok(script.personal()));
                found.extend(personal.ok()?);
                let stops = found.iter().any(|(problem, _)| problem.trouble.stops());
                self.found = found;
                self.prepared = answers;
                if stops {
                    self.state = State::Decide;
                } else {
                    self.ask_room();
                }
            }
            Stage::Room => {
                let need = first.and_then(|rows| cell(rows.rows.first()?, 0)?.parse().ok());
                self.need = need;
                self.spaces = answers.get(1).map(server::parse_space).unwrap_or_default();
                self.state = State::Review;
            }
            Stage::Create => {
                let made = self.identity(first?)?;
                self.record.as_mut()?.new.as_mut()?.made = Some((made.id, made.created.clone()));
                self.new_made = Some(made);
                match self.with_copy(|copy| Ok(copy.batches().to_vec())) {
                    Ok(batches) => self.save(Phase::Fill, Stage::Fill, batches),
                    Err(why) => self.cut(Why::Refused(why)),
                }
            }
            Stage::Fill => {
                let mut found = Vec::new();
                for (batch, rows) in batches.iter().zip(&answers) {
                    found.extend(batch.problems(rows)?);
                }
                if !found.is_empty() {
                    self.cut(Why::Found(found));
                    return Some(());
                }
                self.filled = answers;
                match self.with_copy(|copy| Ok(copy.checked(&self.filled)?.drop_temporary())) {
                    Ok(batches) => self.save(Phase::Drop, Stage::Drop, batches),
                    Err(why) => self.cut(Why::Refused(why)),
                }
            }
            Stage::Drop => {
                // One that is still there is told with what remains.
                if !answers.iter().all(cleanup::is_gone) {
                    self.cut(Why::StillThere);
                    return Some(());
                }
                self.dropped = std::mem::take(&mut answers);
                self.open_new();
            }
            Stage::Open => self.state = State::Finishing,
        }
        Some(())
    }

    fn identity(&self, rows: &ResultSet) -> Option<Identity> {
        server::parse_identity(rows).filter(|made| made.run == self.run)
    }

    fn reading(&self, purpose: &'static str, database: &str, sql: String) -> Batch {
        asking(Phase::Read, purpose, "", database, sql)
    }

    /// The file, or the live database.
    fn path(&self) -> &str {
        match &self.from {
            From::Backup(path) => path,
            From::Live(name) => name,
        }
    }

    fn ask_source(&mut self) {
        match &self.from {
            From::Backup(path) => {
                let sql = asked::label_query(path);
                self.ask(Stage::Label, "What the file is", sql);
            }
            From::Live(name) => {
                let sql = asked::database_query(name);
                self.ask(Stage::Source, "What the source is", sql);
            }
        }
    }

    fn take_backup(&mut self, backup: Backup) {
        if let Some(why) = backup.reject.clone() {
            return self.reject(why);
        }
        let sql = scripts::backup_files_query(self.path(), backup.position);
        self.backup = Some(backup);
        self.ask(Stage::Files, "The files of the backup", sql);
    }

    fn ask_volumes(&mut self) {
        let sql = server::VOLUMES.to_owned();
        self.ask(Stage::Volumes, "The room on the disks", sql);
    }

    /// Of the temporary ones: what they come from, what they are and what
    /// nobody else has.
    fn temporary_name(&self, what: &str) -> String {
        let source = self.source_database().unwrap_or_default();
        // A name has 128 characters, of UTF-16.
        let mut room = 128 - what.len() - self.suffix.len() - 2;
        let fits = |c: &char| {
            let fits = room >= c.len_utf16();
            room = room.saturating_sub(c.len_utf16());
            fits
        };
        let source: String = source.chars().take_while(fits).collect();
        format!("{source}_{what}_{}", self.suffix)
    }

    fn copy_name(&self) -> String {
        self.temporary_name("datos_reales")
    }

    fn photo_name(&self) -> Option<String> {
        matches!(self.from, From::Live(_)).then(|| self.temporary_name("foto_real"))
    }

    /// Where the rows are read from.
    fn source_name(&self) -> String {
        self.photo_name().unwrap_or_else(|| self.copy_name())
    }

    /// The record goes first: whatever happens next, something knows of it.
    fn make_copy(&mut self) {
        let name = self.copy_name();
        let batch = match (&self.from, &self.backup, &self.source) {
            (From::Backup(path), Some(backup), _) => {
                let server = &self.server;
                let moves = scripts::move_files(&self.files, &name, &server.data, &server.log);
                let (position, files) = (backup.position, &self.files);
                server::restore(&name, &self.run, path, position, files, moves).ok()
            }
            (From::Live(_), _, Some(source)) => {
                let purpose = "A database for the lists";
                let collation = &source.collation;
                Some(server::create(
                    Phase::Restore,
                    purpose,
                    &name,
                    collation,
                    &self.run,
                ))
            }
            _ => None,
        };
        let Some(batch) = batch else {
            return self.cut(Why::Unanswered);
        };
        self.record = Some(Record {
            run: self.run.clone(),
            server: self.server.name.clone(),
            login: self.server.login.clone(),
            step: Phase::Restore,
            copy: Named::new(&name),
            photo: None,
            source: None,
            new: None,
        });
        self.save(Phase::Restore, Stage::Copy, vec![batch]);
    }

    fn objects(&self, again: bool) -> (Stage, Vec<Batch>) {
        let source = self.source_name();
        let ask = self.reading("The structure", &source, objects_query(&source));
        (Stage::Objects(again), vec![ask])
    }

    fn read_again(&mut self) {
        let (stage, batches) = self.objects(true);
        self.go(stage, batches);
    }

    fn read_part(&mut self, again: bool) -> Option<()> {
        let source = self.source_name();
        if let Some(sql) = self.reader.as_ref()?.query() {
            let ask = self.reading("The structure", &source, sql);
            self.go(Stage::Parts(again), vec![ask]);
        } else if again {
            self.create();
        } else {
            self.whole = self.whole_structure();
            self.structure = self.structure_with(&self.included);
            let ask = self.reading("The columns", &source, read::describe_query(&source));
            self.go(Stage::Describe, vec![ask]);
        }
        Some(())
    }

    fn structure_with(&self, included: &BTreeSet<String>) -> Structure {
        let included: Vec<_> = included.iter().cloned().collect();
        let reader = self.reader.as_ref();
        reader
            .map(|reader| reader.finish(&included))
            .unwrap_or_default()
    }

    /// With all that asks included, and what those bring.
    fn whole_structure(&self) -> Structure {
        let mut included = BTreeSet::new();
        loop {
            let structure = self.structure_with(&included);
            let asks = structure
                .not_copied
                .iter()
                .filter(|left| left.effect == Effect::Asks);
            let before = included.len();
            included.extend(asks.map(|left| left.name.clone()));
            if included.len() == before {
                return structure;
            }
        }
    }

    fn samples(&self, tables: Vec<usize>, spread: bool) -> Vec<Batch> {
        let (source, rows) = (self.source_name(), read::sample_rows(&self.tables));
        let samples = tables.into_iter().map(|at| {
            let table = &self.tables[at];
            let place = qualified(&table.schema, &table.name);
            let sql = read::sample_query(table, rows, spread);
            asking(Phase::Read, "Some rows", &place, &source, sql)
        });
        samples.collect()
    }

    fn classify(&mut self) {
        let keys = read::keys(&self.whole, &self.tables);
        self.findings = classify(&self.tables, &keys, self.server.year);
        let nobody = |table: &Vec<Finding>| vec![None; table.len()];
        self.decisions = self.findings.iter().map(nobody).collect();
        for column in self.tables.iter_mut().flat_map(|table| &mut table.columns) {
            let shown = column.sample.values().into_iter().take(SHOWN);
            let shown: Vec<_> = shown.map(|value| Some(value.to_owned())).collect();
            column.sample = Sample::new(shown);
        }
        self.found.clear();
        self.state = State::Decide;
    }

    /// Makes the script of the decisions there are: it is borrowed from them.
    fn with_script<T>(
        &self,
        then: impl FnOnce(&Script) -> Result<T, Refusal>,
    ) -> Result<T, Vec<Refusal>> {
        let nobody = || vec![Refusal::NotOurs];
        let source = self.source.as_ref().ok_or_else(nobody)?;
        let names = Names {
            run: self.run.clone(),
            source: self.source_name(),
            temporary: self.copy_name(),
            made: self.made.clone().ok_or_else(nobody)?,
            photo: self.photo.clone(),
            new: self.new.clone(),
        };
        let source = Source {
            tables: &self.tables,
            findings: &self.findings,
            decisions: &self.decisions,
            structure: &self.structure,
            collation: &source.collation,
            compatibility: source.level.min(self.server.level),
        };
        let script = Script::new(names, source)?;
        then(&script).map_err(|why| vec![why])
    }

    fn ready<'s, 'a>(&self, script: &'s Script<'a>) -> Result<Ready<'s, 'a>, Refusal> {
        script.accept(&self.prepared, &self.accepted)
    }

    fn with_copy<T>(
        &self,
        then: impl FnOnce(super::script::Copy) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let made = self.new_made.as_ref().ok_or(Refusal::NotOurs)?;
        let all = self.with_script(|script| then(self.ready(script)?.copy(made)?));
        all.map_err(|mut why| why.pop().unwrap_or(Refusal::NotOurs))
    }

    /// The lists and the searches, from the start: another decision is another
    /// list.
    fn prepare(&mut self) {
        self.found.clear();
        self.accepted.clear();
        self.prepared.clear();
        match self.with_script(|script| Ok(script.prepare())) {
            Ok(batches) => self.save(Phase::Lists, Stage::Prepare, batches),
            Err(mut why) => self.cut(Why::Refused(why.pop().unwrap_or(Refusal::NotOurs))),
        }
    }

    fn ask_room(&mut self) {
        let size = server::size_query(&self.source_name());
        let asks = [size, server::VOLUMES.to_owned()];
        let asks = asks.map(|sql| asking(Phase::Search, "The room it needs", "", MASTER, sql));
        self.go(Stage::Room, asks.into());
    }

    fn review(&self) -> Review {
        let of_script = self.with_script(|script| Ok((script.moved_filters(), script.coverage())));
        let (moved_filters, coverage) = of_script.unwrap_or_default();
        Review {
            found: self.found.clone(),
            not_copied: self.structure.not_copied.clone(),
            moved_filters,
            need: self.need,
            free: asked::free_in(&self.server.data, &self.spaces),
            coverage,
        }
    }

    /// Once the structure was read again and is the same.
    fn create(&mut self) {
        let again = self.structure_with(&self.included);
        match self.with_script(|script| self.ready(script)?.create(&again)) {
            Ok(batch) => {
                if let Some(record) = &mut self.record {
                    record.new = Some(Named::new(&self.new));
                }
                (self.new_made, self.looked) = (None, false);
                self.failed.clear();
                self.save(Phase::Create, Stage::Create, vec![batch]);
            }
            Err(mut why) => self.cut(match why.pop() {
                Some(Refusal::Changed) | None => Why::Changed,
                Some(why) => Why::Refused(why),
            }),
        }
    }

    fn open_new(&mut self) {
        let open = self.with_copy(|copy| copy.checked(&self.filled)?.open(&self.dropped));
        match open {
            Ok(batches) => self.save(Phase::Open, Stage::Open, batches),
            Err(why) => self.cut(Why::Refused(why)),
        }
    }

    // What was left halfway.

    fn cut(&mut self, why: Why) {
        self.back = match &self.state {
            State::Decide => Back::Decide,
            State::Review => Back::Review,
            State::Saving(next) => match &**next {
                State::Doing { stage, .. } => back(stage),
                _ => Back::Nowhere,
            },
            State::Doing { stage, .. } => back(stage),
            // It was being finished: from the last thing that was saved.
            _ => match self.record.as_ref().map(|record| record.step) {
                Some(Phase::Read) => Back::Read,
                Some(Phase::Lists) => Back::Prepare,
                Some(Phase::Create | Phase::Fill) => Back::Create,
                Some(Phase::Drop) => Back::Drop,
                Some(Phase::Open) => Back::Open,
                _ => Back::Nowhere,
            },
        };
        // What was found wrong would be so again.
        if matches!(
            why,
            Why::Found(_) | Why::Changed | Why::Refused(_) | Why::Rejected(_)
        ) {
            self.back = Back::Nowhere;
        }
        self.resuming = false;
        match self.record.clone() {
            Some(record) => {
                self.cleanup = Some(Cleanup::after(record, why));
                self.state = State::Cut;
            }
            None => {
                self.state = State::Ended(End::Stopped(Left {
                    why: Some(why),
                    ..Left::default()
                }));
            }
        }
    }

    /// With what it needs there, and nothing that isn't known.
    fn can_retry(&self, cleanup: &Cleanup) -> bool {
        let temporary = cleanup.is_as_made(What::Copy)
            && (self.photo_name().is_none() || cleanup.is_as_made(What::Photo));
        let no_new = !cleanup.is_new_taken();
        let goes = |what| cleanup.ours(what).is_some() || !cleanup.is_there(what);
        match self.back {
            Back::Nowhere => false,
            Back::Read | Back::Decide | Back::Prepare | Back::Review => temporary && no_new,
            Back::Create => temporary && (no_new || cleanup.ours(What::New).is_some()),
            Back::Drop | Back::Open => {
                cleanup.is_as_made(What::New) && goes(What::Copy) && goes(What::Photo)
            }
        }
    }

    fn resume(&mut self) {
        let Some(cleanup) = self.cleanup.as_ref().filter(|_| self.resuming) else {
            return;
        };
        if !cleanup.is_waiting() {
            return;
        }
        let waits = match self.back {
            Back::Create => cleanup.is_new_taken(),
            Back::Drop => cleanup.is_there(What::Copy) || cleanup.is_there(What::Photo),
            _ => false,
        };
        self.resuming = false;
        if waits || !self.can_retry(cleanup) {
            return;
        }
        self.record = Some(cleanup.record().clone());
        self.cleanup = None;
        match self.back {
            Back::Nowhere => {}
            Back::Decide => self.state = State::Decide,
            Back::Review => self.state = State::Review,
            Back::Read => {
                let (stage, batches) = self.objects(false);
                self.save(Phase::Read, stage, batches);
            }
            Back::Prepare => self.prepare(),
            Back::Create => {
                if let Some(record) = &mut self.record {
                    record.new = None;
                }
                self.read_again();
            }
            Back::Drop => {
                // The server just said that they aren't there.
                let mut gone = ResultSet::default();
                gone.push(vec![Some("0".into())]);
                self.dropped = vec![gone; 1 + usize::from(self.photo.is_some())];
                self.open_new();
            }
            Back::Open => self.open_new(),
        }
    }

    fn report(&self) -> Option<Report> {
        let coverage = self.with_script(|script| Ok(script.coverage())).ok()?;
        let mut columns = Vec::new();
        for made in &self.structure.tables {
            let is = |table: &Table| table.schema == made.schema && table.name == made.name;
            let table = self.tables.iter().position(is)?;
            for (column, of) in self.tables[table].columns.iter().enumerate() {
                let (rule, by) = self.decided(ColumnId { table, column });
                columns.push(Decided {
                    place: format!("{}.{}", made.qualified(), ident(&of.name)),
                    rule,
                    by,
                });
            }
        }
        Some(Report {
            new: self.new.clone(),
            backup: match &self.from {
                From::Backup(path) => Some(path.clone()),
                From::Live(_) => None,
            },
            columns,
            not_copied: self.structure.not_copied.clone(),
            failed: self.failed.clone(),
            accepted: self.found.clone(),
            coverage,
            times: self
                .times
                .iter()
                .map(|(phase, took)| (*phase, *took))
                .collect(),
        })
    }

    fn decided(&self, id: ColumnId) -> (Rule, By) {
        let found = &self.findings[id.table][id.column];
        let decision = |id: ColumnId| match &self.decisions[id.table][id.column] {
            Some(Decision::Rule(rule)) => Some(*rule),
            Some(Decision::Fixed(_)) => Some(Rule::Fixed),
            None => None,
        };
        match (decision(id), found.follows) {
            (Some(rule), _) => {
                let proposed = match found.group {
                    Group::Change(proposed) => proposed == rule,
                    Group::Stays => rule == Rule::Keep,
                    Group::Undecided => false,
                };
                (rule, if proposed { By::Proposal } else { By::Person })
            }
            (None, Some(leader)) => (decision(leader).unwrap_or(Rule::Keep), By::Key),
            (None, None) => (Rule::Keep, By::Server),
        }
    }
}

fn type_name(kind: &str, max_length: i32, data: super::DataType) -> String {
    use super::DataType::{Binary, Decimal, Text};
    match data {
        _ if max_length == -1 && matches!(data, Text(_) | Binary) => format!("{kind}(max)"),
        Text(Some(length)) => format!("{kind}({length})"),
        Binary if kind != "image" => format!("{kind}({max_length})"),
        Decimal { precision, scale } => format!("{kind}({precision},{scale})"),
        _ => kind.into(),
    }
}

/// Whether a database has the name that a run gives to one with real data: the
/// app that made it may not be there any more.
pub fn has_real_data(database: &str) -> bool {
    let Some((rest, suffix)) = database.rsplit_once('_') else {
        return false;
    };
    let run = suffix.len() == 8 && suffix.bytes().all(|c| c.is_ascii_hexdigit());
    run && ["_datos_reales", "_foto_real"]
        .iter()
        .any(|what| rest.ends_with(what))
}

/// Where a stage goes on from after a cut.
fn back(stage: &Stage) -> Back {
    match stage {
        Stage::Objects(false)
        | Stage::Links(false)
        | Stage::Parts(false)
        | Stage::Describe
        | Stage::Sample
        | Stage::First(_)
        | Stage::Empty(_) => Back::Read,
        Stage::Prepare | Stage::Room => Back::Prepare,
        Stage::Objects(true)
        | Stage::Links(true)
        | Stage::Parts(true)
        | Stage::Create
        | Stage::Fill => Back::Create,
        Stage::Drop => Back::Drop,
        Stage::Open => Back::Open,
        _ => Back::Nowhere,
    }
}
