//! What was decided of a database's columns, kept for the next time. It has the
//! names and types of its columns, what is done with each and the day, and
//! never a value: not even the texts that a person wrote for a whole column,
//! since one can be somebody's.

use std::collections::HashMap;

use serde::de::{Deserializer, Error};
use serde::{Deserialize, Serialize};

use super::script::Decision;
use super::{ColumnId, DataType, Finding, Rule, Table};
use crate::genui::form::is_date;

const VERSION: u32 = 1;

#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    /// Another one can't be read.
    #[serde(deserialize_with = "version")]
    version: u32,
    /// `YYYY-MM-DD`, where the app was.
    #[serde(deserialize_with = "date")]
    pub day: String,
    tables: Vec<SavedTable>,
}

fn version<'de, D: Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    match u32::deserialize(from)? {
        VERSION => Ok(VERSION),
        other => Err(D::Error::custom(format!("version {other}"))),
    }
}

fn date<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let day = String::deserialize(from)?;
    match is_date(&day) {
        true => Ok(day),
        false => Err(D::Error::custom("not a date")),
    }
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
    /// Of one that follows another, the other's. `None`: nobody had decided it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    way: Option<Rule>,
}

/// What a saved one says of the columns there are today.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Fit {
    /// As they were decided. `None`: undecided, as it was. A fixed text comes
    /// empty, to be written again.
    pub ways: Vec<(ColumnId, Option<Decision>)>,
    /// The ones it doesn't know: nothing is said of them.
    pub new: Vec<ColumnId>,
    /// With another type, or that can't take what was decided any more.
    pub changed: Vec<ColumnId>,
    /// The ones that go with another by a foreign key now, and had a way of
    /// their own: it isn't used.
    pub tied: Vec<ColumnId>,
    /// How many it has that aren't there.
    pub gone: usize,
}

fn is_servers(tables: &[Table], id: ColumnId) -> bool {
    let column = &tables[id.table].columns[id.column];
    column.computed || column.data == DataType::RowVersion
}

impl Saved {
    /// `types`: as [`Run::types`](super::run::Run::types) gives them.
    /// `decided`: of a column that follows no other.
    pub fn new<'a>(
        day: String,
        tables: &[Table],
        types: &[Vec<String>],
        findings: &[Vec<Finding>],
        decided: impl Fn(ColumnId) -> Option<&'a Decision>,
    ) -> Self {
        let column = |id: ColumnId| {
            let found = &findings[id.table][id.column];
            let leads = found.follows.unwrap_or(id);
            let way = decided(leads).map(|decision| match decision {
                Decision::Rule(rule) => *rule,
                Decision::Fixed(_) => Rule::Fixed,
            });
            SavedColumn {
                name: tables[id.table].columns[id.column].name.clone(),
                kind: types[id.table][id.column].clone(),
                way,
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
            version: VERSION,
            day,
            tables: tables.iter().enumerate().map(table).collect(),
        }
    }

    /// What of it can be used for these columns. What is proposed today stands
    /// for the others.
    pub fn fit(&self, tables: &[Table], types: &[Vec<String>], findings: &[Vec<Finding>]) -> Fit {
        let mut known = HashMap::new();
        for table in &self.tables {
            for column in &table.columns {
                known.insert((&*table.schema, &*table.name, &*column.name), column);
            }
        }
        let way_of = |id: ColumnId| {
            let (table, name) = (&tables[id.table], &tables[id.table].columns[id.column].name);
            known.get(&(&*table.schema, &*table.name, &**name))?.way
        };
        let (mut fit, mut there) = (Fit::default(), 0);
        for (table, described) in tables.iter().enumerate() {
            for (column, of) in described.columns.iter().enumerate() {
                let id = ColumnId { table, column };
                let saved = known.get(&(&*described.schema, &*described.name, &*of.name));
                there += usize::from(saved.is_some());
                let found = &findings[table][column];
                if is_servers(tables, id) {
                    continue;
                }
                if let Some(leader) = found.follows {
                    // One that already went with it has its way.
                    if saved.is_some_and(|saved| saved.way != way_of(leader)) {
                        fit.tied.push(id);
                    }
                    continue;
                }
                let Some(saved) = saved else {
                    fit.new.push(id);
                    continue;
                };
                let can = saved.way.is_none_or(|rule| found.rules.contains(&rule));
                let changed = saved.kind != types[table][column] || !can;
                if changed {
                    fit.changed.push(id);
                }
                // What a person still had to say isn't said by a proposal.
                match saved.way {
                    Some(Rule::Fixed) if can => {
                        fit.ways.push((id, Some(Decision::Fixed(String::new()))));
                    }
                    Some(Rule::Fixed) | None => fit.ways.push((id, None)),
                    Some(rule) if !changed => fit.ways.push((id, Some(Decision::Rule(rule)))),
                    Some(_) => {}
                }
            }
        }
        fit.gone = known.len() - there;
        fit
    }
}
