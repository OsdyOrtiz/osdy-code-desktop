//! What the databases of the queries hold, for the names the editor offers and
//! whoever draws or tells about them: read once each, on the explorer's
//! connection, and again when it may have changed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gentle_core::sql::schema::{self, Function, Schema};
use gpui_kit::*;

use super::view::DatabaseView;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Names {
    Loading,
    Ready {
        schema: Arc<Schema>,
        /// The server had more than what is kept.
        truncated: bool,
    },
    /// Refused, or the explorer's connection was lost.
    Failed,
}

struct Known {
    /// While it is read again, what it was.
    names: Names,
    /// Read with them.
    functions: Arc<Vec<Function>>,
    /// They may have changed since, and couldn't be read again.
    old: bool,
    /// Dropping it ignores the answer.
    reading: Option<Task<()>>,
}

/// By the name of their database.
#[derive(Default)]
pub(super) struct AllNames(HashMap<String, Known>);

impl AllNames {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

impl DatabaseView {
    /// What `database` holds. `None` when no query was on it, or the explorer
    /// had no connection to read it.
    pub(super) fn names(&self, database: &str) -> Option<&Names> {
        Some(&self.names.0.get(database)?.names)
    }

    /// The functions of `database`. `None` as [`Self::names`].
    pub(super) fn functions_of(&self, database: &str) -> Option<Arc<Vec<Function>>> {
        Some(self.names.0.get(database)?.functions.clone())
    }

    /// Whether what `database` holds is from before a change, as nobody could
    /// read it again.
    pub(super) fn names_are_old(&self, database: &str) -> bool {
        self.names.0.get(database).is_some_and(|known| known.old)
    }

    fn databases_in_use(&self) -> HashSet<String> {
        let connected = self.queries.iter().filter(|query| query.driver().is_some());
        let queries = connected.filter_map(|q| q.database.clone());
        let diagrams = self.diagrams.iter().map(|d| d.database.clone());
        queries.chain(diagrams).collect()
    }

    /// The person asks for what couldn't be read.
    pub(super) fn ask_names_again(&mut self, cx: &mut Context<Self>) {
        if self.has_explorer() {
            self.refresh_names(cx);
        } else {
            // Which reads them too.
            self.connect_explorer(cx);
        }
    }

    /// Read the databases of the queries that nobody has, or whose names are
    /// old.
    pub(super) fn read_names(&mut self, cx: &mut Context<Self>) {
        for database in self.databases_in_use() {
            let known = self.names.0.get(&database);
            if known.is_none_or(|known| known.old && known.reading.is_none()) {
                self.read_names_of(database, cx);
            }
        }
    }

    /// They may have changed: read again the ones in use, and forget the rest.
    pub(super) fn refresh_names(&mut self, cx: &mut Context<Self>) {
        let used = self.databases_in_use();
        self.names.0.retain(|database, _| used.contains(database));
        for database in used {
            self.read_names_of(database, cx);
        }
    }

    /// One question after the other, so that the tree's own can go between.
    fn read_names_of(&mut self, database: String, cx: &mut Context<Self>) {
        let Some(objects) = self.query_explorer(schema::objects_query(&database)) else {
            if let Some(known) = self.names.0.get_mut(&database) {
                known.old = true;
                cx.notify();
            }
            return;
        };
        let of = database.clone();
        let reading = cx.spawn(async move |this, cx| {
            let read = async {
                let objects = objects.recv().await.ok()?.ok()?;
                let links = this
                    .update(cx, |this, _| this.query_explorer(schema::links_query(&of)))
                    .ok()??;
                let links = links.recv().await.ok()?.ok()?;
                let truncated = objects.truncated() || links.truncated();
                let parsed = cx.background_executor().spawn(async move {
                    let functions = schema::functions(&objects);
                    (Schema::parse(&objects, &links), functions)
                });
                let (schema, functions) = parsed.await;
                let names = Names::Ready {
                    schema: Arc::new(schema),
                    truncated,
                };
                Some((names, Arc::new(functions)))
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                let Some(known) = this.names.0.get_mut(&of) else {
                    return;
                };
                known.reading = None;
                match read {
                    Some((names, functions)) => {
                        (known.names, known.functions, known.old) = (names, functions, false);
                    }
                    None if known.names == Names::Loading => known.names = Names::Failed,
                    // Better than nothing.
                    None => known.old = true,
                }
                cx.notify();
            });
        });
        let known = self.names.0.entry(database).or_insert(Known {
            names: Names::Loading,
            functions: Arc::default(),
            old: false,
            reading: None,
        });
        if known.names == Names::Failed {
            known.names = Names::Loading;
        }
        known.reading = Some(reading);
        cx.notify();
    }
}

#[cfg(test)]
pub(super) mod tests;
