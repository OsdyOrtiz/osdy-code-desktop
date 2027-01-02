//! The screen in a headless window, with a driver that records what it is asked
//! and whose events the test plays.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use async_channel::Sender;
use gentle_core::sql::batches::Batch;
use gentle_core::sql::connection::{Auth, Connection, Encryption};
use gentle_core::sql::results::ResultSet;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, Entity, Focusable as _, Modifiers, MouseButton, ScrollDelta, ScrollEvent,
    Task, TestAppContext, VisualTestContext, Window, point, px, size,
};

use super::driver::{Driver, Event, Finished, Message, Problem, ProblemKind, Sent, Session};
use super::library;
use super::query::{QueryLink, Run};
use super::results::{Entry, Tab, preview};
use super::screen::DatabaseScreen;
use super::script::{Encoding, decode, encode};
use super::store;
use super::view::{DatabaseView, Link, RunScript, SaveScript, Trouble};
use crate::features::workspaces::{SavedDatabase, SavedQuery, SavedServer};
use crate::shared::banner::{BannerConfig, intro::Intro};
use crate::shared::sql_colors;

/// A temporary folder, removed when dropped.
pub(super) struct Temp(PathBuf);

impl Temp {
    pub(super) fn new() -> Self {
        let name = format!("osdy-database-pane-{:x}", getrandom::u64().unwrap());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(super) fn connections(&self) -> PathBuf {
        self.0.join("database-connections.json")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn connection(production: bool) -> Connection {
    Connection {
        id: "1".into(),
        name: "Ventas".into(),
        server: "db.example.com".into(),
        auth: Auth::Sql { user: "sa".into() },
        database: String::new(),
        encryption: Encryption::Mandatory,
        trust_certificate: false,
        production,
        environment: None,
        color: None,
        memory_project: None,
    }
}

/// Connecting reaches a server that never answers, unless the test plays one
/// (`view.dial`).
pub(super) fn open<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
) -> (Entity<DatabaseView>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::bind_keys(cx);
        cx.set_reduce_motion(true);
    });
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let file = Ok(temp.connections());
        let pane = cx.new(|cx| {
            let mut view = DatabaseView::with_store(temp.0.clone(), file, window, cx);
            let silent = RefCell::new(Vec::new());
            view.dial = Rc::new(move |_, _| {
                let (driver, sent) = Driver::recorded();
                let (events, received) = async_channel::unbounded();
                silent.borrow_mut().push((sent, events));
                (driver, received)
            });
            view
        });
        pane.focus_handle(cx).focus(window, cx);
        view = Some(pane.clone());
        gpui_kit::base::Root::new(pane, window, cx)
    });
    cx.run_until_parked();
    (view.unwrap(), cx)
}

/// A pane connected to a server the test plays.
pub(super) struct Server {
    pub(super) sent: Sent,
    pub(super) events: Sender<Event>,
}

impl Server {
    pub(super) fn connect(
        view: &Entity<DatabaseView>,
        cx: &mut VisualTestContext,
        production: bool,
    ) -> Self {
        let (driver, sent) = Driver::recorded();
        let (events, received) = async_channel::unbounded();
        view.update_in(cx, |view, window, cx| {
            view.follow(
                connection(production),
                String::new(),
                (driver, received),
                None,
                window,
                cx,
            );
        });
        let this = Self { sent, events };
        this.answer(cx, [Event::Connected(session())]);
        this
    }

    pub(super) fn answer(
        &self,
        cx: &mut VisualTestContext,
        events: impl IntoIterator<Item = Event>,
    ) {
        for event in events {
            self.events.try_send(event).unwrap();
        }
        cx.run_until_parked();
    }

    /// The text of the next script sent, batch by batch.
    pub(super) fn ran(&mut self) -> Option<Vec<String>> {
        let batches = self.sent.run()?;
        Some(batches.into_iter().map(|batch: Batch| batch.sql).collect())
    }
}

pub(super) fn finished(failed: bool) -> Event {
    Event::Finished(Finished {
        elapsed: Duration::from_millis(20),
        cancelled: false,
        failed,
        lost: false,
        open_transaction: false,
        database: "ventas".into(),
    })
}

/// A run that ended with a transaction open.
pub(super) fn left_open() -> Event {
    let Event::Finished(finished) = finished(false) else {
        unreachable!()
    };
    Event::Finished(Finished {
        open_transaction: true,
        ..finished
    })
}

pub(super) fn error(line: usize) -> Message {
    Message {
        text: "Invalid object name 'a'.".into(),
        number: 208,
        severity: 16,
        state: 1,
        procedure: None,
        line: Some(line),
        error: true,
    }
}

pub(super) fn set(rows: &[&str]) -> ResultSet {
    let mut set = ResultSet::new(vec!["name".into()]);
    for row in rows {
        set.push(vec![Some((*row).into())]);
    }
    set
}

/// The color of `word`, in `text`, when the editor was last drawn.
pub(super) fn painted(cx: &mut VisualTestContext, text: &str, word: &str) -> Option<u32> {
    sql_colors::take_painted();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let at = text.find(word).unwrap();
    let runs = sql_colors::take_painted();
    let (_, style) = runs.into_iter().find(|(range, _)| range.contains(&at))?;
    let color = style.color?.to_rgb();
    let byte = |channel: f32| (channel * 255.).round() as u32;
    Some(byte(color.r) << 16 | byte(color.g) << 8 | byte(color.b))
}

/// A screen for the workspace's tests, its connections in `dir`. Connecting
/// reaches a server that never answers.
pub(crate) fn screen(
    dir: &std::path::Path,
    saved: &SavedDatabase,
    window: &mut Window,
    cx: &mut App,
) -> Entity<DatabaseScreen> {
    let file = Ok(dir.join("database-connections.json"));
    let dial = Rc::new(|_, _| (Driver::recorded().0, async_channel::unbounded().1));
    cx.new(|cx| DatabaseScreen::with_store(dir.into(), file, dial, saved, window, cx))
}

/// Leave the shown query connected and running a script, or with a
/// transaction open, without a server.
pub(crate) fn put_to_work(
    screen: &Entity<DatabaseScreen>,
    running: bool,
    transaction: bool,
    cx: &mut App,
) {
    let view = screen.read(cx).view();
    view.update(cx, |view, cx| {
        cx.notify();
        let run = running.then(|| Run {
            started: std::time::Instant::now(),
            sent: Some(library::Sent::default()),
            first: 0,
            stopping: false,
            plans: None,
        });
        view.picking = false;
        let query = view.query_mut();
        query.link = Some(QueryLink {
            driver: Driver::recorded().0,
            connected: true,
            session: Default::default(),
            on: None,
            _work: Task::ready(()),
        });
        (query.run, query.open_transaction) = (run, transaction);
    });
}

/// Leave `text` in the shown query, as typing it does.
pub(crate) fn type_in(
    screen: &Entity<DatabaseScreen>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let view = screen.read(cx).view();
    let editor = view.read(cx).query().script.editor.clone();
    editor.update(cx, |editor, cx| {
        editor.replace_all(text.to_owned(), window, cx)
    });
}

/// The connection of a screen's shown query, for the workspace's tests.
pub(crate) struct Played(Server);

/// Sign in and run a script, as the app does.
pub(crate) fn sign_in_and_run(
    screen: &Entity<DatabaseScreen>,
    window: &mut Window,
    cx: &mut App,
) -> Played {
    let (driver, sent) = Driver::recorded();
    let (events, received) = async_channel::unbounded();
    screen.read(cx).view().update(cx, |view, cx| {
        let opened = (driver, received);
        view.follow(connection(false), String::new(), opened, None, window, cx);
    });
    events.try_send(Event::Connected(session())).unwrap();
    Played(Server { sent, events })
}

impl Played {
    pub(crate) fn run(
        &mut self,
        screen: &Entity<DatabaseScreen>,
        window: &mut Window,
        cx: &mut App,
    ) {
        type_in(screen, "SELECT 1", window, cx);
        let view = screen.read(cx).view();
        view.update(cx, |view, cx| view.run_script(&RunScript, window, cx));
        assert!(self.0.ran().is_some());
    }

    pub(crate) fn answer(&self) {
        self.0
            .events
            .try_send(Event::Result(set(&["Ana"])))
            .unwrap();
    }

    pub(crate) fn finish(&self) {
        self.0.events.try_send(left_open()).unwrap();
    }

    /// Whether its connection is still open and nothing was stopped.
    pub(crate) fn is_untouched(&self) -> bool {
        !self.0.events.is_closed() && !self.0.sent.cancelled()
    }
}

/// Go to a server not signed in to yet, which hides the one shown.
pub(crate) fn hide_server(screen: &Entity<DatabaseScreen>, window: &mut Window, cx: &mut App) {
    screen.update(cx, |screen, cx| screen.edit(None, window, cx));
}

/// How many results the shown query has.
pub(crate) fn results(screen: &Entity<DatabaseScreen>, cx: &App) -> usize {
    screen.read(cx).view().read(cx).query().results.sets.len()
}

/// The scripts of the shown server's queries, by their tab.
pub(crate) fn scripts(screen: &Entity<DatabaseScreen>, cx: &App) -> Vec<String> {
    let view = screen.read(cx).view();
    let queries = view.read(cx).queries.iter();
    queries
        .map(|query| query.script.editor.read(cx).text().to_string())
        .collect()
}

pub(super) fn session() -> Session {
    Session {
        version: "16.0.4115.5 Developer Edition (64-bit)".into(),
        database: "master".into(),
        id: 51,
        login: "sa".into(),
        encrypted: true,
    }
}

/// Leave `text` in the editor, as typing it does.
pub(super) fn write(view: &Entity<DatabaseView>, cx: &mut VisualTestContext, text: &str) {
    view.update_in(cx, |view, window, cx| {
        let editor = view.query().script.editor.clone();
        editor.update(cx, |editor, cx| {
            editor.replace_all(text.to_owned(), window, cx)
        });
    });
    cx.run_until_parked();
}

pub(super) fn text(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> String {
    view.read_with(cx, |view, cx| {
        view.query().script.editor.read(cx).text().to_string()
    })
}

pub(super) fn run(view: &Entity<DatabaseView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, cx| {
        view.run_script(&RunScript, window, cx)
    });
    cx.run_until_parked();
}

pub(super) fn disconnect(view: &Entity<DatabaseView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, cx| view.disconnect(window, cx));
    cx.run_until_parked();
}

pub(super) fn asks(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector);
    let at = bounds.unwrap_or_else(|| panic!("{selector} is not drawn"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_dangerous_script_is_sent_only_when_confirmed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let mut server = Server::connect(&view, cx, false);
    write(&view, cx, "DELETE FROM clientes");

    for cancel in ["enter", "escape"] {
        run(&view, cx);
        assert!(asks(cx));
        cx.simulate_keystrokes(cancel);
        cx.run_until_parked();
        assert!(!asks(cx), "{cancel} closes the question");
    }
    run(&view, cx);
    click(cx, "database-run-cancel");
    assert!(!asks(cx));
    assert_eq!(server.ran(), None);
    assert!(!view.read_with(cx, |view, _| view.is_running()));

    run(&view, cx);
    click(cx, "database-run-anyway");
    assert!(!asks(cx));
    assert_eq!(server.ran().unwrap(), ["DELETE FROM clientes"]);
    assert!(view.read_with(cx, |view, _| view.is_running()));
}

#[gpui_kit::test]
fn production_asks_before_a_write_but_not_before_reading(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let mut server = Server::connect(&view, cx, true);
    write(&view, cx, "INSERT a VALUES (1)");
    run(&view, cx);
    assert!(asks(cx));
    assert_eq!(server.ran(), None);
    // The danger button by the keyboard.
    cx.simulate_keystrokes("tab enter");
    cx.run_until_parked();
    assert_eq!(server.ran().unwrap(), ["INSERT a VALUES (1)"]);
    server.answer(cx, [finished(false)]);

    write(&view, cx, "SELECT 1");
    run(&view, cx);
    assert!(!asks(cx));
    assert_eq!(server.ran().unwrap(), ["SELECT 1"]);
    server.answer(cx, [finished(false)]);

    // Elsewhere an ordinary write doesn't ask.
    let mut other = Server::connect(&view, cx, false);
    write(&view, cx, "INSERT a VALUES (1)");
    run(&view, cx);
    assert!(!asks(cx) && other.ran().is_some());
}

#[gpui_kit::test]
fn a_selection_runs_alone_and_its_lines_are_the_editors(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let mut server = Server::connect(&view, cx, false);
    let script = "SELECT 1\nGO\nSELECT 2\nSELECT * FROM a\nGO\nSELECT 3";
    write(&view, cx, script);
    let from = script.find("SELECT 2").unwrap();
    view.update(cx, |view, cx| {
        let editor = view.query().script.editor.clone();
        let to = script.find("\nGO\nSELECT 3").unwrap();
        editor.update(cx, |editor, cx| editor.set_selected_range(from..to, cx));
    });
    // The shortcut wins over the editor's own meaning for it.
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    });
    cx.run_until_parked();
    assert_eq!(server.ran().unwrap(), ["SELECT 2\nSELECT * FROM a"]);
    assert_eq!(text(&view, cx), script);

    // Refused while one runs.
    run(&view, cx);
    assert_eq!(server.ran(), None);

    server.answer(cx, [Event::Message(error(1)), finished(true)]);
    view.read_with(cx, |view, _| {
        assert_eq!(view.query().results.tab, Tab::Messages);
        assert_eq!(view.query().results.messages, [Entry::Said(error(3))]);
    });
    click(cx, "database-message-0");
    let line = view.read_with(cx, |view, cx| {
        view.query().script.editor.read(cx).cursor_position().line
    });
    assert_eq!(line, 3);
}

#[gpui_kit::test]
fn a_runs_answers_fill_the_results_the_messages_and_the_right_tab(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let mut server = Server::connect(&view, cx, false);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    server.ran().unwrap();
    server.answer(
        cx,
        [
            Event::Result(set(&["Ana", "José\nLuis"])),
            Event::Affected(3),
            Event::Result(set(&[])),
        ],
    );
    view.read_with(cx, |view, cx| {
        assert!(view.is_running());
        assert_eq!(view.query().results.sets.len(), 2);
        assert_eq!(
            (view.query().results.shown, view.query().results.tab),
            (0, Tab::Results)
        );
        let grid = view.query().results.grid().unwrap().read(cx).delegate();
        // Column 0 is the row's number.
        assert_eq!(grid.value(1, 1), Some("José\nLuis"));
        assert_eq!(grid.value(1, 0), None);
    });
    server.answer(cx, [finished(false)]);
    view.read_with(cx, |view, _| {
        assert!(!view.is_running());
        assert_eq!(view.query().results.tab, Tab::Results);
        assert_eq!(view.query().results.messages, [Entry::Affected(3)]);
        assert_eq!(view.query().database.as_deref(), Some("ventas"));
    });

    // ⌘C copies the selected cell whole.
    view.update_in(cx, |view, window, cx| {
        let grid = view.query().results.grid().unwrap().clone();
        grid.update(cx, |grid, cx| {
            grid.set_selected_cell(1, 1, cx);
            grid.focus_handle(cx).focus(window, cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("José\nLuis"));

    // The menu acts on the cell under the pointer, without selecting it first.
    let cell = cx.debug_bounds("database-cell-0-1").unwrap().center();
    cx.simulate_mouse_down(cell, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(cell, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("Ana"));

    // Only a count: Messages; the last run's answers are gone.
    run(&view, cx);
    server.answer(cx, [Event::Affected(1), finished(false)]);
    view.read_with(cx, |view, _| {
        assert!(view.query().results.sets.is_empty() && view.query().results.grid().is_none());
        assert_eq!(view.query().results.tab, Tab::Messages);
    });
}

#[gpui_kit::test]
fn stop_cancels_and_a_lost_connection_keeps_the_script_and_waits(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let mut server = Server::connect(&view, cx, false);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    server.ran().unwrap();
    assert!(!server.sent.cancelled());
    view.update(cx, |view, cx| view.stop_script(cx));
    assert!(server.sent.cancelled());

    let lost = Problem {
        kind: ProblemKind::SilentLoop,
        detail: "Too many Done tokens".into(),
    };
    server.answer(
        cx,
        [
            Event::Result(set(&["Ana"])),
            finished(true),
            Event::Lost(lost),
        ],
    );
    assert_eq!(text(&view, cx), "SELECT 1");
    run(&view, cx);
    view.read_with(cx, |view, _| {
        assert!(view.query().link.is_none(), "it reconnected by itself");
        assert!(matches!(view.query().trouble, Some(Trouble::Lost(_))));
        assert!(!view.picking && !view.is_running());
        assert_eq!(view.query().results.sets.len(), 1);
    });
    assert!(cx.debug_bounds("database-reconnect").is_some());
}

#[gpui_kit::test]
fn a_transaction_left_open_is_shown_and_asks_before_disconnecting(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let mut server = Server::connect(&view, cx, false);
    let is_open = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let shown = cx.debug_bounds("database-open-transaction").is_some();
        let known = view.read_with(cx, |view, cx| view.work(cx).transactions > 0);
        assert_eq!(shown, known);
        known
    };
    let mut runs = |cx: &mut VisualTestContext, sql: &str, end: Event| {
        write(&view, cx, sql);
        run(&view, cx);
        assert_eq!(server.ran().unwrap(), [sql]);
        server.answer(cx, [end]);
    };
    assert!(!is_open(cx));
    runs(cx, "BEGIN TRAN", left_open());
    assert!(is_open(cx));
    assert!(!view.read_with(cx, |view, _| view.is_running()));

    disconnect(&view, cx);
    assert!(asks(cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(is_open(cx));

    runs(cx, "COMMIT", finished(false));
    assert!(!is_open(cx));
    runs(cx, "BEGIN TRAN", left_open());
    disconnect(&view, cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!is_open(cx));
    assert!(view.read_with(cx, |view, _| matches!(view.link, Link::Off)));

    // A lost connection undid it; without one, disconnecting doesn't ask.
    let mut server = Server::connect(&view, cx, false);
    run(&view, cx);
    server.ran().unwrap();
    server.answer(cx, [left_open()]);
    assert!(is_open(cx));
    let lost = Problem {
        kind: ProblemKind::Unreachable,
        detail: "reset by peer".into(),
    };
    server.answer(cx, [Event::Lost(lost)]);
    assert!(!is_open(cx));
    Server::connect(&view, cx, false);
    disconnect(&view, cx);
    assert!(!asks(cx));
}

#[gpui_kit::test]
fn a_transaction_ends_with_its_buttons_and_the_server_says_when(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let mut server = Server::connect(&view, cx, false);
    write(&view, cx, "BEGIN TRAN; BEGIN TRAN");
    run(&view, cx);
    server.ran().unwrap();
    server.answer(cx, [Event::Result(set(&["Ana"])), left_open()]);
    // One inside the other: the first Commit leaves the outer open.
    click(cx, "database-commit");
    assert!(!asks(cx));
    assert_eq!(server.ran().unwrap(), ["COMMIT TRANSACTION;"]);
    click(cx, "database-commit");
    click(cx, "database-rollback");
    assert!(!asks(cx) && server.ran().is_none(), "while it runs");
    server.answer(cx, [left_open()]);
    assert!(cx.debug_bounds("database-open-transaction").is_some());
    let kept =
        |cx: &VisualTestContext| view.read_with(cx, |view, _| view.query().results.sets.len());
    assert_eq!(kept(cx), 1, "the result went away");

    click(cx, "database-rollback");
    assert!(asks(cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!asks(cx) && server.ran().is_none());
    click(cx, "database-rollback");
    click(cx, "database-form-yes");
    assert_eq!(server.ran().unwrap(), ["ROLLBACK TRANSACTION;"]);
    server.answer(cx, [finished(false)]);
    assert!(cx.debug_bounds("database-open-transaction").is_none());
    assert!(cx.debug_bounds("database-commit").is_none());
    assert_eq!(kept(cx), 1);
    // The app's own aren't in the history.
    let history = temp.connections().with_file_name("database-history.json");
    let history = std::fs::read_to_string(history).unwrap();
    assert!(!history.contains("COMMIT") && !history.contains("ROLLBACK"));
}

#[gpui_kit::test]
fn committing_on_production_asks_and_a_yes_is_for_that_transaction(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let mut server = Server::connect(&view, cx, true);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    server.ran().unwrap();
    server.answer(cx, [left_open()]);
    click(cx, "database-commit");
    assert!(asks(cx) && server.ran().is_none());
    // Its connection goes with the question open.
    let gone = Problem {
        kind: ProblemKind::Unreachable,
        detail: "reset by peer".into(),
    };
    server.answer(cx, [Event::Lost(gone)]);
    click(cx, "database-form-yes");
    assert!(server.ran().is_none());
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
}

#[gpui_kit::test]
fn a_refusal_is_shown_and_never_retried(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let (driver, _sent) = Driver::recorded();
    let (events, received) = async_channel::unbounded();
    view.update_in(cx, |view, window, cx| {
        view.follow(
            connection(false),
            String::new(),
            (driver, received),
            None,
            window,
            cx,
        );
    });
    let problem = Problem {
        kind: ProblemKind::Certificate,
        detail: "self-signed".into(),
    };
    events.try_send(Event::Refused(problem)).unwrap();
    drop(events);
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(matches!(view.link, Link::Off));
        assert!(matches!(view.trouble, Some(Trouble::Refused(_))));
        assert!(view.picking);
    });
}

#[gpui_kit::test]
fn the_form_points_at_what_is_missing_and_saves_no_password(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    view.update_in(cx, |view, window, cx| {
        view.edit_connection(None, window, cx)
    });
    let fill = |cx: &mut VisualTestContext, server: &'static str, password: &'static str| {
        view.update_in(cx, |view, window, cx| {
            let form = view.connections.form.as_ref().unwrap();
            let fields = [
                (form.server.clone(), server),
                (form.user.clone(), "sa"),
                (form.password.clone(), password),
            ];
            for (field, text) in fields {
                field.update(cx, |field, cx| field.set_value(text, window, cx));
            }
        });
    };
    let wrong = |cx: &VisualTestContext| {
        view.read_with(cx, |view, _| {
            let form = view.connections.form.as_ref().unwrap();
            form.wrong.as_ref().map(|(field, _)| *field)
        })
    };
    use super::connections::Field;
    view.update_in(cx, |view, window, cx| view.submit(true, window, cx));
    assert_eq!(wrong(cx), Some(Field::Server));
    fill(cx, "db:1433", "");
    view.update_in(cx, |view, window, cx| view.submit(true, window, cx));
    assert_eq!(wrong(cx), Some(Field::Password));
    assert!(view.read_with(cx, |view, _| matches!(view.link, Link::Off)));

    fill(cx, "db:1433", "s3cret-word");
    cx.run_until_parked();
    view.update_in(cx, |view, window, cx| view.submit(false, window, cx));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.connections.form.is_none()));
    let saved = std::fs::read_to_string(temp.connections()).unwrap();
    assert!(saved.contains("db,1433") && !saved.contains("s3cret-word"));

    // The password isn't in the (test) credential store: it is asked for.
    let connection = view.read_with(cx, |view, _| view.connections.list[0].clone());
    view.update_in(cx, |view, window, cx| {
        view.connect_saved(connection, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(wrong(cx), Some(Field::Password));

    // Once connected, nothing keeps the password that was typed.
    fill(cx, "db:1433", "s3cret-word");
    Server::connect(&view, cx, false);
    assert!(view.read_with(cx, |view, _| view.connections.form.is_none()));
}

#[gpui_kit::test]
fn saving_keeps_what_another_window_saved_and_never_a_damaged_file(cx: &mut TestAppContext) {
    use super::connections::Secret;

    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let other = Connection {
        id: "2".into(),
        ..connection(false)
    };
    store::update(&temp.connections(), |list| list.push(other.clone())).unwrap();
    let remember = |cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, cx| {
            view.remember(&connection(true), Secret::Keep, window, cx)
        })
    };
    assert!(remember(cx));
    let saved = store::load(&temp.connections()).unwrap();
    assert_eq!(saved, [other, connection(true)]);

    std::fs::write(temp.connections(), "[{\"id\":").unwrap();
    assert!(!remember(cx));
    let kept = std::fs::read_to_string(temp.connections()).unwrap();
    assert_eq!(kept, "[{\"id\":");
    assert!(view.read_with(cx, |view, _| view.connections.broken.is_some()));
}

/// The opening over the connections, by its name.
fn intro(cx: &mut VisualTestContext) -> Option<&'static str> {
    let drawn = |name: &&'static str| cx.debug_bounds(name).is_some();
    let mut names = [
        "database-intro-query",
        "database-intro-cylinder",
        "database-intro-join",
    ]
    .into_iter();
    names.find(drawn)
}

/// The whole opening, whatever the user's `banner.json` says.
fn with_banner(view: &Entity<DatabaseView>, cx: &mut VisualTestContext) {
    view.update(cx, |view, cx| {
        view.banner = BannerConfig::default();
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_openings_take_turns_each_time_the_list_opens(cx: &mut TestAppContext) {
    let temp = Temp::new();
    store::update(&temp.connections(), |list| list.push(connection(false))).unwrap();
    store::keep_intro(&temp.connections(), "query").unwrap();
    let (view, cx) = open(cx, &temp);
    with_banner(&view, cx);
    assert_eq!(intro(cx), Some("database-intro-cylinder"));

    // Drawing again, another size and the form are the same showing.
    cx.simulate_resize(size(px(500.), px(900.)));
    cx.run_until_parked();
    assert_eq!(intro(cx), Some("database-intro-cylinder"));
    view.update_in(cx, |view, window, cx| {
        view.edit_connection(Some(&connection(false)), window, cx);
    });
    cx.run_until_parked();
    assert_eq!(intro(cx), None, "the form takes the room");
    view.update(cx, |view, cx| {
        view.connections.form = None;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(intro(cx), Some("database-intro-cylinder"));

    for next in ["database-intro-join", "database-intro-query"] {
        let _server = Server::connect(&view, cx, false);
        assert_eq!(intro(cx), None);
        view.update_in(cx, |view, window, cx| view.disconnect(window, cx));
        cx.run_until_parked();
        assert_eq!(intro(cx), Some(next));
    }
    let list = store::load(&temp.connections()).unwrap();
    assert_eq!(list, [connection(false)]);
    assert_eq!(
        store::last_intro(&temp.connections()).as_deref(),
        Some("query")
    );
}

#[gpui_kit::test]
fn the_opening_goes_on_in_the_view_of_the_connection_edited(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let other = Connection {
        id: "2".into(),
        ..connection(false)
    };
    store::update(&temp.connections(), |list| {
        list.extend([connection(false), other.clone()]);
    })
    .unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let mut made = None;
    let saved = SavedDatabase {
        servers: vec![SavedServer {
            connection: "1".into(),
            ..SavedServer::default()
        }],
        ..SavedDatabase::default()
    };
    let (_, cx) = cx.add_window_view(|window, cx| {
        let screen = screen(&temp.0, &saved, window, cx);
        made = Some(screen.clone());
        gpui_kit::base::Root::new(screen, window, cx)
    });
    let screen = made.unwrap();
    let shown = |cx: &mut VisualTestContext| screen.read_with(cx, |screen, _| screen.view());
    let first = shown(cx);
    with_banner(&first, cx);
    assert_eq!(intro(cx), Some("database-intro-query"));
    screen.update_in(cx, |screen, window, cx| {
        screen.edit(Some(other), window, cx);
    });
    let second = shown(cx);
    assert!(first != second);
    second.update(cx, |view, _| view.connections.form = None);
    with_banner(&second, cx);
    assert_eq!(intro(cx), Some("database-intro-query"));
}

#[gpui_kit::test]
fn the_opening_leaves_the_list_in_reach_and_goes_with_the_banner(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    with_banner(&view, cx);
    let bounds = cx.debug_bounds("database-intro-query").unwrap();
    let width = view.read_with(cx, |view, _| view.width);
    assert!((f32::from(bounds.size.width) - width).abs() <= 1.);
    let height = Intro::Query.size(BannerConfig::default(), width).1 + 96.;
    assert!((f32::from(bounds.size.height) - height).abs() <= 1.);
    let new = |cx: &mut VisualTestContext| cx.debug_bounds("database-new").unwrap().top();
    assert!(new(cx) > bounds.bottom());

    let before = std::fs::read_to_string(temp.connections()).unwrap();
    view.update(cx, |view, cx| {
        view.banner = BannerConfig {
            show_rose: false,
            show_text_logo: false,
        };
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(intro(cx), None);
    assert!(new(cx) < px(40.), "the list is at the top, as without it");
    let after = std::fs::read_to_string(temp.connections()).unwrap();
    assert_eq!(after, before);
}

#[gpui_kit::test]
fn the_opening_asks_for_frames_only_while_it_moves_in_sight(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    with_banner(&view, cx);
    let frames = |cx: &mut VisualTestContext| {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx))
    };
    assert_eq!(frames(cx), 0, "reduced motion");
    cx.update(|_, cx| cx.set_reduce_motion(false));
    assert!(frames(cx) > 0);
    view.update_in(cx, |view, window, cx| {
        view.edit_connection(None, window, cx);
    });
    frames(cx);
    assert_eq!(frames(cx), 0, "the form is in its place");
    view.update(cx, |view, _| view.connections.form = None);
    assert!(frames(cx) > 0);

    // The wheel over it scrolls the list, and it with the list.
    cx.simulate_resize(size(px(800.), px(150.)));
    cx.run_until_parked();
    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(75.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-1000.))),
        ..Default::default()
    });
    frames(cx);
    assert!(cx.debug_bounds("database-new").unwrap().top() < px(150.));
    assert_eq!(frames(cx), 0, "out of sight");
}

#[gpui_kit::test]
fn what_is_saved_of_a_server_comes_back_without_text_or_connection(cx: &mut TestAppContext) {
    let temp = Temp::new();
    store::update(&temp.connections(), |list| list.push(connection(false))).unwrap();
    let file = temp.0.join("informe.sql");
    std::fs::write(&file, "SELECT 1").unwrap();
    let (view, cx) = open(cx, &temp);
    let saved = SavedServer {
        connection: "1".into(),
        queries: vec![SavedQuery {
            file: Some(file.clone()),
            database: Some("ventas".into()),
        }],
        active: 0,
    };
    view.update_in(cx, |view, window, cx| view.restore(&saved, window, cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "SELECT 1");
    view.read_with(cx, |view, _| {
        assert!(matches!(view.link, Link::Off), "it connected by itself");
        assert_eq!(view.connection.as_ref().unwrap().id, "1");
        assert_eq!(view.query().name(), "informe.sql");
        assert!(!view.query().script.unsaved);
    });

    write(&view, cx, "CREATE LOGIN a WITH PASSWORD = 's3cret-word'");
    view.read_with(cx, |view, _| {
        assert!(view.query().script.unsaved);
        assert_eq!(view.snapshot().as_ref(), Some(&saved));
        let json = serde_json::to_string(&view.snapshot()).unwrap();
        assert!(!json.contains("s3cret-word"));
    });
    // Emptied, it still differs from its file.
    for blank in [" \n", ""] {
        write(&view, cx, blank);
        assert!(view.read_with(cx, |view, _| view.query().script.unsaved));
    }
    write(&view, cx, "SELECT 1");
    assert!(!view.read_with(cx, |view, _| view.query().script.unsaved));
}

#[gpui_kit::test]
fn a_file_is_saved_in_its_encoding_and_opening_asks_before_discarding(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let file = temp.0.join("ssms.sql");
    std::fs::write(&file, encode("SELECT N'ñ'\r\n", Encoding::Utf16Le)).unwrap();
    let load = |cx: &mut VisualTestContext, file: &PathBuf| {
        let file = file.clone();
        view.update_in(cx, |view, window, cx| view.load_script(0, file, window, cx));
        cx.run_until_parked();
    };
    load(cx, &file);
    assert_eq!(text(&view, cx), "SELECT N'ñ'\r\n");
    write(&view, cx, "SELECT N'á'\r\n");
    view.update_in(cx, |view, window, cx| {
        view.save_script(&SaveScript, window, cx)
    });
    cx.run_until_parked();
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(bytes, encode("SELECT N'á'\r\n", Encoding::Utf16Le));
    assert!(!view.read_with(cx, |view, _| view.query().script.unsaved));

    write(&view, cx, "SELECT 2");
    load(cx, &file);
    assert!(asks(cx));
    assert_eq!(text(&view, cx), "SELECT 2");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "SELECT 2");

    // One that isn't there leaves the script as it was.
    load(cx, &temp.0.join("gone.sql"));
    assert_eq!(text(&view, cx), "SELECT 2");
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
}

#[gpui_kit::test]
fn a_new_script_is_saved_where_the_person_picks(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    write(&view, cx, " \n");
    assert!(!view.read_with(cx, |view, _| view.query().script.unsaved));
    write(&view, cx, "SELECT 'ñ'");
    assert!(view.read_with(cx, |view, _| view.query().script.unsaved));
    view.update_in(cx, |view, window, cx| {
        view.save_script(&SaveScript, window, cx)
    });
    let file = temp.0.join("nuevo.sql");
    cx.simulate_new_path_selection(|_| Some(file.clone()));
    cx.run_until_parked();
    assert_eq!(std::fs::read(&file).unwrap(), "SELECT 'ñ'".as_bytes());
    view.read_with(cx, |view, _| {
        assert!(!view.query().script.unsaved);
        assert_eq!(view.query().script.file.as_ref(), Some(&file));
    });
}

#[gpui_kit::test]
fn an_inserted_script_never_replaces_what_was_typed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let mut server = Server::connect(&view, cx, false);
    let insert = |cx: &mut VisualTestContext, sql: &str| {
        let sql = sql.to_owned();
        view.update_in(cx, |view, window, cx| view.insert_script(sql, window, cx));
        cx.run_until_parked();
    };
    insert(cx, "SELECT 1");
    assert_eq!(text(&view, cx), "SELECT 1");
    insert(cx, "CREATE VIEW v AS SELECT 1 a");
    assert_eq!(
        text(&view, cx),
        "SELECT 1\nGO\n\nCREATE VIEW v AS SELECT 1 a"
    );
    assert_eq!(server.ran(), None);
    // Run takes only what was inserted.
    run(&view, cx);
    assert_eq!(server.ran().unwrap(), ["CREATE VIEW v AS SELECT 1 a"]);
}

#[test]
fn every_encoding_ssms_writes_round_trips() {
    for encoding in [
        Encoding::Utf8,
        Encoding::Utf8Marked,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
    ] {
        let text = "SELECT N'ñ 😀'\r\n";
        let bytes = encode(text, encoding);
        assert_eq!(decode(&bytes), Some((text.to_owned(), encoding)));
    }
    assert_eq!(encode("a", Encoding::Utf16Le), b"\xFF\xFEa\0");
    // Windows-1252, UTF-16 without its mark, and half a character.
    for bytes in [&b"SELECT '\xF1'"[..], b"a\0b\0", b"\xFF\xFEa"] {
        assert_eq!(decode(bytes), None);
    }
}

#[test]
fn a_cell_draws_one_short_line_of_any_value() {
    assert_eq!(preview("a\r\nb\tc"), "a  b c");
    let long = preview(&"ñ".repeat(100_000));
    assert_eq!(long.chars().count(), 301);
    assert!(long.ends_with('…'));
}

#[gpui::test]
fn the_chosen_colors_reach_a_script_already_open(cx: &mut TestAppContext) {
    use gentle_core::sql::colors::{Set, SqlColors};
    use gentle_core::sql::highlight::Part;
    use gpui_kit::component::ActiveTheme as _;

    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let _server = Server::connect(&view, cx, false);
    cx.update(|_, cx| sql_colors::read_from(None, cx));
    let text = "DECLARE @a int = ISNULL([b], 1)";
    view.update_in(cx, |view, window, cx| {
        let editor = view.query().script.editor.clone();
        editor.update(cx, |editor, cx| editor.replace_all(text, window, cx));
    });
    let light = crate::shared::themes::palette(|p| p.light);
    let kit = cx.update(|_, cx| cx.theme().highlight_theme.clone());
    // The kit's own for a keyword, on a word its grammar missed.
    let before = painted(cx, text, "DECLARE").unwrap();
    assert!([0x0433ff, 0x87b1f6].contains(&before), "{before:06x}");

    let colors = SqlColors::default().choose(Set::HighContrast);
    cx.update(|_, cx| sql_colors::choose(colors, cx));
    for (word, part) in [
        ("DECLARE", Part::Keyword),
        ("@a", Part::Name),
        ("ISNULL", Part::Function),
        ("[b]", Part::Name),
        ("1", Part::Number),
    ] {
        assert_eq!(painted(cx, text, word), colors.color(part, light), "{word}");
    }

    let colors = colors.pick(Part::Keyword, light, 0x123456);
    cx.update(|_, cx| sql_colors::choose(colors, cx));
    assert_eq!(painted(cx, text, "DECLARE"), Some(0x123456));

    // And typing goes on with them.
    view.update_in(cx, |view, window, cx| {
        let editor = view.query().script.editor.clone();
        editor.update(cx, |editor, cx| editor.replace_all("EXEC p", window, cx));
    });
    assert_eq!(painted(cx, "EXEC p", "EXEC"), Some(0x123456));

    // Everything else paints with the kit's, which didn't change.
    cx.update(|_, cx| assert!(std::sync::Arc::ptr_eq(&kit, &cx.theme().highlight_theme)));
}

/// An editor of another screen: the files', say.
#[gpui::test]
fn the_sql_of_other_screens_does_not_follow_the_chosen_colors(cx: &mut TestAppContext) {
    use gpui_kit::component::input::{Editor, EditorState};
    use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, div};

    struct Other(Entity<EditorState>);
    impl Render for Other {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(Editor::new(&self.0).size_full())
        }
    }
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("sql")
                .default_value("SELECT 1")
        });
        let other = cx.new(|_| Other(editor));
        gpui_kit::base::Root::new(other, window, cx)
    });
    assert_eq!(painted(cx, "SELECT 1", "SELECT"), None);
}
