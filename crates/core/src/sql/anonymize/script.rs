//! Every batch of a run that makes an anonymized copy (ADR-0013), as text and
//! in order. Nothing here connects.
//!
//! [`restore`](server::restore) and [`after_restore`](server::after_restore)
//! make the temporary database. Then a [`Script`], which isn't made while a
//! column is undecided, gives first what finds everything that would fail or
//! leak ([`Script::prepare`]), without creating the new database, and then
//! what makes it ([`Script::copy`]). At the end,
//! [`drop_database`](server::drop_database).
//!
//! All the batches run one by one and in the same session, each with its
//! [`Batch::database`] as the current one: some leave settings for the next.
//! No value of the source is in them, but for the ones its own modules have.

use super::rules::{self, Collation, List};
use super::{ColumnId, DataType, Finding, Group, MAX_TEXT, Rule, Table, shapes};
use crate::sql::dump::SETTINGS;
use crate::sql::dump::structure::{Check, Column, Piece, Structure, Table as Made};
use crate::sql::results::ResultSet;
use crate::sql::scripts::is_system;
use crate::sql::table_script::cell;
use crate::sql::{ident, literal};

mod search;
pub mod server;
#[cfg(test)]
mod tests;

/// The mark of the databases of a run: only what has it is ever dropped.
const MARK: &str = "osdy.anonymize";
const BINARY: &str = "COLLATE Latin1_General_100_BIN2";
/// The digits and letters a number has at most.
const MAX_NUMBER: u32 = 64;

/// The parts of a run, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Phase {
    /// The temporary database, from its backup.
    Restore,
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
    /// The new one, to everyone.
    Open,
    Drop,
}

impl Phase {
    /// An English key for the app's `t()`, as the other texts here.
    pub fn label(self) -> &'static str {
        match self {
            Self::Restore => "Restoring a temporary copy",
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// When it fails the run goes on and says it at the end. All the others
    /// stop it.
    pub may_fail: bool,
}

/// What a batch gives back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Nothing,
    /// A row with a number for each: when it isn't 0, that is how many times
    /// it was found.
    Counts(Vec<Problem>),
    /// A row for [`server::parse_identity`].
    Identity,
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
    RealValue,
    EmailInside,
    NameInside,
    NumberInside,
    /// A module, a default or a check has a real value written in it.
    InCode,
    OtherRows,
    Lost,
    Original,
    NotInvented,
    Untrusted,
}

impl Trouble {
    /// Nothing is created with one of these: another rule has to be chosen, or
    /// the new database isn't right. The others are for a person to say.
    pub fn stops(self) -> bool {
        !matches!(
            self,
            Self::Broken
                | Self::RealValue
                | Self::EmailInside
                | Self::NameInside
                | Self::NumberInside
                | Self::InCode
        )
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::TooLong => "It has values too long for this change.",
            Self::NoInvented => "Some of its values have no invented one.",
            Self::DoesNotFit => "Some invented values don't fit in it.",
            Self::Repeated => "Some values would be repeated, and it doesn't allow it.",
            Self::Broken => "The invented values don't pass it: it is created without checking.",
            Self::RealValue => "It has real values of another column that is changed.",
            Self::EmailInside => "It has emails inside.",
            Self::NameInside => "It has known names inside.",
            Self::NumberInside => "It has known phones or numbers inside.",
            Self::InCode => "It has a real value written in its code.",
            Self::OtherRows => "It doesn't have all of its rows.",
            Self::Lost => "Some of its values were lost.",
            Self::Original => "It still has original values.",
            Self::NotInvented => "It has values that weren't invented.",
            Self::Untrusted => "The server didn't check all of the foreign keys.",
        }
    }
}

impl Batch {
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

/// Whether the server's words for this error may have a value of a row in
/// them, as 2627, 2601, 2628, 245 or 8114 do. Then they are only for the
/// screen: a log or a report gets the number and the place. It is so for any
/// that isn't known to name only objects.
pub fn quotes_values(error: u32) -> bool {
    !matches!(
        error,
        // Constraints and names of objects.
        207 | 208 | 547 | 1801 | 2714 | 3701
        // Files, backups and the state of a database.
        | 1222 | 3154 | 3159 | 3257 | 5093 | 5170
        // The ones of these batches.
        | 50000
    )
}

/// What a person chose for a column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Any but [`Rule::Fixed`], which needs its text.
    Rule(Rule),
    Fixed(String),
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
    pub new: String,
}

/// What is known of the source and what was decided.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    /// As [`classify`](super::classify()) took them, and its answer.
    pub tables: &'a [Table],
    pub findings: &'a [Vec<Finding>],
    /// For each column. `None` is enough where nothing was proposed
    /// ([`Group::Stays`]) and in the ones that follow another.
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
    /// Found before, and it can't go on with it.
    Found(Problem),
}

/// A column with what is done with it.
#[derive(Debug)]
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
#[derive(Debug)]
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
#[derive(Debug)]
pub struct Script<'a> {
    names: Names,
    source: Source<'a>,
    tables: Vec<Filled<'a>>,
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
    /// database. What is found goes to [`copy`](Self::copy). In
    /// [`Phase::Lists`] the first thing found stops it: the next ones would
    /// fail. In [`Phase::Search`] all of them run, to tell it all at once.
    pub fn prepare(&self) -> Vec<Batch> {
        let mut batches = self.lists();
        batches.extend(self.failures());
        batches.extend(self.real_values());
        batches
    }

    /// The new database, whole and checked. `found`: what [`prepare`] found and
    /// the person let be. It isn't ready until every batch of
    /// [`Phase::Check`] finds nothing; only then do the ones of
    /// [`Phase::Open`] run.
    ///
    /// [`prepare`]: Self::prepare
    pub fn copy(&self, found: &[Problem]) -> Result<Vec<Batch>, Refusal> {
        if let Some(problem) = found.iter().find(|problem| problem.trouble.stops()) {
            return Err(Refusal::Found(problem.clone()));
        }
        let mut batches = self.create();
        batches.extend(self.structure_first());
        batches.extend(self.fill());
        batches.extend(self.structure_last(found));
        batches.extend(self.check());
        batches.extend(self.open());
        Ok(batches)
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
        let mut batches = vec![batch("Session settings", SETTINGS.into())];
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
                    "COUNT_BIG(CASE WHEN LEN(CONVERT(nvarchar(max), {})) > {most} THEN 1 END)",
                    way.column("s")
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

    /// A table as it will be, each column with its own name, the computed ones
    /// from the changed values.
    fn projection(&self, table: &Filled) -> String {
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
        let rows = format!(
            "SELECT {}\nFROM {}",
            stored.join(",\n       "),
            self.joined(table)
        );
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

    fn create(&self) -> Vec<Batch> {
        let new = ident(&self.names.new);
        let master = |purpose, sql| Batch {
            database: "master".into(),
            place: new.clone(),
            ..self.batch(Phase::Create, purpose, sql)
        };
        vec![
            // It fails when there is one with its name, and nothing goes on
            // after an error.
            master(
                "The new database",
                format!(
                    "CREATE DATABASE {new} COLLATE {};",
                    self.source.collation.name()
                ),
            ),
            // Query Store came with SQL Server 2016.
            master(
                "Closed to others, with a small log",
                format!(
                    "ALTER DATABASE {new} SET RESTRICTED_USER WITH ROLLBACK IMMEDIATE;
ALTER DATABASE {new} SET RECOVERY SIMPLE;
ALTER DATABASE {new} SET COMPATIBILITY_LEVEL = {};
IF EXISTS (SELECT 1 FROM sys.all_objects WHERE name = N'database_query_store_options')
    EXEC({});",
                    self.source.compatibility,
                    literal(&format!("ALTER DATABASE {new} SET QUERY_STORE = OFF;"))
                ),
            ),
            server::mark(Phase::Create, &self.names.new, &self.names.run),
            server::identify(Phase::Create, &self.names.new),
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
            let (purpose, name, all) = match piece {
                Piece::Object(object) => {
                    ("What the tables use", object.name.clone(), &object.batches)
                }
                Piece::Table(at) => {
                    let table = &structure.tables[*at];
                    ("Table", table.qualified(), &table.create)
                }
            };
            batches.extend(all.iter().map(|sql| batch(purpose, &name, sql)));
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
            let to = format!("{}.{}", ident(&self.names.new), table.of.qualified());
            let insert = format!(
                "INSERT INTO {to} WITH (TABLOCK)\n       ({})\nSELECT {}\nFROM {};",
                names.join(", "),
                values.join(",\n       "),
                self.joined(table)
            );
            let sql = if table.ways.iter().any(|way| way.of.identity) {
                let name = literal(&table.of.qualified());
                let reseed = format!("DBCC CHECKIDENT ({}, RESEED, ", literal(&to));
                format!(
                    "SET IDENTITY_INSERT {to} ON;\n{insert}\nSET IDENTITY_INSERT {to} OFF;
DECLARE @last nvarchar(40) = (SELECT CONVERT(nvarchar(40), last_value)
                              FROM sys.identity_columns WHERE object_id = OBJECT_ID({name}));
IF @last IS NOT NULL
    EXEC({} + @last + N') WITH NO_INFOMSGS;');",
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

    fn structure_last(&self, found: &[Problem]) -> Vec<Batch> {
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
                let create = if found.contains(&problem) {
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
            batches.extend(object.batches.iter().map(|sql| Batch {
                may_fail: true,
                ..batch("View, procedure, function or trigger", &object.name, sql)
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
        }
        let keys = self.tables.iter().flat_map(|table| &table.of.foreign);
        let before = keys.filter(|key| key.untrusted).count();
        let problem = Problem {
            trouble: Trouble::Untrusted,
            place: String::new(),
            columns: Vec::new(),
        };
        batches.push(self.counting(
            Phase::Check,
            "Foreign keys",
            String::new(),
            vec![(problem, format!("ABS(COUNT_BIG(*) - {before})"))],
            "sys.foreign_keys WHERE is_not_trusted = 1",
        ));
        batches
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
                format!("DATALENGTH({column}) > 0")
            };
            asked.push((
                table.problem(Trouble::NotInvented, way),
                format!("COUNT_BIG(CASE WHEN {wrong} THEN 1 END)"),
            ));
        }
        let purpose = "Only invented values";
        (!asked.is_empty()).then(|| self.counting(Phase::Check, purpose, place, asked, &from))
    }

    fn open(&self) -> Vec<Batch> {
        let new = ident(&self.names.new);
        let batch = |purpose, sql| Batch {
            place: new.clone(),
            ..self.batch(Phase::Open, purpose, sql)
        };
        let mut batches = vec![
            Batch {
                database: "master".into(),
                ..batch(
                    "Open to everyone",
                    format!("ALTER DATABASE {new} SET MULTI_USER;"),
                )
            },
            batch(
                "Without its mark",
                format!("EXEC sys.sp_dropextendedproperty @name = N'{MARK}';"),
            ),
        ];
        let watching = self.source.structure.watching.iter();
        // One that couldn't be created can't be turned on.
        batches.extend(watching.map(|sql| Batch {
            may_fail: true,
            ..batch("Triggers of the database", sql.clone())
        }));
        batches
    }
}

/// For each changed column of `s` joined with its lists: the values without an
/// invented one, and the ones it has no room for.
fn invented(table: &Filled) -> Vec<(Problem, String)> {
    let mut asked = Vec::new();
    for (at, way, list) in table.listed() {
        let fresh = match list {
            List::Day => "shift",
            _ => "fresh",
        };
        let missing = format!(
            "COUNT_BIG(CASE WHEN {} AND m{at}.{fresh} IS NULL THEN 1 END)",
            way.has_value("s")
        );
        asked.push((table.problem(Trouble::NoInvented, way), missing));
        if let DataType::Text(Some(room)) = way.data {
            // In bytes: a character of a UTF-8 column can take more than one.
            let kind = match i64::from(way.of.max_length) == i64::from(room) * 2 {
                true => "nvarchar(max)",
                false => "varchar(max)",
            };
            let longer = format!(
                "COUNT_BIG(CASE WHEN DATALENGTH(CONVERT({kind}, m{at}.fresh COLLATE {})) > {} \
                 THEN 1 END)",
                way.collation.name(),
                way.of.max_length
            );
            asked.push((table.problem(Trouble::DoesNotFit, way), longer));
        }
    }
    asked
}

fn good_names(names: &Names) -> bool {
    let run = |c: char| c.is_ascii_hexdigit() || c == '-';
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let all = [&names.source, &names.temporary, &names.new];
    !names.run.is_empty()
        && names.run.chars().all(run)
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
        None if found.group == Group::Stays => (Rule::Keep, ""),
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
