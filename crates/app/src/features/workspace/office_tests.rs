use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use gpui_kit::{AnyWindowHandle, App, Entity, Window, px, size};

use super::tab_panel::tests::with_workspace;
use super::{
    CloseOverlay, OpenFiles, Overlay, PaneKind, PaneTree, SavedPane, SavedState, SavedTab, Space,
    SplitAxis, Tab, TabState, Workspace, tab_id, with_remote_test_workspace,
};
use crate::features::office::{OfficeView, TestDir};
use crate::features::session::SessionView;
use crate::features::sessions::{SessionsEvent, SessionsView};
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
            database: None,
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
        database: None,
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

/// A drawn window whose shown tab is Osdy Office, after `agents` busy agent
/// tabs and with `lazy` tabs in its other workspace. No folder of theirs
/// exists, so nothing starts a backend.
struct OfficeWindow {
    workspace: Entity<Workspace>,
    window: AnyWindowHandle,
    agents: Vec<Entity<SessionView>>,
}

/// What a session has that opening another one must leave alone.
type Conversation = (Option<PathBuf>, u64, PathBuf, usize, bool);

impl OfficeWindow {
    fn open(cx: &mut TestAppContext, dir: &TestDir, agents: usize, lazy: Vec<SavedTab>) -> Self {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::app_update::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
            SessionsView::use_test_home(dir.join("home"), cx);
        });
        let made = Rc::new(std::cell::RefCell::new(None));
        let (out, root) = (made.clone(), dir.join("missing-cwd"));
        let files: Vec<_> = (0..agents)
            .map(|ix| dir.join(&format!("other-{ix}.jsonl")))
            .collect();
        with_remote_test_workspace(cx, root.clone(), lazy, move |ws, window, cx| {
            crate::app::integration::register(cx);
            let agents = files
                .into_iter()
                .map(|file| {
                    std::fs::write(&file, "").unwrap();
                    let pane = ws
                        .new_pane(PaneKind::Agent, root.clone(), None, Some(file), window, cx)
                        .unwrap();
                    ws.append_pane_tab(0, pane);
                    let agent = ws.panes[&pane].session.clone().unwrap();
                    agent.update(cx, |agent, cx| {
                        let said = json!({"type": "message_start",
                            "message": {"role": "user", "content": "Keep this"}});
                        agent.receive_for_test(
                            vec![
                                Incoming::Event(said),
                                Incoming::Event(json!({"type": "agent_start"})),
                            ],
                            window,
                            cx,
                        );
                    });
                    agent
                })
                .collect();
            ws.open_office(None, window, cx);
            *out.borrow_mut() = Some(Self {
                workspace: cx.entity(),
                window: window.window_handle(),
                agents,
            });
        });
        made.take().unwrap()
    }

    fn visual(&self, cx: &TestAppContext, width: f32) -> VisualTestContext {
        let cx = VisualTestContext::from_window(self.window, cx);
        cx.simulate_resize(size(px(width), px(700.)));
        cx.run_until_parked();
        cx
    }

    fn conversations(&self, cx: &mut VisualTestContext) -> Vec<Conversation> {
        let of = |agent: &Entity<SessionView>, cx: &mut VisualTestContext| {
            agent.read_with(cx, |agent, _| {
                let (items, running, _) = agent.remote_transcript();
                (
                    agent.session_file(),
                    agent.conversation(),
                    agent.cwd().clone(),
                    items.len(),
                    running,
                )
            })
        };
        self.agents.iter().map(|agent| of(agent, cx)).collect()
    }

    /// The ids of the tabs in every workspace, and whether each is built.
    fn tabs(&self, cx: &mut VisualTestContext) -> Vec<Vec<(usize, bool)>> {
        self.workspace.read_with(cx, |ws, _| {
            let tabs = |space: &Space| space.tabs.iter().map(|t| (t.id, t.is_built())).collect();
            ws.spaces.iter().map(tabs).collect()
        })
    }

    fn click(&self, selector: &'static str, cx: &mut VisualTestContext) {
        let at = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} isn't drawn"));
        cx.simulate_click(at.center(), Modifiers::default());
        cx.run_until_parked();
    }

    fn sessions_open(&self, cx: &mut VisualTestContext) -> Option<Entity<SessionsView>> {
        self.workspace.read_with(cx, |ws, _| match &ws.overlay {
            Some((Overlay::Sessions(view), _)) => Some(view.clone()),
            _ => None,
        })
    }

    /// The chosen office's place in the list; Office must be the shown tab.
    fn chosen(&self, cx: &mut VisualTestContext) -> Option<usize> {
        let (office, ids) = self.workspace.read_with(cx, |ws, cx| {
            let pane = ws.focused_pane().unwrap();
            assert_eq!(ws.pane_kind(pane), Some(PaneKind::Office));
            assert!(ws.overlay.is_none());
            let office = ws.panes[&pane].item.view.clone();
            let ids: Vec<_> = ws
                .office_sessions(self.window, cx)
                .into_iter()
                .map(|office| office.state.id)
                .collect();
            (office.downcast::<OfficeView>().unwrap(), ids)
        });
        let chosen = office.read_with(cx, |office, _| office.selected_for_test())?;
        ids.iter().position(|id| *id == chosen)
    }

    /// The agent in the first workspace's last tab.
    fn newest(&self, cx: &mut VisualTestContext) -> Entity<SessionView> {
        self.workspace.read_with(cx, |ws, _| {
            let pane = ws.spaces[0].tabs.last().unwrap().leaves()[0];
            ws.panes[&pane].session.clone().unwrap()
        })
    }
}

/// A saved session of `cwd` in the test's agent home.
fn history(dir: &TestDir, id: &str, cwd: &Path) -> PathBuf {
    let folder = dir
        .join("home/sessions")
        .join(gentle_core::sessions::session_dir_name(
            &dir.join("missing-cwd"),
        ));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("2024-12-03T14-00-00-000Z_{id}.jsonl"));
    let head = json!({"type": "session", "version": 3, "id": id,
        "timestamp": "2024-12-03T14:00:00.000Z", "cwd": cwd});
    std::fs::write(&file, format!("{head}\n")).unwrap();
    file
}

#[gpui::test]
fn office_opens_a_new_session_in_the_project_and_stays_shown(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let root = dir.join("missing-cwd");
    // An empty office, then one with a busy agent; wide, then narrow.
    for (agents, width) in [(0, 1200.), (0, 380.), (1, 1200.), (1, 380.)] {
        let office = OfficeWindow::open(cx, &dir, agents, vec![]);
        let cx = &mut office.visual(cx, width);
        let before = office.conversations(cx);
        for selector in ["office-new-session", "office-resume-session"] {
            let at = cx.debug_bounds(selector).expect(selector);
            assert!(
                at.left() >= px(0.) && at.right() <= px(width),
                "{selector} at {width}: {at:?}"
            );
        }
        let tabs = office.tabs(cx);
        office.click("office-new-session", cx);
        let after = office.tabs(cx);
        assert_eq!(after[0].len(), tabs[0].len() + 1);
        assert_eq!(after[0][..tabs[0].len()], tabs[0]);
        let opened = office.newest(cx);
        opened.read_with(cx, |agent, _| {
            assert_eq!((agent.cwd(), agent.session_file()), (&root, None));
            assert!(agent.remote_transcript().0.is_empty());
        });
        assert_eq!(office.chosen(cx), Some(agents));
        assert_eq!(office.conversations(cx), before);
    }
}

#[gpui::test]
fn office_resumes_a_session_without_changing_another(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let folder = dir.join("missing-folder");
    let file = history(&dir, "past", &folder);
    let office = OfficeWindow::open(cx, &dir, 2, vec![]);
    let cx = &mut office.visual(cx, 380.);
    let (before, tabs) = (office.conversations(cx), office.tabs(cx));
    office.click("office-resume-session", cx);
    assert!(office.sessions_open(cx).is_some());
    assert_eq!(office.tabs(cx), tabs, "nothing opens until one is chosen");
    office.click("session-row-0", cx);
    let after = office.tabs(cx);
    assert_eq!(after[0].len(), tabs[0].len() + 1);
    office.newest(cx).read_with(cx, |agent, _| {
        assert_eq!(agent.session_file().as_ref(), Some(&file));
        assert_eq!(agent.cwd(), &folder);
    });
    assert_eq!(office.chosen(cx), Some(2));
    assert_eq!(office.conversations(cx), before);

    // Chosen again, it is already open: its office, not a second agent.
    office.click("office-new-session", cx);
    let tabs = office.tabs(cx);
    assert_eq!(office.chosen(cx), Some(3));
    office.click("office-resume-session", cx);
    office.click("session-row-0", cx);
    assert_eq!(office.tabs(cx), tabs);
    assert_eq!(office.chosen(cx), Some(2));

    // So it is from another window.
    let other = OfficeWindow::open(cx, &dir, 0, vec![]);
    let cx = &mut other.visual(cx, 1200.);
    other.click("office-resume-session", cx);
    other.click("session-row-0", cx);
    assert_eq!(other.tabs(cx)[0].len(), 1, "only Office");
    assert_eq!(office.tabs(cx), tabs);
}

#[gpui::test]
fn office_starts_the_restored_tab_of_the_session_it_resumes(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let folder = dir.join("missing-cwd");
    let file = history(&dir, "past", &folder);
    let mut lazy = saved(PaneKind::Agent, &folder);
    lazy.layout = agent_on(&folder, &file);
    let office = OfficeWindow::open(cx, &dir, 1, vec![lazy]);
    let cx = &mut office.visual(cx, 1200.);
    let before = office.conversations(cx);
    let mut tabs = office.tabs(cx);
    assert!(!tabs[1][0].1);
    office.click("office-resume-session", cx);
    office.click("session-row-0", cx);
    tabs[1][0].1 = true;
    assert_eq!(office.tabs(cx), tabs, "its own tab, started");
    assert_eq!(office.chosen(cx), Some(1));
    assert_eq!(office.conversations(cx), before);
}

#[gpui::test]
fn leaving_offices_sessions_opens_nothing(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let folder = dir.join("missing-cwd");
    history(&dir, "past", &folder);
    let office = OfficeWindow::open(cx, &dir, 1, vec![saved(PaneKind::Agent, &folder)]);
    let cx = &mut office.visual(cx, 1200.);
    let (before, tabs, chosen) = (office.conversations(cx), office.tabs(cx), office.chosen(cx));
    office.click("office-resume-session", cx);
    assert!(office.sessions_open(cx).is_some());
    cx.dispatch_action(CloseOverlay);
    office.click("office-resume-session", cx);
    let view = office.sessions_open(cx).unwrap();
    view.update(cx, |_, cx| cx.emit(SessionsEvent::Close));
    cx.run_until_parked();
    assert_eq!(office.chosen(cx), chosen);
    assert_eq!(office.tabs(cx), tabs);
    assert_eq!(office.conversations(cx), before);

    // The screen's own New session opens one too, never in the busy agent.
    office.click("office-resume-session", cx);
    let view = office.sessions_open(cx).unwrap();
    view.update(cx, |_, cx| cx.emit(SessionsEvent::NewSession));
    cx.run_until_parked();
    assert_eq!(office.tabs(cx)[0].len(), tabs[0].len() + 1);
    assert_eq!(office.chosen(cx), Some(1));
    assert_eq!(office.conversations(cx), before);
}

impl OfficeWindow {
    /// Ask Office for the only saved session of the project.
    fn resume(&self, cx: &mut VisualTestContext) {
        self.workspace.update_in(cx, |ws, window, cx| {
            ws.open_office(None, window, cx);
        });
        cx.run_until_parked();
        self.click("office-resume-session", cx);
        self.click("session-row-0", cx);
    }

    /// The panes with an agent of their own, and the shown pane's kind.
    fn agents_and_shown(&self, cx: &mut VisualTestContext) -> (usize, Option<PaneKind>) {
        self.workspace.read_with(cx, |ws, _| {
            let shown = ws.focused_pane().and_then(|pane| ws.pane_kind(pane));
            (ws.sessions().len(), shown)
        })
    }
}

/// The agent floating over a page or a canvas has no office, so resuming its
/// conversation goes to it: a second agent would write the same file.
#[cfg(unix)]
#[gpui::test]
fn office_goes_to_the_floating_agent_that_has_the_session(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let file = history(&dir, "past", &dir.join("missing-cwd"));
    let bytes = std::fs::read(&file).unwrap();
    for kind in [PaneKind::Browser, PaneKind::Canvas] {
        let office = OfficeWindow::open(cx, &dir, 1, vec![]);
        let (page, resumed) = (dir.join("page.json"), file.clone());
        let mut visual = office.visual(cx, 1200.);
        // In the other workspace, so it has to be brought into view.
        let floating = office.workspace.update_in(&mut visual, |ws, window, cx| {
            let floating = if kind == PaneKind::Browser {
                ws.remote_test_floating_agent(1, window, cx)
            } else {
                let pane = ws
                    .new_pane(PaneKind::Canvas, page, None, None, window, cx)
                    .unwrap();
                ws.append_pane_tab(1, pane);
                let canvas = ws.canvas_view(pane).unwrap();
                canvas.update(cx, |canvas, cx| canvas.test_agent(window, cx))
            };
            floating.update(cx, |agent, cx| agent.resume_when_ready(resumed, cx));
            floating
        });
        let read = |cx: &mut VisualTestContext| {
            floating.read_with(cx, |agent, _| (agent.session_file(), agent.conversation()))
        };
        let cx = &mut visual;
        let (before, tabs, had) = (office.conversations(cx), office.tabs(cx), read(cx));
        office.resume(cx);
        assert_eq!(office.agents_and_shown(cx), (1, Some(kind)));
        assert_eq!(office.tabs(cx), tabs);
        assert_eq!((office.conversations(cx), read(cx)), (before, had));

        // From another window too: that one keeps only its Office.
        let other = OfficeWindow::open(cx, &dir, 0, vec![]);
        let cx = &mut other.visual(cx, 1200.);
        other.resume(cx);
        assert_eq!(other.agents_and_shown(cx), (0, Some(PaneKind::Office)));
        assert_eq!(office.agents_and_shown(cx), (1, Some(kind)));
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        for window in [office.window, other.window] {
            window
                .update(cx, |_, window, _| window.remove_window())
                .unwrap();
        }
        cx.run_until_parked();
    }
}

/// Its agent isn't open yet, and opens on that conversation when it is.
#[gpui::test]
fn office_goes_to_the_restored_pane_that_will_resume_the_session(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let folder = dir.join("missing-cwd");
    let file = history(&dir, "past", &folder);
    for kind in [PaneKind::Browser, PaneKind::Canvas] {
        let mut lazy = saved(kind, &folder);
        lazy.layout = PaneTree::Leaf(SavedPane {
            kind,
            cwd: folder.clone(),
            path: (kind == PaneKind::Canvas).then(|| dir.join("page.json")),
            session: Some(file.clone()),
            browser: None,
            database: None,
        });
        let office = OfficeWindow::open(cx, &dir, 1, vec![lazy]);
        let cx = &mut office.visual(cx, 1200.);
        let (before, mut tabs) = (office.conversations(cx), office.tabs(cx));
        tabs[1][0].1 = true;
        // Restored by the first, already there for the second.
        for asked in 1..=2 {
            office.resume(cx);
            assert_eq!(office.agents_and_shown(cx), (1, Some(kind)));
            assert_eq!(office.tabs(cx), tabs);
            let told = cx.update(|window, cx| {
                use gpui_kit::component::WindowExt as _;
                window.notifications(cx).len()
            });
            assert_eq!(told, asked, "it says where the session is");
        }
        assert_eq!(office.conversations(cx), before);
        office
            .window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }
}
