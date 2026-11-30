//! Registers the terminal, file-viewer and Git panes with the tiling
//! layer, and wires the right-side file explorer to the workspace.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use crate::features::browser::BrowserView;
use crate::features::canvas::CanvasView;
use crate::features::files::{FileTreeView, FileView};
use crate::features::history::HistoryView;
use crate::features::terminal::TerminalView;
use crate::features::tower::TowerView;
use crate::shared::pane::{OpenCommitDiff, PaneFactories, PaneItem, PaneKind};

/// The git work tree containing `path` (FileView::diff runs git there).
pub fn repo_root(path: &std::path::Path) -> PathBuf {
    let dir = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    crate::features::git::toplevel(dir).unwrap_or_else(|| dir.to_path_buf())
}

pub fn register(cx: &mut App) {
    crate::features::files::init(cx);
    let terminal: crate::shared::pane::PaneFactory =
        Rc::new(|cwd: PathBuf, window: &mut Window, cx: &mut App| {
            let view = cx.new(|cx| TerminalView::new(cwd, window, cx));
            let focus = view.focus_handle(cx);
            let title_view = view.clone();
            PaneItem {
                kind: PaneKind::Terminal,
                view: view.into(),
                focus,
                title: Rc::new(move |cx: &App| title_view.read(cx).title()),
                unsaved: None,
            }
        });
    let file: crate::shared::pane::PaneFactory =
        Rc::new(|path: PathBuf, window: &mut Window, cx: &mut App| {
            let view = cx.new(|cx| FileView::open(path, window, cx));
            let focus = view.focus_handle(cx);
            let title_view = view.clone();
            PaneItem {
                kind: PaneKind::File,
                view: view.into(),
                focus,
                unsaved: {
                    let view = title_view.clone();
                    Some(Rc::new(move |cx: &App| view.read(cx).has_unsaved()))
                },
                title: Rc::new(move |cx: &App| title_view.read(cx).title()),
            }
        });
    let diff: crate::shared::pane::PaneFactory =
        Rc::new(|path: PathBuf, window: &mut Window, cx: &mut App| {
            let root = repo_root(&path);
            let view = cx.new(|cx| FileView::diff(root, path, window, cx));
            let focus = view.focus_handle(cx);
            let title_view = view.clone();
            PaneItem {
                kind: PaneKind::File,
                view: view.into(),
                focus,
                title: Rc::new(move |cx: &App| title_view.read(cx).title()),
                unsaved: None,
            }
        });
    let commit_diff: crate::shared::pane::CommitDiffFactory =
        Rc::new(|open: &OpenCommitDiff, window: &mut Window, cx: &mut App| {
            let view = cx.new(|cx| {
                FileView::commit_diff(
                    open.root.clone(),
                    open.path.clone(),
                    open.commit.clone(),
                    open.parent.clone(),
                    window,
                    cx,
                )
            });
            let focus = view.focus_handle(cx);
            let title_view = view.clone();
            PaneItem {
                kind: PaneKind::File,
                view: view.into(),
                focus,
                title: Rc::new(move |cx: &App| title_view.read(cx).title()),
                unsaved: None,
            }
        });
    let history: crate::shared::pane::PaneFactory =
        Rc::new(|cwd: PathBuf, window: &mut Window, cx: &mut App| {
            let view = cx.new(|cx| HistoryView::new(cwd, window, cx));
            let focus = view.focus_handle(cx);
            let title_view = view.clone();
            PaneItem {
                kind: PaneKind::History,
                view: view.into(),
                focus,
                title: Rc::new(move |cx: &App| title_view.read(cx).title()),
                unsaved: None,
            }
        });
    let canvas: crate::shared::pane::PaneFactory =
        Rc::new(|path: PathBuf, window: &mut Window, cx: &mut App| {
            let view = cx.new(|cx| CanvasView::open(path, window, cx));
            let focus = view.focus_handle(cx);
            let title_view = view.clone();
            PaneItem {
                kind: PaneKind::Canvas,
                view: view.into(),
                focus,
                title: Rc::new(move |cx: &App| title_view.read(cx).title()),
                unsaved: None,
            }
        });
    let tower: crate::shared::pane::PaneFactory =
        Rc::new(|cwd: PathBuf, _: &mut Window, cx: &mut App| {
            let view = cx.new(|cx| TowerView::new(cwd, cx));
            let focus = view.focus_handle(cx);
            let title_view = view.clone();
            PaneItem {
                kind: PaneKind::Tower,
                view: view.into(),
                focus,
                title: Rc::new(move |cx: &App| title_view.read(cx).title()),
                unsaved: None,
            }
        });
    let browser: crate::shared::pane::PaneFactory = Rc::new(|root, window, cx| {
        let view = cx.new(|cx| BrowserView::new(root, window, cx));
        let focus = view.focus_handle(cx);
        let title_view = view.clone();
        PaneItem {
            kind: PaneKind::Browser,
            view: view.into(),
            focus,
            title: Rc::new(move |cx| title_view.read(cx).title(cx)),
            unsaved: None,
        }
    });
    cx.set_global(PaneFactories {
        terminal: Some(terminal),
        file: Some(file),
        diff: Some(diff),
        commit_diff: Some(commit_diff),
        history: Some(history),
        canvas: Some(canvas),
        tower: Some(tower),
        browser: Some(browser),
    });
}

pub(crate) fn sidebar_tree(
    root: PathBuf,
    previous: Option<&Entity<FileTreeView>>,
    shown: bool,
    window: &mut Window,
    cx: &mut App,
) -> Entity<FileTreeView> {
    let keep_history = previous.is_some_and(|tree| {
        tree.update(cx, |tree, cx| {
            tree.set_visible(false, cx);
            tree.history_selected()
        })
    });
    let tree = cx.new(|cx| FileTreeView::new(root, window, cx));
    tree.update(cx, |tree, cx| {
        tree.set_visible(shown, cx);
        if keep_history {
            tree.show_history(window, cx);
        }
    });
    tree
}

/// The right Files | Changes | Branches | History sidebar follows the focused agent's
/// worktree, or the workspace folder when there is no worktree to follow.
pub fn attach_sidebar(
    workspace: &Entity<crate::features::workspace::Workspace>,
    window: &mut Window,
    cx: &mut App,
) {
    use crate::features::files::FileTreeEvent;
    use crate::features::workspace::{Workspace, WorkspaceEvent};
    use gentle_core::git::repo::sidebar_worktree_cwd;

    /// Mount a tree for `root` and keep it following sidebar visibility.
    fn mount(
        workspace: &Entity<Workspace>,
        root: PathBuf,
        previous: Option<&Entity<FileTreeView>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Mounted {
        let shown = workspace.read(cx).files_sidebar_visible();
        let tree = sidebar_tree(root.clone(), previous, shown, window, cx);
        let tabs = workspace.read(cx).worktree_agent_tabs();
        let compact = workspace.read(cx).files_dock_is_rail();
        let can_collapse = workspace.read(cx).files_rail_expanded();
        let agent_tabs = tree.update(cx, |tree, cx| {
            tree.set_agent_tabs(tabs, cx);
            tree.set_dock_style(compact, can_collapse, cx);
            cx.observe(workspace, |tree, workspace, cx| {
                let workspace = workspace.read(cx);
                let (tabs, compact, can_collapse) = (
                    workspace.worktree_agent_tabs(),
                    workspace.files_dock_is_rail(),
                    workspace.files_rail_expanded(),
                );
                tree.set_agent_tabs(tabs, cx);
                tree.set_dock_style(compact, can_collapse, cx);
            })
        });
        let target = workspace.downgrade();
        window
            .subscribe(&tree, cx, move |_, event: &FileTreeEvent, window, cx| {
                let _ = target.update(cx, |workspace, cx| match event {
                    FileTreeEvent::Open(path) => workspace.open_file(path.clone(), window, cx),
                    FileTreeEvent::OpenToSide(path) => {
                        workspace.open_file_beside(path.clone(), window, cx)
                    }
                    FileTreeEvent::OpenInNewTab(path) => {
                        workspace.open_file_in_tab(path.clone(), window, cx)
                    }
                    FileTreeEvent::OpenDiff(path) => workspace.open_diff(path.clone(), window, cx),
                    FileTreeEvent::OpenAgent(folder) => {
                        workspace.open_agent_tab(folder.clone(), window, cx)
                    }
                    FileTreeEvent::CreateWorktree(cwd, prefill) => {
                        workspace.open_create_worktree(cwd.clone(), prefill.clone(), window, cx);
                    }
                    FileTreeEvent::RemoveWorktree(root, path) => {
                        workspace.open_remove_worktree(root.clone(), path.clone(), window, cx);
                    }
                    FileTreeEvent::FocusAgent { target, fallback } => {
                        if !workspace.focus_worktree_agent(target, window, cx)
                            && let Some(folder) = fallback
                        {
                            workspace.open_agent_tab(folder.clone(), window, cx);
                        }
                    }
                    FileTreeEvent::OpenHistory(repo) => {
                        workspace.open_history(repo.clone(), window, cx)
                    }
                    FileTreeEvent::InsertPath(text) => {
                        if !workspace.insert_into_composer(text, window, cx) {
                            window.push_notification(
                                Notification::info(crate::shared::i18n::t(
                                    "Open an agent to insert paths into its prompt.",
                                )),
                                cx,
                            );
                        }
                    }
                    FileTreeEvent::ChooseFolder => workspace.choose_root(window, cx),
                    FileTreeEvent::SearchFiles => workspace.search_files(window, cx),
                    FileTreeEvent::OpenSessions => workspace.open_sessions(window, cx),
                    FileTreeEvent::ExpandDock => workspace.set_files_rail_expanded(true, cx),
                    FileTreeEvent::CollapseDock => workspace.set_files_rail_expanded(false, cx),
                });
            })
            .detach();
        let visible = tree.downgrade();
        let toggled = window.subscribe(workspace, cx, move |_, event: &WorkspaceEvent, _, cx| {
            if let WorkspaceEvent::FilesVisibilityChanged(shown) = event {
                let _ = visible.update(cx, |tree, cx| tree.set_visible(*shown, cx));
            }
        });
        let tree_ref = tree.downgrade();
        workspace.update(cx, |workspace, cx| workspace.set_sidebar(tree.into(), cx));
        Mounted {
            root,
            tree: tree_ref,
            _subscriptions: (toggled, agent_tabs),
        }
    }

    struct Mounted {
        root: PathBuf,
        tree: WeakEntity<FileTreeView>,
        _subscriptions: (Subscription, Subscription),
    }

    impl Mounted {
        fn replace(
            &mut self,
            owner: &Entity<Workspace>,
            root: PathBuf,
            force: bool,
            window: &mut Window,
            cx: &mut App,
        ) {
            if force || self.root != root {
                *self = mount(owner, root, self.tree.upgrade().as_ref(), window, cx);
            }
        }
    }

    let root = workspace.read(cx).root().to_path_buf();
    let mounted = Rc::new(RefCell::new(mount(workspace, root, None, window, cx)));
    let mut agent = None;
    let mut pending: Option<Task<()>> = None;
    let mut refresh = move |owner: Entity<Workspace>,
                            event: &WorkspaceEvent,
                            window: &mut Window,
                            cx: &mut App| {
        let (force, follow_agent) = match event {
            WorkspaceEvent::WorkspaceSwitched => (true, true),
            WorkspaceEvent::RootChanged => (true, false),
            WorkspaceEvent::ActivePaneChanged => (false, true),
            WorkspaceEvent::FilesVisibilityChanged(_) => return,
        };
        let workspace = owner.read(cx);
        let focused_agent = workspace
            .focused_agent()
            .map(|session| (session.entity_id(), session.read(cx).cwd().clone()));
        if !force && agent == focused_agent {
            return;
        }
        agent = focused_agent;
        // A slow Git lookup cannot apply after the user moves to another pane.
        drop(pending.take());
        let root = workspace.root().to_path_buf();
        let cwd = if follow_agent {
            sidebar_worktree_cwd(&root, agent.as_ref().map(|(_, cwd)| cwd.as_path()))
        } else {
            None
        };
        let Some(cwd) = cwd.map(ToOwned::to_owned) else {
            mounted
                .borrow_mut()
                .replace(&owner, root, force, window, cx);
            return;
        };
        let mounted = Rc::downgrade(&mounted);
        let owner = owner.downgrade();
        pending = Some(window.spawn(cx, async move |cx| {
            let root = cx
                .background_executor()
                .spawn(async move { crate::features::git::toplevel(&cwd).unwrap_or(root) })
                .await;
            let _ = cx.update(|window, cx| {
                if let (Some(owner), Some(mounted)) = (owner.upgrade(), mounted.upgrade()) {
                    mounted
                        .borrow_mut()
                        .replace(&owner, root, force, window, cx);
                }
            });
        }));
    };
    refresh(
        workspace.clone(),
        &WorkspaceEvent::ActivePaneChanged,
        window,
        cx,
    );
    window.subscribe(workspace, cx, refresh).detach();
}
