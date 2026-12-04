//! The post-update overlay and its seen-version setting.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gentle_core::whats_new::{
    ReleaseNotes, SETTINGS_KEY, Startup, seen_setting, seen_version, should_remember, startup,
};
use gpui_kit::*;

use crate::features::app_update::CURRENT;
use crate::shared::themes;

mod network;
mod view;

#[derive(Clone)]
struct Request {
    installed: &'static str,
    after: Option<String>,
}

type Fetch = Arc<dyn Fn(&Request) -> Result<Vec<ReleaseNotes>, network::Error> + Send + Sync>;

/// This app owns one workspace window. Keep its pending startup offer independent
/// of the view, so other overlays can take precedence without discarding it.
pub(crate) struct State {
    path: Option<PathBuf>,
    installed: &'static str,
    pending: Option<Request>,
    health_checked: bool,
    fetch: Fetch,
}

impl Global for State {}

pub(crate) fn init(onboarded: bool, cx: &mut App) {
    let path = themes::store_path();
    let setting = path
        .as_ref()
        .and_then(|path| themes::read_key(path, SETTINGS_KEY));
    let pending = match startup(onboarded, setting.as_ref().and_then(seen_version), CURRENT) {
        Startup::Quiet => None,
        Startup::Remember => {
            if let Some(path) = &path {
                mark_seen(path, CURRENT);
            }
            None
        }
        Startup::Show { after } => Some(Request {
            installed: CURRENT,
            after: after.map(str::to_owned),
        }),
    };
    cx.set_global(State {
        path,
        installed: CURRENT,
        pending,
        health_checked: false,
        fetch: Arc::new(network::fetch),
    });
}

pub(crate) fn health_checked(cx: &mut App) {
    if cx.has_global::<State>() {
        cx.global_mut::<State>().health_checked = true;
    }
}

pub(crate) fn auto_pending(cx: &App) -> bool {
    cx.try_global::<State>()
        .is_some_and(|state| state.health_checked && state.pending.is_some())
}

fn mark_seen(path: &Path, installed: &str) {
    let setting = themes::read_key(path, SETTINGS_KEY);
    if should_remember(setting.as_ref().and_then(seen_version), installed)
        && let Err(error) = themes::write_key(path, SETTINGS_KEY, seen_setting(installed))
    {
        eprintln!("gentle-shell-gpui: could not save What's new state: {error}");
    }
}

#[cfg(test)]
pub(crate) fn inject(
    path: PathBuf,
    installed: &'static str,
    after: Option<&str>,
    fetch: impl Fn() -> Result<Vec<ReleaseNotes>, ()> + Send + Sync + 'static,
    cx: &mut App,
) {
    let pending = after.map(|after| Request {
        installed,
        after: Some(after.to_owned()),
    });
    cx.set_global(State {
        path: Some(path),
        installed,
        pending,
        health_checked: true,
        fetch: Arc::new(move |_| fetch().map_err(|()| network::Error::Unreachable)),
    });
}

pub(crate) struct WhatsNewView {
    request: Request,
    fetch: Fetch,
    status: Status,
    focus: FocusHandle,
    job: Task<()>,
}

pub(crate) struct Close;
impl EventEmitter<Close> for WhatsNewView {}

enum Status {
    Loading,
    Loaded(Vec<ReleaseNotes>),
    Failed(network::Error),
}

impl WhatsNewView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.global_mut::<State>();
        let request = state.pending.take().unwrap_or(Request {
            installed: state.installed,
            after: None,
        });
        let path = state.path.clone();
        let mut view = Self {
            request,
            fetch: state.fetch.clone(),
            status: Status::Loading,
            focus: cx.focus_handle(),
            job: Task::ready(()),
        };
        // Escape, the close button, or another screen replacing this one all
        // release the entity. Loading or a failed fetch still counts as seen.
        if let Some(path) = path {
            cx.on_release(move |this, _| mark_seen(&path, this.request.installed))
                .detach();
        }
        view.focus.focus(window, cx);
        view.reload(cx);
        view
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.status = Status::Loading;
        let request = self.request.clone();
        let fetch = self.fetch.clone();
        self.job = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut releases = fetch(&request)?;
                    for release in &mut releases {
                        release.body = gentle_core::markdown::literal_html(&release.body);
                    }
                    Ok(releases)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.status = match result {
                    Ok(releases) => Status::Loaded(releases),
                    Err(error) => Status::Failed(error),
                };
                cx.notify();
            });
        });
        cx.notify();
    }
}
