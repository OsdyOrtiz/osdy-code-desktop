//! Named workspaces: create, switch, rename, delete, branch switching.

use super::menu::RenameTarget;
use super::*;
use gentle_core::workspaces::{
    WorkspaceDrop, WorkspaceDropZone, next_workspace_group_id, ungroup_workspaces, workspace_drop,
    workspace_group_membership,
};

impl Workspace {
    pub(super) fn create_workspace_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = self.add_workspace_group(t("Group"), Badge::default(), cx) {
            let id = group.id;
            self.start_group_rename(id, window, cx);
        }
    }

    fn add_workspace_group(
        &mut self,
        name: &str,
        badge: Badge,
        cx: &mut Context<Self>,
    ) -> Option<&WorkspaceGroup> {
        let mut remote_id = [0; 16];
        if let Err(err) = getrandom::fill(&mut remote_id) {
            eprintln!("gentle-shell-gpui: could not allocate a workspace group id: {err}");
            return None;
        }
        let id = next_workspace_group_id(self.groups.iter().map(|group| group.id));
        let name = self.unique_group_name(id, name);
        self.groups.push(WorkspaceGroup {
            id,
            name,
            badge,
            collapsed: false,
            remote_id: Some(remote_id),
        });
        self.schedule_save(cx);
        cx.notify();
        self.groups.last()
    }

    pub(crate) fn create_remote_workspace_group(
        &mut self,
        index: usize,
        name: &str,
        badge: Badge,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let group = self.add_workspace_group(name, badge, cx)?;
        let (id, wire_id) = (group.id, group.wire_id());
        self.set_workspace_group(index, Some(id), cx);
        Some(wire_id)
    }

    fn unique_group_name(&self, id: u64, name: &str) -> String {
        workspaces::unique_name(
            self.groups
                .iter()
                .filter(|group| group.id != id)
                .map(|group| group.name.as_str()),
            name,
        )
    }

    pub(crate) fn rename_workspace_group(&mut self, id: u64, name: &str, cx: &mut Context<Self>) {
        let name = self.unique_group_name(id, name);
        if let Some(group) = self.groups.iter_mut().find(|group| group.id == id)
            && group.name != name
        {
            group.name = name;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    pub(super) fn toggle_workspace_group(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(group) = self.groups.iter_mut().find(|group| group.id == id) {
            group.collapsed = !group.collapsed;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// Drop group `from` on group `to`'s header: it takes that group's place
    /// in the sidebar, like a workspace row dropped on another one's edge.
    pub(super) fn move_workspace_group(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.groups.len() || to >= self.groups.len() {
            return;
        }
        let group = self.groups.remove(from);
        self.groups.insert(to, group);
        self.schedule_save(cx);
        cx.notify();
    }

    pub(crate) fn set_workspace_group(
        &mut self,
        index: usize,
        group: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if workspace_group_membership(group, self.groups.iter().map(|g| g.id)) == group
            && let Some(space) = self.spaces.get_mut(index)
            && space.group != group
        {
            space.group = group;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// The workspace row being dragged, while a drag is under way.
    pub(super) fn dragging_workspace(&self, cx: &App) -> Option<usize> {
        let (index, chip) = self.dragged_workspace.as_ref()?;
        (cx.has_active_drag() && chip.upgrade().is_some()).then_some(*index)
    }

    /// Drop workspace `from` on workspace `target`'s `zone`: the center
    /// groups them (a new group starts its inline rename), the edges reorder
    /// and move `from` into the target's section.
    pub(super) fn drop_workspace(
        &mut self,
        from: usize,
        target: usize,
        zone: WorkspaceDropZone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let group = |index: usize| {
            self.spaces.get(index).map(|space| {
                workspace_group_membership(space.group, self.groups.iter().map(|g| g.id))
            })
        };
        let (Some(from_group), Some(target_group)) = (group(from), group(target)) else {
            return;
        };
        match workspace_drop(from, target, zone, from_group, target_group) {
            WorkspaceDrop::Keep => {}
            WorkspaceDrop::Join(id) => self.set_workspace_group(from, Some(id), cx),
            WorkspaceDrop::Gather => {
                let Some(id) = self
                    .add_workspace_group(t("Group"), Badge::default(), cx)
                    .map(|group| group.id)
                else {
                    return;
                };
                self.set_workspace_group(target, Some(id), cx);
                self.set_workspace_group(from, Some(id), cx);
                self.start_group_rename(id, window, cx);
            }
            WorkspaceDrop::Move { to, group } => {
                self.set_workspace_group(from, group, cx);
                self.move_workspace(from, to, window, cx);
            }
        }
    }

    pub(crate) fn delete_workspace_group(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popups(window, cx);
        if self.renaming_group(id) {
            self.finish_workspace_rename(false, window, cx);
        }
        self.groups.retain(|group| group.id != id);
        ungroup_workspaces(id, self.spaces.iter_mut().map(|space| &mut space.group));
        self.schedule_save(cx);
        cx.notify();
    }

    pub(super) fn current_space(&self) -> Option<&Space> {
        if self.choosing_workspace {
            return None;
        }
        self.spaces.get(self.current)
    }

    pub(super) fn current_space_mut(&mut self) -> Option<&mut Space> {
        if self.choosing_workspace {
            return None;
        }
        self.spaces.get_mut(self.current)
    }

    pub(super) fn space(&self) -> &Space {
        self.current_space().expect("a workspace is selected")
    }

    pub(super) fn space_mut(&mut self) -> &mut Space {
        self.current_space_mut().expect("a workspace is selected")
    }

    pub(super) fn push_space(&mut self, name: Option<String>, root: PathBuf) -> usize {
        let base = name.unwrap_or_else(|| ui::split_path(&root).1);
        let name = workspaces::unique_name(self.spaces.iter().map(|s| s.name.as_str()), &base);
        self.spaces.push(Space::new(name, root));
        self.spaces.len() - 1
    }

    pub(super) fn switch_workspace(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .spaces
            .get(index)
            .is_none_or(|space| self.choosing_workspace && !space.root.is_dir())
        {
            return;
        }
        self.close_popups(window, cx);
        // Selection belongs to the shown workspace; it does not survive a switch.
        self.clear_tab_selection(cx);
        // A rename left by switching keeps its name, like a blur.
        self.finish_workspace_rename(true, window, cx);
        let was_choosing = self.choosing_workspace;
        let changed = was_choosing || index != self.current;
        self.choosing_workspace = false;
        self.current = index;
        if was_choosing {
            self.restore_browser_tabs(window, cx);
        }
        if changed {
            cx.emit(WorkspaceEvent::WorkspaceSwitched);
        }
        if !self.space().tabs.is_empty() {
            let active = self.space().active;
            self.activate(active, window, cx);
        } else {
            // An empty workspace has no pane to own the keyboard: keep the
            // root handle focused so the window-level shortcuts stay
            // reachable there.
            self.focus_active(window, cx);
        }
        self.space_mut().last_active = workspaces::now();
        self.schedule_save(cx);
        cx.notify();
    }

    pub(super) fn create_workspace(
        &mut self,
        name: Option<String>,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.push_space(name.filter(|n| !n.trim().is_empty()), root);
        self.switch_workspace(index, window, cx);
        self.open_default_agent(window, cx);
    }

    /// Open a new tab in a specific workspace, using its root rather than
    /// the working directory of a previously focused agent.
    pub(super) fn open_workspace_tab(
        &mut self,
        index: usize,
        kind: PaneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(space) = self.spaces.get_mut(index) else {
            return;
        };
        space.sidebar_expanded = true;
        let root = space.root.clone();
        if self.choosing_workspace || index != self.current {
            self.switch_workspace(index, window, cx);
        }
        self.open_tab(kind, root, None, None, window, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    pub(super) fn pick_workspace_folder(
        &mut self,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choosing = self.choosing_workspace;
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                t(if choosing {
                    "Open folder…"
                } else {
                    "Create workspace"
                })
                .into(),
            ),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.pop() else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if choosing {
                    if path.is_dir() && this.show_folder(path, window, cx) {
                        this.open_default_agent(window, cx);
                    }
                } else {
                    this.create_workspace(name, path, window, cx);
                }
            });
        })
        .detach();
    }

    /// Point the shown workspace at another folder: the sidebar re-roots on
    /// [`WorkspaceEvent::RootChanged`] and new tabs open there. Open tabs
    /// keep their own folders.
    pub(super) fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let Some(space) = self.current_space_mut() else {
            return;
        };
        if space.root == root || !root.is_dir() {
            return;
        }
        space.root = root;
        cx.emit(WorkspaceEvent::RootChanged);
        self.schedule_save(cx);
        cx.notify();
    }

    /// The Files sidebar's search field: the palette's file finder.
    pub fn search_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(Category::Files, window, cx);
    }

    pub(super) fn rename_workspace(&mut self, index: usize, name: String, cx: &mut Context<Self>) {
        let others = self
            .spaces
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(_, s)| s.name.as_str());
        let name = workspaces::unique_name(others, &name);
        if let Some(space) = self.spaces.get_mut(index) {
            space.name = name;
        }
        self.schedule_save(cx);
        cx.notify();
    }

    pub(super) fn confirm_delete_workspace(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(space) = self.spaces.get(index) else {
            return;
        };
        if self.spaces.len() < 2 {
            return;
        }
        let name = space.name.clone();
        let title = t("Delete workspace “{name}”?").replace("{name}", &name);
        let closing = space.tabs.iter().flat_map(Tab::leaves);
        let queries = self.query_titles(closing.clone(), cx).len();
        let transactions = self.transaction_titles(closing.clone(), cx).len();
        let busy = self.busy_titles(closing, cx).len();
        let tabs = space.tabs.len();
        let tab_warning = t(if tabs == 1 {
            "Its tab will close."
        } else {
            "Its {count} tabs will close."
        })
        .replace("{count}", &tabs.to_string());
        let busy_warning = match busy {
            0 => None,
            1 => Some(t("1 agent is working and will stop.").to_string()),
            n => Some(
                t("{count} agents are working and will stop.").replace("{count}", &n.to_string()),
            ),
        };
        let queries_warning = match queries {
            0 => None,
            1 => Some(t("1 script is running in a database and will stop.").to_string()),
            n => Some(
                t("{count} scripts are running in databases and will stop.")
                    .replace("{count}", &n.to_string()),
            ),
        };
        let transactions_warning = match transactions {
            0 => None,
            1 => Some(t("1 transaction is open in a database and will be undone.").to_string()),
            n => Some(
                t("{count} transactions are open in databases and will be undone.")
                    .replace("{count}", &n.to_string()),
            ),
        };
        let warnings: Vec<_> = (busy_warning.into_iter())
            .chain(queries_warning)
            .chain(transactions_warning)
            .collect();
        let description = format!(
            "{tab_warning} {}",
            t("Files and conversations stay on disk.")
        );
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, name) = (this.clone(), name.clone());
            alert
                .title(title.clone())
                .description(description.clone())
                .children(warnings.iter().cloned().map(|warning| {
                    div()
                        .debug_selector(|| warning.clone())
                        .text_sm()
                        .text_color(ui::warning())
                        .child(warning)
                }))
                .ok_text(t("Delete"))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(index) = this.workspace_named(&name) {
                            this.delete_workspace(index, window, cx);
                        }
                    });
                    true
                })
        });
    }

    pub(super) fn delete_workspace(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.spaces.len() || self.spaces.len() < 2 {
            return;
        }
        self.close_popups(window, cx);
        self.finish_workspace_rename(false, window, cx);
        if index == self.current && !self.choosing_workspace {
            let next = self.previous_workspace(index).unwrap_or(0);
            self.switch_workspace(next, window, cx);
        }
        let space = self.spaces.remove(index);
        self.forget_closed_in(index);
        for tab in space.tabs {
            for pane in tab.leaves() {
                // Dropping a session drops its PiProcess, which shuts the backend down.
                self.panes.remove(&pane);
            }
        }
        if self.current > index {
            self.current -= 1;
        } else {
            self.current = self.current.min(self.spaces.len() - 1);
        }
        // Workspace-indexed state follows the shift, or goes with the workspace.
        self.tab_selection = self.tab_selection.take().and_then(|sel| {
            let moved =
                gentle_core::workspaces::adjust_workspace_index_after_delete(sel.space, index);
            super::tab_panel::remap_selection_space(Some(sel), moved)
        });
        self.schedule_save(cx);
        cx.notify();
    }

    /// The workspace shown last before `index`: where deleting `index`
    /// switches to. `None` when it is the only one.
    pub(super) fn previous_workspace(&self, index: usize) -> Option<usize> {
        (0..self.spaces.len())
            .filter(|i| *i != index)
            .max_by_key(|i| self.spaces[*i].last_active)
    }

    /// Drag a workspace row in the vertical sidebar to reorder workspaces.
    /// The shown workspace is tracked by identity and every
    /// workspace-indexed state is remapped (dropped when it has no new
    /// index). Open menus and the badge picker close, since they hold
    /// workspace indexes.
    pub(super) fn move_workspace(
        &mut self,
        from: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if from == to || from >= self.spaces.len() || to >= self.spaces.len() {
            return;
        }
        self.close_popups(window, cx);
        let order = gentle_core::workspaces::reorder_workspaces(self.spaces.len(), from, to);
        let remap = gentle_core::workspaces::workspace_index_remap(&order);

        let mut old: Vec<Option<Space>> = self.spaces.drain(..).map(Some).collect();
        self.spaces = order
            .iter()
            .filter_map(|old_index| old.get_mut(*old_index).and_then(Option::take))
            .collect();

        self.current = remap.get(self.current).copied().unwrap_or(0);
        self.workspace_rename = self.workspace_rename.take().and_then(|mut rename| {
            if let RenameTarget::Workspace(index, source) = rename.target {
                rename.target = RenameTarget::Workspace(*remap.get(index)?, source);
            }
            Some(rename)
        });
        self.closed
            .retain_mut(|closed| match remap.get(closed.space) {
                Some(new) => {
                    closed.space = *new;
                    true
                }
                None => false,
            });
        let selection_space = self
            .tab_selection
            .as_ref()
            .and_then(|sel| remap.get(sel.space).copied());
        self.tab_selection =
            super::tab_panel::remap_selection_space(self.tab_selection.take(), selection_space);
        self.schedule_save(cx);
        cx.notify();
    }

    pub(super) fn confirm_switch_branch(
        &mut self,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = self.space().root.clone();
        let title = crate::shared::i18n::t("Switch to “{branch}”?").replace("{branch}", &branch);
        let folder = ui::split_path(&root).1;
        let description = crate::shared::i18n::t(
            "Runs {command} in {folder}. Uncommitted changes that conflict make git refuse.",
        );
        let description = if let Some((before, after)) = description.split_once("{command}") {
            format!(
                "{}git switch {branch}{}",
                before.replace("{folder}", &folder),
                after.replace("{folder}", &folder)
            )
        } else {
            description.to_string()
        };
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, root, branch) = (this.clone(), root.clone(), branch.clone());
            alert
                .title(title.clone())
                .description(description.clone())
                .ok_text(crate::shared::i18n::t("Switch"))
                .cancel_text(crate::shared::i18n::t("Cancel"))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let (root, branch) = (root.clone(), branch.clone());
                    let _ = this.update(cx, |_, cx| {
                        cx.spawn_in(window, async move |workspace, cx| {
                            let label = branch.clone();
                            let result = cx
                                .background_executor()
                                .spawn(async move {
                                    crate::features::palette::switch_branch(&root, &branch)
                                })
                                .await;
                            let _ = cx.update(|window, cx| {
                                let note = match result {
                                    Ok(()) => Notification::success(
                                        crate::shared::i18n::t("Switched to {branch}")
                                            .replace("{branch}", &label),
                                    ),
                                    Err(message) => Notification::error(message),
                                };
                                window.push_notification(note, cx);
                                // Chats show the branch: read it again.
                                let _ = workspace.update(cx, |ws, cx| {
                                    let ids: Vec<_> = ws.panes.keys().copied().collect();
                                    for id in ids {
                                        if let Some(session) = ws.closing_agent(id, cx) {
                                            session.update(cx, |s, cx| s.refresh_branch(cx));
                                        }
                                    }
                                });
                            });
                        })
                        .detach();
                    });
                    true
                })
        });
    }

    // ── Panes ───────────────────────────────────────────────────────────────
}

#[cfg(test)]
mod tests {
    use crate::features::workspace::stages::tests::with_workspace;
    use crate::features::workspaces::WorkspaceGroup;
    use gpui_kit::TestAppContext;

    #[gpui::test]
    fn dropping_a_group_on_another_takes_its_place(cx: &mut TestAppContext) {
        with_workspace(cx, |workspace, _, cx| {
            workspace.update(cx, |w, cx| {
                w.groups = (1..=3)
                    .map(|id| WorkspaceGroup {
                        id,
                        name: format!("G{id}"),
                        badge: Default::default(),
                        collapsed: false,
                        remote_id: None,
                    })
                    .collect();
                let ids = |w: &super::Workspace| w.groups.iter().map(|g| g.id).collect::<Vec<_>>();
                w.move_workspace_group(0, 2, cx);
                assert_eq!(ids(w), [2, 3, 1]);
                w.move_workspace_group(2, 0, cx);
                assert_eq!(ids(w), [1, 2, 3]);
                w.move_workspace_group(1, 5, cx);
                assert_eq!(ids(w), [1, 2, 3]);
            });
        });
    }
}
