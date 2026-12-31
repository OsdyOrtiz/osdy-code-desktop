//! Generating scripts in a headless window, over a server the test plays, to
//! real files in a temporary folder.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use async_channel::Sender;
use gentle_core::sql::catalog::Kind;
use gentle_core::sql::connection::Connection;
use gentle_core::sql::dump::{LeftOut, LeftOutWhy, NoData};
use gentle_core::sql::results::{MAX_ROWS, ResultSet};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, WeakEntity};

use super::super::Form;
use super::{Dumper, What, Why};
use crate::features::database::driver::{
    Asked, Driver, Event, Message, Problem, ProblemKind, Sent, Session, StreamEnd, Streamed,
};
use crate::features::database::tests::{
    Server, Temp, click, error, open as open_pane, session, text,
};
use crate::features::database::view::DatabaseView;

/// A form's connection, and what it was asked to connect to.
pub(in super::super) struct Played {
    pub(in super::super) sent: Sent,
    pub(in super::super) events: Sender<Event>,
    pub(in super::super) connection: Connection,
}

pub(in super::super) type Opened = Rc<RefCell<Vec<Played>>>;

/// What a query that contains the text answers.
type Answer<'a> = (&'a str, &'a [&'a [&'a str]]);

/// Rows as the server gives them, `NULL` for `None`.
pub(in super::super) fn set(rows: &[&[&str]]) -> ResultSet {
    let mut set = ResultSet::default();
    for row in rows {
        let row = row.iter();
        set.push(
            row.map(|value| (*value != "NULL").then(|| value.to_string()))
                .collect(),
        );
    }
    set
}

impl Played {
    pub(in super::super) fn say(&self, cx: &mut VisualTestContext, event: Event) {
        self.events.try_send(event).unwrap();
        cx.run_until_parked();
    }

    /// Sign in to `database`.
    pub(in super::super) fn connect(&self, cx: &mut VisualTestContext, database: &str) {
        let session = Session {
            database: database.into(),
            ..session()
        };
        self.say(cx, Event::Connected(session));
    }

    /// The next query, answered with `answer`.
    pub(in super::super) fn answer(
        &mut self,
        cx: &mut VisualTestContext,
        part: &str,
        answer: Result<ResultSet, Message>,
    ) {
        cx.run_until_parked();
        let Some(Asked::Query(sql, reply)) = self.sent.next() else {
            panic!("nobody asked for {part}");
        };
        assert!(sql.contains(part), "{part} isn't in {sql}");
        reply.try_send(answer).unwrap();
        cx.run_until_parked();
    }
}

/// A view signed in to a server, and the connections its forms open.
pub(in super::super) fn pane<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
    production: bool,
) -> (
    Entity<DatabaseView>,
    (Server, Played),
    Opened,
    &'a mut VisualTestContext,
) {
    let (view, cx) = open_pane(cx, temp);
    let opened = Opened::default();
    let to = opened.clone();
    view.update(cx, |view, _| {
        view.dial = Rc::new(move |connection, _| {
            let (driver, sent) = Driver::recorded();
            let (events, received) = async_channel::unbounded();
            to.borrow_mut().push(Played {
                sent,
                events,
                connection,
            });
            (driver, received)
        });
    });
    let server = Server::connect(&view, cx, production);
    let explorer = opened.borrow_mut().pop().unwrap();
    (view, (server, explorer), opened, cx)
}

pub(in super::super) fn has_dialog(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

pub(in super::super) fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(selector).is_some()
}

const OBJECTS: &[&[&str]] = &[
    &["Tables", "dbo", "Clientes"],
    &["Tables", "dbo", "Ventas"],
    &["Views", "dbo", "Resumen"],
];
/// Each table with its rows and bytes.
const SMALL: &[&[&str]] = &[
    &["dbo", "Clientes", "10", "8192"],
    &["dbo", "Ventas", "20", "8192"],
];
const ID: &[&str] = &["id", "int", "0", "0", "0", "0", "0", "NULL", "1"];

/// The form on `Ventas`, with the objects read and the view, the sizes and the
/// kind of script chosen.
fn dumping(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
    sizes: &[&[&str]],
    what: What,
) -> (WeakEntity<Dumper>, Played) {
    let form = view.update_in(cx, |view, window, cx| {
        super::open(view, "Ventas".into(), Vec::new(), window, cx)
    });
    let form = form.unwrap();
    let mut played = opened.borrow_mut().pop().unwrap();
    played.connect(cx, "Ventas");
    played.answer(cx, "sys.procedures", Ok(set(OBJECTS)));
    played.answer(cx, "row_count", Ok(set(sizes)));
    form.update(cx, |form, cx| {
        form.what = what;
        cx.notify();
    })
    .unwrap();
    (form, played)
}

/// Press Generate and choose `file`.
fn generate(cx: &mut VisualTestContext, file: &Path) {
    click(cx, "database-dump-start");
    let file = file.to_owned();
    cx.simulate_new_path_selection(|_| Some(file.clone()));
    cx.run_until_parked();
}

fn rows(from: usize, count: usize) -> Streamed {
    let rows = from..from + count;
    Streamed::Rows(rows.map(|row| vec![Some(row.to_string())]).collect())
}

fn give(cx: &mut VisualTestContext, to: &Sender<Streamed>, what: Streamed) {
    to.try_send(what).unwrap();
    cx.run_until_parked();
}

fn whole(cx: &mut VisualTestContext, to: &Sender<Streamed>, rows: u64) {
    give(cx, to, Streamed::End(StreamEnd::Whole(rows)));
}

/// The names in the folder that aren't the app's own.
fn files(folder: &Path) -> Vec<String> {
    let files = std::fs::read_dir(folder).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.filter(|name| name.contains("sql")).collect();
    names.sort();
    names
}

fn folder(temp: &Temp) -> std::path::PathBuf {
    temp.connections().parent().unwrap().to_owned()
}

#[gpui_kit::test]
fn it_reads_only_on_a_connection_in_its_own_database(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    view.update_in(cx, |view, window, cx| {
        let form = Form::Dump {
            database: "Ventas".into(),
            objects: Vec::new(),
        };
        view.open_form(form, window, cx);
    });
    let mut played = opened.borrow_mut().pop().unwrap();
    assert_eq!(played.connection.database, "Ventas");
    played.connect(cx, "master");
    assert!(drawn(cx, "database-form-gone"));
    assert!(played.sent.next().is_none(), "asked in another database");
    click(cx, "database-form-close");
    assert!(!has_dialog(cx) && played.events.is_closed());
}

#[gpui_kit::test]
fn a_table_longer_than_a_result_is_written_whole(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, mut played) = dumping(&view, &opened, cx, SMALL, What::Data);
    click(cx, "database-dump-row-1");
    let file = folder(&temp).join("copia.sql");
    generate(cx, &file);
    played.answer(cx, "sql_expression_dependencies", Ok(set(&[])));
    played.answer(cx, "is_masked", Ok(set(&[ID])));
    let (select, to) = played.sent.stream().unwrap();
    assert!(select.contains("FROM [Ventas].[dbo].[Clientes] AS t"));
    let many = MAX_ROWS + 1_500;
    for from in (0..many).step_by(1_000) {
        give(cx, &to, rows(from, 1_000.min(many - from)));
    }
    // Until it is whole, it hasn't its name.
    let names = files(&folder(&temp));
    assert!(
        names.len() == 1 && names[0].ends_with(".incomplete"),
        "{names:?}"
    );
    assert!(view.read_with(cx, |view, _| view.is_running()));
    whole(cx, &to, many as u64);

    assert_eq!(files(&folder(&temp)), ["copia.sql"]);
    let script = std::fs::read_to_string(&file).unwrap();
    assert!(script.starts_with("\u{feff}-- Data of [Ventas] on db.example.com, 20"));
    assert!(script.ends_with("\n-- End of the script.\n"));
    let written: Vec<usize> = (script.lines())
        .filter_map(|line| line.strip_prefix('(')?.split(')').next()?.parse().ok())
        .collect();
    assert_eq!(written, (0..many).collect::<Vec<_>>());
    form.read_with(cx, |form, _| {
        let whole = form.ended.as_ref().unwrap().how.as_ref().unwrap();
        assert_eq!(whole.tables, [("[dbo].[Clientes]".to_owned(), many as u64)]);
    })
    .unwrap();
    assert!(drawn(cx, "database-dump-tables") && !drawn(cx, "database-dump-left-out"));
    assert!(drawn(cx, "database-dump-whole") && !drawn(cx, "database-dump-lacking"));
    assert!(!view.read_with(cx, |view, _| view.is_running()));
    // Nothing of it goes to the history: it isn't a run of the person's.
    assert!(!folder(&temp).join("database-history.json").exists());
}

/// Reading the first table's rows, with some given, over a file that existed.
fn halfway(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
    file: &Path,
) -> (WeakEntity<Dumper>, Played, Sender<Streamed>) {
    std::fs::write(file, "before").unwrap();
    let (form, mut played) = dumping(view, opened, cx, SMALL, What::Data);
    click(cx, "database-dump-row-1");
    generate(cx, file);
    played.answer(cx, "sys.databases", Ok(set(&[&["snapshot", "1"]])));
    played.answer(cx, "is_masked", Ok(set(&[ID])));
    played.answer(cx, "ISOLATION LEVEL SNAPSHOT", Ok(ResultSet::default()));
    let (_, to) = played.sent.stream().unwrap();
    give(cx, &to, rows(0, 1_000));
    (form, played, to)
}

#[gpui_kit::test]
fn a_script_that_stops_early_leaves_no_file_and_the_one_there_was(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let file = folder(&temp).join("copia.sql");
    let lost = || Problem {
        kind: ProblemKind::Unreachable,
        detail: "reset by peer".into(),
    };
    let wrong = || Streamed::Rows(vec![vec![Some("1); DROP TABLE x --".into())]]);
    for case in ["cancel", "error", "lost", "gone", "short", "wrong"] {
        let (form, mut played, to) = halfway(&view, &opened, cx, &file);
        match case {
            "cancel" => {
                click(cx, "database-dump-stop");
                assert!(played.sent.cancelled());
                give(cx, &to, Streamed::End(StreamEnd::Cancelled));
            }
            "error" => give(cx, &to, Streamed::End(StreamEnd::Failed(error(0)))),
            "lost" => give(cx, &to, Streamed::End(StreamEnd::Lost(lost()))),
            "gone" => {
                drop(to);
                cx.run_until_parked();
            }
            // One row less than the server says.
            "short" => whole(cx, &to, 1_001),
            _ => give(cx, &to, wrong()),
        }
        if !matches!(case, "lost" | "gone") {
            // What reads doesn't stay open.
            played.answer(cx, "COMMIT TRANSACTION", Ok(ResultSet::default()));
        }
        assert!(played.sent.next().is_none(), "{case}");
        assert_eq!(files(&folder(&temp)), ["copia.sql"], "{case}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "before", "{case}");
        assert!(drawn(cx, "database-dump-stopped"), "{case}");
        assert!(form.read_with(cx, |form, _| form.run.is_none()).unwrap());
        assert!(!view.read_with(cx, |view, _| view.is_running()), "{case}");
        click(cx, "database-form-close");
    }
}

#[gpui_kit::test]
fn closing_while_it_writes_asks_and_removes_what_was_written(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let file = folder(&temp).join("copia.sql");
    let (_, mut played, to) = halfway(&view, &opened, cx, &file);
    click(cx, "database-form-close");
    click(cx, "database-form-no");
    assert!(has_dialog(cx) && !played.sent.cancelled());
    click(cx, "database-form-close");
    click(cx, "database-form-yes");
    assert!(!has_dialog(cx) && played.sent.cancelled());
    // Quitting still asks until the file is gone.
    assert!(view.read_with(cx, |view, _| view.is_running()));
    give(cx, &to, Streamed::End(StreamEnd::Cancelled));
    played.answer(cx, "COMMIT TRANSACTION", Ok(ResultSet::default()));
    assert_eq!(files(&folder(&temp)), ["copia.sql"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "before");
    assert!(!view.read_with(cx, |view, _| view.is_running()) && played.events.is_closed());
}

#[gpui_kit::test]
fn a_stop_between_two_questions_sends_no_more(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    // The answer was on its way, or the stop came first.
    for answer in [Ok(set(&[])), Err(error(0))] {
        let (form, mut played) = dumping(&view, &opened, cx, SMALL, What::Structure);
        click(cx, "database-dump-all");
        generate(cx, &folder(&temp).join("copia.sql"));
        let Some(Asked::Query(_, reply)) = played.sent.next() else {
            panic!("nothing was asked");
        };
        click(cx, "database-dump-stop");
        reply.try_send(answer).unwrap();
        cx.run_until_parked();
        assert!(played.sent.next().is_none());
        assert!(matches!(why(&form, cx), Why::Cancelled));
        assert!(files(&folder(&temp)).is_empty());
        click(cx, "database-form-close");
    }
}

/// Why the script stopped.
fn why(form: &WeakEntity<Dumper>, cx: &mut VisualTestContext) -> Why {
    let ended = form.update(cx, |form, _| form.ended.take()).unwrap();
    ended.unwrap().how.unwrap_err().why
}

#[gpui_kit::test]
fn a_catalog_too_long_to_read_whole_is_not_written_in_part(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, mut played) = dumping(&view, &opened, cx, SMALL, What::Structure);
    click(cx, "database-dump-all");
    generate(cx, &folder(&temp).join("copia.sql"));
    let mut links = ResultSet::default();
    (0..=MAX_ROWS).for_each(|_| links.push(Vec::new()));
    played.answer(cx, "sql_expression_dependencies", Ok(links));
    assert!(matches!(why(&form, cx), Why::TooMany));
    assert!(files(&folder(&temp)).is_empty() && played.sent.next().is_none());
}

#[gpui_kit::test]
fn the_editor_and_the_clipboard_take_a_script_whole_or_not_at_all(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    for place in [super::Place::Editor, super::Place::Clipboard] {
        let given = |cx: &mut VisualTestContext| match place {
            super::Place::Editor => text(&view, cx),
            _ => cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default(),
        };
        let (form, mut played) = dumping(&view, &opened, cx, SMALL, What::Data);
        click(cx, "database-dump-row-1");
        form.update(cx, |form, cx| {
            form.place = place;
            cx.notify();
        })
        .unwrap();
        let mut start = |cx: &mut VisualTestContext| {
            click(cx, "database-dump-start");
            played.answer(cx, "sql_expression_dependencies", Ok(set(&[])));
            played.answer(cx, "is_masked", Ok(set(&[ID])));
            played.sent.stream().unwrap().1
        };
        let to = start(cx);
        // Each value takes its bytes: past the limit in five.
        let long = "1".repeat(1024 * 1024);
        for _ in 0..5 {
            let rows = Streamed::Rows(vec![vec![Some(long.clone())]]);
            let _ = to.try_send(rows);
            cx.run_until_parked();
        }
        assert!(to.is_closed(), "it reads on for nothing");
        assert_eq!(given(cx), "");
        assert!(drawn(cx, "database-dump-to-file"));

        click(cx, "database-dump-again");
        let to = start(cx);
        give(cx, &to, rows(0, 2));
        whole(cx, &to, 2);
        let script = given(cx);
        assert!(script.starts_with("-- Data of [Ventas]"), "{script}");
        assert!(script.ends_with("\n-- End of the script.\n"));
        assert!(has_dialog(cx));
        click(cx, "database-form-close");
    }
}

#[gpui_kit::test]
fn what_is_not_in_the_script_is_in_view(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, mut played) = dumping(&view, &opened, cx, SMALL, What::Structure);
    // The views' own row marks all of them.
    click(cx, "database-dump-row-3");
    generate(cx, &folder(&temp).join("copia.sql"));
    let answers: &[Answer] = &[
        ("sql_expression_dependencies", &[]),
        ("sys.sql_modules", &[]),
    ];
    for (part, rows) in answers {
        played.answer(cx, part, Ok(set(rows)));
    }
    assert!(drawn(cx, "database-dump-left-out"));
    assert!(drawn(cx, "database-dump-lacking") && !drawn(cx, "database-dump-whole"));
    form.read_with(cx, |form, _| {
        let whole = form.ended.as_ref().unwrap().how.as_ref().unwrap();
        assert!(whole.left_out[0].why == LeftOutWhy::Hidden);
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_script_without_data_that_was_asked_for_is_not_called_whole(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, mut played) = dumping(&view, &opened, cx, SMALL, What::Both);
    form.update(cx, |form, _| form.options.drop_existing = true)
        .unwrap();
    click(cx, "database-dump-row-1");
    generate(cx, &folder(&temp).join("copia.sql"));
    played.answer(cx, "sql_expression_dependencies", Ok(set(&[])));
    let sure: &[&str] = &["1", "NULL", "NULL"];
    played.answer(cx, "security_predicates", Ok(set(&[sure])));
    let variant: &[&str] = &["v", "sql_variant", "0", "0", "0", "0", "0", "NULL", "NULL"];
    played.answer(cx, "is_masked", Ok(set(&[ID, variant])));
    played.answer(cx, "sys.default_constraints", Ok(set(&[])));
    assert!(drawn(cx, "database-dump-lacking") && drawn(cx, "database-dump-kept"));
    assert!(!drawn(cx, "database-dump-whole"));
    let script = std::fs::read_to_string(folder(&temp).join("copia.sql")).unwrap();
    assert!(!script.contains("DROP TABLE"));
}

#[gpui_kit::test]
fn a_large_script_is_asked_before_it_is_read(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let large: &[&[&str]] = &[&["dbo", "Clientes", "5000000", "8192"]];
    // Of the second one, the server didn't say.
    for row in ["database-dump-row-1", "database-dump-row-2"] {
        let (form, mut played) = dumping(&view, &opened, cx, large, What::Both);
        click(cx, row);
        assert!(drawn(cx, "database-dump-private"));
        click(cx, "database-dump-start");
        click(cx, "database-form-no");
        assert!(!cx.did_prompt_for_new_path() && played.sent.next().is_none());
        // Its structure alone is small.
        form.update(cx, |form, cx| {
            form.what = What::Structure;
            cx.notify();
        })
        .unwrap();
        assert!(!drawn(cx, "database-dump-private"));
        click(cx, "database-dump-start");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| None);
        cx.run_until_parked();
        assert!(played.sent.next().is_none());
        click(cx, "database-form-close");
    }
}

#[gpui_kit::test]
fn the_objects_given_come_chosen_and_the_search_only_hides(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let given = gentle_core::sql::dump::parse_objects("Ventas", &set(&OBJECTS[1..2]));
    let form = view.update_in(cx, |view, window, cx| {
        super::open(view, "Ventas".into(), given.clone(), window, cx)
    });
    let form = form.unwrap();
    let mut played = opened.borrow_mut().pop().unwrap();
    played.connect(cx, "Ventas");
    played.answer(cx, "sys.procedures", Ok(set(OBJECTS)));
    let nodes = |cx: &mut VisualTestContext| form.read_with(cx, |form, _| form.objects.nodes());
    assert_eq!(nodes(cx).unwrap(), given);
    form.update(cx, |form, _| form.objects.search("resu"))
        .unwrap();
    cx.update(|window, _| window.refresh());
    click(cx, "database-dump-all");
    assert_eq!(nodes(cx).unwrap().len(), 2);
    click(cx, "database-dump-none");
    assert_eq!(nodes(cx).unwrap(), given);
}

#[gpui_kit::test]
fn masked_values_are_in_view_apart(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (_, mut played) = dumping(&view, &opened, cx, SMALL, What::Data);
    click(cx, "database-dump-row-1");
    generate(cx, &folder(&temp).join("copia.sql"));
    played.answer(cx, "sql_expression_dependencies", Ok(set(&[])));
    let masked: &[&str] = &["id", "int", "0", "0", "0", "0", "1", "NULL", "1"];
    played.answer(cx, "is_masked", Ok(set(&[masked])));
    let (_, to) = played.sent.stream().unwrap();
    give(cx, &to, rows(0, 1));
    whole(cx, &to, 1);
    assert!(drawn(cx, "database-dump-masked") && drawn(cx, "database-dump-tables"));
    assert!(
        drawn(cx, "database-dump-lacking"),
        "the mask isn't the data"
    );
    // Nothing is missing: they are there, with a mask.
    assert!(!drawn(cx, "database-dump-left-out"));
}

#[test]
fn what_is_left_out_is_said_in_the_apps_language() {
    use gentle_core::i18n::Language;
    let kind = |kind: Option<&str>| NoData::Type {
        column: "[c]".into(),
        kind: kind.map(str::to_owned),
    };
    let all = [
        (LeftOutWhy::OnlyData, "[t]: solo se pidieron los datos"),
        (
            LeftOutWhy::Kind(Kind::Type),
            "[t]: no se escribe el script de este tipo de objeto",
        ),
        (
            LeftOutWhy::Hidden,
            "[t]: está cifrado, o este inicio de sesión no puede ver su definición",
        ),
        (
            LeftOutWhy::OtherName("[old]".into()),
            "[t]: su definición crea [old], como ocurre después de sp_rename",
        ),
        (
            LeftOutWhy::Part("[FK] (FOREIGN KEY)".into()),
            "[t], sin [FK] (FOREIGN KEY)",
        ),
        (
            LeftOutWhy::NoData(NoData::HiddenColumn),
            "Los datos de [t]: este inicio de sesión no puede ver una de sus columnas",
        ),
        (
            LeftOutWhy::NoData(NoData::Nothing),
            "Los datos de [t]: este inicio de sesión no puede verla, o ninguna de sus columnas admite valores",
        ),
        (
            LeftOutWhy::NoData(kind(Some("sql_variant"))),
            "Los datos de [t]: [c] es sql_variant, que no se puede escribir completo",
        ),
        (
            LeftOutWhy::NoData(kind(None)),
            "Los datos de [t]: [c] es de un tipo propio, que no se puede escribir completo",
        ),
        (
            LeftOutWhy::NoData(NoData::Masked(vec!["[a]".into(), "[b]".into()])),
            "Los datos de [t]: este inicio de sesión solo lee la máscara de [a], [b], no los valores reales",
        ),
        (
            LeftOutWhy::NoData(NoData::Filtered),
            "Los datos de [t]: una directiva de seguridad puede ocultar algunas de sus filas",
        ),
        (
            LeftOutWhy::NoData(NoData::MaybeFiltered),
            "Los datos de [t]: sin VIEW DEFINITION en la base de datos, no se sabe si una directiva de seguridad oculta filas",
        ),
        (
            LeftOutWhy::Masked(vec!["[a]".into(), "[b]".into()]),
            "[t]: [a], [b]",
        ),
    ];
    for (why, spanish) in all {
        let name = "[t]".to_owned();
        let left = LeftOut { name, why };
        let said = crate::shared::i18n::with_test_language(Language::Spanish, || {
            super::words::left_out(&left)
        });
        assert_eq!(said, spanish);
    }
}
