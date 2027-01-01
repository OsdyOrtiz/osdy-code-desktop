//! Several queries of a server the test plays, each on its connection.

use std::cell::RefCell;
use std::io::Read as _;
use std::rc::Rc;

use gentle_core::sql::connection::Connection;
use gentle_core::sql::results::ResultSet;
use gpui_kit::component::WindowExt as _;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};

use crate::features::database::driver::{
    Asked, Driver, Event, Finished, Message, Problem, ProblemKind,
};
use crate::features::database::names::tests::is_about_names;
use crate::features::database::results::Tab;
use crate::features::database::tests::{
    Server, Temp, asks, click, disconnect, error, finished, left_open, open, run, session, set,
    text, write,
};
use crate::features::database::view::{DatabaseView, Trouble, Work};
use crate::features::workspaces::{SavedQuery, SavedServer};

/// The connections opened after the one that signed in, in order: the first is
/// the explorer's.
#[derive(Clone, Default)]
pub(in crate::features::database) struct Dialed(
    pub(in crate::features::database) Rc<RefCell<Vec<(Connection, Server)>>>,
);

impl Dialed {
    fn play(&self, view: &Entity<DatabaseView>, cx: &mut VisualTestContext) {
        let dialed = self.0.clone();
        view.update(cx, |view, _| {
            view.dial = Rc::new(move |connection, _| {
                let (driver, sent) = Driver::recorded();
                let (events, received) = async_channel::unbounded();
                dialed
                    .borrow_mut()
                    .push((connection, Server { sent, events }));
                (driver, received)
            });
        });
    }

    pub(in crate::features::database) fn count(&self) -> usize {
        self.0.borrow().len()
    }

    pub(in crate::features::database) fn take_last(&self) -> Server {
        self.0.borrow_mut().pop().unwrap().1
    }

    /// Answer the explorer's next question, which must contain `part`. What a
    /// database holds is asked there too, and goes without an answer.
    pub(in crate::features::database) fn answer(
        &self,
        cx: &mut VisualTestContext,
        part: &str,
        rows: &[&[&str]],
    ) {
        let (sql, reply) = loop {
            let asked = self.0.borrow_mut()[0].1.sent.next();
            let Some(Asked::Query(sql, reply)) = asked else {
                panic!("nobody asked {part}");
            };
            if !is_about_names(&sql) {
                break (sql, reply);
            }
        };
        assert!(sql.contains(part), "{sql}");
        let mut set = ResultSet::default();
        for row in rows {
            set.push(row.iter().map(|value| Some(value.to_string())).collect());
        }
        reply.try_send(Ok(set)).unwrap();
        cx.run_until_parked();
    }
}

pub(in crate::features::database) fn start<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
) -> (
    Entity<DatabaseView>,
    &'a mut VisualTestContext,
    Server,
    Dialed,
) {
    let (view, cx) = open(cx, temp);
    cx.simulate_resize(size(px(1200.), px(800.)));
    let dialed = Dialed::default();
    dialed.play(&view, cx);
    let server = Server::connect(&view, cx, false);
    (view, cx, server, dialed)
}

/// Another query, connected.
pub(in crate::features::database) fn add(
    view: &Entity<DatabaseView>,
    cx: &mut VisualTestContext,
    dialed: &Dialed,
) -> Server {
    click(cx, "database-new-query");
    let server = dialed.take_last();
    server.answer(cx, [Event::Connected(session())]);
    view.read_with(cx, |view, _| assert!(view.query().is_ready()));
    server
}

pub(in crate::features::database) fn ended(database: &str, failed: bool) -> Event {
    let Event::Finished(of) = finished(failed) else {
        unreachable!()
    };
    Event::Finished(Finished {
        database: database.into(),
        ..of
    })
}

fn work(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Work {
    view.read_with(cx, |view, cx| view.work(cx))
}

fn databases(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Vec<Option<String>> {
    view.read_with(cx, |view, _| {
        view.queries.iter().map(|q| q.database.clone()).collect()
    })
}

pub(in crate::features::database) fn lost() -> Event {
    Event::Lost(Problem {
        kind: ProblemKind::Unreachable,
        detail: "reset by peer".into(),
    })
}

const USER: &[&[&str]] = &[
    &["", "contabilidad", "ONLINE", "1"],
    &["", "old]", "ONLINE", "1"],
    &["", "ventas_2024", "RESTORING", "0"],
];
const SYSTEM: &[&[&str]] = &[&["", "master", "ONLINE", "1"]];

/// The picker open, with its databases read.
fn pick(cx: &mut VisualTestContext, dialed: &Dialed) {
    while dialed.0.borrow_mut()[0].1.sent.next().is_some() {}
    click(cx, "database-picker");
    dialed.answer(cx, "NOT IN", USER);
    dialed.answer(cx, "d.name IN", SYSTEM);
}

#[gpui_kit::test]
fn two_queries_run_at_once_and_a_transaction_is_of_one(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut first, dialed) = start(cx, &temp);
    assert_eq!(dialed.count(), 1, "only the explorer's");
    write(&view, cx, "BEGIN TRAN");
    run(&view, cx);
    assert_eq!(first.ran().unwrap(), ["BEGIN TRAN"]);

    let mut second = add(&view, cx, &dialed);
    assert_eq!(text(&view, cx), "");
    write(&view, cx, "SELECT 2");
    run(&view, cx);
    assert_eq!(second.ran().unwrap(), ["SELECT 2"]);
    assert!(first.ran().is_none());
    assert_eq!(work(&view, cx).running, 2);

    first.answer(cx, [left_open()]);
    let now = work(&view, cx);
    assert_eq!((now.running, now.transactions), (1, 1));
    assert!(cx.debug_bounds("database-open-transaction").is_none());
    second.answer(cx, [Event::Result(set(&["2"])), finished(false)]);
    view.read_with(cx, |view, _| {
        assert!(view.queries[0].open_transaction && !view.queries[1].open_transaction);
        assert!(view.queries[0].results.sets.is_empty());
    });

    // Back to the first: its text, its transaction and its own answers.
    click(cx, "database-query-0");
    assert_eq!(text(&view, cx), "BEGIN TRAN");
    assert!(cx.debug_bounds("database-open-transaction").is_some());
    view.update_in(cx, |view, window, cx| view.cycle_query(true, window, cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "SELECT 2");

    // Losing one leaves the other.
    second.answer(cx, [lost()]);
    assert_eq!(work(&view, cx).transactions, 1);
    write(&view, cx, "SELECT 3");
    run(&view, cx);
    assert!(first.ran().is_none());
}

#[gpui_kit::test]
fn the_picker_changes_only_its_querys_database_and_keeps_the_results(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut first, dialed) = start(cx, &temp);
    let mut second = add(&view, cx, &dialed);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    second.ran().unwrap();
    // Not while it runs.
    click(cx, "database-picker");
    assert!(!view.read_with(cx, |view, _| view.databases.open));
    second.answer(cx, [Event::Result(set(&["1"])), ended("master", false)]);

    pick(cx, &dialed);
    // One that is being restored can't be chosen.
    click(cx, "database-option-ventas_2024");
    assert!(second.ran().is_none());
    assert!(view.read_with(cx, |view, _| view.databases.open));
    click(cx, "database-option-old]");
    assert!(!view.read_with(cx, |view, _| view.databases.open));
    assert_eq!(second.ran().unwrap(), ["USE [old]]]\n"]);
    assert!(first.ran().is_none(), "the other query's connection");
    let kept = |cx: &VisualTestContext| {
        view.read_with(cx, |view, _| {
            let results = &view.query().results;
            assert_eq!(results.sets.len(), 1);
            assert!(results.grid().is_some() && results.finished.is_some());
            results.tab
        })
    };
    // Until the server says, the name is the one it had.
    assert_eq!(databases(&view, cx)[1].as_deref(), Some("master"));
    assert_eq!(work(&view, cx).running, 0);
    run(&view, cx);
    assert!(second.ran().is_none(), "it ran in the wrong database");
    second.answer(cx, [ended("old]", false)]);
    assert_eq!(kept(cx), Tab::Results);
    let names = [Some("master".to_owned()), Some("old]".to_owned())];
    assert_eq!(databases(&view, cx), names);

    // Refused: the error is told and the name stays.
    pick(cx, &dialed);
    click(cx, "database-option-contabilidad");
    assert_eq!(second.ran().unwrap(), ["USE [contabilidad]\n"]);
    second.answer(cx, [Event::Message(error(0)), ended("old]", true)]);
    assert_eq!(kept(cx), Tab::Messages);
    assert_eq!(databases(&view, cx), names);
    view.read_with(cx, |view, _| {
        let messages = &view.query().results.messages;
        // Its line isn't the editor's.
        let expected = Message {
            line: None,
            ..error(0)
        };
        assert_eq!(
            messages[..],
            [crate::features::database::results::Entry::Said(expected)]
        );
    });

    // A `USE` in the script says it too.
    write(&view, cx, "USE master");
    run(&view, cx);
    second.answer(cx, [ended("master", false)]);
    assert_eq!(databases(&view, cx)[1].as_deref(), Some("master"));
}

#[gpui_kit::test]
fn the_picker_is_used_from_the_keyboard(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    server.answer(cx, []);
    pick(cx, &dialed);
    let is_open = |cx: &VisualTestContext| view.read_with(cx, |view, _| view.databases.open);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!is_open(cx));
    // The keyboard goes back to the script.
    cx.simulate_input("x");
    assert_eq!(text(&view, cx), "x");

    // It starts at the current one, the last, and comes round.
    pick(cx, &dialed);
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(server.ran().unwrap(), ["USE [contabilidad]\n"]);
    server.answer(cx, [ended("contabilidad", false)]);

    pick(cx, &dialed);
    cx.simulate_input("OLD");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("database-option-contabilidad").is_none(),
        "it doesn't match"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(server.ran().unwrap(), ["USE [old]]]\n"]);
    assert_eq!(text(&view, cx), "x");
}

#[gpui_kit::test]
fn a_lost_query_goes_back_to_its_database_when_asked(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    write(&view, cx, "USE ventas");
    run(&view, cx);
    server.ran().unwrap();
    server.answer(cx, [Event::Result(set(&["1"])), ended("ventas", false)]);
    server.answer(cx, [lost()]);
    assert_eq!(dialed.count(), 1, "it reconnected by itself");
    assert!(view.read_with(cx, |view, _| matches!(
        view.query().trouble,
        Some(Trouble::Lost(_))
    )));

    click(cx, "database-reconnect");
    let mut again = dialed.take_last();
    again.answer(cx, [Event::Connected(session())]);
    assert_eq!(again.ran().unwrap(), ["USE [ventas]\n"]);
    run(&view, cx);
    assert!(again.ran().is_none(), "it ran before going back");
    again.answer(cx, [ended("ventas", false)]);
    view.read_with(cx, |view, _| {
        assert!(view.query().is_ready() && view.query().trouble.is_none());
        assert_eq!(view.query().results.sets.len(), 1);
        assert_eq!(view.query().database.as_deref(), Some("ventas"));
    });
    // Nothing to change where it already is.
    again.answer(cx, [lost()]);
    view.update(cx, |view, _| {
        view.query_mut().database = Some("master".into())
    });
    click(cx, "database-reconnect");
    let mut again = dialed.take_last();
    again.answer(cx, [Event::Connected(session())]);
    assert!(again.ran().is_none());
}

#[gpui_kit::test]
fn a_restored_query_connects_when_it_is_first_shown(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    let dialed = Dialed::default();
    dialed.play(&view, cx);
    let folder = temp.connections().parent().unwrap().to_owned();
    let query = |name: &str, database: &str| {
        let file = folder.join(name);
        std::fs::write(&file, format!("-- {name}")).unwrap();
        SavedQuery {
            file: Some(file),
            database: Some(database.into()),
        }
    };
    let saved = SavedServer {
        connection: "1".into(),
        queries: vec![query("a.sql", "ventas"), query("b.sql", "master")],
        active: 1,
    };
    view.update_in(cx, |view, window, cx| view.restore(&saved, window, cx));
    cx.run_until_parked();
    assert_eq!(dialed.count(), 0, "it connected by itself");
    assert_eq!(text(&view, cx), "-- b.sql");
    view.read_with(cx, |view, _| {
        assert_eq!(view.snapshot().as_ref(), Some(&saved))
    });

    // One without a file isn't saved beside others.
    view.update_in(cx, |view, window, cx| view.new_query(window, cx));
    write(&view, cx, "SELECT 's3cret-word'");
    let json = view.read_with(cx, |view, _| {
        let now = view.snapshot().unwrap();
        assert_eq!(now.queries, saved.queries);
        serde_json::to_string(&now).unwrap()
    });
    assert!(!json.contains("s3cret-word"));
    view.update_in(cx, |view, window, cx| {
        view.close_query(view.query().id, window, cx);
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    // Showing one before signing in connects nothing.
    view.update_in(cx, |view, window, cx| view.show_query(0, window, cx));
    view.update_in(cx, |view, window, cx| view.show_query(1, window, cx));
    assert_eq!(dialed.count(), 0);
    // The shown one takes the connection that signs in, and the other waits.
    let mut shown = Server::connect(&view, cx, false);
    assert!(shown.ran().is_none());
    assert_eq!(dialed.count(), 1, "only the explorer's");
    assert_eq!(databases(&view, cx)[0].as_deref(), Some("ventas"));
    click(cx, "database-query-0");
    assert_eq!(dialed.count(), 2);
    let mut other = dialed.take_last();
    other.answer(cx, [Event::Connected(session())]);
    assert_eq!(other.ran().unwrap(), ["USE [ventas]\n"]);
    other.answer(cx, [ended("ventas", false)]);
    // Once: coming back doesn't connect again.
    click(cx, "database-query-1");
    click(cx, "database-query-0");
    assert_eq!(dialed.count(), 1);
    // A lost one waits for its button.
    other.answer(cx, [lost()]);
    click(cx, "database-query-1");
    click(cx, "database-query-0");
    assert_eq!(dialed.count(), 1);
    click(cx, "database-reconnect");
    assert_eq!(dialed.count(), 2);
}

#[gpui_kit::test]
fn closing_a_query_asks_only_when_it_loses_something(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, first, dialed) = start(cx, &temp);
    let mut second = add(&view, cx, &dialed);
    let count = |cx: &VisualTestContext| view.read_with(cx, |view, _| view.queries.len());
    let refuse = |cx: &mut VisualTestContext, why: &str| {
        click(cx, "database-query-close-1");
        assert!(asks(cx), "{why}");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(count(cx), 2, "{why}");
    };
    write(&view, cx, "SELECT 1");
    assert!(cx.debug_bounds("database-unsaved-1").is_some());
    refuse(cx, "unsaved");
    run(&view, cx);
    second.ran().unwrap();
    write(&view, cx, "");
    refuse(cx, "running");
    second.answer(cx, [left_open()]);
    refuse(cx, "transaction");
    assert!(!second.events.is_closed());

    click(cx, "database-query-close-1");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(count(cx), 1);
    assert!(second.events.is_closed() && !first.events.is_closed());

    // The last one leaves another, connected, in its place.
    let dials = dialed.count();
    click(cx, "database-query-close-0");
    assert!(!asks(cx));
    assert!(first.events.is_closed());
    assert_eq!((count(cx), dialed.count()), (1, dials + 1));
}

#[gpui_kit::test]
fn the_shown_result_is_copied_and_exported(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    // Without a result there is nothing to share.
    click(cx, "database-copy");
    click(cx, "database-csv");
    assert!(cx.read_from_clipboard().is_none() && !cx.did_prompt_for_new_path());

    write(&view, cx, "SELECT 1");
    run(&view, cx);
    let mut wide = ResultSet::new(vec!["id".into(), "nombre".into()]);
    wide.numbers = vec![true, false];
    wide.push(vec![Some("7".into()), Some("José".into())]);
    wide.push(vec![None, Some("a".repeat(40_000))]);
    wide.skip();
    server.answer(
        cx,
        [
            Event::Result(set(&["other"])),
            Event::Result(wide),
            finished(false),
        ],
    );
    view.update_in(cx, |view, window, cx| {
        view.show_result(view.query().id, 1, window, cx);
    });
    cx.run_until_parked();
    let status = view.read_with(cx, |view, cx| {
        let results = &view.query().results;
        crate::features::database::results::outcome(results.finished.as_ref().unwrap(), results, cx)
    });
    assert!(
        status.ends_with("0.02 s") && status.starts_with('4'),
        "{status}"
    );

    click(cx, "database-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let copied = copied.unwrap();
    assert!(copied.starts_with("id\tnombre\n7\tJosé\nNULL\taaa"));
    assert!(view.read_with(cx, |view, _| view.just_copied));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.just_copied));

    let folder = temp.connections().parent().unwrap().to_owned();
    let notices =
        |cx: &mut VisualTestContext| cx.update(|window, cx| window.notifications(cx).len());
    click(cx, "database-csv");
    let to = folder.join("r.csv");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    let csv = std::fs::read_to_string(&to).unwrap();
    assert!(csv.starts_with("\u{feff}id,nombre\r\n7,José\r\n,aaa"));
    assert_eq!(notices(cx), 1);

    click(cx, "database-excel");
    let to = folder.join("r.xlsx");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    let mut magic = [0; 2];
    let mut file = std::fs::File::open(&to).unwrap();
    file.read_exact(&mut magic).unwrap();
    assert_eq!(&magic, b"PK");
    assert_eq!(notices(cx), 2);
}

pub(in crate::features::database) fn key(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

#[gpui_kit::test]
fn a_comment_goes_in_and_out_in_one_step_of_undo(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, _dialed) = start(cx, &temp);
    let script = "SELECT 1\n  FROM a -- ñ\n\nGO";
    let commented = "-- SELECT 1\n--   FROM a -- ñ\n\nGO";
    write(&view, cx, script);
    let select = |cx: &mut VisualTestContext, range: std::ops::Range<usize>| {
        view.update_in(cx, |view, window, cx| {
            let editor = view.query().script.editor.clone();
            editor.update(cx, |editor, cx| {
                editor.set_selected_range(range, cx);
                editor.focus(window, cx);
            });
        });
        cx.run_until_parked();
    };
    let selected = |cx: &VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.query().script.editor.read(cx).selected_range()
        })
    };
    let undo = key("cmd-z", "ctrl-z");
    let toggle = key("cmd-/", "ctrl-/");
    // From "LECT 1" to "  FROM": both lines, and only them.
    select(cx, 2..15);
    cx.simulate_keystrokes(toggle);
    cx.run_until_parked();
    assert_eq!(text(&view, cx), commented);
    assert_eq!(&commented[selected(cx)], "LECT 1\n--   FROM");
    cx.simulate_keystrokes(undo);
    cx.run_until_parked();
    assert_eq!(text(&view, cx), script, "undone in one step");
    cx.simulate_keystrokes(key("cmd-shift-z", "ctrl-y"));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), commented);
    select(cx, 0..commented.find("\n\n").unwrap());
    cx.simulate_keystrokes(toggle);
    cx.run_until_parked();
    assert_eq!(text(&view, cx), script);

    // The buttons.
    select(cx, 0..0);
    click(cx, "database-comment");
    assert_eq!(text(&view, cx), "-- SELECT 1\n  FROM a -- ñ\n\nGO");
    click(cx, "database-undo");
    assert_eq!(text(&view, cx), script);
    click(cx, "database-redo");
    assert_eq!(text(&view, cx), "-- SELECT 1\n  FROM a -- ñ\n\nGO");
    click(cx, "database-find");
    view.read_with(cx, |view, cx| {
        let editor = view.query().script.editor.read(cx);
        assert!(editor.search_session().is_active());
    });
}

#[gpui_kit::test]
fn formatting_is_one_step_of_undo_and_refuses_what_it_cannot_read(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = start(cx, &temp);
    let notes = |cx: &mut VisualTestContext| cx.update(|w, cx| w.notifications(cx).len());
    let select = |cx: &mut VisualTestContext, range: std::ops::Range<usize>| {
        view.update_in(cx, |view, window, cx| {
            let editor = view.query().script.editor.clone();
            editor.update(cx, |editor, cx| {
                editor.set_selected_range(range, cx);
                editor.focus(window, cx);
            });
        });
        cx.run_until_parked();
    };
    let selected = |cx: &VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.query().script.editor.read(cx).selected_range()
        })
    };
    let script = "select a,b from t\nselect  2";
    let whole = "SELECT\n    a,\n    b\nFROM t\n\nSELECT 2";
    write(&view, cx, script);
    // After the `b`.
    select(cx, 10..10);
    cx.simulate_keystrokes("shift-alt-f");
    cx.run_until_parked();
    let formatted = text(&view, cx);
    assert!(formatted.starts_with(&whole[..26]), "{formatted}");
    assert_eq!(selected(cx), 19..19);
    let undo = key("cmd-z", "ctrl-z");
    cx.simulate_keystrokes(undo);
    cx.run_until_parked();
    assert_eq!(text(&view, cx), script, "undone in one step");

    // Already formatted: nothing to undo, so it undoes the step before.
    click(cx, "database-format");
    assert_eq!(text(&view, cx), formatted);
    click(cx, "database-format");
    click(cx, "database-undo");
    assert_eq!(text(&view, cx), script);
    assert_eq!(notes(cx), 0);

    // Only the lines selected.
    select(cx, 25..27);
    click(cx, "database-format");
    assert_eq!(text(&view, cx), "select a,b from t\nSELECT 2");
    assert_eq!(selected(cx), 18..26);

    write(&view, cx, "select 'a");
    click(cx, "database-format");
    assert_eq!(text(&view, cx), "select 'a");
    assert_eq!(notes(cx), 1);
    assert!(server.sent.next().is_none());
}

/// A run with two results, the first of 3 rows out of 5.
fn answered(view: &Entity<DatabaseView>, cx: &mut VisualTestContext, server: &Server) {
    write(view, cx, "SELECT 1");
    run(view, cx);
    let mut first = ResultSet::new(vec!["id".into(), "nombre".into()]);
    first.numbers = vec![true, false];
    for (id, name) in [("1", Some("Ana")), ("2", Some("José")), ("3", None)] {
        first.push(vec![Some(id.into()), name.map(String::from)]);
    }
    first.skip();
    first.skip();
    let events = [
        Event::Result(first),
        Event::Result(set(&["Ana", "Eva"])),
        finished(false),
    ];
    server.answer(cx, events);
}

/// Type in the filter and let it answer.
fn filter(cx: &mut VisualTestContext, text: &str) {
    click(cx, "database-filter");
    cx.simulate_input(text);
    settle(cx);
}

fn settle(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
}

fn copied(cx: &mut VisualTestContext, button: &'static str) -> String {
    click(cx, button);
    let item = cx.read_from_clipboard().unwrap();
    item.text().unwrap()
}

#[gpui_kit::test]
fn what_is_shared_is_what_the_filter_leaves(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    assert!(
        cx.debug_bounds("database-filter").is_none(),
        "no result yet"
    );
    answered(&view, cx, &server);
    assert_eq!(
        copied(cx, "database-copy"),
        "id\tnombre\n1\tAna\n2\tJosé\n3\tNULL"
    );
    filter(cx, "JOSÉ");
    assert!(cx.debug_bounds("1 of 3 rows · 0.02 s").is_some());
    assert_eq!(copied(cx, "database-copy"), "id\tnombre\n2\tJosé");
    let folder = temp.connections().parent().unwrap().to_owned();
    let to = folder.join("r.csv");
    click(cx, "database-csv");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&to).unwrap(),
        "\u{feff}id,nombre\r\n2,José\r\n"
    );

    // The menu's Copy row, the second one, takes the row that is seen.
    let cell = cx.debug_bounds("database-cell-0-2").unwrap().center();
    cx.simulate_mouse_down(cell, gpui_kit::MouseButton::Right, Default::default());
    cx.simulate_mouse_up(cell, gpui_kit::MouseButton::Right, Default::default());
    cx.run_until_parked();
    cx.simulate_keystrokes("down down enter");
    cx.run_until_parked();
    let row = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(row.as_deref(), Some("2\tJosé"));

    // Another result has its own filter, and going back keeps this one's.
    let show = |cx: &mut VisualTestContext, at: usize| {
        view.update_in(cx, |view, window, cx| {
            view.show_result(view.query().id, at, window, cx);
        });
        cx.run_until_parked();
    };
    show(cx, 1);
    assert_eq!(copied(cx, "database-copy"), "name\nAna\nEva");
    show(cx, 0);
    assert_eq!(copied(cx, "database-copy"), "id\tnombre\n2\tJosé");

    // Esc clears it, and a new run starts without one.
    click(cx, "database-filter");
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(copied(cx, "database-copy").contains("Ana"));
    filter(cx, "zzz");
    assert!(cx.debug_bounds("database-no-matches").is_some());
    click(cx, "database-no-matches-clear");
    settle(cx);
    assert!(cx.debug_bounds("database-no-matches").is_none());
    filter(cx, "José");
    answered(&view, cx, &server);
    assert!(copied(cx, "database-copy").contains("Ana"));
}

/// Drag the header of a grid's column over another's, past its middle.
pub(in crate::features::database) fn drag_header(
    cx: &mut VisualTestContext,
    from: &'static str,
    over: &'static str,
) {
    let start = cx.debug_bounds(from).unwrap().center();
    let to = cx.debug_bounds(over).unwrap();
    let right = start.x < to.center().x;
    let past = if right { px(6.) } else { px(-6.) };
    let end = gpui_kit::point(to.center().x + past, to.center().y);
    let (left, none) = (gpui_kit::MouseButton::Left, gpui_kit::Modifiers::none());
    cx.simulate_mouse_down(start, left, none);
    for at in [start + gpui_kit::point(past, px(0.)), end, end] {
        cx.simulate_mouse_move(at, left, none);
    }
    cx.simulate_mouse_up(end, left, none);
    cx.run_until_parked();
}

fn selected(
    view: &Entity<DatabaseView>,
    cx: &VisualTestContext,
) -> Option<(gentle_core::sql::rows::Row, Option<usize>)> {
    view.read_with(cx, |view, cx| view.selected_cell(cx))
}

#[gpui_kit::test]
fn a_header_sorts_up_then_down_then_not_at_all(cx: &mut TestAppContext) {
    use gentle_core::sql::rows::Row;
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    answered(&view, cx, &server);
    let names = |cx: &mut VisualTestContext| {
        let text = copied(cx, "database-copy");
        let rows = text.lines().skip(1);
        rows.map(|row| row.split('\t').next_back().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let own = ["Ana", "José", "NULL"];
    click(cx, "database-cell-0-2");
    click(cx, "database-header-2");
    assert_eq!(names(cx), ["NULL", "Ana", "José"]);
    // Each keeps the number of its place in the result, and nothing stays
    // selected that could be another's now.
    view.read_with(cx, |view, cx| {
        let grid = view.query().results.grid().unwrap().read(cx).delegate();
        assert_eq!(grid.row(0), Some(Row::Shown(2)));
        assert_eq!(grid.find(Row::Shown(0)), Some(1));
    });
    assert_eq!(selected(&view, cx), None);
    assert!(cx.debug_bounds("5 rows · 0.02 s").is_none());
    assert!(cx.debug_bounds("3 of 3 rows · 0.02 s").is_none());
    click(cx, "database-cell-0-1");
    cx.simulate_keystrokes(key("cmd-c", "ctrl-c"));
    let cell = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(cell.as_deref(), Some("3"));
    click(cx, "database-header-2");
    assert_eq!(names(cx), ["José", "Ana", "NULL"]);
    click(cx, "database-header-2");
    assert_eq!(names(cx), own);

    // One column at a time: another starts over, and so does the first.
    click(cx, "database-header-2");
    click(cx, "database-header-1");
    assert_eq!(names(cx), own);
    click(cx, "database-header-1");
    assert_eq!(names(cx), ["NULL", "José", "Ana"]);
    // The rows' number sorts nothing.
    click(cx, "database-header-0");
    assert_eq!(names(cx), ["NULL", "José", "Ana"]);
    click(cx, "database-header-2");
    assert_eq!(names(cx), ["NULL", "Ana", "José"]);

    // Another result has its own, and a new run starts without one.
    let show = |cx: &mut VisualTestContext, at: usize| {
        view.update_in(cx, |view, window, cx| {
            view.show_result(view.query().id, at, window, cx);
        });
        cx.run_until_parked();
    };
    show(cx, 1);
    assert_eq!(names(cx), ["Ana", "Eva"]);
    show(cx, 0);
    assert_eq!(names(cx), ["NULL", "Ana", "José"]);
    answered(&view, cx, &server);
    assert_eq!(names(cx), own);
}

#[gpui_kit::test]
fn the_filter_and_the_sort_go_together_in_any_order(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    answered(&view, cx, &server);
    click(cx, "database-header-1");
    click(cx, "database-header-1");
    filter(cx, "n");
    assert_eq!(copied(cx, "database-copy"), "id\tnombre\n3\tNULL\n1\tAna");
    assert!(cx.debug_bounds("2 of 3 rows · 0.02 s").is_some());
    // Sorted with the filter on.
    click(cx, "database-header-2");
    click(cx, "database-header-2");
    assert_eq!(copied(cx, "database-copy"), "id\tnombre\n1\tAna\n3\tNULL");
    // Without the filter, the sort stays.
    click(cx, "database-filter");
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(
        copied(cx, "database-copy"),
        "id\tnombre\n2\tJosé\n1\tAna\n3\tNULL"
    );
}

#[gpui_kit::test]
fn a_moved_column_takes_its_values_everywhere(cx: &mut TestAppContext) {
    use gentle_core::sql::rows::Row;
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    answered(&view, cx, &server);
    let own = "id\tnombre\n1\tAna\n2\tJosé\n3\tNULL";
    // The rows' number neither moves nor leaves the first place.
    drag_header(cx, "database-header-0", "database-header-2");
    drag_header(cx, "database-header-2", "database-header-0");
    assert_eq!(copied(cx, "database-copy"), own);

    click(cx, "database-cell-1-1");
    let was = selected(&view, cx);
    assert_eq!(was, Some((Row::Shown(1), Some(0))));
    drag_header(cx, "database-header-1", "database-header-2");
    // Dragging didn't sort, and the same cell is selected.
    let moved = "nombre\tid\nAna\t1\nJosé\t2\nNULL\t3";
    assert_eq!(copied(cx, "database-copy"), moved);
    assert_eq!(selected(&view, cx), was);
    cx.update(|window, cx| {
        let grid = view.read(cx).query().results.grid().unwrap().clone();
        gpui_kit::Focusable::focus_handle(&grid, cx).focus(window, cx);
    });
    cx.simulate_keystrokes(key("cmd-c", "ctrl-c"));
    let cell = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(cell.as_deref(), Some("2"));

    // Sorted by the column that is under the click now.
    click(cx, "database-header-1");
    let sorted = "nombre\tid\nNULL\t3\nAna\t1\nJosé\t2";
    assert_eq!(copied(cx, "database-copy"), sorted);
    let to = temp.connections().with_file_name("r.csv");
    click(cx, "database-csv");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&to).unwrap(),
        "\u{feff}nombre,id\r\n,3\r\nAna,1\r\nJosé,2\r\n"
    );
    // The menu's Copy value and Copy row.
    for (keys, text) in [("down enter", "Ana"), ("down down enter", "Ana\t1")] {
        let cell = cx.debug_bounds("database-cell-1-1").unwrap().center();
        cx.simulate_mouse_down(cell, gpui_kit::MouseButton::Right, Default::default());
        cx.simulate_mouse_up(cell, gpui_kit::MouseButton::Right, Default::default());
        cx.run_until_parked();
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some(text));
    }

    // And back, with a new run in the result's own order.
    drag_header(cx, "database-header-2", "database-header-1");
    assert!(copied(cx, "database-copy").starts_with("id\tnombre\n3\tNULL"));
    drag_header(cx, "database-header-2", "database-header-1");
    answered(&view, cx, &server);
    assert_eq!(copied(cx, "database-copy"), own);
}

/// The events of a click, or of the second one of a double click.
pub(in crate::features::database) fn press(
    at: gpui_kit::Point<gpui_kit::Pixels>,
    button: gpui_kit::MouseButton,
    click_count: usize,
) -> [gpui_kit::PlatformInput; 2] {
    use gpui_kit::{MouseDownEvent, MouseUpEvent, PlatformInput};
    [
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: at,
            click_count,
            ..Default::default()
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position: at,
            click_count,
            ..Default::default()
        }),
    ]
}

#[gpui_kit::test]
fn a_header_painted_for_another_result_sorts_nothing(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    answered(&view, cx, &server);
    let at = cx.debug_bounds("database-header-2").unwrap().center();
    // The other result only has one column.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.show_result(view.query().id, 1, window, cx);
        });
        for event in press(at, gpui_kit::MouseButton::Left, 1) {
            window.dispatch_event(event, cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(copied(cx, "database-copy"), "name\nAna\nEva");
}

#[gpui_kit::test]
fn a_header_is_still_resized_by_its_edge(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    answered(&view, cx, &server);
    let own = copied(cx, "database-copy");
    let header = cx.debug_bounds("database-header-1").unwrap();
    let edge = cx.debug_bounds("database-header-2").unwrap().left() - px(2.);
    let edge = gpui_kit::point(edge, header.center().y);
    let to = edge + gpui_kit::point(px(60.), px(0.));
    let (left, none) = (gpui_kit::MouseButton::Left, gpui_kit::Modifiers::none());
    cx.simulate_mouse_down(edge, left, none);
    cx.simulate_mouse_move(edge + gpui_kit::point(px(5.), px(0.)), left, none);
    cx.simulate_mouse_move(to, left, none);
    cx.simulate_mouse_up(to, left, none);
    cx.run_until_parked();
    let wide = cx.debug_bounds("database-header-1").unwrap().size.width;
    assert!(wide > header.size.width + px(50.), "{wide}");
    assert_eq!(copied(cx, "database-copy"), own);
}

#[gpui_kit::test]
fn an_older_filter_never_replaces_a_newer_one(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    answered(&view, cx, &server);
    // The older one is looking when the newer one is typed.
    for text in ["Ana", "José"] {
        view.update_in(cx, |view, window, cx| {
            let field = view.query().results.filter_field().unwrap();
            field.update(cx, |field, cx| field.replace_all(text, window, cx));
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
    }
    settle(cx);
    assert_eq!(copied(cx, "database-copy"), "id\tnombre\n2\tJosé");
    // Emptied while it looks, its answer doesn't come back.
    for text in ["Ana", ""] {
        view.update_in(cx, |view, window, cx| {
            let field = view.query().results.filter_field().unwrap();
            field.update(cx, |field, cx| field.replace_all(text, window, cx));
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    settle(cx);
    assert!(copied(cx, "database-copy").contains("José\n3"));
    // Typing again before it looks: nothing of the text in between is shown.
    filter(cx, "zz");
    assert!(cx.debug_bounds("database-no-matches").is_some());

    // ⌘F in the grid goes to the field; in the editor it is the editor's.
    view.update_in(cx, |view, window, cx| {
        let grid = view.query().results.grid().unwrap().clone();
        gpui_kit::Focusable::focus_handle(&grid, cx).focus(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(key("cmd-f", "ctrl-f"));
    cx.run_until_parked();
    view.update_in(cx, |view, window, cx| {
        let field = view.query().results.filter_field().unwrap();
        let focus = gpui_kit::Focusable::focus_handle(&field, cx);
        assert!(focus.is_focused(window));
        assert!(
            !view
                .query()
                .script
                .editor
                .read(cx)
                .search_session()
                .is_active()
        );
    });
}

#[gpui_kit::test]
fn a_yes_is_only_for_the_database_the_question_named(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = start(cx, &temp);
    let notes = |cx: &mut VisualTestContext| cx.update(|w, cx| w.notifications(cx).len());
    let change = |cx: &mut VisualTestContext, to: &str| {
        view.update(cx, |view, cx| {
            let id = view.query().id;
            view.run_quietly(id, &gentle_core::sql::catalog::use_database(to), cx);
        });
    };
    write(&view, cx, "DELETE FROM t");
    // Already there, or still on its way.
    for (at, arrives) in [true, false].into_iter().enumerate() {
        run(&view, cx);
        assert!(asks(cx));
        change(cx, "inventario");
        server.ran().unwrap();
        if arrives {
            server.answer(cx, [ended("inventario", false)]);
        }
        click(cx, "database-run-anyway");
        assert!(!asks(cx));
        assert_eq!(server.ran(), None, "it ran where nobody agreed");
        assert_eq!(notes(cx), at + 1);
        server.answer(cx, [ended("inventario", false)]);
    }
    // Asked again, about the one it is on now.
    run(&view, cx);
    click(cx, "database-run-anyway");
    assert_eq!(server.ran().unwrap(), ["DELETE FROM t"]);
    server.answer(cx, [ended("inventario", false)]);

    run(&view, cx);
    server.answer(cx, [lost()]);
    click(cx, "database-run-anyway");
    assert_eq!(notes(cx), 3);
}

#[gpui_kit::test]
fn a_yes_is_not_for_a_connection_opened_after_the_question(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, dialed) = start(cx, &temp);
    write(&view, cx, "DELETE FROM t");
    run(&view, cx);
    // Its transaction and its settings went with the one it was asked on.
    server.answer(cx, [lost()]);
    view.update_in(cx, |view, window, cx| {
        let id = view.query().id;
        view.reconnect(id, window, cx);
    });
    let mut other = dialed.take_last();
    other.answer(cx, [Event::Connected(session())]);
    assert!(view.read_with(cx, |view, _| view.query().is_ready()));
    click(cx, "database-run-anyway");
    assert_eq!(other.ran(), None);
    run(&view, cx);
    click(cx, "database-run-anyway");
    assert_eq!(other.ran().unwrap(), ["DELETE FROM t"]);
}

#[gpui_kit::test]
fn a_result_behind_the_messages_is_not_shared(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = start(cx, &temp);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    server.ran().unwrap();
    server.answer(cx, [Event::Result(set(&["1"])), ended("master", false)]);
    let shared = |cx: &mut VisualTestContext| {
        ["database-copy", "database-csv", "database-excel"].map(|b| cx.debug_bounds(b).is_some())
    };
    assert_eq!(shared(cx), [true; 3]);
    view.update(cx, |view, cx| {
        view.query_mut().results.tab = Tab::Messages;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(shared(cx), [false; 3]);
}

/// `ALTER DATABASE` can't be in a transaction, nor in a session that uses the
/// database.
#[gpui_kit::test]
fn a_database_changes_state_on_a_connection_of_its_own_to_master(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    view.update_in(cx, |view, window, cx| {
        let connection = view.link_connection_for_test();
        connection.database = "ventas".into();
        let form = crate::features::database::forms::Form::SetState {
            database: "ventas".into(),
            offline: false,
        };
        view.open_form(form, window, cx);
    });
    cx.run_until_parked();
    let (to, own) = dialed.0.borrow_mut().pop().unwrap();
    assert_eq!(to.database, "master");
    own.answer(cx, [Event::Connected(session())]);
    click(cx, "database-form-run");
    assert!(server.sent.next().is_none());
}

#[gpui_kit::test]
fn disconnecting_names_everything_it_would_lose(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut first, dialed) = start(cx, &temp);
    write(&view, cx, "BEGIN TRAN");
    run(&view, cx);
    first.ran().unwrap();
    // It leaves its transaction open where it was, on `master`.
    let Event::Finished(open) = left_open() else {
        unreachable!()
    };
    let database = "master".into();
    first.answer(cx, [Event::Finished(Finished { database, ..open })]);
    let mut second = add(&view, cx, &dialed);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    second.ran().unwrap();
    let lines = view.read_with(cx, |view, cx| view.at_stake(cx));
    assert_eq!(lines.len(), 2, "{lines:?}");
    disconnect(&view, cx);
    assert!(asks(cx));
}
