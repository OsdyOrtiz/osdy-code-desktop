//! Editing the rows of a result: whether it can be done, the changes made on
//! the grid, and the script that writes them.
//!
//! The server says where a result's columns come from: [`describe_query`]
//! first, and [`key_query`] with its answer. [`Editable`] reads both. Nothing
//! here sends anything: [`script`] is text to read and run.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::RangeInclusive;

use super::batches::split;
use super::results::ResultSet;
use super::table_script::{cell, flag, one_line};
use super::tokens::{Kind as TokenKind, Token, tokens};
use super::{ident, literal, qualified};
use crate::usage::time::{civil_from_days, days_from_civil};

/// Why a result's rows can't be changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotEditable {
    /// Its columns come from more than one table.
    SeveralTables,
    /// It reads a view, a synonym, a function or anything but tables.
    NotATable,
    LinkedServer,
    /// Every column is calculated or grouped.
    Computed,
    NoPrimaryKey,
    /// The primary key's columns that aren't in the result as they are.
    KeyNotShown(Vec<String>),
    /// A key column whose text can't find its row again, as a `float`'s.
    KeyNotExact(String),
    /// The server couldn't say where the columns come from.
    Unknown,
}

/// A result whose rows can be changed: which table they are, and what each
/// column takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editable {
    pub database: String,
    pub schema: String,
    pub table: String,
    /// As many as the result's, in its order.
    pub columns: Vec<Column>,
    /// The primary key's, by their place in `columns`.
    key: Vec<usize>,
    /// The table's columns that aren't in the result, where someone else's
    /// change goes unnoticed. None when its `rowversion` is: that one tells.
    unseen: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// Its name in the result.
    pub name: String,
    /// Its name in the table; `None` when it isn't one of its columns.
    pub source: Option<String>,
    /// The declared type: `nvarchar(50)`. Empty when the server has no name
    /// for it.
    pub declared: String,
    pub nullable: bool,
    /// Whether a person can give it a value.
    pub editable: bool,
    /// Calculated by the server, so it can change with nobody writing it.
    computed: bool,
    kind: Kind,
    collation: String,
}

/// What a type takes, and how its values are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Integer {
        min: i64,
        max: i64,
    },
    Bit,
    /// Precision and scale.
    Decimal(usize, usize),
    /// The largest, in ten-thousandths.
    Money(i64),
    Float,
    Real,
    Date,
    /// The decimals its seconds keep.
    Time(usize),
    DateTime2(usize),
    DateTimeOffset(usize),
    DateTime,
    SmallDateTime,
    Guid,
    /// `limit` in UTF-16 units, or in bytes when it isn't `unicode`; `None`
    /// for `max`.
    Text {
        unicode: bool,
        limit: Option<usize>,
    },
    Binary,
    /// `xml`, `sql_variant`, `rowversion`, `text`, CLR types and the like.
    Other,
}

/// A row of the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Row {
    /// One of the result's, by its place there.
    Shown(usize),
    Added(usize),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Rows with some cell changed; not the deleted ones.
    pub changed: usize,
    pub deleted: usize,
    pub added: usize,
}

type Cells = BTreeMap<usize, Option<String>>;

/// What a person did to a result's rows and hasn't written yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    cells: BTreeMap<Row, Cells>,
    deleted: BTreeSet<usize>,
    /// Rows added so far, undone or not: a row's number is never another's.
    next: usize,
}

/// Why there is no script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NoChanges,
    /// The changes or the description aren't this result's.
    OtherResult,
    /// The column takes no values: it is the server's, or not the table's.
    ReadOnly {
        row: Row,
        column: usize,
    },
    Value {
        row: Row,
        column: usize,
        misfit: Misfit,
    },
    /// What the server sent there isn't all text, so it can't tell the row or
    /// whether someone changed it.
    Unreadable {
        row: Row,
        column: usize,
    },
    /// An outer join's row that isn't in the table.
    NoRow(Row),
    /// The same row of the table as another changed one: a join repeats it.
    Repeated(Row),
}

/// What is wrong with a value for its column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misfit {
    /// `NULL` where there can't be.
    Null,
    /// Not written as its type is: letters in a number, a date that isn't
    /// `yyyy-mm-dd`.
    Format,
    /// Too large or too small, or a date or time that doesn't exist.
    Range,
    /// More decimals, or digits, than the column keeps: they would be lost.
    Decimals,
    /// Longer than this many characters (bytes in a `varchar`).
    TooLong(usize),
    /// A character a script can't carry.
    Character,
}

/// What can't be in a plain `SELECT`, or makes its rows not a table's: a
/// union's, a pivot's, the past ones of `FOR SYSTEM_TIME`. All reserved, so
/// none is a column's name.
const NOT_PLAIN: &[&str] = &[
    "ALTER",
    "BACKUP",
    "BEGIN",
    "COMMIT",
    "CREATE",
    "DBCC",
    "DECLARE",
    "DELETE",
    "DENY",
    "DROP",
    "EXCEPT",
    "EXEC",
    "EXECUTE",
    "FOR",
    "GRANT",
    "IF",
    "INSERT",
    "INTERSECT",
    "INTO",
    "KILL",
    "MERGE",
    "PIVOT",
    "PRINT",
    "RAISERROR",
    "RESTORE",
    "RETURN",
    "REVOKE",
    "ROLLBACK",
    "SET",
    "SHUTDOWN",
    "TRUNCATE",
    "UNION",
    "UNPIVOT",
    "UPDATE",
    "USE",
    "WAITFOR",
    "WHILE",
];

/// The columns of [`describe_query`].
const HIDDEN: usize = 1;
const NAME: usize = 2;
const KIND: usize = 3;
const COLLATION: usize = 4;
const NULLABLE: usize = 5;
const IDENTITY: usize = 6;
const COMPUTED: usize = 7;
const UPDATEABLE: usize = 8;
const SERVER: usize = 10;
const DATABASE: usize = 11;
const SCHEMA: usize = 12;
const TABLE: usize = 13;
const COLUMN: usize = 14;
const ERROR: usize = 15;
const ONLY_TABLES: usize = 16;

/// Asks the server (2012 and later) where the columns of `sql`'s result come
/// from, without running it. On a connection whose current database is the one
/// `sql` ran in. `None` unless the script is a single plain `SELECT` that
/// reads each table once: with a table joined to itself, the server's answer
/// doesn't say which of the two a column is from.
pub fn describe_query(sql: &str) -> Option<String> {
    let batches = split(sql);
    let [batch] = batches.as_slice() else {
        return None;
    };
    if batch.count != 1 {
        return None;
    }
    // `OBJECT_ID` with a kind is empty for a view, a synonym or a function.
    // With browse information the server names the tables under a view, not it.
    let tables: Vec<_> = sources(&batch.sql)?
        .iter()
        .map(|name| format!("OBJECT_ID({}, N'U') IS NOT NULL", literal(name)))
        .collect();
    Some(format!(
        "SELECT d.column_ordinal, d.is_hidden, d.name, d.system_type_name, d.collation_name,
    d.is_nullable, d.is_identity_column, d.is_computed_column, d.is_updateable,
    d.is_part_of_unique_key, d.source_server, d.source_database, d.source_schema,
    d.source_table, d.source_column, d.error_number,
    CASE WHEN {} THEN 1 ELSE 0 END AS only_tables
FROM sys.dm_exec_describe_first_result_set({}, NULL, 1) AS d
ORDER BY d.column_ordinal;",
        tables.join(" AND "),
        literal(&batch.sql)
    ))
}

/// What a plain `SELECT` takes its columns from, as it names them: its `FROM`
/// with what is inside, and the subqueries among its columns. Not its `WHERE`,
/// which gives no columns.
fn sources(sql: &str) -> Option<Vec<String>> {
    #[derive(PartialEq)]
    enum Clause {
        Select,
        From,
        Other,
    }
    let mut tokens = tokens(sql);
    while tokens.last().is_some_and(|token| token.symbol(";")) {
        tokens.pop();
    }
    let variable = |token: &Token| {
        let text = token.text;
        token.kind == TokenKind::Word && text.starts_with('@') && !text.starts_with("@@")
    };
    let not_plain = |token: &Token| token.symbol(";") || token.is_any(NOT_PLAIN) || variable(token);
    if !tokens.first()?.is("SELECT") || tokens.iter().any(not_plain) {
        return None;
    }

    let mut found = Vec::new();
    // One per open parenthesis.
    let mut clauses = vec![Clause::Other];
    let (mut gives_columns, mut source_next) = (true, false);
    for (at, token) in tokens.iter().enumerate() {
        if token.symbol("(") {
            // `FROM (a JOIN b ON …)`.
            clauses.push(if source_next {
                Clause::From
            } else {
                Clause::Other
            });
            continue;
        }
        if token.symbol(")") {
            clauses.pop();
            source_next = false;
        }
        let outer = clauses.len() == 1;
        let clause = clauses.last_mut()?;
        let in_from = *clause == Clause::From;
        if token.is("SELECT") {
            if outer && at > 0 {
                return None;
            }
            *clause = Clause::Select;
            source_next = false;
        } else if token.is("FROM") && *clause == Clause::Select {
            *clause = Clause::From;
            source_next = gives_columns;
        } else if in_from && (token.is_any(&["JOIN", "APPLY"]) || token.symbol(",")) {
            source_next = gives_columns;
        } else if in_from && token.is_any(&["WHERE", "GROUP", "HAVING", "ORDER", "OPTION"]) {
            *clause = Clause::Other;
            gives_columns &= !outer;
        } else if source_next {
            found.push(name(&tokens[at..]));
            source_next = false;
        }
    }

    let mut last_parts = HashSet::new();
    let own = found.iter().all(|parts| {
        let last = parts
            .last()
            .map_or("", |part| part.trim_matches(['[', ']', '"']));
        !last.starts_with('#') && last_parts.insert(last.to_lowercase())
    });
    (own && !found.is_empty()).then(|| found.iter().map(|parts| parts.concat()).collect())
}

/// The parts, with their dots, of the name `tokens` starts with.
fn name<'a>(tokens: &[Token<'a>]) -> Vec<&'a str> {
    let mut parts = vec![tokens[0].text];
    let mut after_dot = false;
    for token in &tokens[1..] {
        let dot = token.symbol(".");
        if !dot && (!after_dot || token.kind == TokenKind::Symbol) {
            break;
        }
        after_dot = dot;
        parts.push(token.text);
    }
    parts
}

/// Server, database, schema and name.
type Table<'a> = [Option<&'a str>; 4];

fn table_of(row: &[Option<String>]) -> Table<'_> {
    [SERVER, DATABASE, SCHEMA, TABLE].map(|at| cell(row, at))
}

fn visible(described: &ResultSet) -> impl Iterator<Item = &[Option<String>]> {
    let rows = described.rows.iter().map(Vec::as_slice);
    rows.filter(|row| !flag(row, HIDDEN))
}

/// The table, by database, schema and name, whose rows the result shows.
fn table(described: &ResultSet) -> Result<[&str; 3], NotEditable> {
    let failed = |row: &Vec<Option<String>>| cell(row, ERROR).is_some();
    if described.rows.is_empty() || described.rows.iter().any(failed) {
        return Err(NotEditable::Unknown);
    }
    let from_tables = || visible(described).filter(|row| cell(row, TABLE).is_some());
    // The server says 0 of what can't be written and `NULL` when it can't tell.
    let mut tables: HashSet<_> = from_tables()
        .filter(|row| cell(row, UPDATEABLE) != Some("0"))
        .map(table_of)
        .collect();
    if tables.is_empty() {
        tables = from_tables().map(table_of).collect();
    }
    let mut tables = tables.into_iter();
    let table = match (tables.next(), tables.next()) {
        (Some(table), None) => table,
        (None, _) => return Err(NotEditable::Computed),
        _ => return Err(NotEditable::SeveralTables),
    };
    match table {
        [Some(_), ..] => Err(NotEditable::LinkedServer),
        _ if !described.rows.iter().all(|row| flag(row, ONLY_TABLES)) => {
            Err(NotEditable::NotATable)
        }
        [None, Some(database), Some(schema), Some(name)] => Ok([database, schema, name]),
        _ => Err(NotEditable::Unknown),
    }
}

/// Asks for the primary key of the table [`describe_query`]'s answer is about,
/// and then for its other columns that someone can write: not the calculated
/// ones nor `rowversion` (189). Apart because it is in that table's database,
/// which only the answer names.
pub fn key_query(described: &ResultSet) -> Result<String, NotEditable> {
    let [database, schema, table] = table(described)?;
    let sys = format!("{}.sys", ident(database));
    Ok(format!(
        "SELECT o.type, CASE WHEN x.key_ordinal > 0 THEN c.name END AS key_name,
    CASE WHEN x.key_ordinal IS NULL AND c.is_computed = 0 AND c.system_type_id <> 189
        THEN c.name END AS other_name
FROM {sys}.objects AS o
JOIN {sys}.schemas AS s ON s.schema_id = o.schema_id
LEFT JOIN {sys}.columns AS c ON c.object_id = o.object_id
LEFT JOIN {sys}.indexes AS i ON i.object_id = o.object_id AND i.is_primary_key = 1
LEFT JOIN {sys}.index_columns AS x ON x.object_id = i.object_id
    AND x.index_id = i.index_id AND x.column_id = c.column_id AND x.key_ordinal > 0
WHERE s.name = {} AND o.name = {}
ORDER BY CASE WHEN x.key_ordinal > 0 THEN 0 ELSE 1 END, x.key_ordinal, c.column_id;",
        literal(schema),
        literal(table)
    ))
}

impl Editable {
    /// From the answers to [`describe_query`] and [`key_query`].
    pub fn parse(described: &ResultSet, key: &ResultSet) -> Result<Self, NotEditable> {
        let [database, schema, name] = table(described)?;
        let own = [None, Some(database), Some(schema), Some(name)];
        let mut given = HashSet::new();
        let columns: Vec<_> = visible(described)
            .map(|row| {
                let text = |at| cell(row, at).unwrap_or_default().to_owned();
                let computed = flag(row, COMPUTED);
                let version = matches!(&*text(KIND), "timestamp" | "rowversion");
                let fixed = computed || version || flag(row, IDENTITY);
                // What isn't written for no reason of its own is an expression.
                let source = cell(row, COLUMN)
                    .filter(|_| table_of(row) == own)
                    .filter(|_| fixed || cell(row, UPDATEABLE) != Some("0"));
                let kind = Kind::parse(&text(KIND));
                Column {
                    name: text(NAME),
                    source: source.map(str::to_owned),
                    declared: text(KIND),
                    nullable: flag(row, NULLABLE),
                    // The same column shown twice takes one value, in the first.
                    editable: source.is_some_and(|source| given.insert(source))
                        && !fixed
                        && !matches!(kind, Kind::Binary | Kind::Other),
                    computed,
                    kind,
                    collation: text(COLLATION),
                }
            })
            .collect();

        match key.rows.first() {
            None => return Err(NotEditable::Unknown),
            Some(row) if cell(row, 0).map(str::trim) != Some("U") => {
                return Err(NotEditable::NotATable);
            }
            Some(row) if cell(row, 1).is_none() => return Err(NotEditable::NoPrimaryKey),
            Some(_) => {}
        }
        let (mut places, mut missing) = (Vec::new(), Vec::new());
        for name in key.rows.iter().filter_map(|row| cell(row, 1)) {
            let mut sources = columns.iter().map(|column| column.source.as_deref());
            match sources.position(|source| source == Some(name)) {
                Some(place) => places.push(place),
                None => missing.push(name.to_owned()),
            }
        }
        if !missing.is_empty() {
            return Err(NotEditable::KeyNotShown(missing));
        }
        let inexact =
            |at: &&usize| matches!(columns[**at].kind, Kind::Float | Kind::Real | Kind::Other);
        if let Some(at) = places.iter().find(inexact) {
            return Err(NotEditable::KeyNotExact(columns[*at].name.clone()));
        }
        let version = |column: &Column| {
            column.source.is_some() && matches!(&*column.declared, "timestamp" | "rowversion")
        };
        let unseen = if columns.iter().any(version) {
            Vec::new()
        } else {
            let seen: HashSet<_> = columns.iter().filter_map(|c| c.source.as_deref()).collect();
            let others = key.rows.iter().filter_map(|row| cell(row, 2));
            let unseen = others.filter(|name| !seen.contains(name));
            unseen.map(str::to_owned).collect()
        };
        Ok(Self {
            database: database.to_owned(),
            schema: schema.to_owned(),
            table: name.to_owned(),
            columns,
            key: places,
            unseen,
        })
    }

    fn title(&self) -> String {
        format!(
            "{}.{}",
            ident(&self.database),
            qualified(&self.schema, &self.table)
        )
    }
}

impl Changes {
    /// Give a cell a value, `None` for `NULL`. One of the result's own that
    /// goes back to what it was is no longer a change.
    pub fn set(&mut self, original: &ResultSet, row: Row, column: usize, value: Option<String>) {
        let was = match row {
            Row::Shown(at) => original.rows.get(at).and_then(|row| row.get(column)),
            // Undone.
            Row::Added(_) if !self.cells.contains_key(&row) => return,
            Row::Added(_) => None,
        };
        if was == Some(&value) {
            self.undo_cell(row, column);
        } else {
            self.cells.entry(row).or_default().insert(column, value);
        }
    }

    /// In an added row, back to the column's default.
    pub fn undo_cell(&mut self, row: Row, column: usize) {
        if let Some(cells) = self.cells.get_mut(&row) {
            cells.remove(&column);
            if cells.is_empty() && matches!(row, Row::Shown(_)) {
                self.cells.remove(&row);
            }
        }
    }

    /// The row as it was, deleted or changed; an added one goes away.
    pub fn undo_row(&mut self, row: Row) {
        self.cells.remove(&row);
        if let Row::Shown(at) = row {
            self.deleted.remove(&at);
        }
    }

    /// Its changed cells are forgotten.
    pub fn delete(&mut self, row: Row) {
        self.cells.remove(&row);
        if let Row::Shown(at) = row {
            self.deleted.insert(at);
        }
    }

    pub fn add(&mut self) -> Row {
        let row = Row::Added(self.next);
        self.next += 1;
        self.cells.insert(row, Cells::new());
        row
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.deleted.is_empty()
    }

    pub fn counts(&self) -> Counts {
        let shown = |row: &&Row| matches!(row, Row::Shown(at) if !self.deleted.contains(at));
        Counts {
            changed: self.cells.keys().filter(shown).count(),
            deleted: self.deleted.len(),
            added: self.added().count(),
        }
    }

    /// The value given to a cell (`Some(None)` is `NULL`), and `None` if it
    /// wasn't given one.
    pub fn value(&self, row: Row, column: usize) -> Option<Option<&str>> {
        Some(self.cells.get(&row)?.get(&column)?.as_deref())
    }

    pub fn is_deleted(&self, row: Row) -> bool {
        matches!(row, Row::Shown(at) if self.deleted.contains(&at))
    }

    /// In the order they were added.
    pub fn added(&self) -> impl Iterator<Item = Row> {
        let rows = self.cells.keys().copied();
        rows.filter(|row| matches!(row, Row::Added(_)))
    }
}

/// How a script that is all or nothing starts: it refuses a session with a
/// transaction open, because stopping halfway would undo that one too.
pub(super) const BEGIN: &str = "IF @@TRANCOUNT > 0 OR (@@OPTIONS & 2) <> 0
BEGIN
    -- Stopping halfway would undo that transaction too.
    RAISERROR(N'Nothing was written: this session has a transaction open, \
         or IMPLICIT_TRANSACTIONS on.', 16, 1);
    RETURN;
END;
SET XACT_ABORT ON;
BEGIN TRANSACTION;
";

/// What the script says once everything is written. Without it, nothing was;
/// with it, an error it also gave (a trigger's `RAISERROR`, which doesn't stop
/// anything) undid nothing.
pub const WRITTEN: &str = "All of it was written.";

/// What writes the changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub sql: String,
    /// The columns, with their types, that nobody changed here and where
    /// someone else's change would go unnoticed.
    pub unchecked: Vec<String>,
    /// The table's columns that weren't in the result, for the same reason:
    /// the rows that this changes or deletes may have other values there.
    pub unseen: Vec<String>,
}

/// How many of [`Script::unseen`] are named; the rest are counted.
pub const NAMED: usize = 5;

/// The whole script, to read and then run: all of the changes or none.
///
/// - A session with a transaction open is refused before touching anything.
///   Stopping halfway has to roll back, and that would take the person's own
///   work too, as it would with a savepoint: an error under `XACT_ABORT` ends
///   the whole transaction. `RAISERROR` and `RETURN` there, because `THROW`
///   would roll it back if the session already had `XACT_ABORT` on.
/// - Each statement finds its row by the primary key and by what was read of
///   all of its columns that someone writes, changed here or not. A column that
///   is changed here is always compared, or there is no script. The others
///   whose text can't be compared (`xml`, `sql_variant`, CLR types, a text that
///   didn't come whole) aren't, and [`Script::unchecked`] names them, as
///   [`Script::unseen`] does with the ones that weren't in the result.
/// - `@@ROWCOUNT` is the statement's own even if the table has triggers: what
///   they run counts in their scope. A trigger may still send row counts and
///   results of its own, or an error that stops nothing: only [`WRITTEN`]
///   tells how it ended.
/// - It leaves `XACT_ABORT` on in its session: better one that isn't an open
///   query's.
pub fn script(
    editable: &Editable,
    original: &ResultSet,
    changes: &Changes,
) -> Result<Script, Problem> {
    if changes.is_empty() {
        return Err(Problem::NoChanges);
    }
    let names = editable.columns.iter().map(|column| &column.name);
    if !names.eq(&original.columns) {
        return Err(Problem::OtherResult);
    }
    let mut writer = Writer {
        editable,
        original,
        seen: HashSet::new(),
        unchecked: BTreeSet::new(),
        statements: String::new(),
    };
    // Deleted first: a row can take the key of one that goes.
    for at in &changes.deleted {
        writer.delete(*at)?;
    }
    let mut new = 0;
    for (row, cells) in &changes.cells {
        match row {
            Row::Shown(at) if changes.deleted.contains(at) => {}
            Row::Shown(at) => writer.update(*at, cells)?,
            Row::Added(_) => {
                new += 1;
                writer.insert(*row, new, cells)?;
            }
        }
    }

    let counts = changes.counts();
    let mut script = format!(
        "-- {}: {} changed, {} deleted, {} added. All of it or nothing.\n",
        one_line(&editable.title()),
        counts.changed,
        counts.deleted,
        counts.added
    );
    let unchecked = writer.unchecked.iter().map(|at| {
        let column = &editable.columns[*at];
        one_line(&format!("{} ({})", column.quoted(), column.declared))
    });
    let unchecked: Vec<_> = unchecked.collect();
    if !unchecked.is_empty() {
        script.push_str(&format!(
            "-- Not checked for changes someone else made: {}.\n",
            unchecked.join(", ")
        ));
    }
    let unseen: Vec<_> = match counts.changed + counts.deleted {
        0 => Vec::new(),
        _ => {
            let names = editable.unseen.iter();
            names.map(|name| one_line(&ident(name))).collect()
        }
    };
    if !unseen.is_empty() {
        let more = match unseen.len().saturating_sub(NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        script.push_str(&format!(
            "-- Not in the result, so not checked for changes someone else made: {}{more}.\n",
            unseen[..unseen.len().min(NAMED)].join(", ")
        ));
    }
    script.push_str(BEGIN);
    script.push_str(&writer.statements);
    script.push_str(&format!(
        "\nCOMMIT TRANSACTION;\nPRINT {};",
        literal(WRITTEN)
    ));
    Ok(Script {
        sql: script,
        unchecked,
        unseen,
    })
}

struct Writer<'a> {
    editable: &'a Editable,
    original: &'a ResultSet,
    /// The keys already written.
    seen: HashSet<Vec<&'a str>>,
    /// Columns that couldn't be compared with what was read.
    unchecked: BTreeSet<usize>,
    statements: String,
}

/// The row a statement is for.
struct Target<'a> {
    values: &'a [Option<String>],
    /// Its key, as an error names it.
    name: String,
    conditions: Vec<String>,
}

impl<'a> Writer<'a> {
    fn target(&mut self, at: usize) -> Result<Target<'a>, Problem> {
        let row = Row::Shown(at);
        let columns = &self.editable.columns;
        let values = self.original.rows.get(at).ok_or(Problem::OtherResult)?;
        if values.len() != columns.len() {
            return Err(Problem::OtherResult);
        }
        let (mut key, mut name, mut conditions) = (Vec::new(), Vec::new(), Vec::new());
        for &column in &self.editable.key {
            let text = values[column].as_deref().ok_or(Problem::NoRow(row))?;
            let condition = columns[column].finds(text);
            conditions.push(condition.ok_or(Problem::Unreadable { row, column })?);
            name.push(format!("{} = {}", columns[column].quoted(), short(text)));
            key.push(text);
        }
        if !self.seen.insert(key) {
            return Err(Problem::Repeated(row));
        }
        Ok(Target {
            values,
            name: name.join(", "),
            conditions,
        })
    }

    /// The conditions for the row to still be what was read. `cells` are the
    /// ones it is changing.
    fn is_as_read(
        &mut self,
        at: usize,
        target: &mut Target,
        cells: Option<&Cells>,
    ) -> Result<(), Problem> {
        for (column, value) in target.values.iter().enumerate() {
            let shown = &self.editable.columns[column];
            let changed = cells.is_some_and(|cells| cells.contains_key(&column));
            // A calculated one can change alone. The key already is there, but
            // for what its index doesn't tell apart: a case, an offset.
            let alike = matches!(shown.kind, Kind::Text { .. } | Kind::DateTimeOffset(_));
            let known = shown.computed || self.editable.key.contains(&column) && !alike;
            if !changed && (shown.source.is_none() || known) {
                continue;
            }
            match shown.holds(value.as_deref()) {
                // The same column shown twice, or its key.
                Some(condition) if target.conditions.contains(&condition) => {}
                Some(condition) => target.conditions.push(condition),
                None if changed => {
                    let row = Row::Shown(at);
                    return Err(Problem::Unreadable { row, column });
                }
                None => {
                    self.unchecked.insert(column);
                }
            }
        }
        Ok(())
    }

    fn delete(&mut self, at: usize) -> Result<(), Problem> {
        let mut target = self.target(at)?;
        self.is_as_read(at, &mut target, None)?;
        self.change(&format!("DELETE FROM {}", self.editable.title()), &target);
        Ok(())
    }

    fn update(&mut self, at: usize, cells: &Cells) -> Result<(), Problem> {
        let mut target = self.target(at)?;
        let mut set = Vec::new();
        for (&column, value) in cells {
            let written = self.value(Row::Shown(at), column, value.as_deref(), &target.name)?;
            let changed = &self.editable.columns[column];
            set.push(format!("{} = {written}", changed.quoted()));
        }
        self.is_as_read(at, &mut target, Some(cells))?;
        let sql = format!(
            "UPDATE {}\nSET {}",
            self.editable.title(),
            set.join(",\n    ")
        );
        self.change(&sql, &target);
        Ok(())
    }

    fn change(&mut self, sql: &str, target: &Target) {
        self.statement(
            &format!("{sql}\nWHERE {}", target.conditions.join("\n    AND ")),
            &format!(
                "{}: someone else changed or deleted this row after it was read.",
                target.name
            ),
        );
    }

    fn insert(&mut self, row: Row, number: usize, cells: &Cells) -> Result<(), Problem> {
        let title = format!("New row {number}");
        let (mut names, mut values) = (Vec::new(), Vec::new());
        for (&column, value) in cells {
            values.push(self.value(row, column, value.as_deref(), &title)?);
            names.push(self.editable.columns[column].quoted());
        }
        let into = format!("INSERT INTO {}", self.editable.title());
        let sql = if names.is_empty() {
            format!("{into}\nDEFAULT VALUES")
        } else {
            format!(
                "{into} ({})\nVALUES ({})",
                names.join(", "),
                values.join(", ")
            )
        };
        self.statement(&sql, &format!("{title} was not added."));
        Ok(())
    }

    /// `value` written for `column`. A `varchar` turns what its code page lacks
    /// into `?` without a word, so the script checks a text that may have some.
    fn value(
        &mut self,
        row: Row,
        column: usize,
        value: Option<&str>,
        row_name: &str,
    ) -> Result<String, Problem> {
        let to = self
            .editable
            .columns
            .get(column)
            .ok_or(Problem::OtherResult)?;
        if !to.editable {
            return Err(Problem::ReadOnly { row, column });
        }
        let misfit = |misfit| Problem::Value {
            row,
            column,
            misfit,
        };
        let Some(value) = value else {
            return if to.nullable {
                Ok("NULL".into())
            } else {
                Err(misfit(Misfit::Null))
            };
        };
        let written = to.kind.write(value).map_err(misfit)?;
        if matches!(to.kind, Kind::Text { unicode: false, .. }) && !value.is_ascii() {
            let kept = format!("CONVERT(nvarchar(max), {})", to.in_code_page(value));
            let failed = throw(&format!(
                "{row_name}: {} is {}, which can't hold that text whole.",
                one_line(&to.quoted()),
                to.declared
            ));
            self.statements.push_str(&format!(
                "\nIF CONVERT(varbinary(max), {kept})
    <> CONVERT(varbinary(max), {written})
    {failed}"
            ));
        }
        Ok(written)
    }

    fn statement(&mut self, sql: &str, failed: &str) {
        let failed = throw(failed);
        self.statements
            .push_str(&format!("\n{sql};\nIF @@ROWCOUNT <> 1\n    {failed}"));
    }
}

/// Ends the batch and, with `XACT_ABORT`, undoes the transaction.
pub(super) fn throw(message: &str) -> String {
    // A lone % would start a mark, as in RAISERROR.
    let message = format!("{message} Nothing was written.").replace('%', "%%");
    format!("THROW 50000, {}, 1;\n", literal(&message))
}

/// `text` as an error quotes it, which has room for 2,048 characters.
fn short(text: &str) -> String {
    const MOST: usize = 60;
    let mut short: String = one_line(text).chars().take(MOST).collect();
    if text.chars().count() > MOST {
        short.push('…');
    }
    short
}

impl Column {
    fn quoted(&self) -> String {
        ident(self.source.as_deref().unwrap_or_default())
    }

    /// The condition for the key's column to be `text`, as its index compares.
    fn finds(&self, text: &str) -> Option<String> {
        if damaged(text) {
            return None;
        }
        let value = match self.kind {
            Kind::Binary => hexadecimal(text).map(|_| text.to_owned())?,
            // As `nvarchar` it would compare by other rules, and read it all.
            Kind::Text { unicode: false, .. } => self.in_code_page(text),
            kind => kind.write(text).ok()?,
        };
        Some(format!("{} = {value}", self.quoted()))
    }

    /// The condition for the column to still be what was read; `None` when its
    /// text can't tell.
    fn holds(&self, value: Option<&str>) -> Option<String> {
        let column = self.quoted();
        let Some(text) = value else {
            return Some(format!("{column} IS NULL"));
        };
        if damaged(text) {
            return None;
        }
        // The server ignores the zeros one has past the other.
        let bytes = |length: usize| {
            format!(
                "CONVERT(varbinary(max), {column}) = {text}\n    AND DATALENGTH({column}) = {length}"
            )
        };
        // Byte by byte: case, accents and trailing spaces count, whatever the
        // column's collation.
        let units = || {
            format!(
                "CONVERT(varbinary(max), CONVERT(nvarchar(max), {column})) \
                 = CONVERT(varbinary(max), {})",
                text_literal(text)
            )
        };
        Some(match self.kind {
            // By their bytes: how the server reads a number's digits, and
            // which ones it would show, don't matter. The text is the shortest
            // that reads back the same here.
            Kind::Float => {
                let number: f64 = float(text).ok()?;
                format!(
                    "CONVERT(varbinary(8), {column}) = 0x{:016X}",
                    number.to_bits()
                )
            }
            Kind::Real => {
                let number: f32 = float(text).ok()?;
                format!(
                    "CONVERT(varbinary(4), {column}) = 0x{:08X}",
                    number.to_bits()
                )
            }
            Kind::Binary => bytes(hexadecimal(text)?),
            Kind::Other => match &*self.declared {
                "timestamp" | "rowversion" | "image" => bytes(hexadecimal(text)?),
                "text" | "ntext" => units(),
                _ => return None,
            },
            Kind::Text { .. } => units(),
            // Two are equal at the same instant, whatever their offset.
            Kind::DateTimeOffset(_) => {
                let written = self.kind.write(text).ok()?;
                let (_, minutes) = offset(text).ok()?;
                format!("{column} = {written}\n    AND DATEPART(TZOFFSET, {column}) = {minutes}")
            }
            kind => format!("{column} = {}", kind.write(text).ok()?),
        })
    }

    /// `text` in the column's `varchar` and code page.
    fn in_code_page(&self, text: &str) -> String {
        let limit = match self.kind {
            Kind::Text {
                limit: Some(limit), ..
            } => limit.to_string(),
            _ => "max".into(),
        };
        // A bare word: there is no way to quote it.
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let known = !self.collation.is_empty() && self.collation.chars().all(word);
        let collate = if known && !text.is_ascii() {
            format!(" COLLATE {}", self.collation)
        } else {
            String::new()
        };
        format!("CONVERT(varchar({limit}), {}{collate})", text_literal(text))
    }
}

/// Whether the text isn't all that the column has: the driver writes `U+FFFD`
/// for what isn't valid UTF-16. Nor can a script carry a `NUL`.
fn damaged(text: &str) -> bool {
    text.contains(['\u{fffd}', '\0'])
}

/// How many bytes a `0x…` has.
fn hexadecimal(text: &str) -> Option<usize> {
    let digits = text.strip_prefix("0x")?;
    let whole = digits.len() % 2 == 0 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    whole.then_some(digits.len() / 2)
}

/// The server drops a `\` before a line break inside a literal, and the break
/// with it, so the two go in separate ones.
fn text_literal(text: &str) -> String {
    let mut parts = Vec::new();
    let mut from = 0;
    for (at, _) in text.match_indices('\\') {
        if text[at + 1..].starts_with(['\r', '\n']) {
            parts.push(literal(&text[from..=at]));
            from = at + 1;
        }
    }
    let last = literal(&text[from..]);
    if parts.is_empty() {
        return last;
    }
    // Joined, they would be cut at 4,000 characters if none was a `max`.
    parts[0] = format!("CONVERT(nvarchar(max), {})", parts[0]);
    parts.push(last);
    format!("({})", parts.join(" + "))
}

impl Kind {
    pub(super) fn parse(declared: &str) -> Self {
        let (name, arguments) = declared.split_once('(').unwrap_or((declared, ""));
        let mut numbers = arguments.trim_end_matches(')').split(',');
        let mut number = || numbers.next().and_then(|n| n.trim().parse::<usize>().ok());
        let integer = |min, max| Self::Integer { min, max };
        match name {
            "bit" => Self::Bit,
            "tinyint" => integer(0, 255),
            "smallint" => integer(i16::MIN.into(), i16::MAX.into()),
            "int" => integer(i32::MIN.into(), i32::MAX.into()),
            "bigint" => integer(i64::MIN, i64::MAX),
            "decimal" | "numeric" => match (number(), number()) {
                (Some(precision), Some(scale)) if scale <= precision => {
                    Self::Decimal(precision, scale)
                }
                _ => Self::Other,
            },
            "money" => Self::Money(i64::MAX),
            "smallmoney" => Self::Money(i32::MAX.into()),
            "float" => Self::Float,
            "real" => Self::Real,
            "date" => Self::Date,
            "time" => Self::Time(number().unwrap_or(7)),
            "datetime2" => Self::DateTime2(number().unwrap_or(7)),
            "datetimeoffset" => Self::DateTimeOffset(number().unwrap_or(7)),
            "datetime" => Self::DateTime,
            "smalldatetime" => Self::SmallDateTime,
            "uniqueidentifier" => Self::Guid,
            "char" | "varchar" | "nchar" | "nvarchar" => Self::Text {
                unicode: name.starts_with('n'),
                limit: number(),
            },
            "binary" | "varbinary" => Self::Binary,
            _ => Self::Other,
        }
    }

    /// `value` as this type's literal.
    pub(super) fn write(self, value: &str) -> Result<String, Misfit> {
        const ANY_DAY: RangeInclusive<i64> = i64::MIN..=i64::MAX;
        if let Self::Text { unicode, limit } = self {
            // In a `varchar` a character takes a byte or more: the script
            // checks the ones that aren't ASCII.
            let length = if unicode {
                value.encode_utf16().count()
            } else {
                value.chars().count()
            };
            return match limit {
                Some(limit) if length > limit => Err(Misfit::TooLong(limit)),
                _ if value.contains('\0') => Err(Misfit::Character),
                _ => Ok(text_literal(value)),
            };
        }
        let value = value.trim();
        match self {
            Self::Bit => match value.to_ascii_lowercase().as_str() {
                "1" | "true" => Ok("1".into()),
                "0" | "false" => Ok("0".into()),
                _ => Err(Misfit::Format),
            },
            Self::Integer { min, max } => {
                if value.contains('.') {
                    return Err(Misfit::Format);
                }
                decimal(value, 38, 0)?;
                match value.parse::<i64>() {
                    Ok(number) if (min..=max).contains(&number) => Ok(number.to_string()),
                    _ => Err(Misfit::Range),
                }
            }
            Self::Decimal(precision, scale) => decimal(value, precision, scale),
            Self::Money(max) => {
                let text = decimal(value, 19, 4)?;
                let (whole, decimals) = text.split_once('.').unwrap_or((&text, ""));
                match format!("{whole}{decimals:0<4}").parse::<i64>() {
                    Ok(units) if (-max - 1..=max).contains(&units) => Ok(text),
                    _ => Err(Misfit::Range),
                }
            }
            Self::Float => {
                let number: f64 = float(value)?;
                let whole = number.is_normal() || (number == 0.0 && zero(value));
                keeps(value, whole.then(|| format!("{number:E}")))
            }
            Self::Real => {
                let number: f32 = float(value)?;
                let whole = number.is_normal() || (number == 0.0 && zero(value));
                keeps(value, whole.then(|| format!("{number:E}")))
            }
            Self::Date => Ok(literal(&date(value, ANY_DAY)?.replace('-', ""))),
            Self::Time(scale) => Ok(literal(&time(value, scale)?)),
            Self::DateTime2(scale) => Ok(literal(&moment(value, scale, ANY_DAY)?)),
            Self::DateTime => {
                let days = days_from_civil(1753, 1, 1)..=i64::MAX;
                let moment = moment(value, 3, days)?;
                // It keeps thirds of a hundredth of a second, and would round
                // the rest.
                let whole = moment.ends_with(['0', '3', '7']);
                whole.then(|| literal(&moment)).ok_or(Misfit::Decimals)
            }
            Self::SmallDateTime => {
                let days = days_from_civil(1900, 1, 1)..=days_from_civil(2079, 6, 6);
                let moment = moment(value, 0, days)?;
                // Its seconds would be rounded.
                let whole = moment.ends_with(":00");
                whole.then(|| literal(&moment)).ok_or(Misfit::Decimals)
            }
            Self::DateTimeOffset(scale) => {
                let (local, minutes) = offset(value)?;
                let moment = moment(local, scale, ANY_DAY)?;
                let sign = if minutes < 0 { '-' } else { '+' };
                let (hours, minutes) = (minutes.abs() / 60, minutes.abs() % 60);
                Ok(literal(&format!("{moment}{sign}{hours:02}:{minutes:02}")))
            }
            Self::Guid => {
                // As other programs copy it.
                let bare = value.strip_prefix('{').and_then(|v| v.strip_suffix('}'));
                let value = bare.unwrap_or(value);
                let fits = |(at, b): (usize, u8)| match at {
                    8 | 13 | 18 | 23 => b == b'-',
                    _ => b.is_ascii_hexdigit(),
                };
                let whole = value.len() == 36 && value.bytes().enumerate().all(fits);
                whole.then(|| literal(value)).ok_or(Misfit::Format)
            }
            Self::Text { .. } | Self::Binary | Self::Other => Err(Misfit::Format),
        }
    }
}

/// A number written with digits and a point, as a literal of this precision.
fn decimal(value: &str, precision: usize, scale: usize) -> Result<String, Misfit> {
    let (sign, digits) = match value.strip_prefix('-') {
        Some(digits) => ("-", digits),
        None => ("", value.strip_prefix('+').unwrap_or(value)),
    };
    let (whole, decimals) = digits.split_once('.').unwrap_or((digits, ""));
    let numeric = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    if whole.len() + decimals.len() == 0 || !numeric(whole) || !numeric(decimals) {
        return Err(Misfit::Format);
    }
    let whole = whole.trim_start_matches('0');
    if whole.len() > precision - scale {
        return Err(Misfit::Range);
    }
    let decimals = kept(decimals, scale)?;
    let whole = if whole.is_empty() { "0" } else { whole };
    let point = if decimals.is_empty() { "" } else { "." };
    Ok(format!("{sign}{whole}{point}{decimals}"))
}

/// The decimals a column of this `scale` keeps; the others have to be zeros.
fn kept(decimals: &str, scale: usize) -> Result<&str, Misfit> {
    let (kept, lost) = decimals.split_at(decimals.len().min(scale));
    if lost.bytes().all(|b| b == b'0') {
        Ok(kept)
    } else {
        Err(Misfit::Decimals)
    }
}

fn float<T: std::str::FromStr>(value: &str) -> Result<T, Misfit> {
    // Rust also reads `inf` and `nan`.
    let numeric = |b: u8| b.is_ascii_digit() || b"+-.eE".contains(&b);
    if !value.bytes().all(numeric) {
        return Err(Misfit::Format);
    }
    value.parse().map_err(|_| Misfit::Format)
}

/// What a `float` keeps of `value`, if it is every digit: it takes any number
/// and rounds the ones it has no room for.
fn keeps(value: &str, kept: Option<String>) -> Result<String, Misfit> {
    let kept = kept.ok_or(Misfit::Range)?;
    if significant(&kept) == significant(value) {
        Ok(kept)
    } else {
        Err(Misfit::Decimals)
    }
}

/// A number's digits, without its sign, its point, its exponent and the zeros
/// at both ends.
fn significant(number: &str) -> String {
    let mantissa = number.split(['e', 'E']).next().unwrap_or_default();
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    digits.trim_matches('0').to_owned()
}

/// Whether a number that reads as 0 is one, and not just too small.
fn zero(value: &str) -> bool {
    let digits = value.split(['e', 'E']).next().unwrap_or_default();
    !digits.contains(|c: char| matches!(c, '1'..='9'))
}

/// Numbers of two digits (four for a year), with `separator` between them.
fn numbers<const N: usize>(text: &str, separator: char) -> Option<[i64; N]> {
    let mut parts = text.split(separator);
    let mut found = [0; N];
    for (at, number) in found.iter_mut().enumerate() {
        let part = parts.next()?;
        let width = if separator == '-' && at == 0 { 4 } else { 2 };
        if part.len() != width || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(found)
}

/// `yyyy-mm-dd`: any other order depends on who reads it.
fn date(text: &str, days: RangeInclusive<i64>) -> Result<&str, Misfit> {
    let [year, month, day] = numbers(text, '-').ok_or(Misfit::Format)?;
    let at = days_from_civil(year, month, day);
    let (y, m, d) = civil_from_days(at);
    let exists = year > 0 && (y, i64::from(m), i64::from(d)) == (year, month, day);
    if exists && days.contains(&at) {
        Ok(text)
    } else {
        Err(Misfit::Range)
    }
}

/// `hh:mm[:ss[.fff]]`, with exactly `scale` decimals.
fn time(text: &str, scale: usize) -> Result<String, Misfit> {
    let (clock, decimals) = text.split_once('.').unwrap_or((text, "0"));
    let [hour, minute, second] = numbers(clock, ':')
        .or_else(|| {
            let [hour, minute] = numbers(text, ':')?;
            Some([hour, minute, 0])
        })
        .ok_or(Misfit::Format)?;
    if decimals.is_empty() || !decimals.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Misfit::Format);
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(Misfit::Range);
    }
    let decimals = kept(decimals, scale)?;
    let point = if scale > 0 { "." } else { "" };
    Ok(format!(
        "{hour:02}:{minute:02}:{second:02}{point}{decimals:0<scale$}"
    ))
}

/// A date, and a time if there is one, joined by a `T`: with a space, a
/// `datetime` would be read in the order of the login's language.
fn moment(text: &str, scale: usize, days: RangeInclusive<i64>) -> Result<String, Misfit> {
    let (day, clock) = text.split_once([' ', 'T']).unwrap_or((text, "00:00"));
    Ok(format!(
        "{}T{}",
        date(day, days)?,
        time(clock.trim(), scale)?
    ))
}

/// A `datetimeoffset` without its offset, and that in minutes.
fn offset(text: &str) -> Result<(&str, i64), Misfit> {
    if let Some(local) = text.strip_suffix(['Z', 'z']) {
        return Ok((local.trim_end(), 0));
    }
    // The hyphens before it are the date's.
    let start = text.find(':').ok_or(Misfit::Format)?;
    let at = text[start..].find(['+', '-']).ok_or(Misfit::Format)? + start;
    let [hours, minutes] = numbers(&text[at + 1..], ':').ok_or(Misfit::Format)?;
    let total = hours * 60 + minutes;
    if minutes > 59 || total > 14 * 60 {
        return Err(Misfit::Range);
    }
    let sign = if text[at..].starts_with('-') { -1 } else { 1 };
    Ok((text[..at].trim_end(), sign * total))
}

#[cfg(test)]
mod tests {
    use super::super::guard::findings;
    use super::*;

    fn script(
        editable: &Editable,
        original: &ResultSet,
        changes: &Changes,
    ) -> Result<String, Problem> {
        super::script(editable, original, changes).map(|script| script.sql)
    }

    type Cell = Option<String>;

    /// A row of `describe_query`'s answer: a column of `[Sa]]les].[dbo].[It's]`.
    fn column(name: &str, declared: &str, change: &[(usize, Option<&str>)]) -> Vec<Cell> {
        let mut row = vec![Some("0".to_owned()); 17];
        for (at, value) in [
            (NAME, Some(name)),
            (KIND, Some(declared)),
            (COLLATION, None),
            (UPDATEABLE, Some("1")),
            (SERVER, None),
            (DATABASE, Some("Sa]les")),
            (12, Some("dbo")),
            (TABLE, Some("It's")),
            (COLUMN, Some(name)),
            (ERROR, None),
            (ONLY_TABLES, Some("1")),
        ]
        .iter()
        .chain(change)
        {
            row[*at] = value.map(str::to_owned);
        }
        row
    }

    fn set(rows: Vec<Vec<Cell>>) -> ResultSet {
        let mut set = ResultSet::new(Vec::new());
        rows.into_iter().for_each(|row| set.push(row));
        set
    }

    fn key(names: &[&str]) -> ResultSet {
        let row = |name: &&str| vec![Some("U ".to_owned()), Some(name.to_string())];
        set(names.iter().map(row).collect())
    }

    const NULLS: (usize, Option<&str>) = (NULLABLE, Some("1"));

    fn result(names: &[&str], rows: &[&[Option<&str>]]) -> ResultSet {
        let mut set = ResultSet::new(names.iter().map(|name| name.to_string()).collect());
        for row in rows {
            set.push(row.iter().map(|value| value.map(str::to_owned)).collect());
        }
        set
    }

    /// `Id int` as the key, and one more column.
    fn pair(declared: &str, change: &[(usize, Option<&str>)]) -> Editable {
        let columns = vec![column("Id", "int", &[]), column("v", declared, change)];
        Editable::parse(&set(columns), &key(&["Id"])).unwrap()
    }

    /// The `SET` and the `WHERE` of changing `v` from one value to another.
    fn change(
        editable: &Editable,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<(String, String), Problem> {
        let original = result(&["Id", "v"], &[&[Some("1"), from]]);
        let mut changes = Changes::default();
        changes.set(&original, Row::Shown(0), 1, to.map(str::to_owned));
        let script = script(editable, &original, &changes)?;
        let after = |word: &str| {
            let at = script.find(word).unwrap() + word.len();
            let rest = &script[at..];
            rest[..rest.find(";\nIF @@ROWCOUNT").unwrap()].to_owned()
        };
        let (written, _) = after("SET [v] = ")
            .rsplit_once("\nWHERE")
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .unwrap();
        Ok((written, after("WHERE [Id] = 1")))
    }

    fn written(declared: &str, value: &str) -> Result<String, Misfit> {
        match change(&pair(declared, &[NULLS]), None, Some(value)) {
            Ok((written, _)) => Ok(written),
            Err(Problem::Value {
                row: Row::Shown(0),
                column: 1,
                misfit,
            }) => Err(misfit),
            Err(other) => panic!("{other:?}"),
        }
    }

    #[test]
    fn one_select_of_tables_is_described_by_the_server() {
        assert_eq!(
            describe_query("SELECT t.*, 'it''s' AS x\nFROM dbo.[a]]b] AS t\n;\nGO\n").unwrap(),
            "SELECT d.column_ordinal, d.is_hidden, d.name, d.system_type_name, d.collation_name,
    d.is_nullable, d.is_identity_column, d.is_computed_column, d.is_updateable,
    d.is_part_of_unique_key, d.source_server, d.source_database, d.source_schema,
    d.source_table, d.source_column, d.error_number,
    CASE WHEN OBJECT_ID(N'dbo.[a]]b]', N'U') IS NOT NULL THEN 1 ELSE 0 END AS only_tables
FROM sys.dm_exec_describe_first_result_set(N'SELECT t.*, ''it''''s'' AS x
FROM dbo.[a]]b] AS t
;
', NULL, 1) AS d
ORDER BY d.column_ordinal;"
        );
        let two = describe_query(
            "SELECT a.* FROM a JOIN x..b ON a.i = b.i WHERE a.j IN (SELECT i FROM a)",
        );
        assert!(two.unwrap().contains(
            "CASE WHEN OBJECT_ID(N'a', N'U') IS NOT NULL AND OBJECT_ID(N'x..b', N'U') IS NOT NULL THEN"
        ));
    }

    #[test]
    fn only_one_plain_select_is() {
        for sql in [
            "SELECT TOP (5) * FROM a (NOLOCK) WHERE b = 1 ORDER BY c, d",
            "SELECT Id, (SELECT COUNT(*) FROM b WHERE b.i = a.i) AS n FROM a",
            "SELECT * FROM (SELECT Id FROM a) AS x, b",
            "SELECT @@SERVERNAME, * FROM a WITH (INDEX(x, y)) ORDER BY 1 OFFSET 5 ROWS FETCH NEXT 5 ROWS ONLY",
            "SELECT [Into], [@x], '#t', TRIM('x' FROM c) FROM a -- UPDATE b",
            "SELECT STRING_AGG(b, ',') WITHIN GROUP (ORDER BY c) FROM a",
        ] {
            assert!(describe_query(sql).is_some(), "{sql}");
        }
        for sql in [
            "",
            "-- SELECT * FROM a",
            "SELECT 1",
            "SELECT * FROM a; SELECT * FROM b",
            "SELECT * FROM a SELECT * FROM b",
            "SELECT * FROM a\nGO\nSELECT * FROM b",
            "SELECT * FROM a\nGO 2",
            "SELECT * FROM a UPDATE a SET b = 1",
            "SELECT * FROM a EXEC p",
            "SELECT * INTO b FROM a",
            "SELECT * FROM a UNION ALL SELECT * FROM b",
            "SELECT * FROM a WHERE Id = @id",
            "SELECT * FROM @a",
            "SELECT * FROM #a",
            "SELECT * FROM tempdb..[#a]",
            "SELECT * FROM a FOR SYSTEM_TIME AS OF '20240101'",
            "SELECT * FROM a FOR XML AUTO",
            "WITH a AS (SELECT * FROM b) SELECT * FROM a",
            "DECLARE @a int; SELECT * FROM a",
            "EXEC p",
            "UPDATE a SET b = 1",
            // One row of the grid would be two of the same table.
            "SELECT a.Id, b.Name FROM dbo.a AS a JOIN [DBO].[A] AS b ON a.Boss = b.Id",
            "SELECT * FROM a x, a y",
            "SELECT Id, (SELECT Name FROM a m WHERE m.Id = a.Boss) AS Name FROM a",
            "SELECT * FROM (SELECT Id FROM a) AS x JOIN a ON 1 = 1",
        ] {
            assert_eq!(describe_query(sql), None, "{sql}");
        }
    }

    #[test]
    fn the_key_is_asked_to_the_tables_own_database() {
        let described = set(vec![column("Id", "int", &[]), column("n", "int", &[])]);
        assert_eq!(
            key_query(&described).unwrap(),
            "SELECT o.type, CASE WHEN x.key_ordinal > 0 THEN c.name END AS key_name,
    CASE WHEN x.key_ordinal IS NULL AND c.is_computed = 0 AND c.system_type_id <> 189
        THEN c.name END AS other_name
FROM [Sa]]les].sys.objects AS o
JOIN [Sa]]les].sys.schemas AS s ON s.schema_id = o.schema_id
LEFT JOIN [Sa]]les].sys.columns AS c ON c.object_id = o.object_id
LEFT JOIN [Sa]]les].sys.indexes AS i ON i.object_id = o.object_id AND i.is_primary_key = 1
LEFT JOIN [Sa]]les].sys.index_columns AS x ON x.object_id = i.object_id
    AND x.index_id = i.index_id AND x.column_id = c.column_id AND x.key_ordinal > 0
WHERE s.name = N'dbo' AND o.name = N'It''s'
ORDER BY CASE WHEN x.key_ordinal > 0 THEN 0 ELSE 1 END, x.key_ordinal, c.column_id;"
        );
    }

    #[test]
    fn a_result_of_one_table_with_its_key_can_be_edited() {
        let described = set(vec![
            column(
                "Id",
                "int",
                &[(IDENTITY, Some("1")), (UPDATEABLE, Some("0"))],
            ),
            column("Alias", "nvarchar(50)", &[(COLUMN, Some("Name")), NULLS]),
            column("Again", "nvarchar(50)", &[(COLUMN, Some("Name"))]),
            column(
                "Total",
                "money",
                &[(COMPUTED, Some("1")), (UPDATEABLE, Some("0"))],
            ),
            column("Rate", "float", &[(UPDATEABLE, None)]),
            column(
                "Sum",
                "int",
                &[(TABLE, None), (COLUMN, None), (UPDATEABLE, Some("0"))],
            ),
            // Another table's, but nothing to write there.
            column(
                "Other",
                "int",
                &[(TABLE, Some("b")), (UPDATEABLE, Some("0"))],
            ),
            column("Hidden", "int", &[(HIDDEN, Some("1")), (TABLE, Some("b"))]),
        ]);
        let editable = Editable::parse(&described, &key(&["Id"])).unwrap();
        assert_eq!(
            (&*editable.database, &*editable.schema, &*editable.table),
            ("Sa]les", "dbo", "It's")
        );
        let columns: Vec<_> = editable
            .columns
            .iter()
            .map(|c| {
                (
                    &*c.name,
                    c.source.as_deref(),
                    &*c.declared,
                    c.nullable,
                    c.editable,
                )
            })
            .collect();
        assert_eq!(
            columns,
            [
                ("Id", Some("Id"), "int", false, false),
                ("Alias", Some("Name"), "nvarchar(50)", true, true),
                ("Again", Some("Name"), "nvarchar(50)", false, false),
                ("Total", Some("Total"), "money", false, false),
                ("Rate", Some("Rate"), "float", false, true),
                ("Sum", None, "int", false, false),
                ("Other", None, "int", false, false),
            ]
        );
    }

    #[test]
    fn what_a_person_cannot_give_a_value_to() {
        for declared in [
            "timestamp",
            "rowversion",
            "sql_variant",
            "xml",
            "hierarchyid",
            "geography",
            "image",
            "text",
            "ntext",
            "varbinary(max)",
            "binary(8)",
            "json",
            "vector(3)",
            "",
        ] {
            assert!(!pair(declared, &[]).columns[1].editable, "{declared}");
        }
        assert!(!pair("int", &[(KIND, None)]).columns[1].editable);
        for declared in [
            "bit",
            "tinyint",
            "smallint",
            "int",
            "bigint",
            "decimal(5,2)",
            "numeric(5,2)",
            "money",
            "smallmoney",
            "float",
            "real",
            "date",
            "time(7)",
            "datetime2(3)",
            "datetimeoffset(7)",
            "datetime",
            "smalldatetime",
            "uniqueidentifier",
            "char(3)",
            "varchar(max)",
            "nchar(3)",
            "nvarchar(max)",
        ] {
            assert!(pair(declared, &[]).columns[1].editable, "{declared}");
        }
    }

    #[test]
    fn why_a_result_cannot_be_edited() {
        use NotEditable::*;
        let id = || column("Id", "int", &[]);
        let parse = |rows, names: &[&str]| Editable::parse(&set(rows), &key(names)).unwrap_err();
        for (change, why) in [
            (vec![(TABLE, Some("b"))], SeveralTables),
            (vec![(DATABASE, Some("b"))], SeveralTables),
            (vec![(ONLY_TABLES, Some("0"))], NotATable),
            (vec![(ERROR, Some("208"))], Unknown),
        ] {
            let rows = vec![id(), column("a", "int", &change)];
            assert_eq!(parse(rows.clone(), &["Id"]), why);
            assert_eq!(key_query(&set(rows)), Err(why));
        }
        assert_eq!(parse(vec![], &["Id"]), Unknown);
        let nowhere = column("a", "int", &[(DATABASE, None)]);
        assert_eq!(parse(vec![nowhere], &["Id"]), Unknown);
        let linked = column("a", "int", &[(SERVER, Some("far"))]);
        assert_eq!(parse(vec![linked], &["Id"]), LinkedServer);
        let sum = column(
            "a",
            "int",
            &[(TABLE, None), (COLUMN, None), (UPDATEABLE, Some("0"))],
        );
        assert_eq!(parse(vec![sum], &["Id"]), Computed);

        assert_eq!(
            parse(vec![id()], &["Id", "Line"]),
            KeyNotShown(vec!["Line".into()])
        );
        // An expression over the key isn't the key, whatever its name.
        for change in [vec![(COLUMN, None)], vec![(UPDATEABLE, Some("0"))]] {
            let rows = vec![column("Id", "int", &change), column("a", "int", &[])];
            assert_eq!(parse(rows, &["Id"]), KeyNotShown(vec!["Id".into()]));
        }
        for declared in ["float", "real", "sql_variant", "hierarchyid", "timestamp"] {
            let rows = vec![column("Id", declared, &[])];
            assert_eq!(parse(rows, &["Id"]), KeyNotExact("Id".into()));
        }

        let answer = |rows: Vec<Vec<Cell>>| Editable::parse(&set(vec![id()]), &set(rows));
        let row = |kind: &str| vec![vec![Some(kind.to_owned()), None]];
        assert_eq!(answer(row("U ")), Err(NoPrimaryKey));
        assert_eq!(answer(row("V ")), Err(NotATable));
        assert_eq!(answer(vec![]), Err(Unknown));
    }

    #[test]
    fn going_back_to_the_original_is_no_change() {
        let original = result(&["a", "b"], &[&[Some("1"), None], &[Some("2"), Some("")]]);
        let mut changes = Changes::default();
        assert!(changes.is_empty());
        let (first, second) = (Row::Shown(0), Row::Shown(1));
        changes.set(&original, first, 0, Some("9".into()));
        changes.set(&original, first, 1, Some(String::new()));
        assert_eq!(changes.value(first, 1), Some(Some("")));
        assert_eq!(
            changes.counts(),
            Counts {
                changed: 1,
                ..Counts::default()
            }
        );
        changes.set(&original, first, 1, None);
        assert_eq!(changes.value(first, 1), None);
        changes.set(&original, first, 0, Some("1".into()));
        assert!(changes.is_empty());

        changes.set(&original, second, 1, None);
        assert_eq!(changes.value(second, 1), Some(None));
        changes.undo_cell(second, 1);
        assert!(changes.is_empty());
        changes.set(&original, second, 0, Some("9".into()));
        changes.delete(second);
        assert!(changes.is_deleted(second) && !changes.is_deleted(first));
        assert_eq!(
            changes.counts(),
            Counts {
                deleted: 1,
                ..Counts::default()
            }
        );
        changes.undo_row(second);
        assert!(changes.is_empty());
    }

    #[test]
    fn added_rows_keep_their_own_number() {
        let original = result(&["a"], &[]);
        let mut changes = Changes::default();
        let (first, second) = (changes.add(), changes.add());
        assert_eq!((first, second), (Row::Added(0), Row::Added(1)));
        changes.set(&original, first, 0, None);
        // Given as NULL isn't the same as not given.
        assert_eq!(changes.value(first, 0), Some(None));
        changes.undo_cell(first, 0);
        assert_eq!(changes.value(first, 0), None);
        assert_eq!(
            changes.counts(),
            Counts {
                added: 2,
                ..Counts::default()
            }
        );
        changes.delete(first);
        assert_eq!(changes.add(), Row::Added(2));
        changes.undo_row(second);
        assert_eq!(changes.added().collect::<Vec<_>>(), [Row::Added(2)]);
        changes.set(&original, first, 0, Some("a".into()));
        assert_eq!(changes.counts().added, 1);
    }

    #[test]
    fn the_script_writes_every_change_or_none() {
        let described = set(vec![
            column(
                "Id",
                "int",
                &[(IDENTITY, Some("1")), (UPDATEABLE, Some("0"))],
            ),
            column("Alias", "nvarchar(50)", &[(COLUMN, Some("Na]me")), NULLS]),
            column("Rate", "float", &[NULLS]),
        ]);
        let editable = Editable::parse(&described, &key(&["Id"])).unwrap();
        let original = result(
            &["Id", "Alias", "Rate"],
            &[
                &[Some("1"), Some("O'Neil"), Some("0.1")],
                &[Some("2"), None, None],
                &[Some("3"), None, Some("1E+300")],
                &[Some("4"), Some("d"), None],
            ],
        );
        let mut changes = Changes::default();
        changes.set(
            &original,
            Row::Shown(0),
            1,
            Some("'; DROP TABLE x--".into()),
        );
        changes.set(&original, Row::Shown(0), 2, Some("0.25".into()));
        changes.set(&original, Row::Shown(1), 1, Some("b".into()));
        changes.set(
            &original,
            Row::Shown(2),
            1,
            Some("gone with its row".into()),
        );
        changes.delete(Row::Shown(2));
        let new = changes.add();
        changes.set(&original, new, 1, Some("n".into()));
        changes.set(&original, new, 2, None);
        changes.add();
        let script = script(&editable, &original, &changes).unwrap();
        assert_eq!(
            script,
            "-- [Sa]]les].[dbo].[It's]: 2 changed, 1 deleted, 2 added. All of it or nothing.
IF @@TRANCOUNT > 0 OR (@@OPTIONS & 2) <> 0
BEGIN
    -- Stopping halfway would undo that transaction too.
    RAISERROR(N'Nothing was written: this session has a transaction open, or IMPLICIT_TRANSACTIONS on.', 16, 1);
    RETURN;
END;
SET XACT_ABORT ON;
BEGIN TRANSACTION;

DELETE FROM [Sa]]les].[dbo].[It's]
WHERE [Id] = 3
    AND [Na]]me] IS NULL
    AND CONVERT(varbinary(8), [Rate]) = 0x7E37E43C8800759C;
IF @@ROWCOUNT <> 1
    THROW 50000, N'[Id] = 3: someone else changed or deleted this row after it was read. Nothing was written.', 1;

UPDATE [Sa]]les].[dbo].[It's]
SET [Na]]me] = N'''; DROP TABLE x--',
    [Rate] = 2.5E-1
WHERE [Id] = 1
    AND CONVERT(varbinary(max), CONVERT(nvarchar(max), [Na]]me])) = CONVERT(varbinary(max), N'O''Neil')
    AND CONVERT(varbinary(8), [Rate]) = 0x3FB999999999999A;
IF @@ROWCOUNT <> 1
    THROW 50000, N'[Id] = 1: someone else changed or deleted this row after it was read. Nothing was written.', 1;

UPDATE [Sa]]les].[dbo].[It's]
SET [Na]]me] = N'b'
WHERE [Id] = 2
    AND [Na]]me] IS NULL
    AND [Rate] IS NULL;
IF @@ROWCOUNT <> 1
    THROW 50000, N'[Id] = 2: someone else changed or deleted this row after it was read. Nothing was written.', 1;

INSERT INTO [Sa]]les].[dbo].[It's] ([Na]]me], [Rate])
VALUES (N'n', NULL);
IF @@ROWCOUNT <> 1
    THROW 50000, N'New row 1 was not added. Nothing was written.', 1;

INSERT INTO [Sa]]les].[dbo].[It's]
DEFAULT VALUES;
IF @@ROWCOUNT <> 1
    THROW 50000, N'New row 2 was not added. Nothing was written.', 1;

COMMIT TRANSACTION;
PRINT N'All of it was written.';"
        );
        assert_eq!(findings(&script), []);
        assert_eq!(split(&script).len(), 1);
    }

    #[test]
    fn a_change_only_writes_over_the_value_that_was_read() {
        for (declared, from, condition) in [
            ("int", "-5", "[v] = -5"),
            ("bit", "1", "[v] = 1"),
            ("decimal(9,2)", "-0.50", "[v] = -0.50"),
            (
                "money",
                "922337203685477.5807",
                "[v] = 922337203685477.5807",
            ),
            (
                "uniqueidentifier",
                "6F9619FF-8B86-D011-B42D-00C04FC964FF",
                "[v] = N'6F9619FF-8B86-D011-B42D-00C04FC964FF'",
            ),
            ("date", "2024-02-29", "[v] = N'20240229'"),
            ("time(3)", "01:02:03.004", "[v] = N'01:02:03.004'"),
            (
                "datetime",
                "2024-01-31 10:20:30.003",
                "[v] = N'2024-01-31T10:20:30.003'",
            ),
            (
                "smalldatetime",
                "2024-01-31 10:20:00",
                "[v] = N'2024-01-31T10:20:00'",
            ),
            (
                "datetime2(0)",
                "0001-01-01 00:00:00",
                "[v] = N'0001-01-01T00:00:00'",
            ),
            (
                "datetimeoffset(2)",
                "2024-01-31 10:20:30.50 -05:30",
                "[v] = N'2024-01-31T10:20:30.50-05:30'\n    AND DATEPART(TZOFFSET, [v]) = -330",
            ),
            // By their bytes: the digits a number shows aren't all of it.
            (
                "float",
                "0.1",
                "CONVERT(varbinary(8), [v]) = 0x3FB999999999999A",
            ),
            (
                "float",
                "-1E+300",
                "CONVERT(varbinary(8), [v]) = 0xFE37E43C8800759C",
            ),
            (
                "float",
                "5E-324",
                "CONVERT(varbinary(8), [v]) = 0x0000000000000001",
            ),
            ("real", "0.1", "CONVERT(varbinary(4), [v]) = 0x3DCCCCCD"),
            (
                "char(3)",
                "a  ",
                "CONVERT(varbinary(max), CONVERT(nvarchar(max), [v])) = CONVERT(varbinary(max), N'a  ')",
            ),
        ] {
            let (_, checked) = change(&pair(declared, &[NULLS]), Some(from), None).unwrap();
            assert_eq!(checked, format!("\n    AND {condition}"), "{declared}");
        }
        assert_eq!(
            change(&pair("int", &[]), None, Some("1")).unwrap().1,
            "\n    AND [v] IS NULL"
        );
        // A damaged text can't tell whether it changed, nor one that isn't a
        // number's.
        for (declared, damaged) in [
            ("nvarchar(9)", "a\u{fffd}"),
            ("nvarchar(9)", "a\0"),
            ("float", "0.1…"),
        ] {
            assert_eq!(
                change(&pair(declared, &[]), Some(damaged), Some("1")),
                Err(Problem::Unreadable {
                    row: Row::Shown(0),
                    column: 1
                })
            );
        }
    }

    #[test]
    fn a_changed_row_is_all_of_it_as_it_was_read() {
        let described = set(vec![
            column("Id", "int", &[]),
            column("a", "int", &[NULLS]),
            column("f", "float", &[NULLS]),
            column(
                "Age",
                "int",
                &[(COMPUTED, Some("1")), (UPDATEABLE, Some("0"))],
            ),
            column("b", "varbinary(9)", &[]),
            column("i", "image", &[]),
            column("n", "ntext", &[]),
            column("v", "timestamp", &[(UPDATEABLE, Some("0"))]),
            column("x", "xml", &[]),
            column("w", "nvarchar(9)", &[]),
            column("g", "geography", &[NULLS]),
        ]);
        let editable = Editable::parse(&described, &key(&["Id"])).unwrap();
        let names = ["Id", "a", "f", "Age", "b", "i", "n", "v", "x", "w", "g"];
        let mut values = [
            "1",
            "2",
            "0.5",
            "3",
            "0x00FF",
            "0x",
            "it's",
            "0x00000000000007D1",
            "<a/>",
            "\u{fffd}",
            "",
        ]
        .map(Some);
        values[10] = None;
        let original = result(&names, &[&values]);
        let mut changes = Changes::default();
        changes.set(&original, Row::Shown(0), 1, Some("9".into()));
        let script = super::script(&editable, &original, &changes).unwrap();
        assert!(
            script.sql.contains(
                "SET [a] = 9
WHERE [Id] = 1
    AND [a] = 2
    AND CONVERT(varbinary(8), [f]) = 0x3FE0000000000000
    AND CONVERT(varbinary(max), [b]) = 0x00FF
    AND DATALENGTH([b]) = 2
    AND CONVERT(varbinary(max), [i]) = 0x
    AND DATALENGTH([i]) = 0
    AND CONVERT(varbinary(max), CONVERT(nvarchar(max), [n])) = CONVERT(varbinary(max), N'it''s')
    AND CONVERT(varbinary(max), [v]) = 0x00000000000007D1
    AND DATALENGTH([v]) = 8
    AND [g] IS NULL;"
            ),
            "{}",
            script.sql
        );
        // Told: nobody changed them here, and someone else could have.
        assert_eq!(script.unchecked, ["[x] (xml)", "[w] (nvarchar(9))"]);
        assert!(
            script
                .sql
                .contains("someone else made: [x] (xml), [w] (nvarchar(9)).\n")
        );
    }

    #[test]
    fn a_deleted_row_is_the_one_that_was_read() {
        let described = set(vec![
            column("Id", "int", &[]),
            column("a", "int", &[NULLS]),
            column(
                "Age",
                "int",
                &[(COMPUTED, Some("1")), (UPDATEABLE, Some("0"))],
            ),
            column("x", "xml", &[]),
            column("t", "nvarchar(9)", &[]),
            column(
                "Other",
                "int",
                &[(TABLE, Some("b")), (UPDATEABLE, Some("0"))],
            ),
        ]);
        let editable = Editable::parse(&described, &key(&["Id"])).unwrap();
        let values = ["1", "2", "3", "<a/>", "\u{fffd}", "4"].map(Some);
        let original = result(&["Id", "a", "Age", "x", "t", "Other"], &[&values]);
        let mut changes = Changes::default();
        changes.delete(Row::Shown(0));
        let script = script(&editable, &original, &changes).unwrap();
        assert!(
            script.contains("WHERE [Id] = 1\n    AND [a] = 2;\nIF"),
            "{script}"
        );
        assert!(
            script.contains("someone else made: [x] (xml), [t] (nvarchar(9)).\n"),
            "{script}"
        );
    }

    #[test]
    fn the_tables_columns_that_were_not_in_the_result_are_told() {
        let described = |extra: Option<Vec<Cell>>| {
            let mut columns = vec![column("Id", "int", &[]), column("a", "int", &[NULLS])];
            columns.extend(extra);
            set(columns)
        };
        let all = |others: &[&str]| {
            let mut key = key(&["Id"]);
            for name in others {
                key.push(vec![Some("U ".into()), None, Some(name.to_string())]);
            }
            key
        };
        let told =
            |described: ResultSet, key: ResultSet, change: &dyn Fn(&mut Changes, &ResultSet)| {
                let editable = Editable::parse(&described, &key).unwrap();
                let names: Vec<_> = editable.columns.iter().map(|c| &*c.name).collect();
                let values = [Some("1"), Some("2"), Some("0x01")];
                let original = result(&names, &[&values[..names.len()]]);
                let mut changes = Changes::default();
                change(&mut changes, &original);
                let sql = script(&editable, &original, &changes).unwrap();
                let line = sql.lines().find(|line| line.contains("Not in the result"));
                line.map(str::to_owned)
            };
        let delete = |changes: &mut Changes, _: &ResultSet| changes.delete(Row::Shown(0));
        let update = |changes: &mut Changes, original: &ResultSet| {
            changes.set(original, Row::Shown(0), 1, Some("3".into()));
        };
        let add = |changes: &mut Changes, original: &ResultSet| {
            let row = changes.add();
            changes.set(original, row, 0, Some("7".into()));
        };
        let few = Some(
            "-- Not in the result, so not checked for changes someone else made: [b], [c d]."
                .into(),
        );
        for change in [&delete as &dyn Fn(&mut Changes, &ResultSet), &update] {
            assert_eq!(told(described(None), all(&["a", "b", "c d"]), change), few);
        }
        assert_eq!(
            told(
                described(None),
                all(&["b", "c", "d", "e", "f", "g", "h"]),
                &delete
            )
            .unwrap(),
            "-- Not in the result, so not checked for changes someone else made: \
             [b], [c], [d], [e], [f] and 2 more."
        );
        // Everything is there, or nothing was there before.
        assert_eq!(told(described(None), all(&["a"]), &delete), None);
        assert_eq!(told(described(None), all(&["b"]), &add), None);
        // It changes with any of them.
        for declared in ["timestamp", "rowversion"] {
            let version = column("v", declared, &[(UPDATEABLE, Some("0"))]);
            assert_eq!(told(described(Some(version)), all(&["b"]), &delete), None);
        }
        // One of another table's isn't this row's.
        let other = &[(TABLE, Some("b")), (UPDATEABLE, Some("0"))];
        let other = column("v", "timestamp", other);
        assert!(told(described(Some(other)), all(&["b"]), &delete).is_some());
    }

    #[test]
    fn a_key_finds_its_row_by_its_type() {
        let described = set(vec![
            column(
                "a",
                "varchar(5)",
                &[(COLLATION, Some("Modern_Spanish_CI_AS"))],
            ),
            column("b", "nchar(3)", &[]),
            column("c", "varbinary(4)", &[]),
            column("d", "datetimeoffset(0)", &[]),
        ]);
        // In the key's order, not the result's.
        let editable = Editable::parse(&described, &key(&["b", "a", "c", "d"])).unwrap();
        let row = |a| {
            [
                a,
                Some("x' "),
                Some("0x00FF"),
                Some("2024-01-31 10:20:30 +00:00"),
            ]
        };
        let sql = |a| {
            let original = result(&["a", "b", "c", "d"], &[&row(a)]);
            let mut changes = Changes::default();
            changes.set(&original, Row::Shown(0), 0, Some("z".into()));
            script(&editable, &original, &changes)
        };
        let script = sql(Some("ñ")).unwrap();
        assert!(
            script.contains(
                "WHERE [b] = N'x'' '
    AND [a] = CONVERT(varchar(5), N'ñ' COLLATE Modern_Spanish_CI_AS)
    AND [c] = 0x00FF
    AND [d] = N'2024-01-31T10:20:30+00:00'
    AND CONVERT(varbinary(max), CONVERT(nvarchar(max), [a])) = CONVERT(varbinary(max), N'ñ')
    AND CONVERT(varbinary(max), CONVERT(nvarchar(max), [b])) = CONVERT(varbinary(max), N'x'' ')
    AND [d] = N'2024-01-31T10:20:30+00:00'
    AND DATEPART(TZOFFSET, [d]) = 0;"
            ),
            "{script}"
        );
        assert!(
            script.contains(
                "N'[b] = x'' , [a] = ñ, [c] = 0x00FF, [d] = 2024-01-31 10:20:30 +00:00: "
            )
        );
        assert!(
            sql(Some("n"))
                .unwrap()
                .contains("[a] = CONVERT(varchar(5), N'n')\n")
        );
        assert_eq!(sql(None), Err(Problem::NoRow(Row::Shown(0))));
        assert_eq!(
            sql(Some("\u{fffd}")),
            Err(Problem::Unreadable {
                row: Row::Shown(0),
                column: 0
            })
        );
    }

    #[test]
    fn a_rows_name_in_an_error_stays_short_and_plain() {
        let described = set(vec![
            column("Id", "nvarchar(400)", &[]),
            column("v", "int", &[]),
        ]);
        let editable = Editable::parse(&described, &key(&["Id"])).unwrap();
        let original = result(
            &["Id", "v"],
            &[&[Some(&format!("5%\n{}", "é".repeat(300))), Some("1")]],
        );
        let mut changes = Changes::default();
        changes.set(&original, Row::Shown(0), 1, Some("2".into()));
        let script = script(&editable, &original, &changes).unwrap();
        // THROW reads a lone % as the start of a mark.
        let name = format!("THROW 50000, N'[Id] = 5%% {}…: someone", "é".repeat(57));
        assert!(script.contains(&name), "{script}");
    }

    #[test]
    fn numbers_are_written_only_as_numbers() {
        use Misfit::*;
        for (declared, value, expected) in [
            ("int", " +12 ", Ok("12")),
            ("int", "-2147483648", Ok("-2147483648")),
            ("int", "2147483648", Err(Range)),
            ("int", "99999999999999999999", Err(Range)),
            ("int", "1.0", Err(Format)),
            ("int", "12a", Err(Format)),
            ("int", "", Err(Format)),
            ("int", "-", Err(Format)),
            ("int", "1; DROP TABLE x", Err(Format)),
            ("int", "١", Err(Format)),
            ("tinyint", "-1", Err(Range)),
            ("tinyint", "255", Ok("255")),
            ("smallint", "32768", Err(Range)),
            ("bigint", "-9223372036854775808", Ok("-9223372036854775808")),
            ("bit", "TRUE", Ok("1")),
            ("bit", "0", Ok("0")),
            ("bit", "2", Err(Format)),
            ("decimal(5,2)", "-999.99", Ok("-999.99")),
            ("decimal(5,2)", "1000", Err(Range)),
            ("decimal(5,2)", "0001.500", Ok("1.50")),
            ("decimal(5,2)", ".5", Ok("0.5")),
            ("decimal(5,2)", "1.005", Err(Decimals)),
            ("decimal(5,2)", "1,5", Err(Format)),
            ("decimal(5,2)", "1e2", Err(Format)),
            ("decimal(5,2)", ".", Err(Format)),
            (
                "numeric(38,0)",
                "99999999999999999999999999999999999999",
                Ok("99999999999999999999999999999999999999"),
            ),
            (
                "money",
                "-922337203685477.5808",
                Ok("-922337203685477.5808"),
            ),
            ("money", "922337203685477.5808", Err(Range)),
            ("money", "$5", Err(Format)),
            ("smallmoney", "214748.3648", Err(Range)),
            ("smallmoney", "1.00001", Err(Decimals)),
            ("float", "0.1", Ok("1E-1")),
            (
                "float",
                "1.7976931348623157E+308",
                Ok("1.7976931348623157E308"),
            ),
            ("float", "-0", Ok("-0E0")),
            ("float", "1e999", Err(Range)),
            ("float", "1e-320", Err(Range)),
            ("float", "1e-999", Err(Range)),
            ("float", "NaN", Err(Format)),
            ("float", "inf", Err(Format)),
            ("real", "0.1", Ok("1E-1")),
            // Digits it would round.
            ("real", "16777217", Err(Decimals)),
            ("float", "0.10000000000000000001", Err(Decimals)),
            ("float", "100.00", Ok("1E2")),
            ("real", "1e39", Err(Range)),
        ] {
            assert_eq!(
                written(declared, value),
                expected.map(str::to_owned),
                "{declared} {value}"
            );
        }
    }

    #[test]
    fn dates_are_written_the_same_for_every_language() {
        use Misfit::*;
        for (declared, value, expected) in [
            ("date", "2024-02-29", Ok("N'20240229'")),
            ("date", "2023-02-29", Err(Range)),
            ("date", "0000-01-01", Err(Range)),
            ("date", "31/01/2024", Err(Format)),
            ("date", "2024-1-31", Err(Format)),
            ("date", "2024-01-31 10:00", Err(Format)),
            ("time(0)", "23:59", Ok("N'23:59:00'")),
            ("time(0)", "24:00", Err(Range)),
            ("time(0)", "10:60", Err(Range)),
            ("time(0)", "10:20:30.5", Err(Decimals)),
            ("time(2)", "10:20:30.5000", Ok("N'10:20:30.50'")),
            ("time(7)", "10:20 PM", Err(Format)),
            ("time(7)", "10:20:30.", Err(Format)),
            ("datetime", "2024-01-31", Ok("N'2024-01-31T00:00:00.000'")),
            (
                "datetime",
                "2024-01-31T10:20:30.5",
                Ok("N'2024-01-31T10:20:30.500'"),
            ),
            ("datetime", "1752-12-31", Err(Range)),
            ("datetime", "2024-01-31 10:20:30.1234", Err(Decimals)),
            // It keeps .000, .003 and .007, and rounds the rest.
            ("datetime", "2024-01-31 12:00:00.001", Err(Decimals)),
            ("datetime", "2024-01-31 23:59:59.999", Err(Decimals)),
            (
                "datetime",
                "2024-01-31 23:59:59.997",
                Ok("N'2024-01-31T23:59:59.997'"),
            ),
            ("datetime2(3)", "2024-01-31 10:20:30.0001", Err(Decimals)),
            (
                "smalldatetime",
                "2079-06-06 23:59",
                Ok("N'2079-06-06T23:59:00'"),
            ),
            ("smalldatetime", "2079-06-07", Err(Range)),
            ("smalldatetime", "2024-01-31 10:20:30", Err(Decimals)),
            (
                "datetime2(7)",
                "9999-12-31 23:59:59.9999999",
                Ok("N'9999-12-31T23:59:59.9999999'"),
            ),
            (
                "datetimeoffset(0)",
                "2024-01-31 10:20:30 +14:00",
                Ok("N'2024-01-31T10:20:30+14:00'"),
            ),
            (
                "datetimeoffset(0)",
                "2024-01-31T10:20Z",
                Ok("N'2024-01-31T10:20:00+00:00'"),
            ),
            (
                "datetimeoffset(0)",
                "2024-01-31 10:20:30 +14:01",
                Err(Range),
            ),
            ("datetimeoffset(0)", "2024-01-31 10:20:30", Err(Format)),
            (
                "uniqueidentifier",
                "6f9619ff-8b86-d011-b42d-00c04fc964ff",
                Ok("N'6f9619ff-8b86-d011-b42d-00c04fc964ff'"),
            ),
            (
                "uniqueidentifier",
                "6f9619ff8b86d011b42d00c04fc964ff",
                Err(Format),
            ),
            (
                "uniqueidentifier",
                "6f9619ff-8b86-d011-b42d-00c04fc964ff'",
                Err(Format),
            ),
            (
                "uniqueidentifier",
                "{6f9619ff-8b86-d011-b42d-00c04fc964ff}",
                Ok("N'6f9619ff-8b86-d011-b42d-00c04fc964ff'"),
            ),
            (
                "uniqueidentifier",
                "{6f9619ff-8b86-d011-b42d-00c04fc964ff",
                Err(Format),
            ),
            (
                "uniqueidentifier",
                "6f9619ff-8b86-d011-b42d-00c04fc964ff}",
                Err(Format),
            ),
            (
                "uniqueidentifier",
                "{{6f9619ff-8b86-d011-b42d-00c04fc964ff}}",
                Err(Format),
            ),
        ] {
            assert_eq!(
                written(declared, value),
                expected.map(str::to_owned),
                "{declared} {value}"
            );
        }
    }

    #[test]
    fn a_text_never_leaves_its_literal_nor_loses_a_character() {
        for (value, expected) in [
            ("", "N''"),
            ("NULL", "N'NULL'"),
            ("a'); DROP TABLE x;--", "N'a''); DROP TABLE x;--'"),
            ("a\nGO\nb", "N'a\nGO\nb'"),
            ("😀", "N'😀'"),
            // The server drops a \ and the line break after it.
            (
                "a\\\r\nb'\\\nc\\",
                "(CONVERT(nvarchar(max), N'a\\') + N'\r\nb''\\' + N'\nc\\')",
            ),
        ] {
            assert_eq!(written("nvarchar(max)", value).unwrap(), expected);
        }
        assert_eq!(written("nvarchar(2)", "😀"), Ok("N'😀'".into()));
        assert_eq!(written("nvarchar(1)", "😀"), Err(Misfit::TooLong(1)));
        assert_eq!(written("char(2)", "abc"), Err(Misfit::TooLong(2)));
        assert_eq!(written("nvarchar(9)", "a\0"), Err(Misfit::Character));
    }

    #[test]
    fn a_varchar_is_checked_for_what_its_code_page_lacks() {
        let collation = (COLLATION, Some("Latin1_General_CI_AS"));
        let sql = |value: &str, collation| {
            let original = result(&["Id", "v"], &[&[Some("1"), None]]);
            let mut changes = Changes::default();
            changes.set(&original, Row::Shown(0), 1, Some(value.into()));
            script(
                &pair("varchar(4)", &[NULLS, collation]),
                &original,
                &changes,
            )
            .unwrap()
        };
        let script = sql("日'", collation);
        assert!(script.contains(
            "BEGIN TRANSACTION;

IF CONVERT(varbinary(max), CONVERT(nvarchar(max), CONVERT(varchar(4), N'日''' COLLATE Latin1_General_CI_AS)))
    <> CONVERT(varbinary(max), N'日''')
    THROW 50000, N'[Id] = 1: [v] is varchar(4), which can''t hold that text whole. Nothing was written.', 1;

UPDATE "
        ), "{script}");
        assert!(!sql("abc", collation).contains("COLLATE"));
        // Not a name: it never reaches the script.
        assert!(!sql("ñ", (COLLATION, Some("x); DROP TABLE y"))).contains("DROP"));
    }

    #[test]
    fn what_cannot_be_written_says_where() {
        let editable = pair("int", &[]);
        let original = result(
            &["Id", "v"],
            &[&[Some("1"), Some("2")], &[Some("1"), Some("2")]],
        );
        let attempt = |editable: &Editable, original: &ResultSet, edit: &dyn Fn(&mut Changes)| {
            let mut changes = Changes::default();
            edit(&mut changes);
            script(editable, original, &changes).unwrap_err()
        };
        let set_cell = |row, column, value: Option<&str>| {
            let value = value.map(str::to_owned);
            let original = original.clone();
            move |changes: &mut Changes| changes.set(&original, row, column, value.clone())
        };
        assert_eq!(attempt(&editable, &original, &|_| ()), Problem::NoChanges);
        let null = |row| Problem::Value {
            row,
            column: 1,
            misfit: Misfit::Null,
        };
        let shown = Row::Shown(1);
        assert_eq!(
            attempt(&editable, &original, &set_cell(shown, 1, None)),
            null(shown)
        );
        assert_eq!(
            attempt(&editable, &original, &|changes| {
                let row = changes.add();
                changes.set(&original, row, 1, None);
            }),
            null(Row::Added(0))
        );
        let read_only = pair("xml", &[]);
        assert_eq!(
            attempt(&read_only, &original, &set_cell(shown, 1, Some("3"))),
            Problem::ReadOnly {
                row: shown,
                column: 1
            }
        );
        assert_eq!(
            attempt(&editable, &original, &|changes| {
                changes.delete(Row::Shown(0));
                changes.delete(shown);
            }),
            Problem::Repeated(shown)
        );
        let other = result(&["Id", "w"], &[&[Some("1"), Some("2")]]);
        for (original, row, column) in [(&other, 0, 1), (&original, 5, 1), (&original, 0, 5)] {
            let edit = set_cell(Row::Shown(row), column, Some("3"));
            assert_eq!(attempt(&editable, original, &edit), Problem::OtherResult);
        }
        assert_eq!(
            attempt(&editable, &original, &|changes| changes
                .delete(Row::Shown(5))),
            Problem::OtherResult
        );
    }
}
