use std::path::PathBuf;

use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, Modifiers, ParentElement as _, Pixels,
    Render, Styled as _, Subscription, TestAppContext, VisualTestContext, Window, div,
};

use super::{FileTreeEvent, FileTreeView};
use crate::app::integration::{register, sidebar_tree};
use crate::features::{git, history};
use crate::shared::pane::{PaneFactories, PaneKind};

struct Dock {
    tree: Entity<FileTreeView>,
    pane: Option<PaneKind>,
    _subscription: Subscription,
}

impl Render for Dock {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.tree.clone())
    }
}

fn mount(
    cx: &mut TestAppContext,
    root: PathBuf,
    settings: PathBuf,
) -> (Entity<Dock>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        register(cx);
        FileTreeView::init_for_test(cx);
        history::init_for_dock_test(settings, cx);
    });
    let mut dock = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let tree = sidebar_tree(root, None, true, window, cx);
            let subscription =
                cx.subscribe_in(&tree, window, |this: &mut Dock, _, event, w, cx| {
                    if let FileTreeEvent::OpenHistory(repo) = event {
                        let factory = PaneFactories::get(cx).history.unwrap();
                        this.pane = Some(factory(repo.clone(), w, cx).kind);
                    }
                });
            Dock {
                tree,
                pane: None,
                _subscription: subscription,
            }
        });
        dock = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    (dock.unwrap(), cx)
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = bounds(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn history_is_beside_changes_and_branches_and_shows_commits(cx: &mut TestAppContext) {
    let repo = git::branched_repo("dock-history").expect("Git fixture");
    let (dock, cx) = mount(cx, repo.0.clone(), repo.0.join(".git/test-settings.json"));
    let changes = bounds(cx, "file-tree-changes").center();
    let branches = bounds(cx, "file-tree-branches").center();
    let history = bounds(cx, "file-tree-history").center();
    assert!(changes.x < branches.x && branches.x < history.x);
    assert_eq!(changes.y, history.y);

    click(cx, "file-tree-history");
    let _ = bounds(cx, "history-graph-mode");
    assert!(cx.debug_bounds("history-subject-m6").is_some());
    assert!(
        cx.debug_bounds("history-subject-s1").is_none(),
        "Smart by default"
    );
    assert_eq!(dock.read_with(cx, |view, _| view.pane), None);

    click(cx, "history-subject-m6");
    assert!(cx.debug_bounds("history-selected-m6").is_some());
    click(cx, "file-tree-changes");
    assert!(cx.debug_bounds("history-selected-m6").is_none());
    click(cx, "file-tree-history");
    assert!(
        cx.debug_bounds("history-selected-m6").is_some(),
        "reopening retains the view"
    );
}

#[gpui::test]
fn remount_keeps_the_history_section_but_reads_the_new_repo_and_its_mode(cx: &mut TestAppContext) {
    let first = git::branched_repo("dock-history-first").expect("Git fixture");
    let second = git::branched_repo("dock-history-second").expect("Git fixture");
    first.commit_empty("first-only");
    second.commit_empty("second-only");
    let settings = first.0.join(".git/test-settings.json");
    let first_root = git::toplevel(&first.0).unwrap();
    let second_root = git::toplevel(&second.0).unwrap();
    git::save_graph_mode_to(&settings, &first_root, git::GraphMode::Full).unwrap();
    git::save_graph_mode_to(&settings, &second_root, git::GraphMode::FirstParent).unwrap();
    let (dock, cx) = mount(cx, first_root, settings);
    click(cx, "file-tree-history");
    assert!(cx.debug_bounds("history-subject-first-only").is_some());
    assert!(
        cx.debug_bounds("history-subject-s1").is_some(),
        "Full for the first repo"
    );

    dock.update_in(cx, |dock, w, cx| {
        dock.tree = sidebar_tree(second_root, Some(&dock.tree), true, w, cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("history-subject-second-only").is_some());
    assert!(cx.debug_bounds("history-subject-first-only").is_none());
    assert!(
        cx.debug_bounds("history-subject-s1").is_none(),
        "First-parent for the second repo"
    );
    assert!(
        cx.debug_bounds("history-merge-Merge branch 'side'")
            .is_none()
    );
}

#[gpui::test]
fn branches_history_button_still_opens_a_full_pane(cx: &mut TestAppContext) {
    let repo = git::branched_repo("dock-full-history").expect("Git fixture");
    let (dock, cx) = mount(cx, repo.0.clone(), repo.0.join(".git/test-settings.json"));
    click(cx, "file-tree-branches");
    click(cx, "refs-history");
    assert_eq!(
        dock.read_with(cx, |view, _| view.pane),
        Some(PaneKind::History)
    );
    assert!(cx.debug_bounds("history-subject-m6").is_none());
}

#[gpui::test]
fn hidden_history_does_not_show_until_the_dock_reopens(cx: &mut TestAppContext) {
    let first = git::branched_repo("dock-history-visible").expect("Git fixture");
    let second = git::branched_repo("dock-history-hidden").expect("Git fixture");
    second.commit_empty("hidden-repo-only");
    let (dock, cx) = mount(cx, first.0.clone(), first.0.join(".git/test-settings.json"));
    assert_eq!(cx.update(|_, cx| history::test_walks_started(cx)), 0);
    click(cx, "file-tree-history");
    assert_eq!(cx.update(|_, cx| history::test_walks_started(cx)), 1);
    dock.update_in(cx, |dock, w, cx| {
        dock.tree = sidebar_tree(second.0.clone(), Some(&dock.tree), false, w, cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("history-subject-hidden-repo-only")
            .is_none()
    );
    assert_eq!(cx.update(|_, cx| history::test_walks_started(cx)), 1);

    dock.update_in(cx, |dock, _, cx| {
        dock.tree.update(cx, |tree, cx| tree.set_visible(true, cx))
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("history-subject-hidden-repo-only")
            .is_some()
    );
    assert_eq!(cx.update(|_, cx| history::test_walks_started(cx)), 2);
}

/// Switching the dock to another section, hiding the dock and remounting
/// it on another repository each stop the History walk in flight.
#[gpui::test]
fn switching_closing_and_remounting_stop_history(cx: &mut TestAppContext) {
    let repo = git::branched_repo("dock-cancel").unwrap();
    let next = git::branched_repo("dock-cancel-next").unwrap();
    let (dock, cx) = mount(cx, repo.0.clone(), repo.0.join(".git/test-settings.json"));
    let arm = |cx: &mut VisualTestContext| cx.update(|_, cx| history::hold_next_dock_walk(cx));
    let started = arm(cx);
    click(cx, "file-tree-history");
    let stop = started.try_recv().unwrap();
    assert!(!stop.is_closed());
    click(cx, "file-tree-branches");
    assert!(stop.is_closed());

    let started = arm(cx);
    click(cx, "file-tree-history");
    let stop = started.try_recv().unwrap();
    dock.update_in(cx, |dock, _, cx| {
        dock.tree.update(cx, |tree, cx| tree.set_visible(false, cx));
    });
    assert!(stop.is_closed());

    let started = arm(cx);
    dock.update_in(cx, |dock, _, cx| {
        dock.tree.update(cx, |tree, cx| tree.set_visible(true, cx));
    });
    cx.run_until_parked();
    let stop = started.try_recv().unwrap();
    dock.update_in(cx, |dock, window, cx| {
        dock.tree = sidebar_tree(next.0.clone(), Some(&dock.tree), true, window, cx);
        cx.notify();
    });
    assert!(stop.is_closed());
}
