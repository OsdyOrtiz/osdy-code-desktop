//! Changing a result's rows, on connections the test plays: the query's, the
//! explorer's and the ones that editing opens.

use gentle_core::sql::connection::Connection;
use gentle_core::sql::library::{Entry, History, Outcome};
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::rows::WRITTEN;
use gpui_kit::component::WindowExt as _;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{
    Context, Entity, Modifiers, MouseButton, MouseMoveEvent, Pixels, PlatformInput, Point,
    TestAppContext, VisualTestContext, Window, point, px,
};

use crate::features::database::driver::{Asked, Event, Message, OnError, Session};
use crate::features::database::query::tests::{
    Dialed, drag_header, ended, key, lost, press as click_events, start,
};
use crate::features::database::tests::{
    Server, Temp, asks, click, disconnect, error, finished, run, session, write,
};
use crate::features::database::view::{DatabaseView, RunScript};

pub(in crate::features::database) const SELECT: &str =
    "SELECT id, nombre, activo, total FROM clientes";
/// Name, type, whether it takes `NULL`, and whether the server gives it.
const COLUMNS: &[(&str, &str, bool, bool)] = &[
    ("id", "int", false, true),
    ("nombre", "nvarchar(50)", true, false),
    ("activo", "bit", true, false),
    ("total", "int", true, false),
];

type Values<'a> = &'a [&'a [Option<&'a str>]];

const ROWS: Values = &[
    &[Some("1"), Some("Ana"), Some("0"), Some("10")],
    &[Some("2"), None, Some("1"), None],
    &[Some("3"), Some("Luis"), None, Some("30")],
];

fn result(rows: Values) -> ResultSet {
    let mut set = ResultSet::new(COLUMNS.iter().map(|column| column.0.into()).collect());
    for row in rows {
        set.push(row.iter().map(|value| value.map(String::from)).collect());
    }
    set
}

/// What the server says of where the columns come from.
fn described(table: &str) -> ResultSet {
    let mut set = ResultSet::default();
    for (at, (name, kind, nullable, given)) in COLUMNS.iter().enumerate() {
        let bit = |on: bool| Some(if on { "1" } else { "0" }.to_owned());
        let text = |text: &str| Some(text.to_owned());
        set.push(vec![
            Some((at + 1).to_string()),
            bit(false),
            text(name),
            text(kind),
            None,
            bit(*nullable),
            bit(*given),
            bit(false),
            bit(!given),
            bit(false),
            None,
            text("ventas"),
            text("dbo"),
            text(table),
            text(name),
            None,
            bit(true),
        ]);
    }
    set
}

fn keys(names: &[Option<&str>]) -> ResultSet {
    let mut set = ResultSet::default();
    for name in names {
        set.push(vec![Some("U ".into()), name.map(String::from)]);
    }
    set
}

fn on(database: &str) -> Event {
    Event::Connected(Session {
        database: database.into(),
        ..session()
    })
}

/// The connection opened last.
fn opened(dialed: &Dialed) -> (Connection, Server) {
    dialed.0.borrow_mut().pop().unwrap()
}

/// Answer its next question, which contains `part`; what it asked.
fn reply(
    server: &mut Server,
    cx: &mut VisualTestContext,
    part: &str,
    answer: Result<ResultSet, Message>,
) -> String {
    let Some(Asked::Query(sql, to)) = server.sent.next() else {
        panic!("nobody asked {part}");
    };
    assert!(sql.contains(part), "{sql}");
    to.try_send(answer).unwrap();
    cx.run_until_parked();
    sql
}

/// Run `sql` on `ventas`, answered with `ROWS`.
pub(in crate::features::database) fn ran(
    view: &Entity<DatabaseView>,
    cx: &mut VisualTestContext,
    server: &mut Server,
    sql: &str,
) {
    write(view, cx, sql);
    run(view, cx);
    server.ran().unwrap();
    let batch = Event::Batch {
        at: 0,
        database: "ventas".into(),
    };
    server.answer(
        cx,
        [batch, Event::Result(result(ROWS)), ended("ventas", false)],
    );
}

/// The result of `SELECT`, being edited.
pub(in crate::features::database) fn editing(
    view: &Entity<DatabaseView>,
    cx: &mut VisualTestContext,
    dialed: &Dialed,
) {
    editing_as(view, cx, dialed, described("clientes"));
}

fn editing_as(
    view: &Entity<DatabaseView>,
    cx: &mut VisualTestContext,
    dialed: &Dialed,
    described: ResultSet,
) {
    click(cx, "database-edit");
    let (to, mut own) = opened(dialed);
    assert_eq!(to.database, "ventas");
    own.answer(cx, [on("ventas")]);
    let asked = reply(&mut own, cx, "describe_first_result_set", Ok(described));
    assert!(asked.contains(SELECT));
    reply(&mut own, cx, "is_primary_key", Ok(keys(&[Some("id")])));
    assert!(own.events.is_closed(), "its connection stays open");
    assert!(shown(cx, "database-edit-add"));
    let _ = view;
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// Type over a cell, and leave it with Enter.
pub(in crate::features::database) fn type_over(
    cx: &mut VisualTestContext,
    cell: &'static str,
    text: &str,
) {
    click(cx, cell);
    cx.simulate_input(text);
    press(cx, "enter");
}

/// The values the grid shows, row by row, `NULL` for one and nothing for a
/// column's default.
fn grid(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Vec<Vec<String>> {
    view.read_with(cx, |view, cx| {
        let grid = view.query().results.grid().unwrap().read(cx).delegate();
        let value = |row, column| grid.value(row, column + 1).map(str::to_owned);
        (0..)
            .map_while(|row| {
                (0..COLUMNS.len())
                    .map(|column| value(row, column))
                    .collect()
            })
            .collect()
    })
}

fn pending(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| view.work(cx).changes)
}

fn history(temp: &Temp) -> Vec<Entry> {
    let file = temp.connections().with_file_name("database-history.json");
    let json = std::fs::read_to_string(file).unwrap_or("[]".into());
    History::parse(&json).unwrap().entries().to_vec()
}

/// The dialog with the script, and its connection.
fn review(cx: &mut VisualTestContext, dialed: &Dialed) -> Server {
    click(cx, "database-edit-review");
    assert!(asks(cx));
    let (to, own) = opened(dialed);
    assert_eq!(to.database, "ventas");
    own.answer(cx, [on("ventas")]);
    own
}

fn written() -> Event {
    Event::Message(Message {
        text: WRITTEN.into(),
        number: 0,
        severity: 0,
        error: false,
        ..error(0)
    })
}

/// The script that was sent, whole.
fn sent(own: &mut Server) -> String {
    let Some(Asked::Run(batches, on_error)) = own.sent.next() else {
        panic!("nothing ran");
    };
    assert_eq!(on_error, OnError::Stop);
    assert_eq!(batches.len(), 1);
    batches[0].sql.clone()
}

#[gpui_kit::test]
fn only_what_changed_is_written_on_a_connection_of_its_own(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    // The editor's text isn't what ran any more.
    write(&view, cx, "SELECT 'otra cosa'");
    let dials = dialed.count();
    editing(&view, cx, &dialed);
    assert_eq!(dialed.count(), dials, "the explorer's is the only one left");

    type_over(cx, "database-cell-0-2", "Eva");
    // Typed and put back as it was: no change.
    type_over(cx, "database-cell-2-4", "31");
    type_over(cx, "database-cell-2-4", "30");
    click(cx, "database-row-1");
    press(cx, "delete");
    click(cx, "database-edit-add");
    cx.simulate_input("Nora");
    press(cx, "enter");
    assert_eq!(pending(&view, cx), 1);
    assert_eq!(
        grid(&view, cx),
        [
            ["1", "Eva", "0", "10"],
            ["2", "NULL", "1", "NULL"],
            ["3", "Luis", "NULL", "30"],
            ["", "Nora", "", ""],
        ]
    );

    // The query moves meanwhile: the script doesn't.
    view.update(cx, |view, cx| {
        let id = view.query().id;
        view.run_quietly(id, "USE [master]", cx);
    });
    server.ran().unwrap();
    server.answer(cx, [ended("master", false)]);

    let mut own = review(cx, &dialed);
    assert!(own.sent.next().is_none(), "it ran by itself");
    // Enter is Cancel's.
    press(cx, "enter");
    assert!(own.sent.next().is_none() && !asks(cx));
    let mut own = review(cx, &dialed);
    click(cx, "database-form-run");
    let script = sent(&mut own);
    assert!(script.contains("UPDATE [ventas].[dbo].[clientes]\nSET [nombre] = N'Eva'"));
    assert!(script.contains("DELETE FROM") && script.contains("[id] = 2"));
    assert!(script.contains("INSERT INTO") && script.contains("N'Nora'"));
    assert!(
        !script.contains("[id] = 3") && !script.contains("30"),
        "{script}"
    );
    assert!(server.sent.next().is_none(), "on the query's connection");

    own.answer(cx, [Event::Affected(1), written(), finished(false)]);
    // What gave the result, again and there.
    let new: Values = &[
        &[Some("1"), Some("EVA"), Some("0"), Some("10")],
        &[Some("9"), Some("Nora"), Some("1"), Some("0")],
    ];
    let again = reply(&mut own, cx, "SELECT", Ok(result(new)));
    assert_eq!(again.trim_end(), SELECT);
    assert!(!asks(cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(own.events.is_closed());
    assert_eq!(
        grid(&view, cx),
        [["1", "EVA", "0", "10"], ["9", "Nora", "1", "0"]]
    );
    assert_eq!(pending(&view, cx), 0);
    assert!(shown(cx, "database-edit-add"), "still editing");
    let kept = &history(&temp)[0];
    assert_eq!((&kept.sql, &*kept.database), (&script, "ventas"));
    assert_eq!(kept.outcome, Outcome::Done { rows: Some(1) });
}

#[gpui_kit::test]
fn what_is_not_compared_is_told_before_running(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-0-2", "Eva");
    let _own = review(cx, &dialed);
    assert!(!shown(cx, "database-form-unchecked"));
    press(cx, "escape");
    click(cx, "database-edit-discard");
    ran(&view, cx, &mut server, SELECT);
    let mut with_xml = described("clientes");
    with_xml.rows[3][3] = Some("xml".into());
    editing_as(&view, cx, &dialed, with_xml);
    type_over(cx, "database-cell-0-2", "Eva");
    let _own = review(cx, &dialed);
    assert!(shown(cx, "database-form-unchecked"));
    assert!(!shown(cx, "database-form-unseen"));
}

#[gpui_kit::test]
fn the_columns_that_were_not_in_the_result_are_told_before_running(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    click(cx, "database-edit");
    let (_, mut own) = opened(&dialed);
    own.answer(cx, [on("ventas")]);
    let table = described("clientes");
    reply(&mut own, cx, "describe_first_result_set", Ok(table));
    let mut key = keys(&[Some("id")]);
    key.push(vec![Some("U ".into()), None, Some("notas".into())]);
    reply(&mut own, cx, "is_primary_key", Ok(key));
    click(cx, "database-row-1");
    press(cx, "delete");
    let _own = review(cx, &dialed);
    assert!(shown(cx, "database-form-unseen"));
    assert!(!shown(cx, "database-form-unchecked"));
}

#[gpui_kit::test]
fn the_script_to_review_has_the_room_there_is(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-0-2", "Eva");
    let _own = review(cx, &dialed);
    let tall = cx.debug_bounds("database-form-script").unwrap().size.height;
    assert!(tall > gpui_kit::px(330.), "{tall}");
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(700.), gpui_kit::px(420.)));
    cx.run_until_parked();
    let low = cx.debug_bounds("database-form-script").unwrap().size.height;
    assert!(low >= gpui_kit::px(110.) && low < tall, "{low}");
    let run = cx.debug_bounds("database-form-run").unwrap();
    assert!(
        run.bottom() <= gpui_kit::px(420.),
        "Run is out of the window"
    );
}

#[gpui_kit::test]
fn a_failed_run_keeps_the_changes_and_a_lost_one_says_it_is_not_known(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-0-2", "Eva");
    let changed = grid(&view, cx);

    let mut own = review(cx, &dialed);
    click(cx, "database-form-run");
    let script = sent(&mut own);
    own.answer(cx, [Event::Message(error(0)), finished(true)]);
    assert!(asks(cx), "the error shows in it");
    assert!(own.sent.next().is_none(), "it asked for the rows again");
    click(cx, "database-form-close");
    assert_eq!((pending(&view, cx), grid(&view, cx)), (1, changed.clone()));
    assert!(!shown(cx, "database-edit-refresh"));
    assert_eq!(history(&temp)[0].outcome, Outcome::Failed { number: 208 });

    // A trigger's error that stopped nothing.
    let mut own = review(cx, &dialed);
    click(cx, "database-form-run");
    assert_eq!(sent(&mut own), script);
    own.answer(cx, [lost()]);
    assert!(shown(cx, "database-form-gone"));
    click(cx, "database-form-close");
    assert_eq!((pending(&view, cx), grid(&view, cx)), (1, changed));
    assert!(shown(cx, "database-edit-refresh"));
    assert_eq!(history(&temp)[0].outcome, Outcome::Lost);
    // Writing it twice could add twice.
    click(cx, "database-edit-review");
    assert!(!asks(cx));

    // What the server has takes the place of the changes, once agreed.
    click(cx, "database-edit-refresh");
    assert!(asks(cx));
    press(cx, "escape");
    assert_eq!(pending(&view, cx), 1);
    click(cx, "database-edit-refresh");
    click(cx, "database-form-yes");
    let (_, mut own) = opened(&dialed);
    own.answer(cx, [on("ventas")]);
    reply(&mut own, cx, SELECT, Ok(result(ROWS)));
    assert_eq!(grid(&view, cx)[0][1], "Ana");
    assert_eq!(pending(&view, cx), 0);
    assert!(!shown(cx, "database-edit-refresh"));
}

#[gpui_kit::test]
fn an_error_that_undid_nothing_is_not_a_failure(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-0-2", "Eva");
    let mut own = review(cx, &dialed);
    click(cx, "database-form-run");
    sent(&mut own);
    own.answer(cx, [Event::Message(error(0)), written(), finished(true)]);
    assert_eq!(pending(&view, cx), 0);
    // Other columns: the grid can't take them.
    reply(
        &mut own,
        cx,
        "SELECT",
        Ok(ResultSet::new(vec!["otra".into()])),
    );
    assert!(asks(cx), "what the trigger said is still to be read");
    click(cx, "database-form-close");
    assert!(shown(cx, "database-edit-refresh"));
    assert_eq!(grid(&view, cx)[0][1], "Ana", "outdated, and said so");
}

#[gpui_kit::test]
fn what_cannot_be_edited_says_why(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    let refused = |cx: &mut VisualTestContext| {
        assert!(!shown(cx, "database-edit-add"));
        shown(cx, "database-edit-refused")
    };
    ran(&view, cx, &mut server, "SELECT 1; SELECT 2");
    let dials = dialed.count();
    click(cx, "database-edit");
    assert!(refused(cx));
    assert_eq!(dialed.count(), dials, "nothing to ask");

    // On another database than the query's.
    ran(&view, cx, &mut server, SELECT);
    click(cx, "database-edit");
    let (_, mut own) = opened(&dialed);
    own.answer(cx, [on("master")]);
    assert!(refused(cx) && own.sent.next().is_none_or(|_| own.events.is_closed()));
    // Off, and on again.
    click(cx, "database-edit");
    assert!(!shown(cx, "database-edit-refused"));

    for (table, names) in [("clientes", &[None][..]), ("clientes", &[Some("otra")])] {
        click(cx, "database-edit");
        let (_, mut own) = opened(&dialed);
        own.answer(cx, [on("ventas")]);
        reply(&mut own, cx, "describe_first", Ok(described(table)));
        reply(&mut own, cx, "is_primary_key", Ok(keys(names)));
        assert!(refused(cx));
        click(cx, "database-edit");
    }
    click(cx, "database-edit");
    let (_, mut own) = opened(&dialed);
    own.answer(cx, [on("ventas")]);
    reply(&mut own, cx, "describe_first", Err(error(0)));
    assert!(refused(cx));
    // Another run starts without it.
    ran(&view, cx, &mut server, SELECT);
    assert!(!shown(cx, "database-edit-refused"));
}

#[gpui_kit::test]
fn cells_are_edited_as_in_a_spreadsheet(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    // Without editing, typing does nothing.
    click(cx, "database-cell-0-2");
    cx.simulate_input("x");
    assert!(!shown(cx, "database-cell-input"));
    editing(&view, cx, &dialed);

    click(cx, "database-cell-0-2");
    press(cx, "enter");
    assert!(shown(cx, "database-cell-input"));
    cx.simulate_input(" María");
    press(cx, "tab");
    assert!(!shown(cx, "database-cell-input"));
    // Tab went to the bit, where Enter turns it: 0, 1, NULL.
    press(cx, "enter");
    assert_eq!(grid(&view, cx)[0], ["1", "Ana María", "1", "10"]);
    press(cx, "enter");
    assert_eq!(grid(&view, cx)[0][2], "NULL");
    // Esc leaves the cell as it was.
    press(cx, "right");
    cx.simulate_input("99");
    press(cx, "escape");
    assert_eq!(grid(&view, cx)[0][3], "10");
    // ↓ keeps it and goes on.
    cx.simulate_input("99");
    press(cx, "down");
    cx.simulate_input("7");
    press(cx, "enter");
    assert_eq!(
        (&*grid(&view, cx)[0][3], &*grid(&view, cx)[1][3]),
        ("99", "7")
    );

    // A text emptied is an empty text; a number, NULL.
    click(cx, "database-cell-2-2");
    press(cx, key("cmd-backspace", "ctrl-backspace"));
    assert_eq!(grid(&view, cx)[2][1], "NULL");
    // Opened and left: still NULL.
    press(cx, "enter enter");
    assert_eq!(grid(&view, cx)[2][1], "NULL");
    click(cx, "database-cell-2-2");
    cx.simulate_input("a");
    press(cx, "backspace enter");
    assert_eq!(grid(&view, cx)[2][1], "");
    click(cx, "database-cell-2-4");
    cx.simulate_input("1");
    press(cx, "backspace enter");
    assert_eq!(grid(&view, cx)[2][3], "NULL");

    // The server's column takes nothing, and says so.
    click(cx, "database-cell-0-1");
    cx.simulate_input("8");
    assert!(!shown(cx, "database-cell-input"));
    assert_eq!(grid(&view, cx)[0][0], "1");

    // Deleted, and back.
    click(cx, "database-row-0");
    press(cx, "delete");
    let deleted = |cx: &VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let grid = view.query().results.grid().unwrap().read(cx).delegate();
            grid.edits.as_ref().unwrap().changes.counts().deleted
        })
    };
    assert_eq!(deleted(cx), 1);
    press(cx, "delete");
    assert_eq!(deleted(cx), 0);

    click(cx, "database-edit-discard");
    assert!(asks(cx), "there are several");
    click(cx, "database-form-yes");
    assert_eq!(grid(&view, cx)[0], ["1", "Ana", "0", "10"]);
    assert_eq!(pending(&view, cx), 0);
}

#[gpui_kit::test]
fn an_accent_being_composed_opens_the_cell_with_it(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler as _;

    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    let accepts = |cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, cx| view.accepts_text_input(window, cx))
    };
    click(cx, "database-cell-0-2");
    assert!(!accepts(cx), "nothing is edited");
    editing(&view, cx, &dialed);
    click(cx, "database-cell-0-2");
    assert!(accepts(cx));
    // As the system tells it: the accent alone, and then the letter with it.
    view.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "´", Some(1..1), window, cx);
        assert!(view.marked_text_range(window, cx).is_some());
        view.replace_text_in_range(None, "á", window, cx);
    });
    cx.run_until_parked();
    assert!(shown(cx, "database-cell-input"));
    cx.simulate_input("rbol");
    press(cx, "enter");
    assert_eq!(grid(&view, cx)[0][1], "árbol");

    // Given up, it changes nothing.
    click(cx, "database-cell-1-2");
    view.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "´", Some(1..1), window, cx);
        view.replace_and_mark_text_in_range(None, "", None, window, cx);
    });
    press(cx, "escape");
    assert_eq!(grid(&view, cx)[1][1], "NULL");
    // A bit and the server's column take no text.
    for cell in ["database-cell-0-1", "database-cell-0-3"] {
        click(cx, cell);
        assert!(!accepts(cx), "{cell}");
    }
}

#[gpui_kit::test]
fn a_problem_is_shown_at_its_cell_before_anything_is_sent(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-2-4", "treinta");
    click(cx, "database-cell-0-1");
    let dials = dialed.count();
    click(cx, "database-edit-review");
    assert!(!asks(cx) && shown(cx, "database-edit-note"));
    assert_eq!(dialed.count(), dials, "it connected");
    let at = view.read_with(cx, |view, cx| {
        view.query()
            .results
            .grid()
            .unwrap()
            .read(cx)
            .selected_cell()
    });
    assert_eq!(at, Some((2, 4)));
}

#[gpui_kit::test]
fn changes_not_written_are_asked_about(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    write(&view, cx, "");
    type_over(cx, "database-cell-0-2", "Eva");

    click(cx, "database-query-close-0");
    assert!(asks(cx), "closing");
    press(cx, "escape");
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    assert!(asks(cx), "running");
    press(cx, "escape");
    assert_eq!(server.ran(), None);
    assert!(view.read_with(cx, |view, cx| !view.at_stake(cx).is_empty()));
    disconnect(&view, cx);
    assert!(asks(cx), "disconnecting");
    press(cx, "escape");
    click(cx, "database-edit");
    assert!(asks(cx), "leaving");
    press(cx, "escape");
    assert_eq!(pending(&view, cx), 1);

    run(&view, cx);
    click(cx, "database-run-anyway");
    assert!(server.ran().is_some());
    assert_eq!(pending(&view, cx), 0);
    server.answer(cx, [ended("ventas", false)]);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-0-2", "Eva");
    disconnect(&view, cx);
    press(cx, "enter");
    assert_eq!(pending(&view, cx), 0);
}

#[gpui_kit::test]
fn a_question_about_changes_shows_them(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-0-2", "Eva");
    type Ask = fn(&mut DatabaseView, &mut Window, &mut Context<DatabaseView>);
    let questions: [Ask; 3] = [
        |view, window, cx| view.run_script(&RunScript, window, cx),
        |view, window, cx| view.disconnect(window, cx),
        |view, window, cx| view.close_query(view.query().id, window, cx),
    ];
    for ask in questions {
        click(cx, "database-results-toggle");
        assert!(!shown(cx, "database-results"));
        view.update_in(cx, ask);
        cx.run_until_parked();
        assert!(asks(cx) && shown(cx, "database-results"));
        press(cx, "escape");
    }
}

#[gpui_kit::test]
fn the_filter_and_the_copies_see_the_changes(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    let filter = |cx: &mut VisualTestContext, text: &str| {
        click(cx, "database-filter");
        press(cx, "escape");
        click(cx, "database-filter");
        cx.simulate_input(text);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
    };
    filter(cx, "luis");
    assert_eq!(grid(&view, cx).len(), 1);
    type_over(cx, "database-cell-0-2", "Zoe");
    assert_eq!(grid(&view, cx)[0][1], "Zoe", "its row went away");
    filter(cx, "ana");
    let names: Vec<_> = grid(&view, cx)
        .into_iter()
        .map(|row| row[1].clone())
        .collect();
    assert_eq!(names, ["Ana", "Zoe"]);
    click(cx, "database-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some("id\tnombre\tactivo\ttotal\n1\tAna\t0\t10\n3\tZoe\tNULL\t30")
    );
    // The menu's Copy row.
    let cell = cx.debug_bounds("database-cell-1-2").unwrap().center();
    cx.simulate_mouse_down(cell, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(cell, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    press(cx, "down down enter");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("3\tZoe\tNULL\t30"));
}

#[gpui_kit::test]
fn what_is_typed_goes_to_its_column_once_moved_and_sorted(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    // One change from before.
    type_over(cx, "database-cell-0-2", "Eva");
    // Moved with a cell open: what was typed is its column's.
    click(cx, "database-cell-2-4");
    cx.simulate_input("31");
    drag_header(cx, "database-header-4", "database-header-1");
    assert!(shown(cx, "database-cell-input"));
    press(cx, "enter");
    assert_eq!(
        grid(&view, cx),
        [
            ["10", "1", "Eva", "0"],
            ["NULL", "2", "NULL", "1"],
            ["31", "3", "Luis", "NULL"],
        ]
    );
    // By name, down. The values are the result's: Luis, Ana (Eva now), NULL.
    click(cx, "database-header-3");
    click(cx, "database-header-3");
    let names = |cx: &mut VisualTestContext| -> Vec<_> {
        let rows = grid(&view, cx).into_iter();
        rows.map(|row| row[2].clone()).collect()
    };
    assert_eq!(names(cx), ["Luis", "Eva", "NULL"]);
    // Its row stays as it is typed in, and new ones go last.
    type_over(cx, "database-cell-0-3", "Aarón");
    assert_eq!(names(cx), ["Aarón", "Eva", "NULL"]);
    click(cx, "database-edit-add");
    // Its first cell that takes a value, as the grid has them.
    cx.simulate_input("44");
    press(cx, "tab tab");
    // Over the key, which the server gives.
    cx.simulate_input("Nora");
    press(cx, "enter");
    assert_eq!(grid(&view, cx)[3], ["44", "", "Nora", ""]);
    click(cx, "database-header-1");
    assert_eq!(names(cx), ["NULL", "Eva", "Aarón", "Nora"]);
    click(cx, "database-row-0");
    press(cx, "delete");

    let mut own = review(cx, &dialed);
    click(cx, "database-form-run");
    let script = sent(&mut own);
    let flat = script.split_whitespace().collect::<Vec<_>>().join(" ");
    let holds = |part: &str| assert!(flat.contains(part), "{part}: {script}");
    holds("SET [nombre] = N'Eva' WHERE [id] = 1");
    holds("SET [nombre] = N'Aarón', [total] = 31 WHERE [id] = 3");
    holds("[id] = 2");
    holds("([nombre], [total])");
    holds("N'Nora', 44");

    // The rows read again keep the order of both.
    own.answer(cx, [Event::Affected(1), written(), finished(false)]);
    let new: Values = &[
        &[Some("1"), Some("Eva"), Some("0"), Some("10")],
        &[Some("3"), Some("Aarón"), None, Some("31")],
        &[Some("4"), Some("Nora"), None, Some("1")],
    ];
    reply(&mut own, cx, "SELECT", Ok(result(new)));
    assert_eq!(names(cx), ["Nora", "Eva", "Aarón"]);
}

/// What lands after the grid is painted and before the press.
#[derive(Clone, Copy, Debug)]
enum Lands {
    Sort,
    Filter,
    Move,
}

/// The center of something drawn.
fn center(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    cx.debug_bounds(selector).unwrap().center()
}

/// Press `over` as it is painted, once `lands` already changed what the grid
/// has there, in one go: nothing is painted in between.
fn press_late(
    view: &Entity<DatabaseView>,
    cx: &mut VisualTestContext,
    lands: Lands,
    over: &'static str,
    button: MouseButton,
    clicks: usize,
) {
    let at = center(cx, over);
    let (name, last) = (
        center(cx, "database-header-2"),
        center(cx, "database-header-4"),
    );
    cx.update(|window, cx| {
        let mut send = |event| {
            window.dispatch_event(event, cx);
        };
        match lands {
            // The third click: the result's own order, at once.
            Lands::Sort => click_events(name, MouseButton::Left, 1)
                .into_iter()
                .for_each(&mut send),
            Lands::Move => {
                let [down, _] = click_events(name, MouseButton::Left, 1);
                let end = last + point(px(6.), px(0.));
                let [_, up] = click_events(end, MouseButton::Left, 1);
                let to = |position| {
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    })
                };
                let near = name + point(px(6.), px(0.));
                for event in [down, to(near), to(end), to(end), up] {
                    send(event);
                }
            }
            Lands::Filter => view.update(cx, |view, cx| {
                let results = &view.query().results;
                let (id, at) = (view.query().id, results.shown);
                let field = results.filter_field().unwrap();
                field.update(cx, |field, cx| field.set_value("", window, cx));
                view.look_for_rows(id, at, cx);
            }),
        }
        for count in 1..=clicks {
            for event in click_events(at, button, count) {
                window.dispatch_event(event, cx);
            }
        }
    });
    cx.run_until_parked();
}

/// What is pressed is the row and the column that were painted there.
#[gpui_kit::test]
fn a_press_is_for_what_was_painted_whatever_the_grid_has_by_then(cx: &mut TestAppContext) {
    use MouseButton::{Left, Right};
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    let set_null = "down down down down down down down enter";
    let cell = "database-cell-0-2";
    let row = "database-row-0";
    let luis = "WHERE [id] = 3";
    let (sort, filter, moved) = (Lands::Sort, Lands::Filter, Lands::Move);
    // The pressed row is Luis's, painted first; Ana's has its place by then.
    let cases = [
        (sort, cell, Right, 1, set_null, "", "= NULL WHERE [id] = 3"),
        (sort, cell, Right, 1, "up enter", "", "DELETE"),
        (sort, row, Right, 1, "down enter", "", "DELETE"),
        (sort, cell, Left, 1, "", "Zoe", "= N'Zoe' WHERE [id] = 3"),
        (sort, cell, Left, 2, "", " X", "= N'Luis X' WHERE [id] = 3"),
        (sort, row, Left, 1, "delete", "", "DELETE"),
        (filter, cell, Right, 1, set_null, "", "= NULL WHERE"),
        (filter, row, Right, 1, "down enter", "", "DELETE"),
        (filter, cell, Left, 2, "", " X", "= N'Luis X' WHERE"),
        (
            moved,
            cell,
            Left,
            2,
            "",
            " X",
            "SET [nombre] = N'Luis X' WHERE",
        ),
        (
            moved,
            cell,
            Right,
            1,
            set_null,
            "",
            "SET [nombre] = NULL WHERE",
        ),
    ];
    for (lands, over, button, clicks, keys, text, expected) in cases {
        let case = format!("{lands:?} {over} {button:?} {clicks} {keys}{text}");
        ran(&view, cx, &mut server, SELECT);
        editing(&view, cx, &dialed);
        match lands {
            Lands::Filter => {
                click(cx, "database-filter");
                cx.simulate_input("luis");
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(500));
                cx.run_until_parked();
            }
            // By name, down: Luis, Ana, NULL.
            Lands::Sort | Lands::Move => {
                click(cx, "database-header-2");
                click(cx, "database-header-2");
            }
        }
        assert_eq!(grid(&view, cx)[0][1], "Luis", "{case}");
        press_late(&view, cx, lands, over, button, clicks);
        if !keys.is_empty() {
            press(cx, keys);
        }
        if !text.is_empty() {
            cx.simulate_input(text);
            press(cx, "enter");
        }
        assert_eq!(pending(&view, cx), 1, "{case}");
        let mut own = review(cx, &dialed);
        click(cx, "database-form-run");
        let script = sent(&mut own);
        let flat = script.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains(expected), "{case}: {script}");
        assert!(
            flat.contains(luis) || expected == "DELETE",
            "{case}: {script}"
        );
        assert!(flat.contains("[id] = 3"), "{case}: {script}");
        for other in ["[id] = 1", "[id] = 2"] {
            assert!(!flat.contains(other), "{case}: {script}");
        }
        own.answer(cx, [Event::Message(error(0)), finished(true)]);
        click(cx, "database-form-close");
        click(cx, "database-edit-discard");
    }

    // Undoing a cell, and a row.
    for (over, keys) in [(cell, "up up up enter"), (row, "down down enter")] {
        ran(&view, cx, &mut server, SELECT);
        editing(&view, cx, &dialed);
        type_over(cx, "database-cell-0-2", "Eva");
        type_over(cx, "database-cell-2-2", "Leo");
        click(cx, "database-header-2");
        click(cx, "database-header-2");
        press_late(&view, cx, Lands::Sort, over, Right, 1);
        press(cx, keys);
        let names: Vec<_> = grid(&view, cx).iter().map(|row| row[1].clone()).collect();
        assert_eq!(names, ["Eva", "NULL", "Luis"], "{over}");
        click(cx, "database-edit-discard");
    }
}

/// A menu opened on a row that isn't there any more, as other rows took their
/// place.
#[gpui_kit::test]
fn a_menu_of_rows_read_before_does_nothing_to_the_new_ones(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    for (over, keys) in [
        ("database-cell-0-2", "up enter"),
        ("database-cell-0-2", "down enter"),
        ("database-row-0", "down enter"),
    ] {
        ran(&view, cx, &mut server, SELECT);
        editing(&view, cx, &dialed);
        type_over(cx, "database-cell-0-2", "Eva");
        let mut own = review(cx, &dialed);
        click(cx, "database-form-run");
        sent(&mut own);
        own.answer(cx, [Event::Affected(1), written(), finished(false)]);
        reply(&mut own, cx, "SELECT", Err(error(0)));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        if asks(cx) {
            click(cx, "database-form-close");
        }
        click(cx, "database-edit-refresh");
        let (_, mut own) = opened(&dialed);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into()));
        let at = center(cx, over);
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        own.answer(cx, [on("ventas")]);
        let new: Values = &[&[Some("9"), Some("Otra"), Some("0"), Some("1")]];
        reply(&mut own, cx, SELECT, Ok(result(new)));
        press(cx, keys);
        assert_eq!(pending(&view, cx), 0, "{over} {keys}");
        assert_eq!(grid(&view, cx), [["9", "Otra", "0", "1"]]);
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("before"));
    }
}

#[gpui_kit::test]
fn rows_read_again_come_filtered_and_sorted_at_once(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-0-2", "Eva");
    click(cx, "database-header-1");
    click(cx, "database-header-1");
    click(cx, "database-filter");
    cx.simulate_input("a");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    let mut own = review(cx, &dialed);
    click(cx, "database-form-run");
    sent(&mut own);
    own.answer(cx, [Event::Affected(1), written(), finished(false)]);
    let new: Values = &[
        &[Some("1"), Some("Eva"), Some("0"), Some("10")],
        &[Some("2"), Some("Luis"), Some("0"), Some("20")],
        &[Some("3"), Some("Ana"), Some("0"), Some("30")],
    ];
    reply(&mut own, cx, "SELECT", Ok(result(new)));
    // No time went by.
    assert_eq!(
        grid(&view, cx),
        [["3", "Ana", "0", "30"], ["1", "Eva", "0", "10"]]
    );
}

#[gpui_kit::test]
fn a_problem_is_shown_at_its_cell_once_moved_and_sorted(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    drag_header(cx, "database-header-4", "database-header-1");
    click(cx, "database-header-2");
    click(cx, "database-header-2");
    type_over(cx, "database-cell-0-1", "treinta");
    click(cx, "database-cell-2-2");
    click(cx, "database-edit-review");
    assert!(!asks(cx) && shown(cx, "database-edit-note"));
    let at = view.read_with(cx, |view, cx| {
        let grid = view.query().results.grid().unwrap().read(cx);
        (grid.selected_cell(), view.selected_cell(cx))
    });
    let cell = (gentle_core::sql::rows::Row::Shown(2), Some(3));
    assert_eq!(at, (Some((0, 1)), Some(cell)));
}

#[gpui_kit::test]
fn the_script_does_not_run_on_another_database_and_production_asks(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-0-2", "Eva");
    click(cx, "database-edit-review");
    let (_, mut own) = opened(&dialed);
    own.answer(cx, [on("master")]);
    assert!(shown(cx, "database-form-gone"));
    click(cx, "database-form-run");
    assert!(own.sent.next().is_none());
    click(cx, "database-form-close");

    // Marked as production since it was read.
    view.update(cx, |view, cx| {
        let marked = crate::features::database::tests::connection(true);
        view.select(&marked, cx);
    });
    let mut own = review(cx, &dialed);
    click(cx, "database-form-run");
    assert!(own.sent.next().is_none(), "it didn't ask");
    click(cx, "database-form-yes");
    sent(&mut own);
    // Notices are for what the person can't see here.
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 0);
}
