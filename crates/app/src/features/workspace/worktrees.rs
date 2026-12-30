//! Wire the worktree screens to the window's normal agent open and close paths.

use gentle_core::git::refs::worktree_index;

use super::panes::Closing;
use super::*;
use crate::features::files::Text;
use crate::features::git::{self, WorktreeRemoval};
use crate::features::worktrees::WorktreeEvent;

/// What closing a pane would stop or undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Work {
    Agent,
    /// Running in a database.
    Script,
    Transaction,
}

impl Workspace {
    pub(crate) fn open_create_worktree(
        &mut self,
        cwd: PathBuf,
        prefill: Option<(String, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| WorktreeView::create(cwd, prefill, window, cx));
        let subscription =
            cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
                WorktreeEvent::Close => this.close_overlay(window, cx),
                WorktreeEvent::Create {
                    root,
                    branch,
                    new,
                    base,
                    folder,
                    prompt,
                } => {
                    let (root, branch, new, base, folder, prompt) = (
                        root.clone(),
                        branch.clone(),
                        *new,
                        base.clone(),
                        folder.clone(),
                        prompt.clone(),
                    );
                    view.update(cx, |view, cx| view.set_busy(cx));
                    let job = cx.background_spawn(async move {
                        git::add_worktree(&root, &branch, new, base.as_deref(), Some(&folder))
                    });
                    let view = view.clone();
                    cx.spawn_in(window, async move |this, cx| {
                        let result = job.await;
                        let _ = this.update_in(cx, |this, window, cx| match result {
                            Ok(path) => {
                                this.close_worktree_overlay(&view, window, cx);
                                this.open_created_worktree(path, prompt, window, cx);
                            }
                            Err(error) => this.worktree_error(&view, error, window, cx),
                        });
                    })
                    .detach();
                }
                WorktreeEvent::Remove { .. } => {}
            });
        view.focus_handle(cx).focus(window, cx);
        self.overlay = Some((Overlay::Worktree(view), subscription));
        cx.notify();
    }

    pub(crate) fn open_created_worktree(
        &mut self,
        path: PathBuf,
        prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_tab(PaneKind::Agent, path, prompt, None, window, cx);
    }

    /// Remote removal cannot ask the desktop to stop an agent or discard
    /// any unsaved work. Check every window before closing any tabs.
    pub(crate) fn check_remote_worktree_tabs(&self, preview: &WorktreeRemoval, cx: &App) -> bool {
        let tabs = self.worktree_removal_tabs(preview);
        !self.worktree_tabs_have_unsaved_editors(&tabs, cx)
            && tabs
                .iter()
                .flat_map(|&(space, index)| self.spaces[space].tabs[index].leaves())
                .all(|id| self.work_at_stake([id], cx).is_empty())
    }

    pub(crate) fn close_remote_worktree_tabs(
        &mut self,
        preview: &WorktreeRemoval,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_worktree_tabs(self.worktree_removal_tabs(preview), window, cx);
    }

    fn close_worktree_tabs(
        &mut self,
        tabs: Vec<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Close by descending index, as after a normal confirmation.
        for (space, index) in tabs.into_iter().rev() {
            if self.spaces[space].tabs[index].is_built() {
                self.close_tab_now_in_space(space, index, window, cx);
            } else {
                self.close_tab_in_space(space, index, window, cx);
            }
        }
    }

    pub(crate) fn open_remove_worktree(
        &mut self,
        root: PathBuf,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| WorktreeView::remove(&path, cx));
        let subscription = cx.subscribe_in(&view, window, {
            let (root, path) = (root.clone(), path.clone());
            move |this, view, event, window, cx| match event {
                WorktreeEvent::Close => this.close_overlay(window, cx),
                WorktreeEvent::Remove { delete_branch } => {
                    this.confirm_worktree_removal(
                        view.clone(),
                        root.clone(),
                        path.clone(),
                        *delete_branch,
                        window,
                        cx,
                    );
                }
                WorktreeEvent::Create { .. } => {}
            }
        });
        view.focus_handle(cx).focus(window, cx);
        self.overlay = Some((Overlay::Worktree(view.clone()), subscription));
        let job = cx.background_spawn(async move { git::worktree_removal(&root, &path) });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(preview) => this.show_worktree_removal(&view, preview, cx),
                Err(error) => this.worktree_error(&view, error, window, cx),
            });
        })
        .detach();
        cx.notify();
    }

    fn show_worktree_removal(
        &self,
        view: &Entity<WorktreeView>,
        preview: WorktreeRemoval,
        cx: &mut Context<Self>,
    ) {
        let tabs = self.worktree_removal_tabs(&preview);
        let unsaved = self.worktree_tabs_have_unsaved_editors(&tabs, cx);
        let titles = tabs
            .into_iter()
            .map(|(space, index)| {
                let tab = &self.spaces[space].tabs[index];
                let title = tab
                    .focused()
                    .map(|id| self.pane_title(id))
                    .or_else(|| tab.state.saved_focused().map(sidebars::saved_title))
                    .unwrap_or_default();
                (
                    tab.id,
                    format!("{} · {title}", self.spaces[space].name).into(),
                )
            })
            .collect();
        view.update(cx, |view, cx| {
            view.show_removal(preview, titles, unsaved, cx)
        });
    }

    fn worktree_removal_tabs(&self, preview: &WorktreeRemoval) -> Vec<(usize, usize)> {
        self.spaces
            .iter()
            .enumerate()
            .flat_map(|(space, state)| {
                state
                    .tabs
                    .iter()
                    .enumerate()
                    .filter_map(move |(index, tab)| {
                        self.tab_agent_paths(tab)
                            .iter()
                            .any(|cwd| {
                                worktree_index(cwd, preview.roots.iter().map(PathBuf::as_path))
                                    == Some(preview.index)
                            })
                            .then_some((space, index))
                    })
            })
            .collect()
    }

    fn worktree_tabs_have_unsaved_editors(&self, tabs: &[(usize, usize)], cx: &App) -> bool {
        !self
            .unsaved_titles(
                tabs.iter()
                    .flat_map(|&(space, index)| self.spaces[space].tabs[index].leaves()),
                cx,
            )
            .is_empty()
    }

    /// What closing `leaves` would stop or undo, pane by pane.
    pub(super) fn work_at_stake(
        &self,
        leaves: impl IntoIterator<Item = PaneId>,
        cx: &App,
    ) -> Vec<(PaneId, Work)> {
        let mut found = Vec::new();
        for id in leaves {
            let works = [
                (Work::Agent, self.busy_agent_title(id, cx).is_some()),
                (Work::Script, !self.query_titles([id], cx).is_empty()),
                (
                    Work::Transaction,
                    !self.transaction_titles([id], cx).is_empty(),
                ),
            ];
            found.extend(
                works
                    .into_iter()
                    .filter(|(_, on)| *on)
                    .map(|(work, _)| (id, work)),
            );
        }
        found
    }

    fn confirm_worktree_removal(
        &mut self,
        view: Entity<WorktreeView>,
        root: PathBuf,
        path: PathBuf,
        delete_branch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((preview, _)) = view.read(cx).removal() else {
            return;
        };
        let leaves: Vec<_> = self
            .worktree_removal_tabs(preview)
            .into_iter()
            .flat_map(|(space, index)| self.spaces[space].tabs[index].leaves())
            .collect();
        let warned = self.work_at_stake(leaves.clone(), cx);
        let stops = Closing {
            busy: (leaves.iter())
                .filter_map(|id| self.busy_agent_title(*id, cx))
                .collect(),
            queries: self.query_titles(leaves.clone(), cx),
            transactions: self.transaction_titles(leaves, cx),
            ..Closing::default()
        };
        let remove = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if this.is_worktree_overlay(&view) {
                this.remove_reviewed_worktree(
                    view.clone(),
                    (root.clone(), path.clone()),
                    delete_branch,
                    warned.clone(),
                    window,
                    cx,
                );
            }
        };
        if stops.is_empty() {
            remove(self, window, cx);
        } else {
            self.confirm_close(stops, window, cx, remove);
        }
    }

    fn remove_reviewed_worktree(
        &self,
        view: Entity<WorktreeView>,
        (root, path): (PathBuf, PathBuf),
        delete_branch: bool,
        warned: Vec<(PaneId, Work)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((confirmed, tabs)) = view.read(cx).removal() else {
            return;
        };
        let branch = confirmed.branch.clone();
        let confirmed_tabs: Vec<_> = tabs.iter().map(|(id, _)| *id).collect();
        view.update(cx, |view, cx| view.set_busy(cx));
        cx.spawn_in(window, async move |this, cx| {
            // Re-read before closing anything: an agent could have written
            // files or the worktree could have changed since it was shown.
            let preview = cx
                .background_executor()
                .spawn({
                    let (root, path) = (root.clone(), path.clone());
                    async move { git::worktree_removal(&root, &path) }
                })
                .await;
            let Ok(true) = this.update_in(cx, |this, window, cx| {
                if !this.is_worktree_overlay(&view) {
                    return false;
                }
                let preview = match preview {
                    Ok(preview) => preview,
                    Err(error) => {
                        this.worktree_error(&view, error, window, cx);
                        return false;
                    }
                };
                let tabs = this.worktree_removal_tabs(&preview);
                let same_tabs = tabs
                    .iter()
                    .map(|&(space, index)| this.spaces[space].tabs[index].id)
                    .eq(confirmed_tabs);
                if !preview.changes.is_empty() || this.worktree_tabs_have_unsaved_editors(&tabs, cx)
                {
                    this.show_worktree_removal(&view, preview, cx);
                    return false;
                }
                if preview.branch != branch || !same_tabs {
                    this.show_worktree_removal(&view, preview, cx);
                    view.update(cx, |view, cx| {
                        view.fail(
                            "The worktree or its tabs changed. Review the list again.".into(),
                            cx,
                        )
                    });
                    return false;
                }
                let leaves = tabs
                    .iter()
                    .flat_map(|&(space, index)| this.spaces[space].tabs[index].leaves());
                let new = this.work_at_stake(leaves, cx);
                let new = new.into_iter().find(|work| !warned.contains(work));
                if let Some((_, work)) = new {
                    this.show_worktree_removal(&view, preview, cx);
                    view.update(cx, |view, cx| {
                        view.fail(
                            t(match work {
                                Work::Agent => {
                                    "An agent started working. Review the tabs and try again."
                                }
                                Work::Script | Work::Transaction => {
                                    "A database tab has new work: a script running or a transaction open. Review the tabs and try again."
                                }
                            })
                            .into(),
                            cx,
                        )
                    });
                    return false;
                }
                this.close_worktree_tabs(tabs, window, cx);
                view.focus_handle(cx).focus(window, cx);
                true
            }) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    git::remove_worktree(&root, &path, branch.as_deref().filter(|_| delete_branch))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(None) => this.close_worktree_overlay(&view, window, cx),
                Ok(Some(warning)) => {
                    let message =
                        Text::from("Worktree removed, but Git did not delete the branch: {error}")
                            .with_text("{error}", warning);
                    if this.is_worktree_overlay(&view) {
                        view.update(cx, |view, cx| view.removed_with_warning(message, cx));
                    } else {
                        window.push_notification(Notification::error(message.render()), cx);
                    }
                }
                Err(error) => this.worktree_error(&view, error, window, cx),
            });
        })
        .detach();
    }

    fn is_worktree_overlay(&self, view: &Entity<WorktreeView>) -> bool {
        matches!(&self.overlay, Some((Overlay::Worktree(shown), _)) if shown == view)
    }

    fn close_worktree_overlay(
        &mut self,
        view: &Entity<WorktreeView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_worktree_overlay(view) {
            self.close_overlay(window, cx);
        }
    }

    fn worktree_error(
        &self,
        view: &Entity<WorktreeView>,
        error: Text,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_worktree_overlay(view) {
            view.update(cx, |view, cx| view.fail(error, cx));
        } else {
            window.push_notification(Notification::error(error.render()), cx);
        }
    }
}
