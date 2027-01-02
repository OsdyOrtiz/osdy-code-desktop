//! The server's activity over connections the test plays: when it asks, what
//! it shows and, above all, whom it cuts.

use std::time::Duration;

use gentle_core::sql::results::ResultSet;
use gpui_kit::component::WindowExt as _;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};

use crate::features::database::driver::{Asked, Event, Message, Session};
use crate::features::database::query::tests::{Dialed, lost, start};
use crate::features::database::tests::{Server, Temp, asks, click, error, session};
use crate::features::database::view::DatabaseView;

const COLUMNS: [&str; 25] = [
    "complete",
    "now",
    "session_id",
    "login_name",
    "host_name",
    "program_name",
    "database",
    "login_time",
    "is_user",
    "own",
    "running",
    "command",
    "done",
    "seconds",
    "wait_type",
    "wait",
    "blocker",
    "resource",
    "in_transaction",
    "since",
    "since_age",
    "log",
    "statement",
    "batch",
    "batch_length",
];

/// A session of the answer, to change by column.
#[derive(Clone)]
struct Row([Option<String>; 25]);

fn who(id: i32, login: &str) -> Row {
    let values = [
        "1",
        "2026-12-14 10:42:15",
        &id.to_string(),
        login,
        "APP-02",
        "Portal de clientes",
        "ventas",
        "2026-12-14T08:00:11.430",
        "1",
        "0",
        "1",
        "SELECT",
        "0",
        "12",
        "",
        "",
        "",
        "",
        "0",
        "",
        "",
        "",
        "",
        "SELECT 1",
        "8",
    ];
    Row(values.map(|value| (!value.is_empty()).then(|| value.to_owned())))
}

impl Row {
    fn with(mut self, values: &[(&str, &str)]) -> Self {
        for (column, value) in values {
            let at = COLUMNS.iter().position(|name| name == column).unwrap();
            self.0[at] = (*value != "NULL").then(|| (*value).to_owned());
        }
        self
    }

    /// Waiting for `blocker` to change an object of database 6.
    fn waiting(self, blocker: i32, seconds: u64, object: i32) -> Self {
        self.with(&[
            ("blocker", &blocker.to_string()),
            ("wait", &seconds.to_string()),
            ("seconds", &seconds.to_string()),
            ("wait_type", "LCK_M_U"),
            (
                "resource",
                &format!("objectlock lockPartition=0 objid={object} subresource=FULL dbid=6 id=lock1 mode=IX associatedObjectId={object}"),
            ),
        ])
    }

    /// Doing nothing since 431 seconds ago, with a transaction open.
    fn forgotten(self) -> Self {
        self.with(&[
            ("running", "0"),
            ("command", "NULL"),
            ("seconds", "431"),
            ("in_transaction", "1"),
            ("since", "2026-12-14 10:33:48"),
            ("since_age", "507"),
            ("log", "19293798"),
            (
                "batch",
                "BEGIN TRAN;\n\nUPDATE dbo.Facturas\nSET Estado = 'Anulada'",
            ),
        ])
    }

    fn own(self, id: i32) -> Self {
        self.with(&[
            ("session_id", &id.to_string()),
            ("own", "1"),
            ("host_name", "MAC"),
            ("program_name", "Osdy Code"),
        ])
    }
}

fn answer(rows: &[Row]) -> ResultSet {
    let mut set = ResultSet::new(COLUMNS.map(String::from).to_vec());
    rows.iter().for_each(|row| set.push(row.0.to_vec()));
    set
}

fn names(all: &[(i32, &str)]) -> ResultSet {
    let columns = [
        "database_id",
        "hobt_id",
        "object_id",
        "schema",
        "name",
        "index",
    ];
    let mut set = ResultSet::new(columns.map(String::from).to_vec());
    for (object, name) in all {
        let row = ["6", "", &object.to_string(), "dbo", name, ""];
        set.push(
            row.map(|value| (!value.is_empty()).then(|| value.to_owned()))
                .to_vec(),
        );
    }
    set
}

fn held(objects: &[i32]) -> ResultSet {
    let mut set = ResultSet::new(vec!["database_id".into(), "object_id".into()]);
    for object in objects {
        set.push(vec![Some("6".into()), Some(object.to_string())]);
    }
    set
}

fn after(session: Option<i32>, command: &str, done: &str) -> ResultSet {
    let columns = ["complete", "session_id", "command", "done"];
    let mut set = ResultSet::new(columns.map(String::from).to_vec());
    set.push(vec![
        Some("1".into()),
        session.map(|id| id.to_string()),
        (!command.is_empty()).then(|| command.into()),
        (!done.is_empty()).then(|| done.into()),
    ]);
    set
}

/// 71 forgot a transaction and stops 83, which stops 97; the query's (51), the
/// explorer's (58) and this page's (59) are the app's.
fn blocked() -> Vec<Row> {
    vec![
        who(71, "rlopez").forgotten(),
        who(83, "svc_portal").waiting(71, 372, 700),
        who(97, "svc_portal").waiting(83, 280, 701),
        who(105, "reportes"),
        who(0, "sa").own(51),
        who(0, "sa").own(58),
        who(0, "sa").own(59),
    ]
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn wait(cx: &mut VisualTestContext, seconds: u64) {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}

/// The next thing asked on the page's connection, if any.
fn asked(own: &mut Server) -> Option<String> {
    match own.sent.next()? {
        Asked::Query(sql, to) => {
            // Left without an answer, as by a server that hangs.
            std::mem::forget(to);
            Some(sql)
        }
        Asked::Run(..) => panic!("a script"),
    }
}

fn reply(
    own: &mut Server,
    cx: &mut VisualTestContext,
    part: &str,
    answer: Result<ResultSet, Message>,
) -> String {
    let Some(Asked::Query(sql, to)) = own.sent.next() else {
        panic!("nobody asked {part}");
    };
    assert!(sql.contains(part), "{sql}");
    assert!(own.sent.next().is_none(), "two questions at once");
    to.try_send(answer).unwrap();
    cx.run_until_parked();
    sql
}

const SESSIONS: &str = "AS in_transaction";
const NAMES: &str = "@found TABLE";
const HELD: &str = "dm_tran_locks";
const CUT: &str = "r.percent_complete) AS done\nFROM (SELECT 1 AS one)";

fn signed(id: i32) -> Event {
    Event::Connected(Session { id, ..session() })
}

/// The page, with its connection signed in and nothing answered yet.
fn page<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
    production: bool,
) -> (Entity<DatabaseView>, &'a mut VisualTestContext, Server) {
    let (view, cx, server, dialed) = start(cx, temp);
    std::mem::forget(server);
    if production {
        view.update(cx, |view, _| {
            view.link_connection_for_test().production = true;
        });
    }
    dialed.0.borrow()[0].1.answer(cx, [signed(58)]);
    cx.simulate_resize(size(px(1440.), px(1200.)));
    let before = dialed.count();
    click(cx, "database-activity-button");
    assert_eq!(dialed.count(), before + 1, "a connection of its own");
    let (to, own) = dialed.0.borrow_mut().pop().unwrap();
    assert_eq!(to.database, "master");
    own.answer(cx, [signed(59)]);
    std::mem::forget(dialed);
    (view, cx, own)
}

/// The page with [`blocked`] on it, and the names and what 71 holds.
fn blocking<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
    production: bool,
) -> (Entity<DatabaseView>, &'a mut VisualTestContext, Server) {
    let (view, cx, mut own) = page(cx, temp, production);
    assert!(shown(cx, "database-activity-loading"));
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));
    reply(
        &mut own,
        cx,
        NAMES,
        Ok(names(&[(700, "Facturas"), (701, "Clientes")])),
    );
    reply(&mut own, cx, HELD, Ok(held(&[700])));
    assert!(asked(&mut own).is_none());
    (view, cx, own)
}

#[gpui_kit::test]
fn it_shows_who_blocks_whom_and_names_the_apps_own(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut own) = blocking(cx, &temp, false);
    assert!(shown(
        cx,
        "database-activity-summary: 2 sessions wait for another one. The longest wait is 6 min 12 s."
    ));
    let at = |cx: &mut VisualTestContext, id: &'static str| cx.debug_bounds(id).unwrap().origin.y;
    let lines = [
        "database-activity-line-71",
        "database-activity-line-83",
        "database-activity-line-97",
    ]
    .map(|line| at(cx, line));
    assert!(lines.is_sorted());
    // Whoever stops the most is selected, and can be cut.
    assert!(shown(cx, "database-activity-blocks: Blocks 2"));
    assert!(shown(cx, "database-activity-transaction") && shown(cx, "database-activity-cut"));

    // The longest first: 71, 83, 97, and the ones of 12 seconds by number.
    assert!(shown(cx, "database-activity-row-0: 71"));
    for (row, name) in [
        ("database-activity-row-3: 51", "This app · Query 1"),
        ("database-activity-row-4: 58", "This app · Explorer"),
        ("database-activity-row-5: 59", "This app · Activity"),
    ] {
        click(cx, row);
        let chip: &'static str = format!("database-activity-own: {name}").leak();
        assert!(shown(cx, chip), "{name}");
        assert!(!shown(cx, "database-activity-cut"), "{name}");
        let query = name.contains("Query");
        assert_eq!(shown(cx, "database-activity-go"), query, "{name}");
    }
    click(cx, "database-activity-row-3: 51");
    click(cx, "database-activity-go");
    assert!(view.read_with(cx, |view, _| view.shown_page.is_none()));
    assert!(asked(&mut own).is_none());
}

#[gpui_kit::test]
fn it_looks_again_every_five_seconds_only_while_it_is_seen(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut own) = blocking(cx, &temp, false);
    wait(cx, 4);
    assert!(asked(&mut own).is_none());
    wait(cx, 1);
    // What has a name already, and what it holds, isn't asked again.
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));
    assert!(asked(&mut own).is_none());

    // Hidden by another tab, or by the connections.
    click(cx, "database-query-0");
    wait(cx, 60);
    assert!(asked(&mut own).is_none());
    click(cx, "database-activity-0");
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));
    view.update(cx, |view, cx| view.pick(cx));
    wait(cx, 60);
    assert!(asked(&mut own).is_none());
    view.update(cx, |view, cx| {
        view.picking = false;
        cx.notify();
    });
    cx.run_until_parked();
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));

    // By the person: paused, by hand and on again.
    click(cx, "database-activity-pause");
    wait(cx, 60);
    assert!(asked(&mut own).is_none());
    click(cx, "database-activity-refresh");
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));
    reply(&mut own, cx, HELD, Ok(held(&[700])));
    wait(cx, 60);
    assert!(asked(&mut own).is_none());
    click(cx, "database-activity-pause");
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));

    // Closed, its connection goes.
    click(cx, "database-activity-close-0");
    assert!(own.events.is_closed() && !shown(cx, "database-activity"));
}

#[gpui_kit::test]
fn a_slow_or_failing_server_is_told_and_asked_less(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut own) = page(cx, &temp, false);
    let Some(Asked::Query(_, to)) = own.sent.next() else {
        panic!("nothing asked");
    };
    wait(cx, 30);
    assert!(shown(
        cx,
        "database-activity-how: The server is taking long to answer…"
    ));
    assert!(asked(&mut own).is_none(), "another one before its answer");
    let calm = || Ok(answer(&[who(105, "reportes")]));
    to.try_send(calm()).unwrap();
    cx.run_until_parked();
    assert!(shown(cx, "database-activity-calm"));
    wait(cx, 9);
    assert!(asked(&mut own).is_none());
    wait(cx, 1);
    reply(&mut own, cx, SESSIONS, Err(error(0)));
    // What was there stays, with why it isn't of now.
    assert!(shown(cx, "database-activity-trouble") && shown(cx, "database-activity-calm"));
    wait(cx, 19);
    assert!(asked(&mut own).is_none());
    wait(cx, 1);
    reply(&mut own, cx, SESSIONS, calm());
    assert!(!shown(cx, "database-activity-trouble"));
    wait(cx, 5);
    reply(&mut own, cx, SESSIONS, calm());
}

#[gpui_kit::test]
fn a_lost_connection_waits_for_the_person(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, own) = blocking(cx, &temp, false);
    let dialed = Dialed::default();
    let others = dialed.clone();
    view.update(cx, |view, _| {
        view.dial = std::rc::Rc::new(move |connection, _| {
            let (driver, sent) = crate::features::database::driver::Driver::recorded();
            let (events, received) = async_channel::unbounded();
            let server = Server { sent, events };
            others.0.borrow_mut().push((connection, server));
            (driver, received)
        });
    });
    own.answer(cx, [lost()]);
    assert!(shown(cx, "database-activity-trouble"));
    assert!(!shown(cx, "database-activity-cut"));
    wait(cx, 60);
    assert_eq!(dialed.count(), 0);
    click(cx, "database-activity-reconnect");
    assert_eq!(dialed.count(), 1);
    let mut own = dialed.take_last();
    own.answer(cx, [signed(60)]);
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));
    assert!(!shown(cx, "database-activity-trouble"));
}

/// The session that signed in with the number of another, and waits for nobody.
fn impostor() -> Row {
    who(71, "gerencia").with(&[("login_time", "2026-12-14T10:42:16.000")])
}

#[gpui_kit::test]
fn cutting_asks_and_is_for_the_session_that_was_shown(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut own) = blocking(cx, &temp, true);
    // A look is on its way when the person decides.
    wait(cx, 5);
    let Some(Asked::Query(_, to)) = own.sent.next() else {
        panic!("nothing asked");
    };
    for key in ["enter", "escape"] {
        click(cx, "database-activity-cut");
        assert!(asks(cx) && shown(cx, "database-activity-question"));
        assert!(shown(cx, "database-activity-environment: Production"));
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        assert!(!asks(cx), "{key} leaves it alone");
    }
    click(cx, "database-activity-cut");
    // Meanwhile 71 left, and the server gave its number to someone else.
    to.try_send(Ok(answer(&[impostor()]))).unwrap();
    cx.run_until_parked();
    assert!(asked(&mut own).is_none());
    // While the question is there, nothing is asked by itself.
    wait(cx, 60);
    assert!(asks(cx) && asked(&mut own).is_none());
    click(cx, "database-activity-yes");
    assert!(!asks(cx));
    let script = reply(&mut own, cx, "KILL 71;", Ok(nothing_cut()));
    assert!(
        script.contains("login_time = '2026-12-14T08:00:11.430'"),
        "{script}"
    );
    // It wasn't there: there is nothing to follow.
    reply(&mut own, cx, SESSIONS, Ok(answer(&[impostor()])));
    // The details don't go on with the other one.
    assert!(shown(cx, "database-activity-ended"));
    assert_eq!(
        cx.update(|window, cx| window.notifications(cx).len()),
        1,
        "it says what became of it"
    );
    assert!(view.read_with(cx, |view, _| view.activity.is_some()));
}

/// What the script answers when the session wasn't there.
fn nothing_cut() -> ResultSet {
    let mut set = ResultSet::new(vec!["cut".into()]);
    set.push(vec![Some("0".into())]);
    set
}

#[gpui_kit::test]
fn a_cut_goes_only_through_the_connection_that_showed_the_session(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut own) = blocking(cx, &temp, false);
    click(cx, "database-activity-cut");
    reply(&mut own, cx, HELD, Ok(held(&[700])));
    own.answer(cx, [lost()]);
    // Another connection takes its place under the question.
    let dialed = Dialed::default();
    let others = dialed.clone();
    view.update(cx, |view, cx| {
        view.dial = std::rc::Rc::new(move |connection, _| {
            let (driver, sent) = crate::features::database::driver::Driver::recorded();
            let (events, received) = async_channel::unbounded();
            let server = Server { sent, events };
            others.0.borrow_mut().push((connection, server));
            (driver, received)
        });
        view.connect_activity(cx);
    });
    cx.run_until_parked();
    let mut other = dialed.take_last();
    other.answer(cx, [signed(60)]);
    click(cx, "database-activity-yes");
    while let Some(sql) = asked(&mut other) {
        assert!(!sql.contains("KILL"), "{sql}");
    }
}

#[gpui_kit::test]
fn a_cut_that_was_lost_is_neither_done_nor_refused(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut own) = blocking(cx, &temp, false);
    click(cx, "database-activity-cut");
    reply(&mut own, cx, HELD, Ok(held(&[700])));
    click(cx, "database-activity-yes");
    assert!(asked(&mut own).unwrap().contains("KILL 71;"));
    own.answer(cx, [lost()]);
    assert!(shown(cx, "database-activity-unknown"));
    assert!(!shown(cx, "database-activity-refused"));
}

/// Before the script is sent it is known that nothing was done.
#[gpui_kit::test]
fn a_cut_without_its_connection_says_that_nothing_was_done(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut own) = blocking(cx, &temp, false);
    click(cx, "database-activity-cut");
    reply(&mut own, cx, HELD, Ok(held(&[700])));
    own.answer(cx, [lost()]);
    click(cx, "database-activity-yes");
    assert!(shown(cx, "database-activity-refused"));
    assert!(!shown(cx, "database-activity-unknown") && asked(&mut own).is_none());
}

#[gpui_kit::test]
fn what_follows_an_answer_waits_until_the_page_is_seen(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut own) = page(cx, &temp, false);
    click(cx, "database-query-0");
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));
    wait(cx, 60);
    assert!(asked(&mut own).is_none(), "nobody sees it");
    click(cx, "database-activity-0");
    let all = [(700, "Facturas"), (701, "Clientes")];
    reply(&mut own, cx, NAMES, Ok(names(&all)));
    reply(&mut own, cx, HELD, Ok(held(&[700])));

    // And what becomes of who was cut.
    click(cx, "database-activity-cut");
    reply(&mut own, cx, HELD, Ok(held(&[700])));
    click(cx, "database-activity-yes");
    click(cx, "database-query-0");
    reply(&mut own, cx, "KILL 71;", Ok(ResultSet::default()));
    wait(cx, 60);
    assert!(asked(&mut own).is_none());
    click(cx, "database-activity-0");
    reply(&mut own, cx, CUT, Ok(after(Some(71), "", "")));
}

#[gpui_kit::test]
fn a_question_left_sends_nothing(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut own) = blocking(cx, &temp, false);
    click(cx, "database-activity-cut");
    // What is lost is asked again, as it is now.
    reply(&mut own, cx, HELD, Ok(held(&[700])));
    let paused = "database-activity-how: Paused while you decide · updated at 10:42:15";
    assert!(shown(cx, paused));
    click(cx, "database-activity-no");
    assert!(!asks(cx) && asked(&mut own).is_none());
    assert!(!shown(cx, paused));
    wait(cx, 5);
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));
}

#[gpui_kit::test]
fn what_was_cut_is_followed_until_it_is_gone(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut own) = blocking(cx, &temp, false);
    click(cx, "database-activity-pause");
    click(cx, "database-activity-cut");
    reply(&mut own, cx, HELD, Ok(held(&[700])));
    click(cx, "database-activity-yes");
    assert!(shown(cx, "database-activity-cutting"));
    reply(&mut own, cx, "KILL 71;", Ok(ResultSet::default()));
    reply(&mut own, cx, CUT, Ok(after(Some(71), "", "")));
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));
    assert!(shown(cx, "database-activity-still") && !shown(cx, "database-activity-cut"));

    // Also paused, but then only what was cut.
    wait(cx, 2);
    let undoing = after(Some(71), "KILLED/ROLLBACK", "34");
    reply(&mut own, cx, CUT, Ok(undoing));
    assert!(asked(&mut own).is_none());
    assert!(shown(cx, "database-activity-undoing"));
    wait(cx, 2);
    reply(&mut own, cx, CUT, Ok(after(None, "", "")));
    let free = [who(83, "svc_portal"), who(97, "svc_portal")];
    reply(&mut own, cx, SESSIONS, Ok(answer(&free)));
    assert!(shown(cx, "database-activity-ended") && shown(cx, "database-activity-calm"));
    wait(cx, 60);
    assert!(asked(&mut own).is_none());
}

#[gpui_kit::test]
fn a_refused_cut_says_why_and_can_be_tried_again(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut own) = blocking(cx, &temp, false);
    click(cx, "database-activity-cut");
    reply(&mut own, cx, HELD, Ok(held(&[700])));
    click(cx, "database-activity-yes");
    reply(&mut own, cx, "KILL 71;", Err(error(0)));
    // It isn't followed: nothing was done.
    reply(&mut own, cx, SESSIONS, Ok(answer(&blocked())));
    assert!(shown(cx, "database-activity-refused") && shown(cx, "database-activity-cut"));
}

#[gpui_kit::test]
fn a_session_of_the_server_is_never_cut(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut own) = page(cx, &temp, false);
    let rows = [
        who(9, "sa").with(&[("is_user", "0")]),
        who(83, "svc_portal").waiting(9, 30, 700),
        // Nobody can see who stops it.
        who(97, "svc_portal").waiting(-2, 20, 700),
    ];
    reply(&mut own, cx, SESSIONS, Ok(answer(&rows)));
    reply(&mut own, cx, NAMES, Ok(names(&[])));
    assert!(shown(cx, "database-activity-blocks: Blocks 1"));
    assert!(!shown(cx, "database-activity-cut"));
    assert!(shown(cx, "database-activity-absent-1"));
    click(cx, "database-activity-line-97");
    assert!(shown(cx, "database-activity-cut"));
}

#[gpui_kit::test]
fn without_permission_it_says_so_and_gives_the_script(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, mut own) = page(cx, &temp, false);
    let limited = |row: Row| {
        row.with(&[
            ("complete", "0"),
            ("batch", "NULL"),
            ("login_name", "lectura"),
        ])
    };
    let rows = [
        limited(who(0, "").own(51)).with(&[("in_transaction", "1")]),
        limited(who(0, "").own(59)),
    ];
    reply(&mut own, cx, SESSIONS, Ok(answer(&rows)));
    // The server tells this login nobody's locks.
    assert!(asked(&mut own).is_none());
    assert!(shown(cx, "database-activity-limited") && !shown(cx, "database-activity-calm"));
    assert!(shown(cx, "database-activity-count: 2, all of this app"));
    click(cx, "database-activity-grant");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some("USE [master];\nGRANT VIEW SERVER STATE TO [lectura];")
    );
}

#[gpui_kit::test]
fn the_table_is_filtered_sorted_and_walked(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut own) = blocking(cx, &temp, false);
    click(cx, "database-activity-sort-Id");
    click(cx, "database-activity-sort-Id");
    assert!(shown(cx, "database-activity-row-0: 51"));
    click(cx, "database-activity-filter");
    cx.simulate_input("dbo.clientes");
    cx.run_until_parked();
    assert!(shown(cx, "database-activity-row-0: 97"));
    assert!(shown(cx, "database-activity-count: 1 of 7"));
    cx.simulate_input("?");
    cx.run_until_parked();
    assert!(shown(cx, "database-activity-none"));
    click(cx, "database-activity-clear");

    let selected = |cx: &VisualTestContext| {
        view.read_with(cx, |view, _| {
            let page = view.activity.as_ref().unwrap();
            page.selected.as_ref().unwrap().0
        })
    };
    click(cx, "database-activity-row-4: 83");
    cx.update(|window, cx| {
        let focus = view.read(cx).activity.as_ref().unwrap().focus.clone();
        window.focus(&focus, cx);
    });
    cx.simulate_keystrokes("down");
    assert_eq!(selected(cx), 97);
    cx.simulate_keystrokes("up up");
    assert_eq!(selected(cx), 71);
    // What it holds is known only of the one selected before.
    assert!(asked(&mut own).is_none_or(|sql| sql.contains(HELD)));
}

#[gpui_kit::test]
fn in_a_narrow_window_the_details_come_over_and_go(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, _own) = blocking(cx, &temp, false);
    cx.simulate_resize(size(px(900.), px(1200.)));
    cx.run_until_parked();
    assert!(!shown(cx, "database-activity-details"));
    click(cx, "database-activity-line-97");
    assert!(shown(cx, "database-activity-details"));
    click(cx, "database-activity-close-details");
    assert!(!shown(cx, "database-activity-details"));
}
