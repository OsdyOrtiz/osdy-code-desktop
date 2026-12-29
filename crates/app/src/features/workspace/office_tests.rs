use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui::TestAppContext;
use gpui_kit::{App, Window};

use super::tab_panel::tests::with_workspace;
use super::{
    OpenFiles, PaneKind, PaneTree, SavedPane, SavedState, SavedTab, Space, SplitAxis, Tab,
    TabState, Workspace, tab_id,
};
use crate::features::office::TestDir;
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
        state: TabState::Unbuilt(saved(PaneKind::History, &cwd)),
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
        ws.append_pane_tab(0, idle);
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
        let own_id = |pane| Workspace::remote_agent_id(ws.panes[pane].session.as_ref().unwrap());
        let (idle_id, split_id, agent_id) = (own_id(&idle), own_id(&first), own_id(&second));
        let lazy_id = format!("{}/0", tab_id(scope, 1));
        let entries = ws.office_sessions(window.window_handle(), cx);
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
        let after = ws.office_sessions(window.window_handle(), cx);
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

/// A split saved with Gentle Tower in it, from the file to the window: Office
/// takes whole tabs, so it opens in its own beside the panes it was with.
#[gpui::test]
fn a_split_saved_with_tower_restores_the_office_and_the_other_panes(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let cwd = std::env::temp_dir();
    let path = dir.join("workspaces.json");
    let pane = |kind: &str| json!({"leaf": {"kind": kind, "cwd": cwd}});
    let file = json!({"version": 1, "current": 0, "workspaces": [{
        "name": "One", "root": cwd, "active_tab": 0, "tabs": [{"focused": 1, "layout": {"split": {
            "axis": "horizontal", "ratio": 0.5,
            "first": pane("tower"),
            "second": {"split": {
                "axis": "vertical", "ratio": 0.25,
                "first": pane("agent"), "second": pane("history")
            }}
        }}}]
    }]});
    std::fs::write(&path, file.to_string()).unwrap();
    let mut state = crate::features::workspaces::load_from(&path).unwrap();
    let saved = state.workspaces.remove(0).tabs.remove(0);
    let mut space = Space::new("One".into(), cwd);
    space.tabs.push(Tab {
        id: 1,
        pinned: saved.pinned,
        state: TabState::Unbuilt(saved),
    });
    with_workspace(cx, vec![space], 0, |ws, window, cx| {
        crate::app::integration::register(cx);
        ws.activate(0, window, cx);
        let kinds: Vec<Vec<_>> = ws.spaces[0]
            .tabs
            .iter()
            .map(|tab| {
                tab.leaves()
                    .into_iter()
                    .filter_map(|id| ws.pane_kind(id))
                    .collect()
            })
            .collect();
        assert_eq!(
            kinds,
            [
                vec![PaneKind::Agent, PaneKind::History],
                vec![PaneKind::Office]
            ]
        );
        assert_eq!(
            ws.pane_kind(ws.focused_pane().unwrap()),
            Some(PaneKind::Agent)
        );
    });
}

fn lazy(id: usize, layout: PaneTree<SavedPane>) -> Tab {
    Tab {
        id,
        pinned: false,
        state: TabState::Unbuilt(SavedTab {
            layout,
            focused: 0,
            pinned: false,
        }),
    }
}

fn split(first: PaneTree<SavedPane>, second: PaneTree<SavedPane>) -> PaneTree<SavedPane> {
    PaneTree::Split {
        axis: SplitAxis::Horizontal,
        ratio: 0.5,
        first: Box::new(first),
        second: Box::new(second),
    }
}

fn agent_on(cwd: &Path, session: &Path) -> PaneTree<SavedPane> {
    PaneTree::Leaf(SavedPane {
        kind: PaneKind::Agent,
        cwd: cwd.to_path_buf(),
        path: None,
        session: Some(session.to_path_buf()),
        browser: None,
    })
}

/// Each office's id and whether its session started.
fn offices(ws: &Workspace, window: &Window, cx: &App) -> Vec<(String, bool)> {
    ws.office_sessions(window.window_handle(), cx)
        .into_iter()
        .map(|office| (office.state.id, office.state.started))
        .collect()
}

#[gpui::test]
fn an_agent_mirrored_in_several_tabs_has_one_office_with_its_own_id(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let file = dir.join("live.jsonl");
    std::fs::write(&file, "").unwrap();
    let cwd = dir.join("missing-cwd");
    let mut space = Space::new("One".into(), cwd.clone());
    // The mirror's tab comes first.
    space.tabs.push(lazy(1, agent_on(&cwd, &file)));
    with_workspace(cx, vec![space], 0, move |ws, window, cx| {
        let live = ws
            .new_pane(PaneKind::Agent, cwd, None, Some(file), window, cx)
            .unwrap();
        ws.append_pane_tab(0, live);
        let session = ws.panes[&live].session.clone().unwrap();
        let only = [(Workspace::remote_agent_id(&session), true)];
        assert_eq!(offices(ws, window, cx), only, "a lazy mirror isn't listed");
        ws.ensure_tab_built(0, 0, window, cx);
        let mirror = ws.spaces[0].tabs[0].leaves()[0];
        assert_eq!(ws.panes[&mirror].session.as_ref(), Some(&session));
        assert_eq!(offices(ws, window, cx), only);
        ws.close_pane_now(live, window, cx);
        assert_eq!(offices(ws, window, cx), only);
    });
}

#[gpui::test]
fn a_restored_split_has_an_office_per_agent_that_keeps_its_id(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let file = dir.join("shared.jsonl");
    std::fs::write(&file, "").unwrap();
    let cwd = dir.join("missing-cwd");
    let leaf = |kind| PaneTree::Leaf(saved(kind, &cwd).layout.leaves().remove(0));
    let mut space = Space::new("One".into(), cwd.clone());
    space.tabs = vec![
        lazy(
            1,
            split(
                leaf(PaneKind::Agent),
                split(leaf(PaneKind::Terminal), agent_on(&cwd, &file)),
            ),
        ),
        lazy(2, agent_on(&cwd, &file)),
    ];
    with_workspace(cx, vec![space], 0, move |ws, window, cx| {
        let tab = tab_id(window.window_handle().window_id().as_u64(), 1);
        let (first, second) = (format!("{tab}/0"), format!("{tab}/2"));
        let both = |one, two| [(first.clone(), one), (second.clone(), two)];
        assert_eq!(offices(ws, window, cx), both(false, false));
        // The shared conversation starts from its later tab.
        ws.ensure_tab_built(0, 1, window, cx);
        assert_eq!(
            offices(ws, window, cx),
            [(first.clone(), false), (second.clone(), true)]
        );
        ws.ensure_tab_built(0, 0, window, cx);
        assert_eq!(offices(ws, window, cx), both(true, true));
        let sibling = ws.spaces[0].tabs[0].leaves()[0];
        ws.close_pane_now(sibling, window, cx);
        assert_eq!(offices(ws, window, cx), [(second, true)]);
    });
}

#[gpui::test]
fn an_agent_that_leaves_a_shared_conversation_keeps_the_office_it_took(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let (file, other) = (dir.join("shared.jsonl"), dir.join("other.jsonl"));
    std::fs::write(&file, "").unwrap();
    std::fs::write(&other, "").unwrap();
    let cwd = dir.join("missing-cwd");
    let mut space = Space::new("One".into(), cwd.clone());
    space.tabs = vec![
        lazy(1, agent_on(&cwd, &file)),
        lazy(2, agent_on(&cwd, &file)),
    ];
    with_workspace(cx, vec![space], 0, move |ws, window, cx| {
        let taken = offices(ws, window, cx)[0].0.clone();
        ws.ensure_tab_built(0, 1, window, cx);
        assert_eq!(offices(ws, window, cx), [(taken.clone(), true)]);
        let pane = ws.spaces[0].tabs[1].leaves()[0];
        let agent = ws.panes[&pane].session.clone().unwrap();
        agent.update(cx, |agent, cx| agent.resume_when_ready(other, cx));

        let both = offices(ws, window, cx);
        let own = both[0].0.clone();
        assert_ne!(own, taken);
        assert_eq!(both, [(own.clone(), false), (taken.clone(), true)]);
        assert_eq!(offices(ws, window, cx), both);
        ws.ensure_tab_built(0, 0, window, cx);
        assert_eq!(
            offices(ws, window, cx),
            [(own.clone(), true), (taken, true)]
        );
        ws.close_pane_now(pane, window, cx);
        assert_eq!(offices(ws, window, cx), [(own, true)]);
    });
}

#[gpui::test]
fn tabs_whose_saved_conversation_is_gone_are_separate_offices(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let gone = dir.join("gone.jsonl");
    let cwd = dir.join("missing-cwd");
    let mut space = Space::new("One".into(), cwd.clone());
    space.tabs = vec![
        lazy(1, agent_on(&cwd, &gone)),
        lazy(2, agent_on(&cwd, &gone)),
    ];
    with_workspace(cx, vec![space], 0, move |ws, window, cx| {
        let before = offices(ws, window, cx);
        ws.ensure_tab_built(0, 0, window, cx);
        ws.ensure_tab_built(0, 1, window, cx);
        let built = offices(ws, window, cx);
        assert_eq!(built.len(), 2, "each opens its own agent");
        let ids = |offices: &[(String, bool)]| {
            offices.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(ids(&before), ids(&built));
    });
}

#[test]
fn each_conversation_file_is_looked_up_once_per_feed() {
    let looked_up = std::cell::RefCell::new(Vec::new());
    // `other/` is another way to the same folder; `gone` files don't exist.
    let resolve = |path: &Path| {
        looked_up.borrow_mut().push(path.to_path_buf());
        let path = path.to_str().unwrap();
        (!path.contains("gone")).then(|| path.replace("other/", "real/").into())
    };
    let live = ["real/a", "real/a", "gone/live"].map(PathBuf::from);
    let mut files = OpenFiles::new(live.into_iter());
    let mut opens = |file: &str| files.opens_another(Path::new(file), resolve);
    assert!(!opens("real/a"));
    assert!(!opens("gone/live"));
    assert!(
        looked_up.borrow().is_empty(),
        "the same path needs no lookup"
    );
    for _ in 0..2 {
        assert!(!opens("other/a"));
        assert!(opens("gone/b"));
    }
    assert!(opens("other/c"));
    assert!(!opens("real/c") && !opens("other/c") && !opens("real/c"));
    let mut looked_up = looked_up.take();
    looked_up.sort();
    let once = [
        "gone/b",
        "gone/live",
        "other/a",
        "other/c",
        "real/a",
        "real/c",
    ];
    assert_eq!(looked_up, once.map(PathBuf::from));
}
