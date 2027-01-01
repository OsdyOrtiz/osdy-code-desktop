//! Memory: browse and search Engram, Gentle Shell's persistent memory, over
//! its local HTTP API (`gentle-engram` talks to the same server). Browsing is
//! read-only: the agents own writes through `mem_save` / `mem_update`, and the
//! Database screen's assistant through `notes`, in a project of its own. The
//! header's sync button runs `engram sync` in the workspace folder, exporting
//! the project's new memories to its `.engram/` (as from a terminal there),
//! and offers to stop git ignoring that folder when it does (`sync`).
//!
//! `client` talks HTTP to Engram, `view` renders; the protocol model and
//! decoding live in `gentle_core::engram`. The title-bar button can open
//! directly to the active session's Engram project and memory ([`MemoryTarget`]).

pub(crate) mod client;
pub(crate) mod notes;
pub(crate) mod remote;
mod sync;
mod view;

use std::path::PathBuf;

use gentle_core::engram::{MemoryTarget, Observation, RECENT_PAGE};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

pub enum MemoryEvent {
    Close,
}

pub struct MemoryView {
    cwd: PathBuf,
    project: Option<String>,
    all_projects: bool,
    query: Entity<InputState>,
    query_language: gentle_core::i18n::Language,
    items: Vec<Observation>,
    /// The search the list shows (empty: the newest), and how many of the
    /// newest it asked for.
    listed: String,
    shown: usize,
    /// Engram holds older observations than the list shows.
    more: bool,
    selected: Option<i64>,
    /// The memory the screen was opened on, until the first load shows it.
    focus: Option<i64>,
    /// That memory, when it sits on top of the list from outside the pages
    /// loaded; loading more keeps it there until a page holds it.
    extra: Option<i64>,
    list_scroll: ScrollHandle,
    error: Option<crate::shared::i18n::Message>,
    loading: bool,
    _load: Task<()>,
    /// `engram sync` is running, and what the last run reported.
    syncing: bool,
    sync_result: Option<Result<sync::SyncReport, crate::shared::i18n::Message>>,
    /// **Stop ignoring** is running, and what it reported.
    unignoring: bool,
    unignore_result: Option<Result<String, crate::shared::i18n::Message>>,
    _sync: Task<()>,
    _subscription: Subscription,
}

impl EventEmitter<MemoryEvent> for MemoryView {}

/// Let workspace UI tests open the real overlay without contacting Engram.
#[cfg(test)]
pub(crate) struct SkipMemoryLoad;

#[cfg(test)]
impl Global for SkipMemoryLoad {}

impl MemoryView {
    /// `target`: start on that project's memories, with that memory selected.
    pub fn new(
        cwd: PathBuf,
        target: MemoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::shared::i18n::t("Search memory (Enter)"))
        });
        let subscription = cx.subscribe_in(&query, window, |this, _, event: &InputEvent, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.reload(cx);
            }
        });
        let mut this = Self {
            cwd,
            project: target.project,
            all_projects: false,
            query,
            query_language: crate::shared::i18n::language(),
            items: Vec::new(),
            listed: String::new(),
            shown: RECENT_PAGE,
            more: false,
            selected: target.observation,
            focus: target.observation,
            extra: None,
            list_scroll: ScrollHandle::new(),
            error: None,
            loading: false,
            _load: Task::ready(()),
            syncing: false,
            sync_result: None,
            unignoring: false,
            unignore_result: None,
            _sync: Task::ready(()),
            _subscription: subscription,
        };
        #[cfg(test)]
        if cx.has_global::<SkipMemoryLoad>() {
            return this;
        }
        this.reload(cx);
        this
    }

    #[cfg(test)]
    pub(crate) fn opening_scope_for_test(&self) -> (&std::path::Path, Option<&str>, Option<i64>) {
        (&self.cwd, self.project.as_deref(), self.focus)
    }

    /// The scope and search from the start: the newest page, or the matches.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.listed = self.query.read(cx).value().to_string();
        self.shown = RECENT_PAGE;
        self.load(None, cx);
    }

    /// Runs `engram sync` in the workspace folder, in the background.
    fn sync(&mut self, cx: &mut Context<Self>) {
        if self.syncing {
            return;
        }
        let cwd = self.cwd.clone();
        self.syncing = true;
        self.sync_result = None;
        self.unignore_result = None;
        self._sync = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { sync::sync(&cwd) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.syncing = false;
                this.sync_result = Some(result);
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Appends `!.engram/` to the repo's `.gitignore`, in the background.
    fn unignore(&mut self, cx: &mut Context<Self>) {
        if self.unignoring || self.syncing {
            return;
        }
        let cwd = self.cwd.clone();
        self.unignoring = true;
        self._sync = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { sync::unignore(&cwd) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.unignoring = false;
                this.unignore_result = Some(result.map(|still| match still {
                    None => {
                        if let Some(Ok(report)) = this.sync_result.as_mut() {
                            report.ignored = None;
                        }
                        crate::shared::i18n::t(
                            "Added !.engram/ to .gitignore: commit .engram/ to share these memories.",
                        )
                        .to_string()
                    }
                    Some(rule) => crate::shared::i18n::t(
                        "Added !.engram/ to .gitignore, but {rule} still ignores it: change that rule by hand.",
                    )
                    .replace("{rule}", &rule.describe()),
                }));
                cx.notify();
            });
        });
        cx.notify();
    }

    /// The next page of older observations for the same listing.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading || !self.more {
            return;
        }
        self.shown += RECENT_PAGE;
        let kept = self
            .extra
            .and_then(|id| self.items.iter().find(|o| o.id == id).cloned());
        self.load(kept, cx);
    }

    /// `kept`: the memory on top from outside the pages, kept as is.
    fn load(&mut self, kept: Option<Observation>, cx: &mut Context<Self>) {
        let cwd = self.cwd.clone();
        let known = self.project.clone();
        let all = self.all_projects;
        let query = self.listed.clone();
        let shown = self.shown;
        let focus = self.focus.take();
        self.loading = true;
        self._load = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let project = known.or_else(|| client::current_project(&cwd));
                    let page = match (all, project.as_deref()) {
                        (true, _) => client::load(None, &query, shown),
                        (false, Some(project)) => client::load(Some(project), &query, shown),
                        // Engram has no project for this folder, so it has
                        // no memories of its own: "This project" stays empty
                        // rather than falling back to every project's.
                        (false, None) => Ok((Vec::new(), false)),
                    };
                    // The memory the screen opened on shows even when the
                    // pages loaded don't hold it.
                    let page = page.map(|(mut items, more)| {
                        let missing = |id: i64| !items.iter().any(|o| o.id == id);
                        let extra = match kept {
                            Some(observation) => missing(observation.id).then_some(observation),
                            None => focus
                                .filter(|id| missing(*id))
                                .and_then(client::observation),
                        };
                        let extra_id = extra.as_ref().map(|o| o.id);
                        if let Some(observation) = extra {
                            items.insert(0, observation);
                        }
                        (items, more, extra_id)
                    });
                    (project, page)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.project = result.0;
                match result.1 {
                    Ok((items, more, extra)) => {
                        this.error = None;
                        this.more = more;
                        this.extra = extra;
                        if !this
                            .selected
                            .is_some_and(|id| items.iter().any(|o| o.id == id))
                        {
                            this.selected = items.first().map(|o| o.id);
                        }
                        this.items = items;
                        if let Some(index) = focus
                            .filter(|id| this.selected == Some(*id))
                            .and_then(|id| this.items.iter().position(|o| o.id == id))
                        {
                            this.list_scroll.scroll_to_item(index);
                        }
                    }
                    Err(error) => {
                        this.error = Some(error);
                        this.more = false;
                        this.extra = None;
                        this.items.clear();
                    }
                }
                cx.notify();
            });
        });
        cx.notify();
    }
}
