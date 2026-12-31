//! A database's diagram beside the queries, with what the database holds told
//! by the test on the explorer's connection.

// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::component::WindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use crate::features::database::driver::Asked;
use crate::features::database::names::tests::{is_about_names, tell_schema};
use crate::features::database::query::tests::{Dialed, start};
use crate::features::database::tests::{Temp, click, disconnect, error, run, write};
use crate::features::database::view::DatabaseView;
use crate::features::genui::TableEvent;

type Tables = Vec<(String, Vec<String>)>;

/// `t00`, `t01`…, with an `id` each.
fn many(count: usize) -> Tables {
    (0..count)
        .map(|n| (format!("t{n:02}"), vec!["id".into()]))
        .collect()
}

fn tell(dialed: &Dialed, cx: &mut VisualTestContext, tables: &Tables, links: &[(&str, &str)]) {
    let columns: Vec<Vec<&str>> = (tables.iter())
        .map(|(_, columns)| columns.iter().map(String::as_str).collect())
        .collect();
    let tables: Vec<(&str, &[&str])> = (tables.iter().zip(&columns))
        .map(|((name, _), columns)| (name.as_str(), columns.as_slice()))
        .collect();
    tell_schema(dialed, cx, "ventas", &tables, links);
    redraw(cx);
}

/// The first frame measures the canvas, the second fits the tables in it.
fn redraw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn open(view: &Entity<DatabaseView>, cx: &mut VisualTestContext, table: Option<&str>) {
    view.update_in(cx, |view, window, cx| {
        let table = table.map(|name| ("dbo".to_owned(), name.to_owned()));
        view.open_diagram("ventas".into(), table, window, cx);
    });
    redraw(cx);
}

/// The tables drawn, without their schema.
fn drawn(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| {
        let tables = view.diagram().unwrap().drawn().iter();
        tables.map(|(_, name)| name.clone()).collect()
    })
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_diagram_is_a_tab_beside_the_queries(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    write(&view, cx, "SELECT 1");
    let saved = view.read_with(cx, |view, _| view.snapshot());
    open(&view, cx, None);
    assert!(shown(cx, "database-diagram-0") && shown(cx, "database-diagram-loading"));
    let tables = vec![
        (
            "clientes".to_owned(),
            vec!["id".to_owned(), "nombre".into()],
        ),
        ("facturas".to_owned(), vec!["id".into(), "cliente".into()]),
    ];
    tell(&dialed, cx, &tables, &[("facturas", "clientes")]);
    assert!(!shown(cx, "database-diagram-loading"));
    assert_eq!(drawn(&view, cx), ["clientes", "facturas"]);
    assert!(server.sent.next().is_none());

    // The query behind it doesn't run from here.
    run(&view, cx);
    assert!(server.sent.next().is_none());
    // Not saved, and opened once.
    assert_eq!(view.read_with(cx, |view, _| view.snapshot()), saved);
    open(&view, cx, None);
    assert_eq!(view.read_with(cx, |view, _| view.diagrams.len()), 1);

    // Round the tabs, and back to the query by its own.
    let on_diagram = |cx: &VisualTestContext| view.read_with(cx, |v, _| v.diagram().is_some());
    for now in [false, true] {
        view.update_in(cx, |view, window, cx| view.cycle_query(true, window, cx));
        assert_eq!(on_diagram(cx), now);
    }
    click(cx, "database-query-0");
    assert!(!on_diagram(cx) && shown(cx, "database-run"));
    click(cx, "database-diagram-0");
    assert!(on_diagram(cx) && !shown(cx, "database-run"));

    // Copied with its names.
    click(cx, "database-diagram-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let copied = copied.unwrap();
    assert!(copied.contains("erDiagram") && copied.contains("nombre"));

    // The shortcut closes what is shown.
    view.update_in(cx, |view, window, cx| view.close_shown(window, cx));
    assert!(!on_diagram(cx) && !shown(cx, "database-diagram-0"));
    assert_eq!(view.read_with(cx, |view, _| view.queries.len()), 1);
    open(&view, cx, None);
    disconnect(&view, cx);
    assert!(view.read_with(cx, |view, _| view.diagrams.is_empty()));
}

#[gpui_kit::test]
fn what_is_missing_of_a_large_database_is_said(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    open(&view, cx, None);
    tell(&dialed, cx, &many(70), &[]);
    let status =
        |cx: &VisualTestContext| view.read_with(cx, |view, _| view.diagram().unwrap().status());
    assert_eq!(drawn(&view, cx).len(), 40);
    assert_eq!(status(cx).unwrap(), "Showing 40 of 70 tables.");
    click(cx, "database-diagram-all");
    assert_eq!(drawn(&view, cx).len(), 60);
    assert!(status(cx).unwrap().starts_with("Showing 60 of 70 tables."));
}

#[gpui_kit::test]
fn the_tables_drawn_are_chosen(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    // Of a table: it and its relations.
    open(&view, cx, Some("t02"));
    let links = [("t02", "t00"), ("t05", "t02"), ("t03", "t04")];
    tell(&dialed, cx, &many(6), &links);
    assert_eq!(drawn(&view, cx), ["t02", "t00", "t05"]);
    let selected = |cx: &VisualTestContext| {
        view.read_with(cx, |view, _| view.diagram().unwrap().selected.clone())
    };
    assert_eq!(selected(cx).unwrap().1, "t02");

    // One that isn't there comes when it is looked for.
    click(cx, "database-diagram-tables");
    cx.simulate_input("T03");
    press(cx, "enter");
    assert_eq!(drawn(&view, cx), ["t02", "t00", "t05", "t03"]);
    assert_eq!(selected(cx).unwrap().1, "t03");
    // And another goes with its box.
    click(cx, "database-diagram-tables");
    click(cx, "database-diagram-box-0");
    assert_eq!(drawn(&view, cx), ["t02", "t05", "t03"]);
    press(cx, "escape");
    click(cx, "database-diagram-related");
    assert_eq!(drawn(&view, cx), ["t03", "t04"]);

    // Read again, what was chosen stays and what is gone goes.
    click(cx, "database-diagram-tables");
    click(cx, "database-diagram-box-0");
    press(cx, "escape");
    click(cx, "database-explorer-refresh");
    let fewer: Tables = many(6)
        .into_iter()
        .filter(|(name, _)| name != "t04")
        .collect();
    tell(&dialed, cx, &fewer, &[]);
    assert_eq!(drawn(&view, cx), ["t03", "t00"]);
}

#[gpui_kit::test]
fn a_database_that_cannot_be_read_says_so_and_can_be_asked_again(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    open(&view, cx, None);
    loop {
        let asked = dialed.0.borrow_mut()[0].1.sent.next();
        let Some(Asked::Query(sql, reply)) = asked else {
            panic!("nobody asked");
        };
        if is_about_names(&sql) && sql.contains("[ventas]") {
            reply.try_send(Err(error(0))).unwrap();
            break;
        }
    }
    redraw(cx);
    assert!(shown(cx, "database-diagram-failed"));
    click(cx, "database-diagram-retry");
    assert!(shown(cx, "database-diagram-loading"));
    tell(&dialed, cx, &Vec::new(), &[]);
    assert!(shown(cx, "database-diagram-empty"));
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 0);
}

#[gpui_kit::test]
fn a_diagram_of_what_could_not_be_read_again_says_that_it_is_old(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    open(&view, cx, None);
    tell(&dialed, cx, &many(2), &[]);
    assert!(!shown(cx, "database-diagram-old"));
    click(cx, "database-explorer-refresh");
    loop {
        let asked = dialed.0.borrow_mut()[0].1.sent.next();
        let Some(Asked::Query(sql, reply)) = asked else {
            panic!("nobody asked");
        };
        if is_about_names(&sql) && sql.contains("[ventas]") {
            reply.try_send(Err(error(0))).unwrap();
            break;
        }
    }
    redraw(cx);
    assert!(shown(cx, "database-diagram-old"));
    assert_eq!(drawn(&view, cx), ["t00", "t01"]);
    click(cx, "database-diagram-old-retry");
    tell(&dialed, cx, &many(3), &[]);
    assert!(!shown(cx, "database-diagram-old"));
    assert_eq!(drawn(&view, cx).len(), 3);
}

#[gpui_kit::test]
fn the_table_written_exactly_goes_before_the_ones_that_differ_in_case(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    open(&view, cx, None);
    let tables: Tables = ["Ventas", "ventas"]
        .map(|name| (name.to_owned(), vec!["id".to_owned()]))
        .to_vec();
    tell(&dialed, cx, &tables, &[]);
    for name in ["ventas", "Ventas"] {
        click(cx, "database-diagram-tables");
        cx.simulate_input(name);
        press(cx, "enter");
        let selected = view.read_with(cx, |view, _| view.diagram().unwrap().selected.clone());
        assert_eq!(selected.unwrap().1, name);
    }
}

#[gpui_kit::test]
fn opening_a_table_shows_it_in_the_explorer(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let database: &[&str] = &["", "ventas", "ONLINE", "1"];
    dialed.answer(cx, "sys.databases", &[database]);
    open(&view, cx, None);
    tell(&dialed, cx, &many(2), &[]);
    // The filter would hide it.
    view.update_in(cx, |view, window, cx| {
        view.filter_explorer("zzz", window, cx);
        let diagram = view.diagram().unwrap();
        let (panel, id) = (
            diagram.panel().unwrap(),
            diagram.id_of("dbo", "t01").unwrap(),
        );
        panel.update(cx, |_, cx| cx.emit(TableEvent::Opened(id)));
    });
    cx.run_until_parked();
    dialed.answer(
        cx,
        "[ventas].sys.tables",
        &[&["dbo", "t00"], &["dbo", "t01"]],
    );
    assert!(shown(cx, "database-node-dbo.t01"));
    let selected = view.read_with(cx, |view, _| {
        view.selected_node().map(|node| node.name.clone())
    });
    assert_eq!(selected.as_deref(), Some("t01"));
}
