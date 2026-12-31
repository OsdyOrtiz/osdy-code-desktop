//! Where the rows go: a new table with the file's columns, or one that is
//! there and what fills each of its columns. What someone chose of one stays
//! while they look at the other.

use gentle_core::sql::catalog::Node;
use gentle_core::sql::import::{
    Blank, DateOrder, Destination, Existing, Fill, Import, NewColumn, NewTable, NumberFormat,
    PrimaryKey, Proposal, Reading, Reason, Type,
};
use gpui_kit::component::input::InputState;
use gpui_kit::*;

use super::reading::Read;

/// What has to be asked of a column whose texts read in two ways.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    Numbers,
    Dates,
}

impl Which {
    /// The two ways, in the order they are offered.
    pub(super) fn readings(self) -> [Reading; 2] {
        let numbers = |format| Reading {
            numbers: Some(format),
            dates: None,
        };
        let dates = |order| Reading {
            numbers: None,
            dates: Some(order),
        };
        match self {
            Self::Numbers => [NumberFormat::Point, NumberFormat::Comma].map(numbers),
            Self::Dates => [DateOrder::DayMonth, DateOrder::MonthDay].map(dates),
        }
    }

    fn of(reading: Reading) -> Option<Self> {
        match reading {
            Reading {
                numbers: Some(_), ..
            } => Some(Self::Numbers),
            Reading { dates: Some(_), .. } => Some(Self::Dates),
            _ => None,
        }
    }

    /// Of a type as the server declares it; not of an alias.
    fn of_kind(kind: &str) -> Option<Self> {
        let name = kind.split('(').next().unwrap_or_default();
        match name {
            "tinyint" | "smallint" | "int" | "bigint" | "decimal" | "numeric" | "money"
            | "smallmoney" | "float" | "real" => Some(Self::Numbers),
            "date" | "datetime" | "smalldatetime" | "datetime2" | "datetimeoffset" => {
                Some(Self::Dates)
            }
            _ => None,
        }
    }
}

fn is_text(kind: &str) -> bool {
    let name = kind.split('(').next().unwrap_or_default();
    ["char", "varchar", "text", "nchar", "nvarchar", "ntext"].contains(&name)
}

/// One of the file's columns, as it goes to a new table.
#[derive(Debug, Clone)]
pub(super) struct Draft {
    /// The last one: of the values, or of how someone said they read.
    pub(super) proposal: Proposal,
    /// What was found before anyone said anything.
    found: Proposal,
    /// Someone said how it reads, or that it stays as text.
    answered: bool,
    pub(super) include: bool,
    pub(super) name: String,
    pub(super) kind: Type,
    pub(super) nullable: bool,
    /// In the primary key, when it is by columns.
    pub(super) in_key: bool,
    pub(super) reading: Reading,
    /// What an empty cell is in it, once it can't be `NULL`.
    pub(super) blank: Blank,
}

impl Draft {
    fn new(name: &str, proposal: &Proposal) -> Self {
        Self {
            found: proposal.clone(),
            proposal: proposal.clone(),
            answered: false,
            include: true,
            name: name.to_owned(),
            kind: proposal.kind,
            nullable: proposal.nullable,
            in_key: false,
            reading: proposal.reading,
            blank: Blank::Null,
        }
    }

    /// What nobody but a person can tell.
    fn which(&self) -> Option<Which> {
        match self.found.reason {
            Reason::WhichNumbers => Some(Which::Numbers),
            Reason::WhichDates => Some(Which::Dates),
            _ => None,
        }
    }

    /// The question its texts leave for a column of this kind, asked or not.
    fn question(&self, kind: &str) -> Option<Which> {
        let texts = matches!(
            self.found.reason,
            Reason::Mixed | Reason::Codes | Reason::Text
        );
        (self.which())
            .or(Which::of(self.found.reading))
            .or(Which::of_kind(kind).filter(|_| texts))
    }
}

/// A new table's primary key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Primary {
    None,
    Id,
    Columns,
}

/// What is asked of a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Question {
    pub(super) which: Which,
    /// Its place among the options: the two readings and, for a new column,
    /// leaving it as text.
    pub(super) answer: Option<usize>,
    /// Nothing goes on without its answer.
    pub(super) must: bool,
    /// Leaving it as text is one of the options.
    pub(super) or_text: bool,
}

pub(super) struct Target {
    /// Into a table that is there.
    pub(super) existing: bool,
    pub(super) schema: String,
    pub(super) schemas: Vec<String>,
    pub(super) name: Entity<InputState>,
    /// The name last suggested.
    pub(super) suggested: String,
    /// The file's columns, by their names there.
    pub(super) headers: Vec<String>,
    pub(super) drafts: Vec<Draft>,
    pub(super) id: bool,
    pub(super) id_name: Entity<InputState>,
    pub(super) primary: Primary,
    /// The table that is there, once chosen, and its columns, once read.
    pub(super) table: Option<Node>,
    pub(super) to: Option<Existing>,
    pub(super) fills: Vec<Option<Fill>>,
    /// The destination's column whose settings are shown.
    pub(super) at: usize,
    /// Of a new table's column.
    pub(super) column: Entity<InputState>,
    pub(super) size: Entity<InputState>,
}

impl Target {
    /// The file was read. Whether its columns are others: then what was chosen
    /// of them is about nothing.
    pub(super) fn refill(&mut self, read: &Read) -> bool {
        let same = self.drafts.len() == read.proposals.len()
            && (self.drafts.iter().zip(&read.proposals)).all(|(d, found)| d.found == *found)
            && self.headers == read.table.headers;
        if same {
            return false;
        }
        self.headers.clone_from(&read.table.headers);
        let columns = read.table.headers.iter().zip(&read.proposals);
        self.drafts = columns
            .map(|(name, found)| Draft::new(name, found))
            .collect();
        self.at = 0;
        true
    }

    /// Match the existing table's columns to the file's by their names.
    pub(super) fn match_columns(&mut self, database: &str, read: Option<&Read>) {
        let (Some(node), Some(to), Some(read)) = (&self.table, &self.to, read) else {
            self.fills = Vec::new();
            return;
        };
        let import = Import::existing(
            database,
            &node.schema,
            &node.name,
            to.clone(),
            &read.table,
            &read.proposals,
        );
        self.fills = import.fills;
    }

    /// How many columns the destination has.
    pub(super) fn len(&self) -> usize {
        match (&self.to, self.existing) {
            (Some(to), true) => to.columns.len(),
            (None, true) => 0,
            _ => self.drafts.len(),
        }
    }

    /// The file's column that fills the destination's one.
    pub(super) fn source(&self, at: usize) -> Option<usize> {
        if self.existing {
            Some(self.fills.get(at).copied().flatten()?.column)
        } else {
            self.drafts.get(at)?.include.then_some(at)
        }
    }

    pub(super) fn question(&self, at: usize) -> Option<Question> {
        let draft = self.drafts.get(self.source(at)?)?;
        let place = |which: Which, reading| which.readings().iter().position(|r| *r == reading);
        if self.existing {
            let kind = &self.to.as_ref()?.columns.get(at)?.column.kind;
            let reading = self.fills.get(at).copied().flatten()?.reading;
            if is_text(kind) {
                return None;
            }
            let which = draft.question(kind)?;
            let answer = place(which, reading);
            return Some(Question {
                which,
                answer,
                must: answer.is_none() && draft.which().is_some(),
                or_text: false,
            });
        }
        let which = draft.question(&draft.kind.to_string())?;
        let as_text = (draft.answered && draft.which().is_some()).then_some(2);
        Some(Question {
            which,
            answer: place(which, draft.reading).or(as_text),
            must: draft.which().is_some() && !draft.answered,
            or_text: draft.which().is_some(),
        })
    }

    /// The first column that waits for an answer.
    pub(super) fn unanswered(&self) -> Option<usize> {
        (0..self.len()).find(|at| self.question(*at).is_some_and(|question| question.must))
    }

    /// Someone said how a column reads. The reading whose type has to be found
    /// again, if it is for a new table.
    pub(super) fn answer(&mut self, at: usize, option: usize) -> Option<Reading> {
        let which = self.question(at)?.which;
        let reading = which.readings().get(option).copied();
        if self.existing {
            if let (Some(Some(fill)), Some(reading)) = (self.fills.get_mut(at), reading) {
                fill.reading = reading;
            }
            return None;
        }
        let draft = self.drafts.get_mut(at)?;
        draft.answered = true;
        draft.reading = reading.unwrap_or_default();
        if reading.is_none() {
            draft.kind = draft.found.kind;
            draft.proposal = draft.found.clone();
        }
        reading
    }

    /// The type a column takes read as someone said.
    pub(super) fn typed(&mut self, at: usize, proposal: Proposal) {
        if let Some(draft) = self.drafts.get_mut(at)
            && draft.reading == proposal.reading
        {
            draft.kind = proposal.kind;
            draft.proposal = proposal;
        }
    }

    /// What an empty cell is in a filled column of text that can't be `NULL`;
    /// `None` for any other, where it is `NULL`.
    pub(super) fn blank(&self, at: usize) -> Option<Blank> {
        if self.existing {
            let column = &self.to.as_ref()?.columns.get(at)?.column;
            let fill = self.fills.get(at).copied().flatten()?;
            return (is_text(&column.kind) && !column.nullable).then_some(fill.blank);
        }
        let draft = self.drafts.get(at)?;
        let text = matches!(draft.kind, Type::Text(_));
        (draft.include && text && !self.takes_null(draft)).then_some(draft.blank)
    }

    pub(super) fn set_blank(&mut self, at: usize, blank: Blank) {
        if self.existing {
            if let Some(Some(fill)) = self.fills.get_mut(at) {
                fill.blank = blank;
            }
        } else if let Some(draft) = self.drafts.get_mut(at) {
            draft.blank = blank;
        }
    }

    /// Whether a new table's column can be `NULL`: in its key, none can.
    pub(super) fn takes_null(&self, draft: &Draft) -> bool {
        draft.nullable && !(self.primary == Primary::Columns && draft.in_key)
    }

    /// Fill a column of the table that is there with one of the file's.
    pub(super) fn fill(&mut self, at: usize, column: Option<usize>) {
        // What an empty cell is goes with the table's column.
        let blank = self.blank(at).unwrap_or_default();
        let fill = column.and_then(|column| {
            Some(Fill {
                column,
                reading: self.drafts.get(column)?.found.reading,
                blank,
            })
        });
        if let Some(place) = self.fills.get_mut(at) {
            *place = fill;
        }
    }

    /// Whether nothing fills a column that needs it.
    pub(super) fn is_missing(&self, at: usize) -> bool {
        let Some(to) = self.to.as_ref().filter(|_| self.existing) else {
            return false;
        };
        to.columns.get(at).is_some_and(|column| {
            let own = column.identity || column.computed || column.default;
            !own && !column.column.nullable && self.source(at).is_none()
        })
    }

    /// The names of the file's columns that don't go in.
    pub(super) fn left_out(&self) -> Vec<&str> {
        let used: std::collections::HashSet<_> =
            (0..self.len()).filter_map(|at| self.source(at)).collect();
        let columns = self.headers.iter().enumerate();
        let left = columns.filter(|(at, _)| !used.contains(at));
        left.map(|(_, name)| name.as_str()).collect()
    }

    /// The column's place here from its place in [`import`](Self::import).
    pub(super) fn place(&self, target: usize) -> usize {
        if self.existing {
            return target;
        }
        let included = self.drafts.iter().enumerate().filter(|(_, d)| d.include);
        included.map(|(at, _)| at).nth(target).unwrap_or_default()
    }

    /// `None` until there is a table to import into.
    pub(super) fn import(&self, database: &str, cx: &App) -> Option<Import> {
        let typed = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        if self.existing {
            let node = self.table.as_ref()?;
            return Some(Import {
                database: database.to_owned(),
                schema: node.schema.clone(),
                table: node.name.clone(),
                to: Destination::Existing(self.to.clone()?),
                fills: self.fills.clone(),
            });
        }
        let included: Vec<_> = (self.drafts.iter().enumerate())
            .filter(|(_, draft)| draft.include)
            .collect();
        let columns = included.iter().map(|(_, draft)| NewColumn {
            name: draft.name.trim().to_owned(),
            kind: draft.kind,
            nullable: self.takes_null(draft),
        });
        let chosen = included.iter().enumerate();
        let chosen = chosen.filter(|(_, (_, draft))| draft.in_key);
        Some(Import {
            database: database.to_owned(),
            schema: self.schema.clone(),
            table: typed(&self.name),
            to: Destination::New(NewTable {
                columns: columns.collect(),
                id: self.id.then(|| typed(&self.id_name)),
                primary: match self.primary {
                    Primary::None => PrimaryKey::None,
                    Primary::Id => PrimaryKey::Id,
                    Primary::Columns => PrimaryKey::Columns(chosen.map(|(at, _)| at).collect()),
                },
            }),
            fills: (included.iter())
                .map(|(column, draft)| {
                    Some(Fill {
                        column: *column,
                        reading: draft.reading,
                        blank: self.blank(*column).unwrap_or_default(),
                    })
                })
                .collect(),
        })
    }

    /// Its name, to show it.
    pub(super) fn title(&self, cx: &App) -> String {
        match &self.table {
            Some(node) if self.existing => node.label(),
            _ => format!("{}.{}", self.schema, self.name.read(cx).value().trim()),
        }
    }
}

/// The types of a new column, with the size each one starts with.
pub(super) const TYPES: [(&str, Type); 11] = [
    ("nvarchar(n)", Type::Text(Some(100))),
    ("nvarchar(max)", Type::Text(None)),
    ("int", Type::Int),
    ("bigint", Type::BigInt),
    ("decimal(p,s)", Type::Decimal(18, 2)),
    ("float", Type::Float),
    ("bit", Type::Bit),
    ("date", Type::Date),
    ("time(n)", Type::Time(0)),
    ("datetime2(n)", Type::DateTime2(0)),
    ("uniqueidentifier", Type::Guid),
];

pub(super) fn place_of(kind: Type) -> Option<usize> {
    let alike = |other: Type| match (kind, other) {
        (Type::Text(a), Type::Text(b)) => a.is_some() == b.is_some(),
        _ => std::mem::discriminant(&kind) == std::mem::discriminant(&other),
    };
    TYPES.iter().position(|(_, other)| alike(*other))
}

/// What a type asks its size with, and the size.
pub(super) fn size_of(kind: Type) -> Option<(&'static str, String)> {
    match kind {
        Type::Text(Some(length)) => Some(("How many characters", length.to_string())),
        Type::Decimal(precision, scale) => Some((
            "Digits, and how many are decimals",
            format!("{precision},{scale}"),
        )),
        Type::Time(scale) | Type::DateTime2(scale) => {
            Some(("Decimals of its seconds", scale.to_string()))
        }
        _ => None,
    }
}

/// The type with the size that was typed. One that can't be is kept as a type
/// that can't be: the check says so.
pub(super) fn sized(kind: Type, size: &str) -> Type {
    let number = |text: &str| text.trim().parse::<u8>().unwrap_or(u8::MAX);
    match kind {
        Type::Text(Some(_)) => Type::Text(Some(size.trim().parse().unwrap_or(0))),
        Type::Decimal(..) => {
            let (precision, scale) = size.split_once(',').unwrap_or((size, "0"));
            Type::Decimal(number(precision), number(scale))
        }
        Type::Time(_) => Type::Time(number(size)),
        Type::DateTime2(_) => Type::DateTime2(number(size)),
        kind => kind,
    }
}
