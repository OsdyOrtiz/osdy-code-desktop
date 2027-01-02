//! Every batch of a run that makes an anonymized copy (ADR-0013), as text and
//! in order. Nothing here connects.
//!
//! [`restore`](server::restore) makes the temporary database and says which
//! one it is. Then a [`Script`], which isn't made while a column is undecided.
//! Each step is only given by the one before: what [`Script::prepare`] finds
//! has to be answered and accepted to get a [`Ready`], which creates the new
//! database; with its identity, the [`Copy`]; with what its batches answered,
//! the [`Checked`]; and only without the temporary one is the new one opened.
//!
//! All the batches run one by one and in the same session, each with its
//! [`Batch::database`] as the current one: some leave settings for the next.
//! The ones that write prove first, in the same batch, which database it is.
//! Their text may have real values, in the source's own code and in what a
//! person wrote: it is for the server and the screen, and no `Debug` shows it.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::rules::{self, Collation, List};
use super::{ColumnId, DataType, Finding, Kind, MAX_TEXT, Rule, Table, shapes};
use crate::sql::dump::SETTINGS;
use crate::sql::dump::structure::{Check, Column, Object, Piece, Structure, Table as Made};
use crate::sql::results::ResultSet;
use crate::sql::scripts::is_system;
use crate::sql::table_script::cell;
use crate::sql::{ident, literal};
use server::{Identity, Photo};

mod search;
pub use search::Coverage;
pub mod server;
#[cfg(test)]
mod tests;

/// The mark of the databases of a run: only what has it is ever dropped.
pub(super) const MARK: &str = "osdy.anonymize";
const BINARY: &str = "COLLATE Latin1_General_100_BIN2";
/// Who looks for a name finds it with other capitals and accents.
const LOOSE: &str = "COLLATE Latin1_General_100_CI_AI";
/// What a database just created has of its own, without what the server gives
/// to all: the two permissions are given to `public` from 2016.
const INVENTORY: &str = "(SELECT COUNT_BIG(*) FROM sys.objects WHERE is_ms_shipped = 0)
     + (SELECT COUNT_BIG(*) FROM sys.triggers WHERE parent_class = 0 AND is_ms_shipped = 0)
     + (SELECT COUNT_BIG(*) FROM sys.types WHERE is_user_defined = 1)
     + (SELECT COUNT_BIG(*) FROM sys.assemblies WHERE is_user_defined = 1)
     + (SELECT COUNT_BIG(*) FROM sys.schemas WHERE schema_id BETWEEN 5 AND 16383)
     + (SELECT COUNT_BIG(*) FROM sys.database_principals WHERE principal_id BETWEEN 5 AND 16383)
     + (SELECT COUNT_BIG(*) FROM sys.database_permissions WHERE major_id >= 0
        AND NOT (class = 0 AND (type = 'CO' AND grantee_principal_id = 1
                                OR type IN ('VWCK', 'VWCM') AND grantee_principal_id = 0)))
     + (SELECT COUNT_BIG(*) FROM sys.extended_properties WHERE name <> N'osdy.anonymize')";
/// The digits and letters a number has at most.
const MAX_NUMBER: u32 = 64;

/// The parts of a run, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Phase {
    /// Before anything is made.
    Ask,
    /// The temporary database, from its backup; or the snapshot of a live one,
    /// with a database for the lists.
    Restore,
    /// The structure and some rows.
    Read,
    /// The real values and the invented one of each.
    Lists,
    /// What would fail or leak. Until here there is no new database.
    Search,
    Create,
    /// Schemas, types, what the tables use and the tables.
    Tables,
    Fill,
    /// Indexes, constraints, views, procedures and triggers.
    Rest,
    /// In the new database.
    Check,
    Drop,
    /// The new one, to everyone, once the real data is gone.
    Open,
}

impl Phase {
    /// An English key for the app's `t()`, as the other texts here.
    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "Looking at the server",
            Self::Restore => "Making a temporary copy",
            Self::Read => "Reading the structure and some rows",
            Self::Lists => "Inventing the new values",
            Self::Search => "Looking for real values and problems",
            Self::Create => "Creating the new database",
            Self::Tables => "Creating the tables",
            Self::Fill => "Filling the tables",
            Self::Rest => "Creating indexes, keys and modules",
            Self::Check => "Checking the new database",
            Self::Open => "Opening the new database",
            Self::Drop => "Dropping the temporary copy",
        }
    }
}

/// A statement or more that go to the server together.
#[derive(Clone, PartialEq, Eq)]
pub struct Batch {
    pub phase: Phase,
    /// What it is for, as [`Phase::label`].
    pub purpose: &'static str,
    /// Of what, quoted; empty when it is of no object.
    pub place: String,
    /// The one that has to be the current one.
    pub database: String,
    pub sql: String,
    pub answer: Answer,
    /// The one that creates a module: when it fails the run goes on and says it
    /// at the end. All the others stop it.
    pub may_fail: bool,
}

impl fmt::Debug for Batch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Batch({:?}, {}, {})",
            self.phase, self.purpose, self.place
        )
    }
}

/// An error as a log or a report can have it: the server's own words may quote
/// a value, and are only for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub number: u32,
    pub phase: Phase,
    pub purpose: &'static str,
    pub place: String,
}

/// What a batch gives back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Nothing,
    /// A row with a number for each: when it isn't 0, that is how many times
    /// it was found.
    Counts(Vec<Problem>),
    /// A row for [`server::parse_identity`], or [`server::parse_photo`].
    Identity,
    /// What its name says, for whoever asked.
    Rows,
}

/// Something found, or to be found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub trouble: Trouble,
    /// The column, index, check or object, quoted.
    pub place: String,
    /// The ones to decide again.
    pub columns: Vec<ColumnId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trouble {
    /// Longer than the lists take.
    TooLong,
    NoInvented,
    /// The invented value doesn't fit in its column.
    DoesNotFit,
    /// Two rows would have the same in a unique key or index.
    Repeated,
    /// A check that the invented values don't pass.
    Broken,
    /// It looks like someone's, or the app couldn't tell, and it stays as it is.
    /// Nothing was looked for: it is what was decided.
    Personal,
    RealValue,
    EmailInside,
    NameInside,
    NumberInside,
    /// A known value is one of the words of a text.
    WordInside,
    /// A module, a default or a check has a real value written in it.
    InCode,
    /// The text that was written for all of them is a real one.
    FixedReal,
    /// The codes that were dealt among themselves: they are real ones, of
    /// others.
    Dealt,
    /// The ones that say nothing and stay: zeros, signs, days that mean none.
    Kept,
    /// Invented ones that can be repeated, or be a real one of another.
    MayRepeat,
    /// The new database had something before anything was created in it.
    NotEmpty,
    OtherRows,
    Lost,
    Original,
    NotInvented,
    /// Rows that aren't the ones expected.
    Different,
    Untrusted,
    /// A trigger that isn't off.
    TriggerOn,
    /// The database with the real data is still there.
    StillThere,
}

impl Trouble {
    /// Nothing is created with one of these: another rule has to be chosen, or
    /// the new database isn't right. The others are for a person to say.
    pub fn stops(self) -> bool {
        !matches!(
            self,
            Self::Broken
                | Self::Personal
                | Self::RealValue
                | Self::EmailInside
                | Self::NameInside
                | Self::NumberInside
                | Self::WordInside
                | Self::InCode
                | Self::Dealt
                | Self::Kept
                | Self::MayRepeat
        )
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::TooLong => "It has values too long for this change.",
            Self::NoInvented => "Some of its values have no invented one.",
            Self::DoesNotFit => "Some new values don't fit in it, or it can't hold their letters.",
            Self::Repeated => "Some values would be repeated, and it doesn't allow it.",
            Self::Broken => "The invented values don't pass it: it is created without checking.",
            Self::Personal => {
                "It looks personal, or the app can't tell, and it keeps its real data."
            }
            Self::RealValue => "It has real values of another column that is changed.",
            Self::EmailInside => "It has emails inside.",
            Self::NameInside => "It has known names inside.",
            Self::NumberInside => "It has known phones or numbers inside.",
            Self::WordInside => "It has known values among its words.",
            Self::InCode => "It has a real value written in its code.",
            Self::FixedReal => "The fixed text is a real value of the source: write another one.",
            Self::Dealt => "There are too few codes like these: each takes a real one of another.",
            Self::Kept => "Some of its values say nothing of anyone and stay.",
            Self::MayRepeat => "Its invented values can be repeated, or be a real one of another.",
            Self::NotEmpty => "The new database isn't empty: the server's model has something.",
            Self::OtherRows => "It doesn't have all of its rows.",
            Self::Lost => "Some of its values were lost.",
            Self::Original => "It still has original values.",
            Self::NotInvented => "It has values that weren't invented.",
            Self::Different => "Some of its rows aren't the expected ones.",
            Self::TriggerOn => "Some trigger is on.",
            Self::StillThere => "The copy with the real data is still on the server.",
            Self::Untrusted => "The server didn't check all of the foreign keys.",
        }
    }
}

/// What can be said when a search finds nothing. Never that there is no real
/// data.
pub const NO_MATCHES: &str = "No matches in what was looked at.";

impl Batch {
    /// What to keep of an error, without its words.
    pub fn failure(&self, number: u32) -> Failure {
        Failure {
            number,
            phase: self.phase,
            purpose: self.purpose,
            place: self.place.clone(),
        }
    }

    /// How many times each of its problems was found, without the ones that
    /// weren't. `None` when the answer isn't what was asked for: nothing can be
    /// said from it, and the run has to stop.
    pub fn problems(&self, rows: &ResultSet) -> Option<Vec<(Problem, u64)>> {
        let Answer::Counts(asked) = &self.answer else {
            return Some(Vec::new());
        };
        let [row] = &rows.rows[..] else {
            return None;
        };
        if row.len() != asked.len() {
            return None;
        }
        let mut found = Vec::new();
        for (at, problem) in asked.iter().enumerate() {
            let times: u64 = cell(row, at)?.parse().ok()?;
            if times > 0 {
                found.push((problem.clone(), times));
            }
        }
        Some(found)
    }
}

/// What a person chose for a column.
#[derive(Clone, PartialEq, Eq)]
pub enum Decision {
    /// Any but [`Rule::Fixed`], which needs its text.
    Rule(Rule),
    Fixed(String),
}

/// Without the text: it may be someone's.
impl fmt::Debug for Decision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rule(rule) => write!(f, "{rule:?}"),
            Self::Fixed(_) => f.write_str("Fixed(…)"),
        }
    }
}

/// The databases of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Names {
    /// A random GUID, which marks them.
    pub run: String,
    /// Where the rows are read from.
    pub source: String,
    /// The one with the lists: the same one, when it was restored.
    pub temporary: String,
    /// What [`server::restore`] answered of it.
    pub made: Identity,
    /// The snapshot the rows are read from, when the source is a live one.
    pub photo: Option<Photo>,
    pub new: String,
}

/// What is known of the source and what was decided.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    /// As [`classify`](super::classify()) took them, and its answer.
    pub tables: &'a [Table],
    pub findings: &'a [Vec<Finding>],
    /// For each column. `None` is enough in the ones that follow another and in
    /// what the server writes. What stays as it is was confirmed too, though
    /// all at once.
    pub decisions: &'a [Vec<Option<Decision>>],
    pub structure: &'a Structure,
    /// The database's.
    pub collation: &'a Collation,
    /// The source's level, or the server's when it has a lower one.
    pub compatibility: u16,
}

/// Why there is no script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Undecided(ColumnId),
    /// The column can't take what was chosen.
    NotOffered(ColumnId),
    /// The columns of a foreign key would change in different ways.
    KeyDisagrees(ColumnId),
    /// The structure has a table or a column that nobody described, or the
    /// other way round.
    Unknown(String),
    /// The names of the databases, or the run's.
    Names,
    /// Found, and it can't go on with it, or the person didn't accept it.
    Found(Problem),
    /// A batch didn't answer, or not what was asked: by its place.
    Unanswered(String),
    /// The source isn't as it was when it was decided.
    Changed,
    /// It isn't the database of this run.
    NotOurs,
}

/// A column with what is done with it.
struct Way<'a> {
    of: &'a Column,
    id: ColumnId,
    data: DataType,
    nullable: bool,
    rule: Rule,
    fixed: &'a str,
    collation: Collation,
}

impl Way<'_> {
    fn list(&self) -> Option<List> {
        Some(match self.rule {
            Rule::Number => List::Number,
            Rule::Phone => List::Phone,
            Rule::Email => List::Email,
            Rule::Name => List::Name,
            Rule::Given => List::Given,
            Rule::Surname => List::Surname,
            Rule::Company => List::Company,
            Rule::Address => List::Address,
            Rule::Date => List::Day,
            Rule::Fixed | Rule::Empty | Rule::Keep => return None,
        })
    }

    fn changed(&self) -> bool {
        self.rule != Rule::Keep
    }

    fn is_text(&self) -> bool {
        matches!(self.data, DataType::Text(_))
    }

    fn column(&self, of: &str) -> String {
        format!("{of}.{}", ident(&self.of.name))
    }

    /// Its value as the lists have it, out of the table called `of`.
    fn key(&self, of: &str) -> String {
        let column = self.column(of);
        match self.data {
            DataType::Date => format!("CONVERT(date, {column})"),
            DataType::Money => format!("CONVERT(nvarchar({MAX_TEXT}), {column}, 2) {BINARY}"),
            _ => format!("CONVERT(nvarchar({MAX_TEXT}), {column}) {BINARY}"),
        }
    }

    /// Whether it has something to change.
    fn has_value(&self, of: &str) -> String {
        let column = self.column(of);
        if self.is_text() {
            format!("{column} IS NOT NULL AND {} <> N''", self.key(of))
        } else {
            format!("{column} IS NOT NULL")
        }
    }

    /// A type that can be named in a `CONVERT`, which an alias can't.
    fn convertible(&self) -> Option<String> {
        let integer = |max| match max {
            0..=255 => "tinyint",
            256..=32_767 => "smallint",
            32_768..=2_147_483_647 => "int",
            _ => "bigint",
        };
        Some(match self.data {
            DataType::Text(_) => "nvarchar(max)".into(),
            DataType::Integer(max) => integer(max).into(),
            DataType::Decimal { precision, scale } => format!("decimal({precision}, {scale})"),
            DataType::Money => "money".into(),
            DataType::Date => "datetime2".into(),
            _ => return None,
        })
    }

    /// The largest value of its type, when it is an integer or money, which
    /// counts without its point.
    fn cap(&self) -> Option<u64> {
        match self.data {
            DataType::Integer(max) => Some(max),
            DataType::Money if self.of.kind == "money" => Some(i64::MAX as u64),
            DataType::Money => Some(i32::MAX as u64),
            _ => None,
        }
    }

    /// Whether a new text, `text`, is longer than the column in bytes, or has
    /// letters that its code page would change without a word.
    fn unfit(&self, text: &str) -> Option<String> {
        let length = i64::from(self.of.max_length);
        let (wide, limit) = match self.data {
            DataType::Text(Some(room)) => (length == i64::from(room) * 2, Some(length)),
            _ => (self.of.kind.starts_with('n'), None),
        };
        let kind = if wide {
            "nvarchar(max)"
        } else {
            "varchar(max)"
        };
        let stored = format!("CONVERT({kind}, {text} COLLATE {})", self.collation.name());
        let longer = limit.map(|limit| format!("DATALENGTH({stored}) > {limit}"));
        let other = (!wide)
            .then(|| format!("CONVERT(nvarchar(max), {stored}) {BINARY} <> {text} {BINARY}"));
        let tests: Vec<_> = longer.into_iter().chain(other).collect();
        (!tests.is_empty()).then(|| tests.join(" OR "))
    }

    /// Its value of `of` in a type that `EXCEPT` takes, and with every
    /// difference.
    fn comparable(&self, of: &str) -> String {
        let column = self.column(of);
        match self.data {
            DataType::Text(Some(room)) if room <= 4_000 => {
                format!("CONVERT(nvarchar(4000), {column}) {BINARY}")
            }
            DataType::Text(_) | DataType::Xml | DataType::Json => {
                format!("CONVERT(nvarchar(max), {column}) {BINARY}")
            }
            DataType::Binary => format!("CONVERT(varbinary(max), {column})"),
            DataType::Opaque if matches!(&*self.of.kind, "geography" | "geometry") => {
                format!("CONVERT(varbinary(max), {column})")
            }
            _ => column,
        }
    }

    /// What goes in its place, from the source's row `s` and the row `m` of its
    /// list. A value that the list doesn't have gives `NULL`, never itself.
    fn value(&self, m: &str) -> String {
        let column = self.column("s");
        match self.rule {
            Rule::Keep if self.data == DataType::Xml => format!("CONVERT(xml, {column})"),
            Rule::Keep => column,
            Rule::Empty if self.nullable => match self.convertible() {
                Some(kind) => format!("CONVERT({kind}, NULL)"),
                None => "NULL".into(),
            },
            Rule::Empty if self.data == DataType::Binary => "0x".into(),
            Rule::Empty => "N''".into(),
            Rule::Fixed => format!(
                "CASE WHEN {column} IS NULL THEN NULL ELSE {} END",
                literal(self.fixed)
            ),
            Rule::Date => format!("DATEADD(day, {m}.shift, {column})"),
            _ if self.is_text() => {
                let blank = match self.data {
                    DataType::Text(None) => format!("CONVERT(nvarchar(max), {column})"),
                    _ => column.clone(),
                };
                // The list has another collation, and a `CASE` takes only one.
                format!(
                    "CASE WHEN {column} IS NULL OR {} = N'' THEN {blank} \
                     ELSE {m}.fresh COLLATE {} END",
                    self.key("s"),
                    self.collation.name()
                )
            }
            _ => format!(
                "CONVERT({}, {m}.fresh)",
                self.convertible().unwrap_or_default()
            ),
        }
    }
}

/// A table with what is done with each column, in the structure's order.
struct Filled<'a> {
    of: &'a Made,
    rows: u64,
    ways: Vec<Way<'a>>,
}

impl Filled<'_> {
    /// One of its parts.
    fn place(&self, part: &str) -> String {
        format!("{}.{}", self.of.qualified(), ident(part))
    }

    fn changed(&self) -> impl Iterator<Item = (usize, &Way<'_>)> {
        let ways = self.ways.iter().enumerate();
        ways.filter(|(_, way)| way.changed())
    }

    fn listed(&self) -> impl Iterator<Item = (usize, &Way<'_>, List)> {
        let ways = self.ways.iter().enumerate();
        ways.filter_map(|(at, way)| Some((at, way, way.list()?)))
    }

    fn problem(&self, trouble: Trouble, way: &Way) -> Problem {
        Problem {
            trouble,
            place: self.place(&way.of.name),
            columns: vec![way.id],
        }
    }

    /// Whether the invented values break one of its checks.
    fn broken(&self, check: &Check) -> Problem {
        Problem {
            trouble: Trouble::Broken,
            place: self.place(&check.name),
            columns: self.changed().map(|(_, way)| way.id).collect(),
        }
    }
}

/// The whole of a run, but for its temporary databases.
pub struct Script<'a> {
    names: Names,
    source: Source<'a>,
    tables: Vec<Filled<'a>>,
}

impl fmt::Debug for Script<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Script({} tables)", self.tables.len())
    }
}

/// A script whose findings were all answered and accepted.
#[derive(Debug)]
pub struct Ready<'s, 'a> {
    script: &'s Script<'a>,
    /// The checks that the new values break.
    broken: Vec<Problem>,
}

impl<'s, 'a> Ready<'s, 'a> {
    /// The batch that makes the new database: its answer is for
    /// [`copy`](Self::copy). `again`: the structure, read again now. If it
    /// isn't the one that was decided, there may be something nobody saw.
    pub fn create(&self, again: &Structure) -> Result<Batch, Refusal> {
        if again != self.script.source.structure {
            return Err(Refusal::Changed);
        }
        Ok(self.script.create())
    }

    pub fn copy(&self, made: &Identity) -> Result<Copy<'s, 'a>, Refusal> {
        if made.run != self.script.names.run {
            return Err(Refusal::NotOurs);
        }
        Ok(Copy {
            script: self.script,
            made: made.clone(),
            batches: self.script.copy(made, &self.broken),
        })
    }
}

/// What fills the new database and checks it.
#[derive(Debug)]
pub struct Copy<'s, 'a> {
    script: &'s Script<'a>,
    made: Identity,
    batches: Vec<Batch>,
}

impl<'s, 'a> Copy<'s, 'a> {
    pub fn batches(&self) -> &[Batch] {
        &self.batches
    }

    /// `answers`: what each of its batches gave, in order; empty for a module
    /// that couldn't be created.
    pub fn checked(self, answers: &[ResultSet]) -> Result<Checked<'s, 'a>, Refusal> {
        match answered(&self.batches, answers)?.into_iter().next() {
            Some(problem) => Err(Refusal::Found(problem)),
            None => Ok(Checked {
                script: self.script,
                made: self.made,
            }),
        }
    }
}

/// A new database in which nothing wrong was found, still closed.
#[derive(Debug)]
pub struct Checked<'s, 'a> {
    script: &'s Script<'a>,
    made: Identity,
}

impl Checked<'_, '_> {
    /// All that has real data.
    pub fn drop_temporary(&self) -> Vec<Batch> {
        let names = &self.script.names;
        let photo = names.photo.iter().map(server::drop_photo);
        let lists = server::drop_database(&names.temporary, &names.made);
        photo.chain([lists]).collect()
    }

    /// `dropped`: what each of [`drop_temporary`](Self::drop_temporary)
    /// answered.
    pub fn open(&self, dropped: &[ResultSet]) -> Result<Vec<Batch>, Refusal> {
        match answered(&self.drop_temporary(), dropped)?.pop() {
            Some(problem) => Err(Refusal::Found(problem)),
            None => Ok(server::open(&self.script.names.new, &self.made)),
        }
    }
}

/// What was found by all of the batches. They all have to have answered.
fn answered(batches: &[Batch], answers: &[ResultSet]) -> Result<Vec<Problem>, Refusal> {
    let mut found = Vec::new();
    for (at, batch) in batches.iter().enumerate() {
        let problems = answers.get(at).and_then(|answer| batch.problems(answer));
        let problems = problems.ok_or_else(|| Refusal::Unanswered(batch.place.clone()))?;
        found.extend(problems.into_iter().map(|(problem, _)| problem));
    }
    Ok(found)
}

impl<'a> Script<'a> {
    /// Only with every column of every table that is copied decided.
    pub fn new(names: Names, source: Source<'a>) -> Result<Self, Vec<Refusal>> {
        let mut refused = Vec::new();
        if !good_names(&names) {
            refused.push(Refusal::Names);
        }
        let mut tables = Vec::new();
        for made in &source.structure.tables {
            let same = |table: &Table| table.schema == made.schema && table.name == made.name;
            let Some(table) = source.tables.iter().position(same) else {
                refused.push(Refusal::Unknown(made.qualified()));
                continue;
            };
            let described = &source.tables[table];
            let unknown =
                |name: &str| Refusal::Unknown(format!("{}.{}", made.qualified(), ident(name)));
            let known = |name: &str| made.columns.iter().any(|column| column.name == name);
            let extra = described
                .columns
                .iter()
                .filter(|column| !known(&column.name));
            refused.extend(extra.map(|column| unknown(&column.name)));
            let mut ways = Vec::new();
            for of in &made.columns {
                let mut columns = described.columns.iter();
                let Some(column) = columns.position(|column| column.name == of.name) else {
                    refused.push(unknown(&of.name));
                    continue;
                };
                match way(source, of, ColumnId { table, column }) {
                    Ok(way) => ways.push(way),
                    Err(why) => refused.push(why),
                }
            }
            tables.push(Filled {
                of: made,
                rows: described.rows,
                ways,
            });
        }
        refused.extend(disagreements(&tables));
        if !refused.is_empty() {
            return Err(refused);
        }
        Ok(Self {
            names,
            source,
            tables,
        })
    }

    /// The lists, and everything that can be known before there is a new
    /// database. What they find is for [`accept`](Self::accept). In
    /// [`Phase::Lists`] the first thing found stops it: the next ones would
    /// fail. In [`Phase::Search`] all of them run, to tell it all at once.
    pub fn prepare(&self) -> Vec<Batch> {
        let mut batches = self.lists();
        batches.extend(self.failures());
        batches.extend(self.real_values());
        batches
    }

    /// The columns that weren't proposed to stay and do, each with its rows:
    /// they are for a person to mark, as what is found.
    pub fn personal(&self) -> Vec<(Problem, u64)> {
        let stay = self.tables.iter().flat_map(|table| {
            let stay = table.ways.iter().filter(|way| {
                let found = &self.source.findings[way.id.table][way.id.column];
                !way.changed() && !way.of.is_servers() && found.may_be_personal()
            });
            stay.map(|way| (table.problem(Trouble::Personal, way), table.rows))
        });
        stay.collect()
    }

    /// `answers`: what each batch of [`prepare`](Self::prepare) gave, in order.
    /// `accepted`: what was found, and what is [`personal`](Self::personal),
    /// that the person lets be.
    pub fn accept(
        &self,
        answers: &[ResultSet],
        accepted: &[Problem],
    ) -> Result<Ready<'_, 'a>, Refusal> {
        let mut found = answered(&self.prepare(), answers)?;
        found.extend(self.personal().into_iter().map(|(problem, _)| problem));
        let refused = |problem: &&Problem| problem.trouble.stops() || !accepted.contains(problem);
        if let Some(problem) = found.iter().find(refused) {
            return Err(Refusal::Found(problem.clone()));
        }
        found.retain(|problem| problem.trouble == Trouble::Broken);
        Ok(Ready {
            script: self,
            broken: found,
        })
    }

    fn copy(&self, made: &Identity, broken: &[Problem]) -> Vec<Batch> {
        // The session may not be the one of the lists.
        let session = self.batch(Phase::Create, "Session settings", SETTINGS.into());
        let mut batches = vec![session];
        batches.extend(self.settings());
        batches.extend(self.structure_first());
        batches.extend(self.fill());
        batches.extend(self.structure_last(broken));
        for batch in &mut batches {
            server::prove(batch, &self.names.new, made);
        }
        // These only read.
        batches.extend(self.check());
        batches
    }

    /// The bytes the lists may take, when all the values are different: 2 KB
    /// for each, its log included.
    pub fn lists_size(&self) -> u64 {
        let own = |way: &Way| {
            let found = &self.source.findings[way.id.table][way.id.column];
            found.follows.is_none()
        };
        let values = self.tables.iter().map(|table| {
            let columns = table.listed();
            let columns = columns.filter(|(_, way, list)| *list != List::Day && own(way));
            columns.count() as u64 * table.rows
        });
        values.sum::<u64>() * 2048
    }

    /// The indexes whose filter compares a changed column: they will have other
    /// rows than the source's.
    pub fn moved_filters(&self) -> Vec<String> {
        let mut moved = Vec::new();
        for table in &self.tables {
            for (name, filter) in &table.of.filters {
                let compares = filter.contains(['=', '<', '>']);
                let mut columns = table.changed().map(|(_, way)| ident(&way.of.name));
                if compares && columns.any(|column| filter.contains(&column)) {
                    moved.push(table.place(name));
                }
            }
        }
        moved
    }

    fn batch(&self, phase: Phase, purpose: &'static str, sql: String) -> Batch {
        let database = match phase {
            Phase::Lists => &self.names.temporary,
            Phase::Search | Phase::Fill => &self.names.source,
            _ => &self.names.new,
        };
        Batch {
            phase,
            purpose,
            place: String::new(),
            database: database.clone(),
            sql,
            answer: Answer::Nothing,
            may_fail: false,
        }
    }

    /// One that counts `asked`, each with its expression, over `from`.
    fn counting(
        &self,
        phase: Phase,
        purpose: &'static str,
        place: String,
        asked: Vec<(Problem, String)>,
        from: &str,
    ) -> Batch {
        let counts = asked.iter().enumerate();
        let counts: Vec<_> = counts
            .map(|(at, (_, count))| format!("{count} AS n{at}"))
            .collect();
        let sql = format!("SELECT {}\nFROM {from};", counts.join(",\n       "));
        Batch {
            place,
            answer: Answer::Counts(asked.into_iter().map(|(problem, _)| problem).collect()),
            ..self.batch(phase, purpose, sql)
        }
    }

    /// A table of the lists, from any database.
    fn temporary(&self, table: &str) -> String {
        format!("{}.osdy_anon.{table}", ident(&self.names.temporary))
    }

    fn lists(&self) -> Vec<Batch> {
        let batch = |purpose, sql| self.batch(Phase::Lists, purpose, sql);
        let mut batches = vec![
            batch("Session settings", SETTINGS.into()),
            batch("Without the lists of another try", server::NO_LISTS.into()),
        ];
        let words = rules::setup().into_iter();
        batches.extend(words.map(|sql| batch("Words to invent with", sql)));
        let listed = || self.tables.iter().flat_map(Filled::listed);
        let used = List::ALL.into_iter();
        let used: Vec<_> = used
            .filter(|list| listed().any(|(_, _, other)| other == *list))
            .collect();
        for list in &used {
            let columns = listed().filter(|(_, way, other)| other == list && way.is_text());
            let collations = columns.map(|(_, way, _)| &way.collation);
            let collation = collations.max_by_key(|collation| collation.ignores());
            let collation = collation.unwrap_or(self.source.collation);
            batches.push(Batch {
                place: list.table().into(),
                ..batch("List of values", rules::create(*list, collation))
            });
        }
        for table in &self.tables {
            let long = table.listed().filter_map(|(_, way, list)| {
                let most = match list {
                    List::Number | List::Phone => MAX_NUMBER,
                    _ => MAX_TEXT,
                };
                let longer = match way.data {
                    DataType::Text(length) => length.is_none_or(|length| length > most),
                    _ => false,
                };
                let count = format!(
                    "COUNT_BIG(CASE WHEN DATALENGTH(RTRIM(CONVERT(nvarchar(max), {}))) > {} THEN 1 END)",
                    way.column("s"),
                    // In UTF-16: `LEN` counts an emoji once in some collations.
                    most * 2
                );
                longer.then(|| (table.problem(Trouble::TooLong, way), count))
            });
            let long: Vec<_> = long.collect();
            if !long.is_empty() {
                let place = table.of.qualified();
                let from = format!("{place} AS s");
                batches.push(Batch {
                    database: self.names.source.clone(),
                    ..self.counting(Phase::Lists, "Longest values", place, long, &from)
                });
            }
        }
        for list in &used {
            for table in &self.tables {
                if let Some(sql) = self.gather(table, *list) {
                    batches.push(Batch {
                        place: table.of.qualified(),
                        database: self.names.source.clone(),
                        ..batch("Real values", sql)
                    });
                }
            }
        }
        for list in used {
            let in_numbers = listed().any(|(_, way, other)| other == list && !way.is_text());
            batches.push(Batch {
                place: list.table().into(),
                ..batch("Invented values", rules::draw(list, in_numbers))
            });
        }
        self.proved(batches)
    }

    /// The batches that write in the temporary database, with its proof.
    fn proved(&self, mut batches: Vec<Batch>) -> Vec<Batch> {
        for batch in batches
            .iter_mut()
            .filter(|batch| batch.answer == Answer::Nothing)
        {
            server::prove(batch, &self.names.temporary, &self.names.made);
        }
        batches
    }

    /// Adds to a list the values of all the columns of a table that share it.
    fn gather(&self, table: &Filled, list: List) -> Option<String> {
        let limit = match list {
            List::Number | List::Phone => "cap",
            List::Day => "",
            _ => "room",
        };
        let columns = table.listed().filter(|(_, _, other)| *other == list);
        let values = columns.map(|(_, way, _)| {
            let value = way.key("s");
            match limit {
                "" => format!("({value})"),
                "cap" => {
                    let cap = way.cap().map_or("NULL".into(), |cap| cap.to_string());
                    format!("({value}, CONVERT(decimal(38, 0), {cap}))")
                }
                _ => {
                    let room = match way.data {
                        DataType::Text(Some(length)) => length.min(MAX_TEXT),
                        _ => MAX_TEXT,
                    };
                    format!("({value}, {room})")
                }
            }
        });
        let values: Vec<_> = values.collect();
        if values.is_empty() {
            return None;
        }
        let (to, from) = (self.temporary(list.table()), table.of.qualified());
        let values = values.join(",\n        ");
        if limit.is_empty() {
            return Some(format!(
                "INSERT INTO {to} (original)
SELECT DISTINCT x.v
FROM {from} AS s
CROSS APPLY (VALUES {values}) AS x (v)
WHERE x.v IS NOT NULL AND NOT EXISTS (SELECT 1 FROM {to} AS m WHERE m.original = x.v);"
            ));
        }
        // With the smallest of the columns each value is in.
        Some(format!(
            "MERGE {to} AS m
USING (SELECT x.v, MIN(x.most) AS most
       FROM {from} AS s
       CROSS APPLY (VALUES {values}) AS x (v, most)
       WHERE x.v <> N''
       GROUP BY x.v) AS d
ON m.original = d.v
WHEN MATCHED AND (d.most < m.{limit} OR m.{limit} IS NULL AND d.most IS NOT NULL)
    THEN UPDATE SET {limit} = d.most
WHEN NOT MATCHED THEN INSERT (original, {limit}) VALUES (d.v, d.most);"
        ))
    }

    /// The source's table `s` with its lists.
    fn joined(&self, table: &Filled) -> String {
        let mut from = format!("{} AS s", table.of.qualified());
        for (at, way, list) in table.listed() {
            from.push_str(&format!(
                "\nLEFT JOIN {} AS m{at} ON m{at}.original = {}",
                self.temporary(list.table()),
                way.key("s")
            ));
        }
        from
    }

    /// A table as it will be, each column with its own name, without the
    /// computed ones.
    fn stored(&self, table: &Filled) -> String {
        let stored = table.ways.iter().enumerate();
        let stored = stored.filter(|(_, way)| way.of.computed.is_none());
        let stored = stored.map(|(at, way)| {
            format!(
                "{} AS {}",
                way.value(&format!("m{at}")),
                ident(&way.of.name)
            )
        });
        let stored: Vec<_> = stored.collect();
        format!(
            "SELECT {}\nFROM {}",
            stored.join(",\n       "),
            self.joined(table)
        )
    }

    /// As [`stored`](Self::stored), with the computed ones from the changed
    /// values.
    fn projection(&self, table: &Filled) -> String {
        let rows = self.stored(table);
        let computed = table.ways.iter().filter_map(|way| {
            let definition = way.of.computed.as_ref()?;
            Some(format!(",\n       {definition} AS {}", ident(&way.of.name)))
        });
        let computed: String = computed.collect();
        if computed.is_empty() {
            return rows;
        }
        format!("SELECT c.*{computed}\nFROM ({rows}) AS c")
    }

    /// What would fail once the new database is being made.
    fn failures(&self) -> Vec<Batch> {
        let mut batches = Vec::new();
        for table in &self.tables {
            let all: Vec<_> = table.changed().map(|(_, way)| way.id).collect();
            if all.is_empty() {
                continue;
            }
            let asked = invented(table);
            if !asked.is_empty() {
                batches.push(self.counting(
                    Phase::Search,
                    "Values without an invented one that fits",
                    table.of.qualified(),
                    asked,
                    &self.joined(table),
                ));
            }
            let mut count = |purpose, problem: Problem, from: String| {
                let place = problem.place.clone();
                let asked = vec![(problem, "COUNT_BIG(*)".into())];
                batches.push(self.counting(Phase::Search, purpose, place, asked, &from));
            };
            for unique in &table.of.unique {
                let part = |way: &Way| unique.columns.contains(&way.of.name);
                let computed = |way: &Way| way.of.computed.is_some() && part(way);
                let own = table.changed().filter(|(_, way)| part(way));
                let own: Vec<_> = own.map(|(_, way)| way.id).collect();
                let moves = unique.filter.is_some() || table.ways.iter().any(computed);
                if own.is_empty() && !moves {
                    continue;
                }
                let names = unique.columns.iter();
                let names: Vec<_> = names.map(|name| format!("p.{}", ident(name))).collect();
                let filter = unique.filter.as_ref();
                let filter = filter.map_or(String::new(), |filter| format!("\nWHERE {filter}"));
                let problem = Problem {
                    trouble: Trouble::Repeated,
                    place: table.place(&unique.name),
                    columns: if own.is_empty() { all.clone() } else { own },
                };
                let from = format!(
                    "(SELECT 1 AS x FROM ({}) AS p{filter}\n\
                     GROUP BY {} HAVING COUNT_BIG(*) > 1) AS r",
                    self.projection(table),
                    names.join(", ")
                );
                count("Repeated values", problem, from);
            }
            for check in table.of.checks.iter().filter(|check| !check.untrusted) {
                let from = format!(
                    "({}) AS p\nWHERE NOT ({})",
                    self.projection(table),
                    check.definition
                );
                count("Checks the new values break", table.broken(check), from);
            }
        }
        batches
    }

    fn create(&self) -> Batch {
        let Names { new, run, .. } = &self.names;
        let purpose = "The new database, closed to others";
        server::create(Phase::Create, purpose, new, self.source.collation, run)
    }

    fn settings(&self) -> Vec<Batch> {
        let new = ident(&self.names.new);
        // Query Store came with SQL Server 2016.
        let options = format!(
            "ALTER DATABASE {new} SET RECOVERY SIMPLE;
ALTER DATABASE {new} SET COMPATIBILITY_LEVEL = {};
IF EXISTS (SELECT 1 FROM sys.all_objects WHERE name = N'database_query_store_options')
    EXEC({});",
            self.source.compatibility,
            literal(&format!("ALTER DATABASE {new} SET QUERY_STORE = OFF;"))
        );
        let empty = Problem {
            trouble: Trouble::NotEmpty,
            place: new.clone(),
            columns: Vec::new(),
        };
        vec![
            Batch {
                database: "master".into(),
                place: new.clone(),
                ..self.batch(Phase::Create, "With a small log", options)
            },
            // It starts as a copy of `model`, where anyone may have left
            // something: what this app didn't write can't be there.
            self.counting(
                Phase::Create,
                "Nothing in it yet",
                new,
                vec![(empty, INVENTORY.into())],
                "(SELECT 1 AS x) AS x",
            ),
        ]
    }

    fn structure_first(&self) -> Vec<Batch> {
        let structure = self.source.structure;
        let batch = |purpose, place: &str, sql: &String| Batch {
            place: place.into(),
            ..self.batch(Phase::Tables, purpose, sql.clone())
        };
        let schemas = structure.schemas.iter();
        let mut batches: Vec<_> = schemas.map(|sql| batch("Schema", "", sql)).collect();
        for piece in &structure.first {
            match piece {
                Piece::Object(object) => {
                    let all = created(object).into_iter();
                    let all = all.map(|(sql, _)| batch("What the tables use", &object.name, &sql));
                    batches.extend(all);
                }
                Piece::Table(at) => {
                    let table = &structure.tables[*at];
                    let all = table.create.iter();
                    batches.extend(all.map(|sql| batch("Table", &table.qualified(), sql)));
                }
            }
        }
        batches
    }

    /// From the smallest table to the largest: what is wrong shows early.
    fn fill(&self) -> Vec<Batch> {
        let mut tables: Vec<_> = self.tables.iter().collect();
        tables.sort_by_key(|table| table.rows);
        let batches = tables.into_iter().map(|table| {
            let stored = table.ways.iter().enumerate();
            let stored = stored.filter(|(_, way)| !way.of.is_servers());
            let (names, values): (Vec<_>, Vec<_>) = stored
                .map(|(at, way)| (ident(&way.of.name), way.value(&format!("m{at}"))))
                .unzip();
            let from = table.of.qualified();
            let to = format!("{}.{from}", ident(&self.names.new));
            let insert = format!(
                "INSERT INTO {to} WITH (TABLOCK)\n       ({})\nSELECT {}\nFROM {};",
                names.join(", "),
                values.join(",\n       "),
                self.joined(table)
            );
            let identity = table.ways.iter().find(|way| way.of.identity);
            let sql = if names.is_empty() {
                // As many rows as it has, all of them written by the server.
                format!(
                    "MERGE {to} WITH (TABLOCK) AS n USING {from} AS s ON 1 = 0
WHEN NOT MATCHED THEN INSERT DEFAULT VALUES;"
                )
            } else if let Some(way) = identity {
                let column = ident(&way.of.name);
                let reseed = format!("DBCC CHECKIDENT ({}, RESEED, ", literal(&to));
                // From what was written: the source's last one says how many
                // were deleted.
                format!(
                    "SET IDENTITY_INSERT {to} ON;\n{insert}\nSET IDENTITY_INSERT {to} OFF;
DECLARE @last nvarchar(40) = (SELECT CONVERT(nvarchar(40),
        CASE WHEN CONVERT(decimal(38, 0), i.increment_value) > 0 THEN n.most ELSE n.least END)
    FROM sys.identity_columns AS i
    CROSS JOIN (SELECT MAX({column}) AS most, MIN({column}) AS least FROM {to}) AS n
    WHERE i.object_id = OBJECT_ID({}));
IF @last IS NOT NULL
    EXEC({} + @last + N') WITH NO_INFOMSGS;');",
                    literal(&from),
                    literal(&reseed)
                )
            } else {
                insert
            };
            Batch {
                place: table.of.qualified(),
                ..self.batch(Phase::Fill, "Rows", sql)
            }
        });
        batches.collect()
    }

    fn structure_last(&self, broken: &[Problem]) -> Vec<Batch> {
        let batch = |purpose, place: &str, sql: &String| Batch {
            place: place.into(),
            ..self.batch(Phase::Rest, purpose, sql.clone())
        };
        let mut batches = Vec::new();
        for table in &self.tables {
            let name = table.of.qualified();
            let keys = table.of.keys.iter();
            batches.extend(keys.map(|sql| batch("Keys and indexes", &name, sql)));
        }
        for table in &self.tables {
            for check in &table.of.checks {
                let problem = table.broken(check);
                let create = if broken.contains(&problem) {
                    &check.unchecked
                } else {
                    &check.create
                };
                let create = create.iter();
                batches.extend(create.map(|sql| batch("Check", &problem.place, sql)));
            }
        }
        for table in &self.tables {
            for key in &table.of.foreign {
                let place = table.place(&key.name);
                let create = key.create.iter();
                batches.extend(create.map(|sql| batch("Foreign key", &place, sql)));
            }
        }
        for object in &self.source.structure.last {
            batches.extend(created(object).into_iter().map(|(sql, creates)| Batch {
                may_fail: creates,
                ..batch("View, procedure, function or trigger", &object.name, &sql)
            }));
        }
        batches
    }

    /// The new database against the source and the lists.
    fn check(&self) -> Vec<Batch> {
        let mut batches = Vec::new();
        for table in &self.tables {
            batches.push(self.check_rows(table));
            batches.extend(self.check_values(table));
            batches.extend(self.check_each(table));
        }
        let keys = self.tables.iter().flat_map(|table| &table.of.foreign);
        let before = keys.filter(|key| key.untrusted).count();
        let problem = |trouble| Problem {
            trouble,
            place: String::new(),
            columns: Vec::new(),
        };
        let on = "(SELECT COUNT_BIG(*) FROM sys.triggers WHERE is_disabled = 0)";
        batches.push(self.counting(
            Phase::Check,
            "Foreign keys and triggers",
            String::new(),
            vec![
                (
                    problem(Trouble::Untrusted),
                    format!("ABS(COUNT_BIG(*) - {before})"),
                ),
                (problem(Trouble::TriggerOn), on.into()),
            ],
            "sys.foreign_keys WHERE is_not_trusted = 1",
        ));
        batches
    }

    /// Row by row, what was expected with what is there. Without the columns
    /// that the server writes and the emptied ones.
    fn check_each(&self, table: &Filled) -> Option<Batch> {
        let ways = table.ways.iter();
        let ways = ways.filter(|way| !way.of.is_servers() && way.rule != Rule::Empty);
        let ways: Vec<_> = ways.collect();
        if ways.is_empty() {
            return None;
        }
        let all = |of: &str| {
            let columns = ways.iter().enumerate();
            let columns = columns.map(|(at, way)| format!("{} AS e{at}", way.comparable(of)));
            columns.collect::<Vec<_>>().join(", ")
        };
        let place = table.of.qualified();
        let expected = format!("SELECT {} FROM ({}) AS p", all("p"), self.stored(table));
        let there = format!(
            "SELECT {} FROM {}.{place} AS n",
            all("n"),
            ident(&self.names.new)
        );
        let from = format!(
            "(SELECT COUNT_BIG(*) AS c FROM ({expected}\nEXCEPT\n{there}) AS x) AS a\n\
             CROSS JOIN (SELECT COUNT_BIG(*) AS c FROM ({there}\nEXCEPT\n{expected}) AS x) AS b"
        );
        let problem = Problem {
            trouble: Trouble::Different,
            place: place.clone(),
            columns: Vec::new(),
        };
        let asked = vec![(problem, "a.c + b.c".into())];
        Some(Batch {
            // The expected ones are made where its rows are.
            database: self.names.source.clone(),
            ..self.counting(Phase::Check, "Row by row", place, asked, &from)
        })
    }

    fn check_rows(&self, table: &Filled) -> Batch {
        let place = table.of.qualified();
        let source = ident(&self.names.source);
        // What was emptied has less, and that is right.
        let kept = || table.changed().filter(|(_, way)| way.rule != Rule::Empty);
        let mut counts = "COUNT_BIG(*) AS r".to_owned();
        let rows = Problem {
            trouble: Trouble::OtherRows,
            place: place.clone(),
            columns: Vec::new(),
        };
        let mut asked = vec![(rows, "ABS(a.r - b.r)".to_owned())];
        for (at, way) in kept() {
            counts.push_str(&format!(
                ", COUNT_BIG(CASE WHEN {} IS NOT NULL THEN 1 END) AS c{at}",
                ident(&way.of.name)
            ));
            let lost = table.problem(Trouble::Lost, way);
            asked.push((lost, format!("ABS(a.c{at} - b.c{at})")));
        }
        let from = format!(
            "(SELECT {counts} FROM {place}) AS a\n\
             CROSS JOIN (SELECT {counts} FROM {source}.{place}) AS b"
        );
        self.counting(Phase::Check, "All the rows", place, asked, &from)
    }

    /// Here `s` is the table of the new database.
    fn check_values(&self, table: &Filled) -> Option<Batch> {
        let place = table.of.qualified();
        let (mut asked, mut from) = (Vec::new(), format!("{place} AS s"));
        for (at, way) in table.changed() {
            let column = way.column("s");
            let wrong = if let Some(list) = way.list() {
                let (value, values) = (way.key("s"), self.temporary(list.table()));
                let fresh = match list {
                    List::Day => "DATEADD(day, shift, original)",
                    _ => "fresh",
                };
                from.push_str(&format!(
                    "\nLEFT JOIN (SELECT DISTINCT {fresh} AS v FROM {values}) AS f{at} \
                     ON f{at}.v = {value}"
                ));
                if list != List::Day {
                    // The ones that may coincide with a real one aren't here.
                    from.push_str(&format!(
                        "\nLEFT JOIN {values} AS o{at} ON o{at}.original = {value} AND o{at}.how = 0"
                    ));
                    asked.push((
                        table.problem(Trouble::Original, way),
                        format!("COUNT_BIG(o{at}.original)"),
                    ));
                }
                format!("{} AND f{at}.v IS NULL", way.has_value("s"))
            } else if way.rule == Rule::Fixed {
                format!(
                    "CONVERT(nvarchar(max), {column}) {BINARY} <> {}",
                    literal(way.fixed)
                )
            } else if way.nullable {
                format!("{column} IS NOT NULL")
            } else if way.is_text() {
                way.has_value("s")
            } else {
                // A `binary(n)` is never shorter: empty, it is all zeros.
                format!(
                    "REPLACE(CONVERT(varchar(max), CONVERT(varbinary(max), {column}), 2), '0', '') \
                     <> ''"
                )
            };
            asked.push((
                table.problem(Trouble::NotInvented, way),
                format!("COUNT_BIG(CASE WHEN {wrong} THEN 1 END)"),
            ));
        }
        let purpose = "Only invented values";
        (!asked.is_empty()).then(|| self.counting(Phase::Check, purpose, place, asked, &from))
    }
}

/// The batches of an object, and whether each one creates it. That one has to
/// be alone in its batch, and it goes after the proof: as a text.
fn created(object: &Object) -> Vec<(String, bool)> {
    let batches = object.batches.iter().enumerate();
    let batches = batches.map(|(at, sql)| match at == object.create {
        true => (format!("EXEC({});", literal(sql)), true),
        false => (sql.clone(), false),
    });
    batches.collect()
}

/// For each changed column of `s` joined with its lists: the values without an
/// invented one, the ones it has no room or letters for, and what the person
/// has to know of the others.
fn invented(table: &Filled) -> Vec<(Problem, String)> {
    let mut asked = Vec::new();
    let rows = |test: String| format!("COUNT_BIG(CASE WHEN {test} THEN 1 END)");
    for (at, way) in table.changed() {
        let Some(list) = way.list() else {
            if way.rule == Rule::Fixed {
                let text = literal(way.fixed);
                if let Some(unfit) = way.unfit(&text) {
                    asked.push((table.problem(Trouble::DoesNotFit, way), rows(unfit)));
                }
                // One of its own values, chosen as the text for all.
                let same = format!(
                    "CONVERT(nvarchar(max), {}) {LOOSE} = {text}",
                    way.column("s")
                );
                asked.push((table.problem(Trouble::FixedReal, way), rows(same)));
            }
            continue;
        };
        let fresh = match list {
            List::Day => "shift",
            _ => "fresh",
        };
        let missing = format!("{} AND m{at}.{fresh} IS NULL", way.has_value("s"));
        asked.push((table.problem(Trouble::NoInvented, way), rows(missing)));
        if way.is_text()
            && let Some(unfit) = way.unfit(&format!("m{at}.fresh"))
        {
            asked.push((table.problem(Trouble::DoesNotFit, way), rows(unfit)));
        }
        let mut values = |trouble, test: &str| {
            let count =
                format!("COUNT_BIG(DISTINCT CASE WHEN m{at}.{test} THEN m{at}.original END)");
            asked.push((table.problem(trouble, way), count));
        };
        match list {
            List::Day => values(Trouble::Kept, "shift = 0"),
            List::Number | List::Phone => {
                values(Trouble::Kept, "how = 2");
                values(Trouble::Dealt, "how = 1");
            }
            List::Name | List::Given | List::Surname | List::Company => {
                values(Trouble::MayRepeat, "how = 1");
            }
            List::Email | List::Address => {}
        }
    }
    asked
}

/// What is wrong at first sight. Whether two names are the same one is for the
/// server to say, when it creates.
fn good_names(names: &Names) -> bool {
    let run = |c: char| c.is_ascii_hexdigit() || c == '-';
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let all = [&names.source, &names.temporary, &names.new];
    !names.run.is_empty()
        && names.run.chars().all(run)
        && names.made.run == names.run
        && all
            .iter()
            .all(|name| !name.trim().is_empty() && !is_system(name))
        && !same(&names.new, &names.source)
        && !same(&names.new, &names.temporary)
}

/// What is done with a column, if it can be.
fn way<'a>(source: Source<'a>, of: &'a Column, id: ColumnId) -> Result<Way<'a>, Refusal> {
    let described = &source.tables[id.table].columns[id.column];
    let decided = |id: ColumnId| source.decisions.get(id.table)?.get(id.column)?.as_ref();
    let found = source.findings.get(id.table);
    let found = found.and_then(|found| found.get(id.column));
    let found = found.ok_or(Refusal::Undecided(id))?;
    let leads = found.follows.and_then(decided);
    if let (Some(own), Some(leads)) = (decided(id), leads)
        && own != leads
    {
        return Err(Refusal::KeyDisagrees(id));
    }
    let (rule, fixed) = match decided(id).or(leads) {
        _ if of.is_servers() => (Rule::Keep, ""),
        Some(Decision::Fixed(text)) => (Rule::Fixed, text.as_str()),
        Some(Decision::Rule(Rule::Fixed)) => return Err(Refusal::NotOffered(id)),
        Some(Decision::Rule(rule)) => (*rule, ""),
        None => return Err(Refusal::Undecided(id)),
    };
    let servers = described.computed || described.data == DataType::RowVersion;
    let room = match described.data {
        DataType::Text(room) => room.unwrap_or(u32::MAX) as usize,
        _ => 0,
    };
    if servers != of.is_servers()
        || !found.rules.contains(&rule)
        || fixed.encode_utf16().count() > room
    {
        return Err(Refusal::NotOffered(id));
    }
    let collation = match &of.collation {
        Some(name) => Collation::new(name).ok_or_else(|| Refusal::Unknown(name.clone()))?,
        None => source.collation.clone(),
    };
    Ok(Way {
        of,
        id,
        data: described.data,
        nullable: described.nullable,
        rule,
        fixed,
        collation,
    })
}

/// The columns of a foreign key that wouldn't match any more, whatever was said
/// of who follows whom.
fn disagreements(tables: &[Filled]) -> Vec<Refusal> {
    let mut found = Vec::new();
    for table in tables {
        for key in &table.of.foreign {
            let is = |other: &&Filled| other.of.schema == key.schema && other.of.name == key.table;
            let to = tables.iter().find(is);
            for (from, pointed) in &key.columns {
                let named = |table: &'_ Filled, name: &str| {
                    let way = table.ways.iter().find(|way| way.of.name == name);
                    way.map(|way| (way.id, way.rule, way.fixed.to_owned()))
                };
                let (own, other) = (named(table, from), to.and_then(|to| named(to, pointed)));
                if let (Some((id, rule, fixed)), Some((_, other, text))) = (own, other)
                    && (rule, fixed) != (other, text)
                {
                    found.push(Refusal::KeyDisagrees(id));
                }
            }
        }
    }
    found
}
