//! What each column of the source is, and some of its values, for
//! [`classify`](super::super::classify()).

use super::super::{Column, ColumnId, DataType, ForeignKey, Sample, Table};
use crate::sql::dump::structure::Structure;
use crate::sql::results::ResultSet;
use crate::sql::table_script::{cell, data_type, flag};
use crate::sql::{ident, qualified};

/// The rows of each sample, and of all of them together: with thousands of
/// tables they are in memory at once.
const SAMPLE: usize = 1_000;
const FEWEST: usize = 100;
const VALUES: usize = 2_000_000;

/// Every column of the tables of `database`, for [`tables`].
pub(super) fn describe_query(database: &str) -> String {
    let db = ident(database);
    // The type under an alias; the server's own CLR types have no other.
    format!(
        "SELECT s.name AS schema_name, t.name AS table_name, c.name,
    COALESCE(b.name, CASE y.is_user_defined WHEN 0 THEN y.name END) AS type,
    c.max_length, c.precision, c.scale, CONVERT(int, c.is_nullable) AS nullable,
    CONVERT(int, c.is_computed) AS computed,
    CASE WHEN (SELECT CONVERT(int, encryption_type) FROM {db}.sys.columns AS x
               WHERE x.object_id = c.object_id AND x.column_id = c.column_id) > 0 THEN 1 ELSE 0 END AS encrypted,
    (SELECT SUM(p.rows) FROM {db}.sys.partitions AS p
     WHERE p.object_id = t.object_id AND p.index_id IN (0, 1)) AS row_count
FROM (SELECT 0 AS encryption_type) AS older
CROSS JOIN {db}.sys.columns AS c
JOIN {db}.sys.tables AS t ON t.object_id = c.object_id
JOIN {db}.sys.schemas AS s ON s.schema_id = t.schema_id
LEFT JOIN {db}.sys.types AS y ON y.user_type_id = c.user_type_id
LEFT JOIN {db}.sys.types AS b ON b.user_type_id = c.system_type_id
ORDER BY t.object_id, c.column_id;"
    )
}

/// The tables of `structure`, without samples, and the type of each column as
/// it is declared.
pub(super) fn tables(structure: &Structure, rows: &ResultSet) -> (Vec<Table>, Vec<Vec<String>>) {
    let (mut tables, mut types) = (Vec::new(), Vec::new());
    for made in &structure.tables {
        let own = rows
            .rows
            .iter()
            .filter(|row| cell(row, 0) == Some(&made.schema) && cell(row, 1) == Some(&made.name));
        let own: Vec<_> = own.collect();
        let columns = own.iter().filter_map(|row| {
            let number = |at| cell(row, at)?.parse().ok();
            let name = cell(row, 2)?;
            let data = DataType::new(
                cell(row, 3).unwrap_or_default(),
                number(4)?,
                number(5)?.try_into().ok()?,
                number(6)?.try_into().ok()?,
            );
            let mut made = made.columns.iter();
            let made = made.find(|column| column.name == name);
            let whole = whole_type(row, made.map_or("", |column| &column.kind));
            let column = Column {
                name: name.into(),
                data,
                nullable: flag(row, 7),
                computed: flag(row, 8),
                encrypted: flag(row, 9),
                empty: false,
                sample: Sample::default(),
            };
            Some((column, whole))
        });
        let (columns, own_types): (Vec<_>, Vec<_>) = columns.unzip();
        types.push(own_types);
        let place = |name: &String| columns.iter().position(|column| column.name == *name);
        let unique = made.unique.iter();
        let unique = unique.filter_map(|unique| unique.columns.iter().map(place).collect());
        tables.push(Table {
            schema: made.schema.clone(),
            name: made.name.clone(),
            rows: own
                .first()
                .and_then(|row| cell(row, 10)?.parse().ok())
                .unwrap_or(0),
            unique: unique.collect(),
            columns,
        });
    }
    (tables, types)
}

/// `kind`: its name where it is declared, which can be an alias.
fn whole_type(row: &[Option<String>], kind: &str) -> String {
    let cells = [None, row[3].clone(), None];
    let cells = cells.into_iter().chain(row[4..7].iter().cloned());
    match data_type(&cells.collect::<Vec<_>>(), 0) {
        Some(whole) if cell(row, 3) != Some(kind) => format!("{kind} ({whole})"),
        Some(whole) => whole,
        None => kind.into(),
    }
}

pub(super) fn keys(structure: &Structure, tables: &[Table]) -> Vec<ForeignKey> {
    let id = |schema: &str, name: &str, column: &str| {
        let is = |table: &Table| table.schema == schema && table.name == name;
        let table = tables.iter().position(is)?;
        let mut columns = tables[table].columns.iter();
        let column = columns.position(|other| other.name == column)?;
        Some(ColumnId { table, column })
    };
    let keys = structure.tables.iter().flat_map(|table| {
        table.foreign.iter().filter_map(|key| {
            let pairs = key.columns.iter().map(|(from, to)| {
                Some((
                    id(&table.schema, &table.name, from)?,
                    id(&key.schema, &key.table, to)?,
                ))
            });
            Some(ForeignKey(pairs.collect::<Option<_>>()?))
        })
    });
    keys.collect()
}

/// How many rows to look at of each table.
pub(super) fn sample_rows(tables: &[Table]) -> usize {
    let columns: usize = tables.iter().map(|table| table.columns.len()).sum();
    (VALUES / columns.max(1)).clamp(FEWEST, SAMPLE)
}

/// Some rows of a table, for [`take`]. `spread`: from all of it, as the first
/// ones are the oldest and often tests. That can give few or none.
pub(super) fn sample_query(table: &Table, rows: usize, spread: bool) -> String {
    let columns = table.columns.iter().map(|column| {
        let name = ident(&column.name);
        match column.data {
            _ if column.computed || column.encrypted => "NULL".into(),
            DataType::Text(_) => format!("LEFT(CONVERT(nvarchar(max), {name}), 200)"),
            DataType::Date => format!("CONVERT(nvarchar(60), {name}, 121)"),
            DataType::Money => format!("CONVERT(nvarchar(60), {name}, 2)"),
            DataType::Integer(_)
            | DataType::Decimal { .. }
            | DataType::Float
            | DataType::Time
            | DataType::Bit
            | DataType::Guid => format!("CONVERT(nvarchar(60), {name})"),
            // What they are is enough to ask.
            _ => "NULL".into(),
        }
    });
    let columns: Vec<_> = columns.collect();
    let sample = if spread {
        " TABLESAMPLE (5000 ROWS)"
    } else {
        ""
    };
    format!(
        "SELECT TOP ({rows}) {} FROM {}{sample};",
        columns.join(", "),
        qualified(&table.schema, &table.name)
    )
}

pub(super) fn take(table: &mut Table, rows: &ResultSet) {
    for (at, column) in table.columns.iter_mut().enumerate() {
        let values = rows.rows.iter().map(|row| row.get(at).cloned().flatten());
        column.sample = Sample::new(values);
    }
}

/// The columns whose sample says nothing, and the question whether the whole
/// table says something, for [`mark_empty`].
pub(super) fn empty_query(table: &Table) -> Option<(Vec<usize>, String)> {
    let silent = table.columns.iter().enumerate().filter(|(_, column)| {
        let servers = column.computed || column.data == DataType::RowVersion;
        !servers && column.sample.values().is_empty()
    });
    let silent: Vec<_> = silent.collect();
    let from = qualified(&table.schema, &table.name);
    let asks = silent.iter().map(|(at, column)| {
        let name = ident(&column.name);
        let blank = match column.data {
            DataType::Text(_) if !column.encrypted => {
                format!(" AND CONVERT(nvarchar(max), {name}) <> N''")
            }
            _ => String::new(),
        };
        format!(
            "CASE WHEN EXISTS (SELECT 1 FROM {from} WHERE {name} IS NOT NULL{blank}) THEN 0 ELSE 1 END AS e{at}"
        )
    });
    let asks: Vec<_> = asks.collect();
    let columns = silent.iter().map(|(at, _)| *at).collect();
    (!asks.is_empty()).then(|| (columns, format!("SELECT {};", asks.join(",\n    "))))
}

pub(super) fn mark_empty(table: &mut Table, columns: &[usize], rows: &ResultSet) {
    for (at, column) in columns.iter().enumerate() {
        // Without an answer it isn't known to be.
        table.columns[*column].empty = rows.rows.first().is_some_and(|row| flag(row, at));
    }
}
