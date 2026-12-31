//! What the warnings about a design say.

use gentle_core::sql::design::{BadType, Dependent, Fixed, Kind, Trait, Warning, Work};

use crate::shared::i18n::t;

/// A count as it is read: `12,345`.
pub(in super::super) fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

fn size(kilobytes: u64) -> String {
    match kilobytes {
        0..1024 => format!("{} KB", grouped(kilobytes)),
        1024..1_048_576 => format!("{} MB", grouped(kilobytes / 1024)),
        _ => format!("{} GB", grouped(kilobytes / 1_048_576)),
    }
}

fn dependent(what: &Dependent) -> String {
    let kind = t(match what.kind {
        Kind::ForeignKey => "foreign key",
        Kind::Check => "check",
        Kind::Statistics => "statistics",
        Kind::Index => "index",
        Kind::Unique => "unique constraint",
        Kind::PrimaryKey => "primary key",
        Kind::Default => "default",
        Kind::ReferencedBy => "foreign key of another table",
        Kind::Computed => "computed column",
        Kind::SchemaBound => "object with SCHEMABINDING",
        Kind::OtherIndex => "special index",
        Kind::FullText => "full-text index",
        Kind::Partition => "partition scheme",
        Kind::Tracking => "replication or change tracking",
    });
    match what.name.as_str() {
        "" => kind.into(),
        name => format!("{kind} {name}"),
    }
}

pub(super) fn dependents(all: &[Dependent]) -> String {
    all.iter().map(dependent).collect::<Vec<_>>().join(", ")
}

pub(super) fn table(what: Trait) -> &'static str {
    t(match what {
        Trait::Temporal => {
            "This table keeps its past rows in another one (system-versioned): its design isn't changed here."
        }
        Trait::History => {
            "This table keeps the past rows of another one: its design isn't changed here."
        }
        Trait::MemoryOptimized => "This table lives in memory: its design isn't changed here.",
        Trait::External => {
            "This table's data is outside the database: its design isn't changed here."
        }
        Trait::Ledger => "This table is part of a ledger: its design isn't changed here.",
        Trait::Graph => "This table is part of a graph: its design isn't changed here.",
        Trait::FileTable => "This is a FileTable: its design isn't changed here.",
        Trait::Replicated => "The table is published by replication, which needs its name.",
        Trait::Captured => "Change data capture follows the table by its name.",
        Trait::Tracked => "Change tracking follows this table.",
    })
}

fn fixed(why: Fixed) -> &'static str {
    match why {
        Fixed::Computed => "{column} is calculated from other columns.",
        Fixed::RowVersion => "The server writes {column} by itself (rowversion).",
        Fixed::RowGuid => "{column} is the table's ROWGUIDCOL, which isn't changed here.",
        Fixed::Sparse => "{column} is a sparse column, which isn't changed here.",
        Fixed::FileStream => "{column} is kept in files (FILESTREAM), which isn't changed here.",
        Fixed::TypedXml => "{column} is XML with a schema collection, which the change would lose.",
        Fixed::Rule => "{column} has an old rule (sp_bindrule), which isn't changed here.",
        Fixed::Masked => "{column} is masked, and the change could take its mask away.",
        Fixed::Encrypted => "{column} is encrypted, which isn't changed here.",
        Fixed::Generated => "The server writes {column} by itself, as one of its periods.",
        Fixed::UnknownType => "{column} has a type this screen doesn't know how to change.",
        Fixed::OldType => "The server only lets {column} become the (max) version of its type.",
        Fixed::Identity => {
            "{column} is an identity: it takes neither NULL, a default nor a type with decimals."
        }
        Fixed::PrimaryKey => "{column} is in the primary key, which can't have NULL.",
        Fixed::HiddenDefault => {
            "The default of {column} is an old one or isn't visible to this login, so it couldn't be put back."
        }
        Fixed::Published => {
            "The table is published by replication or change data capture, which need {column} as it is."
        }
    }
}

fn work(what: Work) -> &'static str {
    match what {
        Work::Metadata => "Only the definition changes, at once.",
        Work::ReadsRows => "The server reads every row.",
        Work::MayRewriteRows => "The server may write every row again.",
        Work::RewritesRows => {
            "The server writes every row again, and the transaction log grows with it."
        }
    }
}

pub(in super::super) fn warning(what: &Warning) -> String {
    let of = |text: &'static str, column: &str| t(text).replace("{column}", column);
    let change = |text, column: &str, from: &str, to: &str| {
        of(text, column).replace("{from}", from).replace("{to}", to)
    };
    match what {
        Warning::Table(what) => table(*what).into(),
        Warning::Fixed { column, why } => of(fixed(*why), column),
        Warning::NoConversion { column, from, to } => change(
            "{column}: the server doesn't turn a {from} into a {to}.",
            column,
            from,
            to,
        ),
        Warning::HeldBy { column, by } => {
            let text = "These depend on {column} and would have to go or couldn't be put back: {list}.";
            of(text, column).replace("{list}", &dependents(by))
        }
        Warning::TableHeldBy(by) => {
            t("These need the table's name: {list}.").replace("{list}", &dependents(by))
        }
        Warning::NeedsDefault { column, rows } => {
            match rows {
                Some(rows) => of(
                    "{column} doesn't take NULL and the table has about {rows} rows: it needs a default to give them.",
                    column,
                )
                .replace("{rows}", &grouped(*rows)),
                None => of(
                    "{column} doesn't take NULL and the table may have rows: it needs a default to give them.",
                    column,
                ),
            }
        }
        Warning::Drops {
            column,
            computed: false,
        } => of("Everything {column} holds is deleted. There is no undo.", column),
        Warning::Drops {
            column,
            computed: true,
        } => of(
            "{column} is dropped. It was calculated, so no data goes with it.",
            column,
        ),
        Warning::ChangesValues { column, from, to } => change(
            "{column}, from {from} to {to}: the server may keep something other than what was there, rounded or without a part, and says nothing.",
            column,
            from,
            to,
        ),
        Warning::MayNotFit { column, from, to } => change(
            "{column}, from {from} to {to}: with one value that doesn't fit, the server refuses and nothing changes.",
            column,
            from,
            to,
        ),
        Warning::ReadsDates { column } => of(
            "{column}: dates written as text are read in the order of the login's language: 03/04 can be two dates.",
            column,
        ),
        Warning::Renames { column, to } => of(
            "{column} becomes {to}: the procedures, views, reports and applications that say the old name break. None of them is changed.",
            column,
        )
        .replace("{to}", to),
        Warning::RenamesTable { to } => t(
            "The table becomes {to}: the procedures, views, reports and applications that say the old name break. None of them is changed.",
        )
        .replace("{to}", to),
        Warning::ForbidsNull { column } => of(
            "{column} stops taking NULL: with one row that has it, the server refuses and nothing changes.",
            column,
        ),
        Warning::FillsNulls { column, value } => of(
            "The rows with NULL in {column} get {value}, and then nobody can tell which they were. The table's UPDATE triggers run.",
            column,
        )
        .replace("{value}", value),
        Warning::RemovesDefault {
            column,
            nullable: true,
        } => of(
            "{column} is left without a default: an INSERT that doesn't give it leaves NULL.",
            column,
        ),
        Warning::RemovesDefault {
            column,
            nullable: false,
        } => of(
            "{column} is left without a default: an INSERT that doesn't give it fails.",
            column,
        ),
        Warning::DefaultForNewRows { column } => of(
            "The default of {column} is only for the rows added from now on.",
            column,
        ),
        Warning::Rebuilds(what) => t(
            "Taken away and made again, which reads the table: {list}.",
        )
        .replace("{list}", &dependents(what)),
        Warning::Follows(Trait::Captured) => t(
            "Change data capture goes on with the old design until it is set up again.",
        )
        .into(),
        Warning::Follows(_) => {
            t("The change also reaches the replication's subscribers.").into()
        }
        Warning::Does { column, work: what } => format!("{column}: {}", t(work(*what))),
        Warning::Locks {
            rows,
            kilobytes,
            work: what,
        } => {
            let mut text = t("Nobody else can use the table until it ends.").to_owned();
            if let Some(rows) = rows {
                let about = t("It has about {rows} rows.").replace("{rows}", &grouped(*rows));
                let about = match kilobytes {
                    Some(size_of) => t("It has about {rows} rows and takes {size}.")
                        .replace("{rows}", &grouped(*rows))
                        .replace("{size}", &size(*size_of)),
                    None => about,
                };
                text = format!("{text} {about}");
            }
            format!("{text} {}", t(work(*what)))
        }
    }
}

/// Why what was typed isn't a type, and what is.
pub(super) fn bad_type(column: &str, why: BadType) -> String {
    let text = match why {
        BadType::Unknown => "{column}: the server has no such type, and neither does the database.",
        BadType::NeedsLength => {
            "{column}: this type needs its length, as in nvarchar(50). Without one it would be a single character."
        }
        BadType::Length { max: true, .. } => {
            "{column}: its length goes from 1 to {most}, or is max."
        }
        BadType::Length { max: false, .. } => "{column}: its length goes from 1 to {most}.",
        BadType::Precision => {
            "{column}: it takes from 1 to 38 digits, and no more decimals than that, as in decimal(10,2)."
        }
        BadType::Seconds => "{column}: it takes from 0 to 7 decimals in its seconds.",
        BadType::TakesNone => "{column}: this type takes nothing in parentheses.",
    };
    let most = match why {
        BadType::Length { most, .. } => grouped(most.into()),
        _ => String::new(),
    };
    t(text).replace("{column}", column).replace("{most}", &most)
}
