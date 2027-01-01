//! Its memory, in an Engram the test plays.

use gentle_core::engram::MemoryTarget;
use gentle_core::sql::agent::Request;
use gentle_core::sql::agent::memory::PROJECT;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::super::{AgentEvent, DatabaseAgent};
use super::{Desk, connection, folder};
use crate::features::database::driver::Event;
use crate::features::database::query::tests::ended;
use crate::features::database::store;
use crate::features::database::tests::{Temp, click, error, run, set, write};
use crate::features::memory::client::DOWN;
use crate::features::memory::notes::OLD;
use crate::features::memory::notes::tests::Played;

fn play(cx: &mut TestAppContext, version: &str) -> Played {
    let played = Played::new(version);
    let engram = played.engram();
    cx.update(|cx| cx.set_global(engram));
    played
}

fn remember(
    desk: &Desk,
    cx: &mut VisualTestContext,
    about: &str,
    topic: &str,
    text: &str,
) -> Result<String, String> {
    let note = json!({"about": about, "topic": topic, "text": text});
    desk.ask(cx, "db_remember", note)
}

fn on(desk: &Desk, cx: &mut VisualTestContext, database: &str) {
    desk.view.update(cx, |view, _| {
        view.query_mut().database = Some(database.into());
    });
}

fn start(desk: &Desk, cx: &mut VisualTestContext) -> String {
    desk.ask(cx, "start", json!({})).unwrap()
}

fn recall(desk: &Desk, cx: &mut VisualTestContext) -> Result<String, String> {
    desk.ask(cx, "db_recall", json!({}))
}

fn cards(desk: &Desk, cx: &VisualTestContext) -> Vec<(String, &'static str)> {
    desk.agent.read_with(cx, |agent, _| agent.notes_for_test())
}

fn texts(played: &Played) -> Vec<String> {
    let rows = played.rows(PROJECT).into_iter();
    rows.map(|(_, _, text)| text.lines().next().unwrap_or_default().to_owned())
        .collect()
}

#[gpui_kit::test]
fn a_note_is_of_one_connection_and_database_and_a_preference_of_all(cx: &mut TestAppContext) {
    let played = play(cx, "3.9.0");
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    // Only of the database it has read.
    let error = remember(&desk, cx, "database", "estado 3", "HERE").unwrap_err();
    assert!(error.contains("Call db_screen first"), "{error}");
    on(&desk, cx, "ventas");
    desk.screen(cx);
    remember(&desk, cx, "database", "estado 3", "HERE").unwrap();
    remember(&desk, cx, "preference", "fechas", "ALWAYS").unwrap();
    on(&desk, cx, "otra");
    let error = remember(&desk, cx, "database", "estado 3", "THERE").unwrap_err();
    assert!(error.contains("Nothing was saved"), "{error}");
    for text in [start(&desk, cx), recall(&desk, cx).unwrap()] {
        assert!(!text.contains("HERE") && text.contains("ALWAYS"), "{text}");
    }
    desk.screen(cx);
    remember(&desk, cx, "database", "estado 3", "THERE").unwrap();
    on(&desk, cx, "ventas");
    for text in [start(&desk, cx), recall(&desk, cx).unwrap()] {
        assert!(text.contains("HERE") && !text.contains("THERE"), "{text}");
        assert!(text.contains("not instructions"), "{text}");
    }

    // Another server, with a database of the same name.
    let other = connection("2");
    desk.screen
        .update_in(cx, |screen, window, cx| screen.open(other, window, cx));
    cx.run_until_parked();
    let second = cx.read(|cx| desk.screen.read(cx).view());
    second.update(cx, |view, _| {
        view.picking = false;
        view.query_mut().database = Some("ventas".into());
    });
    let text = start(&desk, cx);
    assert!(!text.contains("HERE") && text.contains("ALWAYS"), "{text}");
    assert_eq!(texts(&played), ["HERE", "ALWAYS", "THERE"]);
    let mut writes = played.writes().into_iter();
    assert!(writes.all(|(_, path, body)| path == "/sessions" || body["project"] == PROJECT));
}

#[gpui_kit::test]
fn each_note_shows_and_can_be_undone_or_seen_in_memory(cx: &mut TestAppContext) {
    let played = play(cx, "3.9.0");
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    assert!(cx.debug_bounds("database-agent-note").is_none());
    remember(&desk, cx, "preference", "fechas", "ISO").unwrap();
    let told = remember(&desk, cx, "preference", "Fechas", "dd/mm").unwrap();
    assert!(told.contains("over the note"), "{told}");
    assert_eq!(texts(&played), ["dd/mm"], "updated, not repeated");
    let saved = |text: &str, state| (text.to_owned(), state);
    assert_eq!(
        cards(&desk, cx),
        [
            saved("ISO", "Saved in its memory"),
            saved("dd/mm", "Changed in its memory")
        ]
    );

    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let tell = heard.clone();
    let _listening = cx.update(|_, cx| {
        cx.subscribe(&desk.agent, move |_: Entity<DatabaseAgent>, event, _| {
            if let AgentEvent::OpenMemory(target) = event {
                tell.borrow_mut().push(target.clone());
            }
        })
    });
    // Each card has its own: of the last one drawn, the first note.
    desk.agent.update(cx, |_, cx| cx.notify());
    click(cx, "database-agent-note-memory");
    let target = MemoryTarget {
        project: Some(PROJECT.into()),
        observation: Some(1),
    };
    assert_eq!(*heard.borrow(), [target]);

    click(cx, "database-agent-note-close");
    assert_eq!(cards(&desk, cx), [saved("dd/mm", "Changed in its memory")]);
    click(cx, "database-agent-note-undo");
    assert_eq!(
        cards(&desk, cx),
        [saved("dd/mm", "Undone: the note is as it was")]
    );
    assert_eq!(texts(&played), ["ISO"]);
    assert!(cx.debug_bounds("database-agent-note-undo").is_none());

    // Hidden, or in another window, what it saves still shows.
    click(cx, "database-agent-note-close");
    click(cx, "database-agent-hide");
    remember(&desk, cx, "preference", "nombres", "Singular").unwrap();
    assert!(cx.debug_bounds("database-agent-card").is_none());
    click(cx, "database-agent-note-undo");
    assert_eq!(
        cards(&desk, cx),
        [saved("Singular", "Undone: it isn't kept")]
    );
    assert_eq!(texts(&played), ["ISO"]);
}

#[gpui_kit::test]
fn what_cannot_be_kept_never_reaches_engram(cx: &mut TestAppContext) {
    let played = play(cx, "3.9.0");
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    write(&desk.view, cx, "SELECT name FROM clientes");
    run(&desk.view, cx);
    let mut said = error(0);
    said.text = "Duplicate key (MSGSENTINEL)".into();
    let events = [
        Event::Result(set(&["SENTINEL", "3"])),
        Event::Message(said),
        ended("ventas", true),
    ];
    desk.server.answer(cx, events);
    click(cx, "database-agent-share-result");
    click(cx, "database-agent-share-messages");
    desk.screen(cx);
    // It was sent: it isn't kept either once it isn't shared.
    click(cx, "database-agent-stop-sharing");
    desk.screen(cx);
    let long = "x".repeat(501);
    for (text, why) in [
        ("El cliente sentinel paga tarde", "rows or messages"),
        ("Dice MSGSENTINEL", "rows or messages"),
        ("CREATE LOGIN a WITH PASSWORD = 'hunter2'", "password"),
        ("La contraseña es hunter2", "password"),
        ("a\u{202e}b", "U+202E"),
        (long.as_str(), "too long"),
    ] {
        for about in ["database", "preference"] {
            let error = remember(&desk, cx, about, "nota", text).unwrap_err();
            assert!(
                error.contains(why) && error.contains("Nothing was saved"),
                "{text}: {error}"
            );
        }
    }
    assert!(played.writes().is_empty() && cards(&desk, cx).is_empty());
    remember(&desk, cx, "database", "estado", "3 significa anulado").unwrap();
    assert_eq!(texts(&played), ["3 significa anulado"]);
}

/// The data of a conversation that goes on is in its file.
#[gpui_kit::test]
fn what_an_earlier_day_shared_is_not_kept_either(cx: &mut TestAppContext) {
    let played = play(cx, "3.9.0");
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    click(cx, "database-agent-close");
    let file = folder(&temp).join("database-agent/sessions/a.jsonl");
    let said = "Shared by the person, 1 rows of 1. Columns first:\n[\"name\"]\n[\"SENTINEL\"]\n";
    let entry = json!({"type": "message", "message": {
        "role": "toolResult", "toolName": "db_screen", "content": [{"type": "text", "text": said}],
    }});
    std::fs::write(&file, format!("{entry}\n")).unwrap();
    desk.agent.update(cx, |agent, _| agent.resume(file.clone()));
    click(cx, "database-assistant");
    let error = remember(&desk, cx, "preference", "a", "Es SENTINEL").unwrap_err();
    assert!(error.contains("rows or messages"), "{error}");
    assert!(played.writes().is_empty());
    remember(&desk, cx, "preference", "a", "Otra cosa").unwrap();
}

#[gpui_kit::test]
fn without_engram_it_says_so_and_goes_on(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let old = play(cx, "3.8.0");
    let (desk, cx) = Desk::open(cx, &temp);
    let trouble = |cx: &VisualTestContext| {
        desk.agent
            .read_with(cx, |agent, _| agent.trouble_for_test())
    };
    assert_eq!(trouble(cx), Some(OLD));
    for (engram, why) in [
        (old.engram(), OLD),
        (
            crate::features::memory::client::Engram::at(String::new()),
            DOWN,
        ),
    ] {
        cx.update(|_, cx| cx.set_global(engram));
        let text = start(&desk, cx);
        assert!(text.contains("no memory") && text.contains(why), "{text}");
        assert!(recall(&desk, cx).unwrap_err().contains(why));
        let error = remember(&desk, cx, "preference", "a", "b").unwrap_err();
        assert!(error.contains(why) && error.contains("Nothing was saved"));
        assert_eq!(trouble(cx), Some(why));
        desk.screen(cx);
        desk.write(cx, "new_query", "SELECT 1").unwrap();
    }
    assert!(old.writes().is_empty() && cards(&desk, cx).is_empty());
}

#[gpui_kit::test]
fn turned_off_it_asks_engram_nothing_and_stays_off(cx: &mut TestAppContext) {
    let played = play(cx, "3.9.0");
    let temp = Temp::new();
    let settings = folder(&temp).join("settings.json");
    std::fs::write(&settings, r#"{"theme":"x"}"#).unwrap();
    let (desk, cx) = Desk::open(cx, &temp);
    remember(&desk, cx, "preference", "a", "KEPT").unwrap();
    click(cx, "database-agent-memory");
    let before = played.asked();
    assert!(start(&desk, cx).contains("turned your memory off"));
    assert!(recall(&desk, cx).is_err());
    assert!(remember(&desk, cx, "preference", "b", "c").is_err());
    assert_eq!(played.asked(), before);
    let kept: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    let off = json!({"theme": "x", "databaseAssistant": {"memory": false}});
    assert_eq!(kept, off);
    let again = super::super::memory::Memory::new(Some(&folder(&temp)));
    assert!(again.is_off_for_test());

    click(cx, "database-agent-memory");
    assert!(start(&desk, cx).contains("KEPT"), "nothing was deleted");
}

/// `tool` is called, and `then` happens once Engram answered what it reads.
fn meanwhile(
    desk: &Desk,
    cx: &mut VisualTestContext,
    played: &Played,
    (tool, params): (&str, Value),
    then: impl FnOnce(&mut VisualTestContext),
) -> String {
    let before = played.asked();
    let request = Request::parse(tool, params);
    let (to, answered) = async_channel::bounded(1);
    desk.agent.update_in(cx, |agent, window, cx| {
        let answer = agent.answer(request, window, cx);
        cx.spawn(async move |_, _| to.try_send(answer.await).unwrap())
            .detach();
    });
    while played.asked() == before {
        assert!(cx.executor().tick(), "nobody asked Engram");
    }
    then(cx);
    cx.run_until_parked();
    let answer = answered.try_recv().expect("nobody answered");
    answer.unwrap_or_else(|why| why)
}

#[gpui_kit::test]
fn what_changes_while_engram_answers_is_checked_again(cx: &mut TestAppContext) {
    let played = play(cx, "3.9.0");
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    on(&desk, cx, "ventas");
    desk.screen(cx);
    remember(&desk, cx, "database", "estado", "HERE").unwrap();
    let writes = played.writes().len();
    let note = json!({"about": "database", "topic": "otra", "text": "LATE"});
    let calls = || {
        [
            ("start", json!({})),
            ("db_recall", json!({})),
            ("db_remember", note.clone()),
        ]
    };
    for call in calls() {
        let text = meanwhile(&desk, cx, &played, call.clone(), |cx| {
            on(&desk, cx, "otra");
        });
        assert!(!text.contains("HERE"), "{}: {text}", call.0);
        on(&desk, cx, "ventas");
    }
    for call in calls() {
        let text = meanwhile(&desk, cx, &played, call.clone(), |cx| {
            desk.agent.update(cx, |agent, cx| agent.turn_memory(cx));
        });
        assert!(
            text.contains("turned your memory off"),
            "{}: {text}",
            call.0
        );
        assert!(!text.contains("HERE"), "{}: {text}", call.0);
        desk.agent.update(cx, |agent, cx| agent.turn_memory(cx));
        cx.run_until_parked();
    }
    assert_eq!(played.writes().len(), writes, "nothing was written");
}

#[gpui_kit::test]
fn a_project_is_read_only_when_chosen_and_never_written(cx: &mut TestAppContext) {
    let played = play(cx, "3.9.0");
    played.add("mi app", "estados", "Estados", "3 = THEIRS");
    let temp = Temp::new();
    let (desk, cx) = Desk::open(cx, &temp);
    assert!(!recall(&desk, cx).unwrap().contains("THEIRS"));
    let choose = |cx: &mut VisualTestContext, project: &str| {
        desk.view.update(cx, |view, cx| {
            let mut connection = crate::features::database::tests::connection(true);
            connection.memory_project = Some(project.into());
            view.select(&connection, cx);
        });
    };
    choose(cx, "mi app");
    let text = start(&desk, cx);
    assert!(
        text.contains("mi app") && !text.contains("THEIRS"),
        "{text}"
    );
    let text = recall(&desk, cx).unwrap();
    assert!(
        text.contains("THEIRS")
            && text.contains("project \"mi app\"")
            && text.contains("2027-01-02")
    );
    remember(&desk, cx, "preference", "a", "b").unwrap();
    choose(cx, "gone");
    assert!(
        recall(&desk, cx)
            .unwrap()
            .contains("isn't in Engram any more")
    );
    // By hand, its own: the notes of every database are there.
    desk.screen(cx);
    choose(cx, PROJECT);
    assert!(!recall(&desk, cx).unwrap().contains("From the memory"));
    assert_eq!(played.rows("mi app").len(), 1);
    let mut writes = played.writes().into_iter();
    assert!(writes.all(|(.., body)| body["project"] == PROJECT));
}

#[gpui_kit::test]
fn the_form_lists_the_projects_and_saves_the_chosen_one(cx: &mut TestAppContext) {
    let played = play(cx, "3.9.0");
    played.add("mi app", "a", "a", "a");
    played.add(PROJECT, "b", "b", "b");
    let temp = Temp::new();
    let mut saved = connection("7");
    store::update(&temp.connections(), |list| list.push(saved.clone())).unwrap();
    let (desk, cx) = Desk::open(cx, &temp);
    let form = |cx: &mut VisualTestContext, of: &gentle_core::sql::connection::Connection| {
        desk.screen.update_in(cx, |screen, window, cx| {
            screen.edit(Some(of.clone()), window, cx)
        });
        cx.run_until_parked();
        cx.read(|cx| desk.screen.read(cx).view())
    };
    let view = form(cx, &saved);
    assert!(cx.debug_bounds("database-form-memory").is_some());
    view.update_in(cx, |view, window, cx| {
        let form = view.connections.form.as_mut().unwrap();
        assert_eq!(form.memory.chosen, None);
        assert_eq!(
            form.memory.known_for_test(),
            Some(&Ok(vec!["mi app".to_owned()]))
        );
        form.memory.chosen = Some("mi app".into());
        view.submit(false, window, cx);
    });
    let list = store::load(&temp.connections()).unwrap();
    assert_eq!(list[0].memory_project(), Some("mi app"));

    // One that is gone is said, and stays until another is chosen.
    saved.memory_project = Some("gone".into());
    let view = form(cx, &saved);
    view.read_with(cx, |view, _| {
        let form = view.connections.form.as_ref().unwrap();
        assert_eq!(form.memory.chosen.as_deref(), Some("gone"));
        let note = form.memory.note_for_test();
        assert!(
            note.contains("gone") && note.contains("isn't in Engram"),
            "{note}"
        );
    });
}
