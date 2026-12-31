//! The search in a server the test plays: each one on a connection of its own.

use std::time::Duration;

use async_channel::Sender;
use gentle_core::sql::catalog::Kind;
use gentle_core::sql::results::ResultSet;
use gpui_kit::component::WindowExt as _;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{Row, State, near, places};
use crate::features::database::design::tests::on;
use crate::features::database::driver::{Asked, Message};
use crate::features::database::query::tests::{Dialed, start};
use crate::features::database::tests::{Server, Temp, click, disconnect, error, text};
use crate::features::database::view::DatabaseView;

type Reply = Sender<Result<ResultSet, Message>>;

/// What the server has with `total`: a table with a column and a check of its
/// own, and a procedure with two lines.
fn found() -> ResultSet {
    let code =
        "CREATE PROCEDURE dbo.cobrar AS\r\nDECLARE @Total int;\r\n\r\nSELECT total FROM t\r\n";
    set(&[
        &["2", "name", "U ", "dbo", "totales", "", "", "", "", ""],
        &[
            "2", "column", "U ", "dbo", "facturas", "", "", "", "total", "",
        ],
        &[
            "2",
            "code",
            "U ",
            "dbo",
            "facturas",
            "",
            "",
            "",
            "([total]>(0))",
            "CK_total",
        ],
        &["2", "code", "P ", "dbo", "cobrar", "", "", "", code, ""],
    ])
}

/// Empty is `NULL`.
fn set(rows: &[&[&str]]) -> ResultSet {
    let mut set = ResultSet::default();
    for row in rows {
        let value = |value: &&str| (!value.is_empty()).then(|| value.to_string());
        set.push(row.iter().map(value).collect());
    }
    set
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn open(view: &Entity<DatabaseView>, cx: &mut VisualTestContext, text: Option<&str>) {
    view.update_in(cx, |view, window, cx| {
        view.open_search(Some("ventas".into()), text.map(str::to_owned), window, cx);
    });
    cx.run_until_parked();
}

/// The search that is going: its connection and where its answer goes.
fn asked(dialed: &Dialed, cx: &mut VisualTestContext, wanted: &str) -> (Server, Reply) {
    let (to, mut own) = dialed.0.borrow_mut().pop().unwrap();
    assert_eq!(to.database, "master");
    own.answer(cx, [on("master")]);
    let Some(Asked::Query(sql, reply)) = own.sent.next() else {
        panic!("nothing was searched");
    };
    assert!(sql.contains(wanted), "{sql}");
    (own, reply)
}

fn tell(cx: &mut VisualTestContext, reply: &Reply, answer: Result<ResultSet, Message>) {
    let _ = reply.try_send(answer);
    cx.run_until_parked();
}

fn rows(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Vec<Row> {
    view.read_with(cx, |view, _| match &view.search.state {
        State::Done(answer) => answer.rows.clone(),
        _ => Vec::new(),
    })
}

/// The kind and the name of what the explorer has selected.
fn selected(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Option<(Kind, String)> {
    view.read_with(cx, |view, _| {
        let node = view.selected_node()?;
        Some((node.kind(), node.name.clone()))
    })
}

#[test]
fn what_was_typed_is_marked_and_near_the_start() {
    assert_eq!(places("Total total", "TOTAL"), [0..5, 6..11]);
    assert_eq!(places("año ano AÑO", "AÑO"), [0..4, 9..13]);
    assert_eq!(places("aaaaa", "aa"), [0..2, 2..4]);
    assert!(places("abc", "").is_empty() && places("ab", "abc").is_empty());
    let long = format!("{} total = 1", "x".repeat(80));
    let (text, places) = near(&long, "total");
    assert!(text.starts_with('…') && text.len() < 60, "{text}");
    assert_eq!(&text[places[0].clone()], "total");
    assert_eq!(near("SELECT total", "total").0, "SELECT total");
}

#[gpui_kit::test]
fn a_pause_or_enter_searches_and_only_the_last_answer_counts(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    let before = dialed.count();
    open(&view, cx, None);
    wait(cx);
    assert_eq!(dialed.count(), before, "there is nothing to search");
    cx.simulate_input("tot");
    cx.run_until_parked();
    assert_eq!(dialed.count(), before);
    wait(cx);
    assert!(shown(cx, "database-search-searching"));
    let (first, old) = asked(&dialed, cx, "'tot'");

    // Enter doesn't wait, and what was going stops.
    cx.simulate_input("al");
    press(cx, "enter");
    assert!(first.events.is_closed());
    let (second, new) = asked(&dialed, cx, "'total'");
    tell(cx, &old, Ok(set(&[&["0"]])));
    assert!(shown(cx, "database-search-searching"));
    tell(cx, &new, Ok(found()));
    assert_eq!(
        rows(&view, cx),
        [
            Row::Object { at: 0, named: true },
            Row::Object {
                at: 1,
                named: false
            },
            Row::Member { at: 1 },
            Row::Member { at: 2 },
            Row::Line { at: 2, line: 0 },
            Row::Object {
                at: 3,
                named: false
            },
            Row::Line { at: 3, line: 0 },
            Row::Line { at: 3, line: 1 },
        ]
    );
    assert!(second.events.is_closed(), "its connection stays open");
    assert!(shown(cx, "database-search-hidden") && !shown(cx, "database-search-more"));
    wait(cx);
    assert_eq!(dialed.count(), before, "it isn't searched twice");

    // What was found isn't of what is typed next.
    cx.simulate_input("x");
    cx.run_until_parked();
    assert!(rows(&view, cx).is_empty());
    press(cx, "enter");
    let (_third, reply) = asked(&dialed, cx, "'totalx'");
    tell(cx, &reply, Ok(set(&[&["0"]])));
    assert!(shown(cx, "database-search-nothing"));
    assert!(server.sent.next().is_none(), "something ran");
}

#[gpui_kit::test]
fn enter_right_after_a_key_opens_nothing_of_the_search_before(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    open(&view, cx, Some("total"));
    let (_own, reply) = asked(&dialed, cx, "'total'");
    tell(cx, &reply, Ok(found()));
    press(cx, "right");
    for key in ["x", "enter"] {
        cx.update(|window, cx| {
            window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
        });
    }
    cx.run_until_parked();
    assert!(shown(cx, "database-search-panel") && shown(cx, "database-search-searching"));
    asked(&dialed, cx, "'totalx'");
}

#[gpui_kit::test]
fn a_search_is_stopped_or_fails_in_words(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let before = dialed.count();
    open(&view, cx, Some("total"));
    let (own, _reply) = asked(&dialed, cx, "'total'");
    click(cx, "database-search-stop");
    assert!(own.events.is_closed() && shown(cx, "database-search-stopped"));
    view.update_in(cx, |view, window, cx| {
        let input = view.search.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
    });
    press(cx, "enter");
    let (_own, reply) = asked(&dialed, cx, "'total'");
    tell(cx, &reply, Err(error(0)));
    assert!(shown(cx, "database-search-failed"));

    // Another database is another search.
    view.update(cx, |view, cx| view.search_in("compras".into(), cx));
    cx.run_until_parked();
    let (own, _reply) = asked(&dialed, cx, "[compras].sys.");
    press(cx, "escape");
    assert!(!shown(cx, "database-search-panel") && own.events.is_closed());
    disconnect(&view, cx);
    view.read_with(cx, |view, _| assert!(view.search.database.is_none()));
    assert_eq!(dialed.count(), before);
}

#[gpui_kit::test]
fn a_search_that_takes_too_long_is_stopped_and_says_it_is_not_all(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    open(&view, cx, Some("total"));
    let (own, _reply) = asked(&dialed, cx, "SET LOCK_TIMEOUT");
    cx.executor().advance_clock(super::PATIENCE);
    cx.run_until_parked();
    assert!(shown(cx, "database-search-late"));
    assert!(own.events.is_closed(), "the server goes on with it");
    // The same when someone else's lock is in its way.
    press(cx, "enter");
    let (_own, reply) = asked(&dialed, cx, "'total'");
    let locked = Message {
        number: 1222,
        ..error(0)
    };
    tell(cx, &reply, Err(locked));
    assert!(shown(cx, "database-search-late") && !shown(cx, "database-search-failed"));
    press(cx, "enter");
    let (_own, reply) = asked(&dialed, cx, "'total'");
    tell(cx, &reply, Ok(found()));
    assert!(!shown(cx, "database-search-late") && !rows(&view, cx).is_empty());
}

#[gpui_kit::test]
fn code_that_changed_opens_where_the_text_is_now_or_says_so(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let before =
        "CREATE PROCEDURE dbo.cobrar AS\r\n-- one\r\n-- two\r\nSELECT total FROM t\r\nSELECT 1";
    let without = "CREATE PROCEDURE dbo.cobrar AS\r\nSELECT 1\r\nSELECT 2";
    for (code, line, said) in [
        (before, "SELECT total FROM t", 0),
        (without, "USE [ventas]", 1),
    ] {
        open(&view, cx, Some("total"));
        let (_own, reply) = asked(&dialed, cx, "'total'");
        tell(cx, &reply, Ok(found()));
        press(cx, "up enter");
        let (_own, reply) = asked(&dialed, cx, "[ventas].sys.sql_modules");
        tell(cx, &reply, Ok(set(&[&[code, "1", "1"]])));
        let script = text(&view, cx);
        let at = view.read_with(cx, |view, cx| {
            view.query().script.editor.read(cx).cursor_position().line
        });
        assert_eq!(script.lines().nth(at as usize), Some(line));
        assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), said);
    }
}

#[gpui_kit::test]
fn a_line_of_code_opens_its_alter_there_and_runs_nothing(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    open(&view, cx, Some("total"));
    let (_own, reply) = asked(&dialed, cx, "'total'");
    tell(cx, &reply, Ok(found()));
    // The fourth line of the definition, by the keyboard.
    press(cx, "up enter");
    let (_own, reply) = asked(&dialed, cx, "[ventas].sys.sql_modules");
    let code =
        "CREATE PROCEDURE dbo.cobrar AS\r\nDECLARE @Total int;\r\n\r\nSELECT total FROM t\r\n";
    tell(cx, &reply, Ok(set(&[&[code, "1", "1"]])));
    assert!(!shown(cx, "database-search-panel"));
    let script = text(&view, cx);
    assert!(script.contains("ALTER PROCEDURE"), "{script}");
    let line = view.read_with(cx, |view, cx| {
        assert_eq!((view.active, view.queries.len()), (1, 2));
        assert_eq!(view.query().database.as_deref(), Some("ventas"));
        view.query().script.editor.read(cx).cursor_position().line
    });
    assert_eq!(
        script.lines().nth(line as usize),
        Some("SELECT total FROM t")
    );
    // The query it is in only goes to its database.
    let mut own = dialed.take_last();
    own.answer(cx, [on("ventas")]);
    assert!(own.sent.next().is_none() && server.sent.next().is_none());

    // One whose code can't be read says so, and the panel stays.
    open(&view, cx, None);
    press(cx, "enter");
    let (_own, reply) = asked(&dialed, cx, "sys.sql_modules");
    tell(cx, &reply, Ok(set(&[&["", "1", "1"]])));
    assert!(shown(cx, "database-search-panel"));
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
}

#[gpui_kit::test]
fn names_and_columns_are_shown_in_the_explorer(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    dialed.answer(cx, "sys.databases", &[&["", "ventas", "ONLINE", "1"]]);
    open(&view, cx, Some("total"));
    dialed.answer(cx, "sys.databases", &[&["", "ventas", "ONLINE", "1"]]);
    let (_own, reply) = asked(&dialed, cx, "'total'");
    tell(cx, &reply, Ok(found()));

    // The column, inside its table.
    click(cx, "database-search-row-2");
    dialed.answer(cx, "sys.databases", &[]);
    dialed.answer(
        cx,
        "[ventas].sys.tables",
        &[&["dbo", "facturas"], &["dbo", "totales"]],
    );
    dialed.answer(
        cx,
        "[ventas].sys.columns",
        &[&["dbo", "id"], &["dbo", "total"]],
    );
    assert_eq!(selected(&view, cx), Some((Kind::Column, "total".into())));
    assert!(shown(cx, "database-search-panel"));

    // The check, in its table; the names, themselves.
    click(cx, "database-search-row-3");
    assert_eq!(selected(&view, cx), Some((Kind::Table, "facturas".into())));
    click(cx, "database-search-row-0");
    assert_eq!(selected(&view, cx), Some((Kind::Table, "totales".into())));
    click(cx, "database-search-row-5");
    dialed.answer(cx, "[ventas].sys.", &[&["dbo", "cobrar"]]);
    assert_eq!(
        selected(&view, cx),
        Some((Kind::Procedure, "cobrar".into()))
    );
}

#[gpui_kit::test]
fn a_part_that_is_gone_leaves_its_table_selected(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    dialed.answer(cx, "sys.databases", &[&["", "ventas", "ONLINE", "1"]]);
    open(&view, cx, Some("total"));
    dialed.answer(cx, "sys.databases", &[]);
    let (_own, reply) = asked(&dialed, cx, "'total'");
    tell(cx, &reply, Ok(found()));
    dialed.answer(cx, "sys.databases", &[]);
    click(cx, "database-search-row-2");
    dialed.answer(cx, "[ventas].sys.tables", &[&["dbo", "facturas"]]);
    dialed.answer(cx, "[ventas].sys.columns", &[&["dbo", "id"]]);
    assert_eq!(selected(&view, cx), Some((Kind::Table, "facturas".into())));
}

#[gpui_kit::test]
fn what_is_left_out_is_said(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    open(&view, cx, Some("ss"));
    let (_own, reply) = asked(&dialed, cx, "'ss'");
    // The server found it by rules this computer doesn't have.
    let found = [
        "0",
        "code",
        "P ",
        "dbo",
        "p",
        "",
        "",
        "",
        "SELECT 'straße'",
        "",
    ];
    let names: Vec<String> = (0..500).map(|n| format!("ss{n}")).collect();
    let mut all: Vec<Vec<&str>> = vec![found.to_vec()];
    all.extend(names.iter().map(|name| {
        let row = ["0", "name", "U ", "dbo", name, "", "", "", "", ""];
        row.to_vec()
    }));
    let all: Vec<&[&str]> = all.iter().map(Vec::as_slice).collect();
    tell(cx, &reply, Ok(set(&all)));
    assert_eq!(rows(&view, cx)[1], Row::Rest { at: 0 });
    assert!(shown(cx, "database-search-more") && !shown(cx, "database-search-hidden"));
}
