//! Importing in a headless window: real files in a temporary folder, and a
//! server the test plays.

use std::path::PathBuf;

use async_channel::Sender;
use gentle_core::sql::colors::{Set, SqlColors};
use gentle_core::sql::highlight::Part;
use gentle_core::sql::import::{Blank, NumberFormat, Type, UNDO, batches};
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::rows::WRITTEN;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    Entity, ExternalPaths, FileDropEvent, TestAppContext, VisualTestContext, WeakEntity,
};

use super::super::Form;
use super::super::dump::tests::{Opened, Played, drawn, has_dialog, pane, set};
use super::sending::How;
use super::{Importer, Step};
use crate::features::database::driver::{
    Asked, Event, Finished, Message, OnError, Problem, ProblemKind,
};
use crate::features::database::tests::{Temp, click, error, finished, painted, text};
use crate::features::database::view::DatabaseView;
use crate::shared::{sql_colors, themes};

const TABLES: &[&[&str]] = &[&["Tables", "dbo", "Clientes"], &["Tables", "dbo", "Ventas"]];

/// A row of `columns_query`: name, type, length, nullable, identity, default.
fn column(name: &str, kind: &str, length: &str, flags: [&str; 3]) -> Vec<Option<String>> {
    let [null, identity, default] = flags;
    [
        name, "sys", kind, "0", length, "10", "0", kind, null, identity, "0", default, "", "0",
    ]
    .map(|value| Some(value.to_owned()))
    .into()
}

fn file(temp: &Temp, name: &str, text: &str) -> PathBuf {
    let path = temp.connections().with_file_name(name);
    std::fs::write(&path, text).unwrap();
    path
}

/// The form on `Ventas`, with its tables read.
fn importing(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
) -> (WeakEntity<Importer>, Played) {
    let form = view.update_in(cx, |view, window, cx| {
        super::open(view, "Ventas".into(), None, window, cx)
    });
    let mut played = opened.borrow_mut().pop().unwrap();
    played.connect(cx, "Ventas");
    played.answer(cx, "sys.procedures", Ok(set(TABLES)));
    played.answer(cx, "sys.schemas", Ok(set(&[&["dbo"], &["ventas"]])));
    (form.unwrap(), played)
}

fn load(form: &WeakEntity<Importer>, cx: &mut VisualTestContext, path: PathBuf) {
    form.update_in(cx, |form, window, cx| form.load(path, window, cx))
        .unwrap();
    cx.run_until_parked();
}

fn step(form: &WeakEntity<Importer>, cx: &VisualTestContext) -> Step {
    form.read_with(cx, |form, _| form.step).unwrap()
}

/// From the file to the review.
fn review(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        click(cx, "database-import-next");
    }
}

/// The next batch sent.
fn batch(played: &mut Played) -> String {
    let Some(Asked::Run(batches, on_error)) = played.sent.next() else {
        panic!("no batch was sent");
    };
    assert_eq!((batches.len(), on_error), (1, OnError::Stop));
    batches[0].sql.clone()
}

fn done(played: &Played, cx: &mut VisualTestContext) {
    played.say(cx, finished(false));
}

fn ended_as(cancelled: bool, lost: bool) -> Event {
    let Event::Finished(end) = finished(!cancelled) else {
        unreachable!()
    };
    Event::Finished(Finished {
        cancelled,
        lost,
        ..end
    })
}

fn says_written() -> Event {
    Event::Message(Message {
        text: WRITTEN.into(),
        number: 0,
        severity: 0,
        error: false,
        ..error(0)
    })
}

/// The next query has to be the one that undoes it.
fn undo(played: &mut Played) -> Sender<Result<ResultSet, Message>> {
    match played.sent.next() {
        Some(Asked::Query(sql, reply)) if sql == UNDO => reply,
        _ => panic!("it wasn't undone"),
    }
}

fn how(form: &WeakEntity<Importer>, cx: &mut VisualTestContext) -> Option<How> {
    cx.run_until_parked();
    form.read_with(cx, |form, _| {
        form.ended.as_ref().map(|(ended, _)| ended.how)
    })
    .unwrap()
}

#[gpui_kit::test]
fn it_works_only_on_a_connection_in_its_own_database(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    view.update_in(cx, |view, window, cx| {
        let form = Form::Import {
            database: "Ventas".into(),
            table: None,
        };
        view.open_form(form, window, cx);
    });
    let mut played = opened.borrow_mut().pop().unwrap();
    assert_eq!(played.connection.database, "Ventas");
    played.connect(cx, "master");
    assert!(drawn(cx, "database-form-gone") && played.sent.next().is_none());
}

#[gpui_kit::test]
fn an_older_reading_never_replaces_a_newer_one(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, _played) = importing(&view, &opened, cx);
    let (old, new) = (
        file(&temp, "old.csv", "a\nx\n"),
        file(&temp, "new.csv", "b;c\ny;1\n"),
    );
    let headers = |cx: &mut VisualTestContext| {
        let read = form.read_with(cx, |form, _| {
            form.read.as_ref().map(|read| read.table.headers.clone())
        });
        read.unwrap()
    };
    load(&form, cx, old.clone());
    assert_eq!(headers(cx).unwrap(), ["a"]);
    // Whatever order their readings end in.
    form.update_in(cx, |form, window, cx| {
        form.load(old, window, cx);
        form.load(new, window, cx);
        assert!(form.read.is_none(), "the old answer is still there");
    })
    .unwrap();
    assert_eq!(headers(cx), None);
    cx.run_until_parked();
    assert_eq!(headers(cx).unwrap(), ["b", "c"]);
    // The same with how it is read.
    form.update_in(cx, |form, window, cx| {
        for headers in [Some(true), Some(false)] {
            let choices = super::Choices {
                headers,
                ..form.choices
            };
            form.read_as(choices, window, cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(headers(cx).unwrap(), ["Column1", "Column2"]);

    // One that can't be read leaves nothing of the one before.
    load(&form, cx, file(&temp, "empty.csv", ""));
    assert!(headers(cx).is_none() && drawn(cx, "database-import-refused"));
    click(cx, "database-import-next");
    assert_eq!(step(&form, cx), Step::File);
}

#[gpui_kit::test]
fn a_file_is_dropped_on_it(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, _played) = importing(&view, &opened, cx);
    let position = cx.debug_bounds("database-import-drop").unwrap().center();
    let paths = ExternalPaths(vec![file(&temp, "a.csv", "a\nx\n")].into());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
    assert!(drawn(cx, "database-import-rows"));
    assert!(form.read_with(cx, |form, _| form.read.is_some()).unwrap());
}

#[gpui_kit::test]
fn nothing_goes_on_until_someone_says_how_it_reads(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, _played) = importing(&view, &opened, cx);
    load(
        &form,
        cx,
        file(&temp, "a.csv", "n;p;d\nx;1.234;03/04/2024\n"),
    );
    click(cx, "database-import-next");
    let kinds = |cx: &mut VisualTestContext| {
        form.read_with(cx, |form, _| {
            let drafts = form.target.drafts.iter();
            drafts
                .map(|draft| draft.kind.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap()
    };
    let answer = |cx: &mut VisualTestContext, at, option| {
        form.update_in(cx, |form, window, cx| form.answer(at, option, window, cx))
            .unwrap();
        cx.run_until_parked();
    };
    let stays = |cx: &mut VisualTestContext| {
        click(cx, "database-import-next");
        assert_eq!(step(&form, cx), Step::Destination);
    };
    stays(cx);
    answer(cx, 1, 0);
    stays(cx);
    assert_eq!(kinds(cx), ["nvarchar(50)", "decimal(4,3)", "nvarchar(50)"]);
    // As text is an answer too.
    answer(cx, 2, 2);
    answer(cx, 1, 1);
    assert_eq!(kinds(cx), ["nvarchar(50)", "int", "nvarchar(50)"]);
    click(cx, "database-import-next");
    assert!(drawn(cx, "database-import-fits"));
    let import = form.read_with(cx, |form, _| form.checked.as_ref().unwrap().import.clone());
    let reading = import.unwrap().fills[1].unwrap().reading;
    assert_eq!(reading.numbers, Some(NumberFormat::Comma));
}

#[gpui_kit::test]
fn what_is_imported_is_what_was_reviewed(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, mut played) = importing(&view, &opened, cx);
    let mut rows = String::from("id;nombre\n");
    for row in 0..1500 {
        rows += &format!("{row};x{row}\n");
    }
    let path = file(&temp, "Clientes nuevos.csv", &rows);
    load(&form, cx, path.clone());
    review(cx);
    let shown = |cx: &mut VisualTestContext| {
        form.read_with(cx, |form, cx| form.preview.read(cx).value().to_string())
            .unwrap()
    };
    let script = shown(cx);
    assert!(script.contains("CREATE TABLE [Ventas].[dbo].[Clientes nuevos]"));
    let colors = SqlColors::default().choose(Set::HighContrast);
    cx.update(|_, cx| sql_colors::choose(colors, cx));
    let keyword = colors.color(Part::Keyword, themes::palette(|p| p.light));
    assert_eq!(painted(cx, &script, "CREATE"), keyword);
    // A change after the review has to be reviewed again.
    click(cx, "database-import-step-1");
    click(cx, "database-import-column-1");
    click(cx, "database-import-column-name");
    cx.simulate_input("2");
    cx.run_until_parked();
    form.update_in(cx, |form, window, cx| {
        form.step = Step::Review;
        form.ask_to_import(window, cx);
        assert!(form.run.is_none(), "it ran without being reviewed");
        form.step = Step::Destination;
    })
    .unwrap();
    click(cx, "database-import-next");
    click(cx, "database-import-next");
    assert!(shown(cx).contains("[nombre2] nvarchar(50)"));

    // The file may change: what goes is what was read.
    std::fs::write(&path, "id;nombre\n1;other\n").unwrap();
    let expected: Vec<_> = form
        .read_with(cx, |form, _| {
            let checked = form.checked.as_ref().unwrap();
            let batches = batches(&checked.table, &checked.import).unwrap();
            batches.map(|batch| batch.sql).collect()
        })
        .unwrap();
    assert_eq!(expected.len(), 4);
    click(cx, "database-import-run");
    let mut sent = Vec::new();
    for at in 0..4 {
        sent.push(batch(&mut played));
        assert!(played.sent.next().is_none(), "one at a time");
        assert!(view.read_with(cx, |view, _| view.is_running()));
        if at == 3 {
            played.say(cx, says_written());
        }
        done(&played, cx);
        let rows = form.read_with(cx, |form, _| form.run.as_ref().map(|run| run.rows));
        let after = [Some(0), Some(1000), Some(1500), None][at];
        assert_eq!(rows.unwrap(), after);
    }
    assert_eq!(sent, expected);
    assert_eq!(how(&form, cx), Some(How::Written));
    assert!(!view.read_with(cx, |view, _| view.is_running()));
    // Never twice.
    form.update_in(cx, |form, window, cx| {
        form.back_to(Step::File, cx);
        form.ask_to_import(window, cx);
        assert!(form.run.is_none() && form.step == Step::Review);
    })
    .unwrap();
    assert!(!drawn(cx, "database-import-run"));
    // Nothing of it stays in the history.
    let history = temp.connections().with_file_name("database-history.json");
    assert!(!history.exists());
    click(cx, "database-import-look");
    assert!(!has_dialog(cx));
    assert!(text(&view, cx).contains("[dbo].[Clientes nuevos]"));
}

/// A running import whose batches up to `after` ended well.
fn running(
    view: &Entity<DatabaseView>,
    opened: &Opened,
    cx: &mut VisualTestContext,
    temp: &Temp,
    after: usize,
) -> (WeakEntity<Importer>, Played) {
    let (form, mut played) = importing(view, opened, cx);
    load(&form, cx, file(temp, "a.csv", "a\nx\n"));
    review(cx);
    click(cx, "database-import-run");
    for _ in 0..after {
        batch(&mut played);
        done(&played, cx);
    }
    batch(&mut played);
    (form, played)
}

#[gpui_kit::test]
fn a_cancel_is_undone_and_only_then_nothing_was_written(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let last = 2;
    for (after, undone, expected) in [
        (0, true, How::Stopped),
        (1, true, How::Stopped),
        (1, false, How::Unknown),
        // It may have kept it all before it stopped.
        (last, true, How::Unknown),
    ] {
        let (form, mut played) = running(&view, &opened, cx, &temp, after);
        click(cx, "database-import-stop");
        assert!(played.sent.cancelled());
        assert!(played.sent.next().is_none(), "undone before it stopped");
        played.say(cx, ended_as(true, false));
        assert!(how(&form, cx).is_none() && view.read_with(cx, |view, _| view.is_running()));
        let reply = undo(&mut played);
        let answer = if undone {
            Ok(ResultSet::default())
        } else {
            Err(error(0))
        };
        reply.try_send(answer).unwrap();
        assert_eq!(how(&form, cx), Some(expected), "{after} {undone}");
        assert!(played.sent.next().is_none());
        // Its connection ends with whatever it may still have open.
        assert_eq!(
            form.read_with(cx, |form, _| form.link.driver.is_none())
                .unwrap(),
            expected == How::Unknown
        );
        click(cx, "database-form-close");
    }
}

#[gpui_kit::test]
fn only_the_words_of_the_last_batch_say_it_was_written(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let last = 2;
    // Said too early, by a trigger, and then it fails.
    let (form, mut played) = running(&view, &opened, cx, &temp, 1);
    played.say(cx, says_written());
    played.say(cx, Event::Message(error(0)));
    played.say(cx, ended_as(false, false));
    undo(&mut played)
        .try_send(Ok(ResultSet::default()))
        .unwrap();
    assert_eq!(how(&form, cx), Some(How::Failed));
    // It can be tried again on the same connection.
    click(cx, "database-import-run");
    batch(&mut played);
    done(&played, cx);
    batch(&mut played);
    done(&played, cx);
    batch(&mut played);
    // Without the words, no end is good enough.
    done(&played, cx);
    undo(&mut played)
        .try_send(Ok(ResultSet::default()))
        .unwrap();
    assert_eq!(how(&form, cx), Some(How::Unknown));
    assert!(drawn(cx, "database-import-look"));
    click(cx, "database-form-close");

    // An error of the server's in the last one: it refused to keep it.
    let (form, mut played) = running(&view, &opened, cx, &temp, last);
    played.say(cx, Event::Message(error(0)));
    played.say(cx, ended_as(false, false));
    undo(&mut played)
        .try_send(Ok(ResultSet::default()))
        .unwrap();
    assert_eq!(how(&form, cx), Some(How::Failed));
    click(cx, "database-form-close");

    // Not one of the driver's, nor one that came with the cancel.
    for (number, cancelled) in [(0, false), (208, true)] {
        let (form, mut played) = running(&view, &opened, cx, &temp, last);
        let said = Message { number, ..error(0) };
        played.say(cx, Event::Message(said));
        let Event::Finished(end) = ended_as(cancelled, false) else {
            unreachable!()
        };
        let end = Finished {
            failed: true,
            ..end
        };
        played.say(cx, Event::Finished(end));
        let reply = undo(&mut played);
        reply.try_send(Ok(ResultSet::default())).unwrap();
        assert_eq!(how(&form, cx), Some(How::Unknown), "{number}");
        click(cx, "database-form-close");
    }

    // Once said, nothing after it takes it back.
    let (form, played) = running(&view, &opened, cx, &temp, last);
    played.say(cx, says_written());
    click(cx, "database-import-stop");
    played.say(cx, ended_as(true, false));
    assert_eq!(how(&form, cx), Some(How::Written));
}

#[gpui_kit::test]
fn a_loss_in_the_last_batch_is_not_known(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    for (after, expected) in [(0, How::Failed), (1, How::Failed), (2, How::Unknown)] {
        let (form, mut played) = running(&view, &opened, cx, &temp, after);
        played.say(cx, ended_as(false, true));
        played.say(
            cx,
            Event::Lost(Problem {
                kind: ProblemKind::Unreachable,
                detail: "reset by peer".into(),
            }),
        );
        assert_eq!(how(&form, cx), Some(expected), "{after}");
        assert!(played.sent.next().is_none() && drawn(cx, "database-form-gone"));
        assert_eq!(drawn(cx, "database-import-look"), expected == How::Unknown);
        assert!(!form.read_with(cx, |form, _| form.can_import()).unwrap());
        click(cx, "database-form-close");
    }
}

#[gpui_kit::test]
fn closing_while_it_runs_asks_and_still_undoes_it(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let notes = |cx: &mut VisualTestContext| cx.update(|w, cx| w.notifications(cx).len());
    for undone in [true, false] {
        let (_, mut played) = running(&view, &opened, cx, &temp, 1);
        click(cx, "database-form-close");
        click(cx, "database-form-no");
        assert!(has_dialog(cx) && !played.sent.cancelled());
        click(cx, "database-form-close");
        click(cx, "database-form-yes");
        assert!(!has_dialog(cx) && played.sent.cancelled());
        played.say(cx, ended_as(true, false));
        assert!(view.read_with(cx, |view, _| view.is_running()));
        let reply = undo(&mut played);
        if undone {
            reply.try_send(Ok(ResultSet::default())).unwrap();
        }
        drop(reply);
        cx.run_until_parked();
        assert!(!view.read_with(cx, |view, _| view.is_running()) && played.events.is_closed());
        // Only what isn't what was asked for is told.
        assert_eq!(notes(cx), usize::from(!undone));
    }
}

#[gpui_kit::test]
fn what_does_not_fit_stops_it_and_leads_to_its_column(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, mut played) = importing(&view, &opened, cx);
    load(
        &form,
        cx,
        file(&temp, "a.csv", "fuera;n;t\n1;1;uno\n2;2;\n"),
    );
    click(cx, "database-import-next");
    form.update(cx, |form, cx| {
        cx.notify();
        let drafts = &mut form.target.drafts;
        // The columns after one that is left out keep their place.
        drafts[0].include = false;
        drafts[2].nullable = false;
        form.changed();
    })
    .unwrap();
    click(cx, "database-import-next");
    let issues = |cx: &mut VisualTestContext| {
        form.read_with(cx, |form, _| {
            let check = &form.checked.as_ref().unwrap().check;
            check
                .issues
                .iter()
                .map(|i| (i.line, i.column))
                .collect::<Vec<_>>()
        })
        .unwrap()
    };
    assert_eq!(issues(cx), [(3, 2)]);
    click(cx, "database-import-next");
    assert_eq!(step(&form, cx), Step::Check);
    click(cx, "database-import-issue-0");
    assert_eq!(step(&form, cx), Step::Destination);
    assert_eq!(form.read_with(cx, |form, _| form.target.at).unwrap(), 2);
    click(cx, "database-import-null");
    // A size that can't be is a blocker, and not something else in silence.
    form.update(cx, |form, cx| {
        cx.notify();
        form.target.drafts[1].kind = super::sized(Type::Decimal(18, 2), "99,x");
        form.changed();
    })
    .unwrap();
    click(cx, "database-import-next");
    click(cx, "database-import-blocker-0");
    assert_eq!(form.read_with(cx, |form, _| form.target.at).unwrap(), 1);
    assert!(played.sent.next().is_none());
}

#[gpui_kit::test]
fn into_a_table_that_is_there_each_column_says_what_fills_it(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, true);
    let table = gentle_core::sql::dump::parse_objects("Ventas", &set(&TABLES[..1])).remove(0);
    let form = view.update_in(cx, |view, window, cx| {
        super::open(view, "Ventas".into(), Some(table), window, cx)
    });
    let form = form.unwrap();
    let mut played = opened.borrow_mut().pop().unwrap();
    // The file first: the table's columns come later.
    load(
        &form,
        cx,
        file(&temp, "a.csv", "nombre;sobra;precio\nAna;1;1.234\n"),
    );
    played.connect(cx, "Ventas");
    played.answer(cx, "sys.procedures", Ok(set(TABLES)));
    played.answer(cx, "sys.schemas", Ok(set(&[&["dbo"]])));
    let mut columns = ResultSet::default();
    let (required, own) = (["0", "0", "0"], ["0", "1", "0"]);
    columns.push(column("Id", "int", "4", own));
    columns.push(column("Nombre", "nvarchar", "100", required));
    columns.push(column("Precio", "money", "8", required));
    columns.push(column("Total", "int", "4", required));
    played.answer(cx, "has_default", Ok(columns));
    click(cx, "database-import-next");
    let sources = |cx: &mut VisualTestContext| {
        form.read_with(cx, |form, _| {
            let target = &form.target;
            let sources = (0..target.len()).map(|at| target.source(at));
            (sources.collect::<Vec<_>>(), target.is_missing(3))
        })
        .unwrap()
    };
    assert_eq!(sources(cx), (vec![None, Some(0), Some(2), None], true));
    assert!(drawn(cx, "database-import-left-out"));
    // 1.234 in a number: asked here too.
    click(cx, "database-import-next");
    assert_eq!(step(&form, cx), Step::Destination);
    form.update_in(cx, |form, window, cx| {
        form.answer(2, 1, window, cx);
        form.target.fill(3, Some(1));
        form.changed();
        cx.notify();
    })
    .unwrap();
    assert!(!sources(cx).1);
    assert!(!drawn(cx, "database-import-left-out"));
    click(cx, "database-import-next");
    click(cx, "database-import-next");

    // A production connection asks.
    click(cx, "database-import-run");
    click(cx, "database-form-no");
    assert!(played.sent.next().is_none());
    click(cx, "database-import-run");
    click(cx, "database-form-yes");
    assert!(!batch(&mut played).contains("CREATE TABLE [Ventas]"));
    done(&played, cx);
    let insert = batch(&mut played);
    let expected = "INSERT INTO [Ventas].[dbo].[Clientes] ([Nombre], [Precio], [Total])\nVALUES\n    (N'Ana', 1234, 1);";
    assert!(insert.contains(expected), "{insert}");
}

#[gpui_kit::test]
fn the_columns_of_a_table_chosen_before_are_not_taken_for_the_new_ones(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, mut played) = importing(&view, &opened, cx);
    load(&form, cx, file(&temp, "a.csv", "a\nx\n"));
    click(cx, "database-import-next");
    form.update_in(cx, |form, window, cx| {
        form.target.existing = true;
        for table in form.tables.clone().unwrap() {
            form.pick_table(table, window, cx);
        }
    })
    .unwrap();
    let one = |name: &str| {
        let mut set = ResultSet::default();
        set.push(column(name, "nvarchar", "100", ["1", "0", "0"]));
        set
    };
    let to = |cx: &mut VisualTestContext| {
        form.read_with(cx, |form, _| {
            let to = form.target.to.as_ref();
            to.map(|to| to.columns[0].column.name.clone())
        })
        .unwrap()
    };
    played.answer(cx, "N'Clientes'", Ok(one("a")));
    assert_eq!(to(cx), None);
    click(cx, "database-import-next");
    assert_eq!(step(&form, cx), Step::Destination);
    played.answer(cx, "N'Ventas'", Ok(one("b")));
    assert_eq!(to(cx).unwrap(), "b");
}

/// The insert of a review that goes well, from the destination.
fn insert(form: &WeakEntity<Importer>, cx: &mut VisualTestContext) -> String {
    click(cx, "database-import-next");
    form.read_with(cx, |form, _| {
        let checked = form.checked.as_ref().unwrap();
        let mut batches = batches(&checked.table, &checked.import).expect("it doesn't fit");
        batches.nth(1).unwrap().sql
    })
    .unwrap()
}

#[gpui_kit::test]
fn an_empty_cell_can_go_as_an_empty_text_where_null_cannot(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let (form, mut played) = importing(&view, &opened, cx);
    load(&form, cx, file(&temp, "a.csv", "n;t\n1;uno\n;\n3;\n"));
    click(cx, "database-import-next");
    let show = |cx: &mut VisualTestContext, at| {
        form.update_in(cx, |form, window, cx| form.show_column(at, window, cx))
            .unwrap();
        drawn(cx, "database-import-blank")
    };
    // It takes NULL, as it was proposed.
    assert!(!show(cx, 1));
    click(cx, "database-import-null");
    assert!(show(cx, 1));
    // The line of the problem leads to the choice.
    click(cx, "database-import-next");
    click(cx, "database-import-issue-0");
    click(cx, "database-import-blank");
    let sql = insert(&form, cx);
    assert!(sql.contains("(1, N'uno'),\n    (3, N'')"), "{sql}");
    // Not for a number, and not once it takes NULL again.
    click(cx, "database-import-back");
    assert!(!show(cx, 0) && show(cx, 1));
    click(cx, "database-import-null");
    assert!(!drawn(cx, "database-import-blank"));
    let sql = insert(&form, cx);
    assert!(sql.contains("(3, NULL)"), "{sql}");

    // A table that is there, whose column can't.
    click(cx, "database-import-back");
    form.update_in(cx, |form, window, cx| {
        form.target.existing = true;
        let table = form.tables.as_ref().unwrap()[0].clone();
        form.pick_table(table, window, cx);
    })
    .unwrap();
    let mut columns = ResultSet::default();
    columns.push(column("t", "nvarchar", "100", ["0", "0", "0"]));
    columns.push(column("u", "nvarchar", "100", ["1", "0", "0"]));
    played.answer(cx, "has_default", Ok(columns));
    assert!(!show(cx, 1) && show(cx, 0));
    form.read_with(cx, |form, _| {
        assert_eq!(form.target.blank(0), Some(Blank::Null))
    })
    .unwrap();
    click(cx, "database-import-blank");
    let sql = insert(&form, cx);
    assert!(sql.contains("(N'uno'),\n    (N'')"), "{sql}");
    // It is the column's, whatever fills it.
    form.update(cx, |form, _| {
        form.target.fill(0, Some(0));
        assert_eq!(form.target.blank(0), Some(Blank::Text));
    })
    .unwrap();
}

#[gpui_kit::test]
fn from_a_tables_menu_it_opens_on_that_table(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, _open, opened, cx) = pane(cx, &temp, false);
    let table = gentle_core::sql::dump::parse_objects("Ventas", &set(&TABLES[1..])).remove(0);
    view.update_in(cx, |view, window, cx| {
        let table = Some(table);
        let form = Form::Import {
            database: "Ventas".into(),
            table,
        };
        view.open_form(form, window, cx);
    });
    let mut played = opened.borrow_mut().pop().unwrap();
    played.connect(cx, "Ventas");
    played.answer(cx, "sys.procedures", Ok(set(TABLES)));
    played.answer(cx, "sys.schemas", Ok(set(&[&["dbo"]])));
    // Its columns, asked without choosing it again.
    let mut columns = ResultSet::default();
    columns.push(column("a", "int", "4", ["1", "0", "0"]));
    played.answer(cx, "N'Ventas'", Ok(columns));
    let position = cx.debug_bounds("database-import-drop").unwrap().center();
    let paths = ExternalPaths(vec![file(&temp, "a.csv", "a\n1\n")].into());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
    click(cx, "database-import-next");
    assert!(drawn(cx, "database-import-column-0") && !drawn(cx, "database-import-name"));
    click(cx, "database-import-next");
    assert!(drawn(cx, "database-import-fits"));
    click(cx, "database-import-next");
    click(cx, "database-import-run");
    assert!(!batch(&mut played).contains("CREATE TABLE [Ventas]"));
}
