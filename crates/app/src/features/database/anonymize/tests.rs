//! The page with a server the test plays: it has databases, and the answers of
//! the rest are written.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gentle_core::sql::anonymize::run::{Run, Step};
use gentle_core::sql::anonymize::script::{Answer, Batch, Decision, Phase, Trouble};
use gentle_core::sql::anonymize::{ColumnId, Rule};
use gentle_core::sql::dump::structure::Effect;
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::scripts::{databases_query, default_paths_query};
use gpui_kit::{App, Entity, TestAppContext, VisualTestContext, px, size};

use super::choices::Tab;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use super::work::Engine;
use super::{Anonymizer, Place, ask_to_quit, words};
use crate::features::database::driver::{Asked, Driver, Event, Message, Problem, ProblemKind};
use crate::features::database::tests::{Server, Temp, asks, click, disconnect, open, session};
use crate::features::database::view::DatabaseView;

/// What only the samples have.
const SECRET: &str = "OSDYMARCA";
const BAK: &str = r"D:\copias\ventas_20261230.bak";
const NEW: &str = "ventas_anonima";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Database {
    id: u32,
    created: String,
    mark: Option<String>,
    of: Option<u32>,
}

type Columns = Vec<(&'static str, &'static str, i32)>;

/// What to do with the batch whose purpose is this, once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trick {
    Error(u32),
    /// The person stops it while it runs.
    Stop,
    Lost,
    /// Counts one of what it looks for.
    Finds,
    /// Waits without an answer.
    Hang,
}

struct Fake {
    databases: BTreeMap<String, Database>,
    tables: Vec<(String, Columns)>,
    /// Each foreign key: the table and its column, and the ones it points to.
    keys: Vec<[&'static str; 4]>,
    next: u32,
    /// Each batch: its phase, what it is for, and its text.
    ran: Vec<(Phase, &'static str, String)>,
    /// What was asked outside of a run.
    asked: Vec<String>,
    tricks: Vec<(&'static str, Trick)>,
    name: &'static str,
    /// Whether the login may see all the databases; without it, none.
    sees: bool,
    links: Vec<(Server, String)>,
}

fn rows(rows: &[&[&str]]) -> ResultSet {
    named(&[], rows)
}

fn named(columns: &[&str], rows: &[&[&str]]) -> ResultSet {
    let mut set = ResultSet::new(columns.iter().map(|name| name.to_string()).collect());
    for row in rows {
        let value = |value: &&str| (*value != "NULL").then(|| value.to_string());
        set.push(row.iter().map(value).collect());
    }
    set
}

/// The name after `words`, in its brackets.
fn after<'a>(sql: &'a str, words: &str) -> Option<&'a str> {
    let rest = &sql[sql.find(words)? + words.len()..];
    rest.strip_prefix('[')?.split(']').next()
}

impl Fake {
    fn new() -> Self {
        let clients = vec![
            ("Id", "int", 4),
            ("Nombre", "nvarchar", 240),
            ("Ciudad", "nvarchar", 60),
            ("Notas", "nvarchar", 400),
        ];
        let mut fake = Self {
            databases: BTreeMap::new(),
            tables: vec![
                ("clientes".into(), clients),
                (
                    "llamadas".into(),
                    vec![("Id", "int", 4), ("Notas", "nvarchar", 400)],
                ),
            ],
            keys: Vec::new(),
            next: 5,
            ran: Vec::new(),
            asked: Vec::new(),
            tricks: Vec::new(),
            name: "SRV",
            sees: true,
            links: Vec::new(),
        };
        fake.add("ventas", None, None);
        fake.add("otra", Some("another run's".into()), None);
        fake
    }

    fn add(&mut self, name: &str, mark: Option<String>, of: Option<u32>) -> Database {
        let made = Database {
            id: self.next,
            created: format!("2027-01-01T10:20:{}", self.next),
            mark,
            of,
        };
        self.next += 1;
        self.databases.insert(name.into(), made.clone());
        made
    }

    fn names(&self) -> Vec<&str> {
        self.databases.keys().map(String::as_str).collect()
    }

    fn phases(&self) -> BTreeSet<Phase> {
        self.ran.iter().map(|(phase, ..)| *phase).collect()
    }

    /// What ran that drops a database.
    fn drops(&self) -> usize {
        let drops = self.ran.iter();
        drops
            .filter(|(_, _, sql)| sql.contains("DROP DATABASE "))
            .count()
    }

    fn run(&mut self, batch: &Batch) -> Result<ResultSet, u32> {
        let sql = &batch.sql;
        self.ran.push((batch.phase, batch.purpose, sql.clone()));
        // A batch that proves which database it is.
        if sql.starts_with("DECLARE @found") && sql.contains("nothing was done") {
            let there = self.databases.get(after(sql, "EXEC ").unwrap());
            let proved = there.is_some_and(|there| {
                let mark = there.mark.as_deref().unwrap_or("none");
                sql.contains(&format!("database_id = {}\n", there.id))
                    && sql.contains(&there.created)
                    && sql.contains(&format!("<> N'{mark}'"))
            });
            if !proved {
                return Err(50_000);
            }
        }
        for words in ["RESTORE DATABASE ", "CREATE DATABASE "] {
            let Some(name) = after(sql, words).map(str::to_owned) else {
                continue;
            };
            if self.databases.contains_key(&name) {
                return Err(50_000);
            }
            if let Some(of) = after(sql, "AS SNAPSHOT OF ") {
                let of = self.databases[of].id;
                let made = self.add(&name, None, Some(of));
                return Ok(rows(&[&[
                    &made.id.to_string(),
                    &made.created,
                    &of.to_string(),
                ]]));
            }
            let run = sql.split("@value = N''").nth(1).unwrap();
            let run = run.split("''").next().unwrap().to_owned();
            let made = self.add(&name, Some(run.clone()), None);
            return Ok(rows(&[&[&made.id.to_string(), &made.created, &run]]));
        }
        if let Some(name) = after(sql, "DROP DATABASE ") {
            self.databases.remove(name);
            return Ok(rows(&[&["0"]]));
        }
        if batch.purpose == "Without its mark" {
            let name = after(sql, "EXEC ").unwrap();
            self.databases.get_mut(name).unwrap().mark = None;
        }
        Ok(self.answer(batch))
    }

    /// What there is with the names, the numbers or the mark that are asked.
    fn look(&self, sql: &str) -> ResultSet {
        let ids = sql.split("d.database_id IN (").nth(1).unwrap();
        let ids: Vec<_> = ids.split(')').next().unwrap().split(", ").collect();
        let mut set = ResultSet::default();
        for (name, there) in self.databases.iter().filter(|_| self.sees) {
            let named = (0..3).find(|at| sql.contains(&format!("d.name = N'{name}' THEN {at}")));
            let id = there.id.to_string();
            let mark = there.mark.as_ref();
            let ours = mark.is_some_and(|mark| sql.contains(&format!("m.run = N'{mark}'")));
            if named.is_some() || ids.contains(&&*id) || ours {
                let named = named.map(|at| at.to_string());
                set.push(vec![
                    Some(name.clone()),
                    Some(id),
                    Some(there.created.clone()),
                    named,
                    there.mark.clone(),
                    Some("1".into()),
                    there.of.map(|of| of.to_string()),
                    Some("8388608".into()),
                    // Online.
                    Some("0".into()),
                ]);
            }
        }
        set
    }

    fn answer(&self, batch: &Batch) -> ResultSet {
        let sql = &batch.sql;
        if let Answer::Counts(asked) = &batch.answer {
            return rows(&[&vec!["0"; asked.len()]]);
        }
        match batch.purpose {
            "What the server is and allows" => {
                let taken = self
                    .databases
                    .keys()
                    .any(|name| sql.contains(&format!("DB_ID(N'{name}')")));
                let taken = if taken { "1" } else { "0" };
                let row: &[&str] = &[
                    self.name,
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
                ];
                rows(&[row])
            }
            "What is left on the server" if sql.contains("@marks") => self.look(sql),
            "What is left on the server" => {
                rows(&[&[self.name, if self.sees { "1" } else { "0" }]])
            }
            "What the file is" => named(&["FamilyCount"], &[&["1"]]),
            "The backups of the file" => named(
                &[
                    "Position",
                    "DatabaseName",
                    "BackupType",
                    "BackupFinishDate",
                    "DatabaseVersion",
                    "IsDamaged",
                    "EncryptorThumbprint",
                ],
                &[&["1", "ventas", "1", "2026-12-31", "957", "0", "NULL"]],
            ),
            "The files of the backup" => named(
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
            "The files of the source" => rows(&[&["datos", r"E:\v.mdf", "1000"]]),
            "The room it needs" if !sql.contains("volume") => rows(&[&["4096"]]),
            "The room on the disks" | "The room on the disk" | "The room it needs" => {
                rows(&[&[r"D:\", "90000000000", "100000000000"]])
            }
            "The structure" => self.structure(sql),
            "The columns" => {
                let mut set = ResultSet::default();
                for (table, columns) in &self.tables {
                    for (name, kind, length) in columns {
                        let length = length.to_string();
                        let null = if *name == "Id" { "0" } else { "1" };
                        let row = [
                            "dbo", table, name, kind, &length, "0", "0", null, "0", "0", "40",
                        ];
                        set.push(row.iter().map(|value| Some(value.to_string())).collect());
                    }
                }
                set
            }
            "Some rows" => {
                let is = |(name, _): &&(String, Columns)| batch.place == format!("[dbo].[{name}]");
                let (_, columns) = self.tables.iter().find(is).unwrap();
                let value = |(name, ..): &(&str, &str, i32)| match *name {
                    "Id" => "1".to_owned(),
                    "Nombre" => format!("Karla {SECRET} Banegas"),
                    "Notas" => format!("Llamar a Karla Banegas {SECRET} después de las cinco"),
                    _ => "Tela".into(),
                };
                let mut set = ResultSet::default();
                for _ in 0..40 {
                    set.push(columns.iter().map(|column| Some(value(column))).collect());
                }
                set
            }
            _ => ResultSet::default(),
        }
    }

    fn structure(&self, sql: &str) -> ResultSet {
        let mut set = ResultSet::default();
        let mut push = |row: &[&str]| {
            let value = |value: &&str| (*value != "NULL").then(|| value.to_string());
            set.push(row.iter().map(value).collect());
        };
        if sql.contains("N'Tables'") {
            for (name, _) in &self.tables {
                push(&["Tables", "dbo", name]);
            }
            push(&["Procedures", "dbo", "p_dos"]);
        } else if sql.contains("name = N'p_dos'") {
            push(&["CREATE PROC dbo.p_dos AS EXEC (N'SELECT 1')", "1", "1"]);
        }
        let is = |(name, _): &&(String, Columns)| sql.contains(&format!("name = N'{name}'"));
        for (name, kind, length) in self.tables.iter().filter(is).flat_map(|(_, all)| all) {
            let null = if *name == "Id" { "0" } else { "1" };
            push(&[
                "column",
                name,
                "sys",
                kind,
                "0",
                &length.to_string(),
                "0",
                "0",
                null,
                "NULL",
                "NULL",
                "0",
                "NULL",
                "0",
                "0",
                "NULL",
                "NULL",
                "NULL",
                "0",
            ]);
        }
        for [table, column, to, pointed] in &self.keys {
            if sql.contains(&format!("name = N'{table}'")) {
                let no = "NO_ACTION";
                push(&[
                    "foreign", "FK", column, "dbo", to, pointed, no, no, "0", "0",
                ]);
            }
        }
        set
    }
}

fn refusal(number: u32) -> Message {
    Message {
        text: format!("The value {SECRET} isn't right."),
        number,
        severity: 16,
        state: 1,
        procedure: None,
        line: Some(0),
        error: true,
    }
}

type Shared = Rc<RefCell<Fake>>;

/// Every connection is answered at once, and its questions wait for `pump`.
fn dial(fake: &Shared) -> crate::features::database::view::Dial {
    let fake = fake.clone();
    Rc::new(move |_, _| {
        let (driver, sent) = Driver::recorded();
        let (events, received) = async_channel::unbounded();
        events.try_send(Event::Connected(session())).unwrap();
        let link = (Server { sent, events }, "master".to_owned());
        fake.borrow_mut().links.push(link);
        (driver, received)
    })
}

/// A connected view, and its server.
fn connect<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
    production: bool,
) -> (Entity<DatabaseView>, &'a mut VisualTestContext, Shared) {
    let (view, cx) = open(cx, temp);
    cx.simulate_resize(size(px(1400.), px(900.)));
    let fake = Rc::new(RefCell::new(Fake::new()));
    view.update(cx, |view, _| view.dial = dial(&fake));
    let server = Server::connect(&view, cx, production);
    fake.borrow_mut().links.push((server, "master".into()));
    (view, cx, fake)
}

fn page(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Entity<Anonymizer> {
    view.read_with(cx, |view, _| view.anonymizers.last().unwrap().page.clone())
}

/// Answers what was asked until nothing is, or a trick waits.
fn pump(page: &Entity<Anonymizer>, fake: &Shared, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    loop {
        let links = fake.borrow().links.len();
        let mut any = false;
        for at in 0..links {
            let Some(asked) = fake.borrow_mut().links[at].0.sent.next() else {
                continue;
            };
            any = true;
            let Asked::Query(sql, reply) = asked else {
                panic!("a script");
            };
            let step = page.read_with(cx, |page, _| page.engine.as_ref().map(Engine::step));
            let batch = match step {
                Some(Step::Run(batch)) if batch.sql == sql => Some(batch),
                _ => None,
            };
            let Some(batch) = batch else {
                let answer = answer_page(&mut fake.borrow_mut(), at, sql);
                let _ = reply.try_send(Ok(answer));
                cx.run_until_parked();
                continue;
            };
            assert_eq!(fake.borrow().links[at].1, batch.database, "{batch:?}");
            let trick = {
                let tricks = &mut fake.borrow_mut().tricks;
                let found = tricks
                    .iter()
                    .position(|(purpose, _)| *purpose == batch.purpose);
                found.map(|at| tricks.remove(at).1)
            };
            match trick {
                None => {
                    let answer = fake.borrow_mut().run(&batch);
                    let _ = reply.try_send(answer.map_err(refusal));
                }
                Some(Trick::Error(number)) => {
                    let _ = reply.try_send(Err(refusal(number)));
                }
                Some(Trick::Finds) => {
                    fake.borrow_mut().run(&batch).unwrap();
                    let Answer::Counts(asked) = &batch.answer else {
                        panic!("{batch:?} counts nothing");
                    };
                    let all: Vec<_> = (0..asked.len())
                        .map(|at| if at == 0 { "3" } else { "0" })
                        .collect();
                    let _ = reply.try_send(Ok(rows(&[&all])));
                }
                Some(Trick::Stop) => {
                    page.update(cx, |page, cx| page.stop(cx));
                    assert!(fake.borrow().links[at].0.sent.query_cancelled());
                    // It says so when the server has undone it.
                    let _ = reply.try_send(Err(Message {
                        text: "Cancelled".into(),
                        number: 0,
                        ..refusal(0)
                    }));
                }
                Some(Trick::Lost) => {
                    let problem = Problem {
                        kind: ProblemKind::Unreachable,
                        detail: "gone".into(),
                    };
                    let _ = fake.borrow().links[at]
                        .0
                        .events
                        .try_send(Event::Lost(problem));
                    drop(reply);
                }
                Some(Trick::Hang) => {
                    std::mem::forget(reply);
                    cx.run_until_parked();
                    return;
                }
            }
            cx.run_until_parked();
        }
        if !any {
            return;
        }
    }
}

/// What the page, the explorer and the rest ask by themselves.
fn answer_page(fake: &mut Fake, at: usize, sql: String) -> ResultSet {
    if let Some(name) = after(&sql, "USE ") {
        fake.links[at].1 = name.into();
        return ResultSet::default();
    }
    let answer = if sql == databases_query() {
        let names = fake.names().into_iter().map(|name| [name]);
        let all: Vec<_> = names.collect();
        let all: Vec<&[&str]> = all.iter().map(<[&str; 1]>::as_slice).collect();
        named(&["name"], &all)
    } else if sql == default_paths_query() {
        named(
            &["data", "log", "backup", "now"],
            &[&["D:\\", "D:\\", "D:\\copias", ""]],
        )
    } else {
        ResultSet::default()
    };
    fake.asked.push(sql);
    answer
}

fn place(page: &Entity<Anonymizer>, cx: &VisualTestContext) -> Place {
    page.read_with(cx, |page, _| page.place)
}

/// Opens the page on the backup, and reads it.
fn read_backup(
    view: &Entity<DatabaseView>,
    fake: &Shared,
    cx: &mut VisualTestContext,
) -> Entity<Anonymizer> {
    view.update_in(cx, |view, window, cx| {
        view.open_anonymizer(None, window, cx)
    });
    let page = page(view, cx);
    pump(&page, fake, cx);
    page.update_in(cx, |page, window, cx| {
        let path = page.source.path.clone();
        path.update(cx, |path, cx| path.set_value(BAK, window, cx));
    });
    cx.run_until_parked();
    page.update(cx, |page, cx| page.read(cx));
    settle(&page, fake, cx);
    page
}

/// The name that is suggested is asked about after a while.
fn settle(page: &Entity<Anonymizer>, fake: &Shared, cx: &mut VisualTestContext) {
    for _ in 0..3 {
        pump(page, fake, cx);
        cx.executor().advance_clock(Duration::from_secs(1));
    }
    pump(page, fake, cx);
}

fn on(page: &Entity<Anonymizer>, fake: &Shared, cx: &mut VisualTestContext) {
    page.update(cx, |page, cx| page.go_on(cx));
    pump(page, fake, cx);
}

fn with<R>(
    page: &Entity<Anonymizer>,
    cx: &mut VisualTestContext,
    then: impl FnOnce(&mut super::columns::Columns, &Run) -> R,
) -> R {
    page.update(cx, |page, cx| {
        let run = page.engine.as_ref().and_then(Engine::run).unwrap();
        let done = then(page.columns.as_mut().unwrap(), run);
        cx.notify();
        done
    })
}

const CLIENT_NOTES: ColumnId = ColumnId {
    table: 0,
    column: 3,
};
const CALL_NOTES: ColumnId = ColumnId {
    table: 1,
    column: 1,
};
const CITY: ColumnId = ColumnId {
    table: 0,
    column: 2,
};
const NAME: ColumnId = ColumnId {
    table: 0,
    column: 1,
};

fn decide(page: &Entity<Anonymizer>, cx: &mut VisualTestContext) {
    with(page, cx, |columns, run| {
        let empty = Decision::Rule(Rule::Empty);
        columns
            .choices
            .decide(run, &[CLIENT_NOTES, CALL_NOTES], &empty);
    });
    cx.run_until_parked();
}

/// Up to the review.
fn review(
    view: &Entity<DatabaseView>,
    fake: &Shared,
    cx: &mut VisualTestContext,
) -> Entity<Anonymizer> {
    let page = read_backup(view, fake, cx);
    on(&page, fake, cx);
    decide(&page, cx);
    on(&page, fake, cx);
    page
}

fn records(temp: &Temp) -> Vec<PathBuf> {
    let folder = temp.connections().with_file_name("database-anonymize");
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    files.map(|file| file.path()).collect()
}

/// What was decided and saved.
fn kept(temp: &Temp) -> Vec<PathBuf> {
    let folder = temp
        .connections()
        .with_file_name("database-anonymize-columns");
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    files.map(|file| file.path()).collect()
}

/// All that is written on this computer.
fn written(temp: &Temp) -> String {
    let mut folders = vec![temp.connections().parent().unwrap().to_owned()];
    let mut text = String::new();
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).unwrap().flatten() {
            match file.path() {
                path if path.is_dir() => folders.push(path),
                path => text += &String::from_utf8_lossy(&std::fs::read(path).unwrap()),
            }
        }
    }
    text
}

#[gpui_kit::test]
fn each_thing_is_sent_at_its_step_and_not_before(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    view.update_in(cx, |view, window, cx| {
        view.open_anonymizer(None, window, cx)
    });
    let page = page(&view, cx);
    pump(&page, &fake, cx);
    assert!(fake.borrow().ran.is_empty());

    let page = {
        drop(page);
        read_backup(&view, &fake, cx)
    };
    // The same page: it hadn't begun.
    assert_eq!(view.read_with(cx, |view, _| view.anonymizers.len()), 1);
    assert_eq!(fake.borrow().phases(), BTreeSet::from([Phase::Ask]));
    assert!(records(&temp).is_empty());
    assert_eq!(place(&page, cx), Place::Source);
    let name = page.read_with(cx, |page, cx| page.source.name.read(cx).value().to_string());
    // Of the database in the file, and not of the file.
    assert_eq!(name, NEW);
    assert!(cx.debug_bounds("database-anonymize-backup").is_some());

    fake.borrow_mut()
        .tricks
        .push(("The temporary copy, with the real data", Trick::Hang));
    on(&page, &fake, cx);
    // It was written before, and only for this account.
    let [record] = &records(&temp)[..] else {
        panic!("one record");
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(record).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert!(record.exists() && fake.borrow().names() == ["otra", "ventas"]);
    page.update(cx, |page, _| page.busy = false);
    page.update(cx, |page, cx| page.go(cx));
    pump(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Columns);
    use Phase::*;
    assert_eq!(fake.borrow().phases(), BTreeSet::from([Ask, Restore, Read]));

    // Nothing goes on with an undecided column.
    let sent = fake.borrow().ran.len();
    on(&page, &fake, cx);
    with(&page, cx, |columns, run| {
        assert_eq!(columns.choices.counts(run), [2, 1, 3]);
        let keep = Decision::Rule(Rule::Empty);
        columns.choices.decide(run, &[CLIENT_NOTES], &keep);
    });
    on(&page, &fake, cx);
    assert_eq!(
        (fake.borrow().ran.len(), place(&page, cx)),
        (sent, Place::Columns)
    );

    decide(&page, cx);
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Review);
    assert_eq!(
        fake.borrow().phases(),
        BTreeSet::from([Ask, Restore, Read, Lists, Search])
    );
    assert!(!fake.borrow().databases.contains_key(NEW));

    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Done);
    assert_eq!(fake.borrow().names(), ["otra", "ventas", NEW]);
    assert_eq!(fake.borrow().databases[NEW].mark, None);
    assert!(records(&temp).is_empty());
    // With the run went its samples.
    page.read_with(cx, |page, _| {
        assert!(page.engine.is_none() && page.columns.is_none() && page.review.is_none());
        let text = page.finished.as_ref().unwrap().text("ana");
        assert!(text.contains(NEW) && text.contains(BAK) && !text.contains(SECRET));
        // What was checked, what wasn't, and when.
        assert!(text.contains("without how many times an equal one is repeated"));
        assert!(text.contains("Before creating the new database, and not again at the end"));
    });
}

/// The columns step, as it opens.
fn columns_step(
    view: &Entity<DatabaseView>,
    fake: &Shared,
    cx: &mut VisualTestContext,
) -> Entity<Anonymizer> {
    let page = read_backup(view, fake, cx);
    on(&page, fake, cx);
    assert_eq!(place(&page, cx), Place::Columns);
    page
}

/// The undecided ones, the ones that change and the ones that stay.
fn counts(page: &Entity<Anonymizer>, cx: &mut VisualTestContext) -> [usize; 3] {
    with(page, cx, |columns, run| columns.choices.counts(run))
}

fn rule(page: &Entity<Anonymizer>, cx: &mut VisualTestContext, id: ColumnId) -> Option<Rule> {
    with(page, cx, |columns, run| match columns.choices.of(run, id) {
        Some(Decision::Rule(rule)) => Some(*rule),
        Some(Decision::Fixed(_)) => Some(Rule::Fixed),
        None => None,
    })
}

fn search(page: &Entity<Anonymizer>, cx: &mut VisualTestContext, text: &'static str) {
    page.update_in(cx, |page, window, cx| {
        let search = page.columns.as_ref().unwrap().search.clone().unwrap();
        search.update(cx, |search, cx| {
            search.set_value("", window, cx);
            search.focus(window, cx);
        });
    });
    cx.simulate_input(text);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_check_says_whether_the_column_changes(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = columns_step(&view, &fake, cx);
    // All are in one list: the ones that change, the ones that stay and the
    // ones nobody decided.
    assert_eq!(counts(&page, cx), [2, 1, 3]);
    let check = "database-anonymize-check-clientes.Nombre";
    click(cx, check);
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Keep));
    assert_eq!(counts(&page, cx), [2, 0, 4]);
    click(cx, check);
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Name));
    // An undecided one takes its suggested way.
    click(cx, "database-anonymize-check-clientes.Notas");
    assert_eq!(rule(&page, cx, CLIENT_NOTES), Some(Rule::Empty));
    assert_eq!(rule(&page, cx, CALL_NOTES), None);
    // Checked again, one that was given another way keeps it.
    with(&page, cx, |columns, run| {
        let given = Decision::Rule(Rule::Company);
        columns.choices.decide(run, &[NAME], &given);
    });
    click(cx, "database-anonymize-table-0-0");
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Company));
}

#[gpui_kit::test]
fn a_tables_check_and_the_headers_are_of_all_of_theirs(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = columns_step(&view, &fake, cx);
    let (table, all) = (
        "database-anonymize-table-0-0",
        "database-anonymize-select-all",
    );
    let some = |cx: &mut VisualTestContext| {
        let of = |selector| cx.debug_bounds(selector).is_some();
        [
            "database-anonymize-table-0-0-some",
            "database-anonymize-select-all-some",
        ]
        .map(of)
    };
    assert_eq!(some(cx), [true, true]);
    // With some of them, it checks the others.
    click(cx, table);
    assert_eq!((counts(&page, cx), some(cx)), ([1, 4, 1], [false, true]));
    click(cx, table);
    assert_eq!((counts(&page, cx), some(cx)), ([1, 0, 5], [false, true]));
    click(cx, all);
    assert_eq!((counts(&page, cx), some(cx)), ([0, 6, 0], [false, false]));
    assert_eq!(rule(&page, cx, CALL_NOTES), Some(Rule::Empty));
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Name));
    click(cx, all);
    assert_eq!((counts(&page, cx), some(cx)), ([0, 0, 6], [false, false]));

    // With a filter, only the ones it shows.
    search(&page, cx, "notas");
    click(cx, all);
    assert_eq!(counts(&page, cx), [0, 2, 4]);
    search(&page, cx, "llamadas.notas");
    click(cx, all);
    assert_eq!(counts(&page, cx), [0, 1, 5]);
    assert_eq!(rule(&page, cx, CLIENT_NOTES), Some(Rule::Empty));
    search(&page, cx, "nada de esto");
    assert!(cx.debug_bounds(all).is_none());
}

#[gpui_kit::test]
fn the_headers_check_is_one_stop_before_the_list(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = columns_step(&view, &fake, cx);
    page.update_in(cx, |page, window, cx| {
        let focus = page.columns.as_ref().unwrap().focus.clone();
        window.focus(&focus, cx);
    });
    // A check is pressed when the key goes up.
    let space = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("space");
        let keystroke = gpui::Keystroke::parse("space").unwrap();
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
    };
    cx.simulate_keystrokes("down shift-tab");
    space(cx);
    assert_eq!(counts(&page, cx), [0, 6, 0]);
    // It stays there: another press is its own, and not of a row.
    space(cx);
    assert_eq!(counts(&page, cx), [0, 0, 6]);
    cx.simulate_keystrokes("tab");
    space(cx);
    assert_eq!(counts(&page, cx), [0, 4, 2]);
}

#[gpui_kit::test]
fn the_arrows_and_the_space_bar_check_without_the_mouse(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = columns_step(&view, &fake, cx);
    view.update_in(cx, |view, window, cx| view.focus_anonymizer(window, cx));
    // The table, its first column and the second.
    cx.simulate_keystrokes("down down down space");
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Keep));
    // Its detail isn't a place to stop.
    cx.simulate_keystrokes("right");
    assert!(cx.debug_bounds("database-anonymize-detail").is_some());
    cx.simulate_keystrokes("down space");
    assert_eq!(rule(&page, cx, CITY), Some(Rule::Number));
    cx.simulate_keystrokes("up left");
    assert!(cx.debug_bounds("database-anonymize-detail").is_none());
    cx.simulate_keystrokes("up up up up space");
    assert_eq!(counts(&page, cx), [1, 4, 1]);
    // In the field, a space is a space.
    page.update_in(cx, |page, window, cx| {
        let search = page.columns.as_ref().unwrap().search.clone().unwrap();
        search.update(cx, |search, cx| search.focus(window, cx));
    });
    cx.simulate_keystrokes("down space");
    assert_eq!(counts(&page, cx), [1, 4, 1]);
}

#[gpui_kit::test]
fn a_personal_column_that_is_unchecked_has_to_be_marked_in_the_review(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = columns_step(&view, &fake, cx);
    click(cx, "database-anonymize-select-all");
    click(cx, "database-anonymize-select-all");
    // It is allowed, and said before going on.
    assert!(cx.debug_bounds("database-anonymize-personal").is_some());
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Review);
    page.read_with(cx, |page, _| {
        let found = page.review.as_ref().unwrap().found(0).unwrap();
        let places: Vec<_> = found.iter().map(|(one, _)| &*one.place).collect();
        // Not the ones that were proposed to stay.
        let expected = [
            "[dbo].[clientes].[Nombre]",
            "[dbo].[clientes].[Notas]",
            "[dbo].[llamadas].[Notas]",
        ];
        assert_eq!(places, expected);
    });
    // Nothing starts without the mark.
    let sent = fake.borrow().ran.len();
    on(&page, &fake, cx);
    assert_eq!(
        (fake.borrow().ran.len(), place(&page, cx)),
        (sent, Place::Review)
    );
    // Decided again, they are asked; left as they are, marked again.
    click(cx, "database-anonymize-again-0");
    assert_eq!(counts(&page, cx), [3, 0, 3]);
    click(cx, "database-anonymize-select-all");
    click(cx, "database-anonymize-select-all");
    on(&page, &fake, cx);
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Review);
    click(cx, "database-anonymize-found-0");
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Done);
    page.read_with(cx, |page, _| {
        let text = page.finished.as_ref().unwrap().text("ana");
        assert!(text.contains("- dbo.clientes.Nombre: It looks personal"));
    });
}

/// Another page, on the server's own database, up to its columns.
fn live_columns(
    view: &Entity<DatabaseView>,
    fake: &Shared,
    cx: &mut VisualTestContext,
    database: &str,
) -> Entity<Anonymizer> {
    view.update(cx, |view, _| view.anonymizers.clear());
    view.update_in(cx, |view, window, cx| {
        view.open_anonymizer(Some(database.into()), window, cx);
    });
    let page = page(view, cx);
    settle(&page, fake, cx);
    on(&page, fake, cx);
    assert_eq!(place(&page, cx), Place::Columns);
    page
}

fn save(page: &Entity<Anonymizer>, cx: &mut VisualTestContext) {
    page.update(cx, |page, cx| page.save_columns(cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn what_was_decided_comes_back_for_the_same_database(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let first = columns_step(&view, &fake, cx);
    let told = |cx: &mut VisualTestContext| cx.debug_bounds("database-anonymize-kept").is_some();
    assert!(!told(cx));
    click(cx, "database-anonymize-check-clientes.Nombre");
    click(cx, "database-anonymize-check-clientes.Notas");
    save(&first, cx);
    assert!(told(cx));
    let [file] = &kept(&temp)[..] else {
        panic!("one file");
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Neither the server nor the database, and the file's name isn't theirs.
    let text = std::fs::read_to_string(file).unwrap();
    for name in ["SRV", "example", "ventas"] {
        assert!(!text.contains(name) && !file.to_string_lossy().contains(name));
    }

    // The backup's database is the server's with its name, changed since:
    // `Ciudad` has another type, one is new and one is gone.
    fake.borrow_mut().tables = vec![
        (
            "clientes".into(),
            vec![
                ("Id", "int", 4),
                ("Nombre", "nvarchar", 240),
                ("Ciudad", "nvarchar", 80),
                ("Notas", "nvarchar", 400),
                ("Zona", "nvarchar", 60),
            ],
        ),
        ("llamadas".into(), vec![("Id", "int", 4)]),
    ];
    let page = live_columns(&view, &fake, cx, "ventas");
    assert!(told(cx));
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Keep));
    assert_eq!(rule(&page, cx, CLIENT_NOTES), Some(Rule::Empty));
    with(&page, cx, |columns, _| {
        let fit = columns.kept.fit.as_ref().unwrap();
        let new = ColumnId {
            table: 0,
            column: 4,
        };
        assert_eq!((&fit.new[..], &fit.changed[..]), (&[new][..], &[CITY][..]));
        assert_eq!(fit.gone, 1);
    });
    // They have a list of their own.
    click(cx, "database-anonymize-tab-5");
    for (column, there) in [("Zona", true), ("Ciudad", true), ("Notas", false)] {
        let selector = format!("database-anonymize-column-clientes.{column}");
        let drawn = cx.debug_bounds(Box::leak(selector.into_boxed_str()));
        assert_eq!(drawn.is_some(), there, "{column}");
    }

    // It skips nothing: `Nombre` stays, and has to be marked again.
    on(&page, &fake, cx);
    let sent = fake.borrow().ran.len();
    on(&page, &fake, cx);
    assert_eq!(
        (fake.borrow().ran.len(), place(&page, cx)),
        (sent, Place::Review)
    );

    // Another database has its own.
    fake.borrow_mut().databases.get_mut("otra").unwrap().mark = None;
    live_columns(&view, &fake, cx, "otra");
    assert!(!told(cx));

    // Forgotten, what is decided stays in the page, and the next begins anew.
    let page = live_columns(&view, &fake, cx, "ventas");
    page.update(cx, |page, cx| page.forget_columns(cx));
    cx.run_until_parked();
    assert!(!told(cx) && kept(&temp).is_empty());
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Keep));
    let page = live_columns(&view, &fake, cx, "ventas");
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Name));
}

#[gpui_kit::test]
fn a_fixed_text_is_never_saved_and_its_column_says_so(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = columns_step(&view, &fake, cx);
    with(&page, cx, |columns, run| {
        let empty = Decision::Rule(Rule::Empty);
        columns.choices.decide(run, &[CALL_NOTES], &empty);
        let fixed = Decision::Fixed("TEXTOFIJO".into());
        columns.choices.decide(run, &[CLIENT_NOTES], &fixed);
    });
    let has = |temp: &Temp| {
        let text = std::fs::read_to_string(&kept(temp)[0]).unwrap();
        assert!(text.contains(r#""way":"fixed""#));
        text.contains("TEXTOFIJO")
    };
    save(&page, cx);
    assert!(!has(&temp));
    // Nor when nothing was found of it.
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Review);
    click(cx, "database-anonymize-keep");
    assert!(!has(&temp));
    // Saved again without writing it, it goes on being one.
    for _ in 0..2 {
        let page = live_columns(&view, &fake, cx, "ventas");
        assert_eq!(rule(&page, cx, CLIENT_NOTES), None);
        assert_eq!(rule(&page, cx, CALL_NOTES), Some(Rule::Empty));
        assert!(
            cx.debug_bounds("database-anonymize-unwritten-clientes.Notas")
                .is_some()
        );
        save(&page, cx);
        assert!(!has(&temp));
    }
}

#[gpui_kit::test]
fn what_nobody_decided_is_undecided_however_many_times_it_is_saved(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = columns_step(&view, &fake, cx);
    assert_eq!(rule(&page, cx, CITY), Some(Rule::Keep));
    // It was proposed to stay, and something was found in it.
    with(&page, cx, |columns, run| {
        let found = gentle_core::sql::anonymize::script::Problem {
            trouble: Trouble::RealValue,
            place: String::new(),
            columns: vec![CITY],
        };
        columns.ask_again(run, &[(found, 3)]);
    });
    save(&page, cx);
    for _ in 0..2 {
        let page = live_columns(&view, &fake, cx, "ventas");
        assert_eq!(rule(&page, cx, CITY), None);
        save(&page, cx);
    }
}

#[gpui_kit::test]
fn a_column_that_goes_with_another_now_is_told_apart(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = columns_step(&view, &fake, cx);
    with(&page, cx, |columns, run| {
        let (empty, company) = (Decision::Rule(Rule::Empty), Decision::Rule(Rule::Company));
        columns.choices.decide(run, &[CLIENT_NOTES], &empty);
        columns.choices.decide(run, &[CALL_NOTES], &company);
    });
    save(&page, cx);
    fake.borrow_mut().keys = vec![["llamadas", "Notas", "clientes", "Notas"]];
    let page = live_columns(&view, &fake, cx, "ventas");
    assert_eq!(rule(&page, cx, CALL_NOTES), Some(Rule::Empty));
    with(&page, cx, |columns, _| {
        assert_eq!(columns.kept.fit.as_ref().unwrap().tied, [CALL_NOTES]);
    });
    click(cx, "database-anonymize-tab-5");
    for (selector, there) in [
        ("database-anonymize-news-llamadas.Notas", true),
        ("database-anonymize-column-clientes.Notas", false),
    ] {
        assert_eq!(cx.debug_bounds(selector).is_some(), there, "{selector}");
    }
}

#[gpui_kit::test]
fn a_saved_file_that_cannot_be_read_is_told_and_is_not_in_the_way(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let mut page = columns_step(&view, &fake, cx);
    save(&page, cx);
    let file = kept(&temp).remove(0);
    let good = std::fs::read_to_string(&file).unwrap();
    // As good, and too long.
    let long = format!("{good}{}", " ".repeat(4 << 20));
    for bad in ["{\"day\":", &long] {
        std::fs::write(&file, bad).unwrap();
        page = live_columns(&view, &fake, cx, "ventas");
        assert!(cx.debug_bounds("database-anonymize-kept").is_some());
        with(&page, cx, |columns, _| {
            assert!(matches!(columns.kept.file, super::kept::File::Unread));
        });
        assert_eq!(counts(&page, cx), [2, 1, 3]);
    }
    decide(&page, cx);
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Review);
    save(&page, cx);
    let page = live_columns(&view, &fake, cx, "ventas");
    assert_eq!(counts(&page, cx), [0, 3, 3]);
}

#[gpui_kit::test]
fn the_saved_one_is_read_again_to_be_used(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = columns_step(&view, &fake, cx);
    save(&page, cx);
    let file = kept(&temp).remove(0);
    // Another window saves another one.
    let text = std::fs::read_to_string(&file).unwrap();
    let other = text.replace(r#""way":"name""#, r#""way":"company""#);
    std::fs::write(&file, other).unwrap();
    page.update(cx, |page, cx| page.use_kept(cx));
    cx.run_until_parked();
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Company));
    // And then forgets it: what is decided stays.
    std::fs::remove_file(&file).unwrap();
    page.update(cx, |page, cx| page.use_kept(cx));
    cx.run_until_parked();
    assert_eq!(rule(&page, cx, NAME), Some(Rule::Company));
    with(&page, cx, |columns, _| {
        assert!(matches!(columns.kept.file, super::kept::File::Missing));
    });
    assert!(cx.debug_bounds("database-anonymize-kept").is_some());
}

#[gpui_kit::test]
fn a_filter_draws_each_table_once_with_all_of_its_columns(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    for (_, columns) in &mut fake.borrow_mut().tables {
        columns.push(("Zona", "nvarchar", 60));
    }
    let page = columns_step(&view, &fake, cx);
    // `Id`, `Ciudad` and `Zona`, and the other's `Id` and `Zona`.
    click(cx, "database-anonymize-tab-3");
    let tables = with(&page, cx, |columns, _| columns.tables());
    assert_eq!(tables, [(0, 3), (1, 2)]);
}

#[gpui_kit::test]
fn the_personal_ones_left_real_are_counted_in_every_filter(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    columns_step(&view, &fake, cx);
    click(cx, "database-anonymize-check-clientes.Nombre");
    let told =
        |cx: &mut VisualTestContext| cx.debug_bounds("database-anonymize-personal").is_some();
    // What is offered of the others doesn't take its place.
    click(cx, "database-anonymize-check-clientes.Notas");
    assert!(cx.debug_bounds("database-anonymize-same").is_some());
    assert!(told(cx));
    for tab in [0, 1, 2, 3, 4] {
        let tab = format!("database-anonymize-tab-{tab}");
        click(cx, Box::leak(tab.into_boxed_str()));
        assert!(told(cx));
    }
}

#[gpui_kit::test]
fn production_has_to_be_agreed_to(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, true);
    let page = read_backup(&view, &fake, cx);
    on(&page, &fake, cx);
    assert_eq!(fake.borrow().phases(), BTreeSet::from([Phase::Ask]));
    click(cx, "database-anonymize-here");
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Columns);
}

#[gpui_kit::test]
fn a_database_is_read_from_its_snapshot(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    view.update_in(cx, |view, window, cx| {
        view.open_anonymizer(Some("ventas".into()), window, cx);
    });
    let page = page(&view, cx);
    settle(&page, &fake, cx);
    assert_eq!(fake.borrow().names(), ["otra", "ventas"]);
    on(&page, &fake, cx);
    assert_eq!(fake.borrow().names().len(), 4);
    decide(&page, cx);
    on(&page, &fake, cx);
    on(&page, &fake, cx);
    assert_eq!(fake.borrow().names(), ["otra", "ventas", NEW]);
    // There is no backup to remind of.
    assert!(cx.debug_bounds("database-anonymize-done").is_some());
    assert!(cx.debug_bounds("database-anonymize-backup-left").is_none());
}

#[gpui_kit::test]
fn what_is_found_has_to_be_read_or_decided_again(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let finds = ("Real values in what stays as it is", Trick::Finds);
    fake.borrow_mut().tricks.push(finds);
    let page = review(&view, &fake, cx);
    assert_eq!(place(&page, cx), Place::Review);
    let sent = fake.borrow().ran.len();
    on(&page, &fake, cx);
    assert_eq!(
        (fake.borrow().ran.len(), place(&page, cx)),
        (sent, Place::Review)
    );

    // Decided again: it is asked with what was found.
    click(cx, "database-anonymize-again-0");
    assert_eq!(place(&page, cx), Place::Columns);
    with(&page, cx, |columns, run| {
        assert_eq!(columns.choices.counts(run)[0], 1);
        assert_eq!(
            columns.choices.troubles.values().next().unwrap()[0],
            (Trouble::RealValue, 3)
        );
        let all = columns.choices.asked.clone();
        let again: Vec<_> = (all.into_iter())
            .filter(|id| columns.choices.of(run, *id).is_none())
            .collect();
        columns
            .choices
            .decide(run, &again, &Decision::Rule(Rule::Keep));
    });
    fake.borrow_mut().tricks.push(finds);
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Review);
    click(cx, "database-anonymize-found-0");
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Done);
    page.read_with(cx, |page, _| {
        assert_eq!(page.finished.as_ref().unwrap().report.accepted.len(), 1);
    });
}

#[gpui_kit::test]
fn no_matches_is_not_said_when_the_code_has_one(cx: &mut TestAppContext) {
    for finds in [false, true] {
        let temp = Temp::new();
        let (view, cx, fake) = connect(cx, &temp, false);
        if finds {
            let code = ("Real values written in the code", Trick::Finds);
            fake.borrow_mut().tricks.push(code);
        }
        let page = read_backup(&view, &fake, cx);
        on(&page, &fake, cx);
        decide(&page, cx);
        // The only code there is to be copied.
        click(cx, "database-anonymize-tab-4");
        click(cx, "database-anonymize-include-0");
        on(&page, &fake, cx);
        let said =
            |cx: &mut VisualTestContext| cx.debug_bounds("database-anonymize-no-matches").is_some();
        assert_eq!((place(&page, cx), said(cx)), (Place::Review, !finds));
        if finds {
            click(cx, "database-anonymize-found-0");
        }
        on(&page, &fake, cx);
        assert_eq!((place(&page, cx), said(cx)), (Place::Done, !finds));
    }
}

/// The databases of the run that are there.
fn left(fake: &Shared) -> Vec<String> {
    let fake = fake.borrow();
    let names = fake.names().into_iter();
    names
        .filter(|name| !["otra", "ventas"].contains(name))
        .map(str::to_owned)
        .collect()
}

#[gpui_kit::test]
fn a_cut_at_each_phase_shows_what_is_left_and_cleans_by_proof(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let phases = [
        ("The temporary copy, with the real data", 0),
        ("The columns", 1),
        ("List of values", 1),
        ("Real values to look for", 1),
        ("The new database, closed to others", 1),
        ("Table", 2),
        ("Rows", 2),
        ("All the rows", 2),
        ("With the real data", 2),
        ("Open to everyone", 1),
    ];
    for trick in [Trick::Error(8_114), Trick::Stop, Trick::Lost] {
        for (purpose, there) in phases {
            let what = format!("{purpose} {trick:?}");
            fake.borrow_mut().tricks = vec![(purpose, trick)];
            fake.borrow_mut().ran.clear();
            let before = fake.borrow().databases.clone();
            let page = read_backup(&view, &fake, cx);
            on(&page, &fake, cx);
            if page.read_with(cx, |page, _| page.columns.is_some()) {
                decide(&page, cx);
                on(&page, &fake, cx);
                on(&page, &fake, cx);
            }
            assert!(fake.borrow().tricks.is_empty(), "{what}");
            assert_eq!(left(&fake).len(), there, "{what}");
            if there > 0 {
                // It waits, and dropped nothing.
                let shown = page.read_with(cx, |page, _| {
                    let left = page.left.as_ref().unwrap_or_else(|| panic!("{what}"));
                    left.remains.len()
                });
                assert_eq!(shown, there, "{what}");
                let drops = usize::from(purpose == "Open to everyone");
                assert_eq!(fake.borrow().drops(), drops, "{what}");
                assert_eq!(records(&temp).len(), 1, "{what}");
                click(cx, "database-anonymize-clean");
                pump(&page, &fake, cx);
            }
            assert!(
                cx.debug_bounds("database-anonymize-gone").is_some(),
                "{what}"
            );
            assert_eq!(fake.borrow().databases, before, "{what}");
            assert!(records(&temp).is_empty(), "{what}");
            assert!(!written(&temp).contains(SECRET), "{what}");
            page.update(cx, |page, cx| page.close(cx));
            cx.run_until_parked();
            assert!(view.read_with(cx, |view, _| view.anonymizers.is_empty()));
        }
    }
}

#[gpui_kit::test]
fn a_cut_while_filling_starts_again_with_the_same_decisions(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    fake.borrow_mut().tricks.push(("Rows", Trick::Lost));
    let page = review(&view, &fake, cx);
    on(&page, &fake, cx);
    let lists = |fake: &Shared| {
        let fake = fake.borrow();
        fake.ran
            .iter()
            .filter(|(phase, ..)| *phase == Phase::Lists)
            .count()
    };
    let before = lists(&fake);
    click(cx, "database-anonymize-retry");
    pump(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Done);
    assert_eq!(lists(&fake), before);
    assert_eq!(left(&fake), [NEW]);
}

#[gpui_kit::test]
fn a_run_left_behind_is_told_on_the_next_connection(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = review(&view, &fake, cx);
    drop(page);
    // As if the app died.
    view.update(cx, |view, _| view.anonymizers.clear());
    cx.run_until_parked();
    assert_eq!((records(&temp).len(), left(&fake).len()), (1, 1));

    // Another server has nothing to do with it.
    fake.borrow_mut().name = "OTHER";
    let again = |cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, cx| view.look_for_left(window, cx));
        cx.run_until_parked();
        let page = view.read_with(cx, |view, _| view.anonymizers[0].page.clone());
        pump(&page, &fake, cx);
    };
    again(cx);
    assert!(view.read_with(cx, |view, _| view.anonymizers.is_empty()));
    assert_eq!(records(&temp).len(), 1);

    fake.borrow_mut().name = "SRV";
    again(cx);
    let id = view.read_with(cx, |view, cx| view.anonymizer_tabs(cx)[0]);
    view.update_in(cx, |view, window, cx| view.show_page(id, window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("database-anonymize-remains").is_some());
    assert_eq!(left(&fake).len(), 1);
    // While it is here, it isn't looked for again.
    view.update_in(cx, |view, window, cx| view.look_for_left(window, cx));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |view, _| view.anonymizers.len()), 1);

    let shown = self::page(&view, cx);
    click(cx, "database-anonymize-clean");
    pump(&shown, &fake, cx);
    assert!(left(&fake).is_empty() && records(&temp).is_empty());
}

#[gpui_kit::test]
fn what_has_no_proof_is_dropped_only_by_its_name(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = read_backup(&view, &fake, cx);
    fake.borrow_mut()
        .tricks
        .push(("The temporary copy, with the real data", Trick::Hang));
    on(&page, &fake, cx);
    // It is there and has no mark, and nobody knows which one it is.
    let name = page.read_with(cx, |page, _| {
        page.record.as_ref().unwrap().copy.name.clone()
    });
    fake.borrow_mut().add(&name, None, None);
    page.update(cx, |page, _| page.busy = false);
    page.update(cx, |page, cx| page.stop(cx));
    pump(&page, &fake, cx);
    assert!(cx.debug_bounds("database-anonymize-clean").is_none());
    let drop = |page: &Entity<Anonymizer>, name: String, cx: &mut VisualTestContext| {
        page.update_in(cx, |page, window, cx| {
            let input = page.written.clone();
            input.update(cx, |input, cx| input.set_value(name, window, cx));
        });
        cx.run_until_parked();
        click(cx, "database-anonymize-drop-0");
        pump(page, &fake, cx);
    };
    drop(&page, "ventas".into(), cx);
    assert_eq!(left(&fake), [name.as_str()]);
    drop(&page, name, cx);
    assert!(left(&fake).is_empty() && records(&temp).is_empty());
}

#[gpui_kit::test]
fn leaving_it_asks_first_and_offers_to_clean(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    // With nothing made, its tab just closes.
    let page = read_backup(&view, &fake, cx);
    click(cx, "database-anonymize-close-0");
    assert!(!asks(cx) && view.read_with(cx, |view, _| view.anonymizers.is_empty()));
    drop(page);

    let page = review(&view, &fake, cx);
    // The run goes on with another tab shown.
    view.update_in(cx, |view, window, cx| view.show_query(0, window, cx));
    cx.run_until_parked();
    click(cx, "database-anonymize-close-0");
    assert!(asks(cx) && left(&fake).len() == 1);
    click(cx, "database-anonymize-ask-back");
    assert!(!asks(cx) && left(&fake).len() == 1);

    disconnect(&view, cx);
    assert!(asks(cx));
    click(cx, "database-anonymize-ask-yes");
    pump(&page, &fake, cx);
    assert!(left(&fake).is_empty() && records(&temp).is_empty());
    assert!(!view.read_with(cx, |view, _| view.link.is_on()));
}

#[gpui_kit::test]
fn leaving_it_there_keeps_its_record(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = review(&view, &fake, cx);
    click(cx, "database-anonymize-close-0");
    click(cx, "database-anonymize-ask-clean");
    click(cx, "database-anonymize-ask-yes");
    pump(&page, &fake, cx);
    assert!(view.read_with(cx, |view, _| view.anonymizers.is_empty()));
    assert_eq!((left(&fake).len(), records(&temp).len()), (1, 1));
}

#[gpui_kit::test]
fn quitting_says_what_is_left_and_cleans_it(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let screen = cx.update(|window, cx| {
        let saved = Default::default();
        crate::features::database::tests::screen(
            temp.connections().parent().unwrap(),
            &saved,
            window,
            cx,
        )
    });
    let up = Rc::new(RefCell::new(false));
    let quit = |cx: &mut VisualTestContext| {
        let (screen, up) = (screen.clone(), up.clone());
        cx.update(|window, cx| {
            let asking = move |now: bool, _: &mut App| *up.borrow_mut() = now;
            ask_to_quit(&screen, None, Rc::new(asking), window, cx)
        })
    };
    assert!(!quit(cx));
    let page = review(&view, &fake, cx);
    // The screen of this page.
    screen.update(cx, |screen, _| screen.put_view(view.clone()));
    assert!(quit(cx));
    cx.run_until_parked();
    assert!(asks(cx) && *up.borrow());
    click(cx, "database-anonymize-ask-back");
    assert_eq!(left(&fake).len(), 1);
    assert!(!*up.borrow());
    // Leaving it there is said of it, and not of one that began behind the
    // question.
    assert!(quit(cx));
    cx.run_until_parked();
    let behind = review(&view, &fake, cx);
    click(cx, "database-anonymize-ask-clean");
    click(cx, "database-anonymize-ask-yes");
    assert!(asks(cx) && *up.borrow());
    click(cx, "database-anonymize-ask-back");
    behind.update(cx, |page, cx| _ = page.end(true, true, cx));
    pump(&behind, &fake, cx);
    assert_eq!(left(&fake).len(), 1);
    assert!(quit(cx));
    cx.run_until_parked();
    // Another run begins while the first is cleaned: it is asked about too.
    let other = another_while_it_cleans(&page, &view, &fake, cx);
    assert!(asks(cx) && *up.borrow() && left(&fake).len() == 1);
    click(cx, "database-anonymize-ask-yes");
    pump(&other, &fake, cx);
    assert!(!asks(cx) && !*up.borrow());
    assert!(left(&fake).is_empty() && records(&temp).is_empty());
}

/// Says yes to the question about `page`, whose cleaning is slow, and gets
/// another run to its review before it ends.
fn another_while_it_cleans(
    page: &Entity<Anonymizer>,
    view: &Entity<DatabaseView>,
    fake: &Shared,
    cx: &mut VisualTestContext,
) -> Entity<Anonymizer> {
    fake.borrow_mut()
        .tricks
        .push(("With the real data", Trick::Hang));
    click(cx, "database-anonymize-ask-yes");
    pump(page, fake, cx);
    let other = review(view, fake, cx);
    assert!(!asks(cx) && left(fake).len() == 2);
    page.update(cx, |page, _| page.busy = false);
    page.update(cx, |page, cx| page.go(cx));
    pump(page, fake, cx);
    other
}

#[gpui_kit::test]
fn a_run_begun_while_another_is_cleaned_is_asked_about_too(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = review(&view, &fake, cx);
    disconnect(&view, cx);
    let other = another_while_it_cleans(&page, &view, &fake, cx);
    assert!(asks(cx) && left(&fake).len() == 1);
    assert!(view.read_with(cx, |view, _| view.link.is_on()));
    click(cx, "database-anonymize-ask-yes");
    pump(&other, &fake, cx);
    assert!(left(&fake).is_empty() && records(&temp).is_empty());
    assert!(!asks(cx) && !view.read_with(cx, |view, _| view.link.is_on()));
}

#[gpui_kit::test]
fn what_cannot_be_seen_is_told_and_keeps_its_record(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    drop(review(&view, &fake, cx));
    view.update(cx, |view, _| view.anonymizers.clear());
    fake.borrow_mut().sees = false;
    view.update_in(cx, |view, window, cx| view.look_for_left(window, cx));
    cx.run_until_parked();
    let page = page(&view, cx);
    pump(&page, &fake, cx);
    let tabs = view.read_with(cx, |view, cx| view.anonymizer_tabs(cx));
    let [id] = tabs[..] else {
        panic!("it isn't told: {tabs:?}");
    };
    view.update_in(cx, |view, window, cx| view.show_page(id, window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("database-anonymize-remains").is_some());
    for offered in ["clean", "drop-0", "written", "gone"] {
        let offered = ["database-anonymize-", offered].concat();
        assert!(cx.debug_bounds(Box::leak(offered.into())).is_none());
    }
    click(cx, "database-anonymize-leave");
    pump(&page, &fake, cx);
    assert_eq!((records(&temp).len(), left(&fake).len()), (1, 1));
}

#[gpui_kit::test]
fn the_script_is_only_read_in_the_page(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    review(&view, &fake, cx);
    assert!(cx.debug_bounds("database-anonymize-script").is_some());
    assert!(cx.debug_bounds("database-anonymize-to-editor").is_none());
}

#[gpui_kit::test]
fn the_keyboard_goes_by_the_tabs_as_they_are_drawn(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _fake) = connect(cx, &temp, false);
    view.update_in(cx, |view, window, cx| {
        view.open_activity(window, cx);
        view.open_properties("ventas".into(), window, cx);
        view.open_anonymizer(None, window, cx);
        view.show_query(0, window, cx);
    });
    cx.run_until_parked();
    let mut drawn = view.read_with(cx, |view, _| {
        vec![
            ("database-activity-0", view.activity.as_ref().unwrap().id),
            ("database-properties-0", view.properties[0].id),
            ("database-anonymize-0", view.anonymizers[0].id),
        ]
    });
    drawn.sort_by_key(|(tab, _)| cx.debug_bounds(tab).unwrap().left());
    let drawn: Vec<_> = drawn.into_iter().map(|(_, id)| Some(id)).collect();
    for (forward, pages) in [
        (true, drawn.clone()),
        (false, drawn.into_iter().rev().collect()),
    ] {
        for page in pages.into_iter().chain([None]) {
            view.update_in(cx, |view, window, cx| {
                view.cycle_query(forward, window, cx);
            });
            assert_eq!(view.read_with(cx, |view, _| view.shown_page), page);
        }
    }
}

#[gpui_kit::test]
fn no_value_gets_out_of_the_page(cx: &mut TestAppContext) {
    use gentle_core::sql::agent::Request;
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = review(&view, &fake, cx);
    page.update(cx, |page, cx| page.back(None, cx));
    with(&page, cx, |columns, run| {
        // They are there, and the page has them drawn.
        let sample = run.tables()[0].columns[1].sample.values();
        assert!(sample[0].contains(SECRET));
        columns.show(run, Tab::Change);
        let fixed = Decision::Fixed("TEXTOFIJO".into());
        columns.choices.decide(run, &[CITY], &fixed);
    });
    cx.run_until_parked();
    // What is saved of it has names, and neither a value nor a text.
    save(&page, cx);
    assert!(written(&temp).contains("Ciudad") && !written(&temp).contains("TEXTOFIJO"));
    for debug in [
        format!(
            "{:?}",
            page.read_with(cx, |page, _| page.engine.as_ref().unwrap().step())
        ),
        page.read_with(cx, |page, _| {
            let run = page.engine.as_ref().and_then(Engine::run).unwrap();
            format!("{run:?} {:?} {:?}", run.tables(), run.decisions())
        }),
        written(&temp),
    ] {
        assert!(!debug.contains(SECRET), "{debug}");
    }
    // The assistant reads the query behind it, and knows nothing of the page.
    let told = cx.update(|window, cx| {
        crate::features::database::agent::read_for_test(&view, Request::Screen, window, cx)
    });
    let told = told.unwrap();
    assert!(
        !told.contains(SECRET) && !told.contains("TEXTOFIJO"),
        "{told}"
    );
    assert!(!told.to_lowercase().contains("anon"), "{told}");

    // The script has the fixed text, and no value.
    on(&page, &fake, cx);
    page.read_with(cx, |page, _| {
        let text = page.review.as_ref().unwrap().text();
        assert!(text.contains("TEXTOFIJO") && !text.contains(SECRET));
    });
    save(&page, cx);
    assert!(!written(&temp).contains("TEXTOFIJO") && !written(&temp).contains(SECRET));
    // An error's words are for the page, and go with what comes next.
    fake.borrow_mut().tricks.push(("Rows", Trick::Error(2_628)));
    on(&page, &fake, cx);
    page.read_with(cx, |page, _| {
        assert!(page.said.as_ref().unwrap().contains(SECRET));
        let (why, more) = words::why(page.why().unwrap());
        assert!(why.contains("2628") && !why.contains(SECRET) && !more.contains(SECRET));
    });
    assert!(!written(&temp).contains(SECRET));
    click(cx, "database-anonymize-clean");
    page.read_with(cx, |page, _| assert!(page.said.is_none()));
}

#[gpui_kit::test]
fn a_choice_is_offered_to_the_ones_with_the_same_name(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = read_backup(&view, &fake, cx);
    on(&page, &fake, cx);
    with(&page, cx, |columns, run| {
        columns
            .choices
            .decide(run, &[CLIENT_NOTES], &Decision::Rule(Rule::Empty));
        let offer = columns.choices.offer(run, CLIENT_NOTES).unwrap();
        assert_eq!(
            (&*offer.name, &offer.columns[..]),
            ("Notas", &[CALL_NOTES][..])
        );
        // A fixed text is cut to what fits, and without one it isn't decided.
        columns
            .choices
            .decide(run, &[CITY], &Decision::Fixed("x".repeat(50)));
        assert_eq!(
            columns.choices.of(run, CITY),
            Some(&Decision::Fixed("x".repeat(30)))
        );
        columns
            .choices
            .decide(run, &[CITY], &Decision::Fixed(String::new()));
        assert_eq!(columns.choices.of(run, CITY), None);
        // What its type doesn't take does nothing.
        let id = ColumnId {
            table: 0,
            column: 0,
        };
        columns
            .choices
            .decide(run, &[id], &Decision::Rule(Rule::Name));
        assert_eq!(
            columns.choices.of(run, id),
            Some(&Decision::Rule(Rule::Keep))
        );
    });
}

#[gpui_kit::test]
fn what_reaches_out_is_brought_in_only_if_asked(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let page = read_backup(&view, &fake, cx);
    on(&page, &fake, cx);
    decide(&page, cx);
    let asks = |page: &Entity<Anonymizer>, cx: &mut VisualTestContext| {
        with(page, cx, |_, run| {
            let left = run.not_copied().iter();
            left.filter(|one| one.effect == Effect::Asks).count()
        })
    };
    assert_eq!(asks(&page, cx), 1);
    click(cx, "database-anonymize-tab-4");
    click(cx, "database-anonymize-include-0");
    assert_eq!(asks(&page, cx), 0);
    // No column is added: what was confirmed stays so.
    on(&page, &fake, cx);
    assert_eq!(place(&page, cx), Place::Review);
    page.read_with(cx, |page, _| {
        assert!(page.review.as_ref().unwrap().text().contains("p_dos"));
    });
}

#[gpui_kit::test]
fn thousands_of_columns_draw_only_the_ones_in_sight(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, fake) = connect(cx, &temp, false);
    let columns = || {
        vec![
            ("Id", "int", 4),
            ("Ciudad", "nvarchar", 60),
            ("Notas", "nvarchar", 400),
            ("Nombre", "nvarchar", 240),
            ("Tela", "nvarchar", 60),
            ("Otra", "nvarchar", 60),
            ("Mas", "nvarchar", 60),
        ]
    };
    fake.borrow_mut().tables = (0..370)
        .map(|at| (format!("t{at:03}"), columns()))
        .collect();
    let page = read_backup(&view, &fake, cx);
    on(&page, &fake, cx);
    with(&page, cx, |columns, run| {
        assert_eq!(columns.choices.counts(run), [370, 370, 5 * 370]);
        columns.show(run, Tab::Stay);
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("database-anonymize-column-t000.Ciudad")
            .is_some()
    );
    assert!(
        cx.debug_bounds("database-anonymize-column-t300.Ciudad")
            .is_none()
    );
}

mod texts {
    use std::collections::BTreeSet;

    use gentle_core::i18n::{Language, tr};
    use gentle_core::sql::anonymize::rules::List;

    use super::super::words;

    #[test]
    fn a_list_of_invented_values_is_told_by_what_it_has() {
        for list in List::ALL {
            let told = words::place(list.table());
            assert_ne!(tr(Language::Spanish, &told), told, "{told}");
        }
        assert_eq!(words::place(List::Given.table()), "first names");
        // A table is told by its name, one called as a list too.
        assert_eq!(words::place("[dbo].[number]"), "dbo.number");
    }

    /// The texts of these files for a person: the ones that start with a capital.
    #[test]
    fn every_text_of_the_page_is_in_spanish() {
        let files = [
            include_str!("choices.rs"),
            include_str!("columns.rs"),
            include_str!("done.rs"),
            include_str!("kept.rs"),
            include_str!("parts.rs"),
            include_str!("progress.rs"),
            include_str!("remains.rs"),
            include_str!("review.rs"),
            include_str!("source.rs"),
            include_str!("words.rs"),
        ];
        let text = regex::Regex::new(r#""((?:[^"\\]|\\.)*)""#).unwrap();
        let holes = regex::Regex::new(r"\{[^}]*\}").unwrap();
        // What a shell is told, and not a person.
        let other = ["Remove-Item", "rm '"];
        let mut english = BTreeSet::new();
        for file in files {
            let lines = file.lines();
            let lines = lines.filter(|line| !line.trim_start().starts_with("//"));
            for found in lines.flat_map(|line| text.captures_iter(line)) {
                let found = &found[1];
                let bare = holes.replace_all(found, "");
                let letters = bare.chars().filter(|c| c.is_alphabetic()).count();
                let said = bare.contains(' ') || bare.starts_with(char::is_uppercase);
                let shell = other.iter().any(|one| found.starts_with(one));
                let same = tr(Language::Spanish, found) == found;
                if said && letters > 2 && !shell && same && bare != "NULL" {
                    english.insert(found.to_owned());
                }
            }
        }
        assert!(english.is_empty(), "{english:#?}");
    }
}
