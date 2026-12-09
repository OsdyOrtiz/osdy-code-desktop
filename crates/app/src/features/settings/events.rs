//! Actions emitted by Configuration for the workspace to handle.
//!
//! This is the public integration contract. Keep it separate from how a page
//! renders or persists preferences.

use crate::features::workspaces::TabLayout;

/// How Configuration shows the right Files sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesSidebarStyle {
    Expanded,
    IconRail,
    Hidden,
}

pub enum SettingsEvent {
    Close,
    /// Refresh title-bar context and companion layering when the category changes.
    PageChanged,
    /// Switch the current window's persisted tab placement.
    TabLayoutChanged(TabLayout),
    /// Toggle the left navigator's narrow icon rail.
    SidebarCompactChanged(bool),
    /// Show the right Files sidebar expanded or as its icon rail, or hide it.
    FilesSidebarStyleChanged(FilesSidebarStyle),
    /// Open the application's full profile-routing editor.
    OpenProfiles,
    /// Packages or sign-ins changed: tabs should reload their backend.
    Changed,
    /// Run this Gentle Shell slash command in the active agent pane and
    /// report back through [`super::SettingsView::shell_done`].
    ShellCommand(String),
    /// `gentle-shell upgrade` finished: agent tabs restart on the new version.
    BackendUpdated,
    /// gentle-stream was installed or removed: the title bar's ♪ follows.
    MusicChanged,
    /// Configuration → Emulators' switches changed.
    DevicesChanged(crate::features::setup::devices::Prefs),
    /// An action from the Setup & requirements checklist (sign in, a
    /// terminal command, an install that finished) for the window to carry out.
    Setup(crate::features::onboarding::OnboardingEvent),
}
