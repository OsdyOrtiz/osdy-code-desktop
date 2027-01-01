//! The results pane, hidden and shown.

// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px};

use super::super::driver::Event;
use super::super::query::tests::{add, ended, key, start};
use super::super::tests::{Temp, click, error, finished, run, set, write};
use super::super::view::DatabaseView;
use super::Tab;

const TOGGLE: &str = "database-results-toggle";

fn press(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(key("cmd-r", "ctrl-r"));
    cx.run_until_parked();
}

fn is_shown(cx: &mut VisualTestContext) -> bool {
    let pane = cx.debug_bounds("database-results").is_some();
    assert_eq!(pane, cx.debug_bounds("database-divider").is_some());
    pane
}

fn height(cx: &mut VisualTestContext, name: &'static str) -> gpui_kit::Pixels {
    cx.debug_bounds(name).unwrap().size.height
}

fn bar(cx: &mut VisualTestContext, name: &'static str) -> bool {
    cx.debug_bounds(name).is_some()
}

#[gpui_kit::test]
fn hidden_results_leave_the_height_to_the_editor_and_come_back_as_they_were(
    cx: &mut TestAppContext,
) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    server.answer(cx, [Event::Result(set(&["a", "b"])), finished(false)]);
    view.update(cx, |view, cx| {
        view.share = 0.3;
        cx.notify();
    });
    cx.run_until_parked();
    let (editor, pane) = (
        height(cx, "database-editor"),
        height(cx, "database-results"),
    );

    click(cx, TOGGLE);
    assert!(!is_shown(cx));
    assert!(height(cx, "database-editor") > editor + pane - px(8.));
    // The bar under the query goes on telling.
    assert!(bar(cx, "database-bar-state: Connected"));
    assert!(bar(cx, "database-bar-time: 00:00:00") && bar(cx, "database-bar-rows: 2 rows"));

    click(cx, TOGGLE);
    assert!(is_shown(cx));
    assert_eq!(height(cx, "database-editor"), editor);
    assert_eq!(height(cx, "database-results"), pane);
}

#[gpui_kit::test]
fn the_shortcut_works_from_the_grid_it_hides(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    server.answer(cx, [Event::Result(set(&["a"])), finished(false)]);
    click(cx, "database-cell-0-1");
    press(cx);
    assert!(!is_shown(cx));
    press(cx);
    assert!(is_shown(cx));
}

fn is_hidden(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.query().results_hidden)
}

#[gpui_kit::test]
fn what_needs_the_results_shows_them_again_in_its_query_alone(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, dialed) = start(cx, &temp);
    press(cx);
    let second = add(&view, cx, &dialed);
    assert!(is_shown(cx), "hiding is of one query");
    write(&view, cx, "SELECT 2");
    press(cx);
    run(&view, cx);
    assert!(is_shown(cx), "a run shows them");
    // Hidden again meanwhile: what went well doesn't need them, an error does.
    press(cx);
    second.answer(cx, [Event::Result(set(&["a"])), finished(false)]);
    assert!(is_hidden(&view, cx));
    view.update(cx, |view, cx| {
        let id = view.query().id;
        view.run_quietly(id, "USE [x]", cx);
    });
    assert!(is_hidden(&view, cx), "nobody asked for it");
    second.answer(cx, [Event::Message(error(0)), ended("ventas", true)]);
    assert!(!is_hidden(&view, cx));
    view.read_with(cx, |view, _| {
        assert_eq!(view.query().results.tab, Tab::Messages);
    });

    // The first is as it was left, until it is asked for a plan.
    click(cx, "database-query-0");
    assert!(!is_shown(cx));
    server.answer(cx, []);
    write(&view, cx, "SELECT 1");
    cx.simulate_keystrokes(key("cmd-l", "ctrl-l"));
    cx.run_until_parked();
    assert!(is_shown(cx));
}
