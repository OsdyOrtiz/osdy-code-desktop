use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use gentle_core::office::world::{CastMember, Role};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, Focusable as _, base::Root};
use pi_rpc::{Incoming, LaunchSpec, PiProcess, UiMethod, UiRequest};
use serde_json::{Value, json};

use super::super::{Characters, CreatorEvent, OfficeSession, OfficeView};
use super::{ErrorCode, OfficePanel, Reply, SessionView};
use crate::features::office::TestDir;
use crate::features::remote::root_workspace;
use crate::features::workspace::{remote_test_selection, with_remote_test_workspace};

/// Appends every command it reads to a file, and answers none.
const LISTENER: &str = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#;

struct Agent {
    view: Entity<SessionView>,
    window: AnyWindowHandle,
    process: Arc<PiProcess>,
    _incoming: async_channel::Receiver<Incoming>,
    log: PathBuf,
}

impl Agent {
    /// Everything the backend was sent since the last call, by type and value.
    fn heard(&self) -> Vec<Value> {
        drop(self.process.try_request(json!({"type": "marker"})).unwrap());
        for _ in 0..1000 {
            let read: Vec<Value> = std::fs::read_to_string(&self.log)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect();
            if read.last().is_some_and(|last| last["type"] == "marker") {
                std::fs::write(&self.log, "").unwrap();
                return read
                    .into_iter()
                    .filter(|command| command["type"] != "marker")
                    .collect();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the backend didn't read its commands");
    }

    fn receive(&self, batch: Vec<Incoming>, cx: &mut VisualTestContext) {
        TestAppContext::update(cx, |cx| {
            self.window.update(cx, |_, window, cx| {
                self.view
                    .update(cx, |view, cx| view.receive_for_test(batch, window, cx))
            })
        })
        .unwrap();
    }

    fn waits(&self, cx: &mut VisualTestContext) -> bool {
        self.view.read_with(cx, |view, _| view.needs_you())
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.process.shutdown(Duration::ZERO);
    }
}

fn ask(id: &str, method: UiMethod) -> Vec<Incoming> {
    vec![Incoming::Ui(UiRequest {
        id: id.into(),
        timeout: None,
        method,
    })]
}

fn confirm(id: &str, message: &str) -> Vec<Incoming> {
    ask(
        id,
        UiMethod::Confirm {
            title: "Deploy".into(),
            message: message.into(),
        },
    )
}

fn init(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shared::themes::init(cx);
        crate::features::browser::init(cx);
        crate::features::hydration::init(cx);
        crate::features::active_break::init(cx);
        cx.set_reduce_motion(true);
    });
}

/// A window with `count` agent tabs, each with its own backend.
fn agents(cx: &mut TestAppContext, dir: &TestDir, name: &str, count: usize) -> Vec<Agent> {
    let made = Rc::new(RefCell::new(Vec::new()));
    // Missing, so the tabs start no backend of their own.
    let root = dir.join("missing-cwd");
    let (base, name, out) = (dir.join("."), name.to_owned(), made.clone());
    with_remote_test_workspace(cx, root.clone(), vec![], move |workspace, window, cx| {
        let scope = window.window_handle().window_id().as_u64();
        let space = workspace.remote_workspaces(scope, cx)[0].id.clone();
        for ix in 0..count {
            let tab = workspace
                .resume_remote_tab(&space, root.join(format!("{ix}.jsonl")), window, cx)
                .unwrap();
            let view = workspace.remote_session(&tab.agent_ids[0]).unwrap().clone();
            let log = base.join(format!("{name}-{ix}.log"));
            let (process, incoming) = PiProcess::spawn(&LaunchSpec {
                program: "/bin/sh".into(),
                args: vec![
                    "-c".into(),
                    LISTENER.into(),
                    "sh".into(),
                    log.to_string_lossy().into_owned(),
                ],
                cwd: base.clone(),
                env: Vec::new(),
                launcher: "/bin/sh".into(),
                bundled: None,
            })
            .unwrap();
            view.update(cx, |view, _| view.set_process_for_test(process.clone()));
            out.borrow_mut().push(Agent {
                view,
                window: window.window_handle(),
                process,
                _incoming: incoming,
                log,
            });
        }
    });
    made.take()
}

fn poll(office: &Entity<OfficeView>, cx: &mut VisualTestContext) -> bool {
    let changed = TestAppContext::update(cx, |cx| {
        // Every test window installs the keymap again: once is enough.
        cx.clear_key_bindings();
        gpui_kit::init(cx);
        office.update(cx, |office, cx| {
            let changed = office.poll(cx);
            cx.notify();
            changed
        })
    });
    cx.run_until_parked();
    changed
}

fn choose(office: &Entity<OfficeView>, agent: &Agent, cx: &mut VisualTestContext) {
    office.update(cx, |office, cx| {
        let id = office
            .sessions
            .iter()
            .find(|s| s.target.as_ref().is_some_and(|t| t.agent == agent.view))
            .unwrap()
            .state
            .id
            .clone();
        office.choose(id, false, cx);
    });
    cx.run_until_parked();
}

fn panel(office: &Entity<OfficeView>, cx: &mut VisualTestContext) -> Entity<OfficePanel> {
    office.read_with(cx, |office, _| office.panel.clone())
}

/// Write in the shown agent's composer with the keyboard.
fn write(panel: &Entity<OfficePanel>, agent: &Agent, text: &str, cx: &mut VisualTestContext) {
    let id = agent.view.entity_id();
    let state = panel.read_with(cx, |panel, _| panel.drafts[&id].message.clone());
    cx.update(|window, cx| state.update(cx, |state, cx| state.focus(window, cx)));
    cx.simulate_input(text);
}

/// Enter as the systems send it: without the newline `simulate_keystrokes` types.
fn enter(cx: &mut VisualTestContext) {
    cx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.run_until_parked();
}

fn draft(panel: &Entity<OfficePanel>, agent: &Agent, cx: &mut VisualTestContext) -> String {
    let id = agent.view.entity_id();
    panel.read_with(cx, |panel, cx| {
        panel.drafts[&id].message.read(cx).value().to_string()
    })
}

fn failure(
    panel: &Entity<OfficePanel>,
    agent: &Agent,
    cx: &mut VisualTestContext,
) -> Option<ErrorCode> {
    let id = agent.view.entity_id();
    panel.read_with(cx, |panel, _| panel.drafts[&id].failure)
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} isn't drawn"));
    cx.simulate_click(at.center(), Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn enter_sends_to_the_chosen_agent_only_and_each_agent_keeps_its_draft(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let one = agents(cx, &dir, "one", 2);
    let two = agents(cx, &dir, "two", 1);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    let panel = panel(&office, cx);

    choose(&office, &one[1], cx);
    write(&panel, &one[1], "half a thought", cx);
    choose(&office, &two[0], cx);
    write(&panel, &two[0], "  Run the tests ", cx);
    enter(cx);

    let sent = two[0].heard();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        (&sent[0]["type"], &sent[0]["message"]),
        (&json!("prompt"), &json!("Run the tests"))
    );
    assert!(one.iter().all(|agent| agent.heard().is_empty()));
    assert_eq!(draft(&panel, &two[0], cx), "");
    assert_eq!(failure(&panel, &two[0], cx), None);
    assert_eq!(draft(&panel, &one[1], cx), "half a thought");
}

#[gpui::test]
fn a_message_that_cannot_be_sent_stays_written(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let one = agents(cx, &dir, "one", 1);
    let two = agents(cx, &dir, "two", 1);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    let panel = panel(&office, cx);

    // The agent's backend stopped.
    choose(&office, &one[0], cx);
    write(&panel, &one[0], "Not delivered", cx);
    one[0].process.shutdown(Duration::ZERO);
    let items = |cx: &mut VisualTestContext| {
        one[0].view.read_with(cx, |view, _| {
            let (items, running, _) = view.remote_transcript();
            (items.len(), running)
        })
    };
    let before = items(cx);
    enter(cx);
    assert_eq!(draft(&panel, &one[0], cx), "Not delivered");
    assert_eq!(failure(&panel, &one[0], cx), Some(ErrorCode::NotReady));
    assert_eq!(items(cx), before);

    // Its window closed since the panel was drawn, though the agent lives on.
    choose(&office, &two[0], cx);
    write(&panel, &two[0], "Too late", cx);
    TestAppContext::update(cx, |cx| {
        two[0]
            .window
            .update(cx, |_, window, _| window.remove_window())
    })
    .unwrap();
    enter(cx);
    assert_eq!(draft(&panel, &two[0], cx), "Too late");
    assert_eq!(failure(&panel, &two[0], cx), Some(ErrorCode::NotFound));
    assert!(two[0].heard().is_empty());
}

#[gpui::test]
fn an_answer_goes_to_the_drawn_question_or_nowhere(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 2);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    // Both agents wait on a request with the same id.
    for agent in &agents {
        agent.receive(confirm("req", "To staging?"), cx);
    }
    poll(&office, cx);
    choose(&office, &agents[1], cx);
    click("office-yes-0", cx);
    assert_eq!(
        agents[1].heard(),
        [json!({"type": "extension_ui_response", "id": "req", "confirmed": true})]
    );
    assert!(agents[0].heard().is_empty());
    assert_eq!((agents[0].waits(cx), agents[1].waits(cx)), (true, false));
    assert!(cx.debug_bounds("office-yes-0").is_none());

    // The question under a reused id is another one by the time of the click.
    choose(&office, &agents[0], cx);
    agents[0]
        .view
        .update(cx, |view, cx| view.close_dialogs_for_test(cx));
    agents[0].receive(confirm("req", "To production?"), cx);
    click("office-yes-0", cx);
    assert!(agents[0].heard().is_empty());
    assert!(agents[0].waits(cx));
    let panel = panel(&office, cx);
    assert_eq!(
        failure(&panel, &agents[0], cx),
        Some(ErrorCode::StaleRequest)
    );
}

#[gpui::test]
fn a_written_answer_survives_a_failure_and_a_cut_question_is_left_to_its_tab(
    cx: &mut TestAppContext,
) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 2);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    agents[0].receive(
        ask(
            "name",
            UiMethod::Input {
                title: "Branch name".into(),
                placeholder: None,
            },
        ),
        cx,
    );
    agents[1].receive(confirm("long", &"x".repeat(20 * 1024)), cx);
    poll(&office, cx);
    let panel = panel(&office, cx);
    choose(&office, &agents[0], cx);
    let id = agents[0].view.entity_id();
    let answer = panel.read_with(cx, |panel, _| {
        panel.drafts[&id].answer.as_ref().unwrap().text.clone()
    });
    cx.update(|window, cx| answer.update(cx, |state, cx| state.focus(window, cx)));
    cx.simulate_input("feat/x");
    agents[0].process.shutdown(Duration::ZERO);
    enter(cx);
    assert_eq!(failure(&panel, &agents[0], cx), Some(ErrorCode::NotReady));
    assert!(agents[0].waits(cx));
    panel.read_with(cx, |panel, cx| {
        let kept = panel.drafts[&id].answer.as_ref().unwrap();
        assert_eq!(kept.text.read(cx).value().as_ref(), "feat/x");
    });

    choose(&office, &agents[1], cx);
    assert!(cx.debug_bounds("office-yes-0").is_none());
    let shown_tab = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| {
            agents[1].window.read::<Root, _, _>(cx, |root, cx| {
                let workspace = root_workspace(root.read(cx)).unwrap();
                remote_test_selection(workspace.read(cx)).1
            })
        })
        .unwrap()
    };
    let before = shown_tab(cx);
    click("office-go-to-tab", cx);
    assert_ne!(shown_tab(cx), before);
    assert_eq!(failure(&panel, &agents[1], cx), None);
    assert!(agents[1].waits(cx));
}

#[gpui::test]
fn a_streaming_reply_updates_the_panel_without_changing_the_scene(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 2);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    agents[0].receive(
        vec![
            Incoming::Event(json!({"type": "agent_start"})),
            Incoming::Event(
                json!({"type": "message_start", "message": {"role": "assistant", "content": []}}),
            ),
        ],
        cx,
    );
    agents[1].receive(
        vec![Incoming::Event(
            json!({"type": "message_start", "message": {"role": "user", "content": "Other session"}}),
        )],
        cx,
    );
    assert!(poll(&office, cx));
    choose(&office, &agents[0], cx);
    let texts = |cx: &mut VisualTestContext| {
        panel(&office, cx).read_with(cx, |panel, _| {
            let detail = panel.shown.as_ref().unwrap().detail.as_ref().unwrap();
            detail
                .conversation
                .messages
                .iter()
                .map(|m| m.text.clone())
                .collect::<Vec<_>>()
        })
    };
    assert!(texts(cx).is_empty());
    for (delta, whole) in [("Looking", "Looking"), (" at it", "Looking at it")] {
        agents[0].receive(
            vec![Incoming::Event(json!({
                "type": "message_update",
                "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": delta},
            }))],
            cx,
        );
        assert!(!poll(&office, cx), "the scene has nothing new to draw");
        assert_eq!(texts(cx), [whole]);
    }
}

#[gpui::test]
fn a_tab_that_has_not_started_has_nobody_to_write_to(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    choose(&office, &agents[0], cx);
    assert!(cx.debug_bounds("office-composer").is_some());
    office.update(cx, |office, cx| {
        office.adopt(vec![OfficeSession {
            state: gentle_core::office::world::SessionState {
                id: "lazy".into(),
                started: false,
                running: false,
                needs_you: false,
                helpers: Vec::new(),
            },
            title: "Session".into(),
            workspace: "Space".into(),
            target: None,
        }]);
        office.sync_panel(cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("office-composer").is_none());
}

#[gpui::test]
fn an_office_in_the_agents_own_window_answers_and_keeps_the_keyboard(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let window = agents[0].window;
    let cx = &mut VisualTestContext::from_window(window, cx);
    agents[0].receive(confirm("req", "Continue?"), cx);
    let office = cx.update(|window, cx| {
        let office = cx.new(|cx| OfficeView::new(window, cx));
        office.focus_handle(cx).focus(window, cx);
        office
    });
    poll(&office, cx);
    let panel = panel(&office, cx);
    let id = agents[0].view.entity_id();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.prepare(window, cx);
            let question = panel.shown.as_ref().unwrap().detail.as_ref().unwrap();
            let question = question.question.clone().unwrap();
            panel.answer(id, question, Reply::Confirmed(false), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(
        agents[0].heard(),
        [json!({"type": "extension_ui_response", "id": "req", "confirmed": false})]
    );
    assert!(cx.update(|window, cx| office.focus_handle(cx).is_focused(window)));
}

#[gpui::test]
fn saved_characters_reach_every_window_and_the_boss_only_its_session(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let team = agents(cx, &dir, "one", 2);
    let other = cx.add_window(OfficeView::new);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    choose(&office, &team[1], cx);
    let boss = |office: &OfficeView, ix: usize| office.world.boss(&office.sessions[ix].state.id);
    let first = office.read_with(cx, |office, _| boss(office, 0));

    click("office-characters", cx);
    click("creator-boss-6", cx);
    click("creator-use-boss", cx);
    // The save is for the session the creator was opened on.
    choose(&office, &team[0], cx);
    click("creator-save", cx);
    office.read_with(cx, |office, _| {
        assert!(office.editing.is_none());
        assert_eq!((boss(office, 0), boss(office, 1)), (first, Some(6)));
    });

    let member = CastMember::Role(Role::Worker);
    let mut edited = Characters::default();
    edited.look_mut(member).cap = true;
    click("office-characters", cx);
    let creator = office.read_with(cx, |office, _| {
        office.editing.as_ref().unwrap().creator.clone()
    });
    creator.update(cx, |_, cx| {
        cx.emit(CreatorEvent::Saved {
            characters: Box::new(edited.clone()),
            boss: None,
        })
    });
    cx.run_until_parked();
    for office in [office.clone(), other.root(cx).unwrap()] {
        office.read_with(cx, |office, _| {
            assert_eq!(office.world.characters(), &edited);
        });
    }

    click("office-characters", cx);
    click("creator-cancel", cx);
    office.read_with(cx, |office, _| {
        assert!(office.editing.is_none());
        assert_eq!(boss(office, 1), Some(6));
    });
}
