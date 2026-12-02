//! Tab lookup, inline tab rename and reordering tabs by dragging.

use super::*;

impl Workspace {
    pub(super) fn resolve_agent_worktree(&mut self, cwd: &Path, cx: &mut Context<Self>) {
        if self.agent_worktrees.contains_key(cwd) {
            return;
        }
        let cwd = cwd.to_path_buf();
        self.agent_worktrees.insert(cwd.clone(), None);
        let job = cx.background_spawn({
            let cwd = cwd.clone();
            async move {
                let path = cwd.canonicalize().unwrap_or_else(|_| cwd.clone());
                let label = crate::features::git::linked_worktree_label(&cwd);
                (path, label)
            }
        });
        cx.spawn(async move |this, cx| {
            let value = job.await;
            let _ = this.update(cx, |this, cx| {
                this.agent_worktrees.insert(cwd, Some(value));
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn normalized_agent_cwd<'a>(&'a self, cwd: &'a Path) -> &'a Path {
        self.agent_worktrees
            .get(cwd)
            .and_then(Option::as_ref)
            .map_or(cwd, |(path, _)| path)
    }

    /// Each entry is one tab, even when it contains several agent panes.
    pub(crate) fn worktree_agent_tabs(&self) -> Vec<(usize, Vec<PathBuf>)> {
        self.current_space()
            .into_iter()
            .flat_map(|space| &space.tabs)
            .filter_map(|tab| {
                let paths = self.tab_agent_paths(tab);
                (!paths.is_empty()).then_some((tab.id, paths))
            })
            .collect()
    }

    pub(super) fn tab_agent_paths(&self, tab: &Tab) -> Vec<PathBuf> {
        if let Some(saved) = tab.state.unbuilt() {
            saved
                .layout
                .leaves()
                .into_iter()
                .filter(|pane| pane.kind == PaneKind::Agent)
                .map(|pane| self.normalized_agent_cwd(&pane.cwd).to_path_buf())
                .collect()
        } else {
            tab.leaves()
                .into_iter()
                .filter_map(|id| self.panes.get(&id))
                .filter(|pane| pane.session.is_some())
                .map(|pane| self.normalized_agent_cwd(&pane.cwd).to_path_buf())
                .collect()
        }
    }

    pub(super) fn worktree_tab_branch(&self, tab: &Tab) -> Option<SharedString> {
        let cwd = tab
            .focused()
            .and_then(|id| self.panes.get(&id))
            .filter(|pane| pane.session.is_some())
            .map(|pane| &pane.cwd)
            .or_else(|| {
                tab.state
                    .saved_focused()
                    .filter(|pane| pane.kind == PaneKind::Agent)
                    .map(|pane| &pane.cwd)
            });
        let (_, label) = self.agent_worktrees.get(cwd?)?.as_ref()?;
        label
            .as_ref()
            .map(|label| SharedString::from(label.clone()))
    }

    pub(super) fn worktree_branch_label(branch: SharedString) -> Div {
        div()
            .max_w(rems(80. / 16.))
            .flex_none()
            .truncate()
            .text_size(rems(10.5 / 16.))
            .text_color(ui::muted())
            .child(branch)
    }

    pub(super) fn alloc_id(&mut self) -> usize {
        self.next_id += 1;
        self.next_id
    }

    pub(super) fn tab(&self) -> Option<&Tab> {
        let space = self.current_space()?;
        space.tabs.get(space.active)
    }

    /// Open the inline name field on tab `index` when its focused pane is an
    /// agent; terminal and file tabs keep their titles.
    pub(super) fn start_tab_rename(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.space().tabs.get(index).and_then(|t| t.state.focused()) else {
            return;
        };
        if self.panes.get(&pane).is_none_or(|p| p.session.is_none()) {
            return;
        }
        self.finish_tab_rename(false, window, cx);
        let title = self.pane_title(pane).to_string();
        let len = title.len();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                // Enter commits, and so does clicking away (like the file tree).
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.finish_tab_rename(true, window, cx)
                }
                _ => {}
            },
        );
        input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_selected_range(0..len, cx);
        });
        self.renaming = Some(TabRename {
            pane,
            input,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(super) fn cancel_tab_rename(
        &mut self,
        _: &Escape,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_tab_rename(false, window, cx);
    }

    /// Close the tab's name field; with `commit`, a changed non-empty name
    /// becomes the session's name (RPC `set_session_name`).
    pub(super) fn finish_tab_rename(
        &mut self,
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rename) = self.renaming.take() else {
            return;
        };
        let focused = rename.input.focus_handle(cx).is_focused(window);
        let name = rename.input.read(cx).value().trim().to_string();
        cx.notify();
        let Some(pane) = self.panes.get(&rename.pane) else {
            return;
        };
        // Enter and Escape hand the keyboard back to the agent; a click
        // elsewhere keeps its new focus.
        if focused {
            pane.item.focus.focus(window, cx);
        }
        if commit
            && !name.is_empty()
            && name != pane.title
            && let Some(session) = pane.session.clone()
        {
            session.update(cx, |s, cx| s.rename(name, cx));
        }
    }

    pub(super) fn tab_mut(&mut self) -> Option<&mut Tab> {
        let space = self.current_space_mut()?;
        space.tabs.get_mut(space.active)
    }

    /// Tab `tab_id` dropped on the tab at `to`: it takes that place, the
    /// tabs between shift over, and the shown tab stays shown.
    pub(super) fn move_tab(&mut self, tab_id: usize, to: usize, cx: &mut Context<Self>) {
        let space = self.space_mut();
        let Some(from) = space.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        if from == to || to >= space.tabs.len() {
            return;
        }
        // Pinned tabs form a separate group in both horizontal and vertical layouts.
        if space.tabs[from].pinned != space.tabs[to].pinned {
            return;
        }
        let shown = space.tabs.get(space.active).map(|t| t.id);
        let tab = space.tabs.remove(from);
        space.tabs.insert(to, tab);
        if let Some(shown) = shown {
            space.active = space.tabs.iter().position(|t| t.id == shown).unwrap_or(0);
        }
        self.schedule_save(cx);
        cx.notify();
    }

    pub(super) fn focused_pane(&self) -> Option<PaneId> {
        self.tab().and_then(|t| t.focused())
    }
}
