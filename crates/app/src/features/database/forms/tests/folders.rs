//! Looking for a backup, or a place for one, in the server's folders.

use super::*;

const COLUMNS: &[&str] = &["name", "is_file"];
const ACCOUNT: Answer = (
    "dm_server_services",
    &["account"],
    &[&["NT Service\\MSSQLSERVER"]],
);
const NO_ACCOUNT: Answer = ("dm_server_services", &["account"], &[]);
const ADMIN: Answer = ("InstanceName", &["sysadmin", "instance"], &[&["1", ""]]);
const SOMEONE: Answer = ("InstanceName", &["sysadmin", "instance"], &[&["0", ""]]);
/// The server's folder for backups, as `FOLDERS` says it.
const HOME: Answer = (
    "xp_dirtree N'D:\\backup', 1, 1",
    COLUMNS,
    &[&["Old", "0"], &["v.bak", "1"]],
);
const NO_HOME: Answer = ("xp_dirtree N'D:\\backup', 1, 1", COLUMNS, &[]);
const DRIVES: Answer = ("xp_fixeddrives", &["drive"], &[&["C:\\"], &["D:\\"]]);
const IS_THERE: Answer = ("xp_fileexist", &["found"], &[&["1"]]);
const IS_NOT: Answer = ("xp_fileexist", &["found"], &[&["0"]]);

fn shown(cx: &mut VisualTestContext, selector: &str) -> bool {
    let selector: &'static str = selector.to_owned().leak();
    cx.debug_bounds(selector).is_some()
}

fn opened_restore(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
) -> (WeakEntity<Runner<Restore>>, Played) {
    let (runner, mut form) = show(view, opened, cx, |w, cx| Restore::new(None, w, cx));
    form.answer(cx, &[FOLDERS, DATABASES]);
    (runner, form)
}

fn path(runner: &WeakEntity<Runner<Restore>>, cx: &VisualTestContext) -> String {
    runner
        .read_with(cx, |this, cx| this.form.path.read(cx).value().to_string())
        .unwrap()
}

/// Refuse the next query, which has `part`.
fn refuse(form: &mut Played, cx: &mut VisualTestContext, part: &str, number: u32, text: &str) {
    cx.run_until_parked();
    let Some(Asked::Query(sql, reply)) = form.sent.next() else {
        panic!("nobody asked {part}");
    };
    assert!(sql.contains(part), "{sql}");
    let why = Message {
        text: text.into(),
        number,
        ..super::super::super::tests::error(0)
    };
    reply.try_send(Err(why)).unwrap();
    cx.run_until_parked();
}

const WHO: &str = "database-form-account: NT Service\\MSSQLSERVER";
const WHO_UNKNOWN: &str = "database-form-account: ";

#[gpui_kit::test]
fn a_backup_is_picked_in_the_servers_folders_and_read(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = opened_restore(&view, &opened, cx);
    click(cx, "database-form-browse");
    form.answer(cx, &[ACCOUNT, ADMIN, HOME]);
    assert!(!shown(cx, "database-form-lost-home"));
    click(cx, "database-form-entry-0");
    let old: Answer = ("N'D:\\backup\\Old'", COLUMNS, &[&["older.bak", "1"]]);
    form.answer(cx, &[old]);
    // Up, to the folder it came from.
    click(cx, "database-form-step-2");
    form.answer(cx, &[HOME]);
    click(cx, "database-form-entry-1");
    assert_eq!(path(&runner, cx), "D:\\backup\\v.bak");
    form.answer(cx, &[SETS]);
    assert!(!shown(cx, "database-form-folder"));
    choose(cx, "database-form-set", 1);
    form.answer(cx, &[FILES]);
    fill(&runner, cx, |form| &form.target, "Copia");
    assert!(script(&runner, cx).contains("FROM DISK = N'D:\\backup\\v.bak'\n"));

    // From where the file typed is, asking once who the server runs as.
    fill(&runner, cx, |form| &form.path, "E:\\x\\otra.bak");
    click(cx, "database-form-browse");
    form.answer(cx, &[("N'E:\\x'", COLUMNS, &[&["otra.bak", "1"]])]);
    assert!(shown(cx, "database-form-entry-0"));
}

#[gpui_kit::test]
fn without_its_folder_for_backups_it_starts_at_the_drives(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (_runner, mut form) = opened_restore(&view, &opened, cx);
    click(cx, "database-form-browse");
    form.answer(cx, &[ACCOUNT, ADMIN, NO_HOME, IS_NOT, DRIVES]);
    assert!(shown(cx, "database-form-lost-home"));
    assert!(shown(cx, "database-form-entry-1") && !shown(cx, "database-form-disk"));
    click(cx, "database-form-entry-1");
    form.answer(cx, &[("N'D:\\'", COLUMNS, &[&["copias", "0"]])]);
    assert!(!shown(cx, "database-form-lost-home"));

    // The server's own words for it are as good.
    click(cx, "database-form-browse");
    click(cx, "database-form-browse");
    let text = "Operating system error 3(The system cannot find the path specified.).";
    refuse(&mut form, cx, "N'D:\\backup'", 3201, text);
    form.answer(cx, &[DRIVES]);
    assert!(shown(cx, "database-form-lost-home"));

    // There and with nothing in it: the server may not be let in.
    click(cx, "database-form-browse");
    click(cx, "database-form-browse");
    form.answer(cx, &[NO_HOME, IS_THERE]);
    assert!(!shown(cx, "database-form-lost-home") && shown(cx, WHO));
}

#[gpui_kit::test]
fn a_login_that_sees_no_folders_types_the_path(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = opened_restore(&view, &opened, cx);
    click(cx, "database-form-browse");
    form.answer(cx, &[NO_ACCOUNT, SOMEONE, NO_HOME]);
    assert!(shown(cx, "database-form-no-folders"));
    click(cx, "database-form-start-there");
    assert_eq!(path(&runner, cx), "D:\\backup");
}

#[gpui_kit::test]
fn a_shared_folder_is_typed_and_browsed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = opened_restore(&view, &opened, cx);
    fill(&runner, cx, |form| &form.path, "\\\\nas\\sql");
    click(cx, "database-form-browse");
    let share: Answer = ("N'\\\\nas\\sql', 1, 1", COLUMNS, &[&["v.bak", "1"]]);
    form.answer(cx, &[ACCOUNT, ADMIN, share]);
    click(cx, "database-form-entry-0");
    assert_eq!(path(&runner, cx), "\\\\nas\\sql\\v.bak");
    form.answer(cx, &[SETS]);
    assert!(shown(cx, "database-form-set"));

    // One it can't reach is told where it was asked for, and not skipped.
    fill(&runner, cx, |form| &form.path, "\\\\nadie\\sql");
    click(cx, "database-form-browse");
    form.answer(cx, &[("N'\\\\nadie\\sql', 1, 1", COLUMNS, &[]), IS_NOT]);
    assert!(shown(cx, "database-form-disk: Network") && shown(cx, WHO));
    assert!(shown(cx, "database-form-as-computer"));
    click(cx, "database-form-step-0");
    form.answer(cx, &[DRIVES]);
    assert!(!shown(cx, "database-form-disk: Network") && shown(cx, "database-form-entry-0"));
}

#[gpui_kit::test]
fn a_backup_the_server_cannot_open_says_whose_permission_it_takes(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    for (file, number, text, trouble) in [
        ("D:\\v.bak", 3201, "error 5(Access is denied.)", "Denied"),
        (
            "D:\\w.bak",
            3201,
            "error 2(The system cannot find the file specified.)",
            "NotFound",
        ),
        (
            "\\\\n\\x.bak",
            3201,
            "error 53(The network path was not found.)",
            "Network",
        ),
    ] {
        for (account, who) in [(ACCOUNT, WHO), (NO_ACCOUNT, WHO_UNKNOWN)] {
            let (runner, mut form) = opened_restore(&view, &opened, cx);
            fill(&runner, cx, |form| &form.path, file);
            click(cx, "database-form-read");
            let text = format!("Cannot open backup device '{file}'. Operating system {text}.");
            refuse(&mut form, cx, "HEADERONLY", number, &text);
            form.answer(cx, &[account]);
            let card = format!("database-form-disk: {trouble}");
            assert!(shown(cx, &card) && shown(cx, who), "{text}");
            // The server's computer is who asks for a share, if it's known.
            let computer = trouble == "Network" && who == WHO;
            assert_eq!(shown(cx, "database-form-as-computer"), computer);
            assert!(!can_run(&runner, cx));
            // Another path, and nothing is said of it until it is read.
            fill(&runner, cx, |form| &form.path, "D:\\z.bak");
            assert!(!shown(cx, &card));
            click(cx, "database-form-close");
        }
    }
    // Without the permission to see who it is, it refuses.
    let (runner, mut form) = opened_restore(&view, &opened, cx);
    fill(&runner, cx, |form| &form.path, "D:\\v.bak");
    click(cx, "database-form-read");
    let text = "Cannot open backup device 'D:\\v.bak'. Operating system error 5(Acceso denegado.).";
    refuse(&mut form, cx, "HEADERONLY", 3201, text);
    let denied = "VIEW SERVER STATE permission was denied on object 'server', database 'master'.";
    refuse(&mut form, cx, "dm_server_services", 300, denied);
    assert!(shown(cx, "database-form-disk: Denied") && shown(cx, WHO_UNKNOWN));
}

#[gpui_kit::test]
fn a_backup_goes_to_a_folder_of_the_server(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    cx.simulate_resize(gpui_kit::size(px(1000.), px(1000.)));
    let new = |w: &mut Window, cx: &mut Context<_>| Backup::new("Ventas".into(), w, cx);
    let (runner, mut form) = show(&view, &opened, cx, new);
    form.answer(cx, &[FOLDERS]);
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    let text = "Cannot open backup device 'D:\\backup\\Ventas.bak'. Operating system error 3(The system cannot find the path specified.).";
    form.say(
        cx,
        Event::Message(Message {
            text: text.into(),
            number: 3201,
            ..super::super::super::tests::error(0)
        }),
    );
    form.say(cx, finished(true));
    form.answer(cx, &[ACCOUNT]);
    assert!(shown(cx, "database-form-disk: NotFound") && shown(cx, WHO));

    click(cx, "database-form-browse");
    form.answer(cx, &[ADMIN, NO_HOME, IS_NOT, DRIVES]);
    assert!(shown(cx, "database-form-lost-home"));
    // A drive's list isn't a folder.
    click(cx, "database-form-save-here");
    assert!(shown(cx, "database-form-folder"));
    click(cx, "database-form-entry-1");
    form.answer(cx, &[("N'D:\\', 1, 1", COLUMNS, &[&["copias", "0"]])]);
    click(cx, "database-form-entry-0");
    form.answer(cx, &[("N'D:\\copias'", COLUMNS, &[&["v.bak", "1"]])]);
    click(cx, "database-form-save-here");
    assert!(!shown(cx, "database-form-folder"));
    let at = |name: &str| format!("TO DISK = N'D:\\copias\\{name}'");
    assert!(script(&runner, cx).contains(&at("Ventas_20250131_0905.bak")));

    // A name of one's own stays.
    fill(&runner, cx, |form| &form.path, "D:\\backup\\mia.bak");
    click(cx, "database-form-browse");
    form.answer(cx, &[HOME]);
    click(cx, "database-form-entry-0");
    form.answer(cx, &[("N'D:\\backup\\Old'", COLUMNS, &[&["v.bak", "1"]])]);
    click(cx, "database-form-save-here");
    assert!(script(&runner, cx).contains("N'D:\\backup\\Old\\mia.bak'"));
    // And the file of another one gets one more.
    click(cx, "database-form-browse");
    form.answer(cx, &[("N'D:\\backup\\Old'", COLUMNS, &[&["v.bak", "1"]])]);
    click(cx, "database-form-entry-0");
    assert!(script(&runner, cx).contains("N'D:\\backup\\Old\\v.bak'"));
}
