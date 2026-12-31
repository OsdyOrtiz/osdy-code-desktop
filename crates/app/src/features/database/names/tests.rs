//! What is read of the databases, on the explorer's connection the test plays.

use gentle_core::sql::results::ResultSet;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::Names;
use crate::features::database::driver::{Asked, Event};
use crate::features::database::query::tests::{Dialed, add, ended, lost, start};
use crate::features::database::tests::{Temp, click, disconnect, error, finished, run, write};
use crate::features::database::view::DatabaseView;

/// The two questions `Schema::parse` takes.
pub(in crate::features::database) fn is_about_names(sql: &str) -> bool {
    sql.contains("o.type AS kind") || sql.contains("AS from_schema")
}

/// The databases whose objects were asked for, letting everything else go.
fn asked(dialed: &Dialed) -> Vec<String> {
    let mut found = Vec::new();
    while let Some(asked) = dialed.0.borrow_mut()[0].1.sent.next() {
        if let Asked::Query(sql, _) = asked
            && sql.contains("o.type AS kind")
        {
            let name = sql.split("].sys.objects").next().unwrap();
            found.push(name.rsplit('[').next().unwrap().to_owned());
        }
    }
    found
}

/// Answer what `database` holds: tables of `dbo`, with their `int` columns.
pub(in crate::features::database) fn tell_names(
    dialed: &Dialed,
    cx: &mut VisualTestContext,
    database: &str,
    tables: &[(&str, &[&str])],
) {
    tell_schema(dialed, cx, database, tables, &[]);
}

/// The same, with foreign keys from a table to another's `id`.
pub(in crate::features::database) fn tell_schema(
    dialed: &Dialed,
    cx: &mut VisualTestContext,
    database: &str,
    tables: &[(&str, &[&str])],
    links: &[(&str, &str)],
) {
    let mut keys = ResultSet::default();
    for (from, to) in links {
        let name = format!("FK_{from}_{to}");
        let row = [&*name, "dbo", from, "id", "dbo", to, "id"];
        keys.push(row.map(|value| Some(value.to_owned())).to_vec());
    }
    let mut objects = ResultSet::default();
    for (table, columns) in tables {
        for column in *columns {
            let row = [
                "dbo", table, "U ", column, "sys", "int", "0", "4", "10", "0", "0", "0",
            ];
            objects.push(row.map(|value| Some(value.to_owned())).to_vec());
        }
    }
    let mut answers = vec![keys, objects];
    let of = format!("[{database}].sys.");
    while let Some(answer) = answers.pop() {
        loop {
            let asked = dialed.0.borrow_mut()[0].1.sent.next();
            let Some(Asked::Query(sql, reply)) = asked else {
                panic!("nobody asked what {database} holds");
            };
            if is_about_names(&sql) && sql.contains(&of) {
                reply.try_send(Ok(answer)).unwrap();
                break;
            }
        }
        cx.run_until_parked();
    }
}

fn names(view: &Entity<DatabaseView>, cx: &VisualTestContext, database: &str) -> Option<Names> {
    view.read_with(cx, |view, _| view.names(database).cloned())
}

fn tables(view: &Entity<DatabaseView>, cx: &VisualTestContext, database: &str) -> Vec<String> {
    match names(view, cx, database) {
        Some(Names::Ready { schema, .. }) => {
            schema.objects.iter().map(|o| o.name.clone()).collect()
        }
        other => panic!("{other:?}"),
    }
}

#[gpui_kit::test]
fn a_database_is_read_once_on_the_explorers_connection(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    assert_eq!(names(&view, cx, "master"), Some(Names::Loading));
    tell_names(&dialed, cx, "master", &[("clientes", &["id"])]);
    assert_eq!(tables(&view, cx, "master"), ["clientes"]);
    assert!(server.sent.next().is_none(), "on the query's connection");

    // Another query on it asks nothing; one that moves to another does.
    let mut other = add(&view, cx, &dialed);
    assert_eq!(asked(&dialed), [""; 0]);
    write(&view, cx, "USE ventas");
    run(&view, cx);
    other.ran().unwrap();
    other.answer(cx, [ended("ventas", false)]);
    assert_eq!(asked(&dialed), ["ventas"]);
    cx.run_until_parked();
    // Nobody answered: its question was let go.
    assert_eq!(names(&view, cx, "ventas"), Some(Names::Failed));
    assert_eq!(tables(&view, cx, "master"), ["clientes"]);

    disconnect(&view, cx);
    assert_eq!(names(&view, cx, "master"), None);
}

#[gpui_kit::test]
fn it_is_read_again_when_it_may_have_changed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    tell_names(&dialed, cx, "master", &[("clientes", &["id"])]);
    assert_eq!(asked(&dialed), [""; 0]);
    let mut runs = |cx: &mut VisualTestContext, sql: &str| {
        write(&view, cx, sql);
        run(&view, cx);
        server.ran().unwrap();
        server.answer(cx, [ended("master", false)]);
        asked(&dialed)
    };
    assert_eq!(runs(cx, "INSERT clientes VALUES (1)"), [""; 0]);
    assert_eq!(runs(cx, "CREATE TABLE nueva(i int)"), ["master"]);
    // What was read stays when it can't be read again.
    assert_eq!(tables(&view, cx, "master"), ["clientes"]);

    click(cx, "database-explorer-refresh");
    tell_names(&dialed, cx, "master", &[("nueva", &["i"])]);
    assert_eq!(tables(&view, cx, "master"), ["nueva"]);
    // What a form calls.
    view.update(cx, |view, cx| view.explorer_changed(cx));
    assert_eq!(asked(&dialed), ["master"]);
}

#[gpui_kit::test]
fn what_could_not_be_read_again_is_old_until_it_is(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    tell_names(&dialed, cx, "master", &[("clientes", &["id"])]);
    let is_old =
        |cx: &VisualTestContext| view.read_with(cx, |view, _| view.names_are_old("master"));
    let mut runs = |cx: &mut VisualTestContext, sql: &str| {
        write(&view, cx, sql);
        run(&view, cx);
        server.ran().unwrap();
        server.answer(cx, [ended("master", false)]);
    };
    runs(cx, "CREATE TABLE nueva(i int)");
    assert!(!is_old(cx), "it is being read");
    assert_eq!(asked(&dialed), ["master"]);
    cx.run_until_parked();
    // Nobody answered. It is still offered.
    assert!(is_old(cx));
    assert_eq!(tables(&view, cx, "master"), ["clientes"]);
    // The next time it is needed, it is asked again.
    runs(cx, "SELECT 1");
    tell_names(&dialed, cx, "master", &[("nueva", &["i"])]);
    assert!(!is_old(cx));
    assert_eq!(tables(&view, cx, "master"), ["nueva"]);
    runs(cx, "SELECT 1");
    assert_eq!(asked(&dialed), [""; 0]);
}

#[gpui_kit::test]
fn a_database_that_cannot_be_read_says_so_and_a_cut_one_too(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, dialed) = start(cx, &temp);
    let reply = |cx: &mut VisualTestContext, answer| {
        loop {
            let asked = dialed.0.borrow_mut()[0].1.sent.next();
            let Some(Asked::Query(sql, reply)) = asked else {
                panic!("nobody asked");
            };
            if is_about_names(&sql) {
                reply.try_send(answer).unwrap();
                break;
            }
        }
        cx.run_until_parked();
    };
    reply(cx, Err(error(0)));
    assert_eq!(names(&view, cx, "master"), Some(Names::Failed));
    assert!(view.read_with(cx, |view, _| view.query().is_ready()));

    click(cx, "database-explorer-refresh");
    assert_eq!(names(&view, cx, "master"), Some(Names::Loading));
    let mut cut = ResultSet::default();
    cut.skip();
    reply(cx, Ok(cut));
    reply(cx, Ok(ResultSet::default()));
    let Some(Names::Ready { truncated, .. }) = names(&view, cx, "master") else {
        panic!("not read");
    };
    assert!(truncated);

    // Losing the explorer's connection doesn't open another by itself.
    let dials = dialed.count();
    dialed.0.borrow()[0].1.answer(cx, [lost()]);
    server.answer(cx, [Event::Affected(1), finished(false)]);
    assert_eq!(dialed.count(), dials);
    assert_eq!(names(&view, cx, "ventas"), None);
}
