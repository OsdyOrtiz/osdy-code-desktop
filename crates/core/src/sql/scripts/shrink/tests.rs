use super::super::super::batches::split;
use super::super::super::guard::{self, Danger};
use super::*;

fn set(columns: &[&str], rows: &[&[&str]]) -> ResultSet {
    let mut set = ResultSet::new(columns.iter().map(|name| name.to_string()).collect());
    for row in rows {
        let value = |value: &&str| (*value != "NULL").then(|| value.to_string());
        set.push(row.iter().map(value).collect());
    }
    set
}

fn log(size: u64) -> Shrink {
    Shrink {
        database: "It's]".into(),
        files: vec![FileShrink {
            name: "it's_log".into(),
            used: 27 * MB,
            to: To::Size(size),
        }],
        ..Shrink::default()
    }
}

#[test]
fn a_log_is_shrunk_in_its_own_database_to_a_size_it_can_have() {
    assert_eq!(
        log(256).script().unwrap(),
        "USE [It's]]]
GO
-- To this size, in MB.
DBCC SHRINKFILE (N'it''s_log', 256);"
    );
    let simple = Shrink {
        is_simple: true,
        ..log(256)
    };
    assert_eq!(
        simple.script().unwrap(),
        "USE [It's]]]
GO
-- What the log has is let go at a checkpoint.
CHECKPOINT;
-- To this size, in MB.
DBCC SHRINKFILE (N'it''s_log', 256);"
    );
    // Never less than what is in use and some room.
    assert_eq!(least(27 * MB), 35);
    assert!(log(35).script().is_ok());
    assert_eq!(log(34).script(), Err(Missing::Size));
    assert_eq!(log(0).script(), Err(Missing::Size));
    for refused in ["", "master", "MODEL", "msdb ", "tempdb"] {
        let refused = Shrink {
            database: refused.into(),
            ..log(256)
        };
        assert_eq!(refused.script(), Err(Missing::Database));
    }
    let none = Shrink {
        files: vec![],
        ..log(256)
    };
    assert_eq!(none.script(), Err(Missing::File));
}

#[test]
fn the_recovery_model_changes_only_when_asked_and_in_its_own_batch() {
    let asked = Shrink {
        to_simple: true,
        ..log(256)
    };
    let script = asked.script().unwrap();
    assert_eq!(
        script,
        "USE [It's]]]
GO
-- Its log isn't backed up any more, and the database can only be restored to a full or differential backup.
ALTER DATABASE [It's]]] SET RECOVERY SIMPLE;
GO
-- What the log has is let go at a checkpoint.
CHECKPOINT;
-- To this size, in MB.
DBCC SHRINKFILE (N'it''s_log', 256);"
    );
    assert_eq!(split(&script).len(), 3);
    let found = |script: &str| -> Vec<_> {
        let found = guard::findings(script).into_iter();
        found.map(|finding| finding.danger).collect()
    };
    assert_eq!(found(&script), [Danger::EndsLogBackups]);
    let without = log(256).script().unwrap();
    assert!(!without.contains("RECOVERY") && found(&without).is_empty());
    assert!(guard::writes(&without));
}

#[test]
fn a_data_file_gives_its_free_end_or_moves_what_it_has() {
    let file = |name: &str, to| FileShrink {
        name: name.into(),
        used: 900 * MB,
        to,
    };
    let mut data = Shrink {
        database: "a".into(),
        files: vec![file("a", To::Tail), file("b", To::Tail)],
        ..Shrink::default()
    };
    assert_eq!(
        data.script().unwrap(),
        "USE [a]
GO
-- Only what is free at the end of each file: nothing moves.
DBCC SHRINKFILE (N'a', TRUNCATEONLY);
DBCC SHRINKFILE (N'b', TRUNCATEONLY);"
    );
    data.files = vec![file("a", To::Size(1125))];
    data.rebuild = true;
    let script = data.script().unwrap();
    let start = "USE [a]
GO
-- To this size, in MB.
DBCC SHRINKFILE (N'a', 1125);
GO
-- Every index in order again.";
    assert!(script.starts_with(start), "{script}");
    assert_eq!(split(&script).len(), 3);
    assert!(script.contains("N' REBUILD;'") && !script.contains("CHECKPOINT"));
    data.files = vec![file("a", To::Size(1124))];
    assert_eq!(data.script(), Err(Missing::Size));
}

#[test]
fn several_logs_go_one_after_the_other() {
    let of = |database: &str| Shrink {
        database: database.into(),
        ..log(256)
    };
    assert_eq!(
        script(&[of("a"), of("b")]).unwrap(),
        "USE [a]
GO
-- To this size, in MB.
DBCC SHRINKFILE (N'it''s_log', 256);
GO
USE [b]
GO
-- To this size, in MB.
DBCC SHRINKFILE (N'it''s_log', 256);"
    );
    assert_eq!(script(&[]), Err(Missing::Database));
    assert_eq!(script(&[of("a"), of("master")]), Err(Missing::Database));
}

#[test]
fn the_proposed_size_leaves_room_to_work() {
    for (used, size) in [(0, 256), (27, 256), (128, 256), (129, 258), (4000, 8000)] {
        assert_eq!(log_size(used * MB), size);
        assert!(log_size(used * MB) >= least(used * MB));
    }
    assert_eq!(log_size(129 * MB + 1), 260);
    for (used, size) in [(3, 67), (256, 320), (4000, 5000)] {
        assert_eq!(data_size(used * MB), size);
        assert!(data_size(used * MB) >= least(used * MB));
    }
}

#[test]
fn a_shrink_that_fell_short_is_told_by_its_size() {
    // A log ends where one of its parts does.
    assert!(!fell_short(259 * MB, 256));
    assert!(!fell_short(282 * MB, 256));
    assert!(fell_short(283 * MB, 256));
    assert!(!fell_short(24 * MB, 16));
    assert!(fell_short(25 * MB, 16));
    assert!(!fell_short(100 * MB, 256));
}

#[test]
fn what_holds_a_log_is_known() {
    for (wait, known) in [
        ("NOTHING", Wait::Nothing),
        ("LOG_BACKUP", Wait::LogBackup),
        ("ACTIVE_TRANSACTION", Wait::Transaction),
        ("ACTIVE_BACKUP_OR_RESTORE", Wait::Backup),
        ("REPLICATION", Wait::Replication),
        ("AVAILABILITY_REPLICA", Wait::Replica),
        ("DATABASE_MIRRORING", Wait::Replica),
        ("CHECKPOINT", Wait::Moment),
        ("SLOG_SCAN", Wait::Other("SLOG_SCAN".into())),
    ] {
        assert_eq!(Wait::of(wait), known);
    }
}

#[test]
fn simple_is_tied_to_whoever_needs_the_log() {
    let query = needs_query("it's");
    assert!(query.contains("@name = N'it''s', @shipping"));
    assert!(query.ends_with("WHERE d.database_id = DB_ID(N'it''s');"));
    let needs = |row: &[&str]| {
        let columns = ["in_group", "mirror", "shipping", "published"];
        parse_needs(&set(&columns, &[row])).unwrap()
    };
    let free = needs(&["0", "0", "0", "0"]);
    assert_eq!((free.tied(), free.shipping), (None, Some(false)));
    let unseen = needs(&["0", "0", "NULL", "1"]);
    assert!(unseen.tied().is_some() && unseen.shipping.is_none());
    assert!(unseen.replication);
    assert_eq!(needs(&["1", "0", "1", "0"]).tied(), Some(Tied::Group));
    assert_eq!(needs(&["0", "1", "0", "0"]).tied(), Some(Tied::Mirror));
    assert_eq!(needs(&["0", "0", "1", "0"]).tied(), Some(Tied::Shipping));
    assert_eq!(parse_needs(&ResultSet::default()), None);
}

#[test]
fn whose_transaction_keeps_the_log_is_read() {
    assert!(oldest_query("it's").contains("d.database_id = DB_ID(N'it''s') AND"));
    let columns = [
        "session_id",
        "login_name",
        "host_name",
        "program_name",
        "since",
    ];
    let row: &[&str] = &["77", "ana", "PC", "NULL", "2026-08-01 10:00:00"];
    assert_eq!(
        parse_oldest(&set(&columns, &[row])),
        Some(Oldest {
            session: 77,
            login: "ana".into(),
            host: "PC".into(),
            program: String::new(),
            since: "2026-08-01 10:00:00".into(),
        })
    );
    assert_eq!(parse_oldest(&set(&columns, &[])), None);
}

#[test]
fn the_servers_logs_come_with_most_to_give_back_first() {
    let columns = [
        "complete",
        "name",
        "size",
        "used",
        "files",
        "file_name",
        "recovery",
        "wait",
    ];
    let mb = |mb: u64| (mb * MB).to_string();
    let (large, some, little, used) = (mb(2110), mb(700), mb(64), mb(27));
    let logs = parse_logs(&set(
        &columns,
        &[
            &["1", "b", &little, &used, "1", "b_log", "FULL", "NOTHING"],
            &["1", "c", &some, &some, "1", "c_log", "FULL", "LOG_BACKUP"],
            &["1", "d", &some, &used, "2", "d_log", "FULL", "NOTHING"],
            &["1", "a", &large, &used, "1", "a_log", "SIMPLE", "NOTHING"],
        ],
    ));
    assert!(logs.complete);
    let found: Vec<_> = (logs.found.iter())
        .map(|log| (log.database.as_str(), log.spare() / MB))
        .collect();
    assert_eq!(found, [("a", 1854), ("d", 444), ("c", 0), ("b", 0)]);
    assert_eq!(logs.found[2].wait, Wait::LogBackup);
    let shrink = logs.found[0].shrink(256).unwrap();
    assert!(shrink.is_simple && !shrink.to_simple);
    assert_eq!(shrink.files[0].name, "a_log");
    // One that was just shrunk isn't there to shrink again.
    let done = Log {
        size: 259 * MB,
        ..logs.found[0].clone()
    };
    assert_eq!(done.spare(), 0);
    // With two files, which one to shrink is for its own form.
    assert_eq!(logs.found[1].shrink(256), None);

    let none: &[&str] = &["0", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL", "NULL"];
    let none = parse_logs(&set(&columns, &[none]));
    assert_eq!(none, Logs::default());
}
