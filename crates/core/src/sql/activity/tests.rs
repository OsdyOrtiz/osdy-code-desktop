use super::*;

const NAMES: &[&str] = &[
    "complete",
    "now",
    "session_id",
    "login_name",
    "host_name",
    "program_name",
    "database",
    "login_time",
    "is_user",
    "own",
    "running",
    "command",
    "done",
    "seconds",
    "wait_type",
    "wait",
    "blocker",
    "resource",
    "in_transaction",
    "since",
    "since_age",
    "log",
    "statement",
    "batch",
    "batch_length",
];

type Row = Vec<Option<String>>;

/// A running session of someone else, with these values changed.
fn row(id: i32, changes: &[(&str, Option<&str>)]) -> Row {
    let mut values: Vec<(&str, Option<&str>)> = vec![
        ("complete", Some("1")),
        ("now", Some("2026-12-14 10:42:15")),
        ("login_name", Some("rlopez")),
        ("host_name", Some("LAP")),
        ("program_name", Some("SSMS")),
        ("database", Some("ventas")),
        ("login_time", Some("2026-12-14T10:31:02.117")),
        ("is_user", Some("1")),
        ("own", Some("0")),
        ("running", Some("1")),
        ("command", Some("UPDATE")),
        ("done", Some("0")),
        ("seconds", Some("12")),
        ("in_transaction", Some("0")),
        ("statement", Some("UPDATE t SET a = 1")),
        ("batch", Some("BEGIN TRAN; UPDATE t SET a = 1")),
        ("batch_length", Some("30")),
    ];
    values.extend_from_slice(changes);
    let value = |name: &&str| {
        let last = values.iter().rev().find(|(of, _)| of == name);
        last.and_then(|(_, value)| value.map(str::to_owned))
    };
    let mut row: Row = NAMES.iter().map(value).collect();
    row[2] = Some(id.to_string());
    row
}

fn blocked(id: i32, by: &str, wait: &str) -> Row {
    row(
        id,
        &[
            ("blocker", Some(by)),
            ("wait", Some(wait)),
            ("wait_type", Some("LCK_M_S")),
        ],
    )
}

fn activity(rows: Vec<Row>) -> Activity {
    let mut set = ResultSet::new(NAMES.iter().map(|name| (*name).to_owned()).collect());
    rows.into_iter().for_each(|row| set.push(row));
    parse_activity(&set).unwrap()
}

fn one(changes: &[(&str, Option<&str>)]) -> Session {
    activity(vec![row(71, changes)]).sessions.remove(0)
}

#[test]
fn a_session_as_the_server_tells_it() {
    let found = activity(vec![row(71, &[])]);
    assert!(found.complete);
    assert_eq!(found.read_at, "2026-12-14 10:42:15");
    let session = &found.sessions[0];
    assert_eq!((session.id, session.login.as_str()), (71, "rlopez"));
    assert_eq!((session.state, session.seconds), (State::Running, 12));
    assert_eq!(session.text(), "UPDATE t SET a = 1");
    assert!(!session.own && !session.system && !session.batch_cut);
    assert_eq!((&session.wait, &session.transaction), (&None, &None));
    assert_eq!(parse_activity(&ResultSet::default()), None);
}

#[test]
fn an_idle_one_with_its_last_batch_and_what_it_left_open() {
    let session = one(&[
        ("running", Some("0")),
        ("command", None),
        ("statement", None),
        ("batch_length", Some("999999")),
        ("in_transaction", Some("1")),
        ("since", Some("2026-12-14 10:33:48")),
        ("since_age", Some("507")),
        ("log", Some("19293798")),
    ]);
    assert_eq!(session.state, State::Idle);
    assert_eq!(session.text(), "BEGIN TRAN; UPDATE t SET a = 1");
    assert!(session.batch_cut);
    let open = session.transaction.unwrap();
    assert_eq!(open.log, Some(19_293_798));
    assert_eq!(open.since.unwrap().seconds, 507);
}

#[test]
fn an_open_transaction_is_told_without_its_details() {
    let open = one(&[("in_transaction", Some("1"))]).transaction.unwrap();
    assert_eq!((open.since, open.log), (None, None));
}

#[test]
fn a_rollback_with_its_percentage_if_the_server_gives_one() {
    let state = |command, done| one(&[("command", Some(command)), ("done", Some(done))]).state;
    assert_eq!(state("KILLED/ROLLBACK", "34"), State::RollingBack(Some(34)));
    assert_eq!(state("KILLED/ROLLBACK", "0"), State::RollingBack(None));
    assert_eq!(
        state("ROLLBACK TRANSACTION", "99"),
        State::RollingBack(Some(99))
    );
    assert_eq!(state("BACKUP DATABASE", "50"), State::Running);
}

#[test]
fn who_it_waits_for_and_when_nobody_really_blocks_it() {
    let blocker = |by| {
        let session = activity(vec![blocked(71, by, "9")]).sessions.remove(0);
        (session.state, session.wait.unwrap().blocker)
    };
    let waits = |blocker| (State::Waiting, Some(blocker));
    assert_eq!(blocker("64"), waits(Blocker::Session(64)));
    assert_eq!(blocker("-2"), waits(Blocker::Distributed));
    assert_eq!(blocker("-3"), waits(Blocker::Recovery));
    assert_eq!(blocker("-4"), waits(Blocker::Unknown));
    // Itself, by parallelism; and a latch whose owner nobody keeps.
    for nobody in ["71", "0", "-5"] {
        assert_eq!(blocker(nobody), (State::Running, None), "{nobody}");
    }
}

#[test]
fn what_it_wants_it_for() {
    let want = |kind| {
        let session = one(&[("wait_type", Some(kind)), ("wait", Some("1"))]);
        session.wait.unwrap().want()
    };
    assert_eq!(want("LCK_M_IS"), Some(Want::Read));
    assert_eq!(want("LCK_M_RS_S"), Some(Want::Read));
    assert_eq!(want("LCK_M_S_LOW_PRIORITY"), Some(Want::Read));
    assert_eq!(want("LCK_M_U"), Some(Want::Write));
    assert_eq!(want("LCK_M_SIX"), Some(Want::Write));
    assert_eq!(want("LCK_M_RX_X"), Some(Want::Write));
    assert_eq!(want("LCK_M_SCH_M"), Some(Want::Structure));
    assert_eq!(want("PAGEIOLATCH_EX"), None);
}

#[test]
fn the_resource_from_either_of_the_servers_ways_to_say_it() {
    let object = Resource::Object {
        database: 6,
        object: 245_575_913,
    };
    let rows = Resource::Rows {
        database: 6,
        hobt: 72_057_594_043_105_280,
    };
    for (text, expected) in [
        (
            "objectlock lockPartition=0 objid=245575913 subresource=FULL dbid=6 id=lock1 mode=X associatedObjectId=245575913",
            &object,
        ),
        ("OBJECT: 6:245575913:0 ", &object),
        (
            "keylock hobtid=72057594043105280 dbid=6 id=lock1 mode=X associatedObjectId=72057594043105280",
            &rows,
        ),
        ("KEY: 6:72057594043105280 (8194443284a0)", &rows),
        (
            "pagelock fileid=1 pageid=118 dbid=6 subresource=FULL id=lock1 mode=IX associatedObjectId=72057594043105280",
            &rows,
        ),
        (
            "ridlock fileid=1 pageid=118 dbid=6 id=lock1 mode=X associatedObjectId=72057594043105280",
            &rows,
        ),
    ] {
        assert_eq!(&Resource::parse(text), expected, "{text}");
    }
    for text in [
        "PAGE: 6:1:118",
        "RID: 6:1:118:0",
        "6:1:118",
        "databaselock subresource=FULL dbid=6",
        "KEY: x:y",
        "objectlock objid=1; DROP dbid=6",
    ] {
        assert_eq!(Resource::parse(text), Resource::Other(text.to_owned()));
    }
}

fn drawn(chain: &Chain) -> String {
    let lines = chain.lines.iter().map(|line| {
        let last = if line.last { "!" } else { "" };
        format!(
            "{}{}:{}{last}",
            ">".repeat(line.level),
            line.session,
            line.blocks
        )
    });
    lines.collect::<Vec<_>>().join(" ")
}

#[test]
fn chains_start_at_their_head_and_the_worst_comes_first() {
    let found = activity(vec![
        row(50, &[]),
        row(64, &[]),
        blocked(76, "64", "74"),
        row(71, &[]),
        blocked(80, "71", "10"),
        blocked(81, "71", "400"),
        blocked(82, "81", "300"),
        blocked(83, "81", "350"),
    ]);
    let chains = found.chains();
    let heads: Vec<_> = chains.iter().map(|chain| chain.head).collect();
    assert_eq!(heads, [Blocker::Session(71), Blocker::Session(64)]);
    assert!(chains.iter().all(|chain| chain.present && !chain.cycle));
    assert_eq!(drawn(&chains[0]), ">81:2 >>83:0 >>82:0! >80:0!");
    assert_eq!(drawn(&chains[1]), ">76:0!");
    assert_eq!((found.waiting(), found.longest_wait()), (5, Some(400)));
}

#[test]
fn blockers_that_arent_sessions_of_the_list() {
    let found = activity(vec![
        blocked(50, "-2", "1"),
        blocked(51, "99", "2"),
        blocked(52, "-2", "3"),
    ]);
    let chains = found.chains();
    assert_eq!(chains[0].head, Blocker::Distributed);
    assert_eq!(drawn(&chains[0]), ">52:0 >50:0!");
    assert_eq!(chains[1].head, Blocker::Session(99));
    assert!(chains.iter().all(|chain| !chain.present));
}

#[test]
fn a_cycle_ends_and_keeps_who_waits_behind_it() {
    let found = activity(vec![
        blocked(50, "51", "5"),
        blocked(51, "52", "9"),
        blocked(52, "50", "7"),
        blocked(53, "50", "1"),
        blocked(54, "53", "1"),
    ]);
    let chains = found.chains();
    assert_eq!(chains.len(), 1);
    assert!(chains[0].cycle && chains[0].present);
    // The one that has waited the longest.
    assert_eq!(chains[0].head, Blocker::Session(51));
    assert_eq!(drawn(&chains[0]), ">50:3! >>52:0 >>53:1! >>>54:0!");
}

#[test]
fn nobody_waits() {
    let found = activity(vec![row(50, &[]), blocked(51, "51", "3")]);
    assert_eq!(found.chains(), []);
    assert_eq!((found.waiting(), found.longest_wait()), (0, None));
    assert_eq!(found.resources(), []);
}

#[test]
fn a_long_chain_doesnt_exhaust_the_stack() {
    let rows = (2..20_000).map(|id| blocked(id, &(id - 1).to_string(), "1"));
    let chains = activity(rows.collect()).chains();
    assert_eq!(chains[0].lines.len(), 19_998);
    assert_eq!(chains[0].lines[0].blocks, 19_997);
}

#[test]
fn the_names_of_what_the_chains_wait_for() {
    let wait = |id, resource| {
        let kind = ("wait_type", Some("LCK_M_S"));
        let changes = [kind, ("blocker", Some("50")), ("resource", Some(resource))];
        row(id, &changes)
    };
    let found = activity(vec![
        wait(51, "OBJECT: 6:77:0"),
        wait(52, "KEY: 6:720 (ab)"),
        wait(53, "KEY: 6:720 (cd)"),
        wait(54, "OBJECT: 9:5:0"),
        wait(55, "PAGE: 6:1:118"),
    ]);
    let wanted = found.resources();
    assert_eq!(wanted.len(), 4);
    let query = objects_query(&wanted).unwrap();
    assert_eq!(query.matches("BEGIN TRY").count(), 2);
    assert!(query.contains("p.hobt_id IN (720)"), "{query}");
    assert!(query.contains("o.object_id IN (77)"), "{query}");
    assert!(query.contains("o.object_id IN (5)"), "{query}");
    assert_eq!(objects_query(&wanted[3..]), None);

    let names = [
        "database_id",
        "hobt_id",
        "object_id",
        "schema",
        "name",
        "index",
    ];
    let mut set = ResultSet::new(names.map(str::to_owned).to_vec());
    let values = |row: [Option<&str>; 6]| row.map(|value| value.map(str::to_owned)).to_vec();
    set.push(values([
        Some("6"),
        None,
        Some("77"),
        Some("dbo"),
        Some("Facturas"),
        None,
    ]));
    set.push(values([
        Some("6"),
        Some("720"),
        Some("78"),
        Some("dbo"),
        Some("Pagos"),
        Some("IX_Fecha"),
    ]));
    let objects = parse_objects(&set);
    assert_eq!(objects[&wanted[0]].name, "Facturas");
    assert_eq!(objects[&wanted[2]].index.as_deref(), Some("IX_Fecha"));
    assert!(!objects.contains_key(&wanted[1]));
}

#[test]
fn what_a_session_holds() {
    let mut set = ResultSet::new(vec!["database_id".into(), "object_id".into()]);
    set.push(vec![Some("6".into()), Some("77".into())]);
    assert_eq!(
        parse_held(&set),
        [Resource::Object {
            database: 6,
            object: 77
        }]
    );
    assert!(held_query(71).contains("request_session_id = 71"));
}

#[test]
fn cutting_checks_that_the_number_is_still_the_same_session() {
    assert_eq!(
        one(&[("login_name", Some("x\nDROP DATABASE ventas"))]).kill_script(),
        Ok(
            "-- Closes the connection of session 71 and undoes what it had not committed.
-- Only if it is still the same session: the server reuses the numbers.
IF EXISTS (SELECT 1 FROM sys.dm_exec_sessions
    WHERE session_id = 71
        AND login_time = '2026-12-14T10:31:02.117'
        AND is_user_process = 1
        AND session_id <> @@SPID)
    KILL 71;
ELSE
    SELECT 0 AS cut;"
                .to_owned()
        )
    );
}

#[test]
fn what_cant_be_cut() {
    let refused = |changes: &[(&str, Option<&str>)]| one(changes).kill_script().unwrap_err();
    assert_eq!(refused(&[("own", Some("1"))]), Refused::OfThisApp);
    assert_eq!(refused(&[("is_user", Some("0"))]), Refused::OfTheServer);
    for time in [
        None,
        Some(""),
        Some("2026-12-14"),
        Some("2026-12-14T10:31:02' OR 1=1--"),
        Some("2026-12-14T10:31:02.11x"),
    ] {
        assert_eq!(refused(&[("login_time", time)]), Refused::Unknown);
    }
    // The server leaves out the thousandths when there are none.
    assert!(
        one(&[("login_time", Some("2026-12-14T10:31:02"))])
            .kill_script()
            .is_ok()
    );
    let mut nobody = one(&[]);
    nobody.id = -2;
    assert_eq!(nobody.kill_script(), Err(Refused::Unknown));
    assert_eq!(nobody.cut_query(), Err(Refused::Unknown));
}

#[test]
fn how_a_cut_ended() {
    let outcome = |row: [Option<&str>; 4]| {
        let names = ["complete", "session_id", "command", "done"];
        let mut set = ResultSet::new(names.map(str::to_owned).to_vec());
        set.push(row.map(|value| value.map(str::to_owned)).to_vec());
        parse_cut(&set)
    };
    let (yes, id) = (Some("1"), Some("71"));
    assert_eq!(outcome([yes, None, None, None]), Cut::Gone);
    assert_eq!(
        outcome([yes, id, Some("KILLED/ROLLBACK"), Some("34")]),
        Cut::RollingBack(Some(34))
    );
    assert_eq!(
        outcome([yes, id, Some("KILLED/ROLLBACK"), Some("0")]),
        Cut::RollingBack(None)
    );
    assert_eq!(outcome([yes, id, None, None]), Cut::StillThere);
    assert_eq!(
        outcome([yes, id, Some("UPDATE"), Some("0")]),
        Cut::StillThere
    );
    // Who can't see other sessions can't tell that one left.
    assert_eq!(outcome([Some("0"), None, None, None]), Cut::Unknown);
    assert_eq!(parse_cut(&ResultSet::default()), Cut::Unknown);
    let query = one(&[]).cut_query().unwrap();
    assert!(query.contains("s.session_id = 71"), "{query}");
    assert!(query.contains("s.login_time = '2026-12-14T10:31:02.117'"));
}

#[test]
fn without_permission_it_says_so_and_how_to_get_it() {
    let found = activity(vec![row(
        59,
        &[
            ("complete", Some("0")),
            ("own", Some("1")),
            ("login_name", Some("rep]")),
        ],
    )]);
    assert!(!found.complete);
    assert_eq!(
        found.grant_script().unwrap(),
        "USE [master];\nGRANT VIEW SERVER STATE TO [rep]]];"
    );
}

#[test]
fn both_answers_have_every_column() {
    for query in [everyone(), only_own()] {
        for name in NAMES {
            let as_name = format!(" AS {name}");
            let quoted = format!(" AS [{name}]");
            let as_it_is = [
                format!("s.{name},"),
                format!("r.{name},"),
                format!("w.{name},"),
            ];
            assert!(
                query.contains(&as_name)
                    || query.contains(&quoted)
                    || as_it_is.iter().any(|name| query.contains(name)),
                "{name}: {query}"
            );
        }
    }
    assert!(activity_query().contains(&literal(&everyone())));
}
