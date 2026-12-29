//! Interaction tests: a real [`SessionView`] (no backend started) in a
//! headless window, its Desktop channel fed the records Gentle Shell would
//! send, driven by simulated clicks.

// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use std::cell::RefCell;
use std::rc::Rc;

use gentle_core::commands::Screen;
use gpui_kit::component::input::Position;
use gpui_kit::{
    AppContext as _, Context, Entity, FileDropEvent, InteractiveElement as _, IntoElement,
    Modifiers, MouseButton, ParentElement as _, Render, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestAppContext, VisualTestContext, Window,
    component::{WindowExt as _, h_flex, v_flex},
    div, point, px,
};
use pi_rpc::desktop_rpc::{PROMPT_COMMAND, SCHEMA, WIDGET_KEY};
use pi_rpc::{UiMethod, UiRequest};
use serde_json::{Value, json};

use super::attachments::{AttachedFile, Attachment, Loaded};
use super::{AgentsTab, SessionView};
use crate::features::files::FileDrag;
use crate::shared::banner::{BannerConfig, intro::Intro};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10];

fn widget(record: Value) -> UiRequest {
    UiRequest {
        id: "ui-1".into(),
        timeout: None,
        method: UiMethod::SetWidget {
            key: WIDGET_KEY.into(),
            lines: Some(vec![record.to_string()]),
            placement: None,
        },
    }
}

fn response(request_id: &str, data: Value) -> UiRequest {
    widget(json!({
        "schema": SCHEMA, "kind": "response", "requestId": request_id, "ok": true, "data": data,
    }))
}

/// A tab in a headless window that never starts a backend (drawing a tab
/// starts one otherwise).
fn tab(cx: &mut TestAppContext) -> (Entity<SessionView>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let cwd = std::env::temp_dir();
    cx.add_window_view(|window, cx| {
        let mut view = SessionView::new(cwd, None, window, cx, false);
        view.backend.started = true;
        view.usage.context_test_ready = true;
        view.usage.context_stats_received = true;
        view
    })
}

#[gpui::test]
fn branch_chat_label_follows_the_cached_snapshot(cx: &mut TestAppContext) {
    use gentle_core::git::status::GitSnapshot;

    let (view, cx) = tab(cx);
    assert!(!drawn(cx, "agent-chat-branch"));
    view.update(cx, |view, cx| {
        view.git.snapshot = Some(GitSnapshot {
            branch: Some(format!("feature/{}", "long-branch-".repeat(60))),
            ..Default::default()
        });
        cx.notify();
    });
    assert!(drawn(cx, "agent-chat-branch"));
    view.update(cx, |view, cx| {
        view.git.snapshot = Some(GitSnapshot::default());
        cx.notify();
    });
    assert!(!drawn(cx, "agent-chat-branch"));
}

#[gpui::test]
fn the_phone_sees_the_composer_bar(cx: &mut TestAppContext) {
    use super::state::ModelInfo;

    let model = |provider: &str, id: &str, reasoning| ModelInfo {
        provider: provider.into(),
        id: id.into(),
        name: id.to_uppercase(),
        context_window: 400_000,
        reasoning,
        images: true,
    };
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_test_ready = false;
        view.usage.context_stats_received = false;
        // No model and no context ring yet.
        assert_eq!(
            serde_json::to_value(view.remote_composer(cx)).unwrap(),
            json!({"models": [], "model": null, "compacting": false})
        );
        view.usage.context_test_ready = true;
        view.usage.context_stats_received = true;
        view.models.available = vec![
            model("openai", "gpt-5", true),
            model("anthropic", "claude", false),
        ];
        view.models.current = Some(model("openai", "gpt-5", true));
        view.models.thinking_levels = ["off", "minimal", "low", "medium", "high", "xhigh"]
            .map(String::from)
            .to_vec();
        view.models.thinking = "xhigh".into();
        view.usage.context_tokens = Some(102_400);
        view.usage.context_percent = Some(25.6);
        view.usage.context_estimated = true;
        view.usage.compacting = true;
        assert_eq!(
            serde_json::to_value(view.remote_composer(cx)).unwrap(),
            json!({
                // The picker's order: the current model first.
                "models": [
                    {"id": "gpt-5", "name": "GPT-5", "provider": "openai"},
                    {"id": "claude", "name": "CLAUDE", "provider": "anthropic"},
                ],
                "model": {"id": "gpt-5", "name": "GPT-5", "provider": "openai"},
                "thinkingLevels": ["off", "minimal", "low", "medium", "high", "xhigh"],
                "thinkingLevel": "xhigh",
                // The window falls back to the model's, like the ring's.
                "context": {"tokens": 102400, "window": 400000, "percent": 26, "estimated": true},
                "compacting": true,
            })
        );
        // A model that doesn't think has no effort control.
        view.models.current = Some(model("anthropic", "claude", false));
        view.usage.context_window = Some(200_000);
        view.usage.context_tokens = None;
        view.usage.context_estimated = false;
        let composer = serde_json::to_value(view.remote_composer(cx)).unwrap();
        assert_eq!(composer.get("thinkingLevels"), None);
        assert_eq!(composer.get("thinkingLevel"), None);
        assert_eq!(
            composer["context"],
            json!({"window": 200000, "percent": 26})
        );
    });
}

#[gpui::test]
fn the_phone_sees_the_cached_branch_and_changes(cx: &mut TestAppContext) {
    use gentle_core::git::status::{FileChange, GitSnapshot};

    let (view, cx) = tab(cx);
    view.update(cx, |view, _| {
        assert_eq!(
            serde_json::to_value(view.remote_git()).unwrap(),
            serde_json::json!({"branch": null, "changes": []})
        );
        view.git.snapshot = Some(GitSnapshot {
            branch: Some("main".into()),
            files: vec![FileChange {
                path: "src/a.rs".into(),
                status: 'M',
                added: Some(3),
                removed: Some(1),
            }],
        });
        assert_eq!(
            serde_json::to_value(view.remote_git()).unwrap(),
            serde_json::json!({"branch": "main", "changes": [
                {"path": "src/a.rs", "status": "modified", "added": 3, "removed": 1}
            ]})
        );
    });
}

#[gpui::test]
fn worktree_chat_label_is_drawn_with_or_without_a_branch(cx: &mut TestAppContext) {
    use gentle_core::git::status::GitSnapshot;

    let (view, cx) = tab(cx);
    for (branch, worktree) in [
        (Some("topic"), Some("linked")),
        (None, Some("linked")),
        (None, None),
    ] {
        view.update(cx, |view, cx| {
            view.git.snapshot = Some(GitSnapshot {
                branch: branch.map(|name| name.repeat(120)),
                ..Default::default()
            });
            view.git.worktree = worktree.map(|name| name.repeat(120));
            cx.notify();
        });
        assert_eq!(drawn(cx, "agent-chat-worktree"), worktree.is_some());
        assert_eq!(drawn(cx, "agent-chat-branch"), branch.is_some());
        assert_eq!(
            drawn(cx, "agent-chat-git-labels"),
            branch.is_some() || worktree.is_some()
        );
        if branch.is_some() && worktree.is_some() {
            let row = bounds(cx, "agent-chat-git-labels");
            let branch = bounds(cx, "agent-chat-branch");
            let worktree = bounds(cx, "agent-chat-worktree");
            assert!(row.left() < branch.left());
            assert!(branch.right() < worktree.left());
            assert!(worktree.right() < row.right());
        }
    }
}

/// The same tab in a window with the app's root, so a warning it raises is
/// shown (and can be counted): [`warnings`].
fn rooted_tab(cx: &mut TestAppContext) -> (Entity<SessionView>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let cwd = std::env::temp_dir();
    let mut built = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let tab = cx.new(|cx| {
            let mut view = SessionView::new(cwd, None, window, cx, false);
            view.backend.started = true;
            view
        });
        built = Some(tab.clone());
        gpui_kit::base::Root::new(tab, window, cx)
    });
    (built.expect("the tab was built"), cx)
}

/// The warnings the window is showing: what a refusal raises.
fn warnings(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.notifications(cx).len())
}

/// What the composer holds.
fn composer_text(view: &Entity<SessionView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| view.composer.read(cx).value().to_string())
}

/// Put `text` in the composer, as typing it would.
fn type_text(view: &Entity<SessionView>, cx: &mut VisualTestContext, text: &str) {
    view.update_in(cx, |view, window, cx| {
        view.composer
            .update(cx, |state, cx| state.set_value(text, window, cx));
    });
    cx.run_until_parked();
}

/// Press Enter: the send path the composer's key and its button share.
fn press_enter(view: &Entity<SessionView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, cx| view.submit(window, cx));
}

/// A tab whose channel is probed with `methods`, and whose job and helper
/// lists hold one running job (`job-1`) and one helper (`agent-1`) the
/// `gentle-agents` widget has no thread for.
fn open<'a>(
    methods: &[&str],
    cx: &'a mut TestAppContext,
) -> (Entity<SessionView>, &'a mut VisualTestContext) {
    open_with_jobs(
        methods,
        json!([{"id": "job-1", "label": "npm test", "status": "running", "startedAt": 1}]),
        cx,
    )
}

fn open_with_jobs<'a>(
    methods: &[&str],
    jobs: Value,
    cx: &'a mut TestAppContext,
) -> (Entity<SessionView>, &'a mut VisualTestContext) {
    let (view, cx) = tab(cx);
    let mut all = vec![
        "capabilities",
        "get_snapshot",
        "list_jobs",
        "list_subagents",
    ];
    all.extend_from_slice(methods);
    view.update(cx, |view, _| {
        let desktop = &mut view.desktop;
        let probe = desktop.ready(true).sends.remove(0);
        let snapshot = desktop
            .ui(&response(
                probe.request.request_id(),
                json!({
                    "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                    "methods": all, "events": ["jobs_update", "agents_update"],
                }),
            ))
            .sends
            .remove(0);
        desktop.ui(&response(
            snapshot.request.request_id(),
            json!({"schema": SCHEMA, "sequence": 1, "state": {}}),
        ));
        let agents = desktop.supervision_seed().sends.remove(0);
        desktop.supervision_apply(&response(
            agents.request.request_id(),
            json!({"agents": [{
                "id": "agent-1", "agent": "worker", "status": "running",
                "model": "anthropic/claude-sonnet-4", "lastStep": "writing",
                "usage": {"total": 100, "cost": 0.01},
            }]}),
        ));
        let request = desktop.supervision_seed().sends.remove(0);
        desktop.supervision_apply(&response(
            request.request.request_id(),
            json!({"jobs": jobs}),
        ));
        assert!(desktop.jobs_ready() && desktop.subagents_ready());
    });
    (view, cx)
}

fn expect_profile_read_dropped(
    cx: &mut TestAppContext,
    end: impl FnOnce(&mut SessionView, &mut Window, &mut Context<SessionView>),
    stays_open: bool,
) {
    use crate::features::profiles::{ConfigFailure, ConfigOutcome};
    use pi_rpc::desktop_rpc::ConfigStore;

    let (view, cx) = tab(cx);
    view.update_in(cx, |view, window, cx| {
        let probe = view.desktop.ready(true).sends.remove(0);
        // Negotiate config support but leave the initial snapshot outstanding:
        // both reads queue without needing an actual process to keep them pending.
        view.desktop.ui(&response(
            probe.request.request_id(),
            json!({
                "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                "methods": ["capabilities", "get_snapshot", "get_config", "set_config"],
                "events": [],
            }),
        ));
        view.open_profile_picker(window, cx);
        assert_eq!(
            view.profile_picker_state_for_test(),
            (true, true, true, None)
        );
        let screen_ticket = view.config_get(ConfigStore::Profiles, cx).unwrap();

        end(view, window, cx);

        assert_eq!(
            view.take_config_outcomes(),
            [(screen_ticket, ConfigOutcome::Failed(ConfigFailure::Dropped))],
            "only the Profiles screen's own ticket belongs to it",
        );
        assert_eq!(
            view.profile_picker_state_for_test(),
            (
                stays_open,
                false,
                false,
                Some(ConfigFailure::Dropped.localized().as_str())
            ),
        );
    });
}

#[gpui::test]
fn backend_exit_drops_only_the_profile_pickers_own_read(cx: &mut TestAppContext) {
    expect_profile_read_dropped(
        cx,
        |view, window, cx| {
            view.handle_batch(vec![pi_rpc::Incoming::Exited(None)], window, cx);
        },
        true,
    );
}

#[gpui::test]
fn conversation_replacement_keeps_the_profile_pickers_ticket_until_it_is_dropped(
    cx: &mut TestAppContext,
) {
    expect_profile_read_dropped(
        cx,
        |view, _, cx| {
            view.reset_conversation();
            view.reset_desktop_channel(cx);
        },
        false,
    );
}

#[gpui::test]
fn profile_picker_releases_keys_and_closes_when_focus_moves_to_the_composer(
    cx: &mut TestAppContext,
) {
    let (view, cx) = tab(cx);
    // GPUI only delivers focus-path changes for active windows.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    view.update_in(cx, |view, window, cx| view.open_profile_picker(window, cx));
    cx.run_until_parked();

    let down = gpui_kit::Keystroke::parse("down").unwrap();
    let handled_after_focus_left = view.update_in(cx, |view, window, cx| {
        assert!(view.profile_picker_key(&down, window, cx));
        view.focus_composer(window, cx);
        view.profile_picker_key(&down, window, cx)
    });
    cx.run_until_parked();

    let open = view.read_with(cx, |view, _| view.profile_picker_state_for_test().0);
    assert_eq!(
        (handled_after_focus_left, open),
        (false, false),
        "the picker must give up keys immediately and dismiss on focus loss",
    );
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(selector).is_some()
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("nothing drawn as {selector}"))
        .center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// Answer the output read the slice owes now, as Gentle Shell would.
fn answer(view: &Entity<SessionView>, cx: &mut VisualTestContext, data: Value) {
    view.update(cx, |view, cx| {
        let sends = view.desktop.output_pump().sends;
        let id = sends[0].request.request_id().to_string();
        view.desktop.output_apply(&response(&id, data));
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_job_row_folds_its_output_open_and_shut(cx: &mut TestAppContext) {
    let (view, cx) = open(&["get_job_output"], cx);
    view.update(cx, |view, cx| view.open_agents_panel(AgentsTab::Jobs, cx));
    assert!(drawn(cx, "job-row-job-1"));
    assert!(!drawn(cx, "job-output"));

    click(cx, "job-row-job-1");
    // The tab has no backend, so the first read was dropped; the well shows
    // that it is reading, and the next owed read gets its answer.
    assert!(drawn(cx, "job-output"));
    view.update(cx, |view, _| {
        assert!(view.desktop.output_mut().tick_job());
    });
    answer(
        &view,
        cx,
        json!({
            "job": {"id": "job-1", "label": "npm test", "status": "running", "startedAt": 1},
            "output": "✓ lint\nrunning tests",
            "truncated": true,
        }),
    );
    view.read_with(cx, |view, _| {
        let job = view.desktop.output().job().unwrap();
        assert_eq!(job.output.as_ref().unwrap().output, "✓ lint\nrunning tests");
    });
    assert!(drawn(cx, "job-output"));

    // Clicking it again folds it and stops reading.
    click(cx, "job-row-job-1");
    assert!(!drawn(cx, "job-output"));
    view.read_with(cx, |view, _| assert!(view.desktop.output().job().is_none()));
}

#[gpui::test]
fn without_get_job_output_a_job_row_stays_as_it_was(cx: &mut TestAppContext) {
    let (view, cx) = open(&[], cx);
    view.update(cx, |view, cx| view.open_agents_panel(AgentsTab::Jobs, cx));
    click(cx, "job-row-job-1");
    assert!(!drawn(cx, "job-output"));
    view.read_with(cx, |view, _| assert!(view.desktop.output().job().is_none()));
}

#[gpui::test]
fn the_activity_tab_reads_a_thread_the_widget_did_not_publish(cx: &mut TestAppContext) {
    let (view, cx) = open(&["get_subagent_thread"], cx);
    view.update(cx, |view, cx| {
        view.open_agents_panel(AgentsTab::Activity, cx);
    });
    cx.run_until_parked();
    view.update(cx, |view, _| {
        let thread = view.desktop.output().thread().expect("watched on open");
        assert_eq!(thread.id, "agent-1");
        // No backend here: the dropped first read is asked again, as an
        // `agents_update` would.
        view.desktop.output_mut().refresh_thread();
    });
    assert!(!drawn(cx, "agent-thread"));
    answer(
        &view,
        cx,
        json!({
            "id": "agent-1", "version": 3, "dropped": 0, "truncated": false,
            "items": [{"kind": "text", "text": "Mapping the repository layout."}],
        }),
    );
    assert!(drawn(cx, "agent-thread"));

    // Leaving the tab stops reading it.
    view.update(cx, |view, cx| view.close_agents(cx));
    view.read_with(cx, |view, _| {
        assert!(view.desktop.output().thread().is_none())
    });
}

#[gpui::test]
fn remote_subagent_activity_answers_only_for_this_sessions_listed_helpers(cx: &mut TestAppContext) {
    use crate::features::remote::InventoryReply;
    use gentle_core::remote::protocol::ErrorCode;

    let (view, cx) = open(&["get_subagent_thread"], cx);
    let ask = |id: &str, view: &Entity<SessionView>, cx: &mut VisualTestContext| {
        let (reply, replies) = std::sync::mpsc::channel();
        view.update(cx, |view, cx| {
            view.remote_subagent_activity(id.into(), reply, cx)
        });
        match replies.try_recv() {
            Ok(InventoryReply::Error(code, message)) => Some((code, message)),
            _ => None,
        }
    };
    assert_eq!(
        ask("task-elsewhere", &view, cx),
        Some((ErrorCode::NotFound, "No subagent task-elsewhere".into()))
    );
    // Listed, but this tab has no live backend: fail closed, read nothing.
    assert_eq!(
        ask("agent-1", &view, cx),
        Some((ErrorCode::NotReady, "Subagent activity is not ready".into()))
    );
    view.update(cx, |view, _| {
        assert!(view.desktop.session().pending().is_none());
        assert!(view.desktop.output().thread().is_none());
    });
}

/// The agent's own `subagent_run` / `subagent_continue` call through the
/// transcript's real event path, as the installed gentle-agents extension
/// ends it: `result.details.gentleAgents` names the task the call started,
/// and its `label` is the prompt's first sentence when the call gave none.
fn helper_call(view: &mut SessionView, name: &str, args: Value, task_id: &str) {
    let call = format!("call-{name}-{task_id}");
    view.transcript.apply(&json!({
        "type": "tool_execution_start", "toolCallId": call, "toolName": name, "args": args,
    }));
    view.transcript.apply(&json!({
        "type": "tool_execution_end", "toolCallId": call, "toolName": name, "isError": false,
        "result": {
            "content": [{"type": "text", "text": format!("Started as task {task_id}")}],
            "details": {"gentleAgents": {"taskId": task_id, "agent": "worker",
                "status": "running", "label": "PRIVATE-SENTINEL-prompt first sentence"}},
        },
    }));
}

fn remote_subagents(view: &Entity<SessionView>, cx: &mut VisualTestContext) -> Value {
    view.read_with(cx, |view, _| {
        serde_json::to_value(view.remote_activity()).unwrap()["subagents"].clone()
    })
}

#[gpui::test]
fn remote_activity_never_sends_a_widget_title_alone(cx: &mut TestAppContext) {
    // The widget's label is Gentle Shell's: the prompt's first sentence (cut
    // or not) when the agent gave none, so it is never sent by itself.
    let (view, cx) = tab(cx);
    view.update(cx, |view, _| {
        view.activity.agents = gentle_core::activity::parse(&[json!({
            "schema": gentle_core::activity::SCHEMA,
            "summary": {"running": 3},
            "tasks": [
                {"summary": {"id": "task-a", "agent": "explore", "status": "running",
                    "label": "PRIVATE-SENTINEL-prompt first sentence",
                    "prompt": "PRIVATE-SENTINEL-prompt first sentence. More."}},
                {"summary": {"id": "task-b", "agent": "worker", "status": "running",
                    "label": "PRIVATE-SENTINEL-prompt cut…", "prompt": "PRIVATE-SENTINEL-prompt cut off here"}},
                {"summary": {"id": "task-c", "agent": "worker", "status": "running",
                    "prompt": "PRIVATE-SENTINEL-prompt"}},
            ],
        })
        .to_string()]);
    });
    let rows = remote_subagents(&view, cx);
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert_eq!(rows[0]["name"], "explore");
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .all(|row| row.get("label").is_none())
    );
    assert!(!rows.to_string().contains("PRIVATE-SENTINEL"));
}

#[gpui::test]
fn remote_activity_sends_the_label_the_agents_own_call_bound_to_the_helper(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(&[], cx);
    assert_eq!(remote_subagents(&view, cx)[0].get("label"), None);
    view.update(cx, |view, _| {
        view.activity.agents = gentle_core::activity::parse(&[json!({
            "schema": gentle_core::activity::SCHEMA,
            "summary": {"running": 1},
            "tasks": [{"summary": {"id": "agent-1", "agent": "worker", "status": "running",
                "label": "PRIVATE-SENTINEL-prompt first sentence"}}],
        })
        .to_string()]);
        // Bound to another helper, or without an explicit label: nothing.
        helper_call(
            view,
            "subagent_run",
            json!({"agent": "worker", "task": "PRIVATE-SENTINEL-prompt", "label": "Other work"}),
            "agent-2",
        );
        helper_call(
            view,
            "subagent_run",
            json!({"agent": "worker", "task": "PRIVATE-SENTINEL-prompt"}),
            "agent-1",
        );
    });
    assert_eq!(remote_subagents(&view, cx)[0].get("label"), None);

    // A blank explicit label says nothing either.
    view.update(cx, |view, _| {
        view.transcript.items.clear();
        helper_call(
            view,
            "subagent_run",
            json!({"agent": "worker", "task": "PRIVATE-SENTINEL-prompt", "label": "   "}),
            "agent-1",
        );
    });
    assert_eq!(remote_subagents(&view, cx)[0].get("label"), None);

    // A continuation of agent-1 that started agent-1-next: its label names
    // the new task, never agent-1.
    view.update(cx, |view, _| {
        view.transcript.items.clear();
        helper_call(
            view,
            "subagent_continue",
            json!({"task_id": "agent-1", "prompt": "PRIVATE-SENTINEL-prompt", "label": "Not mine"}),
            "agent-1-next",
        );
    });
    assert_eq!(remote_subagents(&view, cx)[0].get("label"), None);

    view.update(cx, |view, _| {
        helper_call(
            view,
            "subagent_run",
            json!({"agent": "worker", "task": "PRIVATE-SENTINEL-prompt", "label": " Write the parser "}),
            "agent-1",
        );
    });
    let rows = remote_subagents(&view, cx);
    assert_eq!(rows[0]["label"], "Write the parser");
    assert_eq!(rows[0]["name"], "worker");
    assert!(!rows.to_string().contains("PRIVATE-SENTINEL"));
}

#[gpui::test]
fn a_helper_in_the_agents_chip_opens_its_activity(cx: &mut TestAppContext) {
    let (view, cx) = open(&[], cx);
    view.update(cx, |_, cx| cx.notify());
    click(cx, "helpers-chip");
    click(cx, "helper-row-agent-1");
    view.read_with(cx, |view, _| {
        assert!(view.agents_panel.open);
        assert!(view.agents_panel.tab == AgentsTab::Activity);
        assert_eq!(view.agents_panel.selected.as_deref(), Some("agent-1"));
    });
    // The card closes behind the window it opened.
    assert!(!drawn(cx, "helper-row-agent-1"));
}

#[gpui::test]
fn the_agents_chip_selects_the_clicked_legacy_task(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let activity = gentle_core::activity::parse(&[json!({
        "schema": gentle_core::activity::SCHEMA,
        "summary": {"running": 2},
        "tasks": [
            {"summary": {"id": "task-a", "agent": "worker", "status": "running"}},
            {"summary": {"id": "task-b", "agent": "worker", "status": "running"}},
        ]
    })
    .to_string()])
    .expect("valid legacy activity");
    view.update(cx, |view, cx| {
        assert!(!view.desktop.subagents_ready());
        view.activity.agents = Some(activity);
        cx.notify();
    });
    click(cx, "helpers-chip");
    click(cx, "helper-row-task-b");
    view.read_with(cx, |view, _| {
        assert!(view.agents_panel.open);
        assert!(view.agents_panel.tab == AgentsTab::Activity);
        assert_eq!(view.agents_panel.selected.as_deref(), Some("task-b"));
    });
    assert!(!drawn(cx, "helper-row-task-b"));
}

#[gpui::test]
fn without_get_subagent_thread_the_activity_tab_keeps_its_empty_state(cx: &mut TestAppContext) {
    let (view, cx) = open(&[], cx);
    view.update(cx, |view, cx| {
        view.open_agents_panel(AgentsTab::Activity, cx)
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(view.desktop.output().thread().is_none())
    });
    assert!(!drawn(cx, "agent-thread"));
}

/// The session feed's sections drive the todo island and the command menu;
/// a feed-listed Pi built-in that only works in the terminal is never sent.
#[gpui::test]
fn the_session_feed_drives_the_todo_list_and_the_command_menu(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        let probe = view.desktop.ready(true).sends.remove(0);
        let snapshot = view
            .desktop
            .ui(&response(
                probe.request.request_id(),
                json!({
                    "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                    "methods": ["capabilities", "get_snapshot"], "events": ["session_snapshot"],
                }),
            ))
            .sends
            .remove(0);
        view.desktop.ui(&response(
            snapshot.request.request_id(),
            json!({"schema": SCHEMA, "sequence": 1, "state": {"session": {
                "context": {"percent": 61.0, "tokens": 122000, "window": 200000},
                "todo": {
                    "items": [{"id": 1, "title": "Wire the feed", "state": "in_progress", "note": null}],
                    "progress": {"done": 0, "total": 1, "open": 1}, "current": "Wire the feed", "truncated": false,
                },
                "activity": {"state": "idle", "streaming": false, "phase": null, "phaseLabel": null,
                             "blockedLabel": null, "agents": 0, "jobs": 0, "label": "Idle"},
                "pendingQuestion": null,
                "commands": {"items": [
                    {"name": "compact", "description": "Pi compact", "args": null, "terminal": true, "source": "builtin"},
                    {"name": "model", "description": "Select model", "args": null, "terminal": true, "source": "builtin"},
                ], "truncated": false},
            }}}),
        ));
        view.sync_sections(cx);
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        let titles: Vec<&str> = view.todo.tasks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["Wire the feed"]);
        assert_eq!(view.usage.context_percent, Some(61.0));

        let commands = view.commands();
        let compact = commands.iter().find(|c| c.name == "compact").unwrap();
        assert!(!compact.terminal, "the app's own /compact wins");
        let model = commands.iter().find(|c| c.name == "model").unwrap();
        assert!(model.terminal);

        let before = view.transcript.items.len();
        view.run_prompt("/model".into(), cx);
        assert_eq!(view.transcript.items.len(), before + 1);
        assert!(matches!(
            view.transcript.items.last(),
            Some(gentle_core::transcript::Item::Notice { text, .. })
                if text == "/model only works in Gentle Shell's terminal."
        ));
    });
}

/// A tab under the window's text-selection layer, as the app's Root draws it.
struct Selectable(Entity<SessionView>);

impl gpui_kit::Render for Selectable {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement as _, Styled as _};
        gpui_kit::div()
            .size_full()
            .child(gpui_kit::base::TextSelectionLayer)
            .child(self.0.clone())
    }
}

#[gpui::test]
fn unchanged_answer_reuses_segment_plan_on_redraw(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.transcript.items.push(Item::Assistant {
            blocks: vec![Block::Text("before\n\n```rust\nx\n```".into())],
            streaming: false,
            error: None,
        });
        view.sync_view(cx);
        cx.notify();
    });
    assert!(drawn(cx, "code-language"));
    let before = super::view::SEGMENT_PLANS.with(|count| count.get());
    for _ in 0..3 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(drawn(cx, "code-language"));
    }
    assert_eq!(super::view::SEGMENT_PLANS.with(|count| count.get()), before);

    let mut previous = before;
    for text in [
        "after!\n\n```rust\ny\n```",
        "after!\n\n```rust\ny\n```\n\n[ref]: /url",
        "before\n\n```rust\nx\n```",
    ] {
        view.update(cx, |view, cx| {
            let Item::Assistant { blocks, .. } = &mut view.transcript.items[0] else {
                unreachable!()
            };
            blocks[0] = Block::Text(text.into());
            view.sync_view(cx);
            cx.notify();
        });
        cx.run_until_parked();
        let after = super::view::SEGMENT_PLANS.with(|count| count.get());
        assert!(
            after > previous,
            "changed source must be replanned: {text:?}"
        );
        previous = after;
        assert_eq!(drawn(cx, "code-language"), !text.contains("[ref]:"));
    }
}

#[gpui::test]
fn segment_cache_evicts_dirty_suffix_and_clears_on_reset(cx: &mut TestAppContext) {
    use pi_rpc::Incoming;

    let (view, cx) = tab(cx);
    let first = "first\n\n```rust\na\n```";
    let last = "last\n\n```rust\nb\n```";
    view.update_in(cx, |view, window, cx| {
        let events = vec![
            json!({"type": "message_start", "message": {"role": "assistant", "content": [{"type": "text", "text": first}]}}),
            json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "stop", "content": [{"type": "text", "text": first}]}}),
            json!({"type": "tool_execution_start", "toolCallId": "tool", "toolName": "bash", "args": {}}),
            json!({"type": "message_start", "message": {"role": "assistant", "content": [{"type": "text", "text": last}]}}),
            json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "stop", "content": [{"type": "text", "text": last}]}}),
        ];
        view.handle_batch(events.into_iter().map(Incoming::Event).collect(), window, cx);
    });
    cx.run_until_parked();
    let prefix = view.read_with(cx, |view, _| {
        let plans = view.segment_plans.borrow();
        assert!(
            plans.contains_key(&(2, 0)),
            "suffix must be rendered and cached"
        );
        plans.get(&(0, 0)).expect("prefix must be cached").clone()
    });

    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![Incoming::Event(json!({
                "type": "tool_execution_update", "toolCallId": "tool",
                "partialResult": {"content": [{"type": "text", "text": "output"}]}
            }))],
            window,
            cx,
        );
        let plans = view.segment_plans.borrow();
        assert_eq!(plans.get(&(0, 0)), Some(&prefix), "clean prefix survives");
        assert!(!plans.contains_key(&(2, 0)), "dirty suffix is evicted");
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert!(view.segment_plans.borrow().contains_key(&(2, 0)));
    });

    view.update(cx, |view, cx| {
        view.transcript.load_messages(&[json!({
            "role": "assistant", "content": [{"type": "text", "text": first}]
        })]);
        view.sync_view(cx);
        assert!(
            view.segment_plans.borrow().is_empty(),
            "reset clears every entry"
        );
        cx.notify();
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        let plans = view.segment_plans.borrow();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans.get(&(0, 0)), Some(&prefix));
        assert!(!plans.contains_key(&(2, 0)));
    });
}

#[gpui::test]
fn assistant_code_header_shows_language_and_copy_icon(cx: &mut TestAppContext) {
    use gpui_kit::AppContext as _;

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (root, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript
                .items
                .push(gentle_core::transcript::Item::Assistant {
                    blocks: vec![gentle_core::transcript::Block::Text(
                        "```markdown\nhello\n```".into(),
                    )],
                    streaming: false,
                    error: None,
                });
            view.sync_view(cx);
            view
        });
        Selectable(session)
    });
    cx.run_until_parked();
    root.read_with(cx, |root, cx| {
        let state = root.0.read(cx).list.state();
        let viewport = state.viewport_bounds();
        let row = state.bounds_for_item(1);
        assert!(
            row.is_some(),
            "assistant row not laid out: viewport={viewport:?}, scroll={:?}",
            state.logical_scroll_top()
        );
        let row = row.unwrap();
        assert!(
            row.bottom() > viewport.top() && row.top() < viewport.bottom(),
            "assistant row not visible: row={row:?}, viewport={viewport:?}, scroll={:?}",
            state.logical_scroll_top()
        );
    });
    assert!(drawn(cx, "code-language"));
    assert!(drawn(cx, "copy-code"));

    for (text, has_card) in [
        ("intro\n\n```rust\nα", true),
        ("intro\n\n```rust\nα\n```\n\n[link][ref]", true),
        (
            "intro\n\n```rust\nα\n```\n\n[link][ref]\n\n[ref]: /url",
            false,
        ),
        ("replacement\n\n```text\nx\n```", true),
        ("plain replacement", false),
    ] {
        root.update(cx, |root, cx| {
            root.0.update(cx, |view, cx| {
                let gentle_core::transcript::Item::Assistant { blocks, .. } =
                    view.transcript.items.last_mut().unwrap()
                else {
                    panic!("expected assistant")
                };
                blocks[0] = gentle_core::transcript::Block::Text(text.into());
                // An answer still streaming shows nothing yet; the text
                // replaced here is a finished one.
                view.sync_view(cx);
                cx.notify();
            });
        });
        assert_eq!(drawn(cx, "code-language"), has_card, "{text:?}");
    }
}

#[gpui::test]
fn long_answer_code_card_can_expand_and_collapse(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};

    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.transcript.items.push(Item::Assistant {
            blocks: vec![Block::Text(format!(
                "```text\n{}\n```",
                (1..=13)
                    .map(|n| format!("line {n}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ))],
            streaming: false,
            error: None,
        });
        view.sync_view(cx);
        cx.notify();
    });
    assert!(drawn(cx, "copy-code"));
    assert!(drawn(cx, "answer-code-expand-0-0-0"));
    assert!(drawn(cx, "answer-code-label-Show more"));
    assert!(drawn(cx, "answer-code-count-0-0-0-12-of-13-lines"));
    click(cx, "answer-code-expand-0-0-0");
    assert!(drawn(cx, "answer-code-collapse-0-0-0"));
    assert!(drawn(cx, "answer-code-label-Show less"));
    assert!(drawn(cx, "answer-code-count-0-0-0-13-lines"));
    click(cx, "answer-code-collapse-0-0-0");
    assert!(drawn(cx, "answer-code-expand-0-0-0"));

    crate::shared::i18n::with_test_language(gentle_core::i18n::Language::Spanish, || {
        view.update(cx, |_, cx| cx.notify());
        assert!(drawn(cx, "answer-code-label-Mostrar más"));
        assert!(drawn(cx, "answer-code-count-0-0-0-12-de-13-líneas"));
        click(cx, "answer-code-expand-0-0-0");
        assert!(drawn(cx, "answer-code-label-Mostrar menos"));
        assert!(drawn(cx, "answer-code-count-0-0-0-13-líneas"));
    });
}

/// Selecting in an answer offers a Quote button where the mouse let go; it
/// quotes the selection in the composer. A plain click offers nothing.
#[gpui::test]
fn selecting_in_an_answer_offers_to_quote_it(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};
    use gpui_kit::{AppContext as _, MouseButton, point, px};

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let mut session = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript.items.push(Item::Assistant {
                blocks: vec![Block::Text("The cause is the stale cache entry.".into())],
                streaming: false,
                error: None,
            });
            view.sync_view(cx);
            view
        });
        session = Some(view.clone());
        let selectable = cx.new(|_| Selectable(view));
        gpui_kit::base::Root::new(selectable, window, cx)
    });
    let session = session.unwrap();
    cx.run_until_parked();
    let bounds = cx.debug_bounds("answer-text-0-0").unwrap();
    let (start, end) = (
        point(bounds.left() + px(2.), bounds.center().y),
        point(bounds.right() - px(2.), bounds.center().y),
    );

    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::none());
    assert!(!drawn(cx, "quote-selection"), "a click selects nothing");

    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    assert!(drawn(cx, "quote-selection"), "a selection offers a quote");

    click(cx, "quote-selection");
    assert!(!drawn(cx, "quote-selection"), "the offer is taken");
    assert_eq!(composer_text(&session, cx), "[Pasted text #1]\n");
    session.read_with(cx, |view, _| {
        assert!(view.pasted[0].quote);
        assert!(
            view.pasted[0].text.starts_with("> ") && view.pasted[0].text.contains("stale cache"),
            "{:?}",
            view.pasted[0].text
        );
    });
}

#[gpui::test]
fn folded_code_card_copies_full_code_and_selects_only_visible_lines(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};
    use gpui_kit::{AppContext as _, MouseButton, base::TextSelection, point, px};

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let lines = [
        "  alpha",
        "",
        "```",
        "  delta  ",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
    ];
    let source = format!("````text\n{}\n````", lines.join("\n"));
    let (_, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript.items.push(Item::Assistant {
                blocks: vec![Block::Text(source)],
                streaming: false,
                error: None,
            });
            view.sync_view(cx);
            view
        });
        let selectable = cx.new(|_| Selectable(session));
        gpui_kit::base::Root::new(selectable, window, cx)
    });
    cx.run_until_parked();
    assert!(drawn(cx, "answer-code-expand-0-0-0"));
    click(cx, "copy-code");
    let copied = cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap();
    // The existing code header copies the parser's full code; the parser
    // excludes the newline immediately before the closing fence.
    assert_eq!(copied, lines.join("\n"));
    let bounds = cx.debug_bounds("answer-code-body-0-0-0").unwrap();
    let end = point(bounds.left() + px(120.), bounds.bottom() - px(15.));
    let selected = (10..160)
        .find_map(|x| {
            let start = point(bounds.left() + px(x as f32), bounds.top() + px(22.));
            cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
            let selected = cx.update(|window, cx| {
                let _ = window.draw(cx);
                TextSelection::selected_text(window, cx)
            });
            selected.contains("twelve").then_some(selected)
        })
        .expect("gesture must select through the last visible line");
    assert!(!selected.contains("thirteen"), "{selected:?}");
    click(cx, "answer-code-expand-0-0-0");
    click(cx, "copy-code");
    let copied = cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap();
    assert_eq!(copied, lines.join("\n"));
    let bounds = cx.debug_bounds("answer-code-body-0-0-0").unwrap();
    let end = point(bounds.left() + px(120.), bounds.bottom() - px(15.));
    let selected = (10..160)
        .find_map(|x| {
            let start = point(bounds.left() + px(x as f32), bounds.top() + px(22.));
            cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
            let selected = cx.update(|window, cx| {
                let _ = window.draw(cx);
                TextSelection::selected_text(window, cx)
            });
            selected.contains("thirteen").then_some(selected)
        })
        .expect("expanded gesture must select the final line");
    assert!(selected.contains("twelve"), "{selected:?}");
}

#[gpui::test]
fn code_cards_fold_independently_and_remeasure_row(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};
    let (view, cx) = tab(cx);
    let code = format!(
        "```text\n{}\n```",
        (1..=16)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    view.update(cx, |view, cx| {
        view.transcript.items.push(Item::Assistant {
            blocks: vec![Block::Text(code.clone()), Block::Text(code)],
            streaming: false,
            error: None,
        });
        view.sync_view(cx);
        cx.notify();
    });
    assert!(drawn(cx, "answer-code-expand-0-0-0"));
    let before = view.read_with(cx, |view, _| {
        view.list.state().bounds_for_item(1).unwrap().size.height
    });
    click(cx, "answer-code-expand-0-0-0");
    let after = view.read_with(cx, |view, _| {
        view.list.state().bounds_for_item(1).unwrap().size.height
    });
    assert!(after > before, "row height: {before:?} -> {after:?}");
    assert!(drawn(cx, "answer-code-collapse-0-0-0"));
    assert!(drawn(cx, "answer-code-expand-0-1-0"));
    assert!(!drawn(cx, "answer-code-collapse-0-1-0"));
    assert!(drawn(cx, "answer-code-count-0-0-0-16-lines"));
    assert!(drawn(cx, "answer-code-count-0-1-0-12-of-16-lines"));
    click(cx, "answer-code-collapse-0-0-0");
    let collapsed = view.read_with(cx, |view, _| {
        view.list.state().bounds_for_item(1).unwrap().size.height
    });
    assert!(collapsed < after, "row height: {after:?} -> {collapsed:?}");
}

#[gpui::test]
fn tilde_code_card_with_backtick_in_language_keeps_code_selectable(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};
    use gpui_kit::{AppContext as _, MouseButton, base::TextSelection, point, px};
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let source = format!(
        "~~~text`literal\n{}\n~~~",
        (1..=13)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let (_, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript.items.push(Item::Assistant {
                blocks: vec![Block::Text(source)],
                streaming: false,
                error: None,
            });
            view.sync_view(cx);
            view
        });
        let selectable = cx.new(|_| Selectable(session));
        gpui_kit::base::Root::new(selectable, window, cx)
    });
    cx.run_until_parked();
    assert!(drawn(cx, "answer-code-expand-0-0-0"));
    let bounds = cx.debug_bounds("answer-code-body-0-0-0").unwrap();
    let end = point(bounds.left() + px(120.), bounds.bottom() - px(15.));
    let selected = (10..160)
        .find_map(|x| {
            let start = point(bounds.left() + px(x as f32), bounds.top() + px(22.));
            cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
            let selected = cx.update(|window, cx| {
                let _ = window.draw(cx);
                TextSelection::selected_text(window, cx)
            });
            selected.contains("line 12").then_some(selected)
        })
        .expect("folded code must render through line 12");
    assert!(!selected.contains("line 13"));
    assert!(!selected.contains("text`literal"), "{selected:?}");
}

#[gpui::test]
fn code_card_tilde_language_preview_is_literal_and_copies_full_code(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};
    use gpui_kit::base::TextSelection;

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let code = (1..=13)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let source = format!("```~literal\n{code}\n```");
    let (_, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript.items.push(Item::Assistant {
                blocks: vec![Block::Text(source)],
                streaming: false,
                error: None,
            });
            view.sync_view(cx);
            view
        });
        let selectable = cx.new(|_| Selectable(session));
        gpui_kit::base::Root::new(selectable, window, cx)
    });
    cx.run_until_parked();
    assert!(drawn(cx, "answer-code-expand-0-0-0"));
    click(cx, "copy-code");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .unwrap(),
        code
    );
    let bounds = cx.debug_bounds("answer-code-body-0-0-0").unwrap();
    let end = point(bounds.left() + px(120.), bounds.bottom() - px(15.));
    let selected = (10..160)
        .find_map(|x| {
            let start = point(bounds.left() + px(x as f32), bounds.top() + px(22.));
            cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
            let selected = cx.update(|window, cx| {
                let _ = window.draw(cx);
                TextSelection::selected_text(window, cx)
            });
            selected.contains("line 12").then_some(selected)
        })
        .expect("folded code must render through line 12");
    assert!(!selected.contains("line 13"), "{selected:?}");
    assert!(!selected.contains('~'), "{selected:?}");
}

#[gpui::test]
fn code_card_folding_follows_line_count_changes(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};
    use gpui_kit::base::TextSelection;

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let mut session = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view
        });
        session = Some(view.clone());
        let selectable = cx.new(|_| Selectable(view));
        gpui_kit::base::Root::new(selectable, window, cx)
    });
    let view = session.unwrap();
    let lines = (1..=12)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    view.update(cx, |view, cx| {
        view.transcript.items.push(Item::Assistant {
            blocks: vec![Block::Text(format!("```text\n{lines}"))],
            streaming: false,
            error: None,
        });
        view.sync_view(cx);
        cx.notify();
    });
    assert!(drawn(cx, "copy-code"));
    assert!(!drawn(cx, "answer-code-expand-0-0-0"));
    assert!(!drawn(cx, "answer-code-count-0-0-0-12-lines"));
    view.update(cx, |view, cx| {
        let Item::Assistant { blocks, .. } = view.transcript.items.last_mut().unwrap() else {
            unreachable!()
        };
        blocks[0] = Block::Text(format!("```text\n{lines}\nline 13"));
        view.sync_view(cx);
        cx.notify();
    });
    assert!(drawn(cx, "answer-code-expand-0-0-0"));
    click(cx, "answer-code-expand-0-0-0");
    view.update(cx, |view, cx| {
        let Item::Assistant { blocks, .. } = view.transcript.items.last_mut().unwrap() else {
            unreachable!()
        };
        blocks[0] = Block::Text(format!("```text\n{lines}\nline 13\nline 14"));
        view.sync_view(cx);
        cx.notify();
    });
    assert!(drawn(cx, "answer-code-collapse-0-0-0"));
    assert!(drawn(cx, "answer-code-count-0-0-0-14-lines"));
    let bounds = cx.debug_bounds("answer-code-body-0-0-0").unwrap();
    let end = point(bounds.left() + px(120.), bounds.bottom() - px(15.));
    let selected = (10..160).find_map(|x| {
        let start = point(bounds.left() + px(x as f32), bounds.top() + px(22.));
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        let selected = cx.update(|window, cx| {
            let _ = window.draw(cx);
            TextSelection::selected_text(window, cx)
        });
        selected.contains("line 14").then_some(selected)
    });
    assert!(selected.is_some(), "line 14 must be visible and selectable");
}

#[gpui::test]
fn code_card_counts_a_final_blank_thirteenth_source_line(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};

    let (view, cx) = tab(cx);
    let lines = (1..=12)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    view.update(cx, |view, cx| {
        view.transcript.items.push(Item::Assistant {
            blocks: vec![Block::Text(format!("```text\n{lines}\n\n```"))],
            streaming: false,
            error: None,
        });
        view.sync_view(cx);
        cx.notify();
    });
    assert!(drawn(cx, "answer-code-expand-0-0-0"));
    assert!(drawn(cx, "answer-code-count-0-0-0-12-of-13-lines"));
    click(cx, "answer-code-expand-0-0-0");
    assert!(drawn(cx, "answer-code-collapse-0-0-0"));
    assert!(drawn(cx, "answer-code-count-0-0-0-13-lines"));
}

#[gpui::test]
fn code_card_counts_crlf_and_trailing_blank_lines(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};

    let (view, cx) = tab(cx);
    let lines = (1..=12)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    view.update(cx, |view, cx| {
        view.transcript.items.push(Item::Assistant {
            blocks: vec![Block::Text(format!("```text\r\n{lines}\r\n\r\n```"))],
            streaming: false,
            error: None,
        });
        view.sync_view(cx);
        cx.notify();
    });
    assert!(drawn(cx, "answer-code-count-0-0-0-12-of-13-lines"));
    click(cx, "answer-code-expand-0-0-0");
    assert!(drawn(cx, "answer-code-count-0-0-0-13-lines"));
}

#[gpui::test]
fn short_code_card_never_offers_folding_for_wrapped_or_blank_lines(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};

    let (view, cx) = tab(cx);
    for code in [
        "x".repeat(4000),
        ["x", "", "x", "", "x", "", "x", "", "x", "", "x", ""].join("\n"),
    ] {
        view.update(cx, |view, cx| {
            view.transcript.items.clear();
            view.transcript.items.push(Item::Assistant {
                blocks: vec![Block::Text(format!("```text\n{code}\n```"))],
                streaming: false,
                error: None,
            });
            view.sync_view(cx);
            cx.notify();
        });
        assert!(drawn(cx, "copy-code"));
        assert!(!drawn(cx, "answer-code-expand-0-0-0"));
        assert!(!drawn(cx, "answer-code-collapse-0-0-0"));
        assert!(!drawn(cx, "answer-code-count-0-0-0-12-lines"));
        assert!(!drawn(cx, "answer-code-count-0-0-0-12-of-13-lines"));
    }
}

#[gpui::test]
fn assistant_answer_shows_whole_once_the_message_ends(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};
    use pi_rpc::Incoming;

    let (view, cx) = tab(cx);
    for (events, text, streaming, has_card) in [
        (
            vec![
                json!({"type": "message_start", "message": {"role": "assistant", "content": []}}),
                json!({"type": "message_update", "assistantMessageEvent": {"type": "text_start", "contentIndex": 0}}),
                json!({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "intro\n\n```rust\nα"}}),
            ],
            "intro\n\n```rust\nα",
            true,
            false,
        ),
        (
            vec![
                json!({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "\n```\n\n[link][ref]"}}),
            ],
            "intro\n\n```rust\nα\n```\n\n[link][ref]",
            true,
            false,
        ),
        (
            vec![
                json!({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "\n\n[ref]: /url"}}),
            ],
            "intro\n\n```rust\nα\n```\n\n[link][ref]\n\n[ref]: /url",
            true,
            false,
        ),
        (
            vec![
                json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "stop", "content": [{"type": "text", "text": "final\n\n```text\nx\n```"}]}}),
            ],
            "final\n\n```text\nx\n```",
            false,
            true,
        ),
    ] {
        view.update_in(cx, |view, window, cx| {
            view.handle_batch(
                events.into_iter().map(Incoming::Event).collect(),
                window,
                cx,
            );
        });
        view.read_with(cx, |view, _| {
            assert!(matches!(
                view.transcript.items.last(),
                Some(Item::Assistant { blocks, streaming: live, .. })
                if *live == streaming && matches!(blocks.as_slice(), [Block::Text(actual)] if actual == text)
            ));
        });
        assert_eq!(drawn(cx, "code-language"), has_card, "{text:?}");
    }
}

/// A message you sent can be selected with the mouse, like an answer, and
/// what is selected is its text.
#[gpui::test]
fn context_feed_updates_exact_usage_and_clears_it(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        let probe = view.desktop.ready(true).sends.remove(0);
        let snapshot = view
            .desktop
            .ui(&response(
                probe.request.request_id(),
                json!({
                    "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                    "methods": ["capabilities", "get_snapshot"], "events": ["session_snapshot"],
                }),
            ))
            .sends
            .remove(0);
        view.desktop.ui(&response(
            snapshot.request.request_id(),
            json!({
                "schema": SCHEMA, "sequence": 1, "state": {"session": {
                    "context": {"percent": 61.0, "tokens": 122000, "window": 200000}
                }}
            }),
        ));
        view.sync_sections(cx);
        assert_eq!(
            (
                view.usage.context_percent,
                view.usage.context_tokens,
                view.usage.context_window
            ),
            (Some(61.0), Some(122000), Some(200000))
        );

        let event = |seq, sections| {
            widget(json!({
                "schema": SCHEMA, "kind": "event", "seq": seq,
                "event": "session_snapshot", "data": {"sections": sections},
            }))
        };
        view.desktop.ui(&event(2, json!({})));
        view.sync_sections(cx);
        assert_eq!(
            (
                view.usage.context_percent,
                view.usage.context_tokens,
                view.usage.context_window
            ),
            (Some(61.0), Some(122000), Some(200000))
        );

        view.desktop.ui(&event(
            3,
            json!({"context": {"percent": 25.0, "tokens": null, "window": 100000}}),
        ));
        view.sync_sections(cx);
        assert_eq!(
            (
                view.usage.context_percent,
                view.usage.context_tokens,
                view.usage.context_window
            ),
            (Some(25.0), None, Some(100000))
        );

        view.desktop.ui(&event(4, json!({"context": null})));
        view.sync_sections(cx);
        assert_eq!(
            (
                view.usage.context_percent,
                view.usage.context_tokens,
                view.usage.context_window
            ),
            (None, None, None)
        );
    });
}

#[gpui::test]
fn context_ring_is_hidden_during_startup_even_with_context_data(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_test_ready = false;
        view.usage.context_stats_received = false;
        cx.notify();
    });
    assert!(!drawn(cx, "context-ring"));
    view.update(cx, |view, cx| {
        view.usage.context_percent = Some(61.0);
        view.usage.context_tokens = Some(122000);
        view.usage.context_stats_received = true;
        cx.notify();
    });
    assert!(!drawn(cx, "context-ring"));
    view.update(cx, |view, cx| {
        view.usage.reset_context();
        view.usage.context_test_ready = true;
        cx.notify();
    });
    assert!(!drawn(cx, "context-ring"));
    view.update(cx, |view, cx| {
        assert_eq!(view.usage.context_percent, None);
        assert_eq!(view.usage.context_tokens, None);
        // A successful empty-session stats response has no percentage.
        view.usage.context_stats_received = true;
        cx.notify();
    });
    assert!(drawn(cx, "context-ring"));
    click(cx, "context-ring");
    assert!(drawn(cx, "context-compact-control"));
}

#[gpui::test]
fn post_compaction_estimate_is_shown_approximately(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, _| {
        view.usage.context_window = Some(200000);
        view.usage.context_tokens = Some(120000);
        view.usage.context_percent = Some(60.0);
    });
    click(cx, "context-ring");
    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "compaction_end", "result": {"estimatedTokensAfter": 40000}
            }))],
            window,
            cx,
        );
    });
    assert!(drawn(cx, "context-ring-used-tokens-~40k"));
    assert!(drawn(cx, "context-ring-usage-~20%"));
    assert!(!drawn(cx, "context-ring-used-tokens-40k"));
    click(cx, "context-ring");
    let at = cx.debug_bounds("context-ring").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(!drawn(cx, "context-ring-overview-~40k (~20%)"));
}

#[gpui::test]
fn compaction_without_estimate_restores_interaction_without_inventing_usage(
    cx: &mut TestAppContext,
) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_window = Some(200000);
        cx.notify();
    });
    click(cx, "context-ring");
    assert!(drawn(cx, "context-compact-control"));
    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({"type": "compaction_start"}))],
            window,
            cx,
        );
    });
    assert!(!drawn(cx, "context-compact-control"));
    assert!(drawn(cx, "context-compaction-orbit"));
    assert!(drawn(cx, "transcript-compaction-sweep"));
    click(cx, "context-ring");
    assert!(!drawn(cx, "context-compact-control"));
    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "compaction_end", "result": {}
            }))],
            window,
            cx,
        );
    });
    assert!(!drawn(cx, "context-compaction-orbit"));
    assert!(!drawn(cx, "transcript-compaction-sweep"));
    view.read_with(cx, |view, _| {
        assert_eq!(view.usage.context_tokens, None);
        assert_eq!(view.usage.context_percent, None);
        assert_eq!(view.usage.context_window, Some(200000));
        assert!(!view.usage.context_estimated);
    });
    let at = cx.debug_bounds("context-ring").unwrap().center();
    cx.simulate_mouse_move(
        gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)),
        None,
        Modifiers::none(),
    );
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(!drawn(cx, "context-ring-overview-hint"));
    click(cx, "context-ring");
    assert!(drawn(cx, "context-compact-control"));
    assert!(drawn(cx, "context-auto-compaction"));
    assert!(!drawn(cx, "context-ring-usage-0%"));
    assert!(!drawn(cx, "context-ring-used-tokens-0"));
}

#[gpui::test]
fn post_compaction_estimate_handles_missing_failure_and_stale_stats(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update_in(cx, |view, window, cx| {
        view.usage.context_window = None;
        let old = view.usage.context_revision;
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "compaction_end", "result": {"estimatedTokensAfter": 40000}
            }))],
            window,
            cx,
        );
        assert_eq!(view.usage.context_tokens, Some(40000));
        assert_eq!(view.usage.context_percent, None);
        view.usage.context_window = Some(0);
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "compaction_end", "result": {"estimatedTokensAfter": 40000}
            }))],
            window,
            cx,
        );
        assert_eq!(view.usage.context_percent, None);
        view.apply_stats_at(old, Ok(json!({"contextUsage": {"percent": 80.0}})), cx);
        assert_eq!(view.usage.context_percent, None);
        view.apply_stats_at(
            view.usage.context_revision,
            Ok(json!({"contextUsage": {"percent": null}})),
            cx,
        );
        assert_eq!(view.usage.context_tokens, Some(40000));
        for event in [
            json!({"errorMessage": "failed", "result": {"estimatedTokensAfter": 1}}),
            json!({"aborted": true, "result": {"estimatedTokensAfter": 2}}),
            json!({"cancelled": true, "result": {"estimatedTokensAfter": 3}}),
            json!({"success": false, "result": {"estimatedTokensAfter": 4}}),
            json!({"result": {"estimatedTokensAfter": null}}),
        ] {
            let mut event = event;
            event["type"] = json!("compaction_end");
            view.handle_batch(vec![pi_rpc::Incoming::Event(event)], window, cx);
            assert_eq!(view.usage.context_tokens, Some(40000));
        }
        view.apply_stats_at(
            view.usage.context_revision,
            Ok(json!({"contextUsage": {"percent": 30.0}})),
            cx,
        );
        assert_eq!(view.usage.context_percent, Some(30.0));
        assert_eq!(view.usage.context_tokens, None);
        assert!(!view.usage.context_estimated);
    });
}

#[gpui::test]
fn post_compaction_estimate_survives_empty_context(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update_in(cx, |view, window, cx| {
        let probe = view.desktop.ready(true).sends.remove(0);
        let snapshot = view
            .desktop
            .ui(&response(
                probe.request.request_id(),
                json!({
                    "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                    "methods": ["capabilities", "get_snapshot"], "events": ["session_snapshot"]
                }),
            ))
            .sends
            .remove(0);
        view.desktop.ui(&response(
            snapshot.request.request_id(),
            json!({
                "schema": SCHEMA, "sequence": 1, "state": {"session": {
                    "context": {"percent": 60.0, "tokens": 163200, "window": 272000}
                }}
            }),
        ));
        view.sync_sections(cx);
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "compaction_end", "result": {"estimatedTokensAfter": 62800}
            }))],
            window,
            cx,
        );
        for (seq, context) in [
            (
                2,
                json!({"percent": null, "tokens": null, "window": 272000}),
            ),
            (3, json!({"window": 272000})),
        ] {
            view.handle_batch(
                vec![pi_rpc::Incoming::Ui(widget(json!({
                    "schema": SCHEMA, "kind": "event", "seq": seq,
                    "event": "session_snapshot", "data": {"sections": {"context": context}}
                })))],
                window,
                cx,
            );
        }
    });
    click(cx, "context-ring");
    assert!(drawn(cx, "context-ring-used-tokens-~62.8k"));
    assert!(drawn(cx, "context-ring-usage-~23%"));
    click(cx, "context-ring");
    let at = cx.debug_bounds("context-ring").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(!drawn(cx, "context-ring-overview-~62.8k (~23%)"));
    view.update_in(cx, |view, window, cx| {
        for (seq, context, expected_percent) in [
            (4, json!({"window": 314000}), Some(20.0)),
            (5, json!({"window": 0}), None),
            (6, json!({"window": null}), None),
        ] {
            view.handle_batch(
                vec![pi_rpc::Incoming::Ui(widget(json!({
                    "schema": SCHEMA, "kind": "event", "seq": seq,
                    "event": "session_snapshot", "data": {"sections": {"context": context}}
                })))],
                window,
                cx,
            );
            assert_eq!(view.usage.context_tokens, Some(62800));
            assert_eq!(view.usage.context_percent, expected_percent);
            assert!(view.usage.context_estimated);
        }
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(widget(json!({
                "schema": SCHEMA, "kind": "event", "seq": 7,
                "event": "session_snapshot", "data": {"sections": {"context": {
                    "tokens": 50000, "percent": 25.0, "window": 200000
                }}}
            })))],
            window,
            cx,
        );
        assert_eq!(view.usage.context_tokens, Some(50000));
        assert_eq!(view.usage.context_percent, Some(25.0));
        assert!(!view.usage.context_estimated);
    });
}

#[gpui::test]
fn post_compaction_estimate_accepts_current_stats_after_empty_feed(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update_in(cx, |view, window, cx| {
        let probe = view.desktop.ready(true).sends.remove(0);
        let snapshot = view
            .desktop
            .ui(&response(
                probe.request.request_id(),
                json!({
                    "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                    "methods": ["capabilities", "get_snapshot"], "events": ["session_snapshot"]
                }),
            ))
            .sends
            .remove(0);
        view.desktop.ui(&response(
            snapshot.request.request_id(),
            json!({
                "schema": SCHEMA, "sequence": 1, "state": {"session": {
                    "context": {"percent": 60.0, "tokens": 120000, "window": 200000}
                }}
            }),
        ));
        view.sync_sections(cx);
        let delta = |seq, sections| {
            widget(json!({
                "schema": SCHEMA, "kind": "event", "seq": seq,
                "event": "session_snapshot", "data": {"sections": sections}
            }))
        };
        for (seq, sections) in [
            (2, json!({})),
            (3, json!({"context": null})),
            (
                4,
                json!({"context": {"tokens": null, "percent": null, "window": 200000}}),
            ),
            (5, json!({"context": {"window": 272000}})),
        ] {
            let stale = view.usage.context_revision;
            view.handle_batch(
                vec![pi_rpc::Incoming::Event(json!({
                    "type": "compaction_end", "result": {"estimatedTokensAfter": 40000}
                }))],
                window,
                cx,
            );
            let current = view.usage.context_revision;
            view.handle_batch(vec![pi_rpc::Incoming::Ui(delta(seq, sections))], window, cx);
            view.apply_stats_at(stale, Ok(json!({"contextUsage": {"percent": 80.0}})), cx);
            assert!(view.usage.context_estimated);
            view.apply_stats_at(current, Ok(json!({"contextUsage": {"percent": 30.0}})), cx);
            assert_eq!(view.usage.context_percent, Some(30.0), "sequence {seq}");
            assert_eq!(view.usage.context_tokens, None);
            assert!(!view.usage.context_estimated);
        }
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "compaction_end", "result": {"estimatedTokensAfter": 40000}
            }))],
            window,
            cx,
        );
        let current = view.usage.context_revision;
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(delta(
                6,
                json!({"context": {
                    "tokens": 50000, "percent": 25.0, "window": 200000
                }}),
            ))],
            window,
            cx,
        );
        view.apply_stats_at(current, Ok(json!({"contextUsage": {"percent": 30.0}})), cx);
        assert_eq!(view.usage.context_percent, Some(25.0));
        assert_eq!(view.usage.context_tokens, Some(50000));
        assert!(!view.usage.context_estimated);
    });
}

#[gpui::test]
fn post_compaction_estimate_survives_unrelated_feed_delta(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update_in(cx, |view, window, cx| {
        let probe = view.desktop.ready(true).sends.remove(0);
        let snapshot = view
            .desktop
            .ui(&response(
                probe.request.request_id(),
                json!({
                    "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                    "methods": ["capabilities", "get_snapshot"], "events": ["session_snapshot"]
                }),
            ))
            .sends
            .remove(0);
        view.desktop.ui(&response(
            snapshot.request.request_id(),
            json!({
                "schema": SCHEMA, "sequence": 1, "state": {"session": {
                    "context": {"percent": 60.0, "tokens": 120000, "window": 200000}
                }}
            }),
        ));
        view.sync_sections(cx);
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "compaction_end", "result": {"estimatedTokensAfter": 40000}
            }))],
            window,
            cx,
        );
        let delta = |seq, sections| {
            widget(json!({
                "schema": SCHEMA, "kind": "event", "seq": seq,
                "event": "session_snapshot", "data": {"sections": sections}
            }))
        };
        view.handle_batch(vec![pi_rpc::Incoming::Ui(delta(2, json!({})))], window, cx);
        assert_eq!(view.usage.context_tokens, Some(40000));
        assert!(view.usage.context_estimated);
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(delta(
                3,
                json!({
                    "context": {"percent": 25.0, "tokens": 50000, "window": 200000}
                }),
            ))],
            window,
            cx,
        );
        assert_eq!(view.usage.context_tokens, Some(50000));
        assert_eq!(view.usage.context_percent, Some(25.0));
        assert!(!view.usage.context_estimated);
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(delta(4, json!({"context": null})))],
            window,
            cx,
        );
        assert_eq!(view.usage.context_tokens, None);
        assert_eq!(view.usage.context_percent, None);
    });
}

#[gpui::test]
fn post_compaction_estimate_rejects_pre_compaction_snapshot(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update_in(cx, |view, window, cx| {
        view.usage.context_window = Some(200000);
        let probe = view.desktop.ready(true).sends.remove(0);
        let snapshot = view
            .desktop
            .ui(&response(
                probe.request.request_id(),
                json!({
                    "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                    "methods": ["capabilities", "get_snapshot"], "events": ["session_snapshot"]
                }),
            ))
            .sends
            .remove(0);
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "compaction_end", "result": {"estimatedTokensAfter": 40000}
            }))],
            window,
            cx,
        );
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(response(
                snapshot.request.request_id(),
                json!({
                    "schema": SCHEMA, "sequence": 1, "state": {"session": {
                        "context": {"percent": 60.0, "tokens": 120000, "window": 200000}
                    }}
                }),
            ))],
            window,
            cx,
        );
        assert_eq!(view.usage.context_tokens, Some(40000));
        assert_eq!(view.usage.context_percent, Some(20.0));
        assert!(view.usage.context_estimated);
        let fresh = view.desktop.resync().remove(0);
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(response(
                fresh.request.request_id(),
                json!({
                    "schema": SCHEMA, "sequence": 2, "state": {"session": {
                        "context": {"percent": 25.0, "tokens": 50000, "window": 200000}
                    }}
                }),
            ))],
            window,
            cx,
        );
        assert_eq!(view.usage.context_tokens, Some(50000));
        assert_eq!(view.usage.context_percent, Some(25.0));
        assert!(!view.usage.context_estimated);
    });
}

#[gpui::test]
fn post_compaction_estimate_preserves_normal_stats(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.apply_stats(
            Ok(json!({"cost": 0.5, "contextUsage": {"percent": 61.0}})),
            cx,
        );
        assert_eq!(view.usage.cost, 0.5);
        assert_eq!(view.usage.context_percent, Some(61.0));
        assert!(!view.usage.context_estimated);
    });
    click(cx, "context-ring");
    assert!(drawn(cx, "context-ring-usage-61%"));
}

#[gpui::test]
fn context_ring_failed_stats_then_refresh(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.reset_context();
        cx.notify();
    });
    assert!(!drawn(cx, "context-ring"));
    view.update(cx, |view, cx| {
        view.apply_stats(Err(anyhow::anyhow!("stats failed")), cx);
        cx.notify();
    });
    assert!(drawn(cx, "context-ring"));
    click(cx, "context-ring");
    assert!(drawn(cx, "context-compact-control"));
    assert!(drawn(cx, "context-auto-compaction"));
    assert!(!drawn(cx, "context-ring-usage-0%"));
    view.update(cx, |view, cx| {
        view.apply_stats(
            Ok(json!({"cost": 0.5, "contextUsage": {"percent": 61.0}})),
            cx,
        );
        cx.notify();
    });
    assert!(drawn(cx, "context-ring-usage-61%"));
    view.update(cx, |view, _| assert_eq!(view.usage.cost, 0.5));
}

#[gpui::test]
fn context_ring_empty_stats_response(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.reset_context();
        cx.notify();
    });
    assert!(!drawn(cx, "context-ring"));
    view.update(cx, |view, cx| {
        view.apply_stats(Ok(json!({})), cx);
        cx.notify();
    });
    assert!(drawn(cx, "context-ring"));
    click(cx, "context-ring");
    assert!(drawn(cx, "context-compact-control"));
    assert!(!drawn(cx, "context-ring-usage-0%"));
}

#[gpui::test]
fn context_ring_shows_model_window_without_context_feed(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.models.current = super::state::ModelInfo::parse(&json!({
            "id": "legacy-model", "contextWindow": 200000
        }));
        view.apply_stats(Ok(json!({"contextUsage": {"percent": 25.0}})), cx);
        cx.notify();
    });
    let at = cx
        .debug_bounds("context-ring")
        .expect("ring drawn")
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(!drawn(cx, "context-ring-overview-25%"));
    assert!(!drawn(cx, "context-ring-overview-window-200k"));
    click(cx, "context-ring");
    assert!(drawn(cx, "context-ring-context-window-200k"));
    assert!(drawn(cx, "context-ring-usage-25%"));
    assert!(!drawn(cx, "context-ring-used-tokens-50k"));
}

#[gpui::test]
fn context_ring_tooltip_survives_live_usage_updates(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_percent = Some(5.0);
        view.usage.context_tokens = Some(48100);
        view.usage.context_window = Some(200000);
        cx.notify();
    });
    assert!(drawn(cx, "context-ring"));
    let at = cx.debug_bounds("context-ring").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    view.update(cx, |view, _| assert!(view.usage.context_ring_hovered));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(drawn(cx, "context-ring-tooltip"));
    assert!(!drawn(cx, "context-ring-overview-48.1k (5%)"));
    assert!(!drawn(cx, "context-ring-overview-window-200k"));
    view.update(cx, |view, cx| {
        view.usage.context_tokens = None;
        view.usage.context_percent = Some(25.0);
        cx.notify();
    });
    assert!(drawn(cx, "context-ring-tooltip"));
    assert!(!drawn(cx, "context-ring-overview-25%"));
    assert!(!drawn(cx, "context-ring-overview-48.1k (5%)"));
    cx.simulate_mouse_move(
        gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)),
        None,
        Modifiers::none(),
    );
    view.update(cx, |view, _| assert!(!view.usage.context_ring_hovered));
}

#[gpui::test]
fn context_ring_tooltip_returns_after_toggle_and_outside_click(cx: &mut TestAppContext) {
    let (_, cx) = tab(cx);
    assert!(drawn(cx, "context-ring"));
    let at = cx.debug_bounds("context-ring").unwrap().center();
    let outside = gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.));
    for outside_click in [false, true] {
        cx.simulate_mouse_move(outside, None, Modifiers::none());
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        assert!(drawn(cx, "context-ring-tooltip"));
        assert!(!drawn(cx, "context-ring-overview-hint"));
        click(cx, "context-ring");
        assert!(drawn(cx, "context-compact-control"));
        assert!(!drawn(cx, "context-ring-tooltip"));
        assert!(!drawn(cx, "context-ring-overview-hint"));
        cx.simulate_mouse_move(outside, None, Modifiers::none());
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        assert!(!drawn(cx, "context-ring-tooltip"));
        assert!(!drawn(cx, "context-ring-overview-hint"));
        if outside_click {
            cx.simulate_click(outside, Modifiers::none());
        } else {
            click(cx, "context-ring");
        }
        assert!(!drawn(cx, "context-compact-control"));
        cx.simulate_mouse_move(outside, None, Modifiers::none());
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        assert!(drawn(cx, "context-ring-tooltip"));
        assert!(!drawn(cx, "context-ring-overview-hint"));
    }
}

#[gpui::test]
fn context_ring_tooltip_returns_after_escape(cx: &mut TestAppContext) {
    let (_, cx) = tab(cx);
    assert!(drawn(cx, "context-ring"));
    let at = cx.debug_bounds("context-ring").unwrap().center();
    let outside = gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(drawn(cx, "context-ring-tooltip"));
    click(cx, "context-ring");
    assert!(drawn(cx, "context-compact-control"));
    cx.simulate_mouse_move(outside, None, Modifiers::none());
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(!drawn(cx, "context-ring-tooltip"));
    cx.simulate_keystrokes("escape");
    assert!(!drawn(cx, "context-compact-control"));
    cx.simulate_mouse_move(outside, None, Modifiers::none());
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(drawn(cx, "context-ring-tooltip"));
    assert!(!drawn(cx, "context-ring-overview-hint"));
}

#[gpui::test]
fn context_ring_has_no_hover_popup_and_details_have_progress(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_percent = Some(62.0);
        cx.notify();
    });
    let at = cx.debug_bounds("context-ring").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(!drawn(cx, "context-ring-overview-hint"));
    click(cx, "context-ring");
    assert!(drawn(cx, "context-ring-progress"));
}

#[gpui::test]
fn context_ring_tooltip_and_advice_spacing(cx: &mut TestAppContext) {
    let (_, cx) = tab(cx);
    let at = cx.debug_bounds("context-ring").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    assert!(drawn(cx, "context-ring-tooltip"));
    assert!(!drawn(cx, "context-ring-overview-hint"));
    click(cx, "context-ring");
    assert!(drawn(cx, "context-compact-control"));
    assert!(drawn(cx, "context-auto-compaction"));
    assert!(!drawn(cx, "context-ring-advice-divider"));
    let progress = cx.debug_bounds("context-ring-progress").unwrap();
    let advice = cx
        .debug_bounds("Compacting summarizes the conversation to free context.")
        .unwrap();
    assert!(advice.top() >= progress.bottom());
}

#[gpui::test]
fn context_ring_progress_tracks_live_estimated_and_missing_usage(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_percent = Some(69.0);
        cx.notify();
    });
    click(cx, "context-ring");
    for (percent, selector, label) in [
        (69.0, "context-progress-success", "context-ring-usage-~69%"),
        (70.0, "context-progress-warning", "context-ring-usage-~70%"),
        (90.0, "context-progress-danger", "context-ring-usage-~90%"),
    ] {
        view.update(cx, |view, cx| {
            view.usage.context_percent = Some(percent);
            view.usage.context_estimated = true;
            cx.notify();
        });
        assert!(drawn(cx, selector));
        assert!(drawn(cx, label));
        let track = cx.debug_bounds("context-ring-progress").unwrap();
        let fill = cx.debug_bounds("context-progress-fill").unwrap();
        let ratio = f32::from(fill.size.width) / f32::from(track.size.width);
        assert!((ratio - percent as f32 / 100.).abs() < 0.02);
    }
    view.update(cx, |view, cx| {
        view.usage.context_percent = None;
        cx.notify();
    });
    assert!(!drawn(cx, "context-progress-fill"));
}

#[gpui::test]
fn context_ring_opens_existing_compaction_controls(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_percent = Some(35.0);
        cx.notify();
    });
    assert!(drawn(cx, "context-ring"));
    click(cx, "context-ring");
    assert!(drawn(cx, "context-auto-compaction"));
    assert!(drawn(cx, "context-compact-control"));
}

#[gpui::test]
fn context_ring_details_update_live_and_hide_missing_values(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_percent = Some(61.0);
        view.usage.context_tokens = Some(122000);
        view.usage.context_window = Some(200000);
        cx.notify();
    });
    click(cx, "context-ring");
    assert!(drawn(cx, "context-ring-used-tokens-122k"));
    assert!(drawn(cx, "context-ring-context-window-200k"));
    assert!(drawn(cx, "context-ring-usage-61%"));
    assert!(!drawn(cx, "context-ring-header-count"));
    assert!(drawn(cx, "context-compact-control"));
    assert!(drawn(cx, "context-auto-compaction"));

    view.update(cx, |view, cx| {
        view.usage.context_percent = Some(25.0);
        view.usage.context_tokens = None;
        view.usage.context_window = Some(100000);
        cx.notify();
    });
    assert!(!drawn(cx, "context-ring-used-tokens-122k"));
    assert!(!drawn(cx, "context-ring-context-window-200k"));
    assert!(!drawn(cx, "context-ring-usage-61%"));
    assert!(drawn(cx, "context-ring-context-window-100k"));
    assert!(drawn(cx, "context-ring-usage-25%"));

    view.update(cx, |view, cx| {
        view.usage.context_percent = None;
        view.usage.context_tokens = Some(48100);
        view.usage.context_window = None;
        cx.notify();
    });
    assert!(drawn(cx, "context-ring-used-tokens-48.1k"));
    assert!(!drawn(cx, "context-ring-context-window-100k"));
    assert!(!drawn(cx, "context-ring-usage-25%"));
    view.update(cx, |view, cx| {
        view.usage.context_tokens = None;
        cx.notify();
    });
    assert!(!drawn(cx, "context-ring-used-tokens-48.1k"));
    assert!(!drawn(cx, "context-ring-header-count"));
}

#[gpui::test]
fn context_ring_advice_updates_at_boundaries_and_keeps_controls(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_percent = Some(69.0);
        cx.notify();
    });
    click(cx, "context-ring");
    let low = "Compacting summarizes the conversation to free context.";
    let medium = "Consider compacting or starting a new session.";
    let high = "Context nearly full. Compact or start a new session.";
    for (percent, expected) in [(69.0, low), (70.0, medium), (89.0, medium), (90.0, high)] {
        view.update(cx, |view, cx| {
            view.usage.context_percent = Some(percent);
            cx.notify();
        });
        for text in [low, medium, high] {
            assert_eq!(drawn(cx, text), text == expected, "at {percent}%: {text}");
        }
        assert!(drawn(cx, "Add what to keep with /compact <instructions>."));
        assert!(!drawn(cx, "context-ring-advice-divider"));
        assert!(drawn(cx, "context-compact-control"));
        assert!(drawn(cx, "context-auto-compaction"));
    }
}

#[gpui::test]
fn context_ring_replaces_legacy_context_meter(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.usage.context_percent = Some(95.0);
        cx.notify();
    });
    assert!(!drawn(cx, "legacy-context-chip"));
    assert!(!drawn(cx, "context-percent"));
    assert!(!drawn(cx, "context-window"));
    for end in [
        json!({"type": "compaction_end"}),
        json!({"type": "compaction_end", "errorMessage": "failed"}),
    ] {
        click(cx, "context-ring");
        assert!(drawn(cx, "context-compact-control"));
        view.update_in(cx, |view, window, cx| {
            view.handle_batch(
                vec![pi_rpc::Incoming::Event(json!({"type": "compaction_start"}))],
                window,
                cx,
            );
        });
        assert!(!drawn(cx, "context-compact-control"));
        assert!(drawn(cx, "context-compaction-orbit"));
        click(cx, "context-ring");
        cx.simulate_keystrokes("enter");
        assert!(!drawn(cx, "context-compact-control"));
        let at = cx.debug_bounds("context-ring").unwrap().center();
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        assert!(!drawn(cx, "context-ring-overview-hint"));
        view.update_in(cx, |view, window, cx| {
            view.handle_batch(vec![pi_rpc::Incoming::Event(end)], window, cx);
        });
        assert!(!drawn(cx, "context-compaction-orbit"));
        cx.simulate_mouse_move(
            gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)),
            None,
            Modifiers::none(),
        );
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        assert!(!drawn(cx, "context-ring-overview-hint"));
        click(cx, "context-ring");
        assert!(drawn(cx, "context-compact-control"));
        assert!(drawn(cx, "context-auto-compaction"));
        click(cx, "context-ring");
    }
}

struct SizedSession {
    session: Entity<SessionView>,
    width: f32,
}

impl gpui_kit::Render for SizedSession {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement as _, Styled as _};
        gpui_kit::div()
            .w(gpui_kit::px(self.width))
            .h_full()
            .child(self.session.clone())
    }
}

#[gpui::test]
fn context_ring_fits_and_opens_in_every_style_and_narrow_pane(cx: &mut TestAppContext) {
    use gentle_core::input_style::InputStyle;
    use gpui_kit::AppContext as _;

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (root, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.usage.context_test_ready = true;
            view.usage.context_stats_received = true;
            view.usage.cost = 0.13;
            view
        });
        SizedSession {
            session,
            width: 700.,
        }
    });
    for style in InputStyle::ALL {
        for width in [700., 320.] {
            cx.update(|_, cx| super::input_style::set_test_style(style, cx));
            root.update(cx, |root, cx| {
                root.width = width;
                root.session.update(cx, |view, cx| {
                    view.pane_width.set(width);
                    cx.notify();
                });
                cx.notify();
            });
            cx.run_until_parked();
            let ring = cx.debug_bounds("context-ring").expect("ring drawn");
            assert!(
                f32::from(ring.left()) >= 0. && f32::from(ring.right()) <= width,
                "{style:?} at {width}: {ring:?}"
            );
            if width == 700. {
                let usage = cx.debug_bounds("context-usage-chip").expect("usage drawn");
                assert!(ring.right() <= usage.left(), "{style:?}: ring beside usage");
            }
            click(cx, "context-ring");
            assert!(drawn(cx, "context-auto-compaction"), "{style:?} at {width}");
            assert!(drawn(cx, "context-compact-control"), "{style:?} at {width}");
            click(cx, "context-ring");
            assert!(!drawn(cx, "context-auto-compaction"));
        }
    }
}

#[gpui::test]
fn a_sent_prompt_can_be_selected(cx: &mut TestAppContext) {
    use gpui_kit::{AppContext as _, MouseButton, base::TextSelection};

    struct FocusedSession {
        session: Entity<SessionView>,
        focus: gpui_kit::FocusHandle,
    }

    impl gpui_kit::Render for FocusedSession {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
            gpui_kit::div()
                .id("focus")
                .track_focus(&self.focus)
                .size_full()
                .child(self.session.clone())
        }
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript
                .items
                .push(gentle_core::transcript::Item::User {
                    text: "fix the parser".into(),
                    images: Vec::new(),
                });
            view.sync_view(cx);
            view
        });
        let view = cx.new(|_| FocusedSession { session, focus });
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    let bounds = cx
        .debug_bounds("user-text-0")
        .expect("the sent prompt is drawn");
    let (start, end) = (
        gpui_kit::point(bounds.left() + gpui_kit::px(1.), bounds.center().y),
        gpui_kit::point(bounds.right() - gpui_kit::px(1.), bounds.center().y),
    );
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.update(|window, cx| {
        let _ = window.draw(cx);
        assert_eq!(TextSelection::selected_text(window, cx), "fix the parser\n");
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("sentinel".into()));
    });
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("fix the parser".into())
    );
}

/// Selecting a sent bubble copies the displayed text, without matched delimiters.
#[gpui::test]
fn user_bubble_inline_code_selection_omits_matched_delimiters(cx: &mut TestAppContext) {
    use gpui_kit::{AppContext as _, MouseButton, base::TextSelection};

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript
                .items
                .push(gentle_core::transcript::Item::User {
                    text: "fix `café` and `x` then `open".into(),
                    images: Vec::new(),
                });
            view.sync_view(cx);
            view
        });
        Selectable(session)
    });
    cx.run_until_parked();
    let bounds = cx.debug_bounds("user-text-0").expect("sent prompt");
    let start = gpui_kit::point(bounds.left() + gpui_kit::px(1.), bounds.center().y);
    let end = gpui_kit::point(bounds.right() - gpui_kit::px(1.), bounds.center().y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.update(|window, cx| {
        let _ = window.draw(cx);
        assert_eq!(
            TextSelection::selected_text(window, cx),
            "fix café and x then `open\n"
        );
    });
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()),
        "fix café and x then `open"
    );
}

/// Authored soft breaks stay visible and selection copies the formatted text.
#[gpui::test]
fn user_bubble_authored_newlines_and_clipboard(cx: &mut TestAppContext) {
    use gpui_kit::{AppContext as _, MouseButton, point, px};

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript
                .items
                .push(gentle_core::transcript::Item::User {
                    text: "1- `code`\n2- **bold**\n3- ~~strike~~".into(),
                    images: Vec::new(),
                });
            view.sync_view(cx);
            view
        });
        Selectable(session)
    });
    cx.run_until_parked();
    let bounds = cx.debug_bounds("user-text-0").expect("sent prompt");
    let start = point(bounds.left() + px(1.), bounds.top() + px(5.));
    let first_end = point(bounds.right() - px(1.), bounds.top() + px(5.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(first_end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(first_end, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    cx.run_until_parked();
    let partial = cx.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    });
    assert_eq!(partial, "1- code");

    let end = point(bounds.right() - px(1.), bounds.bottom() - px(5.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    cx.run_until_parked();
    let clipboard = cx.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    });
    assert!(
        bounds.size.height > px(40.),
        "three authored lines must occupy three rows"
    );
    assert_eq!(clipboard, "1- code\n2- bold\n3- strike");
}

/// Existing list and fenced-code blocks retain their rendered lines and copy text.
#[gpui::test]
fn user_bubble_list_and_fenced_code_preserved(cx: &mut TestAppContext) {
    use gpui_kit::{AppContext as _, MouseButton, point, px};

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    for (source, expected) in [
        ("- one\n- two\n- three", "one\ntwo\nthree"),
        ("```\none\ntwo\nthree\n```", "one\ntwo\nthree"),
    ] {
        let (_, cx) = cx.add_window_view(|window, cx| {
            let session = cx.new(|cx| {
                let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
                view.backend.started = true;
                view.transcript
                    .items
                    .push(gentle_core::transcript::Item::User {
                        text: source.into(),
                        images: Vec::new(),
                    });
                view.sync_view(cx);
                view
            });
            Selectable(session)
        });
        cx.run_until_parked();
        let bounds = cx.debug_bounds("user-text-0").expect("sent prompt");
        assert!(
            bounds.size.height > px(40.),
            "block must occupy multiple rows: {source:?}"
        );
        let start = point(bounds.left() + px(1.), bounds.top() + px(5.));
        let end = point(bounds.right() - px(1.), bounds.bottom() - px(5.));
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-c"
        } else {
            "ctrl-c"
        });
        cx.run_until_parked();
        let clipboard = cx.update(|_, cx| {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default()
        });
        assert_eq!(clipboard, expected, "source: {source:?}");
    }
}

fn assert_user_bubble_copy(
    cx: &mut TestAppContext,
    source: &str,
    expected: &str,
    start_inset: Option<f32>,
    end_inset: f32,
) {
    use gpui_kit::{AppContext as _, MouseButton, base::TextSelection, point, px};

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript
                .items
                .push(gentle_core::transcript::Item::User {
                    text: source.into(),
                    images: Vec::new(),
                });
            view.sync_view(cx);
            view
        });
        Selectable(session)
    });
    cx.run_until_parked();
    let bounds = cx.debug_bounds("user-text-0").expect("sent prompt");
    let end = point(bounds.right() - px(end_inset), bounds.bottom() - px(10.));
    let start_inset = start_inset.unwrap_or_else(|| {
        // Find a hit inside the first glyph's leading half rather than assuming
        // the list marker's indentation and glyph metrics in pixels.
        (1..200)
            .find(|x| {
                let start = point(bounds.left() + px(*x as f32), bounds.top() + px(10.));
                cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
                cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
                cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
                cx.update(|window, cx| {
                    let _ = window.draw(cx);
                    TextSelection::selected_text(window, cx).trim_end_matches('\n') == expected
                })
            })
            .expect("selection reached the first glyph") as f32
    });
    let start = point(bounds.left() + px(start_inset), bounds.top() + px(10.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    let selected = cx.update(|window, cx| {
        let _ = window.draw(cx);
        TextSelection::selected_text(window, cx)
    });
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    cx.run_until_parked();
    let clipboard = cx.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    });
    assert_eq!(selected.trim_end_matches('\n'), expected, "selection");
    assert_eq!(clipboard, expected, "clipboard");
}

#[gpui::test]
fn user_bubble_complete_html_fragments_are_literal(cx: &mut TestAppContext) {
    for (source, expected) in [
        (
            "<div><span>hola</span></div>",
            "<div><span>hola</span></div>",
        ),
        (
            "**outside** <span title=\"**attr**\">**inside**</span> **after**",
            "outside <span title=\"**attr**\">**inside**</span> after",
        ),
        (
            "<div><br><span title=\"a > b\">**hola**</span></div>",
            "<div><br><span title=\"a > b\">**hola**</span></div>",
        ),
    ] {
        assert_user_bubble_copy(cx, source, expected, Some(1.), 1.);
    }
}

#[gpui::test]
fn user_bubble_html_comment_does_not_close_fragment(cx: &mut TestAppContext) {
    let source = "<div><!-- </div> -->**inside**</div>";
    assert_user_bubble_copy(cx, source, source, Some(1.), 1.);
}

#[gpui::test]
fn user_bubble_folded_html_keeps_content_literal(cx: &mut TestAppContext) {
    let source = "<div>\n**one**\n**two**\n**three**\n**four**\n**five**\n**six**\n**seven**\n**eight**\n**nine**\n</div>";
    let expected = "<div>\n**one**\n**two**\n**three**\n**four**\n**five**\n**six**\n**seven**";
    assert_user_bubble_copy(cx, source, expected, Some(1.), 1.);
}

#[gpui::test]
fn user_bubble_html_indented_content_has_no_escape_backslashes(cx: &mut TestAppContext) {
    let source = "<div>\n\n    **literal**\n</div>";
    assert_user_bubble_copy(cx, source, source, Some(1.), 1.);
}

#[gpui::test]
fn user_bubble_html_tab_indentation_is_literal(cx: &mut TestAppContext) {
    let source = "<div>\n\n\t**literal**\n</div>";
    assert_user_bubble_copy(cx, source, source, Some(1.), 1.);
}

#[gpui::test]
fn user_bubble_raw_html_is_visible(cx: &mut TestAppContext) {
    assert_user_bubble_copy(
        cx,
        "<span title=\"**important**\">text</span>",
        "<span title=\"**important**\">text</span>",
        Some(1.),
        1.,
    );
    assert_user_bubble_copy(
        cx,
        "hello <div>world</div>",
        "hello <div>world</div>",
        Some(1.),
        1.,
    );
    assert_user_bubble_copy(
        cx,
        "<div>\nhello\n</div>",
        "<div>\nhello\n</div>",
        Some(1.),
        1.,
    );
    assert_user_bubble_copy(
        cx,
        "**bold** `<div>` [link](https://example.com) &amp;",
        "bold <div> link &",
        Some(1.),
        1.,
    );
}

#[gpui::test]
fn user_bubble_container_fenced_code_copy(cx: &mut TestAppContext) {
    assert_user_bubble_copy(
        cx,
        "- item\n\n  ```\n  one\n  two\n  ```",
        "item\none\ntwo",
        None,
        8.,
    );
}

#[gpui::test]
fn user_bubble_triple_backtick_inline_copy(cx: &mut TestAppContext) {
    assert_user_bubble_copy(
        cx,
        "```code```\nnext\nlast",
        "code\nnext\nlast",
        Some(1.),
        8.,
    );
}

#[gpui::test]
fn user_bubble_backslash_hard_break_copy(cx: &mut TestAppContext) {
    assert_user_bubble_copy(cx, "one\\\ntwo", "one\ntwo", Some(1.), 1.);
}

/// S7: a message sent before images left the composer still carries
/// `[Image #N]`; its bubble shows the chip, as it did then.
#[gpui::test]
fn user_bubble_shows_old_image_tokens_as_chips(cx: &mut TestAppContext) {
    assert_user_bubble_copy(cx, "see [Image #1]", "see 🖼 #1", None, 1.);
}

/// The transcript items of a view showing `messages` as sent prompts, drawn
/// in a headless window.
fn prompts<'a>(messages: &[&str], cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
    use gpui_kit::AppContext as _;

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let messages: Vec<String> = messages.iter().map(|m| m.to_string()).collect();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            for text in messages {
                view.transcript
                    .items
                    .push(gentle_core::transcript::Item::User {
                        text,
                        images: Vec::new(),
                    });
            }
            view.sync_view(cx);
            view
        });
        Selectable(session)
    });
    cx.run_until_parked();
    cx
}

/// S9: a sent prompt's files show as tiles beside the images, and never as
/// the `Attached files:` block in the text: the bubble reads as what was typed
/// (and copies as it), so a long block adds no lines.
#[gpui::test]
fn sent_files_show_as_tiles_and_stay_out_of_the_text(cx: &mut TestAppContext) {
    use gpui_kit::px;

    let message =
        "Qué te envio?\n\nAttached files:\n- /Users/me/Comu 3/Laboratorio 1.6.2.pdf\n- notes.txt";
    assert_user_bubble_copy(cx, message, "Qué te envio?", Some(1.), 1.);

    let cx = prompts(&[message], cx);
    let bounds = cx.debug_bounds("user-text-0").expect("the sent prompt");
    assert!(
        bounds.size.height < px(40.),
        "the text is one line, not the block's three: {}",
        bounds.size.height
    );
    assert!(cx.debug_bounds("user-file-0-0").is_some(), "first card");
    assert!(cx.debug_bounds("user-file-0-1").is_some(), "second card");
    assert!(
        cx.debug_bounds("user-file-0-2").is_none(),
        "one card per file"
    );
}

/// S9: a prompt that was only files shows their cards and no empty text
/// block, as an image-only one does.
#[gpui::test]
fn a_files_only_prompt_shows_cards_without_an_empty_text(cx: &mut TestAppContext) {
    let cx = prompts(&["Attached files:\n- report.pdf"], cx);
    assert!(cx.debug_bounds("user-file-0-0").is_some(), "the card");
    assert!(
        cx.debug_bounds("user-text-0").is_none(),
        "no empty text block"
    );
}

/// S13: a strip is even. In a sent bubble an image and two files (one with a
/// folder, one at the root) are tiles of the same size, on the image's row.
#[gpui::test]
fn a_sent_strip_is_one_row_of_equal_tiles(cx: &mut TestAppContext) {
    use gpui_kit::AppContext as _;

    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let text = "Mira\n\nAttached files:\n- ~/Documents/documento.pdf\n- test.txt";
    let (_, cx) = cx.add_window_view(|window, cx| {
        let session = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.transcript
                .items
                .push(gentle_core::transcript::Item::User {
                    text: text.to_string(),
                    images: vec![gentle_core::transcript::UserImage::new(
                        "image/png",
                        "iVBORw0KGgo=".into(),
                    )],
                });
            view.sync_view(cx);
            view
        });
        Selectable(session)
    });
    cx.run_until_parked();

    let image = bounds(cx, "user-image-0-0");
    let with_folder = bounds(cx, "user-file-0-0");
    let at_root = bounds(cx, "user-file-0-1");
    assert_eq!(
        image.size, with_folder.size,
        "a file tile is the image tile's size"
    );
    assert_eq!(image.size, at_root.size, "both files, the same tile");
    assert_eq!(
        (image.origin.y, image.bottom()),
        (with_folder.origin.y, with_folder.bottom()),
        "the files sit on the image's row"
    );
    assert_eq!(
        (image.origin.y, image.bottom()),
        (at_root.origin.y, at_root.bottom())
    );
}

/// S13: the composer's strip is even the same way: an attached image and two
/// files draw tiles of one size, on one row.
#[gpui::test]
fn the_composer_strip_is_one_row_of_equal_tiles(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let image = Attachment::from_bytes("a.png", PNG.to_vec()).unwrap();
    let file = |name: &str, path: &str, bytes: u64| {
        Ok(Loaded::File(AttachedFile {
            name: name.to_string(),
            path: std::path::PathBuf::from(path),
            canonical: std::path::PathBuf::from(path),
            bytes,
        }))
    };
    view.update_in(cx, |view, window, cx| {
        view.attach(
            vec![
                Ok(Loaded::Image(image)),
                file("documento.pdf", "/Users/me/Documents/documento.pdf", 2048),
                file("test.txt", "/Users/me/test.txt", 12),
            ],
            window,
            cx,
        );
    });

    let image = bounds(cx, "composer-image-0");
    let with_folder = bounds(cx, "composer-file-0");
    let at_root = bounds(cx, "composer-file-1");
    assert_eq!(
        image.size, with_folder.size,
        "a file tile is the image tile's size"
    );
    assert_eq!(image.size, at_root.size, "both files, the same tile");
    assert_eq!(
        (image.origin.y, image.bottom()),
        (with_folder.origin.y, with_folder.bottom()),
        "the files sit on the image's row"
    );
    assert_eq!(
        (image.origin.y, image.bottom()),
        (at_root.origin.y, at_root.bottom())
    );
}

/// S13: a file tile keeps the × its card had, in the same corner an image's ×
/// sits in, and it removes that file.
#[gpui::test]
fn a_composer_file_tile_keeps_its_remove_button(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let image = Attachment::from_bytes("a.png", PNG.to_vec()).unwrap();
    let file = |name: &str, path: &str| {
        Ok(Loaded::File(AttachedFile {
            name: name.to_string(),
            path: std::path::PathBuf::from(path),
            canonical: std::path::PathBuf::from(path),
            bytes: 12,
        }))
    };
    view.update_in(cx, |view, window, cx| {
        view.attach(
            vec![
                Ok(Loaded::Image(image)),
                file("documento.pdf", "/work/documento.pdf"),
                file("test.txt", "/work/test.txt"),
            ],
            window,
            cx,
        );
    });

    let corner = |tile: gpui_kit::Bounds<gpui_kit::Pixels>,
                  remove: gpui_kit::Bounds<gpui_kit::Pixels>| {
        (remove.left() - tile.left(), remove.top() - tile.top())
    };
    let on_image = bounds(cx, "attachment-remove-0");
    let image_tile = bounds(cx, "composer-image-0");
    let on_file = bounds(cx, "file-remove-0");
    let file_tile = bounds(cx, "composer-file-0");
    assert_eq!(
        corner(image_tile, on_image),
        corner(file_tile, on_file),
        "a file's × sits where an image's does"
    );
    assert!(
        file_tile.contains(&on_file.center()),
        "the × is inside the tile"
    );

    click(cx, "file-remove-0");
    assert_eq!(
        files(&view, cx),
        vec![std::path::PathBuf::from("/work/test.txt")],
        "the × removes its own file"
    );
}

/// S3: a paste at the caret references the numbered thumbnail, even if the
/// caret moves before the clipboard image finishes loading. Repeating the
/// paste references the same thumbnail rather than adding an image payload.
#[gpui::test]
fn image_references_follow_the_paste_caret_and_share_a_thumbnail(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    type_text(&view, cx, "📎one two");
    let image = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, PNG.to_vec());
    let item = gpui_kit::ClipboardItem::new_image(&image);
    view.update_in(cx, |view, window, cx| {
        view.composer.update(cx, |state, cx| {
            let after_one = "📎one".len();
            state.set_selected_range(after_one..after_one, cx);
        });
        assert!(view.paste_clipboard(&item, window, cx));
        view.composer.update(cx, |state, cx| {
            state.set_cursor_position(Position::new(0, 0), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(composer_text(&view, cx), "📎one [Image 1] two");
    assert_eq!(composer_tokens(&view, cx)[0].1, "[Image 1]");
    bounds(cx, "composer-image-0");

    view.update_in(cx, |view, window, cx| {
        assert!(view.paste_clipboard(&item, window, cx));
    });
    cx.run_until_parked();
    assert_eq!(composer_text(&view, cx), "[Image 1] 📎one [Image 1] two");
    assert_eq!(composer_tokens(&view, cx).len(), 2);
    assert!(cx.debug_bounds("composer-image-1").is_none());

    click(cx, "attachment-remove-0");
    assert_eq!(composer_text(&view, cx), "📎one two");
    assert!(composer_tokens(&view, cx).is_empty());
    assert!(cx.debug_bounds("composer-image-0").is_none());
}

/// S3: the shared drop/picker attachment path keeps the image strip and the
/// references in payload order; × removes its reference and shifts later ones.
#[gpui::test]
fn image_references_renumber_with_the_attachment_tiles(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let first = Attachment::from_bytes("a.png", PNG.to_vec()).unwrap();
    let second = Attachment::from_bytes("b.jpeg", JPEG.to_vec()).unwrap();
    #[cfg(unix)]
    let second_payload = second.payload();
    view.update_in(cx, |view, window, cx| {
        view.attach(
            vec![Ok(Loaded::Image(first)), Ok(Loaded::Image(second))],
            window,
            cx,
        );
    });
    assert_eq!(composer_text(&view, cx).trim(), "[Image 1] [Image 2]");
    bounds(cx, "composer-image-0");
    bounds(cx, "composer-image-1");

    click(cx, "attachment-remove-0");
    assert_eq!(composer_text(&view, cx).trim(), "[Image 1]");
    assert_eq!(composer_tokens(&view, cx)[0].1, "[Image 1]");
    bounds(cx, "composer-image-0");
    assert!(cx.debug_bounds("composer-image-1").is_none());
    #[cfg(unix)]
    {
        let backend = Backend::start(&view, cx);
        press_enter(&view, cx);
        backend.settle(&view, cx, |kinds| kinds.iter().any(|kind| kind == "prompt"));
        let log = std::fs::read_to_string(&backend.log).unwrap();
        backend.stop(&view, cx);
        let mut prompts = log
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|command| command["type"] == "prompt");
        let mut prompt = prompts.next().expect("a prompt was sent");
        prompt.as_object_mut().unwrap().remove("id");
        assert_eq!(
            prompt,
            json!({"type": "prompt", "message": "[Image 1]", "images": [second_payload]}),
        );
        assert!(prompts.next().is_none());
        assert!(composer_text(&view, cx).is_empty());
        assert!(cx.debug_bounds("composer-image-0").is_none());
    }
}

/// S1: a copied file that is not an image pastes as a file attachment, like
/// a dropped one, and types nothing into the composer.
#[gpui::test]
fn pasting_a_copied_file_attaches_it(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let dir = std::env::temp_dir().join(format!("gs-paste-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("report.pdf");
    std::fs::write(&report, b"%PDF-1.7\n").unwrap();
    let item = gpui_kit::ClipboardItem {
        entries: vec![gpui_kit::ClipboardEntry::ExternalPaths(
            gpui_kit::ExternalPaths(vec![report.clone()].into()),
        )],
    };

    let handled = view.update_in(cx, |view, window, cx| {
        view.paste_clipboard(&item, window, cx)
    });
    cx.run_until_parked();

    assert!(handled, "the paste is taken as an attachment");
    let files: Vec<_> = view.read_with(cx, |view, _| {
        view.files.iter().map(|file| file.path.clone()).collect()
    });
    assert_eq!(files, vec![report]);
    assert_eq!(
        view.read_with(cx, |view, cx| view.composer.read(cx).value().to_string()),
        "",
        "pasting a file types nothing"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// S11: the prompt names files as the tab's backend reads them: a WSL tab
/// maps both the file and the folder (so one inside the folder stays
/// relative and one outside it is that backend's path), while a tab with no
/// backend yet keeps this computer's spelling.
#[gpui::test]
fn a_prompt_names_its_files_as_the_tabs_backend_reads_them(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let attached = |name: &str, path: &str| AttachedFile {
        name: name.to_string(),
        path: std::path::PathBuf::from(path),
        canonical: std::path::PathBuf::from(path),
        bytes: 0,
    };
    view.update(cx, |view, _| view.cwd = std::path::PathBuf::from("/work"));
    let files = [
        attached("main.rs", "/work/src/main.rs"),
        attached("a.pdf", "/media/a.pdf"),
    ];
    assert_eq!(
        view.read_with(cx, |view, _| view.prompt_message("look", &files)),
        "look\n\nAttached files:\n- src/main.rs\n- /media/a.pdf"
    );

    view.update(cx, |view, _| {
        view.cwd = std::path::PathBuf::from(r"C:\proj");
        view.runs_on = Some(gentle_core::backend::Backend::Wsl {
            distro: "Ubuntu".to_string(),
        });
    });
    let files = [
        attached("main.rs", r"C:\proj\src\main.rs"),
        attached("a.pdf", r"C:\Users\x\Downloads\a.pdf"),
    ];
    assert_eq!(
        view.read_with(cx, |view, _| view.prompt_message("look", &files)),
        "look\n\nAttached files:\n- src/main.rs\n- /mnt/c/Users/x/Downloads/a.pdf"
    );
}

/// S11, S14/R4: attaching the same file twice keeps one card, whatever route it came
/// by (its path for a file, its bytes for an image), and removing the card
/// lets it be attached again.
#[gpui::test]
fn attaching_the_same_file_twice_keeps_one_card(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let dir = std::env::temp_dir().join(format!("gs-attach-twice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("report.pdf");
    std::fs::write(&report, b"%PDF-1.7\n").unwrap();
    let shot = dir.join("shot.png");
    std::fs::write(&shot, PNG).unwrap();

    view.update_in(cx, |view, window, cx| {
        view.attach_paths(
            vec![report.clone(), report.clone(), shot.clone(), shot.clone()],
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |view, _| view.files.len()), 1);
    assert_eq!(view.read_with(cx, |view, _| view.attachments.len()), 1);

    view.update_in(cx, |view, window, cx| {
        view.remove_file(0, cx);
        view.attach_paths(vec![report.clone()], window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |view, _| view.files.len()),
        1,
        "removing the card lets the file be attached again"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// S14/R4: one file reached by another spelling is one tile — `./` in its
/// path, a symlink to it — and the tile, the tooltip and the prompt still
/// name the path as it was attached.
#[gpui::test]
fn another_spelling_of_one_file_keeps_one_tile(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let dir = std::env::temp_dir().join(format!("gs-attach-spelled-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("report.pdf");
    std::fs::write(&report, b"%PDF-1.7\n").unwrap();
    let dotted = dir.join("./report.pdf");

    view.update_in(cx, |view, window, cx| {
        view.attach_paths(vec![dotted.clone(), report.clone()], window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        files(&view, cx),
        vec![dotted.clone()],
        "`./report.pdf` and `report.pdf` are one tile, named as it was attached"
    );

    view.update_in(cx, |view, _, cx| view.remove_file(0, cx));
    #[cfg(unix)]
    {
        let link = dir.join("report-link.pdf");
        std::os::unix::fs::symlink(&report, &link).unwrap();
        view.update_in(cx, |view, window, cx| {
            view.attach_paths(vec![report.clone(), link.clone()], window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            files(&view, cx),
            vec![report],
            "a symlink to an attached file is the same file"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// S11, S14/R3-2: a file gone from disk when the prompt would be sent stops
/// the send on the path Enter takes, and names it; the text and the tile stay
/// so the user can remove it. A second Enter while the check is in flight is
/// dropped, so one send is stopped once.
#[gpui::test]
fn a_file_gone_before_sending_stops_the_send(cx: &mut TestAppContext) {
    let (view, cx) = rooted_tab(cx);
    let dir = std::env::temp_dir().join(format!("gs-attach-gone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("report.pdf");
    std::fs::write(&report, b"%PDF-1.7\n").unwrap();

    view.update_in(cx, |view, window, cx| {
        view.attach_paths(vec![report.clone()], window, cx);
    });
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |view, _| view.files.len()), 1);

    // The file is there: Enter finds nothing to refuse and clears nothing,
    // since this tab never started a backend to send to.
    type_text(&view, cx, "send the report");
    press_enter(&view, cx);
    cx.run_until_parked();
    assert_eq!(warnings(cx), 0, "a file that is there stops nothing");
    assert_eq!(
        composer_text(&view, cx),
        "send the report",
        "with no backend the text stays where it was"
    );
    assert_eq!(view.read_with(cx, |view, _| view.files.len()), 1);

    std::fs::remove_file(&report).unwrap();
    press_enter(&view, cx);
    // A second Enter arrives while the check is in flight: it starts no send.
    press_enter(&view, cx);
    cx.run_until_parked();
    assert_eq!(
        warnings(cx),
        1,
        "the send is stopped once, with a warning naming the file"
    );
    assert_eq!(
        composer_text(&view, cx),
        "send the report",
        "nothing was cleared: the text is still there to send"
    );
    assert_eq!(
        view.read_with(cx, |view, _| view.files.len()),
        1,
        "the tile stays, for the user to remove it"
    );
    assert_eq!(files(&view, cx), vec![report], "and it is still that file");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// T12/S14: the press that asked the disk is the press that may still send.
/// Removing the file's tile while the check runs ends that press: nothing is
/// sent, cleared or remembered, and no warning explains a change the user
/// made (Enter again starts the check over).
#[gpui::test]
fn a_composer_changed_while_the_files_are_checked_sends_nothing(cx: &mut TestAppContext) {
    let (view, cx) = rooted_tab(cx);
    let dir = std::env::temp_dir().join(format!("gs-attach-changed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("report.pdf");
    std::fs::write(&report, b"%PDF-1.7\n").unwrap();

    view.update_in(cx, |view, window, cx| {
        view.attach_paths(vec![report], window, cx);
    });
    cx.run_until_parked();
    assert_eq!(files(&view, cx).len(), 1);

    type_text(&view, cx, "send the report");
    let history = view.read_with(cx, |view, _| view.prompt_history.clone());
    press_enter(&view, cx);
    // While the disk is asked, the tile goes.
    view.update(cx, |view, cx| view.remove_file(0, cx));
    cx.run_until_parked();

    assert_eq!(
        warnings(cx),
        0,
        "the user changed it: nothing to warn about"
    );
    assert_eq!(
        composer_text(&view, cx),
        "send the report",
        "nothing was cleared"
    );
    assert_eq!(
        view.read_with(cx, |view, _| view.prompt_history.clone()),
        history,
        "nothing was remembered"
    );
    assert!(
        files(&view, cx).is_empty(),
        "the tile the user removed stays removed"
    );
    assert!(
        !view.read_with(cx, |view, _| view.checking_files),
        "and the next Enter may ask the disk again"
    );

    std::fs::remove_dir_all(&dir).unwrap();
}

/// ↑ recalls a sent prompt while an image waits: only the text changes, so
/// the strip still sends the image it shows.
#[gpui::test]
fn history_recall_leaves_a_waiting_image_in_the_strip(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let image = Attachment::from_bytes("a.png", PNG.to_vec()).unwrap();
    let key = image.key;
    view.update(cx, |view, _| view.prompt_history.record("first"));
    view.update_in(cx, |view, window, cx| {
        view.attach(vec![Ok(Loaded::Image(image))], window, cx);
    });
    cx.update(|window, cx| {
        let composer = view.read(cx).composer.clone();
        composer.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_value("draft", window, cx);
        });
    });
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |view, cx| view.composer.read(cx).value().to_string()),
        "first"
    );
    let sent: Vec<u64> = view.read_with(cx, |view, _| {
        view.attachments.iter().map(|a| a.key).collect()
    });
    assert_eq!(sent, vec![key]);
}

/// S9: the ↑ history of a resumed conversation holds what was typed, never
/// the `Attached files:` block a prompt carried; a prompt that was only
/// files is not recalled at all.
#[gpui::test]
fn history_recall_leaves_the_file_block_out(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, _| {
        for text in [
            "look\n\nAttached files:\n- a.pdf",
            "Attached files:\n- b.txt",
            "plain",
        ] {
            view.transcript
                .items
                .push(gentle_core::transcript::Item::User {
                    text: text.into(),
                    images: Vec::new(),
                });
        }
        view.seed_prompt_history();
    });
    cx.update(|window, cx| {
        let composer = view.read(cx).composer.clone();
        composer.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_value("draft", window, cx);
        });
    });
    let composer = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        view.read_with(cx, |view, cx| view.composer.read(cx).value().to_string())
    };
    cx.simulate_keystrokes("up");
    assert_eq!(composer(cx), "plain");
    cx.simulate_keystrokes("up");
    assert_eq!(composer(cx), "look", "the block is not recalled");
    cx.simulate_keystrokes("up");
    assert_eq!(composer(cx), "look", "a files-only prompt is not recalled");
}

/// A skill echo with a body that contains its own closing tag.
const ECHO: &str = "<skill name=\"docs\" location=\"/x\">\n```xml\n</skill>\n```\n</skill>\n\nlook";

fn push_user(view: &mut SessionView, text: &str) {
    view.transcript.apply(&serde_json::json!({
        "type": "message_start",
        "message": {"role": "user", "content": text},
    }));
}

/// S1/S3 (R3-001): the echo confirms only when its prompt was sent idle and
/// the pending text is the command that produced it.
#[gpui::test]
fn live_skill_echo_matches_only_the_idle_pending_command(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        for (ix, (original, idle)) in [
            (ECHO, true),
            ("/skill:docs look", false),
            ("/skill:docs look", true),
        ]
        .into_iter()
        .enumerate()
        {
            view.live.expect_reply(original, Vec::new(), ix, idle);
            push_user(view, ECHO);
            view.sync_view(cx);
        }
        assert!(!view.live.skills.contains_key(&0));
        assert!(!view.live.skills.contains_key(&1));
        assert_eq!(view.live.skills[&2].original, "/skill:docs look");
    });
}

/// S3 (R3-001): the real send path registers a pending reply as it did before
/// skills collapsed (not while steering), and marks only an idle send as one
/// whose echo may be confirmed.
#[gpui::test]
fn send_registers_the_pending_reply_unless_steering(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.transcript.running = true;
        view.send_prompt_with("steer".into(), Vec::new(), cx);
        assert!(
            view.live.pending.is_none(),
            "a steered prompt waits for nothing"
        );

        view.transcript.running = false;
        view.send_prompt_with("one".into(), Vec::new(), cx);
        assert!(
            view.live
                .pending
                .as_ref()
                .is_some_and(|p| p.idle && p.text == "one")
        );

        // Another prompt while the first is not picked up: still tracked as
        // before, but its echo cannot be told apart.
        view.send_prompt_with("/skill:docs look".into(), Vec::new(), cx);
        assert!(
            view.live
                .pending
                .as_ref()
                .is_some_and(|p| !p.idle && p.text == "/skill:docs look")
        );
    });
}

/// S3 (R3-002): a confirmation never renders or copies for another item at
/// its index. A transcript rebuilt by a refresh drops it, so the same text at
/// the same index renders and copies as ordinary text.
#[gpui::test]
fn a_confirmation_is_only_for_its_own_echo(cx: &mut TestAppContext) {
    let (view, cx) = rooted_tab(cx);
    view.update(cx, |view, cx| {
        view.live
            .expect_reply("/skill:docs look", Vec::new(), 0, true);
        push_user(view, ECHO);
        view.sync_view(cx);
        assert!(view.live.confirmed(0, &view.transcript.items[0]).is_some());

        // Truncated and refilled without a reset: another message at 0.
        view.transcript.items.clear();
        push_user(view, "something else");
        assert!(view.live.confirmed(0, &view.transcript.items[0]).is_none());
    });

    // The real reload path: `get_messages` replaced the transcript with one
    // user message at index 0, which is `ECHO` again. The rebuild drops the
    // stale confirmation, so the item is no longer treated as a skill
    // invocation.
    view.update(cx, |view, cx| {
        view.apply_messages(&[serde_json::json!(
            {"role": "user", "content": ECHO}
        )]);
        view.sync_view(cx);
        assert!(
            view.live.skills.is_empty(),
            "the stale confirmation is dropped"
        );
        assert!(
            view.live.confirmed(0, &view.transcript.items[0]).is_none(),
            "the rebuilt item is ordinary text, not a skill invocation"
        );
        cx.notify();
    });
    cx.run_until_parked();

    // And the rebuilt item renders and copies as the ordinary text it is.
    assert!(drawn(cx, "user-text-0"));
    assert!(!drawn(cx, "skill-body-0"));
    let bounds = cx.debug_bounds("user-text-0").expect("the typed text");
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    cx.run_until_parked();
    click(cx, "copy-message-0");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some(ECHO.to_string()),
        "Copy reads the ordinary text, not a skill command"
    );
}

/// S3 (R3-003): reloading the transcript clears confirmations but leaves an
/// outstanding reply alone; an empty reload changes nothing.
#[gpui::test]
fn a_refresh_keeps_the_reply_in_flight(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.live
            .expect_reply("/skill:docs look", Vec::new(), 0, true);
        push_user(view, ECHO);
        view.sync_view(cx);
        assert_eq!(view.live.skills.len(), 1);

        view.apply_messages(&[]);
        view.sync_view(cx);
        assert_eq!(
            view.live.skills.len(),
            1,
            "an empty refresh changes nothing"
        );
        assert_eq!(view.transcript.items.len(), 1);

        view.live.expect_reply("later prompt", Vec::new(), 1, true);
        view.apply_messages(&[serde_json::json!({"role": "user", "content": "other"})]);
        assert!(
            view.live.pending.is_some(),
            "the refresh does not cancel the reply"
        );
        view.sync_view(cx);
        assert!(view.live.skills.is_empty());
    });
}

/// S3 (R3-004): a confirmed skill that carried files keeps its collapsed
/// weight when it is re-derived from index 0 (not by a reset), as a shell
/// finishing before it would.
#[gpui::test]
fn a_confirmed_skill_with_files_keeps_its_weight(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let big = "line\n".repeat(30_000);
    let echo = format!(
        "<skill name=\"docs\" location=\"/x\">\n{big}\n</skill>\n\nlook\n\nAttached files:\n- a.pdf"
    );
    view.update(cx, |view, cx| {
        // A running shell item before the confirmed row: finishing it (as a
        // real shell reply does) dirties from index 0, re-deriving the
        // confirmed item at index 1 without resetting the transcript.
        let shell = view.transcript.start_shell("!build".into());
        view.live.expect_reply(
            "/skill:docs look\n\nAttached files:\n- a.pdf",
            Vec::new(),
            1,
            true,
        );
        push_user(view, &echo);
        view.sync_view(cx);
        let first = view.list.weight(1).unwrap();
        assert!(first < 20., "{first}");
        view.live.reply_failed();
        view.transcript.finish_shell(shell, Some(0), None);
        view.sync_view(cx);
        assert_eq!(view.list.weight(1), Some(first));
    });
}

/// S3 (R3-006): Copy and the skill row, clicked on a confirmed live
/// invocation, copy the command and expand the body.
#[gpui::test]
fn a_confirmed_skill_row_copies_its_command_and_expands(cx: &mut TestAppContext) {
    let (view, cx) = rooted_tab(cx);
    view.update(cx, |view, cx| {
        view.live.expect_reply(
            "/skill:docs look\n\nAttached files:\n- a.pdf",
            Vec::new(),
            0,
            true,
        );
        push_user(view, &format!("{ECHO}\n\nAttached files:\n- a.pdf"));
        view.sync_view(cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!drawn(cx, "skill-body-0"));
    click(cx, "fold:docs");
    assert!(drawn(cx, "skill-body-0"), "the skill row expands the body");
    let bounds = cx.debug_bounds("user-text-0").expect("the typed args");
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    click(cx, "copy-message-0");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("/skill:docs look".into())
    );
}

/// S1: a confirmed live skill row weighs by its visible content, not its
/// hidden body; the same wrapper unconfirmed weighs as ordinary text.
#[gpui::test]
fn confirmed_skill_rows_weigh_independent_of_body(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let echo =
        |body: &str| format!("<skill name=\"docs\" location=\"/x\">\n{body}\n</skill>\n\nlook");
    view.update(cx, |view, cx| {
        let big = "line\n".repeat(30_000);
        let rows = [
            (echo("short"), true),
            (echo(&big), true),
            (echo(&big), false),
        ];
        for (ix, (text, confirmed)) in rows.into_iter().enumerate() {
            if confirmed {
                view.live
                    .expect_reply("/skill:docs look", Vec::new(), ix, true);
            }
            view.transcript.apply(&serde_json::json!({
                "type": "message_start",
                "message": {"role": "user", "content": text},
            }));
            view.sync_view(cx);
            view.live.reply_failed();
        }
        let weight = |ix| view.list.weight(ix).unwrap();
        assert_eq!(weight(0), weight(1));
        assert!(weight(2) > weight(1) * 2.);
        // Re-deriving a later item keeps the earlier confirmation.
        view.transcript.apply(&serde_json::json!({
            "type": "message_start",
            "message": {"role": "user", "content": "x"},
        }));
        view.sync_view(cx);
        assert_eq!(view.list.weight(1), view.list.weight(0));
    });
}

/// S2: a resumed wrapper is ordinary text in history.
#[gpui::test]
fn history_recall_keeps_resumed_skill_text(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let block = "<skill name=\"docs\" location=\"/x/SKILL.md\">\nLoaded body.\n</skill>";
    view.update(cx, |view, _| {
        for text in [format!("{block}\n\nsummarize"), block.to_string()] {
            view.transcript
                .items
                .push(gentle_core::transcript::Item::User {
                    text,
                    images: Vec::new(),
                });
        }
        view.seed_prompt_history();
    });
    cx.update(|window, cx| {
        let composer = view.read(cx).composer.clone();
        composer.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_value("draft", window, cx);
        });
    });
    let composer = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        view.read_with(cx, |view, cx| view.composer.read(cx).value().to_string())
    };
    cx.simulate_keystrokes("up");
    assert_eq!(composer(cx), block);
    cx.simulate_keystrokes("up up up"); // Cross the three-line wrapper, then recall the older entry.
    assert_eq!(composer(cx), format!("{block}\n\nsummarize"));
}

/// ↑ and ↓ in the composer walk the prompts sent before and come back to
/// the draft; inside a multi-line prompt ↑ moves the cursor first.
#[gpui::test]
fn arrows_recall_sent_prompts_and_return_to_the_draft(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, _| {
        view.prompt_history.record("first");
        view.prompt_history.record("second\nline two");
    });
    cx.update(|window, cx| {
        let composer = view.read(cx).composer.clone();
        composer.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_value("draft", window, cx);
        });
    });
    let composer = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        view.read_with(cx, |view, cx| view.composer.read(cx).value().to_string())
    };
    assert_eq!(composer(cx), "draft");

    cx.simulate_keystrokes("up");
    assert_eq!(composer(cx), "second\nline two");
    // The cursor sits at the end, on the second line: ↑ moves it up first.
    cx.simulate_keystrokes("up");
    assert_eq!(composer(cx), "second\nline two");
    cx.simulate_keystrokes("up");
    assert_eq!(composer(cx), "first");
    cx.simulate_keystrokes("up");
    assert_eq!(composer(cx), "first", "nothing older than the oldest");
    cx.simulate_keystrokes("down");
    assert_eq!(composer(cx), "second\nline two");
    cx.simulate_keystrokes("down");
    assert_eq!(composer(cx), "draft");
}

/// Esc closes what is open first; with nothing open it stops the running
/// turn, unless it comes right after an Esc that closed something.
#[gpui::test]
fn escape_closes_first_then_stops_the_turn(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let escape = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.abort(&super::Abort, window, cx));
        });
    };
    let stopping = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.live.stopping);
    view.update(cx, |view, cx| {
        view.transcript.running = true;
        view.sync_view(cx);
        view.agents_panel.open = true;
    });
    assert!(view.read_with(cx, |view, _| view.turn_since().is_some()));

    escape(cx);
    assert!(view.read_with(cx, |view, _| !view.agents_panel.open));
    assert_eq!(stopping(cx), None, "the first Esc only closed the panel");
    escape(cx);
    assert_eq!(stopping(cx), None, "a quick second Esc doesn't stop");

    view.update(cx, |view, _| view.live.escape_closed = None);
    escape(cx);
    assert_eq!(stopping(cx), None, "one Esc only arms the stop");
    assert!(view.read_with(cx, |view, _| view.live.escape_stop.armed().is_some()));
    escape(cx);
    let turn = view.read_with(cx, |view, _| view.turn_since());
    assert_eq!(stopping(cx), turn, "a second Esc stops the turn");
}

/// A key between the two Esc presses starts over: the next Esc only arms.
#[gpui::test]
fn another_key_between_escapes_starts_over(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let escape = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.abort(&super::Abort, window, cx));
        });
    };
    let stopping = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.live.stopping);
    view.update(cx, |view, cx| {
        view.transcript.running = true;
        view.sync_view(cx);
    });
    escape(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.interrupt_key(&gpui::Keystroke::parse("a").unwrap(), window, cx);
        });
    });
    escape(cx);
    assert_eq!(stopping(cx), None, "the key in between disarmed the stop");
    escape(cx);
    assert!(stopping(cx).is_some());
}

/// Counts the tab's requests to close its pane; they count while the
/// subscription lives.
fn close_requests(
    view: &Entity<SessionView>,
    cx: &mut VisualTestContext,
) -> (Rc<RefCell<usize>>, Subscription) {
    let count: Rc<RefCell<usize>> = Rc::default();
    let seen = count.clone();
    let subscription = cx.cx.update(|cx| {
        cx.subscribe(view, move |_, event: &super::SessionEvent, _| {
            if matches!(event, super::SessionEvent::CloseRequested) {
                *seen.borrow_mut() += 1;
            }
        })
    });
    (count, subscription)
}

/// Lets go of Ctrl+C: the next press is a new one, not a key repeat.
fn release_ctrl_c(cx: &mut VisualTestContext) {
    cx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("ctrl-c").unwrap(),
    });
}

/// Two Ctrl+C on the idle agent ask the window to close its pane, sending
/// nothing and leaving the draft alone; a held key or any other key between
/// the presses starts over.
#[gpui::test]
fn double_ctrl_c_on_the_idle_agent_closes_its_pane(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let (closes, _subscription) = close_requests(&view, cx);
    let armed = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.live.double_interrupt.armed().is_some())
    };
    type_in_composer(&view, cx, "exit");

    cx.simulate_keystrokes("ctrl-c");
    assert!(armed(cx), "the first press shows the hint");
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(*closes.borrow(), 0, "a key repeat never closes");
    assert!(!armed(cx), "and drops the first press");
    release_ctrl_c(cx);

    cx.simulate_keystrokes("ctrl-c");
    release_ctrl_c(cx);
    cx.simulate_keystrokes("left");
    assert!(!armed(cx), "another key starts over");
    cx.simulate_keystrokes("ctrl-c");
    assert!(armed(cx));
    release_ctrl_c(cx);
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(*closes.borrow(), 1, "the second press closes");
    assert!(!armed(cx));
    assert_eq!(composer_text(&view, cx), "exit");
    assert_eq!(sent_prompts(&view, cx), 0);
}

/// Ctrl+C while a turn runs stops it, as Esc does, and never arms the close:
/// the next press, the agent idle again, only shows the hint.
#[gpui::test]
fn ctrl_c_while_a_turn_runs_only_stops_it(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let (closes, _subscription) = close_requests(&view, cx);
    type_in_composer(&view, cx, "");
    view.update(cx, |view, cx| {
        view.transcript.running = true;
        view.sync_view(cx);
    });

    cx.simulate_keystrokes("ctrl-c");
    let (stopping, turn, armed) = view.read_with(cx, |view, _| {
        (
            view.live.stopping,
            view.turn_since(),
            view.live.double_interrupt.armed(),
        )
    });
    assert!(turn.is_some());
    assert_eq!(stopping, turn, "the press stops the turn");
    assert_eq!(armed, None, "and doesn't arm the close");

    release_ctrl_c(cx);
    view.update(cx, |view, cx| {
        view.transcript.running = false;
        view.sync_view(cx);
    });
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(*closes.borrow(), 0);
    assert!(view.read_with(cx, |view, _| view.live.double_interrupt.armed().is_some()));
}

/// Off macOS Ctrl+C is also Copy: with text selected it copies and isn't a
/// press. On macOS (⌘C copies) it is a press all the same.
#[gpui::test]
fn ctrl_c_with_text_selected_copies_off_macos(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    type_in_composer(&view, cx, "exit");
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    cx.update(|_, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("sentinel".into()))
    });

    cx.simulate_keystrokes("ctrl-c");
    let armed = view.read_with(cx, |view, _| view.live.double_interrupt.armed().is_some());
    let clipboard = cx.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    });
    if cfg!(target_os = "macos") {
        assert!(armed);
        assert_eq!(clipboard, "sentinel");
    } else {
        assert!(!armed, "copying isn't a press");
        assert_eq!(clipboard, "exit");
    }
}

/// Moving an agent to another folder asks first only when that would lose
/// something: what was said, a running turn or a conversation about to resume.
#[gpui::test]
fn has_conversation_counts_turns_and_pending_resumes(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let has = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.has_conversation());
    assert!(!has(cx), "a fresh tab has nothing to lose");

    view.update(cx, |view, _| view.transcript.running = true);
    assert!(has(cx), "a running turn counts");

    view.update(cx, |view, _| {
        view.transcript.running = false;
        view.backend.pending_session = Some("saved.jsonl".into());
    });
    assert!(has(cx), "a conversation waiting to be resumed counts");
}

/// Changing folder starts fresh: a conversation waiting to be resumed is
/// dropped instead of resuming in the new folder.
#[gpui::test]
fn change_cwd_drops_a_pending_resume(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    // Not started yet: the next start would resume it (`--session`).
    view.update(cx, |view, _| {
        view.backend.started = false;
        view.backend.pending_session = Some("saved.jsonl".into());
    });
    let folder = std::env::temp_dir().join("elsewhere");
    view.update_in(cx, |view, window, cx| {
        view.change_cwd(folder.clone(), window, cx)
    });
    view.read_with(cx, |view, _| {
        assert_eq!(view.cwd(), &folder);
        assert!(view.backend.pending_session.is_none());
        assert!(!view.has_conversation());
    });
}

// ── The drop target (S10) ──────────────────────────────────────────────────

/// The drawn bounds of `selector`, after a frame.
fn bounds(
    cx: &mut VisualTestContext,
    selector: &'static str,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.run_until_parked();
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("nothing drawn as {selector}"))
}

/// A tab's attached file paths.
fn files(view: &Entity<SessionView>, cx: &mut VisualTestContext) -> Vec<std::path::PathBuf> {
    view.read_with(cx, |view, _| {
        view.files.iter().map(|file| file.path.clone()).collect()
    })
}

/// S10: files dragged over the tab veil it — one layer over the conversation
/// and the composer, icon and words in the middle — the drop attaches them and
/// takes the veil down, and a drag that leaves the tab (or ends without
/// dropping) leaves no veil behind. Nothing about the veil stops the drop.
#[gpui::test]
fn a_file_drag_veils_the_tab_and_the_drop_attaches(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let dir = std::env::temp_dir().join(format!("gs-drop-veil-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("report.pdf");
    std::fs::write(&report, b"%PDF-1.7\n").unwrap();
    let dragged = || gpui_kit::ExternalPaths(vec![report.clone()].into());

    let pane = bounds(cx, super::view::DROP_TARGET);
    cx.simulate_event(FileDropEvent::Entered {
        position: pane.center(),
        paths: dragged(),
    });
    let veil = bounds(cx, super::view::DROP_VEIL);
    assert_eq!(
        (veil.origin, veil.size),
        (pane.origin, pane.size),
        "the veil covers the whole tab, the composer included"
    );

    // A drag that leaves the window takes the veil with it.
    cx.simulate_event(FileDropEvent::Exited);
    assert!(
        cx.debug_bounds(super::view::DROP_VEIL).is_none(),
        "no veil once the drag leaves"
    );

    // A drag that moves off the tab, the window still there, clears it too.
    cx.simulate_event(FileDropEvent::Entered {
        position: pane.center(),
        paths: dragged(),
    });
    assert!(cx.debug_bounds(super::view::DROP_VEIL).is_some());
    cx.simulate_event(FileDropEvent::Pending {
        position: point(pane.origin.x + pane.size.width + px(200.), pane.center().y),
    });
    assert!(
        cx.debug_bounds(super::view::DROP_VEIL).is_none(),
        "a drag off the tab takes the veil with it"
    );
    cx.simulate_event(FileDropEvent::Ended);

    // Dropped on the tab: attached, and the veil goes with the drop.
    cx.simulate_event(FileDropEvent::Entered {
        position: pane.center(),
        paths: dragged(),
    });
    assert!(cx.debug_bounds(super::view::DROP_VEIL).is_some());
    cx.simulate_event(FileDropEvent::Submit {
        position: pane.center(),
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds(super::view::DROP_VEIL).is_none(),
        "the veil goes once the files are dropped"
    );
    assert_eq!(files(&view, cx), vec![report], "the drop attached the file");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A tab beside sources of file-tree drags, as the tree's rows are: these
/// tests start the drag there and land it on the tab.
struct DragHost {
    tab: Entity<SessionView>,
    file: FileDrag,
    folder: FileDrag,
}

impl Render for DragHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .child(
                v_flex()
                    .w(px(120.))
                    .h_full()
                    .child(drag_row("file-tree-like-file", self.file.clone()))
                    .child(drag_row("file-tree-like-folder", self.folder.clone())),
            )
            .child(div().flex_1().h_full().child(self.tab.clone()))
    }
}

/// A row that drags `drag`, as the tree's own rows do.
fn drag_row(selector: &'static str, drag: FileDrag) -> impl IntoElement {
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .h(px(24.))
        .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
}

/// A window with the tab beside a file row and a folder row it can be dragged
/// from.
fn drag_host(
    cx: &mut TestAppContext,
    file: std::path::PathBuf,
    folder: std::path::PathBuf,
) -> (Entity<DragHost>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let cwd = std::env::temp_dir();
    let mut built = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let tab = cx.new(|cx| {
            let mut tab = SessionView::new(cwd, None, window, cx, false);
            tab.backend.started = true;
            tab
        });
        let host = cx.new(|_| DragHost {
            tab,
            file: FileDrag::new(file, "report.pdf", false),
            folder: FileDrag::new(folder, "notes", true),
        });
        built = Some(host.clone());
        // The window's root, so a warning (a refused folder) can be shown.
        gpui_kit::base::Root::new(host, window, cx)
    });
    (built.expect("the drag host was built"), cx)
}

/// Drag from the row drawn as `from` toward the middle of the tab, in steps,
/// as a hand would; the caller lets go (a `mouse_up` on the target).
fn drag_onto_the_tab(cx: &mut VisualTestContext, from: &'static str) {
    let start = bounds(cx, from).center();
    let to = bounds(cx, super::view::DROP_TARGET).center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    for step in 1..=6 {
        let t = step as f32 / 6.;
        let at = point(
            start.x + (to.x - start.x) * t,
            start.y + (to.y - start.y) * t,
        );
        cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
        cx.run_until_parked();
    }
}

/// S12: a file dragged out of the tree onto the tab raises the same veil a
/// drag from Finder does and attaches like it; a folder row adds no card:
/// its path is written into the prompt at the caret instead.
#[gpui::test]
fn dragging_a_file_out_of_the_tree_attaches_it(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("gs-tree-drag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("report.pdf");
    std::fs::write(&report, b"%PDF-1.7\n").unwrap();
    let notes = dir.join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    let (host, cx) = drag_host(cx, report.clone(), notes);

    drag_onto_the_tab(cx, "file-tree-like-file");
    assert!(
        cx.debug_bounds(super::view::DROP_VEIL).is_some(),
        "the tree's drag raises the tab's veil"
    );
    let target = bounds(cx, super::view::DROP_TARGET).center();
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(
        cx.debug_bounds(super::view::DROP_VEIL).is_none(),
        "the veil goes with the drop"
    );
    let tab = host.read_with(cx, |host, _| host.tab.clone());
    assert_eq!(
        files(&tab, cx),
        vec![report],
        "dropping the dragged file attached it"
    );

    drag_onto_the_tab(cx, "file-tree-like-folder");
    assert!(
        cx.debug_bounds(super::view::DROP_VEIL).is_some(),
        "the folder drag raises it too"
    );
    let target = bounds(cx, super::view::DROP_TARGET).center();
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        files(&tab, cx),
        vec![dir.join("report.pdf")],
        "a folder adds no card"
    );
    let text = composer_text(&tab, cx);
    assert!(
        text.trim_end().ends_with("notes") && text.ends_with(' '),
        "the folder's path is written into the prompt, then a space: {text:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

// ── The `/` menu (S2, S3) ──────────────────────────────────────────────────

/// A tab whose `/` menu offers `names`, and the screens it asked its window
/// to open, in order.
struct SlashTab {
    view: Entity<SessionView>,
    screens: Rc<RefCell<Vec<Screen>>>,
    _opened: Subscription,
}

impl SlashTab {
    /// The screens the window was asked to open.
    fn opened(&self) -> Vec<Screen> {
        self.screens.borrow().clone()
    }
}

fn slash_tab<'a>(
    names: &[&str],
    cx: &'a mut TestAppContext,
) -> (SlashTab, &'a mut VisualTestContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, _| {
        view.commands = names
            .iter()
            .map(|name| ((*name).to_string(), format!("what /{name} does")))
            .collect();
    });
    let screens: Rc<RefCell<Vec<Screen>>> = Rc::default();
    let opened = screens.clone();
    let opened = cx.cx.update(|cx| {
        cx.subscribe(&view, move |_, event: &super::SessionEvent, _| {
            if let super::SessionEvent::OpenScreen(screen) = event {
                opened.borrow_mut().push(*screen);
            }
        })
    });
    (
        SlashTab {
            view,
            screens,
            _opened: opened,
        },
        cx,
    )
}

/// Put `text` in the composer as typing it leaves it: focused, with the `/`
/// menu up for it.
fn type_in_composer(view: &Entity<SessionView>, cx: &mut VisualTestContext, text: &str) {
    let end = text.chars().map(char::len_utf16).sum::<usize>() as u32;
    cx.update(|window, cx| {
        let composer = view.read(cx).composer.clone();
        composer.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_value(text, window, cx);
            state.set_cursor_position(Position::new(0, end), window, cx);
        });
    });
    cx.run_until_parked();
}

/// The prompts the conversation holds: what a send would have added.
fn sent_prompts(view: &Entity<SessionView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, _| {
        view.transcript
            .items
            .iter()
            .filter(|item| matches!(item, gentle_core::transcript::Item::User { .. }))
            .count()
    })
}

/// The composer's inline tokens as `(id, text, range)`.
fn composer_tokens(
    view: &Entity<SessionView>,
    cx: &mut VisualTestContext,
) -> Vec<(String, String, std::ops::Range<usize>)> {
    view.read_with(cx, |view, cx| {
        view.composer
            .read(cx)
            .tokens()
            .iter()
            .map(|span| {
                (
                    span.token().id().to_string(),
                    span.token().text().to_string(),
                    span.range(),
                )
            })
            .collect()
    })
}

/// S2: one Enter on the highlighted command opens its screen, as sending the
/// command does: it neither fills the text in to wait for a second press nor
/// sends anything twice. Tab still only fills it in.
#[gpui::test]
fn enter_opens_a_highlighted_native_screen_once(cx: &mut TestAppContext) {
    let (tab, cx) = slash_tab(&["skill:architecture-docs", "gentle:profiles"], cx);
    type_in_composer(&tab.view, cx, "/gentle:pro");

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert_eq!(
        tab.opened(),
        vec![Screen::Profiles],
        "one press opens the screen, once"
    );
    assert_eq!(
        composer_text(&tab.view, cx),
        "",
        "the command left the composer, as a sent one does"
    );
    assert_eq!(sent_prompts(&tab.view, cx), 0, "nothing was sent to Pi");
    assert!(
        tab.view.read_with(cx, |view, cx| !view.slash_menu_open(cx)),
        "the menu is gone with the text"
    );

    // The screen is open and the composer is empty: another Enter sends
    // nothing more, so one press can never dispatch twice.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(tab.opened(), vec![Screen::Profiles], "and only once");
}

/// S2: Tab completes a command with a native screen without opening it, and
/// Enter fills in a command that has none (a built-in runs on the next
/// press, as before).
#[gpui::test]
fn tab_completes_without_opening_and_other_commands_still_only_fill_in(cx: &mut TestAppContext) {
    let (tab, cx) = slash_tab(&["gentle:profiles"], cx);
    type_in_composer(&tab.view, cx, "/gentle:pro");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(composer_text(&tab.view, cx), "/gentle:profiles ");
    assert!(tab.opened().is_empty(), "Tab completes, it does not open");

    type_in_composer(&tab.view, cx, "/comp");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        composer_text(&tab.view, cx),
        "/compact ",
        "a built-in is filled in, not run"
    );
    assert!(tab.opened().is_empty());
    assert_eq!(sent_prompts(&tab.view, cx), 0);
}

/// S2: a command typed in full still opens its screen on one Enter, as it did.
#[gpui::test]
fn a_command_typed_in_full_still_opens_on_enter(cx: &mut TestAppContext) {
    let (tab, cx) = slash_tab(&["gentle:profiles"], cx);
    type_in_composer(&tab.view, cx, "/gentle:profiles");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(tab.opened(), vec![Screen::Profiles]);
    assert_eq!(composer_text(&tab.view, cx), "");
}

/// S3: picking a skill leaves its own `/skill:name` in the prompt as one
/// inline reference marked for the composer, the caret after it for the
/// instructions; nothing opens and nothing is sent.
#[gpui::test]
fn picking_a_skill_inserts_its_reference_and_waits_for_instructions(cx: &mut TestAppContext) {
    let (tab, cx) = slash_tab(&["skill:architecture-docs", "gentle:profiles"], cx);
    type_in_composer(&tab.view, cx, "/skill:arch");

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert_eq!(composer_text(&tab.view, cx), "/skill:architecture-docs ");
    assert_eq!(
        composer_tokens(&tab.view, cx),
        vec![(
            "skill-reference".to_string(),
            "/skill:architecture-docs".to_string(),
            0.."/skill:architecture-docs".len(),
        )],
        "the command itself, kept as one marked reference"
    );
    let cursor = tab
        .view
        .read_with(cx, |view, cx| view.composer.read(cx).cursor());
    assert_eq!(
        cursor,
        "/skill:architecture-docs ".len(),
        "the caret waits where the instructions go"
    );
    assert!(tab.opened().is_empty(), "a skill opens nothing");
    assert_eq!(sent_prompts(&tab.view, cx), 0, "and nothing is sent");
    assert!(tab.view.read_with(cx, |view, cx| !view.slash_menu_open(cx)));

    // Typed at the caret: the instructions follow the reference, which stays
    // one reference in the prompt.
    tab.view.update_in(cx, |view, window, cx| {
        view.composer.update(cx, |state, cx| {
            state.replace("summarize the ADRs", window, cx)
        });
    });
    cx.run_until_parked();
    assert_eq!(
        composer_text(&tab.view, cx),
        "/skill:architecture-docs summarize the ADRs"
    );
    assert_eq!(composer_tokens(&tab.view, cx).len(), 1);
}

/// S2 and S3: a click on a row does what Enter on it does, so the pointer and
/// the keyboard leave the composer in the same state.
#[gpui::test]
fn clicking_a_row_does_what_enter_does(cx: &mut TestAppContext) {
    let (tab, cx) = slash_tab(&["skill:architecture-docs", "gentle:profiles"], cx);

    type_in_composer(&tab.view, cx, "/skill:arch");
    let row = bounds(cx, "slash-command-0").center();
    cx.simulate_mouse_down(row, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(row, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(composer_text(&tab.view, cx), "/skill:architecture-docs ");
    assert_eq!(composer_tokens(&tab.view, cx).len(), 1);
    assert!(tab.opened().is_empty());

    type_in_composer(&tab.view, cx, "/gentle:pro");
    let row = bounds(cx, "slash-command-0").center();
    cx.simulate_mouse_down(row, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(row, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(tab.opened(), vec![Screen::Profiles]);
    assert_eq!(composer_text(&tab.view, cx), "");
}

/// S3: a pick replaces only the `/query` at the caret — `/skill:arch`, or the
/// `/arch` the menu matched by name — leaving the prose and a paste's chip
/// around it; with no query at the caret nothing is picked.
#[gpui::test]
fn picking_a_skill_replaces_only_the_query_at_the_caret(cx: &mut TestAppContext) {
    let (tab, cx) = slash_tab(&["skill:architecture-docs"], cx);
    let item = gpui_kit::ClipboardItem::new_string("fn main() {}\n".repeat(8));
    let (prefix, rest, keep) = ("[Pasted text #1] ", "keep /skill:arch and this", "keep ");
    let name = "/skill:architecture-docs";
    let caret = format!("{prefix}{keep}/skill:arch").len() as u32;
    tab.view.update_in(cx, |view, window, cx| {
        view.paste_clipboard(&item, window, cx);
        view.composer.update(cx, |state, cx| {
            state.replace(rest, window, cx);
            state.set_cursor_position(Position::new(0, caret), window, cx)
        });
        view.insert_skill_reference("skill:architecture-docs", window, cx);
    });
    let picked = format!("{prefix}{keep}{name} and this");
    assert_eq!(composer_text(&tab.view, cx), picked);
    let (tokens, start) = (composer_tokens(&tab.view, cx), prefix.len() + keep.len());
    assert_eq!(tokens.len(), 2, "the paste's chip and the skill's");
    assert_eq!(tokens[0].0, "pasted-text");
    assert_eq!(tokens[1].0, "skill-reference");
    assert_eq!(tokens[1].1, name);
    assert_eq!(tokens[1].2, start..start + name.len());
    // No query at the caret: nothing is picked.
    type_in_composer(&tab.view, cx, "draft");
    tab.view.update_in(cx, |view, window, cx| {
        view.insert_skill_reference("skill:docs", window, cx)
    });
    assert_eq!(composer_text(&tab.view, cx), "draft");
    type_in_composer(&tab.view, cx, "/arch");
    cx.simulate_keystrokes("enter");
    let completed = format!("{name} ");
    assert_eq!(composer_text(&tab.view, cx), completed);
    assert_eq!(composer_tokens(&tab.view, cx).len(), 1);
}

/// S3: the reference keeps its marking when the composer is rebuilt from its
/// text — removing a paste card takes that chip out and leaves the skill's.
#[gpui::test]
fn removing_a_paste_card_keeps_the_skill_reference_marked(cx: &mut TestAppContext) {
    let (tab, cx) = slash_tab(&["skill:architecture-docs"], cx);
    type_in_composer(&tab.view, cx, "/skill:arch");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    let item = gpui_kit::ClipboardItem::new_string("fn main() {}\n".repeat(8));
    tab.view.update_in(cx, |view, window, cx| {
        view.paste_clipboard(&item, window, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        composer_text(&tab.view, cx),
        "/skill:architecture-docs [Pasted text #1] "
    );

    tab.view
        .update_in(cx, |view, window, cx| view.remove_pasted(0, window, cx));
    cx.run_until_parked();
    assert_eq!(
        composer_text(&tab.view, cx),
        "/skill:architecture-docs ",
        "the paste's card and token went"
    );
    assert_eq!(
        composer_tokens(&tab.view, cx),
        vec![(
            "skill-reference".to_string(),
            "/skill:architecture-docs".to_string(),
            0.."/skill:architecture-docs".len(),
        )],
        "the skill keeps its marking through the rebuild"
    );
}

/// S3: a prompt recalled with ↑ keeps the marking of the skill it invokes,
/// and leaves a lookalike the backend never listed as plain text.
#[gpui::test]
fn a_recalled_prompt_keeps_its_skill_reference_marked(cx: &mut TestAppContext) {
    let (tab, cx) = slash_tab(&["skill:architecture-docs"], cx);
    tab.view.update(cx, |view, _| {
        view.prompt_history
            .record("/skill:architecture-docs summarize the ADRs");
    });
    type_in_composer(&tab.view, cx, "draft");

    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(
        composer_text(&tab.view, cx),
        "/skill:architecture-docs summarize the ADRs"
    );
    assert_eq!(
        composer_tokens(&tab.view, cx),
        vec![(
            "skill-reference".to_string(),
            "/skill:architecture-docs".to_string(),
            0.."/skill:architecture-docs".len(),
        )],
        "the recalled command is still the known skill's reference"
    );
}

/// S3: a command that only looks like a skill stays plain — one the backend
/// never listed, a listed one with more letters after it, and one glued to
/// the word before it.
#[gpui::test]
fn lookalike_commands_stay_plain_through_a_rebuild(cx: &mut TestAppContext) {
    let (tab, cx) = slash_tab(&["skill:architecture-docs"], cx);
    for prompt in [
        "/skill:unknown-thing summarize",
        "/skill:architecture-docsx summarize",
        "see/skill:architecture-docs",
        "/skills:architecture-docs",
    ] {
        tab.view.update(cx, |view, _| {
            view.prompt_history.record(prompt);
        });
        type_in_composer(&tab.view, cx, "draft");
        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        assert_eq!(composer_text(&tab.view, cx), prompt);
        assert!(
            composer_tokens(&tab.view, cx).is_empty(),
            "{prompt} is no known skill's reference"
        );
        // Back to the draft, ready for the next prompt.
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert_eq!(composer_text(&tab.view, cx), "draft");
    }
}

/// A long paste keeps its own `#N` chip (the token the skill reference shares
/// the renderer with) and still goes out expanded.
#[gpui::test]
fn a_long_paste_keeps_its_chip(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let pasted = "fn main() {}\n".repeat(8);
    let item = gpui_kit::ClipboardItem::new_string(pasted);
    let kept = view.update_in(cx, |view, window, cx| {
        view.paste_clipboard(&item, window, cx)
    });
    cx.run_until_parked();
    assert!(kept, "eight lines are a long paste");
    assert_eq!(composer_text(&view, cx), "[Pasted text #1] ");
    assert_eq!(
        composer_tokens(&view, cx),
        vec![(
            "pasted-text".to_string(),
            "[Pasted text #1]".to_string(),
            0.."[Pasted text #1]".len(),
        )]
    );
}

/// A quoted selection is a `quote` chip on a line of its own, sent as a
/// blockquote, and its card takes the chip away like a paste's.
#[gpui::test]
fn a_quoted_selection_is_a_chip_on_its_own_line(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    type_in_composer(&view, cx, "see");
    view.update_in(cx, |view, window, cx| {
        view.quote_selection("  ", window, cx);
        view.quote_selection("first\nsecond", window, cx);
    });
    cx.run_until_parked();
    assert_eq!(composer_text(&view, cx), "see\n[Pasted text #1]\n");
    let start = "see\n".len();
    assert_eq!(
        composer_tokens(&view, cx),
        vec![(
            "quote".to_string(),
            "[Pasted text #1]".to_string(),
            start..start + "[Pasted text #1]".len(),
        )]
    );
    view.read_with(cx, |view, _| {
        assert_eq!(view.pasted.len(), 1, "a blank selection quotes nothing");
        assert_eq!(view.pasted[0].text, "> first\n> second\n");
    });

    view.update_in(cx, |view, window, cx| view.remove_pasted(0, window, cx));
    cx.run_until_parked();
    assert_eq!(composer_text(&view, cx), "see\n");
    assert!(composer_tokens(&view, cx).is_empty());
}

/// S4: a sent quote is its selection with `> ` before every line.
#[cfg(unix)]
#[gpui::test]
fn a_quote_sends_every_line_with_the_markdown_prefix(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    type_in_composer(&view, cx, "see");
    view.update_in(cx, |view, window, cx| {
        view.quote_selection("\n  first  \n\nsecond  \n\n", window, cx);
        view.submit(window, cx);
    });
    backend.settle(&view, cx, |commands| commands.iter().any(|s| s == "prompt"));
    let log = std::fs::read_to_string(&backend.log).unwrap();
    backend.stop(&view, cx);
    let prompt = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|command| command["type"] == "prompt")
        .unwrap();
    assert_eq!(prompt["message"], "see\n>   first  \n> \n> second  \n");
}

/// A stand-in for `gentle-shell --mode rpc`: it appends every command it
/// reads to the file named by its first argument and answers each with
/// success; `get_messages` returns a conversation of one user message and
/// `get_available_models` one model. While `gate` exists in its folder,
/// `new_session` waits; `cancel` and `fail` there choose its answer.
#[cfg(unix)]
const FAKE_BACKEND: &str = r#"while IFS= read -r line; do
  printf '%s\n' "$line" >> "$1"
  id=$(printf '%s' "$line" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
  case "$line" in
    *'"type":"new_session"'*)
      while [ -e "${1%/*}/gate" ]; do sleep 0.01; done
      data='{}'
      if [ -e "${1%/*}/cancel" ]; then data='{"cancelled":true}'; fi
      if [ -e "${1%/*}/fail" ]; then
        printf '{"type":"response","id":"%s","success":false,"error":"refused"}\n' "$id"
        continue
      fi ;;
    *'"type":"get_messages"'*) data='{"messages":[{"role":"user","content":"hello"}]}' ;;
    *'"type":"get_available_models"'*) data='{"models":[{"provider":"anthropic","id":"claude","name":"Claude"}]}' ;;
    *'"level":"refused"'*|*'"modelId":"refused"'*)
      printf '{"type":"response","id":"%s","success":false,"error":"refused"}\n' "$id"
      continue ;;
    *'"type":"get_commands"'*)
      if [ -e "${1%/*}/osdy" ]; then
        data='{"commands":[{"name":"osdy-profile","source":"extension"},{"name":"osdy-usage","source":"extension"}]}'
      else
        data='{}'
      fi ;;
    *'"message":"/osdy-profile Refused'*) data='{"disposition":"unhandled"}' ;;
    *'"message":"/osdy-profile Waits'*) continue ;;
    *'"message":"/osdy-'*|*review_mode*) data='{"disposition":"handled"}' ;;
    *) data='{}' ;;
  esac
  printf '{"type":"response","id":"%s","success":true,"data":%s}\n' "$id" "$data"
done"#;

#[cfg(unix)]
#[gpui::test]
fn a_crashed_agent_relaunches_on_the_same_conversation(cx: &mut TestAppContext) {
    use gentle_core::transcript::{Block, Item};
    use std::{fs, os::unix::fs::PermissionsExt as _, path::PathBuf, time::Duration};

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let dir = Fixture(std::env::temp_dir().join(format!(
        "gs-agent-relaunch-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    )));
    fs::create_dir(&dir.0).unwrap();
    let launcher = dir.0.join("gentle-shell");
    let saved = dir.0.join("saved conversation.jsonl");
    fs::write(&saved, "").unwrap();
    fs::write(
        dir.0.join("state.json"),
        json!({"sessionFile": saved}).to_string(),
    )
    .unwrap();
    fs::write(
        &launcher,
        r#"#!/bin/sh
case " $* " in
  *' --version '*) echo 'gentle-shell 9.9.9'; exit 0 ;;
  *' --mode rpc '*) ;;
  *) exit 1 ;;
esac
cd "${0%/*}" || exit 1
resumed=no
if [ -e launch-args ]; then resumed=yes; fi
printf '%s\n' launch "$@" >> launch-args
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
  case "$line" in
    *'"type":"get_state"'*) data=$(cat state.json) ;;
    *'"type":"get_messages"'*)
      if [ "$resumed" = yes ]; then
        i=0
        while [ ! -e release ]; do
          i=$((i + 1)); [ "$i" -gt 200 ] && exit 1
          sleep 0.05
        done
      fi
      data='{"messages":[{"role":"user","content":"keep this thread"},{"role":"assistant","content":[{"type":"text","text":"saved answer"}]}]}' ;;
    *'"type":"crash_fixture"'*) echo 'fixture crashed' >&2; exit 23 ;;
    *) data='{}' ;;
  esac
  printf '{"type":"response","id":"%s","success":true,"data":%s}\n' "$id" "$data"
done
"#,
    )
    .unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();

    cx.executor().allow_parking();
    let (view, cx) = tab(cx);
    view.update_in(cx, |view, window, cx| {
        view.cwd = dir.0.clone();
        view.runs_on = Some(gentle_core::backend::Backend::Command {
            prefix: vec![launcher.to_string_lossy().into_owned()],
        });
        view.backend.started = false;
        view.ensure_started(window, cx);
    });
    let wait = |cx: &mut VisualTestContext,
                step: &str,
                ready: &mut dyn FnMut(&mut VisualTestContext) -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if ready(cx) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "backend did not settle: {step}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let has_answer = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            matches!(view.transcript.items.as_slice(), [Item::User { .. }, Item::Assistant { blocks, .. }, ..]
                if matches!(blocks.as_slice(), [Block::Text(text)] if text == "saved answer"))
        })
    };
    // The user's message can be drawn before the answer; wait for both. The
    // fixture lists no Gentle Desktop command, so a warning notice may follow
    // the conversation at any point; only the conversation itself is checked.
    wait(cx, "initial conversation", &mut |cx| {
        view.read_with(cx, |view, _| view.session_file() == Some(saved.clone()))
            && user_texts(&view, cx) == ["keep this thread"]
            && has_answer(cx)
    });
    let args = || fs::read_to_string(dir.0.join("launch-args")).unwrap();
    let assert_answer = |cx: &mut VisualTestContext, step: &str| {
        let items = view.read_with(cx, |view, _| format!("{:?}", view.transcript.items));
        assert!(has_answer(cx), "{step}: {items}");
    };
    assert_answer(cx, "initial");
    assert_eq!(args().lines().filter(|arg| *arg == "launch").count(), 1);
    assert!(!args().lines().any(|arg| arg == "--session"));

    view.read_with(cx, |view, _| {
        drop(
            view.process()
                .unwrap()
                .request(json!({"type": "crash_fixture"})),
        );
    });
    wait(cx, "crash", &mut |cx| {
        view.read_with(cx, |view, _| {
            matches!(
                view.backend.status,
                super::state::BackendStatus::Exited(Some(23))
            )
        })
    });
    assert_eq!(
        view.read_with(cx, |view, _| view.session_file()),
        Some(saved.clone())
    );
    assert_eq!(user_texts(&view, cx), ["keep this thread"]);
    assert_eq!(args().lines().filter(|arg| *arg == "launch").count(), 1);
    assert!(
        drawn(cx, "agent-relaunch"),
        "a post-start crash offers to relaunch and resume"
    );
    click(cx, "agent-relaunch");
    // The fake writes its arguments a line at a time: wait for all of them.
    wait(cx, "relaunch", &mut |_| {
        args().lines().filter(|arg| *arg == "launch").count() == 2
            && args()
                .lines()
                .collect::<Vec<_>>()
                .windows(2)
                .any(|pair| pair == ["--session", saved.to_str().unwrap()])
    });
    assert!(
        drawn(cx, "user-text-0"),
        "the conversation stays drawn while relaunching"
    );
    assert_answer(cx, "relaunching");
    assert!(!drawn(cx, "agent-relaunch"));
    fs::write(dir.0.join("release"), "").unwrap();
    wait(cx, "resumed conversation", &mut |cx| {
        view.read_with(cx, |view, _| {
            view.resources().startup.unwrap().messages_ms.is_some()
        }) && has_answer(cx)
    });
    assert_eq!(user_texts(&view, cx), ["keep this thread"]);
    assert_answer(cx, "resumed");

    view.read_with(cx, |view, _| assert!(view.shutdown_backend()));
    wait(cx, "deliberate shutdown", &mut |cx| {
        view.read_with(cx, |view, _| !view.backend.is_ready())
    });
    assert!(
        !drawn(cx, "agent-relaunch"),
        "an intentional stop is not a crash"
    );
}

/// A tab whose backend is [`FAKE_BACKEND`]; its commands go to `log`.
#[cfg(unix)]
pub(in crate::features) struct Backend {
    dir: std::path::PathBuf,
    log: std::path::PathBuf,
    incoming: async_channel::Receiver<pi_rpc::Incoming>,
}

#[cfg(unix)]
impl Backend {
    pub(in crate::features) fn start(
        view: &Entity<SessionView>,
        cx: &mut VisualTestContext,
    ) -> Self {
        // The answers come from the process's reader thread.
        cx.executor().allow_parking();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "gs-fake-backend-{}-{nanos}-{next}",
            std::process::id()
        ));
        std::fs::create_dir(&dir).unwrap();
        let log = dir.join("commands.jsonl");
        let spec = pi_rpc::LaunchSpec {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                FAKE_BACKEND.into(),
                "sh".into(),
                log.to_string_lossy().into_owned(),
            ],
            cwd: dir.clone(),
            env: Vec::new(),
            launcher: "/bin/sh".into(),
            bundled: None,
        };
        let (process, incoming) = pi_rpc::PiProcess::spawn(&spec).expect("spawn the fake backend");
        view.update(cx, |view, _| {
            view.backend.status = super::state::BackendStatus::Ready(process);
        });
        Self { dir, log, incoming }
    }

    /// The `type` of every command the backend has read so far.
    fn read(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .map(|command| command["type"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    /// Run the tab until `ready` holds for what the backend has read, then
    /// every command sent before a marker, with the answers to all of them
    /// applied: the pipe keeps their order, so once the marker is answered
    /// nothing sent earlier is still on its way.
    fn settle(
        &self,
        view: &Entity<SessionView>,
        cx: &mut VisualTestContext,
        ready: impl Fn(&[String]) -> bool,
    ) -> Vec<String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !ready(&self.read()) {
            assert!(
                std::time::Instant::now() < deadline,
                "the backend never got there; it read {:?}",
                self.read()
            );
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let process = view
            .read_with(cx, |view, _| view.process())
            .expect("a backend");
        smol::block_on(process.request(json!({"type": "marker"}))).expect("the marker's answer");
        cx.run_until_parked();
        let mut read = self.read();
        let marker = read
            .iter()
            .position(|command| command == "marker")
            .expect("the marker");
        read.truncate(marker);
        read
    }

    /// Stop the process, wait until it has exited and remove its folder.
    pub(in crate::features) fn stop(self, view: &Entity<SessionView>, cx: &mut VisualTestContext) {
        let status = view.update(cx, |view, _| {
            std::mem::replace(
                &mut view.backend.status,
                super::state::BackendStatus::Exited(None),
            )
        });
        if let super::state::BackendStatus::Ready(process) = status {
            process.shutdown(std::time::Duration::ZERO);
        }
        while let Ok(incoming) = self.incoming.recv_blocking() {
            if matches!(incoming, pi_rpc::Incoming::Exited(_)) {
                break;
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(unix)]
#[gpui::test]
fn remote_controls_do_not_succeed_after_backend_shutdown(cx: &mut TestAppContext) {
    use gentle_core::remote::protocol::{ErrorCode, Reply};

    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    view.update(cx, |view, cx| {
        assert!(view.remote_ready());
        assert!(
            view.remote_prompt("hello from phone".into(), Vec::new(), &[], cx)
                .is_ok()
        );
    });
    assert_eq!(
        backend.settle(&view, cx, |read| read.contains(&"prompt".into())),
        ["prompt"]
    );
    let (ready, prompt, answer, queued) = view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(UiRequest {
                id: "req".into(),
                timeout: None,
                method: UiMethod::Confirm {
                    title: "Confirm".into(),
                    message: "Proceed?".into(),
                },
            })],
            window,
            cx,
        );
        assert!(view.shutdown_backend());
        let ready = view.remote_ready();
        let prompt = view.remote_prompt("not delivered".into(), Vec::new(), &[], cx);
        let answer = view.answer_dialog_by_id("req", Reply::Confirmed(true), window, cx);
        (
            ready,
            prompt,
            answer,
            view.extension
                .dialogs
                .front()
                .map(|dialog| dialog.id.clone()),
        )
    });
    backend.stop(&view, cx);
    assert_eq!(
        (ready, prompt.is_err(), answer, queued.as_deref()),
        (false, true, Err(ErrorCode::NotReady), Some("req"))
    );
}

/// The full commands of type `kind` the fake backend has read.
#[cfg(unix)]
fn commands(backend: &Backend, kind: &str) -> Vec<Value> {
    std::fs::read_to_string(&backend.log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|command| command["type"] == kind)
        .collect()
}

/// Two questions: look ahead, answer, go back to change the first, submit.
/// Nothing reaches Gentle Shell before Submit; then its next dialog is
/// answered without showing. A later unrelated dialog is a plain one.
#[cfg(unix)]
#[gpui::test]
fn questions_can_be_revisited_before_submitting(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let select = |id: &str, title: &str, options: &[&str], cx: &mut VisualTestContext| {
        let ask = pi_rpc::Incoming::Ui(UiRequest {
            id: id.into(),
            timeout: None,
            method: UiMethod::Select {
                title: title.into(),
                options: options.iter().map(|o| o.to_string()).collect(),
            },
        });
        view.update_in(cx, |view, window, cx| {
            view.handle_batch(vec![ask], window, cx)
        });
        cx.run_until_parked();
    };
    let page = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.questionnaire().map(|form| form.page()))
    };
    view.update_in(cx, |view, window, cx| {
        let start = json!({
            "type": "tool_execution_start", "toolCallId": "ask", "toolName": "ask_user_question",
            "args": {"questions": [
                {"header": "DB", "question": "Which?", "options": [{"label": "Pg"}, {"label": "My"}]},
                {"header": "OS", "question": "Where?", "options": [{"label": "Mac"}, {"label": "Win"}]},
            ]},
        });
        view.handle_batch(vec![pi_rpc::Incoming::Event(start)], window, cx);
    });
    select("q1", "DB: Which?", &["Pg", "My", "Type something."], cx);

    assert_eq!(page(cx), Some(0));
    click(cx, "question-next");
    assert_eq!(page(cx), Some(1));
    click(cx, "question-submit");
    click(cx, "question-back");
    assert_eq!(page(cx), Some(0));
    click(cx, "question-row-0");
    assert_eq!(page(cx), Some(1));
    click(cx, "question-row-1");
    cx.simulate_keystrokes("left");
    assert_eq!(page(cx), Some(0));
    click(cx, "question-row-2");
    cx.simulate_input("SQLite");
    cx.simulate_keystrokes("enter");
    assert_eq!(page(cx), Some(1));
    assert!(commands(&backend, "extension_ui_response").is_empty());
    click(cx, "question-submit");

    let input = pi_rpc::Incoming::Ui(UiRequest {
        id: "q1-text".into(),
        timeout: None,
        method: UiMethod::Input {
            title: "DB: Which?".into(),
            placeholder: None,
        },
    });
    view.update_in(cx, |view, window, cx| {
        view.handle_batch(vec![input], window, cx)
    });
    select("q2", "OS: Where?", &["Mac", "Win", "Type something."], cx);
    assert!(view.read_with(cx, |view, _| view.extension.dialogs.is_empty()));
    select("other", "Pick one", &["A", "B"], cx);
    assert!(
        view.read_with(cx, |view, _| view.extension.dialogs.len() == 1
            && view.questionnaire().is_none())
    );

    backend.settle(&view, cx, |read| {
        read.iter()
            .filter(|c| *c == "extension_ui_response")
            .count()
            == 3
    });
    let sent: Vec<_> = commands(&backend, "extension_ui_response")
        .into_iter()
        .map(|c| (c["id"].clone(), c["value"].clone()))
        .collect();
    backend.stop(&view, cx);
    assert_eq!(
        sent,
        [
            (json!("q1"), json!("Type something.")),
            (json!("q1-text"), json!("SQLite")),
            (json!("q2"), json!("Win")),
        ]
    );
}

#[cfg(unix)]
#[gpui::test]
fn desktop_prompts_wait_in_order_without_steering(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let turn = |kind, cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, cx| {
            view.handle_batch(
                vec![pi_rpc::Incoming::Event(json!({"type": kind}))],
                window,
                cx,
            );
        });
    };
    let image = Attachment::from_bytes("photo.png", PNG.to_vec()).unwrap();

    turn("agent_start", cx);
    view.update(cx, |view, _| view.attachments.push(image.clone()));
    type_text(&view, cx, "first");
    press_enter(&view, cx);
    type_text(&view, cx, "second");
    press_enter(&view, cx);
    backend.settle(&view, cx, |_| true);
    let during_turn = commands(&backend, "prompt");
    let held_visible = drawn(cx, "held-queue");
    let draft_cleared = composer_text(&view, cx).is_empty();

    turn("agent_settled", cx);
    turn("agent_settled", cx);
    backend.settle(&view, cx, |_| true);
    let after_one_turn = commands(&backend, "prompt");
    let second_visible = drawn(cx, "held-queue");

    turn("agent_start", cx);
    turn("agent_settled", cx);
    backend.settle(&view, cx, |_| true);
    let after_two_turns = commands(&backend, "prompt");
    let queue_gone = !drawn(cx, "held-queue");

    turn("agent_start", cx);
    type_text(&view, cx, "keep after Stop");
    press_enter(&view, cx);
    view.update(cx, |view, cx| view.stop(cx));
    turn("agent_settled", cx);
    backend.settle(&view, cx, |_| true);
    let after_stop = commands(&backend, "prompt");
    let retained = drawn(cx, "held-queue");
    let stopped_pi = (
        commands(&backend, "clear_queue").len(),
        commands(&backend, "abort").len(),
    );
    backend.stop(&view, cx);

    assert!(
        during_turn.is_empty(),
        "desktop sent while running: {during_turn:?}"
    );
    assert!(held_visible && draft_cleared);
    assert_eq!(after_one_turn.len(), 1);
    assert_eq!(after_one_turn[0]["message"], "first");
    assert_eq!(after_one_turn[0]["images"], json!([image.payload()]));
    assert!(after_one_turn[0].get("streamingBehavior").is_none());
    assert!(second_visible);
    assert_eq!(after_two_turns.len(), 2);
    assert_eq!(after_two_turns[1]["message"], "second");
    assert!(after_two_turns[1].get("streamingBehavior").is_none());
    assert!(queue_gone);
    assert_eq!(after_stop, after_two_turns);
    assert!(retained);
    assert_eq!(stopped_pi, (1, 1));
}

/// A phone's prompt goes out as the composer's would: its images in
/// `images`, its files named in the `Attached files:` block; without
/// attachments it is the plain text it always was.
#[cfg(unix)]
#[gpui::test]
fn a_phone_prompt_carries_attachments_like_the_composer(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let image = Attachment::from_bytes("photo.png", PNG.to_vec()).unwrap();
    let path = std::path::PathBuf::from("/tmp/remote-uploads/c1-1/notes.txt");
    let file = AttachedFile {
        name: "notes.txt".into(),
        path: path.clone(),
        canonical: path,
        bytes: 5,
    };
    let composer = view.read_with(cx, |view, _| {
        view.prompt_message("look", std::slice::from_ref(&file))
    });
    // The composer names the file as this tab's backend reads it (relative
    // to the tab's folder when it is inside it); the phone must match it.
    assert!(composer.starts_with("look\n\nAttached files:\n- "));
    assert!(composer.ends_with("remote-uploads/c1-1/notes.txt"));
    view.update(cx, |view, cx| {
        assert_eq!(
            view.remote_prompt("plain".into(), Vec::new(), &[], cx),
            Ok(())
        );
    });
    backend.settle(&view, cx, |read| read.contains(&"prompt".into()));
    view.update(cx, |view, cx| {
        let sent = view.remote_prompt(
            "look".into(),
            vec![image.clone()],
            std::slice::from_ref(&file),
            cx,
        );
        assert_eq!(sent, Ok(()));
    });
    backend.settle(&view, cx, |read| {
        read.iter().filter(|kind| *kind == "prompt").count() == 2
    });
    let sent = commands(&backend, "prompt");
    backend.stop(&view, cx);
    assert_eq!(sent[0]["message"], "plain");
    assert!(sent[0].get("images").is_none(), "{}", sent[0]);
    assert_eq!(sent[1]["message"], composer.as_str());
    assert_eq!(sent[1]["images"], json!([image.payload()]));
    assert!(sent[1].get("streamingBehavior").is_none());
}

/// A model without image input refuses a phone's images with the composer's
/// warning, and nothing is sent.
#[cfg(unix)]
#[gpui::test]
fn a_phone_image_to_a_text_only_model_is_refused(cx: &mut TestAppContext) {
    use gentle_core::remote::protocol::ErrorCode;

    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let image = Attachment::from_bytes("photo.png", PNG.to_vec()).unwrap();
    view.update(cx, |view, cx| {
        view.models.current = Some(super::state::ModelInfo {
            provider: "acme".into(),
            id: "text".into(),
            name: "Text Only".into(),
            context_window: 1000,
            reasoning: false,
            images: false,
        });
        assert_eq!(
            view.remote_prompt("look".into(), vec![image], &[], cx),
            Err((
                ErrorCode::BadRequest,
                "Text Only does not accept images. Switch to a model with image input, or remove the attachments.".into()
            ))
        );
    });
    let read = backend.settle(&view, cx, |_| true);
    backend.stop(&view, cx);
    assert!(!read.contains(&"prompt".into()), "{read:?}");
}

#[cfg(unix)]
#[gpui::test]
fn a_permission_transport_failure_is_not_unsupported(cx: &mut TestAppContext) {
    use crate::features::remote::InventoryReply;
    use gentle_core::{gentle_state::PermissionMode, remote::protocol::ErrorCode};
    use pi_rpc::desktop_rpc::Capabilities;

    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let (reply, result) = std::sync::mpsc::channel();
    let code = |result: &std::sync::mpsc::Receiver<_>| match result.try_recv() {
        Ok(InventoryReply::Error(code, _)) => Some(code),
        _ => None,
    };
    view.update(cx, |view, cx| {
        let probe = view.desktop.ready(true).sends.remove(0);
        let methods = ["capabilities", "get_snapshot", "set_permission_mode"];
        let snapshot = view
            .desktop
            .ui(&response(
                probe.request.request_id(),
                json!({
                    "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                    "methods": methods, "events": [],
                }),
            ))
            .sends
            .remove(0);
        view.desktop.ui(&response(
            snapshot.request.request_id(),
            json!({"schema": SCHEMA, "sequence": 1, "state": {}}),
        ));
        assert!(view.desktop.session().pending().is_none());
        view.permission.set_capabilities(Capabilities {
            methods: methods.map(str::to_owned).into(),
            events: Vec::new(),
            schema: Some(SCHEMA.into()),
            command: Some(PROMPT_COMMAND.into()),
            widget: Some(WIDGET_KEY.into()),
        });
        view.remote_set_permission_mode(PermissionMode::Yolo, reply, cx);
    });
    // The fake backend doesn't handle the outer Desktop prompt.
    backend.settle(&view, cx, |read| read.contains(&"prompt".into()));
    let outer = code(&result);

    let (reply, result) = std::sync::mpsc::channel();
    view.update(cx, |view, cx| {
        assert!(view.shutdown_backend());
        view.remote_set_permission_mode(PermissionMode::Yolo, reply, cx);
    });
    cx.run_until_parked();
    let closed = code(&result);
    backend.stop(&view, cx);
    assert_eq!(
        (outer, closed),
        (Some(ErrorCode::NotReady), Some(ErrorCode::NotReady))
    );
}

#[cfg(unix)]
#[gpui::test]
fn export_non_markdown_path_keeps_the_exact_html_rpc(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let path = backend.dir.join("chat.txt");
    view.update(cx, |view, cx| {
        view.run_prompt(format!("/export {}", path.display()), cx);
    });
    let read = backend.settle(&view, cx, |_| true);
    let log = std::fs::read_to_string(&backend.log).unwrap();
    backend.stop(&view, cx);

    assert_eq!(read, ["export_html"]);
    let mut command: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    assert!(command.as_object_mut().unwrap().remove("id").is_some());
    assert_eq!(command, json!({"type": "export_html", "outputPath": path}));
}

#[cfg(unix)]
#[gpui::test]
fn export_markdown_writes_the_transcript_and_only_its_user_images(cx: &mut TestAppContext) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    for (with_image, existing_export) in
        [(true, false), (false, false), (true, true), (false, true)]
    {
        let (view, cx) = tab(cx);
        let backend = Backend::start(&view, cx);
        let path = backend.dir.join("chat.md");
        let image_directory = backend.dir.join("chat-images");
        if existing_export {
            std::fs::write(&path, b"original document").unwrap();
            std::fs::create_dir(&image_directory).unwrap();
            std::fs::write(image_directory.join("1.png"), b"original image").unwrap();
            std::fs::write(image_directory.join("2.png"), b"old second image").unwrap();
        }
        view.update(cx, |view, cx| {
            let mut content = vec![json!({"type": "text", "text": "Hello"})];
            if with_image {
                content.push(
                    json!({"type": "image", "mimeType": "image/png", "data": STANDARD.encode(PNG)}),
                );
            }
            view.transcript
                .load_messages(&[json!({"role": "user", "content": content})]);
            view.run_prompt(format!("/export {}", path.display()), cx);
        });
        let read = backend.settle(&view, cx, |_| true);
        let markdown = std::fs::read_to_string(&path);
        let image = image_directory
            .exists()
            .then(|| std::fs::read(image_directory.join("1.png")));
        let second = std::fs::read(image_directory.join("2.png")).ok();
        let staging_exists = std::fs::read_dir(&backend.dir).unwrap().any(|entry| {
            entry
                .unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "tmp")
        });
        backend.stop(&view, cx);

        assert!(read.is_empty(), "unexpected RPC: {read:?}");
        assert!(!staging_exists);
        if with_image {
            assert_eq!(
                markdown.unwrap(),
                "## You\n\nHello\n\n![image 1](chat-images/1.png)\n\n"
            );
            assert_eq!(image.unwrap().unwrap(), PNG);
            assert!(
                second.is_none(),
                "old images must not survive a replacement"
            );
        } else {
            assert_eq!(markdown.unwrap(), "## You\n\nHello\n\n");
            if existing_export {
                assert_eq!(image.unwrap().unwrap(), b"original image");
                assert_eq!(second.as_deref(), Some(b"old second image".as_slice()));
            } else {
                assert!(image.is_none());
            }
        }
    }
}

#[cfg(unix)]
#[gpui::test]
fn failed_markdown_export_keeps_existing_bytes(cx: &mut TestAppContext) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use gentle_core::transcript::{Item, NoticeLevel};
    use std::fs;

    for malformed in [true, false] {
        let (view, cx) = tab(cx);
        let backend = Backend::start(&view, cx);
        let path = backend.dir.join("chat.md");
        let image_directory = backend.dir.join("chat-images");
        fs::create_dir(&image_directory).unwrap();
        fs::write(image_directory.join("1.png"), b"original image").unwrap();
        let original_document = if malformed {
            path.clone()
        } else {
            // An existing directory at the destination makes the final rename fail.
            fs::create_dir(&path).unwrap();
            path.join("original.md")
        };
        fs::write(&original_document, b"original document").unwrap();

        let first = STANDARD.encode(PNG);
        let second = if malformed {
            "not base64!".into()
        } else {
            STANDARD.encode(PNG)
        };
        view.update(cx, |view, cx| {
            view.transcript
                .load_messages(&[json!({"role": "user", "content": [
                    {"type": "text", "text": "New document"},
                    {"type": "image", "mimeType": "image/png", "data": first},
                    {"type": "image", "mimeType": "image/png", "data": second},
                ]})]);
            view.run_prompt(format!("/export {}", path.display()), cx);
        });
        let read = backend.settle(&view, cx, |_| true);
        let notices = view.read_with(cx, |view, _| {
            view.transcript
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Notice { level, text } => Some((*level, text.clone())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        });
        let markdown = fs::read(original_document);
        let image = fs::read(image_directory.join("1.png"));
        let second_exists = image_directory.join("2.png").exists();
        let staging_exists = fs::read_dir(&backend.dir).unwrap().any(|entry| {
            entry
                .unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "tmp")
        });
        backend.stop(&view, cx);

        assert!(read.is_empty(), "unexpected RPC: {read:?}");
        let [(level, text)] = notices.as_slice() else {
            panic!("expected one error notice: {notices:?}");
        };
        assert_eq!(*level, NoticeLevel::Error);
        assert!(text.contains(&path.display().to_string()), "notice: {text}");
        if malformed {
            assert!(text.contains("invalid base64 for 2.png"), "notice: {text}");
        }
        assert_eq!(markdown.unwrap(), b"original document");
        assert_eq!(image.unwrap(), b"original image");
        assert!(!second_exists);
        assert!(!staging_exists);
    }
}

#[cfg(unix)]
#[gpui::test]
fn published_markdown_export_succeeds_if_staging_cleanup_fails(cx: &mut TestAppContext) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use gentle_core::transcript::{Item, NoticeLevel};
    use std::{fs, io, os::unix::fs::PermissionsExt};

    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let path = backend.dir.join("chat.md");
    let images = backend.dir.join("chat-images");
    let locked = images.join("old");
    fs::write(&path, b"old document").unwrap();
    fs::create_dir_all(&locked).unwrap();
    fs::write(locked.join("old.png"), b"old image").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let unlink = fs::remove_file(locked.join("old.png"));
    if !matches!(&unlink, Err(error) if error.kind() == io::ErrorKind::PermissionDenied) {
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        backend.stop(&view, cx);
        unlink.expect("probe should either succeed or fail with permission denied");
        eprintln!("skipping: this runner can unlink from a 0o555 directory");
        return;
    }

    view.update(cx, |view, cx| {
        view.transcript
            .load_messages(&[json!({"role": "user", "content": [
                {"type": "text", "text": "New document"},
                {"type": "image", "mimeType": "image/png", "data": STANDARD.encode(PNG)},
            ]})]);
        view.run_prompt(format!("/export {}", path.display()), cx);
    });
    let read = backend.settle(&view, cx, |_| true);
    let notices = view.read_with(cx, |view, _| {
        view.transcript
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Notice { level, text } => Some((*level, text.clone())),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    let expected_notice = crate::shared::i18n::t("Exported the conversation to {path}")
        .replace("{path}", &path.display().to_string());
    let markdown = fs::read_to_string(&path);
    let image = fs::read(images.join("1.png"));
    let staging = fs::read_dir(&backend.dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|extension| extension == "tmp"));
    let old_bytes = staging.as_ref().map(|staging| {
        let moved = staging.join("previous-images/old");
        if moved.is_dir() {
            fs::set_permissions(&moved, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::read(moved.join("old.png"))
    });
    if locked.is_dir() {
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    }
    backend.stop(&view, cx);

    assert!(read.is_empty(), "unexpected RPC: {read:?}");
    assert_eq!(notices, [(NoticeLevel::Info, expected_notice)]);
    assert_eq!(
        markdown.unwrap(),
        "## You\n\nNew document\n\n![image 1](chat-images/1.png)\n\n"
    );
    assert_eq!(image.unwrap(), PNG);
    assert_eq!(old_bytes.unwrap().unwrap(), b"old image");
}

#[cfg(unix)]
#[gpui::test]
fn export_save_dialog_dispatches_by_the_chosen_extension(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let path = backend.dir.join("chat.md");
    view.update(cx, |view, cx| view.run_prompt("/export".into(), cx));
    let prompted = cx.did_prompt_for_new_path();
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    let read = backend.settle(&view, cx, |_| true);
    let markdown = std::fs::read_to_string(&path);
    backend.stop(&view, cx);

    assert!(prompted);
    assert!(read.is_empty(), "unexpected RPC: {read:?}");
    assert_eq!(markdown.unwrap(), "");
}

#[cfg(unix)]
fn user_texts(view: &Entity<SessionView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| {
        view.transcript
            .items
            .iter()
            .filter_map(|item| match item {
                gentle_core::transcript::Item::User { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    })
}

/// Shift+Tab in the focused composer moves a reasoning model to its next
/// effort level and sends it; plain Tab and a non-reasoning model leave the
/// level alone.
#[cfg(unix)]
#[gpui::test]
fn shift_tab_in_the_composer_cycles_the_effort(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let reasoning = |on: bool| crate::features::session::state::ModelInfo {
        provider: "anthropic".into(),
        id: "claude".into(),
        name: "Claude".into(),
        context_window: 200_000,
        reasoning: on,
        images: true,
    };
    view.update_in(cx, |view, window, cx| {
        view.models.current = Some(reasoning(false));
        view.models.thinking_levels = ["off", "low", "high"].map(String::from).to_vec();
        view.models.thinking = "high".into();
        let handle = gpui_kit::Focusable::focus_handle(&view.composer, cx);
        window.focus(&handle, cx);
    });
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(
        view.read_with(cx, |view, _| view.models.thinking.clone()),
        "high"
    );
    view.update(cx, |view, _| view.models.current = Some(reasoning(true)));
    cx.simulate_keystrokes("tab");
    assert_eq!(
        view.read_with(cx, |view, _| view.models.thinking.clone()),
        "high"
    );
    cx.simulate_keystrokes("shift-tab");
    // Wraps from the last level back to the first.
    assert_eq!(
        view.read_with(cx, |view, _| view.models.thinking.clone()),
        "off"
    );
    let read = backend.settle(&view, cx, |read| {
        read.iter().any(|command| command == "set_thinking_level")
    });
    assert_eq!(
        read.iter().filter(|c| *c == "set_thinking_level").count(),
        1,
        "it read {read:?}"
    );
}

/// Changing the model or the thinking level (the Profiles screen) re-reads
/// the session's state, but not its conversation, which they cannot change.
#[cfg(unix)]
#[gpui::test]
fn a_model_or_thinking_change_does_not_reload_the_conversation(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    view.update(cx, |view, cx| {
        view.send_command(
            json!({"type": "set_model", "provider": "anthropic", "modelId": "claude"}),
            cx,
        );
        view.send_command(json!({"type": "set_thinking_level", "level": "high"}), cx);
    });
    let read = backend.settle(&view, cx, |read| {
        read.iter()
            .filter(|command| *command == "get_state")
            .count()
            == 2
    });
    assert_eq!(read[..2], ["set_model", "set_thinking_level"]);
    assert!(
        !read.iter().any(|command| command == "get_messages"),
        "it read {read:?}"
    );
    assert!(
        user_texts(&view, cx).is_empty(),
        "the conversation was rebuilt"
    );
    backend.stop(&view, cx);
}

/// The phone's model, effort and compaction commands go through the same
/// RPCs as the picker, the effort slider and the context ring, answer with
/// what the agent accepted, and reject what the desktop wouldn't offer.
#[cfg(unix)]
#[gpui::test]
fn phone_model_effort_and_compaction_use_the_desktop_rpcs(cx: &mut TestAppContext) {
    use super::state::ModelInfo;
    use crate::features::remote::InventoryReply;
    use gentle_core::remote::protocol::ErrorCode;

    fn answer(replies: &std::sync::mpsc::Receiver<InventoryReply>) -> Value {
        match replies.try_recv() {
            Ok(InventoryReply::ModelSet(set)) => serde_json::to_value(set).unwrap(),
            Ok(InventoryReply::LevelSet(set)) => serde_json::to_value(set).unwrap(),
            Ok(InventoryReply::Done) => json!({}),
            Ok(InventoryReply::Error(code, message)) => json!({"error": code, "message": message}),
            Ok(_) => panic!("unexpected reply"),
            Err(error) => panic!("no reply: {error}"),
        }
    }
    let model = |provider: &str, id: &str| ModelInfo {
        provider: provider.into(),
        id: id.into(),
        name: id.to_uppercase(),
        context_window: 0,
        reasoning: true,
        images: true,
    };
    let (view, cx) = tab(cx);
    let (reply, replies) = std::sync::mpsc::channel();
    let not_ready = json!({"error": "not_ready", "message": "The agent isn't ready"});
    view.update(cx, |view, cx| {
        view.remote_set_model("claude", None, reply.clone(), cx);
        view.remote_set_thinking_level("high".into(), reply.clone(), cx);
        let compact = view.remote_compact(cx);
        assert!(matches!(
            compact,
            InventoryReply::Error(ErrorCode::NotReady, _)
        ));
    });
    assert_eq!(answer(&replies), not_ready);
    assert_eq!(answer(&replies), not_ready);

    let backend = Backend::start(&view, cx);
    view.update(cx, |view, cx| {
        view.models.available = vec![
            model("anthropic", "claude"),
            model("openai", "gpt-5"),
            model("refusing", "refused"),
            model("github-copilot", "claude"),
        ];
        view.models.current = Some(model("openai", "gpt-5"));
        view.models.thinking_levels = ["off", "low", "high", "refused"].map(String::from).to_vec();
        view.models.thinking = "low".into();
        // Rejected on the desktop, never sent.
        view.remote_set_model("missing", None, reply.clone(), cx);
        view.remote_set_model("claude", None, reply.clone(), cx);
        view.remote_set_model("claude", Some("openai"), reply.clone(), cx);
        view.remote_set_thinking_level("max".into(), reply.clone(), cx);
        // Already selected: answered without asking the agent.
        view.remote_set_model("gpt-5", None, reply.clone(), cx);
        view.remote_set_thinking_level("low".into(), reply.clone(), cx);
    });
    let bad = |message: &str| json!({"error": "bad_request", "message": message});
    assert_eq!(answer(&replies), bad("Unknown model \"missing\""));
    assert_eq!(
        answer(&replies),
        bad("Several providers offer \"claude\": pass provider")
    );
    assert_eq!(answer(&replies), bad("Unknown model \"claude\""));
    assert_eq!(
        answer(&replies),
        bad("The model does not support the thinking level \"max\"")
    );
    assert_eq!(
        answer(&replies),
        json!({"model": {"id": "gpt-5", "name": "GPT-5", "provider": "openai"}})
    );
    assert_eq!(answer(&replies), json!({"level": "low"}));

    // The effort: optimistic, confirmed by the agent, reverted on refusal.
    view.update(cx, |view, cx| {
        view.remote_set_thinking_level("high".into(), reply.clone(), cx);
        assert_eq!(view.models.thinking, "high");
    });
    backend.settle(&view, cx, |read| {
        read.contains(&"set_thinking_level".into())
    });
    assert_eq!(answer(&replies), json!({"level": "high"}));
    view.update(cx, |view, cx| {
        view.remote_set_thinking_level("refused".into(), reply.clone(), cx);
    });
    backend.settle(&view, cx, |read| {
        read.iter().filter(|c| *c == "set_thinking_level").count() == 2
    });
    assert_eq!(
        answer(&replies),
        json!({"error": "not_ready", "message": "refused"})
    );
    assert_eq!(
        view.read_with(cx, |view, _| view.models.thinking.clone()),
        "high"
    );

    // The model: `provider` picks among the providers offering the id.
    view.update(cx, |view, cx| {
        view.remote_set_model("refused", None, reply.clone(), cx);
    });
    backend.settle(&view, cx, |read| read.contains(&"set_model".into()));
    assert_eq!(
        answer(&replies),
        json!({"error": "not_ready", "message": "refused"})
    );
    view.update(cx, |view, cx| {
        assert_eq!(view.models.current, Some(model("openai", "gpt-5")));
        view.remote_set_model("claude", Some("github-copilot"), reply.clone(), cx);
    });
    backend.settle(&view, cx, |read| {
        read.iter().filter(|c| *c == "set_model").count() == 2
    });
    assert_eq!(
        answer(&replies),
        json!({"model": {"id": "claude", "name": "CLAUDE", "provider": "github-copilot"}})
    );
    assert_eq!(
        view.read_with(cx, |view, _| view.models.current.clone()),
        Some(model("github-copilot", "claude"))
    );
    let sent: Vec<Value> = std::fs::read_to_string(&backend.log)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|command| command["type"] == "set_model" || command["type"] == "set_thinking_level")
        .map(|mut command| {
            command.as_object_mut().unwrap().remove("id");
            command
        })
        .collect();
    assert_eq!(
        sent,
        [
            json!({"type": "set_thinking_level", "level": "high"}),
            json!({"type": "set_thinking_level", "level": "refused"}),
            json!({"type": "set_model", "provider": "refusing", "modelId": "refused"}),
            json!({"type": "set_model", "provider": "github-copilot", "modelId": "claude"}),
        ]
    );

    // Compaction: answered once requested, once at a time.
    view.update(cx, |view, cx| {
        assert!(matches!(view.remote_compact(cx), InventoryReply::Done));
        assert!(view.usage.compacting);
        assert!(matches!(
            view.remote_compact(cx),
            InventoryReply::Error(ErrorCode::NotReady, message)
                if message == "A compaction is already running"
        ));
    });
    backend.settle(&view, cx, |read| read.contains(&"compact".into()));
    assert_eq!(backend.read().iter().filter(|c| *c == "compact").count(), 1);
    assert!(!view.read_with(cx, |view, _| view.usage.compacting));
    backend.stop(&view, cx);
}

#[cfg(unix)]
fn remote_answer(
    replies: &std::sync::mpsc::Receiver<crate::features::remote::InventoryReply>,
) -> Value {
    use crate::features::remote::InventoryReply;
    match replies.try_recv() {
        Ok(InventoryReply::Done) => json!({}),
        Ok(InventoryReply::ReviewConfirm(confirm)) => serde_json::to_value(confirm).unwrap(),
        Ok(InventoryReply::ReviewSet(set)) => serde_json::to_value(set).unwrap(),
        Ok(InventoryReply::Error(code, message)) => json!({"error": code, "message": message}),
        Ok(_) => panic!("unexpected reply"),
        Err(error) => panic!("no reply: {error}"),
    }
}

/// The phone's Cuenta screen: the osdy-gentle feed as the account picker
/// shows it, and switching or refreshing usage through the extension's own
/// commands, gated exactly like the picker.
#[cfg(unix)]
#[gpui::test]
fn phone_accounts_use_the_extensions_own_commands(cx: &mut TestAppContext) {
    use gentle_core::codex_accounts::WIDGET_KEY as ACCOUNTS;

    let (view, cx) = tab(cx);
    let (reply, replies) = std::sync::mpsc::channel();
    let not_ready = |message: &str| json!({"error": "not_ready", "message": message});
    let bad = |message: &str| json!({"error": "bad_request", "message": message});
    let missing = not_ready("The Osdy Gentle extension is not available");
    view.update(cx, |view, cx| {
        assert_eq!(view.remote_accounts(), None);
        view.remote_switch_account("Home", reply.clone(), cx);
        view.remote_account_usage(None, reply.clone(), cx);
    });
    assert_eq!(remote_answer(&replies), not_ready("The agent isn't ready"));
    assert_eq!(remote_answer(&replies), not_ready("The agent isn't ready"));

    let backend = Backend::start(&view, cx);
    let cut = "x".repeat(65);
    view.update(cx, |view, cx| {
        // No feed: the extension isn't there.
        view.remote_switch_account("Home", reply.clone(), cx);
        view.remote_account_usage(Some("Home"), reply.clone(), cx);
        view.extension.widgets.insert(
            ACCOUNTS.into(),
            vec![
                json!({"v": 1, "active": "Work", "accounts": [
                    {"name": "Work", "active": true, "binding": "Daily", "quota": "5h 68% left"},
                    {"name": "Home", "active": false, "binding": null, "quota": null},
                    {"name": "Refused", "active": false, "binding": null, "quota": null},
                    {"name": "Waits", "active": false, "binding": null, "quota": null},
                    {"name": cut, "active": false, "binding": null, "quota": null},
                    {"name": "Lab", "provider": "anthropic", "active": false, "binding": null, "quota": null},
                ]})
                .to_string(),
            ],
        );
        assert_eq!(
            serde_json::to_value(view.remote_accounts()).unwrap(),
            json!({"active": "Work", "accounts": [
                {"name": "Work", "active": true, "binding": "Daily", "usage": "5h 68% left"},
                {"name": "Home", "active": false},
                {"name": "Refused", "active": false},
                {"name": "Waits", "active": false},
                {"name": "x".repeat(64), "active": false},
            ], "claudeAccounts": [{"name": "Lab", "active": false}], "truncated": true})
        );
        // Rejected before anything is sent.
        view.remote_switch_account("Nobody", reply.clone(), cx);
        view.remote_switch_account(&"x".repeat(64), reply.clone(), cx);
        // The active account: the picker just closes.
        view.remote_switch_account("Work", reply.clone(), cx);
        // `/osdy-usage` is not registered in this tab.
        view.remote_account_usage(Some("Home"), reply.clone(), cx);
        // The live command list lacks `/osdy-profile`.
        view.remote_switch_account("Home", reply.clone(), cx);
    });
    backend.settle(&view, cx, |read| read.contains(&"get_commands".into()));
    assert_eq!(remote_answer(&replies), missing);
    assert_eq!(remote_answer(&replies), missing);
    assert_eq!(remote_answer(&replies), bad("Unknown account \"Nobody\""));
    assert_eq!(
        remote_answer(&replies),
        bad("This account name cannot be selected here")
    );
    assert_eq!(remote_answer(&replies), json!({}));
    assert_eq!(remote_answer(&replies), missing);
    assert_eq!(remote_answer(&replies), missing);
    view.update(cx, |view, cx| {
        view.extension.codex_usage_registered = true;
        view.remote_account_usage(Some("Nobody"), reply.clone(), cx);
        view.remote_account_usage(Some(&"x".repeat(64)), reply.clone(), cx);
    });
    assert_eq!(remote_answer(&replies), bad("Unknown account \"Nobody\""));
    assert_eq!(
        remote_answer(&replies),
        bad("This account name cannot be selected here")
    );
    assert!(commands(&backend, "prompt").is_empty());

    std::fs::write(backend.dir.join("osdy"), "").unwrap();
    let prompts = |count: usize| {
        move |read: &[String]| read.iter().filter(|c| *c == "prompt").count() == count
    };
    view.update(cx, |view, cx| {
        view.remote_switch_account("Home", reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(1));
    assert_eq!(remote_answer(&replies), json!({}));
    view.update(cx, |view, cx| {
        view.remote_switch_account("Refused", reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(2));
    // Answered once sent: how the command ends is not the phone's reply.
    assert_eq!(remote_answer(&replies), json!({}));
    // The extension waits for its own confirmation: the phone doesn't.
    view.update(cx, |view, cx| {
        view.remote_switch_account("Waits", reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(3));
    assert_eq!(remote_answer(&replies), json!({}));
    // A Claude row switches through the same command, as in the picker.
    view.update(cx, |view, cx| {
        view.remote_switch_account("Lab", reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(4));
    assert_eq!(remote_answer(&replies), json!({}));
    view.update(cx, |view, cx| {
        view.remote_account_usage(Some("Home"), reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(5));
    assert_eq!(remote_answer(&replies), json!({}));
    view.update(cx, |view, cx| {
        view.remote_account_usage(None, reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(6));
    assert_eq!(remote_answer(&replies), json!({}));
    // A refresh of every account is running: answered, nothing new sent.
    view.update(cx, |view, cx| {
        view.remote_account_usage(None, reply.clone(), cx)
    });
    assert_eq!(remote_answer(&replies), json!({}));
    // The desktop picker's own path is unchanged.
    view.update(cx, |view, cx| {
        view.run_codex_account_command("/osdy-profile Work".into(), cx)
    });
    backend.settle(&view, cx, prompts(7));
    assert!(replies.try_recv().is_err());
    let sent: Vec<String> = commands(&backend, "prompt")
        .iter()
        .map(|command| command["message"].as_str().unwrap().to_owned())
        .collect();
    backend.stop(&view, cx);
    assert_eq!(
        sent[..5],
        [
            "/osdy-profile Home",
            "/osdy-profile Refused",
            "/osdy-profile Waits",
            "/osdy-profile Lab",
            "/osdy-usage Home"
        ]
    );
    assert!(sent[5].starts_with("/osdy-usage --all --run "), "{sent:?}");
    assert_eq!(sent[6..], ["/osdy-profile Work"]);
}

/// The phone's RDD switch: the chip's state, and the desktop's own
/// confirm-then-apply round with a phone token bound to the confirmation
/// the desktop shows.
#[cfg(unix)]
#[gpui::test]
fn phone_review_mode_follows_the_confirm_then_apply_flow(cx: &mut TestAppContext) {
    use gentle_core::remote::review::Scope;

    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let (reply, replies) = std::sync::mpsc::channel();
    let not_ready = |message: &str| json!({"error": "not_ready", "message": message});
    let stale = json!({"error": "bad_request",
        "message": "Unknown or stale confirmation token; ask again with set_review_mode"});
    let prompts = |count: usize| {
        move |read: &[String]| read.iter().filter(|c| *c == "prompt").count() == count
    };
    let land = |view: &Entity<SessionView>, cx: &mut VisualTestContext, record: Value| {
        view.update_in(cx, |view, window, cx| {
            let id = view.desktop.session().pending().unwrap().0.to_string();
            let mut record = record;
            record["requestId"] = json!(id);
            view.handle_batch(vec![pi_rpc::Incoming::Ui(widget(record))], window, cx);
        });
    };
    let ok = |data: Value| json!({"schema": SCHEMA, "kind": "response", "ok": true, "data": data});
    let mode = |effective: &str, source: &str, clone: &str| json!({"effective": effective, "source": source, "scopes": {"global": "unset", "clone": clone}});
    let confirmation = |token: &str| {
        ok(json!({
            "status": "confirmation_required", "enabled": false, "scope": "clone",
            "mode": mode("enabled", "default", "unset"),
            "confirmation": {
                "title": "Turn review mode off for this repository?",
                "message": "Reviews stop here.",
                "token": token,
            },
        }))
    };
    let review = |view: &Entity<SessionView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            serde_json::to_value(view.remote_review()).unwrap()
        })
    };

    // A Shell without the switch: hidden, and not available.
    view.update(cx, |view, cx| {
        assert_eq!(view.remote_review(), None);
        view.remote_set_review_mode(false, Scope::Repository, reply.clone(), cx);
        view.remote_confirm_review_mode("r1", reply.clone(), cx);
    });
    assert_eq!(
        remote_answer(&replies),
        not_ready("Review mode is not available for this agent")
    );
    assert_eq!(remote_answer(&replies), stale);

    view.update(cx, |view, cx| {
        let probe = view.desktop.ready(true).sends.remove(0);
        let snapshot = view
            .desktop
            .ui(&response(
                probe.request.request_id(),
                json!({
                    "schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                    "methods": ["capabilities", "get_snapshot", "get_review_mode", "set_review_mode"],
                    "events": ["review_mode_changed"],
                }),
            ))
            .sends
            .remove(0);
        view.desktop.ui(&response(
            snapshot.request.request_id(),
            json!({"schema": SCHEMA, "sequence": 1, "state": {}}),
        ));
        view.sync_review(cx);
    });
    backend.settle(&view, cx, prompts(1));
    land(&view, cx, ok(mode("enabled", "default", "unset")));
    assert_eq!(
        review(&view, cx),
        json!({"state": "enabled", "scope": "default"})
    );

    // First step: Gentle Shell's confirmation, nothing written.
    view.update(cx, |view, cx| {
        view.remote_set_review_mode(false, Scope::Repository, reply.clone(), cx);
        // Another change while this one is on its way.
        view.remote_set_review_mode(true, Scope::Global, reply.clone(), cx);
    });
    assert_eq!(
        remote_answer(&replies),
        not_ready("Review mode is already being changed; try again in a moment.")
    );
    assert_eq!(
        review(&view, cx),
        json!({"state": "enabled", "scope": "default", "changing": true})
    );
    backend.settle(&view, cx, prompts(2));
    land(&view, cx, confirmation("t1"));
    assert_eq!(
        remote_answer(&replies),
        json!({"confirm": {
            "text": "Turn review mode off for this repository?\n\nReviews stop here.",
            "token": "r1",
        }})
    );
    assert!(view.read_with(cx, |view, _| view.desktop.review().confirmation().is_some()));

    // An unknown token; then the right one, which the switch moved under:
    // Gentle Shell asks again and nothing is written.
    view.update(cx, |view, cx| {
        view.remote_confirm_review_mode("nope", reply.clone(), cx);
        view.remote_confirm_review_mode("r1", reply.clone(), cx);
    });
    assert_eq!(remote_answer(&replies), stale);
    backend.settle(&view, cx, prompts(3));
    land(&view, cx, confirmation("t2"));
    assert_eq!(remote_answer(&replies), stale);
    view.update(cx, |view, cx| {
        view.remote_confirm_review_mode("r1", reply.clone(), cx)
    });
    assert_eq!(remote_answer(&replies), stale);

    // The desktop user declines the phone's confirmation: its token is spent.
    view.update(cx, |view, cx| {
        view.remote_set_review_mode(false, Scope::Repository, reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(4));
    land(&view, cx, confirmation("t3"));
    assert_eq!(remote_answer(&replies)["confirm"]["token"], "r2");
    view.update(cx, |view, cx| {
        view.dismiss_review_mode(cx);
        view.remote_confirm_review_mode("r2", reply.clone(), cx);
    });
    assert_eq!(remote_answer(&replies), stale);

    // Asked, approved on the phone, applied.
    view.update(cx, |view, cx| {
        view.remote_set_review_mode(false, Scope::Repository, reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(5));
    land(&view, cx, confirmation("t4"));
    assert_eq!(remote_answer(&replies)["confirm"]["token"], "r3");
    view.update(cx, |view, cx| {
        view.remote_confirm_review_mode("r3", reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(6));
    land(
        &view,
        cx,
        ok(json!({
            "status": "applied", "enabled": false, "scope": "clone", "changed": true,
            "mode": mode("disabled", "clone", "disabled"),
        })),
    );
    assert_eq!(remote_answer(&replies), json!({"state": "disabled"}));
    assert_eq!(
        review(&view, cx),
        json!({"state": "disabled", "scope": "repository"})
    );

    // A failure answers the phone instead of leaving it waiting.
    view.update(cx, |view, cx| {
        view.remote_set_review_mode(true, Scope::Global, reply.clone(), cx)
    });
    backend.settle(&view, cx, prompts(7));
    land(
        &view,
        cx,
        json!({"schema": SCHEMA, "kind": "response", "ok": false,
            "error": {"code": "review_mode_busy", "message": "busy"}}),
    );
    assert_eq!(
        remote_answer(&replies),
        not_ready("Review mode is already being changed; try again in a moment.")
    );
    let sent: Vec<Value> = commands(&backend, "prompt")
        .iter()
        .map(|command| {
            let message = command["message"].as_str().unwrap();
            let json = message.split_once(' ').unwrap().1;
            serde_json::from_str::<Value>(json).unwrap()["params"].clone()
        })
        .collect();
    backend.stop(&view, cx);
    assert_eq!(
        sent,
        [
            json!({}),
            json!({"enabled": false, "scope": "clone"}),
            json!({"enabled": false, "scope": "clone", "confirmationToken": "t1"}),
            json!({"enabled": false, "scope": "clone"}),
            json!({"enabled": false, "scope": "clone"}),
            json!({"enabled": false, "scope": "clone", "confirmationToken": "t4"}),
            json!({"enabled": true, "scope": "global"}),
        ]
    );
}

/// Opening a saved session still loads its conversation.
#[cfg(unix)]
#[gpui::test]
fn opening_a_saved_session_loads_its_conversation(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let saved = backend.dir.join("saved.jsonl");
    view.update(cx, |view, cx| view.open_session(saved.clone(), cx));
    let read = backend.settle(&view, cx, |read| {
        read.iter().any(|command| command == "get_state")
    });
    assert_eq!(read[0], "switch_session");
    assert!(
        read.iter().any(|command| command == "get_messages"),
        "it read {read:?}"
    );
    assert_eq!(user_texts(&view, cx), ["hello"]);
    backend.stop(&view, cx);
}

/// The window's startup checks wait for a tab's backend to settle: not
/// while it is only spawned, but once it answers; one that exited or failed
/// to start counts too. Only a started, unsettled backend holds them.
#[cfg(unix)]
#[gpui::test]
fn a_backend_settles_once_it_answers_or_ends(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let settled = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.backend_settled());
    let booting = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.backend_booting());
    assert!(!settled(cx), "not started");
    // A tab not shown yet (its backend never started) holds nothing.
    view.update(cx, |view, _| view.backend.started = false);
    assert!(!booting(cx), "never started");
    view.update(cx, |view, _| view.backend.started = true);
    assert!(booting(cx), "starting");
    let backend = Backend::start(&view, cx);
    assert!(!settled(cx), "spawned, not answered");
    assert!(booting(cx), "spawned, not answered");
    view.update(cx, |view, cx| view.refresh_state(cx));
    backend.settle(&view, cx, |read| {
        read.iter().any(|command| command == "get_available_models")
    });
    assert!(settled(cx));
    assert!(!booting(cx));
    backend.stop(&view, cx);
    assert!(settled(cx), "exited");

    view.update(cx, |view, _| {
        view.models.loaded = false;
        view.backend.status = super::state::BackendStatus::Failed("not found".into());
    });
    assert!(settled(cx), "failed to start");
}

/// A tab whose backend is still booting shows the models the same backend
/// answered last, not "Loading models…"; its own answer replaces them.
#[cfg(unix)]
#[gpui::test]
fn a_booting_tab_shows_the_models_its_backend_answered_last(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let names = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.models
                .available
                .iter()
                .map(|model| model.name.clone())
                .collect::<Vec<_>>()
        })
    };
    let backend = Backend::start(&view, cx);
    view.update(cx, |view, cx| {
        view.runs_on = Some(gentle_core::backend::Backend::Local);
        view.refresh_state(cx);
    });
    backend.settle(&view, cx, |read| {
        read.iter().any(|command| command == "get_available_models")
    });
    assert_eq!(names(cx), ["Claude"]);
    backend.stop(&view, cx);

    // The next start on the same backend, before its answer.
    view.update(cx, |view, cx| {
        view.models = super::state::Models::default();
        view.show_known_models(cx);
    });
    assert_eq!(names(cx), ["Claude"]);
    assert!(
        !view.read_with(cx, |view, _| view.models.loaded),
        "still its own to load"
    );

    // Another backend answered nothing yet: nothing to show.
    view.update(cx, |view, cx| {
        view.models = super::state::Models::default();
        view.runs_on = Some(gentle_core::backend::Backend::Wsl {
            distro: "Ubuntu".into(),
        });
        view.show_known_models(cx);
    });
    assert!(names(cx).is_empty());
}

/// Profiles opened before the tab's backend answered `get_available_models`
/// (just after connecting a provider) takes the list once it arrives,
/// instead of keeping the empty one it opened with.
#[gpui::test]
fn profiles_follows_the_models_its_tab_loads_later(cx: &mut TestAppContext) {
    use crate::features::profiles::ProfilesView;
    use gpui_kit::AppContext as _;

    let (view, cx) = tab(cx);
    let cwd = std::env::temp_dir().join(format!(
        "gentle-profiles-models-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&cwd).unwrap();
    let session = view.clone();
    let dir = cwd.clone();
    let profiles = cx.update(|window, cx| {
        cx.new(|cx| ProfilesView::new(dir, Vec::new(), Some(session), window, cx))
    });
    assert!(profiles.read_with(cx, |p, _| p.model_ids()).is_empty());

    view.update(cx, |view, cx| {
        view.models.available = vec![
            super::state::ModelInfo::parse(
                &json!({"provider": "anthropic", "id": "claude", "name": "Claude"}),
            )
            .unwrap(),
        ];
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(
        profiles.read_with(cx, |p, _| p.model_ids()),
        ["anthropic/claude"]
    );
    let _ = std::fs::remove_dir_all(&cwd);
}

/// A tab keeps the list it already has (a restart of the same tab) rather
/// than taking another tab's.
#[gpui::test]
fn a_tab_keeps_its_own_models_over_the_known_ones(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let model = |name: &str| {
        super::state::ModelInfo::parse(&json!({"provider": "p", "id": name, "name": name})).unwrap()
    };
    let local = gentle_core::backend::Backend::Local;
    let (other, own) = (model("Other"), model("Own"));
    view.update(cx, |view, cx| {
        super::known_models::remember(&local, std::slice::from_ref(&other), cx);
        view.runs_on = Some(local.clone());
        view.models.available = vec![own.clone()];
        view.show_known_models(cx);
    });
    assert_eq!(
        view.read_with(cx, |view, _| view.models.available.clone()),
        [own]
    );
}

/// A restored tab shows the conversation its session file holds while its
/// backend starts, instead of the welcome banner; the backend's
/// `get_messages` answer then replaces it, without doubling a message.
#[cfg(unix)]
#[gpui::test]
fn a_restored_conversation_shows_before_the_backend_answers(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let saved = std::env::temp_dir().join(format!(
        "gs-restored-{}-{}.jsonl",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let lines = [
        json!({"type": "session", "version": 3, "id": "s1", "cwd": "/w",
               "timestamp": "2026-01-01T00:00:00.000Z"}),
        json!({"type": "message", "id": "a", "parentId": null,
               "message": {"role": "user", "content": "hello"}}),
        json!({"type": "message", "id": "b", "parentId": "a",
               "message": {"role": "assistant", "content": [{"type": "text", "text": "hi there"}]}}),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(&saved, text).unwrap();

    view.update(cx, |view, cx| view.preload_session(saved.clone(), cx));
    assert!(drawn(cx, "user-text-0"), "the file's conversation is drawn");
    view.read_with(cx, |view, _| {
        assert!(!view.backend.is_ready(), "before the backend is up");
        assert!(!view.hero_shown(), "the banner gives way to it");
        assert_eq!(view.transcript.items.len(), 2);
    });

    let backend = Backend::start(&view, cx);
    view.update(cx, |view, cx| view.refresh_state(cx));
    backend.settle(&view, cx, |read| {
        read.iter().any(|command| command == "get_messages")
    });
    assert_eq!(user_texts(&view, cx), ["hello"]);
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.transcript.items.len(),
            1,
            "the backend's conversation replaced the file's"
        );
    });
    assert!(drawn(cx, "user-text-0"));
    backend.stop(&view, cx);
    let _ = std::fs::remove_file(&saved);
}

/// The backend's answer equal to what the file showed leaves the transcript
/// as it is: reloading it would clear the list's measurements and Markdown,
/// a visible flash of the whole conversation.
#[cfg(unix)]
#[gpui::test]
fn an_answer_equal_to_the_session_file_keeps_the_conversation_shown(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let saved = std::env::temp_dir().join(format!(
        "gs-restored-same-{}-{}.jsonl",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    // What the fake backend's `get_messages` answers.
    let lines = [
        json!({"type": "session", "version": 3, "id": "s1", "cwd": "/w",
               "timestamp": "2026-01-01T00:00:00.000Z"}),
        json!({"type": "message", "id": "a", "parentId": null,
               "message": {"role": "user", "content": "hello"}}),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(&saved, text).unwrap();

    view.update(cx, |view, cx| view.preload_session(saved.clone(), cx));
    assert!(drawn(cx, "user-text-0"), "the file's conversation is drawn");
    // A reload would clear this (it is keyed by item index).
    view.update(cx, |view, _| {
        view.expanded_code.insert((0, 0, 0));
    });

    let backend = Backend::start(&view, cx);
    view.update(cx, |view, cx| view.refresh_state(cx));
    backend.settle(&view, cx, |read| {
        read.iter().any(|command| command == "get_messages")
    });
    assert_eq!(user_texts(&view, cx), ["hello"]);
    view.read_with(cx, |view, _| {
        assert!(
            view.expanded_code.contains(&(0, 0, 0)),
            "the conversation shown was reloaded"
        );
        assert_eq!(view.backend.preload, super::state::Preload::Off);
    });
    backend.stop(&view, cx);
    let _ = std::fs::remove_file(&saved);
}

/// The file's conversation seeds the prompt history and the task list; a
/// backend that answers with no conversation, or another one, gets neither:
/// they go back to what they were before the file was shown.
#[gpui::test]
fn an_answer_other_than_the_session_file_drops_what_the_file_seeded(cx: &mut TestAppContext) {
    use super::state::Preload;
    let (view, cx) = tab(cx);
    let file = || {
        vec![
            json!({"role": "user", "content": "from the file"}),
            json!({"role": "assistant", "stopReason": "toolUse", "content": [
                {"type": "toolCall", "id": "t1", "name": "todo", "arguments": {}},
            ]}),
            json!({"role": "toolResult", "toolCallId": "t1", "isError": false,
                   "content": [{"type": "text", "text": "ok"}],
                   "details": {"gentleTodo": {"tasks": [{"title": "Ship it", "status": "pending"}]}}}),
        ]
    };
    let preload = |view: &mut SessionView, cx: &mut Context<SessionView>| {
        view.backend.preload = Preload::Reading;
        view.show_preloaded(file(), cx);
        assert_eq!(view.todo.tasks.len(), 1, "the file seeded its tasks");
        assert_eq!(view.prompt_history.older(""), Some("from the file"));
        std::mem::replace(&mut view.backend.preload, Preload::Off)
    };

    view.update(cx, |view, cx| {
        let shown = preload(view, cx);
        view.conversation_answered(shown, &[]);
        assert!(view.transcript.items.is_empty(), "no conversation");
        assert!(view.todo.tasks.is_empty());
        assert_eq!(view.prompt_history.older(""), None);
    });

    view.update(cx, |view, cx| {
        let shown = preload(view, cx);
        view.conversation_answered(
            shown,
            &[json!({"role": "user", "content": "from the backend"})],
        );
        assert_eq!(view.transcript.items.len(), 1);
        assert!(view.todo.tasks.is_empty());
        assert_eq!(view.prompt_history.older(""), Some("from the backend"));
        assert_eq!(view.prompt_history.older("from the backend"), None);
    });
}

/// The backend's conversation wins: a file read that lands after its
/// `get_messages` answer, or after the tab moved to another conversation,
/// shows nothing.
#[cfg(unix)]
#[gpui::test]
fn a_late_session_file_read_never_replaces_the_backends_conversation(cx: &mut TestAppContext) {
    use super::state::Preload;
    let stale = [json!({"role": "user", "content": "from the file"})];
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    view.update(cx, |view, cx| {
        view.backend.preload = Preload::Reading;
        view.refresh_state(cx);
    });
    backend.settle(&view, cx, |read| {
        read.iter().any(|command| command == "get_messages")
    });
    view.update(cx, |view, cx| view.show_preloaded(stale.to_vec(), cx));
    assert_eq!(user_texts(&view, cx), ["hello"]);

    view.update(cx, |view, cx| {
        view.backend.preload = Preload::Reading;
        view.reset_conversation();
        view.show_preloaded(stale.to_vec(), cx);
    });
    assert!(user_texts(&view, cx).is_empty(), "another conversation");
    backend.stop(&view, cx);
}

/// The conversation a notice is tied to: ⌘N and opening another session
/// replace it as soon as they are asked (the new session's startup notices
/// arrive before the answer); resuming the one shown (a restart) keeps it.
#[cfg(unix)]
#[gpui::test]
fn only_another_session_replaces_the_conversation(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let (shown, other) = (backend.dir.join("a.jsonl"), backend.dir.join("b.jsonl"));
    let get_states =
        |n: usize| move |read: &[String]| read.iter().filter(|c| *c == "get_state").count() >= n;
    let conversation =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.conversation());

    view.update(cx, |view, cx| {
        view.session_file = Some(shown.clone());
        view.open_session(shown.clone(), cx);
    });
    backend.settle(&view, cx, get_states(1));
    assert_eq!(conversation(cx), 0, "resuming the one shown");

    view.update_in(cx, |view, window, cx| view.new_session(window, cx));
    assert_eq!(conversation(cx), 1, "counted when asked");
    backend.settle(&view, cx, get_states(2));
    assert_eq!(conversation(cx), 1);

    view.update(cx, |view, cx| {
        view.session_file = Some(shown.clone());
        view.open_session(other.clone(), cx);
    });
    backend.settle(&view, cx, get_states(3));
    assert_eq!(conversation(cx), 2);
    backend.stop(&view, cx);
}

/// Osdy Office writes to the agent only once it is known which conversation a
/// message would reach.
#[cfg(unix)]
#[gpui::test]
fn the_office_knows_the_conversation_after_a_change_that_did_not_happen(cx: &mut TestAppContext) {
    for answer in ["cancel", "fail"] {
        let (view, cx) = tab(cx);
        let backend = Backend::start(&view, cx);
        std::fs::write(backend.dir.join(answer), "").unwrap();
        let conversation =
            |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.office_conversation());
        let before = conversation(cx);
        assert!(before.is_some());
        let new_session = json!({"type": "new_session"});
        for asked in [1, 2] {
            // The state's answer arrives while the change is under way.
            view.update(cx, |view, cx| {
                view.refresh_state(cx);
                for _ in 0..asked {
                    view.replace_session(new_session.clone(), cx);
                }
            });
            assert_eq!(conversation(cx), None);
            backend.settle(&view, cx, |read| {
                read.iter().filter(|c| *c == "new_session").count() >= asked
            });
            assert_eq!(conversation(cx), before, "{answer} {asked}");
        }
        // One that happened, with another asked meanwhile that didn't.
        std::fs::remove_file(backend.dir.join(answer)).unwrap();
        std::fs::write(backend.dir.join("gate"), "").unwrap();
        view.update(cx, |view, cx| {
            view.replace_session(new_session.clone(), cx);
            view.replace_session(json!({"type": "clone", "level": "refused"}), cx);
        });
        std::fs::remove_file(backend.dir.join("gate")).unwrap();
        backend.settle(&view, cx, |read| {
            read.iter().filter(|c| *c == "get_state").count() >= 3
        });
        assert_ne!(conversation(cx), before);
        assert!(conversation(cx).is_some());
        backend.stop(&view, cx);
    }
}

#[cfg(unix)]
#[gpui::test]
fn a_state_asked_before_a_change_does_not_tell_the_new_conversation(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let backend = Backend::start(&view, cx);
    let gate = backend.dir.join("gate");
    std::fs::write(&gate, "").unwrap();
    let conversation =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.office_conversation());
    let before = conversation(cx).unwrap();
    view.update(cx, |view, cx| {
        view.refresh_state(cx);
        view.replace_session(json!({"type": "new_session"}), cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while view.read_with(cx, |view, _| view.state_seen.is_none()) {
        assert!(std::time::Instant::now() < deadline, "no state");
        std::thread::sleep(std::time::Duration::from_millis(5));
        cx.run_until_parked();
    }
    assert_eq!(conversation(cx), None, "the old state answered");
    std::fs::remove_file(&gate).unwrap();
    backend.settle(&view, cx, |read| {
        read.iter().filter(|c| *c == "get_state").count() >= 2
    });
    assert_ne!(conversation(cx).unwrap().turn, before.turn);
    backend.stop(&view, cx);
}

/// A tab as the workspace pane draws it: the agent's view, cached, with its
/// live layer over it.
struct Pane(Entity<SessionView>);

impl gpui_kit::Render for Pane {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement as _, StyleRefinement, Styled as _};
        gpui_kit::div()
            .relative()
            .size_full()
            .child(
                self.0
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
            .child(self.0.read(cx).live_layer())
    }
}

/// A pane whose tab has a ready backend and its composer focused, with
/// typing particles on (the default) unless `reduce_motion`.
#[cfg(unix)]
fn typing_pane(
    cx: &mut TestAppContext,
    reduce_motion: bool,
    empty: bool,
) -> (Entity<SessionView>, &mut VisualTestContext, Backend) {
    use gpui_kit::AppContext as _;
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(reduce_motion);
    });
    let cwd = std::env::temp_dir();
    let (pane, cx) = cx.add_window_view(|window, cx| {
        Pane(cx.new(|cx| {
            let mut view = SessionView::new(cwd, None, window, cx, false);
            view.backend.started = true;
            // Composer assertions measure only the focus pulse and particles.
            // An empty tab also has an independently animated hero.
            if !empty {
                view.transcript
                    .load_messages(&[json!({"role": "user", "content": "Earlier prompt"})]);
            }
            view
        }))
    });
    let view = pane.read_with(cx, |pane, _| pane.0.clone());
    cx.update(|window, _| window.activate_window());
    let backend = Backend::start(&view, cx);
    cx.update(|window, cx| {
        let composer = view.read(cx).composer.clone();
        composer.update(cx, |state, cx| state.focus(window, cx));
    });
    cx.run_until_parked();
    // The focus pulse plays out first.
    frames_for(std::time::Duration::from_millis(600), cx);
    if !empty {
        assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
    }
    (view, cx, backend)
}

/// Deliver display frames, one every 16 ms, for `span`; how many of them
/// something asked for.
#[cfg(unix)]
fn frames_for(span: std::time::Duration, cx: &mut VisualTestContext) -> usize {
    let start = std::time::Instant::now();
    let mut asked = 0;
    while start.elapsed() < span {
        std::thread::sleep(std::time::Duration::from_millis(16));
        asked += cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    asked
}

/// Show `intro` from its start, with the whole banner, whatever the tab
/// picked and the user's `banner.json` says.
fn force_intro(view: &Entity<SessionView>, intro: Intro, cx: &mut VisualTestContext) {
    view.update(cx, |view, cx| {
        view.banner = BannerConfig::default();
        view.intro = intro;
        view.intro_started = Default::default();
        cx.notify();
    });
    cx.run_until_parked();
}

#[test]
fn an_agent_opens_with_either_intro() {
    assert_eq!(super::pick_intro(0), Intro::Orbit);
    assert_eq!(super::pick_intro(1), Intro::Terminal);
}

/// Either opening keeps animating without invalidating the cached session
/// pane, and the composer takes text meanwhile.
#[cfg(unix)]
#[gpui::test]
fn the_hero_intro_animates_without_redrawing_the_pane(cx: &mut TestAppContext) {
    let (view, cx, backend) = typing_pane(cx, false, true);
    let renders = || super::view::RENDERS.with(std::cell::Cell::get);
    for intro in [Intro::Orbit, Intro::Terminal] {
        force_intro(&view, intro, cx);
        let before = renders();
        assert!(frames_for(std::time::Duration::from_millis(200), cx) > 0);
        assert_eq!(renders(), before, "{intro:?}");
    }
    cx.simulate_keystrokes("a");
    assert_eq!(
        view.read_with(cx, |view, cx| view.composer.read(cx).value().to_string()),
        "a"
    );
    backend.stop(&view, cx);
}

/// The opening spans the pane with its own height below the header's space,
/// an island over the conversation hides it, and it leaves with the empty
/// state. Being drawn again neither picks another nor starts it over.
#[gpui::test]
fn the_hero_intro_keeps_its_place_and_start(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (pane, cx) = cx.add_window_view(|window, cx| {
        Pane(cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view
        }))
    });
    let view = pane.read_with(cx, |pane, _| pane.0.clone());
    for intro in [Intro::Orbit, Intro::Terminal] {
        force_intro(&view, intro, cx);
        let started = view.read_with(cx, |view, _| view.intro_started.get().copied());
        assert!(started.is_some());
        let width = view.read_with(cx, |view, _| view.pane_width.get());
        let bounds = cx.debug_bounds("session-hero-intro").unwrap();
        assert!((f32::from(bounds.size.width) - width).abs() <= 1.);
        let height = 80. + intro.size(BannerConfig::default(), width).1;
        assert!((f32::from(bounds.size.height) - height).abs() <= 1.);

        view.update(cx, |view, cx| view.ui_template("", cx));
        assert!(!drawn(cx, "session-hero-intro"), "{intro:?} over an island");
        view.update(cx, |view, cx| {
            view.genui.set_templates(None);
            cx.notify();
        });
        assert!(drawn(cx, "session-hero-intro"));
        view.read_with(cx, |view, _| {
            assert_eq!(view.intro, intro);
            assert_eq!(view.intro_started.get().copied(), started);
        });
    }
    view.update(cx, |view, cx| {
        view.transcript
            .load_messages(&[json!({"role": "user", "content": "Hi"})]);
        cx.notify();
    });
    assert!(!drawn(cx, "session-hero-intro"));
}

/// Typing emits a particle from the caret; it flies while it lives (frames are
/// asked for) and lands after its 900 ms (none are).
#[cfg(unix)]
#[gpui::test]
fn a_typing_particle_rises_from_the_caret_and_lands(cx: &mut TestAppContext) {
    let (view, cx, backend) = typing_pane(cx, false, false);
    let caret = view.read_with(cx, |view, cx| {
        let caret = view.composer.read(cx).prepaint_caret_geometry();
        caret
            .expect("the composer was drawn")
            .cursor_bounds()
            .origin
    });
    cx.simulate_keystrokes("a");
    let origins: Vec<_> = view.read_with(cx, |view, _| {
        view.typing_particles.iter().map(|(_, at, _)| *at).collect()
    });
    assert_eq!(origins, [caret]);
    assert!(frames_for(std::time::Duration::from_millis(200), cx) > 0);
    frames_for(std::time::Duration::from_millis(900), cx);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
    backend.stop(&view, cx);
}

/// With reduced motion the composer emits no particles and asks for no frame.
#[cfg(unix)]
#[gpui::test]
fn reduced_motion_emits_no_typing_particle(cx: &mut TestAppContext) {
    let (view, cx, backend) = typing_pane(cx, true, false);
    cx.simulate_keystrokes("a");
    assert!(view.read_with(cx, |view, _| view.typing_particles.is_empty()));
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
    backend.stop(&view, cx);
}

/// A particle's flight redraws only the tab's live layer: the conversation
/// is drawn for the keystroke and reused from its cache while it flies.
#[cfg(unix)]
#[gpui::test]
fn a_typing_particle_redraws_only_the_live_layer(cx: &mut TestAppContext) {
    let (view, cx, backend) = typing_pane(cx, false, false);
    let renders = || super::view::RENDERS.with(std::cell::Cell::get);
    cx.simulate_keystrokes("a");
    // The keystroke draws the tab, and so does the next frame: an edit
    // leaves it to draw once more, as the text area reports its moved caret
    // while it paints (gpui-base's input element), with or without particles.
    assert!(cx.update(|window, cx| window.simulate_next_frame(cx)) > 0);
    cx.run_until_parked();
    let flying = renders();
    assert!(frames_for(std::time::Duration::from_secs(1), cx) > 0);
    assert_eq!(
        renders() - flying,
        0,
        "SessionView renders during the flight"
    );
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
    backend.stop(&view, cx);
}

/// `n` numbered lines.
fn lines(n: usize) -> String {
    (1..=n).map(|i| format!("line {i}\n")).collect()
}

/// A loaded conversation's tool and shell cards show their title, subject
/// and line counts.
#[gpui::test]
fn loaded_tool_and_shell_cards_show_their_title_subject_and_line_count(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.transcript.load_messages(&[
            json!({"role": "user", "content": "run them"}),
            json!({"role": "assistant", "stopReason": "toolUse", "content": [
                {"type": "text", "text": "Running the tests."},
                {"type": "toolCall", "id": "t1", "name": "bash",
                 "arguments": {"command": "cargo test", "description": "Run the tests"}},
            ]}),
            json!({"role": "toolResult", "toolCallId": "t1", "isError": false,
                   "content": [{"type": "text", "text": lines(20)}], "details": {}}),
            json!({"role": "assistant", "stopReason": "stop",
                   "content": [{"type": "text", "text": "Done."}]}),
            json!({"role": "bashExecution", "command": "git status",
                   "output": lines(12), "exitCode": 0}),
        ]);
        cx.notify();
    });
    // The finished step shows its quiet line; the shell its card.
    assert!(drawn(cx, "step-row:Run the tests:cargo test"));
    assert!(drawn(cx, "step-row:Shell:"));
    assert!(drawn(cx, "fold:4 earlier lines"));
    assert!(!drawn(cx, "fold:12 earlier lines"));

    click(cx, "step-row:Run the tests:cargo test");
    assert!(drawn(cx, "fold:12 earlier lines"));
}

#[gpui::test]
fn live_action_sprite_tracks_running_tools(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (pane, cx) = cx.add_window_view(|window, cx| {
        Pane(cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view
        }))
    });
    let view = pane.read_with(cx, |pane, _| pane.0.clone());
    let send = |cx: &mut VisualTestContext, event: Value| {
        view.update_in(cx, |view, window, cx| {
            view.handle_batch(vec![pi_rpc::Incoming::Event(event)], window, cx);
        });
    };
    let start = |name: &str| {
        json!({
            "type": "tool_execution_start", "toolCallId": name, "toolName": name, "args": {},
        })
    };
    let end = |name: &str| {
        json!({
            "type": "tool_execution_end", "toolCallId": name, "toolName": name, "result": {},
        })
    };

    // Execution events are independent of the turn/streaming markers.
    send(cx, start("read"));
    assert!(drawn(cx, "live-action-sprite:Read"));

    send(cx, json!({"type": "agent_start"}));
    send(cx, start("bash"));
    // Even if Pi starts streaming the next message, the latest tool wins.
    send(
        cx,
        json!({"type": "message_start", "message": {"role": "assistant", "content": []}}),
    );
    assert!(drawn(cx, "live-action-sprite:Command"));
    assert!(!drawn(cx, "live-action-sprite:Read"));
    assert!(!drawn(cx, "live-action-sprite:Thinking"));

    send(cx, end("bash"));
    assert!(drawn(cx, "live-action-sprite:Read"));
    assert!(!drawn(cx, "live-action-sprite:Command"));

    send(cx, end("read"));
    assert!(drawn(cx, "live-action-sprite:Thinking"));
    assert!(!drawn(cx, "live-action-sprite:Read"));
}

/// A running tool's card follows its output: the line count it shows is the
/// latest output's.
#[gpui::test]
fn a_running_tools_card_shows_its_growing_output(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let update = |text: String| {
        json!({"type": "tool_execution_update", "toolCallId": "r1",
               "partialResult": {"content": [{"type": "text", "text": text}]}})
    };
    view.update(cx, |view, cx| {
        view.transcript
            .apply(&json!({"type": "tool_execution_start", "toolCallId": "r1",
            "toolName": "bash", "args": {"command": "npm test", "description": "Run npm"}}));
        view.transcript.apply(&update(lines(10)));
        cx.notify();
    });
    click(cx, "step-row:Run npm:npm test");
    assert!(drawn(cx, "fold:2 earlier lines"));

    view.update(cx, |view, cx| {
        view.transcript.apply(&update(lines(30)));
        cx.notify();
    });
    assert!(drawn(cx, "fold:22 earlier lines"));
    assert!(!drawn(cx, "fold:2 earlier lines"));
}

// Idle structured updates change the chrome only when the running counts do,
// so the workspace's background light follows them without a turn.
#[gpui::test]
fn idle_background_updates_emit_chrome_changed(cx: &mut TestAppContext) {
    use std::{cell::RefCell, rc::Rc};

    let (view, cx) = open(&[], cx);
    cx.run_until_parked();
    view.update(cx, |view, cx| view.sync_chrome(cx));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let observed = seen.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |view, event: &super::SessionEvent, cx| {
            if matches!(event, super::SessionEvent::ChromeChanged) {
                let view = view.read(cx);
                assert!(!view.is_running());
                let background = view.background();
                observed
                    .borrow_mut()
                    .push((background.subagents, background.jobs));
            }
        })
    });

    for (seq, event, data) in [
        (
            2,
            "agents_update",
            json!({"agents": [{
                "id": "agent-1", "agent": "worker", "status": "queued",
                "lastStep": "writing", "usage": {"total": 100, "cost": 0.01}
            }]}),
        ),
        (
            3,
            "agents_update",
            json!({"agents": [{
                "id": "agent-1", "agent": "worker", "status": "running",
                "lastStep": "writing", "usage": {"total": 100, "cost": 0.01}
            }]}),
        ),
        (
            4,
            "agents_update",
            json!({"agents": [{
                "id": "agent-1", "agent": "worker", "status": "waiting",
                "lastStep": "writing", "usage": {"total": 100, "cost": 0.01}
            }]}),
        ),
        (5, "jobs_update", json!({"jobs": []})),
    ] {
        view.update_in(cx, |view, window, cx| {
            view.handle_batch(
                vec![pi_rpc::Incoming::Ui(widget(json!({
                    "schema": SCHEMA, "kind": "event", "seq": seq,
                    "event": event, "data": data,
                })))],
                window,
                cx,
            );
        });
        cx.run_until_parked();
    }
    // The harness seeds one running job; a queued or waiting subagent
    // doesn't count, a running one does, and the emptied job list clears it.
    let mut seen = seen.borrow().clone();
    seen.dedup();
    assert_eq!(seen, [(0, 1), (1, 1), (0, 1), (0, 0)]);
}

// Any agent's running subagents and jobs reach the Pal, whatever tab it's in,
// and leave it when they finish.
#[gpui::test]
fn background_work_reaches_the_pal_while_it_runs(cx: &mut TestAppContext) {
    use gentle_core::pets::PetState;

    let (view, cx) = open(&[], cx);
    cx.run_until_parked();
    view.update(cx, |view, cx| view.sync_chrome(cx));
    let state = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| gentle_core::pets::state_for(crate::features::pets::signals(cx)))
    };
    // The harness seeds one running job.
    assert_eq!(state(cx), PetState::Jumping);
    for (seq, event, data, expected) in [
        (
            2,
            "agents_update",
            json!({"agents": [{
                "id": "agent-1", "agent": "worker", "status": "running",
                "lastStep": "writing", "usage": {"total": 100, "cost": 0.01}
            }]}),
            PetState::Jumping,
        ),
        (3, "jobs_update", json!({"jobs": []}), PetState::Jumping),
        (
            4,
            "agents_update",
            json!({"agents": [{
                "id": "agent-1", "agent": "worker", "status": "done",
                "lastStep": "writing", "usage": {"total": 100, "cost": 0.01}
            }]}),
            PetState::Idle,
        ),
    ] {
        view.update_in(cx, |view, window, cx| {
            view.handle_batch(
                vec![pi_rpc::Incoming::Ui(widget(json!({
                    "schema": SCHEMA, "kind": "event", "seq": seq,
                    "event": event, "data": data,
                })))],
                window,
                cx,
            );
        });
        cx.run_until_parked();
        assert_eq!(state(cx), expected, "after {event} {seq}");
    }
}

fn report_sleep_job(view: &Entity<SessionView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "tool_execution_end",
                "toolName": "bash_background",
                "toolCallId": "sleep-call",
                "result": {"details": {"gentleJobs": {
                    "jobId": "job-1", "kind": "command", "label": "sleep 90",
                    "status": "running", "exitCode": null,
                }}},
            }))],
            window,
            cx,
        );
    });
}

#[gpui::test]
fn a_seeded_empty_job_list_keeps_the_tool_reported_job_visible(cx: &mut TestAppContext) {
    let (view, cx) = open_with_jobs(&[], json!([]), cx);
    view.read_with(cx, |view, _| {
        assert!(!view.is_running());
        assert!(!view.jobs_visible());
        assert_eq!(view.background().jobs, 0);
    });

    report_sleep_job(&view, cx);
    view.read_with(cx, |view, _| {
        assert!(!view.is_running());
        let jobs = view.job_rows();
        let rows: Vec<_> = jobs.iter().map(|job| (job.id(), job.is_running())).collect();
        assert_eq!(
            (rows, view.jobs_visible(), view.background().jobs, view.chrome.as_ref().unwrap().background.jobs),
            (vec![("job-1", true)], true, 1, 1),
            "the tool result should show a running row, the Jobs chip, and a running job in background and chrome",
        );
    });

    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "message_end",
                "message": {
                    "role": "custom", "customType": "gentle-jobs.notice",
                    "details": {"gentleJobs": {"jobId": "job-1", "status": "exited", "exitCode": 0}},
                },
            }))],
            window,
            cx,
        );
        let jobs = view.job_rows();
        let rows: Vec<_> = jobs.iter().map(|job| (job.id(), job.is_running())).collect();
        assert_eq!(rows, [("job-1", false)]);
        assert!(!view.is_running());
        assert_eq!(view.background().jobs, 0);
        assert_eq!(view.chrome.as_ref().unwrap().background.jobs, 0);
    });
}

#[gpui::test]
fn an_idle_jobs_update_supersedes_the_tool_report_for_the_same_id(cx: &mut TestAppContext) {
    let (view, cx) = open_with_jobs(
        &[],
        json!([{"id": "job-2", "label": "npm test", "status": "running", "startedAt": 1}]),
        cx,
    );
    report_sleep_job(&view, cx);
    view.read_with(cx, |view, _| {
        let jobs = view.job_rows();
        let rows: Vec<_> = jobs
            .iter()
            .map(|job| (job.id(), job.is_running()))
            .collect();
        assert_eq!(rows, [("job-2", true), ("job-1", true)]);
        assert_eq!(view.background().jobs, 2);
        assert_eq!(view.chrome.as_ref().unwrap().background.jobs, 2);
    });

    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(widget(json!({
                "schema": SCHEMA, "kind": "event", "seq": 2, "event": "jobs_update",
                "data": {"jobs": [{
                    "id": "job-1", "label": "sleep 90", "status": "exited",
                    "startedAt": 1, "endedAt": 2, "exitCode": 0,
                }]},
            })))],
            window,
            cx,
        );
        let jobs = view.job_rows();
        let rows: Vec<_> = jobs
            .iter()
            .map(|job| (job.id(), job.is_running()))
            .collect();
        assert_eq!(rows, [("job-1", false)]);
        assert!(!view.is_running());
        assert_eq!(view.background().jobs, 0);
        assert_eq!(view.chrome.as_ref().unwrap().background.jobs, 0);
    });
}

#[gpui::test]
fn verifier_jobs_dropped_cancelled_job_does_not_come_back(cx: &mut TestAppContext) {
    let (view, cx) = open(&["cancel_job"], cx);
    view.update(cx, |view, cx| view.open_agents_panel(AgentsTab::Jobs, cx));
    assert!(drawn(cx, "job-row-job-1"));

    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "tool_execution_end",
                "toolName": "bash_background",
                "toolCallId": "start-job",
                "result": {"details": {"gentleJobs": {
                    "jobId": "job-1", "status": "running", "label": "sleep 90"
                }}}
            }))],
            window,
            cx,
        );
        assert_eq!((view.job_rows().len(), view.background().jobs), (1, 1));

        let send = view.desktop.cancel_job("job-1".into()).sends.remove(0);
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(response(
                send.request.request_id(),
                json!({"changed": true, "job": {
                    "id": "job-1", "label": "sleep 90", "status": "stopped",
                    "startedAt": 1, "endedAt": 2
                }}),
            ))],
            window,
            cx,
        );
        assert_eq!((view.job_rows().len(), view.background().jobs), (1, 0));

        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(widget(json!({
                "schema": SCHEMA, "kind": "event", "seq": 2,
                "event": "jobs_update", "data": {"jobs": []}
            })))],
            window,
            cx,
        );
        assert!(view.desktop.jobs_ready());
        let resources = view.resources();
        assert_eq!(
            (
                view.background().jobs,
                view.chrome.as_ref().unwrap().background.jobs,
                resources.jobs,
                resources.jobs_running,
            ),
            (0, 0, 0, 0),
        );
    });
    assert!(!drawn(cx, "job-row-job-1"));
}

#[gpui::test]
fn a_dropped_structured_job_does_not_show_its_finished_legacy_row(cx: &mut TestAppContext) {
    let (view, cx) = open_with_jobs(&[], json!([]), cx);
    report_sleep_job(&view, cx);
    view.update_in(cx, |view, window, cx| {
        let jobs = json!([{
            "id": "job-1", "label": "sleep 90", "status": "exited",
            "startedAt": 1, "endedAt": 2, "exitCode": 0,
        }]);
        view.handle_batch(
            vec![
                pi_rpc::Incoming::Event(json!({
                    "type": "message_end",
                    "message": {
                        "role": "custom", "customType": "gentle-jobs.notice",
                        "details": {"gentleJobs": {"jobId": "job-1", "status": "exited", "exitCode": 0}},
                    },
                })),
                pi_rpc::Incoming::Ui(widget(json!({
                    "schema": SCHEMA, "kind": "event", "seq": 2,
                    "event": "jobs_update", "data": {"jobs": jobs},
                }))),
            ],
            window,
            cx,
        );
        assert_eq!((view.resources().jobs, view.background().jobs), (1, 0));

        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(widget(json!({
                "schema": SCHEMA, "kind": "event", "seq": 3,
                "event": "jobs_update", "data": {"jobs": []},
            })))],
            window,
            cx,
        );
        assert_eq!((view.resources().jobs, view.background().jobs), (0, 0));
        assert!(!view.jobs_visible());
    });
}

// Reading a tool-reported job's output must not hide it while it runs.
#[gpui::test]
fn reading_a_tool_reported_jobs_output_keeps_it_visible(cx: &mut TestAppContext) {
    let (view, cx) = open_with_jobs(&["get_job_output"], json!([]), cx);
    report_sleep_job(&view, cx);
    view.update_in(cx, |view, window, cx| {
        assert_eq!(view.background().jobs, 1);
        view.desktop.output_mut().watch_job("job-1");
        let read = view.desktop.output_pump().sends.remove(0);
        view.handle_batch(
            vec![pi_rpc::Incoming::Ui(response(
                read.request.request_id(),
                json!({
                    "job": {"id": "job-1", "label": "sleep 90", "status": "running",
                            "startedAt": 1},
                    "output": "", "truncated": false,
                }),
            ))],
            window,
            cx,
        );
        assert_eq!((view.job_rows().len(), view.background().jobs), (1, 1));
        assert!(view.jobs_visible());
    });
}

// A job last seen running must not keep the light on once the backend exits.
#[gpui::test]
fn backend_exit_clears_the_background_light(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "tool_execution_end", "toolName": "bash_background",
                "result": {"details": {"gentleJobs": {"jobId": 7, "status": "running"}}},
            }))],
            window,
            cx,
        );
        assert_eq!(view.chrome.as_ref().unwrap().background.jobs, 1);
        view.handle_batch(vec![pi_rpc::Incoming::Exited(None)], window, cx);
        assert!(view.chrome.as_ref().unwrap().background.is_idle());
    });
}

#[cfg(unix)]
#[gpui::test]
fn reduced_motion_keeps_the_empty_hero_quiet(cx: &mut TestAppContext) {
    let (view, cx, backend) = typing_pane(cx, true, true);
    for intro in [Intro::Orbit, Intro::Terminal] {
        force_intro(&view, intro, cx);
        frames_for(std::time::Duration::from_millis(600), cx);
        assert!(view.read_with(cx, |view, _| view.hero_shown()));
        assert_eq!(
            frames_for(std::time::Duration::from_millis(200), cx),
            0,
            "{intro:?}"
        );
    }
    backend.stop(&view, cx);
}

/// A running tab with Esc bound to Abort, as the app binds it.
fn running_escape_tab(cx: &mut TestAppContext) -> (Entity<SessionView>, &mut VisualTestContext) {
    let (view, cx) = tab(cx);
    cx.update(|_, cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "escape",
            super::Abort,
            Some(super::CONTEXT),
        )]);
    });
    type_in_composer(&view, cx, "draft");
    view.update(cx, |view, cx| {
        view.transcript.running = true;
        view.sync_view(cx);
    });
    cx.run_until_parked();
    (view, cx)
}

fn release_escape(cx: &mut VisualTestContext) {
    cx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("escape").unwrap(),
    });
}

/// Through the keyboard: a held Esc is a repeat, never the second press,
/// and drops the first; two separate presses stop the turn.
#[gpui::test]
fn held_escape_is_not_a_second_press(cx: &mut TestAppContext) {
    let (view, cx) = running_escape_tab(cx);
    let stopping = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.live.stopping);
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx, |view, _| view.live.escape_stop.armed().is_some()));
    assert_eq!(stopping(cx), None, "one Esc only arms the stop");
    cx.simulate_keystrokes("escape");
    assert_eq!(stopping(cx), None, "a key repeat never stops");
    release_escape(cx);

    cx.simulate_keystrokes("escape");
    release_escape(cx);
    assert_eq!(stopping(cx), None);
    cx.simulate_keystrokes("escape");
    assert!(stopping(cx).is_some(), "the second press stops the turn");
}

/// Off macOS Ctrl+C copies selected text; that copy between two Esc
/// presses starts over like any other key.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn ctrl_c_copy_between_escapes_starts_over(cx: &mut TestAppContext) {
    let (view, cx) = running_escape_tab(cx);
    cx.simulate_keystrokes("escape");
    release_escape(cx);
    view.update(cx, |view, cx| {
        view.composer
            .update(cx, |state, cx| state.set_selected_range(0..5, cx));
    });
    cx.simulate_keystrokes("ctrl-c");
    release_ctrl_c(cx);
    view.read_with(cx, |view, _| {
        assert!(view.live.stopping.is_none());
        assert!(view.live.escape_stop.armed().is_none());
    });
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx, |view, _| view.live.stopping.is_none()));
}

/// A tab whose folder is gone says so and offers its ways out: trying
/// again (still gone, nothing starts), closing it, or a new conversation in
/// the workspace, both asked of the window.
#[gpui::test]
fn a_tab_whose_folder_is_gone_offers_its_ways_out(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let gone = std::env::temp_dir().join(format!("gs-gone-{}", std::process::id()));
    view.update(cx, |view, cx| {
        view.cwd = gone.clone();
        view.backend.pending_session = Some("conversation.jsonl".into());
        view.backend.status = super::state::BackendStatus::FolderMissing;
        cx.notify();
    });
    assert!(drawn(cx, "folder-missing-retry"));

    click(cx, "folder-missing-retry");
    view.read_with(cx, |view, _| {
        assert!(matches!(
            view.backend.status,
            super::state::BackendStatus::FolderMissing
        ));
        assert_eq!(view.session_file(), Some("conversation.jsonl".into()));
    });

    let (closes, _closing) = close_requests(&view, cx);
    let moves: Rc<RefCell<usize>> = Rc::default();
    let seen = moves.clone();
    let _moving = cx.cx.update(|cx| {
        cx.subscribe(&view, move |_, event: &super::SessionEvent, _| {
            if matches!(event, super::SessionEvent::NewInWorkspace) {
                *seen.borrow_mut() += 1;
            }
        })
    });
    click(cx, "folder-missing-close");
    assert_eq!(*closes.borrow(), 1);
    click(cx, "folder-missing-workspace");
    assert_eq!(*moves.borrow(), 1);
    // The tab itself moves nothing: the window does.
    view.read_with(cx, |view, _| assert_eq!(view.cwd(), &gone));
}

#[gpui::test]
fn a_new_chats_first_message_waits_for_the_model_to_be_named(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.name_chat_from("/model", cx);
        view.name_chat_from("!ls", cx);
        assert_eq!(view.title_pending, None);
        view.name_chat_from("fix the login bug", cx);
        let key = view.title_key();
        assert_eq!(view.titled, Some(key));
        // No model yet: the request waits for `get_state`.
        assert_eq!(
            view.title_pending,
            Some((key, "fix the login bug".to_string()))
        );
        view.title_pending = None;
        view.name_chat_from("and the signup one", cx);
        assert_eq!(view.title_pending, None, "one title per conversation");
    });
}

#[gpui::test]
fn a_name_set_by_hand_wins_over_a_late_title(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        let key = view.title_key();
        // Even unanswered (no backend here), the manual name stands.
        view.rename("Manual name".to_string(), cx);
        assert_eq!(view.named_by_hand, Some(key));
        assert!(!view.apply_chat_title(key, None, "Model title".into(), cx));
        view.name_chat_from("fix the login bug", cx);
        assert_eq!(view.title_pending, None);
    });
}

#[gpui::test]
fn a_late_title_never_names_another_conversation(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    let key = view.update(cx, |view, cx| {
        view.name_chat_from("fix the login bug", cx);
        // Change folders without launching a real backend there.
        view.backend.started = false;
        view.title_key()
    });
    let other = std::env::temp_dir();
    view.update_in(cx, |view, window, cx| view.change_cwd(other, window, cx));
    view.update(cx, |view, cx| {
        assert_ne!(
            view.title_key(),
            key,
            "another folder is another conversation"
        );
        assert_eq!(view.title_pending, None);
        assert!(!view.apply_chat_title(key, None, "Old title".into(), cx));
        let wrong_file = Some(std::path::PathBuf::from("/elsewhere.jsonl"));
        assert!(!view.apply_chat_title(view.title_key(), wrong_file, "Old".into(), cx));
        assert!(view.apply_chat_title(view.title_key(), view.session_file(), "New".into(), cx));
    });
}

#[gpui::test]
fn a_saved_chat_switched_to_waits_for_its_state_before_a_title(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update(cx, |view, cx| {
        view.models.current = super::state::ModelInfo::parse(&json!({"id": "test-model"}));
        // Switched: the model is known, this conversation's state is not.
        view.conversation += 1;
        view.name_chat_from("Continue the investigation", cx);
        let key = view.title_key();
        assert!(!view.name_chat_when_ready(cx), "waits for get_state");
        assert!(view.title_pending.is_some());
        // Its state says it has history: no title.
        view.state_seen = Some((key, 6));
        assert!(!view.name_chat_when_ready(cx));
        assert_eq!(view.title_pending, None);
        // One saved message is history too.
        view.conversation += 1;
        view.name_chat_from("Continue the investigation", cx);
        view.state_seen = Some((view.title_key(), 1));
        assert!(!view.name_chat_when_ready(cx));
        // A new chat, empty when its state answered, is named.
        view.conversation += 1;
        view.name_chat_from("Fix the login bug", cx);
        view.state_seen = Some((view.title_key(), 0));
        assert!(view.name_chat_when_ready(cx));
    });
}

#[gpui::test]
fn compaction_does_not_tween_from_a_known_percent_to_an_unknown_target(cx: &mut TestAppContext) {
    let (view, cx) = tab(cx);
    view.update_in(cx, |view, window, cx| {
        view.usage.context_percent = Some(80.);
        view.usage.context_window = None;
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({
                "type": "compaction_end",
                "result": {"tokensBefore": 160000, "estimatedTokensAfter": 40000}
            }))],
            window,
            cx,
        );

        assert_eq!(view.usage.context_percent, None);
        assert!(view.usage.context_ring_from.is_none());
    });
}

#[gpui::test]
fn compaction_core_paints_with_a_todo_island(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (pane, cx) = cx.add_window_view(|window, cx| {
        Pane(cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view.todo.apply(vec![gentle_core::tools::TodoTask {
                id: None,
                title: "Finish the change".into(),
                status: "in_progress".into(),
                note: None,
            }]);
            view
        }))
    });
    let view = pane.read_with(cx, |pane, _| pane.0.clone());
    view.update_in(cx, |view, window, cx| {
        view.handle_batch(
            vec![pi_rpc::Incoming::Event(json!({"type": "compaction_start"}))],
            window,
            cx,
        );
    });

    assert!(drawn(cx, "todo-island-checklist"));
    assert!(drawn(cx, "transcript-compaction-sweep"));
    cx.update(|window, cx| {
        let _ = window.draw(cx);
        let color: gpui_kit::Background = crate::shared::ui::info().into();
        let diameter = px(10.).scale(window.scale_factor());
        assert!(window.painted_quads().iter().any(|quad| {
            quad.background == color
                && quad.bounds.size.width == diameter
                && quad.bounds.size.height == diameter
        }));
    });
}

/// A tab inside the kit's `Root`, which dialogs need.
fn tab_in_root(cx: &mut TestAppContext) -> (Entity<SessionView>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let session = Rc::new(RefCell::new(None));
    let slot = session.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.backend.started = true;
            view
        });
        *slot.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = session.borrow_mut().take().unwrap();
    (view, cx)
}

/// Changing session while work runs in the tab asks first and changes
/// nothing until confirmed; an idle tab changes at once.
#[gpui::test]
fn changing_session_while_work_runs_asks_first(cx: &mut TestAppContext) {
    let (view, cx) = tab_in_root(cx);
    let conversation =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.conversation());
    let dialog = |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));

    let idle = conversation(cx);
    view.update_in(cx, |view, window, cx| view.new_session(window, cx));
    cx.run_until_parked();
    assert_ne!(conversation(cx), idle, "an idle tab switches at once");
    assert!(!dialog(cx));

    report_sleep_job(&view, cx);
    assert_eq!(view.read_with(cx, |view, _| view.running_work().jobs), 1);
    let busy = conversation(cx);
    view.update_in(cx, |view, window, cx| view.new_session(window, cx));
    cx.run_until_parked();
    assert_eq!(conversation(cx), busy, "a busy tab waits for the answer");
    assert!(dialog(cx), "it asks before switching");
}

/// The question opens in the tab's own window, even when another window
/// (one without the kit's root, like the desktop pet) is the active one.
#[gpui::test]
fn changing_session_while_work_runs_asks_in_the_session_window(cx: &mut TestAppContext) {
    struct BareWindow;
    impl Render for BareWindow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    let (view, cx) = tab_in_root(cx);
    report_sleep_job(&view, cx);
    let before = view.read_with(cx, |view, _| view.conversation());
    let other = cx
        .update(|_, cx| {
            cx.open_window(gpui_kit::WindowOptions::default(), |_, cx| {
                cx.new(|_| BareWindow)
            })
        })
        .unwrap();
    cx.update(|_, cx| {
        other
            .update(cx, |_, window, _| window.activate_window())
            .unwrap();
        assert_eq!(cx.active_window(), Some(other.into()));
    });

    view.update_in(cx, |view, window, cx| view.new_session(window, cx));
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(view.read_with(cx, |view, _| view.conversation()), before);
}
