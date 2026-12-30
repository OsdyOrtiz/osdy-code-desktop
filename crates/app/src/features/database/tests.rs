//! The pane in a headless window, with a driver that records what it is asked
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
    App, AppContext as _, Entity, Focusable as _, Modifiers, MouseButton, Task, TestAppContext,
    VisualTestContext, Window,
};

use super::driver::{Driver, Event, Finished, Message, Problem, ProblemKind, Sent, Session};
use super::results::{Entry, Tab, preview};
use super::script::{Encoding, decode, encode};
use super::view::{Link, Run, RunScript, SaveScript, Trouble};
use super::{DatabaseView, store};
use crate::shared::pane::PaneItem;

/// A temporary folder, removed when dropped.
pub(super) struct Temp(PathBuf);

impl Temp {
    pub(super) fn new() -> Self {
        let name = format!("osdy-database-pane-{:x}", getrandom::u64().unwrap());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn connections(&self) -> PathBuf {
        self.0.join("database-connections.json")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn connection(production: bool) -> Connection {
    Connection {
        id: "1".into(),
        name: "Ventas".into(),
        server: "db.example.com".into(),
        auth: Auth::Sql { user: "sa".into() },
        database: String::new(),
        encryption: Encryption::Mandatory,
        trust_certificate: false,
        production,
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
fn left_open() -> Event {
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

fn set(rows: &[&str]) -> ResultSet {
    let mut set = ResultSet::new(vec!["name".into()]);
    for row in rows {
        set.push(vec![Some((*row).into())]);
    }
    set
}

/// A pane for the workspace's tests, its connections in `dir`.
pub(crate) fn pane(dir: PathBuf, window: &mut Window, cx: &mut App) -> PaneItem {
    let file = Ok(dir.join("database-connections.json"));
    DatabaseView::pane_with_store(dir, file, window, cx)
}

/// Leave `view` connected and running a script, without a server.
pub(crate) fn start_running(view: &mut DatabaseView) {
    leave_transaction_open(view);
    if let Link::On {
        open_transaction, ..
    } = &mut view.link
    {
        *open_transaction = false;
    }
    view.run = Some(Run {
        started: std::time::Instant::now(),
        first: 0,
        stopping: false,
    });
}

/// Leave `view` connected with a transaction open, without a server.
pub(crate) fn leave_transaction_open(view: &mut DatabaseView) {
    let (driver, _) = Driver::recorded();
    view.link = Link::On {
        connection: connection(false),
        driver,
        session: session(),
        open_transaction: true,
        password: String::new(),
        _work: Task::ready(()),
    };
    view.connection = Some(connection(false));
    view.run = None;
}

pub(super) fn session() -> Session {
    Session {
        version: "16.0".into(),
        database: "master".into(),
        id: 51,
        login: "sa".into(),
    }
}

/// Leave `text` in the editor, as typing it does.
pub(super) fn write(view: &Entity<DatabaseView>, cx: &mut VisualTestContext, text: &str) {
    view.update_in(cx, |view, window, cx| {
        let editor = view.script.editor.clone();
        editor.update(cx, |editor, cx| {
            editor.replace_all(text.to_owned(), window, cx)
        });
    });
    cx.run_until_parked();
}

pub(super) fn text(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> String {
    view.read_with(cx, |view, cx| {
        view.script.editor.read(cx).text().to_string()
    })
}

pub(super) fn run(view: &Entity<DatabaseView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, cx| {
        view.run_script(&RunScript, window, cx)
    });
    cx.run_until_parked();
}

fn asks(cx: &mut VisualTestContext) -> bool {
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
        let editor = view.script.editor.clone();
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
        assert_eq!(view.results.tab, Tab::Messages);
        assert_eq!(view.results.messages, [Entry::Said(error(3))]);
    });
    click(cx, "database-message-0");
    let line = view.read_with(cx, |view, cx| {
        view.script.editor.read(cx).cursor_position().line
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
        assert_eq!(view.results.sets.len(), 2);
        assert_eq!((view.results.shown, view.results.tab), (0, Tab::Results));
        let grid = view.results.grid.as_ref().unwrap().read(cx).delegate();
        // Column 0 is the row's number.
        assert_eq!(grid.value(1, 1), Some("José\nLuis"));
        assert_eq!(grid.value(1, 0), None);
    });
    server.answer(cx, [finished(false)]);
    view.read_with(cx, |view, _| {
        assert!(!view.is_running());
        assert_eq!(view.results.tab, Tab::Results);
        assert_eq!(view.results.messages, [Entry::Affected(3)]);
        assert_eq!(view.link.session().unwrap().database, "ventas");
    });

    // ⌘C copies the selected cell whole.
    view.update_in(cx, |view, window, cx| {
        let grid = view.results.grid.clone().unwrap();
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
        assert!(view.results.sets.is_empty() && view.results.grid.is_none());
        assert_eq!(view.results.tab, Tab::Messages);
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
        assert!(matches!(view.link, Link::Off), "it reconnected by itself");
        assert!(matches!(view.trouble, Some(Trouble::Lost(_))));
        assert!(!view.picking && !view.is_running());
        assert_eq!(view.results.sets.len(), 1);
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
        let known = view.read_with(cx, |view, _| view.has_open_transaction());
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

    click(cx, "database-disconnect");
    assert!(asks(cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(is_open(cx));

    runs(cx, "COMMIT", finished(false));
    assert!(!is_open(cx));
    runs(cx, "BEGIN TRAN", left_open());
    click(cx, "database-disconnect");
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
    click(cx, "database-disconnect");
    assert!(!asks(cx));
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
fn saving_keeps_what_another_pane_saved_and_never_a_damaged_file(cx: &mut TestAppContext) {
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

#[gpui_kit::test]
fn what_is_saved_with_the_pane_comes_back_without_text_or_connection(cx: &mut TestAppContext) {
    let temp = Temp::new();
    store::update(&temp.connections(), |list| list.push(connection(false))).unwrap();
    let file = temp.0.join("informe.sql");
    std::fs::write(&file, "SELECT 1").unwrap();
    let (view, cx) = open(cx, &temp);
    let saved = crate::features::workspaces::SavedDatabase {
        connection: Some("1".into()),
        file: Some(file.clone()),
    };
    view.update_in(cx, |view, window, cx| view.restore(&saved, window, cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "SELECT 1");
    view.read_with(cx, |view, _| {
        assert!(matches!(view.link, Link::Off), "it connected by itself");
        assert_eq!(view.connection.as_ref().unwrap().id, "1");
        assert_eq!(view.title(), "informe.sql");
        assert!(!view.script.unsaved);
    });

    write(&view, cx, "CREATE LOGIN a WITH PASSWORD = 's3cret-word'");
    view.read_with(cx, |view, _| {
        assert!(view.script.unsaved);
        assert_eq!(view.title(), "informe.sql •");
        assert_eq!(view.snapshot(), saved);
        let json = serde_json::to_string(&view.snapshot()).unwrap();
        assert!(!json.contains("s3cret-word"));
    });
    // Emptied, it still differs from its file.
    for blank in [" \n", ""] {
        write(&view, cx, blank);
        assert!(view.read_with(cx, |view, _| view.script.unsaved));
    }
    write(&view, cx, "SELECT 1");
    assert!(!view.read_with(cx, |view, _| view.script.unsaved));
}

#[gpui_kit::test]
fn a_file_is_saved_in_its_encoding_and_opening_asks_before_discarding(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let file = temp.0.join("ssms.sql");
    std::fs::write(&file, encode("SELECT N'ñ'\r\n", Encoding::Utf16Le)).unwrap();
    let load = |cx: &mut VisualTestContext, file: &PathBuf| {
        let file = file.clone();
        view.update_in(cx, |view, window, cx| view.load_script(file, window, cx));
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
    assert!(!view.read_with(cx, |view, _| view.script.unsaved));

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
    assert!(!view.read_with(cx, |view, _| view.script.unsaved));
    write(&view, cx, "SELECT 'ñ'");
    assert!(view.read_with(cx, |view, _| view.script.unsaved));
    view.update_in(cx, |view, window, cx| {
        view.save_script(&SaveScript, window, cx)
    });
    let file = temp.0.join("nuevo.sql");
    cx.simulate_new_path_selection(|_| Some(file.clone()));
    cx.run_until_parked();
    assert_eq!(std::fs::read(&file).unwrap(), "SELECT 'ñ'".as_bytes());
    view.read_with(cx, |view, _| {
        assert!(!view.script.unsaved);
        assert_eq!(view.snapshot().file.as_ref(), Some(&file));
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

#[gpui_kit::test]
fn a_result_is_exported_for_excel(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let result = std::sync::Arc::new(set(&["José"]));
    view.update_in(cx, |view, window, cx| view.export_csv(result, window, cx));
    let file = temp.0.join("results.csv");
    cx.simulate_new_path_selection(|_| Some(file.clone()));
    cx.run_until_parked();
    let csv = std::fs::read_to_string(&file).unwrap();
    assert_eq!(csv, "\u{feff}name\r\nJosé\r\n");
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
