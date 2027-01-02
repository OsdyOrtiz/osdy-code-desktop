//! The forms in a headless window. The test plays the server of every
//! connection they open.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use async_channel::Sender;
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::scripts::{Change, Securable};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    Context, Entity, Modifiers, TestAppContext, VisualTestContext, WeakEntity, Window, point, px,
};

use super::super::driver::{
    Asked, Driver, Event, Finished, Message, OnError, Problem, ProblemKind, Sent,
};
use super::super::tests::{
    Server, Temp, click, connection, finished, open as open_pane, painted, session, text,
};
use super::super::view::{DatabaseView, Link};
use super::Form;
use super::backup::Backup;
use super::create_database::CreateDatabase;
use super::login::{CreateLogin, Login, Part};
use super::permissions::Permissions;
use super::restore::Restore;
use super::runner::{Page, Runner, open};
use super::user::User;

mod attach;
mod folders;
mod shrink;

/// Assertions on a script with it don't print what they compare.
const PASSWORD: &str = "S3cret'word";

/// A form's connection.
struct Played {
    sent: Sent,
    events: Sender<Event>,
}

type Opened = Rc<RefCell<Vec<Played>>>;

/// What a query that contains the text answers: its columns and rows.
type Answer<'a> = (&'a str, &'a [&'a str], &'a [&'a [&'a str]]);

fn set(columns: &[&str], rows: &[&[&str]]) -> ResultSet {
    let owned = |texts: &[&str]| -> Vec<String> { texts.iter().map(|t| t.to_string()).collect() };
    let mut set = ResultSet::new(owned(columns));
    for row in rows {
        set.push(owned(row).into_iter().map(Some).collect());
    }
    set
}

impl Played {
    /// Answer everything asked, which may ask for more.
    fn answer(&mut self, cx: &mut VisualTestContext, answers: &[Answer]) {
        cx.run_until_parked();
        while let Some(asked) = self.sent.next() {
            let Asked::Query(sql, reply) = asked else {
                panic!("a script ran by itself");
            };
            let answer = answers.iter().find(|(part, ..)| sql.contains(part));
            let (_, columns, rows) = answer.unwrap_or_else(|| panic!("unexpected query: {sql}"));
            reply.try_send(Ok(set(columns, rows))).unwrap();
            cx.run_until_parked();
        }
    }

    fn say(&self, cx: &mut VisualTestContext, event: Event) {
        self.events.try_send(event).unwrap();
        cx.run_until_parked();
    }

    /// The next script sent, whole.
    fn ran(&mut self) -> Option<String> {
        match self.sent.next()? {
            Asked::Run(batches, on_error) => {
                assert_eq!(on_error, OnError::Stop);
                let batches: Vec<_> = batches.iter().map(|b| b.sql.trim_end()).collect();
                Some(batches.join("\nGO\n"))
            }
            Asked::Query(sql, _) => panic!("a query, not a script: {sql}"),
        }
    }

    fn closed(&self) -> bool {
        self.events.is_closed()
    }
}

/// A pane connected to a server, its own connections (the last, the
/// explorer's) and the ones its forms open.
fn pane<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
    production: bool,
) -> (
    Entity<DatabaseView>,
    (Server, Played),
    Opened,
    &'a mut VisualTestContext,
) {
    let (view, cx) = open_pane(cx, temp);
    let opened = Opened::default();
    let to = opened.clone();
    view.update(cx, |view, _| {
        view.dial = Rc::new(move |_, _| {
            let (driver, sent) = Driver::recorded();
            let (events, received) = async_channel::unbounded();
            to.borrow_mut().push(Played { sent, events });
            (driver, received)
        });
    });
    let server = Server::connect(&view, cx, production);
    let explorer = opened.borrow_mut().pop().unwrap();
    (view, (server, explorer), opened, cx)
}

/// Open a form and connect it.
fn show<F: Page>(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
    form: impl FnOnce(&mut Window, &mut Context<Runner<F>>) -> F,
) -> (WeakEntity<Runner<F>>, Played) {
    let runner = view.update_in(cx, |view, window, cx| open(view, form, window, cx));
    let played = opened.borrow_mut().pop().unwrap();
    played.say(cx, Event::Connected(session()));
    (runner.unwrap(), played)
}

fn script<F: Page>(runner: &WeakEntity<Runner<F>>, cx: &VisualTestContext) -> String {
    runner
        .read_with(cx, |this, cx| this.preview.read(cx).value().to_string())
        .unwrap()
}

fn can_run<F: Page>(runner: &WeakEntity<Runner<F>>, cx: &VisualTestContext) -> bool {
    runner.read_with(cx, |this, _| this.can_run()).unwrap()
}

/// Change the form as its controls do.
fn change<F: Page>(
    runner: &WeakEntity<Runner<F>>,
    cx: &mut VisualTestContext,
    with: impl FnOnce(&mut F),
) {
    runner
        .update_in(cx, |this, window, cx| {
            with(&mut this.form);
            this.changed(window, cx);
        })
        .unwrap();
    cx.run_until_parked();
}

fn fill<F: Page>(
    runner: &WeakEntity<Runner<F>>,
    cx: &mut VisualTestContext,
    of: impl FnOnce(&F) -> &Entity<InputState>,
    value: &'static str,
) {
    runner
        .update_in(cx, |this, window, cx| {
            let input = of(&this.form).clone();
            input.update(cx, |input, cx| input.set_value(value, window, cx));
            this.changed(window, cx);
        })
        .unwrap();
    cx.run_until_parked();
}

/// Choose the menu's item number `at`, from 1.
fn choose(cx: &mut VisualTestContext, menu: &'static str, at: usize) {
    let row = cx.debug_bounds(menu).unwrap();
    let button = row.origin + point(px(12.), row.size.height / 2.);
    cx.simulate_click(button, Modifiers::none());
    cx.run_until_parked();
    for _ in 0..at {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn cancelled() -> Event {
    Event::Finished(Finished {
        elapsed: Duration::from_millis(20),
        cancelled: true,
        failed: false,
        lost: false,
        open_transaction: false,
        database: "master".into(),
    })
}

/// The connection dies while a script runs, as the driver tells it.
fn lose(form: &Played, cx: &mut VisualTestContext) {
    let Event::Finished(finished) = finished(true) else {
        unreachable!()
    };
    form.say(
        cx,
        Event::Finished(Finished {
            lost: true,
            ..finished
        }),
    );
    let problem = Problem {
        kind: ProblemKind::Unreachable,
        detail: "reset by peer".into(),
    };
    form.say(cx, Event::Lost(problem));
}

fn has_dialog(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui_kit::test]
fn a_script_runs_only_from_its_button_and_closing_drops_the_connection(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, (_server, mut explorer), opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = show(&view, &opened, cx, CreateDatabase::new);
    assert!(!can_run(&runner, cx));
    click(cx, "database-form-run");
    assert!(form.ran().is_none());

    click(cx, "Name");
    cx.simulate_input("Ventas");
    cx.run_until_parked();
    assert_eq!(script(&runner, cx), "CREATE DATABASE [Ventas];");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(form.ran().is_none() && has_dialog(cx));

    click(cx, "database-form-run");
    assert_eq!(form.ran().unwrap(), "CREATE DATABASE [Ventas];");
    // One at a time.
    assert!(!can_run(&runner, cx));
    while explorer.sent.next().is_some() {}
    form.say(cx, finished(false));
    // The explorer reads what it shows again.
    assert!(explorer.sent.next().is_some());
    assert!(can_run(&runner, cx) && has_dialog(cx));

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!has_dialog(cx) && form.closed());
}

#[gpui_kit::test]
fn the_script_that_will_run_has_the_chosen_colors(cx: &mut TestAppContext) {
    use crate::shared::{sql_colors, themes};
    use gentle_core::sql::colors::{Set, SqlColors};
    use gentle_core::sql::highlight::Part;

    let temp = Temp::new();
    let (view, _server, opened, cx) = pane(cx, &temp, false);
    let (runner, _form) = show(&view, &opened, cx, CreateDatabase::new);
    click(cx, "Name");
    cx.simulate_input("Ventas");
    cx.run_until_parked();
    let text = script(&runner, cx);
    let colors = SqlColors::default().choose(Set::HighContrast);
    cx.update(|_, cx| {
        sql_colors::read_from(None, cx);
        sql_colors::choose(colors, cx);
    });
    let expected = colors.color(Part::Name, themes::palette(|p| p.light));
    assert_eq!(painted(cx, &text, "[Ventas]"), expected);
}

#[gpui_kit::test]
fn production_asks_once_more(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, true);
    let (runner, mut form) = show(&view, &opened, cx, CreateDatabase::new);
    fill(&runner, cx, |form| &form.name, "Ventas");
    for cancel in ["enter", "escape"] {
        click(cx, "database-form-run");
        cx.simulate_keystrokes(cancel);
        cx.run_until_parked();
    }
    click(cx, "database-form-run");
    click(cx, "database-form-no");
    assert!(form.ran().is_none() && has_dialog(cx));
    click(cx, "database-form-run");
    click(cx, "database-form-yes");
    assert_eq!(form.ran().unwrap(), "CREATE DATABASE [Ventas];");
    assert!(form.ran().is_none());
}

#[gpui_kit::test]
fn a_refused_or_lost_connection_leaves_nothing_to_run(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let problem = || Problem {
        kind: ProblemKind::Login,
        detail: "Login failed for user 'sa'.".into(),
    };
    let runner = view
        .update_in(cx, |view, w, cx| open(view, CreateDatabase::new, w, cx))
        .unwrap();
    let mut form = opened.borrow_mut().pop().unwrap();
    fill(&runner, cx, |form| &form.name, "Ventas");
    // Not connected yet.
    assert!(!can_run(&runner, cx));
    form.say(cx, Event::Refused(problem()));
    assert!(!can_run(&runner, cx));
    assert!(cx.debug_bounds("database-form-gone").is_some());
    click(cx, "database-form-run");
    assert!(form.ran().is_none());
    click(cx, "database-form-close");
    assert!(!has_dialog(cx));

    let (runner, form) = show(&view, &opened, cx, CreateDatabase::new);
    fill(&runner, cx, |form| &form.name, "Ventas");
    click(cx, "database-form-run");
    form.say(cx, finished(true));
    form.say(cx, Event::Lost(problem()));
    assert!(!can_run(&runner, cx));
    assert!(cx.debug_bounds("database-form-gone").is_some());
}

#[gpui_kit::test]
fn the_password_only_goes_to_the_server(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let databases: &[Answer] = &[("sys.databases", &["name"], &[&["master"], &["Ventas"]])];
    let (runner, mut form) = show(&view, &opened, cx, CreateLogin::new);
    form.answer(cx, databases);
    fill(&runner, cx, |form| &form.name, "ana");
    assert!(!can_run(&runner, cx));
    fill(&runner, cx, |form| &form.password.first, PASSWORD);
    assert!(!can_run(&runner, cx), "typed once");
    fill(&runner, cx, |form| &form.password.again, "other");
    assert!(!can_run(&runner, cx), "typed differently");
    fill(&runner, cx, |form| &form.password.again, PASSWORD);
    choose(cx, "database-form-default-database", 3);
    let leaks = |text: &str| text.contains("S3cret");
    let masked = script(&runner, cx);
    assert!(masked.contains("N'********'") && !leaks(&masked));
    assert!(masked.contains("DEFAULT_DATABASE = [Ventas]"));

    click(cx, "database-form-run");
    let sent = form.ran().unwrap();
    assert!(sent == masked.replace("********", "S3cret''word"));
    // Refused by the server: it can be corrected without typing it again.
    form.say(cx, finished(true));
    assert!(can_run(&runner, cx));
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    assert!(!can_run(&runner, cx));
    runner
        .read_with(cx, |this, cx| {
            let password = &this.form.password;
            for input in [&password.first, &password.again] {
                assert!(input.read(cx).value().is_empty());
            }
        })
        .unwrap();

    fill(&runner, cx, |form| &form.password.first, PASSWORD);
    fill(&runner, cx, |form| &form.password.again, PASSWORD);
    click(cx, "database-form-to-editor");
    assert!(!has_dialog(cx) && form.closed());
    let inserted = text(&view, cx);
    assert!(inserted == masked);
    // Which says that the password is missing.
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
}

#[gpui_kit::test]
fn each_change_to_a_login_is_its_own_script(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let answers: &[Answer] = &[
        ("server_role_members", &["name"], &[&["dbcreator"]]),
        (
            "sys.server_principals",
            &["name"],
            &[&["dbcreator"], &["sysadmin"]],
        ),
    ];
    let (runner, mut form) = show(&view, &opened, cx, |w, cx| Login::new("ana".into(), w, cx));
    assert!(!can_run(&runner, cx), "its roles aren't known yet");
    form.answer(cx, answers);
    assert!(!can_run(&runner, cx), "nothing changed");
    click(cx, "role-0");
    click(cx, "role-1");
    assert_eq!(
        script(&runner, cx),
        "ALTER SERVER ROLE [sysadmin] ADD MEMBER [ana];
ALTER SERVER ROLE [dbcreator] DROP MEMBER [ana];"
    );
    change(&runner, cx, |form| form.part = Part::Access);
    assert!(!can_run(&runner, cx));
    change(&runner, cx, |form| form.part = Part::Password);
    fill(&runner, cx, |form| &form.password.first, PASSWORD);
    fill(&runner, cx, |form| &form.password.again, PASSWORD);
    assert!(script(&runner, cx) == "ALTER LOGIN [ana] WITH PASSWORD = N'********';");
    click(cx, "database-form-run");
    let sent = form.ran().unwrap();
    assert!(sent == "ALTER LOGIN [ana] WITH PASSWORD = N'S3cret''word';");
}

#[gpui_kit::test]
fn only_the_roles_that_changed_are_written(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let user = |_: &mut Window, _: &mut Context<_>| User::new("Ventas".into(), "ana".into());
    let (runner, mut form) = show(&view, &opened, cx, user);
    let roles: &[&[&str]] = &[&["db_datareader"], &["db_datawriter"], &["db_owner"]];
    let now = |current| -> [Answer<'static>; 2] {
        [
            ("database_role_members", &["name"], current),
            ("database_principals", &["name"], roles),
        ]
    };
    form.answer(cx, &now(&[&["db_datareader"], &["db_owner"]]));
    click(cx, "role-0");
    click(cx, "role-1");
    let expected = "USE [Ventas]
GO
ALTER ROLE [db_datawriter] ADD MEMBER [ana];
ALTER ROLE [db_datareader] DROP MEMBER [ana];";
    assert_eq!(script(&runner, cx), expected);
    click(cx, "database-form-run");
    assert_eq!(form.ran().unwrap(), expected);
    form.say(cx, finished(false));
    assert!(!can_run(&runner, cx));
    // From then on, against what the server says now.
    form.answer(cx, &now(&[&["db_datawriter"], &["db_owner"]]));
    assert!(!can_run(&runner, cx));
    click(cx, "role-1");
    assert!(script(&runner, cx).ends_with("[db_datawriter] DROP MEMBER [ana];"));
}

const USING: &[&str] = &[
    "complete",
    "session_id",
    "login_name",
    "host_name",
    "program_name",
    "elsewhere",
];

#[gpui_kit::test]
fn going_offline_says_who_is_cut_off_and_what_of_this_window(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, (_server, explorer), opened, cx) = pane(cx, &temp, false);
    explorer.say(
        cx,
        Event::Connected(super::super::driver::Session {
            id: 52,
            ..session()
        }),
    );
    view.update_in(cx, |view, window, cx| {
        let form = Form::SetState {
            database: "Ventas".into(),
            offline: true,
        };
        view.open_form(form, window, cx);
    });
    cx.run_until_parked();
    let mut form = opened.borrow_mut().pop().unwrap();
    form.say(
        cx,
        Event::Connected(super::super::driver::Session {
            id: 60,
            ..session()
        }),
    );
    // The query's is the 51.
    let rows: &[&[&str]] = &[
        &["0", "51", "sa", "MAC", "Osdy Code", "0"],
        &["0", "77", "ana", "PC-01", "Reports", "0"],
    ];
    form.answer(cx, &[("dm_exec_sessions", USING, rows)]);
    assert!(cx.debug_bounds("database-form-own").is_some());
    let own = view.read_with(cx, |view, _| view.own_sessions());
    let expected = [(51, "Query 1"), (52, "the object explorer")];
    assert_eq!(own, expected.map(|(id, name)| (id, name.to_owned())));
    click(cx, "database-form-run");
    let script = form.ran().unwrap();
    assert!(
        script.ends_with("ALTER DATABASE [Ventas] SET OFFLINE WITH NO_WAIT;"),
        "{script}"
    );
    assert!(script.starts_with("USE [master]"));
    form.say(cx, finished(true));
    click(cx, "database-form-close-box");
    click(cx, "database-form-run");
    assert!(
        form.ran()
            .unwrap()
            .ends_with("SET OFFLINE WITH ROLLBACK IMMEDIATE;")
    );
}

/// The form that detaches `Ventas`, connected and with nothing answered.
fn detaching(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
    offline: bool,
) -> Played {
    view.update_in(cx, |view, window, cx| {
        let form = Form::Detach {
            database: "Ventas".into(),
            offline,
        };
        view.open_form(form, window, cx);
    });
    cx.run_until_parked();
    let form = opened.borrow_mut().pop().unwrap();
    form.say(cx, Event::Connected(session()));
    form
}

const PATHS: Answer = (
    "sys.master_files",
    &["path", "type"],
    &[&["D:\\v.mdf", "0"], &["E:\\v.ldf", "1"]],
);
const SEEN: Answer = (
    "CONVERT(nvarchar(30), create_date, 126)",
    &["database_id", "created"],
    &[&["7", "2027-01-01T20:10:00.123"]],
);
const OTHERS: Answer = (
    "dm_exec_sessions",
    USING,
    &[&["1", "77", "ana", "PC-01", "Reports", "0"]],
);

/// A detach that closed the connections, running.
fn detaching_closed(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
) -> Played {
    let mut form = detaching(view, opened, cx, false);
    form.answer(cx, &[PATHS, SEEN, OTHERS]);
    click(cx, "database-form-close-box");
    click(cx, "database-form-run");
    assert!(form.ran().unwrap().contains("SET SINGLE_USER"));
    form
}

#[gpui_kit::test]
fn detaching_waits_for_the_files_and_reopens_the_database_when_it_is_stopped(
    cx: &mut TestAppContext,
) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = detaching(&view, &opened, cx, false);
    let Some(Asked::Query(sql, files)) = form.sent.next() else {
        panic!("nobody asked for the files");
    };
    assert!(sql.contains(PATHS.0));
    form.answer(cx, &[SEEN, OTHERS]);
    click(cx, "database-form-run");
    assert!(form.sent.next().is_none(), "it ran without its paths");
    files.try_send(Ok(set(PATHS.1, PATHS.2))).unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("database-form-using").is_some());
    for file in ["database-form-file-0", "database-form-file-1"] {
        assert!(cx.debug_bounds(file).is_some(), "{file}");
    }
    assert!(cx.debug_bounds("database-form-file-2").is_none());
    assert!(cx.debug_bounds("database-form-no-files").is_none());
    click(cx, "database-form-copy-files");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("D:\\v.mdf\nE:\\v.ldf"));

    click(cx, "database-form-run");
    let script = form.ran().unwrap();
    assert!(script.starts_with("USE [master]\nGO\n"), "{script}");
    assert!(script.ends_with("\nEXEC sp_detach_db @dbname = N'Ventas';"));
    assert!(!script.contains("SINGLE_USER"));
    // Someone was using it. Nothing was closed: there is nothing to reopen.
    form.say(cx, finished(true));
    assert!(form.sent.next().is_none());

    click(cx, "database-form-close-box");
    click(cx, "database-form-run");
    assert!(form.ran().unwrap().contains("SET SINGLE_USER"));
    click(cx, "database-form-stop");
    form.say(cx, cancelled());
    reopens(&mut form);
}

#[gpui_kit::test]
fn without_visible_files_a_detach_warns_and_can_run(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = detaching(&view, &opened, cx, false);
    form.answer(cx, &[(PATHS.0, PATHS.1, &[]), SEEN, OTHERS]);
    assert!(cx.debug_bounds("database-form-no-files").is_some());
    assert!(cx.debug_bounds("database-form-copy-files").is_none());
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
}

#[gpui_kit::test]
fn an_offline_database_is_detached_without_asking_who_uses_it(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = detaching(&view, &opened, cx, true);
    // Any other question would be unexpected.
    form.answer(cx, &[PATHS]);
    for gone in ["database-form-using", "database-form-close-box"] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone}");
    }
    click(cx, "database-form-run");
    assert_eq!(
        form.ran().unwrap(),
        "USE [master]\nGO\nEXEC sp_detach_db @dbname = N'Ventas';"
    );
    form.say(cx, finished(true));
    assert!(form.sent.next().is_none());
}

#[gpui_kit::test]
fn a_detach_deletes_the_files_only_with_its_name_typed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = detaching(&view, &opened, cx, false);
    form.answer(cx, &[PATHS, SEEN, OTHERS]);
    let name = "Type the database's name to confirm";
    assert!(cx.debug_bounds(name).is_none());
    click(cx, "database-form-delete-box");
    for typed in ["", "ventas"] {
        if !typed.is_empty() {
            click(cx, name);
            cx.simulate_input(typed);
        }
        click(cx, "database-form-run");
        assert!(form.sent.next().is_none(), "it ran with “{typed}”");
    }
    // Unticked it is a detach again, whatever was typed.
    click(cx, "database-form-delete-box");
    click(cx, "database-form-run");
    assert!(form.ran().unwrap().contains("sp_detach_db"));
    form.say(cx, finished(true));

    // And ticked again, it has to be typed again.
    click(cx, "database-form-delete-box");
    click(cx, "database-form-run");
    assert!(form.sent.next().is_none());
    click(cx, name);
    cx.simulate_input("Ventas");
    click(cx, "database-form-run");
    let script = form.ran().unwrap();
    // Only the one that was there when the form asked.
    assert!(script.contains("name = N'Ventas' AND database_id = 7"));
    assert!(script.contains("= N'2027-01-01T20:10:00.123')"));
    assert!(script.ends_with("\nDROP DATABASE [Ventas];"), "{script}");
    // While it runs the choice stays, also for the keyboard.
    for _ in 0..7 {
        cx.simulate_keystrokes("tab");
    }
    cx.simulate_keystrokes("space");
    cx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("space").unwrap(),
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds(name).is_some(), "unticked while it ran");
    form.say(cx, finished(true));
    // It failed: another try is another decision.
    click(cx, "database-form-run");
    assert!(form.sent.next().is_none(), "it ran again by itself");
    click(cx, name);
    cx.simulate_input("Ventas");
    click(cx, "database-form-run");
    assert!(form.ran().unwrap().ends_with("\nDROP DATABASE [Ventas];"));
    form.say(cx, finished(false));
    // Its files aren't there any more: there is nothing to attach.
    let found = crate::features::database::store::recently_detached(
        &temp.connections(),
        &connection(false),
    );
    assert!(found.is_empty(), "{found:?}");
}

#[gpui_kit::test]
fn an_offline_database_is_not_offered_to_be_deleted(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = detaching(&view, &opened, cx, true);
    form.answer(cx, &[PATHS]);
    assert!(cx.debug_bounds("database-form-delete-box").is_none());
    assert!(cx.debug_bounds("database-form-delete-offline").is_some());
}

#[gpui_kit::test]
fn a_detach_that_fails_gives_the_database_back_and_a_good_one_does_not(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let running = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.is_running());
    let mut form = detaching_closed(&view, &opened, cx);
    form.say(cx, finished(true));
    assert!(running(cx));
    reopens(&mut form);
    cx.run_until_parked();
    assert!(!running(cx));
    assert!(cx.debug_bounds("database-form-closed").is_none());

    // Someone took the only connection there was.
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(true));
    let Some(Asked::Query(_, reply)) = form.sent.next() else {
        panic!("nobody gave it back");
    };
    let denied = super::super::tests::error(0);
    reply.try_send(Err(denied)).unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("database-form-closed").is_some());
    let told = super::detach::still_closed("Ventas");
    assert!(told.contains("Ventas") && told.contains("SINGLE_USER"));
    assert!(form.sent.next().is_none() && opened.borrow().is_empty());

    // Detached at last, nothing is left closed.
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    assert!(form.sent.next().is_none());
    assert!(cx.debug_bounds("database-form-closed").is_none());
    // Nothing is left to detach; where its files are stays in sight.
    assert!(cx.debug_bounds("database-form-close-box").is_none());
    assert!(cx.debug_bounds("database-form-file-1").is_some());
    click(cx, "database-form-run");
    assert!(form.ran().is_none());
}

#[gpui_kit::test]
fn a_database_given_back_later_is_not_told_as_closed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, (_server, mut explorer), opened, cx) = pane(cx, &temp, false);
    let mut asked = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        std::iter::from_fn(|| explorer.sent.next()).count()
    };
    let mut form = detaching_closed(&view, &opened, cx);
    form.say(cx, finished(true));
    let Some(Asked::Query(_, reply)) = form.sent.next() else {
        panic!("nobody gave it back");
    };
    let denied = super::super::tests::error(0);
    reply.try_send(Err(denied)).unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("database-form-closed").is_some());
    asked(cx);

    // Fails again, and now it can be given back.
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(true));
    assert_eq!(asked(cx), 0, "read before the database was given back");
    assert!(cx.debug_bounds("database-form-closed").is_some());
    reopens(&mut form);
    assert!(asked(cx) > 0);
    assert!(cx.debug_bounds("database-form-closed").is_none());
}

#[gpui_kit::test]
fn a_closed_forms_detach_that_fails_gives_the_database_back_too(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = detaching_closed(&view, &opened, cx);
    click(cx, "database-form-close");
    click(cx, "database-form-yes");
    // It had failed by itself before the cancel reached it.
    form.say(cx, finished(true));
    reopens(&mut form);
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.is_running()));
}

#[gpui_kit::test]
fn a_restore_that_fails_by_itself_sends_nothing_more(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = replacing(&view, &opened, cx);
    form.say(cx, finished(true));
    while let Some(asked) = form.sent.next() {
        let Asked::Query(sql, _) = asked else {
            panic!("a script ran by itself");
        };
        assert!(!sql.contains("MULTI_USER"), "{sql}");
    }
}

#[gpui_kit::test]
fn an_edition_that_cannot_compress_says_so(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    for (version, can) in [
        ("16.0 Express Edition (64-bit)", false),
        ("16.0 Standard Edition", true),
    ] {
        view.update_in(cx, |view, window, cx| {
            let form = Form::Backup {
                database: "Ventas".into(),
            };
            view.open_form(form, window, cx);
        });
        cx.run_until_parked();
        let mut form = opened.borrow_mut().pop().unwrap();
        // Asked for before the server says what it is.
        click(cx, "database-form-compress");
        let version = version.to_owned();
        form.say(
            cx,
            Event::Connected(super::super::driver::Session {
                version,
                ..session()
            }),
        );
        form.answer(cx, &[FOLDERS]);
        assert_eq!(
            cx.debug_bounds("database-form-cannot-compress").is_none(),
            can
        );
        click(cx, "database-form-run");
        assert_eq!(form.ran().unwrap().contains("COMPRESSION"), can);
        form.say(cx, finished(false));
        click(cx, "database-form-close");
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn denying_what_can_be_passed_on_revokes_it_first(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let on = Securable::Database("Ventas".into());
    let (runner, mut form) = show(&view, &opened, cx, |_, _| Permissions::new(on, None));
    let answers: &[Answer] = &[
        (
            "database_permissions",
            &["permission", "state"],
            &[&["CONNECT", "GRANT_WITH_GRANT_OPTION"]],
        ),
        ("type IN ('S'", &["name"], &[&["ana"]]),
        ("type = 'R'", &["name"], &[&["db_owner"]]),
    ];
    form.answer(cx, answers);
    assert!(!can_run(&runner, cx));
    choose(cx, "database-form-principal", 1);
    form.answer(cx, answers);
    assert!(!can_run(&runner, cx), "nothing changed");
    // CONNECT, to Deny.
    choose(cx, "database-form-permission-0", 4);
    let sent = script(&runner, cx);
    let revoke = sent.find("REVOKE CONNECT FROM [ana] CASCADE;").unwrap();
    assert!(revoke < sent.find("DENY CONNECT TO [ana];").unwrap());
    change(&runner, cx, |form| {
        form.changes.insert("SELECT", Change::Grant);
    });
    assert!(script(&runner, cx).contains("GRANT SELECT TO [ana];"));
    click(cx, "database-form-run");
    assert_eq!(form.ran().unwrap(), script(&runner, cx));
}

const FOLDERS: Answer = (
    "InstanceDefaultBackupPath",
    &["data", "log", "backup", "now"],
    &[&["D:\\data\\", "D:\\log\\", "D:\\backup", "20250131_0905"]],
);
const DATABASES: Answer = ("sys.databases", &["name"], &[&["master"], &["Ventas"]]);
const SETS: Answer = (
    "HEADERONLY",
    &["Position", "DatabaseName", "BackupType", "BackupFinishDate"],
    &[
        &["1", "Ventas", "1", "2025-01-01"],
        &["2", "Ventas", "5", "2025-01-02"],
        &["3", "Ventas", "1", ""],
        &["4", "Ventas", "1", "2025-01-04"],
    ],
);
const FILES: Answer = (
    "FILELISTONLY",
    &["LogicalName", "PhysicalName", "Type"],
    &[&["V", "C:\\v.mdf", "D"], &["V_log", "C:\\v.ldf", "L"]],
);

/// The restore form with the file read and its last full backup chosen.
fn restoring(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
    database: Option<&str>,
) -> (WeakEntity<Runner<Restore>>, Played) {
    let database = database.map(str::to_owned);
    let (runner, mut form) = show(view, opened, cx, |w, cx| Restore::new(database, w, cx));
    form.answer(cx, &[FOLDERS, DATABASES]);
    fill(&runner, cx, |form| &form.path, "D:\\v.bak");
    click(cx, "database-form-read");
    form.answer(cx, &[SETS]);
    // The second offered: the differential and the unfinished ones aren't.
    choose(cx, "database-form-set", 2);
    form.answer(cx, &[FILES]);
    (runner, form)
}

#[gpui_kit::test]
fn restoring_into_a_new_database_moves_its_files(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = restoring(&view, &opened, cx, None);
    // The backup's own name, which exists.
    assert!(!can_run(&runner, cx));
    fill(&runner, cx, |form| &form.moves[1].physical, "E:\\mine.ldf");
    fill(&runner, cx, |form| &form.target, "Copia");
    let expected = "USE [master]
GO
-- Without REPLACE the server can still overwrite a database that is there: one in SIMPLE recovery that this backup came from.
IF DB_ID(N'Copia') IS NOT NULL
BEGIN
    RAISERROR(N'There is already a database named “%s”: nothing was restored.', 16, 1, N'Copia');
    RETURN;
END;
RESTORE DATABASE [Copia]
FROM DISK = N'D:\\v.bak'
WITH FILE = 4,
    MOVE N'V' TO N'D:\\data\\Copia.mdf',
    MOVE N'V_log' TO N'E:\\mine.ldf',
    STATS = 5;";
    assert_eq!(script(&runner, cx), expected);
    click(cx, "database-form-run");
    assert_eq!(form.ran().unwrap(), expected);
    // Now it exists, and again would replace it.
    form.say(cx, finished(false));
    let now = ("sys.databases", DATABASES.1, &[&["Copia"][..]][..]);
    form.answer(cx, &[now]);
    assert!(!can_run(&runner, cx));

    // Another path isn't the file that was read.
    fill(&runner, cx, |form| &form.target, "Otra");
    assert!(can_run(&runner, cx));
    fill(&runner, cx, |form| &form.path, "D:\\w.bak");
    assert!(!can_run(&runner, cx));
}

#[gpui_kit::test]
fn replacing_a_database_needs_its_name_typed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = restoring(&view, &opened, cx, Some("Ventas"));
    for wrong in ["", "ventas", "Ventas "] {
        fill(&runner, cx, |form| &form.confirmed, wrong);
        assert!(!can_run(&runner, cx), "{wrong:?}");
    }
    click(cx, "database-form-run");
    assert!(form.ran().is_none());
    fill(&runner, cx, |form| &form.confirmed, "Ventas");
    assert!(script(&runner, cx).contains("    REPLACE,\n"));
    // The server doesn't tell them apart, so it would be replaced too.
    fill(&runner, cx, |form| &form.target, "VENTAS");
    assert!(script(&runner, cx).contains("    REPLACE,\n"));
    fill(&runner, cx, |form| &form.confirmed, "");
    assert!(!can_run(&runner, cx));
}

/// Two databases can differ only in case: the one typed is the one confirmed.
#[gpui_kit::test]
fn replacing_asks_for_the_exact_database_of_two_that_differ_in_case(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = restoring(&view, &opened, cx, None);
    fill(&runner, cx, |form| &form.target, "Copia");
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    let both: &[&[&str]] = &[&["Ventas"], &["ventas"]];
    form.answer(cx, &[("sys.databases", &["name"], both)]);
    for (target, other) in [("ventas", "Ventas"), ("Ventas", "ventas")] {
        fill(&runner, cx, |form| &form.target, target);
        fill(&runner, cx, |form| &form.confirmed, other);
        assert!(!can_run(&runner, cx), "{target}");
        fill(&runner, cx, |form| &form.confirmed, target);
        assert!(can_run(&runner, cx), "{target}");
    }
}

/// A restore that closed the connections, running.
fn replacing(view: &Entity<DatabaseView>, opened: &Opened, cx: &mut VisualTestContext) -> Played {
    let (runner, mut form) = restoring(view, opened, cx, Some("Ventas"));
    fill(&runner, cx, |form| &form.confirmed, "Ventas");
    change(&runner, cx, |form| form.close_connections = true);
    click(cx, "database-form-run");
    assert!(form.ran().unwrap().contains("SET SINGLE_USER"));
    form
}

/// The next query is the one that lets everyone back in.
fn reopens(form: &mut Played) {
    let Some(Asked::Query(sql, reply)) = form.sent.next() else {
        panic!("the database was left closed to everyone");
    };
    assert!(sql.contains("ALTER DATABASE [Ventas] SET MULTI_USER"));
    reply.try_send(Ok(ResultSet::default())).unwrap();
}

#[gpui_kit::test]
fn a_stopped_restore_gives_the_database_back(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = replacing(&view, &opened, cx);
    click(cx, "database-form-stop");
    assert!(form.sent.cancelled());
    // Only once it stopped.
    assert!(form.sent.next().is_none());
    form.say(cx, cancelled());
    reopens(&mut form);
    assert!(has_dialog(cx));
}

#[gpui_kit::test]
fn closing_while_it_runs_asks_and_still_gives_the_database_back(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = replacing(&view, &opened, cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    click(cx, "database-form-no");
    assert!(has_dialog(cx) && !form.sent.cancelled());
    click(cx, "database-form-close");
    click(cx, "database-form-yes");
    assert!(!has_dialog(cx) && form.sent.cancelled());
    // Quitting the app asks until the database is back.
    let running = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.is_running());
    assert!(running(cx));
    form.say(cx, cancelled());
    reopens(&mut form);
    cx.run_until_parked();
    assert!(form.closed() && !running(cx));
}

#[gpui_kit::test]
fn a_restore_that_loses_its_connection_reopens_the_database_on_another(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let running = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.is_running());
    let form = replacing(&view, &opened, cx);
    // The one that asks how far it is.
    opened.borrow_mut().clear();
    lose(&form, cx);
    assert_eq!(opened.borrow().len(), 1);
    let mut other = opened.borrow_mut().pop().unwrap();
    assert!(running(cx) && !other.sent.cancelled());
    reopens(&mut other);
    cx.run_until_parked();
    assert!(!running(cx) && other.events.is_closed());
    assert!(cx.debug_bounds("database-form-gone").is_some());
    assert!(cx.debug_bounds("database-form-closed").is_none());
}

#[gpui_kit::test]
fn a_database_that_could_not_be_reopened_is_told_and_not_tried_again(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let running = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.is_running());
    for refused in [true, false] {
        let form = replacing(&view, &opened, cx);
        opened.borrow_mut().clear();
        lose(&form, cx);
        let mut other = opened.borrow_mut().pop().unwrap();
        if !refused {
            let Some(Asked::Query(_, reply)) = other.sent.next() else {
                panic!("nothing was sent");
            };
            let denied = super::super::tests::error(0);
            reply.try_send(Err(denied)).unwrap();
        }
        drop(other);
        cx.run_until_parked();
        assert!(cx.debug_bounds("database-form-closed").is_some());
        assert!(!running(cx) && opened.borrow().is_empty());
        click(cx, "database-form-copy-reopen");
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert!(copied.unwrap().contains("[Ventas] SET MULTI_USER;"));
        click(cx, "database-form-close");
        assert!(!has_dialog(cx));
    }
}

#[gpui_kit::test]
fn a_restore_that_closed_nothing_reopens_nothing(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = restoring(&view, &opened, cx, Some("Ventas"));
    fill(&runner, cx, |form| &form.confirmed, "Ventas");
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    opened.borrow_mut().clear();
    lose(&form, cx);
    assert!(opened.borrow().is_empty());
    assert!(!view.read_with(cx, |view, _| view.is_running()));
    assert!(cx.debug_bounds("database-form-closed").is_none());
}

#[gpui_kit::test]
fn a_closed_forms_restore_that_loses_its_connection_reopens_it_too(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let running = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.is_running());
    let notes = |cx: &mut VisualTestContext| cx.update(|w, cx| w.notifications(cx).len());
    for reopened in [true, false] {
        let form = replacing(&view, &opened, cx);
        click(cx, "database-form-close");
        click(cx, "database-form-yes");
        assert!(!has_dialog(cx));
        opened.borrow_mut().clear();
        lose(&form, cx);
        let mut other = opened.borrow_mut().pop().unwrap();
        assert!(running(cx));
        if reopened {
            reopens(&mut other);
        }
        drop(other);
        cx.run_until_parked();
        assert!(!running(cx) && opened.borrow().is_empty());
        // Without the dialog, the window says it.
        assert_eq!(notes(cx), usize::from(!reopened));
    }
}

#[gpui_kit::test]
fn a_backup_goes_to_the_servers_folder_and_shows_how_far_it_is(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let new = |w: &mut Window, cx: &mut Context<_>| Backup::new("Ventas".into(), w, cx);
    let (runner, mut form) = show(&view, &opened, cx, new);
    form.answer(cx, &[FOLDERS]);
    let path = "TO DISK = N'D:\\backup\\Ventas_20250131_0905.bak'";
    assert!(script(&runner, cx).contains(path));

    let progress = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.debug_bounds("database-form-progress").is_some()
    };
    let second = Duration::from_secs(1);
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    let mut watcher = opened.borrow_mut().pop().unwrap();
    let percent = |rows| -> Answer { ("session_id = 51;", &["percent_complete"], rows) };
    assert!(!progress(cx));
    watcher.answer(cx, &[percent(&[&["40.5"]])]);
    assert!(progress(cx));
    assert!(watcher.sent.next().is_none(), "asked without waiting");
    cx.executor().advance_clock(second);
    watcher.answer(cx, &[percent(&[])]);
    assert!(!progress(cx));
    form.say(cx, finished(false));
    assert!(watcher.closed());

    // Whoever isn't allowed to see it isn't asked again.
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    let mut watcher = opened.borrow_mut().pop().unwrap();
    cx.run_until_parked();
    let Some(Asked::Query(_, reply)) = watcher.sent.next() else {
        panic!("nobody asked");
    };
    let denied = Message {
        number: 300,
        ..super::super::tests::error(0)
    };
    reply.try_send(Err(denied)).unwrap();
    cx.run_until_parked();
    assert!(watcher.closed() && !progress(cx) && !form.closed());
}

#[gpui_kit::test]
fn every_form_opens_on_its_own_connection(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, true);
    let database = || "Ventas".to_owned();
    for form in [
        Form::CreateDatabase,
        Form::Attach,
        Form::Backup {
            database: database(),
        },
        Form::BackupLog {
            database: database(),
        },
        Form::Restore { database: None },
        Form::Shrink {
            database: database(),
        },
        Form::ShrinkLogs,
        Form::CreateLogin,
        Form::Login {
            login: "ana".into(),
        },
        Form::CreateUser {
            database: database(),
        },
        Form::User {
            database: database(),
            user: "ana".into(),
        },
        Form::Permissions {
            on: Securable::Server,
            principal: Some("ana".into()),
        },
    ] {
        let name = format!("{form:?}");
        view.update_in(cx, |view, window, cx| view.open_form(form, window, cx));
        let mut form = opened.borrow_mut().pop().unwrap();
        form.say(cx, Event::Connected(session()));
        form.answer(cx, &[("", &["name"], &[&["a"], &["b"]])]);
        assert!(cx.debug_bounds("database-form-run").is_some(), "{name}");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(form.closed() && !has_dialog(cx), "{name}");
    }
}

#[gpui_kit::test]
fn a_database_is_given_back_on_its_own_server_whatever_the_pane_does(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let dialed = Rc::new(RefCell::new(Vec::new()));
    view.update(cx, |view, _| {
        let (dial, to) = (view.dial.clone(), dialed.clone());
        view.dial = Rc::new(move |connection, password| {
            to.borrow_mut()
                .push((connection.server.clone(), connection.database.clone()));
            dial(connection, password)
        });
    });
    for elsewhere in [false, true] {
        let form = replacing(&view, &opened, cx);
        opened.borrow_mut().clear();
        dialed.borrow_mut().clear();
        // The view disconnected, or is on another server by now.
        let before = view.update(cx, |view, _| {
            let mut other = connection(false);
            other.server = "other.example.com".into();
            let link = match elsewhere {
                true => Link::On {
                    connection: other,
                    session: session(),
                    password: String::new(),
                },
                false => Link::Off,
            };
            std::mem::replace(&mut view.link, link)
        });
        lose(&form, cx);
        // Not in the restored database, which may refuse to open.
        let expected = ("db.example.com".to_owned(), "master".to_owned());
        assert_eq!(*dialed.borrow(), [expected]);
        reopens(&mut opened.borrow_mut().pop().unwrap());
        cx.run_until_parked();
        view.update(cx, |view, _| view.link = before);
        click(cx, "database-form-close");
    }
}

#[gpui_kit::test]
fn a_connection_lost_while_giving_the_database_back_is_replaced(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let running = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.is_running());
    for close in [false, true] {
        let form = replacing(&view, &opened, cx);
        opened.borrow_mut().clear();
        if close {
            click(cx, "database-form-close");
            click(cx, "database-form-yes");
        } else {
            click(cx, "database-form-stop");
        }
        form.say(cx, cancelled());
        assert!(running(cx));
        // It closes without an answer.
        drop(form);
        cx.run_until_parked();
        assert!(running(cx));
        reopens(&mut opened.borrow_mut().pop().expect("nobody tried again"));
        cx.run_until_parked();
        assert!(!running(cx));
        if !close {
            click(cx, "database-form-close");
        }
    }
}

#[gpui_kit::test]
fn a_name_that_starts_with_a_space_is_another_database(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let new = |w: &mut Window, cx: &mut Context<_>| Restore::new(Some(" Ventas".into()), w, cx);
    let (runner, mut form) = show(&view, &opened, cx, new);
    let names: Answer = ("sys.databases", &["name"], &[&[" Ventas"], &["Ventas"]]);
    form.answer(cx, &[FOLDERS, names]);
    fill(&runner, cx, |form| &form.path, "D:\\v.bak");
    click(cx, "database-form-read");
    form.answer(cx, &[SETS]);
    choose(cx, "database-form-set", 2);
    form.answer(cx, &[FILES]);
    fill(&runner, cx, |form| &form.confirmed, "Ventas");
    assert!(!can_run(&runner, cx));
    fill(&runner, cx, |form| &form.confirmed, " Ventas");
    assert!(can_run(&runner, cx));
    assert!(script(&runner, cx).contains("RESTORE DATABASE [ Ventas]"));
}
