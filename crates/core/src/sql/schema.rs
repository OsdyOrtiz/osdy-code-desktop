//! What a database holds, read at once: for completing names, drawing its
//! tables and telling an agent about them.

use std::collections::HashMap;

use super::results::ResultSet;
use super::table_script::{cell, data_type, flag, one_line, type_columns, type_joins};
use super::{ident, qualified};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Schema {
    /// By schema and name.
    pub objects: Vec<Object>,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Table,
    View,
    Procedure,
    /// Used in `FROM`.
    TableFunction,
    /// Used as a value.
    ScalarFunction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub kind: Kind,
    pub schema: String,
    pub name: String,
    /// In order. A procedure's or function's parameters are here too, with
    /// their `@`.
    pub columns: Vec<Column>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// As it is declared: `nvarchar(50)`.
    pub kind: String,
    pub nullable: bool,
    /// Part of the primary key.
    pub key: bool,
}

/// A foreign key, with its columns in pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    /// Schema and table.
    pub from: (String, String),
    pub to: (String, String),
    pub columns: Vec<(String, String)>,
}

/// A function, for who writes a call to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub schema: String,
    pub name: String,
    /// It gives a table, to read `FROM`.
    pub table: bool,
    /// Names, with their `@`, and types. Which ones have a default isn't here:
    /// the server only has it in the function's code.
    pub parameters: Vec<(String, String)>,
    /// A table's columns, or a single type without a name.
    pub returns: Vec<(String, String)>,
    /// What its `MS_Description` says, when somebody wrote one.
    pub description: String,
}

/// Every table, view, procedure and function, a row for each column or
/// parameter and one for an object without any. What a function that gives a
/// value returns is the parameter without a name. For [`Schema::parse`] and
/// [`functions`].
///
/// A big database can pass the rows a [`ResultSet`] keeps: tables go first, so
/// that routines are what is cut.
pub fn objects_query(database: &str) -> String {
    let db = &ident(database);
    // `sys.parameters.is_nullable` doesn't exist before SQL Server 2014. A
    // function that returns a table has both columns and parameters, numbered
    // alike: only a column may match the key's.
    format!(
        "SELECT s.name AS schema_name, o.name AS name, o.type AS kind, m.name AS member, \
         {}, m.is_nullable, \
         CASE WHEN x.column_id IS NULL THEN 0 ELSE 1 END AS in_primary_key, \
         CONVERT(nvarchar(4000), e.value) AS description\n\
         FROM {db}.sys.objects AS o\n\
         JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
         LEFT JOIN (\n\
         SELECT c.object_id, 1 AS is_column, c.column_id AS position, c.name, c.user_type_id, \
         c.max_length, c.precision, c.scale, CONVERT(int, c.is_nullable) AS is_nullable\n\
         FROM {db}.sys.columns AS c\n\
         UNION ALL\n\
         SELECT p.object_id, 0, p.parameter_id, p.name, p.user_type_id, \
         p.max_length, p.precision, p.scale, 1\n\
         FROM {db}.sys.parameters AS p\n\
         ) AS m ON m.object_id = o.object_id\n\
         {}\n\
         LEFT JOIN {db}.sys.indexes AS i ON i.object_id = o.object_id AND i.is_primary_key = 1\n\
         LEFT JOIN {db}.sys.index_columns AS x ON x.object_id = i.object_id \
         AND x.index_id = i.index_id AND x.key_ordinal > 0 \
         AND m.is_column = 1 AND x.column_id = m.position\n\
         LEFT JOIN {db}.sys.extended_properties AS e ON e.class = 1 \
         AND e.major_id = o.object_id AND e.minor_id = 0 AND e.name = N'MS_Description' \
         AND o.type IN ('IF', 'TF', 'FT', 'FN', 'FS')\n\
         WHERE o.is_ms_shipped = 0 \
         AND o.type IN ('U', 'V', 'P', 'PC', 'X', 'IF', 'TF', 'FT', 'FN', 'FS')\n\
         ORDER BY CASE o.type WHEN 'U' THEN 0 WHEN 'V' THEN 1 ELSE 2 END, \
         s.name, o.name, m.is_column, m.position",
        type_columns("m").join(", "),
        type_joins(db, "m"),
    )
}

/// The foreign keys, a row for each pair of columns. For [`Schema::parse`].
pub fn links_query(database: &str) -> String {
    let db = &ident(database);
    format!(
        "SELECT f.name AS name, s.name AS from_schema, o.name AS from_table, \
         c.name AS from_column, \
         rs.name AS to_schema, r.name AS to_table, rc.name AS to_column\n\
         FROM {db}.sys.foreign_keys AS f\n\
         JOIN {db}.sys.foreign_key_columns AS fc ON fc.constraint_object_id = f.object_id\n\
         JOIN {db}.sys.objects AS o ON o.object_id = f.parent_object_id\n\
         JOIN {db}.sys.schemas AS s ON s.schema_id = o.schema_id\n\
         JOIN {db}.sys.columns AS c \
         ON c.object_id = fc.parent_object_id AND c.column_id = fc.parent_column_id\n\
         JOIN {db}.sys.objects AS r ON r.object_id = f.referenced_object_id\n\
         JOIN {db}.sys.schemas AS rs ON rs.schema_id = r.schema_id\n\
         JOIN {db}.sys.columns AS rc \
         ON rc.object_id = fc.referenced_object_id AND rc.column_id = fc.referenced_column_id\n\
         WHERE o.is_ms_shipped = 0 AND r.is_ms_shipped = 0\n\
         ORDER BY s.name, o.name, f.name, fc.constraint_column_id"
    )
}

impl Kind {
    /// From `sys.objects.type`, padded to two characters.
    fn parse(code: &str) -> Option<Self> {
        Some(match code.trim_end() {
            "U" => Self::Table,
            "V" => Self::View,
            "P" | "PC" | "X" => Self::Procedure,
            "IF" | "TF" | "FT" => Self::TableFunction,
            "FN" | "FS" => Self::ScalarFunction,
            _ => return None,
        })
    }

    fn word(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::View => "view",
            Self::Procedure => "procedure",
            Self::TableFunction => "table function",
            Self::ScalarFunction => "scalar function",
        }
    }
}

impl Object {
    fn line(&self) -> String {
        let name = qualified(&self.schema, &self.name);
        format!("{} {}\n", self.kind.word(), one_line(&name))
    }

    /// Whether `name`, in lower case, is this object's, with or without its
    /// schema and brackets.
    fn is_called(&self, name: &str) -> bool {
        let forms = |name: &str| [name.to_lowercase(), ident(name).to_lowercase()];
        let own = forms(&self.name);
        own.iter().any(|own| own == name)
            || forms(&self.schema).iter().any(|schema| {
                let rest = name.strip_prefix(schema.as_str());
                let rest = rest.and_then(|rest| rest.strip_prefix('.'));
                rest.is_some_and(|rest| own.iter().any(|own| own == rest))
            })
    }
}

impl Column {
    fn line(&self) -> String {
        // A parameter is a variable: neither delimited nor declared nullable.
        let parameter = self.name.starts_with('@');
        let mut text = if parameter {
            self.name.clone()
        } else {
            ident(&self.name)
        };
        if !self.kind.is_empty() {
            text.push_str(&format!(" {}", self.kind));
        }
        if !parameter {
            text.push_str(if self.nullable { " null" } else { " not null" });
        }
        if self.key {
            text.push_str(" primary key");
        }
        format!("  {}\n", one_line(&text))
    }
}

impl Link {
    fn line(&self, words: &str, other: &(String, String)) -> String {
        let pairs = self.columns.iter();
        let pairs = pairs.map(|(from, to)| format!("{} = {}", ident(from), ident(to)));
        let text = format!(
            "{words} {}: {} (foreign key {})",
            qualified(&other.0, &other.1),
            pairs.collect::<Vec<_>>().join(", "),
            ident(&self.name)
        );
        format!("  {}\n", one_line(&text))
    }
}

/// The functions among the rows of [`objects_query`], by schema and name.
pub fn functions(objects: &ResultSet) -> Vec<Function> {
    let mut found: Vec<Function> = Vec::new();
    for row in &objects.rows {
        let (Some(schema), Some(name)) = (cell(row, 0), cell(row, 1)) else {
            continue;
        };
        let table = match cell(row, 2).and_then(Kind::parse) {
            Some(Kind::TableFunction) => true,
            Some(Kind::ScalarFunction) => false,
            _ => continue,
        };
        // Each one's rows come together.
        let same = |last: &&mut Function| last.schema == schema && last.name == name;
        if found.last_mut().filter(same).is_none() {
            found.push(Function {
                schema: schema.into(),
                name: name.into(),
                table,
                parameters: Vec::new(),
                returns: Vec::new(),
                description: cell(row, 12).unwrap_or_default().trim().into(),
            });
        }
        if let (Some(function), Some(member)) = (found.last_mut(), cell(row, 3)) {
            let kind = data_type(row, 4).unwrap_or_default();
            let list = match member.starts_with('@') {
                true => &mut function.parameters,
                false => &mut function.returns,
            };
            list.push((member.into(), kind));
        }
    }
    found.sort_by(|a, b| (&a.schema, &a.name).cmp(&(&b.schema, &b.name)));
    found
}

impl Schema {
    /// From the rows of [`objects_query`] and [`links_query`]; the ones that
    /// lack a name are left out.
    pub fn parse(objects: &ResultSet, links: &ResultSet) -> Schema {
        let mut schema = Schema::default();
        let mut known = HashMap::new();
        for row in &objects.rows {
            let (Some(owner), Some(name)) = (cell(row, 0), cell(row, 1)) else {
                continue;
            };
            let Some(kind) = cell(row, 2).and_then(Kind::parse) else {
                continue;
            };
            let at = *known.entry((owner, name)).or_insert_with(|| {
                schema.objects.push(Object {
                    kind,
                    schema: owner.into(),
                    name: name.into(),
                    columns: Vec::new(),
                });
                schema.objects.len() - 1
            });
            if let Some(column) = cell(row, 3).filter(|name| !name.is_empty()) {
                schema.objects[at].columns.push(Column {
                    name: column.into(),
                    kind: data_type(row, 4).unwrap_or_default(),
                    nullable: flag(row, 10),
                    key: flag(row, 11),
                });
            }
        }

        let mut known = HashMap::new();
        for row in &links.rows {
            let cells: Option<Vec<_>> = (0..7).map(|at| cell(row, at)).collect();
            let Some(&[name, owner, table, column, to_owner, to_table, to_column]) =
                cells.as_deref()
            else {
                continue;
            };
            let at = *known.entry((owner, table, name)).or_insert_with(|| {
                schema.links.push(Link {
                    name: name.into(),
                    from: (owner.into(), table.into()),
                    to: (to_owner.into(), to_table.into()),
                    columns: Vec::new(),
                });
                schema.links.len() - 1
            });
            let pair = (column.into(), to_column.into());
            schema.links[at].columns.push(pair);
        }

        let by_name = |a: &Object, b: &Object| (&a.schema, &a.name).cmp(&(&b.schema, &b.name));
        schema.objects.sort_by(by_name);
        let by_table = |a: &Link, b: &Link| (&a.from, &a.name).cmp(&(&b.from, &b.name));
        schema.links.sort_by(by_table);
        schema
    }

    /// The named objects for an agent, a block each: columns and foreign keys,
    /// out and in. A name goes with or without its schema and brackets, in any
    /// case; one in several schemas gives them all.
    ///
    /// Names are whatever someone called things: a line break in one can't
    /// start a line that reads as ours.
    pub fn text(&self, names: &[&str]) -> String {
        let mut shown: Vec<&Object> = Vec::new();
        let mut blocks = Vec::new();
        for name in names {
            let wanted = name.trim().to_lowercase();
            let found = self.objects.iter().filter(|o| o.is_called(&wanted));
            let found: Vec<_> = found.collect();
            if found.is_empty() {
                blocks.push(format!("{}: not found\n", one_line(name)));
            }
            for object in found {
                if !shown.contains(&object) {
                    shown.push(object);
                    blocks.push(self.block(object));
                }
            }
        }
        blocks.join("\n")
    }

    fn block(&self, object: &Object) -> String {
        let is_own = |end: &(String, String)| end.0 == object.schema && end.1 == object.name;
        let mut text = object.line();
        text.extend(object.columns.iter().map(Column::line));
        // One to itself is said once.
        let (out, others): (Vec<_>, Vec<_>) = self.links.iter().partition(|l| is_own(&l.from));
        text.extend(out.iter().map(|l| l.line("references", &l.to)));
        let into = others.iter().filter(|l| is_own(&l.to));
        text.extend(into.map(|l| l.line("referenced by", &l.from)));
        text
    }

    /// Only the names of the objects with `search` in theirs, their schema's
    /// or a column's, in any case; of all when it is blank. At most `limit`,
    /// and how many more there are.
    pub fn outline(&self, search: &str, limit: usize) -> String {
        let search = search.trim().to_lowercase();
        let holds = |text: &str| text.to_lowercase().contains(&search);
        let found = self.objects.iter().filter(|o| {
            holds(&format!("{}.{}", o.schema, o.name)) || o.columns.iter().any(|c| holds(&c.name))
        });
        let found: Vec<_> = found.collect();
        let mut text: String = found.iter().take(limit).map(|o| o.line()).collect();
        if found.len() > limit {
            text.push_str(&format!("… and {} more\n", found.len() - limit));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows as the queries return them, `NULL` for `None`.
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

    /// A row of the objects' query for an `int`.
    fn int<'a>(
        owner: &'a str,
        name: &'a str,
        column: &'a str,
        null: bool,
        key: bool,
    ) -> Vec<&'a str> {
        let bit = |on| if on { "1" } else { "0" };
        vec![
            owner,
            name,
            "U ",
            column,
            "sys",
            "int",
            "0",
            "4",
            "10",
            "0",
            bit(null),
            bit(key),
        ]
    }

    fn sample() -> Schema {
        Schema::parse(
            &set(&[
                &int("sales", "Orders", "id", false, true),
                &int("sales", "Orders", "customer", false, false),
                &int("sales", "Orders", "parent", true, false),
                &int("dbo", "Custo]mers", "id", false, true),
                &[
                    "dbo",
                    "Custo]mers",
                    "U ",
                    "full\nname",
                    "sys",
                    "nvarchar",
                    "0",
                    "100",
                    "0",
                    "0",
                    "1",
                    "0",
                ],
                &[
                    "dbo", "Refresh", "P ", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL",
                    "NULL", "0",
                ],
                &[
                    "dbo", "Find", "TF", "@text", "dbo", "Phone", "1", "40", "0", "0", "1", "0",
                ],
                &[
                    "dbo", "Find", "TF", "total", "sys", "decimal", "0", "9", "18", "2", "1", "0",
                ],
                &["dbo", "Tax", "FN", "NULL"],
                &["dbo", "Open Orders", "V ", "id"],
            ]),
            &set(&[
                &[
                    "FK_parent",
                    "sales",
                    "Orders",
                    "parent",
                    "sales",
                    "Orders",
                    "id",
                ],
                &[
                    "FK_customer",
                    "sales",
                    "Orders",
                    "customer",
                    "dbo",
                    "Custo]mers",
                    "id",
                ],
            ]),
        )
    }

    #[test]
    fn one_query_reads_every_object_with_its_columns_or_parameters() {
        assert_eq!(
            objects_query("d]b"),
            "\
SELECT s.name AS schema_name, o.name AS name, o.type AS kind, m.name AS member, \
ts.name, ty.name, CONVERT(int, ty.is_user_defined), m.max_length, m.precision, m.scale, \
m.is_nullable, CASE WHEN x.column_id IS NULL THEN 0 ELSE 1 END AS in_primary_key, \
CONVERT(nvarchar(4000), e.value) AS description
FROM [d]]b].sys.objects AS o
JOIN [d]]b].sys.schemas AS s ON s.schema_id = o.schema_id
LEFT JOIN (
SELECT c.object_id, 1 AS is_column, c.column_id AS position, c.name, c.user_type_id, \
c.max_length, c.precision, c.scale, CONVERT(int, c.is_nullable) AS is_nullable
FROM [d]]b].sys.columns AS c
UNION ALL
SELECT p.object_id, 0, p.parameter_id, p.name, p.user_type_id, \
p.max_length, p.precision, p.scale, 1
FROM [d]]b].sys.parameters AS p
) AS m ON m.object_id = o.object_id
LEFT JOIN [d]]b].sys.types AS ty ON ty.user_type_id = m.user_type_id
LEFT JOIN [d]]b].sys.schemas AS ts ON ts.schema_id = ty.schema_id
LEFT JOIN [d]]b].sys.indexes AS i ON i.object_id = o.object_id AND i.is_primary_key = 1
LEFT JOIN [d]]b].sys.index_columns AS x ON x.object_id = i.object_id \
AND x.index_id = i.index_id AND x.key_ordinal > 0 \
AND m.is_column = 1 AND x.column_id = m.position
LEFT JOIN [d]]b].sys.extended_properties AS e ON e.class = 1 \
AND e.major_id = o.object_id AND e.minor_id = 0 AND e.name = N'MS_Description' \
AND o.type IN ('IF', 'TF', 'FT', 'FN', 'FS')
WHERE o.is_ms_shipped = 0 \
AND o.type IN ('U', 'V', 'P', 'PC', 'X', 'IF', 'TF', 'FT', 'FN', 'FS')
ORDER BY CASE o.type WHEN 'U' THEN 0 WHEN 'V' THEN 1 ELSE 2 END, \
s.name, o.name, m.is_column, m.position"
        );
    }

    #[test]
    fn another_query_reads_the_foreign_keys_a_row_per_pair() {
        assert_eq!(
            links_query("d]b"),
            "\
SELECT f.name AS name, s.name AS from_schema, o.name AS from_table, c.name AS from_column, \
rs.name AS to_schema, r.name AS to_table, rc.name AS to_column
FROM [d]]b].sys.foreign_keys AS f
JOIN [d]]b].sys.foreign_key_columns AS fc ON fc.constraint_object_id = f.object_id
JOIN [d]]b].sys.objects AS o ON o.object_id = f.parent_object_id
JOIN [d]]b].sys.schemas AS s ON s.schema_id = o.schema_id
JOIN [d]]b].sys.columns AS c \
ON c.object_id = fc.parent_object_id AND c.column_id = fc.parent_column_id
JOIN [d]]b].sys.objects AS r ON r.object_id = f.referenced_object_id
JOIN [d]]b].sys.schemas AS rs ON rs.schema_id = r.schema_id
JOIN [d]]b].sys.columns AS rc \
ON rc.object_id = fc.referenced_object_id AND rc.column_id = fc.referenced_column_id
WHERE o.is_ms_shipped = 0 AND r.is_ms_shipped = 0
ORDER BY s.name, o.name, f.name, fc.constraint_column_id"
        );
    }

    #[test]
    fn objects_come_by_schema_and_name_with_their_columns_in_order() {
        let schema = sample();
        let found: Vec<_> = schema
            .objects
            .iter()
            .map(|o| (o.kind, o.schema.as_str(), o.name.as_str(), o.columns.len()))
            .collect();
        assert_eq!(
            found,
            [
                (Kind::Table, "dbo", "Custo]mers", 2),
                (Kind::TableFunction, "dbo", "Find", 2),
                (Kind::View, "dbo", "Open Orders", 1),
                (Kind::Procedure, "dbo", "Refresh", 0),
                (Kind::ScalarFunction, "dbo", "Tax", 0),
                (Kind::Table, "sales", "Orders", 3),
            ]
        );
        let column = |name: &str, kind: &str, nullable, key| Column {
            name: name.into(),
            kind: kind.into(),
            nullable,
            key,
        };
        assert_eq!(
            schema.objects[0].columns,
            [
                column("id", "int", false, true),
                column("full\nname", "nvarchar(50)", true, false),
            ]
        );
        assert_eq!(
            schema.objects[1].columns,
            [
                column("@text", "[dbo].[Phone]", true, false),
                column("total", "decimal(18,2)", true, false),
            ]
        );
    }

    #[test]
    fn the_functions_have_what_they_take_what_they_give_and_their_description() {
        let member = |function: [&str; 3], name: &str, text: &str, about: &str| -> Vec<String> {
            let bytes = if text == "nvarchar" { "40" } else { "4" };
            let mut row: Vec<_> = function.map(str::to_owned).to_vec();
            let rest = [name, "sys", text, "0", bytes, "10", "0", "1", "0", about];
            row.extend(rest.map(str::to_owned));
            row
        };
        let (tax, find, now) = (
            ["dbo", "Tax", "FN"],
            ["a", "Find", "TF"],
            ["dbo", "Now", "FS"],
        );
        let rows = [
            member(["dbo", "T", "U "], "id", "int", "NULL"),
            member(tax, "", "int", " What is owed\n"),
            member(tax, "@amount", "int", " What is owed\n"),
            member(find, "@text", "nvarchar", "NULL"),
            member(find, "total", "int", "NULL"),
            member(["dbo", "P", "P "], "@a", "int", "NULL"),
            member(now, "", "int", "NULL"),
        ];
        let rows: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.iter().map(|c| &**c).collect())
            .collect();
        let rows = set(&rows.iter().map(|row| &**row).collect::<Vec<_>>());
        let found = functions(&rows);
        let names: Vec<_> = found
            .iter()
            .map(|f| (&*f.schema, &*f.name, f.table))
            .collect();
        assert_eq!(
            names,
            [
                ("a", "Find", true),
                ("dbo", "Now", false),
                ("dbo", "Tax", false)
            ]
        );
        let one = |name: &str, kind: &str| vec![(name.to_owned(), kind.to_owned())];
        assert_eq!(found[0].parameters, one("@text", "nvarchar(20)"));
        assert_eq!(found[0].returns, one("total", "int"));
        assert_eq!(
            (&found[1].parameters, &found[1].returns),
            (&vec![], &one("", "int"))
        );
        assert_eq!(found[2].parameters, one("@amount", "int"));
        assert_eq!(found[2].returns, one("", "int"));
        assert_eq!(
            (&*found[0].description, &*found[2].description),
            ("", "What is owed")
        );

        // For everyone else, what it returns isn't one of its members.
        let schema = Schema::parse(&rows, &ResultSet::default());
        assert!(
            schema
                .objects
                .iter()
                .all(|o| o.columns.iter().all(|c| !c.name.is_empty()))
        );
        let text = schema.text(&["Tax"]);
        assert_eq!(text, "scalar function [dbo].[Tax]\n  @amount int\n");
    }

    #[test]
    fn a_foreign_key_gathers_its_pairs_and_keeps_apart_from_its_namesakes() {
        let schema = Schema::parse(
            &ResultSet::default(),
            &set(&[
                &["FK", "s", "b", "x", "s", "a", "x2"],
                &["FK", "s", "b", "y", "s", "a", "y2"],
                &["FK", "r", "b", "x", "s", "a", "x2"],
            ]),
        );
        let link = |schema: &str, columns: &[(&str, &str)]| Link {
            name: "FK".into(),
            from: (schema.into(), "b".into()),
            to: ("s".into(), "a".into()),
            columns: columns
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        };
        assert_eq!(
            schema.links,
            [
                link("r", &[("x", "x2")]),
                link("s", &[("x", "x2"), ("y", "y2")])
            ]
        );
    }

    #[test]
    fn short_null_and_unknown_rows_are_left_out() {
        let whole = ["a", "b", "U", "c"];
        let link = ["f", "a", "b", "c", "a", "b", "c"];
        for at in 0..=7 {
            let objects = set(&[&whole[..at.min(4)]]);
            let schema = Schema::parse(&objects, &set(&[&link[..at]]));
            assert_eq!(schema.objects.len(), usize::from(at >= 3));
            assert_eq!(schema.links.len(), usize::from(at == 7));
            if at < 7 {
                let mut hidden = link;
                hidden[at] = "NULL";
                assert_eq!(Schema::parse(&objects, &set(&[&hidden])).links, []);
            }
        }
        for row in [["NULL", "b", "U"], ["a", "NULL", "U"], ["a", "b", "TR"]] {
            let schema = Schema::parse(&set(&[&row]), &set(&[]));
            assert_eq!(schema, Schema::default());
        }
    }

    #[test]
    fn the_text_tells_an_agent_what_it_needs_to_write_a_join() {
        assert_eq!(
            sample().text(&["ORDERS", "dbo.find", "[sales].[Orders]", "gho\nst"]),
            "\
table [sales].[Orders]
  [id] int not null primary key
  [customer] int not null
  [parent] int null
  references [dbo].[Custo]]mers]: [customer] = [id] (foreign key [FK_customer])
  references [sales].[Orders]: [parent] = [id] (foreign key [FK_parent])

table function [dbo].[Find]
  @text [dbo].[Phone]
  [total] decimal(18,2) null

gho st: not found
"
        );
        assert_eq!(
            sample().text(&["dbo.[Custo]]mers]", "tax"]),
            "\
table [dbo].[Custo]]mers]
  [id] int not null primary key
  [full name] nvarchar(50) null
  referenced by [sales].[Orders]: [customer] = [id] (foreign key [FK_customer])

scalar function [dbo].[Tax]
"
        );
        assert_eq!(sample().text(&[]), "");
    }

    #[test]
    fn a_name_in_two_schemas_and_one_with_dots_are_both_found() {
        let schema = Schema::parse(
            &set(&[&["a", "t", "U"], &["b", "t", "V"], &["a.b", "c.d", "P"]]),
            &set(&[]),
        );
        let text = |name| schema.text(&[name]);
        assert_eq!(text("t"), "table [a].[t]\n\nview [b].[t]\n");
        assert_eq!(text("b.t"), "view [b].[t]\n");
        for name in ["c.d", "[c.d]", "a.b.c.d", "[a.b].[c.d]", "a.b.[c.d]"] {
            assert_eq!(text(name), "procedure [a.b].[c.d]\n");
        }
    }

    #[test]
    fn a_composite_key_reads_as_the_condition_of_its_join() {
        let schema = Schema::parse(
            &set(&[&["s", "b", "U"]]),
            &set(&[
                &["FK", "s", "b", "x", "s", "a", "x2"],
                &["FK", "s", "b", "y", "s", "a", "y2"],
            ]),
        );
        assert_eq!(
            schema.text(&["b"]),
            "table [s].[b]\n  references [s].[a]: [x] = [x2], [y] = [y2] (foreign key [FK])\n"
        );
    }

    #[test]
    fn the_outline_names_what_matches_and_counts_the_rest() {
        let schema = sample();
        assert_eq!(
            schema.outline("", 2),
            "table [dbo].[Custo]]mers]\ntable function [dbo].[Find]\n… and 4 more\n"
        );
        // By a column, a schema and a name with its schema.
        assert_eq!(schema.outline(" CUSTOMER ", 9), "table [sales].[Orders]\n");
        assert_eq!(schema.outline("SALES", 9), "table [sales].[Orders]\n");
        assert_eq!(schema.outline("dbo.ta", 9), "scalar function [dbo].[Tax]\n");
        assert_eq!(schema.outline("orders", 9).lines().count(), 2);
        assert_eq!(schema.outline("orders", 0), "… and 2 more\n");
        assert_eq!(schema.outline("nothing", 9), "");
    }
}
