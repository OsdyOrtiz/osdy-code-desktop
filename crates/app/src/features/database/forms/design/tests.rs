//! The review of a design's changes: what the data says of them, what it takes
//! to run the script and which one runs.

use std::cell::RefCell;
use std::rc::Rc;

use gentle_core::sql::batches::split;
use gentle_core::sql::design::{Changes, Design, Severity, script, valid_type};
use gentle_core::sql::library::Outcome;
use gentle_core::sql::results::ResultSet;
use gentle_core::sql::rows::WRITTEN;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{Context, Entity, TestAppContext, VisualTestContext, WeakEntity, Window};

use super::{DesignChanges, Group, Item, Look, Runner, open_on};
use crate::features::database::design::tests::{on, read};
use crate::features::database::driver::{Asked, Event, Message, OnError};
use crate::features::database::query::tests::{Dialed, ended, start};
use crate::features::database::tests::{Server, Temp, asks, click, error};
use crate::features::database::view::DatabaseView;

const ID: usize = 0;
const NOMBRE: usize = 1;

struct Review {
    runner: WeakEntity<Runner<DesignChanges>>,
    /// The connection that would run the script.
    own: Server,
    /// The one that looks at the data, if there is something to look at.
    data: Option<Server>,
    ends: Rc<RefCell<Vec<(String, Outcome)>>>,
}

/// Review a change to the design, with both connections open.
fn review(
    view: &Entity<DatabaseView>,
    cx: &mut VisualTestContext,
    dialed: &Dialed,
    change: impl FnOnce(&Design, &mut Changes),
) -> Review {
    let (design, mut changes) = (Rc::new(read("1")), Changes::default());
    change(&design, &mut changes);
    let ends = Rc::new(RefCell::new(Vec::new()));
    let told = ends.clone();
    let before = dialed.count();
    let runner = view.update_in(cx, |view, window, cx| {
        let origin = view.origin().unwrap();
        let ended: super::Made = Rc::new(move |sql, outcome, _, _, _| {
            told.borrow_mut().push((sql, outcome));
        });
        let to = origin.at("ventas");
        let form = move |window: &mut Window, cx: &mut Context<Runner<DesignChanges>>| {
            DesignChanges::new(design, changes, ended, &origin, window, cx)
        };
        open_on(to, form, window, cx)
    });
    cx.run_until_parked();
    let mut opened = dialed.0.borrow_mut().split_off(before);
    // The script's is dialed first.
    let data = (opened.len() > 1).then(|| opened.pop().unwrap());
    let (to, own) = opened.pop().unwrap();
    assert_eq!(to.database, "ventas");
    own.answer(cx, [on("ventas")]);
    let data = data.map(|(to, data)| {
        assert_eq!(to.database, "master");
        data
    });
    Review {
        runner,
        own,
        data,
        ends,
    }
}

impl Review {
    /// Answer the next question to the data, which has `part`.
    fn tell(&mut self, cx: &mut VisualTestContext, part: &str, answer: Result<&[&str], Message>) {
        let data = self.data.as_mut().unwrap();
        let Some(Asked::Query(sql, to)) = data.sent.next() else {
            panic!("nobody looked for {part}");
        };
        assert!(sql.contains(part), "{sql}");
        let answer = answer.map(|values| {
            let mut set = ResultSet::default();
            set.push(values.iter().map(|value| Some((*value).into())).collect());
            set
        });
        to.try_send(answer).unwrap();
        cx.run_until_parked();
    }

    fn says(&self, cx: &VisualTestContext) -> Vec<String> {
        self.runner
            .read_with(cx, |runner, _| {
                let looks = runner.form.looks.iter();
                looks
                    .map(|look: &Look| {
                        let column = &look.check.for_column;
                        runner.form.words(look).replacen("{column}", column, 1)
                    })
                    .collect()
            })
            .unwrap()
    }

    fn severities(&self, cx: &VisualTestContext) -> Vec<Option<Severity>> {
        self.runner
            .read_with(cx, |runner, _| {
                runner.form.looks.iter().map(Look::severity).collect()
            })
            .unwrap()
    }

    /// What is said, in order: its group, its column and its text.
    fn items(&self, cx: &VisualTestContext) -> Vec<(Group, String, String)> {
        self.runner
            .read_with(cx, |runner, _| {
                let items = runner.form.items().into_iter();
                let item = |item: Item| {
                    let column = item.column.unwrap_or_default();
                    let text = item.text.replacen("{column}", &column, 1);
                    (item.group, column, text)
                };
                items.map(item).collect()
            })
            .unwrap()
    }

    /// The script shown, and what is missing to run it.
    fn script(&self, cx: &VisualTestContext) -> (String, Option<String>) {
        self.runner
            .read_with(cx, |runner, cx| {
                let shown = runner.preview.read(cx).text().to_string();
                (shown, runner.missing.clone())
            })
            .unwrap()
    }

    /// The batches sent, if the script was.
    fn ran(&mut self, cx: &mut VisualTestContext) -> Option<Vec<String>> {
        click(cx, "database-form-run");
        match self.own.sent.next()? {
            Asked::Run(batches, OnError::Stop) => {
                Some(batches.into_iter().map(|batch| batch.sql).collect())
            }
            _ => panic!("not the script, or it goes on after an error"),
        }
    }
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn confirm(cx: &mut VisualTestContext, name: &str) {
    click(cx, "Type the table's name to confirm");
    cx.simulate_input(name);
    cx.run_until_parked();
}

fn shorten(design: &Design, changes: &mut Changes) {
    changes.set_type(design, NOMBRE, valid_type("nvarchar(20)", &[]).unwrap());
}

/// Letters into bytes: the server would keep a `?` in silence.
fn narrow(design: &Design, changes: &mut Changes) {
    changes.set_type(design, NOMBRE, valid_type("varchar(50)", &[]).unwrap());
}

#[gpui_kit::test]
fn the_data_is_looked_at_and_what_was_found_is_said(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let mut review = review(&view, cx, &dialed, shorten);
    // What the design knows is there at once, with its script, which waits.
    assert!(shown(cx, "database-design-careful") && shown(cx, "database-design-looking"));
    let (shown_script, missing) = review.script(cx);
    assert!(shown_script.contains("nvarchar(20)") && missing.is_some());
    assert_eq!(review.ran(cx), None);

    let data = review.data.as_ref().unwrap();
    data.answer(cx, [on("master")]);
    review.tell(cx, "longest", Ok(&["142", "35"]));
    assert_eq!(
        review.says(cx),
        ["nombre: 142 values are longer than 20 characters; the longest has 35."]
    );
    assert!(!shown(cx, "database-design-looking"));
    assert!(review.data.as_ref().unwrap().events.is_closed());
    // The server refuses it by itself: whoever wants to, can.
    assert_eq!(review.script(cx), (shown_script, None));
}

#[gpui_kit::test]
fn a_text_that_gets_filled_with_spaces_says_so(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let review = review(&view, cx, &dialed, |design, changes| {
        changes.set_type(design, NOMBRE, valid_type("nchar(50)", &[]).unwrap());
    });
    let said = review
        .runner
        .update(cx, |runner, _| {
            let items = runner.form.items().into_iter();
            let of = items.filter(|item| item.text.contains("spaces"));
            of.map(|item| (item.group == super::Group::Info, item.text))
                .collect::<Vec<_>>()
        })
        .unwrap();
    let text = "{column}: every value is filled with spaces up to the length of nchar(50).";
    assert_eq!(said, [(true, text.to_owned())]);
}

#[gpui_kit::test]
fn nothing_found_is_only_said_of_what_was_all_looked_at(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let mut review = review(&view, cx, &dialed, shorten);
    review.data.as_ref().unwrap().answer(cx, [on("master")]);
    review.tell(cx, "longest", Ok(&["0", "12"]));
    assert_eq!(
        review.says(cx),
        ["nombre: no value was longer than 20 characters when it was checked."]
    );
    review
        .runner
        .update(cx, |runner, _| {
            if let super::Is::Found(finding) = &mut runner.form.looks[0].is {
                finding.whole = false;
            }
        })
        .unwrap();
    assert_eq!(
        review.says(cx),
        [
            "nombre: nothing found. Only the first 10,000,000 rows were looked at: \
             there can be more in the rest."
        ]
    );
}

#[gpui_kit::test]
fn a_question_without_an_answer_is_never_nothing_found(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);

    // Refused by the server.
    let mut one = review(&view, cx, &dialed, shorten);
    one.data.as_ref().unwrap().answer(cx, [on("master")]);
    one.tell(cx, "longest", Err(error(1)));
    let says = one.says(cx).remove(0);
    assert!(says.contains("couldn't be checked") && says.contains("Invalid object name"));
    assert_eq!(one.severities(cx), [Some(Severity::Careful)]);
    assert_eq!(one.script(cx).1, None, "it doesn't stop the script");
    click(cx, "database-form-close");

    // On another database, nothing is asked.
    let mut two = review(&view, cx, &dialed, shorten);
    two.data.as_ref().unwrap().answer(cx, [on("ventas")]);
    assert!(two.data.as_mut().unwrap().sent.next().is_none());
    assert!(two.says(cx)[0].contains("couldn't be checked"));
    click(cx, "database-form-close");

    // Nobody waited. What it was looking for loses data in silence, so the
    // script takes the same as if it had been found.
    let three = review(&view, cx, &dialed, |design, changes| {
        changes.set_nullable(design, NOMBRE, false);
        narrow(design, changes);
    });
    click(cx, "database-design-stop-looking");
    assert!(three.data.as_ref().unwrap().events.is_closed());
    for says in three.says(cx) {
        assert!(says.contains("wasn't checked"), "{says}");
    }
    assert_eq!(
        three.severities(cx),
        [
            Some(Severity::Careful),
            Some(Severity::Careful),
            Some(Severity::LosesData)
        ]
    );
    assert!(!shown(cx, "database-design-looking"));
    assert!(three.script(cx).1.unwrap().contains("clientes"));
}

#[gpui_kit::test]
fn losing_data_takes_the_tables_name(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let mut review = review(&view, cx, &dialed, |design, changes| {
        changes.drop_column(design, NOMBRE);
    });
    assert!(review.data.is_none() && shown(cx, "database-design-loses"));
    assert_eq!(review.ran(cx), None);
    confirm(cx, "client");
    assert_eq!(review.ran(cx), None);
    cx.simulate_input("es");
    cx.run_until_parked();
    let (design, mut changes) = (read("1"), Changes::default());
    changes.drop_column(&design, NOMBRE);
    let wanted = script(&design, &changes).unwrap();
    // What was read is what runs.
    assert_eq!(review.script(cx), (wanted.clone(), None));
    let batches: Vec<_> = split(&wanted).into_iter().map(|b| b.sql).collect();
    assert_eq!(review.ran(cx), Some(batches));

    // Ended well, but without its word: nobody knows.
    let last = |review: &Review| review.ends.borrow().last().unwrap().clone();
    review.own.answer(cx, [ended("ventas", false)]);
    assert_eq!(last(&review), (wanted, Outcome::Lost));
    assert!(review.script(cx).1.is_none(), "it isn't taken as made");
    // Its word, even with an error after it.
    assert!(review.ran(cx).is_some());
    let word = Message {
        text: WRITTEN.into(),
        error: false,
        ..error(0)
    };
    review
        .own
        .answer(cx, [Event::Message(word), ended("ventas", true)]);
    assert!(matches!(last(&review).1, Outcome::Done { .. }));
}

#[gpui_kit::test]
fn what_would_change_in_silence_takes_the_name_too(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    // Texts into whole numbers: an empty one becomes 0.
    let mut review = review(&view, cx, &dialed, |design, changes| {
        changes.set_type(design, NOMBRE, valid_type("int", &[]).unwrap());
    });
    review.data.as_ref().unwrap().answer(cx, [on("master")]);
    while shown(cx, "database-design-looking") {
        review.tell(cx, "found", Ok(&["1"]));
    }
    assert!(shown(cx, "database-design-loses"));
    assert_eq!(review.ran(cx), None);
    confirm(cx, "clientes");
    assert!(review.ran(cx).is_some());
}

#[gpui_kit::test]
fn what_cannot_be_done_has_no_script(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let mut review = review(&view, cx, &dialed, |design, changes| {
        changes.set_nullable(design, ID, true);
    });
    assert!(shown(cx, "database-design-blocked"));
    let (text, missing) = review.script(cx);
    assert!(text.is_empty() && missing.is_some());
    assert_eq!(review.ran(cx), None);
}

#[gpui_kit::test]
fn the_rows_with_null_are_only_filled_when_asked(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let mut review = review(&view, cx, &dialed, |design, changes| {
        changes.set_nullable(design, NOMBRE, false);
        changes.set_default(design, NOMBRE, Some("N'—'".into()));
    });
    review.data.as_ref().unwrap().answer(cx, [on("master")]);
    review.tell(cx, "IS NULL", Ok(&["3"]));
    assert!(!review.script(cx).0.contains("UPDATE"));
    assert!(shown(cx, "database-design-refused"));
    click(cx, "database-design-fill-1");
    let (text, missing) = review.script(cx);
    assert!(text.contains("UPDATE") && missing.is_none(), "{text}");
    assert_eq!(review.says(cx), ["nombre: 3 rows have NULL."]);
    assert!(!shown(cx, "database-design-refused"));
    click(cx, "database-design-fill-1");
    assert!(!review.script(cx).0.contains("UPDATE"));
}

#[gpui_kit::test]
fn production_asks_once_more(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    view.update(cx, |view, _| {
        view.link_connection_for_test().production = true
    });
    let mut review = review(&view, cx, &dialed, |design, changes| {
        changes.set_type(design, NOMBRE, valid_type("nvarchar(80)", &[]).unwrap());
    });
    assert_eq!(review.ran(cx), None);
    click(cx, "database-form-yes");
    assert!(matches!(review.own.sent.next(), Some(Asked::Run(..))));
    assert!(asks(cx));
}

#[gpui_kit::test]
fn the_script_does_not_run_on_another_database(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let (design, mut changes) = (Rc::new(read("1")), Changes::default());
    changes.set_type(&design, NOMBRE, valid_type("nvarchar(80)", &[]).unwrap());
    view.update_in(cx, |view, window, cx| {
        let origin = view.origin().unwrap();
        super::open_design_changes(
            design,
            changes,
            Rc::new(|_, _, _, _, _| {}),
            &origin,
            window,
            cx,
        );
    });
    let (_, mut own) = dialed.0.borrow_mut().pop().unwrap();
    own.answer(cx, [on("master")]);
    assert!(shown(cx, "database-form-gone"));
    click(cx, "database-form-run");
    assert!(own.sent.next().is_none());
}

/// Shorter, in bytes and without `NULL`; with another name, too.
fn squeeze(design: &Design, changes: &mut Changes) {
    changes.set_type(design, NOMBRE, valid_type("varchar(20)", &[]).unwrap());
    changes.set_nullable(design, NOMBRE, false);
    changes.rename(design, NOMBRE, "otro");
}

#[gpui_kit::test]
fn what_the_data_answered_is_not_warned_about_too(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let mut review = review(&view, cx, &dialed, squeeze);
    assert!(shown(cx, "database-design-loses"));
    // Nobody is asked for a name that may not be needed.
    assert!(!shown(cx, "Type the table's name to confirm"));
    review.data.as_ref().unwrap().answer(cx, [on("master")]);
    review.tell(cx, "IS NULL", Ok(&["0"]));
    review.tell(cx, "longest", Ok(&["0", "9"]));
    review.tell(cx, "varbinary", Ok(&["0"]));
    let items = review.items(cx);
    assert!(
        items.iter().all(|item| item.0 >= Group::Careful),
        "{items:?}"
    );
    let has = |text: &str| items.iter().filter(|item| item.2.contains(text)).count();
    assert_eq!(
        (has("may keep something other"), has("doesn't fit")),
        (0, 0)
    );
    assert_eq!(
        (has("stops taking NULL"), has("when it was checked")),
        (0, 3)
    );
    assert_eq!(review.script(cx).1, None, "and it takes no name");
    click(cx, "database-form-close");
}

#[gpui_kit::test]
fn a_refusal_is_said_first_and_what_it_takes_once(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, _server, dialed) = start(cx, &temp);
    let mut review = review(&view, cx, &dialed, |design, changes| {
        squeeze(design, changes);
        changes.set_type(design, ID, valid_type("bigint", &[]).unwrap());
    });
    review.data.as_ref().unwrap().answer(cx, [on("master")]);
    review.tell(cx, "IS NULL", Ok(&["7"]));
    review.tell(cx, "longest", Ok(&["142", "35"]));
    review.tell(cx, "varbinary", Ok(&["2"]));
    let items = review.items(cx);
    let refused = items.iter().filter(|item| item.0 == Group::Refused);
    let refused: Vec<_> = refused.map(|item| &*item.2).collect();
    assert_eq!(
        refused,
        [
            "nombre: 7 rows have NULL.",
            "nombre: 142 values are longer than 20 bytes; the longest has 35.",
        ]
    );
    assert_eq!(items[0].0, Group::Refused);
    let has = |text: &str| items.iter().filter(|item| item.2.contains(text)).count();
    assert_eq!((has("doesn't fit"), has("stops taking NULL")), (0, 0));
    // The loss that was found keeps its warning, and the name.
    assert_eq!(
        (
            has("may keep something other"),
            has("kept as something else")
        ),
        (1, 1)
    );
    // What it does to the rows, once, and whose fault it is.
    assert_eq!(has("writes every row again"), 1, "{items:?}");
    let cost = items
        .iter()
        .find(|item| item.2.contains("writes every"))
        .unwrap();
    assert!(
        cost.2.contains("12,000") && cost.2.contains("2 MB"),
        "{}",
        cost.2
    );
    assert!(cost.2.ends_with("because of nombre."), "{}", cost.2);
    // Each column's things together, in the table's order.
    for group in items.chunk_by(|a, b| a.0 == b.0) {
        let mut columns: Vec<_> = group.iter().map(|item| &*item.1).collect();
        columns.dedup();
        let known = ["id", "nombre", ""];
        let order: Vec<_> = known
            .into_iter()
            .filter(|name| columns.contains(name))
            .collect();
        assert_eq!(columns, order);
    }
    // Whoever wants to, can: nothing would be written.
    confirm(cx, "clientes");
    assert!(review.ran(cx).is_some());
}
