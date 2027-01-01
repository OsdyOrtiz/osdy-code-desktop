//! `DatabaseScreen`: what the window shows instead of a workspace. It keeps a
//! view per server while others, or the workspaces, are shown: their
//! connections, scripts and results stay as they were.

use std::path::PathBuf;
use std::rc::Rc;

use gentle_core::sql::connection::Connection;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::agent::{self, AgentEvent, DatabaseAgent};
use super::driver::Driver;
use super::servers::{Row, ServerPicker, State};
use super::store;
use super::view::{DatabaseView, Dial, Link, ViewEvent, Work};
use crate::features::workspaces::SavedDatabase;

/// From this width of the window, in px at 100 %, the assistant has a place of
/// its own; under it, it is over the queries.
const BESIDE: f32 = 1100.;

pub enum DatabaseEvent {
    /// What is saved, or what works in it, changed.
    Changed,
    /// To be moved to a window of its own.
    OwnWindow,
    /// What its assistant asks of the window.
    Agent(AgentEvent),
}

pub struct DatabaseScreen {
    focus: FocusHandle,
    /// Where file dialogs start.
    cwd: PathBuf,
    /// Holds the saved connections.
    file: Result<PathBuf, String>,
    dial: Dial,
    picker: Entity<ServerPicker>,
    /// Never empty: without a server, the one view asks for it.
    servers: Vec<(Entity<DatabaseView>, Subscription)>,
    /// The one shown.
    active: usize,
    /// It is in a window of its own.
    detached: bool,
    agent: Entity<DatabaseAgent>,
    _agent: [Subscription; 2],
}

impl EventEmitter<DatabaseEvent> for DatabaseScreen {}

impl DatabaseScreen {
    /// As it was saved, without connecting.
    pub fn new(
        cwd: PathBuf,
        saved: &SavedDatabase,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let file = store::path().map_err(|e| e.to_string());
        Self::with_store(cwd, file, Rc::new(Driver::connect), saved, window, cx)
    }

    pub(super) fn with_store(
        cwd: PathBuf,
        file: Result<PathBuf, String>,
        dial: Dial,
        saved: &SavedDatabase,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let screen = cx.weak_entity();
        let data = file.as_ref().ok().and_then(|file| file.parent());
        let data = data.map(Into::into);
        let agent = cx.new(|cx| {
            let mut agent = DatabaseAgent::new(screen.clone(), data, window, cx);
            if let Some(file) = saved.agent.clone() {
                agent.resume(file);
            }
            agent
        });
        let heard = [
            // The view's buttons show how it is.
            cx.observe(&agent, |_, _, cx| cx.notify()),
            cx.subscribe(&agent, |_, _, event: &AgentEvent, cx| {
                cx.emit(match event {
                    AgentEvent::Changed => DatabaseEvent::Changed,
                    event => DatabaseEvent::Agent(event.clone()),
                });
            }),
        ];
        let mut this = Self {
            focus: cx.focus_handle(),
            cwd,
            file,
            dial,
            picker: cx.new(|_| ServerPicker::new(screen)),
            servers: Vec::new(),
            active: 0,
            detached: false,
            agent,
            _agent: heard,
        };
        for server in &saved.servers {
            let at = this.add(window, cx);
            this.servers[at]
                .0
                .update(cx, |view, cx| view.restore(server, window, cx));
        }
        if this.servers.is_empty() {
            this.add(window, cx);
        }
        this.active = saved.active.min(this.servers.len() - 1);
        this
    }

    /// Without `shown`, which is the window's.
    pub fn snapshot(&self, cx: &App) -> SavedDatabase {
        let mut saved = SavedDatabase {
            agent: self.agent.read(cx).conversation(cx),
            ..SavedDatabase::default()
        };
        for (at, (view, _)) in self.servers.iter().enumerate() {
            if let Some(server) = view.read(cx).snapshot() {
                if at == self.active {
                    saved.active = saved.servers.len();
                }
                saved.servers.push(server);
            }
        }
        saved
    }

    /// Of every server.
    pub fn work(&self, cx: &App) -> Work {
        let views = self.servers.iter().map(|(view, _)| view.read(cx).work(cx));
        views.fold(Work::default(), |all, work| Work {
            running: all.running + work.running,
            transactions: all.transactions + work.transactions,
            unsaved: all.unsaved + work.unsaved,
            changes: all.changes + work.changes,
            designs: all.designs + work.designs,
        })
    }

    /// Give the keyboard to the shown query, unless something here has it.
    pub fn focus_content(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.contains_focused(window, cx) {
            self.view()
                .update(cx, |view, cx| view.focus_content(window, cx));
        }
    }

    /// It is drawn in `window` from now on. To call before it is, and once the
    /// one it was in has closed.
    pub fn move_to_window(&mut self, detached: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.detached = detached;
        let agent = self.agent.clone();
        agent.update(cx, |agent, cx| agent.move_to_window(window, cx));
        for (view, _) in &self.servers {
            view.update(cx, |view, cx| view.move_to_window(detached, window, cx));
        }
        self.view()
            .update(cx, |view, cx| view.focus_content(window, cx));
        cx.notify();
    }

    /// The keyboard is in the assistant's card: the queries behind it are left
    /// alone.
    fn is_asking(&self, window: &Window, cx: &App) -> bool {
        self.agent.read(cx).has_focus(window, cx)
    }

    pub fn new_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_asking(window, cx) {
            return;
        }
        self.view()
            .update(cx, |view, cx| view.new_query(window, cx));
    }

    /// Close the shown query, asking when that loses something. From the
    /// assistant's card, hide it.
    pub fn close_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_asking(window, cx) {
            let agent = self.agent.clone();
            return agent.update(cx, |agent, cx| agent.toggle(window, cx));
        }
        self.view().update(cx, |view, cx| {
            // The connections cover it.
            if !view.picking {
                view.close_shown(window, cx);
            }
        });
    }

    pub fn cycle_query(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_asking(window, cx) {
            return;
        }
        self.view()
            .update(cx, |view, cx| view.cycle_query(forward, window, cx));
    }

    /// Show or hide the server's column.
    pub fn toggle_column(&mut self, cx: &mut Context<Self>) {
        self.view().update(cx, |view, cx| view.toggle_column(cx));
    }

    pub(super) fn view(&self) -> Entity<DatabaseView> {
        self.servers[self.active].0.clone()
    }

    pub fn agent(&self) -> Entity<DatabaseAgent> {
        self.agent.clone()
    }

    pub(super) fn views(&self) -> impl Iterator<Item = &Entity<DatabaseView>> {
        self.servers.iter().map(|(view, _)| view)
    }

    /// With `view` instead of the one shown.
    #[cfg(test)]
    pub(super) fn put_view(&mut self, view: Entity<DatabaseView>) {
        self.servers[self.active].0 = view;
    }

    pub(super) fn count(&self) -> usize {
        self.servers.len()
    }

    /// The server shown, and its version once connected.
    pub(super) fn shown(&self, cx: &App) -> (Option<Connection>, Option<String>) {
        let view = self.servers[self.active].0.read(cx);
        match &view.link {
            Link::On {
                connection,
                session,
                ..
            } => (Some(connection.clone()), Some(session.version.clone())),
            _ => (view.connection.clone(), None),
        }
    }

    pub(super) fn column_width(&self, cx: &App) -> Pixels {
        self.servers[self.active].0.read(cx).explorer.width()
    }

    /// The saved connections as they are on disk now, and any open one that is
    /// no longer among them.
    pub(super) fn rows(&self, cx: &App) -> Vec<Row> {
        let saved = (self.file.as_ref().ok()).and_then(|file| store::load(file).ok());
        let mut rows: Vec<_> = (saved.unwrap_or_default().into_iter())
            .map(|connection| Row {
                connection,
                state: State::Off,
                shown: false,
            })
            .collect();
        for (at, (view, _)) in self.servers.iter().enumerate() {
            let view = view.read(cx);
            let (state, connection) = match &view.link {
                Link::Off => (State::Off, view.connection.as_ref()),
                Link::Connecting { connection, .. } => (State::Connecting, Some(connection)),
                Link::On { connection, .. } => (State::On, Some(connection)),
            };
            let Some(connection) = connection else {
                continue;
            };
            let row = rows
                .iter_mut()
                .find(|row| row.connection.id == connection.id);
            let (state, shown) = (state, at == self.active);
            match row {
                Some(row) => (row.state, row.shown) = (state, shown),
                None => rows.push(Row {
                    connection: connection.clone(),
                    state,
                    shown,
                }),
            }
        }
        rows
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let (cwd, file) = (self.cwd.clone(), self.file.clone());
        let view = cx.new(|cx| {
            let mut view = DatabaseView::with_store(cwd, file, window, cx);
            view.dial = self.dial.clone();
            view.picker = Some(self.picker.clone());
            view.detached = self.detached;
            view.agent = Some(self.agent.clone());
            view
        });
        let events =
            cx.subscribe_in(
                &view,
                window,
                |this, _, event: &ViewEvent, window, cx| match event {
                    ViewEvent::Changed => {
                        cx.emit(DatabaseEvent::Changed);
                        cx.notify();
                    }
                    ViewEvent::Agent => {
                        let agent = this.agent.clone();
                        agent.update(cx, |agent, cx| agent.toggle(window, cx));
                    }
                    ViewEvent::Share(what) => {
                        let (agent, what) = (this.agent.clone(), *what);
                        // It reads the screen, which is being updated.
                        cx.defer(move |cx| {
                            agent.update(cx, |agent, cx| agent.turn_share(what, cx))
                        });
                    }
                    ViewEvent::Explain(text) => {
                        let (agent, text) = (this.agent.clone(), text.clone());
                        window.defer(cx, move |window, cx| {
                            agent.update(cx, |agent, cx| agent.explain_plan(text, window, cx));
                        });
                    }
                    ViewEvent::OwnWindow => cx.emit(DatabaseEvent::OwnWindow),
                    ViewEvent::Open(connection) => this.open(connection.clone(), window, cx),
                    ViewEvent::Edit(connection) => this.edit(connection.clone(), window, cx),
                },
            );
        self.servers.push((view, events));
        self.servers.len() - 1
    }

    /// Show the view of the saved connection `id`, or one that has none yet,
    /// and let go of the ones that keep nothing.
    fn go_to(&mut self, id: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let has = |view: &DatabaseView, id| view.server() == id;
        let find = |id| (self.servers.iter()).position(|(view, _)| has(view.read(cx), id));
        let at = id
            .and_then(|id| find(Some(id)))
            .or_else(|| find(None))
            .unwrap_or_else(|| self.add(window, cx));
        let shown = self.servers[at].0.entity_id();
        self.servers
            .retain(|(view, _)| view.entity_id() == shown || !view.read(cx).is_spare(cx));
        self.active = (self.servers.iter())
            .position(|(view, _)| view.entity_id() == shown)
            .unwrap_or_default();
        cx.emit(DatabaseEvent::Changed);
        cx.notify();
    }

    /// Go to a saved connection's server, connecting to it unless it is.
    pub(super) fn open(
        &mut self,
        connection: Connection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to(Some(&connection.id), window, cx);
        self.view().update(cx, |view, cx| {
            view.connections.form = None;
            view.picking &= !view.link.is_on();
            view.connect_saved(connection, window, cx);
            view.focus_content(window, cx);
            cx.notify();
        });
    }

    /// The form on a connection, or on a new one.
    pub(super) fn edit(
        &mut self,
        connection: Option<Connection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = connection.as_ref().map(|connection| connection.id.as_str());
        self.go_to(id, window, cx);
        self.view().update(cx, |view, cx| {
            view.connections.reload();
            view.trouble = None;
            view.edit_connection(connection.as_ref(), window, cx);
        });
    }

    pub(super) fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view()
            .update(cx, |view, cx| view.disconnect(window, cx));
    }
}

impl Focusable for DatabaseScreen {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DatabaseScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // In a wide window the card covers nothing.
        let wide = window.viewport_size().width >= rems(BESIDE / 16.).to_pixels(window.rem_size());
        let beside = wide && self.agent.read(cx).is_card_shown();
        div()
            .debug_selector(|| "database-screen".into())
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .when(beside, |screen| screen.pr(agent::ROOM))
            .child(self.view())
            .child(self.agent.clone())
    }
}

#[cfg(test)]
mod tests;
