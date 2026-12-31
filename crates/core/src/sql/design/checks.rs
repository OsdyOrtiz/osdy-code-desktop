//! Questions for the table's data: how many of its values a change would
//! refuse or spoil. They only read.

use super::changes::{Base, Size};
use super::warnings::{Altered, Family, altered, family, unicode};
use super::{Changes, Design, Severity, Warning, warnings};
use crate::sql::results::ResultSet;
use crate::sql::table_script::cell;
use crate::sql::{ident, qualified};

/// The rows a check reads at most: in a larger table, it only sees some.
pub const SCANNED: u64 = 10_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meaning {
    /// `NULL` where there can't be.
    Null,
    /// Longer than this many characters (bytes, when the type isn't
    /// `nchar` or `nvarchar`), without the spaces a `char` ends in.
    TooLong(u32),
    /// Not of the new type: letters in a number, a date that doesn't exist, a
    /// number out of its range.
    DoesNotConvert,
    /// It converts to something else: rounded, without its time, a `?` for a
    /// letter.
    Changes,
    /// Empty texts, which become 0 or the first of January of 1900.
    Blank,
}

/// A query for one number. It names the database, so it can run on any
/// connection: better one whose current database is `master`, as `TRY_CONVERT`
/// needs a compatibility level of 110.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub sql: String,
    pub for_column: String,
    pub meaning: Meaning,
    /// Whether it reads all of the table. When not, only [`SCANNED`] rows, and
    /// finding none doesn't prove there is none.
    pub whole: bool,
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub column: String,
    pub meaning: Meaning,
    /// How many values; it can be 0.
    pub count: u64,
    /// For [`Meaning::TooLong`], the longest there is.
    pub longest: Option<u64>,
    pub whole: bool,
}

impl Finding {
    /// `LosesData` when the server would keep something else without a word;
    /// `Careful` when it would refuse, and then nothing changes.
    pub fn severity(&self) -> Severity {
        match self.meaning {
            _ if self.count == 0 => Severity::Info,
            Meaning::Null | Meaning::TooLong(_) | Meaning::DoesNotConvert => Severity::Careful,
            Meaning::Changes | Meaning::Blank => Severity::LosesData,
        }
    }
}

impl Finding {
    /// Whether the server refuses the change because of it, and changes nothing.
    pub fn refuses(&self) -> bool {
        self.severity() == Severity::Careful
    }
}

/// The [`warnings`] that `findings` don't answer better, as of when the data was
/// read: rows can change before the script runs. That values may change goes
/// only when a look at all of them found none that does; that they may not fit,
/// or be `NULL`, also when some was counted.
pub fn unanswered(design: &Design, changes: &Changes, findings: &[Finding]) -> Vec<Warning> {
    let altered = altered(design, changes);
    let answered = |warning: &Warning| {
        let (Warning::ChangesValues { column, .. }
        | Warning::MayNotFit { column, .. }
        | Warning::ForbidsNull { column }) = warning
        else {
            return false;
        };
        let of = |meaning: fn(&Meaning) -> bool| {
            let of_column = findings.iter().filter(|one| one.column == *column);
            of_column.filter(move |one| meaning(&one.meaning))
        };
        let none = |meaning| of(meaning).any(|one| one.whole && one.count == 0);
        let some = |meaning| of(meaning).any(|one| one.count > 0);
        let null = |of: &Meaning| *of == Meaning::Null;
        let long = |of: &Meaning| matches!(of, Meaning::TooLong(_));
        let other = |of: &Meaning| *of == Meaning::DoesNotConvert;
        if matches!(warning, Warning::ForbidsNull { .. }) {
            return none(null) || some(null);
        }
        let mut changed = altered.iter();
        let Some(altered) = changed.find(|altered| altered.column.name == *column) else {
            return false;
        };
        let Some(conversion) = &altered.conversion else {
            return false;
        };
        match warning {
            Warning::ChangesValues { .. } => {
                let bases = altered.column.declared.base.zip(altered.to.base);
                let all = bases.is_some_and(|(from, to)| finds_all(from, to));
                (!conversion.changes || all && none(|of| *of == Meaning::Changes))
                    && (!conversion.blank || none(|of| *of == Meaning::Blank))
            }
            _ => {
                let fits = (!conversion.cuts || none(long)) && (!conversion.fails || none(other));
                fits || some(long) || some(other)
            }
        }
    };
    let found = warnings(design, changes).into_iter();
    found.filter(|warning| !answered(warning)).collect()
}

impl Check {
    /// From the answer to its `sql`; `None` when it isn't one.
    pub fn parse(&self, rows: &ResultSet) -> Option<Finding> {
        let row = rows.rows.first()?;
        // A sum of no rows is `NULL`.
        let number = |at| match row.get(at)? {
            None => Some(0),
            Some(_) => cell(row, at)?.parse().ok(),
        };
        let longest = matches!(self.meaning, Meaning::TooLong(_));
        Some(Finding {
            column: self.for_column.clone(),
            meaning: self.meaning,
            count: number(0)?,
            longest: if longest { Some(number(1)?) } else { None },
            whole: self.whole,
        })
    }
}

/// What to ask before `changes`: only what can go wrong for each column.
pub fn checks(design: &Design, changes: &Changes) -> Vec<Check> {
    if design.rows == Some(0) {
        return Vec::new();
    }
    let table = format!(
        "{}.{}",
        ident(&design.database),
        qualified(&design.schema, &design.table)
    );
    let whole = design.rows.is_some_and(|rows| rows <= SCANNED);
    let mut found = Vec::new();
    for (_, column, edit) in changes.edits(design) {
        let mut ask = |meaning, what: &str, condition: Option<String>| {
            let name = ident(&column.name);
            let from = if whole {
                table.clone()
            } else {
                format!("(SELECT TOP ({SCANNED}) {name} FROM {table}) AS t")
            };
            let mut sql = format!("SELECT {what}\nFROM {from}");
            if let Some(condition) = condition {
                sql.push_str(&format!("\nWHERE {condition}"));
            }
            sql.push(';');
            found.push(Check {
                sql,
                for_column: column.name.clone(),
                meaning,
                whole,
            });
        };
        const COUNT: &str = "COUNT_BIG(*) AS found";
        let c = &ident(&column.name);
        let Some(altered) = Altered::new(column, edit) else {
            continue;
        };
        if altered.forbids_null() && !edit.fill_nulls {
            ask(Meaning::Null, COUNT, Some(format!("{c} IS NULL")));
        }
        let (Some(from), Some(to)) = (column.declared.base, altered.to.base) else {
            continue;
        };
        let Some(conversion) = altered.conversion.filter(|_| altered.retyped) else {
            continue;
        };
        if conversion.cuts
            && let Some(limit) = limit(to)
        {
            let length = text_length(c, from, to);
            ask(
                Meaning::TooLong(limit),
                &format!(
                    "SUM(CASE WHEN {length} > {limit} THEN CONVERT(bigint, 1) ELSE 0 END) AS found,\n    \
                     MAX(ISNULL({length}, 0)) AS longest"
                ),
                None,
            );
        }
        let new = format!("TRY_CONVERT({}, {c})", to.text());
        if conversion.fails {
            ask(
                Meaning::DoesNotConvert,
                COUNT,
                Some(format!("{c} IS NOT NULL AND {new} IS NULL")),
            );
        }
        if conversion.changes
            && let Some(condition) = differs(c, &new, from, to)
        {
            ask(Meaning::Changes, COUNT, Some(condition));
        }
        if conversion.blank {
            ask(Meaning::Blank, COUNT, Some(format!("{c} = ''")));
        }
    }
    found
}

/// The columns whose values are filled with spaces, and the type that does it:
/// a text of a fixed length, longer than what it had.
pub fn filled(design: &Design, changes: &Changes) -> Vec<(String, String)> {
    let fixed = |base: Base| matches!(base.name, "char" | "nchar");
    let altered = altered(design, changes).into_iter();
    let filled = altered.filter(|altered| {
        let bases = altered.column.declared.base.zip(altered.to.base);
        altered.retyped
            && altered.conversion.is_some()
            && bases
                .is_some_and(|(from, to)| fixed(to) && !(fixed(from) && limit(from) >= limit(to)))
    });
    filled
        .map(|altered| (altered.column.name.clone(), altered.to.text.clone()))
        .collect()
}

/// What a text or binary type keeps at most, `None` for `max`.
fn limit(to: Base) -> Option<u32> {
    match to.size {
        Size::Length(length) => Some(length),
        Size::None if to.name == "sysname" => Some(128),
        _ => None,
    }
}

/// How long a value is as the new type, without its limit. A `char` is full of
/// spaces up to its length, and the server cuts them without a word.
fn text_length(column: &str, from: Base, to: Base) -> String {
    let value = match from.name {
        "char" | "nchar" => format!("RTRIM({column})"),
        _ => column.to_owned(),
    };
    if unicode(to) {
        format!("DATALENGTH(CONVERT(nvarchar(max), {value})) / 2")
    } else {
        let bare = if family(to) == Family::Text {
            "varchar"
        } else {
            "varbinary"
        };
        format!("DATALENGTH(CONVERT({bare}(max), {value}))")
    }
}

/// Whether [`differs`] sees every value that changes. Not a text it can't read
/// as the wider type it compares with, nor the thousandths of a `datetime`; nor
/// a number that becomes a day, which goes back to the same one.
fn finds_all(from: Base, to: Base) -> bool {
    use Family::{Approximate, Exact, Moment, Other, Text, Whole};
    !matches!(
        (family(from), family(to)),
        (Text, Exact | Approximate | Moment | Other) | (Whole | Exact | Approximate, Moment)
    )
}

/// The condition for a value to come out as something else: by going there and
/// back, or for a text, by a type that keeps more. `None` when there is no way
/// to tell.
fn differs(column: &str, new: &str, from: Base, to: Base) -> Option<String> {
    let all = |inner: &str| format!("CONVERT(varbinary(max), CONVERT(nvarchar(max), {inner}))");
    match (family(from), family(to)) {
        // Byte by byte: a collation can take a `?` for what it doesn't know.
        (Family::Text | Family::OldText, Family::Text) => Some(format!(
            "{} <> {}",
            all(&format!("CONVERT(varchar(max), {column})")),
            all(column)
        )),
        // It reads 36 characters, or 38 when the first is a brace, and cuts
        // what follows, spaces too. In bytes: a comparison ignores those.
        (Family::Text, Family::Guid) => {
            let value = match from.name {
                "char" | "nchar" => format!("RTRIM({column})"),
                _ => column.to_owned(),
            };
            Some(format!(
                "{new} IS NOT NULL\n    \
                 AND DATALENGTH(CONVERT(nvarchar(max), {value})) \
                 > CASE LEFT({column}, 1) WHEN '{{' THEN 76 ELSE 72 END"
            ))
        }
        (Family::Text, Family::Whole) => {
            let words = match to.name {
                "bit" => format!("\n    AND LOWER({column}) NOT IN ('true', 'false')"),
                _ => String::new(),
            };
            Some(format!(
                "{column} <> '' AND LTRIM({column}) <> CONVERT(nvarchar(20), {new}){words}"
            ))
        }
        (Family::Text, Family::Approximate | Family::Other) => None,
        (Family::Binary, Family::Binary) => {
            Some(format!("DATALENGTH({column}) < DATALENGTH({new})"))
        }
        (Family::Text, Family::Exact) => {
            Some(format!("TRY_CONVERT(decimal(38,19), {column}) <> {new}"))
        }
        (Family::Text, Family::Moment) => match to.name {
            "time" | "datetimeoffset" => None,
            // Its thousandths are never exact: only another day or hour counts.
            "datetime" => Some(format!(
                "TRY_CONVERT(datetime, TRY_CONVERT(datetime2, {column})) <> {new}"
            )),
            _ => Some(format!("TRY_CONVERT(datetime2, {column}) <> {new}")),
        },
        _ => {
            let back = format!("TRY_CONVERT({}, {new})", from.text());
            Some(format!(
                "{new} IS NOT NULL\n    AND ({back} IS NULL OR {back} <> {column})"
            ))
        }
    }
}
