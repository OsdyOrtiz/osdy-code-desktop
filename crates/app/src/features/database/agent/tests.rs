//! The assistant over a screen whose server the test plays: its tools' calls
//! are left in the mailbox as its extension leaves them, and its session never
//! starts.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use gentle_core::sql::agent::PROMPT;
use gpui_kit::component::WindowExt as _;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

mod memory;

use super::{DatabaseAgent, EXPLAIN, MAILBOX_ENV, POLL, extension, install, own, sessions};
use crate::features::database::driver::{Driver, Event, Plans};
use crate::features::database::names::tests::tell_names;
use crate::features::database::plan::tests::several;
use crate::features::database::query::tests::{Dialed, ended};
use crate::features::database::screen::DatabaseScreen;
use crate::features::database::tests::{
    Server, Temp, click, connection as saved, disconnect, error, run, screen, set, text, write,
};
use crate::features::database::view::DatabaseView;
use crate::features::session::SessionEvent;
use crate::features::workspaces::SavedDatabase;

struct Desk {
    screen: Entity<DatabaseScreen>,
    agent: Entity<DatabaseAgent>,
    view: Entity<DatabaseView>,
    server: Server,
    dialed: Dialed,
    calls: std::cell::Cell<u32>,
}

impl Desk {
    /// Signed in, with the assistant open.
    fn open<'a>(cx: &'a mut TestAppContext, temp: &Temp) -> (Self, &'a mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::features::database::bind_keys(cx);
            cx.set_reduce_motion(true);
        });
        let data = folder(temp);
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let screen = screen(&data, &SavedDatabase::default(), window, cx);
            made = Some(screen.clone());
            gpui_kit::base::Root::new(screen, window, cx)
        });
        cx.simulate_resize(size(px(1500.), px(800.)));
        let screen: Entity<DatabaseScreen> = made.unwrap();
        let (view, agent) = cx.read(|cx| (screen.read(cx).view(), screen.read(cx).agent()));
        let dialed = Dialed::default();
        let dials = dialed.0.clone();
        view.update(cx, |view, _| {
            view.dial = Rc::new(move |connection, _| {
                let (driver, sent) = Driver::recorded();
                let (events, received) = async_channel::unbounded();
                dials
                    .borrow_mut()
                    .push((connection, Server { sent, events }));
                (driver, received)
            });
        });
        let server = Server::connect(&view, cx, true);
        click(cx, "database-assistant");
        let desk = Self {
            screen,
            agent,
            view,
            server,
            dialed,
            calls: Default::default(),
        };
        (desk, cx)
    }

    fn mailbox(&self, cx: &VisualTestContext) -> PathBuf {
        self.agent.read_with(cx, |agent, _| {
            agent.chat.as_ref().unwrap()._mailbox.dir().to_owned()
        })
    }

    /// Leave a call without waiting; its name.
    fn leave(&self, cx: &VisualTestContext, late: u64, tool: &str, params: Value) -> String {
        self.calls.set(self.calls.get() + 1);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let at = now.as_millis() as u64 - late;
        let id = format!("{at}-{:08x}", self.calls.get());
        let call = json!({"tool": tool, "at": at, "params": params});
        std::fs::write(
            self.mailbox(cx).join(format!("{id}.req.json")),
            call.to_string(),
        )
        .unwrap();
        id
    }

    /// Everything the mailbox has for the call: what leaves the app.
    fn read(&self, cx: &mut VisualTestContext, id: &str) -> Option<String> {
        cx.executor().advance_clock(POLL);
        cx.run_until_parked();
        let file = self.mailbox(cx).join(format!("{id}.res.json"));
        std::fs::read_to_string(file).ok()
    }

    fn ask(&self, cx: &mut VisualTestContext, tool: &str, params: Value) -> Result<String, String> {
        let id = self.leave(cx, 0, tool, params);
        let answer = self.read(cx, &id).expect("nobody answered");
        let answer: Value = serde_json::from_str(&answer).unwrap();
        let text = answer["text"].as_str().unwrap().to_owned();
        if answer["ok"] == true {
            Ok(text)
        } else {
            Err(text)
        }
    }

    fn screen(&self, cx: &mut VisualTestContext) -> String {
        self.ask(cx, "db_screen", json!({})).unwrap()
    }

    fn write(&self, cx: &mut VisualTestContext, mode: &str, sql: &str) -> Result<String, String> {
        self.ask(cx, "db_write", json!({"mode": mode, "sql": sql}))
    }

    fn select(&self, cx: &mut VisualTestContext, range: std::ops::Range<usize>) {
        self.view.update(cx, |view, cx| {
            let editor = view.query().script.editor.clone();
            editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
        });
    }
}

/// Another server's, with a Windows sign-in, which reads no password.
fn connection(id: &str) -> gentle_core::sql::connection::Connection {
    gentle_core::sql::connection::Connection {
        id: id.into(),
        auth: gentle_core::sql::connection::Auth::Windows,
        ..saved(false)
    }
}

fn folder(temp: &Temp) -> PathBuf {
    temp.connections().parent().unwrap().to_owned()
}

fn scripts(desk: &Desk, cx: &VisualTestContext) -> Vec<String> {
    desk.view.read_with(cx, |view, cx| {
        let queries = view.queries.iter();
        queries
            .map(|query| query.script.editor.read(cx).text().to_string())
            .collect()
    })
}

#[gpui_kit::test]
fn rows_and_messages_leave_only_when_shared_and_until_another_run(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    let runs = |cx: &mut VisualTestContext, value: &str| {
        run(&desk.view, cx);
        let mut said = error(0);
        said.text = format!("Duplicate key (MSG{value})");
        let events = [
            Event::Result(set(&[value])),
            Event::Message(said),
            ended("ventas", true),
        ];
        desk.server.answer(cx, events);
    };
    write(&desk.view, cx, "SELECT name FROM clientes");
    runs(cx, "SENTINEL");

    let id = desk.leave(cx, 0, "db_screen", json!({}));
    let raw = desk.read(cx, &id).unwrap();
    assert!(!raw.contains("SENTINEL"), "{raw}");
    let told = desk.screen(cx);
    assert!(told.contains("Server: Ventas (PRODUCTION)"), "{told}");
    assert!(told.contains("1| SELECT name FROM clientes"), "{told}");
    assert!(told.contains("failed in 0.02 s with error 208"), "{told}");
    assert!(told.contains("Result 1: 1 rows; columns: name"), "{told}");
    // Nor in an error, whatever is asked.
    let refused = desk.ask(cx, "db_screen", json!({"rows": true}));
    assert!(!refused.unwrap_err().contains("SENTINEL"));

    click(cx, "database-agent-share-result");
    let told = desk.screen(cx);
    assert!(told.contains("[\"SENTINEL\"]") && !told.contains("MSGSENTINEL"));
    click(cx, "database-agent-share-messages");
    let told = desk.screen(cx);
    assert!(told.contains("Error 208, line 1: Duplicate key (MSGSENTINEL)"));
    click(cx, "database-agent-stop-sharing");
    assert!(!desk.screen(cx).contains("SENTINEL"));

    // Another run is another result, even with the same rows and messages.
    click(cx, "database-agent-share-result");
    click(cx, "database-agent-share-messages");
    assert!(desk.screen(cx).contains("MSGSENTINEL"));
    runs(cx, "SENTINEL2");
    assert!(!desk.screen(cx).contains("SENTINEL"));

    // What another query shared isn't this one's.
    click(cx, "database-agent-share-result");
    assert!(desk.screen(cx).contains("SENTINEL2"));
    click(cx, "database-new-query");
    assert!(!desk.screen(cx).contains("SENTINEL"));
}

/// What is sent is what the grid shows when Share is pressed.
#[gpui_kit::test]
fn a_share_has_the_rows_the_grid_shows_and_ends_with_its_filter(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT 1");
    run(&desk.view, cx);
    let events = [
        Event::Result(set(&["Ana", "Eva", "Luis"])),
        ended("a", false),
    ];
    desk.server.answer(cx, events);
    let filter = |cx: &mut VisualTestContext, text: &str, rests: bool| {
        desk.view.update_in(cx, |view, window, cx| {
            let field = view.query().results.filter_field().unwrap();
            field.update(cx, |field, cx| field.set_value(text, window, cx));
            let (id, at) = (view.query().id, view.query().results.shown);
            view.look_for_rows(id, at, cx);
        });
        if rests {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(200));
        }
        cx.run_until_parked();
    };
    let said = |cx: &VisualTestContext| {
        cx.read(|cx| {
            let query = desk.view.read(cx).query();
            let place = (desk.view.entity_id(), query.id);
            desk.agent.read(cx).told(place, query)
        })
    };
    // Reading takes longer than finding the rows.
    let sent = |cx: &mut VisualTestContext| {
        let told = desk.screen(cx);
        let names = ["Ana", "Eva", "Luis"].map(|name| told.contains(&format!("[\"{name}\"]")));
        (names, said(cx))
    };
    let nothing = ([false; 3], "It doesn't see rows or messages.".to_owned());
    let says = |rows: &str| format!("It can read {rows} of result 1.");

    click(cx, "database-agent-share-result");
    assert_eq!(sent(cx), ([true; 3], says("3 rows")));
    // It ends as it is typed, before the rows are found.
    filter(cx, "eva", false);
    assert_eq!(said(cx), nothing.1);
    // What is pressed before they are found has the rows still seen, and ends
    // when they go.
    click(cx, "database-agent-share-result");
    assert_eq!(said(cx), says("3 rows"));
    filter(cx, "eva", true);
    assert_eq!(sent(cx), nothing);

    click(cx, "database-agent-share-result");
    assert_eq!(sent(cx), ([false, true, false], says("1 row")));
    assert!(
        desk.screen(cx)
            .contains("1 rows of 1 that the person's filter leaves")
    );
    filter(cx, "", true);
    assert_eq!(sent(cx), nothing);
    // The same filter again is another one.
    filter(cx, "eva", true);
    assert_eq!(sent(cx), nothing);

    // Sorting changes which rows are the first ones.
    filter(cx, "", true);
    click(cx, "database-agent-share-result");
    assert_eq!(said(cx), says("3 rows"));
    click(cx, "database-header-1");
    assert_eq!(sent(cx), nothing);
    click(cx, "database-header-1");
    click(cx, "database-agent-share-result");
    let told = desk.screen(cx);
    let rows = told.find("[\"Luis\"]").unwrap();
    assert!(told[rows..].starts_with("[\"Luis\"]\n[\"Eva\"]\n[\"Ana\"]"));
}

#[gpui_kit::test]
fn a_shared_change_goes_as_the_grid_shows_it(cx: &mut TestAppContext) {
    use crate::features::database::driver::Asked;
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT name FROM clientes");
    run(&desk.view, cx);
    let batch = Event::Batch {
        at: 0,
        database: "ventas".into(),
    };
    let events = [batch, Event::Result(set(&["Ana"])), ended("ventas", false)];
    desk.server.answer(cx, events);
    // What the server says of the column, and of the table's key.
    let set_of = |row: &[&str]| {
        let mut set = gentle_core::sql::results::ResultSet::default();
        let value = |value: &&str| (!value.is_empty()).then(|| (*value).to_owned());
        set.push(row.iter().map(value).collect());
        set
    };
    let column = [
        "1",
        "0",
        "name",
        "nvarchar(50)",
        "",
        "0",
        "0",
        "0",
        "1",
        "0",
        "",
        "ventas",
        "dbo",
        "clientes",
        "name",
        "",
        "1",
    ];
    click(cx, "database-edit");
    let (_, mut own) = desk.dialed.0.borrow_mut().pop().unwrap();
    let on = crate::features::database::driver::Session {
        database: "ventas".into(),
        ..crate::features::database::tests::session()
    };
    own.answer(cx, [Event::Connected(on)]);
    for answer in [set_of(&column), set_of(&["U ", "name"])] {
        let Some(Asked::Query(_, to)) = own.sent.next() else {
            panic!("nobody asked");
        };
        to.try_send(Ok(answer)).unwrap();
        cx.run_until_parked();
    }
    click(cx, "database-cell-0-1");
    cx.simulate_input("Olga");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    click(cx, "database-agent-share-result");
    let told = desk.screen(cx);
    assert!(
        told.contains("[\"Olga\"]") && !told.contains("Ana"),
        "{told}"
    );
    assert!(told.contains("aren't written"), "{told}");
}

/// What the card says of the shown result and messages is what is sent.
#[gpui_kit::test]
fn a_share_is_of_one_result_and_one_run(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT 1");
    let runs = |cx: &mut VisualTestContext| {
        run(&desk.view, cx);
        let events = [
            Event::Result(set(&["FIRST"])),
            Event::Result(set(&["SECOND"])),
            Event::Message(error(0)),
            ended("ventas", false),
        ];
        desk.server.answer(cx, events);
    };
    let show = |cx: &mut VisualTestContext, at: usize| {
        desk.view.update_in(cx, |view, window, cx| {
            let id = view.query().id;
            view.show_result(id, at, window, cx);
        });
        cx.run_until_parked();
    };
    let said = |cx: &VisualTestContext| {
        cx.read(|cx| {
            let query = desk.view.read(cx).query();
            let place = (desk.view.entity_id(), query.id);
            desk.agent.read(cx).can_read(place, query)
        })
    };
    let sent = |cx: &mut VisualTestContext| {
        let told = desk.screen(cx);
        ["FIRST", "SECOND", "Invalid object"].map(|value| told.contains(value))
    };
    runs(cx);
    click(cx, "database-agent-share-result");
    assert_eq!(said(cx), [Some(true), Some(false)]);
    assert_eq!(sent(cx), [true, false, false]);

    // The first reading after going to the other result.
    show(cx, 1);
    assert_eq!(sent(cx), [false; 3]);
    assert_eq!(said(cx), [Some(false), Some(false)]);
    show(cx, 0);
    assert_eq!(said(cx), [Some(false), Some(false)], "it ended");
    assert_eq!(sent(cx), [false; 3]);

    // The messages are the run's, whatever result shows.
    click(cx, "database-agent-share-messages");
    show(cx, 1);
    assert_eq!(said(cx), [Some(false), Some(true)]);
    assert_eq!(sent(cx), [false, false, true]);
    // Another run that says the same in the same time.
    runs(cx);
    assert_eq!(sent(cx), [false; 3]);
    assert_eq!(said(cx), [Some(false), Some(false)]);

    click(cx, "database-agent-share-result");
    click(cx, "database-agent-share-messages");
    desk.view.update_in(cx, |view, window, cx| {
        // Closed without asking.
        view.query_mut().script.unsaved = false;
        view.close_query(view.query().id, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(sent(cx), [false; 3]);
    let left = desk.agent.read_with(cx, |agent, _| agent.shares.len());
    assert_eq!(left, 0, "nothing is kept of a closed query");
}

#[gpui_kit::test]
fn it_does_not_write_in_a_script_that_runs_or_changed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT 1");
    desk.screen(cx);
    run(&desk.view, cx);
    for mode in ["insert", "replace_all"] {
        let error = desk.write(cx, mode, "SELECT 2").unwrap_err();
        assert!(error.contains("is running"), "{mode}: {error}");
    }
    desk.server.answer(cx, [ended("ventas", false)]);
    write(&desk.view, cx, "SELECT 1, 2");
    for mode in ["insert", "replace_all"] {
        let error = desk.write(cx, mode, "SELECT 2").unwrap_err();
        assert!(error.contains("changed the script"), "{mode}: {error}");
    }
    assert_eq!(text(&desk.view, cx), "SELECT 1, 2");
}

/// The same text does something else in another database.
#[gpui_kit::test]
fn it_does_not_write_after_a_use_until_it_reads_again(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "USE ventas");
    desk.select(cx, 0..3);
    assert!(desk.screen(cx).contains("Current database: master"));
    run(&desk.view, cx);
    desk.server.answer(cx, [ended("ventas", false)]);
    for mode in ["insert", "replace_selection", "replace_all"] {
        let error = desk.write(cx, mode, "DELETE FROM a").unwrap_err();
        assert!(error.contains("current database isn't the one"), "{error}");
        assert_eq!(text(&desk.view, cx), "USE ventas");
    }
    assert!(desk.screen(cx).contains("Current database: ventas"));
    desk.write(cx, "replace_all", "SELECT 1").unwrap();
}

#[gpui_kit::test]
fn a_new_query_goes_to_the_database_it_read(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    let on = |cx: &mut VisualTestContext, database: &str| {
        desk.view.update(cx, |view, _| {
            view.query_mut().database = Some(database.into());
        });
    };
    let error = desk.write(cx, "new_query", "SELECT 1").unwrap_err();
    assert!(error.contains("haven't read"), "{error}");
    on(cx, "ventas");
    assert!(desk.screen(cx).contains("Current database: ventas"));
    // A diagram of another one covers the query meanwhile.
    desk.view.update_in(cx, |view, window, cx| {
        view.open_diagram("otra".into(), None, window, cx);
    });
    desk.write(cx, "new_query", "SELECT 1").unwrap();
    let shown = desk.view.read_with(cx, |view, _| {
        (view.query().database.clone(), view.diagram().is_none())
    });
    assert_eq!(shown, (Some("ventas".into()), true));

    desk.screen(cx);
    on(cx, "otra");
    let error = desk.write(cx, "new_query", "SELECT 2").unwrap_err();
    assert!(error.contains("Call db_screen again"), "{error}");
    assert_eq!(scripts(&desk, cx).len(), 2);
}

#[gpui_kit::test]
fn it_writes_in_the_editor_one_step_at_a_time_and_runs_nothing(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (mut desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT 1");
    desk.screen(cx);
    let told = desk.write(cx, "insert", "DELETE FROM a").unwrap();
    assert!(told.contains("“Query 1”, line 2") && told.contains("hasn't run"));
    assert_eq!(text(&desk.view, cx), "SELECT 1\nDELETE FROM a");

    // What it wrote it knows: no need to read it again. The person is told.
    let notes = |cx: &mut VisualTestContext| cx.update(|window, cx| window.notifications(cx).len());
    assert_eq!(notes(cx), 0);
    desk.write(cx, "replace_selection", "SELECT * FROM a")
        .unwrap();
    assert_eq!(text(&desk.view, cx), "SELECT 1\nSELECT * FROM a");
    desk.write(cx, "replace_all", "SELECT 2").unwrap();
    assert_eq!(text(&desk.view, cx), "SELECT 2");
    assert_eq!(notes(cx), 2);
    click(cx, "database-undo");
    assert_eq!(text(&desk.view, cx), "SELECT 1\nSELECT * FROM a");
    click(cx, "database-undo");
    assert_eq!(text(&desk.view, cx), "SELECT 1\nDELETE FROM a");

    // Another query, while the person goes on writing to the assistant.
    let focused = |cx: &mut VisualTestContext| {
        desk.agent.update_in(cx, |agent, window, cx| {
            let composer = agent.chat.as_ref().unwrap().floating.session.read(cx);
            gpui_kit::Focusable::focus_handle(composer.composer().read(cx), cx).is_focused(window)
        })
    };
    desk.agent.update_in(cx, |agent, window, cx| {
        agent.chat.as_ref().unwrap().floating.focus(window, cx);
    });
    let params = json!({"mode": "new_query", "sql": "SELECT 3", "title": "Three"});
    let told = desk.ask(cx, "db_write", params).unwrap();
    assert!(told.contains("“Query 2”"), "{told}");
    assert_eq!(
        scripts(&desk, cx),
        ["SELECT 1\nDELETE FROM a", "-- Three\nSELECT 3"]
    );
    assert!(focused(cx));

    assert_eq!(desk.server.ran(), None);
    // The first is the explorer's.
    for (_, server) in desk.dialed.0.borrow_mut().iter_mut().skip(1) {
        assert_eq!(server.ran(), None);
    }
}

#[gpui_kit::test]
fn it_writes_only_in_the_query_it_read_and_over_what_it_read(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT 1");
    let refused = |desk: &Desk, cx: &mut VisualTestContext, mode: &str, why: &str| {
        let before = scripts(desk, cx);
        let error = desk.write(cx, mode, "SELECT 2").unwrap_err();
        assert!(error.contains(why), "{mode}: {error}");
        assert_eq!(scripts(desk, cx), before);
    };
    refused(&desk, cx, "insert", "haven't read");

    desk.screen(cx);
    write(&desk.view, cx, "SELECT 1, 2");
    refused(&desk, cx, "replace_all", "changed the script");
    desk.select(cx, 0..6);
    desk.screen(cx);
    desk.select(cx, 7..8);
    refused(
        &desk,
        cx,
        "replace_selection",
        "changed the script or its selection",
    );

    desk.screen(cx);
    click(cx, "database-new-query");
    for mode in ["insert", "replace_all"] {
        refused(&desk, cx, mode, "moved to another query");
    }
    // Closed before the answer: the one shown instead isn't it.
    desk.screen(cx);
    desk.view.update_in(cx, |view, window, cx| {
        view.close_query(view.query().id, window, cx);
    });
    refused(&desk, cx, "insert", "moved to another query");

    desk.view.update(cx, |view, _| view.picking = true);
    refused(&desk, cx, "new_query", "page of connections");
    assert!(desk.screen(cx).contains("page of connections"));
}

#[gpui_kit::test]
fn a_password_stays_in_the_editor(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    let script = "CREATE LOGIN a WITH PASSWORD = 'hunter2';";
    write(&desk.view, cx, script);
    let id = desk.leave(cx, 0, "db_screen", json!({}));
    assert!(!desk.read(cx, &id).unwrap().contains("hunter2"));
    let masked = "CREATE LOGIN a WITH PASSWORD = N'********';";
    for (sql, why) in [(masked, "asterisks"), ("SELECT 1", "holds a password")] {
        let error = desk.write(cx, "replace_all", sql).unwrap_err();
        assert!(error.contains(why), "{error}");
        assert_eq!(text(&desk.view, cx), script);
    }
}

#[gpui_kit::test]
fn calls_at_once_late_or_broken_are_each_answered_as_they_are(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    let first = desk.leave(cx, 1, "db_screen", json!({}));
    let insert = json!({"mode": "insert", "sql": "SELECT 1"});
    let second = desk.leave(cx, 0, "db_write", insert.clone());
    let late = desk.leave(cx, 60_000, "db_write", insert);
    let mailbox = desk.mailbox(cx);
    let broken = "1700000000000-0000beef";
    std::fs::write(mailbox.join(format!("{broken}.req.json")), "{\"tool\"").unwrap();
    // A name of its own could name a file elsewhere.
    std::fs::write(mailbox.join("x.req.json"), "{}").unwrap();

    let answered = |answer: Option<String>, ok: bool| {
        let answer: Value = serde_json::from_str(&answer.unwrap()).unwrap();
        assert_eq!(answer["ok"], ok, "{answer}");
    };
    answered(desk.read(cx, &first), true);
    answered(desk.read(cx, &second), true);
    answered(desk.read(cx, broken), false);
    assert_eq!(desk.read(cx, &late), None, "the model was told it failed");
    assert_eq!(text(&desk.view, cx), "SELECT 1", "written once");
    assert!(mailbox.join("x.req.json").exists());
    assert!(!mailbox.join("x.res.json").exists());

    let run = desk.ask(cx, "bash", json!({"command": "ls"}));
    assert!(run.unwrap_err().contains("There is no tool bash"));
}

#[gpui_kit::test]
fn the_schema_is_the_shown_databases_and_says_when_it_is_not_there(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    let schema = |cx: &mut VisualTestContext| desk.ask(cx, "db_schema", json!({}));
    assert!(schema(cx).unwrap_err().contains("still being read"));
    tell_names(&desk.dialed, cx, "master", &[("clientes", &["id"])]);
    let told = schema(cx).unwrap();
    assert!(told.starts_with("Database master\n") && told.contains("clientes"));
    disconnect(&desk.view, cx);
    assert!(schema(cx).unwrap_err().contains("isn't connected"));
}

#[gpui_kit::test]
fn the_card_hides_goes_to_a_window_and_ends_with_its_mailbox(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    let shown = |cx: &VisualTestContext| desk.agent.read_with(cx, |agent, _| agent.is_shown());
    let session = desk.agent.read_with(cx, |agent, _| {
        agent.chat.as_ref().unwrap().floating.session.clone()
    });
    assert!(shown(cx) && cx.debug_bounds("isolated-example-0").is_some());
    click(cx, "database-agent-hide");
    assert!(!shown(cx) && cx.debug_bounds("database-agent-card").is_none());
    // Hidden, it goes on working.
    desk.screen(cx);

    desk.agent.update_in(cx, DatabaseAgent::toggle);
    desk.agent.update_in(cx, DatabaseAgent::pop_out);
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| cx.windows().len()), 2);
    assert!(cx.debug_bounds("database-agent-card").is_none() && shown(cx));
    desk.screen(cx);
    desk.agent.update_in(cx, DatabaseAgent::move_to_window);
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| cx.windows().len()), 1);
    assert!(cx.debug_bounds("database-agent-card").is_some());
    desk.agent.read_with(cx, |agent, _| {
        assert!(agent.chat.as_ref().unwrap().floating.session == session);
    });

    let mailbox = desk.mailbox(cx);
    assert!(mailbox.is_dir());
    click(cx, "database-agent-close");
    assert!(!shown(cx) && !mailbox.exists());
    desk.agent
        .read_with(cx, |agent, cx| assert_eq!(agent.conversation(cx), None));
}

#[gpui_kit::test]
fn its_owner_hears_only_what_concerns_it(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
    let tell = heard.clone();
    let _listening = cx.update(|_, cx| {
        cx.subscribe(&desk.agent, move |_, event, _| {
            tell.borrow_mut().push(match event {
                super::AgentEvent::Changed => "changed",
                super::AgentEvent::OpenProviders => "providers",
                super::AgentEvent::OpenMemory(_) => "memory",
                super::AgentEvent::Notice { .. } => "notice",
                super::AgentEvent::Alert(_) => "alert",
            });
        })
    });
    desk.agent.update(cx, |agent, cx| {
        let session = agent.chat.as_ref().unwrap().floating.session.clone();
        session.update(cx, |_, cx| {
            cx.emit(SessionEvent::OpenProviders);
            cx.emit(SessionEvent::OpenWeb("http://localhost".into()));
            cx.emit(SessionEvent::NewInWorkspace);
            cx.emit(SessionEvent::ChromeChanged);
        });
    });
    cx.run_until_parked();
    assert_eq!(*heard.borrow(), ["providers", "changed"]);
}

#[gpui_kit::test]
fn what_it_reads_is_of_the_server_and_the_query_shown(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT 'first server'");
    assert!(desk.screen(cx).contains("first server"));
    run(&desk.view, cx);
    desk.server.answer(
        cx,
        [Event::Result(set(&["SENTINEL"])), ended("ventas", false)],
    );
    click(cx, "database-share");
    assert!(desk.screen(cx).contains("SENTINEL"));

    // Another server, with a script of its own.
    let other = connection("2");
    desk.screen
        .update_in(cx, |screen, window, cx| screen.open(other, window, cx));
    cx.run_until_parked();
    let second = cx.read(|cx| desk.screen.read(cx).view());
    assert_ne!(second, desk.view);
    second.update(cx, |view, cx| {
        view.picking = false;
        cx.notify();
    });
    write(&second, cx, "SELECT 'second server'");
    let told = desk.screen(cx);
    assert!(told.contains("second server"));
    assert!(!told.contains("first server") && !told.contains("SENTINEL"));
    // What it writes now is for this one.
    desk.write(cx, "replace_all", "SELECT 2").unwrap();
    assert_eq!(text(&second, cx), "SELECT 2");
    assert_eq!(text(&desk.view, cx), "SELECT 'first server'");
}

#[gpui_kit::test]
fn sharing_from_the_results_is_only_offered_while_it_is_open(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    let shares = |cx: &mut VisualTestContext| cx.debug_bounds("database-share").is_some();
    assert!(!shares(cx), "nothing to share");
    write(&desk.view, cx, "SELECT 1");
    run(&desk.view, cx);
    let answers = [
        Event::Result(set(&["SENTINEL"])),
        Event::Message(error(0)),
        ended("ventas", false),
    ];
    desk.server.answer(cx, answers);
    assert!(shares(cx));
    click(cx, "database-share");
    let told = desk.screen(cx);
    assert!(told.contains("SENTINEL") && !told.contains("Invalid object"));
    // The same button takes it back.
    click(cx, "database-share");
    assert!(!desk.screen(cx).contains("SENTINEL"));
    // Hidden, or ended, the button goes too.
    click(cx, "database-assistant");
    assert!(cx.debug_bounds("database-agent-card").is_none() && !shares(cx));
    click(cx, "database-assistant");
    assert!(cx.debug_bounds("database-agent-card").is_some() && shares(cx));
}

/// A plan goes as rows do: only after the yes, in the words the question
/// listed, and until something else shows.
#[gpui_kit::test]
fn a_plan_is_shared_only_after_the_question_and_while_it_shows(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT 1");
    desk.view.update_in(cx, |view, window, cx| {
        view.start_script(Some(Plans::Estimated), window, cx);
    });
    let plan = [Event::Plan(several()), ended("ventas", false)];
    desk.server.answer(cx, plan);
    let told = desk.screen(cx);
    assert!(told.contains("An estimated execution plan is shown, not shared."));
    assert!(!told.contains("Facturas"), "{told}");

    let value = "database-plan-value: f.Vence < '2026-12-01'";
    click(cx, "database-plan-explain");
    assert!(cx.debug_bounds(value).is_some());
    assert!(cx.debug_bounds("database-plan-actual-values").is_none());
    assert!(!desk.screen(cx).contains("Facturas"), "not answered yet");
    click(cx, "database-plan-ask-no");
    assert!(cx.debug_bounds("database-plan-question").is_none());
    assert!(!desk.screen(cx).contains("Facturas"));
    // Another statement isn't the one that was being read.
    click(cx, "database-plan-explain");
    desk.view.update_in(cx, |view, window, cx| {
        view.turn_statement_for_test(1, window, cx);
        view.turn_statement_for_test(0, window, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("database-plan-question").is_none());

    let shares = |cx: &mut VisualTestContext| {
        click(cx, "database-plan-explain");
        click(cx, "database-plan-ask-yes");
    };
    shares(cx);
    let told = desk.screen(cx);
    assert!(told.contains("Execution plan, estimated, shared by the person:\n| "));
    assert!(told.contains("f.Vence < '2026-12-01'") && told.contains("dbo"));
    // The chat hasn't started: what would be asked waits in it.
    desk.agent.read_with(cx, |agent, cx| {
        let chat = agent.chat.as_ref().unwrap();
        let composer = chat.floating.session.read(cx).composer();
        assert!(chat.floating.shown && !composer.read(cx).value().is_empty());
    });
    click(cx, "database-agent-stop-sharing");
    assert!(desk.screen(cx).contains("not shared"));
    assert!(cx.debug_bounds("database-agent-stop-sharing").is_none());

    // It ends with the statement, and doesn't come back with it.
    shares(cx);
    for statement in [1, 0] {
        desk.view.update_in(cx, |view, window, cx| {
            view.turn_statement_for_test(statement, window, cx);
        });
        cx.run_until_parked();
        assert!(!desk.screen(cx).contains("Facturas"));
    }
    // And with a run.
    shares(cx);
    run(&desk.view, cx);
    let told = desk.screen(cx);
    assert!(!told.contains("Facturas") && !told.contains("execution plan"));
}

/// What its parameters ran with isn't in the script.
#[gpui_kit::test]
fn sharing_an_actual_plan_says_that_it_may_have_data(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT 1");
    desk.view.update_in(cx, |view, window, cx| {
        view.start_script(Some(Plans::Actual), window, cx);
    });
    let ran = several().replacen(
        "<QueryPlan>",
        "<QueryPlan><QueryTimeStats ElapsedTime=\"1200\"/>",
        1,
    );
    let ran = ran.replacen(
        "EstimateRewinds=\"0\">",
        "EstimateRewinds=\"0\"><RunTimeInformation><RunTimeCountersPerThread Thread=\"0\" \
         ActualRows=\"1\" ActualExecutions=\"1\"/></RunTimeInformation>",
        1,
    );
    desk.server
        .answer(cx, [Event::Plan(ran), ended("ventas", false)]);
    click(cx, "database-plan-explain");
    assert!(cx.debug_bounds("database-plan-actual-values").is_some());
}

#[gpui_kit::test]
fn explaining_a_plan_opens_the_chat_and_asks_there(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    click(cx, "database-agent-close");
    desk.agent
        .read_with(cx, |agent, _| assert!(agent.chat.is_none()));
    write(&desk.view, cx, "SELECT 1");
    desk.view.update_in(cx, |view, window, cx| {
        view.start_script(Some(Plans::Estimated), window, cx);
    });
    let plan = [Event::Plan(several()), ended("ventas", false)];
    desk.server.answer(cx, plan);
    click(cx, "database-plan-explain");
    click(cx, "database-plan-ask-yes");
    desk.agent.read_with(cx, |agent, cx| {
        let session = agent.session_for_test().unwrap();
        assert_eq!(session.read(cx).startup_prompt(), Some(EXPLAIN));
    });
    assert!(cx.debug_bounds("database-agent-stop-sharing").is_some());
    assert!(desk.screen(cx).contains("shared by the person"));
}

#[gpui_kit::test]
fn writing_shows_the_query_that_a_diagram_covers(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    desk.view.update_in(cx, |view, window, cx| {
        view.open_diagram("ventas".into(), None, window, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("database-assistant").is_some());
    desk.screen(cx);
    desk.write(cx, "insert", "SELECT 1").unwrap();
    assert!(desk.view.read_with(cx, |view, _| view.diagram().is_none()));
    assert!(text(&desk.view, cx).contains("SELECT 1"));
}

/// Whatever the umask was, and when an earlier version made them.
#[cfg(unix)]
#[test]
fn its_files_are_for_this_user_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let temp = Temp::new();
    let data = folder(&temp);
    let home = data.join("database-agent");
    let old = sessions(&home).join("old.jsonl");
    std::fs::create_dir_all(sessions(&home)).unwrap();
    std::fs::create_dir_all(home.join("mail")).unwrap();
    std::fs::write(&old, "").unwrap();
    let set = |path: &Path, mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(path, mode).unwrap();
    };
    set(&old, 0o644);
    for dir in [&home, &sessions(&home), &home.join("mail")] {
        set(dir, 0o755);
    }
    let (_, _, mailbox) = install(&data).unwrap();
    super::mailbox::answer(mailbox.dir(), "1-00000000", Ok("rows".into()));
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    for dir in [&home, &sessions(&home), &home.join("mail")] {
        assert_eq!(mode(dir), 0o700, "{}", dir.display());
    }
    assert_eq!(mode(&old), 0o600);
    assert_eq!(mode(mailbox.dir()), 0o700);
    assert_eq!(mode(&mailbox.dir().join("1-00000000.res.json")), 0o600);
}

/// A link could take the permissions, and the conversations, somewhere else.
#[cfg(unix)]
#[test]
fn a_folder_of_its_own_that_is_a_link_stops_it_and_nothing_changes() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let temp = Temp::new();
    let data = folder(&temp);
    let home = data.join("database-agent");
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let set = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for (at, linked) in [home.clone(), sessions(&home), home.join("mail")]
        .into_iter()
        .enumerate()
    {
        let theirs = data.join(format!("theirs-{at}"));
        std::fs::create_dir_all(theirs.join("sessions")).unwrap();
        let kept = [theirs.join("a.jsonl"), theirs.join("sessions/b.jsonl")];
        for file in &kept {
            std::fs::write(file, "").unwrap();
            set(file, 0o644);
        }
        set(&theirs, 0o755);
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(linked.parent().unwrap()).unwrap();
        symlink(&theirs, &linked).unwrap();
        let error = install(&data).err().map(|error| error.to_string());
        let error = error.expect("it started");
        assert!(error.contains("is a link"), "{error}");
        assert_eq!(mode(&theirs), 0o755, "{}", linked.display());
        assert!(kept.iter().all(|file| mode(file) == 0o644));
        std::fs::remove_file(&linked).unwrap();
    }
    assert!(install(&data).is_ok());
}

/// The file the app installs, run by Node with a Pi that only writes down what
/// it registers. Without a Node that reads TypeScript there is nothing to run.
#[test]
fn the_extension_refuses_the_shell_and_other_tools_and_sets_its_prompt() {
    let node = |args: &[&std::ffi::OsStr]| {
        pi_rpc::command("node")
            .arg("--experimental-strip-types")
            .args(args)
            .output()
    };
    if !node(&["-e".as_ref(), "0".as_ref()]).is_ok_and(|ran| ran.status.success()) {
        eprintln!("gentle-database.ts: no node that runs TypeScript on PATH; skipping");
        return;
    }
    let temp = Temp::new();
    let dir = folder(&temp);
    let put = |name: &str, text: &str| {
        let file = dir.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    put("gentle-database.ts", &extension());
    for (package, exports) in [
        (
            "typebox",
            "export const Type = new Proxy({}, { get: () => () => ({}) });",
        ),
        (
            "@earendil-works/pi-ai",
            "export const StringEnum = () => ({});",
        ),
    ] {
        let folder = format!("node_modules/{package}");
        put(
            &format!("{folder}/package.json"),
            r#"{"type":"module","main":"index.js"}"#,
        );
        put(&format!("{folder}/index.js"), exports);
    }
    put("mail/keep", "");
    put(
        "run.mjs",
        r#"
import { readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
process.env.GENTLE_DATABASE_DIR = "mail";
process.env.PI_OFFLINE = "1";
const { default: load } = await import("./gentle-database.ts");
const on = {}, tools = [];
load({
	on: (name, hook) => { on[name] = hook; },
	registerTool: (tool) => tools.push(tool.name),
	getActiveTools: () => tools,
	getAllTools: () => tools.map((name) => ({ name, sourceInfo: { path: "/own.ts" } })),
	getCommands: () => [{ name: "other", sourceInfo: { path: "/other.ts" } }],
});
await on.session_start?.({});
// The app, answering what the first message asks.
const asked = [];
const answering = setInterval(() => {
	for (const name of readdirSync("mail").filter((name) => name.endsWith(".req.json"))) {
		const { tool, params } = JSON.parse(readFileSync(`mail/${name}`, "utf8"));
		asked.push({ tool, params });
		rmSync(`mail/${name}`);
		writeFileSync(`mail/${name.replace(".req.", ".res.")}`, JSON.stringify({ ok: true, text: "THE NOTES" }));
	}
}, 20);
const first = await on.before_agent_start?.({ systemPrompt: "another" });
clearInterval(answering);
console.log(JSON.stringify({
	ready: JSON.parse(readFileSync("mail/ready.json", "utf8")),
	shell: on.user_bash?.({ command: "id" }) ?? null,
	other: on.tool_call?.({ toolName: "bash" }) ?? null,
	own: tools.map((toolName) => on.tool_call?.({ toolName }) ?? null),
	prompt: first?.systemPrompt ?? null,
	notes: first?.message ?? null,
	again: await on.before_agent_start({ systemPrompt: "another" }),
	asked,
	umask: process.umask(),
}));
"#,
    );
    let ran = pi_rpc::command("node")
        .args(["--experimental-strip-types", "run.mjs"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    let told: Value = serde_json::from_slice(&ran.stdout).unwrap();
    let own = [
        "db_screen",
        "db_schema",
        "db_write",
        "db_recall",
        "db_remember",
    ];
    assert_eq!(
        told["ready"],
        json!({"tools": own, "sources": ["/own.ts", "/other.ts"], "offline": true})
    );
    let shell = &told["shell"]["result"];
    assert_eq!(shell["exitCode"], 1, "the shell would run: {told}");
    assert!(shell["output"].as_str().unwrap().contains("nothing ran"));
    assert_eq!(told["other"]["block"], true, "{told}");
    assert_eq!(told["own"], json!([null, null, null, null, null]));
    assert_eq!(told["prompt"], PROMPT);
    // Its notes come once, and not in the instructions.
    let notes = json!({"customType": "database-notes", "content": [{"type": "text", "text": "THE NOTES"}], "display": false});
    assert_eq!(told["notes"], notes);
    assert_eq!(told["again"], json!({ "systemPrompt": PROMPT }));
    assert_eq!(told["asked"], json!([{"tool": "start", "params": {}}]));
    #[cfg(unix)]
    assert_eq!(told["umask"], 0o077, "its transcripts would be readable");
}

#[test]
fn its_files_are_its_own() {
    let temp = Temp::new();
    let data = folder(&temp);
    let (home, isolated, mailbox) = install(&data).unwrap();
    assert_eq!(isolated.tools, gentle_core::sql::agent::TOOLS);
    assert_eq!(isolated.mailbox_env, MAILBOX_ENV);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(mailbox.dir()).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o700);
    }
    let written = std::fs::read_to_string(&isolated.extension).unwrap();
    assert_eq!(written, extension());
    let line = written.lines().find(|l| l.starts_with("const PROMPT = "));
    let prompt = line.unwrap().trim_start_matches("const PROMPT = ");
    let prompt: String = serde_json::from_str(prompt.trim_end_matches(';')).unwrap();
    assert_eq!(prompt, PROMPT);

    let ours = sessions(&home).join("a.jsonl");
    let other = data.join("b.jsonl");
    for file in [&ours, &other] {
        std::fs::write(file, "").unwrap();
    }
    assert_eq!(own(&ours, &home), dunce::canonicalize(&ours).ok());
    #[cfg(unix)]
    let link = {
        let link = sessions(&home).join("link.jsonl");
        std::os::unix::fs::symlink(&other, &link).unwrap();
        link
    };
    #[cfg(windows)]
    let link = PathBuf::from("Z:/no/such.jsonl");
    for not in [
        other.as_path(),
        Path::new("/no/such.jsonl"),
        &home,
        &sessions(&home),
        &link,
    ] {
        assert_eq!(own(not, &home), None, "{}", not.display());
    }

    let left = mailbox.dir().to_owned();
    drop(mailbox);
    assert!(!left.exists());
}
