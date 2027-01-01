//! A database's page over a server the test plays.

use gentle_core::sql::connection::Connection;
use gentle_core::sql::results::ResultSet;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::component::WindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};

use crate::features::database::design::tests::on;
use crate::features::database::driver::{Asked, Message};
use crate::features::database::query::tests::{Dialed, start};
use crate::features::database::tests::{Server, Temp, asks, click, error};
use crate::features::database::view::DatabaseView;

const GB: u64 = 1024 * 1024 * 1024 / 8192;
const DAY: u64 = 86_400;

fn set<const N: usize>(columns: [&str; N], rows: &[[String; N]]) -> ResultSet {
    let mut set = ResultSet::new(columns.map(String::from).to_vec());
    for row in rows {
        let value = |value: &String| (value != "NULL").then(|| value.clone());
        set.push(row.iter().map(value).collect());
    }
    set
}

fn facts(state: &str, wait: &str) -> ResultSet {
    let open = if state == "ONLINE" { "1" } else { "0" };
    let columns = [
        "name",
        "state",
        "recovery",
        "level",
        "collation",
        "owner",
        "created",
        "log_wait",
        "is_open",
        "backs_up",
        "now",
    ];
    let row = [
        "ventas",
        state,
        "FULL",
        "160",
        if open == "1" {
            "Modern_Spanish_CI_AS"
        } else {
            "NULL"
        },
        "sa",
        "2021-03-14 08:00:00",
        wait,
        open,
        "1",
        "2026-12-10 10:42:00",
    ];
    set(columns, &[row.map(String::from)])
}

/// Two data files and a log, whose use and disks may not be known.
fn space(log: [u64; 2], used: bool, disks: bool) -> ResultSet {
    let columns = [
        "volumes",
        "name",
        "path",
        "type",
        "filegroup",
        "size",
        "used",
        "growth",
        "is_percent",
        "max_size",
        "mount",
        "total",
        "free",
    ];
    let files = [
        (
            "ventas",
            r"D:\Datos\ventas.mdf",
            "0",
            180 * GB,
            142 * GB,
            "-1".to_owned(),
        ),
        (
            "ventas_historico",
            r"D:\Datos\ventas_historico.ndf",
            "0",
            60 * GB,
            51 * GB,
            "-1".into(),
        ),
        (
            "ventas_log",
            r"L:\Registro\ventas_log.ldf",
            "1",
            log[0] * GB,
            log[1] * GB,
            (64 * GB).to_string(),
        ),
    ];
    let rows = files.map(|(name, path, kind, size, in_use, limit)| {
        let disk = |value: String| if disks { value } else { "NULL".into() };
        let (mount, total, free) = match kind {
            "0" => (r"D:\", 1024, 412),
            _ => (r"L:\", 200, 118),
        };
        [
            if disks { "1" } else { "0" }.into(),
            name.into(),
            path.into(),
            kind.into(),
            (if kind == "0" { "1" } else { "0" }).into(),
            size.to_string(),
            if used {
                in_use.to_string()
            } else {
                "NULL".into()
            },
            (GB / 2).to_string(),
            "0".into(),
            limit,
            disk(mount.into()),
            disk((total * GB * 8192_u64).to_string()),
            disk((free * GB * 8192_u64).to_string()),
        ]
    });
    set(columns, &rows)
}

/// Each with how long ago, in seconds.
fn backups(all: &[(&str, &str, u64)]) -> ResultSet {
    let mut rows = vec![["read", "NULL", "NULL", "NULL", "1"].map(String::from)];
    rows.extend(all.iter().map(|(kind, at, age)| {
        let bytes = 58 * GB * 8192;
        [
            (*kind).into(),
            (*at).into(),
            age.to_string(),
            bytes.to_string(),
            "1".into(),
        ]
    }));
    set(["kind", "moment", "age", "size", "log_started"], &rows)
}

fn recent() -> ResultSet {
    backups(&[
        ("full", "2026-12-06 01:00:00", 4 * DAY),
        ("differential", "2026-12-10 02:00:00", 8 * 3600),
        ("log", "2026-12-10 10:30:00", 720),
        ("reach", "2026-12-10 10:30:00", 720),
    ])
}

fn tables() -> ResultSet {
    let columns = [
        "answer",
        "complete",
        "used",
        "tables",
        "all_tables",
        "schema",
        "name",
        "is_view",
        "rows",
        "data",
        "total",
    ];
    let row = |schema: &str, name: &str, rows: u64, data: u64, total: u64| {
        [
            "read".into(),
            "1".into(),
            (193 * GB).to_string(),
            "134".into(),
            (190 * GB).to_string(),
            schema.into(),
            name.into(),
            "0".into(),
            rows.to_string(),
            (data * GB).to_string(),
            (total * GB).to_string(),
        ]
    };
    let rows = [
        row("dbo", "Facturas", 48_210_332, 43, 61),
        row("dbo", "FacturaDetalle", 186_402_118, 38, 50),
        row("dbo", "Pagos", 39_118_204, 14, 23),
        row("aud", "Cambios", 92_004_771, 13, 15),
    ];
    set(columns, &rows)
}

fn only(column: &str, answer: &str) -> ResultSet {
    let mut columns = vec![column];
    columns.extend(
        match column {
            "kind" => &["moment", "age", "size", "log_started"][..],
            _ => &[
                "complete",
                "used",
                "tables",
                "all_tables",
                "schema",
                "name",
                "is_view",
                "rows",
                "data",
                "total",
            ],
        }
        .iter()
        .copied(),
    );
    let mut row = vec![None; columns.len()];
    row[0] = Some(answer.to_owned());
    let mut set = ResultSet::new(columns.into_iter().map(String::from).collect());
    set.push(row);
    set
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn opened(dialed: &Dialed) -> (Connection, Server) {
    dialed.0.borrow_mut().pop().unwrap()
}

fn open(view: &Entity<DatabaseView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, cx| {
        view.open_properties("ventas".into(), window, cx);
    });
    cx.run_until_parked();
}

fn reply(
    server: &mut Server,
    cx: &mut VisualTestContext,
    part: &str,
    answer: Result<ResultSet, Message>,
) {
    let Some(Asked::Query(sql, to)) = server.sent.next() else {
        panic!("nobody asked {part}");
    };
    assert!(sql.contains(part), "{sql}");
    to.try_send(answer).unwrap();
    cx.run_until_parked();
}

/// What the page asks, in its order.
const PARTS: [&str; 4] = [
    "log_reuse_wait_desc",
    "max_size",
    "backupset",
    "dm_db_partition_stats",
];

/// Answer everything the page asks on its connection, which then closes.
fn tell(dialed: &Dialed, cx: &mut VisualTestContext, answers: [Result<ResultSet, Message>; 4]) {
    let (to, mut own) = opened(dialed);
    assert_eq!(to.database, "master");
    own.answer(cx, [on("master")]);
    for (part, answer) in PARTS.into_iter().zip(answers) {
        reply(&mut own, cx, part, answer);
    }
    assert!(own.events.is_closed(), "its connection stays open");
}

fn page<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
    answers: [Result<ResultSet, Message>; 4],
) -> (Entity<DatabaseView>, &'a mut VisualTestContext, Dialed) {
    let (view, cx, server, dialed) = start(cx, temp);
    std::mem::forget(server);
    // Tall enough to draw all of it.
    cx.simulate_resize(size(px(1440.), px(1400.)));
    open(&view, cx);
    tell(&dialed, cx, answers);
    (view, cx, dialed)
}

#[gpui_kit::test]
fn each_part_shows_as_it_comes_on_a_connection_of_its_own(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    cx.simulate_resize(size(px(1440.), px(1400.)));
    let before = dialed.count();
    open(&view, cx);
    assert!(shown(cx, "database-properties-0"));
    let (to, mut own) = opened(&dialed);
    assert_eq!(to.database, "master");
    // Nothing is asked before it is there.
    assert!(own.sent.next().is_none());
    own.answer(cx, [on("master")]);
    assert!(shown(cx, "database-properties-waiting: facts"));
    reply(&mut own, cx, PARTS[0], Ok(facts("ONLINE", "NOTHING")));
    assert!(shown(cx, "database-properties-state: Online"));
    assert!(shown(cx, "database-properties-waiting: space"));
    reply(&mut own, cx, PARTS[1], Ok(space([24, 3], true, true)));
    assert!(shown(cx, "database-properties-files"));
    assert!(shown(cx, "database-properties-waiting: backups"));
    reply(&mut own, cx, PARTS[2], Ok(recent()));
    assert!(shown(cx, "database-properties-reach"));
    reply(&mut own, cx, PARTS[3], Ok(tables()));
    assert!(own.events.is_closed());
    // The rows add up to what is in use: 149 GB named, 41 of others, 3 more.
    assert!(shown(cx, "database-properties-table: dbo.Facturas"));
    assert!(shown(
        cx,
        "database-properties-rest: 130 other tables 41 GB"
    ));
    assert!(shown(
        cx,
        "database-properties-rest: The server's own and set aside 3 GB"
    ));
    assert!(!shown(cx, "database-properties-issues"));

    // Again, it is the same tab, and nothing is asked.
    open(&view, cx);
    assert_eq!(dialed.count(), before);
    click(cx, "database-query-0");
    assert!(!shown(cx, "database-properties"));
    view.update_in(cx, |view, window, cx| view.cycle_query(true, window, cx));
    cx.run_until_parked();
    assert!(shown(cx, "database-properties"));
    click(cx, "database-properties-close-0");
    assert!(!shown(cx, "database-properties-0"));
    assert!(server.sent.next().is_none());
}

#[gpui_kit::test]
fn a_part_that_fails_or_is_not_allowed_takes_only_its_place(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, dialed) = page(
        cx,
        &temp,
        [
            Ok(facts("ONLINE", "NOTHING")),
            Ok(space([24, 3], true, false)),
            Ok(only("kind", "denied")),
            Err(error(0)),
        ],
    );
    assert!(shown(cx, "database-properties-files"));
    assert!(shown(cx, "database-properties-missing: backups"));
    assert!(shown(cx, "database-properties-missing: tables"));
    assert!(!shown(cx, "database-properties-missing: facts"));
    assert!(!shown(cx, "database-properties-issues"));

    // Read again, each answer takes the place of the one before.
    click(cx, "database-properties-refresh");
    tell(
        &dialed,
        cx,
        [
            Err(error(0)),
            Err(error(0)),
            Ok(recent()),
            Ok(only("answer", "denied")),
        ],
    );
    assert!(shown(cx, "database-properties-missing: facts"));
    assert!(shown(cx, "database-properties-missing: space"));
    assert!(!shown(cx, "database-properties-missing: backups"));
    assert!(shown(cx, "database-properties-missing: tables"));
}

#[gpui_kit::test]
fn without_the_database_or_a_connection_it_says_why(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    open(&view, cx);
    let (_, own) = opened(&dialed);
    own.answer(cx, [crate::features::database::query::tests::lost()]);
    assert!(shown(cx, "database-properties-failed"));
    click(cx, "database-properties-retry");
    let (_, mut own) = opened(&dialed);
    own.answer(cx, [on("master")]);
    // No row: it isn't there.
    reply(&mut own, cx, PARTS[0], Ok(ResultSet::default()));
    assert!(own.events.is_closed() && shown(cx, "database-properties-failed"));
}

/// The script of the form that is open.
fn script(view: &Entity<DatabaseView>, cx: &mut VisualTestContext) -> String {
    click(cx, "database-form-to-editor");
    view.read_with(cx, |view, cx| {
        view.query().script.editor.read(cx).text().to_string()
    })
}

#[gpui_kit::test]
fn a_full_log_and_an_old_backup_lead_to_their_forms(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let old = || {
        backups(&[
            ("full", "2026-11-17 02:00:00", 23 * DAY),
            ("reach", "2026-11-17 02:00:00", 23 * DAY),
        ])
    };
    let (view, cx, dialed) = page(
        cx,
        &temp,
        [
            Ok(facts("ONLINE", "LOG_BACKUP")),
            Ok(space([64, 62], true, true)),
            Ok(old()),
            Ok(tables()),
        ],
    );
    assert!(shown(cx, "database-properties-issue: The log is 96 % full"));
    assert!(shown(
        cx,
        "database-properties-issue: The last backup is 23 days old"
    ));
    // The first says it too.
    assert!(!shown(
        cx,
        "database-properties-issue: Its log was never backed up"
    ));
    for (way, kind) in [
        ("database-properties-way-0", "BACKUP LOG [ventas]"),
        ("database-properties-way-1", "BACKUP DATABASE [ventas]"),
    ] {
        click(cx, way);
        assert!(asks(cx));
        let (_, mut form) = opened(&dialed);
        form.answer(cx, [on("master")]);
        let Some(Asked::Query(_, to)) = form.sent.next() else {
            panic!("the form asks for the server's folders");
        };
        let folders = ResultSet::default();
        to.try_send(Ok(folders)).unwrap();
        cx.run_until_parked();
        click(cx, "File");
        cx.simulate_input("x.bak");
        cx.run_until_parked();
        assert!(script(&view, cx).contains(kind), "{kind}");
        cx.update(|window, cx| window.close_all_dialogs(cx));
        open(&view, cx);
    }
}

#[gpui_kit::test]
fn offline_it_shows_what_can_be_known_and_the_way_back(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (_view, cx, dialed) = page(
        cx,
        &temp,
        [
            Ok(facts("OFFLINE", "NOTHING")),
            Ok(space([24, 3], false, true)),
            Ok(recent()),
            Ok(only("answer", "closed")),
        ],
    );
    assert!(shown(cx, "database-properties-state: Offline"));
    assert!(shown(cx, "database-properties-issue: ventas is offline"));
    assert!(shown(cx, "database-properties-missing: tables"));
    assert!(!shown(cx, "database-properties-back-up"));
    click(cx, "database-properties-way-0");
    assert!(asks(cx));
    assert_eq!(opened(&dialed).0.database, "master");
}

#[gpui_kit::test]
fn a_table_is_shown_in_the_explorer(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let answers = [
        Ok(facts("ONLINE", "NOTHING")),
        Ok(space([24, 3], true, true)),
        Ok(recent()),
        Ok(tables()),
    ];
    let (view, cx, dialed) = page(cx, &temp, answers);
    click(cx, "database-properties-table: dbo.Pagos");
    let row: &[&str] = &["NULL", "ventas", "ONLINE", "1"];
    dialed.answer(cx, "sys.databases", &[row]);
    dialed.answer(cx, "sys.tables", &[&["dbo", "Pagos"]]);
    view.read_with(cx, |view, _| {
        assert_eq!(view.selected_node().unwrap().label(), "dbo.Pagos");
    });
    assert!(shown(cx, "database-properties"));
}

#[gpui_kit::test]
fn what_a_form_changed_is_read_again_once_it_is_seen(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let answers = || {
        [
            Ok(facts("ONLINE", "NOTHING")),
            Ok(space([24, 3], true, true)),
            Ok(recent()),
            Ok(tables()),
        ]
    };
    let (view, cx, dialed) = page(cx, &temp, answers());
    let before = dialed.count();
    click(cx, "database-query-0");
    view.update(cx, |view, cx| view.explorer_changed(cx));
    cx.run_until_parked();
    assert_eq!(dialed.count(), before, "nobody is looking at it");
    open(&view, cx);
    assert_eq!(dialed.count(), before + 1);
    tell(&dialed, cx, answers());
    assert!(shown(cx, "database-properties-files"));
}
