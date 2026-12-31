//! Typing in a query's editor, with what its database holds told by the test.

// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use crate::features::database::driver::Asked;
use crate::features::database::names::tests::{is_about_names, tell_names};
use crate::features::database::query::tests::{Dialed, ended, key, start};
use crate::features::database::tests::{Temp, error, text, write};
use crate::features::database::view::DatabaseView;

/// What the menu offers, best first; nothing when it is closed.
fn offered(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, cx| {
        let editor = view.query().script.editor.read(cx);
        let menu = editor.completion_menu_state();
        let items = menu.open.then_some(&menu.items).into_iter().flatten();
        items.map(|item| item.label.clone()).collect()
    })
}

/// Type over an empty script.
fn type_in(view: &Entity<DatabaseView>, cx: &mut VisualTestContext, typed: &str) {
    write(view, cx, "");
    view.update_in(cx, |view, window, cx| view.focus_content(window, cx));
    cx.simulate_input(typed);
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn told(cx: &mut VisualTestContext, dialed: &Dialed) {
    let tables: &[(&str, &[&str])] = &[("clientes", &["id", "nombre"]), ("Order Details", &["id"])];
    tell_names(dialed, cx, "master", tables);
}

#[gpui_kit::test]
fn names_are_of_the_querys_own_database(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    told(cx, &dialed);
    type_in(&view, cx, "SELECT * FROM cli");
    assert_eq!(offered(&view, cx)[0], "clientes");

    // As the picker does.
    view.update(cx, |view, cx| {
        let id = view.query().id;
        view.change_database(id, "USE [ventas]", cx);
    });
    server.ran().unwrap();
    server.answer(cx, [ended("ventas", false)]);
    tell_names(&dialed, cx, "ventas", &[("cliches", &["id"])]);
    type_in(&view, cx, "SELECT * FROM cli");
    let names = offered(&view, cx);
    assert_eq!(names[0], "cliches");
    assert!(!names.contains(&"clientes".to_owned()));
}

#[gpui_kit::test]
fn without_names_the_languages_words_are_still_offered(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    // Still being read, and then refused.
    type_in(&view, cx, "SEL");
    assert_eq!(offered(&view, cx)[0], "SELECT");
    loop {
        let asked = dialed.0.borrow_mut()[0].1.sent.next();
        if let Asked::Query(sql, reply) = asked.unwrap()
            && is_about_names(&sql)
        {
            reply.try_send(Err(error(0))).unwrap();
            break;
        }
    }
    cx.run_until_parked();
    type_in(&view, cx, "SEL");
    assert_eq!(offered(&view, cx)[0], "SELECT");
}

#[gpui_kit::test]
fn accepting_replaces_the_word(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    told(cx, &dialed);
    for accept in ["enter", "tab"] {
        type_in(&view, cx, "SELECT * FROM cl");
        cx.simulate_input("i");
        cx.run_until_parked();
        press(cx, accept);
        assert_eq!(text(&view, cx), "SELECT * FROM clientes", "{accept}");
        assert!(offered(&view, cx).is_empty());
    }
    // The bracket's pair, which the editor closes by itself, goes with it.
    type_in(&view, cx, "SELECT * FROM [Ord");
    press(cx, "enter");
    assert_eq!(text(&view, cx), "SELECT * FROM [Order Details]");

    // Esc closes it, and the one chosen with the arrows goes in.
    type_in(&view, cx, "SELECT c FROM clientes c WHERE no");
    assert!(!offered(&view, cx).is_empty());
    press(cx, "escape");
    assert!(offered(&view, cx).is_empty());
    view.update(cx, |view, cx| {
        let editor = view.query().script.editor.clone();
        editor.update(cx, |editor, cx| editor.set_selected_range(8..8, cx));
    });
    cx.simulate_input(".");
    cx.run_until_parked();
    assert_eq!(offered(&view, cx), ["id", "nombre"]);
    press(cx, "down enter");
    assert_eq!(text(&view, cx), "SELECT c.nombre FROM clientes c WHERE no");
}

#[gpui_kit::test]
fn tab_indents_and_enter_breaks_the_line_without_a_menu(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    told(cx, &dialed);
    type_in(&view, cx, "SELECT 1 ");
    assert!(offered(&view, cx).is_empty());
    press(cx, "home tab");
    let indented = text(&view, cx);
    assert!(indented.ends_with("SELECT 1 ") && indented.len() > 9);

    // Neither a word already whole nor an alias has anything to accept.
    for line in [
        "go",
        "BEGIN TRAN",
        "SELECT * from",
        "SELECT * FROM CLIENTES",
        "SELECT * FROM clientes c",
        "SELECT * FROM clientes cl",
        "SELECT id FROM clientes ORDER BY id",
    ] {
        type_in(&view, cx, line);
        assert_eq!(offered(&view, cx), [""; 0], "{line}");
        press(cx, "enter");
        assert_eq!(text(&view, cx), format!("{line}\n"));
    }
    // Asked for, what goes on from it is there.
    type_in(&view, cx, "begin");
    press(cx, "ctrl-space");
    assert!(offered(&view, cx).contains(&"BEGIN TRANSACTION".to_owned()));
}

#[gpui_kit::test]
fn the_menu_opens_when_asked_and_never_in_a_text(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    told(cx, &dialed);
    type_in(&view, cx, "SELECT * FROM ");
    assert!(offered(&view, cx).is_empty());
    press(cx, "ctrl-space");
    assert_eq!(offered(&view, cx)[..2], ["Order Details", "clientes"]);
    press(cx, "down enter");
    assert_eq!(text(&view, cx), "SELECT * FROM clientes");

    for quiet in ["SELECT 'cli", "-- cli"] {
        type_in(&view, cx, quiet);
        assert!(offered(&view, cx).is_empty(), "{quiet}");
        press(cx, "ctrl-space");
        assert!(offered(&view, cx).is_empty(), "{quiet}");
    }
    type_in(&view, cx, "DECLARE @total int; SELECT @");
    assert_eq!(offered(&view, cx)[0], "@total");

    // What the app itself writes doesn't open it.
    write(&view, cx, "SELECT * FROM cli");
    press(cx, key("cmd-/", "ctrl-/"));
    assert!(offered(&view, cx).is_empty());
}
