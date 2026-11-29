//! Active-folder context for the title bar.

use super::view::TITLE_ITEM;
use super::*;
use crate::features::git::{self, TitleContextGit, TitleHead};
use crate::shared::i18n::t;

#[derive(Default)]
pub(super) struct TitleContext {
    folder: Option<PathBuf>,
    git: Option<TitleContextGit>,
    generation: u64,
}

impl TitleContext {
    pub(super) fn begin(&mut self, folder: PathBuf) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.folder = Some(folder);
        self.git = None;
        self.generation
    }

    pub(super) fn complete(&mut self, generation: u64, git: Option<TitleContextGit>) -> bool {
        if self.generation != generation {
            return false;
        }
        self.git = git;
        true
    }
}

impl Workspace {
    pub(super) fn title_git_target(&self, cx: &App) -> Option<(u64, PathBuf)> {
        let state = &self.title_context;
        let git = state.git.as_ref()?;
        (state.folder.as_ref()? == &self.active_cwd(cx))
            .then(|| (state.generation, git.toplevel.clone()))
    }

    pub(super) fn sync_title_context(&mut self, cx: &mut Context<Self>) {
        let cwd = self.active_cwd(cx);
        if self.title_context.folder.as_ref() != Some(&cwd) {
            self.refresh_title_context(cx);
        }
    }

    /// Re-read the active pane's Git context, including after a Git action
    /// that leaves its folder unchanged.
    pub(super) fn refresh_title_context(&mut self, cx: &mut Context<Self>) {
        let cwd = self.active_cwd(cx);
        let generation = self.title_context.begin(cwd.clone());
        cx.spawn(async move |this, cx| {
            let lookup = cwd.clone();
            let git = cx
                .background_spawn(async move { git::title_context(&lookup) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Focus can already have changed before the next render has
                // synchronized it. The generation also rejects A → B → A.
                if this.active_cwd(cx) == cwd && this.title_context.complete(generation, git) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_title_context(
        &self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = &self.title_context;
        let git = state.git.as_ref();
        let tooltips = !self.popups_open();
        h_flex()
            .flex_none()
            .gap_2()
            // Collapse secondary text, but keep its actions as icons.
            .children(state.folder.as_ref().map(|folder| {
                let path = folder.to_string_lossy();
                let name = folder.file_name().unwrap_or(folder.as_os_str());
                context_item(
                    "title-context-folder",
                    IconName::Folder,
                    (width >= 940.).then(|| name.to_string_lossy().into_owned()),
                    format!("{}: {path}", t("Folder")),
                    116.,
                    tooltips,
                    cx.listener(|this, _, window, cx| this.open_title_folder(window, cx)),
                )
            }))
            .children(git.map(|git| {
                let (label, tip) = match &git.head {
                    TitleHead::Branch(name) => (name.clone(), format!("{}: {name}", t("Branch"))),
                    TitleHead::Detached(sha) => {
                        let label = format!("{} · {sha}", t("Detached HEAD"));
                        (label.clone(), label)
                    }
                };
                context_item(
                    "title-context-branch",
                    IconName::GitBranch,
                    Some(label),
                    tip,
                    if width >= 940. { 136. } else { 92. },
                    tooltips,
                    cx.listener(|this, event: &ClickEvent, window, cx| {
                        this.open_title_branches(event.position(), window, cx);
                    }),
                )
            }))
            .children(git.map(|git| {
                let label = if git.linked_worktree {
                    git.toplevel
                        .file_name()
                        .unwrap_or(git.toplevel.as_os_str())
                        .to_string_lossy()
                        .into_owned()
                } else {
                    t("Main worktree").into()
                };
                let tip = format!("{}: {label} · {}", t("Worktree"), git.toplevel.display());
                context_item(
                    "title-context-worktree",
                    IconName::FolderGit,
                    (width >= 1120.).then_some(label),
                    tip,
                    116.,
                    tooltips,
                    cx.listener(|this, event: &ClickEvent, window, cx| {
                        this.open_title_worktrees(event.position(), window, cx);
                    }),
                )
            }))
    }
}

fn context_item(
    id: &'static str,
    icon: IconName,
    label: Option<String>,
    tip: String,
    max_width: f32,
    tooltips: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .h(rems(TITLE_ITEM / 16.))
        .gap_1()
        .text_xs()
        .text_color(ui::muted())
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(ui::surface_hover()))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
        .when(tooltips, |item| {
            item.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
        .child(Icon::new(icon).xsmall().text_color(ui::faint()))
        .when_some(label, |item, label| {
            item.child(div().max_w(rems(max_width / 16.)).truncate().child(label))
        })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::TitleContext;
    use crate::features::git::{TitleContextGit, TitleHead};

    fn git_at(folder: &Path, branch: &str) -> Option<TitleContextGit> {
        Some(TitleContextGit {
            toplevel: folder.into(),
            head: TitleHead::Branch(branch.into()),
            linked_worktree: false,
        })
    }

    #[test]
    fn title_context_rejects_results_from_an_earlier_focus_or_refresh() {
        let mut state = TitleContext::default();
        let a = PathBuf::from("folder-a");
        let b = PathBuf::from("folder-b");
        let first = state.begin(a.clone());
        assert_eq!(state.folder.as_ref(), Some(&a));
        assert!(state.complete(first, git_at(&a, "old")));
        assert_eq!(state.git, git_at(&a, "old"));

        let away = state.begin(b.clone());
        assert_eq!(state.folder.as_ref(), Some(&b));
        assert_eq!(state.git, None);
        let back = state.begin(a.clone());
        assert_eq!(state.folder.as_ref(), Some(&a));
        assert!(!state.complete(first, git_at(&a, "old")));
        assert!(!state.complete(away, None));
        assert_eq!(state.git, None);
        assert!(state.complete(back, git_at(&a, "current")));

        let refresh = state.begin(a.clone());
        assert!(!state.complete(back, git_at(&a, "outdated")));
        assert_eq!(state.git, None);
        assert!(state.complete(refresh, git_at(&a, "new")));
        assert_eq!(state.git, git_at(&a, "new"));
    }
}
