//! A copy of a database with its personal data changed (ADR-0013): what each
//! column seems to hold ([`classify()`]), what can be done with it ([`offered`]),
//! the T-SQL that invents the new values ([`rules`]) and all that a run does,
//! batch by batch ([`script`]), in the order of [`run`].
//!
//! The samples are real data. They only live in a [`Sample`], whose `Debug`
//! hides them, and nothing else here keeps, returns or writes one.

use std::fmt;

use serde::{Deserialize, Serialize};

mod classify;
mod example;
mod left_out;
mod names;
pub mod rules;
pub mod run;
pub mod saved;
pub mod script;
mod shapes;
#[cfg(test)]
mod tests;
mod words;

pub use classify::{alike, classify};
pub use example::{Example, example};
pub use left_out::{Told, told};

/// The longest text the lists of real values take.
const MAX_TEXT: u32 = 400;
/// What is kept of each sampled text.
const SAMPLE_TEXT: usize = 200;

/// A column's type, by what matters here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataType {
    /// Its characters; `None` for `max`, `text` and `ntext`.
    Text(Option<u32>),
    /// Its largest value.
    Integer(u64),
    Decimal {
        precision: u8,
        scale: u8,
    },
    Money,
    Float,
    /// Any with a day in it.
    Date,
    Time,
    Bit,
    Guid,
    RowVersion,
    Binary,
    Xml,
    Json,
    /// `sql_variant`, the CLR types and whatever this app doesn't know.
    Opaque,
}

impl DataType {
    /// From `sys.columns`; `name` is the system's type, not an alias of it.
    pub fn new(name: &str, max_length: i32, precision: u8, scale: u8) -> Self {
        let length = u32::try_from(max_length).ok();
        match name.to_ascii_lowercase().as_str() {
            "char" | "varchar" => Self::Text(length),
            "nchar" | "nvarchar" | "sysname" => Self::Text(length.map(|bytes| bytes / 2)),
            "text" | "ntext" => Self::Text(None),
            "tinyint" => Self::Integer(u8::MAX.into()),
            "smallint" => Self::Integer(i16::MAX as u64),
            "int" => Self::Integer(i32::MAX as u64),
            "bigint" => Self::Integer(i64::MAX as u64),
            "decimal" | "numeric" => Self::Decimal { precision, scale },
            "money" | "smallmoney" => Self::Money,
            "float" | "real" => Self::Float,
            "date" | "datetime" | "datetime2" | "smalldatetime" | "datetimeoffset" => Self::Date,
            "time" => Self::Time,
            "bit" => Self::Bit,
            "uniqueidentifier" => Self::Guid,
            "timestamp" | "rowversion" => Self::RowVersion,
            "binary" | "varbinary" | "image" => Self::Binary,
            "xml" => Self::Xml,
            "json" => Self::Json,
            _ => Self::Opaque,
        }
    }
}

/// Some values of a column, as text. They are real: its `Debug` only counts
/// them.
#[derive(Clone, Default)]
pub struct Sample(Vec<Option<String>>);

impl Sample {
    /// One for each sampled row; what passes 200 characters is dropped.
    pub fn new(values: impl IntoIterator<Item = Option<String>>) -> Self {
        let cut = |text: String| match text.char_indices().nth(SAMPLE_TEXT) {
            Some((at, _)) => text[..at].to_owned(),
            None => text,
        };
        Self(values.into_iter().map(|value| value.map(cut)).collect())
    }

    fn rows(&self) -> usize {
        self.0.len()
    }

    /// The ones that say something, without the spaces around them.
    pub fn values(&self) -> Vec<&str> {
        let values = self.0.iter().flatten().map(|value| value.trim());
        values.filter(|value| !value.is_empty()).collect()
    }
}

/// By hand so a real value can't reach a log.
impl fmt::Debug for Sample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sample({} rows)", self.rows())
    }
}

#[derive(Debug, Clone)]
pub struct Column {
    pub name: String,
    pub data: DataType,
    pub nullable: bool,
    pub computed: bool,
    /// With Always Encrypted.
    pub encrypted: bool,
    /// The server looked at the whole table and it has no value: a sample
    /// without any doesn't say it.
    pub empty: bool,
    pub sample: Sample,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub schema: String,
    pub name: String,
    pub rows: u64,
    pub columns: Vec<Column>,
    /// The columns of each primary key, unique constraint and unique index.
    pub unique: Vec<Vec<usize>>,
}

/// A column by its place among the tables and in its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ColumnId {
    pub table: usize,
    pub column: usize,
}

/// Each column of a foreign key and the one it points to.
#[derive(Debug, Clone)]
pub struct ForeignKey(pub Vec<(ColumnId, ColumnId)>);

/// What a column seems to hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Person,
    Given,
    Surname,
    Company,
    Email,
    Phone,
    Identity,
    Account,
    Plate,
    Address,
    Ip,
    Birth,
    /// What someone earns, believes or suffers, where they are, how they look
    /// or what they open doors with.
    Sensitive,
    Username,
    FileName,
    FreeText,
    Json,
    Xml,
    Binary,
    /// It can't be looked into.
    Opaque,
    /// Nothing that looks like a person's.
    Nothing,
}

impl Kind {
    /// An English key for the app's `t()`, as the other texts here.
    pub fn label(self) -> &'static str {
        match self {
            Self::Person => "Person's name",
            Self::Given => "Given name",
            Self::Surname => "Surname",
            Self::Company => "Company name",
            Self::Email => "Email",
            Self::Phone => "Phone",
            Self::Identity => "Identity number",
            Self::Account => "Bank account or card",
            Self::Plate => "License plate or policy",
            Self::Address => "Address",
            Self::Ip => "IP address",
            Self::Birth => "Birth date",
            Self::Sensitive => "Private information",
            Self::Username => "User name",
            Self::FileName => "File name",
            Self::FreeText => "Free text",
            Self::Json => "JSON",
            Self::Xml => "XML",
            Self::Binary => "Binary",
            Self::Opaque => "Can't be read",
            Self::Nothing => "No signs",
        }
    }

    /// What is proposed for it; `None` when a person has to say.
    pub fn rule(self) -> Option<Rule> {
        Some(match self {
            Self::Person => Rule::Name,
            Self::Given => Rule::Given,
            Self::Surname => Rule::Surname,
            Self::Company => Rule::Company,
            Self::Email => Rule::Email,
            Self::Phone => Rule::Phone,
            Self::Identity | Self::Account | Self::Plate => Rule::Number,
            Self::Address => Rule::Address,
            Self::Ip => Rule::Empty,
            Self::Birth => Rule::Date,
            _ => return None,
        })
    }
}

/// What is done with a column. Its names are written in [`saved`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rule {
    /// A whole name: given name and surnames.
    Name,
    Given,
    Surname,
    Company,
    Email,
    Phone,
    Number,
    Address,
    Date,
    Fixed,
    Empty,
    Keep,
}

impl Rule {
    pub const ALL: [Self; 12] = [
        Self::Name,
        Self::Given,
        Self::Surname,
        Self::Company,
        Self::Email,
        Self::Phone,
        Self::Number,
        Self::Address,
        Self::Date,
        Self::Fixed,
        Self::Empty,
        Self::Keep,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Invented name",
            Self::Given => "Invented given name",
            Self::Surname => "Invented surname",
            Self::Company => "Invented company",
            Self::Email => "Invented email",
            Self::Phone => "Phone with the same format",
            Self::Number => "Number with the same format",
            Self::Address => "Invented address",
            Self::Date => "Shifted date",
            Self::Fixed => "Fixed text",
            Self::Empty => "Empty it",
            Self::Keep => "Leave as is",
        }
    }
}

/// Which of the three groups a column is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// Nothing starts until a person chooses.
    Undecided,
    /// A change is proposed, to be confirmed.
    Change(Rule),
    Stays,
}

/// Why a column is where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    NameAndSample,
    Sample,
    /// The name says something the sample doesn't confirm.
    OnlyName,
    Contradiction,
    /// Some values look like it, not most.
    SomeValues,
    FewValues,
    NoValues,
    FreeText,
    /// A user's or a file's name, which often has a person's.
    MayNameSomeone,
    Json,
    Xml,
    Binary,
    Unreadable,
    Encrypted,
    Sensitive,
    /// The rule for it doesn't fit in the type or repeats values.
    DoesNotFit,
    /// The ones tied by a foreign key don't say the same.
    KeyDisagrees,
    /// Another table's column with its name holds personal data.
    SameName,
    /// Dates under any name, of people's ages.
    LooksLikeBirths,
    /// Letters this app knows no name of.
    OtherScript,
    EmptyTable,
    ServerWrites,
    NoSigns,
}

impl Reason {
    pub fn text(self) -> &'static str {
        match self {
            Self::NameAndSample => "Its name and its sample say it.",
            Self::Sample => "Its sample says it, though its name doesn't.",
            Self::OnlyName => "Only its name says it: the sample doesn't look like it.",
            Self::Contradiction => "Its name says one thing and its sample another.",
            Self::SomeValues => "Part of the sample looks like it.",
            Self::FewValues => "The sample has too few values to tell.",
            Self::NoValues => "The sample has no values, but the table may have some.",
            Self::FreeText => "It is text written by hand: it may say anything about anyone.",
            Self::MayNameSomeone => "It may have someone's name inside.",
            Self::Json => "It keeps JSON, with several fields inside.",
            Self::Xml => "It keeps XML, with several fields inside.",
            Self::Binary => "It keeps files or bytes: the app can't see what they have inside.",
            Self::Unreadable => "The app can't read this type.",
            Self::Encrypted => "It is encrypted: the app can't read it.",
            Self::Sensitive => "It is private information: someone could be recognized by it.",
            Self::DoesNotFit => "It looks personal, but the usual change doesn't fit this column.",
            Self::KeyDisagrees => "The columns tied to it by a foreign key don't look the same.",
            Self::SameName => "A column with the same name in another table looks personal.",
            Self::LooksLikeBirths => "Most of its dates are old and spread, as birth dates are.",
            Self::OtherScript => "It has text in an alphabet the app knows no names of.",
            Self::EmptyTable => "It has no values in the whole table.",
            Self::ServerWrites => "The server writes it by itself.",
            Self::NoSigns => "Neither its name nor its sample look like a person's.",
        }
    }
}

/// What is known about a column. It never has a value of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: Kind,
    pub group: Group,
    pub reason: Reason,
    /// How many of the sampled values look like `kind`.
    pub matched: usize,
    /// How many had something.
    pub values: usize,
    /// What can be chosen for it: all of the ones tied to it can take it.
    pub rules: Vec<Rule>,
    /// The column it is decided with, tied by foreign keys.
    pub follows: Option<ColumnId>,
}

impl Finding {
    /// Whether it looks like someone's or the app can't tell: if it stays as it
    /// is, a person has to know.
    pub fn may_be_personal(&self) -> bool {
        self.group != Group::Stays
    }
}

/// The rules a column's type and constraints allow. `unique`: on its own, not
/// together with other columns.
pub fn offered(column: &Column, unique: bool) -> Vec<Rule> {
    let rules = Rule::ALL.into_iter();
    rules.filter(|rule| fits(*rule, column, unique)).collect()
}

fn fits(rule: Rule, column: &Column, unique: bool) -> bool {
    if column.computed || column.data == DataType::RowVersion {
        return rule == Rule::Keep;
    }
    if column.encrypted && rule != Rule::Empty {
        return false;
    }
    let data = column.data;
    let room = match data {
        DataType::Text(length) => length.unwrap_or(MAX_TEXT),
        _ => 0,
    };
    // The short forms repeat.
    let names = |short: u32, whole: u32| room >= if unique { whole } else { short };
    match rule {
        Rule::Keep => true,
        Rule::Empty => {
            !unique && (column.nullable || matches!(data, DataType::Text(_) | DataType::Binary))
        }
        Rule::Fixed => room > 0 && !unique,
        Rule::Name => names(words::GIVEN_ROOM, rules::NAME_ROOM),
        Rule::Given => !unique && room >= words::GIVEN_ROOM,
        Rule::Surname => !unique && room >= words::SURNAME_ROOM,
        Rule::Company => names(words::TRADE_ROOM, rules::COMPANY_ROOM),
        Rule::Address => names(rules::SHORT_ADDRESS_ROOM, rules::ADDRESS_ROOM),
        Rule::Email => room >= rules::EMAIL_ROOM,
        Rule::Phone => match data {
            DataType::Text(_) => true,
            DataType::Integer(max) => max >= shapes::SHORTEST_PHONE,
            DataType::Decimal { precision, scale } => precision >= 7 && scale == 0,
            _ => false,
        },
        Rule::Number => matches!(
            data,
            DataType::Text(_) | DataType::Integer(_) | DataType::Decimal { .. } | DataType::Money
        ),
        Rule::Date => data == DataType::Date && !unique,
    }
}
