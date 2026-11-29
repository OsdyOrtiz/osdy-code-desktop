//! The create and remove worktree screens. Workspace owns agent tab lifecycle.

use std::path::{Path, PathBuf};

use gentle_core::git::refs::worktree_path_label;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::files::Text;
use crate::features::git::{self, RefsSnapshot, WorktreeRemoval};
use crate::shared::{i18n::t, ui};

pub enum WorktreeEvent {
    Close,
    Create {
        root: PathBuf,
        branch: String,
        new: bool,
        base: Option<String>,
        folder: PathBuf,
        prompt: Option<String>,
    },
    Remove {
        delete_branch: bool,
    },
}

struct Create {
    repo: Option<(PathBuf, RefsSnapshot)>,
    branch: Entity<InputState>,
    existing: Option<String>,
    base: Option<(String, String)>,
    folder: Entity<InputState>,
    suggested: Option<(PathBuf, String)>,
    prompt: Entity<InputState>,
    _branch_changes: Subscription,
}

#[derive(Default)]
struct Remove {
    preview: Option<WorktreeRemoval>,
    tabs: Vec<(usize, SharedString)>,
    unsaved: bool,
    delete_branch: bool,
    removed: bool,
}

pub struct WorktreeView {
    focus: FocusHandle,
    create: Option<Create>,
    remove: Remove,
    detail: SharedString,
    busy: bool,
    error: Option<Text>,
}

impl EventEmitter<WorktreeEvent> for WorktreeView {}

impl Focusable for WorktreeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WorktreeView {
    pub fn create(
        cwd: PathBuf,
        initial: Option<(String, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (branch, existing) = match initial {
            Some((name, true)) => (name, None),
            Some((name, false)) => (String::new(), Some(name)),
            None => (String::new(), None),
        };
        let branch_input = cx.new(|cx| {
            let mut field = InputState::new(window, cx);
            field.set_value(branch, window, cx);
            field
        });
        let branch_changes =
            cx.subscribe_in(&branch_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.suggest_folder(window, cx);
                }
            });
        let detail = path_label(&cwd.to_string_lossy()).into();
        let job = cx.background_spawn({
            let cwd = cwd.clone();
            async move {
                let root = git::toplevel(&cwd)?;
                let refs = git::refs_snapshot(&root)?;
                Some((root, refs))
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let repo = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                if let Some(repo) = repo {
                    this.create.as_mut().unwrap().repo = Some(repo);
                    this.suggest_folder(window, cx);
                } else {
                    this.error = Some("Not a git repository".into());
                }
                cx.notify();
            });
        })
        .detach();
        Self {
            create: Some(Create {
                repo: None,
                branch: branch_input,
                existing,
                base: None,
                folder: cx.new(|cx| InputState::new(window, cx)),
                suggested: None,
                prompt: cx.new(|cx| InputState::new(window, cx)),
                _branch_changes: branch_changes,
            }),
            focus: cx.focus_handle(),
            remove: Remove::default(),
            detail,
            busy: true,
            error: None,
        }
    }

    pub fn remove(path: &Path, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            create: None,
            remove: Remove::default(),
            detail: path_label(&path.to_string_lossy()).into(),
            busy: true,
            error: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn set_busy(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        cx.notify();
    }

    pub fn fail(&mut self, error: Text, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(error);
        cx.notify();
    }

    pub fn removal(&self) -> Option<(&WorktreeRemoval, &[(usize, SharedString)])> {
        Some((self.remove.preview.as_ref()?, &self.remove.tabs))
    }

    pub fn show_removal(
        &mut self,
        preview: WorktreeRemoval,
        tabs: Vec<(usize, SharedString)>,
        unsaved: bool,
        cx: &mut Context<Self>,
    ) {
        self.remove.preview = Some(preview);
        self.remove.tabs = tabs;
        self.remove.unsaved = unsaved;
        self.remove.delete_branch = false;
        self.busy = false;
        cx.notify();
    }

    pub fn removed_with_warning(&mut self, warning: Text, cx: &mut Context<Self>) {
        self.remove.removed = true;
        self.fail(warning, cx);
    }

    fn suggest_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.create.as_mut() else {
            return;
        };
        if form.folder.read(cx).value().as_ref() != form.suggested_label() {
            return;
        }
        let branch = form.branch(cx);
        // Don't let a submit race use the previous branch's auto-filled path.
        if form.suggested.take().is_some() {
            form.folder
                .update(cx, |field, cx| field.set_value("", window, cx));
        }
        if branch.is_empty() {
            return;
        }
        let Some((root, refs)) = &form.repo else {
            return;
        };
        let main = refs
            .worktrees
            .first()
            .map_or(root, |tree| &tree.path)
            .clone();
        let job = cx.background_spawn({
            let branch = branch.clone();
            async move { git::default_worktree_path(&main, &branch) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let form = this.create.as_mut().unwrap();
                if form.branch(cx) == branch
                    && form.folder.read(cx).value().as_ref() == form.suggested_label()
                {
                    let label = path_label(&path.to_string_lossy());
                    form.suggested = Some((path, label.clone()));
                    form.folder
                        .update(cx, |field, cx| field.set_value(label, window, cx));
                }
            });
        })
        .detach();
    }

    pub(crate) fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(form) = &self.create {
            let Some((root, _)) = &form.repo else { return };
            let input = form.folder.read(cx).value();
            let folder = match &form.suggested {
                Some((path, label)) if input.as_ref() == label => path.clone(),
                _ => PathBuf::from(input.as_ref()),
            };
            let prompt = form.prompt.read(cx).value();
            cx.emit(WorktreeEvent::Create {
                root: root.clone(),
                branch: form.branch(cx),
                new: form.existing.is_none(),
                base: form.base.as_ref().map(|(reference, _)| reference.clone()),
                folder,
                prompt: (!prompt.trim().is_empty()).then(|| prompt.to_string()),
            });
        } else if self.can_remove() {
            cx.emit(WorktreeEvent::Remove {
                delete_branch: self.remove.delete_branch,
            });
        }
    }

    fn can_remove(&self) -> bool {
        self.remove
            .preview
            .as_ref()
            .is_some_and(|preview| preview.changes.is_empty())
            && !self.remove.unsaved
            && !self.remove.removed
    }

    fn render_create(&self, form: &Create, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().gap_3();
        let Some((_, refs)) = &form.repo else {
            return body.child(if self.busy { t("Reading refs…") } else { "" });
        };
        let local: Vec<_> = refs
            .branches
            .iter()
            .filter(|branch| !refs.branch_has_worktree(&branch.name))
            .map(|branch| branch.name.clone())
            .collect();
        let bases: Vec<_> = refs
            .branches
            .iter()
            .map(|branch| (format!("refs/heads/{}", branch.name), branch.name.clone()))
            .chain(
                refs.remotes
                    .iter()
                    .map(|branch| (format!("refs/remotes/{}", branch.name), branch.name.clone())),
            )
            .collect();
        let weak = cx.entity().downgrade();
        let branch_picker = Button::new("worktree-branch-picker")
            .label(
                form.existing
                    .clone()
                    .unwrap_or_else(|| t("New branch").into()),
            )
            .disabled(self.busy)
            .dropdown_menu(move |menu, _, _| {
                let item = |name: Option<String>| {
                    let weak = weak.clone();
                    PopupMenuItem::new(name.clone().unwrap_or_else(|| t("New branch").into()))
                        .on_click(move |_, window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.create.as_mut().unwrap().existing = name.clone();
                                this.suggest_folder(window, cx);
                                cx.notify();
                            });
                        })
                };
                local.iter().fold(menu.item(item(None)), |menu, name| {
                    menu.item(item(Some(name.clone())))
                })
            });
        body = body.child(
            v_flex()
                .gap_1()
                .child(ui::section_label(t("Branch")))
                .child(branch_picker),
        );
        if form.existing.is_none() {
            let weak = cx.entity().downgrade();
            let base = Button::new("worktree-base")
                .label(
                    form.base
                        .as_ref()
                        .map_or_else(|| "HEAD".into(), |(_, label)| label.clone()),
                )
                .disabled(self.busy)
                .dropdown_menu(move |menu, _, _| {
                    let item = |base: Option<(String, String)>| {
                        let weak = weak.clone();
                        PopupMenuItem::new(
                            base.as_ref()
                                .map_or_else(|| "HEAD".into(), |(_, label)| label.clone()),
                        )
                        .on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.create.as_mut().unwrap().base = base.clone();
                                cx.notify();
                            });
                        })
                    };
                    bases.iter().fold(menu.item(item(None)), |menu, base| {
                        menu.item(item(Some(base.clone())))
                    })
                });
            body = body.child(self.field("Branch name", &form.branch)).child(
                v_flex()
                    .gap_1()
                    .child(ui::section_label(t("Base")))
                    .child(base),
            );
        }
        body.child(self.field("Destination folder", &form.folder))
            .child(self.field("Initial prompt (optional)", &form.prompt))
    }

    fn field(&self, label: &'static str, input: &Entity<InputState>) -> Div {
        v_flex()
            .gap_1()
            .child(ui::section_label(t(label)))
            .child(ui::field().child(Input::new(input).appearance(false).disabled(self.busy)))
    }

    fn render_remove(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().gap_3();
        let Some(preview) = &self.remove.preview else {
            return body.child(if self.busy {
                t("Reading worktree status…")
            } else {
                ""
            });
        };
        if self.remove.removed {
            return body;
        }
        let changed = preview.changes.len();
        let tabs = self.remove.tabs.len();
        let files = t(if changed == 1 {
            "{count} file changed"
        } else {
            "{count} files changed"
        });
        let agents = t(if tabs == 1 {
            "{count} agent tab"
        } else {
            "{count} agent tabs"
        });
        body = body
            .child(t(
                "Removing this worktree deletes its folder and closes the listed tabs.",
            ))
            .child(
                v_flex()
                    .gap_1()
                    .child(ui::section_label(
                        agents.replace("{count}", &tabs.to_string()),
                    ))
                    .children(
                        self.remove
                            .tabs
                            .iter()
                            .map(|(_, title)| div().child(title.clone())),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(ui::section_label(
                        files.replace("{count}", &changed.to_string()),
                    ))
                    .children(
                        preview
                            .changes
                            .iter()
                            .map(|path| div().font_family(ui::mono()).child(path.clone())),
                    ),
            );
        if changed > 0 {
            body = body.child(
                div()
                    .text_color(ui::warning())
                    .child(t(git::DIRTY_WORKTREE)),
            );
        }
        if self.remove.unsaved {
            body = body.child(div().text_color(ui::warning()).child(t(
                "Save unsaved editors in the listed tabs before removing this worktree.",
            )));
        }
        if let Some(branch) = &preview.branch {
            let weak = cx.entity().downgrade();
            body = body.child(
                Checkbox::new("worktree-delete-branch")
                    .label(
                        t("Also delete branch {name} (only if merged)").replace("{name}", branch),
                    )
                    .checked(self.remove.delete_branch)
                    .disabled(self.busy || !self.can_remove())
                    .on_click(move |checked, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.remove.delete_branch = *checked;
                            cx.notify();
                        });
                    }),
            );
        }
        body
    }
}

pub(super) fn path_label(path: &str) -> String {
    worktree_path_label(path, cfg!(windows))
}

impl Create {
    fn suggested_label(&self) -> &str {
        self.suggested
            .as_ref()
            .map_or("", |(_, label)| label.as_str())
    }

    fn branch(&self, cx: &App) -> String {
        self.existing
            .clone()
            .unwrap_or_else(|| self.branch.read(cx).value().to_string())
    }
}

impl Render for WorktreeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let creating = self.create.is_some();
        let close = |_: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
            cx.emit(WorktreeEvent::Close)
        };
        let header = ui::screen_header()
            .child(
                Icon::new(IconName::FolderGit)
                    .small()
                    .text_color(ui::muted()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t(if creating {
                        "New worktree"
                    } else {
                        "Remove worktree"
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(self.detail.clone()),
            )
            .child(
                Button::new("worktree-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(t("Close (Esc)"))
                    .disabled(self.busy)
                    .on_click(cx.listener(close)),
            );
        let body = div()
            .id("worktree-body")
            .min_h_0()
            .overflow_y_scroll()
            .p_4()
            .child(match &self.create {
                Some(form) => self.render_create(form, cx).into_any_element(),
                None => self.render_remove(cx).into_any_element(),
            })
            .when_some(self.error.as_ref(), |body, error| {
                body.child(div().mt_3().text_color(ui::danger()).child(error.render()))
            });
        let ready =
            self.create.as_ref().is_some_and(|form| form.repo.is_some()) || self.can_remove();
        let footer = h_flex()
            .flex_none()
            .justify_end()
            .gap_2()
            .border_t_1()
            .border_color(ui::border())
            .p_3()
            .when(self.busy, |footer| {
                footer.child(ui::spinner(px(16.), ui::muted()))
            })
            .child(
                Button::new("worktree-cancel")
                    .ghost()
                    .label(t(if self.remove.removed {
                        "Close"
                    } else {
                        "Cancel"
                    }))
                    .disabled(self.busy)
                    .on_click(cx.listener(close)),
            )
            .when(!self.remove.removed, |footer| {
                footer.child(
                    Button::new("worktree-submit")
                        .label(t(if creating {
                            "Create worktree and open agent"
                        } else {
                            "Remove"
                        }))
                        .map(|button| {
                            if creating {
                                button.primary()
                            } else {
                                button.danger()
                            }
                        })
                        .disabled(self.busy || !ready)
                        .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                )
            });
        let (backdrop, panel) = ui::screen(Some(640.));
        backdrop.occlude().child(ui::pop_in(
            "worktrees-screen",
            panel
                .track_focus(&self.focus)
                .child(header)
                .child(body)
                .child(footer),
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use gpui_kit::TestAppContext;

    use super::{WorktreeEvent, WorktreeView, git};

    #[gpui_kit::test]
    fn worktree_destination_displays_native_separators_without_rewriting_the_path(
        cx: &mut TestAppContext,
    ) {
        git::tests::with_linked_repo(|main, linked| {
            let root = git::toplevel(linked).unwrap();
            let refs = git::refs_snapshot(&root).unwrap();
            let original = git::default_worktree_path(&refs.worktrees[0].path, "new-tree");
            cx.update(gpui_kit::init);
            let window = cx.add_window(|window, cx| {
                WorktreeView::create(linked.into(), Some(("new-tree".into(), true)), window, cx)
            });
            let view = window.root(cx).unwrap();
            let observed = Rc::new(RefCell::new(Vec::new()));
            let folders = observed.clone();
            let _subscription = cx.update(|cx| {
                cx.subscribe(&view, move |_, event: &WorktreeEvent, _| {
                    if let WorktreeEvent::Create { folder, .. } = event {
                        folders.borrow_mut().push(folder.as_os_str().to_owned());
                    }
                })
            });
            cx.run_until_parked();

            let label = original.to_str().unwrap();
            let expected = if cfg!(windows) {
                label.replace('/', "\\")
            } else {
                label.to_owned()
            };
            let edited = main.with_file_name("custom");
            let edited = edited.to_str().unwrap().replace('\\', "/");
            window
                .update(cx, |view, window, cx| {
                    let input = view.create.as_ref().unwrap().folder.clone();
                    assert_eq!(input.read(cx).value().as_ref(), expected);
                    view.submit(cx);
                    input.update(cx, |field, cx| field.set_value(edited.clone(), window, cx));
                    view.submit(cx);
                })
                .unwrap();
            assert_eq!(
                *observed.borrow(),
                [
                    original.into_os_string(),
                    PathBuf::from(edited).into_os_string()
                ]
            );
        });
    }
}
