//! A database's page in a tab beside the queries: its space, its backups, its
//! largest tables and its plain facts. It changes nothing: what it advises
//! opens the same forms as the explorer.
//!
//! What it asks goes on a short connection of its own whose database is
//! `master`, one question for each part, so that one that fails or takes long
//! takes only its own place.

use gentle_core::sql::catalog::Kind;
use gentle_core::sql::properties::{
    Backups, Facts, Issue, Part, Space, Table, Tables, backups_query, facts_query, issues,
    parse_backups, parse_facts, parse_space, parse_tables, space_query, tables_query,
};
use gentle_core::sql::results::ResultSet;
use gpui_kit::*;

use super::activity::when_drawn;
use super::edits::Apart;
use super::view::{DatabaseView, Origin};
use crate::shared::i18n::t;

mod render;
#[cfg(test)]
mod tests;
pub(super) mod words;

/// An answer, or why there is none.
enum Slot<T> {
    Waiting,
    Read(T),
    Failed(String),
}

impl<T> Slot<T> {
    fn read(&self) -> Option<&T> {
        match self {
            Self::Read(found) => Some(found),
            _ => None,
        }
    }
}

impl<T> From<Result<T, String>> for Slot<T> {
    fn from(answer: Result<T, String>) -> Self {
        match answer {
            Ok(found) => Self::Read(found),
            Err(why) => Self::Failed(why),
        }
    }
}

fn known<T>(slot: &Slot<Part<T>>) -> Option<&T> {
    match slot {
        Slot::Read(Part::Known(found)) => Some(found),
        _ => None,
    }
}

pub(super) struct Properties {
    /// Tells it from the other pages.
    pub(super) id: usize,
    pub(super) database: String,
    pub(super) focus: FocusHandle,
    facts: Slot<Facts>,
    space: Slot<Part<Space>>,
    backups: Slot<Part<Backups>>,
    tables: Slot<Part<Tables>>,
    /// Why there is nothing to show.
    failed: Option<String>,
    /// To be read as soon as it is seen.
    due: bool,
    /// Dropping it ignores the answers, and closes its connection.
    reading: Option<Task<()>>,
}

impl Properties {
    /// Of what is known so far.
    fn issues(&self) -> Vec<Issue> {
        self.facts.read().map_or(Vec::new(), |facts| {
            let space = self.space.read().unwrap_or(&Part::Unknown);
            let backups = self.backups.read().unwrap_or(&Part::Unknown);
            issues(facts, space, backups)
        })
    }
}

/// Ask one part, and keep what it says while the page is there.
async fn tell<T: 'static>(
    apart: &Apart,
    sql: String,
    parse: impl FnOnce(&ResultSet) -> T,
    keep: impl FnOnce(&mut Properties, Result<T, String>),
    (this, id): (&WeakEntity<DatabaseView>, usize),
    cx: &mut AsyncApp,
) {
    let answer = apart.ask(sql).await.map(|rows| parse(&rows));
    let _ = this.update(cx, |this, cx| {
        if let Some(page) = this.properties_by_id(id) {
            keep(page, answer);
            cx.notify();
        }
    });
}

async fn read(
    origin: Origin,
    database: String,
    of: (&WeakEntity<DatabaseView>, usize),
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let apart = Apart::open(&origin, "master");
    apart.ready().await?;
    let mut gone = false;
    let facts = |page: &mut Properties, found: Result<Option<Facts>, String>| match found {
        Ok(None) => gone = true,
        Ok(Some(facts)) => page.facts = Slot::Read(facts),
        Err(why) => page.facts = Slot::Failed(why),
    };
    tell(&apart, facts_query(&database), parse_facts, facts, of, cx).await;
    if gone {
        return Err(
            t("The server doesn't show this database: it may be gone or have another name, or this login may not see it.").into(),
        );
    }
    let space = |page: &mut Properties, found: Result<_, String>| page.space = found.into();
    tell(&apart, space_query(&database), parse_space, space, of, cx).await;
    let backups = |page: &mut Properties, found: Result<_, String>| page.backups = found.into();
    let asked = backups_query(&database);
    tell(&apart, asked, parse_backups, backups, of, cx).await;
    let tables = |page: &mut Properties, found: Result<_, String>| page.tables = found.into();
    tell(
        &apart,
        tables_query(&database),
        parse_tables,
        tables,
        of,
        cx,
    )
    .await;
    Ok(())
}

impl DatabaseView {
    pub(super) fn shown_properties(&self) -> Option<&Properties> {
        let id = self.shown_page?;
        self.properties.iter().find(|page| page.id == id)
    }

    fn properties_by_id(&mut self, id: usize) -> Option<&mut Properties> {
        self.properties.iter_mut().find(|page| page.id == id)
    }

    /// The page of a database, one tab for each.
    pub(super) fn open_properties(
        &mut self,
        database: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.properties.iter().find(|p| p.database == database);
        let id = open.map(|page| page.id).unwrap_or_else(|| {
            let id = self.next_page;
            self.next_page += 1;
            self.properties.push(Properties {
                id,
                database,
                focus: cx.focus_handle(),
                facts: Slot::Waiting,
                space: Slot::Waiting,
                backups: Slot::Waiting,
                tables: Slot::Waiting,
                failed: None,
                due: true,
                reading: None,
            });
            id
        });
        self.show_page(id, window, cx);
    }

    pub(super) fn close_properties(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.properties.retain(|page| page.id != id);
        if self.shown_page == Some(id) {
            self.show_query(self.active, window, cx);
        }
        cx.notify();
    }

    /// Something changed the server: each page is read again when it is seen.
    pub(super) fn properties_changed(&mut self, cx: &mut Context<Self>) {
        for page in &mut self.properties {
            page.due = true;
        }
        cx.notify();
    }

    /// Read again the page on screen, if it has to be.
    fn properties_drawn(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let due = self.shown_properties().filter(|page| page.due);
        if let Some(id) = due.map(|page| page.id) {
            self.read_properties(id, cx);
        }
    }

    /// What it had stays until each new answer; a newer question replaces this
    /// one.
    fn read_properties(&mut self, id: usize, cx: &mut Context<Self>) {
        let origin = self.origin();
        let (Some(page), Some(origin)) = (self.properties_by_id(id), origin) else {
            return;
        };
        page.due = false;
        let database = page.database.clone();
        page.reading = Some(cx.spawn(async move |this, cx| {
            let whole = read(origin, database, (&this, id), cx).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(page) = this.properties_by_id(id) {
                    page.reading = None;
                    page.failed = whole.err();
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Select a table, or an indexed view, in the explorer.
    fn reveal_largest(
        &mut self,
        database: String,
        table: &Table,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (schema, name) = (table.schema.clone(), table.name.clone());
        let kind = if table.is_view {
            Kind::View
        } else {
            Kind::Table
        };
        self.reveal_object(database, kind, schema, name, window, cx);
    }

    /// Nothing, but it asks for a due page once it is on screen.
    fn watch_properties(&self, page: &Properties, cx: &Context<Self>) -> Option<Canvas<()>> {
        (page.due).then(|| when_drawn(cx.weak_entity(), Self::properties_drawn))
    }
}
