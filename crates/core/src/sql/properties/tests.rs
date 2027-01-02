use super::*;

fn set(columns: &[&str], rows: &[&[Option<&str>]]) -> ResultSet {
    let mut set = ResultSet::new(columns.iter().map(|name| (*name).to_owned()).collect());
    for row in rows {
        set.push(row.iter().map(|value| value.map(str::to_owned)).collect());
    }
    set
}

const GB: u64 = 1024 * 1024 * 1024;
const DAY: u64 = 86_400;

fn stamp(days: u64) -> Stamp {
    Stamp {
        at: format!("{days} days ago"),
        seconds: days * DAY,
    }
}

fn backup(days: u64) -> Option<Backup> {
    Some(Backup {
        finished: stamp(days),
        bytes: GB,
    })
}

fn facts() -> Facts {
    Facts {
        name: "ventas".into(),
        state: State::Online,
        recovery: Recovery::Full,
        level: 160,
        collation: Some("Modern_Spanish_CI_AS".into()),
        owner: Some("sa".into()),
        created: "2021-03-14 09:00:00".into(),
        log_wait: "LOG_BACKUP".into(),
        open: true,
        backs_up: true,
        read_at: "2026-12-10 10:42:00".into(),
    }
}

fn file(name: &str, kind: FileKind, size: u64, used: u64) -> File {
    File {
        name: name.into(),
        path: format!("D:\\{name}"),
        kind,
        filegroup: u32::from(kind == FileKind::Data),
        size: size * GB,
        used: Some(used * GB),
        growth: Growth::Bytes(GB),
        limit: None,
        volume: Some(Volume {
            mount: "D:\\".into(),
            total: 1000 * GB,
            free: 400 * GB,
        }),
    }
}

fn space(files: Vec<File>) -> Part<Space> {
    Part::Known(Space {
        files,
        volumes_denied: false,
    })
}

fn healthy() -> Part<Backups> {
    Part::Known(Backups {
        full: backup(4),
        differential: backup(1),
        log: backup(0),
        log_started: Some(true),
        ..Backups::default()
    })
}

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

#[test]
fn the_facts_of_a_database_online_offline_or_out_of_sight() {
    let online = set(
        FACTS,
        &[&[
            Some("ventas"),
            Some("ONLINE"),
            Some("FULL"),
            Some("160"),
            Some("Modern_Spanish_CI_AS"),
            Some("sa"),
            Some("2021-03-14 09:00:00"),
            Some("LOG_BACKUP"),
            Some("1"),
            Some("1"),
            Some("2026-12-10 10:42:00"),
        ]],
    );
    assert_eq!(parse_facts(&online), Some(facts()));
    assert_eq!(facts().product(), Some("SQL Server 2022"));

    let offline = set(
        FACTS,
        &[&[
            Some("ventas"),
            Some("OFFLINE"),
            Some("BULK_LOGGED"),
            Some("175"),
            None,
            None,
            Some("2021-03-14 09:00:00"),
            Some("NOTHING"),
            Some("0"),
            Some("1"),
            Some("2026-12-10 10:42:00"),
        ]],
    );
    let offline = parse_facts(&offline).unwrap();
    assert_eq!(offline.state, State::Offline);
    assert_eq!(offline.recovery, Recovery::BulkLogged);
    assert_eq!((&offline.collation, &offline.owner), (&None, &None));
    assert_eq!((offline.open, offline.product()), (false, None));

    assert_eq!(parse_facts(&set(FACTS, &[])), None);
    assert_eq!(parse_facts(&ResultSet::default()), None);
}

const FILES: &[&str] = &[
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

#[test]
fn files_in_bytes_with_their_growth_and_disk() {
    let answer = set(
        FILES,
        &[
            &[
                Some("1"),
                Some("ventas"),
                Some("D:\\ventas.mdf"),
                Some("0"),
                Some("1"),
                Some("1280"),
                Some("1000"),
                Some("128"),
                Some("0"),
                Some("-1"),
                Some("D:\\"),
                Some("1099511627776"),
                Some("5000000"),
            ],
            &[
                Some("1"),
                Some("ventas_log"),
                Some("L:\\ventas.ldf"),
                Some("1"),
                Some("0"),
                Some("100"),
                None,
                Some("10"),
                Some("1"),
                Some("200"),
                None,
                None,
                None,
            ],
            &[
                Some("1"),
                Some("fotos"),
                Some("D:\\fotos"),
                Some("2"),
                Some("2"),
                Some("0"),
                None,
                Some("0"),
                Some("0"),
                Some("0"),
                None,
                None,
                None,
            ],
        ],
    );
    let Part::Known(space) = parse_space(&answer) else {
        panic!()
    };
    assert!(!space.volumes_denied);
    let [data, log, photos] = &space.files[..] else {
        panic!()
    };
    assert_eq!(
        (data.kind, data.size, data.used),
        (FileKind::Data, 1280 * 8192, Some(1000 * 8192))
    );
    assert_eq!(data.free_inside(), Some(280 * 8192));
    assert_eq!((data.growth, data.limit), (Growth::Bytes(1 << 20), None));
    assert_eq!(data.volume.as_ref().unwrap().free, 5_000_000);
    assert_eq!((log.kind, log.used), (FileKind::Log, None));
    assert_eq!(
        (log.growth, log.limit),
        (Growth::Percent(10), Some(200 * 8192))
    );
    assert_eq!(log.volume, None);
    assert_eq!(
        (photos.kind, photos.growth),
        (FileKind::Other, Growth::Never)
    );
}

#[test]
fn files_without_the_disks_or_without_any() {
    let mut row = vec![None; FILES.len()];
    row[0] = Some("0");
    assert_eq!(
        parse_space(&set(FILES, &[&row])),
        Part::Denied("VIEW ANY DEFINITION")
    );
    for (at, value) in [
        (1, "v"),
        (2, "v.mdf"),
        (3, "0"),
        (4, "1"),
        (5, "1"),
        (7, "0"),
    ] {
        row[at] = Some(value);
    }
    let Part::Known(space) = parse_space(&set(FILES, &[&row])) else {
        panic!()
    };
    assert!(space.volumes_denied);
    assert_eq!(space.files[0].volume, None);
    assert_eq!(parse_space(&ResultSet::default()), Part::Unknown);
}

const BACKUPS: &[&str] = &["kind", "moment", "age", "size", "log_started"];

#[test]
fn backups_never_isnt_the_same_as_not_allowed_to_know() {
    let head = |kind| -> [Option<&str>; 5] { [Some(kind), None, None, None, None] };
    let parsed = |kind| parse_backups(&set(BACKUPS, &[&head(kind)]));
    assert_eq!(parsed("read"), Part::Known(Backups::default()));
    assert_eq!(
        parsed("denied"),
        Part::Denied("SELECT ON msdb.dbo.backupset")
    );
    assert_eq!(parsed("managed"), Part::Managed);
    assert_eq!(parse_backups(&set(BACKUPS, &[])), Part::Unknown);

    let answer = set(
        BACKUPS,
        &[
            &[Some("read"), None, None, None, Some("0")],
            &[
                Some("full"),
                Some("2026-12-06 01:00:00"),
                Some("380000"),
                Some("62"),
                None,
            ],
            &[
                Some("log"),
                Some("2026-12-10 10:30:00"),
                Some("-3"),
                Some("7"),
                None,
            ],
            &[
                Some("copy"),
                Some("2026-12-09 10:30:00"),
                Some("90000"),
                Some("5"),
                None,
            ],
            &[
                Some("reach"),
                Some("2026-12-10 10:29:00"),
                Some("780"),
                None,
                None,
            ],
        ],
    );
    let Part::Known(found) = parse_backups(&answer) else {
        panic!()
    };
    let full = found.full.unwrap();
    assert_eq!((full.finished.seconds, full.bytes), (380_000, 62));
    assert_eq!(full.finished.at, "2026-12-06 01:00:00");
    assert_eq!(found.differential, None);
    // The clock was set back.
    assert_eq!(found.log.unwrap().finished.seconds, 0);
    assert_eq!(found.copy_only.unwrap().bytes, 5);
    assert_eq!(found.reach.unwrap().seconds, 780);
    assert_eq!(found.log_started, Some(false));
}

const TABLES: &[&str] = &[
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

#[test]
fn the_tables_and_the_rest_add_up_to_what_is_in_use() {
    let row = |name, rows, data, total| -> [Option<&str>; 11] {
        [
            Some("read"),
            Some("1"),
            Some("1000"),
            Some("134"),
            Some("900"),
            Some("dbo"),
            Some(name),
            Some("0"),
            Some(rows),
            Some(data),
            Some(total),
        ]
    };
    let answer = set(
        TABLES,
        &[
            &row("Facturas", "48210332", "400", "600"),
            &row("Pagos", "9", "90", "100"),
        ],
    );
    let Part::Known(tables) = parse_tables(&answer) else {
        panic!()
    };
    const PAGE: u64 = 8192;
    let first = &tables.largest[0];
    assert_eq!((first.name.as_str(), first.rows), ("Facturas", 48_210_332));
    assert_eq!((first.data, first.indexes()), (400 * PAGE, 200 * PAGE));
    assert_eq!((tables.count, tables.other_tables()), (134, 200 * PAGE));
    assert_eq!(tables.system(), 100 * PAGE);
    let shown: u64 = tables.largest.iter().map(|table| table.total).sum();
    assert_eq!(shown + tables.other_tables() + tables.system(), tables.used);
    assert!(tables.complete);
}

#[test]
fn tables_of_an_empty_a_closed_and_a_forbidden_database() {
    let answer = |kind| {
        let mut row = vec![None; TABLES.len()];
        row[0] = Some(kind);
        row[1] = Some("1");
        row[2] = Some("300");
        parse_tables(&set(TABLES, &[&row]))
    };
    let Part::Known(tables) = answer("read") else {
        panic!()
    };
    assert_eq!((tables.count, tables.largest.len()), (0, 0));
    assert_eq!(tables.system(), 300 * 8192);
    assert_eq!(answer("closed"), Part::Closed);
    assert_eq!(answer("denied"), Part::Denied("VIEW DATABASE STATE"));
    assert_eq!(parse_tables(&ResultSet::default()), Part::Unknown);
}

#[test]
fn a_healthy_database_has_no_issues() {
    let files = vec![
        file("ventas", FileKind::Data, 180, 179),
        file("ventas_log", FileKind::Log, 24, 23),
    ];
    assert_eq!(issues(&facts(), &space(files), &healthy()), []);
}

#[test]
fn what_cant_be_seen_is_not_an_issue() {
    let unseen = Part::Denied("x");
    assert_eq!(issues(&facts(), &Part::Unknown, &unseen), []);
    assert_eq!(issues(&facts(), &Part::Closed, &Part::Managed), []);
}

#[test]
fn a_database_that_isnt_online_says_only_that() {
    let offline = Facts {
        state: State::Offline,
        ..facts()
    };
    let never = Part::Known(Backups::default());
    assert_eq!(
        issues(&offline, &Part::Unknown, &never),
        [Issue::NotOnline(State::Offline)]
    );
}

#[test]
fn a_full_backup_is_old_after_seven_days_without_it_or_a_differential() {
    let of = |full, differential| {
        let backups = Backups {
            full,
            differential,
            log: backup(0),
            ..Backups::default()
        };
        issues(&facts(), &Part::Unknown, &Part::Known(backups))
    };
    assert_eq!(of(backup(6), None), []);
    assert_eq!(of(backup(7), None), [Issue::OldBackup(stamp(7))]);
    assert_eq!(of(backup(23), backup(2)), []);
    assert_eq!(of(backup(23), backup(9)), [Issue::OldBackup(stamp(9))]);
    // Until the first full one the log empties by itself.
    assert_eq!(of(None, None), [Issue::NeverBackedUp]);
}

#[test]
fn a_log_nobody_backs_up_only_matters_if_it_waits_for_it() {
    let of = |facts: Facts, log, log_started| {
        let backups = Backups {
            full: backup(1),
            log,
            log_started,
            ..Backups::default()
        };
        issues(&facts, &Part::Unknown, &Part::Known(backups))
    };
    let missing = |last, needs_full| [Issue::NoLogBackups { last, needs_full }];
    assert_eq!(of(facts(), None, Some(true)), missing(None, false));
    assert_eq!(of(facts(), None, None), missing(None, false));
    // Changed from simple: the server refuses a log backup until a full one.
    assert_eq!(of(facts(), None, Some(false)), missing(None, true));
    assert_eq!(
        of(facts(), backup(8), Some(true)),
        missing(Some(stamp(8)), false)
    );
    let simple = Facts {
        recovery: Recovery::Simple,
        ..facts()
    };
    assert_eq!(of(simple, None, Some(false)), []);
    // `model` comes in the full model, and nobody writes in it.
    let model = Facts {
        name: "model".into(),
        ..facts()
    };
    assert_eq!(of(model, None, Some(true)), []);
}

#[test]
fn tempdb_cant_be_backed_up() {
    let tempdb = Facts {
        name: "tempdb".into(),
        backs_up: false,
        ..facts()
    };
    let never = Part::Known(Backups::default());
    assert_eq!(issues(&tempdb, &Part::Unknown, &never), []);
}

#[test]
fn a_log_is_nearly_full_by_what_it_can_still_become() {
    let of = |log: File| issues(&facts(), &space(vec![log]), &healthy());
    let full = |limit: u64| {
        [Issue::LogNearlyFull {
            used: 62 * GB,
            limit: limit * GB,
            wait: "LOG_BACKUP".into(),
        }]
    };
    let log = || file("ventas_log", FileKind::Log, 64, 62);
    assert_eq!(of(log()), []);
    let limited = |limit: u64| File {
        limit: Some(limit * GB),
        ..log()
    };
    assert_eq!(of(limited(64)), full(64));
    assert_eq!(of(limited(66)), full(66));
    assert_eq!(of(limited(128)), []);
    let fixed = File {
        growth: Growth::Never,
        ..log()
    };
    assert_eq!(of(fixed), full(64));
    // Its disk has room for less than one step.
    let mut cramped = log();
    cramped.volume = Some(Volume {
        mount: "L:\\".into(),
        total: GB,
        free: GB / 2,
    });
    assert_eq!(cramped.stuck(), Some(Stuck::Disk));
    assert_eq!(of(cramped), full(64));
    // Nobody knows how much room is left.
    let unknown = File {
        volume: None,
        ..log()
    };
    assert_eq!(of(unknown), []);
    let unused = File {
        used: None,
        ..limited(64)
    };
    assert_eq!(of(unused), []);
}

#[test]
fn a_data_file_that_cant_grow_matters_if_no_other_of_its_group_can() {
    let fixed = |name, size, used| File {
        growth: Growth::Never,
        ..file(name, FileKind::Data, size, used)
    };
    let of = |files| issues(&facts(), &space(files), &healthy());
    assert_eq!(
        of(vec![fixed("a", 10, 10), fixed("b", 10, 9)]),
        [Issue::DataNearlyFull {
            files: vec!["a".into(), "b".into()],
            used: 19 * GB,
            limit: 20 * GB,
        }]
    );
    assert_eq!(of(vec![fixed("a", 10, 10), fixed("b", 10, 5)]), []);
    let growing = file("b", FileKind::Data, 10, 10);
    assert_eq!(of(vec![fixed("a", 10, 10), growing.clone()]), []);
    let mut elsewhere = growing;
    elsewhere.filegroup = 2;
    assert_eq!(of(vec![fixed("a", 10, 10), elsewhere]).len(), 1);
    assert_eq!(fixed("a", 10, 10).stuck(), Some(Stuck::Fixed));
    assert_eq!(file("a", FileKind::Data, 1, 1).stuck(), None);
}

#[test]
fn a_disk_nearly_full_is_said_once() {
    let mut files = vec![
        file("a", FileKind::Data, 10, 1),
        file("b", FileKind::Data, 10, 1),
    ];
    for file in &mut files {
        file.volume.as_mut().unwrap().free = 99 * GB;
    }
    assert_eq!(
        issues(&facts(), &space(files), &healthy()),
        [Issue::DiskNearlyFull(Volume {
            mount: "D:\\".into(),
            total: 1000 * GB,
            free: 99 * GB,
        })]
    );
}

#[test]
fn the_most_urgent_comes_first() {
    let mut log = file("ventas_log", FileKind::Log, 64, 62);
    log.limit = Some(64 * GB);
    let backups = Part::Known(Backups {
        full: backup(23),
        log_started: Some(true),
        ..Backups::default()
    });
    let found = issues(&facts(), &space(vec![log]), &backups);
    let urgent: Vec<_> = found.iter().map(Issue::urgent).collect();
    assert_eq!(urgent, [true, false, false]);
}

#[test]
fn a_name_stays_a_name_however_deep_its_text_is() {
    let name = "it's]";
    for query in [
        facts_query(name),
        space_query(name),
        backups_query(name),
        tables_query(name),
    ] {
        assert!(query.contains("it''"), "{query}");
        assert!(!query.contains("{"), "{query}");
    }
    // Inside a text of the script, its quotes double again.
    assert!(backups_query(name).contains("@name sysname = N''it''''s]''"));
    assert!(space_query(name).contains("@run nvarchar(300) = N'[it''s]]].sys.sp_executesql';"));
    // Or an offline one fails whole, before its `IF` is read.
    assert!(space_query(name).contains("EXEC @run N'") && !space_query(name).contains("EXEC ["));
    assert!(tables_query(name).contains("@run nvarchar(300) = N'[it''s]]].sys.sp_executesql';"));
    // Or an offline one fails whole, before its `IF` is read.
    assert!(tables_query(name).contains("EXEC @run N'") && !tables_query(name).contains("EXEC ["));
}
