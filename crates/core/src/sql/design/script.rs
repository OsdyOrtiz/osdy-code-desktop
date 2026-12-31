//! The script that makes the changes, to read and then run: all or nothing.

use super::changes::Base;
use super::warnings::{Altered, Family, altered, family, rebuilt};
use super::{Changes, Column, Described, Design, Edit, Kind, Part, Severity, Warning, warnings};
use crate::sql::batches::split;
use crate::sql::rows::{BEGIN, WRITTEN, throw};
use crate::sql::table_script::one_line;
use crate::sql::tokens::{Kind as TokenKind, pieces};
use crate::sql::{ident, literal};

/// Why there is no script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NoChanges,
    /// The changes were made on another design.
    OtherDesign,
    Name {
        of: Target,
        why: BadName,
    },
    Default {
        of: Target,
        why: BadDefault,
    },
    /// To fill the `NULL`s of this column, it needs a default.
    NothingToFillWith(usize),
    /// A table keeps at least one of the columns it has.
    NoColumnsLeft,
    /// The warnings that block, all of them.
    Blocked(Vec<Warning>),
}

/// What a [`Problem`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Table,
    Column(usize),
    /// By the number [`Changes::add`] gave it.
    Added(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadName {
    Empty,
    /// More than 128 characters.
    TooLong,
    /// One a script can't carry.
    Character,
    /// Another column has it, in any case.
    Repeated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadDefault {
    Empty,
    /// Something is left open or closed twice, or it has a comment, a `;` or a
    /// `GO`: it would change the rest of the script.
    NotOneValue,
}

/// How long the script waits for the table, in thousandths of a second.
const PATIENCE: u32 = 10_000;

/// All of the changes or none, in one transaction.
///
/// - It starts as [`crate::sql::rows::script`] does, and ends with its
///   [`WRITTEN`]: only that line tells that all was done.
/// - Changing a table needs it for itself. While the script waits for whoever
///   is using it, everyone who comes later waits behind the script; so it
///   gives up soon, with the server's error 1222.
/// - It takes the table and then stops if something in it changed since it was
///   read: `modify_date` also moves with its indexes and constraints, which
///   the script would make again as they were.
/// - Columns keep their old names until everything else is done: `sp_rename`
///   carries along the indexes and keys, so nothing is written twice.
/// - `sp_rename` says it failed with an error that stops nothing, not even
///   with `XACT_ABORT`: its answer is looked at.
/// - What it makes again would lose its extended properties: they are kept
///   apart, with their types, and given back.
/// - It has two batches: the second has to run in the table's database, which
///   it checks. It leaves `XACT_ABORT` and `LOCK_TIMEOUT` set in its session.
pub fn script(design: &Design, changes: &Changes) -> Result<String, Problem> {
    if changes.is_empty() {
        return Err(Problem::NoChanges);
    }
    if changes.other(design) {
        return Err(Problem::OtherDesign);
    }
    names(design, changes)?;
    defaults(design, changes)?;
    let dropped = changes
        .edits(design)
        .filter(|(_, column, edit)| edit.dropped && column.computed.is_none());
    let stored = design
        .columns
        .iter()
        .filter(|column| column.computed.is_none());
    if dropped.count() == stored.count() {
        return Err(Problem::NoColumnsLeft);
    }
    let mut blocked = warnings(design, changes);
    blocked.retain(|warning| warning.severity() == Severity::Blocked);
    if !blocked.is_empty() {
        return Err(Problem::Blocked(blocked));
    }

    let mut writer = Writer {
        design,
        changes,
        table: design.name(),
        script: String::new(),
        constraints: Vec::new(),
        renames: false,
    };
    writer.start();
    let altered = altered(design, changes);
    let parts = rebuilt(design, &altered);
    let described = writer.keep_descriptions(&parts);
    writer.drop_columns();
    if !parts.is_empty() {
        let drops = parts.iter().map(|part| part.drop.clone()).collect();
        writer.step(
            "Taken away to change what they depend on; made again below.",
            drops,
        );
    }
    writer.change_columns();
    if !parts.is_empty() {
        let creates = parts.iter().rev().filter_map(|part| part.create.clone());
        writer.step("Made again as they were.", creates.flatten().collect());
    }
    if described {
        writer.give_descriptions();
    }
    writer.rename_columns();
    writer.add_columns();
    if let Some(name) = changes.table_name() {
        writer.rename(&format!("The table is now {}.", ident(name)), None, name);
    }
    writer.script.push_str(&format!(
        "\nCOMMIT TRANSACTION;\nPRINT {};",
        literal(WRITTEN)
    ));
    Ok(writer.script)
}

fn names(design: &Design, changes: &Changes) -> Result<(), Problem> {
    let mut found: Vec<(Option<Target>, &str)> = Vec::new();
    for (at, column) in design.columns.iter().enumerate() {
        match changes.edit(at) {
            Some(edit) if edit.dropped => {}
            Some(edit) if edit.name.is_some() => {
                found.extend(
                    edit.name
                        .as_deref()
                        .map(|name| (Some(Target::Column(at)), name)),
                );
            }
            _ => found.push((None, &column.name)),
        }
    }
    let added = changes.added();
    found.extend(added.map(|(at, column)| (Some(Target::Added(at)), column.name.as_str())));
    let valid = |of, name: &str| {
        let why = if name.trim().is_empty() {
            BadName::Empty
        } else if name.encode_utf16().count() > 128 {
            BadName::TooLong
        } else if name.contains('\0') {
            BadName::Character
        } else {
            return Ok(());
        };
        Err(Problem::Name { of, why })
    };
    for (at, (of, name)) in found.iter().enumerate() {
        let Some(of) = *of else { continue };
        valid(of, name)?;
        let same = |(other, (_, taken)): (usize, &(_, &str))| {
            other != at && taken.to_lowercase() == name.to_lowercase()
        };
        if found.iter().enumerate().any(same) {
            return Err(Problem::Name {
                of,
                why: BadName::Repeated,
            });
        }
    }
    changes
        .table_name()
        .map_or(Ok(()), |name| valid(Target::Table, name))
}

fn defaults(design: &Design, changes: &Changes) -> Result<(), Problem> {
    let edited = changes
        .edits(design)
        .filter_map(|(at, _, edit)| Some((Target::Column(at), edit.default.as_ref()?.as_deref()?)));
    let added = changes.added();
    let added = added.filter_map(|(at, new)| Some((Target::Added(at), new.default.as_deref()?)));
    for (of, text) in edited.chain(added) {
        let why = if text.trim().is_empty() {
            BadDefault::Empty
        } else if !one_value(text) {
            BadDefault::NotOneValue
        } else {
            continue;
        };
        return Err(Problem::Default { of, why });
    }
    for (at, column, edit) in changes.edits(design) {
        if edit.fill_nulls && last_default(column, edit).is_none() {
            return Err(Problem::NothingToFillWith(at));
        }
    }
    Ok(())
}

fn one_value(text: &str) -> bool {
    let mut open = 0;
    for piece in pieces(text) {
        if piece.symbol("(") {
            open += 1;
        } else if piece.symbol(")") {
            open -= 1;
        }
        let ends = piece.kind == TokenKind::Comment || piece.symbol(";") || !piece.closed();
        if ends || open < 0 {
            return false;
        }
    }
    let whole = matches!(split(text).as_slice(), [batch] if batch.sql == text);
    open == 0 && whole && !text.contains('\0')
}

/// The default a column ends with, as a script writes it.
fn last_default(column: &Column, edit: &Edit) -> Option<String> {
    match &edit.default {
        Some(default) => default.as_deref().map(value),
        None => column.default.as_ref()?.definition.clone(),
    }
}

/// Whether the default it has goes, for good or to come back.
fn replaces_default(edit: &Edit, altered: Option<&Altered>) -> bool {
    !edit.dropped && (edit.default.is_some() || altered.is_some_and(|altered| !altered.in_place()))
}

fn value(typed: &str) -> String {
    format!("({})", typed.trim())
}

fn null(nullable: bool) -> &'static str {
    if nullable { "NULL" } else { "NOT NULL" }
}

struct Writer<'a> {
    design: &'a Design,
    changes: &'a Changes,
    /// Quoted, with the name it has until the end.
    table: String,
    script: String,
    /// The names given to new constraints.
    constraints: Vec<String>,
    renames: bool,
}

impl Writer<'_> {
    /// Statements under a comment, which a name can't end.
    fn step(&mut self, comment: &str, statements: Vec<String>) {
        self.script
            .push_str(&format!("\n-- {}\n", one_line(comment)));
        for statement in statements {
            self.script.push_str(&format!("{statement};\n"));
        }
    }

    fn alter(&self, what: &str) -> String {
        format!("ALTER TABLE {} {what}", self.table)
    }

    fn start(&mut self) {
        let Design {
            database,
            columns,
            modified,
            ..
        } = self.design;
        let counts = self.changes.counts();
        let title = format!("{}.{}", ident(database), self.table);
        let id = format!("OBJECT_ID({}, N'U')", literal(&self.table));
        let was = columns.iter().map(|column| {
            let [schema, name, length, precision, scale] = &column.stored;
            format!(
                "({}, {}, {}, {length}, {precision}, {scale}, {})",
                literal(&column.name),
                literal(schema),
                literal(name),
                u8::from(column.nullable)
            )
        });
        self.script = format!(
            "-- {}: {} changed, {} dropped, {} added. All of it or nothing.
USE {}
GO
{BEGIN}-- Everyone else would wait behind this script: it gives up after {} seconds.
SET LOCK_TIMEOUT {PATIENCE};

-- Takes the table, and stops if it isn't as it was read.
IF DB_NAME() <> {} OR {id} IS NULL
    {}DECLARE @taken int = (SELECT TOP (1) 1 FROM {} WITH (TABLOCKX, HOLDLOCK));
IF (SELECT CONVERT(nvarchar(30), modify_date, 126) FROM sys.tables WHERE object_id = {id})
        <> {}
    OR (SELECT COUNT(*) FROM sys.columns WHERE object_id = {id}) <> {}
    OR EXISTS (
        SELECT * FROM (VALUES
            {}
        ) AS was (name, type_schema, type_name, length, digits, decimals, nullable)
        EXCEPT
        SELECT c.name, s.name, y.name, c.max_length, c.precision, c.scale, c.is_nullable
        FROM sys.columns AS c
        JOIN sys.types AS y ON y.user_type_id = c.user_type_id
        JOIN sys.schemas AS s ON s.schema_id = y.schema_id
        WHERE c.object_id = {id}
    )
    {}",
            one_line(&title),
            counts.changed,
            counts.dropped,
            counts.added,
            ident(database),
            PATIENCE / 1000,
            literal(database),
            throw("The table isn't in this database."),
            self.table,
            literal(modified),
            columns.len(),
            was.collect::<Vec<_>>().join(",\n            "),
            throw("Someone changed this table after it was read."),
        );
    }

    fn drop_columns(&mut self) {
        let dropped = self
            .changes
            .edits(self.design)
            .filter(|(_, _, edit)| edit.dropped);
        let mut dropped: Vec<_> = dropped.map(|(_, column, _)| column).collect();
        // What is calculated from another goes before it.
        dropped.sort_by_key(|column| column.computed.is_none());
        for column in dropped {
            let name = ident(&column.name);
            let mut statements = self.drop_default(column);
            statements.push(self.alter(&format!("DROP COLUMN {name}")));
            let data = if column.computed.is_none() {
                ", with its data"
            } else {
                ""
            };
            self.step(&format!("{name} goes{data}."), statements);
        }
    }

    /// Whether something that is made again has extended properties, which go
    /// with what they are of.
    fn keep_descriptions(&mut self, parts: &[&Part]) -> bool {
        let design = self.design;
        let mut constraints: Vec<&str> = Vec::new();
        let mut indexes: Vec<&str> = Vec::new();
        for part in parts {
            let name = part.is.name.as_str();
            match part.is.kind {
                Kind::Index => indexes.push(name),
                Kind::Unique | Kind::PrimaryKey => {
                    constraints.push(name);
                    indexes.push(name);
                }
                Kind::ForeignKey | Kind::Check => constraints.push(name),
                _ => {}
            }
        }
        let defaults = self.changes.edits(design).filter(|(_, column, edit)| {
            replaces_default(edit, Altered::new(column, edit).as_ref())
                && last_default(column, edit).is_some()
        });
        constraints.extend(
            defaults.filter_map(|(_, column, _)| column.default.as_ref()?.constraint.as_deref()),
        );
        let named = |names: Vec<&str>, kind| {
            let has = |name: &&str| {
                let described = &mut design.described.iter();
                described.any(|(of, is)| of == name && *is == kind)
            };
            let names: Vec<_> = names.into_iter().filter(has).map(literal).collect();
            names.join(", ")
        };
        let constraints = named(constraints, Described::Constraint);
        let indexes = named(indexes, Described::Index);
        let id = format!("OBJECT_ID({}, N'U')", literal(&self.table));
        let mut selects = Vec::new();
        if !constraints.is_empty() {
            selects.push(format!(
                "SELECT p.name, p.value, 'CONSTRAINT', o.name
FROM sys.extended_properties AS p
JOIN sys.objects AS o ON o.object_id = p.major_id
WHERE p.class = 1 AND o.parent_object_id = {id}
    AND o.name IN ({constraints})"
            ));
        }
        if !indexes.is_empty() {
            selects.push(format!(
                "SELECT p.name, p.value, 'INDEX', i.name
FROM sys.extended_properties AS p
JOIN sys.indexes AS i ON i.object_id = p.major_id AND i.index_id = p.minor_id
WHERE p.class = 7 AND p.major_id = {id}
    AND i.name IN ({indexes})"
            ));
        }
        if selects.is_empty() {
            return false;
        }
        self.step(
            "The descriptions and other extended properties of what is made again.",
            vec![
                "DECLARE @described TABLE (name sysname, value sql_variant, kind varchar(10), \
                 owner sysname)"
                    .into(),
                format!("INSERT INTO @described\n{}", selects.join("\nUNION ALL\n")),
            ],
        );
        true
    }

    fn give_descriptions(&mut self) {
        self.script.push_str(&format!(
            "
-- And given back.
DECLARE @name sysname, @value sql_variant, @kind varchar(10), @owner sysname, @refused int;
WHILE EXISTS (SELECT * FROM @described)
BEGIN
    SELECT TOP (1) @name = name, @value = value, @kind = kind, @owner = owner FROM @described;
    EXEC @refused = sys.sp_addextendedproperty @name, @value,
        N'SCHEMA', {}, N'TABLE', {}, @kind, @owner;
    IF @refused <> 0
        {}    DELETE FROM @described WHERE name = @name AND kind = @kind AND owner = @owner;
END;
",
            literal(&self.design.schema),
            literal(&self.design.table),
            throw("A description could not be given back.")
        ));
    }

    fn drop_default(&self, column: &Column) -> Vec<String> {
        let name = column
            .default
            .as_ref()
            .and_then(|default| default.constraint.as_deref());
        let drop = name.map(|name| self.alter(&format!("DROP CONSTRAINT {}", ident(name))));
        drop.into_iter().collect()
    }

    fn change_columns(&mut self) {
        for (_, column, edit) in self.changes.edits(self.design) {
            let altered = Altered::new(column, edit);
            if altered.is_none() && edit.default.is_none() {
                continue;
            }
            let name = ident(&column.name);
            let replaces = replaces_default(edit, altered.as_ref());
            let default = last_default(column, edit);
            let (mut said, mut statements) = (Vec::new(), Vec::new());
            if replaces {
                statements.extend(self.drop_default(column));
            }
            if let Some(altered) = &altered {
                said.push(format!(
                    "from {} {} to {} {}",
                    column.declared.text,
                    null(column.nullable),
                    altered.to.text,
                    null(altered.nullable)
                ));
                let to = |nullable| {
                    self.alter(&format!(
                        "ALTER COLUMN {name} {}{} {}",
                        altered.to.text,
                        collate(altered),
                        null(nullable)
                    ))
                };
                if let Some(default) = default.as_ref().filter(|_| edit.fill_nulls) {
                    said.push("its NULLs take the default".into());
                    // The value is one of the new type.
                    if altered.retyped {
                        statements.push(to(true));
                    }
                    statements.push(format!(
                        "UPDATE {} SET {name} = {default} WHERE {name} IS NULL",
                        self.table
                    ));
                }
                statements.push(to(altered.nullable));
            }
            match &edit.default {
                Some(Some(text)) => said.push(format!("default {}", text.trim())),
                Some(None) => said.push("without its default".into()),
                None => {}
            }
            if let Some(default) = default.filter(|_| replaces) {
                let last = edit.name.as_deref().unwrap_or(&column.name);
                let kept = column
                    .default
                    .as_ref()
                    .and_then(|was| was.constraint.clone());
                let constraint = kept.unwrap_or_else(|| self.new_constraint(last));
                statements.push(self.alter(&format!(
                    "ADD CONSTRAINT {} DEFAULT {default} FOR {name}",
                    ident(&constraint)
                )));
            }
            self.step(&format!("{name}: {}.", said.join(", ")), statements);
        }
    }

    /// `DF_table_column`, with a number if the table has one already.
    fn new_constraint(&mut self, column: &str) -> String {
        let table = self.changes.table_name().unwrap_or(&self.design.table);
        let taken = |name: &str| {
            let defaults = self
                .design
                .columns
                .iter()
                .filter_map(|column| column.default.as_ref());
            let mut names = defaults
                .filter_map(|default| default.constraint.as_ref())
                .chain(self.design.parts.iter().map(|part| &part.is.name))
                .chain(&self.constraints);
            names.any(|other| other.to_lowercase() == name.to_lowercase())
        };
        let mut number = 1;
        let name = loop {
            let end = if number > 1 {
                format!("_{number}")
            } else {
                String::new()
            };
            let mut name = format!("DF_{table}_{column}");
            while name.encode_utf16().count() + end.len() > 128 {
                name.pop();
            }
            name.push_str(&end);
            if !taken(&name) {
                break name;
            }
            number += 1;
        };
        self.constraints.push(name.clone());
        name
    }

    fn rename_columns(&mut self) {
        // The name it has, the one it will have, and the one it had.
        let edits = self.changes.edits(self.design);
        let mut pending: Vec<(String, &str, &str)> = edits
            .filter_map(|(_, column, edit)| {
                Some((
                    column.name.clone(),
                    edit.name.as_deref()?,
                    column.name.as_str(),
                ))
            })
            .collect();
        let mut waiting = 0;
        while !pending.is_empty() {
            let free = (0..pending.len()).find(|&at| {
                let to = pending[at].1.to_lowercase();
                let mut others = pending.iter().enumerate();
                !others.any(|(other, (name, ..))| other != at && name.to_lowercase() == to)
            });
            if let Some(at) = free {
                let (name, to, was) = pending.remove(at);
                self.rename(
                    &format!("{} is now {}.", ident(was), ident(to)),
                    Some(&name),
                    to,
                );
                continue;
            }
            // They swap names: one has to let its own go first.
            let (name, to, was) = pending.remove(0);
            let aside = loop {
                waiting += 1;
                let aside = format!("renaming {waiting}");
                let columns = self
                    .design
                    .columns
                    .iter()
                    .map(|column| column.name.as_str());
                let last = self
                    .changes
                    .edits(self.design)
                    .filter_map(|(.., edit)| edit.name.as_deref());
                if !columns
                    .chain(last)
                    .any(|other| other.to_lowercase() == aside)
                {
                    break aside;
                }
            };
            self.rename(
                &format!("{} lets its name go to another column.", ident(was)),
                Some(&name),
                &aside,
            );
            pending.push((aside, to, was));
        }
    }

    /// `sp_rename` reads the old name as it is written in a script and takes
    /// the new one as it comes: with brackets, they would be part of it.
    fn rename(&mut self, comment: &str, column: Option<&str>, to: &str) {
        let (name, kind) = match column {
            Some(column) => (format!("{}.{}", self.table, ident(column)), "COLUMN"),
            None => (self.table.clone(), "OBJECT"),
        };
        let declare = if self.renames {
            ""
        } else {
            "DECLARE @failed int;
"
        };
        self.renames = true;
        self.script.push_str(&format!(
            "\n-- {}\n{declare}EXEC @failed = sys.sp_rename {}, {}, N'{kind}';\n\
             IF @failed <> 0\n    {}",
            one_line(comment),
            literal(&name),
            literal(to),
            throw("A name could not be changed.")
        ));
    }

    fn add_columns(&mut self) {
        for (_, added) in self.changes.added() {
            let name = ident(&added.name);
            // The server fills it: there is no `NULL` to talk about.
            let nullable = added.nullable && !added.declared.is_rowversion();
            let mut column = format!("{name} {} {}", added.declared.text, null(nullable));
            if let Some(default) = &added.default {
                let constraint = self.new_constraint(&added.name);
                column.push_str(&format!(
                    " CONSTRAINT {} DEFAULT {}",
                    ident(&constraint),
                    value(default)
                ));
            }
            let statement = self.alter(&format!("ADD {column}"));
            self.step(&format!("{name} is new."), vec![statement]);
        }
    }
}

/// Without it, the column would take the database's. An alias type has none of
/// its own to say.
fn collate(altered: &Altered) -> String {
    let texts = |base: Base| {
        matches!(family(base), Family::Text | Family::OldText) && altered.to.text == base.text()
    };
    match &altered.column.collation {
        Some(collation) if altered.to.base.is_some_and(texts) => format!(" COLLATE {collation}"),
        _ => String::new(),
    }
}
