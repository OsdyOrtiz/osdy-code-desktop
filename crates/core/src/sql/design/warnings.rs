//! What changing a table can cause, known from its design alone, and what has
//! to be taken away for a while to do it.

use super::changes::{Base, Size};
use super::{Changes, Column, Declared, Dependent, Design, Edit, Kind, Part, Trait};

/// From the least to the most serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    /// It may fail, or break something outside the table.
    Careful,
    /// Data goes away with nothing to bring it back.
    LosesData,
    /// It can't be done, and there is no script.
    Blocked,
}

/// Why a column can't have the change it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fixed {
    Computed,
    /// The server writes it.
    RowVersion,
    RowGuid,
    Sparse,
    FileStream,
    /// Its XML follows a schema collection, which the change would drop.
    TypedXml,
    /// An old `sp_bindrule`.
    Rule,
    Masked,
    Encrypted,
    /// The server writes it, as a period's.
    Generated,
    /// A type this module doesn't know.
    UnknownType,
    /// The server only lets a `text`, `ntext` or `image` become their `max`.
    OldType,
    /// An identity can't be `NULL`, have a default, or keep decimals.
    Identity,
    /// The primary key can't have `NULL`.
    PrimaryKey,
    /// Its default is an old `sp_bindefault`, or the server doesn't show it.
    HiddenDefault,
    /// Replication and change capture hold the names of the columns, and
    /// replication the columns too.
    Published,
}

/// What a change makes the server do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Work {
    /// Only the definition changes, at once.
    Metadata,
    /// It reads every row to see that they fit.
    ReadsRows,
    /// Every row, or nothing: it depends on the version, the edition or the
    /// compression.
    MayRewriteRows,
    /// Every row is written again, and the log grows with it.
    RewritesRows,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// The table is of a kind this doesn't change; or, when it is published or
    /// captured, one that can't take another name.
    Table(Trait),
    Fixed {
        column: String,
        why: Fixed,
    },
    /// The server doesn't turn one type into the other by itself.
    NoConversion {
        column: String,
        from: String,
        to: String,
    },
    /// These depend on the column and would have to go for good, or can't be
    /// made again as they are.
    HeldBy {
        column: String,
        by: Vec<Dependent>,
    },
    /// Views and functions with `SCHEMABINDING` hold the table's name.
    TableHeldBy(Vec<Dependent>),
    /// A new `NOT NULL` column has nothing to put in the rows there are.
    NeedsDefault {
        column: String,
        rows: Option<u64>,
    },
    /// Its data is lost for good, unless it was `computed`.
    Drops {
        column: String,
        computed: bool,
    },
    /// The server may keep something other than what was there without a word:
    /// rounded, without its time or its offset, a `?` for a letter.
    ChangesValues {
        column: String,
        from: String,
        to: String,
    },
    /// Values may be too long, too large or not of that type. The server
    /// refuses one, and then nothing changes.
    MayNotFit {
        column: String,
        from: String,
        to: String,
    },
    /// Dates written as text are read in the order of the login's language:
    /// `03/04` is two dates.
    ReadsDates {
        column: String,
    },
    /// What uses the old name breaks: procedures, views, functions, reports,
    /// applications. None is changed; the ones in the database can be found by
    /// searching its code.
    Renames {
        column: String,
        to: String,
    },
    RenamesTable {
        to: String,
    },
    /// It fails if some row has `NULL`.
    ForbidsNull {
        column: String,
    },
    /// Rows with `NULL` get this value, and then nobody can tell them apart.
    /// The table's `UPDATE` triggers run.
    FillsNulls {
        column: String,
        value: String,
    },
    /// An `INSERT` that leaves the column out gives `NULL`, or fails if it
    /// takes none.
    RemovesDefault {
        column: String,
        nullable: bool,
    },
    /// Only for rows added later: the ones there are stay as they are.
    DefaultForNewRows {
        column: String,
    },
    /// Taken away and made again, which reads the table, and all of it again
    /// for a clustered one. In that order.
    Rebuilds(Vec<Dependent>),
    /// The new design reaches the subscribers; change capture goes on with the
    /// old one until it is set up again.
    Follows(Trait),
    Does {
        column: String,
        work: Work,
    },
    /// Nobody else can use the table until it ends.
    Locks {
        rows: Option<u64>,
        kilobytes: Option<u64>,
        work: Work,
    },
}

impl Warning {
    pub fn severity(&self) -> Severity {
        match self {
            Self::Table(_)
            | Self::Fixed { .. }
            | Self::NoConversion { .. }
            | Self::HeldBy { .. }
            | Self::TableHeldBy(_)
            | Self::NeedsDefault { .. } => Severity::Blocked,
            Self::Drops {
                computed: false, ..
            }
            | Self::ChangesValues { .. } => Severity::LosesData,
            Self::Drops { computed: true, .. }
            | Self::MayNotFit { .. }
            | Self::ReadsDates { .. }
            | Self::Renames { .. }
            | Self::RenamesTable { .. }
            | Self::ForbidsNull { .. }
            | Self::FillsNulls { .. }
            | Self::RemovesDefault { .. }
            | Self::Rebuilds(_)
            | Self::Follows(_) => Severity::Careful,
            Self::DefaultForNewRows { .. } => Severity::Info,
            Self::Does { work, .. } | Self::Locks { work, .. } => match work {
                Work::Metadata => Severity::Info,
                _ => Severity::Careful,
            },
        }
    }
}

/// A column that needs `ALTER COLUMN`.
pub(super) struct Altered<'a> {
    pub column: &'a Column,
    pub to: &'a Declared,
    pub nullable: bool,
    pub conversion: Option<Conversion>,
    /// The type doesn't change, or only takes longer values.
    grows: bool,
    /// The type isn't the same.
    pub retyped: bool,
}

impl<'a> Altered<'a> {
    pub fn new(column: &'a Column, edit: &'a Edit) -> Option<Self> {
        if edit.dropped || (edit.declared.is_none() && edit.nullable.is_none()) {
            return None;
        }
        let to = edit.declared.as_ref().unwrap_or(&column.declared);
        let bases = column.declared.base.zip(to.base);
        let retyped = edit.declared.is_some();
        Some(Self {
            column,
            to,
            nullable: edit.nullable.unwrap_or(column.nullable),
            conversion: bases.and_then(|(from, to)| convert(from, to)),
            grows: !retyped || bases.is_some_and(|(from, to)| grows(from, to)),
            retyped,
        })
    }

    pub fn forbids_null(&self) -> bool {
        self.column.nullable && !self.nullable
    }

    /// Whether what hangs from the column can stay where it is.
    pub fn in_place(&self) -> bool {
        self.grows && !self.forbids_null()
    }

    fn work(&self) -> Work {
        let work = match (self.retyped, &self.conversion) {
            (true, Some(conversion)) => conversion.work,
            _ => Work::Metadata,
        };
        match self.forbids_null() {
            true => work.max(Work::ReadsRows),
            false => work,
        }
    }
}

pub(super) fn altered<'a>(design: &'a Design, changes: &'a Changes) -> Vec<Altered<'a>> {
    let edits = changes.edits(design);
    edits
        .filter_map(|(_, column, edit)| Altered::new(column, edit))
        .collect()
}

enum Needs {
    Nothing,
    Rebuild,
    /// It can't be done while this is there.
    Stop,
}

/// What changing a column asks of something that depends on it. The server
/// refuses to change a column with an index, a constraint or statistics of its
/// own; but for one that only grows, or starts to take `NULL`.
fn needs(part: &Part, altered: &Altered) -> Needs {
    if !part.touches(&altered.column.name) {
        return Needs::Nothing;
    }
    let rebuild = match part.is.kind {
        // Both sides of a foreign key have the same type.
        Kind::ForeignKey if altered.retyped => return Needs::Stop,
        Kind::PrimaryKey => altered.retyped || !altered.in_place(),
        Kind::ForeignKey | Kind::Check | Kind::Statistics | Kind::Index | Kind::Unique => {
            !altered.in_place()
        }
        _ => return Needs::Stop,
    };
    match rebuild {
        false => Needs::Nothing,
        true if part.create.is_none() || !part.needed.is_empty() => Needs::Stop,
        true => Needs::Rebuild,
    }
}

/// What the script takes away and makes again, in the order it goes: foreign
/// keys first, and a clustered index after the others, which are built on it.
pub(super) fn rebuilt<'a>(design: &'a Design, altered: &[Altered]) -> Vec<&'a Part> {
    let rebuild = |part: &&Part| {
        let needs_it = |altered| matches!(needs(part, altered), Needs::Rebuild);
        altered.iter().any(needs_it)
    };
    let mut parts: Vec<_> = design.parts.iter().filter(rebuild).collect();
    parts.sort_by_key(|part| (part.clustered, part.is.kind));
    parts
}

/// What `changes` can cause, as far as the design says; the data has its own
/// say in [`super::checks`]. In the design's order, and the table's at the end.
pub fn warnings(design: &Design, changes: &Changes) -> Vec<Warning> {
    if changes.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<_> = design
        .traits
        .iter()
        .filter(|kind| kind.blocks())
        .map(|kind| Warning::Table(*kind))
        .collect();
    let published = design
        .traits
        .iter()
        .find(|kind| matches!(kind, Trait::Replicated | Trait::Captured));
    let mut work = Work::Metadata;

    for (_, column, edit) in changes.edits(design) {
        if edit.dropped {
            drops(design, changes, column, &mut found);
            continue;
        }
        let name = &column.name;
        if let Some(to) = &edit.name {
            found.push(Warning::Renames {
                column: name.clone(),
                to: to.clone(),
            });
            if published.is_some() {
                found.push(Warning::Fixed {
                    column: name.clone(),
                    why: Fixed::Published,
                });
            }
            // The server keeps the texts that name the column, not its number.
            let by = design.parts.iter().filter(|part| {
                part.names(name) || (part.is.kind == Kind::SchemaBound && part.touches(name))
            });
            held(name, by, &mut found);
        }
        let altered = Altered::new(column, edit);
        fixed(column, edit, altered.as_ref(), &mut found);
        if let Some(altered) = &altered {
            alters(design, altered, edit, &mut found);
            work = work.max(altered.work());
        }
        match &edit.default {
            Some(None) => found.push(Warning::RemovesDefault {
                column: name.clone(),
                nullable: edit.nullable.unwrap_or(column.nullable),
            }),
            Some(Some(_)) => found.push(Warning::DefaultForNewRows {
                column: name.clone(),
            }),
            None => {}
        }
    }

    for (_, added) in changes.added() {
        let column = added.name.clone();
        let written = added.declared.is_rowversion();
        let needs_value = !added.nullable && !written;
        match &added.default {
            None if needs_value && design.rows != Some(0) => {
                found.push(Warning::NeedsDefault {
                    column: column.clone(),
                    rows: design.rows,
                });
            }
            Some(_) if added.nullable => {
                found.push(Warning::DefaultForNewRows {
                    column: column.clone(),
                });
            }
            _ => {}
        }
        let does = match needs_value && added.default.is_some() {
            _ if written => Work::RewritesRows,
            // At once from Enterprise 2012 when the default is a constant.
            true => Work::MayRewriteRows,
            false => Work::Metadata,
        };
        found.push(Warning::Does { column, work: does });
        work = work.max(does);
    }

    if let Some(to) = changes.table_name() {
        found.push(Warning::RenamesTable { to: to.into() });
        found.extend(published.map(|kind| Warning::Table(*kind)));
        let bound = design
            .parts
            .iter()
            .filter(|part| part.is.kind == Kind::SchemaBound);
        let bound: Vec<_> = bound.map(|part| part.is.clone()).collect();
        if !bound.is_empty() {
            found.push(Warning::TableHeldBy(bound));
        }
    }
    let rebuilt = rebuilt(design, &altered(design, changes));
    if !rebuilt.is_empty() {
        let clustered = rebuilt.iter().any(|part| part.clustered);
        work = work.max(if clustered {
            Work::RewritesRows
        } else {
            Work::ReadsRows
        });
        found.push(Warning::Rebuilds(
            rebuilt.iter().map(|part| part.is.clone()).collect(),
        ));
    }
    let follows = design
        .traits
        .iter()
        .filter(|kind| matches!(kind, Trait::Replicated | Trait::Captured));
    found.extend(follows.map(|kind| Warning::Follows(*kind)));
    found.push(Warning::Locks {
        rows: design.rows,
        kilobytes: design.kilobytes,
        work,
    });
    found
}

fn held<'a>(column: &str, by: impl Iterator<Item = &'a Part>, found: &mut Vec<Warning>) {
    let by: Vec<_> = by.map(|part| part.is.clone()).collect();
    if !by.is_empty() {
        found.push(Warning::HeldBy {
            column: column.into(),
            by,
        });
    }
}

fn drops(design: &Design, changes: &Changes, column: &Column, found: &mut Vec<Warning>) {
    let name = &column.name;
    found.push(Warning::Drops {
        column: name.clone(),
        computed: column.computed.is_some(),
    });
    let goes = |part: &Part| {
        let edits = &mut changes.edits(design);
        part.is.kind == Kind::Computed
            && edits.any(|(_, column, edit)| edit.dropped && column.name == part.is.name)
    };
    held(
        name,
        design
            .parts
            .iter()
            .filter(|part| part.touches(name) && !goes(part)),
        found,
    );
    let mut fixed = |why| {
        found.push(Warning::Fixed {
            column: name.clone(),
            why,
        })
    };
    if design.traits.contains(&Trait::Replicated) {
        fixed(Fixed::Published);
    }
    if hidden_default(column) {
        fixed(Fixed::HiddenDefault);
    }
    if column.fixed.contains(&Fixed::Rule) {
        fixed(Fixed::Rule);
    }
}

fn hidden_default(column: &Column) -> bool {
    let default = column.default.as_ref();
    default.is_some_and(|default| default.constraint.is_none() || default.definition.is_none())
}

/// What can't be changed for what the column itself is.
fn fixed(column: &Column, edit: &Edit, altered: Option<&Altered>, found: &mut Vec<Warning>) {
    let sets_default = matches!(edit.default, Some(Some(_)));
    let mut why = Vec::new();
    if altered.is_some() {
        why.extend(&column.fixed);
    } else if sets_default {
        let no_default = [
            Fixed::Computed,
            Fixed::RowVersion,
            Fixed::Sparse,
            Fixed::Generated,
        ];
        why.extend(column.fixed.iter().filter(|why| no_default.contains(why)));
    }
    let null = altered.is_some_and(|altered| altered.nullable && !column.nullable);
    if column.identity.is_some() {
        let whole = |altered: &Altered| {
            let base = altered.to.base;
            base.is_some_and(|base| {
                family(base) == Family::Whole || matches!(base.size, Size::Decimal(_, 0))
            })
        };
        if null || sets_default || altered.is_some_and(|altered| !whole(altered)) {
            why.push(Fixed::Identity);
        }
    }
    let old = |base: Base| matches!(base.name, "text" | "ntext" | "image");
    if altered.is_some_and(|altered| !altered.retyped) && column.declared.base.is_some_and(old) {
        why.push(Fixed::OldType);
    }
    if null && column.in_primary_key {
        why.push(Fixed::PrimaryKey);
    }
    let moves_default =
        altered.is_some_and(|altered| !altered.in_place()) || edit.default.is_some();
    if moves_default && hidden_default(column) {
        why.push(Fixed::HiddenDefault);
    }
    let column = &column.name;
    found.extend(why.into_iter().map(|why| Warning::Fixed {
        column: column.clone(),
        why,
    }));
}

fn alters(design: &Design, altered: &Altered, edit: &Edit, found: &mut Vec<Warning>) {
    let column = altered.column.name.clone();
    let (from, to) = (
        altered.column.declared.text.clone(),
        altered.to.text.clone(),
    );
    let known = altered.column.declared.base.is_some();
    if altered.retyped {
        match &altered.conversion {
            // An unknown type has said so already.
            None if known => found.push(Warning::NoConversion {
                column: column.clone(),
                from,
                to,
            }),
            None => {}
            Some(conversion) => {
                if conversion.changes || conversion.blank {
                    found.push(Warning::ChangesValues {
                        column: column.clone(),
                        from: from.clone(),
                        to: to.clone(),
                    });
                }
                if conversion.cuts || conversion.fails {
                    found.push(Warning::MayNotFit {
                        column: column.clone(),
                        from,
                        to,
                    });
                }
                if conversion.reads_dates {
                    found.push(Warning::ReadsDates {
                        column: column.clone(),
                    });
                }
            }
        }
    }
    if altered.forbids_null() {
        let kept = altered
            .column
            .default
            .as_ref()
            .and_then(|default| default.definition.as_ref());
        let default = match &edit.default {
            Some(default) => default.as_ref(),
            None => kept,
        };
        found.push(match default.filter(|_| edit.fill_nulls) {
            Some(value) => Warning::FillsNulls {
                column: column.clone(),
                value: value.clone(),
            },
            None => Warning::ForbidsNull {
                column: column.clone(),
            },
        });
    }
    let stops = |part: &&Part| matches!(needs(part, altered), Needs::Stop);
    // What needs an index is what stops it, not the index.
    let mut by: Vec<Dependent> = Vec::new();
    for part in design.parts.iter().filter(stops) {
        let holders = match part.needed.as_slice() {
            [] => std::slice::from_ref(&part.is),
            needed => needed,
        };
        for holder in holders {
            if !by.contains(holder) {
                by.push(holder.clone());
            }
        }
    }
    if !by.is_empty() {
        found.push(Warning::HeldBy {
            column: column.clone(),
            by,
        });
    }
    found.push(Warning::Does {
        column,
        work: altered.work(),
    });
}

/// What the values of a type are, for another to take them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    /// `bit` is one too.
    Whole,
    /// `decimal` and `money`.
    Exact,
    Approximate,
    Moment,
    Text,
    /// `text` and `ntext`.
    OldText,
    Binary,
    Guid,
    Other,
}

pub(super) fn family(base: Base) -> Family {
    match base.name {
        "bit" | "tinyint" | "smallint" | "int" | "bigint" => Family::Whole,
        "decimal" | "numeric" | "money" | "smallmoney" => Family::Exact,
        "float" | "real" => Family::Approximate,
        "date" | "time" | "datetime" | "smalldatetime" | "datetime2" | "datetimeoffset" => {
            Family::Moment
        }
        "char" | "varchar" | "nchar" | "nvarchar" | "sysname" => Family::Text,
        "text" | "ntext" => Family::OldText,
        "binary" | "varbinary" => Family::Binary,
        "uniqueidentifier" => Family::Guid,
        _ => Family::Other,
    }
}

/// What may happen to values of one type when they become another's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Conversion {
    /// Some may be too long.
    pub cuts: bool,
    /// Some may not convert: out of range, or not written as one.
    pub fails: bool,
    /// Some may come out as something else.
    pub changes: bool,
    /// An empty text becomes 0, or the first of January of 1900.
    pub blank: bool,
    pub reads_dates: bool,
    work: Work,
}

pub(super) fn unicode(base: Base) -> bool {
    matches!(base.name, "nchar" | "nvarchar" | "ntext" | "sysname")
}

/// Characters or bytes a text or binary type holds.
fn length(base: Base) -> u32 {
    match base.size {
        Size::Length(length) => length,
        Size::None if base.name == "sysname" => 128,
        _ => u32::MAX,
    }
}

/// Whether it is the same type with room for more: only the definition
/// changes, and what hangs from the column can stay.
fn grows(from: Base, to: Base) -> bool {
    let varies = matches!(from.name, "varchar" | "nvarchar" | "varbinary");
    let longer = match (from.size, to.size) {
        (Size::Length(from), Size::Length(to)) => to >= from,
        _ => false,
    };
    from == to || (varies && from.name == to.name && longer)
}

/// The digits a number type has room for: before the point and after it.
fn digits(base: Base) -> (u32, u32) {
    match (base.name, base.size) {
        (_, Size::Decimal(precision, scale)) => (precision - scale, scale),
        ("bit", _) => (1, 0),
        ("tinyint", _) => (3, 0),
        ("smallint", _) => (5, 0),
        ("int", _) => (10, 0),
        ("smallmoney", _) => (6, 4),
        ("money", _) => (15, 4),
        ("real", _) => (39, 7),
        ("float", _) => (309, 15),
        _ => (19, 0),
    }
}

/// The day, the time of day, and the decimals its seconds keep: none for a
/// `smalldatetime`, not even them. A `datetime` keeps hardly three.
fn moment(base: Base) -> (bool, bool, i64) {
    match (base.name, base.size) {
        ("time", Size::Seconds(scale)) => (false, true, scale.into()),
        (_, Size::Seconds(scale)) => (true, true, scale.into()),
        ("datetime", _) => (true, true, 3),
        ("smalldatetime", _) => (true, true, -1),
        _ => (true, false, -2),
    }
}

/// `None` when the server doesn't convert it by itself, which is what
/// `ALTER COLUMN` needs, or it's too odd to say what it would do.
fn convert(from: Base, to: Base) -> Option<Conversion> {
    use Family::{Approximate, Exact, Guid, Moment, OldText, Other, Text, Whole};
    // The longest a number, a date or a guid is as text: a `decimal(38,38)`.
    const WRITTEN: u32 = 41;
    let kept = Conversion {
        cuts: false,
        fails: false,
        changes: false,
        blank: false,
        reads_dates: false,
        work: Work::RewritesRows,
    };
    if grows(from, to) {
        return Some(Conversion {
            work: Work::Metadata,
            ..kept
        });
    }
    let shorter = from.name == to.name && length(to) < length(from);
    let same_type = if shorter {
        Work::ReadsRows
    } else {
        Work::MayRewriteRows
    };
    let numbers = |family| matches!(family, Whole | Exact | Approximate);
    Some(match (family(from), family(to)) {
        (Text, Text) => {
            let loses_letters = unicode(from) && !unicode(to);
            // A letter can take three bytes.
            let room = length(from).saturating_mul(if loses_letters { 3 } else { 1 });
            Conversion {
                cuts: length(to) < room,
                changes: loses_letters,
                work: if from.name == to.name {
                    same_type
                } else {
                    Work::RewritesRows
                },
                ..kept
            }
        }
        (Family::Binary, Family::Binary) => Conversion {
            cuts: length(to) < length(from),
            // Filled with zeros, which are part of the value.
            changes: to.name == "binary" && (from.name == "varbinary" || length(to) > length(from)),
            work: if from.name == to.name {
                same_type
            } else {
                Work::RewritesRows
            },
            ..kept
        },
        (OldText, Text) if to.size == Size::Max => Conversion {
            changes: unicode(from) && !unicode(to),
            work: Work::MayRewriteRows,
            ..kept
        },
        (Other, Family::Binary) if from.name == "image" && to.size == Size::Max => Conversion {
            work: Work::MayRewriteRows,
            ..kept
        },
        // Its white space, its `CDATA` and its declaration go.
        (Text, Other) if to.name == "xml" => Conversion {
            fails: true,
            changes: true,
            ..kept
        },
        // What follows its 36 characters is cut.
        (Text, Guid) => Conversion {
            fails: true,
            changes: true,
            ..kept
        },
        (Text, Moment) => Conversion {
            fails: true,
            changes: true,
            blank: true,
            reads_dates: true,
            ..kept
        },
        (Text, Whole | Exact | Approximate) => Conversion {
            fails: true,
            // Rounded, or without the zeros a code starts with.
            changes: true,
            // As a `decimal`, an empty text fails.
            blank: !matches!(to.size, Size::Decimal(..)),
            ..kept
        },
        (Guid, Text) => Conversion {
            cuts: length(to) < WRITTEN,
            ..kept
        },
        (Moment, Text) => Conversion {
            cuts: length(to) < WRITTEN,
            // `Jan  1 2024 10:00AM`, without its seconds.
            changes: from.name == "datetime" || length(to) < WRITTEN,
            ..kept
        },
        (number, Text) if numbers(number) => {
            let cuts = length(to) < WRITTEN;
            Conversion {
                cuts,
                // Six digits of a `float`, two decimals of a `money`; and a
                // whole number that is too long becomes a `*`.
                changes: number == Approximate
                    || matches!(from.name, "money" | "smallmoney")
                    || (cuts && number == Whole),
                ..kept
            }
        }
        (from_family, to_family) if numbers(from_family) && numbers(to_family) => {
            let ((whole, decimals), (to_whole, to_decimals)) = (digits(from), digits(to));
            // An `int` has ten digits, but not all numbers of ten.
            let exact_fit = to_family == Whole && whole == to_whole && from.name != to.name;
            let to_bit = to.name == "bit";
            let approximate = to_family == Approximate && from_family != Approximate;
            Conversion {
                fails: !to_bit
                    && (whole > to_whole
                        || exact_fit
                        || (to.name == "tinyint" && from.name != "bit")),
                changes: from.name != "bit"
                    && (to_bit
                        || if approximate {
                            whole + decimals > to_decimals
                        } else {
                            from_family == Approximate && to_family != Approximate
                                || decimals > to_decimals
                        }),
                // A compressed table grows an `int` at once from 2016.
                work: if from.name == to.name || (from_family == Whole && to_family == Whole) {
                    Work::MayRewriteRows
                } else {
                    Work::RewritesRows
                },
                ..kept
            }
        }
        (number, Moment) if numbers(number) && matches!(to.name, "datetime" | "smalldatetime") => {
            Conversion {
                fails: true,
                changes: true,
                ..kept
            }
        }
        (Moment, Moment) => {
            let ((day, clock, seconds), (to_day, to_clock, to_seconds)) =
                (moment(from), moment(to));
            if (!day && !to_clock) || (!clock && !to_day) {
                return None;
            }
            // A `datetime` rounds even its three decimals.
            let to_seconds = if to.name == "datetime" { 2 } else { to_seconds };
            Conversion {
                fails: day
                    && matches!(to.name, "datetime" | "smalldatetime")
                    && from.name != "smalldatetime",
                changes: (day && !to_day)
                    || (clock && seconds > to_seconds)
                    || from.name == "datetimeoffset" && to.name != "datetimeoffset",
                work: if from.name == to.name {
                    Work::MayRewriteRows
                } else {
                    Work::RewritesRows
                },
                ..kept
            }
        }
        _ => return None,
    })
}
