//! `DatabaseView`: one server. Its state, signing in to it and its shape:
//! without a connection the saved ones, else its explorer beside its queries.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use async_channel::Receiver;
use gentle_core::sql::connection::{Auth, Connection};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::activity::{self, ActivityPage};
use super::agent::{DatabaseAgent, Shared};
use super::anonymize::AnonymizerTab;
use super::connections::{Connections, Secret};
use super::databases::{self, Databases};
use super::design::{self, LOST_DESIGN, TableDesign};
use super::diagram::{self, Diagram};
use super::driver::{Driver, Event, Plans, Problem, ProblemKind, Session};
use super::explorer::{self, Explorer};
use super::functions::{self, Functions};
use super::library::{self, Library};
use super::names::AllNames;
use super::properties::Properties;
use super::query::{LOST_CHANGES, Query};
use super::search::{self, CodeSearch};
use super::servers::ServerPicker;
use super::{completion, editing, edits, filter};
use crate::features::workspaces::{SavedQuery, SavedServer};
use crate::shared::banner::{self, BannerConfig};
use crate::shared::i18n::t;
use crate::shared::{floating, ui};

actions!(
    database,
    [
        /// Run the selection, or the whole script.
        RunScript,
        SaveScript,
        /// How the server would do it, without running it.
        EstimatePlan,
        /// Run it, and how the server did it.
        RunWithPlan,
        /// Give the results' height to the editor, or back.
        ToggleResults,
        /// Copy the grid's selected cell.
        CopyCell
    ]
);

const CONTEXT: &str = "GentleDatabase";
/// The results' grid.
pub(super) const GRID: &str = "GentleDatabaseGrid";

pub fn bind_keys(cx: &mut App) {
    let key = |mac, other| {
        if cfg!(target_os = "macos") {
            mac
        } else {
            other
        }
    };
    let run = key("cmd-enter", "ctrl-enter");
    let with_plan = key("cmd-shift-enter", "ctrl-shift-enter");
    cx.bind_keys([
        KeyBinding::new(run, RunScript, Some(CONTEXT)),
        // The editor's own meaning for it, a new line, gives way.
        KeyBinding::new(run, RunScript, Some("GentleDatabase > Input")),
        KeyBinding::new("f5", RunScript, Some(CONTEXT)),
        KeyBinding::new(key("cmd-l", "ctrl-l"), EstimatePlan, Some(CONTEXT)),
        KeyBinding::new(with_plan, RunWithPlan, Some(CONTEXT)),
        KeyBinding::new(with_plan, RunWithPlan, Some("GentleDatabase > Input")),
        // As in Management Studio.
        KeyBinding::new(key("cmd-r", "ctrl-r"), ToggleResults, Some(CONTEXT)),
        KeyBinding::new(key("cmd-s", "ctrl-s"), SaveScript, Some(CONTEXT)),
        KeyBinding::new(key("cmd-c", "ctrl-c"), CopyCell, Some(GRID)),
    ]);
    explorer::bind_keys(cx);
    databases::bind_keys(cx);
    filter::bind_keys(cx);
    editing::bind_keys(cx);
    completion::bind_keys(cx);
    edits::bind_keys(cx);
    diagram::bind_keys(cx);
    design::bind_keys(cx);
    activity::bind_keys(cx);
    library::bind_keys(cx);
    search::bind_keys(cx);
    functions::bind_keys(cx);
}

/// What a server's view asks of the screen.
pub(super) enum ViewEvent {
    /// What is saved of it, or what works in it.
    Changed,
    /// Go to this connection's server, and connect to it.
    Open(Connection),
    /// The form on a connection, or on a new one.
    Edit(Option<Connection>),
    /// Open the assistant, or hide it.
    Agent,
    /// Let the assistant read what is shown, or no longer.
    Share(Shared),
    /// Let it read the plan shown, as the person saw what it takes, and ask it
    /// to explain it.
    Explain(Arc<str>),
    /// Move the screen to a window of its own.
    OwnWindow,
}

/// What closing would stop, undo or lose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Work {
    /// Scripts running, the queries' and the forms'.
    pub running: usize,
    /// Queries whose session has a transaction open.
    pub transactions: usize,
    /// Scripts with changes not saved.
    pub unsaved: usize,
    /// Results with changes to their rows not written.
    pub changes: usize,
    /// Tables with changes to their design not made.
    pub designs: usize,
}

/// The view's server. Each query has a connection of its own to it.
pub(super) enum Link {
    Off,
    Connecting {
        connection: Connection,
        /// `None` while the saved password is read.
        opened: Option<(Driver, Receiver<Event>)>,
        /// What to save once it connects.
        keep: Option<Secret>,
        password: String,
        _work: Task<()>,
    },
    On {
        connection: Connection,
        /// The one that signed in.
        session: Session,
        /// For the other connections to the same server. The driver keeps its
        /// own copy as long as it is connected.
        password: String,
    },
}

/// Opens a connection; the tests' answers with a server they play.
pub(super) type Dial = Rc<dyn Fn(Connection, String) -> (Driver, Receiver<Event>)>;

/// Opens connections to one server, wherever the view goes meanwhile.
#[derive(Clone)]
pub(super) struct Origin {
    pub(super) connection: Connection,
    password: String,
    dial: Dial,
}

impl Origin {
    pub(super) fn dial(&self) -> (Driver, Receiver<Event>) {
        (self.dial)(self.connection.clone(), self.password.clone())
    }

    /// The same server, on `database`.
    pub(super) fn at(&self, database: &str) -> Self {
        let connection = Connection {
            database: database.into(),
            ..self.connection.clone()
        };
        Self {
            connection,
            ..self.clone()
        }
    }

    /// In `master`: the login's own database may be the one that can't be
    /// opened.
    pub(super) fn dial_master(&self) -> (Driver, Receiver<Event>) {
        self.at("master").dial()
    }
}

impl Link {
    pub(super) fn is_on(&self) -> bool {
        matches!(self, Self::On { .. })
    }
}

/// Why there is no connection, when it isn't the person's choice.
pub(super) enum Trouble {
    Refused(Problem),
    Lost(Problem),
}

/// Dragging a divider: between the script and its results (`Vertical`), or
/// between the explorer and both (`Horizontal`).
#[derive(Clone, Copy)]
pub(super) struct Divider {
    pub(super) view: EntityId,
    pub(super) along: Axis,
}

impl Divider {
    pub(super) fn handle(self, id: &'static str) -> Stateful<Div> {
        let side = self.along == Axis::Horizontal;
        div()
            .id(id)
            .debug_selector(move || id.into())
            .group(id)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .when(side, |d| d.w(px(6.)).h_full().cursor_col_resize())
            .when(!side, |d| d.h(px(6.)).w_full().cursor_row_resize())
            .on_drag(self, |drag, _, _, cx| cx.new(|_| *drag))
            .child(floating::divider_handle(id, side))
    }
}

impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct DatabaseView {
    focus: FocusHandle,
    /// Where file dialogs start.
    pub(super) cwd: PathBuf,
    pub(super) connections: Connections,
    /// The saved id of its server, kept even while the list can't be read.
    pub(super) selected: Option<String>,
    /// The one `link` uses, or used last.
    pub(super) connection: Option<Connection>,
    pub(super) link: Link,
    /// Why signing in failed.
    pub(super) trouble: Option<Trouble>,
    /// Show the saved connections instead of the queries.
    pub(super) picking: bool,
    /// Never empty.
    pub(super) queries: Vec<Query>,
    /// The one shown.
    pub(super) active: usize,
    pub(super) next_query: usize,
    /// Tabs after the queries', one for each database.
    pub(super) diagrams: Vec<Diagram>,
    /// Tabs after those, one for each table.
    pub(super) designs: Vec<TableDesign>,
    /// Tabs after those, one for each run.
    pub(super) anonymizers: Vec<AnonymizerTab>,
    /// Tabs after those, one for each database.
    pub(super) properties: Vec<Properties>,
    /// The last tab.
    pub(super) activity: Option<ActivityPage>,
    /// The one of those tabs over the active query.
    pub(super) shown_page: Option<usize>,
    pub(super) next_page: usize,
    pub(super) dial: Dial,
    /// Each form's running script holds a copy.
    pub(super) forms_at_work: Rc<()>,
    /// The script's share of the height it splits with the results.
    pub(super) share: f32,
    pub(super) explorer: Explorer,
    pub(super) databases: Databases,
    pub(super) names: AllNames,
    pub(super) library: Library,
    pub(super) search: CodeSearch,
    pub(super) functions: Functions,
    /// The Copy button says so for a moment, until the task ends.
    pub(super) just_copied: bool,
    pub(super) copied: Option<Task<()>>,
    /// Over the explorer; `None` in the tests of a view alone.
    pub(super) picker: Option<Entity<ServerPicker>>,
    /// The screen's. To be read only while drawing: it writes here.
    pub(super) agent: Option<Entity<DatabaseAgent>>,
    /// A menu is open over a row, until one of these says that it closed: no row shows
    /// its tooltip meanwhile, which would cover it. The pointer may have asked
    /// for one just before the press, and GPUI shows it all the same.
    pub(super) open_menu: Option<[Subscription; 2]>,
    /// As last drawn, in px at 100 %.
    pub(super) width: f32,
    /// The screen is in a window of its own.
    pub(super) detached: bool,
    /// What of the opening over the connections shows.
    pub(super) banner: BannerConfig,
    _focused: Subscription,
}

impl EventEmitter<ViewEvent> for DatabaseView {}

impl DatabaseView {
    /// `file` holds the saved connections.
    pub(super) fn with_store(
        cwd: PathBuf,
        file: Result<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let folder = file.as_ref().ok().and_then(|file| file.parent());
        let library = Library::new(folder.map(Into::into), window, cx);
        Self {
            cwd,
            connections: Connections::new(file),
            selected: None,
            connection: None,
            link: Link::Off,
            trouble: None,
            picking: true,
            queries: vec![Query::new(0, 1, None, window, cx)],
            active: 0,
            next_query: 1,
            diagrams: Vec::new(),
            designs: Vec::new(),
            anonymizers: Vec::new(),
            properties: Vec::new(),
            activity: None,
            shown_page: None,
            next_page: 0,
            dial: Rc::new(Driver::connect),
            forms_at_work: Rc::default(),
            share: 0.5,
            explorer: Explorer::new(window, cx),
            databases: Databases::new(window, cx),
            names: AllNames::default(),
            library,
            search: CodeSearch::new(window, cx),
            functions: Functions::new(window, cx),
            just_copied: false,
            copied: None,
            picker: None,
            agent: None,
            open_menu: None,
            width: f32::MAX,
            detached: false,
            banner: banner::read_config(&pi_rpc::resolve_homes().config),
            _focused: Self::follow_focus(&focus, window, cx),
            focus,
        }
    }

    /// To call while `menu` is built.
    pub(super) fn menu_opened(&mut self, menu: &Entity<PopupMenu>, cx: &mut Context<Self>) {
        let closed = |this: &mut Self, cx: &mut Context<Self>| {
            this.open_menu = None;
            cx.notify();
        };
        // A press that opens another in its place drops it before it can tell.
        self.open_menu = Some([
            cx.subscribe(menu, move |this, _, _: &DismissEvent, cx| closed(this, cx)),
            cx.observe_release(menu, move |this, _, cx| closed(this, cx)),
        ]);
        cx.notify();
    }

    fn follow_focus(
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.on_focus(focus, window, |this, window, cx| {
            this.focus_content(window, cx);
        })
    }

    /// What was tied to the window it was in is to `window` now.
    pub(super) fn move_to_window(
        &mut self,
        detached: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.detached = detached;
        self.databases.open = false;
        self.library.close();
        self.close_functions(window, cx);
        self._focused = Self::follow_focus(&self.focus.clone(), window, cx);
        cx.notify();
    }

    /// The active query's editor, or the page of connections.
    pub(super) fn focus_content(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picking {
            if !self.focus.contains_focused(window, cx) {
                self.focus.focus(window, cx);
            }
        } else if self.shown_page.is_some() {
            self.focus_page(window, cx);
        } else {
            let editor = self.query().script.editor.clone();
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    /// Whether a script, a query's or a form's, is running.
    #[cfg(test)]
    pub(super) fn is_running(&self) -> bool {
        self.queries.iter().any(Query::is_running) || Rc::strong_count(&self.forms_at_work) > 1
    }

    pub(super) fn work(&self, cx: &App) -> Work {
        let count = |which: fn(&Query) -> bool| self.queries.iter().filter(|q| which(q)).count();
        Work {
            running: count(Query::is_running) + Rc::strong_count(&self.forms_at_work) - 1
                + self.anonymizing(cx),
            transactions: count(|query| query.open_transaction),
            unsaved: count(|query| query.script.unsaved),
            changes: self.changes(cx),
            designs: self.designs.iter().filter(|d| d.is_changed()).count(),
        }
    }

    #[cfg(test)]
    pub(super) fn link_connection_for_test(&mut self) -> &mut Connection {
        match &mut self.link {
            Link::On { connection, .. } => connection,
            _ => panic!("not connected"),
        }
    }

    /// The app's own connections to the server, by the id the server gives them,
    /// and what each is, in words.
    pub(super) fn own_sessions(&self) -> Vec<(i32, String)> {
        let queries = self.queries.iter().filter_map(|query| {
            let id = query.link.as_ref()?.on.as_ref()?.id;
            let name = match query.open_transaction {
                true => t("{query} (open transaction)").replace("{query}", &query.name()),
                false => query.name(),
            };
            Some((id, name))
        });
        let explorer = self.explorer.server_id();
        let explorer = explorer.map(|id| (id, t("the object explorer").to_owned()));
        let copies = self.anonymizers.iter().filter_map(AnonymizerTab::session);
        let copies = copies.map(|id| (id, t("an anonymized copy").to_owned()));
        queries.chain(explorer).chain(copies).collect()
    }

    /// The results with changes to their rows not written.
    fn changes(&self, cx: &App) -> usize {
        let queries = self.queries.iter();
        queries.map(|query| query.results.changes(cx)).sum()
    }

    /// The saved connection it is on, or connecting to.
    pub(super) fn server(&self) -> Option<&str> {
        match &self.link {
            Link::Connecting { connection, .. } | Link::On { connection, .. } => {
                Some(&connection.id)
            }
            Link::Off => self.selected.as_deref(),
        }
    }

    /// The connection that `link` uses or, without one, the one it would.
    pub(super) fn shown_connection(&self) -> Option<&Connection> {
        match &self.link {
            Link::Connecting { connection, .. } | Link::On { connection, .. } => Some(connection),
            Link::Off => self.connection.as_ref(),
        }
    }

    /// Whether dropping it loses nothing.
    pub(super) fn is_spare(&self, cx: &App) -> bool {
        matches!(self.link, Link::Off)
            && self.work(cx) == Work::default()
            && self.anonymizers.is_empty()
            && !self.has_script(cx)
    }

    /// Never a script's text: it may hold passwords. A query without a file
    /// has nothing to come back to, unless it is the only one.
    pub(super) fn snapshot(&self) -> Option<SavedServer> {
        let saved = |query: &Query| SavedQuery {
            file: query.script.file.clone(),
            database: query.database.clone(),
        };
        let mut kept: Vec<_> = (self.queries.iter().enumerate())
            .filter(|(_, query)| query.script.file.is_some())
            .collect();
        if kept.is_empty() {
            kept.push((self.active, self.query()));
        }
        Some(SavedServer {
            connection: self.selected.clone()?,
            active: (kept.iter().position(|(at, _)| *at == self.active)).unwrap_or_default(),
            queries: kept.into_iter().map(|(_, query)| saved(query)).collect(),
        })
    }

    /// What was saved, without connecting.
    pub(super) fn restore(
        &mut self,
        saved: &SavedServer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.connection = self.connections.find(&saved.connection).cloned();
        self.selected = Some(saved.connection.clone());
        if !saved.queries.is_empty() {
            self.queries.clear();
        }
        for query in &saved.queries {
            let id = self.push_query(query.database.clone(), window, cx);
            if let Some(path) = query.file.clone() {
                self.picking = false;
                // Named, and saved, before it is read.
                self.queries[self.active].script.file = Some(path.clone());
                self.load_script(id, path, window, cx);
            }
        }
        self.active = saved.active.min(self.queries.len() - 1);
        cx.notify();
    }

    /// Sign in with `password`.
    pub(super) fn open_link(
        &mut self,
        connection: Connection,
        password: String,
        keep: Option<Secret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = (self.dial)(connection.clone(), password.clone());
        self.follow(connection, password, opened, keep, window, cx);
    }

    /// The server the view is on now.
    pub(super) fn origin(&self) -> Option<Origin> {
        match &self.link {
            Link::On {
                connection,
                password,
                ..
            } => Some(Origin {
                connection: connection.clone(),
                password: password.clone(),
                dial: self.dial.clone(),
            }),
            _ => None,
        }
    }

    /// Another connection to the server the view is on, so that what it does
    /// neither waits for a query nor shares its session.
    pub(super) fn dial_again(&self) -> Option<(Driver, Receiver<Event>)> {
        self.origin().map(|origin| origin.dial())
    }

    /// Wait for the first answer of the connection that signs in.
    pub(super) fn follow(
        &mut self,
        connection: Connection,
        password: String,
        opened: (Driver, Receiver<Event>),
        keep: Option<Secret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let events = opened.1.clone();
        let work = cx.spawn_in(window, async move |this, cx| {
            let Ok(event) = events.recv().await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                match event {
                    Event::Connected(session) => this.connected(session, window, cx),
                    Event::Refused(problem) => {
                        this.link = Link::Off;
                        this.trouble = Some(Trouble::Refused(problem));
                    }
                    Event::Lost(problem) => {
                        this.link = Link::Off;
                        this.trouble = Some(Trouble::Lost(problem));
                    }
                    _ => {}
                }
                cx.notify();
            });
        });
        self.trouble = None;
        self.close_explorer();
        self.link = Link::Connecting {
            connection,
            opened: Some(opened),
            keep,
            password,
            _work: work,
        };
        cx.notify();
    }

    /// The active query takes the connection that signed in; the others open
    /// their own when they are shown.
    fn connected(&mut self, session: Session, window: &mut Window, cx: &mut Context<Self>) {
        let Link::Connecting {
            connection,
            opened: Some(opened),
            keep,
            password,
            _work,
        } = std::mem::replace(&mut self.link, Link::Off)
        else {
            return;
        };
        let focused = self.focus.contains_focused(window, cx);
        let own = session.clone();
        self.link = Link::On {
            connection: connection.clone(),
            session,
            password,
        };
        self.open_explorer(window, cx);
        self.select(&connection, cx);
        self.picking = false;
        // With it goes the password that was typed.
        self.connections.form = None;
        if let Some(secret) = keep {
            self.remember(&connection, secret, window, cx);
        }
        let active = self.query().id;
        self.attach(active, opened, window, cx);
        self.arrived(active, &own, cx);
        if focused {
            self.focus_content(window, cx);
        }
        self.look_for_left(window, cx);
    }

    pub(super) fn select(&mut self, connection: &Connection, cx: &mut Context<Self>) {
        // What only the app reads of it takes effect at once; the rest, when
        // it connects again. Sent to another server or login, all of it is
        // theirs.
        if let Link::On { connection: on, .. } = &mut self.link
            && (&on.id, &on.server, &on.auth)
                == (&connection.id, &connection.server, &connection.auth)
        {
            on.name.clone_from(&connection.name);
            on.production = connection.production;
            on.environment = connection.environment;
            on.color = connection.color;
            on.memory_project.clone_from(&connection.memory_project);
        }
        self.selected = Some(connection.id.clone());
        self.connection = Some(connection.clone());
        cx.emit(ViewEvent::Changed);
    }

    /// What disconnecting would stop or undo, in words.
    pub(super) fn at_stake(&self, cx: &App) -> Vec<&'static str> {
        let has = |which: fn(&Query) -> bool| self.queries.iter().any(which);
        let mut lines = Vec::new();
        if has(Query::is_running) {
            lines.push(t(
                "A script is running and will stop. What it already did outside a transaction stays.",
            ));
        }
        if has(|query| query.open_transaction) {
            lines.push(t(
                "The changes of an open transaction are undone. Run COMMIT first to keep them.",
            ));
        }
        if self.changes(cx) > 0 {
            lines.push(t(LOST_CHANGES));
        }
        if self.designs.iter().any(TableDesign::is_changed) {
            lines.push(t(LOST_DESIGN));
        }
        lines
    }

    /// Asks first when it would lose something.
    pub(super) fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.at_stake(cx);
        let this = cx.weak_entity();
        let then = move |window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.disconnect_now(window, cx));
        };
        if self.ask_to_leave_runs(Rc::new(then), window, cx) {
            return;
        }
        if lines.is_empty() {
            return self.disconnect_now(window, cx);
        }
        self.show_changes(cx);
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t("Disconnect from the server?"))
                .description(lines.join(" "))
                .ok_text(t("Disconnect anyway"))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.disconnect_now(window, cx));
                    true
                })
        });
    }

    fn disconnect_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.link = Link::Off;
        self.close_explorer();
        self.keep_stopped(None, window, cx);
        self.search.clear();
        self.diagrams.clear();
        self.designs.clear();
        self.anonymizers.clear();
        self.properties.clear();
        self.activity = None;
        self.shown_page = None;
        for query in &mut self.queries {
            query.disconnect();
            query.results.stop_editing(cx);
        }
        self.pick(cx);
        self.focus_content(window, cx);
        cx.emit(ViewEvent::Changed);
    }

    /// Show the saved connections, as they are on disk now.
    pub(super) fn pick(&mut self, cx: &mut Context<Self>) {
        self.connections.reload();
        self.picking = true;
        self.library.close();
        cx.notify();
    }

    /// Whether leaving the connections shows something.
    pub(super) fn has_script(&self, cx: &App) -> bool {
        self.queries.iter().any(|query| !query.is_empty(cx))
    }

    pub(super) fn cancel_link(&mut self, cx: &mut Context<Self>) {
        self.link = Link::Off;
        cx.notify();
    }
}

/// Why a connection failed or ended, in plain words, over the server's or the
/// driver's own.
pub(super) fn trouble_card(trouble: &Trouble) -> Div {
    let (text, problem) = match trouble {
        Trouble::Refused(problem) => (refused(problem.kind), problem),
        Trouble::Lost(problem) => (lost(problem.kind), problem),
    };
    ui::card()
        .flex_none()
        .p_3()
        .gap_2()
        .border_color(ui::danger().opacity(0.35))
        .child(
            h_flex()
                .items_start()
                .gap_2()
                .child(
                    Icon::new(IconName::CircleAlert)
                        .small()
                        .text_color(ui::danger()),
                )
                .child(div().flex_1().min_w_0().text_sm().child(t(text))),
        )
        .child(
            ui::well_box()
                .px_3()
                .py_2()
                .text_color(ui::muted())
                .child(problem.detail.clone()),
        )
}

/// The sign-in of a connection, as its row shows it.
pub(super) fn sign_in(auth: &Auth) -> &str {
    match auth {
        Auth::Sql { user } => user,
        Auth::Windows => t("Windows / Active Directory"),
    }
}

pub(super) fn connecting_line(server: &str) -> Div {
    h_flex()
        .min_w_0()
        .gap_2()
        .text_sm()
        .text_color(ui::muted())
        .child(Spinner::new().small())
        .child(
            div()
                .truncate()
                .child(t("Connecting to {server}…").replace("{server}", server)),
        )
}

/// A surface of the screen, as a pane of a workspace.
pub(super) fn panel() -> Div {
    div()
        .min_w_0()
        .min_h_0()
        .rounded_xl()
        .bg(ui::panel())
        .overflow_hidden()
}

/// Why connecting failed.
fn refused(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::Login => {
            "The server refused the sign-in. Check the user, the password and the database."
        }
        ProblemKind::Certificate => {
            "This computer can't verify the server's certificate. If you know the server, edit the connection and turn on “Trust the server certificate”."
        }
        ProblemKind::Unreachable => {
            "The server can't be reached. Check its name and port, that it accepts remote TCP/IP connections and that no firewall blocks them."
        }
        ProblemKind::Kerberos if cfg!(windows) => {
            "Windows couldn't sign you in to this server. Check that your account can use it."
        }
        ProblemKind::Kerberos => {
            "There is no valid Kerberos ticket for this server. Get one with “kinit user@DOMAIN” in a terminal and connect again."
        }
        ProblemKind::Timeout => "The server took too long to answer.",
        ProblemKind::SilentLoop | ProblemKind::Other => "The connection failed.",
    }
}

/// Why a working connection ended.
fn lost(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::SilentLoop => {
            "The connection closed: the driver stops a script after 10,000 statements in a row that answer nothing, like a loop of assignments. Changes made outside a transaction stay."
        }
        _ => {
            "The connection was lost. Changes made outside a transaction stay; an open transaction was undone."
        }
    }
}

impl Focusable for DatabaseView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DatabaseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.explorer.sync_language(window, cx);
        self.databases.sync_language(window, cx);
        self.library.sync_language(window, cx);
        self.search.sync_language(window, cx);
        self.sync_functions(window, cx);
        self.sync_activity(window, cx);
        self.draw_diagrams(window, cx);
        self.prepare_plan(window, cx);
        self.prepare_chart(window, cx);
        if let Some(filter) = self.query_mut().results.filter() {
            filter.sync_language(window, cx);
        }
        let page = if self.picking {
            panel()
                .size_full()
                .child(self.render_connections(window, cx))
        } else {
            self.beside_explorer(self.render_query(window, cx), cx)
        };
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::run_script))
            .on_action(cx.listener(|this, _: &EstimatePlan, window, cx| {
                this.start_script(Some(Plans::Estimated), window, cx);
            }))
            .on_action(cx.listener(|this, _: &RunWithPlan, window, cx| {
                this.start_script(Some(Plans::Actual), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleResults, window, cx| {
                this.toggle_results(window, cx);
            }))
            .on_action(cx.listener(Self::save_script))
            .relative()
            .size_full()
            .min_h_0()
            .child(self.measure(cx))
            .child(page)
            .children(self.render_functions(window, cx))
            .children(self.render_filling(window, cx))
    }
}

/// A notice about the screen, kept out of its content.
pub(super) fn warn(text: String, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::warning(text), cx);
}
