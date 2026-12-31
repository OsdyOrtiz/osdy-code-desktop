//! A table's rows: the query that reads them, and their `INSERT`s.

use std::collections::BTreeMap;
use std::fmt;

use super::super::results::ResultSet;
use super::super::table_script::{cell, flag, one_line, owner};
use super::super::{ident, literal, qualified};
use super::stop_if;

/// The columns of a table for [`TableData::new`], in a session whose current
/// database is that one. A column counts as masked unless the login is sure to
/// read what is under the mask.
pub fn columns_query(database: &str, schema: &str, table: &str) -> String {
    let db = &ident(database);
    // These came with SQL Server 2016. A name without its table is looked for
    // inside first, and an older server takes the 0 outside.
    let newer = |name: &str| {
        format!(
            "(SELECT CONVERT(int, {name}) FROM {db}.sys.columns AS n \
             WHERE n.object_id = c.object_id AND n.column_id = c.column_id) AS {name}"
        )
    };
    // From 2022 it can be given for a column alone; before, that question has no
    // answer, and only the database's counts. A longer name would be cut.
    let own = literal(&qualified(schema, table));
    let of_column = match own.encode_utf16().count() > 128 {
        true => "0".to_owned(),
        false => format!("HAS_PERMS_BY_NAME({own}, N'OBJECT', N'UNMASK', c.name, N'COLUMN')"),
    };
    let masked = format!(
        "CASE WHEN (SELECT CONVERT(int, is_masked) FROM {db}.sys.columns AS n \
         WHERE n.object_id = c.object_id AND n.column_id = c.column_id) = 1\n\
         AND COALESCE({of_column}, HAS_PERMS_BY_NAME(NULL, N'DATABASE', N'UNMASK'), 0) = 0 \
         THEN 1 ELSE 0 END AS is_masked"
    );
    format!(
        "SELECT c.name, COALESCE(b.name, CASE t.is_user_defined WHEN 0 THEN t.name END) AS type,\n\
         CONVERT(int, c.is_identity) AS is_identity, CONVERT(int, c.is_computed) AS is_computed,\n\
         CONVERT(int, c.is_column_set) AS is_column_set,\n{},\n{},\n\
         CONVERT(int, COLLATIONPROPERTY(c.collation_name, 'CodePage')) AS code_page,\n\
         (SELECT x.key_ordinal FROM {db}.sys.indexes AS i\n\
         JOIN {db}.sys.index_columns AS x \
         ON x.object_id = i.object_id AND x.index_id = i.index_id\n\
         WHERE i.object_id = c.object_id AND i.is_primary_key = 1 \
         AND x.column_id = c.column_id AND x.key_ordinal > 0) AS key_ordinal\n\
         FROM (SELECT 0 AS generated_always_type, 0 AS is_masked) AS older\n\
         CROSS JOIN {db}.sys.columns AS c\n\
         LEFT JOIN {db}.sys.types AS t ON t.user_type_id = c.user_type_id\n\
         LEFT JOIN {db}.sys.types AS b ON b.user_type_id = c.system_type_id\n{}\n\
         ORDER BY c.column_id;",
        newer("generated_always_type"),
        masked,
        owner(db, "c.object_id", schema, table)
    )
}

/// How a type's values come and are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    /// Digits, as they are.
    Number,
    /// A date, a time or a GUID, in quotes.
    Quoted,
    Float,
    Real,
    Text,
    Xml,
    Binary,
    /// Its bytes, converted to it.
    Clr(&'static str),
}

impl Form {
    /// Its form, and the style its text needs from the server.
    pub(super) fn of(kind: &str) -> Option<(Self, Option<u8>)> {
        Some(match kind {
            "bit" | "tinyint" | "smallint" | "int" | "bigint" | "decimal" | "numeric" => {
                (Self::Number, None)
            }
            // With its four decimals.
            "money" | "smallmoney" => (Self::Number, Some(2)),
            // `yyyymmdd`.
            "date" => (Self::Quoted, Some(112)),
            // All of its decimals.
            "time" => (Self::Quoted, Some(121)),
            // ISO 8601 with its `T`: the same in every language.
            "datetime" | "smalldatetime" | "datetime2" | "datetimeoffset" => {
                (Self::Quoted, Some(126))
            }
            "uniqueidentifier" => (Self::Quoted, None),
            "float" => (Self::Float, None),
            "real" => (Self::Real, None),
            "char" | "varchar" | "text" | "nchar" | "nvarchar" | "ntext" => (Self::Text, None),
            "xml" => (Self::Xml, None),
            "binary" | "varbinary" | "image" => (Self::Binary, None),
            "hierarchyid" => (Self::Clr("hierarchyid"), None),
            "geography" => (Self::Clr("geography"), None),
            "geometry" => (Self::Clr("geometry"), None),
            _ => return None,
        })
    }

    /// `column` as the text or the bytes that lose nothing.
    pub(super) fn read(self, style: Option<u8>, column: &str) -> String {
        match self {
            Self::Number | Self::Quoted => match style {
                Some(style) => format!("CONVERT(nvarchar(50), {column}, {style})"),
                None => format!("CONVERT(nvarchar(50), {column})"),
            },
            // Style 3, which gives all of its digits, came with 2016.
            Self::Float => format!("CONVERT(varbinary(8), {column})"),
            Self::Real => format!("CONVERT(varbinary(4), {column})"),
            // As bytes: half a surrogate pair is a valid `nvarchar`, and no
            // valid text on this side.
            Self::Text | Self::Xml => {
                format!("CONVERT(varbinary(max), CONVERT(nvarchar(max), {column}))")
            }
            Self::Binary | Self::Clr(_) => format!("CONVERT(varbinary(max), {column})"),
        }
    }

    /// What [`read`](Self::read) gave, as a literal. `None` when it isn't
    /// written as expected.
    pub(super) fn write(self, value: &str) -> Option<String> {
        let only = |text: &str, others: &str| {
            let mut all = text.chars();
            !text.is_empty() && all.all(|c| c.is_ascii_digit() || others.contains(c))
        };
        Some(match self {
            Self::Number => {
                let digits = value.strip_prefix('-').unwrap_or(value);
                only(digits, ".").then(|| value.to_owned())?
            }
            Self::Quoted => only(value, "-:.+TABCDEFabcdef").then(|| literal(value))?,
            // As many digits as always read back the same.
            Self::Float => format!(
                "{:.16E}",
                f64::from_be_bytes(bytes(value)?.try_into().ok()?)
            ),
            Self::Real => format!("{:.8E}", f32::from_be_bytes(bytes(value)?.try_into().ok()?)),
            Self::Text => text(&units(value)?),
            // Style 1 keeps the white space between its marks.
            Self::Xml => format!("CONVERT(xml, {}, 1)", text(&units(value)?)),
            Self::Binary => bytes(value).map(|_| value.to_owned())?,
            Self::Clr(kind) => {
                bytes(value)?;
                format!("CONVERT([sys].[{kind}], {value})")
            }
        })
    }
}

/// The bytes of a `0x…`.
fn bytes(value: &str) -> Option<Vec<u8>> {
    let digits = value.strip_prefix("0x")?.as_bytes();
    let pairs = digits.chunks(2).map(|pair| match pair {
        [high, low] => {
            let digit = |byte: u8| char::from(byte).to_digit(16);
            u8::try_from(digit(*high)? * 16 + digit(*low)?).ok()
        }
        _ => None,
    });
    pairs.collect()
}

/// The UTF-16 of a text's bytes, as the server keeps it.
pub(super) fn units(value: &str) -> Option<Vec<u16>> {
    let bytes = bytes(value)?;
    let (pairs, []) = bytes.as_chunks::<2>() else {
        return None;
    };
    Some(pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect())
}

/// A text as an expression of a single line, whoever reads the script: its
/// control characters and line breaks by number, and nothing that sqlcmd takes
/// for a variable. By its bytes when it isn't valid UTF-16, has a `NUL` or
/// would take too many pieces: the server limits how deep an expression goes.
pub(super) fn text(units: &[u16]) -> String {
    const MOST_PIECES: usize = 100;
    let by_number = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let whole = String::from_utf16(units).ok();
    let whole = whole.filter(|text| !text.contains('\0'));
    let mut pieces = Vec::new();
    if let Some(text) = &whole {
        let mut from = 0;
        for (at, c) in text.char_indices() {
            if by_number(c) {
                if from < at {
                    pieces.push(literal(&text[from..at]));
                }
                pieces.push(format!("NCHAR({})", u32::from(c)));
                from = at + c.len_utf8();
            } else if c == '$' && text[at + 1..].starts_with('(') {
                pieces.push(literal(&text[from..=at]));
                from = at + 1;
            }
            if pieces.len() > MOST_PIECES {
                break;
            }
        }
        if from < text.len() || pieces.is_empty() {
            pieces.push(literal(&text[from..]));
        }
    }
    if pieces.is_empty() || pieces.len() > MOST_PIECES {
        let hex: String = units
            .iter()
            .map(|unit| format!("{:04X}", unit.swap_bytes()))
            .collect();
        return format!("CONVERT(nvarchar(max), 0x{hex})");
    }
    if pieces.len() > 1 {
        // Joined, they would be cut at 4,000 characters if none was a `max`.
        pieces[0] = format!("CONVERT(nvarchar(max), {})", pieces[0]);
    }
    pieces.join(" + ")
}

/// A value that didn't come as its query asks: by its place in the rows given,
/// without a column when the row hasn't as many as were asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable {
    pub row: usize,
    pub column: Option<usize>,
}

/// A table's rows on their way to `INSERT`s. Every text it gives ends where a
/// batch does, so the script can stop after any of them.
#[derive(Debug)]
pub struct TableData {
    /// Quoted, without its database.
    table: String,
    select: String,
    header: String,
    masked: Vec<String>,
    columns: Vec<Column>,
    identity: bool,
    /// The `INSERT` being filled.
    statement: String,
    filled: usize,
    total: u64,
}

#[derive(Debug)]
struct Column {
    name: String,
    form: Form,
    /// The `NULL` of an `INSERT`'s first row. The column's type comes from all
    /// of its values there, and a number, as `NULL` alone may be, isn't made a
    /// date, a GUID or one of the others in quotes or bytes.
    null: String,
    /// Of a `varchar` that hasn't had any but ASCII: the server turns what
    /// another code page lacks into `?` without a word.
    code_page: Option<String>,
}

/// SQL Server's limit in an `INSERT`.
const MOST_ROWS: usize = 1_000;
/// An `INSERT` ends after the row that passes it.
pub(super) const MOST_BYTES: usize = 256 * 1024;

/// Why a table's rows aren't in the script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoData {
    /// The login doesn't see one of its columns.
    HiddenColumn,
    /// A column whose values can't be written whole, and its type; `None` for
    /// a type of its own.
    Type {
        column: String,
        kind: Option<String>,
    },
    /// The login doesn't see it, or every column is the server's to fill.
    Nothing,
    /// It would have the masks of these columns instead of their values.
    Masked(Vec<String>),
    /// A security policy hides rows.
    Filtered,
    /// Without `VIEW DEFINITION` in the database, nobody knows whether one does.
    MaybeFiltered,
}

impl fmt::Display for NoData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HiddenColumn => f.write_str("a column isn't visible"),
            Self::Type { column, kind } => {
                let kind = kind.as_deref().unwrap_or("a type of its own");
                write!(f, "{column} is {kind}, which can't be written whole")
            }
            Self::Nothing => f.write_str("it isn't visible, or none of its columns takes a value"),
            Self::Masked(columns) => write!(
                f,
                "this login only reads the mask of {}",
                columns.join(", ")
            ),
            Self::Filtered => f.write_str("a security policy may hide some of its rows"),
            Self::MaybeFiltered => f.write_str(
                "without VIEW DEFINITION in the database, it isn't known whether a security \
                 policy hides rows",
            ),
        }
    }
}

impl TableData {
    /// `rows`: the answer to [`columns_query`]. `created`: the script makes the
    /// table, where a temporal table's period is two columns like any other.
    pub fn new(
        database: &str,
        schema: &str,
        table: &str,
        rows: &ResultSet,
        created: bool,
    ) -> Result<Self, NoData> {
        let (mut columns, mut read) = (Vec::new(), Vec::new());
        let (mut without, mut masked) = (Vec::new(), Vec::new());
        let mut key = BTreeMap::new();
        let mut identity = false;
        for row in &rows.rows {
            let name = ident(cell(row, 0).ok_or(NoData::HiddenColumn)?);
            if let Some(at) = cell(row, 8).and_then(|at| at.parse::<u32>().ok()) {
                key.insert(at, format!("t.{name}"));
            }
            let kind = cell(row, 1).unwrap_or_default();
            let generated = !created && cell(row, 5).is_some_and(|kind| kind != "0");
            if flag(row, 3) || flag(row, 4) || generated || kind == "timestamp" {
                without.push(name);
                continue;
            }
            let Some((form, style)) = Form::of(kind) else {
                return Err(NoData::Type {
                    column: one_line(&name),
                    kind: cell(row, 1).map(str::to_owned),
                });
            };
            identity |= flag(row, 2);
            if flag(row, 6) {
                masked.push(one_line(&name));
            }
            read.push(format!("{} AS {name}", form.read(style, &name)));
            let code_page = matches!(kind, "char" | "varchar" | "text")
                .then(|| cell(row, 7).unwrap_or("0").to_owned());
            columns.push(Column {
                name,
                null: match form {
                    Form::Quoted | Form::Xml | Form::Clr(_) => format!("CAST(NULL AS {kind})"),
                    _ => "NULL".to_owned(),
                },
                form,
                code_page,
            });
        }
        if columns.is_empty() {
            return Err(NoData::Nothing);
        }
        let own = qualified(schema, table);
        let mut header = format!("-- Data of {}\n", one_line(&own));
        for (names, words) in [
            (&without, "Not here, as the server fills them"),
            (
                &masked,
                "Masked: without the UNMASK permission, what is here is the mask, not the value",
            ),
        ] {
            if !names.is_empty() {
                header.push_str(&format!("-- {words}: {}\n", one_line(&names.join(", "))));
            }
        }
        if identity {
            header.push_str(&identity_insert(&own, "ON"));
        }
        // With its table's name: alone it would be the converted column.
        let key: Vec<_> = key.into_values().collect();
        let order = match key.join(", ") {
            key if key.is_empty() => key,
            key => format!("\nORDER BY {key}"),
        };
        Ok(Self {
            select: format!(
                "SELECT {}\nFROM {}.{own} AS t{order};",
                read.join(",\n    "),
                ident(database)
            ),
            header,
            masked,
            table: own,
            columns,
            identity,
            statement: String::new(),
            filled: 0,
            total: 0,
        })
    }

    /// `[schema].[name]`.
    pub fn table(&self) -> &str {
        &self.table
    }

    /// The query for the whole table, whose rows go to [`rows`](Self::rows) as
    /// they come. A single one: reading by pages would skip or repeat rows
    /// when the table changes.
    pub fn select(&self) -> &str {
        &self.select
    }

    /// The columns that are read as their mask: the login doesn't have the
    /// `UNMASK` permission, or it isn't known.
    pub fn masked(&self) -> &[String] {
        &self.masked
    }

    pub fn header(&self) -> &str {
        &self.header
    }

    /// The `INSERT`s that these rows complete; the last ones wait for more, or
    /// for the [`footer`](Self::footer). After an error the table can't go on.
    pub fn rows(&mut self, rows: &[Vec<Option<String>>]) -> Result<String, Unreadable> {
        let mut text = String::new();
        for (at, row) in rows.iter().enumerate() {
            let unreadable = |column| Unreadable { row: at, column };
            if row.len() != self.columns.len() {
                return Err(unreadable(None));
            }
            let mut values = Vec::with_capacity(row.len());
            for (place, (column, value)) in self.columns.iter_mut().zip(row).enumerate() {
                let Some(value) = value else {
                    let first = self.filled == 0;
                    values.push(if first { &*column.null } else { "NULL" }.to_owned());
                    continue;
                };
                let written = column.form.write(value);
                values.push(written.ok_or(unreadable(Some(place)))?);
                if column.code_page.is_some() && !is_ascii(value) {
                    text.push_str(&column.keeps_text(&self.table));
                }
            }
            if self.filled == 0 {
                let names: Vec<_> = self.columns.iter().map(|column| &*column.name).collect();
                self.statement =
                    format!("INSERT INTO {} ({}) VALUES\n", self.table, names.join(", "));
            } else {
                self.statement.push_str(",\n");
            }
            self.statement.push_str(&format!("({})", values.join(", ")));
            self.filled += 1;
            self.total += 1;
            if self.filled == MOST_ROWS || self.statement.len() > MOST_BYTES {
                text.push_str(&self.finished());
            }
        }
        Ok(text)
    }

    /// The `INSERT` with the rows it has; empty without any.
    fn finished(&mut self) -> String {
        if std::mem::take(&mut self.filled) == 0 {
            return String::new();
        }
        format!("{};\nGO\n", std::mem::take(&mut self.statement))
    }

    pub fn footer(&mut self) -> String {
        let mut text = self.finished();
        if self.identity {
            text.push_str(&identity_insert(&self.table, "OFF"));
        }
        let table = one_line(&self.table);
        text.push_str(&format!("-- Rows of {table}: {}\n", self.total));
        text
    }

    /// The rows given so far.
    pub fn total(&self) -> u64 {
        self.total
    }
}

fn identity_insert(table: &str, state: &str) -> String {
    format!("SET IDENTITY_INSERT {table} {state};\nGO\n")
}

/// Whether a text's bytes are all of ASCII characters.
fn is_ascii(value: &str) -> bool {
    units(value).is_some_and(|units| units.iter().all(|unit| *unit < 0x80))
}

impl Column {
    /// Stops the script where this column would lose characters. Once.
    fn keeps_text(&mut self, table: &str) -> String {
        let Some(code_page) = self.code_page.take() else {
            return String::new();
        };
        // `nvarchar`, `nchar` and `ntext`, and a UTF-8 `varchar`, take any.
        stop_if(
            &format!(
                "NOT EXISTS (SELECT 1 FROM sys.columns\n    \
                 WHERE object_id = OBJECT_ID({}) AND QUOTENAME(name) = {}\n    \
                 AND (system_type_id IN (99, 231, 239)\n    \
                 OR COLLATIONPROPERTY(collation_name, 'CodePage') IN ({code_page}, 65001)))",
                literal(table),
                literal(&self.name)
            ),
            "%s has another code page here, and would lose characters",
            &format!("{table}.{}", self.name),
        )
    }
}
