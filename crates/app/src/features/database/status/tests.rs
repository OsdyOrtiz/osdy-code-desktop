//! The bar under a query, and the mark of its connection, as they are drawn.

use gentle_core::sql::connection::{Connection, Environment, Tone};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};

use super::{Fit, clock, fit};
use crate::features::database::driver::{Event, Finished, Problem, ProblemKind, Session};
use crate::features::database::query::tests::{add, ended, start};
use crate::features::database::store;
use crate::features::database::tests::{
    Server, Temp, click, connection, finished, left_open, open, run, session, set, write,
};
use crate::features::database::view::DatabaseView;

fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(selector).is_some()
}

#[track_caller]
fn assert_shown(cx: &mut VisualTestContext, all: &[&'static str]) {
    for selector in all {
        assert!(shows(cx, selector), "{selector} is not drawn");
    }
}

fn lost() -> Event {
    Event::Lost(Problem {
        kind: ProblemKind::Other,
        detail: "reset by peer".into(),
    })
}

fn sign_in(cx: &mut VisualTestContext, server: &Server, with: Session) {
    server.answer(cx, [Event::Connected(with)]);
}

#[test]
fn what_always_stays_takes_a_second_line_before_it_is_cut() {
    let of = |width| {
        let Fit {
            version,
            login,
            one_line,
        } = fit(width, 400., 80., 120.);
        (version, login, one_line)
    };
    assert_eq!(of(600.), (true, true, true));
    assert_eq!(of(599.), (false, true, true));
    assert_eq!(of(479.), (false, false, true));
    assert_eq!(of(399.), (false, false, false));
}

#[test]
fn the_clock_counts_hours_as_management_studio() {
    let times = [0, 59, 3_725, 360_000].map(clock);
    assert_eq!(times, ["00:00:00", "00:00:59", "01:02:05", "100:00:00"]);
}

#[gpui_kit::test]
fn the_bar_tells_each_state_of_its_query(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _first, dialed) = start(cx, &temp);
    // Its own connection, which hasn't answered yet.
    click(cx, "database-new-query");
    let server = dialed.take_last();
    assert_shown(
        cx,
        &[
            "database-bar-state: Connecting…",
            "database-bar-server: db.example.com",
            "database-bar-time: 00:00:00",
            "database-bar-rows: 0 rows",
        ],
    );
    assert!(!shows(cx, "database-bar-database: master"), "not there yet");
    assert!(!shows(cx, "database-bar-encrypted"), "not known yet");
    let with = Session {
        version: "16.0.4115.5 Developer Edition (64-bit)".into(),
        id: 63,
        login: "personalbi".into(),
        ..session()
    };
    sign_in(cx, &server, with);
    assert_shown(
        cx,
        &[
            "database-bar-state: Connected",
            "database-bar-encrypted",
            "database-bar-server: db.example.com (SQL Server 2022)",
            "database-bar-login: personalbi (63)",
        ],
    );

    write(&view, cx, "SELECT 1");
    run(&view, cx);
    assert_shown(
        cx,
        &["database-bar-state: Running…", "database-bar-ticking"],
    );
    let Event::Finished(end) = finished(false) else {
        unreachable!()
    };
    let end = Event::Finished(Finished {
        elapsed: std::time::Duration::from_secs(3_725),
        ..end
    });
    server.answer(cx, [Event::Result(set(&["Ana", "Eva"])), end]);
    assert_shown(
        cx,
        &[
            "database-bar-state: Connected",
            "database-bar-time: 01:02:05",
            "database-bar-rows: 2 rows",
            // The session is on another one after its USE.
            "database-bar-database: ventas",
        ],
    );
    assert!(!shows(cx, "database-bar-ticking"), "idle");

    // Over it says how it went; the bar, where it is.
    run(&view, cx);
    server.answer(cx, [ended("leasing", true)]);
    assert_shown(
        cx,
        &[
            "database-outcome: Finished with errors",
            "database-bar-state: Connected",
            "database-bar-database: leasing",
            "database-bar-rows: 0 rows",
        ],
    );

    assert!(!shows(cx, "database-open-transaction"));
    run(&view, cx);
    server.answer(cx, [left_open()]);
    assert_shown(cx, &["database-open-transaction", "database-commit"]);

    server.answer(cx, [lost()]);
    assert_shown(
        cx,
        &[
            "database-bar-state: Disconnected",
            "database-bar-server: db.example.com",
            "database-bar-database: ventas",
        ],
    );
    assert!(!shows(cx, "database-open-transaction") && !shows(cx, "database-bar-encrypted"));
    assert!(!shows(cx, "database-bar-login: personalbi (63)"));
    click(cx, "database-bar-connect");
    assert_shown(cx, &["database-bar-state: Connecting…"]);
    // The one it was on isn't where it is, until the server says so.
    assert!(!shows(cx, "database-bar-database: ventas"));
    let again = dialed.take_last();
    sign_in(cx, &again, session());
    assert_shown(cx, &["database-bar-database: master"]);
    again.answer(cx, [ended("ventas", false)]);
    assert_shown(cx, &["database-bar-database: ventas"]);
}

#[gpui_kit::test]
fn the_bar_follows_a_use_while_the_script_runs(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    let on = |at, database: &str| Event::Batch {
        at,
        database: database.into(),
    };
    write(&view, cx, "USE ventas\nGO\nWAITFOR DELAY '00:01'");
    run(&view, cx);
    server.answer(cx, [on(0, "master")]);
    assert_shown(cx, &["database-bar-database: master"]);
    server.answer(cx, [on(1, "ventas")]);
    assert_shown(
        cx,
        &[
            "database-bar-state: Running…",
            "database-bar-database: ventas",
        ],
    );
}

#[gpui_kit::test]
fn the_bar_is_of_the_shown_query(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, dialed) = start(cx, &temp);
    write(&view, cx, "WAITFOR DELAY '00:01'");
    run(&view, cx);
    let second = add(&view, cx, &dialed);
    drop(second);
    assert!(!shows(cx, "database-bar-state: Running…") && !shows(cx, "database-bar-ticking"));
    click(cx, "database-query-0");
    assert_shown(
        cx,
        &[
            "database-bar-state: Running…",
            "database-bar-login: sa (51)",
        ],
    );
    drop(server);
}

#[gpui_kit::test]
fn a_connection_that_is_not_encrypted_has_no_lock(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, _first, dialed) = start(cx, &temp);
    click(cx, "database-new-query");
    let plain = Session {
        encrypted: false,
        ..session()
    };
    sign_in(cx, &dialed.take_last(), plain);
    assert_shown(cx, &["database-bar-login: sa (51)"]);
    // Though its connection asks for it.
    assert!(!shows(cx, "database-bar-encrypted"));
}

#[gpui_kit::test]
fn the_bar_stays_with_each_panel_hidden_and_in_its_own_window(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, _dialed) = start(cx, &temp);
    let change = |cx: &mut VisualTestContext, change: fn(&mut DatabaseView)| {
        view.update(cx, |view, cx| {
            change(view);
            cx.notify();
        });
        assert_shown(
            cx,
            &[
                "database-bar-server: db.example.com (SQL Server 2022)",
                "database-bar-database: master",
            ],
        );
        let bar = cx.debug_bounds("database-bar").unwrap();
        assert_eq!(bar.bottom(), px(800.));
    };
    change(cx, |_| {});
    click(cx, "database-explorer-toggle");
    assert!(cx.debug_bounds("database-explorer").is_none());
    change(cx, |_| {});
    // The results, as small as they get.
    change(cx, |view| view.share = 0.9);
    change(cx, |view| view.detached = true);
}

#[gpui_kit::test]
fn narrow_it_leaves_the_version_out_first_and_then_the_login(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, _dialed) = start(cx, &temp);
    click(cx, "database-explorer-toggle");
    let mut seen = Vec::new();
    for width in (300..=1200).rev().step_by(20) {
        cx.simulate_resize(size(px(width as f32), px(800.)));
        // Its width is known after it is drawn once.
        cx.run_until_parked();
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let version = shows(cx, "database-bar-server: db.example.com (SQL Server 2022)");
        let login = shows(cx, "database-bar-login: sa (51)");
        let server = match version {
            true => "database-bar-server: db.example.com (SQL Server 2022)",
            false => "database-bar-server: db.example.com",
        };
        for always in [
            "database-bar-state: Connected",
            server,
            "database-bar-database: master",
            "database-bar-rows: 0 rows",
        ] {
            let bounds = cx.debug_bounds(always).unwrap();
            assert!(
                bounds.right() <= px(width as f32)
                    && bounds.bottom() <= px(800.)
                    && bounds.size.width > px(20.),
                "{always} at {width}: {bounds:?}"
            );
        }
        if seen.last() != Some(&(version, login)) {
            seen.push((version, login));
        }
    }
    assert_eq!(seen, [(true, true), (false, true), (false, false)]);
}

#[gpui_kit::test]
fn long_names_are_cut_before_anything_falls_out(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    click(cx, "database-explorer-toggle");
    write(&view, cx, "BEGIN TRAN");
    run(&view, cx);
    server.answer(cx, [left_open()]);
    view.update(cx, |view, cx| {
        let on = view.link_connection_for_test();
        on.mark(Some(Environment::Production), Tone::None);
        on.server = "a-very-long-name.of-a-server.example.com".into();
        let link = view.query_mut().link.as_mut().unwrap();
        link.on.as_mut().unwrap().database = "a_very_long_name_of_a_database_in_it".into();
        cx.notify();
    });
    for width in [400., 640., 900.] {
        cx.simulate_resize(size(px(width), px(800.)));
        cx.run_until_parked();
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let mut at = |selector| cx.debug_bounds(selector).unwrap();
        let (server, database, time, rows) = (
            at("database-bar-server: a-very-long-name.of-a-server.example.com"),
            at("database-bar-database: a_very_long_name_of_a_database_in_it"),
            at("database-bar-time: 00:00:00"),
            at("database-bar-rows: 0 rows"),
        );
        assert!(server.size.width >= px(40.) && database.size.width >= px(40.));
        assert!(server.right() <= database.left() && database.right() <= time.left());
        assert!(rows.right() <= px(width), "at {width}");
        assert!(at("database-open-transaction").right() <= px(width));
        assert!(at("database-bar-environment: Production").right() <= px(width));
    }
}

#[gpui_kit::test]
fn the_time_and_the_rows_are_said_once(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _dialed) = start(cx, &temp);
    write(&view, cx, "SELECT 1");
    run(&view, cx);
    server.answer(cx, [Event::Result(set(&["Ana", "Eva"])), finished(false)]);
    assert_shown(cx, &["database-bar-rows: 2 rows"]);
    assert!(!shows(cx, "database-status"), "nothing left to say there");
    // What the filter leaves isn't in the bar.
    click(cx, "database-filter");
    cx.simulate_input("ana");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    assert_shown(
        cx,
        &["database-outcome: 1 of 2 rows", "database-bar-rows: 2 rows"],
    );
}

/// A server marked as `environment`, connected.
fn marked<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
    environment: Option<Environment>,
) -> (Entity<DatabaseView>, &'a mut VisualTestContext) {
    let (view, cx) = open(cx, temp);
    cx.simulate_resize(size(px(1200.), px(800.)));
    let server = Server::connect(&view, cx, false);
    std::mem::forget(server);
    view.update(cx, |view, cx| {
        let on = view.link_connection_for_test();
        on.mark(
            environment,
            environment.map_or(Tone::None, Environment::tone),
        );
        cx.notify();
    });
    (view, cx)
}

#[gpui_kit::test]
fn each_environment_goes_with_its_word(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = marked(cx, &temp, None);
    let words = [
        (
            Some(Environment::Production),
            "database-bar-environment: Production",
        ),
        (
            Some(Environment::Testing),
            "database-bar-environment: Testing",
        ),
        (
            Some(Environment::Development),
            "database-bar-environment: Development",
        ),
        (None, ""),
    ];
    let tab = |cx: &mut VisualTestContext| cx.debug_bounds("database-query-0").unwrap();
    let plain = tab(cx);
    for (environment, own) in words {
        view.update(cx, |view, cx| {
            view.link_connection_for_test()
                .mark(environment, Tone::None);
            cx.notify();
        });
        for (_, selector) in words.into_iter().filter(|(_, word)| !word.is_empty()) {
            assert_eq!(
                shows(cx, selector),
                own == selector,
                "{selector} with {environment:?}"
            );
        }
        // The tabs of a strip are all of one server: nothing of it is there.
        assert_eq!(tab(cx), plain, "{environment:?}");
    }
}

#[gpui_kit::test]
fn the_form_chooses_the_environment_and_its_color(cx: &mut TestAppContext) {
    let temp = Temp::new();
    store::update(&temp.connections(), |list| list.push(connection(true))).unwrap();
    let (view, cx) = open(cx, &temp);
    cx.simulate_resize(size(px(1200.), px(1400.)));
    let saved = |temp: &Temp| -> Connection { store::load(&temp.connections()).unwrap().remove(0) };
    let edit = |cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, cx| {
            let of = saved(&temp);
            view.edit_connection(Some(&of), window, cx);
        });
        cx.run_until_parked();
    };
    let save = |cx: &mut VisualTestContext| {
        click(cx, "database-form-save");
        let now = saved(&temp);
        (now.environment(), now.tone(), now.production)
    };
    edit(cx);
    assert_shown(
        cx,
        &[
            "database-form-preview: Production",
            "database-row-environment: Production",
        ],
    );
    assert!(!shows(cx, "database-form-color-0"), "production is red");
    assert_eq!(
        save(cx),
        (Some(Environment::Production), Tone::None, true),
        "as it was"
    );

    edit(cx);
    click(cx, "database-form-environment-1");
    assert_shown(cx, &["database-form-preview: Testing"]);
    assert_eq!(save(cx), (Some(Environment::Testing), Tone::Green, false));
    edit(cx);
    click(cx, "database-form-color-1");
    assert_eq!(save(cx), (Some(Environment::Testing), Tone::Teal, false));
    // Another environment starts with its own.
    edit(cx);
    click(cx, "database-form-environment-2");
    assert_eq!(
        save(cx),
        (Some(Environment::Development), Tone::Blue, false)
    );
    edit(cx);
    click(cx, "database-form-color-4");
    assert_eq!(
        save(cx),
        (Some(Environment::Development), Tone::None, false)
    );
    edit(cx);
    click(cx, "database-form-environment-3");
    assert!(!shows(cx, "database-form-color-0"));
    assert!(!shows(cx, "database-form-preview: Development"));
    assert_eq!(save(cx), (None, Tone::None, false));
    edit(cx);
    click(cx, "database-form-environment-0");
    assert_eq!(save(cx), (Some(Environment::Production), Tone::None, true));
}

/// What a live connection is marked with is of the server it is on.
#[gpui_kit::test]
fn an_edit_to_another_server_waits_for_the_next_connection(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    cx.simulate_resize(size(px(1200.), px(800.)));
    let server = Server::connect(&view, cx, true);
    let live = |cx: &mut VisualTestContext| {
        view.update(cx, |view, _| {
            let on = view.link_connection_for_test();
            (on.production, on.memory_project.clone())
        })
    };
    assert_eq!(live(cx), (true, None));
    let edit = |cx: &mut VisualTestContext, change: fn(&mut Connection)| {
        let mut entry = connection(true);
        entry.production = false;
        entry.memory_project = Some("otra".into());
        change(&mut entry);
        view.update(cx, |view, cx| view.select(&entry, cx));
        cx.run_until_parked();
    };
    edit(cx, |entry| entry.server = "test.example.com".into());
    assert_eq!(live(cx), (true, None), "another server");
    edit(cx, |entry| {
        entry.auth = gentle_core::sql::connection::Auth::Sql {
            user: "other".into(),
        };
    });
    assert_eq!(live(cx), (true, None), "another login");
    // Of the same one, at once.
    edit(cx, |_| {});
    assert_eq!(live(cx), (false, Some("otra".into())));
    drop(server);
}
