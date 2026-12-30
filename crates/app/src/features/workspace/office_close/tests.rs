use std::{path::Path, rc::Rc};

use gpui::TestAppContext;
use gpui_kit::{Context, Window};

use super::super::tab_panel::tests::with_workspace;
use super::super::{
    PaneFactories, PaneItem, PaneKind, PaneTree, SavedPane, SavedTab, Space, SplitAxis, Tab,
    TabState, Workspace,
};
use super::{OfficeClose, SessionChanged};
use crate::features::office::TestDir;

fn leaf(kind: PaneKind, cwd: &Path, session: Option<&Path>) -> PaneTree<SavedPane> {
    PaneTree::Leaf(SavedPane {
        kind,
        cwd: cwd.to_path_buf(),
        path: None,
        session: session.map(Path::to_path_buf),
        browser: None,
        database: None,
    })
}

fn split(first: PaneTree<SavedPane>, second: PaneTree<SavedPane>) -> PaneTree<SavedPane> {
    PaneTree::Split {
        axis: SplitAxis::Vertical,
        ratio: 0.3,
        first: Box::new(first),
        second: Box::new(second),
    }
}

fn lazy(id: usize, layout: PaneTree<SavedPane>, focused: usize) -> Tab {
    Tab {
        id,
        pinned: false,
        state: TabState::Unbuilt(SavedTab {
            layout,
            focused,
            pinned: false,
        }),
    }
}

/// The offices as drawn now, ready to close.
fn drawn(ws: &Workspace, window: &Window, cx: &Context<Workspace>) -> Vec<OfficeClose> {
    ws.office_sessions(window.window_handle(), cx)
        .into_iter()
        .map(|office| {
            let agent = office.target.map(|target| target.agent);
            let live = agent.as_ref().and_then(|agent| agent.upgrade());
            OfficeClose {
                id: office.state.id,
                agent,
                conversation: live.and_then(|agent| agent.read(cx).office_conversation()),
            }
        })
        .collect()
}

fn ids(ws: &Workspace, window: &Window, cx: &Context<Workspace>) -> Vec<String> {
    let offices = drawn(ws, window, cx).into_iter();
    offices.map(|office| office.id).collect()
}

fn layout(ws: &Workspace, tab: usize) -> &PaneTree<SavedPane> {
    let tab = &ws.spaces[0].tabs[tab];
    &tab.state.unbuilt().expect("the tab hasn't started").layout
}

/// Agent | terminal | agent on a file, in a tab that hasn't started, and that
/// file again in the next one.
#[gpui::test]
fn one_pane_of_a_split_that_has_not_started_closes_and_comes_back(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let file = dir.join("shared.jsonl");
    std::fs::write(&file, "").unwrap();
    let cwd = dir.join("missing-cwd");
    let agent = || leaf(PaneKind::Agent, &cwd, None);
    let terminal = || leaf(PaneKind::Terminal, &cwd, None);
    let shared = || leaf(PaneKind::Agent, &cwd, Some(&file));
    let whole = split(agent(), split(terminal(), shared()));
    let mut space = Space::new("One".into(), cwd.clone());
    space.tabs = vec![lazy(1, whole.clone(), 2), lazy(2, shared(), 0)];
    let without_agent = split(terminal(), shared());
    let without_shared = split(agent(), terminal());
    with_workspace(cx, vec![space], 0, move |ws, window, cx| {
        let before = ids(ws, window, cx);
        let offices = drawn(ws, window, cx);
        assert_eq!(offices.len(), 2);

        // The first, which only this pane shows.
        assert_eq!(
            ws.close_office_session(&offices[0], None, window, cx),
            Some(Ok(vec![]))
        );
        assert_eq!(layout(ws, 0), &without_agent);
        assert_eq!(ws.spaces[0].tabs[0].state.unbuilt().unwrap().focused, 1);
        assert!(ws.panes.is_empty(), "nothing starts");
        assert_eq!(ids(ws, window, cx), before[1..], "the other keeps its own");
        assert!(
            ws.close_office_session(&offices[0], None, window, cx)
                .is_none()
        );
        assert_eq!(layout(ws, 0), &without_agent);

        ws.reopen_closed(window, cx);
        assert_eq!(ids(ws, window, cx), before);
        let saved = ws.snapshot(cx).workspaces.remove(0).tabs.remove(0);
        assert_eq!(saved.layout, whole);
        assert_eq!(saved.focused, 0);
        assert!(!ws.spaces[0].tabs[1].is_built());
        assert!(ws.closed.is_empty());
    });

    let mut space = Space::new("One".into(), cwd.clone());
    space.tabs = vec![
        lazy(1, split(agent(), split(terminal(), shared())), 2),
        lazy(2, shared(), 0),
    ];
    with_workspace(cx, vec![space], 0, move |ws, window, cx| {
        let before = ids(ws, window, cx);
        let session = drawn(ws, window, cx).remove(1);
        let copies = ws.close_office_session(&session, None, window, cx);
        let copies = copies.unwrap().unwrap();
        let places: Vec<_> = copies.iter().map(|copy| copy.place.as_str()).collect();
        assert_eq!(
            places,
            [
                "One · tab 1, pane 3 of 3 · not started",
                "One · tab 2 · not started"
            ]
        );
        assert_eq!(layout(ws, 0).len(), 3, "listing closes nothing");
        let closed = ws.close_office_session(&session, Some((&copies, 0)), window, cx);
        assert_eq!(closed, Some(Ok(vec![])));
        assert_eq!(layout(ws, 0), &without_shared);
        assert_eq!(layout(ws, 1).len(), 1);
        assert_eq!(ids(ws, window, cx), before, "it goes on in its other tab");
        // The list is stale.
        assert_eq!(
            ws.close_office_session(&session, Some((&copies, 0)), window, cx),
            Some(Err(SessionChanged))
        );
        assert_eq!((layout(ws, 0).len(), layout(ws, 1).len()), (2, 1));
    });
}

#[gpui::test]
fn an_open_split_keeps_its_other_pane_and_a_saved_copy_keeps_the_office(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let file = dir.join("shared.jsonl");
    std::fs::write(&file, "").unwrap();
    let cwd = dir.join("missing-cwd");
    let shared = || leaf(PaneKind::Agent, &cwd, Some(&file));
    let mut space = Space::new("One".into(), cwd.clone());
    space.tabs = vec![
        lazy(1, split(shared(), leaf(PaneKind::Terminal, &cwd, None)), 0),
        lazy(2, shared(), 0),
    ];
    with_workspace(cx, vec![space], 0, |ws, window, cx| {
        let asleep = drawn(ws, window, cx).remove(0);
        ws.ensure_tab_built(0, 0, window, cx);
        assert_eq!(
            ws.close_office_session(&asleep, None, window, cx),
            Some(Err(SessionChanged)),
            "it started since it was drawn"
        );
        let session = drawn(ws, window, cx).remove(0);
        let copies = ws.close_office_session(&session, None, window, cx);
        let copies = copies.unwrap().unwrap();
        assert_eq!(copies.len(), 2);
        let panes = ws.spaces[0].tabs[0].leaves();
        ws.close_office_session(&session, Some((&copies, 0)), window, cx);
        assert_eq!(ws.spaces[0].tabs[0].leaves(), panes[1..]);
        assert_eq!(ws.panes.len(), 1);
        assert_eq!(layout(ws, 1).len(), 1);
        assert_eq!(ids(ws, window, cx), [session.id]);
        ws.reopen_closed(window, cx);
        assert_eq!(ws.spaces[0].tabs[0].leaves().len(), 2);
    });
}

/// The tab starts between the close and its undo.
#[gpui::test]
fn a_pane_closed_before_its_tab_started_comes_back_where_it_was(cx: &mut TestAppContext) {
    let dir = TestDir::new();
    let (cwd, file) = (dir.join("missing-cwd"), dir.join("session.jsonl"));
    std::fs::write(&file, "kept").unwrap();
    for resized in [false, true] {
        let terminal = || leaf(PaneKind::Terminal, &cwd, None);
        let mut rest = split(leaf(PaneKind::History, &cwd, None), terminal());
        let PaneTree::Split { axis, ratio, .. } = &mut rest else {
            unreachable!()
        };
        (*axis, *ratio) = (SplitAxis::Horizontal, 0.7);
        let whole = split(leaf(PaneKind::Agent, &cwd, Some(&file)), rest.clone());
        let mut space = Space::new("One".into(), cwd.clone());
        space.tabs = vec![lazy(1, whole.clone(), 0)];
        with_workspace(cx, vec![space], 0, move |ws, window, cx| {
            let mut factories = PaneFactories::get(cx);
            let terminal = factories.terminal.clone().unwrap();
            factories.history = Some(Rc::new(move |cwd, window, cx| PaneItem {
                kind: PaneKind::History,
                ..terminal(cwd, window, cx)
            }));
            cx.set_global(factories);
            let office = drawn(ws, window, cx).remove(0);
            ws.close_office_session(&office, None, window, cx);
            assert_eq!(layout(ws, 0), &rest);
            ws.activate(0, window, cx);
            if resized {
                let tree = ws.spaces[0].tabs[0].built_tree_mut().unwrap();
                assert!(tree.set_ratio(&[], 0.4));
            }
            let started = ws.spaces[0].tabs[0].built_tree().unwrap().clone();
            assert_eq!(started.len(), 2);

            ws.reopen_closed(window, cx);
            let tab = &ws.spaces[0].tabs[0];
            let agent = tab.focused().unwrap();
            assert_eq!(ws.pane_kind(agent), Some(PaneKind::Agent));
            assert_eq!(tab.leaves().len(), 3);
            let kept = tab.built_tree().unwrap().clone().without(&agent);
            assert_eq!(kept, Some(started), "the others stay as they are");
            let now = ws.snapshot(cx).workspaces.remove(0).tabs.remove(0).layout;
            assert_eq!(now == whole, !resized, "{now:?}");
        });
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
    }
}
