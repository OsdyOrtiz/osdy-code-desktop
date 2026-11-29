//! Git history in the dock and full pane: repository commits as a graph,
//! with their authors, refs and changes, and the actions on them (fetch,
//! pull, push, branches, tags, stash, checkout, cherry-pick, revert, reset,
//! rewording HEAD, remotes, Git LFS).
//!
//! `git::history` reads the commits; `gentle_core::git::log` parses them and
//! lays out the graph's lanes; `graph` paints them; `view` renders the pane;
//! `ops` runs the actions and the prompts and confirmations they need.

mod avatars;
mod contributions;
mod graph;
mod ops;
#[cfg(test)]
mod tests;
mod view;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use gentle_core::git::activity::{Activity, activity, count_days, local_day};
use gentle_core::git::log::{VisibleHistory, visible_history, visible_lanes};
use gentle_core::git::ops::{CommitFile, PullMode};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use crate::features::files::Text;
use crate::features::git::{self, Commit, Graph, GraphMode, History, Scope};
use crate::platform::ides;
use crate::shared::i18n::{language, t};

/// Commits read at first, and how many more "Earlier history" adds.
const PAGE: usize = 200;

/// One row of the list.
#[derive(Clone, Copy)]
enum Line {
    /// The work tree has changes on top of HEAD.
    Uncommitted,
    /// A commit's index in the loaded history, and its row in the visible graph.
    Commit(usize, usize),
    /// Older commits not loaded yet, by count.
    Earlier(usize),
}

/// The selected commit's message and changed files, read when it is picked.
struct Detail {
    hash: String,
    /// `None` while reading.
    message: Option<String>,
    files: Option<Rc<Vec<CommitFile>>>,
}

/// The last action's outcome, shown in the footer until the next one.
enum Outcome {
    Done(Text),
    Failed(Text),
}

/// What the activity strip shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// This repository's commits.
    Repository,
    /// The user's GitHub contribution calendar.
    GitHub,
}

enum Host {
    Pane,
    /// A channel for the visible interval. Dropping its sender stops Git walks.
    Dock(Option<(async_channel::Sender<()>, async_channel::Receiver<()>)>),
}

pub struct HistoryView {
    host: Host,
    toplevel: PathBuf,
    scope: Scope,
    settings: Option<PathBuf>,
    preferred_mode: GraphMode,
    expanded_merges: HashSet<String>,
    folded_counts: HashMap<String, usize>,
    limit: usize,
    /// `None` until the first read, `Some(None)` outside a repository.
    history: Option<Option<History>>,
    commits: Rc<Vec<Commit>>,
    graph: Rc<Graph>,
    lines: Rc<Vec<Line>>,
    /// Commit rows in `lines`, counted when they are laid out.
    matched: usize,
    selected: Option<String>,
    detail: Option<Detail>,
    loading: bool,
    /// Wall clock of the last read, Unix ms, for relative times.
    now_ms: i64,
    scroll: UniformListScrollHandle,
    pan: ScrollHandle,
    // Dock lanes use the entire mode's graph rather than a virtualized
    // batch, so panning and vertical scrolling agree on each column.
    dock_lanes: Vec<usize>,
    dock_pan: f32,
    /// Column count from the last painted list batch (not its size probe).
    visible_lanes: Rc<Cell<usize>>,
    /// The pane's width in the last frame: narrow panes drop columns.
    width: Rc<Cell<f32>>,
    focus: FocusHandle,
    /// Narrows the loaded commits by subject, author, hash or ref.
    filter: Entity<InputState>,
    filter_language: gentle_core::i18n::Language,
    query: String,
    pull_mode: PullMode,
    /// The action running, as the footer says it ("Pulling…").
    busy: Option<&'static str>,
    outcome: Option<Outcome>,
    prompt: Option<ops::Prompt>,
    /// Git LFS is installed; its commands show in the ⋯ menu.
    lfs: bool,
    /// Code editors installed, for "Open in …".
    ides: Rc<Vec<ides::Installed>>,
    /// What the activity strip shows.
    activity_source: Source,
    /// This repository's commits per local day; `None` until read.
    repo_days: Option<Rc<Vec<(i64, u32)>>>,
    /// The user's GitHub calendar: `None` until asked for, else what came
    /// back (or why it didn't).
    github: Option<Result<Rc<contributions::Contributions>, Text>>,
    github_loading: bool,
    /// The strip, laid out from the shown source.
    activity: Option<Rc<Activity>>,
    /// The local UTC offset (seconds), for the strip's days.
    offset: i64,
    _load: Task<()>,
    _detail: Task<()>,
    _activity: Task<()>,
    _github: Task<()>,
    _subscriptions: Vec<Subscription>,
}

#[cfg(test)]
struct DockTestSettings {
    path: PathBuf,
    walks_started: Cell<usize>,
    hold_walk: Cell<Option<async_channel::Sender<async_channel::Receiver<()>>>>,
}

#[cfg(test)]
impl Global for DockTestSettings {}

#[cfg(test)]
pub(crate) fn init_for_dock_test(settings: PathBuf, cx: &mut App) {
    cx.set_global(DockTestSettings {
        path: settings,
        walks_started: Cell::new(0),
        hold_walk: Cell::new(None),
    });
    cx.set_global(avatars::Avatars::offline());
}

#[cfg(test)]
pub(crate) fn test_walks_started(cx: &App) -> usize {
    cx.global::<DockTestSettings>().walks_started.get()
}

/// Keep the next History load in flight and expose the same cancellation
/// signal that the Git walk receives, without depending on process timing.
#[cfg(test)]
pub(crate) fn hold_next_dock_walk(
    cx: &App,
) -> async_channel::Receiver<async_channel::Receiver<()>> {
    let (started, signal) = async_channel::bounded(1);
    cx.global::<DockTestSettings>().hold_walk.set(Some(started));
    signal
}

impl Focusable for HistoryView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl HistoryView {
    /// `cwd` is any folder inside the repository.
    pub fn new(cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::open(cwd, Host::Pane, window, cx)
    }

    pub(crate) fn new_docked(cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::open(cwd, Host::Dock(None), window, cx)
    }

    fn open(cwd: PathBuf, host: Host, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Self::settings_path(cx);
        let mut this = Self::with_settings(cwd.clone(), settings, window, cx);
        this.host = host;
        cx.spawn(async move |this, cx| {
            let (lfs, ides) = cx
                .background_executor()
                .spawn(async move {
                    let lfs = git::toplevel(&cwd).is_some_and(|top| git::ops::lfs_available(&top));
                    (lfs, ides::detect())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.lfs = lfs;
                this.ides = Rc::new(ides);
                cx.notify();
            });
        })
        .detach();
        if matches!(this.host, Host::Pane) {
            this.reload(cx);
        }
        this
    }

    pub(crate) fn set_dock_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        let Host::Dock(walk) = &mut self.host else {
            return;
        };
        if visible && walk.is_none() {
            *walk = Some(async_channel::bounded(1));
            // The full pane may have changed this repository's preference
            // in the meantime. Keep the same view, but re-read the setting.
            self.reload_with_preference(self.settings.is_none().then_some(self.preferred_mode), cx);
        } else if !visible && walk.take().is_some() {
            self._load = Task::ready(());
            self._activity = Task::ready(());
            self.loading = false;
        }
    }

    fn settings_path(_cx: &App) -> Option<PathBuf> {
        #[cfg(test)]
        if let Some(settings) = _cx.try_global::<DockTestSettings>() {
            return Some(settings.path.clone());
        }
        crate::shared::themes::store_path()
    }

    fn with_settings(
        cwd: PathBuf,
        settings: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(t("Filter commits")));
        let subscriptions = vec![
            cx.subscribe(&filter, |this, input, event, cx| {
                if let InputEvent::Change = event {
                    this.query = input.read(cx).value().trim().to_lowercase();
                    this.relayout();
                    cx.notify();
                }
            }),
            // A picture arrived: the rows showing its author redraw.
            cx.observe_global::<avatars::Avatars>(|_, cx| cx.notify()),
        ];
        Self {
            host: Host::Pane,
            toplevel: cwd,
            scope: Scope::Head,
            settings,
            preferred_mode: GraphMode::default(),
            expanded_merges: HashSet::new(),
            folded_counts: HashMap::new(),
            limit: PAGE,
            history: None,
            commits: Rc::new(Vec::new()),
            graph: Rc::new(Graph::default()),
            lines: Rc::new(Vec::new()),
            matched: 0,
            selected: None,
            detail: None,
            loading: false,
            now_ms: 0,
            scroll: UniformListScrollHandle::new(),
            pan: ScrollHandle::new(),
            dock_lanes: vec![0],
            dock_pan: 0.,
            visible_lanes: Rc::new(Cell::new(1)),
            width: Rc::default(),
            focus: cx.focus_handle(),
            filter,
            filter_language: language(),
            query: String::new(),
            pull_mode: PullMode::default(),
            busy: None,
            outcome: None,
            prompt: None,
            lfs: false,
            ides: Rc::default(),
            activity_source: Source::Repository,
            repo_days: None,
            github: None,
            github_loading: false,
            activity: None,
            offset: 0,
            _load: Task::ready(()),
            _detail: Task::ready(()),
            _activity: Task::ready(()),
            _github: Task::ready(()),
            _subscriptions: subscriptions,
        }
    }

    /// The tab and pane label: `Git · <repository>`.
    pub fn title(&self) -> SharedString {
        match self.toplevel.file_name() {
            Some(name) => format!("Git · {}", name.to_string_lossy()).into(),
            None => "Git".into(),
        }
    }

    fn read(&self) -> Option<&History> {
        self.history.as_ref().and_then(|h| h.as_ref())
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_with_preference(self.read().map(|_| self.preferred_mode), cx);
    }

    fn reload_with_preference(&mut self, preferred: Option<GraphMode>, cx: &mut Context<Self>) {
        let stop = match &self.host {
            Host::Pane => None,
            Host::Dock(Some((_, stop))) => Some(stop.clone()),
            Host::Dock(None) => return,
        };
        #[cfg(test)]
        let hold_walk = cx.try_global::<DockTestSettings>().and_then(|settings| {
            settings.walks_started.set(settings.walks_started.get() + 1);
            stop.as_ref().and_then(|_| settings.hold_walk.take())
        });
        let cwd = self.toplevel.clone();
        let scope = self.scope.clone();
        let settings = self.settings.clone();
        let limit = self.limit;
        self.loading = true;
        self.read_activity(stop.clone(), cx);
        self._load = cx.spawn(async move |this, cx| {
            #[cfg(test)]
            if let (Some(started), Some(signal)) = (hold_walk, &stop) {
                started
                    .try_send(signal.clone())
                    .expect("observe the held walk");
                std::future::pending::<()>().await;
            }
            let history = cx
                .background_executor()
                .spawn(async move {
                    let toplevel = git::toplevel(&cwd)?;
                    let preferred = preferred.unwrap_or_else(|| {
                        settings.as_deref().map_or(GraphMode::default(), |path| {
                            git::graph_mode_from(path, &toplevel)
                        })
                    });
                    let mode = Self::mode_for_scope(&scope, preferred);
                    git::history_mode(&toplevel, &scope, limit, mode, stop.as_ref())
                        .map(|history| (toplevel, preferred, history))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.apply(history, cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Read the last year's commits for the activity strip (and the GitHub
    /// calendar again, when it is shown: the reload button refreshes it).
    fn read_activity(&mut self, stop: Option<async_channel::Receiver<()>>, cx: &mut Context<Self>) {
        let cwd = self.toplevel.clone();
        self._activity = cx.spawn(async move |this, cx| {
            let (times, offset) = cx
                .background_executor()
                .spawn(async move {
                    let times = git::toplevel(&cwd).map(|top| git::activity(&top, stop.as_ref()));
                    (times, crate::features::usage::local_offset_secs())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.offset = offset;
                this.repo_days = times.map(|times| Rc::new(count_days(&times, offset)));
                this.layout_activity();
                cx.notify();
            });
        });
        if self.activity_source == Source::GitHub && self.github.is_some() {
            self.read_github(cx);
        }
    }

    /// Read the user's GitHub contribution calendar.
    fn read_github(&mut self, cx: &mut Context<Self>) {
        let cwd = self.toplevel.clone();
        let github = self.read().and_then(|h| h.github.clone());
        self.github_loading = true;
        self._github = cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    let top = git::toplevel(&cwd).unwrap_or(cwd);
                    contributions::read(&top, github)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.github_loading = false;
                this.github = Some(read.map(Rc::new));
                this.layout_activity();
                cx.notify();
            });
        });
    }

    /// Lay the strip out from the shown source.
    fn layout_activity(&mut self) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let today = local_day(now, self.offset);
        let days = match self.activity_source {
            Source::Repository => self.repo_days.as_ref().map(|d| d.as_slice()),
            Source::GitHub => match &self.github {
                Some(Ok(calendar)) => Some(calendar.days.as_slice()),
                _ => None,
            },
        };
        self.activity = days.map(|days| Rc::new(activity(days, today)));
    }

    fn set_activity_source(&mut self, source: Source, cx: &mut Context<Self>) {
        if self.activity_source == source {
            return;
        }
        self.activity_source = source;
        if source == Source::GitHub && self.github.is_none() && !self.github_loading {
            self.read_github(cx);
        }
        self.layout_activity();
        cx.notify();
    }

    fn apply(&mut self, read: Option<(PathBuf, GraphMode, History)>, cx: &mut Context<Self>) {
        self.now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let Some((toplevel, preferred_mode, mut history)) = read else {
            self.history = Some(None);
            self.commits = Rc::new(Vec::new());
            self.set_graph(Graph::default());
            self.dock_pan = 0.;
            self.folded_counts.clear();
            self.lines = Rc::new(Vec::new());
            self.detail = None;
            return;
        };
        self.toplevel = toplevel;
        self.preferred_mode = preferred_mode;
        self.scope = history.scope.clone();
        // The list reads the commits from `self.commits`; the rest of the
        // read stays in `self.history`.
        let commits = std::mem::take(&mut history.commits);
        self.history = Some(Some(history));
        self.show_commits(commits, cx);
        match &self.selected {
            Some(hash) if self.commits.iter().any(|c| &c.hash == hash) => {
                // The same commit, re-read: an action may have changed it.
                let hash = hash.clone();
                self.read_detail(hash, cx);
            }
            _ => {
                self.selected = None;
                self.detail = None;
            }
        }
    }

    /// List `commits` with their graph, and look up their authors' pictures.
    fn show_commits(&mut self, commits: Vec<Commit>, cx: &mut Context<Self>) {
        self.commits = Rc::new(commits);
        self.relayout();
        let github = self.read().and_then(|h| h.github.clone());
        let mut emails: Vec<&str> = self.commits.iter().map(|c| c.email.as_str()).collect();
        emails.sort_unstable();
        emails.dedup();
        avatars::request(emails, github, cx);
    }

    /// Rebuild the rows from the loaded commits and the filter.
    fn relayout(&mut self) {
        let Some(history) = self.read() else {
            self.lines = Rc::new(Vec::new());
            return;
        };
        let filtering = self.filtering();
        let dirty = history.dirty;
        let earlier = history.total.saturating_sub(self.commits.len());
        let mode = match self.mode() {
            // Search also finds loaded commits that Smart normally hides.
            GraphMode::Smart if filtering => GraphMode::Full,
            mode => mode,
        };
        let VisibleHistory {
            indices,
            graph,
            counts,
        } = visible_history(&self.commits, mode, &self.expanded_merges);
        self.set_graph(graph);
        self.folded_counts = counts;

        let mut lines = Vec::with_capacity(indices.len() + 2);
        if dirty && !self.commits.is_empty() && !filtering {
            lines.push(Line::Uncommitted);
        }
        lines.extend(
            indices
                .into_iter()
                .enumerate()
                .filter(|(_, i)| !filtering || self.commits[*i].matches(&self.query))
                .map(|(graph_index, i)| Line::Commit(i, graph_index)),
        );
        if earlier > 0 && !filtering {
            lines.push(Line::Earlier(earlier));
        }
        self.matched = lines
            .iter()
            .filter(|l| matches!(l, Line::Commit(..)))
            .count();
        self.lines = Rc::new(lines);
    }

    fn set_graph(&mut self, graph: Graph) {
        if self.docked() {
            // Over the whole graph every passing lane also has a junction
            // or a node; only unused columns are removed.
            self.dock_lanes = visible_lanes(graph.rows.iter());
        }
        self.graph = Rc::new(graph);
    }

    fn docked(&self) -> bool {
        matches!(self.host, Host::Dock(_))
    }

    fn filtering(&self) -> bool {
        !self.query.is_empty()
    }

    fn mode_for_scope(scope: &Scope, preferred: GraphMode) -> GraphMode {
        // All refs has no single tip to fold around. It does not change the
        // remembered preference for single-tip history.
        if *scope == Scope::All {
            GraphMode::Full
        } else {
            preferred
        }
    }

    pub(crate) fn mode(&self) -> GraphMode {
        Self::mode_for_scope(&self.scope, self.preferred_mode)
    }

    fn set_mode(&mut self, mode: GraphMode, cx: &mut Context<Self>) {
        if self.read().is_none() {
            return;
        }
        if self.preferred_mode != mode {
            self.preferred_mode = mode;
            if let Some(settings) = &self.settings
                && let Err(err) = git::save_graph_mode_to(settings, &self.toplevel, mode)
            {
                eprintln!("gentle-shell-gpui: could not save Git graph mode: {err}");
            }
        } else if self.mode() == mode {
            return;
        }

        if mode != GraphMode::Full && self.scope == Scope::All {
            self.scope = Scope::Head;
        }
        // Reload the chosen traversal without resetting the page budget,
        // scroll position or selected hash. apply checks the new commits.
        self.reload(cx);
    }

    fn folded_count(&self, hash: &str) -> Option<usize> {
        self.folded_counts.get(hash).copied()
    }

    fn toggle_merge(&mut self, hash: &str, cx: &mut Context<Self>) {
        if self.folded_count(hash).is_none() {
            return;
        }
        if !self.expanded_merges.remove(hash) {
            self.expanded_merges.insert(hash.to_string());
        }
        self.relayout();
        cx.notify();
    }

    fn show(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.expanded_merges.clear();
        self.scope = scope;
        self.dock_pan = 0.;
        self.limit = PAGE;
        self.selected = None;
        self.detail = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.reload(cx);
    }

    /// Show `PAGE` more commits. Only the commits after the loaded ones are
    /// read, from the commit the last read started at, and added only if they
    /// continue it; else (every ref, a moved tip) everything is read again.
    /// The rest of the last read (total, branches, upstream) stays.
    fn load_earlier(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let stop = match &self.host {
            Host::Pane => None,
            Host::Dock(Some((_, stop))) => Some(stop.clone()),
            Host::Dock(None) => return,
        };
        self.limit += PAGE;
        let Some(tip) = self.commits.first().map(|c| c.hash.clone()) else {
            self.reload(cx);
            return;
        };
        let top = self.toplevel.clone();
        let scope = self.scope.clone();
        let mode = self.mode();
        let skip = self.commits.len();
        let n = self.limit.saturating_sub(skip);
        self.loading = true;
        self._load = cx.spawn(async move |this, cx| {
            let page = cx
                .background_executor()
                .spawn(
                    async move { git::earlier(&top, &scope, &tip, skip, n, mode, stop.as_ref()) },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                let commits = page
                    .and_then(|page| gentle_core::git::log::append_page(&this.commits, skip, page));
                match commits {
                    Some(commits) => this.show_commits(commits, cx),
                    None => this.reload(cx),
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    fn select(&mut self, hash: String, cx: &mut Context<Self>) {
        if self.selected.as_ref() == Some(&hash) {
            self.selected = None;
            self.detail = None;
        } else {
            self.selected = Some(hash.clone());
            self.read_detail(hash, cx);
        }
        cx.notify();
    }

    fn selected_commit(&self) -> Option<&Commit> {
        let hash = self.selected.as_ref()?;
        self.commits.iter().find(|c| &c.hash == hash)
    }

    /// Read `hash`'s full message and changed files for the detail panel.
    fn read_detail(&mut self, hash: String, cx: &mut Context<Self>) {
        let Some(commit) = self.commits.iter().find(|c| c.hash == hash) else {
            return;
        };
        let parent = commit.parents.first().cloned();
        let top = self.toplevel.clone();
        self.detail = Some(Detail {
            hash: hash.clone(),
            message: None,
            files: None,
        });
        self._detail = cx.spawn(async move |this, cx| {
            let job_hash = hash.clone();
            let (message, files) = cx
                .background_executor()
                .spawn(async move {
                    let message = git::ops::message(&top, &job_hash).unwrap_or_default();
                    let files = git::ops::commit_files(&top, &job_hash, parent.as_deref());
                    (message, files)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(detail) = this.detail.as_mut().filter(|d| d.hash == hash) {
                    detail.message = Some(message);
                    detail.files = Some(Rc::new(files));
                    cx.notify();
                }
            });
        });
    }

    /// HEAD's commit selected and scrolled to, showing HEAD's history first
    /// when another branch is shown.
    fn jump_to_head(&mut self, cx: &mut Context<Self>) {
        if matches!(self.scope, Scope::Branch(_)) {
            self.show(Scope::Head, cx);
            return;
        }
        let Some(index) = self.commits.iter().position(|c| c.head) else {
            return;
        };
        let hash = self.commits[index].hash.clone();
        if let Some(row) = self
            .lines
            .iter()
            .position(|l| matches!(l, Line::Commit(i, _) if *i == index))
        {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        if self.selected.as_ref() != Some(&hash) {
            self.select(hash, cx);
        }
    }
}
