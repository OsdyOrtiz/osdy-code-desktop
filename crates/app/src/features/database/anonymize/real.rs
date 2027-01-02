//! `real_anonymize` (ADR-0013): whole runs on a real SQL Server, cut ones, and
//! what is left after them. By hand, never in CI:
//!
//! `OSDY_SQL_SERVER=… OSDY_SQL_USER=… OSDY_SQL_PASSWORD=… cargo test -p
//! gentle-shell-gpui real_anonymize -- --ignored --nocapture`
//!
//! Its login has to be `sysadmin`: it reads the bytes of files. All it makes is
//! called `osdy_e_…` and it takes some 80 MB of the server's disk at once, in
//! its folder for data. It refuses to start if anything is called so, and takes
//! out all of it at the end, also when something failed. A name and a mark of
//! its own are all that says whose each database is, as in the app.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use gentle_core::sql::anonymize::run::{
    Cleanup, Cut, End, From, Is, Left, Reject, Report, Run, Step, Wait, Why,
};
use gentle_core::sql::anonymize::script::{Decision, Phase, Trouble};
use gentle_core::sql::anonymize::{ColumnId, Group, Rule};
use gentle_core::sql::batches::split;
use gentle_core::sql::connection::{Auth, Connection, Encryption};
use gentle_core::sql::scripts::{
    default_paths_query, file_exists_query, parse_default_paths, parse_file_exists,
};
use gentle_core::sql::{ident, literal};

use super::records;
use super::source::{random_run, random_suffix};
use super::work::{Did, Engine, Hands};
use crate::features::database::driver::{Driver, Event, OnError};

/// The one of `print_a_run`.
const SOURCE: &str = include_str!("../../../../../core/src/sql/anonymize/script/source.sql");
const SRC: &str = "osdy_e_src";
const NEW: &str = "osdy_e_new";
/// Another's: its name is as a run's, and its mark of another one.
const OTHER: &str = "osdy_e_datos_reales_00000000";
/// A temporary one that somebody renamed.
const MOVED: &str = "osdy_e_prestada";
const ODD: &str = "usu'ari]os";
const FIXED: &str = "It's a text for tests";

/// What a person would change; the rest stays.
const CHANGES: &[(&str, &str, Rule)] = &[
    ("clientes", "RTN", Rule::Number),
    ("clientes", "Nombre", Rule::Name),
    ("clientes", "Correo", Rule::Email),
    ("clientes", "Telefono", Rule::Phone),
    ("clientes", "Direccion", Rule::Address),
    ("clientes", "Nacimiento", Rule::Date),
    ("contratos", "Firmante", Rule::Name),
    ("contratos", "Monto", Rule::Number),
    ("contratos", "Firma", Rule::Date),
    ("pagos", "Cuenta", Rule::Number),
    ("pagos", "Pagador", Rule::Name),
    ("notas", "Privada", Rule::Fixed),
    ("notas", "Empresa", Rule::Company),
    ("notas", "Extra", Rule::Empty),
    ("sueldos", "Empleado", Rule::Name),
    ("sueldos", "Salario", Rule::Number),
    ("trampas", "Fecha1", Rule::Date),
    ("trampas", "Codigo", Rule::Number),
    ("trampas", "Griego", Rule::Name),
    ("trampas", "Largo", Rule::Name),
    ("trampas", "Huella", Rule::Empty),
    ("trampas", "Cirilico", Rule::Fixed),
    ("trampas", "Telefono", Rule::Phone),
    ("zonas", "Zona", Rule::Number),
    (ODD, "Nombre", Rule::Given),
    (ODD, "Ape'lli]do", Rule::Surname),
    (ODD, "Correo", Rule::Email),
    (ODD, "Clave", Rule::Empty),
    (ODD, "Codigo", Rule::Number),
];

/// The ones the app has to ask about, with so few rows. The others stay, or go
/// with the one their foreign key points to.
const ASKED: &[(&str, &str)] = &[
    ("clientes", "RTN"),
    ("clientes", "Nombre"),
    ("clientes", "Correo"),
    ("clientes", "Telefono"),
    ("clientes", "Direccion"),
    ("clientes", "Nacimiento"),
    ("contratos", "Firmante"),
    ("notas", "Origen"),
    ("notas", "Texto"),
    ("notas", "Privada"),
    ("notas", "Empresa"),
    ("notas", "Extra"),
    ("pagos", "Cuenta"),
    ("pagos", "Pagador"),
    ("sueldos", "Empleado"),
    ("sueldos", "Salario"),
    ("trampas", "Fecha1"),
    ("trampas", "Griego"),
    ("trampas", "Largo"),
    ("trampas", "Huella"),
    ("trampas", "Cirilico"),
    ("trampas", "Telefono"),
    ("trampas", "Estado"),
    (ODD, "Nombre"),
    (ODD, "Ape'lli]do"),
    (ODD, "Correo"),
    (ODD, "Clave"),
];

/// What is found before creating, as the header of `print_a_run` says it. What
/// is in the code goes apart.
const FOUND: &[(Trouble, &str, u64)] = &[
    (Trouble::Kept, "[dbo].[clientes].[Nacimiento]", 1),
    (Trouble::Kept, "[dbo].[contratos].[Monto]", 1),
    (Trouble::MayRepeat, "[ven]]ta's].[usu'ari]]os].[Nombre]", 2),
    (
        Trouble::MayRepeat,
        "[ven]]ta's].[usu'ari]]os].[Ape'lli]]do]",
        2,
    ),
    (Trouble::Broken, "[dbo].[clientes].[CK_correo]", 3),
    (Trouble::RealValue, "[dbo].[notas].[Origen]", 1),
    (Trouble::EmailInside, "[dbo].[notas].[Texto]", 1),
    (Trouble::WordInside, "[dbo].[notas].[Origen]", 1),
    (Trouble::WordInside, "[dbo].[notas].[Texto]", 1),
    (Trouble::NameInside, "[dbo].[notas].[Texto]", 1),
    (Trouble::NumberInside, "[dbo].[notas].[Origen]", 1),
    (Trouble::NumberInside, "[dbo].[notas].[Texto]", 2),
    (Trouble::NameInside, "[dbo].[trampas].[Estado]", 1),
];

fn var(name: &str) -> String {
    std::env::var(name).expect(name)
}

/// A new connection in `master`.
fn dial() -> (Driver, Receiver<Event>) {
    let connection = Connection {
        id: "1".into(),
        name: String::new(),
        server: var("OSDY_SQL_SERVER"),
        auth: Auth::Sql {
            user: var("OSDY_SQL_USER"),
        },
        database: "master".into(),
        encryption: Encryption::Mandatory,
        trust_certificate: true,
        production: false,
        environment: None,
        color: None,
        memory_project: None,
    };
    Driver::connect(connection, var("OSDY_SQL_PASSWORD"))
}

/// The test's own side of the server.
struct Server {
    driver: Driver,
    events: Receiver<Event>,
    /// Where its databases have their files, with the separator.
    folder: String,
    /// The files it writes: nothing else is ever deleted.
    files: Vec<String>,
    /// When it began, by the server's clock.
    began: String,
}

type Rows = Vec<Vec<String>>;

impl Server {
    fn connect() -> Self {
        let (driver, events) = dial();
        assert!(
            matches!(events.recv_blocking(), Ok(Event::Connected(_))),
            "could not connect"
        );
        let paths = driver.query(default_paths_query());
        let paths = parse_default_paths(&paths.recv_blocking().unwrap().unwrap());
        let folder = paths.data;
        let files = ["src", "new", "diff", "half_1", "half_2"];
        let mut server = Self {
            files: (files.iter())
                .map(|name| format!("{folder}osdy_e_{name}.bak"))
                .collect(),
            folder,
            began: String::new(),
            driver,
            events,
        };
        server.began = server.one("SELECT CONVERT(nvarchar(30), SYSDATETIME(), 126)");
        server
    }

    /// Errors by their number: their words may have a value, which here is
    /// invented, or the server's name, which isn't.
    fn ask(&self, sql: &str) -> Rows {
        let answer = self.driver.query(sql.to_owned()).recv_blocking().unwrap();
        let set = answer.unwrap_or_else(|error| panic!("error {} in: {sql}", error.number));
        let rows = set.rows.into_iter();
        rows.map(|row| row.into_iter().map(Option::unwrap_or_default).collect())
            .collect()
    }

    fn one(&self, sql: &str) -> String {
        self.ask(sql)[0][0].clone()
    }

    /// A script with its `GO`, which has to end well.
    fn script(&self, sql: &str) {
        self.driver.run(split(sql), OnError::Stop);
        let mut errors = Vec::new();
        loop {
            match self.events.recv_blocking().unwrap() {
                Event::Message(message) if message.error => errors.push(message.number),
                Event::Finished(finished) => {
                    assert!(!finished.failed, "errors {errors:?} in: {sql:.300}");
                    return;
                }
                Event::Lost(_) => panic!("the connection was lost"),
                _ => {}
            }
        }
    }

    /// The databases called as this test's, but the source and the other one.
    fn left(&self) -> BTreeSet<String> {
        let all = self.ask("SELECT name FROM sys.databases WHERE name LIKE N'osdy[_]e[_]%'");
        let names = all.into_iter().map(|mut row| row.remove(0));
        names.filter(|name| name != SRC && name != OTHER).collect()
    }

    fn has_file(&self, path: &str) -> bool {
        let set = self.driver.query(file_exists_query(path)).recv_blocking();
        parse_file_exists(&set.unwrap().unwrap()).expect("this login can't look at the files")
    }

    /// How many times a mark is in the bytes of a file, whatever its capitals:
    /// as text of two bytes and of one.
    fn marks(&self, path: &str) -> u64 {
        let tests = ["OSDYMARCA", "osdymarca"].map(|mark| {
            format!(
                "CASE WHEN CHARINDEX(CONVERT(varbinary(40), N'{mark}'), b.BulkColumn) > 0 THEN 1 ELSE 0 END
  + CASE WHEN CHARINDEX(CONVERT(varbinary(40), '{mark}'), b.BulkColumn) > 0 THEN 1 ELSE 0 END"
            )
        });
        let sql = format!(
            "SELECT {} FROM OPENROWSET(BULK {}, SINGLE_BLOB) AS b",
            tests.join(" + "),
            literal(path)
        );
        self.one(&sql).parse().unwrap()
    }

    fn backup(&self, database: &str, to: &[&str], more: &str) {
        let to = to.iter().map(|path| format!("DISK = {}", literal(path)));
        let to = to.collect::<Vec<_>>().join(", ");
        self.script(&format!(
            "BACKUP DATABASE {} TO {to} WITH NO_COMPRESSION, INIT{more};",
            ident(database)
        ));
    }

    /// Takes out the ones made since it began, by their number and time, and
    /// its files. What it can't is told at the end.
    fn clean(&self) {
        let all = format!(
            "SELECT name, database_id, CONVERT(nvarchar(30), create_date, 126), state_desc,
    CASE WHEN source_database_id IS NULL THEN 0 ELSE 1 END AS photo
FROM sys.databases WHERE name LIKE N'osdy[_]e[_]%' AND create_date >= DATEADD(minute, -1, CONVERT(datetime2, {}, 126))
ORDER BY photo DESC",
            literal(&self.began)
        );
        for row in self.ask(&all) {
            let [name, id, created, state, photo] = &row[..] else {
                panic!("five columns");
            };
            let single = match state == "ONLINE" && photo == "0" {
                true => format!(
                    "ALTER DATABASE {} SET SINGLE_USER WITH ROLLBACK IMMEDIATE;",
                    ident(name)
                ),
                false => String::new(),
            };
            self.script(&format!(
                "IF EXISTS (SELECT 1 FROM sys.databases WHERE name = {} AND database_id = {id}
    AND CONVERT(nvarchar(30), create_date, 126) = {})
BEGIN
    {single}
    DROP DATABASE {};
END;",
                literal(name),
                literal(created),
                ident(name)
            ));
        }
        for path in &self.files {
            if self.has_file(path) {
                self.script(&format!(
                    "EXEC master.sys.xp_delete_files {};",
                    literal(path)
                ));
            }
        }
        let left = self.ask("SELECT name FROM sys.databases WHERE name LIKE N'osdy[_]e[_]%'");
        let files: Vec<_> = self
            .files
            .iter()
            .filter(|path| self.has_file(path))
            .collect();
        assert!(
            left.is_empty() && files.is_empty(),
            "still there: {left:?} {files:?}"
        );
    }
}

/// How a run is cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// `Driver::cancel`, as the person's Stop.
    Stop,
    /// Its connection is closed by the server.
    Kill,
}

/// The app's hands on a run, without its page.
struct Driving<'a> {
    server: &'a Server,
    hands: Hands,
    data: &'a Path,
    engine: Engine,
    cut: Option<(Phase, How)>,
}

impl<'a> Driving<'a> {
    fn new(server: &'a Server, data: &'a Path, engine: Engine) -> Self {
        Self {
            server,
            hands: Hands::new(Rc::new(dial)),
            data,
            engine,
            cut: None,
        }
    }

    fn start(server: &'a Server, data: &'a Path, from: From) -> Self {
        let run = Run::new(from, NEW, &random_run().unwrap(), &random_suffix().unwrap());
        Self::new(server, data, Engine::Run(Box::new(run.unwrap())))
    }

    fn run(&mut self) -> &mut Run {
        self.engine.run_mut().unwrap()
    }

    /// Until it waits or ends, as the page does it.
    fn go(&mut self) -> Step {
        loop {
            let step = self.engine.step();
            let did = match &step {
                Step::Wait(_) if self.hands.is_stopped() => Did::Cut(Cut::Stopped, None),
                Step::Wait(_) | Step::End(_) => return step,
                Step::Save(record) => match records::save(self.data, record) {
                    Ok(()) => Did::Done,
                    Err(_) => Did::Cut(Cut::Local, None),
                },
                Step::Forget(run) => match records::forget(self.data, run) {
                    Ok(()) => Did::Done,
                    Err(_) => Did::Cut(Cut::Local, None),
                },
                Step::Connect => smol::block_on(self.hands.act(&step)),
                Step::Run(batch) => {
                    let now = self.cut.take_if(|(phase, _)| *phase == batch.phase);
                    match now {
                        Some((_, how)) => smol::block_on(self.cut_short(&step, how)),
                        None => smol::block_on(self.hands.act(&step)),
                    }
                }
            };
            self.engine.take(&did);
            if matches!(did, Did::Cut(..)) {
                self.hands.is_stopped();
            }
        }
    }

    async fn cut_now(&self, how: How) {
        match how {
            How::Stop => self.hands.stop(),
            How::Kill => {
                let session = self.hands.session().unwrap();
                let killed = self.server.driver.query(format!("KILL {session};"));
                let _ = killed.recv().await;
            }
        }
    }

    /// The batch runs, and it is cut a moment after, or when it ends if that is
    /// before.
    async fn cut_short(&self, step: &Step, how: How) -> Did {
        let cut = Cell::new(false);
        let later = async {
            smol::Timer::after(Duration::from_millis(15)).await;
            cut.set(true);
            self.cut_now(how).await;
            std::future::pending::<Did>().await
        };
        let did = smol::future::or(self.hands.act(step), later).await;
        if !cut.get() {
            self.cut_now(how).await;
        }
        did
    }

    fn make_copy(&mut self) {
        let step = self.go();
        assert!(matches!(step, Step::Wait(Wait::Start(_))), "{step:?}");
        self.run().go_on().unwrap();
    }

    fn decide(&mut self) {
        self.decide_with(FIXED);
    }

    /// The columns are the ones expected, and decided as a person would.
    fn decide_with(&mut self, fixed: &str) {
        let run = self.run();
        let (mut wrong, mut chosen) = (Vec::new(), Vec::new());
        for (table, described) in run.tables().iter().enumerate() {
            for (column, of) in described.columns.iter().enumerate() {
                let found = &run.findings()[table][column];
                let (table_name, name) = (&*described.name, &*of.name);
                if found.follows.is_some() {
                    continue;
                }
                let asked = ASKED.contains(&(table_name, name));
                let expected = if asked {
                    Group::Undecided
                } else {
                    Group::Stays
                };
                if found.group != expected {
                    wrong.push(format!(
                        "{table_name}.{name}: {:?}, {:?}",
                        found.group, found.reason
                    ));
                }
                let mut changes = CHANGES.iter();
                let change = changes.find(|(a, b, _)| (*a, *b) == (table_name, name));
                let decision = match change {
                    Some((.., Rule::Fixed)) => Decision::Fixed(fixed.into()),
                    Some((.., rule)) => Decision::Rule(*rule),
                    None => Decision::Rule(Rule::Keep),
                };
                chosen.push((ColumnId { table, column }, decision));
            }
        }
        assert!(wrong.is_empty(), "classified otherwise: {wrong:#?}");
        for (id, decision) in chosen {
            run.decide(&[id], Some(&decision));
        }
        run.go_on().unwrap();
    }

    /// As [`go`](Self::go), answering the waits by itself, until it is over or
    /// cut.
    fn whole(&mut self) -> Result<Report, Left> {
        loop {
            match self.go() {
                Step::Wait(Wait::Start(_)) => self.run().go_on().unwrap(),
                Step::Wait(Wait::Review(review)) => {
                    let found: Vec<_> = review.found.into_iter().map(|(one, _)| one).collect();
                    self.run().begin(&found).unwrap();
                }
                Step::Wait(Wait::Decide(found)) => {
                    assert!(found.is_empty(), "{found:?}");
                    self.decide();
                }
                Step::Wait(Wait::Left(left)) | Step::End(End::Stopped(left)) => return Err(left),
                Step::End(End::Done(report)) => return Ok(*report),
                step => panic!("{step:?}"),
            }
        }
    }

    /// Drops all that is left, as the person would.
    fn clean(&mut self) {
        for _ in 0..5 {
            match self.go() {
                Step::Wait(Wait::Left(left)) => {
                    let unproved = left.remains.iter().find(|one| one.is == Is::Unproved);
                    if left.remains.iter().any(|one| one.is == Is::Ours) {
                        self.engine.clean();
                    } else if let Some(one) = unproved {
                        assert!(self.engine.drop_named(&one.name));
                    } else {
                        panic!("nothing of it can be dropped: {left:?}");
                    }
                }
                Step::End(End::Stopped(_)) => return,
                step => panic!("{step:?}"),
            }
        }
        panic!("it isn't cleaned: {:?}", self.engine.step());
    }
}

/// A temporary folder for the records, removed when dropped.
struct Data(PathBuf);

impl Data {
    fn new() -> Self {
        let name = format!("osdy-real-anonymize-{}", random_run().unwrap());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the new database has to be after a whole run.
fn check(server: &Server, report: &Report, live: bool) {
    // Each rule, and by whom.
    let changed = report.columns.iter().filter(|one| one.rule != Rule::Keep);
    // `contratos.ClienteRTN` and `rutas.Zona` go with what they point to.
    assert_eq!(changed.count(), CHANGES.len() + 2, "{:#?}", report.columns);
    let left = |name: &str| report.not_copied.iter().any(|one| one.name == name);
    for name in ["[dbo].[y_clientes]", "[dbo].[p_otra]", "[dbo].[p_dinamica]"] {
        assert!(left(name), "{name} isn't told");
    }
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.backup.is_some(), !live);
    for (phase, took) in &report.times {
        eprintln!("  {phase:?}: {took:.1?}");
    }

    // The marks in each text column.
    let columns = server.ask(&format!(
        "SELECT s.name, t.name, c.name FROM {NEW}.sys.columns AS c
JOIN {NEW}.sys.tables AS t ON t.object_id = c.object_id JOIN {NEW}.sys.schemas AS s ON s.schema_id = t.schema_id
WHERE c.system_type_id IN (35, 99, 167, 175, 231, 239, 241)"
    ));
    assert!(columns.len() > 20, "{columns:?}");
    let mut stay = BTreeSet::new();
    for row in &columns {
        let [schema, table, column] = &row[..] else {
            panic!("three columns");
        };
        let text = format!(
            "CONVERT(nvarchar(max), {}) COLLATE Latin1_General_100_CI_AI",
            ident(column)
        );
        let counts = server.ask(&format!(
            "SELECT COUNT(CASE WHEN {text} LIKE N'%OSDYMARCA%' THEN 1 END),
    COUNT(CASE WHEN {text} LIKE N'%OSDYQUEDA%' THEN 1 END) FROM {NEW}.{}.{}",
            ident(schema),
            ident(table)
        ));
        assert_eq!(counts[0][0], "0", "a real value in {row:?}");
        if counts[0][1] != "0" {
            stay.insert((format!("{table}.{column}"), counts[0][1].clone()));
        }
    }
    let one = |column: &str, count: &str| (column.to_owned(), count.to_owned());
    let expected = BTreeSet::from([
        one("notas.Texto", "1"),
        one("trampas.Estado", "1"),
        one("trampas.Aviso", "21"),
    ]);
    assert_eq!(stay, expected, "what was left on purpose");

    let counts = server.ask(&format!(
        "SELECT (SELECT COUNT(*) FROM {NEW}.dbo.v_clientes), (SELECT COUNT(*) FROM {NEW}.dbo.solo_version),
    (SELECT COUNT(*) FROM {NEW}.sys.objects WHERE name IN (N'y_clientes', N'p_otra', N'p_dinamica')),
    (SELECT COUNT(*) FROM {NEW}.sys.triggers WHERE is_disabled = 0)"
    ));
    assert_eq!(counts, [["3", "2", "0", "0"]]);
    let state = server.ask(&format!(
        "SELECT user_access_desc, state_desc FROM sys.databases WHERE name = N'{NEW}'"
    ));
    assert_eq!(state, [["MULTI_USER", "ONLINE"]]);
    // It says nothing when all is well, and fails when it isn't.
    server.script(&format!("DBCC CHECKDB (N'{NEW}') WITH NO_INFOMSGS;"));

    // Its bytes: a backup, and its own files.
    let backup = &server.files[1];
    server.backup(NEW, &[backup], ", COPY_ONLY");
    assert_eq!(server.marks(backup), 0, "a real value in its backup");
    let files = server.ask(&format!(
        "SELECT physical_name, CONVERT(bigint, size) * 8192, type FROM sys.master_files WHERE database_id = DB_ID(N'{NEW}')"
    ));
    server.script(&format!(
        "ALTER DATABASE {NEW} SET OFFLINE WITH ROLLBACK IMMEDIATE;"
    ));
    for row in &files {
        if row[2] == "1" {
            eprintln!("  the log of the new one: {} bytes", row[1]);
        }
        assert_eq!(
            server.marks(&row[0]),
            0,
            "a real value in a file, {}",
            row[2]
        );
    }
    server.script(&format!("ALTER DATABASE {NEW} SET ONLINE;"));
    server.script(&format!(
        "ALTER DATABASE {NEW} SET SINGLE_USER WITH ROLLBACK IMMEDIATE;\nDROP DATABASE {NEW};"
    ));
}

/// What was found before creating anything is what has to be.
fn check_found(wait: &Step) {
    let Step::Wait(Wait::Review(review)) = wait else {
        panic!("{wait:?}");
    };
    // The ones that are asked and aren't changed.
    let asked = ASKED.iter().filter(|(table, name)| {
        let mut changes = CHANGES.iter();
        !changes.any(|(a, b, _)| (a, b) == (table, name))
    });
    let asked: BTreeSet<_> = asked
        .map(|(table, name)| format!("[dbo].[{table}].[{name}]"))
        .collect();
    let (personal, found): (Vec<_>, Vec<_>) =
        (review.found.iter()).partition(|(one, _)| one.trouble == Trouble::Personal);
    let personal: BTreeSet<_> = personal.iter().map(|(one, _)| one.place.clone()).collect();
    assert_eq!(personal, asked);
    let all = found.iter().map(|(one, times)| {
        let name = format!("{:?}", one.trouble);
        (name, one.place.clone(), *times)
    });
    let code = format!("{:?}", Trouble::InCode);
    let (in_code, rest): (Vec<_>, Vec<_>) = all.partition(|(trouble, ..)| *trouble == code);
    let rest: BTreeSet<_> = rest.into_iter().collect();
    let expected = FOUND.iter();
    let expected = expected
        .map(|(trouble, place, times)| (format!("{trouble:?}"), (*place).to_owned(), *times));
    assert_eq!(rest, expected.collect());
    let places: BTreeSet<_> = in_code.iter().map(|(_, place, _)| place.as_str()).collect();
    assert_eq!(
        places,
        BTreeSet::from(["[dbo].[p_cliente]", "[dbo].[trampas]"])
    );
}

fn steps(server: &Server) {
    let data = Data::new();
    let data = data.0.as_path();
    let src = server.files[0].clone();
    server.script(SOURCE);
    server.script("USE [master]");
    server.backup(SRC, &[&src], "");
    // If it weren't here, not finding it in the new one would prove nothing.
    assert!(server.marks(&src) > 0, "the search for marks doesn't work");
    server.script(&format!(
        "CREATE DATABASE {OTHER};
GO
EXEC {OTHER}.sys.sp_addextendedproperty @name = N'osdy.anonymize', @value = N'{}';",
        random_run().unwrap()
    ));

    let backup = || From::Backup(src.clone());
    let is_clean = || {
        assert_eq!(server.left(), BTreeSet::new());
        assert!(records::left(data).is_empty());
    };

    for live in [false, true] {
        eprintln!("whole, {}", if live { "live" } else { "from its backup" });
        let from = if live {
            From::Live(SRC.into())
        } else {
            backup()
        };
        let mut one = Driving::start(server, data, from);
        one.make_copy();
        let step = one.go();
        assert!(matches!(step, Step::Wait(Wait::Decide(_))), "{step:?}");
        if live {
            // After its snapshot: the new one has what there was.
            server.script(&format!(
                "UPDATE {SRC}.dbo.notas SET Origen = N'despues' WHERE Id = 1;"
            ));
        }
        if !live {
            // A person known only by two columns can't be the text for all.
            one.decide_with("Luis OSDYMARCA OSDYMARCA Paz");
            let step = one.go();
            let Step::Wait(Wait::Decide(found)) = &step else {
                panic!("{step:?}");
            };
            let found = found.iter().map(|(one, _)| (one.trouble, &*one.place));
            let stops = found.filter(|(trouble, _)| trouble.stops());
            let (troubles, places): (Vec<_>, BTreeSet<_>) = stops.unzip();
            assert_eq!(troubles, [Trouble::FixedReal; 2]);
            let expected = ["[dbo].[notas].[Privada]", "[dbo].[trampas].[Cirilico]"];
            assert_eq!(places, BTreeSet::from(expected));
        }
        one.decide();
        let started = Instant::now();
        check_found(&one.go());
        eprintln!("  lists and searches: {:.1?}", started.elapsed());
        let lists = server.left().into_iter();
        let lists = lists.filter(|name| name.contains("_datos_reales_"));
        for name in lists {
            let bytes = server.one(&format!(
                "SELECT SUM(a.total_pages) * 8192 FROM {name}.sys.allocation_units AS a
JOIN {name}.sys.partitions AS p ON a.container_id = CASE a.type WHEN 2 THEN p.partition_id ELSE p.hobt_id END
JOIN {name}.sys.tables AS t ON t.object_id = p.object_id JOIN {name}.sys.schemas AS s ON s.schema_id = t.schema_id
WHERE s.name = N'osdy_anon'",
                name = ident(&name)
            ));
            eprintln!("  the lists: {bytes} bytes");
        }
        let report = one.whole().unwrap_or_else(|left| panic!("{left:?}"));
        assert_eq!(server.left(), BTreeSet::from([NEW.to_owned()]));
        if live {
            let origin = |database: &str| {
                server.one(&format!(
                    "SELECT Origen FROM {database}.dbo.notas WHERE Id = 1"
                ))
            };
            assert_eq!((&*origin(NEW), &*origin(SRC)), ("web", "despues"));
            server.script(&format!(
                "UPDATE {SRC}.dbo.notas SET Origen = N'web' WHERE Id = 1;"
            ));
        }
        check(server, &report, live);
        is_clean();
    }

    let phases = [
        Phase::Restore,
        Phase::Lists,
        Phase::Fill,
        Phase::Rest,
        Phase::Check,
        Phase::Drop,
        Phase::Open,
    ];
    for phase in phases {
        for how in [How::Stop, How::Kill] {
            eprintln!("cut: {phase:?}, {how:?}");
            let mut one = Driving::start(server, data, backup());
            one.cut = Some((phase, how));
            let left = match one.whole() {
                Err(left) => left,
                // The last batch had already ended when it was cut.
                Ok(_) if phase == Phase::Open => {
                    server.script(&format!("DROP DATABASE {NEW};"));
                    is_clean();
                    continue;
                }
                Ok(_) => panic!("it wasn't cut"),
            };
            assert!(
                matches!(left.why, Some(Why::Stopped | Why::Lost)),
                "{left:?}"
            );
            let told = left.remains.iter().map(|one| one.name.clone());
            assert_eq!(told.collect::<BTreeSet<_>>(), server.left(), "what is told");
            // The server had already undone it, and its record went.
            if left.remains.is_empty() {
                is_clean();
                continue;
            }
            match how {
                How::Stop => one.clean(),
                // As if the app had died: only its record knows.
                How::Kill => {
                    drop(one);
                    let found = records::left(data);
                    assert_eq!(found.len(), 1, "its record");
                    for record in found {
                        let engine = Engine::Cleanup(Box::new(Cleanup::new(record)));
                        Driving::new(server, data, engine).clean();
                    }
                }
            }
            is_clean();
        }
    }

    eprintln!("cut while filling, and again");
    let mut one = Driving::start(server, data, backup());
    one.cut = Some((Phase::Fill, How::Kill));
    let left = one.whole().expect_err("it wasn't cut");
    assert!(left.retry, "{left:?}");
    one.run().retry();
    let report = one.whole().unwrap_or_else(|left| panic!("{left:?}"));
    check(server, &report, false);
    is_clean();

    for taken in [false, true] {
        eprintln!("renamed while interrupted, its name taken: {taken}");
        let mut one = Driving::start(server, data, backup());
        one.cut = Some((Phase::Fill, How::Kill));
        one.whole().expect_err("it wasn't cut");
        drop(one);
        let record = records::left(data).pop().expect("its record");
        let copy = record.copy.name.clone();
        server.script(&format!(
            "ALTER DATABASE {name} SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
GO
ALTER DATABASE {name} MODIFY NAME = {MOVED};
GO
ALTER DATABASE {MOVED} SET RESTRICTED_USER;",
            name = ident(&copy)
        ));
        let which = |name: &str| {
            server.ask(&format!(
                "SELECT database_id, CONVERT(nvarchar(30), create_date, 126) FROM sys.databases WHERE name = {}",
                literal(name)
            ))
        };
        let mut expected = BTreeSet::from([(MOVED.to_owned(), true), (NEW.to_owned(), true)]);
        if taken {
            // The renamed one keeps its files, which have this name.
            let file = |end: &str| literal(&format!("{}osdy_e_ajena{end}", server.folder));
            server.script(&format!(
                "CREATE DATABASE {} ON (NAME = N'ajena', FILENAME = {})
LOG ON (NAME = N'ajena_log', FILENAME = {});
GO
ALTER DATABASE {} SET RESTRICTED_USER;",
                ident(&copy),
                file(".mdf"),
                file("_log.ldf"),
                ident(&copy)
            ));
            expected.insert((copy.clone(), false));
        }
        let theirs = which(&copy);
        // Somebody is in it, and stays.
        let inside = taken.then(Server::connect);
        let in_it = |server: &Server| server.one("SELECT CONCAT(@@SPID, N' ', DB_NAME())");
        let was_in = inside.as_ref().map(|inside| {
            inside.script(&format!("USE {};", ident(&copy)));
            in_it(inside)
        });
        let engine = Engine::Cleanup(Box::new(Cleanup::new(record)));
        let mut cleaning = Driving::new(server, data, engine);
        let Step::Wait(Wait::Left(left)) = cleaning.go() else {
            panic!("nothing is offered");
        };
        let told = left.remains.iter();
        let told = told.map(|one| (one.name.clone(), one.is == Is::Ours));
        assert_eq!(told.collect::<BTreeSet<_>>(), expected, "{left:?}");
        assert_eq!(records::left(data).len(), 1, "its record");
        assert!(!cleaning.engine.drop_named(&copy));
        cleaning.clean();
        // The other is the same one, and was never the run's to drop.
        assert_eq!(which(&copy), theirs);
        assert_eq!(theirs.len(), usize::from(taken));
        if let Some(inside) = inside {
            assert_eq!(Some(in_it(&inside)), was_in, "its session was cut");
            assert!(was_in.is_some_and(|was| was.ends_with(&copy)));
            drop(inside);
            let access = server.one(&format!(
                "SELECT user_access_desc FROM sys.databases WHERE name = {}",
                literal(&copy)
            ));
            assert_eq!(access, "RESTRICTED_USER");
            // Its session may take a moment to go.
            server.script(&format!(
                "ALTER DATABASE {name} SET SINGLE_USER WITH ROLLBACK IMMEDIATE;
DROP DATABASE {name};",
                name = ident(&copy)
            ));
        }
        is_clean();
    }

    eprintln!("refusals");
    let (diff, halves) = (&server.files[2], [&*server.files[3], &*server.files[4]]);
    server.backup(SRC, &[diff], ", DIFFERENTIAL");
    server.backup(SRC, &halves, ", COPY_ONLY");
    let end = |from: From, new: &str| {
        let run = Run::new(from, new, &random_run().unwrap(), &random_suffix().unwrap());
        let engine = Engine::Run(Box::new(run.unwrap()));
        let end = Driving::new(server, data, engine).go();
        is_clean();
        end
    };
    let rejected = |why| Step::End(End::Rejected(why));
    let file = |path: &str| From::Backup(path.to_owned());
    // One alone in its file is refused before choosing it.
    assert_eq!(end(file(diff), NEW), rejected(Reject::NotFull));
    assert_eq!(end(file(halves[0]), NEW), rejected(Reject::Striped(2)));
    assert_eq!(end(backup(), SRC), rejected(Reject::Name));
    let not_one = end(file(&format!("{}osdy_e_src.mdf", server.folder)), NEW);
    assert!(
        matches!(&not_one, Step::End(End::Stopped(left)) if left.remains.is_empty())
            || not_one == rejected(Reject::NotABackup),
        "{not_one:?}"
    );

    let other = server.ask(&format!(
        "SELECT name FROM sys.databases WHERE name = N'{OTHER}'"
    ));
    assert_eq!(other.len(), 1, "another's was touched");
}

#[test]
#[ignore = "needs a SQL Server where it can create databases and read files"]
fn real_anonymize() {
    let server = Server::connect();
    let there = server.ask("SELECT name FROM sys.databases WHERE name LIKE N'osdy[_]e[_]%'");
    assert!(there.is_empty(), "refused: there is already {there:?}");
    for path in &server.files {
        assert!(
            !server.has_file(path),
            "refused: there is already a file of its own"
        );
    }
    let failed = RefCell::new(None);
    if let Err(why) = catch_unwind(AssertUnwindSafe(|| steps(&server))) {
        failed.replace(Some(why));
    }
    // On a connection of its own: the other may be the one that failed.
    drop(server.driver);
    let again = Server {
        began: server.began,
        ..Server::connect()
    };
    let cleaned = catch_unwind(AssertUnwindSafe(|| again.clean()));
    if let Some(why) = failed.take() {
        if cleaned.is_err() {
            eprintln!("and not all of it was taken out");
        }
        resume_unwind(why);
    }
    if let Err(why) = cleaned {
        resume_unwind(why);
    }
}
