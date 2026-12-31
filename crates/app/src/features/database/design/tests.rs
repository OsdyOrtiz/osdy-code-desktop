//! A table's design in its tab, read and changed on connections the test
//! plays: the explorer's and the ones the design opens.

use gentle_core::sql::batches::split;
use gentle_core::sql::connection::Connection;
use gentle_core::sql::design::{Changes, Design, script, valid_type};
use gentle_core::sql::library::{Entry, History, Outcome};
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::rows::WRITTEN;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{
    Entity, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
};

use super::TableDesign;
use crate::features::database::driver::{Asked, Event, Message, OnError, Session};
use crate::features::database::query::tests::{Dialed, ended, lost, start};
use crate::features::database::tests::{Server, Temp, asks, click, disconnect, error, session};
use crate::features::database::view::DatabaseView;

type Row = Vec<Option<String>>;

fn row(kind: &str, values: &[&str]) -> Row {
    let values = [kind].into_iter().chain(values.iter().copied());
    let mut row: Row = values
        .map(|value| (value != "NULL").then(|| value.to_owned()))
        .collect();
    row.resize(19, None);
    row
}

/// A column as the server describes it: its type is the name, the length, the
/// precision and the scale.
fn column(name: &str, kind: [&str; 4], nullable: bool, more: &[(usize, &str)]) -> [Row; 2] {
    let [of, length, precision, scale] = kind;
    let null = if nullable { "1" } else { "0" };
    let mut about = row(
        "column",
        &[
            name, "sys", of, "0", length, precision, scale, null, "NULL", "NULL", "0", "NULL", "0",
            "0",
        ],
    );
    about[18] = Some("0".into());
    for (at, value) in more {
        about[*at] = Some((*value).into());
    }
    [
        about,
        row("flags", &[name, "0", "0", "0", "0", "0", "0", "0"]),
    ]
}

/// `id int` identity and key, `nombre nvarchar(50) NULL`, `edad int NULL` with
/// a default and `doble`, computed. `modified` tells one reading from another,
/// `temporal` is whether its past rows are kept.
pub(in crate::features::database) fn answer(modified: &str, temporal: bool) -> ResultSet {
    let int = ["int", "4", "10", "0"];
    let kept = if temporal { "2" } else { "0" };
    let mut rows = vec![row(
        "table",
        &[
            "12000", "2048", modified, kept, "0", "0", "0", "0", "0", "0", "0", "0", "0",
        ],
    )];
    rows.extend(column("id", int, false, &[(9, "1"), (10, "1")]));
    rows.extend(column("nombre", ["nvarchar", "100", "0", "0"], true, &[]));
    let default = [(14, "1"), (15, "DF_edad"), (16, "((18))")];
    rows.extend(column("edad", int, true, &default));
    let computed = [(11, "1"), (12, "([edad]*(2))")];
    rows.extend(column("doble", int, true, &computed));
    rows.push(row(
        "primary",
        &["PK_clientes", "id", "0", "0", "CLUSTERED", "0", "NULL"],
    ));
    rows.push(row(
        "options",
        &[
            "PK_clientes",
            "1",
            "0",
            "0",
            "0",
            "0",
            "1",
            "1",
            "0",
            "NONE",
            "PRIMARY",
            "FG",
            "0",
        ],
    ));
    let mut set = ResultSet::default();
    rows.into_iter().for_each(|row| set.push(row));
    set
}

pub(in crate::features::database) fn read(modified: &str) -> Design {
    Design::parse("ventas", "dbo", "clientes", &answer(modified, false)).unwrap()
}

pub(in crate::features::database) fn on(database: &str) -> Event {
    Event::Connected(Session {
        database: database.into(),
        ..session()
    })
}

/// The connection opened last.
fn opened(dialed: &Dialed) -> (Connection, Server) {
    dialed.0.borrow_mut().pop().unwrap()
}

fn reply(server: &mut Server, cx: &mut VisualTestContext, answer: Result<ResultSet, Message>) {
    let Some(Asked::Query(sql, to)) = server.sent.next() else {
        panic!("nobody asked for the design");
    };
    assert!(sql.contains("[ventas].sys.columns"), "{sql}");
    to.try_send(answer).unwrap();
    cx.run_until_parked();
}

/// The design of `clientes`, once asked for.
fn tell(dialed: &Dialed, cx: &mut VisualTestContext, answer: Result<ResultSet, Message>) {
    let (to, mut own) = opened(dialed);
    assert_eq!(to.database, "master");
    own.answer(cx, [on("master")]);
    reply(&mut own, cx, answer);
    assert!(own.events.is_closed(), "its connection stays open");
}

fn open(view: &Entity<DatabaseView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, cx| {
        let [database, schema, table] = ["ventas", "dbo", "clientes"].map(String::from);
        view.open_design(database, schema, table, window, cx);
    });
    cx.run_until_parked();
}

/// Its tab, with what the server has.
fn designing<'a>(
    cx: &'a mut TestAppContext,
    temp: &Temp,
) -> (Entity<DatabaseView>, &'a mut VisualTestContext, Dialed) {
    let (view, cx, server, dialed) = start(cx, temp);
    std::mem::forget(server);
    open(&view, cx);
    tell(&dialed, cx, Ok(answer("1", false)));
    (view, cx, dialed)
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// Type in a cell over what it has, and keep it.
fn fill(cx: &mut VisualTestContext, cell: &'static str, text: &str) {
    click(cx, cell);
    match text {
        "" => press(cx, "backspace"),
        text => cx.simulate_input(text),
    }
    press(cx, "enter");
}

fn tab<R>(
    view: &Entity<DatabaseView>,
    cx: &VisualTestContext,
    with: impl FnOnce(&TableDesign) -> R,
) -> R {
    view.read_with(cx, |view, _| with(view.design().unwrap()))
}

fn note(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> String {
    tab(view, cx, |tab| {
        let note = tab.note.as_ref();
        note.map(|note| note.text.clone()).unwrap_or_default()
    })
}

fn changes(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Changes {
    tab(view, cx, |tab| tab.changes.clone())
}

/// Open the review of a change that asks the data nothing: its connection.
fn review(cx: &mut VisualTestContext, dialed: &Dialed) -> Server {
    click(cx, "database-design-review");
    assert!(asks(cx));
    let (to, own) = opened(dialed);
    assert_eq!(to.database, "ventas");
    own.answer(cx, [on("ventas")]);
    own
}

/// The script sent, batch by batch.
fn ran(server: &mut Server) -> Option<Vec<String>> {
    match server.sent.next()? {
        Asked::Run(batches, on_error) => {
            assert_eq!(on_error, OnError::Stop);
            Some(batches.into_iter().map(|batch| batch.sql).collect())
        }
        Asked::Query(sql, _) => panic!("not a script: {sql}"),
    }
}

fn said(text: &str) -> Event {
    Event::Message(Message {
        text: text.into(),
        number: 0,
        severity: 0,
        error: false,
        ..error(0)
    })
}

fn kept(temp: &Temp) -> Vec<Entry> {
    let file = temp.connections().with_file_name("database-history.json");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    History::parse(&text).map_or(Vec::new(), |all| all.entries().to_vec())
}

#[gpui_kit::test]
fn a_design_is_a_tab_read_on_a_connection_of_its_own(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    let before = dialed.count();
    open(&view, cx);
    assert_eq!(dialed.count(), before + 1);
    assert!(shown(cx, "database-design-0") && shown(cx, "database-design-loading"));

    tell(&dialed, cx, Err(error(0)));
    assert!(shown(cx, "database-design-failed"));
    click(cx, "database-design-retry");
    // Something that isn't a whole table.
    tell(&dialed, cx, Ok(ResultSet::default()));
    assert!(shown(cx, "database-design-failed"));
    click(cx, "database-design-retry");
    assert!(shown(cx, "database-design-loading"));
    tell(&dialed, cx, Ok(answer("1", false)));
    assert!(shown(cx, "database-design-row-3") && !shown(cx, "database-design-row-4"));
    for mark in ["key-0", "identity-0", "computed-3", "depends-2"] {
        let selector: &'static str = format!("database-design-{mark}").leak();
        assert!(shown(cx, selector), "{mark}");
    }
    assert!(!shown(cx, "database-design-depends-1"));
    click(cx, "database-design-depends-2");
    assert!(shown(cx, "database-design-dependents"));

    // Again, it is the same tab, and nothing is asked.
    open(&view, cx);
    assert_eq!(dialed.count(), before);
    click(cx, "database-query-0");
    assert!(!shown(cx, "database-design-row-0"));
    view.update_in(cx, |view, window, cx| view.cycle_query(true, window, cx));
    cx.run_until_parked();
    assert!(shown(cx, "database-design-row-0"));
    click(cx, "database-design-close-0");
    assert!(!shown(cx, "database-design-0"));
    assert!(server.sent.next().is_none());
}

#[gpui_kit::test]
fn a_design_on_another_database_than_asked_is_refused(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    open(&view, cx);
    let (_, mut own) = opened(&dialed);
    own.answer(cx, [on("ventas")]);
    assert!(own.sent.next().is_none());
    assert!(shown(cx, "database-design-failed"));
}

#[gpui_kit::test]
fn each_cell_changes_and_comes_back(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _dialed) = designing(cx, &temp);
    fill(cx, "database-design-name-1", "nombre completo");
    fill(cx, "database-design-type-1", "nvarchar(80)");
    click(cx, "database-design-null-1");
    fill(cx, "database-design-default-2", "21");
    fill(cx, "database-design-name-table", "personas");
    let (design, mut expected) = (read("1"), Changes::default());
    let kind = |text| valid_type(text, &[]).unwrap();
    expected.rename(&design, 1, "nombre completo");
    expected.set_type(&design, 1, kind("nvarchar(80)"));
    expected.set_nullable(&design, 1, false);
    expected.set_default(&design, 2, Some("21".into()));
    expected.rename_table(&design, "personas");
    assert_eq!(changes(&view, cx), expected);
    assert_eq!(tab(&view, cx, TableDesign::count), 3);
    assert!(shown(cx, "database-design-mark-1") && !shown(cx, "database-design-mark-0"));

    // Without a default is not an empty one.
    fill(cx, "database-design-default-2", "");
    expected.set_default(&design, 2, None);
    assert_eq!(changes(&view, cx), expected);

    // Escape leaves what it had.
    click(cx, "database-design-name-2");
    cx.simulate_input("x");
    press(cx, "escape");
    assert_eq!(changes(&view, cx), expected);

    // Of a column, and what was typed as it was is no change.
    click(cx, "database-design-act-1");
    expected.undo_column(1);
    assert_eq!(changes(&view, cx), expected);
    fill(cx, "database-design-name-1", "nombre");
    assert_eq!(changes(&view, cx), expected);
    click(cx, "database-design-undo-name");
    assert_eq!(changes(&view, cx).table_name(), None);

    // Dropped and brought back.
    click(cx, "database-design-act-1");
    assert_eq!(changes(&view, cx).counts().dropped, 1);
    click(cx, "database-design-name-1");
    assert!(tab(&view, cx, |tab| tab.typing.is_none()));
    click(cx, "database-design-act-1");
    assert_eq!(changes(&view, cx).counts().dropped, 0);

    // All of them, once agreed.
    fill(cx, "database-design-name-1", "otro");
    click(cx, "database-design-discard");
    assert!(asks(cx));
    press(cx, "escape");
    assert!(!changes(&view, cx).is_empty());
    click(cx, "database-design-discard");
    click(cx, "database-form-yes");
    assert!(changes(&view, cx).is_empty());
}

#[gpui_kit::test]
fn a_column_is_added_and_tab_goes_through_its_cells(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _dialed) = designing(cx, &temp);
    click(cx, "database-design-add");
    cx.simulate_input("alta");
    press(cx, "tab");
    // The offered ones are walked with the arrows, and Tab takes one.
    cx.simulate_input("date");
    assert!(shown(cx, "database-design-types"));
    press(cx, "down down tab");
    cx.simulate_input("sysdatetime()");
    press(cx, "enter");
    let changes = changes(&view, cx);
    let (_, added) = changes.added().next().unwrap();
    assert_eq!(
        (
            &*added.name,
            &*added.declared.text,
            added.default.as_deref()
        ),
        ("alta", "datetime2(7)", Some("sysdatetime()"))
    );
    assert!(added.nullable && shown(cx, "database-design-row-4"));
    click(cx, "database-design-act-4");
    assert!(!shown(cx, "database-design-row-4"));
}

#[gpui_kit::test]
fn an_offered_type_is_taken_with_a_click(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _dialed) = designing(cx, &temp);
    click(cx, "database-design-type-1");
    // All of them until something is typed.
    assert!(shown(cx, "database-design-offer-5"));
    cx.simulate_input("bigi");
    click(cx, "database-design-offer-0");
    let changes = changes(&view, cx);
    let declared = changes.edit(1).unwrap().declared.as_ref().unwrap();
    assert_eq!(declared.text, "bigint");
    assert!(!shown(cx, "database-design-types"));
}

#[gpui_kit::test]
fn a_text_that_is_no_type_stays_and_says_why(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, dialed) = designing(cx, &temp);
    let before = dialed.count();
    fill(cx, "database-design-type-1", "nvarchar");
    assert!(note(&view, cx).contains("nvarchar(50)"));
    let typed = |view: &Entity<DatabaseView>, cx: &VisualTestContext| {
        tab(view, cx, |tab| {
            (
                tab.bad.values().next().map(|bad| bad.0.clone()),
                tab.count(),
            )
        })
    };
    assert_eq!(typed(&view, cx), (Some("nvarchar".into()), 1));
    assert!(changes(&view, cx).is_empty());
    // It is work that would be lost, and can't be reviewed.
    assert_eq!(view.read_with(cx, |view, cx| view.work(cx).designs), 1);
    click(cx, "database-design-review");
    assert!(!asks(cx));
    assert_eq!(dialed.count(), before);

    // What is right goes on.
    fill(cx, "database-design-type-1", "nvarchar(max)");
    assert_eq!(typed(&view, cx), (None, 1));
    assert_eq!(note(&view, cx), "");
}

#[gpui_kit::test]
fn what_cannot_change_says_why_at_its_cell(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, dialed) = designing(cx, &temp);
    for (cell, column) in [
        ("database-design-type-3", "doble"),
        ("database-design-null-0", "id"),
        ("database-design-default-0", "id"),
        // The computed column names it.
        ("database-design-name-2", "edad"),
    ] {
        click(cx, cell);
        assert!(
            note(&view, cx).contains(column),
            "{cell}: {}",
            note(&view, cx)
        );
        assert!(tab(&view, cx, |tab| tab.typing.is_none()), "{cell}");
        assert!(changes(&view, cx).is_empty(), "{cell}");
    }
    // Nor be dropped, unless what depends on it goes too.
    click(cx, "database-design-act-2");
    assert!(changes(&view, cx).is_empty());
    click(cx, "database-design-act-3");
    click(cx, "database-design-act-2");
    assert_eq!(changes(&view, cx).counts().dropped, 2);
    click(cx, "database-design-act-2");
    click(cx, "database-design-act-3");
    // The key takes another whole type.
    click(cx, "database-design-type-0");
    assert!(tab(&view, cx, |tab| tab.typing.is_some()));
    press(cx, "escape");

    // None of a table that keeps its past rows.
    click(cx, "database-design-refresh");
    tell(&dialed, cx, Ok(answer("2", true)));
    assert!(shown(cx, "database-design-fixed"));
    click(cx, "database-design-name-1");
    assert!(tab(&view, cx, |tab| tab.typing.is_none()));
    click(cx, "database-design-add");
    assert!(changes(&view, cx).is_empty());
}

#[gpui_kit::test]
fn a_name_nobody_can_have_is_pointed_at(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, dialed) = designing(cx, &temp);
    let before = dialed.count();
    for (name, wrong) in [("EDAD", "name"), ("", "")] {
        fill(cx, "database-design-name-1", name);
        click(cx, "database-design-review");
        assert!(!asks(cx), "{wrong}");
        assert!(tab(&view, cx, |tab| tab.wrong.is_some()));
        assert!(!note(&view, cx).is_empty());
    }
    fill(cx, "database-design-name-1", "nombre");
    fill(cx, "database-design-default-2", "1); DROP TABLE x --");
    click(cx, "database-design-review");
    assert!(!asks(cx) && !note(&view, cx).is_empty());
    assert_eq!(dialed.count(), before);
}

#[gpui_kit::test]
fn only_the_scripts_own_word_says_that_it_was_made(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, dialed) = designing(cx, &temp);
    // Longer: the data has nothing to say.
    fill(cx, "database-design-type-1", "nvarchar(80)");
    let wanted = script(&read("1"), &changes(&view, cx)).unwrap();
    let batches: Vec<_> = split(&wanted).into_iter().map(|b| b.sql).collect();

    // Refused: all as it was, and the changes are still there.
    let mut own = review(cx, &dialed);
    assert!(shown(cx, "database-design-info"));
    click(cx, "database-form-run");
    assert_eq!(ran(&mut own).unwrap(), batches);
    own.answer(cx, [Event::Message(error(1)), ended("ventas", true)]);
    assert!(asks(cx), "the server's words are in the dialog");
    assert!(!changes(&view, cx).is_empty());
    click(cx, "database-form-close");
    assert!(own.events.is_closed());
    assert_eq!(kept(&temp)[0].sql.trim(), wanted.trim());
    assert!(matches!(kept(&temp)[0].outcome, Outcome::Failed { .. }));

    // Its word, and the design is read again.
    let own = review(cx, &dialed);
    click(cx, "database-form-run");
    let before = dialed.count();
    own.answer(cx, [said(WRITTEN), ended("ventas", false)]);
    assert!(!asks(cx));

    assert_eq!(dialed.count(), before + 1);
    // Until it is, nothing can be changed over the design from before.
    tell(&dialed, cx, Err(error(0)));
    click(cx, "database-design-name-1");
    assert!(tab(&view, cx, |tab| tab.typing.is_none()));
    click(cx, "database-design-refresh");
    tell(&dialed, cx, Ok(answer("2", false)));
    assert!(changes(&view, cx).is_empty());
    assert_eq!(
        tab(&view, cx, |tab| tab.design.clone()).as_deref(),
        Some(&read("2"))
    );
    assert!(matches!(kept(&temp)[0].outcome, Outcome::Done { .. }));
    assert_eq!(kept(&temp)[0].database, "ventas");
}

#[gpui_kit::test]
fn when_nobody_knows_it_is_said_and_only_read_again(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, dialed) = designing(cx, &temp);
    fill(cx, "database-design-type-1", "nvarchar(80)");
    fill(cx, "database-design-name-table", "personas");
    let was = changes(&view, cx);
    let own = review(cx, &dialed);
    click(cx, "database-form-run");
    own.answer(cx, [lost()]);
    click(cx, "database-form-close");
    assert_eq!(changes(&view, cx), was);
    let before = dialed.count();
    click(cx, "database-design-review");
    assert!(!asks(cx));

    // Not there under its name: under the new one, or as it was.
    let refresh = |cx: &mut VisualTestContext| {
        click(cx, "database-design-refresh");
        assert!(asks(cx), "it may lose the changes");
        click(cx, "database-form-yes");
        let (_, own) = opened(&dialed);
        own.answer(cx, [on("master")]);
        own
    };
    let mut own = refresh(cx);
    reply(&mut own, cx, Ok(answer("1", false)));
    assert_eq!(changes(&view, cx), was, "nothing had been done");
    assert_eq!(dialed.count(), before);

    let own = review(cx, &dialed);
    click(cx, "database-form-run");
    own.answer(cx, [lost()]);
    click(cx, "database-form-close");
    let mut own = refresh(cx);
    reply(&mut own, cx, Ok(ResultSet::default()));
    reply(&mut own, cx, Ok(answer("3", false)));
    assert!(changes(&view, cx).is_empty());
    assert_eq!(tab(&view, cx, |tab| tab.table.clone()), "personas");
}

#[gpui_kit::test]
fn an_older_answer_never_replaces_a_newer_one(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, dialed) = designing(cx, &temp);
    let id = tab(&view, cx, |tab| tab.id);
    let ask = |cx: &mut VisualTestContext| {
        view.update(cx, |view, cx| view.read_design(id, cx));
        cx.run_until_parked();
        let (_, mut own) = opened(&dialed);
        own.answer(cx, [on("master")]);
        let Some(Asked::Query(_, to)) = own.sent.next() else {
            panic!("nobody asked");
        };
        (own, to)
    };
    let (_first, old) = ask(cx);
    let (_second, new) = ask(cx);
    new.try_send(Ok(answer("3", false))).unwrap();
    cx.run_until_parked();
    let _ = old.try_send(Ok(answer("2", false)));
    cx.run_until_parked();
    assert_eq!(
        tab(&view, cx, |tab| tab.design.clone()).as_deref(),
        Some(&read("3"))
    );
}

#[gpui_kit::test]
fn leaving_changes_behind_asks_first(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _dialed) = designing(cx, &temp);
    fill(cx, "database-design-name-1", "otro");
    assert_eq!(view.read_with(cx, |view, cx| view.work(cx).designs), 1);

    click(cx, "database-design-close-0");
    assert!(asks(cx));
    press(cx, "escape");
    assert!(shown(cx, "database-design-0") && !changes(&view, cx).is_empty());
    disconnect(&view, cx);
    assert!(asks(cx));
    press(cx, "escape");
    assert!(shown(cx, "database-design-0"));
    click(cx, "database-design-close-0");
    click(cx, "database-form-yes");
    assert!(!shown(cx, "database-design-0"));
    disconnect(&view, cx);
    assert!(!asks(cx), "nothing is left to lose");
}

#[gpui_kit::test]
fn a_renamed_column_is_searched_where_it_is_used(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, dialed) = designing(cx, &temp);
    fill(cx, "database-design-name-1", "otro");
    let own = review(cx, &dialed);
    click(cx, "database-design-uses-nombre");
    assert!(!asks(cx) && own.events.is_closed());
    // Over the design, which keeps its changes.
    assert!(shown(cx, "database-search-panel") && shown(cx, "database-design-row-0"));
    assert!(!changes(&view, cx).is_empty());
    let (_, mut own) = opened(&dialed);
    own.answer(cx, [on("master")]);
    let Some(Asked::Query(sql, _)) = own.sent.next() else {
        panic!("nothing was searched");
    };
    assert!(
        sql.contains("'nombre'") && sql.contains("[ventas].sys."),
        "{sql}"
    );
}

#[gpui_kit::test]
fn a_rows_actions_stay_in_view_beside_it(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _dialed) = designing(cx, &temp);
    fill(cx, "database-design-name-1", "otro");
    let bounds = |cx: &mut VisualTestContext, name: &'static str| {
        let bounds = cx.debug_bounds(name);
        bounds.unwrap_or_else(|| panic!("{name} is not drawn"))
    };
    for width in [1440., 1120., 820., 700.] {
        cx.simulate_resize(size(px(width), px(640.)));
        cx.run_until_parked();
        for (row, act) in [
            ("database-design-row-0", "database-design-act-0"),
            ("database-design-row-1", "database-design-act-1"),
        ] {
            let (row, act) = (bounds(cx, row), bounds(cx, act));
            assert!(act.right() <= px(width), "{width}: {act:?}");
            assert_eq!(act.center().y, row.center().y, "{width}");
        }
    }
    // A low window scrolls both together.
    cx.simulate_resize(size(px(700.), px(220.)));
    cx.run_until_parked();
    let before = bounds(cx, "database-design-row-1").origin.y;
    let at = bounds(cx, "database-design-act-0").center();
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(-20.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let (row, act) = (
        bounds(cx, "database-design-row-1"),
        bounds(cx, "database-design-act-1"),
    );
    assert!(row.origin.y < before);
    assert_eq!(act.center().y, row.center().y);
    click(cx, "database-design-act-1");
    assert!(changes(&view, cx).is_empty());
}
