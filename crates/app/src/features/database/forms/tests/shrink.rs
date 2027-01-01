//! Shrinking, over a server whose sizes the test decides.

use gentle_core::sql::scripts::shrink::MB;

use super::super::shrink::Shrink;
use super::super::shrink::logs::ShrinkLogs;
use super::*;

const FACTS: &[&str] = &[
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
const SPACE: &[&str] = &[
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
const BACKUPS: &[&str] = &["kind", "moment", "age", "size", "log_started"];
const NEEDS: &[&str] = &["in_group", "mirror", "shipping", "published"];
const OLDEST: &[&str] = &[
    "session_id",
    "login_name",
    "host_name",
    "program_name",
    "since",
];
const LOGS: &[&str] = &[
    "complete",
    "name",
    "size",
    "used",
    "files",
    "file_name",
    "recovery",
    "wait",
];

/// `Ventas` as the server has it: sizes in MB.
#[derive(Clone, Copy)]
struct Now {
    recovery: &'static str,
    wait: &'static str,
    log: [u64; 2],
    data: [u64; 2],
    group: bool,
    shipping: &'static str,
}

const FULL: Now = Now {
    recovery: "FULL",
    wait: "LOG_BACKUP",
    log: [2110, 27],
    data: [4000, 1000],
    group: false,
    shipping: "0",
};
const SIMPLE: Now = Now {
    recovery: "SIMPLE",
    wait: "NOTHING",
    ..FULL
};

impl Now {
    fn answer(self, form: &mut Played, cx: &mut VisualTestContext) {
        let pages = |mb: u64| (mb * 128).to_string();
        let ([log, log_used], [data, data_used]) = (self.log.map(pages), self.data.map(pages));
        let file = |name, kind, size, used| -> [&str; 13] {
            [
                "1", name, "D:\\f", kind, "1", size, used, "128", "0", "-1", "D:\\", "1", "1",
            ]
        };
        let files = [
            file("V", "0", &data, &data_used),
            file("V_log", "1", &log, &log_used),
        ];
        let facts = [
            "Ventas",
            "ONLINE",
            self.recovery,
            "160",
            "x",
            "sa",
            "2020-01-01",
            self.wait,
            "1",
            "1",
            "2026-08-01",
        ];
        let group = if self.group { "1" } else { "0" };
        form.answer(
            cx,
            &[
                (
                    "log_shipping_primary_databases",
                    NEEDS,
                    &[&[group, "0", self.shipping, "0"]],
                ),
                (
                    "backupset",
                    BACKUPS,
                    &[
                        &["read", "", "", "", "1"],
                        &["log", "2026-07-31 09:00:00", "60", "1", "1"],
                    ],
                ),
                (
                    "dm_tran_database_transactions",
                    OLDEST,
                    &[&["77", "ana", "PC", "app", "2026-08-01 10:00:00"]],
                ),
                ("log_reuse_wait_desc AS log_wait", FACTS, &[&facts]),
                ("SpaceUsed", SPACE, &[&files[0], &files[1]]),
            ],
        );
    }
}

fn shrinking(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
    production: bool,
) -> (WeakEntity<Runner<Shrink>>, Played) {
    show(view, opened, cx, |_, _| {
        Shrink::new("Ventas".into(), production)
    })
}

fn told(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn type_size(
    runner: &WeakEntity<Runner<Shrink>>,
    cx: &mut VisualTestContext,
    file: usize,
    value: &'static str,
) {
    fill(runner, cx, |form| &form.targets[file].typed, value);
}

#[gpui_kit::test]
fn a_shrunk_log_is_told_by_the_sizes_read_again(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = shrinking(&view, &opened, cx, false);
    assert!(!can_run(&runner, cx), "nothing is known yet");
    SIMPLE.answer(&mut form, cx);
    let expected = "USE [Ventas]
GO
-- What the log has is let go at a checkpoint.
CHECKPOINT;
-- To this size, in MB.
DBCC SHRINKFILE (N'V_log', 256);";
    assert_eq!(script(&runner, cx), expected);
    assert!(!told(cx, "database-form-simple-box"), "it already is");
    // Less than what is in use and some room, no number, and no smaller.
    for refused in ["34", "", "-1", "2110", "99999999999999999999"] {
        type_size(&runner, cx, 1, refused);
        assert!(!can_run(&runner, cx), "{refused}");
    }
    type_size(&runner, cx, 1, "256");

    click(cx, "database-form-run");
    assert_eq!(form.ran().unwrap(), expected);
    assert!(!told(cx, "database-form-came: V_log: 2110 MB → 259 MB"));
    form.say(cx, finished(false));
    assert!(!can_run(&runner, cx), "the sizes aren't read yet");
    Now {
        log: [259, 27],
        ..SIMPLE
    }
    .answer(&mut form, cx);
    assert!(told(cx, "database-form-came: V_log: 2110 MB → 259 MB"));
    assert!(!told(cx, "database-form-came: V: 4000 MB → 4000 MB"));
    assert!(!can_run(&runner, cx), "it is about that size already");
    // What the server cut is what was asked for: no excuses.
    assert!(!told(cx, NOT_THERE) && !told(cx, LAST_PART));
}

const NOT_THERE: &str = "database-form-short: Its log waits for a backup of it: until then it keeps everything. Back it up and shrink again. It may take doing both twice.";
const LAST_PART: &str = "database-form-short: The server only cuts whole parts of the log, and the one left crosses that size or is in use. A smaller size, or trying again later, may take it further.";

#[gpui_kit::test]
fn a_log_that_falls_short_says_why_and_goes_to_its_backup(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = shrinking(&view, &opened, cx, false);
    FULL.answer(&mut form, cx);
    assert!(!script(&runner, cx).contains("CHECKPOINT"));
    assert!(told(cx, "database-form-back-up-log"), "before trying");
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    FULL.answer(&mut form, cx);
    assert!(told(cx, "database-form-came: V_log: 2110 MB → 2110 MB"));
    assert!(told(cx, NOT_THERE));

    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    Now {
        log: [1000, 27],
        wait: "NOTHING",
        ..FULL
    }
    .answer(&mut form, cx);
    assert!(told(cx, LAST_PART));

    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    FULL.answer(&mut form, cx);
    click(cx, "database-form-back-up-log");
    assert!(form.closed() && has_dialog(cx));
    let mut backup = opened.borrow_mut().pop().unwrap();
    backup.say(cx, Event::Connected(session()));
    backup.answer(cx, &[FOLDERS]);
    click(cx, "database-form-run");
    assert!(backup.ran().unwrap().starts_with("BACKUP LOG [Ventas]"));
}

/// Stopped or failed, what it did is told too, without another excuse.
#[gpui_kit::test]
fn a_stopped_shrink_says_what_it_gave_back(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = shrinking(&view, &opened, cx, false);
    SIMPLE.answer(&mut form, cx);
    change(&runner, cx, |form| form.data = true);
    for end in [cancelled(), finished(true)] {
        click(cx, "database-form-run");
        assert!(form.ran().is_some());
        form.say(cx, end);
        Now {
            data: [3000, 1000],
            ..SIMPLE
        }
        .answer(&mut form, cx);
        assert!(told(cx, "database-form-came: V: 4000 MB → 3000 MB"));
        assert!(told(cx, "database-form-left"));
        SIMPLE.answer_again(&runner, &mut form, cx);
    }
}

impl Now {
    /// Something made them grow meanwhile.
    fn answer_again(
        self,
        runner: &WeakEntity<Runner<Shrink>>,
        form: &mut Played,
        cx: &mut VisualTestContext,
    ) {
        runner.update_in(cx, Page::load).unwrap();
        self.answer(form, cx);
    }
}

#[gpui_kit::test]
fn simple_recovery_is_asked_for_apart_and_never_on_production(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = shrinking(&view, &opened, cx, false);
    FULL.answer(&mut form, cx);
    assert!(!script(&runner, cx).contains("RECOVERY"), "it is off");
    click(cx, "database-form-simple-box");
    let asked = script(&runner, cx);
    assert!(
        asked.contains("\nALTER DATABASE [Ventas] SET RECOVERY SIMPLE;\nGO\n"),
        "{asked}"
    );
    // Only the log's.
    change(&runner, cx, |form| form.data = true);
    assert!(!script(&runner, cx).contains("RECOVERY"));
    change(&runner, cx, |form| form.data = false);
    click(cx, "database-form-run");
    assert!(form.ran().unwrap().contains("RECOVERY SIMPLE"));
    form.say(cx, finished(false));
    Now {
        log: [256, 27],
        ..SIMPLE
    }
    .answer(&mut form, cx);
    assert!(told(cx, "database-form-came: V_log: 2110 MB → 256 MB"));
    assert!(!told(cx, "database-form-simple-box"));
    click(cx, "database-form-close");

    // A replica needs the log.
    let (_, mut form) = shrinking(&view, &opened, cx, false);
    Now {
        group: true,
        ..FULL
    }
    .answer(&mut form, cx);
    assert!(told(cx, "database-form-tied") && !told(cx, "database-form-simple-box"));
    click(cx, "database-form-close");

    // Nobody can say whether another server needs it.
    let (_, mut form) = shrinking(&view, &opened, cx, false);
    Now {
        shipping: "",
        ..FULL
    }
    .answer(&mut form, cx);
    assert!(told(cx, "database-form-tied") && !told(cx, "database-form-simple-box"));
    click(cx, "database-form-close");

    let (_, mut form) = shrinking(&view, &opened, cx, true);
    FULL.answer(&mut form, cx);
    assert!(!told(cx, "database-form-simple-box"));
}

fn lost() -> Event {
    Event::Lost(Problem {
        kind: ProblemKind::Other,
        detail: "reset by peer".into(),
    })
}

/// The connection that would tell the sizes is gone.
#[gpui_kit::test]
fn after_a_lost_link_what_came_of_it_is_not_known(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = shrinking(&view, &opened, cx, false);
    SIMPLE.answer(&mut form, cx);
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    Now {
        log: [1000, 27],
        ..SIMPLE
    }
    .answer(&mut form, cx);
    assert!(told(cx, "database-form-came: V_log: 2110 MB → 1000 MB"));
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, lost());
    assert!(told(cx, "database-form-unknown"));
    assert!(!told(cx, "database-form-came: V_log: 2110 MB → 1000 MB"));
    assert!(!can_run(&runner, cx));
    click(cx, "database-form-close");

    // Lost once it ended, before the sizes were read.
    let (_, mut form) = shrinking(&view, &opened, cx, false);
    SIMPLE.answer(&mut form, cx);
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    assert!(!told(cx, "database-form-unknown"), "they are on their way");
    form.say(cx, lost());
    assert!(told(cx, "database-form-unknown"));
}

#[gpui_kit::test]
fn simple_recovery_does_not_empty_what_a_transaction_keeps(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (_, mut form) = shrinking(&view, &opened, cx, false);
    let full = Now {
        log: [2110, 2000],
        ..FULL
    };
    full.answer(&mut form, cx);
    click(cx, "database-form-simple-box");
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    Now {
        recovery: "SIMPLE",
        wait: "ACTIVE_TRANSACTION",
        ..full
    }
    .answer(&mut form, cx);
    assert!(told(
        cx,
        "database-form-model: It is in SIMPLE recovery now."
    ));
    assert!(told(
        cx,
        "database-form-short: Someone's transaction is open, and the log keeps all that came after it began. It has to end, or be undone, before shrinking."
    ));
}

/// What a full log has in use can't be given back until it is emptied.
#[gpui_kit::test]
fn a_full_log_is_emptied_and_then_shrunk(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = shrinking(&view, &opened, cx, false);
    Now {
        log: [2110, 2000],
        ..FULL
    }
    .answer(&mut form, cx);
    assert!(!can_run(&runner, cx));
    click(cx, "database-form-simple-box");
    click(cx, "database-form-run");
    let ran = form.ran().unwrap();
    assert!(ran.contains("RECOVERY SIMPLE") && !ran.contains("SHRINKFILE"));
    form.say(cx, finished(false));
    SIMPLE.answer(&mut form, cx);
    assert!(told(
        cx,
        "database-form-model: It is in SIMPLE recovery now, and its log empty. Run it again to shrink it."
    ));
    assert!(script(&runner, cx).ends_with("DBCC SHRINKFILE (N'V_log', 256);"));
    assert!(can_run(&runner, cx));
}

#[gpui_kit::test]
fn a_database_gives_back_its_free_end_or_moves_data(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (runner, mut form) = shrinking(&view, &opened, cx, false);
    SIMPLE.answer(&mut form, cx);
    change(&runner, cx, |form| form.data = true);
    let tail = script(&runner, cx);
    assert!(tail.ends_with("\nDBCC SHRINKFILE (N'V', TRUNCATEONLY);"));
    assert!(!tail.contains("V_log") && !tail.contains("CHECKPOINT"));
    click(cx, "database-form-run");
    assert!(form.ran().is_some());
    form.say(cx, finished(false));
    SIMPLE.answer(&mut form, cx);
    assert!(told(
        cx,
        "database-form-short: There was nothing free at the end of the file. To give back more, data has to be moved."
    ));

    change(&runner, cx, |form| form.moves = true);
    let moved = script(&runner, cx);
    assert!(
        moved.ends_with("\nDBCC SHRINKFILE (N'V', 1250);"),
        "{moved}"
    );
    click(cx, "database-form-rebuild-box");
    assert!(script(&runner, cx).contains("ALTER INDEX ALL ON "));
    change(&runner, cx, |form| form.moves = false);
    assert_eq!(script(&runner, cx), tail);
}

fn logs(form: &mut Played, cx: &mut VisualTestContext, sizes: [u64; 3]) {
    let bytes = |mb: u64| (mb * MB).to_string();
    let [a, b, c] = sizes.map(bytes);
    let used = bytes(27);
    form.answer(
        cx,
        &[(
            "DBCC SQLPERF(LOGSPACE)",
            LOGS,
            &[
                &["1", "a", &a, &used, "1", "a_log", "FULL", "LOG_BACKUP"],
                &["1", "b", &b, &used, "1", "b_log", "SIMPLE", "NOTHING"],
                &["1", "c", &c, &used, "1", "c_log", "SIMPLE", "NOTHING"],
            ],
        )],
    );
}

#[gpui_kit::test]
fn several_logs_of_the_server_are_shrunk_at_once(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, true);
    let (runner, mut form) = show(&view, &opened, cx, |_, _| ShrinkLogs::new());
    logs(&mut form, cx, [700, 2110, 200]);
    assert!(!can_run(&runner, cx) && script(&runner, cx).is_empty());
    // The largest first; the one with nothing to give back can't be chosen.
    for row in [
        "database-form-log-0",
        "database-form-log-1",
        "database-form-log-2",
    ] {
        let row = cx.debug_bounds(row).unwrap();
        let check = row.origin + point(px(8.), row.size.height / 2.);
        cx.simulate_click(check, Modifiers::none());
        cx.run_until_parked();
    }
    fill_log(&runner, cx, 1, "300");
    let expected = "USE [b]
GO
-- What the log has is let go at a checkpoint.
CHECKPOINT;
-- To this size, in MB.
DBCC SHRINKFILE (N'b_log', 256);
GO
USE [a]
GO
-- To this size, in MB.
DBCC SHRINKFILE (N'a_log', 300);";
    assert_eq!(script(&runner, cx), expected);
    // Production asks.
    click(cx, "database-form-run");
    assert!(form.ran().is_none());
    click(cx, "database-form-yes");
    assert_eq!(form.ran().unwrap(), expected);
    form.say(cx, finished(false));
    logs(&mut form, cx, [700, 259, 200]);
    assert!(told(cx, "database-form-came: b: 2110 MB → 259 MB"));
    assert!(told(cx, "database-form-came: a: 700 MB → 700 MB"));
    assert!(told(cx, NOT_THERE) && !told(cx, LAST_PART));
    assert!(!can_run(&runner, cx), "nothing is chosen again");
}

fn fill_log(
    runner: &WeakEntity<Runner<ShrinkLogs>>,
    cx: &mut VisualTestContext,
    row: usize,
    value: &'static str,
) {
    fill(
        runner,
        cx,
        |form| form.rows[row].typed.as_ref().unwrap(),
        value,
    );
}
