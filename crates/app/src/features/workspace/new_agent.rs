//! A newly created workspace opens with an agent tab unless Configuration
//! turned it off (`newWorkspaceAgent` in the app's `settings.json`).
//! Restored workspaces and ones emptied on purpose are left as they are.

use gentle_core::workspaces::{NEW_WORKSPACE_AGENT_KEY, new_workspace_agent_from_json};
use serde_json::Value;

use super::*;
use crate::shared::themes;

/// The choice in force.
pub(super) struct Choice(pub(super) bool);

impl Global for Choice {}

/// Read the saved choice.
pub fn init(cx: &mut App) {
    let saved = themes::store_path()
        .and_then(|path| themes::read_key(&path, NEW_WORKSPACE_AGENT_KEY))
        .is_none_or(|value| new_workspace_agent_from_json(&value));
    cx.set_global(Choice(saved));
}

pub fn enabled(cx: &App) -> bool {
    cx.try_global::<Choice>().is_none_or(|choice| choice.0)
}

/// Choose and save, at once like `last_tab::set_choice`.
pub fn set_enabled(enabled: bool, cx: &mut App) {
    cx.set_global(Choice(enabled));
    let Some(path) = themes::store_path() else {
        return;
    };
    if let Err(err) = themes::write_key(&path, NEW_WORKSPACE_AGENT_KEY, Value::from(enabled)) {
        eprintln!("gentle-shell-gpui: could not save whether new workspaces open an agent: {err}");
    }
}

impl Workspace {
    /// The current workspace was just created: open its agent tab when
    /// chosen and nothing else (a prompt's agent, a terminal) opened yet.
    pub(super) fn open_default_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.current_space() else {
            return;
        };
        if !enabled(cx) || !space.tabs.is_empty() {
            return;
        }
        let root = space.root.clone();
        self.open_tab(PaneKind::Agent, root, None, None, window, cx);
    }
}
