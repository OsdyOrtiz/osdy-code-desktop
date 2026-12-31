//! The history and the favorites, in files of a temporary folder.

use std::path::PathBuf;

use gentle_core::sql::library::{Entry, Favorite, Favorites, History, Outcome};
use gpui_kit::component::WindowExt as _;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};

use crate::features::database::driver::Event;
use crate::features::database::query::tests::{add, ended, lost, start};
use crate::features::database::tests::{
    Server, Temp, asks, click, disconnect, error, finished, run, session, text, write,
};
use crate::features::database::view::DatabaseView;

fn history_file(temp: &Temp) -> PathBuf {
    temp.connections().with_file_name("database-history.json")
}

fn history(temp: &Temp) -> Vec<Entry> {
    let json = std::fs::read_to_string(history_file(temp)).unwrap_or("[]".into());
    History::parse(&json).unwrap().entries().to_vec()
}

fn favorites(temp: &Temp) -> Vec<Favorite> {
    let file = temp.connections().with_file_name("database-favorites.json");
    let json = std::fs::read_to_string(file).unwrap_or("[]".into());
    Favorites::parse(&json).unwrap().all().to_vec()
}

fn entry(id: &str, sql: &str, server: &str, started: i64) -> Entry {
    Entry {
        id: id.into(),
        sql: sql.into(),
        server: server.into(),
        database: "ventas".into(),
        started,
        elapsed_ms: 1200,
        outcome: Outcome::Done { rows: Some(3) },
    }
}

/// Leave `entries` in the history, as another window does.
fn keep(temp: &Temp, entries: &[Entry]) {
    let mut all = History::default();
    history(temp).into_iter().rev().for_each(|entry| {
        all.add(entry);
    });
    entries.iter().cloned().for_each(|entry| {
        all.add(entry);
    });
    std::fs::write(history_file(temp), serde_json::to_string(&all).unwrap()).unwrap();
}

fn notes(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.notifications(cx).len())
}

fn queries(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> usize {
    view.read_with(cx, |view, _| view.queries.len())
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn is_open(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("database-library-panel").is_some()
}

fn show_favorites(cx: &mut VisualTestContext) {
    if !is_open(cx) {
        click(cx, "database-library");
    }
    let tabs = cx.debug_bounds("database-library-tabs").unwrap();
    let at = point(tabs.right() - px(20.), tabs.center().y);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// The `nth` item, from 1, of the first row's menu.
fn pick(cx: &mut VisualTestContext, nth: usize) {
    click(cx, "database-library-more-0");
    press(cx, &format!("{}enter", "down ".repeat(nth)));
}

/// Name the script and save it.
fn save_as(cx: &mut VisualTestContext, name: &str) {
    assert!(asks(cx));
    cx.simulate_input(name);
    press(cx, "enter");
    assert!(!asks(cx));
}

#[gpui_kit::test]
fn a_run_is_kept_masked_and_with_how_it_ended(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, _dialed) = start(cx, &temp);
    let mut runs = |cx: &mut VisualTestContext, sql: &str, answers: Vec<Event>| {
        write(&view, cx, sql);
        run(&view, cx);
        assert!(history(&temp).iter().all(|entry| entry.sql != sql));
        server.ran().unwrap();
        server.answer(cx, answers);
    };
    let login = "CREATE LOGIN a WITH PASSWORD = 's3cret-word'";
    runs(cx, login, vec![ended("master", false)]);
    let kept = std::fs::read_to_string(history_file(&temp)).unwrap();
    assert!(!kept.contains("s3cret-word"));
    let first = history(&temp).remove(0);
    assert!(
        first
            .sql
            .starts_with("CREATE LOGIN a WITH PASSWORD = N'***")
    );
    assert_eq!(first.server, "Ventas · db.example.com");
    assert_eq!(first.database, "master", "where it started");
    assert_eq!(
        (first.elapsed_ms, first.outcome),
        (20, Outcome::Done { rows: None })
    );
    let age = crate::features::usage::now_ms() - first.started;
    assert!((0..60_000).contains(&age));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(history_file(&temp))
            .unwrap()
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }

    let outcome = || history(&temp).remove(0).outcome;
    runs(
        cx,
        "UPDATE t SET a = 1 WHERE b = 2",
        vec![Event::Affected(7), ended("master", false)],
    );
    assert_eq!(outcome(), Outcome::Done { rows: Some(7) });
    runs(
        cx,
        "SELECT 1/0",
        vec![Event::Message(error(0)), ended("master", true)],
    );
    assert_eq!(outcome(), Outcome::Failed { number: 208 });
}

#[gpui_kit::test]
fn a_change_of_database_is_not_kept_but_a_lost_run_is(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    view.update(cx, |view, cx| {
        let id = view.query().id;
        view.run_quietly(id, "USE [ventas]", cx);
    });
    server.ran().unwrap();
    server.answer(cx, [ended("ventas", false)]);
    assert_eq!(history(&temp), []);

    write(&view, cx, "SELECT 1");
    run(&view, cx);
    server.ran().unwrap();
    server.answer(cx, [lost()]);
    let kept = history(&temp);
    assert_eq!(
        (kept[0].outcome, &*kept[0].database),
        (Outcome::Lost, "ventas")
    );

    // Stopped by disconnecting.
    click(cx, "database-reconnect");
    let mut again = dialed.take_last();
    again.answer(cx, [Event::Connected(session())]);
    again.ran().unwrap();
    again.answer(cx, [ended("ventas", false)]);
    write(&view, cx, "WAITFOR DELAY '01:00'");
    run(&view, cx);
    disconnect(&view, cx);
    press(cx, "enter");
    assert_eq!(history(&temp).len(), 2);
    assert_eq!(history(&temp)[0].outcome, Outcome::Cancelled);
}

#[gpui_kit::test]
fn a_history_that_cannot_be_read_is_left_alone_and_said_once(cx: &mut TestAppContext) {
    let temp = Temp::new();
    std::fs::write(history_file(&temp), "[{\"id\":").unwrap();
    let (view, cx, mut server, _dialed) = start(cx, &temp);
    for sql in ["SELECT 1", "SELECT 2"] {
        write(&view, cx, sql);
        run(&view, cx);
        assert_eq!(server.ran().unwrap(), [sql]);
        server.answer(cx, [ended("master", false)]);
        assert_eq!(notes(cx), 1);
    }
    let kept = std::fs::read_to_string(history_file(&temp)).unwrap();
    assert_eq!(kept, "[{\"id\":");
    // The panel says it, and doesn't look empty.
    cx.update(|window, cx| window.clear_notifications(cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    click(cx, "database-library");
    assert!(cx.debug_bounds("database-library-broken").is_some());
}

#[gpui_kit::test]
fn what_two_windows_keep_survives(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut first, dialed) = start(cx, &temp);
    let mut second = add(&view, cx, &dialed);
    // Two at once.
    write(&view, cx, "SELECT 2");
    run(&view, cx);
    click(cx, "database-query-0");
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    first.ran().unwrap();
    second.ran().unwrap();
    first.events.try_send(finished(false)).unwrap();
    second.answer(cx, [finished(false)]);
    // Another window's, before the next.
    keep(&temp, &[entry("other", "SELECT 'other'", "x", 5)]);
    write(&view, cx, "SELECT 3");
    run(&view, cx);
    first.ran().unwrap();
    first.answer(cx, [finished(false)]);
    let mut kept: Vec<_> = history(&temp).into_iter().map(|entry| entry.sql).collect();
    kept.sort();
    assert_eq!(kept, ["SELECT 'other'", "SELECT 1", "SELECT 2", "SELECT 3"]);
}

#[gpui_kit::test]
fn opening_one_never_runs_it_nor_replaces_the_script(cx: &mut TestAppContext) {
    let temp = Temp::new();
    keep(
        &temp,
        &[
            entry("a", "-- informe\nSELECT 'here'", "Otra · db.example.com", 1),
            entry("b", "SELECT 'elsewhere'", "Ventas · other.example.com", 2),
        ],
    );
    let (view, cx, mut server, dialed) = start(cx, &temp);
    write(&view, cx, "SELECT 'mine'");
    let mine = |cx: &VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.queries[0].script.editor.read(cx).text().to_string()
        })
    };
    let mut opened = |cx: &mut VisualTestContext| {
        let connected: Server = dialed.take_last();
        connected.answer(cx, [Event::Connected(session())]);
        let mut connected = connected;
        let ran = connected.ran();
        assert_eq!(mine(cx), "SELECT 'mine'");
        assert!(server.sent.next().is_none());
        ran
    };
    click(cx, "database-library");
    // Newest first; its database is another server's.
    click(cx, "database-library-row-0");
    assert!(!is_open(cx));
    assert_eq!(queries(&view, cx), 2);
    assert_eq!(text(&view, cx), "SELECT 'elsewhere'");
    assert_eq!(opened(cx), None);

    click(cx, "database-library");
    click(cx, "database-library-row-1");
    assert_eq!(queries(&view, cx), 3);
    assert_eq!(text(&view, cx), "-- informe\nSELECT 'here'");
    // Only on its way to its database.
    assert_eq!(opened(cx).unwrap(), ["USE [ventas]\n"]);
}

#[gpui_kit::test]
fn the_panel_is_used_from_the_keyboard(cx: &mut TestAppContext) {
    let temp = Temp::new();
    keep(
        &temp,
        &[
            entry("a", "SELECT * FROM clientes", "x", 1),
            entry("b", "SELECT * FROM ordenes", "x", 2),
            entry("c", "SELECT nombre FROM clientes", "x", 3),
        ],
    );
    let (view, cx, _server, _dialed) = start(cx, &temp);
    write(&view, cx, "a");
    click(cx, "database-library");
    assert!(cx.debug_bounds("database-library-row-2").is_some());
    press(cx, "escape");
    assert!(!is_open(cx));
    cx.simulate_input("x");
    assert!(
        text(&view, cx).contains('x'),
        "the keyboard is the editor's again"
    );

    click(cx, "database-library");
    cx.simulate_input("CLIENTES");
    cx.run_until_parked();
    assert!(cx.debug_bounds("database-library-row-2").is_none());
    press(cx, "down enter");
    assert_eq!(text(&view, cx), "SELECT * FROM clientes");
    click(cx, "database-library");
    cx.simulate_input("zzz");
    cx.run_until_parked();
    assert!(cx.debug_bounds("database-library-empty").is_some());
    press(cx, "enter");
    assert!(is_open(cx));
}

#[gpui_kit::test]
fn enter_waits_for_what_was_just_typed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    keep(
        &temp,
        &[
            entry("a", "SELECT 7", "x", 1),
            entry("b", "SELECT 1", "x", 2),
        ],
    );
    let (view, cx, _server, _dialed) = start(cx, &temp);
    click(cx, "database-library");
    // One key after the other, before anything looks for them.
    for key in ["7", "enter"] {
        cx.update(|window, cx| {
            window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
        });
    }
    cx.run_until_parked();
    assert!(!is_open(cx));
    assert_eq!(text(&view, cx), "SELECT 7");
}

#[gpui_kit::test]
fn an_enter_that_waits_goes_with_the_list_it_was_for(cx: &mut TestAppContext) {
    let temp = Temp::new();
    keep(&temp, &[entry("a", "SELECT 7", "x", 1)]);
    // The other list can't be read, so nothing new is looked for in it.
    let file = temp.connections().with_file_name("database-favorites.json");
    std::fs::write(file, "[{").unwrap();
    let (view, cx, _server, _dialed) = start(cx, &temp);
    click(cx, "database-library");
    for key in ["7", "enter"] {
        cx.update(|window, cx| {
            window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
        });
    }
    // The task is waiting; its tab changes.
    view.update(cx, |view, cx| {
        assert!(view.library.looking.is_some());
        view.library.tab = super::Tab::Favorites;
        view.library.stale = true;
        view.look_for_scripts(cx);
    });
    cx.run_until_parked();
    assert!(
        is_open(cx) && queries(&view, cx) == 1,
        "it opened one of the other list"
    );
}

#[gpui_kit::test]
fn a_script_that_lost_its_password_says_so_when_it_comes_back(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let login = "ALTER LOGIN a WITH PASSWORD = 's3cret-word'";
    keep(
        &temp,
        &[entry("a", login, "x", 1), entry("b", "SELECT 1", "x", 2)],
    );
    let (view, cx, _server, _dialed) = start(cx, &temp);
    click(cx, "database-library");
    click(cx, "database-library-row-0");
    assert_eq!(notes(cx), 0);
    click(cx, "database-library");
    click(cx, "database-library-row-1");
    assert!(text(&view, cx).starts_with("ALTER LOGIN a WITH PASSWORD = N'***"));
    assert_eq!(notes(cx), 1);
    // The notice is over the button.
    cx.update(|window, cx| window.clear_notifications(cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    click(cx, "database-library");
    click(cx, "database-library-more-1");
    press(cx, "down down enter");
    assert_eq!(notes(cx), 1, "inserted");
}

#[gpui_kit::test]
fn a_row_can_be_inserted_copied_deleted_and_all_cleared(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let old = entry("a", "SELECT 1", "x", 1);
    keep(&temp, &[old.clone(), entry("b", "SELECT 2", "x", 2)]);
    let (view, cx, mut server, _dialed) = start(cx, &temp);
    write(&view, cx, "SELECT 0");
    click(cx, "database-library");
    pick(cx, 2);
    assert_eq!(text(&view, cx), "SELECT 0\nGO\n\nSELECT 2");
    assert!(!is_open(cx) && server.sent.next().is_none());
    click(cx, "database-library");
    pick(cx, 3);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("SELECT 2"));
    // Save as favorite, and then Delete.
    pick(cx, 5);
    assert_eq!(history(&temp), [old]);

    click(cx, "database-library-clear");
    assert!(asks(cx));
    press(cx, "escape");
    assert_eq!(history(&temp).len(), 1);
    click(cx, "database-library-clear");
    press(cx, "enter");
    assert_eq!(history(&temp), []);
    assert!(cx.debug_bounds("database-library-empty").is_some());
    assert!(cx.debug_bounds("database-library-clear").is_none());
}

#[gpui_kit::test]
fn a_favorite_goes_and_comes_back(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    // Nothing to save.
    click(cx, "database-favorite");
    assert!(!asks(cx));

    write(&view, cx, "SELECT 1");
    click(cx, "database-favorite");
    assert!(cx.debug_bounds("database-favorite-masked").is_none());
    // A name is needed.
    press(cx, "enter");
    assert!(asks(cx));
    save_as(cx, "Uno");
    write(&view, cx, "ALTER LOGIN a WITH PASSWORD = 's3cret-word'");
    click(cx, "database-favorite");
    assert!(cx.debug_bounds("database-favorite-masked").is_some());
    click(cx, "database-favorite-database");
    // Back to the name.
    click(cx, "database-favorite-name");
    save_as(cx, "Clave");
    let saved = favorites(&temp);
    let names: Vec<_> = saved
        .iter()
        .map(|f| (&*f.name, f.database.as_deref()))
        .collect();
    assert_eq!(names, [("Uno", Some("master")), ("Clave", None)]);
    assert!(!saved[1].sql.contains("s3cret-word"));
    assert_eq!(saved[0].sql, "SELECT 1");

    // Open, insert, copy, rename, replace, up, down, delete.
    show_favorites(cx);
    pick(cx, 4);
    press(cx, key_all());
    save_as(cx, "Primera");
    assert_eq!(favorites(&temp)[0].name, "Primera");
    show_favorites(cx);
    pick(cx, 5);
    let replaced = &favorites(&temp)[0];
    assert!(replaced.sql.starts_with("ALTER LOGIN") && !replaced.sql.contains("s3cret-word"));
    assert_eq!(notes(cx), 1, "its password wasn't saved");
    // The first can't go up, so its menu's next is Down.
    show_favorites(cx);
    pick(cx, 6);
    assert_eq!(favorites(&temp)[0].name, "Clave");
    pick(cx, 7);
    assert_eq!(favorites(&temp).len(), 1);

    cx.simulate_input("prim");
    cx.run_until_parked();
    press(cx, "enter");
    assert!(text(&view, cx).starts_with("ALTER LOGIN a WITH PASSWORD = N'***"));
    assert_eq!(queries(&view, cx), 2);
    dialed.take_last().answer(cx, [Event::Connected(session())]);
    assert!(server.sent.next().is_none());
}

fn key_all() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    }
}
