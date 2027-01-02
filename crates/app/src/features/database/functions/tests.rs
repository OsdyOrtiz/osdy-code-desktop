//! Finding a function and writing it, in the editor of a query whose server the
//! test plays.

use std::time::Duration;

use gentle_core::i18n::Language;
use gentle_core::sql::results::ResultSet;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext, px, size};

use super::{Own, ShowFunctions};
use crate::features::database::driver::Asked;
use crate::features::database::editing::script_rows;
use crate::features::database::names::tests::{is_about_names, tell_names};
use crate::features::database::query::tests::{Dialed, add, key, start};
use crate::features::database::tests::{Temp, click, disconnect, error, open, text, write};
use crate::features::database::view::DatabaseView;
use crate::shared::i18n::with_test_language;

const SHOW: &str = "ctrl-shift-space";

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn type_in(cx: &mut VisualTestContext, typed: &str) {
    cx.simulate_input(typed);
    cx.run_until_parked();
}

/// `script` in the editor, with the keyboard and what is between `«»` selected.
fn script(view: &Entity<DatabaseView>, cx: &mut VisualTestContext, script: &str) {
    let plain = script.replace(['«', '»'], "");
    write(view, cx, &plain);
    let start = script.find('«').unwrap();
    let end = script.find('»').unwrap() - '«'.len_utf8();
    view.update_in(cx, |view, window, cx| {
        view.focus_content(window, cx);
        let editor = view.query().script.editor.clone();
        editor.update(cx, |editor, cx| editor.set_selected_range(start..end, cx));
    });
    cx.run_until_parked();
}

/// The editor's text, with its selection between `«»`.
fn shown(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> String {
    let range = view.read_with(cx, |view, cx| {
        view.query().script.editor.read(cx).selected_range()
    });
    let mut text = text(view, cx);
    text.insert(range.end, '»');
    text.insert(range.start, '«');
    text
}

fn is_open(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("database-functions").is_some()
}

fn listed(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| {
        let functions = &view.functions;
        let listed = functions.listed.iter();
        listed.map(|&at| functions.cards[at].name.clone()).collect()
    })
}

fn has_editor(view: &Entity<DatabaseView>, cx: &mut VisualTestContext) -> bool {
    view.update_in(cx, |view, window, cx| {
        let editor = &view.query().script.editor;
        editor.focus_handle(cx).is_focused(window)
    })
}

/// Answer what `master` holds: a function that gives a value, one that gives a
/// table, and a table.
fn tell_functions(cx: &mut VisualTestContext, dialed: &Dialed) {
    let row = |owner: &str, name: &str, kind: &str, member: &str, text: &str, about: &str| {
        let row = [
            owner, name, kind, member, "sys", text, "0", "4", "10", "0", "1", "0", about,
        ];
        row.map(|value| Some(value.to_owned())).to_vec()
    };
    let mut objects = ResultSet::default();
    objects.push(row("dbo", "clientes", "U ", "id", "int", ""));
    for (member, kind) in [("", "money"), ("@Monto", "money"), ("@Plazo", "int")] {
        let about = "Lo que se paga cada mes";
        objects.push(row("dbo", "Cuota mensual", "FN", member, kind, about));
    }
    for (member, kind) in [("@Id", "int"), ("Saldo", "money")] {
        objects.push(row("ventas", "facturas", "IF", member, kind, ""));
    }
    for answer in [objects, ResultSet::default()] {
        loop {
            let asked = dialed.0.borrow_mut()[0].1.sent.next();
            if let Asked::Query(sql, reply) = asked.expect("nobody asked")
                && is_about_names(&sql)
            {
                reply.try_send(Ok(answer)).unwrap();
                break;
            }
        }
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn one_is_found_and_written_with_its_first_parameter_selected(cx: &mut TestAppContext) {
    with_test_language(Language::Spanish, || {
        let temp = Temp::new();
        let (view, cx, _server, _dialed) = start(cx, &temp);
        script(&view, cx, "SELECT «» FROM t");
        press(cx, SHOW);
        assert!(is_open(cx) && !has_editor(&view, cx));
        assert_eq!(listed(&view, cx)[0], "ABS");
        type_in(cx, "sumar dias");
        assert_eq!(listed(&view, cx)[0], "DATEADD");
        press(cx, "down up enter");
        assert!(!is_open(cx) && has_editor(&view, cx));
        assert_eq!(
            shown(&view, cx),
            "SELECT DATEADD(«parte», numero, fecha) FROM t"
        );

        // One step, which brings back what was there.
        press(cx, key("cmd-z", "ctrl-z"));
        assert_eq!(shown(&view, cx), "SELECT «» FROM t");
        assert!(view.read_with(cx, |view, _| view.functions.filling.is_none()));
        press(cx, key("cmd-shift-z", "ctrl-y"));
        assert!(text(&view, cx).contains("DATEADD(parte, numero, fecha)"));

        // Over the selection, and apart from the words beside it.
        script(&view, cx, "SELECT x«yy»z");
        press(cx, SHOW);
        type_in(cx, "upper");
        press(cx, "enter");
        assert_eq!(shown(&view, cx), "SELECT x UPPER(«texto») z");
        // Without parameters, the cursor goes after it.
        script(&view, cx, "SELECT «a»");
        press(cx, SHOW);
        type_in(cx, "getdate");
        press(cx, "enter");
        assert_eq!(shown(&view, cx), "SELECT GETDATE()«»");
        press(cx, "tab");
        assert_ne!(text(&view, cx), "SELECT GETDATE()", "Tab indents again");
    });
}

#[gpui_kit::test]
fn tab_goes_through_the_parameters_and_back(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    tell_names(&dialed, cx, "master", &[("clientes", &["fecha", "nombre"])]);
    let begin = |cx: &mut VisualTestContext, name: &str| {
        script(&view, cx, "SELECT «» FROM clientes");
        press(cx, SHOW);
        type_in(cx, name);
        press(cx, "enter");
    };
    begin(cx, "dateadd");
    assert!(cx.debug_bounds("database-gap").is_some());
    // The part is a word of a list: the one pointed at goes in.
    press(cx, "down tab");
    assert_eq!(
        shown(&view, cx),
        "SELECT DATEADD(month, «number», date) FROM clientes"
    );
    assert!(cx.debug_bounds("database-gap-word-0").is_none());
    type_in(cx, "-3");
    press(cx, "tab");
    assert_eq!(
        shown(&view, cx),
        "SELECT DATEADD(month, -3, «date») FROM clientes"
    );
    press(cx, "shift-tab");
    assert_eq!(
        shown(&view, cx),
        "SELECT DATEADD(month, «-3», date) FROM clientes"
    );
    press(cx, "tab");
    // The editor's own suggestions keep their keys.
    type_in(cx, "fec");
    press(cx, "tab");
    assert_eq!(
        shown(&view, cx),
        "SELECT DATEADD(month, -3, fecha«») FROM clientes"
    );
    press(cx, "tab");
    let ended = "SELECT DATEADD(month, -3, fecha)«» FROM clientes";
    assert_eq!(shown(&view, cx), ended);
    assert!(cx.debug_bounds("database-gap").is_none());

    // Typed and taken with Enter; a click does the same.
    begin(cx, "dateadd");
    type_in(cx, "qu");
    press(cx, "enter");
    assert_eq!(
        shown(&view, cx),
        "SELECT DATEADD(quarter, «number», date) FROM clientes"
    );
    press(cx, "shift-tab");
    type_in(cx, "y");
    click(cx, "database-gap-word-0");
    assert_eq!(
        shown(&view, cx),
        "SELECT DATEADD(year, «number», date) FROM clientes"
    );
    // Esc leaves it after the call, as it is.
    press(cx, "escape");
    assert_eq!(
        shown(&view, cx),
        "SELECT DATEADD(year, number, date)«» FROM clientes"
    );

    // What is changed anywhere else ends it, and so does going there.
    for leave in ["cmd-up", "end"] {
        begin(cx, "len");
        press(
            cx,
            if leave == "cmd-up" {
                key("cmd-up", "ctrl-home")
            } else {
                leave
            },
        );
        assert!(view.read_with(cx, |view, _| view.functions.filling.is_none()));
    }
    begin(cx, "len");
    view.update_in(cx, |view, window, cx| {
        let editor = view.query().script.editor.clone();
        editor.update(cx, |editor, cx| editor.replace_all("SELECT 1", window, cx));
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.functions.filling.is_none()));
}

#[gpui_kit::test]
fn closing_it_gives_back_the_keyboard_and_changes_nothing(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let before = "SELECT «a» FROM t";
    for how in ["escape", SHOW, "click"] {
        script(&view, cx, before);
        // What the menu's row does.
        cx.dispatch_action(ShowFunctions);
        cx.run_until_parked();
        assert!(is_open(cx), "{how}");
        type_in(cx, "round");
        match how {
            "click" => click(cx, "database-query-0"),
            key => press(cx, key),
        }
        assert!(!is_open(cx), "{how}");
        if how != "click" {
            assert!(has_editor(&view, cx), "{how}");
        }
        assert_eq!(shown(&view, cx), before, "{how}");
    }
    // It was over another query's editor.
    add(&view, cx, &dialed);
    script(&view, cx, "«»");
    press(cx, SHOW);
    view.update_in(cx, |view, window, cx| view.cycle_query(true, window, cx));
    cx.run_until_parked();
    assert!(!is_open(cx) && has_editor(&view, cx));
}

#[gpui_kit::test]
fn the_editors_menu_has_it_after_the_format(cx: &mut TestAppContext) {
    cx.update(|_| {
        for ready in [true, false] {
            let rows = script_rows(ready, false);
            let labels = rows.each_ref().map(|(label, ..)| *label);
            assert_eq!(
                labels,
                [
                    "Run everything",
                    "Comment / uncomment",
                    "Format",
                    "Functions…"
                ]
            );
            // The server's need no connection.
            let off = rows.each_ref().map(|(_, off, _)| *off);
            assert_eq!(off, [!ready, false, false, false]);
            assert!(rows[3].2.partial_eq(&ShowFunctions));
        }
    });
}

#[gpui_kit::test]
fn the_list_goes_by_group_and_the_pointer_shows_a_card(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, _dialed) = start(cx, &temp);
    script(&view, cx, "«»");
    press(cx, SHOW);
    let all = listed(&view, cx).len();
    let chosen = |cx: &VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.functions.chosen().map(|c| c.name.clone())
        })
    };
    press(cx, "tab");
    assert_eq!(listed(&view, cx)[..3], ["LEN", "LEFT", "RIGHT"]);
    click(cx, "database-functions-group-2");
    assert_eq!(listed(&view, cx)[..2], ["GETDATE", "DATEADD"]);
    press(cx, "up");
    assert_eq!(chosen(cx).as_deref(), Some("DATE_BUCKET"), "round the end");
    press(cx, "shift-tab shift-tab");
    assert_eq!(listed(&view, cx).len(), all);

    let row = cx.debug_bounds("database-function-3").unwrap().center();
    cx.simulate_mouse_move(row, None, Default::default());
    cx.run_until_parked();
    assert_eq!(chosen(cx).as_deref(), Some("ABS"), "only crossed");
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(chosen(cx).as_ref(), listed(&view, cx).get(3));

    type_in(cx, "factorial");
    assert!(cx.debug_bounds("database-functions-none").is_some());
    press(cx, "down enter");
    assert!(is_open(cx), "there is nothing to write");
    click(cx, "database-functions-clear");
    assert_eq!(listed(&view, cx).len(), all);
    click(cx, "database-function-1");
    let name = text(&view, cx);
    assert!(name.starts_with("APPROX_COUNT_DISTINCT("), "{name}");
}

#[gpui_kit::test]
fn the_databases_own_are_there_once_they_are_read(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    script(&view, cx, "SELECT «»");
    press(cx, SHOW);
    press(cx, "shift-tab");
    let own = |cx: &VisualTestContext| view.read_with(cx, |view, _| view.own_functions());
    assert_eq!(own(cx), Own::Reading("master".into()));
    assert!(cx.debug_bounds("database-functions-none").is_some());

    tell_functions(cx, &dialed);
    assert_eq!(
        listed(&view, cx),
        ["dbo.[Cuota mensual]", "ventas.facturas"]
    );
    let card = view.read_with(cx, |view, _| view.functions.chosen().cloned().unwrap());
    assert_eq!(
        (&*card.returns, &*card.what),
        ("money", "Lo que se paga cada mes")
    );
    press(cx, "enter");
    assert_eq!(
        shown(&view, cx),
        "SELECT dbo.[Cuota mensual](«Monto», Plazo)"
    );
    press(cx, "tab tab");
    assert_eq!(
        shown(&view, cx),
        "SELECT dbo.[Cuota mensual](Monto, Plazo)«»"
    );
    // By what somebody wrote of it, among the server's.
    script(&view, cx, "«»");
    press(cx, SHOW);
    type_in(cx, "paga");
    press(cx, "enter");
    assert!(text(&view, cx).starts_with("dbo.[Cuota mensual]("));
}

#[gpui_kit::test]
fn without_a_connection_the_servers_are_there_and_the_others_say_why(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(cx, &temp);
    cx.simulate_resize(size(px(1200.), px(800.)));
    view.update(cx, |view, cx| {
        view.picking = false;
        cx.notify();
    });
    script(&view, cx, "«»");
    press(cx, SHOW);
    press(cx, "shift-tab");
    assert_eq!(view.read_with(cx, |view, _| view.own_functions()), Own::Off);
    assert!(cx.debug_bounds("database-functions-none").is_some());
    press(cx, "tab");
    type_in(cx, "abs");
    press(cx, "enter");
    assert_eq!(shown(&view, cx), "ABS(«number»)");
}

#[gpui_kit::test]
fn what_could_not_be_read_says_so_and_can_be_asked_again(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    loop {
        let asked = dialed.0.borrow_mut()[0].1.sent.next();
        if let Asked::Query(sql, reply) = asked.unwrap()
            && is_about_names(&sql)
        {
            reply.try_send(Err(error(0))).unwrap();
            break;
        }
    }
    cx.run_until_parked();
    script(&view, cx, "«»");
    press(cx, SHOW);
    press(cx, "shift-tab");
    let own = |cx: &VisualTestContext| view.read_with(cx, |view, _| view.own_functions());
    assert_eq!(own(cx), Own::Unread("master".into()));
    click(cx, "database-functions-again");
    assert_eq!(own(cx), Own::Reading("master".into()));
    tell_names(&dialed, cx, "master", &[("clientes", &["id"])]);
    assert!(matches!(own(cx), Own::Read { doubt: None, .. }));
    // It has none, which isn't the same.
    assert!(cx.debug_bounds("database-functions-none").is_some());
    assert!(cx.debug_bounds("database-functions-again").is_none());
    press(cx, "escape");
    disconnect(&view, cx);
    assert_eq!(own(cx), Own::Off);
}
