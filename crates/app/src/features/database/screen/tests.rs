//! The screen over two saved servers, whose connections the test plays.

use std::cell::RefCell;
use std::rc::Rc;

use gentle_core::sql::connection::{Auth, Connection};
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};

use super::DatabaseScreen;
use crate::features::database::driver::{Driver, Event};
use crate::features::database::servers::State;
use crate::features::database::store;
use crate::features::database::tests::{
    Server, Temp, asks, connection, finished, left_open, run, session, text, write,
};
use crate::features::database::view::{DatabaseView, Work};
use crate::features::workspaces::{SavedDatabase, SavedQuery, SavedServer};

type Dialed = Rc<RefCell<Vec<(String, Server)>>>;

/// Windows sign-ins, which read no password.
fn server(id: &str) -> Connection {
    Connection {
        id: id.into(),
        name: format!("Server {id}"),
        server: format!("{id}.example.com"),
        auth: Auth::Windows,
        ..connection(false)
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
    saved: SavedDatabase,
) -> (Entity<DatabaseScreen>, &'a mut VisualTestContext, Dialed) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::features::database::bind_keys(cx);
        cx.set_reduce_motion(true);
    });
    let file = temp.connections();
    store::update(&file, |list| list.extend([server("a"), server("b")])).unwrap();
    let dialed = Dialed::default();
    let to = dialed.clone();
    let mut screen = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let dial = Rc::new(move |connection: Connection, _| {
                let (driver, sent) = Driver::recorded();
                let (events, received) = async_channel::unbounded();
                let server = Server { sent, events };
                to.borrow_mut().push((connection.id, server));
                (driver, received)
            });
            let cwd = file.parent().unwrap().into();
            DatabaseScreen::with_store(cwd, Ok(file), dial, &saved, window, cx)
        });
        screen = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    (screen.unwrap(), cx, dialed)
}

fn view(screen: &Entity<DatabaseScreen>, cx: &VisualTestContext) -> Entity<DatabaseView> {
    screen.read_with(cx, |screen, _| screen.view())
}

/// Choose a server as its menu does.
fn choose(screen: &Entity<DatabaseScreen>, cx: &mut VisualTestContext, id: &str) {
    screen.update_in(cx, |screen, window, cx| screen.open(server(id), window, cx));
    cx.run_until_parked();
}

fn states(screen: &Entity<DatabaseScreen>, cx: &VisualTestContext) -> Vec<(String, State, bool)> {
    screen.read_with(cx, |screen, cx| {
        let rows = screen.rows(cx).into_iter();
        rows.map(|row| (row.connection.id, row.state, row.shown))
            .collect()
    })
}

/// The next connection opened, which must be to `id`.
fn dialed_to(dialed: &Dialed, id: &str) -> Server {
    let (to, server) = dialed.borrow_mut().remove(0);
    assert_eq!(to, id);
    server
}

#[gpui_kit::test]
fn each_server_keeps_its_queries_while_another_shows(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (screen, cx, dialed) = open(cx, &temp, SavedDatabase::default());
    assert!(dialed.borrow().is_empty());
    let state = |id: &str, state, shown| (id.to_owned(), state, shown);
    choose(&screen, cx, "a");
    assert_eq!(
        states(&screen, cx),
        [
            state("a", State::Connecting, true),
            state("b", State::Off, false)
        ]
    );
    let mut a = dialed_to(&dialed, "a");
    a.answer(cx, [Event::Connected(session())]);
    let explorer = dialed_to(&dialed, "a");
    let first = view(&screen, cx);
    write(&first, cx, "SELECT 'a'");
    run(&first, cx);
    a.ran().unwrap();

    choose(&screen, cx, "b");
    let b = dialed_to(&dialed, "b");
    b.answer(cx, [Event::Connected(session())]);
    let second = view(&screen, cx);
    assert_ne!(first, second);
    assert_eq!(text(&second, cx), "");
    assert_eq!(
        states(&screen, cx),
        [state("a", State::On, false), state("b", State::On, true)]
    );
    // Still running, and answered while it is hidden.
    assert!(!a.sent.cancelled() && !explorer.events.is_closed());
    a.answer(cx, [left_open()]);
    write(&second, cx, "SELECT 'b'");
    run(&second, cx);
    let work = |cx: &VisualTestContext| screen.read_with(cx, |screen, cx| screen.work(cx));
    assert_eq!(
        work(cx),
        Work {
            running: 1,
            transactions: 1,
            unsaved: 2,
            changes: 0,
            designs: 0
        }
    );

    // Going back connects to nothing.
    dialed.borrow_mut().clear();
    choose(&screen, cx, "a");
    assert_eq!(view(&screen, cx), first);
    assert_eq!(text(&first, cx), "SELECT 'a'");
    assert!(dialed.borrow().is_empty());

    // Disconnecting is only of the one shown, and asks.
    screen.update_in(cx, |screen, window, cx| screen.disconnect(window, cx));
    assert!(asks(cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        states(&screen, cx),
        [state("a", State::Off, true), state("b", State::On, false)]
    );
    assert_eq!(work(cx).transactions, 0);
    b.answer(cx, [finished(false)]);
    assert_eq!(work(cx).running, 0);
}

#[gpui_kit::test]
fn a_server_without_anything_to_keep_is_let_go(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (screen, cx, dialed) = open(cx, &temp, SavedDatabase::default());
    let count = |cx: &VisualTestContext| screen.read_with(cx, |screen, _| screen.count());
    choose(&screen, cx, "a");
    let a = dialed_to(&dialed, "a");
    a.answer(cx, [Event::Connected(session())]);
    // The form on a new one, and back.
    screen.update_in(cx, |screen, window, cx| screen.edit(None, window, cx));
    cx.run_until_parked();
    assert_eq!(count(cx), 2);
    assert!(view(&screen, cx).read_with(cx, |view, _| view.connections.form.is_some()));
    choose(&screen, cx, "a");
    assert_eq!(count(cx), 1);
    assert!(!a.events.is_closed());
    assert!(!view(&screen, cx).read_with(cx, |view, _| view.picking));

    // Marked as production while connected, it asks from now on.
    let marked = Connection {
        production: true,
        ..server("a")
    };
    screen.update_in(cx, |screen, window, cx| {
        screen.edit(Some(marked), window, cx);
        screen
            .view()
            .update(cx, |view, cx| view.submit(true, window, cx));
    });
    cx.run_until_parked();
    let shown = view(&screen, cx);
    assert!(!shown.read_with(cx, |view, _| view.picking));
    for place in [
        "database-server-environment: Production",
        "database-bar-environment: Production",
    ] {
        assert!(cx.debug_bounds(place).is_some(), "{place}");
    }
    write(&shown, cx, "INSERT a VALUES (1)");
    run(&shown, cx);
    assert!(asks(cx));
}

#[gpui_kit::test]
fn what_is_saved_comes_back_without_connecting(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let file = temp.connections().with_file_name("informe.sql");
    std::fs::write(&file, "SELECT 1").unwrap();
    let query = |file: Option<_>, database: &str| SavedQuery {
        file,
        database: Some(database.into()),
    };
    let saved = SavedDatabase {
        shown: false,
        servers: vec![
            SavedServer {
                connection: "a".into(),
                queries: vec![query(None, "ventas")],
                active: 0,
            },
            SavedServer {
                connection: "b".into(),
                queries: vec![query(Some(file), "contabilidad")],
                active: 0,
            },
        ],
        active: 1,
        agent: None,
    };
    let (screen, cx, dialed) = open(cx, &temp, saved.clone());
    assert_eq!(
        screen.read_with(cx, |screen, cx| screen.snapshot(cx)),
        saved
    );
    assert_eq!(text(&view(&screen, cx), cx), "SELECT 1");
    assert!(dialed.borrow().is_empty());
}
