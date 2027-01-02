//! Folder explorer in the style of oil.nvim: one directory at a time, driven
//! from the keyboard, to pick where Osdy Code Desktop opens. ↵ enters a folder,
//! `-` (or ←, or ⌫ with nothing typed) goes to the parent, `~` goes home and
//! typing filters. ⌘↵ / Ctrl+↵ opens an agent tab in the selected folder (or
//! the one shown), ⌥↵ / Alt+↵ a terminal; both show the workspace rooted
//! there, creating it, like `ocd <folder>`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use gentle_core::explorer::{Entry, visible};

use crate::features::files::ops;
use crate::shared::i18n::{language, sync_placeholder, t};
use crate::shared::ui;

#[cfg(test)]
mod tests;

/// Directories with more entries than this list only the first ones.
const MAX_ENTRIES: usize = 5_000;

pub enum ExplorerEvent {
    /// Open an agent tab in this folder's workspace.
    OpenAgent(PathBuf),
    /// Open a terminal tab in this folder's workspace.
    OpenTerminal(PathBuf),
    OpenFile(PathBuf),
    Close,
}

impl EventEmitter<ExplorerEvent> for ExplorerView {}

struct FolderDraft {
    input: Entity<InputState>,
    language: gentle_core::i18n::Language,
    error: Option<String>,
    submitting: bool,
}

pub struct ExplorerView {
    dir: PathBuf,
    entries: Vec<Entry>,
    /// Folders holding a `.git`, marked as repositories.
    repos: HashSet<String>,
    /// `entries` matching the filter, as shown.
    shown: Vec<Entry>,
    selected: usize,
    filter: Entity<InputState>,
    filter_language: gentle_core::i18n::Language,
    folder_draft: Option<FolderDraft>,
    /// Why `dir` couldn't be listed.
    error: Option<String>,
    scroll: UniformListScrollHandle,
    /// The folder being read off the UI thread; a newer navigation replaces
    /// it, which drops the older read.
    listing: Task<()>,
    _subscription: Subscription,
}

impl ExplorerView {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(t("Filter…")));
        filter.update(cx, |state, cx| state.focus(window, cx));
        let subscription = cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.refilter(None, cx);
            }
        });
        let mut this = Self {
            dir: PathBuf::new(),
            entries: Vec::new(),
            repos: HashSet::new(),
            shown: Vec::new(),
            selected: 0,
            filter,
            filter_language: language(),
            folder_draft: None,
            error: None,
            scroll: UniformListScrollHandle::new(),
            listing: Task::ready(()),
            _subscription: subscription,
        };
        this.load(dir, None, window, cx);
        this
    }

    /// Show `dir` once it is read, selecting the entry named `select` when it
    /// is there. The folder shown stays until then.
    fn load(
        &mut self,
        dir: PathBuf,
        select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.listing = cx.spawn_in(window, async move |this, cx| {
            let listed = dir.clone();
            let read = cx
                .background_executor()
                .spawn(async move { read_dir(&listed) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.show(dir, read, select, window, cx)
            });
        });
    }

    fn show(
        &mut self,
        dir: PathBuf,
        read: std::io::Result<(Vec<Entry>, HashSet<String>)>,
        select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (entries, repos, error) = match read {
            Ok((entries, repos)) => (entries, repos, None),
            Err(error) => (Vec::new(), HashSet::new(), Some(error.to_string())),
        };
        self.dir = dir;
        self.entries = entries;
        self.repos = repos;
        self.error = error;
        self.filter
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.refilter(select, cx);
    }

    fn refilter(&mut self, select: Option<String>, cx: &mut Context<Self>) {
        let filter = self.filter.read(cx).value();
        self.shown = visible(&self.entries, &filter);
        self.selected = select
            .and_then(|name| self.shown.iter().position(|e| e.name == name))
            .unwrap_or(0);
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn selected_entry(&self) -> Option<&Entry> {
        self.shown.get(self.selected)
    }

    /// The folder an "open here" acts on: the selected folder, else the one
    /// shown; none until the first folder is read.
    fn target(&self) -> Option<PathBuf> {
        if self.dir.as_os_str().is_empty() {
            return None;
        }
        Some(match self.selected_entry() {
            Some(entry) if entry.is_dir => self.dir.join(&entry.name),
            _ => self.dir.clone(),
        })
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.shown.is_empty() {
            return;
        }
        let len = self.shown.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn enter(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.shown.get(index).cloned() else {
            return;
        };
        let path = self.dir.join(&entry.name);
        if entry.is_dir {
            self.load(path, None, window, cx);
        } else {
            cx.emit(ExplorerEvent::OpenFile(path));
        }
    }

    fn go_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.dir.parent().map(Path::to_path_buf) else {
            return;
        };
        let from = self
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        self.load(parent, from, window, cx);
    }

    fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(home) = dirs::home_dir() {
            self.load(home, None, window, cx);
        }
    }

    fn open_agent(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.target() {
            cx.emit(ExplorerEvent::OpenAgent(target));
        }
    }

    fn open_terminal(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.target() {
            cx.emit(ExplorerEvent::OpenTerminal(target));
        }
    }

    fn can_create_folder(&self) -> bool {
        self.folder_draft.is_none() && !self.dir.as_os_str().is_empty() && self.error.is_none()
    }

    fn start_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_create_folder() {
            return;
        }
        // If navigation is pending, keep the directory shown in the toolbar.
        self.listing = Task::ready(());
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("Folder name")));
        input.update(cx, |state, cx| state.focus(window, cx));
        self.folder_draft = Some(FolderDraft {
            input,
            language: language(),
            error: None,
            submitting: false,
        });
        cx.notify();
    }

    fn cancel_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_draft.as_ref().is_some_and(|d| !d.submitting) {
            self.end_folder_draft(window, cx);
        }
    }

    fn end_folder_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_draft = None;
        self.filter.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    fn create_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.folder_draft.as_mut().filter(|draft| !draft.submitting) else {
            return;
        };
        let typed = draft.input.read(cx).value();
        let dir = self.dir.clone();
        let path = match ops::new_entry_path(&dir, &typed) {
            Ok(path) => path,
            Err(message) => {
                draft.error = Some(message);
                cx.notify();
                return;
            }
        };
        draft.submitting = true;
        draft.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let created = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move { ops::create(&created, true) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(()) => {
                    this.end_folder_draft(window, cx);
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned());
                    if name.as_ref().is_some_and(|name| name.starts_with('.')) {
                        // Dot folders aren't shown in the unfiltered listing.
                        this.load(path, None, window, cx);
                    } else {
                        let parent = path.parent().map_or(dir, Path::to_path_buf);
                        this.load(parent, name, window, cx);
                    }
                }
                Err(error) => {
                    let reason = if error.kind() == std::io::ErrorKind::AlreadyExists {
                        t("an entry with that name already exists").into()
                    } else {
                        error.to_string()
                    };
                    if let Some(draft) = &mut this.folder_draft {
                        draft.submitting = false;
                        draft.error = Some(gentle_core::i18n::fill(
                            t("Couldn't create “{name}”: {error}"),
                            &[("name", typed.trim()), ("error", &reason)],
                        ));
                        draft.input.update(cx, |state, cx| state.focus(window, cx));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if self.folder_draft.is_some() {
            match keystroke.key.as_str() {
                "escape" => self.cancel_folder(window, cx),
                "enter" if !keystroke.modifiers.modified() => self.create_folder(window, cx),
                "enter" => {}
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        let m = keystroke.modifiers;
        let secondary = if cfg!(target_os = "macos") {
            m.platform
        } else {
            m.control
        };
        let typed = !self.filter.read(cx).value().is_empty();
        match keystroke.key.as_str() {
            "escape" if typed => {
                self.filter
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.refilter(None, cx);
            }
            "escape" => cx.emit(ExplorerEvent::Close),
            "n" if secondary && m.shift && !m.alt => self.start_folder(window, cx),
            "enter" if secondary => self.open_agent(cx),
            "enter" if m.alt => self.open_terminal(cx),
            "enter" => self.enter(self.selected, window, cx),
            "up" => self.move_selection(-1, cx),
            "down" => self.move_selection(1, cx),
            "p" if m.control => self.move_selection(-1, cx),
            "n" if m.control => self.move_selection(1, cx),
            "right" if !typed && self.selected_entry().is_some_and(|e| e.is_dir) => {
                self.enter(self.selected, window, cx)
            }
            "left" | "backspace" if !typed && !m.modified() => self.go_up(window, cx),
            // oil's keys, while nothing is typed (then they filter as usual).
            "-" if !typed && !m.modified() => self.go_up(window, cx),
            _ if !typed && keystroke.key_char.as_deref() == Some("~") => self.go_home(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The path shown as clickable segments: click one to go there.
    fn render_crumbs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut crumbs = Vec::new();
        let mut path = PathBuf::new();
        for component in self.dir.components() {
            path.push(component);
            let label = component.as_os_str().to_string_lossy().into_owned();
            crumbs.push((label, path.clone()));
        }
        let last = crumbs.len().saturating_sub(1);
        h_flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .gap_0p5()
            .text_size(px(13.))
            .children(crumbs.into_iter().enumerate().map(|(i, (label, path))| {
                let current = i == last;
                let editing = self.folder_draft.is_some();
                h_flex()
                    .flex_none()
                    .gap_0p5()
                    .when(i > 0, |d| {
                        d.child(
                            Icon::new(IconName::ChevronRight)
                                .xsmall()
                                .text_color(ui::muted()),
                        )
                    })
                    .child(
                        div()
                            .id(("explorer-crumb", i))
                            .px_1()
                            .rounded_md()
                            .text_color(if current { ui::fg() } else { ui::muted() })
                            .when(!editing, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.load(path.clone(), None, window, cx)
                                    }))
                            })
                            .child(label),
                    )
            }))
    }

    fn render_row(&self, i: usize, entry: &Entry, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = i == self.selected;
        let repo = entry.is_dir && self.repos.contains(&entry.name);
        let icon = match (entry.is_dir, repo) {
            (true, true) => IconName::FolderGit,
            (true, false) => IconName::Folder,
            _ => IconName::File,
        };
        h_flex()
            .id(("explorer-row", i))
            .debug_selector(move || format!("explorer-row-{i}"))
            .w_full()
            .h(px(32.))
            .flex_none()
            .px_3()
            .gap_2()
            .rounded_lg()
            .cursor_pointer()
            .when(selected, |d| d.bg(ui::selected()))
            .when(!selected, |d| d.hover(|s| s.bg(ui::surface_hover())))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if this.folder_draft.is_some() {
                    return;
                }
                this.selected = i;
                if event.click_count() > 1 {
                    this.enter(i, window, cx);
                }
                cx.notify();
            }))
            .child(Icon::new(icon).small().text_color(if entry.is_dir {
                ui::accent()
            } else {
                ui::muted()
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(14.))
                    .text_color(if entry.is_dir { ui::fg() } else { ui::muted() })
                    .child(if entry.is_dir {
                        format!("{}/", entry.name)
                    } else {
                        entry.name.clone()
                    }),
            )
            .when(repo, |d| {
                d.child(div().text_xs().text_color(ui::muted()).child(t("repo")))
            })
    }

    fn render_folder_draft(
        draft: &mut FolderDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        sync_placeholder(&draft.input, "Folder name", &mut draft.language, window, cx);
        v_flex()
            .flex_none()
            .px_4()
            .py_2()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        ui::field()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Icon::new(IconName::FolderPlus)
                                    .small()
                                    .text_color(ui::muted()),
                            )
                            .child(Input::new(&draft.input).appearance(false).small()),
                    )
                    .child(
                        Button::new("explorer-create-folder")
                            .primary()
                            .small()
                            .label(t("Create"))
                            .disabled(draft.submitting)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.create_folder(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("explorer-cancel-folder")
                            .ghost()
                            .small()
                            .label(t("Cancel"))
                            .disabled(draft.submitting)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.cancel_folder(window, cx)),
                            ),
                    ),
            )
            .children(draft.error.iter().map(|message| {
                div()
                    .debug_selector(|| "explorer-new-folder-error".into())
                    .text_sm()
                    .text_color(ui::warning())
                    .child(message.clone())
            }))
    }
}

/// `dir`'s entries (at most [`MAX_ENTRIES`]) and which folders are git repos.
fn read_dir(dir: &Path) -> std::io::Result<(Vec<Entry>, HashSet<String>)> {
    let mut entries = Vec::new();
    let mut repos = HashSet::new();
    for item in std::fs::read_dir(dir)?.flatten().take(MAX_ENTRIES) {
        let name = item.file_name().to_string_lossy().into_owned();
        // Follow symlinks so a linked folder can be entered.
        let is_dir = item.path().is_dir();
        if is_dir && item.path().join(".git").exists() {
            repos.insert(name.clone());
        }
        entries.push(Entry { name, is_dir });
    }
    Ok((entries, repos))
}

fn hint(keys: impl IntoIterator<Item = impl IntoElement>, label: &'static str) -> Div {
    h_flex().gap_1().children(keys).child(
        div()
            .pl_0p5()
            .text_xs()
            .text_color(ui::muted())
            .child(label),
    )
}

impl Render for ExplorerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Only the rows in view are built.
        let list = if self.shown.is_empty() {
            let text = match &self.error {
                Some(error) => t("Can't read this folder: {error}").replace("{error}", error),
                None if self.entries.is_empty() => t("Empty folder").into(),
                None => t("No matches").into(),
            };
            v_flex()
                .id("explorer-list")
                .flex_1()
                .min_h_0()
                .p_2()
                // Nothing to say before the first folder is read.
                .when(!self.dir.as_os_str().is_empty(), |d| {
                    d.child(
                        div()
                            .py_8()
                            .text_center()
                            .text_sm()
                            .text_color(ui::muted())
                            .child(text),
                    )
                })
                .into_any_element()
        } else {
            uniform_list(
                "explorer-list",
                self.shown.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| this.render_row(i, &this.shown[i], cx))
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .min_h_0()
            .p_2()
            .track_scroll(&self.scroll)
            .into_any_element()
        };
        sync_placeholder(
            &self.filter,
            "Filter…",
            &mut self.filter_language,
            window,
            cx,
        );
        let (secondary, alt, new_folder_shortcut) = if cfg!(target_os = "macos") {
            ("⌘", "⌥", "⌘⇧N")
        } else {
            ("Ctrl", "Alt", "Ctrl+Shift+N")
        };
        let editing = self.folder_draft.is_some();
        let field = match &mut self.folder_draft {
            Some(draft) => Self::render_folder_draft(draft, window, cx),
            None => h_flex()
                .h(px(44.))
                .flex_none()
                .px_4()
                .gap_3()
                .child(Icon::new(IconName::Search).text_color(ui::muted()))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(14.))
                        .child(Input::new(&self.filter).appearance(false)),
                ),
        };

        let panel = v_flex()
            .id("explorer")
            .w(px(680.))
            .h(px(560.))
            .max_h_full()
            .rounded_2xl()
            .border_1()
            .border_color(ui::border_strong())
            .bg(ui::screen_bg())
            .shadow_2xl()
            .overflow_hidden()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .h(px(48.))
                    .flex_none()
                    .px_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(ui::border())
                    .child(
                        Button::new("explorer-up")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::ArrowUp))
                            .tooltip(t("Parent folder (-)"))
                            .disabled(editing)
                            .on_click(cx.listener(|this, _, window, cx| this.go_up(window, cx))),
                    )
                    .child(self.render_crumbs(cx))
                    .child(
                        Button::new("explorer-new-folder")
                            .debug_selector(|| "explorer-new-folder".into())
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::FolderPlus))
                            .tooltip(
                                t("New Folder ({shortcut})")
                                    .replace("{shortcut}", new_folder_shortcut),
                            )
                            .disabled(!self.can_create_folder())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.start_folder(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("explorer-open-agent")
                            .primary()
                            .small()
                            .icon(Icon::new(IconName::Bot))
                            .label(t("Open Osdy Code Desktop here"))
                            .disabled(editing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.dir.as_os_str().is_empty() {
                                    cx.emit(ExplorerEvent::OpenAgent(this.dir.clone()))
                                }
                            })),
                    ),
            )
            .child(field.border_b_1().border_color(ui::border()))
            .child(list)
            .when(!editing, |panel| {
                panel.child(
                    h_flex()
                        .h(px(44.))
                        .flex_none()
                        .px_4()
                        .gap_4()
                        .border_t_1()
                        .border_color(ui::border())
                        .child(hint([ui::kbd("↵")], t("enter")))
                        .child(hint([ui::kbd("-")], t("parent")))
                        .child(hint([ui::kbd("~")], t("home")))
                        .child(hint(
                            [ui::key_button("explorer-agent", format!("{secondary} ↵"))
                                .on_click(cx.listener(|this, _, _, cx| this.open_agent(cx)))],
                            "Osdy Code Desktop",
                        ))
                        .child(hint(
                            [ui::key_button("explorer-terminal", format!("{alt} ↵"))
                                .on_click(cx.listener(|this, _, _, cx| this.open_terminal(cx)))],
                            t("terminal"),
                        ))
                        .child(div().flex_1())
                        .child(hint(
                            [ui::key_button("explorer-close", "esc").on_click(
                                cx.listener(|_, _, _, cx| cx.emit(ExplorerEvent::Close)),
                            )],
                            t("close"),
                        )),
                )
            });

        div()
            .id("explorer-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(32.))
            .occlude()
            .capture_key_down(cx.listener(Self::on_key_down))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ExplorerEvent::Close)))
            .child(ui::scrim("explorer-scrim"))
            .child(ui::pop_in(
                "explorer-in",
                div().flex().max_h_full().child(panel),
            ))
    }
}
