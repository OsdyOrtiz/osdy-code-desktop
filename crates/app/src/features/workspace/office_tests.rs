use std::{path::Path, rc::Rc};

use gpui::TestAppContext;

use super::tab_panel::tests::with_workspace;
use super::{
    PaneKind, PaneTree, SavedPane, SavedState, SavedTab, Space, SplitAxis, Tab, TabState,
    Workspace, tab_id,
};
use pi_rpc::{Incoming, UiMethod, UiRequest};
use serde_json::json;

fn saved(kind: PaneKind, cwd: &Path) -> SavedTab {
    SavedTab {
        layout: PaneTree::Leaf(SavedPane {
            kind,
            cwd: cwd.to_path_buf(),
            path: None,
            session: None,
            browser: None,
        }),
        focused: 0,
        pinned: false,
    }
}

#[gpui::test]
fn office_feed_orders_agent_tabs_and_keeps_the_lazy_tabs_id(cx: &mut TestAppContext) {
    let cwd = std::env::temp_dir();
    let one = Space::new("One".into(), cwd.clone());
    let mut two = Space::new("Two".into(), cwd.clone());
    two.tabs.push(Tab {
        id: 1,
        pinned: false,
        state: TabState::Unbuilt(saved(PaneKind::Agent, &cwd)),
    });
    two.tabs.push(Tab {
        id: 2,
        pinned: false,
        state: TabState::Unbuilt(saved(PaneKind::Tower, &cwd)),
    });
    with_workspace(cx, vec![one, two], 0, move |ws, window, cx| {
        let scope = window.window_handle().window_id().as_u64();
        let idle = ws
            .new_pane(PaneKind::Agent, cwd.clone(), None, None, window, cx)
            .unwrap();
        let term = ws
            .new_pane(PaneKind::Terminal, cwd.clone(), None, None, window, cx)
            .unwrap();
        let first = ws
            .new_pane(PaneKind::Agent, cwd.clone(), None, None, window, cx)
            .unwrap();
        let second = ws
            .new_pane(PaneKind::Agent, cwd, None, None, window, cx)
            .unwrap();
        let idle_tab = ws.append_pane_tab(0, idle);
        ws.append_pane_tab(0, term);
        let split_tab = ws.append_pane_tab(0, first);
        ws.spaces[0].tabs[split_tab]
            .built_tree_mut()
            .unwrap()
            .split(&first, second, SplitAxis::Horizontal);
        let agent = ws.panes[&second].session.clone().unwrap();
        agent.update(cx, |agent, cx| {
            let request = |id: &str, method| {
                Incoming::Ui(UiRequest {
                    id: id.into(),
                    timeout: None,
                    method,
                })
            };
            agent.receive_for_test(
                vec![
                    request(
                        "title",
                        UiMethod::SetTitle {
                            title: "Split teammate".into(),
                        },
                    ),
                    Incoming::Event(json!({"type": "agent_start"})),
                    request(
                        "helpers",
                        UiMethod::SetWidget {
                            key: "gentle-agents".into(),
                            lines: Some(vec![json!({
                        "schema": gentle_core::activity::SCHEMA, "summary": {"running": 3},
                        "tasks": [
                            {"summary": {"id": "a", "agent": "worker", "status": "queued"}},
                            {"summary": {"id": "b", "agent": "verify", "status": "running"}},
                            {"summary": {"id": "c", "agent": "explore", "status": "waiting"}},
                            {"summary": {"id": "d", "agent": "worker", "status": "done"}}
                        ]
                    }).to_string()]),
                            placement: None,
                        },
                    ),
                    request(
                        "question",
                        UiMethod::Confirm {
                            title: "Confirm".into(),
                            message: "Continue?".into(),
                        },
                    ),
                ],
                window,
                cx,
            );
        });
        let idle_id = tab_id(scope, ws.spaces[0].tabs[idle_tab].id);
        let split_id = tab_id(scope, ws.spaces[0].tabs[split_tab].id);
        let agent_id = Workspace::remote_agent_id(&agent);
        let lazy_id = tab_id(scope, 1);
        let entries = ws.office_sessions(scope, cx);
        let states: Vec<_> = entries
            .iter()
            .map(|s| {
                (
                    &s.state.id,
                    s.state.started,
                    s.state.running,
                    s.state.needs_you,
                )
            })
            .collect();
        assert_eq!(
            states,
            [
                (&idle_id, true, false, false),
                (&split_id, true, false, false),
                (&agent_id, true, true, true),
                (&lazy_id, false, false, false),
            ]
        );
        assert_eq!(entries[2].title, "Split teammate");
        let helpers: Vec<_> = entries[2]
            .state
            .helpers
            .iter()
            .map(|h| (h.id.as_str(), h.agent.as_str(), h.queued))
            .collect();
        assert_eq!(
            helpers,
            [
                ("a", "worker", true),
                ("b", "verify", false),
                ("c", "explore", false)
            ]
        );
        assert!(
            entries
                .iter()
                .enumerate()
                .all(|(i, s)| i == 2 || s.state.helpers.is_empty())
        );
        ws.ensure_tab_built(1, 0, window, cx);
        let after = ws.office_sessions(scope, cx);
        assert_eq!(after[3].state.id, lazy_id);
        assert!(after[3].state.started);
        assert!(after[3].state.helpers.is_empty());
    });
}

#[gpui::test]
fn office_opens_once_and_reveals_the_restored_tab_in_another_workspace(cx: &mut TestAppContext) {
    let cwd = std::env::temp_dir();
    let snapshot = Rc::new(std::cell::RefCell::new(None));
    let published = snapshot.clone();
    with_workspace(
        cx,
        vec![
            Space::new("One".into(), cwd.clone()),
            Space::new("Two".into(), cwd.clone()),
        ],
        0,
        move |ws, window, cx| {
            crate::app::integration::register(cx);
            ws.open_office(Some(1), window, cx);
            let id = ws
                .tab()
                .expect("Office opens in the requested workspace")
                .id;
            ws.switch_workspace(0, window, cx);
            ws.run_palette_action(crate::features::palette::PaletteAction::Office, window, cx);
            assert_eq!(ws.current, 1);
            assert_eq!(ws.tab().unwrap().id, id);
            assert!(ws.spaces[0].tabs.is_empty());
            let bytes = serde_json::to_vec(&ws.snapshot(cx)).unwrap();
            assert!(
                std::str::from_utf8(&bytes)
                    .unwrap()
                    .contains("\"kind\":\"office\"")
            );
            *published.borrow_mut() = Some(serde_json::from_slice::<SavedState>(&bytes).unwrap());
        },
    );
    let mut restored = Space::new("Two".into(), cwd.clone());
    let tabs = snapshot
        .borrow_mut()
        .take()
        .unwrap()
        .workspaces
        .swap_remove(1)
        .tabs;
    restored.tabs = tabs
        .into_iter()
        .map(|saved| Tab {
            id: 1,
            pinned: saved.pinned,
            state: TabState::Unbuilt(saved),
        })
        .collect();
    with_workspace(
        cx,
        vec![Space::new("One".into(), cwd), restored],
        0,
        |ws, window, cx| {
            crate::app::integration::register(cx);
            ws.open_office(None, window, cx);
            assert_eq!(ws.current, 1);
            assert_eq!(ws.tab().unwrap().id, 1);
            assert_eq!(
                ws.pane_kind(ws.focused_pane().unwrap()),
                Some(PaneKind::Office)
            );
            assert_eq!(
                ws.pane_title(ws.focused_pane().unwrap()).as_ref(),
                "Osdy Office"
            );
            assert!(!ws.can_tile_current(None));
            assert!(ws.spaces[0].tabs.is_empty());
            assert_eq!(ws.spaces[1].tabs.len(), 1);
        },
    );
}
