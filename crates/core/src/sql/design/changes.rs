//! What a person changes in a design, and the types a column can take.

use std::collections::BTreeMap;

use super::{Alias, Column, Design};
use crate::sql::ident;
use crate::sql::qualified;
use crate::sql::tokens::{Kind, Token, tokens};

/// A column's type, as a script declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub text: String,
    /// What it is under its alias. `None` for one this module doesn't know,
    /// which only an existing column can have.
    pub(super) base: Option<Base>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Base {
    pub name: &'static str,
    pub size: Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Size {
    None,
    /// Characters, or bytes when it isn't `nchar` or `nvarchar`.
    Length(u32),
    Max,
    /// Precision and scale.
    Decimal(u32, u32),
    /// The decimals its seconds keep.
    Seconds(u32),
}

/// Why a text isn't a type a column can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadType {
    /// Neither the server's nor one of the database's own.
    Unknown,
    /// `nvarchar` alone is one character long, which nobody wants.
    NeedsLength,
    /// From 1 to this, or `max` if it takes it.
    Length { most: u32, max: bool },
    /// Precision from 1 to 38, and no more decimals than that.
    Precision,
    /// From 0 to 7 decimals in its seconds.
    Seconds,
    /// This type takes nothing between parentheses.
    TakesNone,
}

/// The usual types, to pick from.
pub fn types() -> &'static [&'static str] {
    &[
        "int",
        "bigint",
        "smallint",
        "tinyint",
        "bit",
        "decimal(18,2)",
        "money",
        "float",
        "nvarchar(50)",
        "nvarchar(max)",
        "varchar(50)",
        "varchar(max)",
        "nchar(10)",
        "char(10)",
        "date",
        "datetime2(7)",
        "datetime",
        "datetimeoffset(7)",
        "time(7)",
        "uniqueidentifier",
        "varbinary(max)",
        "xml",
        "rowversion",
    ]
}

/// Types that take no arguments. `timestamp` and `integer` are other names.
const PLAIN: &[&str] = &[
    "bigint",
    "bit",
    "date",
    "datetime",
    "geography",
    "geometry",
    "hierarchyid",
    "image",
    "int",
    "money",
    "ntext",
    "real",
    "rowversion",
    "smalldatetime",
    "smallint",
    "smallmoney",
    "sql_variant",
    "sysname",
    "text",
    "tinyint",
    "uniqueidentifier",
    "xml",
];

/// Reads a type as it is typed: `nvarchar(50)`, `decimal(10, 2)`,
/// `varchar(max)`, or the name of one of `aliases` with or without its schema.
/// What it leaves unsaid (`decimal`, `datetime2`) is said in the answer.
pub fn valid_type(text: &str, aliases: &[Alias]) -> Result<Declared, BadType> {
    let tokens = tokens(text);
    let name_ends = tokens.iter().position(|token| token.symbol("("));
    let (name, arguments) = tokens.split_at(name_ends.unwrap_or(tokens.len()));
    if let [name] = name
        && let Some(base) = server_type(name, arguments)
    {
        let base = base?;
        return Ok(Declared {
            text: base.text(),
            base: Some(base),
        });
    }
    let is = |token: &Token, name: &str| match token.kind {
        Kind::Quoted => token.text.to_lowercase() == ident(name).to_lowercase(),
        _ => token.text.to_lowercase() == name.to_lowercase(),
    };
    let mut found = aliases.iter().filter(|alias| match name {
        [name] => is(name, &alias.name),
        [schema, dot, name] => {
            is(schema, &alias.schema) && dot.symbol(".") && is(name, &alias.name)
        }
        _ => false,
    });
    let (Some(alias), None) = (found.next(), found.next()) else {
        return Err(BadType::Unknown);
    };
    if !arguments.is_empty() {
        return Err(BadType::TakesNone);
    }
    Ok(Declared {
        text: qualified(&alias.schema, &alias.name),
        base: valid_type(&alias.base, &[])?.base,
    })
}

/// `None` when the name isn't one of the server's.
fn server_type(name: &Token, arguments: &[Token]) -> Option<Result<Base, BadType>> {
    let name = name.text.trim_start_matches('[').trim_end_matches(']');
    let name = name.to_ascii_lowercase();
    let name = match name.as_str() {
        "integer" => "int",
        "timestamp" => "rowversion",
        name => name,
    };
    let words = match arguments {
        [] => Some(Vec::new()),
        [open, inside @ .., close] if open.symbol("(") && close.symbol(")") => {
            let words = inside.iter().enumerate().map(|(at, token)| {
                let fits = (at % 2 == 0) == (token.kind == Kind::Word);
                (fits && (at % 2 == 0 || token.symbol(","))).then_some(token.text)
            });
            let words: Option<Vec<_>> = words.collect();
            words.filter(|words| words.len() % 2 == 1)
        }
        _ => None,
    };
    // `None` for one that isn't a number, or for arguments badly written.
    let numbers: Option<Vec<u32>> = words.as_ref().and_then(|words| {
        words
            .iter()
            .step_by(2)
            .map(|word| word.parse().ok())
            .collect()
    });
    let base = |name, size| Some(Ok(Base { name, size }));

    if let Some(name) = PLAIN.iter().find(|known| **known == name) {
        return match arguments {
            [] => base(name, Size::None),
            _ => Some(Err(BadType::TakesNone)),
        };
    }
    for (known, most, max) in [
        ("char", 8000, false),
        ("varchar", 8000, true),
        ("nchar", 4000, false),
        ("nvarchar", 4000, true),
        ("binary", 8000, false),
        ("varbinary", 8000, true),
    ] {
        if known == name {
            let is_max =
                matches!(words.as_deref(), Some([word]) if word.eq_ignore_ascii_case("max"));
            return match numbers.as_deref() {
                _ if max && is_max => base(known, Size::Max),
                Some([]) => Some(Err(BadType::NeedsLength)),
                Some([length]) if (1..=most).contains(length) => base(known, Size::Length(*length)),
                _ => Some(Err(BadType::Length { most, max })),
            };
        }
    }
    for known in ["decimal", "numeric"] {
        if known == name {
            let (precision, scale) = match numbers.as_deref() {
                Some([]) => (18, 0),
                Some([precision]) => (*precision, 0),
                Some([precision, scale]) => (*precision, *scale),
                _ => return Some(Err(BadType::Precision)),
            };
            return if (1..=38).contains(&precision) && scale <= precision {
                base(known, Size::Decimal(precision, scale))
            } else {
                Some(Err(BadType::Precision))
            };
        }
    }
    for known in ["time", "datetime2", "datetimeoffset"] {
        if known == name {
            return match numbers.as_deref() {
                Some([]) => base(known, Size::Seconds(7)),
                Some([scale]) if *scale <= 7 => base(known, Size::Seconds(*scale)),
                _ => Some(Err(BadType::Seconds)),
            };
        }
    }
    // The server keeps only two: up to 24 bits is a `real`.
    if name != "float" {
        return None;
    }
    match numbers.as_deref() {
        Some([]) => base("float", Size::None),
        Some([1..=24]) => base("real", Size::None),
        Some([25..=53]) => base("float", Size::None),
        _ => Some(Err(BadType::Length {
            most: 53,
            max: false,
        })),
    }
}

impl Base {
    pub fn text(&self) -> String {
        let name = self.name;
        match self.size {
            Size::None => name.into(),
            Size::Length(length) => format!("{name}({length})"),
            Size::Max => format!("{name}(max)"),
            Size::Decimal(precision, scale) => format!("{name}({precision},{scale})"),
            Size::Seconds(scale) => format!("{name}({scale})"),
        }
    }
}

impl Declared {
    pub(super) fn unknown(text: String) -> Self {
        Self { text, base: None }
    }

    pub(super) fn is_rowversion(&self) -> bool {
        self.base.is_some_and(|base| base.name == "rowversion")
    }
}

/// What changes in one of the table's columns; `None` in what stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edit {
    pub name: Option<String>,
    pub declared: Option<Declared>,
    pub nullable: Option<bool>,
    /// `Some(None)`: without one.
    pub default: Option<Option<String>>,
    /// Give its default to the rows with `NULL`, now that it won't take it.
    /// Never on by itself.
    pub fill_nulls: bool,
    /// The rest is empty then.
    pub dropped: bool,
}

/// A new column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    pub name: String,
    pub declared: Declared,
    pub nullable: bool,
    pub default: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub changed: usize,
    pub dropped: usize,
    pub added: usize,
    pub renames_table: bool,
}

/// What a person did to a design and isn't in the table yet. Columns go by
/// their place in it. Giving one back what it had removes that change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    columns: BTreeMap<usize, Edit>,
    added: BTreeMap<usize, Added>,
    /// Columns added so far, undone or not: one's number is never another's.
    next: usize,
    table: Option<String>,
}

impl Changes {
    pub fn rename(&mut self, design: &Design, column: usize, name: &str) {
        self.change(design, column, |was, edit| {
            edit.name = (name != was.name).then(|| name.to_owned());
        });
    }

    pub fn set_type(&mut self, design: &Design, column: usize, declared: Declared) {
        self.change(design, column, |was, edit| {
            edit.declared = (declared.text != was.declared.text).then_some(declared);
        });
    }

    pub fn set_nullable(&mut self, design: &Design, column: usize, nullable: bool) {
        self.change(design, column, |was, edit| {
            edit.nullable = (nullable != was.nullable).then_some(nullable);
        });
    }

    /// `None` to be without one.
    pub fn set_default(&mut self, design: &Design, column: usize, default: Option<String>) {
        self.change(design, column, |was, edit| {
            // One whose text isn't known can still be taken away.
            let same = match &was.default {
                None => default.is_none(),
                Some(was) => default.is_some() && was.definition == default,
            };
            edit.default = (!same).then_some(default);
        });
    }

    /// Only for a column that stops taking `NULL`.
    pub fn fill_nulls(&mut self, design: &Design, column: usize, fill: bool) {
        self.change(design, column, |_, edit| edit.fill_nulls = fill);
    }

    /// Its other changes are forgotten.
    pub fn drop_column(&mut self, design: &Design, column: usize) {
        self.columns.remove(&column);
        self.change(design, column, |_, edit| edit.dropped = true);
    }

    fn change(&mut self, design: &Design, at: usize, change: impl FnOnce(&Column, &mut Edit)) {
        let Some(column) = design.columns.get(at) else {
            return;
        };
        let edit = self.columns.entry(at).or_default();
        if edit.dropped {
            return;
        }
        change(column, edit);
        edit.fill_nulls &= edit.nullable == Some(false);
        if *edit == Edit::default() {
            self.columns.remove(&at);
        }
    }

    /// The column as it was, dropped or changed.
    pub fn undo_column(&mut self, column: usize) {
        self.columns.remove(&column);
    }

    pub fn add(&mut self, column: Added) -> usize {
        let at = self.next;
        self.next += 1;
        self.added.insert(at, column);
        at
    }

    /// One already added, to change it.
    pub fn added_mut(&mut self, at: usize) -> Option<&mut Added> {
        self.added.get_mut(&at)
    }

    pub fn undo_added(&mut self, at: usize) {
        self.added.remove(&at);
    }

    pub fn rename_table(&mut self, design: &Design, name: &str) {
        self.table = (name != design.table).then(|| name.to_owned());
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty() && self.added.is_empty() && self.table.is_none()
    }

    pub fn counts(&self) -> Counts {
        let dropped = self.columns.values().filter(|edit| edit.dropped).count();
        Counts {
            changed: self.columns.len() - dropped,
            dropped,
            added: self.added.len(),
            renames_table: self.table.is_some(),
        }
    }

    pub fn edit(&self, column: usize) -> Option<&Edit> {
        self.columns.get(&column)
    }

    /// In the order they were added, with their number.
    pub fn added(&self) -> impl Iterator<Item = (usize, &Added)> {
        self.added.iter().map(|(at, column)| (*at, column))
    }

    /// The table's new name.
    pub fn table_name(&self) -> Option<&str> {
        self.table.as_deref()
    }

    /// The changed and dropped columns of `design`, in its order.
    pub(super) fn edits<'a>(
        &'a self,
        design: &'a Design,
    ) -> impl Iterator<Item = (usize, &'a Column, &'a Edit)> {
        let edits = self.columns.iter();
        edits.filter_map(|(at, edit)| Some((*at, design.columns.get(*at)?, edit)))
    }

    /// Whether they were made on another design.
    pub(super) fn other(&self, design: &Design) -> bool {
        let last = self.columns.last_key_value();
        last.is_some_and(|(at, _)| *at >= design.columns.len())
    }
}
