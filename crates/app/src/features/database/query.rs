//! A query: its script and results, on a connection of its own to the view's
//! server, so that two run at once and a transaction belongs to one. Its
//! current database is always the one the server says.

use std::rc::Rc;
use std::time::Instant;

use async_channel::Receiver;
use gentle_core::sql::batches::split;
use gentle_core::sql::library::Outcome;
use gentle_core::sql::{catalog, guard};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::*;

use super::driver::{Driver, Event, OnError, Plans, Session};
use super::library::{self, Sent};
use super::plan::{Marked, Planning};
use super::results::{Entry, Results, Tab};
use super::script::{Encoding, Script};
use super::view::{DatabaseView, Trouble, ViewEvent};
use crate::shared::i18n::t;

/// What leaving a grid with changes loses.
pub(super) const LOST_CHANGES: &str = "The changes to the rows that aren't written are lost.";

/// What a query opened to edit some rows still has to do by itself.
pub(super) enum Errand {
    /// Run this, once it is on its database, unless the script is another.
    Run(String),
    /// Edit what that answers.
    Edit,
}

/// The script that is running.
pub(super) struct Run {
    pub(super) started: Instant,
    /// `None` when it only changes the database: what the last script answered
    /// stays, and nobody asked for it.
    pub(super) sent: Option<Sent>,
    /// The editor's line its text started at.
    pub(super) first: usize,
    pub(super) stopping: bool,
    /// The plans it was asked for. The estimated ones run nothing, and leave
    /// what the last script answered: `sent` is `None`.
    pub(super) plans: Option<Plans>,
}

impl Run {
    pub(super) fn is_estimate(&self) -> bool {
        self.plans == Some(Plans::Estimated)
    }

    pub(super) fn is_switching(&self) -> bool {
        self.sent.is_none() && !self.is_estimate()
    }
}

/// Dropping it closes the connection.
pub(super) struct QueryLink {
    pub(super) driver: Driver,
    pub(super) connected: bool,
    /// Tells it from the connections before and after it.
    pub(super) session: Rc<()>,
    /// As the server told it once connected, on the database it said last: the
    /// query's own `database` is also the one to go back to.
    pub(super) on: Option<Session>,
    pub(super) _work: Task<()>,
}

pub(super) struct Query {
    pub(super) id: usize,
    /// Its name while it has no file.
    number: usize,
    pub(super) script: Script,
    pub(super) results: Results,
    /// Their pane gives its height to the editor.
    pub(super) results_hidden: bool,
    pub(super) plan: Planning,
    /// What of it the editor has marked.
    pub(super) marked: Marked,
    pub(super) run: Option<Run>,
    /// How many of its runs ended: tells the last one from those before.
    pub(super) ended: usize,
    pub(super) link: Option<QueryLink>,
    /// The one it is on or, without a connection, the one it will open in.
    /// `None`: the login's.
    pub(super) database: Option<String>,
    /// Its last run left a transaction open.
    pub(super) open_transaction: bool,
    pub(super) errand: Option<Errand>,
    /// Why its connection ended, or didn't open.
    pub(super) trouble: Option<Trouble>,
}

impl Query {
    pub(super) fn new(
        id: usize,
        number: usize,
        database: Option<String>,
        window: &mut Window,
        cx: &mut Context<DatabaseView>,
    ) -> Self {
        Self {
            id,
            number,
            script: Script::new(id, String::new(), None, Encoding::default(), window, cx),
            results: Results::new(),
            results_hidden: false,
            plan: Planning::default(),
            marked: Marked::default(),
            run: None,
            ended: 0,
            link: None,
            database,
            open_transaction: false,
            errand: None,
            trouble: None,
        }
    }

    /// The file's name, else "Query 1".
    pub(super) fn name(&self) -> String {
        match self.script.file.as_ref().and_then(|file| file.file_name()) {
            Some(name) => name.to_string_lossy().into_owned(),
            None => t("Query {number}").replace("{number}", &self.number.to_string()),
        }
    }

    /// Whether a script runs in it: stopping a change of database, or a plan
    /// that runs nothing, loses nothing.
    pub(super) fn is_running(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.sent.is_some())
    }

    /// Its driver, once connected.
    pub(super) fn driver(&self) -> Option<&Driver> {
        let link = self.link.as_ref().filter(|link| link.connected)?;
        Some(&link.driver)
    }

    /// Whether it can be asked for something now.
    pub(super) fn is_ready(&self) -> bool {
        self.run.is_none() && self.driver().is_some()
    }

    /// The server says which database its connection is on.
    fn is_on(&mut self, database: &str) {
        let on = self.link.as_mut().and_then(|link| link.on.as_mut());
        if let Some(on) = on.filter(|_| !database.is_empty()) {
            on.database = database.into();
        }
    }

    pub(super) fn is_empty(&self, cx: &App) -> bool {
        self.script.file.is_none() && self.script.is_blank(cx) && self.results.sets.is_empty()
    }

    pub(super) fn disconnect(&mut self) {
        self.link = None;
        self.plan.interrupted();
        self.run = None;
        self.errand = None;
        self.open_transaction = false;
        self.trouble = None;
    }
}

impl DatabaseView {
    pub(super) fn query(&self) -> &Query {
        &self.queries[self.active]
    }

    pub(super) fn query_mut(&mut self) -> &mut Query {
        &mut self.queries[self.active]
    }

    pub(super) fn query_by_id(&mut self, id: usize) -> Option<&mut Query> {
        self.queries.iter_mut().find(|query| query.id == id)
    }

    pub(super) fn toggle_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Behind a diagram or the connections nobody would see it.
        if self.picking || self.shown_page.is_some() {
            return;
        }
        let query = self.query_mut();
        query.results_hidden = !query.results_hidden;
        if query.results_hidden {
            // The keyboard may have been in them.
            self.focus_content(window, cx);
        }
        cx.notify();
    }

    /// Where a question is about to say that changes to rows are lost.
    pub(super) fn show_changes(&mut self, cx: &mut Context<Self>) {
        for query in &mut self.queries {
            query.results_hidden &= query.results.changes(cx) == 0;
        }
        cx.notify();
    }

    /// Run `sql`, a plain `SELECT`, in a new query and edit its rows.
    pub(super) fn edit_rows(
        &mut self,
        sql: String,
        database: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library.close();
        let id = self.push_query(Some(database), window, cx);
        let script = Script::new(id, sql.clone(), None, Encoding::default(), window, cx);
        self.query_mut().script = script;
        self.show_query(self.active, window, cx);
        // Connecting forgets the one before.
        self.query_mut().errand = Some(Errand::Run(sql));
    }

    /// The query is on its database.
    fn run_errand(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        let Some(Errand::Run(sql)) = &query.errand else {
            return;
        };
        let sql = sql.clone();
        let same = *query.script.editor.read(cx).text() == *sql;
        query.errand = same.then_some(Errand::Edit);
        if same {
            self.send(id, sql, 0, None, cx);
        }
    }

    /// Add a query and show it; its id.
    pub(super) fn push_query(
        &mut self,
        database: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let id = self.next_query;
        self.next_query += 1;
        let taken = |number| self.queries.iter().any(|query| query.number == number);
        let number = (1..).find(|number| !taken(*number)).unwrap_or_default();
        self.queries
            .push(Query::new(id, number, database, window, cx));
        self.active = self.queries.len() - 1;
        id
    }

    /// A new query on the shown one's database.
    pub(super) fn new_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Behind the connections nobody would see it.
        if self.picking {
            return;
        }
        let database = match (self.diagram(), self.design()) {
            (Some(diagram), _) => Some(diagram.database.clone()),
            (_, Some(design)) => Some(design.database.clone()),
            _ => self.query().database.clone(),
        };
        self.push_query(database, window, cx);
        self.show_query(self.active, window, cx);
    }

    /// It connects now if it never did, once the server is signed in: a
    /// restored one waits until then. One whose connection ended waits for its
    /// button.
    pub(super) fn show_query(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shown_page = None;
        self.active = at.min(self.queries.len() - 1);
        let query = self.query();
        if query.link.is_none() && query.trouble.is_none() {
            self.reconnect(query.id, window, cx);
        }
        self.close_databases(window, cx);
        self.focus_content(window, cx);
        cx.emit(ViewEvent::Changed);
        cx.notify();
    }

    /// The tab before or after the shown one, coming round, the other pages'
    /// too.
    pub(super) fn cycle_query(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.picking {
            let queries = self.queries.len();
            let diagrams = self.diagrams.iter().map(|diagram| diagram.id);
            let designs = self.designs.iter().map(|design| design.id);
            let properties = self.properties.iter().map(|page| page.id);
            let activity = self.activity.iter().map(|page| page.id);
            // As `render_tabs` draws them.
            let others = self.anonymizer_tabs(cx).into_iter();
            let others = others.chain(properties).chain(activity);
            let pages: Vec<_> = diagrams.chain(designs).chain(others).collect();
            let count = queries + pages.len();
            let page = |id| pages.iter().position(|page| *page == id);
            let now = match self.shown_page.and_then(page) {
                Some(at) => queries + at,
                None => self.active,
            };
            let step = if forward { 1 } else { count - 1 };
            let to = (now + step) % count;
            match to.checked_sub(queries) {
                Some(at) => self.show_page(pages[at], window, cx),
                None => self.show_query(to, window, cx),
            }
        }
    }

    /// Asks first when it would lose, stop or undo something.
    pub(super) fn close_query(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        let changes = query.results.changes(cx);
        let mut lines = Vec::new();
        if changes > 0 {
            lines.push(t(LOST_CHANGES));
        }
        if query.script.unsaved {
            lines.push(t("Its script has changes that aren't saved."));
        }
        if query.is_running() {
            lines.push(t("Its script is running and will stop."));
            lines.push(t("What it already did outside a transaction stays."));
        }
        if query.open_transaction {
            lines.push(t(
                "Its open transaction is undone. Run COMMIT first to keep the changes.",
            ));
        }
        if lines.is_empty() {
            return self.close_query_now(id, window, cx);
        }
        let title = t("Close “{name}”?").replace("{name}", &query.name());
        self.show_changes(cx);
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(title.clone())
                .description(lines.join(" "))
                .ok_text(t("Close anyway"))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.close_query_now(id, window, cx));
                    true
                })
        });
    }

    fn close_query_now(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.queries.iter().position(|query| query.id == id) else {
            return;
        };
        self.keep_stopped(Some(id), window, cx);
        let closed = self.queries.remove(at);
        if self.queries.is_empty() {
            self.push_query(closed.database, window, cx);
        }
        let active = self.active - usize::from(at < self.active);
        let shown = self.shown_page;
        self.show_query(active, window, cx);
        if let Some(page) = shown {
            self.show_page(page, window, cx);
        }
    }

    /// Give a query another connection to the view's server, if it has one.
    pub(super) fn reconnect(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opened) = self.dial_again() {
            self.attach(id, opened, window, cx);
        }
    }

    /// The query then follows the driver's events.
    pub(super) fn attach(
        &mut self,
        id: usize,
        (driver, events): (Driver, Receiver<Event>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let mut batch = vec![event];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                let alive = this.update_in(cx, |this, window, cx| {
                    for event in batch {
                        this.on_query_event(id, event, window, cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        query.disconnect();
        query.link = Some(QueryLink {
            driver,
            connected: false,
            session: Rc::default(),
            on: None,
            _work: work,
        });
        cx.notify();
    }

    /// The query's connection opened in `database`: go on to the one it was
    /// on.
    pub(super) fn arrived(&mut self, id: usize, session: &Session, cx: &mut Context<Self>) {
        let database = session.database.clone();
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        if let Some(link) = &mut query.link {
            link.connected = true;
            link.on = Some(session.clone());
        }
        match query.database.clone().filter(|kept| *kept != database) {
            Some(kept) => {
                self.run_quietly(id, &catalog::use_database(&kept), cx);
            }
            None => {
                query.database = Some(database);
                self.run_errand(id, cx);
            }
        }
        self.read_names(cx);
    }

    /// Run what a button of the app says, `USE` or the end of a transaction, on
    /// the query's own connection. Its results and messages stay, and what it is
    /// on is what the server says after.
    pub(super) fn run_quietly(&mut self, id: usize, sql: &str, cx: &mut Context<Self>) {
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        let Some(driver) = query.driver().filter(|_| query.run.is_none()) else {
            return;
        };
        driver.run(split(sql), OnError::Continue);
        query.run = Some(Run {
            started: Instant::now(),
            sent: None,
            first: 0,
            stopping: false,
            plans: None,
        });
        cx.notify();
    }

    fn on_query_event(
        &mut self,
        id: usize,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Event::Connected(session) = event {
            return self.arrived(id, &session, cx);
        }
        let Some(query) = self.query_by_id(id) else {
            return;
        };
        let estimate = query.run.as_ref().is_some_and(Run::is_estimate);
        match event {
            Event::Connected(_) => {}
            // What it only plans isn't of the last script's results.
            Event::Batch { .. } | Event::Database(_) if estimate => {}
            Event::Batch { at, database } => {
                query.is_on(&database);
                query.results.batch(at, database);
            }
            Event::Database(database) => query.is_on(&database),
            Event::Result(set) => self.add_result(id, set, window, cx),
            Event::Affected(rows) => query.results.say(Entry::Affected(rows)),
            Event::Message(mut message) => {
                // The lines of a change of database aren't the editor's.
                let first = match &query.run {
                    Some(run) if run.is_switching() => None,
                    run => Some(run.as_ref().map_or(0, |run| run.first)),
                };
                message.line = first.and_then(|first| Some(first + message.line?));
                query.plan.heard(&message);
                match estimate {
                    true => query.plan.say(message),
                    false => query.results.say(Entry::Said(message)),
                }
            }
            Event::Plan(text) => query.plan.arrived(text),
            Event::PlansCut => query.plan.cut(),
            Event::NoPlans(why) => {
                query.plan.refused(&why);
                match estimate {
                    true => query.plan.say(why),
                    false => query.results.say(Entry::Said(why)),
                }
            }
            Event::Finished(finished) => {
                if !finished.database.is_empty() {
                    query.is_on(&finished.database);
                    query.database = Some(finished.database.clone());
                }
                query.open_transaction = finished.open_transaction;
                query.results_hidden &= !finished.failed;
                let run = query.run.take();
                if run.as_ref().is_some_and(Run::is_estimate) {
                    self.plan_ended(id, &finished, window, cx);
                } else if run.as_ref().is_some_and(Run::is_switching) {
                    if finished.failed {
                        query.results.tab = Tab::Messages;
                        query.errand = None;
                    }
                    self.run_errand(id, cx);
                } else {
                    let edits = matches!(query.errand.take(), Some(Errand::Edit));
                    let results = &query.results;
                    let rows = (!results.sets.is_empty()).then(|| results.rows());
                    let outcome = library::outcome(&finished, &results.messages, rows);
                    let elapsed = finished.elapsed;
                    query.results.finish(finished.clone());
                    query.ended += 1;
                    // Without the plans it was asked for, nothing was sent.
                    let ran = !query.plan.is_refused();
                    if run.as_ref().is_some_and(|run| run.plans.is_some()) {
                        self.plan_ended(id, &finished, window, cx);
                    }
                    if let Some(sent) = run.and_then(|run| run.sent).filter(|_| ran) {
                        if guard::defines(&sent.sql) {
                            self.refresh_names(cx);
                        }
                        self.keep_run(sent, elapsed, outcome, window, cx);
                    }
                    // Of what is seen: the person may be somewhere else.
                    if edits && self.query().id == id && self.shown_page.is_none() {
                        self.toggle_edit(window, cx);
                    }
                }
                self.read_names(cx);
                cx.emit(ViewEvent::Changed);
            }
            Event::Refused(problem) => {
                query.disconnect();
                query.trouble = Some(Trouble::Refused(problem));
            }
            Event::Lost(problem) => {
                let run = query.run.take();
                query.disconnect();
                query.trouble = Some(Trouble::Lost(problem));
                if let Some(run) = run
                    && let Some(sent) = run.sent
                {
                    self.keep_run(sent, run.started.elapsed(), Outcome::Lost, window, cx);
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
