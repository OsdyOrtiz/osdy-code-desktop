//! Closing the chosen session from the panel, in another window than its own.

use super::*;
use crate::features::workspace::Workspace;
use crate::features::workspaces::{SavedPane, SavedTab};
use crate::shared::pane::{PaneKind, PaneTree};
use gpui_kit::component::WindowExt as _;

fn in_window<R>(
    window: AnyWindowHandle,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
) -> R {
    TestAppContext::update(cx, |cx| {
        window.update(cx, |root, window, cx| {
            let root = root.downcast::<Root>().unwrap();
            let workspace = root_workspace(root.read(cx)).unwrap();
            workspace.update(cx, |workspace, cx| f(workspace, window, cx))
        })
    })
    .unwrap()
}

/// Whether each tab of each workspace started.
fn tabs(window: AnyWindowHandle, cx: &mut VisualTestContext) -> Vec<Vec<bool>> {
    in_window(window, cx, |workspace, window, cx| {
        let scope = window.window_handle().window_id().as_u64();
        let spaces = workspace.remote_workspaces(scope, cx);
        let started = |space: &gentle_core::remote::protocol::Workspace| {
            space.tabs.iter().map(|tab| tab.started).collect()
        };
        spaces.iter().map(started).collect()
    })
}

fn asks(window: AnyWindowHandle, cx: &mut VisualTestContext) -> bool {
    in_window(window, cx, |_, window, cx| window.has_active_dialog(cx))
}

fn press(window: AnyWindowHandle, key: &str, cx: &mut VisualTestContext) {
    let mut cx = VisualTestContext::from_window(window, cx);
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
}

fn works(agent: &Agent, cx: &mut VisualTestContext) {
    agent.receive(vec![Incoming::Event(json!({"type": "agent_start"}))], cx);
    assert!(agent.view.read_with(cx, |view, _| view.busy()));
}

/// Two workspaces: "Open" without tabs and "Saved" with `count` tabs that
/// haven't started, all on the conversation `file`.
fn dormant(cx: &mut TestAppContext, dir: &TestDir, count: usize) -> AnyWindowHandle {
    let file = dir.join("shared.jsonl");
    std::fs::write(&file, "").unwrap();
    let cwd = dir.join("missing-cwd");
    let tab = SavedTab {
        layout: PaneTree::Leaf(SavedPane {
            kind: PaneKind::Agent,
            cwd: cwd.clone(),
            path: None,
            session: Some(file),
            browser: None,
            database: None,
        }),
        pinned: false,
        focused: 0,
    };
    let made = Rc::new(RefCell::new(None));
    let out = made.clone();
    with_remote_test_workspace(cx, cwd, vec![tab; count], move |_, window, _| {
        *out.borrow_mut() = Some(window.window_handle());
    });
    made.take().unwrap()
}

/// Start the `ix`th tab of "Saved", without its backend.
fn start(window: AnyWindowHandle, ix: usize, cx: &mut VisualTestContext) {
    in_window(window, cx, |workspace, window, cx| {
        let scope = window.window_handle().window_id().as_u64();
        let tab = workspace.remote_workspaces(scope, cx)[1].tabs[ix]
            .id
            .clone();
        workspace.start_remote_tab(&tab, window, cx).unwrap();
    });
}

#[gpui::test]
fn closing_a_busy_session_asks_in_its_window_and_only_for_what_was_drawn(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let agents = agents(cx, &dir, "one", 2);
    let (agent, window) = (&agents[0], agents[0].window);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    choose(&office, agent, cx);
    works(agent, cx);

    click("office-close", cx);
    assert!(asks(window, cx));
    press(window, "escape", cx);
    assert!(!asks(window, cx));
    assert_eq!(tabs(window, cx), [vec![true; 2], vec![]]);

    // The answer comes when the agent has another conversation.
    click("office-close", cx);
    assert!(asks(window, cx));
    let other = dir.join("other.jsonl");
    std::fs::write(&other, "").unwrap();
    agent.switches(cx, |view, _, cx| view.resume_when_ready(other, cx));
    press(window, "enter", cx);
    assert!(!asks(window, cx));
    assert_eq!(tabs(window, cx), [vec![true; 2], vec![]]);
    // The panel didn't hear of the new conversation yet either.
    click("office-close", cx);
    assert!(cx.debug_bounds("office-close-refused").is_some());
    assert_eq!(tabs(window, cx), [vec![true; 2], vec![]]);

    poll(&office, cx);
    works(agent, cx);
    click("office-close", cx);
    assert!(asks(window, cx));
    press(window, "enter", cx);
    assert_eq!(tabs(window, cx), [vec![true], vec![]]);
    in_window(window, cx, |workspace, _, _| {
        let left = crate::features::remote::agent_id(agents[1].view.entity_id());
        assert!(workspace.remote_session(&left).is_some());
    });

    // The last tab of its workspace: that asks as always.
    poll(&office, cx);
    choose(&office, &agents[1], cx);
    click("office-close", cx);
    assert_eq!(tabs(window, cx), [vec![], vec![]] as [Vec<bool>; 2]);
    assert!(asks(window, cx));
}

#[gpui::test]
fn a_session_in_several_panes_lists_them_and_closes_only_the_chosen_one(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let window = dormant(cx, &dir, 4);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    start(window, 0, cx);
    start(window, 1, cx);
    poll(&office, cx);
    let agent = office.read_with(cx, |office, _| {
        assert_eq!(office.sessions.len(), 1);
        office.sessions[0].target.clone().unwrap().agent
    });
    let agent = agent.upgrade().unwrap();
    agent.update(cx, |agent, _| agent.expect_reply_for_test());
    let panel = panel(&office, cx);
    let places = |cx: &mut VisualTestContext| {
        panel.read_with(cx, |panel, _| match &panel.closing {
            Some(crate::features::office::panel::Closing::Choose { copies, .. }) => {
                copies.iter().map(|copy| copy.place.clone()).collect()
            }
            _ => Vec::new(),
        })
    };

    click("office-close", cx);
    assert_eq!(
        places(cx),
        [
            "Saved · tab 1",
            "Saved · tab 2",
            "Saved · tab 3 · not started",
            "Saved · tab 4 · not started"
        ]
    );
    let all = [vec![], vec![true, true, false, false]];
    assert_eq!(tabs(window, cx), all);
    click("office-close-cancel", cx);
    assert!(cx.debug_bounds("office-close-copy-0").is_none());
    assert_eq!(tabs(window, cx), all);

    // Busy, but it goes on in the other pane: nothing to ask.
    click("office-close", cx);
    click("office-close-copy-1", cx);
    assert!(!asks(window, cx));
    assert_eq!(tabs(window, cx), [vec![], vec![true, false, false]]);
    assert!(agent.read_with(cx, |agent, _| agent.busy()));

    // The list goes stale: its first pane isn't the one it was.
    click("office-close", cx);
    in_window(window, cx, |workspace, window, cx| {
        let scope = window.window_handle().window_id().as_u64();
        let tab = workspace.remote_workspaces(scope, cx)[1].tabs[1].id.clone();
        workspace.close_remote_tab(&tab, window, cx).unwrap();
    });
    click("office-close-copy-2", cx);
    assert!(cx.debug_bounds("office-close-refused").is_some());
    assert_eq!(tabs(window, cx), [vec![], vec![true, false]]);

    click("office-close", cx);
    click("office-close-copy-1", cx);
    assert_eq!(tabs(window, cx), [vec![], vec![true]]);
    // Its only pane now: closing stops it, so that asks.
    click("office-close", cx);
    assert!(asks(window, cx));
    assert_eq!(tabs(window, cx), [vec![], vec![true]]);
}

#[gpui::test]
fn a_session_that_has_not_started_closes_without_starting(cx: &mut TestAppContext) {
    init(cx);
    let dir = TestDir::new();
    let window = dormant(cx, &dir, 2);
    let (office, cx) = cx.add_window_view(OfficeView::new);
    poll(&office, cx);
    let chosen = |cx: &mut VisualTestContext| {
        office.read_with(cx, |office, _| {
            (office.selected.clone().unwrap(), office.sessions.len())
        })
    };
    let before = chosen(cx);
    click("office-close", cx);
    click("office-close-copy-0", cx);
    assert_eq!(tabs(window, cx), [vec![], vec![false]]);
    poll(&office, cx);
    assert_eq!(chosen(cx), before, "the same office goes on");

    // Started since it was drawn: not the session shown.
    start(window, 0, cx);
    click("office-close", cx);
    assert!(cx.debug_bounds("office-close-refused").is_some());
    assert_eq!(tabs(window, cx), [vec![], vec![true]]);
}
