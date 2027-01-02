use super::*;
use crate::sql::anonymize::script::{MARK, Trouble};

const RUN: &str = "6f9619ff-8b86-d011-b42d-00c04fc964ff";
const SUFFIX: &str = "7f3a91c2";
const COPY: &str = "ventas_datos_reales_7f3a91c2";
const PHOTO: &str = "ventas_foto_real_7f3a91c2";
const NEW: &str = "ventas_anonima";
const SECRET: &str = "OSDYMARCA";

fn set(columns: &[&str], rows: &[&[&str]]) -> ResultSet {
    let mut set = ResultSet::new(columns.iter().map(|name| name.to_string()).collect());
    for row in rows {
        let row = row.iter();
        set.push(
            row.map(|value| (*value != "NULL").then(|| value.to_string()))
                .collect(),
        );
    }
    set
}

fn rows(rows: &[&[&str]]) -> ResultSet {
    set(&[], rows)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Database {
    id: u32,
    created: String,
    mark: Option<String>,
    state: &'static str,
    of: Option<u32>,
}

/// A server with what these batches do to its databases, and nothing else: the
/// rest has its answers written.
#[derive(Debug, Clone)]
struct Server {
    databases: BTreeMap<String, Database>,
    next: u32,
    /// By what a batch is for: another answer, or an error.
    says: BTreeMap<&'static str, Result<ResultSet, u32>>,
    ran: Vec<String>,
    purposes: BTreeSet<&'static str>,
    record: Option<Record>,
    renamed: bool,
    /// Whether the login may see all the databases; without it, none.
    sees: bool,
    /// Whether it may enter them, and so read their marks.
    enters: bool,
    /// How many the app was asked for.
    steps: usize,
}

impl Server {
    fn new() -> Self {
        let mut server = Self {
            databases: BTreeMap::new(),
            next: 5,
            says: BTreeMap::new(),
            ran: Vec::new(),
            purposes: BTreeSet::new(),
            record: None,
            renamed: false,
            sees: true,
            enters: true,
            steps: 0,
        };
        server.add("ventas", None, None);
        server.add("otra", Some("another run's".into()), None);
        server
    }

    fn add(&mut self, name: &str, mark: Option<String>, of: Option<u32>) -> Database {
        let made = Database {
            id: self.next,
            created: format!("2027-01-01T10:20:{}", self.next),
            mark,
            state: "ONLINE",
            of,
        };
        self.next += 1;
        self.databases.insert(name.into(), made.clone());
        made
    }

    fn of(&self, name: &str) -> Option<&Database> {
        self.databases.get(name)
    }

    /// As `ALTER DATABASE … MODIFY NAME`, which also changes its date.
    fn rename(&mut self, from: &str, to: &str) {
        let mut moved = self.databases.remove(from).unwrap();
        moved.created = format!("2027-01-02T00:00:{}", moved.id);
        self.databases.insert(to.into(), moved);
    }

    /// What there is with the names, the numbers or the mark that are asked.
    fn look(&self, sql: &str) -> ResultSet {
        let ids = sql.split("d.database_id IN (").nth(1).unwrap_or_default();
        let ids: Vec<_> = ids.split(')').next().unwrap().split(", ").collect();
        let mut set = ResultSet::default();
        for (name, there) in self.databases.iter().filter(|_| self.sees) {
            let named = (0..3).find(|at| sql.contains(&format!("d.name = N'{name}' THEN {at}")));
            let (id, read) = (there.id.to_string(), there.state == "ONLINE" && self.enters);
            let mark = there.mark.clone().filter(|_| read);
            let ours = mark
                .as_ref()
                .is_some_and(|mark| sql.contains(&format!("m.run = N'{mark}'")));
            if named.is_some() || ids.contains(&&*id) || ours {
                let flag = |is: bool| Some(u8::from(is).to_string());
                set.push(vec![
                    Some(name.clone()),
                    Some(id),
                    Some(there.created.clone()),
                    named.map(|at| at.to_string()),
                    mark,
                    flag(read),
                    there.of.map(|of| of.to_string()),
                    Some("8388608".into()),
                    Some(
                        match there.state {
                            "ONLINE" => "0",
                            "RESTORING" => "1",
                            "RECOVERY_PENDING" => "3",
                            "OFFLINE" => "6",
                            state => panic!("{state}"),
                        }
                        .into(),
                    ),
                ]);
            }
        }
        set
    }

    /// The name after `words`, in its brackets.
    fn named<'a>(sql: &'a str, words: &str) -> Option<&'a str> {
        let rest = &sql[sql.find(words)? + words.len()..];
        rest.strip_prefix('[')?.split(']').next()
    }

    fn run(&mut self, batch: &Batch) -> Result<ResultSet, u32> {
        let sql = &batch.sql;
        self.ran.push(sql.clone());
        self.purposes.insert(batch.purpose);
        assert!(!sql.contains("REPLACE,") && !sql.contains("WITH REPLACE"));
        let exists = batch.database == MASTER || self.of(&batch.database).is_some();
        assert!(exists, "{} isn't there for {batch:?}", batch.database);
        if let Some(said) = self.says.get(batch.purpose) {
            return said.clone();
        }
        // A batch that proves which database it is, and the one that is there.
        if sql.starts_with("DECLARE @found") && sql.contains("nothing was done") {
            let name = Self::named(sql, "EXEC ").unwrap();
            let proved = self.of(name).is_some_and(|there| {
                sql.contains(&format!("database_id = {}\n", there.id))
                    && sql.contains(&format!("= N'{}')", there.created))
                    && there
                        .mark
                        .as_ref()
                        .is_some_and(|mark| sql.contains(&format!("<> N'{mark}'")))
            });
            if !proved {
                return Err(REFUSED);
            }
        }
        if sql.contains("IF NOT EXISTS (SELECT 1 FROM sys.databases WHERE name") {
            let name = Self::named(sql, "\nDROP DATABASE ").or(Self::named(sql, "DROP DATABASE "));
            let there = self.of(name.unwrap()).ok_or(REFUSED)?;
            let of = there.of.is_none_or(|of| {
                !sql.contains("source_database_id =")
                    || sql.contains(&format!("source_database_id = {of}"))
            });
            if !of
                || !sql.contains(&format!("database_id = {}\n", there.id))
                || !sql.contains(&there.created)
            {
                return Err(REFUSED);
            }
        }
        for words in ["RESTORE DATABASE ", "CREATE DATABASE "] {
            let Some(name) = Self::named(sql, words).map(str::to_owned) else {
                continue;
            };
            if self.of(&name).is_some() {
                return Err(REFUSED);
            }
            if sql.contains("AS SNAPSHOT OF") {
                let of = self
                    .of(Self::named(sql, "AS SNAPSHOT OF ").unwrap())
                    .unwrap()
                    .id;
                let made = self.add(&name, None, Some(of));
                return Ok(rows(&[&[
                    &made.id.to_string(),
                    &made.created,
                    &of.to_string(),
                ]]));
            }
            assert!(sql.contains(MARK) && sql.contains("RESTRICTED_USER"));
            let made = self.add(&name, Some(RUN.into()), None);
            return Ok(rows(&[&[&made.id.to_string(), &made.created, RUN]]));
        }
        if let Some(name) = Self::named(sql, "DROP DATABASE ") {
            self.databases.remove(name);
            return Ok(rows(&[&["0"]]));
        }
        if let Some(name) =
            Self::named(sql, "EXEC ").filter(|_| batch.purpose == "Without its mark")
        {
            self.databases.get_mut(name).unwrap().mark = None;
        }
        Ok(self.answer(batch))
    }

    fn answer(&self, batch: &Batch) -> ResultSet {
        let sql = &batch.sql;
        if let Answer::Counts(asked) = &batch.answer {
            return rows(&[&vec!["0"; asked.len()]]);
        }
        match batch.purpose {
            "What the server is and allows" => {
                let taken = if sql.contains("DB_ID(N'otra')") {
                    "1"
                } else {
                    "0"
                };
                rows(&[&[
                    "SRV",
                    "ana",
                    "1",
                    "957",
                    "160",
                    "3",
                    "16.0.1000.6",
                    r"D:\data\",
                    r"D:\log\",
                    taken,
                    "2027",
                ]])
            }
            "What is left on the server" if batch.place.is_empty() => {
                let name = if self.renamed { "OTHER" } else { "SRV" };
                rows(&[&[name, if self.sees { "1" } else { "0" }]])
            }
            "What is left on the server" => self.look(sql),
            "What the file is" => set(&["MediaName", "FamilyCount"], &[&["NULL", "1"]]),
            "The backups of the file" => set(
                BACKUP,
                &[&["1", "ventas", "1", "2026-12-31", "957", "0", "NULL"]],
            ),
            "The files of the backup" => set(
                &[
                    "LogicalName",
                    "PhysicalName",
                    "Type",
                    "Size",
                    "TDEThumbprint",
                ],
                &[
                    &["datos", r"E:\v.mdf", "D", "1000", "NULL"],
                    &["log", r"E:\v.ldf", "L", "500", "NULL"],
                ],
            ),
            "What the source is" | "What the copy is" => {
                rows(&[&["Modern_Spanish_CI_AS", "150", "1", "0", "0", "1"]])
            }
            "The files of the source" => rows(&[&["datos", r"E:\v.mdf"]]),
            "The room on the disks" | "The room on the disk" => {
                rows(&[&[r"D:\", "90000000000", "100000000000"]])
            }
            "The room it needs" if sql.contains("volume") => {
                rows(&[&[r"D:\", "90000000000", "100000000000"]])
            }
            "The room it needs" => rows(&[&["4096"]]),
            "The structure" => structure(sql),
            "The columns" => rows(&[
                &[
                    "dbo", "clientes", "Id", "int", "4", "10", "0", "0", "0", "0", "40",
                ],
                &[
                    "dbo", "clientes", "Nombre", "nvarchar", "240", "0", "0", "0", "0", "0", "40",
                ],
                &[
                    "dbo", "clientes", "Ciudad", "nvarchar", "60", "0", "0", "1", "0", "0", "40",
                ],
                &[
                    "dbo", "clientes", "Nota", "nvarchar", "60", "0", "0", "1", "0", "0", "40",
                ],
            ]),
            "Some rows" => {
                let name = format!("Karla {SECRET} Banegas");
                let row: &[&str] = &["1", &name, "Tela", "NULL"];
                rows(&vec![row; if sql.contains("TABLESAMPLE") { 3 } else { 40 }])
            }
            "The columns without values" => rows(&[&["1"]]),
            _ => ResultSet::default(),
        }
    }
}

const BACKUP: &[&str] = &[
    "Position",
    "DatabaseName",
    "BackupType",
    "BackupFinishDate",
    "DatabaseVersion",
    "IsDamaged",
    "EncryptorThumbprint",
];

fn structure(sql: &str) -> ResultSet {
    let column = |name: &'static str, kind, length, null| {
        vec![
            "column", name, "sys", kind, "0", length, "0", "0", null, "NULL", "NULL", "0", "NULL",
            "0", "0", "NULL", "NULL", "NULL", "0",
        ]
    };
    if sql.contains("N'Tables'") {
        rows(&[
            &["Tables", "dbo", "clientes"],
            &["Procedures", "dbo", "p_dos"],
            &["Procedures", "dbo", "p_uno"],
        ])
    } else if sql.contains("name = N'clientes'") {
        let all = [
            column("Id", "int", "4", "0"),
            column("Nombre", "nvarchar", "240", "0"),
            column("Ciudad", "nvarchar", "60", "1"),
            column("Nota", "nvarchar", "60", "1"),
        ];
        rows(&all.iter().map(Vec::as_slice).collect::<Vec<_>>())
    } else if sql.contains("name = N'p_uno'") {
        rows(&[&[
            "CREATE PROC dbo.p_uno AS SELECT Id FROM dbo.clientes",
            "1",
            "1",
        ]])
    } else if sql.contains("name = N'p_dos'") {
        rows(&[&["CREATE PROC dbo.p_dos AS EXEC (N'SELECT 1')", "1", "1"]])
    } else {
        ResultSet::default()
    }
}

/// What a person says of what is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    Clean,
    Retry,
    Leave,
}

struct Cutting {
    at: usize,
    cut: Cut,
    /// The server had already done it when it was cut.
    happened: bool,
}

const TOOK: Duration = Duration::from_secs(1);

fn start(live: bool) -> Run {
    let from = if live {
        From::Live("ventas".into())
    } else {
        From::Backup(r"C:\ventas.bak".into())
    };
    Run::new(from, NEW, RUN, SUFFIX).unwrap()
}

/// Goes on through all the waits until `until` says so.
fn drive(
    run: &mut Run,
    server: &mut Server,
    mut cutting: Vec<Cutting>,
    says: Says,
    until: impl Fn(&Step) -> bool,
) -> Step {
    let mut at = 0;
    for _ in 0..3_000 {
        let step = run.step();
        if until(&step) || matches!(step, Step::End(_)) {
            return step;
        }
        // Nothing is made before something on this computer says it.
        let ours = [COPY, PHOTO, NEW]
            .iter()
            .any(|name| server.of(name).is_some());
        let finished = server.of(NEW).is_some_and(|new| new.mark.is_none());
        assert!(!ours || server.record.is_some() || finished, "{step:?}");
        at += 1;
        server.steps = at;
        if let Some(now) = cutting.pop_if(|now| now.at == at) {
            if now.happened {
                match &step {
                    Step::Run(batch) => _ = server.run(batch),
                    Step::Save(record) => server.record = Some(record.clone()),
                    _ => {}
                }
            }
            run.fail(now.cut);
            continue;
        }
        match step {
            Step::Run(batch) => match server.run(&batch) {
                Ok(rows) => run.answer(&rows, TOOK),
                Err(number) => run.fail(Cut::Error(number)),
            },
            Step::Save(record) => {
                server.record = Some(record);
                run.done();
            }
            Step::Forget(name) => {
                assert_eq!(name, RUN);
                server.record = None;
                run.done();
            }
            Step::Connect => run.done(),
            Step::Wait(Wait::Left(left)) => match says {
                Says::Retry if left.retry => run.retry(),
                Says::Leave => run.leave(),
                _ if left.remains.iter().any(|one| one.is == Is::Ours) => run.clean(),
                _ => match left.remains.iter().find(|one| one.is == Is::Unproved) {
                    Some(one) => assert!(run.drop_named(&one.name.clone())),
                    None => run.leave(),
                },
            },
            Step::Wait(Wait::Backup(all)) => run.choose(all[0].position),
            Step::Wait(Wait::Decide(_)) => {
                decide(run);
                run.go_on().unwrap();
            }
            Step::Wait(Wait::Review(review)) => run.begin(&all(&review)).unwrap(),
            Step::Wait(_) => run.go_on().unwrap(),
            Step::End(_) => unreachable!(),
        }
    }
    panic!("it never ends: {:?}", run.step());
}

/// What a person marks when they read it all.
fn all(review: &Review) -> Vec<Problem> {
    review.found.iter().map(|(one, _)| one.clone()).collect()
}

fn decide(run: &mut Run) {
    let id = |column| ColumnId { table: 0, column };
    run.decide(&[id(0), id(2), id(3)], Some(&Decision::Rule(Rule::Keep)));
    run.decide(&[id(1)], Some(&Decision::Rule(Rule::Name)));
}

fn whole(live: bool) -> (Run, Server, Step) {
    let (mut run, mut server) = (start(live), Server::new());
    let end = drive(&mut run, &mut server, Vec::new(), Says::Clean, |_| false);
    (run, server, end)
}

#[test]
fn a_whole_run_leaves_only_the_new_database_and_tells_all() {
    for live in [false, true] {
        let (_, server, end) = whole(live);
        let Step::End(End::Done(report)) = end else {
            panic!("{end:?}");
        };
        let left: Vec<_> = server.databases.keys().map(String::as_str).collect();
        assert_eq!(left, ["otra", "ventas", NEW]);
        assert_eq!(server.of(NEW).unwrap().mark, None);
        assert_eq!(server.record, None);
        assert_eq!(report.new, NEW);
        assert_eq!(report.backup.is_some(), !live);
        let columns = report
            .columns
            .iter()
            .map(|one| (&*one.place, one.rule, one.by));
        assert_eq!(
            columns.collect::<Vec<_>>(),
            [
                ("[dbo].[clientes].[Id]", Rule::Keep, By::Proposal),
                ("[dbo].[clientes].[Nombre]", Rule::Name, By::Proposal),
                ("[dbo].[clientes].[Ciudad]", Rule::Keep, By::Proposal),
                ("[dbo].[clientes].[Nota]", Rule::Keep, By::Proposal),
            ]
        );
        assert!(
            report
                .not_copied
                .iter()
                .any(|left| left.name == "[dbo].[p_dos]")
        );
        assert_eq!(report.coverage.columns, 3);
        let phases: Vec<_> = report.times.iter().map(|(phase, _)| *phase).collect();
        use Phase::*;
        assert_eq!(
            phases,
            [
                Ask, Restore, Read, Lists, Search, Create, Tables, Fill, Rest, Check, Drop, Open
            ]
        );
        // The real data goes before the new one is opened.
        let at = |text: &str| {
            server
                .ran
                .iter()
                .position(|sql| sql.contains(text))
                .unwrap()
        };
        assert!(at(&format!("DROP DATABASE [{COPY}]")) < at(&format!("[{NEW}] SET MULTI_USER")));
        assert!(
            !live
                || at(&format!("DROP DATABASE [{PHOTO}]")) < at(&format!("[{NEW}] SET MULTI_USER"))
        );
    }
}

#[test]
fn each_cut_at_each_step_leaves_what_it_says_and_is_cleaned_by_proof() {
    for live in [false, true] {
        let (_, clean, _) = whole(live);
        let others = |server: &Server| [server.of("ventas").cloned(), server.of("otra").cloned()];
        let before = others(&clean);
        let steps = clean.steps;
        let (mut retried, mut forgotten) = (0, 0);
        for cut in [Cut::Error(823), Cut::Stopped, Cut::Lost, Cut::Local] {
            for happened in [false, true] {
                // An error is what the server didn't do.
                if happened && matches!(cut, Cut::Error(_)) {
                    continue;
                }
                for says in [Says::Clean, Says::Retry, Says::Leave] {
                    for at in 1..=steps {
                        let (mut run, mut server) = (start(live), Server::new());
                        let cutting = Cutting { at, cut, happened };
                        let end = drive(&mut run, &mut server, vec![cutting], says, |_| false);
                        let what =
                            format!("{cut:?} at {at}, happened: {happened}, {says:?}: {end:?}");
                        assert_eq!(others(&server), before, "{what}");
                        let left = [COPY, PHOTO, NEW].map(|name| server.of(name).is_some());
                        let open = server.of(NEW).is_some_and(|new| new.mark.is_none());
                        match &end {
                            Step::End(End::Done(_)) => {
                                assert_eq!((left, open), ([false, false, true], true), "{what}");
                                // Only when taking it out is what failed.
                                forgotten += usize::from(server.record.is_some());
                                retried += usize::from(says == Says::Retry);
                            }
                            Step::End(End::Stopped(told)) => {
                                let there = left[0] || left[1] || left[2] && !open;
                                assert_eq!(server.record.is_some(), there, "{what}");
                                assert!(says == Says::Leave || !there, "{what}");
                                assert!(told.why.is_some(), "{what}");
                            }
                            _ => panic!("{what}"),
                        }
                        // Another day, from the record alone.
                        if let Some(record) = server.record.clone() {
                            later(record, &mut server);
                            assert_eq!(server.databases.len(), 2 + usize::from(open), "{what}");
                            assert_eq!(server.record, None, "{what}");
                            assert_eq!(others(&server), before, "{what}");
                        }
                    }
                }
            }
        }
        assert!(retried > 100, "{retried}");
        // One for each way the last step can be cut.
        assert_eq!(forgotten, 7 * 3);
    }
}

#[test]
fn a_cleaning_that_is_cut_too_is_finished_another_day() {
    for live in [false, true] {
        let steps = whole(live).1.steps;
        for at in (1..steps).step_by(9) {
            for more in 1..12 {
                for cut in [Cut::Error(823), Cut::Stopped, Cut::Lost, Cut::Local] {
                    let (mut run, mut server) = (start(live), Server::new());
                    let cuts = [(at + more, cut), (at, Cut::Lost)];
                    let cuts = cuts.map(|(at, cut)| Cutting {
                        at,
                        cut,
                        happened: cut == Cut::Lost,
                    });
                    drive(&mut run, &mut server, cuts.into(), Says::Clean, |_| false);
                    if let Some(record) = server.record.clone() {
                        later(record, &mut server);
                    }
                    let left: Vec<_> = server.databases.keys().collect();
                    assert!(
                        left == ["otra", "ventas"]
                            || server.of(NEW).is_some_and(|new| new.mark.is_none()),
                        "{cut:?} {more} after {at}: {left:?}"
                    );
                }
            }
        }
    }
}

/// What an app does with a record of another day: through JSON, as its file.
fn later(record: Record, server: &mut Server) {
    let text = serde_json::to_string(&record).unwrap();
    let mut cleanup = Cleanup::new(serde_json::from_str(&text).unwrap());
    for _ in 0..40 {
        match cleanup.step() {
            Step::Run(batch) => match server.run(&batch) {
                Ok(rows) => cleanup.answer(&rows),
                Err(number) => cleanup.fail(Cut::Error(number)),
            },
            Step::Save(record) => {
                server.record = Some(record);
                cleanup.done();
            }
            Step::Forget(_) => {
                server.record = None;
                cleanup.done();
            }
            Step::Wait(Wait::Left(left)) => {
                if left.remains.iter().any(|one| one.is == Is::Ours) {
                    cleanup.clean();
                } else {
                    let name = left.remains[0].name.clone();
                    assert!(!cleanup.drop_named("something else"));
                    assert!(cleanup.drop_named(&name));
                }
            }
            Step::End(_) => return,
            step => panic!("{step:?}"),
        }
    }
    panic!("it never ends");
}

#[test]
fn what_has_no_proof_is_dropped_only_by_who_writes_its_name() {
    // Cut while it was being restored: it is there, without its mark.
    let (mut run, mut server) = (start(false), Server::new());
    let restoring =
        |step: &Step| matches!(step, Step::Run(batch) if batch.sql.contains("RESTORE DATABASE"));
    drive(&mut run, &mut server, Vec::new(), Says::Clean, restoring);
    server.add(COPY, None, None);
    server.databases.get_mut(COPY).unwrap().state = "RESTORING";
    run.fail(Cut::Stopped);
    let waits = |step: &Step| matches!(step, Step::Wait(Wait::Left(_)));
    let Step::Wait(Wait::Left(left)) = drive(&mut run, &mut server, Vec::new(), Says::Clean, waits)
    else {
        panic!()
    };
    assert_eq!((left.remains.len(), left.remains[0].is), (1, Is::Unproved));
    assert_eq!((left.why, left.retry), (Some(Why::Stopped), false));
    // By itself it doesn't go.
    run.clean();
    assert!(waits(&run.step()));
    assert!(!run.drop_named("ventas") && !run.drop_named(""));
    assert!(server.of(COPY).is_some());
    assert!(run.drop_named(COPY));
    let end = drive(&mut run, &mut server, Vec::new(), Says::Leave, |_| false);
    assert!(matches!(end, Step::End(End::Stopped(left)) if left.remains.is_empty()));
    assert_eq!((server.of(COPY), &server.record), (None, &None));
}

#[test]
fn one_online_whose_mark_cannot_be_read_is_not_offered() {
    // Its answer was lost: nobody knows which one was made.
    let restoring = |state| {
        let mut server = dead_at(Phase::Restore);
        assert_eq!(server.record.as_ref().unwrap().copy.made, None);
        server.add(COPY, None, None);
        server.databases.get_mut(COPY).unwrap().state = state;
        server.enters = false;
        server
    };
    stays(&mut restoring("ONLINE"), &[(COPY, Is::Unknown)]);
    // Half restored it can't be read by anyone: writing its name is the way out.
    let mut server = restoring("RESTORING");
    let (mut cleanup, left) = found(&mut server);
    assert_eq!(what_is(&left), [(COPY, Is::Unproved)]);
    assert!(cleanup.drop_named(COPY));
}

#[test]
fn a_database_that_took_the_name_is_never_dropped() {
    for live in [false, true] {
        let (mut run, mut server) = (start(live), Server::new());
        let creating =
            |step: &Step| matches!(step, Step::Run(batch) if batch.phase == Phase::Create);
        drive(&mut run, &mut server, Vec::new(), Says::Clean, creating);
        let theirs = server.add(NEW, Some("another run's".into()), None);
        let waits = |step: &Step| matches!(step, Step::Wait(Wait::Left(_)));
        let Step::Wait(Wait::Left(left)) =
            drive(&mut run, &mut server, Vec::new(), Says::Clean, waits)
        else {
            panic!()
        };
        let new = left
            .remains
            .iter()
            .find(|one| one.what == What::New)
            .unwrap();
        assert_eq!(
            (new.is, left.retry, left.opens),
            (Is::Foreign, false, false)
        );
        assert!(!run.drop_named(NEW));
        drive(&mut run, &mut server, Vec::new(), Says::Clean, |_| false);
        assert_eq!(server.of(NEW), Some(&theirs));
        assert_eq!((server.of(COPY), server.of(PHOTO)), (None, None));
        assert_eq!(server.record, None);
    }
}

#[test]
fn a_record_is_only_for_its_server_and_stays_if_it_cannot_be_seen() {
    let (mut run, mut server) = (start(false), Server::new());
    let deciding = |step: &Step| matches!(step, Step::Wait(Wait::Decide(_)));
    drive(&mut run, &mut server, Vec::new(), Says::Clean, deciding);
    assert!(run.leaves_something());
    let record = server.record.clone().unwrap();
    // Another server with the same connection's name.
    server.renamed = true;
    let mut cleanup = Cleanup::new(record.clone());
    let Step::Run(who) = cleanup.step() else {
        panic!()
    };
    cleanup.answer(&server.run(&who).unwrap());
    assert_eq!(cleanup.step(), Step::End(End::OtherServer));
}

/// A run cut at `phase`, as an app that dies leaves it.
fn dead_at(phase: Phase) -> Server {
    let (mut run, mut server) = (start(false), Server::new());
    let at = |step: &Step| matches!(step, Step::Run(batch) if batch.phase == phase);
    drive(&mut run, &mut server, Vec::new(), Says::Clean, at);
    server
}

/// What the next connection finds from the record alone.
fn found(server: &mut Server) -> (Cleanup, Left) {
    let mut cleanup = Cleanup::new(server.record.clone().unwrap());
    for _ in 0..10 {
        match cleanup.step() {
            Step::Run(batch) => cleanup.answer(&server.run(&batch).unwrap()),
            Step::Forget(_) => {
                server.record = None;
                cleanup.done();
            }
            Step::Wait(Wait::Left(left)) | Step::End(End::Stopped(left)) => return (cleanup, left),
            Step::Save(_) => cleanup.done(),
            step => panic!("{step:?}"),
        }
    }
    panic!("it never waits");
}

fn what_is(left: &Left) -> Vec<(&str, Is)> {
    let remains = left.remains.iter();
    remains.map(|one| (&*one.name, one.is)).collect()
}

/// Nothing that is there can be dropped, and its record stays.
fn stays(server: &mut Server, expected: &[(&str, Is)]) {
    let before = server.databases.clone();
    let (mut cleanup, left) = found(server);
    assert_eq!(what_is(&left), expected);
    assert!(!left.opens && !cleanup.open());
    cleanup.clean();
    for name in [COPY, NEW, expected[0].0] {
        assert!(!cleanup.drop_named(name), "{name}");
    }
    assert!(matches!(cleanup.step(), Step::Wait(_)));
    cleanup.leave();
    assert!(matches!(cleanup.step(), Step::End(End::Stopped(_))));
    assert!(server.record.is_some());
    assert_eq!(server.databases, before);
}

#[test]
fn a_renamed_temporary_is_found_and_offered() {
    let mut server = dead_at(Phase::Read);
    server.rename(COPY, "prestada");
    let (mut cleanup, left) = found(&mut server);
    assert_eq!(what_is(&left), [("prestada", Is::Ours)]);
    assert!(server.record.is_some());
    cleanup.clean();
    let Step::Run(batch) = cleanup.step() else {
        panic!()
    };
    cleanup.answer(&server.run(&batch).unwrap());
    assert_eq!((server.of("prestada"), server.databases.len()), (None, 2));
    assert!(matches!(cleanup.step(), Step::Forget(_)));

    // The run itself doesn't go on with it: its script has the other name.
    let (mut run, mut server) = (start(false), Server::new());
    let deciding = |step: &Step| matches!(step, Step::Wait(Wait::Decide(_)));
    drive(&mut run, &mut server, Vec::new(), Says::Clean, deciding);
    server.rename(COPY, "prestada");
    run.fail(Cut::Stopped);
    let waits = |step: &Step| matches!(step, Step::Wait(Wait::Left(_)));
    let Step::Wait(Wait::Left(left)) = drive(&mut run, &mut server, Vec::new(), Says::Clean, waits)
    else {
        panic!()
    };
    assert_eq!(
        (what_is(&left), left.retry),
        (vec![("prestada", Is::Ours)], false)
    );
}

#[test]
fn what_cannot_be_seen_or_read_cannot_be_known_and_keeps_its_record() {
    // A login that doesn't see the others' databases, its own or not.
    let mut server = dead_at(Phase::Read);
    server.sees = false;
    stays(&mut server, &[(COPY, Is::Unknown)]);
    // One that isn't online, with its name or another.
    for state in ["OFFLINE", "RECOVERY_PENDING"] {
        for name in [COPY, "prestada"] {
            let mut server = dead_at(Phase::Read);
            if name != COPY {
                server.rename(COPY, name);
            }
            server.databases.get_mut(name).unwrap().state = state;
            stays(&mut server, &[(name, Is::Unknown)]);
        }
    }
    // The one that lost its mark, and one with the mark that isn't the one made.
    let mut server = dead_at(Phase::Read);
    server.databases.get_mut(COPY).unwrap().mark = None;
    stays(&mut server, &[(COPY, Is::Unknown)]);
    let mut server = dead_at(Phase::Read);
    server.databases.remove(COPY);
    server.add("de un respaldo", Some(RUN.into()), None);
    stays(&mut server, &[("de un respaldo", Is::Unknown)]);
    // A mark that wasn't read isn't one that was taken out.
    let mut server = dead_at(Phase::Open);
    server.databases.get_mut(NEW).unwrap().state = "OFFLINE";
    stays(&mut server, &[(NEW, Is::Unknown)]);
    // Half an answer isn't all there is.
    let mut server = dead_at(Phase::Read);
    let mut cleanup = Cleanup::new(server.record.clone().unwrap());
    let Step::Run(who) = cleanup.step() else {
        panic!()
    };
    cleanup.answer(&server.run(&who).unwrap());
    let mut cut = ResultSet::default();
    cut.skip();
    cleanup.answer(&cut);
    assert!(matches!(
        cleanup.step(),
        Step::End(End::Stopped(left)) if left.why == Some(Why::Unanswered)
    ));
}

#[test]
fn a_database_of_another_under_the_recorded_name_is_never_dropped() {
    for mark in [None, Some("another run's".to_owned())] {
        for (moved, state) in [(false, "ONLINE"), (true, "ONLINE"), (true, "OFFLINE")] {
            let mut server = dead_at(Phase::Read);
            match moved {
                true => server.rename(COPY, "prestada"),
                false => _ = server.databases.remove(COPY),
            }
            server.add(COPY, mark.clone(), None);
            server.databases.get_mut(COPY).unwrap().state = state;
            let theirs = server.of(COPY).cloned();
            let (mut cleanup, left) = found(&mut server);
            let is = match state {
                "ONLINE" => Is::Foreign,
                _ => Is::Unknown,
            };
            assert!(what_is(&left).contains(&(COPY, is)), "{left:?}");
            assert!(!cleanup.drop_named(COPY));
            // Only the one that is proved goes.
            cleanup.clean();
            while let Step::Run(batch) = cleanup.step() {
                cleanup.answer(&server.run(&batch).unwrap());
            }
            assert_eq!(server.of("prestada"), None);
            assert_eq!(server.of(COPY), theirs.as_ref());
        }
    }
}

#[test]
fn a_finished_copy_that_was_not_opened_can_be() {
    let (mut run, mut server) = (start(false), Server::new());
    let opening = |step: &Step| matches!(step, Step::Run(batch) if batch.phase == Phase::Open);
    drive(&mut run, &mut server, Vec::new(), Says::Clean, opening);
    let mut cleanup = Cleanup::new(server.record.clone().unwrap());
    let mut opened = false;
    let end = loop {
        match cleanup.step() {
            Step::Run(batch) => cleanup.answer(&server.run(&batch).unwrap()),
            Step::Wait(Wait::Left(left)) => {
                assert!(left.opens && !opened);
                opened = cleanup.open();
            }
            Step::End(end) => break end,
            _ => cleanup.done(),
        }
    };
    let End::Stopped(left) = end else { panic!() };
    assert_eq!(left.remains[0].is, Is::Finished);
    assert_eq!(server.of(NEW).unwrap().mark, None);
    // One that wasn't checked can't.
    let (mut run, mut server) = (start(false), Server::new());
    let filling = |step: &Step| matches!(step, Step::Run(batch) if batch.phase == Phase::Fill);
    drive(&mut run, &mut server, Vec::new(), Says::Clean, filling);
    run.fail(Cut::Stopped);
    let waits = |step: &Step| matches!(step, Step::Wait(Wait::Left(_)));
    let Step::Wait(Wait::Left(left)) = drive(&mut run, &mut server, Vec::new(), Says::Clean, waits)
    else {
        panic!()
    };
    assert!(!left.opens && left.retry);
}

fn rejected(live: bool, purpose: &'static str, said: Result<ResultSet, u32>) -> Option<Reject> {
    let (mut run, mut server) = (start(live), Server::new());
    server.says.insert(purpose, said);
    let stops = |step: &Step| matches!(step, Step::Wait(_));
    let end = drive(&mut run, &mut server, Vec::new(), Says::Clean, stops);
    assert!(server.record.is_none() && server.databases.len() == 2);
    match end {
        Step::End(End::Rejected(why)) => Some(why),
        _ => None,
    }
}

#[test]
fn what_cannot_be_used_is_refused_before_anything_is_made() {
    let server = |at: usize, value: &str| {
        let mut row = [
            "SRV", "ana", "1", "957", "160", "2", "16.0.1", r"D:\", r"D:\", "0", "2027",
        ];
        row[at] = value;
        rejected(false, "What the server is and allows", Ok(rows(&[&row])))
    };
    assert_eq!(server(0, "SRV"), None);
    assert_eq!(server(2, "0"), Some(Reject::MayNotCreate));
    assert_eq!(server(5, "5"), Some(Reject::Server));
    assert_eq!(server(9, "1"), Some(Reject::Name));

    let label = set(&["FamilyCount"], &[&["3"]]);
    let file = "What the file is";
    assert_eq!(rejected(false, file, Ok(label)), Some(Reject::Striped(3)));
    let backup = |at: usize, value: &str| {
        let mut row = ["1", "ventas", "1", "2026-12-31", "957", "0", "NULL"];
        row[at] = value;
        rejected(false, "The backups of the file", Ok(set(BACKUP, &[&row])))
    };
    assert_eq!(backup(2, "5"), Some(Reject::NotFull));
    assert_eq!(backup(3, "NULL"), Some(Reject::Damaged));
    assert_eq!(backup(5, "true"), Some(Reject::Damaged));
    assert_eq!(backup(4, "998"), Some(Reject::Newer));
    assert_eq!(
        rejected(false, "The backups of the file", Err(NO_CERTIFICATE)),
        Some(Reject::Encrypted)
    );
    assert_eq!(
        rejected(false, "The backups of the file", Ok(ResultSet::default())),
        Some(Reject::NotABackup)
    );
    // What it takes, and what the filling leaves free: it isn't begun to be cut.
    let need = 1500 + (2 << 30);
    let room = |free: u64| {
        let free = free.to_string();
        let room = rows(&[&[r"C:\", "9999999", "9"], &[r"D:\", &free, "100000"]]);
        rejected(false, "The room on the disks", Ok(room))
    };
    let free = need - 1;
    assert_eq!(room(free), Some(Reject::NoRoom { need, free }));
    assert_eq!(room(need), None);
    // The data and the log, each on its own disk with what is left free there.
    let floor: u64 = 2 << 30;
    let apart = |live: bool, data: u64, log: u64| {
        let (mut run, mut server) = (start(live), Server::new());
        let row = [
            "SRV", "ana", "1", "957", "160", "3", "16.0.1", r"D:\data", r"L:\log", "0", "2027",
        ];
        let (data, log) = (data.to_string(), log.to_string());
        let files: [&[&str]; 2] = [&["datos", r"D:\v.mdf"], &["mas", r"L:\v.ndf"]];
        let room = rows(&[&[r"D:\", &data, "9"], &[r"L:\", &log, "9"]]);
        for (purpose, said) in [
            ("What the server is and allows", rows(&[&row])),
            ("The files of the source", rows(&files)),
            ("The room on the disks", room),
        ] {
            server.says.insert(purpose, Ok(said));
        }
        let stops = |step: &Step| matches!(step, Step::Wait(_));
        drive(&mut run, &mut server, Vec::new(), Says::Clean, stops)
    };
    // A snapshot only takes what changes meanwhile: its disks are asked for no
    // more than what is left free.
    for (live, cases) in [
        (
            false,
            [
                (999, 500, Some((1000, 999))),
                (1000, 499, Some((500, 499))),
                (1000, 500, None),
            ],
        ),
        (
            true,
            [(-1, 0, Some((0, -1))), (0, -1, Some((0, -1))), (0, 0, None)],
        ),
    ] {
        for (data, log, short) in cases {
            let left = |bytes: i64| floor.checked_add_signed(bytes).unwrap();
            let (data, log) = (left(data), left(log));
            let step = apart(live, data, log);
            let Some((need, free)) = short else {
                let Step::Wait(Wait::Start(start)) = step else {
                    panic!("{step:?}")
                };
                // All it takes, and all there is where it goes.
                assert_eq!(start.need, (!live).then_some(1500));
                assert_eq!(start.free, Some(data + log));
                continue;
            };
            let (need, free) = (left(need), left(free));
            assert_eq!(
                step,
                Step::End(End::Rejected(Reject::NoRoom { need, free }))
            );
        }
    }
    // A disk without a name is nobody's.
    let unnamed = rows(&[&["", "1", "100000"]]);
    assert_eq!(rejected(false, "The room on the disks", Ok(unnamed)), None);
    // Nobody knows: the server will say.
    assert_eq!(rejected(false, "The room on the disks", Err(300)), None);

    let source = |row: [&str; 6]| rejected(true, "What the source is", Ok(rows(&[&row])));
    assert_eq!(
        source(["Latin1_General_CI_AS", "150", "1", "0", "0", "1"]),
        None
    );
    assert_eq!(
        source(["NULL", "150", "NULL", "0", "0", "0"]),
        Some(Reject::NoSource)
    );
    assert_eq!(
        source(["Latin1_General_CI_AS", "150", "0", "0", "0", "1"]),
        Some(Reject::NotOwner)
    );
    assert_eq!(
        source(["Latin1_General_CI_AS", "150", "1", "1", "0", "1"]),
        Some(Reject::NotForSnapshots)
    );
    assert_eq!(
        source(["Latin1_General_CI_AS", "150", "1", "0", "2", "1"]),
        Some(Reject::Policies)
    );
    let old = [
        "SRV",
        "ana",
        "1",
        "852",
        "130",
        "2",
        "13.0.1601.5",
        r"D:\",
        r"D:\",
        "0",
        "2027",
    ];
    assert_eq!(
        rejected(true, "What the server is and allows", Ok(rows(&[&old]))),
        Some(Reject::NoSnapshots)
    );
    for name in ["", "master", " "] {
        let run = Run::new(From::Live("v".into()), name, RUN, SUFFIX).unwrap();
        assert_eq!(run.step(), Step::End(End::Rejected(Reject::Name)));
    }
    for (run, suffix) in [("x", SUFFIX), (RUN, "7f3a"), (RUN, "7f3a91cz")] {
        assert!(Run::new(From::Live("v".into()), "n", run, suffix).is_none());
    }
}

#[test]
fn an_encrypted_backup_needs_its_certificate_here() {
    for (missing, rejects) in [("0", false), ("1", true)] {
        let (mut run, mut server) = (start(false), Server::new());
        let row = ["1", "ventas", "1", "2026-12-31", "957", "0", "0xAB01"];
        server
            .says
            .insert("The backups of the file", Ok(set(BACKUP, &[&row])));
        server
            .says
            .insert("The certificates of the backup", Ok(rows(&[&[missing]])));
        let waits = |step: &Step| matches!(step, Step::Wait(_));
        let end = drive(&mut run, &mut server, Vec::new(), Says::Clean, waits);
        assert_eq!(end == Step::End(End::Rejected(Reject::Encrypted)), rejects);
        assert!(server.ran.iter().any(|sql| sql.contains("(0xAB01)")));
    }
}

#[test]
fn a_file_with_several_backups_asks_which() {
    let (mut run, mut server) = (start(false), Server::new());
    let all: [&[&str]; 2] = [
        &["1", "ventas", "5", "2026-12-30", "957", "0", "NULL"],
        &["2", "ventas", "1", "2026-12-31", "957", "0", "NULL"],
    ];
    server
        .says
        .insert("The backups of the file", Ok(set(BACKUP, &all)));
    let waits = |step: &Step| matches!(step, Step::Wait(_));
    let Step::Wait(Wait::Backup(backups)) =
        drive(&mut run, &mut server, Vec::new(), Says::Clean, waits)
    else {
        panic!()
    };
    assert_eq!(backups[0].reject, Some(Reject::NotFull));
    run.choose(7);
    assert!(waits(&run.step()));
    run.choose(2);
    drive(&mut run, &mut server, Vec::new(), Says::Clean, waits);
    assert!(
        server
            .ran
            .iter()
            .any(|sql| sql.contains("FILELISTONLY") && sql.contains("FILE = 2"))
    );
}

fn deciding(run: &mut Run, server: &mut Server) -> Vec<(Problem, u64)> {
    let waits = |step: &Step| matches!(step, Step::Wait(Wait::Decide(_)));
    match drive(run, server, Vec::new(), Says::Clean, waits) {
        Step::Wait(Wait::Decide(found)) => found,
        step => panic!("{step:?}"),
    }
}

#[test]
fn nothing_goes_on_undecided_and_only_what_was_shown_is_kept() {
    let (mut run, mut server) = (start(false), Server::new());
    deciding(&mut run, &mut server);
    let refused = run.go_on().unwrap_err();
    assert_eq!(refused.len(), 4);
    assert!(
        refused
            .iter()
            .all(|why| matches!(why, Refusal::Undecided(_)))
    );
    // Three values, and in no text of its own.
    assert_eq!(run.tables()[0].columns[1].sample.rows(), 3);
    assert!(run.tables()[0].columns[3].empty);
    for text in [
        format!("{run:?}"),
        format!("{:?}", run.step()),
        format!("{:?}", run.tables()),
    ] {
        assert!(!text.contains(SECRET), "{text}");
    }
    // What reaches out is included by its name.
    let asks = |run: &Run| {
        let left = run
            .not_copied()
            .iter()
            .find(|left| left.name == "[dbo].[p_dos]");
        left.unwrap().effect == Effect::Asks
    };
    assert!(asks(&run));
    run.include("[dbo].[p_dos]", true);
    assert!(!asks(&run));
    assert_eq!(run.lists_room(), None);
    decide(&mut run);
    // A value of each row in the only list.
    assert_eq!(run.lists_room(), Some((40 * 2048, Some(90_000_000_000))));
    run.go_on().unwrap();
    // Not while it runs.
    run.include("[dbo].[p_dos]", false);
    run.back();
    assert!(!asks(&run) && matches!(run.step(), Step::Save(_)));
    drive(&mut run, &mut server, Vec::new(), Says::Clean, |_| false);
    assert!(
        server
            .ran
            .iter()
            .any(|sql| sql.contains("CREATE PROC dbo.p_dos"))
    );
}

#[test]
fn what_is_found_goes_to_who_decides() {
    // In the searches, what can't be goes back to decide.
    let counts = |sql_has: &'static str, number: &'static str| {
        move |batch: &Batch| match &batch.answer {
            Answer::Counts(asked) => {
                let row = asked.iter().map(|problem| {
                    let is = format!("{:?}", problem.trouble) == sql_has;
                    if is { number } else { "0" }
                });
                Some(rows(&[&row.collect::<Vec<_>>()]))
            }
            _ => None,
        }
    };
    for (trouble, again) in [("NoInvented", true), ("RealValue", false)] {
        let (mut run, mut server) = (start(false), Server::new());
        deciding(&mut run, &mut server);
        decide(&mut run);
        run.go_on().unwrap();
        let found = counts(trouble, "3");
        loop {
            match run.step() {
                Step::Run(batch) => {
                    let said = server.run(&batch).unwrap();
                    run.answer(&found(&batch).unwrap_or(said), TOOK);
                }
                Step::Save(_) => run.done(),
                Step::Wait(Wait::Decide(found)) => {
                    assert!(again && found[0].1 == 3);
                    break;
                }
                Step::Wait(Wait::Review(review)) => {
                    assert!(!again && !review.found.is_empty());
                    assert_eq!(
                        (review.need, review.free),
                        (Some(4096), Some(90_000_000_000))
                    );
                    assert!(run.script().is_some_and(|all| {
                        let has = |phase| all.iter().any(|batch| batch.phase == phase);
                        has(Phase::Lists) && has(Phase::Create) && has(Phase::Check)
                    }));
                    run.back();
                    assert!(matches!(run.step(), Step::Wait(Wait::Decide(_))));
                    assert!(run.script().is_none());
                    break;
                }
                step => panic!("{step:?}"),
            }
        }
        assert!(server.of(NEW).is_none());
    }
}

#[test]
fn it_begins_only_with_every_finding_marked() {
    let (mut run, mut server) = (start(false), Server::new());
    deciding(&mut run, &mut server);
    decide(&mut run);
    run.go_on().unwrap();
    // Two kinds of things are found.
    let review = loop {
        match run.step() {
            Step::Run(batch) => {
                let mut said = server.run(&batch).unwrap();
                if let Answer::Counts(asked) = &batch.answer {
                    let found = asked.iter().map(|one| {
                        let is = matches!(one.trouble, Trouble::RealValue | Trouble::MayRepeat);
                        Some(if is { "3" } else { "0" }.to_owned())
                    });
                    said = ResultSet::default();
                    said.push(found.collect());
                }
                run.answer(&said, TOOK);
            }
            Step::Save(_) => run.done(),
            Step::Wait(Wait::Review(review)) => break review,
            step => panic!("{step:?}"),
        }
    };
    let found = all(&review);
    assert!(found.len() > 1);
    let (last, marked) = found.split_last().unwrap();
    for marked in [&[][..], marked] {
        let refused = run.begin(marked).unwrap_err();
        assert!(matches!(&refused[..], [Refusal::Found(_)]), "{refused:?}");
        assert!(matches!(run.step(), Step::Wait(Wait::Review(_))));
    }
    assert_eq!(run.begin(marked), Err(vec![Refusal::Found(last.clone())]));
    // Going on isn't marking them.
    run.go_on().unwrap();
    assert!(matches!(run.step(), Step::Wait(Wait::Review(_))));
    assert!(server.of(NEW).is_none());
    run.begin(&found).unwrap();
    let Step::End(End::Done(report)) =
        drive(&mut run, &mut server, Vec::new(), Says::Clean, |_| false)
    else {
        panic!()
    };
    assert_eq!(report.accepted.len(), found.len());
}

#[test]
fn a_personal_column_that_stays_is_reviewed_and_reported() {
    let (mut run, mut server) = (start(false), Server::new());
    deciding(&mut run, &mut server);
    assert_eq!(run.about(), Some(("SRV", "ventas")));
    decide(&mut run);
    let name = ColumnId {
        table: 0,
        column: 1,
    };
    run.decide(&[name], Some(&Decision::Rule(Rule::Keep)));
    run.go_on().unwrap();
    let waits = |step: &Step| matches!(step, Step::Wait(Wait::Review(_)));
    let Step::Wait(Wait::Review(review)) =
        drive(&mut run, &mut server, Vec::new(), Says::Clean, waits)
    else {
        panic!()
    };
    let personal = review.found.iter().find(|(one, _)| one.columns == [name]);
    let (problem, rows) = personal.expect("it isn't told");
    assert_eq!((problem.trouble, *rows), (Trouble::Personal, 40));
    let others: Vec<_> = all(&review);
    let others: Vec<_> = others.into_iter().filter(|one| one != problem).collect();
    assert_eq!(
        run.begin(&others),
        Err(vec![Refusal::Found(problem.clone())])
    );
    assert!(server.of(NEW).is_none());
    run.begin(&all(&review)).unwrap();
    let end = drive(&mut run, &mut server, Vec::new(), Says::Clean, |_| false);
    let Step::End(End::Done(report)) = end else {
        panic!("{end:?}")
    };
    assert!(report.accepted.iter().any(|(one, _)| one == problem));
}

#[test]
fn a_list_that_cannot_be_invented_goes_back_to_decide() {
    let (mut run, mut server) = (start(false), Server::new());
    server.says.insert("Invented values", Err(REFUSED));
    let waits = |step: &Step| matches!(step, Step::Wait(Wait::Left(_)));
    let Step::Wait(Wait::Left(left)) = drive(&mut run, &mut server, Vec::new(), Says::Clean, waits)
    else {
        panic!()
    };
    let Some(Why::Failed(failure)) = left.why else {
        panic!()
    };
    assert_eq!(
        (failure.number, &*failure.place, left.retry),
        (REFUSED, "name", true)
    );
    run.retry();
    assert!(matches!(run.step(), Step::Wait(Wait::Decide(_))));
}

#[test]
fn a_source_that_changed_since_it_was_decided_makes_nothing() {
    let (mut run, mut server) = (start(false), Server::new());
    let reviewing = |step: &Step| matches!(step, Step::Wait(Wait::Review(_)));
    drive(&mut run, &mut server, Vec::new(), Says::Clean, reviewing);
    server
        .says
        .insert("The structure", Ok(ResultSet::default()));
    let waits = |step: &Step| matches!(step, Step::Wait(Wait::Left(_)));
    let Step::Wait(Wait::Left(left)) = drive(&mut run, &mut server, Vec::new(), Says::Clean, waits)
    else {
        panic!()
    };
    assert_eq!((left.why, left.retry), (Some(Why::Changed), false));
    assert!(
        server.of(NEW).is_none()
            && !server
                .ran
                .iter()
                .any(|sql| sql.contains(&format!("CREATE DATABASE [{NEW}]")))
    );
}

#[test]
fn only_a_module_may_fail_and_a_full_disk_stops_before_the_next_table() {
    let (mut run, mut server) = (start(false), Server::new());
    server
        .says
        .insert("View, procedure, function or trigger", Err(208));
    let Step::End(End::Done(report)) =
        drive(&mut run, &mut server, Vec::new(), Says::Clean, |_| false)
    else {
        panic!()
    };
    assert_eq!((report.failed.len(), report.failed[0].number), (1, 208));
    assert_eq!(report.failed[0].place, "[dbo].[p_uno]");
    // The same with the refusal of a proof isn't a module's.
    for (purpose, said, why) in [
        ("View, procedure, function or trigger", Err(REFUSED), None),
        (
            "The room on the disk",
            Ok(rows(&[&[r"D:\", "1000", "100000"]])),
            Some(Why::NoRoom),
        ),
        ("Keys", Err(1), None),
    ] {
        let (mut run, mut server) = (start(false), Server::new());
        let known = purpose != "Keys";
        server.says.insert(purpose, said);
        let waits = |step: &Step| matches!(step, Step::Wait(Wait::Left(_)));
        let step = drive(&mut run, &mut server, Vec::new(), Says::Clean, waits);
        assert_eq!(matches!(&step, Step::Wait(_)), known);
        if let (Step::Wait(Wait::Left(left)), Some(_)) = (step, &why) {
            assert_eq!((left.why, left.retry), (why, true));
        }
    }
    // Without permission to see the disk it goes on.
    let (mut run, mut server) = (start(false), Server::new());
    server.says.insert("The room on the disk", Err(300));
    let end = drive(&mut run, &mut server, Vec::new(), Says::Clean, |_| false);
    assert!(matches!(end, Step::End(End::Done(_))));
}

#[test]
fn a_check_that_finds_something_never_opens_the_new_one() {
    let (mut run, mut server) = (start(false), Server::new());
    let checking = |step: &Step| matches!(step, Step::Run(batch) if batch.phase == Phase::Check);
    let Step::Run(batch) = drive(&mut run, &mut server, Vec::new(), Says::Clean, checking) else {
        panic!()
    };
    let Answer::Counts(asked) = &batch.answer else {
        panic!()
    };
    run.answer(&rows(&[&vec!["2"; asked.len()]]), TOOK);
    let waits = |step: &Step| matches!(step, Step::Wait(Wait::Left(_)));
    let Step::Wait(Wait::Left(left)) = drive(&mut run, &mut server, Vec::new(), Says::Clean, waits)
    else {
        panic!()
    };
    assert!(matches!(left.why, Some(Why::Found(found)) if found.len() == asked.len()));
    assert!(!left.retry && !left.opens);
    drive(&mut run, &mut server, Vec::new(), Says::Clean, |_| false);
    assert!(server.of(NEW).is_none() && !server.purposes.contains("Open to everyone"));
}

#[test]
fn a_record_has_names_and_nothing_else() {
    let (mut run, mut server) = (start(true), Server::new());
    let filling = |step: &Step| matches!(step, Step::Run(batch) if batch.phase == Phase::Fill);
    drive(&mut run, &mut server, Vec::new(), Says::Clean, filling);
    let text = serde_json::to_string(&server.record).unwrap();
    for hidden in [SECRET, "clientes", "Nombre", "password"] {
        assert!(!text.contains(hidden), "{text}");
    }
    let record = server.record.unwrap();
    assert_eq!(
        (&*record.server, &*record.login, record.step),
        ("SRV", "ana", Phase::Fill)
    );
    let named = [
        Some(&record.copy),
        record.photo.as_ref(),
        record.new.as_ref(),
    ];
    assert!(named.iter().all(|one| one.unwrap().made.is_some()));
}

#[test]
fn it_says_how_far_it_is() {
    let (mut run, mut server) = (start(false), Server::new());
    let filling = |step: &Step| matches!(step, Step::Run(batch) if batch.phase == Phase::Fill);
    drive(&mut run, &mut server, Vec::new(), Says::Clean, filling);
    let now = run.progress().unwrap();
    assert_eq!((now.done, now.total, now.rows), (0, Some(1), (0, 40)));
    assert_eq!(now.place, "[dbo].[clientes]");
    let after = |step: &Step| matches!(step, Step::Run(batch) if batch.phase == Phase::Rest);
    drive(&mut run, &mut server, Vec::new(), Says::Clean, after);
    assert_eq!(run.progress().unwrap().rows, (40, 40));
}

#[test]
fn a_long_name_still_ends_with_what_makes_it_its_own() {
    let name = "ñ😀".repeat(50);
    let run = Run::new(From::Live(name), NEW, RUN, SUFFIX).unwrap();
    for name in [run.copy_name(), run.photo_name().unwrap()] {
        assert!(name.encode_utf16().count() <= 128 && name.ends_with(SUFFIX));
    }
}

/// What a run asks besides its script, to run by hand while `osdy_e_src` of
/// `print_a_run` is there. It makes a snapshot of it and drops it:
/// `cargo test -p gentle-core print_the_questions -- --ignored --nocapture`.
#[test]
#[ignore = "prints a script"]
fn print_the_questions() {
    const SOURCE: &str = "osdy_e_src";
    const TAKEN: &str = "osdy_e_foto_real_7f3a91c2";
    let column = |name: &str, kind: &str, length| super::super::Column {
        name: name.into(),
        data: crate::sql::anonymize::DataType::new(kind, length, 0, 0),
        nullable: true,
        computed: false,
        encrypted: false,
        empty: false,
        sample: Sample::default(),
    };
    let table = Table {
        schema: "dbo".into(),
        name: "clientes".into(),
        rows: 5,
        columns: vec![
            column("Id", "int", 4),
            column("Nombre", "nvarchar", 240),
            column("Nacimiento", "date", 3),
            column("Version", "timestamp", 8),
        ],
        unique: Vec::new(),
    };
    let photo = Photo {
        name: TAKEN.into(),
        id: 32_001,
        created: "CREATED".into(),
        of: 32_002,
    };
    let named = |name: &str| Record {
        run: RUN.into(),
        server: String::new(),
        login: String::new(),
        step: Phase::Read,
        copy: Named::new(name),
        photo: None,
        source: None,
        new: None,
    };
    let look = |name: &str| {
        let mut cleanup = Cleanup::new(named(name));
        cleanup.answer(&rows(&[&["", "1"]]));
        let Step::Run(batch) = cleanup.step() else {
            panic!()
        };
        batch.sql
    };
    let who = match Cleanup::new(named(SOURCE)).step() {
        Step::Run(batch) => batch.sql,
        _ => unreachable!(),
    };
    let take = server::take_photo(TAKEN, SOURCE, &[(SOURCE.into(), "PHYSICAL".into())]).sql;
    let take = format!(
        "DECLARE @sql nvarchar(max) = REPLACE({}, N'PHYSICAL',
    (SELECT TOP (1) physical_name FROM osdy_e_src.sys.database_files WHERE type = 0));
EXEC (@sql);",
        crate::sql::literal(&take)
    );
    let asked =
        |what: &str, of: &str| format!("(SELECT {what} FROM sys.databases WHERE name = N'{of}')");
    let drop = server::drop_photo(&photo).sql;
    let drop = drop
        .replace("32001", &asked("database_id", TAKEN))
        .replace("32002", &asked("database_id", SOURCE))
        .replace(
            "N'CREATED'",
            &asked("CONVERT(nvarchar(30), create_date, 126)", TAKEN),
        );
    let all = [
        (MASTER, "the server", asked::server_query("osdy_e_nobody")),
        (MASTER, "who looks", who),
        (
            MASTER,
            "the source: usual is 1",
            asked::database_query(SOURCE),
        ),
        (MASTER, "its files", asked::data_files_query(SOURCE)),
        (MASTER, "the disks", server::VOLUMES.into()),
        (
            MASTER,
            "no certificate: 1",
            asked::keys_query(&["0xAB01".into()]),
        ),
        (MASTER, "a snapshot: a row", take),
        (MASTER, "what is there: a row with its source", look(TAKEN)),
        (MASTER, "what isn't there: nothing", look("osdy_e_nobody")),
        (TAKEN, "the columns", read::describe_query(TAKEN)),
        (TAKEN, "some rows", read::sample_query(&table, 100, true)),
        (
            TAKEN,
            "the first rows: 5",
            read::sample_query(&table, 100, false),
        ),
        (
            TAKEN,
            "without values: 0 in all",
            read::empty_query(&table).unwrap().1,
        ),
        (MASTER, "its drop: 0", drop),
    ];
    for (database, what, sql) in all {
        println!("USE {database};\nGO\n-- {what}\n{sql}\nGO");
    }
}

#[test]
fn what_a_run_says_it_is_doing_is_in_spanish() {
    use crate::i18n::{Language, tr};
    for live in [false, true] {
        let (_, server, _) = whole(live);
        assert!(server.purposes.len() > 20);
        for purpose in server.purposes {
            assert_ne!(tr(Language::Spanish, purpose), purpose);
        }
    }
}

#[test]
fn only_what_is_copied_has_to_be_decided() {
    let (mut run, mut server) = (start(false), Server::new());
    let decides = |step: &Step| matches!(step, Step::Wait(Wait::Decide(_)));
    drive(&mut run, &mut server, Vec::new(), Says::Clean, decides);
    assert_eq!(run.copied(), [true]);
    let types = ["int", "nvarchar(120)", "nvarchar(30)", "nvarchar(30)"];
    assert_eq!(run.types(), [types]);
    run.structure.tables.clear();
    assert_eq!(run.copied(), [false]);
}

#[test]
fn a_type_has_its_length_precision_and_scale() {
    let types = |kind: &'static str, [length, precision, scale]: [&str; 3]| {
        let (mut run, mut server) = (start(false), Server::new());
        let row = [
            "dbo", "clientes", "Ciudad", kind, length, precision, scale, "1", "0", "0", "40",
        ];
        server.says.insert("The columns", Ok(rows(&[&row])));
        let describes =
            |step: &Step| matches!(step, Step::Run(batch) if batch.purpose == "The columns");
        drive(&mut run, &mut server, Vec::new(), Says::Clean, describes);
        run.whole.tables[0].columns[2].kind = kind.into();
        drive(
            &mut run,
            &mut server,
            Vec::new(),
            Says::Clean,
            |step| !matches!(step, Step::Run(batch) if batch.purpose == "The columns"),
        );
        run.types()[0][0].clone()
    };
    for (kind, size, whole) in [
        ("datetime2", ["8", "27", "7"], "datetime2(7)"),
        ("datetime2", ["6", "19", "0"], "datetime2(0)"),
        ("time", ["3", "8", "0"], "time(0)"),
        ("datetimeoffset", ["10", "34", "7"], "datetimeoffset(7)"),
        ("decimal", ["9", "18", "2"], "decimal(18,2)"),
        ("nvarchar", ["-1", "0", "0"], "nvarchar(max)"),
        ("varbinary", ["16", "0", "0"], "varbinary(16)"),
        ("date", ["3", "10", "0"], "date"),
    ] {
        assert_eq!(types(kind, size), whole);
    }
}

#[test]
fn a_folder_lists_its_backups() {
    let sql = backup_files_query(r"D:\Copias de O'Hara");
    assert!(sql.contains("N'%.bak'") && !sql.contains(".mdf"));
    assert!(sql.contains(r"N'D:\Copias de O''Hara'"));
}

#[test]
fn a_database_with_real_data_is_known_by_its_name() {
    for name in [COPY, PHOTO] {
        assert!(has_real_data(name));
    }
    for name in [
        "ventas",
        "ventas_datos_reales",
        "ventas_datos_reales_7f3a",
        "x_7f3a91c2",
    ] {
        assert!(!has_real_data(name), "{name}");
    }
}
