//! Live desktop preferences and one display inhibitor shared by all sessions.

use gentle_core::keep_awake::{KeepAwake, Transition};
use gpui_kit::{App, EntityId, Global};

use super::themes;
use crate::platform::keep_awake::Inhibitor;

#[derive(Clone, Copy)]
pub enum Preference {
    KeepScreenAwake,
    ShowGitBranch,
    AutoChatTitle,
}

impl Preference {
    fn key(self) -> &'static str {
        match self {
            Self::KeepScreenAwake => "keepScreenAwake",
            Self::ShowGitBranch => "showGitBranch",
            Self::AutoChatTitle => "autoChatTitles",
        }
    }

    fn default_value(self) -> bool {
        matches!(self, Self::ShowGitBranch | Self::AutoChatTitle)
    }
}

pub struct Preferences {
    keep_screen_awake: bool,
    show_git_branch: bool,
    auto_chat_title: bool,
}

impl Global for Preferences {}

#[derive(Default)]
struct Activity {
    policy: KeepAwake<EntityId>,
    inhibitor: Option<Inhibitor>,
}

impl Global for Activity {}

impl Activity {
    fn apply(&mut self, transition: Option<Transition>) {
        match transition {
            Some(Transition::Acquire) => self.inhibitor = Inhibitor::acquire(),
            Some(Transition::Release) => self.inhibitor = None,
            None => {}
        }
    }
}

/// Workspaces (including additional windows) share the first initialization.
pub fn init(cx: &mut App) {
    if cx.has_global::<Preferences>() {
        return;
    }
    let path = themes::store_path();
    let read = |pref: Preference| {
        path.as_deref()
            .and_then(|path| themes::read_key(path, pref.key()))
            .and_then(|value| value.as_bool())
            .unwrap_or_else(|| pref.default_value())
    };
    let prefs = Preferences {
        keep_screen_awake: read(Preference::KeepScreenAwake),
        show_git_branch: read(Preference::ShowGitBranch),
        auto_chat_title: read(Preference::AutoChatTitle),
    };
    let mut activity = Activity::default();
    activity.policy.set_enabled(prefs.keep_screen_awake);
    cx.set_global(prefs);
    cx.set_global(activity);
    cx.on_app_quit(|cx| {
        let activity = cx.global_mut::<Activity>();
        let transition = activity.policy.shutdown();
        activity.apply(transition);
        async {}
    })
    .detach();
}

pub fn get(pref: Preference, cx: &App) -> bool {
    cx.try_global::<Preferences>().map_or_else(
        || pref.default_value(),
        |prefs| match pref {
            Preference::KeepScreenAwake => prefs.keep_screen_awake,
            Preference::ShowGitBranch => prefs.show_git_branch,
            Preference::AutoChatTitle => prefs.auto_chat_title,
        },
    )
}

pub fn set(pref: Preference, value: bool, cx: &mut App) {
    init(cx);
    let prefs = cx.global_mut::<Preferences>();
    match pref {
        Preference::KeepScreenAwake => {
            prefs.keep_screen_awake = value;
            let activity = cx.global_mut::<Activity>();
            let transition = activity.policy.set_enabled(value);
            activity.apply(transition);
        }
        Preference::ShowGitBranch => prefs.show_git_branch = value,
        Preference::AutoChatTitle => prefs.auto_chat_title = value,
    }
    // Same writer as the other UI preferences; issued in click order.
    if let Some(path) = themes::store_path()
        && let Err(err) = themes::write_key(&path, pref.key(), value.into())
    {
        eprintln!("gentle-shell-gpui: could not save {}: {err}", pref.key());
    }
}

/// Called on the UI thread by all session views, including floating agents.
pub fn set_working(id: EntityId, working: bool, cx: &mut App) {
    if cx.has_global::<Activity>() {
        let activity = cx.global_mut::<Activity>();
        let transition = activity.policy.set_working(id, working);
        activity.apply(transition);
    }
}
