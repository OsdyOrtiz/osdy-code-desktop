//! Named workspaces (Tern calls them sessions): each has a root folder and its
//! own tabs. The list, with every tab's pane layout, is kept as JSON in
//! `<data dir>/osdy-code-desktop/workspaces.json` and restored on launch.
//!
//! This module holds the serialized model; `store` reads and writes the file.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use gpui_kit::assets::IconName;
use serde::{Deserialize, Serialize};

use crate::shared::pane::{PaneKind, PaneTree};

mod store;
#[cfg(test)]
mod tests;

pub use gentle_core::workspaces::unique_name;
#[cfg(test)]
pub(crate) use store::load_from;
pub use store::{load, save};

/// One pane as saved: enough to build it again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPane {
    pub kind: PaneKind,
    pub cwd: PathBuf,
    /// The file a file or canvas pane shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// The conversation an agent pane had, resumed when it still exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<SavedBrowser>,
}

/// The window's Database screen: never a script's text, which may hold
/// passwords, nor a connection's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedDatabase {
    /// The window showed it instead of the workspaces.
    pub shown: bool,
    pub servers: Vec<SavedServer>,
    /// Index of the server shown.
    pub active: usize,
    /// Its assistant's conversation, gone on with when the person opens it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedServer {
    /// The saved connection's id.
    pub connection: String,
    #[serde(default)]
    pub queries: Vec<SavedQuery>,
    /// Index of the query shown.
    #[serde(default)]
    pub active: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedQuery {
    /// The `.sql` file it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// The database it was on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedBrowser {
    pub url: String,
    pub profile: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub layout: PaneTree<SavedPane>,
    /// Pinned tabs stay ahead of ordinary tabs.
    #[serde(default)]
    pub pinned: bool,
    /// Index of the focused pane among the layout's leaves.
    #[serde(default)]
    pub focused: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedWorkspace {
    pub name: String,
    pub root: PathBuf,
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub active_tab: usize,
    /// Unix seconds.
    #[serde(default)]
    pub last_active: u64,
    /// The workspace's badge as the person chose it.
    #[serde(default, skip_serializing_if = "Badge::is_default")]
    pub badge: Badge,
    /// Older layouts show all workspaces expanded by default.
    #[serde(default = "shown")]
    pub sidebar_expanded: bool,
    /// Desktop navigator grouping, unrelated to the workspace's folder.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "known_or_none"
    )]
    pub group: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceGroup {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Badge::is_default")]
    pub badge: Badge,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// Independent of the window-local `id`, which is allowed to be reused.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "known_or_none"
    )]
    pub remote_id: Option<[u8; 16]>,
}

impl WorkspaceGroup {
    pub fn wire_id(&self) -> String {
        match self.remote_id {
            Some(id) => format!("g.{}", URL_SAFE_NO_PAD.encode(id)),
            // Old groups only exist in the original, single saved layout.
            None => format!("g.primary.{}", self.id),
        }
    }
}

/// Read group metadata independently of the workspace list. A malformed
/// record must not discard adjacent groups, let alone workspaces and tabs.
fn read_groups<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<WorkspaceGroup>, D::Error> {
    let Some(records) = known_or_none::<_, Vec<serde_json::Value>>(d)? else {
        return Ok(Vec::new());
    };
    let mut seen = HashSet::new();
    let mut remote_ids = HashSet::new();
    Ok(records
        .into_iter()
        .filter_map(|record| WorkspaceGroup::deserialize(record).ok())
        .filter(|group| group.id != 0 && !group.name.trim().is_empty() && seen.insert(group.id))
        .map(|mut group| {
            group.remote_id = group.remote_id.filter(|id| remote_ids.insert(*id));
            group
        })
        .collect())
}

/// How a workspace's badge looks: an icon in place of its initials, and a
/// theme color in place of the one its name picks. Either can be left unset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Badge {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "known_or_none"
    )]
    pub icon: Option<BadgeIcon>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "known_or_none"
    )]
    pub color: Option<BadgeColor>,
}

impl Badge {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

pub(crate) struct BadgePatch {
    icon: Option<Option<BadgeIcon>>,
    color: Option<Option<BadgeColor>>,
}

impl TryFrom<gentle_core::remote::protocol::GroupBadgePatch> for BadgePatch {
    type Error = &'static str;

    fn try_from(
        patch: gentle_core::remote::protocol::GroupBadgePatch,
    ) -> Result<Self, Self::Error> {
        fn parse<T: serde::de::DeserializeOwned>(
            attr: Option<Option<String>>,
        ) -> Result<Option<Option<T>>, serde_json::Error> {
            attr.map(|value| {
                value
                    .map(|value| T::deserialize(serde_json::Value::String(value)))
                    .transpose()
            })
            .transpose()
        }
        Ok(Self {
            icon: parse(patch.icon).map_err(|_| "Unknown badge icon")?,
            color: parse(patch.color).map_err(|_| "Unknown badge color")?,
        })
    }
}

impl BadgePatch {
    pub fn apply(self, badge: Badge) -> Badge {
        Badge {
            icon: self.icon.unwrap_or(badge.icon),
            color: self.color.unwrap_or(badge.color),
        }
    }
}

/// The icons a workspace badge can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BadgeIcon {
    Folder,
    Code,
    Terminal,
    Globe,
    Bot,
    Brain,
    Rocket,
    Zap,
    Flame,
    Leaf,
    Database,
    Server,
    Cloud,
    Smartphone,
    Palette,
    Pen,
    Book,
    Music,
    Package,
    Shield,
    Sparkles,
    Star,
    Heart,
    Gem,
    Crown,
    Coffee,
    Gamepad,
    Flask,
    Atom,
    Bug,
    Puzzle,
    Cat,
    Camera,
    Film,
    Image,
    Headphones,
    MapPin,
    Compass,
    Mountain,
    Sun,
    Moon,
    Snowflake,
    Tree,
    Anchor,
    Plane,
    Car,
    House,
    Store,
    Briefcase,
    GraduationCap,
    Trophy,
    Target,
    Flag,
    Key,
    Wallet,
    ShoppingCart,
    Chip,
    Wrench,
    Hammer,
    Lightbulb,
    Ghost,
    Dog,
    Fish,
    Bird,
}

impl BadgeIcon {
    pub const ALL: [Self; 64] = [
        Self::Folder,
        Self::Code,
        Self::Terminal,
        Self::Globe,
        Self::Bot,
        Self::Brain,
        Self::Rocket,
        Self::Zap,
        Self::Flame,
        Self::Leaf,
        Self::Database,
        Self::Server,
        Self::Cloud,
        Self::Smartphone,
        Self::Palette,
        Self::Pen,
        Self::Book,
        Self::Music,
        Self::Package,
        Self::Shield,
        Self::Sparkles,
        Self::Star,
        Self::Heart,
        Self::Gem,
        Self::Crown,
        Self::Coffee,
        Self::Gamepad,
        Self::Flask,
        Self::Atom,
        Self::Bug,
        Self::Puzzle,
        Self::Cat,
        Self::Camera,
        Self::Film,
        Self::Image,
        Self::Headphones,
        Self::MapPin,
        Self::Compass,
        Self::Mountain,
        Self::Sun,
        Self::Moon,
        Self::Snowflake,
        Self::Tree,
        Self::Anchor,
        Self::Plane,
        Self::Car,
        Self::House,
        Self::Store,
        Self::Briefcase,
        Self::GraduationCap,
        Self::Trophy,
        Self::Target,
        Self::Flag,
        Self::Key,
        Self::Wallet,
        Self::ShoppingCart,
        Self::Chip,
        Self::Wrench,
        Self::Hammer,
        Self::Lightbulb,
        Self::Ghost,
        Self::Dog,
        Self::Fish,
        Self::Bird,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Code => "Code",
            Self::Terminal => "Terminal",
            Self::Globe => "Globe",
            Self::Bot => "Bot",
            Self::Brain => "Brain",
            Self::Rocket => "Rocket",
            Self::Zap => "Zap",
            Self::Flame => "Flame",
            Self::Leaf => "Leaf",
            Self::Database => "Database",
            Self::Server => "Server",
            Self::Cloud => "Cloud",
            Self::Smartphone => "Smartphone",
            Self::Palette => "Palette",
            Self::Pen => "Pen",
            Self::Book => "Book",
            Self::Music => "Music",
            Self::Package => "Package",
            Self::Shield => "Shield",
            Self::Sparkles => "Sparkles",
            Self::Star => "Star",
            Self::Heart => "Heart",
            Self::Gem => "Gem",
            Self::Crown => "Crown",
            Self::Coffee => "Coffee",
            Self::Gamepad => "Gamepad",
            Self::Flask => "Flask",
            Self::Atom => "Atom",
            Self::Bug => "Bug",
            Self::Puzzle => "Puzzle",
            Self::Cat => "Cat",
            Self::Camera => "Camera",
            Self::Film => "Film",
            Self::Image => "Image",
            Self::Headphones => "Headphones",
            Self::MapPin => "Map pin",
            Self::Compass => "Compass",
            Self::Mountain => "Mountain",
            Self::Sun => "Sunshine",
            Self::Moon => "Moon",
            Self::Snowflake => "Snowflake",
            Self::Tree => "Tree",
            Self::Anchor => "Anchor",
            Self::Plane => "Plane",
            Self::Car => "Car",
            Self::House => "House",
            Self::Store => "Store",
            Self::Briefcase => "Briefcase",
            Self::GraduationCap => "Graduation cap",
            Self::Trophy => "Trophy",
            Self::Target => "Target",
            Self::Flag => "Flag",
            Self::Key => "Key",
            Self::Wallet => "Wallet",
            Self::ShoppingCart => "Shopping cart",
            Self::Chip => "Chip",
            Self::Wrench => "Wrench",
            Self::Hammer => "Hammer",
            Self::Lightbulb => "Light bulb",
            Self::Ghost => "Ghost",
            Self::Dog => "Dog",
            Self::Fish => "Fish",
            Self::Bird => "Bird",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Folder => IconName::Folder,
            Self::Code => IconName::CodeXml,
            Self::Terminal => IconName::Terminal,
            Self::Globe => IconName::Globe,
            Self::Bot => IconName::Bot,
            Self::Brain => IconName::Brain,
            Self::Rocket => IconName::Rocket,
            Self::Zap => IconName::Zap,
            Self::Flame => IconName::Flame,
            Self::Leaf => IconName::Leaf,
            Self::Database => IconName::Database,
            Self::Server => IconName::Server,
            Self::Cloud => IconName::Cloud,
            Self::Smartphone => IconName::Smartphone,
            Self::Palette => IconName::Palette,
            Self::Pen => IconName::PenTool,
            Self::Book => IconName::BookOpen,
            Self::Music => IconName::Music,
            Self::Package => IconName::Package,
            Self::Shield => IconName::Shield,
            Self::Sparkles => IconName::Sparkles,
            Self::Star => IconName::Star,
            Self::Heart => IconName::Heart,
            Self::Gem => IconName::Gem,
            Self::Crown => IconName::Crown,
            Self::Coffee => IconName::Coffee,
            Self::Gamepad => IconName::Gamepad2,
            Self::Flask => IconName::FlaskConical,
            Self::Atom => IconName::Atom,
            Self::Bug => IconName::Bug,
            Self::Puzzle => IconName::Puzzle,
            Self::Cat => IconName::Cat,
            Self::Camera => IconName::Camera,
            Self::Film => IconName::Film,
            Self::Image => IconName::Image,
            Self::Headphones => IconName::Headphones,
            Self::MapPin => IconName::MapPin,
            Self::Compass => IconName::Compass,
            Self::Mountain => IconName::Mountain,
            Self::Sun => IconName::Sun,
            Self::Moon => IconName::Moon,
            Self::Snowflake => IconName::Snowflake,
            Self::Tree => IconName::TreePine,
            Self::Anchor => IconName::Anchor,
            Self::Plane => IconName::Plane,
            Self::Car => IconName::Car,
            Self::House => IconName::House,
            Self::Store => IconName::Store,
            Self::Briefcase => IconName::Briefcase,
            Self::GraduationCap => IconName::GraduationCap,
            Self::Trophy => IconName::Trophy,
            Self::Target => IconName::Target,
            Self::Flag => IconName::Flag,
            Self::Key => IconName::Key,
            Self::Wallet => IconName::Wallet,
            Self::ShoppingCart => IconName::ShoppingCart,
            Self::Chip => IconName::Cpu,
            Self::Wrench => IconName::Wrench,
            Self::Hammer => IconName::Hammer,
            Self::Lightbulb => IconName::Lightbulb,
            Self::Ghost => IconName::Ghost,
            Self::Dog => IconName::Dog,
            Self::Fish => IconName::Fish,
            Self::Bird => IconName::Bird,
        }
    }
}

/// The theme colors a badge can take; each follows the active theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BadgeColor {
    Accent,
    Info,
    Teal,
    Success,
    Champagne,
    Warning,
    Danger,
    Purple,
}

impl BadgeColor {
    pub const ALL: [Self; 8] = [
        Self::Accent,
        Self::Info,
        Self::Teal,
        Self::Success,
        Self::Champagne,
        Self::Warning,
        Self::Danger,
        Self::Purple,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Accent => "Accent",
            Self::Info => "Blue",
            Self::Teal => "Teal",
            Self::Success => "Green",
            Self::Champagne => "Gold",
            Self::Warning => "Amber",
            Self::Danger => "Red",
            Self::Purple => "Purple",
        }
    }

    /// The color a workspace's name picks while none is chosen: stable for
    /// a name, and still one of the theme's.
    pub fn for_name(name: &str) -> Self {
        let hash = name
            .bytes()
            .fold(5381u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
        Self::ALL[hash as usize % Self::ALL.len()]
    }
}

/// A value saved by a newer build that this one doesn't know reads as unset.
fn known_or_none<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    Ok(Option::<serde_json::Value>::deserialize(d)?.and_then(|v| T::deserialize(v).ok()))
}

/// Which presentation the workspace uses for its tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabLayout {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedStateOnDisk")]
pub struct SavedState {
    #[serde(default)]
    pub version: u32,
    /// Index of the workspace the window showed last.
    #[serde(default)]
    pub current: usize,
    #[serde(default)]
    pub workspaces: Vec<SavedWorkspace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<WorkspaceGroup>,
    /// The files sidebar (⌘B) was showing.
    #[serde(default = "shown")]
    pub sidebar: bool,
    /// Older workspaces.json files keep the familiar horizontal layout.
    #[serde(default)]
    pub tab_layout: TabLayout,
    /// Expanded navigator width (px at 100 % interface size).
    #[serde(rename = "sidebar_width")]
    pub tabs_sidebar_width: f32,
    /// Width of the right Files sidebar (px at 100 % interface size).
    #[serde(default = "default_sidebar_width")]
    pub files_sidebar_width: f32,
    /// Whether the vertical navigator uses its narrow icon rail.
    #[serde(default)]
    pub sidebar_compact: bool,
    /// Whether the right Files sidebar uses its narrow icon rail.
    #[serde(default)]
    pub files_sidebar_compact: bool,
    /// `None` until the Database screen is used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database: Option<SavedDatabase>,
}

// Read both spellings independently so a mixed-version file is not rejected
// as a duplicate field. Write the original key for older binaries.
// Ignore legacy tabs_sidebar_hidden: the selected orientation is always visible.
#[derive(Deserialize)]
struct SavedStateOnDisk {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    current: usize,
    #[serde(default)]
    workspaces: Vec<SavedWorkspace>,
    #[serde(default, deserialize_with = "read_groups")]
    groups: Vec<WorkspaceGroup>,
    #[serde(default = "shown")]
    sidebar: bool,
    #[serde(default)]
    tab_layout: TabLayout,
    sidebar_width: Option<f32>,
    tabs_sidebar_width: Option<f32>,
    #[serde(default = "default_sidebar_width")]
    files_sidebar_width: f32,
    #[serde(default)]
    sidebar_compact: bool,
    #[serde(default)]
    files_sidebar_compact: bool,
    #[serde(default, deserialize_with = "known_or_none")]
    database: Option<SavedDatabase>,
}

impl From<SavedStateOnDisk> for SavedState {
    fn from(mut state: SavedStateOnDisk) -> Self {
        for workspace in &mut state.workspaces {
            workspace.group = gentle_core::workspaces::workspace_group_membership(
                workspace.group,
                state.groups.iter().map(|group| group.id),
            );
        }
        Self {
            version: state.version,
            current: state.current,
            workspaces: state.workspaces,
            groups: state.groups,
            sidebar: state.sidebar,
            tab_layout: state.tab_layout,
            tabs_sidebar_width: state
                .tabs_sidebar_width
                .or(state.sidebar_width)
                .unwrap_or_else(default_sidebar_width),
            files_sidebar_width: state.files_sidebar_width,
            sidebar_compact: state.sidebar_compact,
            files_sidebar_compact: state.files_sidebar_compact,
            database: state.database,
        }
    }
}

fn shown() -> bool {
    true
}

fn default_sidebar_width() -> f32 {
    gentle_core::workspaces::SIDEBAR_DEFAULT_WIDTH
}

/// A first launch shows the sidebar, as a file from before it was saved does,
/// and the tabs in the vertical navigator (older files keep horizontal).
impl Default for SavedState {
    fn default() -> Self {
        Self {
            version: 0,
            current: 0,
            workspaces: Vec::new(),
            groups: Vec::new(),
            sidebar: true,
            tab_layout: TabLayout::Vertical,
            tabs_sidebar_width: default_sidebar_width(),
            files_sidebar_width: default_sidebar_width(),
            sidebar_compact: false,
            files_sidebar_compact: false,
            database: None,
        }
    }
}

pub const VERSION: u32 = 1;

/// How a workspace root is compared: canonical, so a folder reached through
/// a symlink, `..` or another drive-letter case finds the same workspace as
/// `ocd` (which passes canonical paths). Unresolvable paths stay as given.
pub fn root_key(path: PathBuf) -> PathBuf {
    dunce::canonicalize(&path).unwrap_or(path)
}

/// The position of the root that is `folder` (already a [`root_key`]),
/// comparing saved roots canonically too: older saves and other entry points
/// may hold a root reached another way.
pub fn find_root<'a>(
    roots: impl Iterator<Item = &'a PathBuf>,
    folder: &std::path::Path,
) -> Option<usize> {
    roots
        .map(|root| root_key(root.clone()))
        .position(|root| root == folder)
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
