//! The window, after Tern: named workspaces (one shown at a time), each with
//! its own tabs; every tab tiles panes (agents, terminals, files) in a split
//! tree with draggable dividers. Vertical tabs live on the left, Files / Changes /
//! Branches on the right, and the layout is saved to disk as it changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, TitleBar, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::canvas::{CanvasEvent, CanvasView};
use crate::features::codex_accounts::{AccountsView, PickerEvent};
use crate::features::docs::{DocsEvent, DocsView};
use crate::features::explorer::{ExplorerEvent, ExplorerView};
use crate::features::memory::{MemoryEvent, MemoryView};
use crate::features::notices::{self, Notices};
use crate::features::office::{OfficeSession, OfficeView, Target};
use crate::features::onboarding::{OnboardingEvent, OnboardingView, Probe};
use crate::features::palette::{
    Activity, Category, PaletteAction, PaletteEvent, PaletteInput, PaletteView, WorkspaceRow,
};
use crate::features::profiles::{ProfilesEvent, ProfilesView, forward_to_session};
use crate::features::providers::{ProvidersEvent, ProvidersView};
use crate::features::review::{ReviewEvent, ReviewView};
use crate::features::session::{AgentsTab, SessionEvent, SessionView};
use crate::features::sessions::discovery::same_file;
use crate::features::sessions::{SessionsEvent, SessionsView};
use crate::features::settings::{SettingsEvent, SettingsPage, SettingsView};
use crate::features::terminal::TerminalView;
use crate::features::usage::{UsageEvent, UsageView};
use crate::features::welcome::{WelcomeEvent, WelcomeView};
use crate::features::whats_new::{self, WhatsNewView};
use crate::features::workspaces::{
    self, Badge, SavedPane, SavedState, SavedTab, SavedWorkspace, TabLayout, WorkspaceGroup,
};
use crate::features::worktrees::WorktreeView;
use crate::shared::i18n::t;
use crate::shared::pane::{
    AskAgent, CloseViewer, OpenCommitDiff, OpenTerminalAt, PaneFactories, PaneId, PaneItem,
    PaneKind, PaneTree, ShowInPane, SplitAxis,
};
use crate::shared::ui;
use gentle_core::background::{Background, Light};
use gentle_core::commands::Screen;
use gentle_core::remote::{
    inventory::tab_id, protocol as remote_protocol, push::Target as PushTarget,
};

mod actions;
mod badge;
mod closed;
mod commands;
mod database;
mod database_window;
pub(crate) mod last_tab;
mod layout;
mod menu;
pub(crate) mod new_agent;
mod office_close;
#[cfg(test)]
mod office_tests;
mod overlays;
mod panes;
mod persistence;
mod quit;
mod render;
mod sidebar_motion;
mod sidebars;
mod spaces;
mod stages;
mod tab_panel;
mod tabs;
mod view;
mod workspace_agents;
mod worktrees;

use menu::{OpenMenu, WorkspaceRename};
pub(crate) use office_close::{OfficeClose, OfficeCopy, SessionChanged};

use crate::features::browser::{BrowserTabChanged, BrowserView};
use crate::features::devices::{DevicePanel, DevicePanelEvent};
use crate::features::music::{Music, MusicChanged};
use layout::*;
use stages::Stage;

/// The compact/expand control shared by the left and right sidebar headers and rails.
pub(super) fn sidebar_compact_button(
    id: &'static str,
    icon: IconName,
    tip: &'static str,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .size(rems(34. / 16.))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .text_color(ui::muted())
        .hover(|d| d.bg(ui::surface_hover()))
        .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
        .child(Icon::new(icon))
}

actions!(
    gentle,
    [
        NewTab,
        NewTerminalTab,
        NewCanvasTab,
        NewBrowserTab,
        NewBrowserCard,
        CloseTab,
        NextTab,
        PrevTab,
        SplitRight,
        TilePane,
        SplitDown,
        NewAgentPane,
        NewTerminalPane,
        ClosePane,
        ReopenClosed,
        FocusNextPane,
        FocusPrevPane,
        ToggleSidebar,
        OpenProviders,
        OpenSessions,
        OpenPalette,
        OpenWorkspaces,
        OpenSettings,
        OpenOsdyPal,
        OpenWhatsNew,
        OpenExplorer,
        /// The Database screen, or back to the workspaces.
        OpenDatabase,
        CloseOverlay,
        Quit
    ]
);

/// What the window tells whoever embeds things in it (the sidebar's owner).
pub enum WorkspaceEvent {
    /// A different workspace is shown, even if it has the same root.
    WorkspaceSwitched,
    /// The shown workspace was explicitly pointed at another folder.
    RootChanged,
    /// The focused pane may have changed, including when a tab opens or closes.
    ActivePaneChanged,
    /// Whether the right-side Files panel is shown.
    FilesVisibilityChanged(bool),
}

/// A window-level screen drawn over the active tab.
enum Overlay {
    ManualEditor(Entity<crate::features::browser::manual_editor::ManualEditor>),
    Providers(Entity<ProvidersView>),
    Sessions(Entity<SessionsView>),
    Palette(Entity<PaletteView>),
    Explorer(Entity<ExplorerView>),
    Usage(Entity<UsageView>),
    WhatsNew(Entity<WhatsNewView>),
    WorkspaceAgents(Entity<workspace_agents::WorkspaceAgentsView>),
    Memory(Entity<MemoryView>),
    Docs(Entity<DocsView>),
    Settings(Entity<SettingsView>),
    Profiles(Entity<ProfilesView>),
    CodexAccounts(Entity<AccountsView>),
    Review(Entity<ReviewView>),
    Worktree(Entity<WorktreeView>),
    Onboarding(Entity<OnboardingView>),
    Welcome(Entity<WelcomeView>),
}

/// Saved panes, by their place (`Workspace::saved_agents`), whose office went
/// to an agent that started first on the same conversation, each with the one
/// that agent would have had: the two can part ways later. Kept for the app's
/// run, as the ids are.
#[derive(Default)]
struct SwappedOffices(HashMap<String, String>);

impl gpui_kit::Global for SwappedOffices {}

impl SwappedOffices {
    /// The office id of the saved pane at `place`.
    fn at(place: &str, cx: &App) -> String {
        cx.try_global::<Self>()
            .and_then(|swapped| swapped.0.get(place))
            .map_or_else(|| place.to_owned(), String::clone)
    }
}

/// The conversations that have an office, to tell which saved panes would open
/// another agent. Compares as [`same_file`] does, but looks each path up on
/// disk once at most, and none when no saved pane needs it.
struct OpenFiles {
    paths: HashSet<PathBuf>,
    /// Of `paths`, the ones not looked up yet.
    pending: Vec<PathBuf>,
    resolved: HashSet<PathBuf>,
    missing: HashSet<PathBuf>,
}

impl OpenFiles {
    fn new(live: impl Iterator<Item = PathBuf>) -> Self {
        let paths: HashSet<_> = live.collect();
        Self {
            pending: paths.iter().cloned().collect(),
            paths,
            resolved: HashSet::new(),
            missing: HashSet::new(),
        }
    }

    /// Whether a pane saved with `file` would open an agent of its own; its
    /// conversation then counts as open. One whose file is gone starts a new
    /// conversation, so it never shares its agent.
    fn opens_another(&mut self, file: &Path, resolve: impl Fn(&Path) -> Option<PathBuf>) -> bool {
        if self.paths.contains(file) {
            return false;
        }
        if self.missing.contains(file) {
            return true;
        }
        let pending = self.pending.drain(..);
        self.resolved
            .extend(pending.filter_map(|path| resolve(&path)));
        let Some(resolved) = resolve(file) else {
            self.missing.insert(file.to_path_buf());
            return true;
        };
        self.paths.insert(file.to_path_buf());
        self.resolved.insert(resolved)
    }
}

struct Pane {
    item: PaneItem,
    /// Set for agent panes.
    session: Option<Entity<SessionView>>,
    /// Folder of a terminal; parent folder of a file.
    cwd: PathBuf,
    /// The file a file pane shows.
    path: Option<PathBuf>,
    /// Last conversation file seen, to save when it changes.
    session_file: Option<PathBuf>,
    /// Which conversation its agent shows (`SessionView::conversation`), so
    /// a notice from an earlier one doesn't open this one.
    conversation: u64,
    /// Conversation with a finished turn that has not been viewed yet.
    unseen_completion: Option<u64>,
    /// What the tab bar shows for this pane, kept here so drawing the chrome
    /// never reads the views of tabs that aren't shown (reading an entity
    /// while drawing makes its every notify redraw the window). Agents
    /// refresh it on `SessionEvent::ChromeChanged`, everything on the title poll.
    title: SharedString,
    running: bool,
    /// An agent waits on a dialog only you can answer.
    needs_you: bool,
    /// Subagents and jobs an agent keeps running after its turn.
    background: Background,
    _subscriptions: Vec<Subscription>,
}

impl Pane {
    /// Re-read the title and activity; whether any changed.
    fn sync_chrome(&mut self, cx: &App) -> bool {
        let title = (self.item.title)(cx);
        let (mut running, needs_you, background) =
            self.session
                .as_ref()
                .map_or((false, false, Background::default()), |s| {
                    let s = s.read(cx);
                    (s.is_running(), s.needs_you(), s.background())
                });
        // A canvas's or browser's agent floats in it instead of being the pane's.
        running |= self
            .floating_agent(cx)
            .is_some_and(|s| s.read(cx).is_running());
        let changed = title != self.title
            || running != self.running
            || needs_you != self.needs_you
            || background != self.background;
        self.title = title;
        self.running = running;
        self.needs_you = needs_you;
        self.background = background;
        changed
    }

    /// The agent floating in a canvas or browser pane, once opened.
    fn floating_agent(&self, cx: &App) -> Option<Entity<SessionView>> {
        let view = &self.item.view;
        (view.clone().downcast::<CanvasView>().ok())
            .and_then(|canvas| canvas.read(cx).agent_session())
            .or_else(|| {
                (view.clone().downcast::<BrowserView>().ok())
                    .and_then(|browser| browser.read(cx).agent_session())
            })
    }
}

/// A tab is either restored but not yet built (it holds its saved layout
/// until first shown), or has live panes.
pub(super) enum TabState {
    Unbuilt(SavedTab),
    Built {
        tree: PaneTree<PaneId>,
        focused: PaneId,
    },
}

impl TabState {
    pub(super) fn is_built(&self) -> bool {
        matches!(self, TabState::Built { .. })
    }

    /// Live panes; none while unbuilt.
    pub(super) fn leaves(&self) -> Vec<PaneId> {
        self.built_tree().map(PaneTree::leaves).unwrap_or_default()
    }

    /// Number of panes the tab tiles, built or not.
    pub(super) fn len(&self) -> usize {
        match self {
            TabState::Built { tree, .. } => tree.len(),
            TabState::Unbuilt(saved) => saved.layout.len(),
        }
    }

    pub(super) fn contains(&self, pane: &PaneId) -> bool {
        self.built_tree().is_some_and(|t| t.contains(pane))
    }

    pub(super) fn focused(&self) -> Option<PaneId> {
        match self {
            TabState::Built { focused, .. } => Some(*focused),
            TabState::Unbuilt(_) => None,
        }
    }

    /// The focused pane of an unbuilt tab, as saved.
    pub(super) fn saved_focused(&self) -> Option<&SavedPane> {
        let TabState::Unbuilt(saved) = self else {
            return None;
        };
        let last = saved.layout.len().saturating_sub(1);
        saved.layout.leaf(saved.focused.min(last))
    }

    pub(super) fn built_tree(&self) -> Option<&PaneTree<PaneId>> {
        match self {
            TabState::Built { tree, .. } => Some(tree),
            TabState::Unbuilt(_) => None,
        }
    }

    pub(super) fn built_tree_mut(&mut self) -> Option<&mut PaneTree<PaneId>> {
        match self {
            TabState::Built { tree, .. } => Some(tree),
            TabState::Unbuilt(_) => None,
        }
    }

    pub(super) fn unbuilt(&self) -> Option<&SavedTab> {
        match self {
            TabState::Unbuilt(saved) => Some(saved),
            TabState::Built { .. } => None,
        }
    }

    pub(super) fn set_built(&mut self, tree: PaneTree<PaneId>, focused: PaneId) {
        *self = TabState::Built { tree, focused };
    }

    pub(super) fn set_focused(&mut self, pane: PaneId) {
        if let TabState::Built { focused, .. } = self {
            *focused = pane;
        }
    }
}

struct Tab {
    id: usize,
    pinned: bool,
    state: TabState,
}

impl Tab {
    fn is_built(&self) -> bool {
        self.state.is_built()
    }

    fn leaves(&self) -> Vec<PaneId> {
        self.state.leaves()
    }

    fn focused(&self) -> Option<PaneId> {
        self.state.focused()
    }

    fn built_tree(&self) -> Option<&PaneTree<PaneId>> {
        self.state.built_tree()
    }

    fn built_tree_mut(&mut self) -> Option<&mut PaneTree<PaneId>> {
        self.state.built_tree_mut()
    }
}

/// One named workspace.
struct Space {
    /// Runtime-only identity: assigned once, not derived from a mutable
    /// name, root or position. The bridge uses it without a separate map.
    remote_id: u64,
    name: String,
    root: PathBuf,
    last_active: u64,
    tabs: Vec<Tab>,
    active: usize,
    /// The id of the tab shown before the active one: closing the active tab
    /// goes back to it. Not saved; it only lives while the app runs.
    previous: Option<usize>,
    /// The badge's chosen icon and color.
    badge: Badge,
    /// Whether this workspace's sessions are visible in the sidebar.
    sidebar_expanded: bool,
    /// Membership in a desktop sidebar group.
    group: Option<u64>,
}

impl Space {
    fn new(name: String, root: PathBuf) -> Self {
        static NEXT_REMOTE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            remote_id: NEXT_REMOTE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            name,
            root,
            last_active: workspaces::now(),
            tabs: Vec::new(),
            active: 0,
            previous: None,
            badge: Badge::default(),
            sidebar_expanded: true,
            group: None,
        }
    }
}

/// Dragged by a divider: which split it resizes.
#[derive(Clone)]
struct DividerDrag {
    tab: usize,
    path: Vec<bool>,
}

/// Which sidebar a drag handle is resizing.
#[derive(Clone, Copy)]
enum Side {
    Tabs,
    Files,
}

/// Dragged by a sidebar's inner edge.
#[derive(Clone)]
struct SidebarDrag {
    side: Side,
    owner: gpui::EntityId,
    revision: std::rc::Rc<std::cell::Cell<u64>>,
    gesture: std::cell::RefCell<gentle_core::workspaces::SidebarGesture>,
    /// The last width this gesture saved, which the row may not have
    /// painted yet.
    written: std::cell::Cell<Option<f32>>,
}

impl SidebarDrag {
    fn new(side: Side, owner: gpui::EntityId, revision: u64) -> Self {
        Self {
            side,
            owner,
            revision: std::rc::Rc::new(std::cell::Cell::new(revision)),
            gesture: Default::default(),
            written: Default::default(),
        }
    }
}

/// Dragged by a pane's grip pill: dropped near another pane's edge it moves
/// to that side, in the middle the two swap.
#[derive(Clone)]
struct PaneDrag {
    pane: PaneId,
    title: SharedString,
}

/// Dragged by a tab: dropped on another tab it takes that tab's place.
#[derive(Clone)]
struct TabDrag {
    tab: usize,
    title: SharedString,
}

/// Dragged by a workspace row in the vertical sidebar: dropped on another
/// workspace row's edge it reorders the workspaces, on its center it groups
/// them; dropped on a group header or the outside zone it changes group.
#[derive(Clone)]
struct WorkspaceDrag {
    index: usize,
    name: SharedString,
}

/// Dragged by a workspace group's header in the vertical sidebar: dropped
/// on another group's header it takes that group's place.
#[derive(Clone)]
struct GroupDrag {
    index: usize,
    name: SharedString,
}

/// A multi-selection of tabs in the shown workspace. Ids are stable while
/// indices move, so the selection survives pin/reorder/close of non-selected
/// tabs and is cleared when one of its tabs disappears.
#[derive(Clone)]
struct TabSelection {
    space: usize,
    anchor: usize,
    selected: std::collections::HashSet<usize>,
}

/// The inline name field of an agent tab being renamed (double-click).
struct TabRename {
    pane: PaneId,
    input: Entity<InputState>,
    _subscription: Subscription,
}

struct DragChip(SharedString);

impl Render for DragChip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_1p5()
            .px_2()
            .py_1()
            .rounded_lg()
            .bg(ui::raised())
            .border_1()
            .border_color(ui::petal().opacity(0.5))
            .shadow_lg()
            .text_xs()
            .text_color(ui::fg())
            .child(
                Icon::new(IconName::GripHorizontal)
                    .xsmall()
                    .text_color(ui::petal()),
            )
            .child(self.0.clone())
    }
}

struct Invisible;

impl Render for Invisible {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct Workspace {
    /// Saved spaces remain available while no workspace is selected.
    choosing_workspace: bool,
    spaces: Vec<Space>,
    groups: Vec<WorkspaceGroup>,
    current: usize,
    panes: HashMap<PaneId, Pane>,
    /// Per-cwd path and tab label; `None` while the background lookup runs.
    agent_worktrees: HashMap<PathBuf, Option<(PathBuf, Option<String>)>>,
    next_id: usize,
    overlay: Option<(Overlay, Subscription)>,
    /// The Database screen and whether it is in the workspace's place.
    database: database::Database,
    /// Agent panes last told their web views may show (see
    /// `sync_web_views`).
    web_shown: std::collections::HashSet<PaneId>,
    sidebar: Option<AnyView>,
    sidebar_visible: bool,
    tabs_sidebar_motion: sidebar_motion::SidebarMotion,
    files_sidebar_motion: sidebar_motion::SidebarMotion,
    tab_layout: TabLayout,
    sidebar_compact: bool,
    /// The right Files sidebar shows as its icon rail.
    files_sidebar_compact: bool,
    /// Width of the vertical tabs sidebar (px at 100 % interface size).
    tabs_sidebar_width: f32,
    /// Width of the right Files sidebar (px at 100 % interface size).
    files_sidebar_width: f32,
    /// The badge being edited, and where the picker opened.
    badge_picker: Option<(badge::BadgeTarget, Point<Pixels>)>,
    /// A right-click context menu owned by the workspace so its open state
    /// can suppress tooltips and hide native web views under it.
    open_menu: Option<OpenMenu>,
    /// Inline rename of a workspace or group, drawn where it started.
    workspace_rename: Option<WorkspaceRename>,
    /// The workspace row being dragged and its drag chip, so the sidebar can
    /// show its drop zones. GPUI releases the chip when that drag ends,
    /// wherever it is released, so a dead chip means no workspace drags.
    dragged_workspace: Option<(usize, WeakEntity<DragChip>)>,
    tab_selection: Option<TabSelection>,
    tab_search: Entity<InputState>,
    tab_search_language: gentle_core::i18n::Language,
    save_task: Option<Task<()>>,
    /// Re-reads every pane's title and busy state once a second (non-agent
    /// views can't be observed through `AnyView`), redrawing only on change.
    _title_poll: Task<()>,
    _lifecycle: Vec<Subscription>,
    /// The bell's notification center, shared by every tab.
    notices: Entity<Notices>,
    /// The app update last announced in the bell, so a recheck of the same
    /// version does not announce it again.
    announced_update: Option<String>,
    /// Startup's own screens (onboarding, What's new) had their turn, so the
    /// startup update offer may show.
    startup_settled: bool,
    renaming: Option<TabRename>,
    /// The max-effort surge playing over the window (its run number and when
    /// it started), and the timer that clears it.
    surge: Option<(u64, std::time::Instant, crate::shared::surge::Level)>,
    surge_runs: u64,
    _surge_end: Option<Task<()>>,
    /// The animated pet in the window's corner (`features::pets`).
    pet: Entity<crate::features::pets::PetOverlay>,
    /// Web and device stages, in creation order: shown ones float and tile,
    /// the rest wait in the title bar's instance tray.
    stages: Vec<Stage>,
    next_stage: u64,
    /// Pages agents opened in the browser outside the app, so one a tool
    /// keeps printing opens there once.
    opened_outside: std::collections::HashSet<String>,
    /// The design canvas's opens in the browser outside the app: every new
    /// open opens a tab, one open only once.
    canvas_outside: gentle_core::web_browsers::OutsideCanvas,
    /// The docked browser column's divider is being dragged: where the
    /// pointer went down (x), the column's width then, and the room it
    /// shares with the conversation.
    browser_dock_drag: Option<(f32, f32, f32)>,
    /// The welcome screen, kept while its "Sign in" shows Providers so closing
    /// Providers returns to it.
    resume_welcome: Option<Entity<WelcomeView>>,
    /// While a pane is dragged: the pane under the pointer and where it would
    /// land there.
    drop_hint: Option<(PaneId, DropZone)>,
    /// Panes and tabs closed, most recent last, to reopen.
    closed: Vec<closed::Closed>,
    /// gentle-stream, behind the title bar's ♪ button.
    music: Entity<Music>,
    /// Simulators and emulators, docked at the right or floating.
    devices: Entity<DevicePanel>,
    /// The window's keyboard focus when no pane owns it: an empty workspace
    /// shows only chrome (a button and a message), so nothing registers a
    /// focusable element and ⌘T / ⌘⇧T / ⌘O fall back to the root node, which
    /// has no actions. Focusing this handle on the root puts the window-level
    /// key bindings back in reach until a pane or an overlay takes over.
    focus: gpui_kit::FocusHandle,
}

#[cfg(test)]
pub(crate) fn with_remote_test_workspace(
    cx: &mut gpui::TestAppContext,
    root: PathBuf,
    tabs: Vec<SavedTab>,
    body: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) {
    let open = Space::new("Open".into(), root.clone());
    let mut saved = Space::new("Saved".into(), root);
    saved.tabs = tabs
        .into_iter()
        .enumerate()
        .map(|(index, tab)| Tab {
            id: index + 1,
            pinned: tab.pinned,
            state: TabState::Unbuilt(tab),
        })
        .collect();
    tab_panel::tests::with_workspace(cx, vec![open, saved], 0, move |workspace, window, cx| {
        let entity = cx.entity();
        window.replace_root(cx, |window, cx| {
            gpui_kit::base::Root::new(entity, window, cx)
        });
        body(workspace, window, cx);
    });
}

#[cfg(test)]
pub(crate) fn remote_test_selection(workspace: &Workspace) -> (usize, Option<usize>) {
    (workspace.current, workspace.tab().map(|tab| tab.id))
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

impl Workspace {
    /// Restores the saved workspaces. `folder` (the command-line argument)
    /// selects the workspace rooted there, creating it when new; `prompt`
    /// opens in a new agent tab.
    pub fn new(
        folder: Option<PathBuf>,
        prompt: Option<String>,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::shared::agent_chat::init(cx);
        let saved = workspaces::load();
        let show_database = (saved.database.as_ref()).is_some_and(|saved| saved.shown);
        let mut restored = Vec::new();
        let spaces: Vec<Space> = saved
            .workspaces
            .into_iter()
            .map(|w| {
                restored.push((w.tabs, w.active_tab));
                let mut space = Space::new(w.name, w.root);
                space.last_active = w.last_active;
                space.badge = w.badge;
                space.sidebar_expanded = w.sidebar_expanded;
                space.group = w.group;
                space
            })
            .collect();
        let tab_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::shared::i18n::t("Search tabs"))
        });
        let music = cx.new(|cx| Music::new(window, cx));
        let devices = cx.new(DevicePanel::new);
        let mut lifecycle = vec![
            cx.on_app_quit(|this, cx| {
                this.music.read(cx).shutdown();
                this.save_now(cx);
                // The app exits before any tab is released: ask every backend
                // to stop now. A moment's wait lets the launchers pass SIGTERM
                // on to Pi before the exit closes its stdin (GPUI caps it).
                let mut signalled = false;
                for session in this.sessions() {
                    signalled |= session.read(cx).shutdown_backend();
                }
                if let Some(screen) = &this.database.screen {
                    signalled |= screen.read(cx).agent().read(cx).shutdown(cx);
                }
                let settle =
                    signalled.then(|| cx.background_executor().timer(Duration::from_millis(100)));
                async move {
                    if let Some(settle) = settle {
                        settle.await;
                    }
                }
            }),
            cx.on_release(|this, cx| this.save_now(cx)),
            // The title-bar update pill follows this app's own update state.
            // It is also announced once per version in the bell.
            // An update the startup check finds is also offered in a dialog.
            cx.observe_global_in::<crate::features::app_update::AppUpdate>(
                window,
                |this, window, cx| {
                    this.announce_update(cx);
                    this.maybe_offer_update(window, cx);
                    cx.notify();
                },
            ),
            // The water reminder paints over the window while it shows.
            cx.observe_global::<crate::features::hydration::Hydration>(|_, cx| cx.notify()),
            cx.observe_global::<crate::features::active_break::ActiveBreak>(|_, cx| cx.notify()),
            // Returning to the active pane can happen without a focus change.
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            // Keep a multi-stage grid filling the window as it resizes. A
            // lone card keeps whatever size the user gave it.
            cx.observe_window_bounds(window, |this, window, cx| {
                if this.floating_stages(cx) >= 2 {
                    this.tile_stages(window, cx);
                }
            }),
            // The ♪ button's look follows the player; the player's own panel
            // redraws itself (its spectrum) without redrawing the window.
            cx.subscribe(&music, |_, _, _: &MusicChanged, cx| cx.notify()),
            cx.subscribe_in(
                &devices,
                window,
                |this, _, event: &DevicePanelEvent, window, cx| match event {
                    DevicePanelEvent::Layout => cx.notify(),
                    DevicePanelEvent::OpenSettings => this.open_settings(window, cx),
                },
            ),
        ];
        lifecycle.push(
            cx.subscribe_in(&tab_search, window, |_, _, _: &InputEvent, _, cx| {
                cx.notify()
            }),
        );
        let mut this = Self {
            choosing_workspace: false,
            current: saved.current.min(spaces.len().saturating_sub(1)),
            spaces,
            groups: saved.groups,
            panes: HashMap::new(),
            agent_worktrees: HashMap::new(),
            next_id: 0,
            overlay: None,
            database: database::Database::saved(saved.database),
            web_shown: Default::default(),
            sidebar: None,
            sidebar_visible: saved.sidebar,
            tabs_sidebar_motion: Default::default(),
            files_sidebar_motion: Default::default(),
            tab_layout: saved.tab_layout,
            sidebar_compact: saved.sidebar_compact,
            files_sidebar_compact: saved.files_sidebar_compact,
            tabs_sidebar_width: gentle_core::workspaces::saved_sidebar_width(
                saved.tabs_sidebar_width,
            ),
            files_sidebar_width: gentle_core::workspaces::saved_sidebar_width(
                saved.files_sidebar_width,
            ),
            badge_picker: None,
            open_menu: None,
            workspace_rename: None,
            dragged_workspace: None,
            tab_selection: None,
            tab_search,
            tab_search_language: crate::shared::i18n::language(),
            save_task: None,
            notices: cx.new(|_| Notices::default()),
            announced_update: None,
            startup_settled: false,
            renaming: None,
            surge: None,
            surge_runs: 0,
            pet: cx.new(crate::features::pets::PetOverlay::new),
            stages: Vec::new(),
            next_stage: 1,
            opened_outside: Default::default(),
            canvas_outside: Default::default(),
            browser_dock_drag: None,
            resume_welcome: None,
            drop_hint: None,
            closed: Vec::new(),
            music,
            devices,
            focus: cx.focus_handle(),
            _surge_end: None,
            _title_poll: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    crate::shared::diagnostics::tick();
                    let Ok(()) = this.update(cx, |this, cx| this.refresh_titles(cx)) else {
                        break;
                    };
                }
            }),
            _lifecycle: lifecycle,
        };
        // Restore every workspace's tab list as cheap unbuilt placeholders now,
        // so the sidebar, counts, search and menus see one model everywhere.
        let launch_folder = crate::cli::implicit_launch_folder();
        for (index, (tabs, active)) in restored.into_iter().enumerate() {
            let tabs: Vec<Tab> = tabs
                .into_iter()
                .map(|saved| {
                    for pane in saved.layout.leaves() {
                        if pane.kind == PaneKind::Agent {
                            this.resolve_agent_worktree(&pane.cwd, cx);
                        }
                    }
                    Tab {
                        id: this.alloc_id(),
                        pinned: saved.pinned,
                        state: TabState::Unbuilt(saved),
                    }
                })
                .collect();
            let space = &mut this.spaces[index];
            space.active = active.min(tabs.len().saturating_sub(1));
            space.tabs = tabs;
        }
        // What the launch asks for is in the workspaces.
        let show_database = show_database && folder.is_none() && prompt.is_none() && url.is_none();
        this.open_startup(folder, launch_folder, prompt, url, window, cx);
        if show_database {
            this.show_database(window, cx);
        }
        // First run: the welcome screen, from the very first frame (it looks
        // at the machine itself while its banner writes in), so the chat
        // never flashes underneath. Later, something required missing: the
        // onboarding screen, once the checks (blocking; PATH probes) return.
        let first_run = crate::features::setup::first_run();
        whats_new::init(!first_run, cx);
        if first_run {
            this.open_welcome(None, window, cx);
        } else {
            cx.spawn_in(window, async move |this, cx| {
                // Not while the first agent's backend boots: on a cold disk the
                // checks (`gentle-shell --version` is another Node start) slow
                // it down. They run once a tab's backend answers or fails, or
                // after `WAIT`; at once when no agent tab is starting.
                // Configuration and onboarding opened earlier look at the
                // machine themselves.
                const WAIT: Duration = Duration::from_secs(10);
                const POLL: Duration = Duration::from_millis(250);
                for _ in 0..WAIT.as_millis() / POLL.as_millis() {
                    let Ok(booting) = this.update(cx, |this, cx| {
                        let sessions = this.sessions();
                        let sessions = sessions.iter().map(|session| session.read(cx));
                        let mut booting = false;
                        for session in sessions {
                            if session.backend_settled() {
                                return false;
                            }
                            booting |= session.backend_booting();
                        }
                        booting
                    }) else {
                        return;
                    };
                    if !booting {
                        break;
                    }
                    cx.background_executor().timer(POLL).await;
                }
                let probe = cx.background_executor().spawn(async { Probe::run() }).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if probe.needs_onboarding() && this.overlay.is_none() {
                        this.open_onboarding(Some(probe), window, cx);
                    }
                    whats_new::health_checked(cx);
                    this.maybe_open_whats_new(window, cx);
                    this.startup_settled = true;
                    this.maybe_offer_update(window, cx);
                });
            })
            .detach();
        }
        this
    }

    fn open_startup(
        &mut self,
        folder: Option<PathBuf>,
        launch_folder: Option<PathBuf>,
        prompt: Option<String>,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = folder.or(launch_folder.filter(|_| self.spaces.is_empty()));
        let (target, created) = match folder {
            Some(folder) => match self.spaces.iter().position(|s| s.root == folder) {
                Some(index) => (index, false),
                None => (self.push_space(None, folder), true),
            },
            None if self
                .spaces
                .get(self.current)
                .is_some_and(|space| space.root.is_dir()) =>
            {
                (self.current, false)
            }
            None => {
                self.choosing_workspace = true;
                self.focus_active(window, cx);
                self.deliver_launch_content(prompt, url, window, cx);
                return;
            }
        };
        self.choosing_workspace = false;
        self.current = target;
        self.restore_browser_tabs(window, cx);
        if prompt.is_none() {
            if created && new_agent::enabled(cx) {
                self.open_default_agent(window, cx);
            } else {
                let active = self.space().active;
                self.activate(active, window, cx);
            }
        }
        self.deliver_launch_content(prompt, url, window, cx);
        self.space_mut().last_active = workspaces::now();
        self.schedule_save(cx);
    }

    // Restored browser tabs need their pane IDs for `gentle-browser tabs`
    // even before selection. Their native views are still lazy.
    fn restore_browser_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if PaneFactories::get(cx).browser.is_none() {
            return;
        }
        for index in 0..self.spaces.len() {
            for tab in 0..self.spaces[index].tabs.len() {
                if self.spaces[index].tabs[tab].state.unbuilt().is_some_and(|saved| {
                    matches!(&saved.layout, PaneTree::Leaf(pane) if pane.kind == PaneKind::Browser)
                }) {
                    self.ensure_tab_built(index, tab, window, cx);
                }
            }
        }
    }

    fn remote_workspace_id(space: &Space) -> String {
        format!("w{}", space.remote_id)
    }

    pub(crate) fn remote_space_index(&self, id: &str) -> Option<usize> {
        self.spaces
            .iter()
            .position(|space| Self::remote_workspace_id(space) == id)
    }

    pub(crate) fn remote_workspace_root(&self, id: &str) -> Option<&Path> {
        Some(&self.spaces[self.remote_space_index(id)?].root)
    }

    /// The Profiles screen open on the desktop, if any.
    pub(crate) fn profiles_overlay(&self) -> Option<Entity<ProfilesView>> {
        match &self.overlay {
            Some((Overlay::Profiles(view), _)) => Some(view.clone()),
            _ => None,
        }
    }

    /// The agent the Usage screen would read through, built and started as
    /// opening that screen does ([`Self::open_usage`]).
    pub(crate) fn remote_usage_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<SessionView>> {
        self.start_active_session(window, cx);
        self.active_session()
    }

    pub(crate) fn remote_open_files(&self, window_id: u64, cx: &App) -> Vec<(String, PathBuf)> {
        let mut open = Vec::new();
        for tab in self.spaces.iter().flat_map(|space| &space.tabs) {
            let id = tab_id(window_id, tab.id);
            if let Some(saved) = tab.state.unbuilt() {
                open.extend(
                    saved
                        .layout
                        .leaves()
                        .into_iter()
                        .filter_map(|pane| Some((id.clone(), pane.session.clone()?))),
                );
            } else {
                open.extend(
                    self.tab_agents(tab)
                        .filter_map(|session| Some((id.clone(), session.read(cx).session_file()?))),
                );
            }
        }
        open
    }

    pub(crate) fn remote_groups_ready(&self) -> bool {
        // The workspace save path is available only after selecting a folder.
        self.current_space().is_some()
    }

    pub(crate) fn remote_group_local_id(&self, wire_id: &str) -> Option<u64> {
        self.groups
            .iter()
            .find(|group| group.wire_id() == wire_id)
            .map(|group| group.id)
    }

    pub(crate) fn remote_groups(
        &self,
    ) -> impl Iterator<Item = remote_protocol::WorkspaceGroup> + '_ {
        self.groups
            .iter()
            .map(|group| remote_protocol::WorkspaceGroup {
                id: group.wire_id(),
                name: group.name.clone(),
                badge: badge::remote_badge(group.badge),
                collapsed: group.collapsed,
            })
    }

    /// The agent panes of a tab that hasn't started, each with its place: the
    /// id of its office until it starts and, then, for life, unless another
    /// agent took it ([`SwappedOffices`]).
    fn saved_agents(window_id: u64, tab: &Tab) -> impl Iterator<Item = (String, SavedPane)> {
        let tab_id = tab_id(window_id, tab.id);
        tab.state
            .unbuilt()
            .map(|saved| saved.layout.leaves())
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .filter(|(_, pane)| pane.kind == PaneKind::Agent)
            .map(move |(leaf, pane)| (format!("{tab_id}/{leaf}"), pane))
    }

    /// Give the agent just restored as `pane` its saved pane's office. A
    /// conversation saved in several panes has the office of the first, which
    /// takes this pane's in exchange; a mirror of an agent already here
    /// changes nothing.
    fn keep_office(&self, saved: (usize, usize), pane: PaneId, window: &Window, cx: &mut App) {
        let Some(session) = self.panes.get(&pane).and_then(|pane| pane.session.clone()) else {
            return;
        };
        let shown = |other: &&Pane| other.session.as_ref() == Some(&session);
        if self.panes.values().filter(shown).count() > 1 {
            return;
        }
        let (tab, leaf) = saved;
        let window_id = window.window_handle().window_id().as_u64();
        let first = session.read(cx).session_file().and_then(|file| {
            self.spaces
                .iter()
                .flat_map(|space| &space.tabs)
                .flat_map(|tab| Self::saved_agents(window_id, tab))
                .find(|(_, pane)| pane.session.as_ref().is_some_and(|s| same_file(s, &file)))
                .map(|(place, _)| place)
        });
        let place = format!("{}/{leaf}", tab_id(window_id, tab));
        let mut id = SwappedOffices::at(&place, cx);
        if let Some(first) = first.filter(|first| *first != place) {
            let taken = SwappedOffices::at(&first, cx);
            let left = std::mem::replace(&mut id, taken);
            cx.default_global::<SwappedOffices>().0.insert(first, left);
        }
        session.update(cx, |session, _| session.set_office_id(id));
    }

    /// One office per agent session in workspace and tab order, without
    /// building lazy tabs: neither a mirror nor a saved pane that would open
    /// as one has its own.
    pub(crate) fn office_sessions(&self, window: AnyWindowHandle, cx: &App) -> Vec<OfficeSession> {
        let window_id = window.window_id().as_u64();
        let mut agents = HashSet::new();
        let mut files = OpenFiles::new(
            self.panes
                .values()
                .filter_map(|pane| pane.session.as_ref()?.read(cx).session_file()),
        );
        let mut offices = Vec::new();
        for (space, tab) in self
            .spaces
            .iter()
            .flat_map(|space| space.tabs.iter().map(move |tab| (space, tab)))
        {
            for (place, pane) in Self::saved_agents(window_id, tab) {
                if let Some(file) = &pane.session
                    && !files.opens_another(file, |path| dunce::canonicalize(path).ok())
                {
                    continue;
                }
                offices.push(OfficeSession {
                    title: sidebars::saved_title(&pane).to_string(),
                    workspace: space.name.clone(),
                    target: None,
                    state: gentle_core::office::world::SessionState {
                        id: SwappedOffices::at(&place, cx),
                        started: false,
                        running: false,
                        needs_you: false,
                        helpers: Vec::new(),
                    },
                });
            }
            for agent in self.tab_agents(tab) {
                if !agents.insert(agent.entity_id()) {
                    continue;
                }
                let session = agent.read(cx);
                let id = session
                    .office_id()
                    .map_or_else(|| Self::remote_agent_id(agent), str::to_owned);
                offices.push(OfficeSession {
                    title: session.title(),
                    workspace: space.name.clone(),
                    target: Some(Target {
                        agent: agent.downgrade(),
                        window,
                    }),
                    state: session.office_state(id),
                });
            }
        }
        offices
    }

    /// Show an agent of this window's tabs, chosen in Osdy Office.
    pub(crate) fn reveal_office_agent(
        &mut self,
        agent: &Entity<SessionView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self
            .panes
            .iter()
            .find(|(_, pane)| pane.session.as_ref() == Some(agent))
            .map(|(id, _)| *id);
        if let Some(pane) = pane {
            window.activate_window();
            self.reveal_pane(pane, window, cx);
        }
    }

    pub(crate) fn remote_workspaces(
        &self,
        window_id: u64,
        cx: &App,
    ) -> Vec<remote_protocol::Workspace> {
        self.spaces
            .iter()
            .map(|space| remote_protocol::Workspace {
                id: Self::remote_workspace_id(space),
                name: space.name.clone(),
                root: space.root.to_string_lossy().into_owned(),
                badge: badge::remote_badge(space.badge),
                group: space
                    .group
                    .and_then(|id| self.groups.iter().find(|group| group.id == id))
                    .map(WorkspaceGroup::wire_id),
                tabs: space
                    .tabs
                    .iter()
                    .map(|tab| {
                        let title = tab
                            .focused()
                            .map(|pane| self.pane_title(pane))
                            .or_else(|| tab.state.saved_focused().map(sidebars::saved_title))
                            .unwrap_or_default();
                        remote_protocol::Tab {
                            id: tab_id(window_id, tab.id),
                            title: title.to_string(),
                            started: tab.is_built(),
                            terminals: tab
                                .leaves()
                                .into_iter()
                                .filter_map(|pane| {
                                    self.terminal_view(pane)?.read(cx).remote_terminal()
                                })
                                .collect(),
                            agents: self
                                .tab_agents(tab)
                                .map(|session| {
                                    session
                                        .read(cx)
                                        .remote_agent(Self::remote_agent_id(session))
                                })
                                .collect(),
                        }
                    })
                    .collect(),
            })
            .collect()
    }

    pub(crate) fn remote_terminal(
        &self,
        terminal_id: &str,
        cx: &App,
    ) -> Option<(PaneId, Entity<TerminalView>)> {
        self.panes.iter().find_map(|(&id, pane)| {
            let view = pane.item.view.clone().downcast::<TerminalView>().ok()?;
            (view.read(cx).remote_id() == Some(terminal_id)).then_some((id, view))
        })
    }

    /// Pushes name the owner of an agent, even if that agent is not part
    /// of the remote inventory (for example, one floating in a browser).
    pub(crate) fn notification_target(
        &self,
        agent: gpui_kit::EntityId,
        cx: &App,
    ) -> Option<PushTarget> {
        self.spaces
            .iter()
            .find(|space| {
                space.tabs.iter().any(|tab| {
                    tab.leaves().into_iter().any(|pane| {
                        self.closing_agent(pane, cx)
                            .is_some_and(|session| session.entity_id() == agent)
                    })
                })
            })
            .map(|space| PushTarget {
                workspace_name: space.name.clone(),
                workspace_id: Self::remote_workspace_id(space),
                agent_id: space
                    .tabs
                    .iter()
                    .flat_map(|tab| self.tab_agents(tab))
                    .find(|session| session.entity_id() == agent)
                    .map(Self::remote_agent_id),
            })
    }

    pub(crate) fn remote_session(&self, agent_id: &str) -> Option<&Entity<SessionView>> {
        self.spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .flat_map(|tab| self.tab_agents(tab))
            .find(|session| Self::remote_agent_id(session) == agent_id)
    }

    fn remote_agent_id(session: &Entity<SessionView>) -> String {
        crate::features::remote::agent_id(session.entity_id())
    }

    // ── Public hooks ────────────────────────────────────────────────────────

    /// A later launch's request (see `crate::platform::instance`): show the
    /// workspace rooted at `folder` (creating it), open `prompt` in a new
    /// agent tab, a page, or what `gentle-device` asked for.
    pub fn open_request(
        &mut self,
        request: crate::platform::instance::OpenRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let crate::platform::instance::OpenRequest {
            folder,
            prompt,
            url,
            device,
        } = request;
        let created = folder.is_some_and(|folder| {
            // A forwarded folder can disappear before the running app receives it.
            if self.choosing_workspace && !folder.is_dir() {
                return false;
            }
            self.show_folder(folder, window, cx)
        });
        if prompt.is_none() && created {
            self.open_default_agent(window, cx);
        }
        self.deliver_launch_content(prompt, url, window, cx);
        if let Some(args) = device {
            self.device_request(&args, cx);
        }
        cx.notify();
    }

    /// Never queue a command or page to run in a folder the sender did not
    /// pick. In particular a delayed `-p "!cmd"` could run in the wrong repo.
    fn deliver_launch_content(
        &mut self,
        prompt: Option<String>,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root().map(Path::to_path_buf) else {
            if prompt.is_some() || url.is_some() {
                // Startup can arrive before the window's notification root is mounted.
                window.defer(cx, |window, cx| {
                    window.push_notification(
                        Notification::warning(t(
                            "Open a workspace first, then resend the prompt or URL.",
                        )),
                        cx,
                    );
                });
            }
            return;
        };
        if let Some(prompt) = prompt {
            self.open_tab(PaneKind::Agent, root, Some(prompt), None, window, cx);
        }
        if let Some(url) = url {
            self.open_agent_page(url, None, false, window, cx);
        }
    }

    /// `gentle-device`'s request: start the hub, open a device, close one.
    fn device_request(&mut self, args: &[String], cx: &mut Context<Self>) {
        use crate::features::devices::cli::{Request, parse};
        let Ok(request) = parse(args) else { return };
        self.devices.update(cx, |panel, cx| match request {
            Request::Ensure => {
                crate::features::devices::hub(cx).update(cx, |hub, cx| hub.ensure(cx))
            }
            Request::Open(query) => panel.open_query(query, cx),
            Request::Close { query, shutdown } => panel.close_query(&query, shutdown, cx),
        });
    }

    /// Put `view` in the right Files sidebar (Cmd/Ctrl+B toggles it).
    pub fn set_sidebar(&mut self, view: AnyView, cx: &mut Context<Self>) {
        self.sidebar = Some(view);
        cx.notify();
    }

    /// The shown workspace's root folder.
    pub fn root(&self) -> Option<&Path> {
        self.current_space().map(|space| space.root.as_path())
    }

    /// Only the focused agent, without falling back to agents in other panes or tabs.
    pub fn focused_agent(&self) -> Option<&Entity<SessionView>> {
        self.panes.get(&self.focused_pane()?)?.session.as_ref()
    }

    /// Show `path` in the tab's preview pane, or a new split beside the largest pane.
    pub fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().is_none() {
            self.open_tab(PaneKind::File, path, None, None, window, cx);
            return;
        }
        if let Some(pane) = self.new_pane(PaneKind::File, path, None, None, window, cx) {
            self.place_preview(pane, window, cx);
        }
    }

    /// [`Self::open_file`], then put its cursor at `line` (1-based).
    pub fn open_file_at(
        &mut self,
        path: PathBuf,
        line: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_file(path.clone(), window, cx);
        let Some(line) = line else { return };
        let view = self
            .panes
            .iter()
            .filter(|(_, pane)| pane.path.as_ref() == Some(&path))
            .max_by_key(|(id, _)| **id)
            .and_then(|(_, pane)| {
                pane.item
                    .view
                    .clone()
                    .downcast::<crate::features::files::FileView>()
                    .ok()
            });
        if let Some(view) = view {
            view.update(cx, |view, cx| view.go_to_line(line, window, cx));
        }
    }

    /// Show `path`'s changes against HEAD, placed like [`Self::open_file`].
    pub fn open_diff(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(factory), Some(_)) = (PaneFactories::get(cx).diff, self.focused_pane()) else {
            self.open_file(path, window, cx);
            return;
        };
        let item = factory(path.clone(), window, cx);
        let id = self.file_pane(item, path, cx);
        self.place_preview(id, window, cx);
    }

    /// The Git pane of the repository `cwd` is in, placed like a preview: it
    /// takes the place of the tab's preview pane, if any.
    pub fn open_history(&mut self, cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.new_factory_pane(PaneKind::History, cwd, window, cx) {
            self.place_preview(id, window, cx);
        }
    }

    /// Open `path` in a new split right of the focused pane (its own tab when
    /// there is no room), or like [`Self::open_file`] in an empty workspace.
    pub fn open_file_beside(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.focused_pane().is_none() {
            self.open_file(path, window, cx);
            return;
        }
        self.split(
            SplitAxis::Horizontal,
            Some((PaneKind::File, path)),
            window,
            cx,
        );
    }

    /// Open `path` as a tab of its own.
    pub fn open_file_in_tab(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(PaneKind::File, path, None, None, window, cx);
    }

    /// Open an agent tab working in `folder` (a worktree from the sidebar).
    pub fn open_agent_tab(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(PaneKind::Agent, folder, None, None, window, cx);
    }

    /// Type `text` at the active agent's prompt cursor, spaced from what is
    /// before it, and focus the prompt. `false` when no agent is open.
    pub fn insert_into_composer(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.ensure_agent_built(window, cx);
        let Some(session) = self.active_session() else {
            return false;
        };
        let pane = self
            .panes
            .iter()
            .find(|(_, pane)| pane.session.as_ref() == Some(&session))
            .map(|(id, _)| *id);
        if let Some(pane) = pane {
            self.reveal_pane(pane, window, cx);
        }
        let composer = session.read(cx).composer();
        composer.update(cx, |state, cx| {
            let value = state.value();
            let before = value
                .get(..state.cursor())
                .and_then(|s| s.chars().next_back());
            let lead = if before.is_some_and(|c| !c.is_whitespace()) {
                " "
            } else {
                ""
            };
            state.insert(format!("{lead}{text} "), window, cx);
            state.focus(window, cx);
        });
        true
    }
}
