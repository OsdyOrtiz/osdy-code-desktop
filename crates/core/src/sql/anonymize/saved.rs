//! What was decided of a database's columns, kept for the next time. It has the
//! names and types of its columns, what is done with each and the day: no
//! value, no sample, nor a fixed text that wasn't looked for among the real
//! ones.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::script::Decision;
use super::{ColumnId, DataType, Finding, Rule, Table};

/// It has no `Debug`: a fixed text may be someone's.
#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    /// `YYYY-MM-DD`, where the app was.
    pub day: String,
    tables: Vec<SavedTable>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedTable {
    schema: String,
    name: String,
    columns: Vec<SavedColumn>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedColumn {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    /// `None`: nobody had decided it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    way: Option<Rule>,
    /// Of a [`Rule::Fixed`]; without it, it has to be written again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

/// What a saved one says of the columns there are today.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Fit {
    /// As they were decided; `None`, to be decided again.
    pub ways: Vec<(ColumnId, Option<Decision>)>,
    /// The ones it doesn't know: nothing is said of them.
    pub new: Vec<ColumnId>,
    /// With another type, or that can't take what was decided any more.
    pub changed: Vec<ColumnId>,
    /// How many it has that aren't there.
    pub gone: usize,
}

fn is_servers(tables: &[Table], id: ColumnId) -> bool {
    let column = &tables[id.table].columns[id.column];
    column.computed || column.data == DataType::RowVersion
}

impl Saved {
    /// `types`: as [`Run::types`](super::run::Run::types) gives them.
    /// `decided`: of a column that follows no other. `passed`: whether its
    /// fixed text was looked for among the real values, and isn't one nor has
    /// one inside.
    pub fn new<'a>(
        day: String,
        tables: &[Table],
        types: &[Vec<String>],
        findings: &[Vec<Finding>],
        decided: impl Fn(ColumnId) -> Option<&'a Decision>,
        passed: impl Fn(ColumnId) -> bool,
    ) -> Self {
        let column = |id: ColumnId| {
            let found = &findings[id.table][id.column];
            let leads = found.follows.unwrap_or(id);
            let (way, text) = match decided(leads) {
                None => (None, None),
                Some(Decision::Rule(rule)) => (Some(*rule), None),
                Some(Decision::Fixed(text)) => {
                    (Some(Rule::Fixed), passed(leads).then(|| text.clone()))
                }
            };
            SavedColumn {
                name: tables[id.table].columns[id.column].name.clone(),
                kind: types[id.table][id.column].clone(),
                way,
                text,
            }
        };
        let table = |(table, described): (usize, &Table)| {
            let ids = (0..described.columns.len()).map(|column| ColumnId { table, column });
            SavedTable {
                schema: described.schema.clone(),
                name: described.name.clone(),
                columns: ids
                    .filter(|id| !is_servers(tables, *id))
                    .map(column)
                    .collect(),
            }
        };
        Self {
            day,
            tables: tables.iter().enumerate().map(table).collect(),
        }
    }

    /// What of it can be used for these columns. What nobody had decided isn't
    /// among its ways: what is proposed for it today stands.
    pub fn fit(&self, tables: &[Table], types: &[Vec<String>], findings: &[Vec<Finding>]) -> Fit {
        let mut known = HashMap::new();
        for table in &self.tables {
            for column in &table.columns {
                known.insert((&*table.schema, &*table.name, &*column.name), column);
            }
        }
        let mut fit = Fit::default();
        for (table, described) in tables.iter().enumerate() {
            for (column, of) in described.columns.iter().enumerate() {
                let id = ColumnId { table, column };
                let saved = known.remove(&(&*described.schema, &*described.name, &*of.name));
                let found = &findings[table][column];
                if found.follows.is_some() || is_servers(tables, id) {
                    continue;
                }
                let Some(saved) = saved else {
                    fit.new.push(id);
                    continue;
                };
                let fits = |rule: &Rule| found.rules.contains(rule);
                if saved.kind != types[table][column] || !saved.way.iter().all(fits) {
                    fit.changed.push(id);
                    continue;
                }
                let way = match (saved.way, &saved.text) {
                    (None, _) => continue,
                    (Some(Rule::Fixed), text) => text.clone().map(Decision::Fixed),
                    (Some(rule), _) => Some(Decision::Rule(rule)),
                };
                fit.ways.push((id, way));
            }
        }
        fit.gone = known.len();
        fit
    }
}
