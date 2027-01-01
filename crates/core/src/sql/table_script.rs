//! `CREATE TABLE` for a table that exists: one query for everything about it,
//! and the script written from its rows.
//!
//! Columns, defaults, keys, checks and rowstore indexes are scripted. Not
//! scripted: partitioning, filegroups, compression and other index options,
//! temporal, memory-optimized, external and ledger tables, sparse, masked and
//! encrypted columns, XML schema collections, `NOT FOR REPLICATION`, triggers,
//! permissions and extended properties. Columnstore, hash, XML, spatial and
//! full-text indexes aren't either, and the script says which it left out, as
//! it does with a default, a check or a foreign key the server doesn't show.

use super::results::ResultSet;
use super::{ident, literal, qualified};

pub(super) type Row = [Option<String>];

pub(super) fn cell(row: &Row, at: usize) -> Option<&str> {
    row.get(at)?.as_deref()
}

pub(super) fn flag(row: &Row, at: usize) -> bool {
    cell(row, at) == Some("1")
}

/// `text` for a `--` comment, which a line break would end.
pub(super) fn one_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// The type of a row of `sys.columns` or `sys.parameters`, as [`data_type`]
/// reads it. The names come from [`type_joins`].
pub(super) fn type_columns(alias: &str) -> [String; 6] {
    [
        "ts.name".into(),
        "ty.name".into(),
        "CONVERT(int, ty.is_user_defined)".into(),
        format!("{alias}.max_length"),
        format!("{alias}.precision"),
        format!("{alias}.scale"),
    ]
}

pub(super) fn type_joins(db: &str, alias: &str) -> String {
    format!(
        "LEFT JOIN {db}.sys.types AS ty ON ty.user_type_id = {alias}.user_type_id\n\
         LEFT JOIN {db}.sys.schemas AS ts ON ts.schema_id = ty.schema_id"
    )
}

/// Keeps the rows whose `id` is the object's: the end of a query's `FROM` and
/// its `WHERE`.
pub(super) fn owner(db: &str, id: &str, schema: &str, name: &str) -> String {
    format!(
        "JOIN {db}.sys.objects AS o ON o.object_id = {id}\n\
         JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
         WHERE s.name = {} AND o.name = {}",
        literal(schema),
        literal(name)
    )
}

/// The type in the six [`type_columns`] from `at`, as it is declared.
pub(super) fn data_type(row: &Row, at: usize) -> Option<String> {
    let name = cell(row, at + 1)?;
    if flag(row, at + 2) {
        return Some(qualified(cell(row, at)?, name));
    }
    let length = |unit: i32| match cell(row, at + 3)?.parse::<i32>().ok()? {
        -1 => Some(format!("{name}(max)")),
        bytes => Some(format!("{name}({})", bytes / unit)),
    };
    match name {
        "char" | "varchar" | "binary" | "varbinary" => length(1),
        "nchar" | "nvarchar" => length(2),
        "decimal" | "numeric" => {
            let (precision, scale) = (cell(row, at + 4)?, cell(row, at + 5)?);
            Some(format!("{name}({precision},{scale})"))
        }
        "time" | "datetime2" | "datetimeoffset" => Some(format!("{name}({})", cell(row, at + 5)?)),
        _ => Some(name.into()),
    }
}

/// Values after `kind` in each row.
pub(super) const WIDTH: usize = 18;

/// Everything [`create`] needs, as rows of text: what the row is about and
/// then its values, `NULL` for the ones its kind doesn't have.
pub fn query(database: &str, schema: &str, table: &str) -> String {
    union(&selects(database, schema, table))
}

/// One of the selects of a [`union`]: rows of `kind`, sorted by `id` and
/// `position`, with at most [`WIDTH`] values.
pub(super) fn part(kind: &str, id: &str, position: &str, values: &[&str], from: String) -> String {
    debug_assert!(values.len() <= WIDTH);
    // The names have the collation of their database and the server's words
    // another: the union needs a single one.
    let mut sql = format!("SELECT {kind} AS kind, {id} AS id, {position} AS position");
    for at in 0..WIDTH {
        let value = values.get(at).map_or("NULL".into(), |value| {
            format!("CONVERT(nvarchar(max), {value}) COLLATE DATABASE_DEFAULT")
        });
        sql.push_str(&format!(",\n{value} AS c{}", at + 1));
    }
    format!("{sql}\n{from}")
}

/// The rows of all of `parts`: the kind and then its values.
pub(super) fn union(parts: &[String]) -> String {
    let names: Vec<_> = (1..=WIDTH).map(|at| format!("u.c{at}")).collect();
    format!(
        "SELECT u.kind, {}\nFROM (\n{}\n) AS u\nORDER BY u.kind, u.id, u.position",
        names.join(", "),
        parts.join("\nUNION ALL\n")
    )
}

/// What [`query`] puts together.
pub(super) fn selects(database: &str, schema: &str, table: &str) -> Vec<String> {
    let db = &ident(database);
    let owner = |id: &str| owner(db, id, schema, table);

    let collation = format!(
        "CASE WHEN c.collation_name = CONVERT(nvarchar(128), \
         DATABASEPROPERTYEX({}, N'Collation')) COLLATE DATABASE_DEFAULT \
         THEN NULL ELSE c.collation_name END",
        literal(database)
    );
    let mut values = vec!["c.name"];
    let types = type_columns("c");
    values.extend(types.iter().map(String::as_str));
    values.extend([
        "c.is_nullable",
        // `sql_variant`.
        "CONVERT(nvarchar(40), ic.seed_value)",
        "CONVERT(nvarchar(40), ic.increment_value)",
        "c.is_computed",
        "cc.definition",
        "cc.is_persisted",
        "CASE WHEN c.default_object_id = 0 THEN 0 ELSE 1 END",
        "dc.name",
        "dc.definition",
        &collation,
        "c.is_rowguidcol",
    ]);
    let columns = part(
        "N'column'",
        "0",
        "c.column_id",
        &values,
        format!(
            "FROM {db}.sys.columns AS c\n{}\n\
             LEFT JOIN {db}.sys.identity_columns AS ic \
             ON ic.object_id = c.object_id AND ic.column_id = c.column_id\n\
             LEFT JOIN {db}.sys.computed_columns AS cc \
             ON cc.object_id = c.object_id AND cc.column_id = c.column_id\n\
             LEFT JOIN {db}.sys.default_constraints AS dc \
             ON dc.object_id = c.default_object_id\n{}",
            type_joins(db, "c"),
            owner("c.object_id")
        ),
    );
    // A partitioning column is in the index with neither a key ordinal nor
    // the included mark.
    let indexes = part(
        "CASE WHEN i.is_primary_key = 1 THEN N'primary' \
         WHEN i.is_unique_constraint = 1 THEN N'unique' ELSE N'index' END",
        "i.index_id",
        "CASE WHEN x.is_included_column = 1 THEN 10000 + x.index_column_id \
         ELSE x.key_ordinal END",
        &[
            "i.name",
            "c.name",
            "x.is_descending_key",
            "x.is_included_column",
            "i.type_desc",
            "i.is_unique",
            "i.filter_definition",
        ],
        format!(
            "FROM {db}.sys.indexes AS i\n\
             JOIN {db}.sys.index_columns AS x \
             ON x.object_id = i.object_id AND x.index_id = i.index_id \
             AND (x.key_ordinal > 0 OR x.is_included_column = 1)\n\
             JOIN {db}.sys.columns AS c \
             ON c.object_id = x.object_id AND c.column_id = x.column_id\n{}\n\
             AND i.type IN (1, 2) AND i.is_hypothetical = 0",
            owner("i.object_id")
        ),
    );
    let foreign = part(
        "N'foreign'",
        "f.object_id",
        "fc.constraint_column_id",
        &[
            "f.name",
            "c.name",
            "rs.name",
            "r.name",
            "rc.name",
            "f.delete_referential_action_desc",
            "f.update_referential_action_desc",
            "f.is_disabled",
            "f.is_not_trusted",
        ],
        format!(
            "FROM {db}.sys.foreign_keys AS f\n\
             JOIN {db}.sys.foreign_key_columns AS fc ON fc.constraint_object_id = f.object_id\n\
             JOIN {db}.sys.columns AS c \
             ON c.object_id = fc.parent_object_id AND c.column_id = fc.parent_column_id\n\
             LEFT JOIN {db}.sys.objects AS r ON r.object_id = fc.referenced_object_id\n\
             LEFT JOIN {db}.sys.schemas AS rs ON rs.schema_id = r.schema_id\n\
             LEFT JOIN {db}.sys.columns AS rc \
             ON rc.object_id = fc.referenced_object_id AND rc.column_id = fc.referenced_column_id\n{}",
            owner("f.parent_object_id")
        ),
    );
    let checks = part(
        "N'check'",
        "k.object_id",
        "0",
        &[
            "k.name",
            "k.definition",
            "k.is_disabled",
            "k.is_not_trusted",
        ],
        format!(
            "FROM {db}.sys.check_constraints AS k\n{}",
            owner("k.parent_object_id")
        ),
    );
    let skipped = part(
        "N'skipped'",
        "i.index_id",
        "0",
        &["i.name", "i.type_desc"],
        format!(
            "FROM {db}.sys.indexes AS i\n{}\n\
             AND i.type NOT IN (0, 1, 2) AND i.is_hypothetical = 0",
            owner("i.object_id")
        ),
    );
    let full_text = part(
        "N'skipped'",
        "0",
        "0",
        &["NULL", "N'FULLTEXT'"],
        format!(
            "FROM {db}.sys.fulltext_indexes AS i\n{}",
            owner("i.object_id")
        ),
    );
    vec![columns, indexes, foreign, checks, skipped, full_text]
}

/// A table's script, in the pieces that can go apart. Each statement is a
/// batch of its own.
pub(super) struct Parts {
    /// What isn't in the others, in words that can have line breaks.
    pub skipped: Vec<String>,
    /// Quoted.
    name: String,
    columns: Vec<String>,
    /// The primary key and then the `UNIQUE`.
    keys: Vec<Ordered>,
    indexes: Vec<Ordered>,
    /// Foreign keys, and then checks.
    pub constraints: Vec<String>,
}

/// A key or an index.
struct Ordered {
    sql: String,
    /// The rows are kept in its order.
    clustered: bool,
}

impl Parts {
    /// The table with its keys, and then its indexes.
    pub fn whole(&self) -> Vec<String> {
        let table = self.table(self.keys.iter());
        let indexes = self.indexes.iter().map(|index| index.sql.clone());
        [table].into_iter().chain(indexes).collect()
    }

    /// For a table that is filled before the rest: with its clustered key or
    /// index alone, and then what adds the others.
    pub fn apart(&self) -> (Vec<String>, Vec<String>) {
        let mut first = vec![self.table(self.keys.iter().filter(|key| key.clustered))];
        let mut later = Vec::new();
        for key in self.keys.iter().filter(|key| !key.clustered) {
            later.push(format!("ALTER TABLE {} ADD {}", self.name, key.sql));
        }
        for index in &self.indexes {
            let goes = if index.clustered {
                &mut first
            } else {
                &mut later
            };
            goes.push(index.sql.clone());
        }
        (first, later)
    }

    fn table<'a>(&'a self, keys: impl Iterator<Item = &'a Ordered>) -> String {
        let lines = self.columns.iter().chain(keys.map(|key| &key.sql));
        let lines: Vec<_> = lines.map(String::as_str).collect();
        format!(
            "CREATE TABLE {} (\n    {}\n)",
            self.name,
            lines.join(",\n    ")
        )
    }
}

/// The table's script from the rows of [`query`]. `None` when the server
/// didn't show the table or one of its columns whole.
pub fn create(database: &str, schema: &str, table: &str, rows: &ResultSet) -> Option<String> {
    let parts = parts(schema, table, rows)?;
    let mut script = format!("USE {}\nGO\n", ident(database));
    for what in &parts.skipped {
        script.push_str(&format!("-- Not scripted: {}\n", one_line(what)));
    }
    for statement in parts.whole().into_iter().chain(parts.constraints) {
        script.push_str(&statement);
        script.push_str("\nGO\n");
    }
    Some(script)
}

/// As [`create`].
pub(super) fn parts(schema: &str, table: &str, rows: &ResultSet) -> Option<Parts> {
    let table = &qualified(schema, table);
    let of = |kind| {
        let rows = rows.rows.iter().map(Vec::as_slice);
        rows.filter(move |row| cell(row, 0) == Some(kind))
    };
    let mut skipped = Vec::new();
    let mut lines = Vec::new();
    for row in of("column") {
        lines.push(column(row)?);
        if flag(row, 14) && cell(row, 16).is_none() {
            skipped.push(format!("{} (DEFAULT)", ident(cell(row, 1)?)));
        }
    }
    if lines.is_empty() {
        return None;
    }
    let ordered = |sql, rows: &[&Row]| Ordered {
        sql,
        clustered: clustered(rows[0]) == "CLUSTERED",
    };
    let mut keys = Vec::new();
    for (kind, words) in [("primary", "PRIMARY KEY"), ("unique", "UNIQUE")] {
        for (name, rows) in by_name(of(kind)) {
            keys.push(ordered(key_constraint(words, name, &rows), &rows));
        }
    }
    let indexes = by_name(of("index")).into_iter();
    let indexes = indexes.map(|(name, rows)| ordered(index(table, name, &rows), &rows));

    let mut constraints = Vec::new();
    for (name, rows) in by_name(of("foreign")) {
        match foreign_key(table, name, &rows) {
            Some(statements) => constraints.extend(statements),
            None => skipped.push(format!("{} (FOREIGN KEY)", ident(name))),
        }
    }
    for (name, rows) in by_name(of("check")) {
        match check(table, name, rows[0]) {
            Some(statements) => constraints.extend(statements),
            None => skipped.push(format!("{} (CHECK)", ident(name))),
        }
    }
    for row in of("skipped") {
        let kind = cell(row, 2).unwrap_or_default();
        skipped.push(match cell(row, 1) {
            Some(name) => format!("{} ({kind} index)", ident(name)),
            None => format!("{kind} index"),
        });
    }
    Some(Parts {
        skipped,
        name: table.clone(),
        columns: lines,
        keys,
        indexes: indexes.collect(),
        constraints,
    })
}

/// A `primary` or `unique` one, from its rows; `words` is `PRIMARY KEY` or
/// `UNIQUE`.
pub(super) fn key_constraint(words: &str, name: &str, rows: &[&Row]) -> String {
    format!(
        "CONSTRAINT {} {words} {} ({})",
        ident(name),
        clustered(rows[0]),
        keys(rows)
    )
}

/// `CREATE INDEX` on `table`, already quoted, from its rows.
pub(super) fn index(table: &str, name: &str, rows: &[&Row]) -> String {
    let unique = if flag(rows[0], 6) { "UNIQUE " } else { "" };
    let mut index = format!(
        "CREATE {unique}{} INDEX {} ON {table} ({})",
        clustered(rows[0]),
        ident(name),
        keys(rows)
    );
    let included: Vec<_> = rows.iter().filter(|row| flag(row, 4)).copied().collect();
    if !included.is_empty() {
        index.push_str(&format!(" INCLUDE ({})", names(&included, 2)));
    }
    if let Some(filter) = cell(rows[0], 7) {
        index.push_str(&format!(" WHERE {filter}"));
    }
    index
}

/// The statements that add a foreign key to `table`, already quoted, from its
/// rows. `None` when the server doesn't show the other table.
pub(super) fn foreign_key(table: &str, name: &str, rows: &[&Row]) -> Option<Vec<String>> {
    let first = rows[0];
    let mut definition = format!(
        "FOREIGN KEY ({}) REFERENCES {} ({})",
        names(rows, 2),
        qualified(cell(first, 3)?, cell(first, 4)?),
        names(rows, 5)
    );
    for (at, event) in [(6, "DELETE"), (7, "UPDATE")] {
        if let Some(action) = cell(first, at).filter(|action| *action != "NO_ACTION") {
            definition.push_str(&format!(" ON {event} {}", action.replace('_', " ")));
        }
    }
    Some(constraint(table, name, &definition, first, 8))
}

/// As [`foreign_key`], for a check and its row.
pub(super) fn check(table: &str, name: &str, row: &Row) -> Option<Vec<String>> {
    let definition = format!("CHECK {}", cell(row, 2)?);
    Some(constraint(table, name, &definition, row, 3))
}

/// `state`: where the row says whether it is disabled, and next whether some
/// row may break it because they weren't checked.
fn constraint(table: &str, name: &str, definition: &str, row: &Row, state: usize) -> Vec<String> {
    let name = ident(name);
    let disabled = flag(row, state);
    let (comment, unchecked) = if disabled || flag(row, state + 1) {
        (
            "-- Its existing rows aren't checked, as on the original.\n",
            " WITH NOCHECK",
        )
    } else {
        ("", "")
    };
    let mut statements = vec![format!(
        "{comment}ALTER TABLE {table}{unchecked} ADD CONSTRAINT {name} {definition}"
    )];
    if disabled {
        statements.push(format!("ALTER TABLE {table} NOCHECK CONSTRAINT {name}"));
    }
    statements
}

fn column(row: &Row) -> Option<String> {
    let mut text = ident(cell(row, 1)?);
    let null = if flag(row, 8) { " NULL" } else { " NOT NULL" };
    if flag(row, 11) {
        text.push_str(&format!(" AS {}", cell(row, 12)?));
        if flag(row, 13) {
            text.push_str(" PERSISTED");
            if !flag(row, 8) {
                text.push_str(null);
            }
        }
        return Some(text);
    }
    text.push_str(&format!(" {}", data_type(row, 2)?));
    // An alias type doesn't take one.
    if let Some(collation) = cell(row, 17).filter(|_| !flag(row, 4)) {
        text.push_str(&format!(" COLLATE {collation}"));
    }
    if let (Some(seed), Some(increment)) = (cell(row, 9), cell(row, 10)) {
        text.push_str(&format!(" IDENTITY({seed},{increment})"));
    }
    if flag(row, 18) {
        text.push_str(" ROWGUIDCOL");
    }
    text.push_str(null);
    if let (Some(name), Some(default)) = (cell(row, 15), cell(row, 16)) {
        text.push_str(&format!(" CONSTRAINT {} DEFAULT {default}", ident(name)));
    }
    Some(text)
}

/// The rows of each index or constraint, in the order they came.
pub(super) fn by_name<'a>(rows: impl Iterator<Item = &'a Row>) -> Vec<(&'a str, Vec<&'a Row>)> {
    let mut found: Vec<(&str, Vec<&Row>)> = Vec::new();
    for row in rows {
        let Some(name) = cell(row, 1) else { continue };
        match found.iter_mut().find(|(other, _)| *other == name) {
            Some((_, rows)) => rows.push(row),
            None => found.push((name, vec![row])),
        }
    }
    found
}

fn names(rows: &[&Row], at: usize) -> String {
    let names = rows.iter().filter_map(|row| cell(row, at)).map(ident);
    names.collect::<Vec<_>>().join(", ")
}

fn keys(rows: &[&Row]) -> String {
    let keys = rows.iter().filter(|row| !flag(row, 4)).filter_map(|row| {
        let order = if flag(row, 3) { " DESC" } else { "" };
        Some(format!("{}{order}", ident(cell(row, 2)?)))
    });
    keys.collect::<Vec<_>>().join(", ")
}

fn clustered(row: &Row) -> &'static str {
    match cell(row, 5) {
        Some("CLUSTERED") => "CLUSTERED",
        _ => "NONCLUSTERED",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows as `query` returns them, `NULL` for `None`.
    fn set(rows: &[&[&str]]) -> ResultSet {
        let mut set = ResultSet::default();
        for row in rows {
            set.push(
                row.iter()
                    .map(|value| (*value != "NULL").then(|| value.to_string()))
                    .collect(),
            );
        }
        set
    }

    const ID: &[&str] = &["column", "id", "sys", "int", "0", "4", "10", "0", "0"];

    fn created(rows: &[&[&str]]) -> String {
        create("db", "dbo", "t", &set(rows)).unwrap()
    }

    #[test]
    fn types_carry_the_length_or_precision_they_are_declared_with() {
        for (name, length, precision, scale, expected) in [
            ("int", "4", "10", "0", "int"),
            ("char", "10", "0", "0", "char(10)"),
            ("varchar", "-1", "0", "0", "varchar(max)"),
            ("nchar", "10", "0", "0", "nchar(5)"),
            ("nvarchar", "100", "0", "0", "nvarchar(50)"),
            ("nvarchar", "-1", "0", "0", "nvarchar(max)"),
            ("varbinary", "16", "0", "0", "varbinary(16)"),
            ("decimal", "9", "18", "4", "decimal(18,4)"),
            ("numeric", "5", "9", "0", "numeric(9,0)"),
            ("datetime2", "8", "27", "7", "datetime2(7)"),
            ("time", "3", "8", "0", "time(0)"),
            ("datetimeoffset", "9", "30", "3", "datetimeoffset(3)"),
            ("datetime", "8", "23", "3", "datetime"),
            ("float", "8", "53", "0", "float"),
            ("real", "4", "24", "0", "real"),
            ("ntext", "16", "0", "0", "ntext"),
            ("xml", "-1", "0", "0", "xml"),
        ] {
            let row = set(&[&["sys", name, "0", length, precision, scale]]);
            assert_eq!(data_type(&row.rows[0], 0).as_deref(), Some(expected));
        }
        let alias = set(&[&["my]s", "Phone", "1", "40", "0", "0"]]);
        let alias = data_type(&alias.rows[0], 0);
        assert_eq!(alias.as_deref(), Some("[my]]s].[Phone]"));
        let hidden = set(&[&["NULL", "NULL", "NULL", "40", "0", "0"]]);
        assert_eq!(data_type(&hidden.rows[0], 0), None);
    }

    #[test]
    fn a_whole_table() {
        let rows = set(&[
            &[
                "column", "id", "sys", "int", "0", "4", "10", "0", "0", "1", "5", "0", "NULL",
                "NULL", "0", "NULL", "NULL", "NULL", "0",
            ],
            &[
                "column",
                "na]me",
                "sys",
                "nvarchar",
                "0",
                "100",
                "0",
                "0",
                "1",
                "NULL",
                "NULL",
                "0",
                "NULL",
                "NULL",
                "1",
                "DF_n",
                "(N'it''s')",
                "Latin1_General_BIN2",
                "0",
            ],
            &[
                "column",
                "phone",
                "dbo",
                "Phone",
                "1",
                "40",
                "0",
                "0",
                "1",
                "NULL",
                "NULL",
                "0",
                "NULL",
                "NULL",
                "0",
                "NULL",
                "NULL",
                "Latin1_General_BIN2",
                "0",
            ],
            &[
                "column",
                "guid",
                "sys",
                "uniqueidentifier",
                "0",
                "16",
                "0",
                "0",
                "0",
                "NULL",
                "NULL",
                "0",
                "NULL",
                "NULL",
                "0",
                "NULL",
                "NULL",
                "NULL",
                "1",
            ],
            &[
                "column",
                "twice",
                "sys",
                "int",
                "0",
                "4",
                "10",
                "0",
                "1",
                "NULL",
                "NULL",
                "1",
                "([id]*(2))",
                "0",
                "0",
                "NULL",
                "NULL",
                "NULL",
                "0",
            ],
            &[
                "column",
                "kept",
                "sys",
                "int",
                "0",
                "4",
                "10",
                "0",
                "0",
                "NULL",
                "NULL",
                "1",
                "([id]*(3))",
                "1",
                "0",
                "NULL",
                "NULL",
                "NULL",
                "0",
            ],
            &["primary", "PK_t", "id", "0", "0", "CLUSTERED", "1", "NULL"],
            &[
                "primary",
                "PK_t",
                "guid",
                "1",
                "0",
                "CLUSTERED",
                "1",
                "NULL",
            ],
            &[
                "unique",
                "UQ_t",
                "phone",
                "0",
                "0",
                "NONCLUSTERED",
                "1",
                "NULL",
            ],
            &[
                "index",
                "IX_a",
                "phone",
                "0",
                "0",
                "NONCLUSTERED",
                "1",
                "([phone]>'a')",
            ],
            &[
                "index",
                "IX_a",
                "id",
                "1",
                "0",
                "NONCLUSTERED",
                "1",
                "([phone]>'a')",
            ],
            &[
                "index",
                "IX_a",
                "guid",
                "0",
                "1",
                "NONCLUSTERED",
                "1",
                "([phone]>'a')",
            ],
            &[
                "index",
                "IX_a",
                "na]me",
                "0",
                "1",
                "NONCLUSTERED",
                "1",
                "([phone]>'a')",
            ],
            &["index", "IX_b", "phone", "0", "0", "CLUSTERED", "0", "NULL"],
            &[
                "foreign", "FK_a", "id", "s", "o'ther", "a", "SET_NULL", "CASCADE", "1",
            ],
            &[
                "foreign", "FK_a", "guid", "s", "o'ther", "b", "SET_NULL", "CASCADE", "1",
            ],
            &[
                "foreign",
                "FK_b",
                "id",
                "dbo",
                "t",
                "id",
                "NO_ACTION",
                "NO_ACTION",
                "0",
            ],
            &["check", "CK_a", "([id]>(0))", "0"],
            &["check", "CK_b", "([id]<(9))", "1"],
        ]);
        assert_eq!(
            create("d]b", "dbo", "t's", &rows).unwrap(),
            "\
USE [d]]b]
GO
CREATE TABLE [dbo].[t's] (
    [id] int IDENTITY(1,5) NOT NULL,
    [na]]me] nvarchar(50) COLLATE Latin1_General_BIN2 NULL CONSTRAINT [DF_n] DEFAULT (N'it''s'),
    [phone] [dbo].[Phone] NULL,
    [guid] uniqueidentifier ROWGUIDCOL NOT NULL,
    [twice] AS ([id]*(2)),
    [kept] AS ([id]*(3)) PERSISTED NOT NULL,
    CONSTRAINT [PK_t] PRIMARY KEY CLUSTERED ([id], [guid] DESC),
    CONSTRAINT [UQ_t] UNIQUE NONCLUSTERED ([phone])
)
GO
CREATE UNIQUE NONCLUSTERED INDEX [IX_a] ON [dbo].[t's] ([phone], [id] DESC) \
INCLUDE ([guid], [na]]me]) WHERE ([phone]>'a')
GO
CREATE CLUSTERED INDEX [IX_b] ON [dbo].[t's] ([phone])
GO
-- Its existing rows aren't checked, as on the original.
ALTER TABLE [dbo].[t's] WITH NOCHECK ADD CONSTRAINT [FK_a] FOREIGN KEY ([id], [guid]) \
REFERENCES [s].[o'ther] ([a], [b]) ON DELETE SET NULL ON UPDATE CASCADE
GO
ALTER TABLE [dbo].[t's] NOCHECK CONSTRAINT [FK_a]
GO
ALTER TABLE [dbo].[t's] ADD CONSTRAINT [FK_b] FOREIGN KEY ([id]) REFERENCES [dbo].[t] ([id])
GO
ALTER TABLE [dbo].[t's] ADD CONSTRAINT [CK_a] CHECK ([id]>(0))
GO
-- Its existing rows aren't checked, as on the original.
ALTER TABLE [dbo].[t's] WITH NOCHECK ADD CONSTRAINT [CK_b] CHECK ([id]<(9))
GO
ALTER TABLE [dbo].[t's] NOCHECK CONSTRAINT [CK_b]
GO
"
        );
    }

    #[test]
    fn a_table_to_fill_has_only_its_clustered_index_and_the_rest_comes_after() {
        let key = |kind, name, order| [kind, name, "id", "0", "0", order, "1", "NULL"];
        let apart = |primary, unique, index| {
            let keys = [
                key("primary", "PK", primary),
                key("unique", "UQ", unique),
                key("index", "IX", index),
            ];
            let rows = set(&[ID, &keys[0], &keys[1], &keys[2]]);
            parts("dbo", "t]", &rows).unwrap().apart()
        };
        let (first, later) = apart("CLUSTERED", "NONCLUSTERED", "NONCLUSTERED");
        assert_eq!(
            first,
            ["CREATE TABLE [dbo].[t]]] (\n    [id] int NOT NULL,\n    \
              CONSTRAINT [PK] PRIMARY KEY CLUSTERED ([id])\n)"]
        );
        assert_eq!(
            later,
            [
                "ALTER TABLE [dbo].[t]]] ADD CONSTRAINT [UQ] UNIQUE NONCLUSTERED ([id])",
                "CREATE UNIQUE NONCLUSTERED INDEX [IX] ON [dbo].[t]]] ([id])"
            ]
        );
        let (first, later) = apart("NONCLUSTERED", "NONCLUSTERED", "CLUSTERED");
        assert_eq!(
            first,
            [
                "CREATE TABLE [dbo].[t]]] (\n    [id] int NOT NULL\n)",
                "CREATE UNIQUE CLUSTERED INDEX [IX] ON [dbo].[t]]] ([id])"
            ]
        );
        assert_eq!(later.len(), 2);
    }

    #[test]
    fn a_constraint_the_server_does_not_trust_is_added_without_checking_the_rows() {
        let foreign = |disabled, untrusted| {
            created(&[
                ID,
                &[
                    "foreign",
                    "FK",
                    "id",
                    "s",
                    "o",
                    "a",
                    "NO_ACTION",
                    "NO_ACTION",
                    disabled,
                    untrusted,
                ],
                &["check", "CK", "(1=1)", disabled, untrusted],
            ])
        };
        let start = "USE [db]\nGO\nCREATE TABLE [dbo].[t] (\n    [id] int NOT NULL\n)\nGO\n";
        assert_eq!(
            foreign("0", "0"),
            format!(
                "{start}ALTER TABLE [dbo].[t] ADD CONSTRAINT [FK] FOREIGN KEY ([id]) \
                 REFERENCES [s].[o] ([a])\nGO\n\
                 ALTER TABLE [dbo].[t] ADD CONSTRAINT [CK] CHECK (1=1)\nGO\n"
            )
        );
        let untrusted = foreign("0", "1");
        assert_eq!(
            untrusted,
            format!(
                "{start}-- Its existing rows aren't checked, as on the original.\n\
                 ALTER TABLE [dbo].[t] WITH NOCHECK ADD CONSTRAINT [FK] FOREIGN KEY ([id]) \
                 REFERENCES [s].[o] ([a])\nGO\n\
                 -- Its existing rows aren't checked, as on the original.\n\
                 ALTER TABLE [dbo].[t] WITH NOCHECK ADD CONSTRAINT [CK] CHECK (1=1)\nGO\n"
            )
        );
        let sql = query("db", "dbo", "t");
        assert!(sql.contains("f.is_not_trusted") && sql.contains("k.is_not_trusted"));
    }

    #[test]
    fn what_was_left_out_is_said_and_stays_in_its_comment() {
        let bound = &[
            "column", "b", "sys", "int", "0", "4", "10", "0", "1", "NULL", "NULL", "0", "NULL",
            "NULL", "1", "NULL", "NULL", "NULL", "0",
        ];
        assert_eq!(
            created(&[
                ID,
                bound,
                &[
                    "foreign",
                    "FK",
                    "id",
                    "NULL",
                    "NULL",
                    "NULL",
                    "NO_ACTION",
                    "NO_ACTION",
                    "0"
                ],
                &["check", "CK", "NULL", "0"],
                &["skipped", "CS\nDROP TABLE x", "NONCLUSTERED COLUMNSTORE"],
                &["skipped", "NULL", "FULLTEXT"],
            ]),
            "\
USE [db]
GO
-- Not scripted: [b] (DEFAULT)
-- Not scripted: [FK] (FOREIGN KEY)
-- Not scripted: [CK] (CHECK)
-- Not scripted: [CS DROP TABLE x] (NONCLUSTERED COLUMNSTORE index)
-- Not scripted: FULLTEXT index
CREATE TABLE [dbo].[t] (
    [id] int NOT NULL,
    [b] int NULL
)
GO
"
        );
    }

    #[test]
    fn a_table_the_server_does_not_fully_show_is_not_scripted() {
        let hidden: &[&str] = &[
            "column", "c", "sys", "int", "0", "4", "10", "0", "1", "NULL", "NULL", "1", "NULL",
        ];
        let untyped: &[&str] = &["column", "c", "NULL", "NULL"];
        let cases: [&[&[&str]]; 5] = [&[], &[&["check"]], &[&[]], &[ID, hidden], &[ID, untyped]];
        for rows in cases {
            assert_eq!(create("db", "dbo", "t", &set(rows)), None, "{rows:?}");
        }
        // Short rows only lose what they lack.
        created(&[
            ID,
            &["primary"],
            &["index", "a"],
            &["foreign"],
            &["skipped"],
            &["check"],
        ]);
    }

    #[test]
    fn the_query_reads_one_table_of_its_own_database() {
        let sql = query("d]b", "s'x", "t'y");
        let own = sql.matches("[d]]b].sys.").count();
        assert_eq!(sql.matches("sys.").count(), own);
        // Every part of the union looks at the same table with the same width.
        let parts: Vec<_> = sql.split("UNION ALL").collect();
        assert_eq!(parts.len(), 6);
        for part in parts {
            let table = "s.name = N's''x' AND o.name = N't''y'";
            assert!(part.contains(table), "{part}");
            assert!(
                part.contains(" AS c18\n") && !part.contains("c19"),
                "{part}"
            );
        }
    }
}
