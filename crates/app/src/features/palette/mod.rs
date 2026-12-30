//! The switcher (⌘K), after Tern's: one search field over segmented
//! categories — the app's screens and pane commands plus every Gentle Shell
//! slash command the backend reports, the window's workspaces (switch,
//! rename, delete, create), files under the workspace root and git branches.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use gentle_core::background::{Background, Light};
use gentle_core::commands::Screen;
use gentle_core::fuzzy::{FileEntry, Needle};
use gentle_core::i18n::Language;

use crate::shared::i18n::{language, t};

use crate::features::workspaces::TabLayout;

mod commands;
mod keyboard;
mod rows;
mod sources;
mod view;

use commands::{card_rows, command_row, screen_rows};
use sources::list_branches;
pub use sources::switch_branch;
pub(crate) use sources::walk_files;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    Providers,
    Profiles,
    /// Open the active agent's session profile picker.
    SessionProfile,
    Sessions,
    Usage,
    OsdyPal,
    WhatsNew,
    Docs,
    History,
    Devices,
    Settings,
    /// The onboarding screen: dependency checks and installs.
    Setup,
    /// The first-run welcome screen, from its intro.
    Welcome,
    /// Put the `ocd` command on the user's PATH.
    InstallGsd,
    /// The folder explorer: pick a folder and open Osdy Code Desktop there.
    OpenExplorer,
    Agents,
    NewSession,
    /// A new tab with an agent pane.
    NewTab,
    NewWorktree,
    NewTerminalTab,
    NewCanvasTab,
    /// The window's Database screen.
    Database,
    NewBrowserTab,
    Office,
    /// An empty browser card, shown at once.
    NewBrowserCard,
    /// A new pane of the focused kind, tiled Hyprland-style.
    TilePane,
    SplitRight,
    SplitDown,
    /// Split the focused pane with an agent / terminal beside it.
    NewAgentPane,
    NewTerminalPane,
    ClosePane,
    ReopenClosed,
    ToggleSidebar,
    SetTabLayout(TabLayout),
    /// Send `/name` as a prompt in the active agent pane.
    Command(String),
    /// A Gentle Shell command whose UI is terminal-only, opened natively.
    Screen(Screen),
    SwitchWorkspace(usize),
    RenameWorkspace {
        index: usize,
        name: String,
    },
    DeleteWorkspace(usize),
    /// A new workspace named `name`, rooted at the current folder or, with
    /// `pick_folder`, at one the user chooses (named after it when `name` is empty).
    CreateWorkspace {
        name: String,
        pick_folder: bool,
    },
    OpenFile(PathBuf),
    /// Asks for confirmation before running `git switch`.
    SwitchBranch(String),
    /// Maximize, restore, hide or close the browser card that had the keyboard
    /// (the workspace's id for it).
    BrowserCard {
        stage: u64,
        command: CardCommand,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardCommand {
    Maximize,
    Restore,
    Hide,
    Close,
}

/// The browser card that had the keyboard when the switcher opened (on the
/// card or in its page), for its commands.
pub struct BrowserCard {
    /// The workspace's id for it.
    pub stage: u64,
    pub title: String,
    pub maximized: bool,
    /// In the window's right column, where cards don't maximize.
    pub docked: bool,
}

pub enum PaletteEvent {
    Run(PaletteAction),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    All,
    Commands,
    Workspaces,
    Files,
    Branches,
}

#[cfg(test)]
mod tests;

const CATEGORIES: [(Category, &str); 5] = [
    (Category::All, "All"),
    (Category::Commands, "Commands"),
    (Category::Workspaces, "Workspaces"),
    (Category::Files, "Files"),
    (Category::Branches, "Branches"),
];

impl Category {
    fn placeholder(self) -> &'static str {
        match self {
            Category::All => "Search commands, workspaces, files…",
            Category::Commands => "Type a command or screen…",
            Category::Workspaces => "Find or create a workspace…",
            Category::Files => "Find a file…",
            Category::Branches => "Find a branch…",
        }
    }
}

/// A workspace as the switcher lists it.
#[derive(Clone, Debug)]
pub struct WorkspaceRow {
    /// Index in the window's workspace list.
    pub index: usize,
    pub name: String,
    pub tabs: usize,
    pub current: bool,
    pub activity: Activity,
}

/// What a workspace's agents are doing: how many work and how many wait on
/// you (an agent that waits isn't counted as working), and the subagents
/// and jobs they keep running in background.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    pub working: usize,
    pub needs_you: usize,
    pub background: Background,
}

impl Activity {
    /// The workspace's light: its most urgent activity.
    pub fn light(&self) -> Option<Light> {
        Light::of(self.needs_you > 0, self.working > 0, self.background)
    }

    /// How many agents, subagents or jobs `light` stands for.
    pub fn count(&self, light: Light) -> usize {
        match light {
            Light::NeedsYou => self.needs_you,
            Light::Working => self.working,
            Light::Subagents => self.background.subagents,
            Light::Jobs => self.background.jobs,
        }
    }

    pub fn add(&mut self, other: Activity) {
        self.working += other.working;
        self.needs_you += other.needs_you;
        self.background += other.background;
    }
}

pub struct PaletteInput {
    /// Slash commands of the active agent pane.
    pub commands: Vec<gentle_core::commands::SlashCommand>,
    pub workspaces: Vec<WorkspaceRow>,
    /// The current workspace's root, for files and branches.
    pub root: PathBuf,
    pub category: Category,
    /// Current window tab placement; determines the available view command.
    pub tab_layout: TabLayout,
    /// The browser card with the keyboard: its commands come first.
    pub browser_card: Option<BrowserCard>,
}

#[derive(Clone)]
struct Row {
    icon: IconName,
    title: String,
    meta: String,
    detail: String,
    group: &'static str,
    action: PaletteAction,
    /// Workspace rows get rename/delete buttons.
    workspace: Option<usize>,
    current: bool,
}

enum Line {
    Header(&'static str),
    Row(usize),
}

pub(crate) const MAX_FILES: usize = 20_000;

pub(super) fn tab_count(count: usize) -> String {
    if count == 1 {
        t("1 tab").to_string()
    } else {
        t("{count} tabs").replace("{count}", &count.to_string())
    }
}

pub struct PaletteView {
    query: Entity<InputState>,
    category: Category,
    selected: usize,
    /// English command titles/details stay searchable in every language.
    commands: Vec<Row>,
    localized_commands: Vec<Row>,
    browser_card: Option<BrowserCard>,
    tab_layout: TabLayout,
    language: Language,
    workspaces: Vec<WorkspaceRow>,
    root: PathBuf,
    files: Option<Vec<FileEntry>>,
    branches: Option<Vec<(String, bool)>>,
    renaming: Option<(usize, Entity<InputState>)>,
    /// The query as last matched.
    needle: Needle,
    /// Matched rows and their display lines, recomputed by
    /// [`Self::refresh_rows`] when the query, category or sources change.
    rows: Vec<Row>,
    lines: Vec<Line>,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

impl EventEmitter<PaletteEvent> for PaletteView {}

impl PaletteView {
    pub fn new(input: PaletteInput, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder(t(input.category.placeholder())));
        query.update(cx, |state, cx| state.focus(window, cx));
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.selected = 0;
                this.scroll.scroll_to_item(0);
                this.refresh_rows(cx);
                cx.notify();
            }
        });
        let language = language();
        let mut commands = Self::app_commands(
            input.browser_card.as_ref(),
            input.tab_layout,
            Language::English,
        );
        let localized_commands =
            Self::app_commands(input.browser_card.as_ref(), input.tab_layout, language);
        commands.extend(input.commands.into_iter().filter_map(command_row));

        let root = input.root.clone();
        let files = cx.spawn(async move |this, cx| {
            let files = cx
                .background_executor()
                .spawn(async move {
                    walk_files(&root, MAX_FILES)
                        .into_iter()
                        .map(FileEntry::new)
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.files = Some(files);
                this.refresh_rows(cx);
                cx.notify();
            });
        });
        let root = input.root.clone();
        let branches = cx.spawn(async move |this, cx| {
            let branches = cx
                .background_executor()
                .spawn(async move { list_branches(&root) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.branches = Some(branches);
                this.refresh_rows(cx);
                cx.notify();
            });
        });

        let mut this = Self {
            query,
            category: input.category,
            selected: 0,
            commands,
            localized_commands,
            browser_card: input.browser_card,
            tab_layout: input.tab_layout,
            language,
            workspaces: input.workspaces,
            root: input.root,
            files: None,
            branches: None,
            renaming: None,
            needle: Needle::default(),
            rows: Vec::new(),
            lines: Vec::new(),
            scroll: ScrollHandle::new(),
            _subscriptions: vec![subscription],
            _tasks: vec![files, branches],
        };
        this.refresh_rows(cx);
        this
    }

    fn app_commands(card: Option<&BrowserCard>, layout: TabLayout, language: Language) -> Vec<Row> {
        let mut rows = card
            .map(|card| card_rows(card, language))
            .unwrap_or_default();
        rows.extend(screen_rows(layout, language));
        rows
    }

    /// Refresh the card's generated title with the rest of the window chrome.
    pub(super) fn refresh_card_title(
        &mut self,
        title: impl FnOnce(u64) -> Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(card) = &mut self.browser_card
            && let Some(title) = title(card.stage)
            && title != card.title
        {
            card.title = title;
            self.localized_commands =
                Self::app_commands(self.browser_card.as_ref(), self.tab_layout, language());
            self.refresh_rows(cx);
            cx.notify();
        }
    }

    pub fn category(&self) -> Category {
        self.category
    }

    pub fn set_category(
        &mut self,
        category: Category,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.category = category;
        self.selected = 0;
        self.renaming = None;
        self.scroll.scroll_to_item(0);
        self.query.update(cx, |state, cx| {
            state.set_placeholder(t(category.placeholder()), window, cx);
            state.focus(window, cx);
        });
        self.refresh_rows(cx);
        cx.notify();
    }

    /// The workspaces changed while the switcher is open (an agent started,
    /// finished or asked something): re-list them in place.
    pub fn set_workspaces(&mut self, workspaces: Vec<WorkspaceRow>, cx: &mut Context<Self>) {
        self.workspaces = workspaces;
        self.refresh_rows(cx);
        cx.notify();
    }
}
