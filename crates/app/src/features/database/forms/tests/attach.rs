//! Attaching a database: reading its file, what is typed by hand, the script
//! and what is remembered of a detach.

use gentle_core::sql::scripts::DatabaseFile;

use super::super::attach::Attach;
use super::*;
use crate::features::database::store::{self, Detached};

const MDF: &str = "D:\\Data\\leasing.mdf";
const LDF: &str = "L:\\Logs\\leasing_log.ldf";
const FOLDER: Answer = (
    "InstanceDefaultBackupPath",
    &["data", "log", "backup", "now"],
    &[&["D:\\Data\\", "L:\\Logs\\", "D:\\B", "20250131_0905"]],
);
const TAKEN: Answer = ("sys.databases", &["name"], &[&["master"], &["Ventas"]]);
const OWNED: Answer = (
    "sys.master_files",
    &["database", "path"],
    &[&["Ventas", "D:\\Data\\ventas.mdf"]],
);
const ADMIN: Answer = ("InstanceName", &["sysadmin", "instance"], &[&["1", ""]]);
const SOMEONE: Answer = ("InstanceName", &["sysadmin", "instance"], &[&["0", ""]]);
/// `CHECKPRIMARYFILE`, 2 and 3: the first is inside a text.
const NAMED: Answer = (
    ".mdf'', 2)",
    &["property", "value", "server"],
    &[
        &["Database name", "leasing", "957"],
        &["Database version", "957", "957"],
    ],
);
const WHOLE: Answer = (
    ".mdf', 3)",
    &["status", "filename"],
    &[&["2", MDF], &["66", LDF]],
);
const SEVERAL: Answer = (
    ".mdf', 3)",
    &["status", "filename"],
    &[&["2", MDF], &["66", LDF], &["2", "E:\\Data\\old.ndf"]],
);
const THERE: Answer = ("xp_fileexist", &["found"], &[&["1"]]);
const GONE: Answer = ("xp_fileexist", &["found"], &[&["0"]]);
const ATTACH: &str = "USE [master]
GO
CREATE DATABASE [leasing]
ON  (FILENAME = N'D:\\Data\\leasing.mdf'),
    (FILENAME = N'L:\\Logs\\leasing_log.ldf')
FOR ATTACH;";

type Form = (WeakEntity<Runner<Attach>>, Played);

fn attaching(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
    temp: &Temp,
    login: Answer,
) -> Form {
    let file = Some(temp.connections());
    let new = |w: &mut Window, cx: &mut Context<_>| Attach::new(file, connection(false), w, cx);
    let (runner, mut form) = show(view, opened, cx, new);
    form.answer(cx, &[TAKEN, OWNED, login, FOLDER]);
    (runner, form)
}

fn read(form: &mut Form, cx: &mut VisualTestContext, path: &'static str, answers: &[Answer]) {
    fill(&form.0, cx, |form| &form.path, path);
    click(cx, "database-form-read");
    form.1.answer(cx, answers);
}

fn error(number: u32, text: &str) -> Message {
    Message {
        text: text.into(),
        number,
        ..super::super::super::tests::error(0)
    }
}

/// Refuse the next query.
fn refuse(form: &mut Played, cx: &mut VisualTestContext, part: &str, why: Message) {
    cx.run_until_parked();
    let Some(Asked::Query(sql, reply)) = form.sent.next() else {
        panic!("nobody asked {part}");
    };
    assert!(sql.contains(part), "{sql}");
    reply.try_send(Err(why)).unwrap();
    cx.run_until_parked();
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn kept(temp: &Temp) -> Vec<String> {
    let found = store::recently_detached(&temp.connections(), &connection(false));
    found.into_iter().map(|one| one.database).collect()
}

fn keep(temp: &Temp, database: &str, files: &[(&str, bool)]) {
    let of = connection(false);
    let files = files.iter().map(|(path, is_log)| DatabaseFile {
        path: path.to_string(),
        is_log: *is_log,
    });
    let detached = Detached {
        connection: of.id,
        server: of.server,
        database: database.into(),
        files: files.collect(),
        at: 1,
    };
    store::keep_detached(&temp.connections(), detached).unwrap();
}

#[gpui_kit::test]
fn a_file_that_says_it_all_is_attached_and_its_database_selected(cx: &mut TestAppContext) {
    let temp = Temp::new();
    keep(&temp, "leasing", &[(MDF, false), (LDF, true)]);
    let (view, (_server, mut explorer), opened, cx) = pane(cx, &temp, false);
    let mut form = attaching(&view, &opened, cx, &temp, ADMIN);
    assert!(shown(cx, "database-form-recent-0"));
    assert!(!shown(cx, "database-form-script"));
    fill(&form.0, cx, |form| &form.path, MDF);
    assert!(!shown(cx, "database-form-recent-0"));
    assert!(!can_run(&form.0, cx), "it wasn't read");
    read(&mut form, cx, MDF, &[NAMED, WHOLE, THERE]);
    assert!(!shown(cx, "database-form-rebuild-box") && !shown(cx, "database-form-by-hand"));
    assert!(!shown(cx, "database-form-upgrade"));
    assert_eq!(script(&form.0, cx), ATTACH);
    click(cx, "database-form-run");
    assert_eq!(form.1.ran().unwrap(), ATTACH);
    assert_eq!(kept(&temp), ["leasing"]);
    while explorer.sent.next().is_some() {}
    form.1.say(cx, finished(false));
    assert!(shown(cx, "database-form-attached") && !can_run(&form.0, cx));
    assert_eq!(script(&form.0, cx), ATTACH, "what ran stays in sight");
    assert!(kept(&temp).is_empty());
    // The explorer reads its databases again, and selects it.
    let mut found = false;
    while let Some(Asked::Query(sql, reply)) = explorer.sent.next() {
        if sql.contains("sys.databases") {
            let row = ["", "leasing", "ONLINE", "1"];
            let columns = ["database", "name", "state", "open"];
            let _ = reply.try_send(Ok(set(&columns, &[&row])));
            cx.run_until_parked();
            found = true;
        }
    }
    assert!(found);
    let selected = view.read_with(cx, |view, _| view.selected_node().map(|n| n.name.clone()));
    assert_eq!(selected.as_deref(), Some("leasing"));
}

#[gpui_kit::test]
fn every_file_is_attached_and_a_lost_log_is_made_only_if_asked(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = attaching(&view, &opened, cx, &temp, ADMIN);
    read(&mut form, cx, MDF, &[NAMED, SEVERAL, THERE]);
    let all = ATTACH.replace("')\nFOR", "'),\n    (FILENAME = N'E:\\Data\\old.ndf')\nFOR");
    assert_eq!(script(&form.0, cx), all);

    let log: Answer = ("leasing_log", THERE.1, GONE.2);
    read(
        &mut form,
        cx,
        "D:\\Data\\b.mdf",
        &[NAMED, SEVERAL, log, THERE],
    );
    assert!(!can_run(&form.0, cx) && shown(cx, "database-form-rebuild-box"));
    assert!(!shown(cx, "database-form-script"));
    click(cx, "database-form-rebuild-box");
    let rebuilt = "USE [master]
GO
-- Without its log: the server makes a new one. It fails if the database wasn't closed cleanly.
CREATE DATABASE [leasing]
ON  (FILENAME = N'D:\\Data\\b.mdf'),
    (FILENAME = N'E:\\Data\\old.ndf')
FOR ATTACH_REBUILD_LOG;";
    assert_eq!(script(&form.0, cx), rebuilt);

    // Typed where it is now, it is looked for once it is left alone, and
    // there is nothing to make.
    fill(&form.0, cx, |form| &form.others[0].path, "M:\\moved.ldf");
    assert!(!can_run(&form.0, cx) && form.1.sent.next().is_none());
    cx.executor().advance_clock(Duration::from_secs(1));
    form.1.answer(cx, &[("M:\\moved.ldf", THERE.1, THERE.2)]);
    assert!(!shown(cx, "database-form-rebuild-box"));
    assert!(script(&form.0, cx).ends_with("N'E:\\Data\\old.ndf')\nFOR ATTACH;"));
    assert!(script(&form.0, cx).contains("N'M:\\moved.ldf'"));

    // Without its data there is no way.
    read(
        &mut form,
        cx,
        MDF,
        &[NAMED, SEVERAL, ("old.ndf", GONE.1, GONE.2), THERE],
    );
    assert!(!can_run(&form.0, cx) && !shown(cx, "database-form-rebuild-box"));
    // A login that can't know whether they are there isn't held back.
    read(
        &mut form,
        cx,
        "D:\\Data\\c.mdf",
        &[NAMED, WHOLE, ("xp_fileexist", THERE.1, &[])],
    );
    assert!(can_run(&form.0, cx));
}

#[gpui_kit::test]
fn a_file_that_cannot_be_read_is_attached_by_hand(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = attaching(&view, &opened, cx, &temp, SOMEONE);
    let denied = "User 'ana' does not have permission to run DBCC checkprimaryfile.";
    let in_use = "CREATE FILE encountered operating system error 32(Used by another process.) while attempting to open or create the physical file 'D:\\Data\\leasing.mdf'.";
    for (path, number, text, explained) in [
        (MDF, 2571, denied, false),
        ("D:\\Data\\leasing2.mdf", 5123, in_use, true),
    ] {
        fill(&form.0, cx, |form| &form.path, path);
        click(cx, "database-form-read");
        refuse(&mut form.1, cx, "CHECKPRIMARYFILE", error(number, text));
        assert!(shown(cx, "database-form-by-hand"), "{text}");
        assert_eq!(shown(cx, "database-form-trouble"), explained);
        assert!(
            !can_run(&form.0, cx),
            "its log is neither given nor given up"
        );
        assert!(shown(cx, "database-form-rebuild-box"));
    }
    fill(&form.0, cx, |form| &form.path, MDF);
    click(cx, "database-form-read");
    refuse(&mut form.1, cx, "CHECKPRIMARYFILE", error(2571, denied));
    fill(&form.0, cx, |form| &form.others[0].path, LDF);
    // One that is added and left empty isn't one.
    click(cx, "database-form-add-file");
    cx.executor().advance_clock(Duration::from_secs(1));
    form.1.answer(cx, &[("xp_fileexist", THERE.1, &[])]);
    assert_eq!(script(&form.0, cx), ATTACH);
    fill(&form.0, cx, |form| &form.others[1].path, "E:\\b.ndf");
    cx.executor().advance_clock(Duration::from_secs(1));
    form.1.answer(cx, &[THERE]);
    assert!(script(&form.0, cx).contains("N'E:\\b.ndf'"));
}

#[gpui_kit::test]
fn a_file_of_another_database_or_that_is_not_there_is_refused(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = attaching(&view, &opened, cx, &temp, ADMIN);
    fill(&form.0, cx, |form| &form.path, "d:\\data\\VENTAS.mdf");
    click(cx, "database-form-read");
    assert!(shown(cx, "database-form-owned") && !can_run(&form.0, cx));
    assert!(form.1.sent.next().is_none(), "it was asked");

    fill(&form.0, cx, |form| &form.path, "D:\\no.mdf");
    click(cx, "database-form-read");
    let text = "Directory lookup for the file \"D:\\no.mdf\" failed with the operating system error 2(The system cannot find the file specified.).";
    refuse(&mut form.1, cx, "CHECKPRIMARYFILE", error(5133, text));
    assert!(shown(cx, "database-form-not-found") && !can_run(&form.0, cx));
    assert!(!shown(cx, "database-form-by-hand"));
}

#[gpui_kit::test]
fn a_name_that_is_taken_is_refused(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = attaching(&view, &opened, cx, &temp, ADMIN);
    let older: Answer = (
        NAMED.0,
        NAMED.1,
        &[
            &["Database name", "ventas", "957"],
            &["Database version", "904", "957"],
        ],
    );
    read(&mut form, cx, MDF, &[older, WHOLE, THERE]);
    assert!(shown(cx, "database-form-upgrade") && !can_run(&form.0, cx));
    fill(&form.0, cx, |form| &form.name, "");
    assert!(!can_run(&form.0, cx));
    fill(&form.0, cx, |form| &form.name, "It's]");
    assert!(script(&form.0, cx).contains("CREATE DATABASE [It's]]]\n"));
}

#[gpui_kit::test]
fn only_a_detach_that_worked_is_remembered(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = detaching(&view, &opened, cx, false);
    form.answer(cx, &[PATHS, SEEN, OTHERS]);
    for end in [finished(true), cancelled()] {
        click(cx, "database-form-run");
        assert!(form.ran().is_some());
        form.say(cx, end);
        assert!(kept(&temp).is_empty());
    }
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    let found = store::recently_detached(&temp.connections(), &connection(false));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].database, "Ventas");
    let files = found[0].files.iter().map(|f| (f.path.as_str(), f.is_log));
    let expected = [("D:\\v.mdf", false), ("E:\\v.ldf", true)];
    assert_eq!(files.collect::<Vec<_>>(), expected);

    // Nothing to remember.
    let mut form = detaching(&view, &opened, cx, true);
    form.answer(cx, &[(PATHS.0, PATHS.1, &[])]);
    click(cx, "database-form-run");
    form.say(cx, finished(false));
    assert_eq!(kept(&temp).len(), 1);
}

#[gpui_kit::test]
fn what_was_detached_is_attached_again_even_if_its_file_cannot_be_read(cx: &mut TestAppContext) {
    let temp = Temp::new();
    keep(&temp, "Ventas", &[("D:\\Data\\ventas.mdf", false)]);
    keep(&temp, "leasing", &[(MDF, false), (LDF, true)]);
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = attaching(&view, &opened, cx, &temp, SOMEONE);
    // The server has the other one's file again.
    assert!(!shown(cx, "database-form-recent-1"));
    click(cx, "database-form-recent-0");
    let text = "Unable to open the physical file \"D:\\Data\\leasing.mdf\". Operating system error 5: \"5(Access is denied.)\".";
    refuse(&mut form, cx, "CHECKPRIMARYFILE", error(5120, text));
    form.answer(cx, &[THERE]);
    assert_eq!(script(&runner, cx), ATTACH);

    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, Event::Message(error(5120, text)));
    form.say(cx, finished(true));
    assert!(shown(cx, "database-form-trouble") && !shown(cx, "database-form-attached"));
    assert_eq!(kept(&temp).len(), 2);
    runner
        .update_in(cx, |this, window, cx| {
            let told = Attach::told(this, cx).is_some();
            assert!(told);
            this.changed(window, cx);
        })
        .unwrap();
    assert!(can_run(&runner, cx), "it can be tried again");
}

#[gpui_kit::test]
fn the_servers_folders_are_browsed_by_who_can_see_them(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let mut form = attaching(&view, &opened, cx, &temp, ADMIN);
    let columns: &[&str] = &["name", "is_file"];
    let data: Answer = (
        "xp_dirtree N'D:\\Data', 1, 1",
        columns,
        &[&["Old", "0"], &["leasing.mdf", "1"], &["ventas.mdf", "1"]],
    );
    let empty: Answer = ("xp_dirtree N'D:\\Data\\Old'", columns, &[]);
    let drives: Answer = ("xp_fixeddrives", &["drive"], &[&["D"]]);
    click(cx, "database-form-browse");
    form.1.answer(cx, &[data]);
    click(cx, "database-form-entry-0");
    form.1.answer(cx, &[empty]);
    assert!(!shown(cx, "database-form-entry-0") && !shown(cx, "database-form-no-folders"));
    click(cx, "database-form-step-0");
    form.1.answer(cx, &[drives]);
    assert!(shown(cx, "database-form-entry-0") && !shown(cx, "database-form-entry-1"));
    click(cx, "database-form-browse");
    click(cx, "database-form-browse");
    form.1.answer(cx, &[data]);
    // That one is of a database.
    click(cx, "database-form-entry-2");
    assert!(form.1.sent.next().is_none());
    click(cx, "database-form-entry-1");
    form.1.answer(cx, &[NAMED, WHOLE, THERE]);
    assert_eq!(script(&form.0, cx), ATTACH);
    click(cx, "database-form-close");

    let (runner, mut form) = attaching(&view, &opened, cx, &temp, SOMEONE);
    click(cx, "database-form-browse");
    form.answer(cx, &[("xp_dirtree", columns, &[])]);
    assert!(shown(cx, "database-form-no-folders"));
    click(cx, "database-form-start-there");
    let path = |form: &Attach, cx: &gpui_kit::App| form.path.read(cx).value().to_string();
    let path = runner.read_with(cx, |this, cx| path(&this.form, cx));
    assert_eq!(path.unwrap(), "D:\\Data\\");
}
