use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use gentle_core::office::{
    Annex, Prop, Rgb, SpriteKey, Theme,
    world::{CastMember, Lineup, Role},
};
use gentle_core::remote::protocol::ErrorCode;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, Focusable as _, ScrollDelta, ScrollEvent,
    Window, base::Root, point, px, size,
};
use pi_rpc::{Incoming, LaunchSpec, PiProcess, UiMethod, UiRequest};
use serde_json::{Value, json};

use super::super::{Cast, Characters, CreatorEvent, OfficeSession, OfficeView};
use super::{OfficePanel, Refusal, Reply, SessionView};
use crate::features::office::TestDir;
use crate::features::remote::root_workspace;
use crate::features::workspace::{remote_test_selection, with_remote_test_workspace};

mod close;

/// Appends every command it reads to a file, and answers only what replaces
/// the conversation and says which one it is, starting with the one it was
/// opened on (its second argument), and markers. A new one has no file until its
/// first prompt. Next to its log, `.gate` holds a new conversation back while
/// it exists, `.cancel` cancels it and `.state` is what `get_state` answers.
const LISTENER: &str = r#"
value() { printf '%s' "$line" | sed 's/.*"'"$1"'":"\([^"]*\)".*/\1/'; }
answer() { printf '{"type":"response","id":"%s","success":true,"data":%s}\n' "$(value id)" "$1"; }
new=0
file='"sessionFile":"'"$2"'"'
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    case "$line" in
        *'"type":"new_session"'*)
            while [ -e "$1.gate" ]; do sleep 0.01; done
            if [ -e "$1.cancel" ]; then answer '{"cancelled":true}'
            else new=$((new + 1)); file=''; answer '{}'; fi ;;
        *'"type":"switch_session"'*) file='"sessionFile":"'"$(value sessionPath)"'"'; answer '{}' ;;
        *'"type":"marker"'*) answer '{}' ;;
        *'"type":"prompt"'*) [ -n "$file" ] || file='"sessionFile":"missing/new-'"$new"'.jsonl"' ;;
        *'"type":"get_state"'*)
            if [ -e "$1.state" ]; then answer "$(cat "$1.state")"; else answer "{$file}"; fi ;;
    esac
done"#;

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
        // Not one of `settle`'s, which can be the last line before this one.
        let own = json!({"type": "marker", "for": "heard"});
        drop(self.process.try_request(own).unwrap());
        for _ in 0..1000 {
            let read: Vec<Value> = std::fs::read_to_string(&self.log)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect();
            if read.last().is_some_and(|last| last["for"] == "heard") {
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

    /// Write or remove one of the files that steer [`LISTENER`].
    fn steer(&self, name: &str, text: Option<&str>) {
        let path = PathBuf::from(format!("{}.{name}", self.log.display()));
        match text {
            Some(text) => std::fs::write(path, text).unwrap(),
            None => std::fs::remove_file(path).unwrap(),
        }
    }

    fn new_session(&self, cx: &mut VisualTestContext) {
        TestAppContext::update(cx, |cx| {
            self.window.update(cx, |_, window, cx| {
                self.view
                    .update(cx, |view, cx| view.new_session(window, cx))
            })
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Wait until the backend answered everything it was sent.
    fn settle(&self, cx: &mut VisualTestContext) {
        for _ in 0..2 {
            // What an answer makes the app send is answered the second time.
            smol::block_on(self.process.request(json!({"type": "marker"}))).unwrap();
            cx.run_until_parked();
        }
    }

    /// Change the conversation with `f` and wait for the backend to say which
    /// one the agent has now.
    fn switches(
        &self,
        cx: &mut VisualTestContext,
        f: impl FnOnce(&mut SessionView, &mut Window, &mut Context<SessionView>),
    ) {
        TestAppContext::update(cx, |cx| {
            self.window.update(cx, |_, window, cx| {
                self.view.update(cx, |v, cx| f(v, window, cx))
            })
        })
        .unwrap();
        let asked = |read: &[Value]| read.iter().any(|c| c["type"] == "get_state");
        let mut read = Vec::new();
        for _ in 0..1000 {
            cx.run_until_parked();
            read.extend(self.heard());
            if asked(&read) {
                // Its answer comes from the process's reader thread.
                std::thread::sleep(Duration::from_millis(100));
                cx.run_until_parked();
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the conversation didn't change: {read:?}");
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
            let file = view.read(cx).session_file().unwrap();
            let log = base.join(format!("{name}-{ix}.log"));
            let (process, incoming) = PiProcess::spawn(&LaunchSpec {
                program: "/bin/sh".into(),
                args: vec![
                    "-c".into(),
                    LISTENER.into(),
                    "sh".into(),
                    log.to_string_lossy().into_owned(),
                    file.to_string_lossy().into_owned(),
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
    panel.read_with(cx, |panel, _| match panel.drafts[&id].failure {
        Some(Refusal::Code(code)) => Some(code),
        Some(Refusal::OtherConversation) => panic!("another conversation"),
        None => None,
    })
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

fn prompts(agent: &Agent) -> Vec<Value> {
    let heard = agent.heard().into_iter();
    heard.filter(|c| c["type"] == "prompt").collect()
}

#[gpui::test]
fn a_draft_stays_with_its_conversation(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let agent = &agents[0];
    let first = agent
        .view
        .read_with(cx, |view, _| view.session_file().unwrap());
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    let panel = panel(&office, cx);
    write(&panel, agent, "for the first", cx);

    // Drawn for the first conversation, sent when the agent has another.
    agent.switches(cx, |view, window, cx| view.new_session(window, cx));
    enter(cx);
    assert_eq!(prompts(agent), [] as [Value; 0]);
    assert!(
        agent
            .view
            .read_with(cx, |v, _| v.remote_transcript().0.is_empty())
    );
    poll(&office, cx);
    assert_eq!(draft(&panel, agent, cx), "");
    let id = agent.view.entity_id();
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.drafts[&id].failure, Some(Refusal::OtherConversation));
    });

    write(&panel, agent, "for the second", cx);
    let back = first.clone();
    agent.switches(cx, |view, _, cx| view.open_session(back, cx));
    poll(&office, cx);
    assert_eq!(draft(&panel, agent, cx), "for the first");
    write(&panel, agent, "", cx);
    enter(cx);
    let sent = prompts(agent);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["message"], "for the first");
}

#[gpui::test]
fn a_message_is_not_sent_while_the_conversation_is_being_replaced(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let agent = &agents[0];
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    let panel = panel(&office, cx);
    write(&panel, agent, "for the first", cx);
    // Asked, and not answered yet: the backend reads what follows in the new one.
    TestAppContext::update(cx, |cx| {
        agent.window.update(cx, |_, window, cx| {
            agent
                .view
                .update(cx, |view, cx| view.new_session(window, cx))
        })
    })
    .unwrap();
    cx.update(|window, cx| {
        let id = agent.view.entity_id();
        panel.update(cx, |panel, cx| panel.send(id, window, cx));
    });
    assert_eq!(prompts(agent), [] as [Value; 0]);
}

#[gpui::test]
fn an_agent_first_chosen_while_its_conversation_changes_takes_no_text(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 2);
    let agent = &agents[1];
    let old = json!({"type": "message_start", "message": {"role": "user", "content": "Old"}});
    let (office, cx) = cx.add_window_view(OfficeView::new);
    agent.receive(vec![Incoming::Event(old)], cx);
    poll(&office, cx);
    agent.steer("gate", Some(""));
    agent.new_session(cx);
    agent.receive(confirm("req", "Leave this conversation?"), cx);
    poll(&office, cx);
    choose(&office, agent, cx);
    let panel = panel(&office, cx);
    // Its conversation and its question are there, and no composer.
    panel.read_with(cx, |panel, _| {
        let detail = panel.shown.as_ref().unwrap().detail.as_ref().unwrap();
        assert_eq!(detail.conversation.messages[0].text, "Old");
    });
    assert!(cx.debug_bounds("office-yes-0").is_some());
    assert!(cx.debug_bounds("office-composer").is_none());
    assert!(cx.debug_bounds("office-changing").is_some());
    write(&panel, agent, "about the old one", cx);
    agent.steer("gate", None);
    agent.settle(cx);
    poll(&office, cx);
    assert!(cx.debug_bounds("office-composer").is_some());
    assert!(cx.debug_bounds("office-changing").is_none());
    assert_eq!(draft(&panel, agent, cx), "");
    enter(cx);
    assert_eq!(prompts(agent), [] as [Value; 0]);

    write(&panel, agent, "about the new one", cx);
    enter(cx);
    assert_eq!(prompts(agent)[0]["message"], "about the new one");
}

#[gpui::test]
fn a_draft_can_be_sent_after_its_conversations_change_is_cancelled(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let agent = &agents[0];
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    let panel = panel(&office, cx);
    write(&panel, agent, "for the first", cx);
    let file = agent.view.read_with(cx, |view, _| view.session_file());
    agent.steer("cancel", Some(""));
    // Its answer arrives while the change is still under way.
    (agent.view).update(cx, |view, cx| view.refresh_state_for_test(cx));
    agent.new_session(cx);
    agent.settle(cx);
    assert_eq!(agent.view.read_with(cx, |v, _| v.session_file()), file);
    poll(&office, cx);
    assert_eq!(draft(&panel, agent, cx), "for the first");
    enter(cx);
    assert_eq!(prompts(agent)[0]["message"], "for the first");
    assert_eq!(draft(&panel, agent, cx), "");
}

#[gpui::test]
fn a_draft_stays_while_its_file_is_reported_late_or_by_another_path(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let file = dir.join("same.jsonl");
    std::fs::write(&file, "").unwrap();
    std::fs::create_dir(dir.join("sub")).unwrap();
    let again = dir.join("sub").join("..").join("same.jsonl");
    let agents = agents(cx, &dir, "one", 1);
    let agent = &agents[0];
    let (office, cx) = cx.add_window_view(OfficeView::new);
    let panel = panel(&office, cx);
    for (ix, state) in [
        json!({"sessionFile": file}),
        json!({}),
        json!({"sessionFile": again}),
    ]
    .into_iter()
    .enumerate()
    {
        agent.steer("state", Some(&state.to_string()));
        (agent.view).update(cx, |view, cx| view.refresh_state_for_test(cx));
        agent.settle(cx);
        poll(&office, cx);
        if ix == 0 {
            write(&panel, agent, "same conversation", cx);
        }
        assert_eq!(draft(&panel, agent, cx), "same conversation", "{state}");
    }
    enter(cx);
    assert_eq!(prompts(agent)[0]["message"], "same conversation");
}

#[gpui::test]
fn a_message_is_not_sent_while_gentle_shell_switches_the_session(cx: &mut TestAppContext) {
    use crate::features::session::ReadRequest;
    use pi_rpc::desktop_rpc::{PROMPT_COMMAND, SCHEMA, WIDGET_KEY};

    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let agent = &agents[0];
    let (office, cx) = cx.add_window_view(OfficeView::new);
    let reply = |mut record: Value, cx: &mut VisualTestContext| {
        record["schema"] = json!(SCHEMA);
        record["kind"] = json!("response");
        let method = UiMethod::SetWidget {
            key: WIDGET_KEY.into(),
            lines: Some(vec![record.to_string()]),
            placement: None,
        };
        agent.receive(ask("desktop", method), cx);
    };
    let probe = (agent.view).update(cx, |view, _| view.expect_desktop_capabilities_for_test());
    let methods = ["capabilities", "switch_session"];
    let data = json!({"schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
        "methods": methods, "events": []});
    reply(json!({"requestId": probe, "ok": true, "data": data}), cx);
    // The channel asks for a snapshot before anything else.
    let asked = prompts(agent)[0]["message"].as_str().unwrap().to_owned();
    let asked: Value = serde_json::from_str(&asked[asked.find('{').unwrap()..]).unwrap();
    let id = &asked["requestId"];
    let data = json!({"schema": SCHEMA, "sequence": 0, "state": {}});
    reply(json!({"requestId": id, "ok": true, "data": data}), cx);
    poll(&office, cx);
    let panel = panel(&office, cx);
    write(&panel, agent, "for the first", cx);
    // As the Sessions screen does.
    let switch = ReadRequest::SwitchSession {
        id: "other".into(),
        scope: None,
    };
    (agent.view).update(cx, |view, cx| view.read(switch, cx).unwrap());
    enter(cx);
    let sent = prompts(agent);
    let messages: Vec<_> = sent.iter().filter_map(|c| c["message"].as_str()).collect();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("switch_session"), "{messages:?}");
    assert_eq!(draft(&panel, agent, cx), "for the first");
    assert_eq!(failure(&panel, agent, cx), Some(ErrorCode::NotReady));
}

#[gpui::test]
fn a_new_conversation_keeps_its_draft_when_it_gets_its_file(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let agent = &agents[0];
    let (office, cx) = cx.add_window_view(OfficeView::new);
    agent.switches(cx, |view, window, cx| view.new_session(window, cx));
    poll(&office, cx);
    let panel = panel(&office, cx);
    assert_eq!(agent.view.read_with(cx, |v, _| v.session_file()), None);
    write(&panel, agent, "Hello", cx);
    enter(cx);
    write(&panel, agent, "and then", cx);
    agent.switches(cx, |view, _, cx| view.refresh_state_for_test(cx));
    assert!(agent.view.read_with(cx, |v, _| v.session_file()).is_some());
    poll(&office, cx);
    assert_eq!(draft(&panel, agent, cx), "and then");
    enter(cx);
    assert_eq!(draft(&panel, agent, cx), "");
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
fn an_identical_question_does_not_take_the_old_ones_answer(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let agent = &agents[0];
    let (office, cx) = cx.add_window_view(OfficeView::new);
    agent.receive(confirm("req", "Continue?"), cx);
    poll(&office, cx);
    agent
        .view
        .update(cx, |view, cx| view.close_dialogs_for_test(cx));
    agent.receive(confirm("req", "Continue?"), cx);
    click("office-yes-0", cx);
    assert!(agent.heard().is_empty());
    assert!(agent.waits(cx));
    let panel = panel(&office, cx);
    assert_eq!(failure(&panel, agent, cx), Some(ErrorCode::StaleRequest));
    // The new one is drawn by then.
    click("office-yes-0", cx);
    assert_eq!(
        agent.heard(),
        [json!({"type": "extension_ui_response", "id": "req", "confirmed": true})]
    );
}

#[gpui::test]
fn a_question_only_its_tab_can_answer_takes_nothing_here(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let agent = &agents[0];
    let (office, cx) = cx.add_window_view(OfficeView::new);
    agent.receive(confirm("long", &"x".repeat(20 * 1024)), cx);
    poll(&office, cx);
    let target = office.read_with(cx, |office, _| office.sessions[0].target.clone().unwrap());
    let refused = TestAppContext::update(cx, |cx| {
        let question = target.detail(cx).unwrap().question.unwrap();
        assert_eq!(question.form, None);
        target.answer(&question, Reply::Cancelled, cx)
    });
    assert_eq!(refused, Err(ErrorCode::BadRequest));
    assert!(agent.heard().is_empty());
    assert!(agent.waits(cx));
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
        office.adopt(
            vec![OfficeSession {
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
            }],
            cx,
        );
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
    let boss = |office: &OfficeView, ix: usize| {
        let id = &office.sessions[ix].state.id;
        office.world.lineup(id).map(|lineup| lineup.boss)
    };
    let first = office.read_with(cx, |office, _| boss(office, 0));

    click("office-characters", cx);
    click("creator-boss-5", cx);
    click("creator-use-boss", cx);
    // The save is for the session the creator was opened on.
    choose(&office, &team[0], cx);
    click("creator-save", cx);
    office.read_with(cx, |office, _| {
        assert!(office.editing.is_none());
        assert_eq!(
            (boss(office, 0), boss(office, 1)),
            (first, Some(CastMember::Boss(5)))
        );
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
            characters: Some(Box::new(edited.clone())),
            lineup: None,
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
        assert_eq!(boss(office, 1), Some(CastMember::Boss(5)));
    });
}

fn lineup(office: &OfficeView, agent: &Agent) -> Lineup {
    let shows = |s: &&OfficeSession| s.target.as_ref().is_some_and(|t| t.agent == agent.view);
    let session = office.sessions.iter().find(shows).unwrap();
    office.world.lineup(&session.state.id).unwrap()
}

fn boss(office: &OfficeView, agent: &Agent) -> usize {
    match lineup(office, agent).boss {
        CastMember::Boss(boss) => boss,
        CastMember::Role(role) => panic!("{role:?}"),
    }
}

/// Give the chosen session boss `new` in the creator.
fn choose_boss(office: &Entity<OfficeView>, new: &'static str, cx: &mut VisualTestContext) {
    click("office-characters", cx);
    click(new, cx);
    click("creator-use-boss", cx);
    click("creator-save", cx);
    assert!(office.read_with(cx, |office, _| office.editing.is_none()));
}

#[gpui::test]
fn a_chosen_boss_shows_in_every_windows_office(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let team = agents(cx, &dir, "one", 2);
    let other = cx.add_window(OfficeView::new);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    let other = other.root(cx).unwrap();
    poll(&office, cx);
    choose(&office, &team[1], cx);
    choose_boss(&office, "creator-boss-5", cx);
    // The session first appears there after the choice.
    poll(&other, cx);
    let bosses = |office: &Entity<OfficeView>, cx: &mut VisualTestContext| {
        office.read_with(cx, |office, _| {
            (boss(office, &team[0]), boss(office, &team[1]))
        })
    };
    assert_eq!(bosses(&other, cx), (0, 5));
    choose(&office, &team[0], cx);
    choose_boss(&office, "creator-boss-2", cx);
    assert_eq!(bosses(&other, cx), (2, 5));
    assert_eq!(bosses(&office, cx), (2, 5));

    // Editing characters doesn't choose who the session has: each office
    // keeps the boss it gave it.
    let id = office.read_with(cx, |office, _| office.sessions[0].state.id.clone());
    TestAppContext::update(cx, |cx| cx.global_mut::<Cast>().lineups.clear());
    other.update(cx, |other, _| {
        let mut lineup = other.world.lineup(&id).unwrap();
        lineup.boss = CastMember::Boss(4);
        other.world.set_lineup(&id, lineup);
    });
    click("office-characters", cx);
    let creator = office.read_with(cx, |office, _| {
        office.editing.as_ref().unwrap().creator.clone()
    });
    creator.update(cx, |_, cx| {
        cx.emit(CreatorEvent::Saved {
            characters: Some(Box::default()),
            lineup: None,
        })
    });
    cx.run_until_parked();
    assert_eq!(bosses(&other, cx).0, 4);
}

#[gpui::test]
fn a_replaced_teammate_shows_in_every_windows_office_of_its_session_only(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let team = agents(cx, &dir, "one", 2);
    let (other, late) = (
        cx.add_window(OfficeView::new),
        cx.add_window(OfficeView::new),
    );
    let (office, cx) = cx.add_window_view(OfficeView::new);
    let (other, late) = (other.root(cx).unwrap(), late.root(cx).unwrap());
    // Every teammate has a task.
    let ids = [0, 1, 2, 3, 4];
    working_on(&team[1], &ids, &[], cx);
    poll(&office, cx);
    poll(&other, cx);
    choose(&office, &team[1], cx);
    let original = Role::ALL.map(CastMember::Role);
    let before = identity(&office, &team[1], &ids, cx);
    let old = Characters::default().name(original[2]).to_owned();
    assert!(before.people.contains(&Some(old.clone())));

    // Juan, a boss in earlier versions, takes the third one's place.
    click("office-characters", cx);
    click("creator-boss-6", cx);
    click("creator-replace-2", cx);
    // The save is for the session the creator was opened on.
    choose(&office, &team[0], cx);
    click("creator-save", cx);
    choose(&office, &team[1], cx);
    let mut chosen = original;
    chosen[2] = CastMember::Boss(6);
    let mut expected = before;
    for person in expected.people.iter_mut().flatten() {
        if *person == old {
            *person = "Juan".into();
        }
    }
    // The last one first sees the sessions after the choice.
    for view in [&office, &other, &late] {
        poll(view, cx);
        view.read_with(cx, |view, _| {
            assert_eq!(lineup(view, &team[0]).teammates, original);
            assert_eq!(lineup(view, &team[1]).teammates, chosen);
            assert_eq!(view.world.characters(), &Characters::default());
        });
        assert_eq!(identity(view, &team[1], &ids, cx), expected);
    }

    // Cancelling another replacement leaves the chosen team.
    click("office-characters", cx);
    click("creator-role-2", cx);
    click("creator-replace-0", cx);
    click("creator-cancel", cx);
    // So does choosing only a boss.
    choose_boss(&office, "creator-boss-1", cx);
    for view in [&office, &other, &late] {
        poll(view, cx);
        view.read_with(cx, |view, _| {
            assert_eq!(lineup(view, &team[1]).teammates, chosen);
            assert_eq!(boss(view, &team[1]), 1);
        });
    }
}

/// The task stays in its place: the boss before takes it over.
#[gpui::test]
fn a_teammate_made_boss_swaps_with_the_boss_in_every_window(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let team = agents(cx, &dir, "one", 1);
    let other = cx.add_window(OfficeView::new);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    let other = other.root(cx).unwrap();
    let ids = [0, 1, 2, 3, 4];
    working_on(&team[0], &ids, &[], cx);
    poll(&office, cx);
    poll(&other, cx);
    let before = identity(&office, &team[0], &ids, cx);
    choose_boss(&office, "creator-role-3", cx);
    let characters = Characters::default();
    let promoted = CastMember::Role(Role::Reviewer);
    let mut expected = before;
    let old = expected.boss.replace(promoted).unwrap();
    for person in expected.people.iter_mut().flatten() {
        if person == characters.name(promoted) {
            *person = characters.name(old).to_owned();
        }
    }
    for view in [&office, &other] {
        poll(view, cx);
        assert_eq!(identity(view, &team[0], &ids, cx), expected);
        view.read_with(cx, |view, cx| {
            let shown = view.panel.read(cx).shown.as_ref().unwrap();
            assert_eq!(shown.boss.as_ref().unwrap().0, characters.name(promoted));
        });
    }
}

#[gpui::test]
fn two_open_creators_never_undo_each_others_choice(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let team = agents(cx, &dir, "one", 1);
    let other = cx.add_window(OfficeView::new);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    let mut other_cx = VisualTestContext::from_window(other.into(), cx);
    let other = other.root(cx).unwrap();
    poll(&office, cx);
    poll(&other, cx);
    let mut expected = office.read_with(cx, |office, _| lineup(office, &team[0]));
    let agree = |expected: Lineup, cx: &mut VisualTestContext| {
        for view in [&office, &other] {
            poll(view, cx);
            view.read_with(cx, |view, _| assert_eq!(lineup(view, &team[0]), expected));
        }
    };
    // Different places: both stay.
    click("office-characters", cx);
    click("office-characters", &mut other_cx);
    click("creator-boss-6", cx);
    click("creator-replace-0", cx);
    click("creator-save", cx);
    click("creator-boss-7", &mut other_cx);
    click("creator-replace-4", &mut other_cx);
    click("creator-save", &mut other_cx);
    expected.teammates[0] = CastMember::Boss(6);
    expected.teammates[4] = CastMember::Boss(7);
    agree(expected, cx);
    // The same place: the second is told, and nothing changes.
    click("office-characters", cx);
    click("office-characters", &mut other_cx);
    click("creator-boss-8", cx);
    click("creator-replace-1", cx);
    click("creator-save", cx);
    click("creator-boss-3", &mut other_cx);
    click("creator-replace-1", &mut other_cx);
    click("creator-save", &mut other_cx);
    assert!(other_cx.debug_bounds("creator-error").is_some());
    assert!(other.read_with(cx, |other, _| other.editing.is_some()));
    expected.teammates[1] = CastMember::Boss(8);
    agree(expected, cx);
}

#[gpui::test]
fn choosing_a_boss_keeps_the_characters_another_window_saved(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let team = agents(cx, &dir, "one", 1);
    let other = cx.add_window(OfficeView::new);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    click("office-characters", cx);
    let mut edited = Characters::default();
    edited.look_mut(CastMember::Role(Role::Worker)).cap = true;
    let saved = edited.clone();
    TestAppContext::update(cx, |cx| cx.global_mut::<Cast>().characters = saved);
    click("creator-boss-5", cx);
    click("creator-use-boss", cx);
    click("creator-save", cx);
    office.read_with(cx, |office, _| assert_eq!(boss(office, &team[0]), 5));
    for office in [office, other.root(cx).unwrap()] {
        office.read_with(cx, |office, _| {
            assert!(office.world.characters() == &edited);
        });
    }
}

#[gpui::test]
fn every_office_of_a_crowded_overview_can_be_scrolled_to_and_chosen(cx: &mut TestAppContext) {
    init(cx);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(1024.), px(768.)));
    let session = |i: usize| OfficeSession {
        state: gentle_core::office::world::SessionState {
            id: i.to_string(),
            started: true,
            running: false,
            needs_you: false,
            helpers: Vec::new(),
        },
        title: format!("Session {i}"),
        workspace: "Space".into(),
        target: None,
    };
    office.update(cx, |office, cx| {
        office.adopt((0..20).map(session).collect(), cx);
        cx.notify();
    });
    cx.run_until_parked();
    let mut chosen = std::collections::BTreeSet::new();
    let mut wheel = |x: f32, y: f32, cx: &mut VisualTestContext| {
        cx.simulate_event(ScrollEvent {
            position: point(px(300.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            ..Default::default()
        });
        cx.run_until_parked();
        for (x, y) in (20..1000)
            .step_by(20)
            .flat_map(|x| (80..760).step_by(20).map(move |y| (x, y)))
        {
            let at = point(px(x as f32), px(y as f32));
            let hit = office.read_with(cx, |office, _| {
                office.scene.hit(&office.world, at).map(str::to_owned)
            });
            if let Some(id) = hit.filter(|id| !chosen.contains(id)) {
                cx.simulate_click(at, Modifiers::default());
                if office.read_with(cx, |office, _| office.selected.as_ref() == Some(&id)) {
                    chosen.insert(id);
                }
            }
        }
    };
    // From one corner of the scene to the other, never past it.
    wheel(1e6, 1e6, cx);
    for _ in 0..12 {
        for _ in 0..12 {
            wheel(-300., 0., cx);
        }
        wheel(1e6, -200., cx);
    }
    assert_eq!(chosen.len(), 20, "{chosen:?}");
}

fn idle(id: &str) -> OfficeSession {
    OfficeSession {
        state: gentle_core::office::world::SessionState {
            id: id.into(),
            started: true,
            running: false,
            needs_you: false,
            helpers: Vec::new(),
        },
        title: "Session".into(),
        workspace: "Space".into(),
        target: None,
    }
}

#[gpui::test]
fn a_click_on_either_annex_chooses_its_session(cx: &mut TestAppContext) {
    init(cx);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    cx.simulate_scale_factor_change(2.);
    cx.simulate_resize(size(px(1400.), px(900.)));
    office.update(cx, |office, cx| {
        office.adopt(["a", "b"].map(idle).into(), cx);
        cx.notify();
    });
    cx.run_until_parked();
    // The middles of both annexes, from the office's back corner.
    for (x, y) in [(2, 9), (10, 5)] {
        for id in ["b", "a"] {
            let at = office.read_with(cx, |office, _| {
                let (sx, sy) = office.world.sign(id).unwrap();
                let corner = (sx + (x - y) * 16, sy + 48 + (x + y) * 8);
                office.scene.point(corner)
            });
            cx.simulate_click(at, Modifiers::default());
            assert_eq!(
                office.read_with(cx, |office, _| office.selected.clone()),
                Some(id.to_owned())
            );
        }
    }
}

/// Have the agent report the tasks `ids`, those in `queued` waiting.
fn working_on(agent: &Agent, ids: &[usize], queued: &[usize], cx: &mut VisualTestContext) {
    let tasks: Vec<_> = (ids.iter())
        .map(|id| {
            let status = if queued.contains(id) {
                "queued"
            } else {
                "running"
            };
            json!({"summary": {"id": format!("t{id}"), "agent": "gentle-ai-worker",
                "status": status, "lastStep": "Editing"}})
        })
        .collect();
    let activity = json!({"schema": gentle_core::activity::SCHEMA,
        "summary": {"running": tasks.len()}, "tasks": tasks});
    let method = UiMethod::SetWidget {
        key: "gentle-agents".into(),
        lines: Some(vec![activity.to_string()]),
        placement: None,
    };
    agent.receive(ask("widget", method), cx);
}

/// What an office shows of an agent's session that no animation changes: its
/// boss, its room colours, its annexes and who has each task.
#[derive(Debug, PartialEq)]
struct Identity {
    boss: Option<CastMember>,
    room: (Theme, Rgb),
    annexes: Vec<Annex>,
    people: Vec<Option<String>>,
    working: usize,
}

fn identity(
    office: &Entity<OfficeView>,
    agent: &Agent,
    ids: &[usize],
    cx: &mut VisualTestContext,
) -> Identity {
    office.read_with(cx, |office, cx| {
        let shows = |s: &&OfficeSession| s.target.as_ref().is_some_and(|t| t.agent == agent.view);
        let id = &office.sessions.iter().find(shows).unwrap().state.id;
        if office.selected.as_ref() == Some(id) {
            let shown = office.panel.read(cx).shown.as_ref().unwrap();
            assert_eq!(shown.working, office.world.working_helpers(id));
            for task in ids.iter().map(|task| format!("t{task}")) {
                let person = office.world.helper_person(id, &task);
                let person = person.map(|(name, look)| (name.to_owned(), look));
                assert_eq!(shown.people.get(&task).cloned(), person, "{task}");
            }
        }
        // Zoomed in, only this session isn't dimmed.
        let items = office.world.draw_list(Some(id)).into_iter();
        let (mut room, mut annexes) = (None, Vec::new());
        for item in items.filter(|item| !item.dimmed) {
            match item.key {
                SpriteKey::Room { theme, accent } => room = Some((theme, accent)),
                SpriteKey::Prop {
                    prop: Prop::Annex { room, .. },
                    ..
                } => annexes.push(room),
                _ => {}
            }
        }
        Identity {
            boss: office.world.lineup(id).map(|lineup| lineup.boss),
            room: room.unwrap(),
            annexes,
            people: (ids.iter())
                .map(|task| office.world.helper_person(id, &format!("t{task}")))
                .map(|person| person.map(|(name, _)| name.to_owned()))
                .collect(),
            working: office.world.working_helpers(id),
        }
    })
}

#[gpui::test]
fn every_office_view_shows_a_session_with_the_same_room_boss_and_people(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let one = agents(cx, &dir, "one", 1);
    let two = agents(cx, &dir, "two", 1);
    let hidden = cx.add_window(OfficeView::new);
    let late = cx.add_window(OfficeView::new);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    let (hidden, late) = (hidden.root(cx).unwrap(), late.root(cx).unwrap());
    let b = &two[0];
    working_on(b, &[0, 1], &[], cx);
    poll(&office, cx);
    poll(&hidden, cx);
    choose(&office, b, cx);
    let selected = |office: &Entity<OfficeView>, cx: &mut VisualTestContext| {
        office.read_with(cx, |office, _| office.selected.clone())
    };
    assert_ne!(selected(&office, cx), selected(&hidden, cx));
    let first = identity(&office, b, &[0, 1], cx);

    // The session before it closes and the task before its own ends.
    TestAppContext::update(cx, |cx| {
        (one[0].window).update(cx, |_, window, _| window.remove_window())
    })
    .unwrap();
    cx.run_until_parked();
    working_on(b, &[1], &[], cx);
    poll(&office, cx);
    let now = identity(&office, b, &[1], cx);
    assert_eq!((first.working, now.working), (2, 1));
    assert_eq!(now.people[0], first.people[1]);
    assert_eq!(
        (now.boss, now.room, &now.annexes),
        (first.boss, first.room, &first.annexes)
    );
    poll(&late, cx);
    assert_eq!(identity(&late, b, &[1], cx), now);

    // Tasks come, wait, are reordered and end while one view is hidden.
    let mut people = std::collections::HashMap::from([(1, now.people[0].clone())]);
    for (ids, queued) in [
        (&[1, 2, 3, 4, 5, 6, 7, 8][..], &[2, 6][..]),
        (&[8, 7, 6, 5, 4, 3, 2, 1], &[2, 6]),
        (&[8, 6, 4, 2, 1], &[6]),
        (&[1, 9, 2, 4, 6, 8, 10], &[]),
    ] {
        working_on(b, ids, queued, cx);
        // Whichever looks first.
        let views = if ids.len() % 2 == 0 {
            [&office, &late]
        } else {
            [&late, &office]
        };
        for view in views {
            poll(view, cx);
        }
        let now = identity(&office, b, ids, cx);
        assert_eq!(identity(&late, b, ids, cx), now, "{ids:?}");
        assert_eq!(now.annexes, first.annexes);
        people.retain(|id, _| ids.contains(id));
        for (id, person) in ids.iter().zip(now.people) {
            let had = people.insert(*id, person.clone()).flatten();
            assert!(had.is_none() || had == person, "{id}: {had:?} {person:?}");
        }
        let names: Vec<_> = people.values().flatten().collect();
        let different: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(
            (names.len(), different.len()),
            (ids.len().min(7), ids.len().min(7))
        );
    }
    let ids = [1, 9, 2, 4, 6, 8, 10];
    poll(&hidden, cx);
    let now = identity(&office, b, &ids, cx);
    assert_eq!(identity(&hidden, b, &ids, cx), now);
    // A task that only one view saw leave the queue has the same person in all.
    working_on(b, &[1, 11, 12, 13], &[11, 12, 13], cx);
    poll(&office, cx);
    working_on(b, &[1, 11, 12, 13], &[11, 12], cx);
    poll(&late, cx);
    working_on(b, &[1, 11, 12, 13], &[11, 12, 13], cx);
    let ids = [1, 11, 12, 13];
    poll(&office, cx);
    let now = identity(&office, b, &ids, cx);
    assert!(now.people.iter().all(Option::is_some));
    poll(&late, cx);
    assert_eq!(identity(&late, b, &ids, cx), now);

    // A chosen boss reaches them all, and one more session disagrees nowhere.
    choose_boss(&office, "creator-boss-5", cx);
    poll(&office, cx);
    for view in [&late, &hidden, &office] {
        poll(view, cx);
        let shown = identity(view, b, &ids, cx);
        assert_eq!(
            (shown.boss, &shown.people),
            (Some(CastMember::Boss(5)), &now.people)
        );
    }
    assert!(!poll(&office, cx), "nothing else to draw");
}

#[gpui::test]
fn the_panel_gives_each_task_to_the_same_person_as_the_office(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 1);
    let agent = &agents[0];
    let (office, cx) = cx.add_window_view(OfficeView::new);
    let report = |ids: std::ops::Range<usize>, cx: &mut VisualTestContext| {
        let ids: Vec<_> = ids.collect();
        working_on(agent, &ids, &[], cx);
        poll(&office, cx);
    };
    let staff = |cx: &mut VisualTestContext| {
        office.read_with(cx, |office, cx| {
            let id = &office.sessions[0].state.id;
            let shown = office.panel.read(cx).shown.as_ref().unwrap();
            let team = &shown.detail.as_ref().unwrap().team;
            assert!(team.iter().all(|member| member.agent == "gentle-ai-worker"));
            let people: Vec<_> = (team.iter())
                .map(|member| shown.people.get(&member.id).cloned())
                .collect();
            for (member, person) in team.iter().zip(&people) {
                let here = office.world.helper_person(id, &member.id);
                assert_eq!(here.map(|(name, look)| (name.to_owned(), look)), *person);
            }
            (shown.working, people)
        })
    };
    report(0..0, cx);
    assert_eq!(staff(cx), (0, Vec::new()));
    report(0..3, cx);
    let (working, three) = staff(cx);
    assert_eq!(working, 3);
    let names = |people: &[Option<(String, gentle_core::office::Look)>]| {
        let names = people.iter().flatten().map(|(name, _)| name.clone());
        names.collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(names(&three).len(), 3);
    for member in ["office-member-t0", "office-member-t2"] {
        assert!(cx.debug_bounds(member).is_some());
    }
    // Two visitors wait, and the eighth task has nobody yet.
    report(0..8, cx);
    let (working, all) = staff(cx);
    assert_eq!((working, names(&all).len()), (5, 7));
    assert_eq!(all[..3], three);
    assert_eq!(all[7], None);
    report(1..2, cx);
    assert_eq!(staff(cx), (1, three[1..2].to_vec()));
}
