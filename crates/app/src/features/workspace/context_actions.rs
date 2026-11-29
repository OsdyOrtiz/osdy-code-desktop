//! Actions launched from the active-pane title context.

use super::*;
use crate::features::{git, palette};
use crate::shared::i18n::t;

#[derive(Clone, Copy)]
enum Picker {
    Branches,
    Worktrees,
}

enum Choice {
    Branch(String),
    Worktree(PathBuf),
}

impl Picker {
    fn choices(self, root: &Path) -> Vec<(String, bool, Choice)> {
        match self {
            Self::Branches => palette::list_branches(root)
                .into_iter()
                .map(|(name, current)| (name.clone(), current, Choice::Branch(name)))
                .collect(),
            Self::Worktrees => git::context_worktrees(root)
                .into_iter()
                .map(|(main, tree)| {
                    let name = if main {
                        t("Main worktree").to_owned()
                    } else {
                        tree.path
                            .file_name()
                            .unwrap_or(tree.path.as_os_str())
                            .to_string_lossy()
                            .into_owned()
                    };
                    let label = if tree.detached {
                        let sha: String = tree.head.unwrap_or_default().chars().take(7).collect();
                        format!("{name} · {} · {sha}", t("Detached HEAD"))
                    } else if let Some(branch) = tree.branch {
                        format!("{name} · {branch}")
                    } else {
                        name
                    };
                    let current = tree.path == root;
                    (label, current, Choice::Worktree(tree.path))
                })
                .collect(),
        }
    }
}

impl Workspace {
    pub(super) fn open_title_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popups(window, cx);
        self.open_explorer(window, cx);
    }

    pub(super) fn open_title_branches(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_title_git_picker(Picker::Branches, position, window, cx);
    }

    pub(super) fn open_title_worktrees(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_title_git_picker(Picker::Worktrees, position, window, cx);
    }

    fn open_title_git_picker(
        &mut self,
        picker: Picker,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.title_git_target(cx) else {
            return;
        };
        let space = self.current;
        let root = target.1.clone();
        self.close_popups(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let choices = cx
                .background_executor()
                .spawn(async move { picker.choices(&root) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.title_picker_is_current(space, &target, cx)
                    || this.popups_open()
                    || window.has_active_dialog(cx)
                {
                    return;
                }
                let workspace = cx.entity().downgrade();
                this.open_owned_menu(
                    "title-git-picker",
                    position,
                    move |mut menu, _, _| {
                        if choices.is_empty() {
                            return menu.item(PopupMenuItem::new(t(match picker {
                                Picker::Branches => "No local branches here",
                                Picker::Worktrees => "No matches",
                            })));
                        }
                        for (label, current, choice) in choices {
                            let weak = workspace.clone();
                            let target = target.clone();
                            menu = menu.item(PopupMenuItem::new(label).checked(current).on_click(
                                move |_, window, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        if !this.title_picker_is_current(space, &target, cx) {
                                            return;
                                        }
                                        this.close_menu(window, cx);
                                        match &choice {
                                            Choice::Branch(branch) if !current => {
                                                this.confirm_switch_branch_at(
                                                    target.1.clone(),
                                                    branch.clone(),
                                                    Some((space, target.0)),
                                                    window,
                                                    cx,
                                                );
                                            }
                                            Choice::Worktree(path) => {
                                                this.open_or_focus_worktree(path, window, cx);
                                            }
                                            Choice::Branch(_) => {}
                                        }
                                    });
                                },
                            ));
                        }
                        menu
                    },
                    window,
                    cx,
                );
            });
        })
        .detach();
    }

    pub(super) fn title_picker_is_current(
        &self,
        space: usize,
        target: &(u64, PathBuf),
        cx: &App,
    ) -> bool {
        self.current == space && self.title_git_target(cx).as_ref() == Some(target)
    }

    fn worktree_tab(&self, folder: &Path, cx: &App) -> Option<usize> {
        let folder = workspaces::root_key(folder.to_path_buf());
        self.space().tabs.iter().position(|tab| match &tab.state {
            TabState::Unbuilt(saved) => saved.layout.leaves().into_iter().any(|pane| {
                pane.kind == PaneKind::Agent && workspaces::root_key(pane.cwd) == folder
            }),
            TabState::Built { tree, .. } => {
                self.matching_worktree_pane(tree, &folder, cx).is_some()
            }
        })
    }

    fn matching_worktree_pane(
        &self,
        tree: &PaneTree<PaneId>,
        folder: &Path,
        cx: &App,
    ) -> Option<PaneId> {
        tree.leaves().into_iter().find(|id| {
            self.panes.get(id).is_some_and(|pane| {
                pane.item.kind == PaneKind::Agent
                    && workspaces::root_key(self.pane_cwd(pane, cx)) == folder
            })
        })
    }

    fn open_or_focus_worktree(
        &mut self,
        folder: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.worktree_tab(folder, cx) {
            self.activate(index, window, cx);
            let folder = workspaces::root_key(folder.to_path_buf());
            if let Some(pane) = self
                .tab()
                .and_then(|tab| tab.built_tree())
                .and_then(|tree| self.matching_worktree_pane(tree, &folder, cx))
            {
                self.focus_pane(pane, window, cx);
            }
        } else {
            self.open_agent_tab(folder.to_path_buf(), window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, Context, TestAppContext};

    use super::super::stages::tests::with_workspace;
    use super::super::{
        ExplorerEvent, Invisible, Overlay, Pane, PaneId, PaneItem, PaneKind, PaneTree, SavedPane,
        SavedTab, Tab, TabState, Workspace,
    };
    use crate::features::git::{TitleContextGit, TitleHead};

    fn agent_tab(id: usize, cwd: PathBuf) -> Tab {
        Tab {
            id,
            pinned: false,
            state: TabState::Unbuilt(SavedTab {
                layout: PaneTree::Leaf(SavedPane {
                    kind: PaneKind::Agent,
                    cwd,
                    path: None,
                    session: Some(PathBuf::from("conversation.jsonl")),
                }),
                pinned: false,
                focused: 0,
            }),
        }
    }

    fn built_agent(ws: &mut Workspace, id: PaneId, cwd: PathBuf, cx: &mut Context<Workspace>) {
        let view = cx.new(|_| Invisible);
        ws.panes.insert(
            id,
            Pane {
                item: PaneItem {
                    kind: PaneKind::Agent,
                    view: view.into(),
                    focus: cx.focus_handle(),
                    title: Rc::new(|_| Default::default()),
                    unsaved: None,
                },
                session: None,
                cwd,
                path: None,
                session_file: None,
                conversation: 0,
                title: Default::default(),
                running: false,
                needs_you: false,
                background: Default::default(),
                _subscriptions: Vec::new(),
            },
        );
        ws.space_mut().tabs.push(Tab {
            id,
            pinned: false,
            state: TabState::Built {
                tree: PaneTree::Leaf(id),
                focused: id,
            },
        });
    }

    #[gpui::test]
    fn title_context_folder_uses_explorer_to_open_and_reuse_a_workspace(cx: &mut TestAppContext) {
        let selected = PathBuf::from("context-selected-folder");
        let mut fixture = None;
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |ws, _| {
                let original = selected.join("source");
                ws.space_mut().root = original.clone();
                ws.space_mut().tabs.push(agent_tab(10, original));
            });
            fixture = Some((workspace.clone(), window.window_handle()));
        });
        let (workspace, window) = fixture.unwrap();
        for _ in 0..2 {
            let explorer = cx.update(|cx| {
                window
                    .update(cx, |_, window, cx| {
                        workspace.update(cx, |ws, cx| {
                            ws.open_title_folder(window, cx);
                            let Some((Overlay::Explorer(explorer), _)) = &ws.overlay else {
                                panic!("title folder should open Explorer");
                            };
                            explorer.clone()
                        })
                    })
                    .unwrap()
            });
            cx.update(|cx| {
                explorer.update(cx, |_, cx| {
                    cx.emit(ExplorerEvent::OpenAgent(selected.clone()))
                });
            });
            cx.update(|cx| {
                workspace.update(cx, |ws, cx| {
                    assert_eq!(ws.space().root, selected);
                    assert_eq!(ws.spaces.len(), 2);
                    let original = ws.spaces[0].tabs[0].state.unbuilt().unwrap();
                    let pane = &original.layout.leaves()[0];
                    assert_eq!(pane.cwd, selected.join("source"));
                    assert_eq!(
                        pane.session.as_deref(),
                        Some(Path::new("conversation.jsonl"))
                    );
                    // Leave the chosen workspace to prove the second selection
                    // activates it rather than creating another one.
                    ws.current = 0;
                    cx.notify();
                });
            });
        }
    }

    #[gpui::test]
    fn title_context_branch_targets_displayed_git_but_palette_targets_workspace(
        cx: &mut TestAppContext,
    ) {
        with_workspace(cx, |workspace, _, cx| {
            workspace.update(cx, |ws, cx| {
                let pane_folder = PathBuf::from("other-repo/subdir");
                let repo = PathBuf::from("other-repo");
                ws.space_mut().root = PathBuf::from("workspace-root");
                built_agent(ws, 10, pane_folder.clone(), cx);
                let generation = ws.title_context.begin(pane_folder);
                assert!(ws.title_context.complete(
                    generation,
                    Some(TitleContextGit {
                        toplevel: repo.clone(),
                        head: TitleHead::Branch("main".into()),
                        linked_worktree: false,
                    }),
                ));
                assert_eq!(ws.palette_branch_root(), Path::new("workspace-root"));
                let target = (generation, repo);
                assert_eq!(ws.title_git_target(cx).as_ref(), Some(&target));
                assert!(ws.title_picker_is_current(ws.current, &target, cx));
                built_agent(ws, 11, PathBuf::from("moved-focus"), cx);
                ws.space_mut().active = 1;
                assert_eq!(ws.title_git_target(cx), None);
                assert!(!ws.title_picker_is_current(ws.current, &target, cx));
            });
        });
    }

    #[gpui::test]
    fn title_context_worktree_reuses_matching_built_and_unbuilt_agent_tabs(
        cx: &mut TestAppContext,
    ) {
        with_workspace(cx, |workspace, window, cx| {
            workspace.update(cx, |ws, cx| {
                let target = PathBuf::from("linked-worktree");
                ws.space_mut().tabs.push(agent_tab(10, "main".into()));
                ws.space_mut().tabs.push(agent_tab(11, target.clone()));
                assert_eq!(ws.worktree_tab(&target, cx), Some(1));
                assert_eq!(ws.worktree_tab(Path::new("not-open"), cx), None);

                let built = PathBuf::from("built-worktree");
                built_agent(ws, 12, built.clone(), cx);
                ws.open_or_focus_worktree(&built, window, cx);
                assert_eq!(ws.space().active, 2);
                assert_eq!(ws.focused_pane(), Some(12));
                assert_eq!(ws.space().tabs.len(), 3);
            });
        });
    }
}
