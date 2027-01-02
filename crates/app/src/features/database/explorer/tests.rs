//! The explorer in a headless pane, over a server the test plays.

use std::cell::RefCell;
use std::rc::Rc;

use async_channel::Sender;
use gentle_core::sql::catalog::{self, Children, Kind, Node};
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::scripts::Securable;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::component::WindowExt as _;
use gpui_kit::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size};

use super::{Choice, choices, forms, tasks};
use crate::features::database::driver::{Asked, Driver, Event, Message, Problem, ProblemKind};
use crate::features::database::forms::Form;
use crate::features::database::names::tests::is_about_names;
use crate::features::database::tests::{
    Server, Temp, click, disconnect, error, finished, open, run, session, text, write,
};
use crate::features::database::view::DatabaseView;

type Reply = Sender<Result<ResultSet, Message>>;

/// The explorer's side of the server: every connection it opened.
#[derive(Clone, Default)]
struct Dialed(Rc<RefCell<Vec<Server>>>);

impl Dialed {
    fn count(&self) -> usize {
        self.0.borrow().len()
    }

    /// The next query on the last connection, but for what a database holds.
    fn asked(&self) -> Option<(String, Reply)> {
        loop {
            match self.0.borrow_mut().last_mut()?.sent.next()? {
                Asked::Query(sql, _) if is_about_names(&sql) => {}
                Asked::Query(sql, reply) => return Some((sql, reply)),
                Asked::Run(..) => panic!("the explorer ran a script"),
            }
        }
    }

    fn tell(&self, cx: &mut VisualTestContext, event: Event) {
        let _ = self.0.borrow().last().unwrap().events.try_send(event);
        cx.run_until_parked();
    }

    /// Answer the next query, which must contain `part`.
    fn answer(&self, cx: &mut VisualTestContext, part: &str, rows: &[&[&str]]) {
        let (sql, reply) = self
            .asked()
            .unwrap_or_else(|| panic!("nobody asked {part}"));
        assert!(sql.contains(part), "{sql}");
        reply.try_send(Ok(set(rows))).unwrap();
        cx.run_until_parked();
    }
}

fn set(rows: &[&[&str]]) -> ResultSet {
    let mut set = ResultSet::default();
    for row in rows {
        let value = |value: &&str| (*value != "NULL").then(|| value.to_string());
        set.push(row.iter().map(value).collect());
    }
    set
}

const DATABASES: &[&[&str]] = &[
    &["NULL", "ventas", "ONLINE", "1"],
    &["NULL", "vieja", "OFFLINE", "0"],
];
const TABLES: &[&[&str]] = &[&["dbo", "clientes"], &["dbo", "Facturas"]];

/// A connected pane whose explorer has asked for the databases.
fn connect<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
) -> (
    Entity<DatabaseView>,
    &'a mut VisualTestContext,
    Server,
    Dialed,
) {
    let (view, cx) = open(cx, temp);
    cx.simulate_resize(size(px(1000.), px(800.)));
    let dialed = Dialed::default();
    let dials = dialed.clone();
    view.update(cx, |view, _| {
        view.dial = Rc::new(move |_, _| {
            let (driver, sent) = Driver::recorded();
            let (events, received) = async_channel::unbounded();
            dials.0.borrow_mut().push(Server { sent, events });
            (driver, received)
        })
    });
    let server = Server::connect(&view, cx, false);
    dialed.tell(cx, Event::Connected(session()));
    (view, cx, server, dialed)
}

/// With `ventas` and its tables open.
fn with_tables(cx: &mut VisualTestContext, dialed: &Dialed) {
    dialed.answer(cx, "sys.databases", DATABASES);
    click(cx, "database-node-ventas");
    click(cx, "database-node-Tables");
    dialed.answer(cx, "[ventas].sys.tables", TABLES);
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn notices(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.notifications(cx).len())
}

/// Pick the `nth` enabled item, from 1, of a node's menu.
fn pick(cx: &mut VisualTestContext, node: &'static str, nth: usize) {
    let at = cx.debug_bounds(node).unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes(&format!("{}enter", "down ".repeat(nth)));
    cx.run_until_parked();
}

/// The `nth` of the "Script as" menu, which is the `at` item of the node's.
fn script_as(cx: &mut VisualTestContext, node: &'static str, at: usize, nth: usize) {
    let bounds = cx.debug_bounds(node).unwrap().center();
    cx.simulate_mouse_down(bounds, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(bounds, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes(&"down ".repeat(at));
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    if nth > 1 {
        cx.simulate_keystrokes(&"down ".repeat(nth - 1));
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn double_click(cx: &mut VisualTestContext, node: &'static str) {
    use gpui_kit::{MouseDownEvent, MouseUpEvent};
    let position = cx.debug_bounds(node).unwrap().center();
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
    }
    cx.run_until_parked();
}

#[gpui_kit::test]
fn expanding_asks_the_right_query_once(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut server, dialed) = connect(cx, &temp);
    assert_eq!(dialed.count(), 1);
    // Databases opens by itself; Security doesn't.
    assert!(shown(cx, "database-tree-loading"));
    dialed.answer(cx, "FROM sys.databases", DATABASES);
    assert!(!shown(cx, "database-tree-loading"));
    assert!(shown(cx, "database-node-System Databases"));
    assert!(shown(cx, "database-node-vieja") && !shown(cx, "database-node-Logins"));
    // An offline one has nothing inside.
    click(cx, "database-node-vieja");
    assert!(!shown(cx, "database-node-Tables"));

    click(cx, "database-chevron-ventas");
    assert!(shown(cx, "database-node-Programmability"));
    assert!(dialed.asked().is_none(), "a database's folders are known");
    click(cx, "database-node-Tables");
    dialed.answer(cx, "[ventas].sys.tables", TABLES);
    assert!(shown(cx, "database-node-dbo.clientes"));
    assert!(dialed.asked().is_none());

    // A table opens by its chevron; the row only selects it.
    click(cx, "database-node-dbo.clientes");
    assert!(!shown(cx, "database-node-Columns"));

    // Folding and unfolding uses what was read.
    click(cx, "database-node-Tables");
    assert!(!shown(cx, "database-node-dbo.clientes"));
    click(cx, "database-node-Tables");
    assert!(shown(cx, "database-node-dbo.clientes"));
    assert!(dialed.asked().is_none());

    click(cx, "database-node-Views");
    dialed.answer(cx, "[ventas].sys.views", &[]);
    assert!(shown(cx, "database-tree-empty"));
    assert!(server.sent.next().is_none());
}

#[gpui_kit::test]
fn a_database_that_is_not_online_is_dimmed_and_one_with_real_data_warns(cx: &mut TestAppContext) {
    const REAL: &str = "ventas_datos_reales_7f3a91c2";
    let temp = Temp::new();
    let (_view, cx, _server, dialed) = connect(cx, &temp);
    let rows: &[&[&str]] = &[
        &["NULL", "ventas", "ONLINE", "1"],
        &["NULL", "ajena", "ONLINE", "0"],
        &["NULL", "a", "OFFLINE", "0"],
        &["NULL", "b", "RESTORING", "NULL"],
        &["NULL", "c", "RECOVERING", "0"],
        &["NULL", "d", "RECOVERY_PENDING", "0"],
        &["NULL", "e", "SUSPECT", "0"],
        &["NULL", "f", "EMERGENCY", "1"],
        &["NULL", REAL, "OFFLINE", "0"],
    ];
    dialed.answer(cx, "sys.databases", rows);
    for (looks, name) in [
        ("plain", "ventas"),
        ("plain", "ajena"),
        ("plain", "System Databases"),
        ("dimmed", "a"),
        ("dimmed", "b"),
        ("dimmed", "c"),
        ("dimmed", "d"),
        ("dimmed", "e"),
        ("dimmed", "f"),
        // What it holds matters more than how it is.
        ("warned", REAL),
    ] {
        for look in ["plain", "dimmed", "warned"] {
            let selector: &'static str = format!("database-{look}-{name}").leak();
            assert_eq!(shown(cx, selector), look == looks, "{selector}");
        }
    }
}

#[gpui_kit::test]
fn an_answer_nobody_waits_for_any_more_is_ignored(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = connect(cx, &temp);
    dialed.answer(cx, "sys.databases", DATABASES);
    click(cx, "database-node-ventas");
    click(cx, "database-node-Tables");
    let (_, folded) = dialed.asked().unwrap();
    click(cx, "database-node-Tables");
    let _ = folded.try_send(Ok(set(&[&["dbo", "old"]])));
    cx.run_until_parked();
    click(cx, "database-node-Tables");
    assert!(!shown(cx, "database-node-dbo.old"));
    let (_, before) = dialed.asked().unwrap();

    // A refresh asks again; the first answer comes last.
    click(cx, "database-explorer-refresh");
    dialed.answer(cx, "sys.databases", DATABASES);
    dialed.answer(cx, "sys.tables", TABLES);
    let _ = before.try_send(Ok(set(&[&["dbo", "old"]])));
    cx.run_until_parked();
    assert!(shown(cx, "database-node-dbo.clientes") && !shown(cx, "database-node-dbo.old"));

    // Another connection starts over.
    click(cx, "database-explorer-refresh");
    let (_, before) = dialed.asked().unwrap();
    let _other = Server::connect(&view, cx, false);
    let _ = before.try_send(Ok(set(&[&["NULL", "old", "ONLINE", "1"]])));
    cx.run_until_parked();
    assert_eq!(dialed.count(), 2);
    assert!(shown(cx, "database-tree-loading") && !shown(cx, "database-node-old"));
    assert!(!shown(cx, "database-node-ventas"));
}

#[gpui_kit::test]
fn an_error_is_shown_in_its_folder_and_a_click_retries(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, _server, dialed) = connect(cx, &temp);
    let (_, reply) = dialed.asked().unwrap();
    reply.try_send(Err(error(0))).unwrap();
    cx.run_until_parked();
    assert!(shown(cx, "database-tree-failed"));
    assert!(dialed.asked().is_none(), "it retried by itself");
    click(cx, "database-tree-failed");
    assert!(shown(cx, "database-tree-loading") && !shown(cx, "database-tree-failed"));
    dialed.answer(cx, "sys.databases", DATABASES);
    assert!(shown(cx, "database-node-ventas"));
}

#[gpui_kit::test]
fn the_filter_keeps_the_way_to_what_matches(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    click(cx, "database-explorer-filter");
    cx.simulate_input("FACT");
    cx.run_until_parked();
    for kept in [
        "database-node-Databases",
        "database-node-ventas",
        "database-node-Tables",
        "database-node-dbo.Facturas",
    ] {
        assert!(shown(cx, kept), "{kept}");
    }
    for gone in [
        "database-node-dbo.clientes",
        "database-node-vieja",
        "database-node-Views",
        "database-node-Security",
    ] {
        assert!(!shown(cx, gone), "{gone}");
    }
    // What is inside a match shows, or opening it would do nothing.
    click(cx, "database-chevron-dbo.Facturas");
    assert!(shown(cx, "database-node-Columns"));
    assert!(dialed.asked().is_none());

    click(cx, "database-explorer-filter");
    cx.simulate_input("zzz");
    cx.run_until_parked();
    assert!(shown(cx, "database-tree-unmatched") && !shown(cx, "database-node-Databases"));

    // One that is being read may hold a match.
    let _other = Server::connect(&view, cx, false);
    click(cx, "database-explorer-filter");
    cx.simulate_input("zzz");
    cx.run_until_parked();
    assert!(shown(cx, "database-node-Databases") && shown(cx, "database-tree-loading"));
}

#[gpui_kit::test]
fn a_refresh_reads_the_open_folders_and_keeps_them_open(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    click(cx, "database-node-Views");
    dialed.answer(cx, "sys.views", &[&["dbo", "vista"]]);
    click(cx, "database-node-Views");
    click(cx, "database-node-dbo.clientes");

    // What a form calls, and what the button does.
    view.update(cx, |view, cx| view.explorer_changed(cx));
    cx.run_until_parked();
    assert!(shown(cx, "database-node-dbo.clientes"), "it blinked");
    dialed.answer(cx, "sys.databases", DATABASES);
    dialed.answer(cx, "sys.tables", &[&["dbo", "clientes"], &["dbo", "nueva"]]);
    assert!(dialed.asked().is_none(), "a closed folder was read");
    assert!(shown(cx, "database-node-dbo.nueva") && !shown(cx, "database-node-dbo.Facturas"));
    // Still selected: → opens it.
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    assert!(shown(cx, "database-node-Columns"));

    // The closed one is read again when it opens.
    click(cx, "database-node-Views");
    dialed.answer(cx, "sys.views", &[&["dbo", "otra"]]);
    assert!(shown(cx, "database-node-dbo.otra") && !shown(cx, "database-node-dbo.vista"));

    // A folder's own Refresh leaves the rest alone.
    pick(cx, "database-node-Tables", 2);
    dialed.answer(cx, "sys.tables", TABLES);
    assert!(dialed.asked().is_none());
    assert!(shown(cx, "database-node-dbo.Facturas"));
}

#[gpui_kit::test]
fn the_keyboard_walks_the_tree(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = connect(cx, &temp);
    dialed.answer(cx, "sys.databases", DATABASES);
    click(cx, "database-node-System Databases");
    dialed.answer(cx, "d.name IN", &[]);
    // Over "Nothing here", to ventas and into its folders.
    cx.simulate_keystrokes("down right right");
    cx.run_until_parked();
    assert!(shown(cx, "database-node-Tables"));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    dialed.answer(cx, "sys.tables", TABLES);
    // ← goes to the folder and folds it.
    cx.simulate_keystrokes("down left left");
    cx.run_until_parked();
    assert!(!shown(cx, "database-node-dbo.clientes"));
    cx.simulate_keystrokes("right down enter");
    cx.run_until_parked();
    assert!(text(&view, cx).contains("FROM [dbo].[clientes]"));
}

#[gpui_kit::test]
fn a_menu_only_writes_in_the_editor(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    let top = "USE [ventas]\nGO\nSELECT TOP (1000) *\nFROM [dbo].[clientes]\n";
    double_click(cx, "database-node-dbo.clientes");
    assert_eq!(text(&view, cx), top);
    write(&view, cx, "");
    pick(cx, "database-node-dbo.clientes", 1);
    assert_eq!(text(&view, cx), top);
    write(&view, cx, "");

    // DELETE needs the columns first.
    script_as(cx, "database-node-dbo.clientes", 4, 8);
    assert_eq!(text(&view, cx), "");
    let column: &[&str] = &[
        "dbo", "id", "sys", "int", "0", "4", "10", "0", "0", "1", "NULL", "NULL", "1", "0",
    ];
    dialed.answer(cx, "[ventas].sys.columns", &[column]);
    let delete = "USE [ventas]\nGO\nDELETE FROM [dbo].[clientes]\nWHERE [id] = <int>\n";
    assert_eq!(text(&view, cx), delete);
    write(&view, cx, "");

    // An encrypted module: a notice and no text.
    click(cx, "database-node-Views");
    dialed.answer(cx, "sys.views", &[&["dbo", "v]"]]);
    script_as(cx, "database-node-dbo.v]", 2, 1);
    dialed.answer(cx, "sys.sql_modules", &[&["NULL", "1", "1"]]);
    assert_eq!((text(&view, cx).as_str(), notices(cx)), ("", 1));
    // So is the server's error.
    script_as(cx, "database-node-dbo.v]", 2, 1);
    let (_, reply) = dialed.asked().unwrap();
    reply.try_send(Err(error(0))).unwrap();
    cx.run_until_parked();
    assert_eq!((text(&view, cx).as_str(), notices(cx)), ("", 2));

    pick(cx, "database-node-dbo.v]", 3);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("[dbo].[v]]]"));
    assert!(server.sent.next().is_none(), "something ran");
    assert!(!view.read_with(cx, |view, _| view.is_running()));
}

#[gpui_kit::test]
fn a_table_opens_its_design(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    pick(cx, "database-node-dbo.clientes", 3);
    let design = view.read_with(cx, |view, _| {
        let design = view.design().unwrap();
        (design.database.clone(), design.table.clone())
    });
    assert_eq!(design, ("ventas".into(), "clientes".into()));
    assert!(server.sent.next().is_none(), "something ran");
}

#[gpui_kit::test]
fn a_folder_offers_a_script_for_what_goes_in_it(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = connect(cx, &temp);
    dialed.answer(cx, "sys.databases", DATABASES);
    click(cx, "database-node-ventas");
    pick(cx, "database-node-Tables", 1);
    let written = text(&view, cx);
    assert!(written.starts_with("USE [ventas]\nGO\nCREATE TABLE dbo.<name>"));
    assert!(server.sent.next().is_none(), "something ran");
}

#[gpui_kit::test]
fn the_top_rows_are_edited_in_a_query_of_their_own(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    write(&view, cx, "SELECT 'mine'");
    pick(cx, "database-node-dbo.clientes", 2);
    let top = "USE [ventas]\nGO\nSELECT TOP (200) *\nFROM [dbo].[clientes]\n";
    assert_eq!(text(&view, cx), top);
    // It waits for its database, and then runs only that.
    let mut own = dialed.0.borrow_mut().pop().unwrap();
    assert!(own.sent.next().is_none());
    own.answer(cx, [Event::Connected(session())]);
    assert_eq!(own.ran().unwrap(), ["USE [ventas]\n"]);
    own.answer(cx, [finished(false)]);
    assert_eq!(
        own.ran().unwrap(),
        [
            "USE [ventas]\n",
            "SELECT TOP (200) *\nFROM [dbo].[clientes]\n"
        ]
    );
    let asks = dialed.count();
    let batch = Event::Batch {
        at: 1,
        database: "ventas".into(),
    };
    own.answer(cx, [batch, Event::Result(set(&[&["1"]])), finished(false)]);
    // Editing asks the server what the rows are, on a connection of its own.
    assert_eq!(dialed.count(), asks + 1);
    assert!(server.sent.next().is_none());
    view.read_with(cx, |view, cx| {
        let first = view.queries[0].script.editor.read(cx).text().to_string();
        assert_eq!(first, "SELECT 'mine'");
    });
    // Only that once.
    run(&view, cx);
    own.ran().unwrap();
    let batch = Event::Batch {
        at: 1,
        database: "ventas".into(),
    };
    own.answer(cx, [batch, Event::Result(set(&[&["1"]])), finished(false)]);
    assert_eq!(dialed.count(), asks + 1);
}

#[gpui_kit::test]
fn the_top_rows_do_not_run_if_their_database_does_not_open(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    pick(cx, "database-node-dbo.clientes", 2);
    let mut own = dialed.0.borrow_mut().pop().unwrap();
    own.answer(cx, [Event::Connected(session())]);
    own.ran().unwrap();
    own.answer(cx, [Event::Message(error(0)), finished(true)]);
    assert!(own.sent.next().is_none());
    assert!(!view.read_with(cx, |view, _| view.is_running()));
}

#[gpui_kit::test]
fn using_a_database_is_a_run_of_the_editors_connection(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = connect(cx, &temp);
    dialed.answer(cx, "sys.databases", DATABASES);
    pick(cx, "database-node-ventas", 3);
    assert_eq!(server.ran().unwrap(), ["USE [ventas]\n"]);
    assert_eq!(text(&view, cx), "");
    // Disabled while something runs: the third one is Script as.
    pick(cx, "database-node-ventas", 10);
    assert!(server.ran().is_none());
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("[ventas]"));
    server.answer(cx, [finished(false)]);
    view.read_with(cx, |view, _| {
        assert_eq!(view.query().database.as_deref(), Some("ventas"));
    });
}

#[gpui_kit::test]
fn a_new_query_opens_on_the_database_and_leaves_the_shown_one_alone(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = connect(cx, &temp);
    dialed.answer(cx, "sys.databases", DATABASES);
    write(&view, cx, "SELECT 'mine'");
    run(&view, cx);
    assert_eq!(server.ran().unwrap(), ["SELECT 'mine'"]);
    let before = view.read_with(cx, |view, _| view.query().database.clone());

    // Also while the shown one runs: it has a connection of its own.
    pick(cx, "database-node-ventas", 2);
    assert_eq!(text(&view, cx), "");
    view.read_with(cx, |view, cx| {
        assert_eq!((view.queries.len(), view.active), (2, 1));
        assert_eq!(view.query().database.as_deref(), Some("ventas"));
        let first = &view.queries[0];
        let script = first.script.editor.read(cx).text().to_string();
        assert_eq!(script, "SELECT 'mine'");
        assert!(first.is_running() && first.database == before);
    });
    assert!(server.sent.next().is_none());
    let mut own = dialed.0.borrow_mut().pop().unwrap();
    own.answer(cx, [Event::Connected(session())]);
    assert_eq!(own.ran().unwrap(), ["USE [ventas]\n"]);
}

#[gpui_kit::test]
fn losing_the_explorers_connection_leaves_the_script_running(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    assert_eq!(server.ran().unwrap(), ["SELECT 1"]);
    click(cx, "database-explorer-refresh");
    let lost = Problem {
        kind: ProblemKind::Unreachable,
        detail: "reset by peer".into(),
    };
    dialed.tell(cx, Event::Lost(lost.clone()));
    assert!(view.read_with(cx, |view, _| view.is_running()
        && view.query().trouble.is_none()));
    assert!(!server.sent.cancelled());
    assert!(shown(cx, "database-node-dbo.clientes"));
    assert_eq!(dialed.count(), 1, "it reconnected by itself");

    click(cx, "database-explorer-reconnect");
    assert_eq!(dialed.count(), 2);
    assert!(!shown(cx, "database-explorer-reconnect"));
    dialed.tell(cx, Event::Refused(lost));
    assert_eq!(dialed.count(), 2);
    click(cx, "database-explorer-reconnect");
    dialed.answer(cx, "sys.databases", DATABASES);
    dialed.answer(cx, "sys.tables", TABLES);
    assert!(dialed.asked().is_none());
    server.answer(cx, [finished(false)]);
    assert!(!view.read_with(cx, |view, _| view.is_running()));

    // It ends with the pane's connection.
    let ended = |dialed: &Dialed| dialed.0.borrow().last().unwrap().events.is_closed();
    assert!(!ended(&dialed));
    disconnect(&view, cx);
    assert!(ended(&dialed));
}

/// A query's connection is its own: the explorer goes on.
#[gpui_kit::test]
fn the_explorer_outlives_a_lost_query(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, server, dialed) = connect(cx, &temp);
    dialed.answer(cx, "sys.databases", DATABASES);
    let lost = Problem {
        kind: ProblemKind::Other,
        detail: String::new(),
    };
    server.answer(cx, [Event::Lost(lost)]);
    assert!(!dialed.0.borrow()[0].events.is_closed());
    assert!(shown(cx, "database-node-ventas"));
    assert_eq!(dialed.count(), 1);
}

#[gpui_kit::test]
fn a_narrow_screen_starts_without_the_column(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, _server, _dialed) = connect(cx, &temp);
    assert!(shown(cx, "database-node-Databases"));
    cx.simulate_resize(size(px(600.), px(800.)));
    cx.run_until_parked();
    assert!(!shown(cx, "database-node-Databases"));
    click(cx, "database-explorer-toggle");
    assert!(shown(cx, "database-node-Databases"));
    // From now on it is as the person left it.
    click(cx, "database-explorer-toggle");
    cx.simulate_resize(size(px(1000.), px(800.)));
    cx.run_until_parked();
    assert!(!shown(cx, "database-node-Databases"));
}

#[gpui_kit::test]
fn the_column_is_dragged_within_its_limits(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, _server, _dialed) = connect(cx, &temp);
    let mut drag = |to: f32| {
        let from = cx
            .debug_bounds("database-explorer-divider")
            .unwrap()
            .center();
        let to = gpui_kit::point(px(to), from.y);
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        for at in [from + gpui_kit::point(px(8.), px(0.)), to, to] {
            cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        let bounds = cx.debug_bounds("database-explorer").unwrap();
        f32::from(bounds.size.width)
    };
    assert!((drag(400.) - 400.).abs() < 8.);
    assert_eq!(drag(5.), super::MIN_WIDTH);
    assert!((drag(990.) - 600.).abs() < 1.);
}

/// The whole name of what the pointer is on, but not over a menu.
#[gpui_kit::test]
fn a_menu_is_not_covered_by_the_tooltip_of_its_row(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, _server, dialed) = connect(cx, &temp);
    dialed.answer(cx, "sys.databases", DATABASES);
    let at = cx.debug_bounds("database-node-ventas").unwrap().center();
    let wait = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        shown(cx, "database-tip")
    };
    let none = Modifiers::none();
    let rest = |cx: &mut VisualTestContext, at| {
        cx.simulate_mouse_move(at, None, Modifiers::none());
    };
    rest(cx, at);
    assert!(wait(cx));
    let empty = cx.debug_bounds("database-explorer").unwrap();
    let empty = empty.origin + gpui_kit::point(px(60.), empty.size.height - px(20.));
    rest(cx, empty);
    cx.run_until_parked();
    assert!(!shown(cx, "database-tip"));
    // Pressed before it showed.
    rest(cx, at);
    cx.simulate_mouse_down(at, MouseButton::Right, none);
    cx.simulate_mouse_up(at, MouseButton::Right, none);
    cx.run_until_parked();
    assert!(!wait(cx), "over the menu");
    let other = cx.debug_bounds("database-node-Databases").unwrap();
    rest(cx, other.origin + gpui_kit::point(px(20.), px(6.)));
    assert!(!wait(cx), "another row's");
    // Closed, they are back.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    rest(cx, empty);
    rest(cx, at);
    assert!(wait(cx));
    // Also when it is closed by another press, where there is no menu.
    rest(cx, empty);
    cx.simulate_mouse_move(at, None, none);
    cx.simulate_mouse_down(at, MouseButton::Right, none);
    cx.simulate_mouse_up(at, MouseButton::Right, none);
    cx.run_until_parked();
    rest(cx, empty);
    cx.simulate_mouse_down(empty, MouseButton::Right, none);
    cx.simulate_mouse_up(empty, MouseButton::Right, none);
    cx.run_until_parked();
    rest(cx, at);
    assert!(wait(cx));
}

#[gpui_kit::test]
fn a_menu_opens_a_form_but_not_over_a_system_database(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, _server, dialed) = connect(cx, &temp);
    dialed.answer(cx, "sys.databases", DATABASES);
    click(cx, "database-node-System Databases");
    dialed.answer(cx, "d.name IN", &[&["NULL", "master", "ONLINE", "1"]]);
    let asks = |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));
    let close = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.close_all_dialogs(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    };
    // Over "Tasks", "Copy name".
    pick(cx, "database-node-master", 7);
    assert!(!asks(cx));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("[master]"));
    pick(cx, "database-node-Databases", 1);
    assert!(asks(cx));
    close(cx);
    // The first of ventas's tasks is Detach, on a connection of its own.
    let dials = dialed.count();
    script_as(cx, "database-node-ventas", 5, 1);
    assert!(asks(cx));
    assert_eq!(dialed.count(), dials + 1);
    dialed.tell(cx, Event::Connected(session()));
    dialed.answer(cx, "sys.master_files", &[]);
    close(cx);
    // The third of an offline one's brings it back, and asks nothing.
    script_as(cx, "database-node-vieja", 2, 3);
    assert_eq!(dialed.count(), dials + 2);
    dialed.tell(cx, Event::Connected(session()));
    assert!(asks(cx) && dialed.asked().is_none());
}

fn database(name: &str, state: &str, open: &str) -> Node {
    let rows = set(&[&["NULL", name, state, open]]);
    catalog::root()[0].parse(&rows).pop().unwrap()
}

#[test]
fn a_databases_menu_is_in_groups_and_hides_what_does_not_apply() {
    use Choice::*;
    let new = || Open("New database…", Form::CreateDatabase);
    let of = |name: &str| name.to_string();
    let found = choices(&database("ventas", "ONLINE", "1"), false);
    let expected = [
        vec![new(), NewQuery, Use, ScriptAs],
        vec![Tasks, Anonymize],
        vec![Diagram, Search],
        vec![
            Open(
                "New user…",
                Form::CreateUser {
                    database: of("ventas"),
                },
            ),
            Open(
                "Permissions…",
                Form::Permissions {
                    on: Securable::Database(of("ventas")),
                    principal: None,
                },
            ),
        ],
        vec![Copy],
        vec![Refresh],
        vec![Properties],
    ];
    assert_eq!(found, expected);
    // Nothing of a system database is written to from here.
    let expected = [
        vec![new(), NewQuery, Use],
        vec![Tasks],
        vec![Diagram, Search],
        vec![],
        vec![Copy],
        vec![Refresh],
        vec![Properties],
    ];
    assert_eq!(choices(&database("master", "ONLINE", "1"), true), expected);
    for (state, open) in [("OFFLINE", "0"), ("RESTORING", "0"), ("ONLINE", "0")] {
        let expected = [
            vec![new()],
            vec![Tasks],
            vec![],
            vec![],
            vec![Copy],
            vec![Refresh],
            vec![Properties],
        ];
        let found = choices(&database("vieja", state, open), false);
        assert_eq!(found, expected, "{state}");
    }
}

#[test]
fn a_databases_tasks_are_all_shown_and_only_the_ones_it_takes_enabled() {
    let of = || "a".to_string();
    let state = |offline| Form::SetState {
        database: of(),
        offline,
    };
    let groups = [
        vec![
            (
                "Detach…",
                Form::Detach {
                    database: of(),
                    offline: false,
                },
            ),
            ("Attach…", Form::Attach),
        ],
        vec![
            ("Take offline…", state(true)),
            ("Bring online…", state(false)),
            ("Shrink…", Form::Shrink { database: of() }),
        ],
        vec![
            ("Back up…", Form::Backup { database: of() }),
            (
                "Restore…",
                Form::Restore {
                    database: Some(of()),
                },
            ),
        ],
        vec![
            (
                "Generate scripts…",
                Form::Dump {
                    database: of(),
                    objects: vec![],
                },
            ),
            (
                "Import data…",
                Form::Import {
                    database: of(),
                    table: None,
                },
            ),
        ],
    ];
    const ONLINE: &[&str] = &[
        "Detach…",
        "Attach…",
        "Take offline…",
        "Shrink…",
        "Back up…",
        "Restore…",
        "Generate scripts…",
        "Import data…",
    ];
    for (state, open, system, enabled) in [
        ("ONLINE", "1", false, ONLINE),
        (
            "OFFLINE",
            "0",
            false,
            &["Detach…", "Attach…", "Bring online…"],
        ),
        // It only reads.
        ("ONLINE", "1", true, &["Attach…", "Generate scripts…"]),
        ("OFFLINE", "0", true, &["Attach…"]),
        // Attaching another asks nothing of this one.
        ("RESTORING", "0", false, &["Attach…"]),
        // One that this login can't open.
        ("ONLINE", "0", false, &["Attach…"]),
    ] {
        let expected = groups.clone().map(|group| {
            let ready = |(label, mut form)| {
                // Nobody can be using it then.
                if let Form::Detach { offline, .. } = &mut form {
                    *offline = state == "OFFLINE" && !system;
                }
                (label, form, enabled.contains(&label))
            };
            group.into_iter().map(ready).collect::<Vec<_>>()
        });
        let found = tasks(&database("a", state, open), system);
        assert_eq!(found, expected, "{state} {open} {system}");
    }
}

#[gpui_kit::test]
fn a_databases_refresh_reads_its_state_and_what_is_open_in_it(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, _server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    click(cx, "database-node-Views");
    dialed.answer(cx, "sys.views", &[]);
    click(cx, "database-node-Views");
    // The one before the last.
    pick(cx, "database-node-ventas", 12);
    dialed.answer(cx, "sys.databases", DATABASES);
    dialed.answer(cx, "sys.tables", &[&["dbo", "nueva"]]);
    assert!(dialed.asked().is_none());
    assert!(shown(cx, "database-node-dbo.nueva"));
}

#[gpui_kit::test]
fn refreshing_an_offline_database_finds_it_online(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    // New database, Tasks, Copy name, Refresh.
    pick(cx, "database-node-vieja", 4);
    let now: &[&[&str]] = &[
        &["NULL", "ventas", "ONLINE", "1"],
        &["NULL", "vieja", "ONLINE", "1"],
    ];
    dialed.answer(cx, "sys.databases", now);
    assert!(dialed.asked().is_none(), "what is open elsewhere was read");
    assert!(shown(cx, "database-node-dbo.clientes"));
    view.read_with(cx, |view, _| {
        let node = view.selected_node().unwrap();
        assert_eq!((node.name.as_str(), node.detail.as_str()), ("vieja", ""));
    });
    // It can be opened now.
    cx.simulate_keystrokes("right right");
    cx.run_until_parked();
    let folder = view.read_with(cx, |view, _| view.selected_node().unwrap().clone());
    assert_eq!(folder.database.as_deref(), Some("vieja"));
}

/// What reads the list again is on its way when it is looked for.
#[gpui_kit::test]
fn a_database_that_was_just_made_is_selected_once_it_is_read(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = connect(cx, &temp);
    with_tables(cx, &dialed);
    let reveal = |cx: &mut VisualTestContext, name: &str| {
        view.update_in(cx, |view, window, cx| {
            view.explorer_changed(cx);
            view.reveal_database(name.into(), window, cx);
        });
        cx.run_until_parked();
    };
    let selected = |cx: &mut VisualTestContext| {
        let name = |view: &DatabaseView| view.selected_node().map(|node| node.name.clone());
        view.read_with(cx, |view, _| name(view))
    };
    reveal(cx, "leasing");
    let mut now = DATABASES.to_vec();
    now.insert(0, &["NULL", "leasing", "ONLINE", "1"]);
    dialed.answer(cx, "sys.databases", &now);
    assert_eq!(selected(cx).as_deref(), Some("leasing"));
    dialed.answer(cx, "sys.tables", TABLES);
    assert!(dialed.asked().is_none(), "another folder was opened");
    // One that isn't there after all.
    reveal(cx, "nada");
    dialed.answer(cx, "sys.databases", &now);
    dialed.answer(cx, "sys.tables", TABLES);
    assert_eq!(selected(cx).as_deref(), Some("leasing"));
    assert!(dialed.asked().is_none());
}

#[gpui_kit::test]
fn the_results_divider_still_moves_only_the_results(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, _server, _dialed) = connect(cx, &temp);
    let column = cx.debug_bounds("database-explorer").unwrap().size.width;
    let from = cx.debug_bounds("database-divider").unwrap().center();
    let to = gpui_kit::point(from.x + px(100.), from.y + px(100.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for at in [from + gpui_kit::point(px(0.), px(8.)), to, to] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let now = cx.debug_bounds("database-divider").unwrap().center();
    assert!((f32::from(now.y - to.y)).abs() < 8.);
    let kept = cx.debug_bounds("database-explorer").unwrap().size.width;
    assert_eq!(kept, column);
}

fn child(node: &Node, label: &str) -> Node {
    let Children::Nodes(nodes) = node.children() else {
        panic!("{label}")
    };
    nodes.into_iter().find(|n| n.label() == label).unwrap()
}

#[test]
fn each_node_opens_its_own_forms() {
    let [databases, security] = &catalog::root()[..] else {
        panic!()
    };
    let database = || "ventas".to_string();
    let found = databases.parse(&set(DATABASES));
    let ventas = &found[1];
    let first = |folder: &Node| folder.parse(&set(&[&["dbo", "x"]]))[0].clone();
    let person = |folder: &Node| folder.parse(&set(&[&["NULL", "ana"]]))[0].clone();
    let logins = child(security, "Logins");
    let inside = child(ventas, "Security");
    let users = child(&inside, "Users");
    let code = child(ventas, "Programmability");
    let ana = || Some("ana".to_string());
    let object = |node: Node| {
        let on = Securable::Object {
            database: database(),
            schema: "dbo".into(),
            name: "x".into(),
        };
        let form = Form::Permissions {
            on,
            principal: None,
        };
        let mut forms = vec![(
            "Generate scripts…",
            Form::Dump {
                database: database(),
                objects: vec![node.clone()],
            },
        )];
        if node.kind() == Kind::Table {
            let import = Form::Import {
                database: database(),
                table: Some(node.clone()),
            };
            forms.push(("Import data…", import));
        }
        forms.push(("Permissions…", form));
        (node, forms)
    };
    let of = |on, principal| ("Permissions…", Form::Permissions { on, principal });
    let own = || Securable::Database(database());
    let cases = [
        (
            databases.clone(),
            vec![
                ("New database…", Form::CreateDatabase),
                ("Attach…", Form::Attach),
                ("Restore…", Form::Restore { database: None }),
                ("Shrink logs…", Form::ShrinkLogs),
            ],
        ),
        (logins.clone(), vec![("New login…", Form::CreateLogin)]),
        (
            person(&logins),
            vec![
                (
                    "Properties…",
                    Form::Login {
                        login: "ana".into(),
                    },
                ),
                of(Securable::Server, ana()),
            ],
        ),
        (person(&child(security, "Server Roles")), vec![]),
        (
            users.clone(),
            vec![(
                "New user…",
                Form::CreateUser {
                    database: database(),
                },
            )],
        ),
        (
            person(&users),
            vec![
                (
                    "Properties…",
                    Form::User {
                        database: database(),
                        user: "ana".into(),
                    },
                ),
                of(own(), ana()),
            ],
        ),
        (person(&child(&inside, "Roles")), vec![of(own(), ana())]),
        (
            person(&child(&inside, "Schemas")),
            vec![of(
                Securable::Schema {
                    database: database(),
                    name: "ana".into(),
                },
                None,
            )],
        ),
        object(first(&child(ventas, "Tables"))),
        object(first(&child(ventas, "Views"))),
        object(first(&child(&code, "Stored Procedures"))),
        object(first(&child(&code, "Functions"))),
        (first(&child(&code, "Sequences")), vec![]),
    ];
    for (node, expected) in cases {
        assert_eq!(forms(&node), expected, "{}", node.label());
    }
    // A system database's tables aren't to write to from here.
    let labels = |node: &Node| {
        let forms = forms(node).into_iter();
        forms.map(|(label, _)| label).collect::<Vec<_>>()
    };
    for name in ["master", "model", "msdb", "tempdb"] {
        let system = set(&[&["NULL", name, "ONLINE", "1"]]);
        let system = databases.parse(&system).pop().unwrap();
        let table = first(&child(&system, "Tables"));
        assert_eq!(labels(&table), ["Generate scripts…", "Permissions…"]);
    }
}
