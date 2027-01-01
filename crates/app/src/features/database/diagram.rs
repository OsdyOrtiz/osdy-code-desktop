//! A database's tables and their relations, drawn in a tab beside the queries
//! from what `names` read of it. Only what is seen lives here: nothing is
//! asked to the server and nothing is saved.

use std::collections::HashSet;
use std::sync::Arc;

use gentle_core::genui::erd::{Erd, MAX_TABLES};
use gentle_core::genui::export::erd_mermaid;
use gentle_core::sql::diagram::{Choice, around, default_choice, spec};
use gentle_core::sql::schema::{Kind, Schema};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use super::names::Names;
use super::view::{DatabaseView, ViewEvent};
use crate::features::genui::{PanelView, TableEvent};
use crate::shared::i18n::t;

mod bar;
#[cfg(test)]
mod tests;

pub(super) use bar::bind_keys;

/// Schema and name.
type Table = (String, String);

/// Which tables are drawn, for when the database is read again.
enum Chosen {
    /// All of a small database; of a large one, the most related.
    Default,
    All,
    Around(Table),
    /// By hand, in the order they came.
    These,
}

pub(super) struct Diagram {
    /// Tells it from the ones before.
    pub(super) id: usize,
    pub(super) database: String,
    focus: FocusHandle,
    /// What is drawn, once the database was read.
    drawing: Option<Drawing>,
    chosen: Chosen,
    /// To show once it is drawn.
    wanted: Option<Table>,
    pub(super) selected: Option<Table>,
    search: Entity<InputState>,
    /// The list of tables is open.
    listing: bool,
    /// Among the tables the search leaves.
    cursor: usize,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
}

struct Drawing {
    schema: Arc<Schema>,
    /// The server had more than what was read.
    truncated: bool,
    tables: Vec<Table>,
    erd: Erd,
    panel: Entity<PanelView>,
    _events: Subscription,
}

/// The tables of a schema, by schema and name.
fn all(schema: &Schema) -> impl Iterator<Item = Table> {
    let tables = schema.objects.iter().filter(|o| o.kind == Kind::Table);
    tables.map(|o| (o.schema.clone(), o.name.clone()))
}

impl Diagram {
    /// The tables that are drawn, in the order of the diagram.
    pub(super) fn drawn(&self) -> &[Table] {
        self.drawing.as_ref().map_or(&[], |drawing| {
            &drawing.tables[..drawing.erd.tables.len().min(drawing.tables.len())]
        })
    }

    /// How the diagram calls a table.
    pub(super) fn id_of(&self, schema: &str, name: &str) -> Option<String> {
        let at =
            (self.drawn().iter()).position(|table| (&*table.0, &*table.1) == (schema, name))?;
        Some(self.drawing.as_ref()?.erd.tables[at].id.clone())
    }

    fn table_of(&self, id: &str) -> Option<Table> {
        let erd = &self.drawing.as_ref()?.erd;
        self.drawn().get(erd.table_index(id)?).cloned()
    }

    #[cfg(test)]
    pub(super) fn panel(&self) -> Option<Entity<PanelView>> {
        Some(self.drawing.as_ref()?.panel.clone())
    }

    /// What of the database isn't in the diagram, in words.
    pub(super) fn status(&self) -> Option<String> {
        let drawing = self.drawing.as_ref()?;
        let (drawn, count) = (self.drawn(), all(&drawing.schema).count());
        let mut lines = Vec::new();
        if drawn.len() < count {
            let text = t("Showing {shown} of {count} tables.");
            lines.push(
                text.replace("{shown}", &drawn.len().to_string())
                    .replace("{count}", &count.to_string()),
            );
        }
        if drawing.tables.len() > drawn.len() {
            let text = t("A diagram takes {count} at most.");
            lines.push(text.replace("{count}", &MAX_TABLES.to_string()));
        }
        let here: HashSet<(&str, &str)> = drawn.iter().map(|(s, n)| (&**s, &**n)).collect();
        let is_here = |(schema, name): &Table| here.contains(&(&**schema, &**name));
        let between = (drawing.schema.links.iter())
            .filter(|link| is_here(&link.from) && is_here(&link.to))
            .map(|link| link.columns.len());
        let left = between
            .sum::<usize>()
            .saturating_sub(drawing.erd.relations.len());
        if left > 0 {
            let text = t("{count} relations don't fit.");
            lines.push(text.replace("{count}", &left.to_string()));
        }
        if drawing.truncated {
            lines.push(t("The database has more than what could be read.").into());
        }
        (!lines.is_empty()).then(|| lines.join(" "))
    }
}

impl DatabaseView {
    /// The one shown instead of a query.
    pub(super) fn diagram(&self) -> Option<&Diagram> {
        let id = self.shown_page?;
        self.diagrams.iter().find(|diagram| diagram.id == id)
    }

    fn diagram_mut(&mut self) -> Option<&mut Diagram> {
        let id = self.shown_page?;
        self.diagrams.iter_mut().find(|diagram| diagram.id == id)
    }

    /// The diagram of a database, one for each, with `table` and its relations
    /// if one is given.
    pub(super) fn open_diagram(
        &mut self,
        database: String,
        table: Option<Table>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.diagrams.iter().position(|d| d.database == database);
        let at = open.unwrap_or_else(|| {
            let id = self.next_page;
            self.next_page += 1;
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(t(bar::SEARCH)));
            let typed = cx.subscribe(&search, move |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(diagram) = this.diagrams.iter_mut().find(|d| d.id == id)
                {
                    diagram.cursor = 0;
                    cx.notify();
                }
            });
            self.diagrams.push(Diagram {
                id,
                database,
                focus: cx.focus_handle(),
                drawing: None,
                chosen: Chosen::Default,
                wanted: None,
                selected: None,
                search,
                listing: false,
                cursor: 0,
                scroll: UniformListScrollHandle::new(),
                _typed: typed,
            });
            self.diagrams.len() - 1
        });
        self.show_page(self.diagrams[at].id, window, cx);
        if let Some(table) = table {
            self.diagrams[at].wanted = Some(table.clone());
            self.choose_tables(Chosen::Around(table), window, cx);
        }
        self.read_names(cx);
        self.draw_diagrams(window, cx);
    }

    /// Show a diagram, a design or any other page.
    pub(super) fn show_page(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_databases(window, cx);
        self.library.close();
        self.shown_page = Some(id);
        self.focus_content(window, cx);
        cx.emit(ViewEvent::Changed);
        cx.notify();
    }

    /// Show the query again, with the keyboard where it is.
    pub(super) fn uncover_query(&mut self, cx: &mut Context<Self>) {
        if self.shown_page.take().is_some() {
            cx.notify();
        }
    }

    /// The shown page.
    pub(super) fn focus_page(&self, window: &mut Window, cx: &mut App) {
        if self.focus_anonymizer(window, cx) {
            return;
        }
        let diagram = self.diagram().map(|diagram| &diagram.focus);
        let focus = diagram
            .or(self.design().map(|design| &design.focus))
            .or(self.shown_properties().map(|page| &page.focus))
            .or(self.shown_activity().map(|page| &page.focus));
        if let Some(focus) = focus {
            window.focus(focus, cx);
        }
    }

    fn close_diagram(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.diagrams.retain(|diagram| diagram.id != id);
        if self.shown_page == Some(id) {
            self.show_query(self.active, window, cx);
        }
        cx.notify();
    }

    pub(super) fn close_page(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.designs.iter().any(|design| design.id == id) {
            self.close_design(id, window, cx);
        } else if self.anonymizer(id).is_some() {
            self.close_anonymizer(id, window, cx);
        } else if self.properties.iter().any(|page| page.id == id) {
            self.close_properties(id, window, cx);
        } else if self.activity.as_ref().is_some_and(|page| page.id == id) {
            self.close_activity(window, cx);
        } else {
            self.close_diagram(id, window, cx);
        }
    }

    /// Close the shown query or page.
    pub(super) fn close_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.shown_page {
            Some(id) => self.close_page(id, window, cx),
            None => self.close_query(self.query().id, window, cx),
        }
    }

    /// Bring the diagrams up to date with what was read of their databases.
    pub(super) fn draw_diagrams(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for at in 0..self.diagrams.len() {
            let Some(Names::Ready { schema, truncated }) = self.names(&self.diagrams[at].database)
            else {
                continue;
            };
            let (schema, truncated) = (schema.clone(), *truncated);
            let old = self.diagrams[at].drawing.as_ref();
            if old.is_none_or(|drawing| !Arc::ptr_eq(&drawing.schema, &schema)) {
                self.draw(at, schema, truncated, window, cx);
            }
        }
    }

    fn draw(
        &mut self,
        at: usize,
        schema: Arc<Schema>,
        truncated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let diagram = &mut self.diagrams[at];
        let id = diagram.id;
        let tables = match &diagram.chosen {
            Chosen::Default => default_choice(&schema).tables,
            Chosen::All => all(&schema).collect(),
            Chosen::Around((owner, name)) => around(&schema, (owner, name)).tables,
            Chosen::These => {
                let has: HashSet<Table> = all(&schema).collect();
                let these = diagram.drawing.as_ref().map_or(&[][..], |d| &d.tables);
                these.iter().filter(|t| has.contains(*t)).cloned().collect()
            }
        };
        let choice = Choice { tables };
        let erd = spec(&schema, &choice);
        let kept = diagram.drawing.take().map(|drawing| {
            let new = erd.clone();
            drawing.panel.update(cx, |panel, cx| panel.set_erd(new, cx));
            (drawing.panel, drawing._events)
        });
        let (panel, events) = kept.unwrap_or_else(|| {
            let panel = cx.new(|cx| PanelView::read_only_erd(erd.clone(), cx));
            let events = cx.subscribe_in(&panel, window, move |this, _, event, window, cx| {
                this.on_table_event(id, event, window, cx);
            });
            (panel, events)
        });
        self.diagrams[at].drawing = Some(Drawing {
            schema,
            truncated,
            tables: choice.tables,
            erd,
            panel,
            _events: events,
        });
        let diagram = &mut self.diagrams[at];
        let drawn: HashSet<_> = diagram.drawn().iter().cloned().collect();
        diagram.selected = diagram
            .selected
            .take()
            .filter(|table| drawn.contains(table));
        // The canvas has no middle until it was drawn twice.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |this, window, cx| {
                this.show_wanted(id, window, cx);
            });
        });
        self.select_wanted(at);
        cx.notify();
    }

    fn select_wanted(&mut self, at: usize) {
        let diagram = &mut self.diagrams[at];
        if let Some((schema, name)) = diagram.wanted.clone()
            && diagram.id_of(&schema, &name).is_some()
        {
            diagram.selected = Some((schema, name));
        }
    }

    fn show_wanted(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(diagram) = self.diagrams.iter_mut().find(|d| d.id == id) else {
            return;
        };
        let Some((schema, name)) = diagram.wanted.take() else {
            return;
        };
        if let (Some(table), Some(drawing)) = (diagram.id_of(&schema, &name), &diagram.drawing) {
            let panel = drawing.panel.clone();
            panel.update(cx, |panel, cx| panel.show_table(&table, window, cx));
        }
    }

    fn on_table_event(
        &mut self,
        id: usize,
        event: &TableEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(diagram) = self.diagrams.iter_mut().find(|d| d.id == id) else {
            return;
        };
        match event {
            TableEvent::Selected(table) => {
                diagram.selected = diagram.table_of(table);
                cx.notify();
            }
            TableEvent::Opened(table) => {
                let database = diagram.database.clone();
                if let Some((schema, name)) = diagram.table_of(table) {
                    self.reveal_table(database, schema, name, window, cx);
                }
            }
        }
    }

    /// Draw others, in the shown diagram.
    fn choose_tables(&mut self, chosen: Chosen, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.shown_page else {
            return;
        };
        let Some(at) = self.diagrams.iter().position(|d| d.id == id) else {
            return;
        };
        self.diagrams[at].chosen = chosen;
        if let Some(drawing) = &self.diagrams[at].drawing {
            let (schema, truncated) = (drawing.schema.clone(), drawing.truncated);
            self.draw(at, schema, truncated, window, cx);
        }
    }

    /// Draw a table that isn't, or take out one that is.
    fn turn_table(&mut self, table: Table, window: &mut Window, cx: &mut Context<Self>) {
        let Some(diagram) = self.diagram_mut() else {
            return;
        };
        let Some(drawing) = &mut diagram.drawing else {
            return;
        };
        // What was past the limit wasn't there for the person.
        drawing.tables.truncate(drawing.erd.tables.len());
        match drawing.tables.iter().position(|other| *other == table) {
            Some(at) => {
                drawing.tables.remove(at);
            }
            None if drawing.tables.len() < MAX_TABLES => drawing.tables.push(table),
            None => {
                let text = t("A diagram takes {count} at most.");
                let text = text.replace("{count}", &MAX_TABLES.to_string());
                return window.push_notification(Notification::info(text), cx);
            }
        }
        self.choose_tables(Chosen::These, window, cx);
    }

    /// Bring a table to the middle, drawing it if it wasn't.
    fn show_table(&mut self, table: Table, window: &mut Window, cx: &mut Context<Self>) {
        let Some(diagram) = self.diagram_mut() else {
            return;
        };
        diagram.wanted = Some(table.clone());
        diagram.listing = false;
        let id = diagram.id;
        if diagram.id_of(&table.0, &table.1).is_none() {
            self.turn_table(table, window, cx);
        } else {
            diagram.selected = Some(table);
            self.show_wanted(id, window, cx);
        }
        self.focus_page(window, cx);
        cx.notify();
    }

    fn copy_diagram(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Diagram {
            database,
            drawing: Some(drawing),
            ..
        }) = self.diagram()
        else {
            return;
        };
        let text = erd_mermaid(&drawing.erd, database);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        window.push_notification(Notification::success(t("Copied")), cx);
    }
}
