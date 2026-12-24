//! The post-update overlay and its seen-version setting.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gentle_core::whats_new::{
    HOLIDAY_SETTINGS_KEY, Holiday, ReleaseNotes, SETTINGS_KEY, Startup, holiday_on,
    holiday_setting, seen_setting, seen_version, should_remember, startup,
};
use gpui_kit::*;

use crate::features::app_update::CURRENT;
use crate::shared::themes;

mod holiday;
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
    // Unlike release notes, this offer expires if onboarding spans midnight.
    pending_holiday: Option<(Holiday, i64)>,
    health_checked: bool,
    fetch: Fetch,
    /// The local calendar date (year, month, day).
    today: fn() -> (i64, u32, u32),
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
        pending_holiday: None,
        health_checked: false,
        fetch: Arc::new(network::fetch),
        today: local_date,
    });
}

#[cfg(not(windows))]
fn local_date() -> (i64, u32, u32) {
    use crate::features::usage::{local_offset_secs, now_ms};
    use gentle_core::usage::{stats::today, time::civil_from_days};

    civil_from_days(today(now_ms(), local_offset_secs()))
}

/// `local_offset_secs` is always UTC on Windows, so ask the system clock.
#[cfg(windows)]
fn local_date() -> (i64, u32, u32) {
    use windows::Win32::Foundation::SYSTEMTIME;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut SYSTEMTIME);
    }

    let mut now = SYSTEMTIME::default();
    // SAFETY: `now` is a valid, writable SYSTEMTIME for the whole call.
    unsafe { GetLocalTime(&mut now) };
    (now.wYear.into(), now.wMonth.into(), now.wDay.into())
}

/// Record delivery on presentation, never while the startup offer is queued.
/// Manual opens only offer a replay of a greeting already delivered.
fn deliver_holiday(
    path: Option<&Path>,
    automatic: bool,
    today: (i64, u32, u32),
) -> (Option<Holiday>, Option<Holiday>) {
    let Some(event) = holiday_on(today) else {
        return (None, None);
    };
    let kind = Some(event.0);
    let setting = holiday_setting(event);
    let seen = path.and_then(|path| themes::read_key(path, HOLIDAY_SETTINGS_KEY));
    if seen.as_ref() == Some(&setting) {
        return (None, kind);
    }
    if !automatic {
        return (None, None);
    }
    if let Some(path) = path
        && let Err(error) = themes::write_key(path, HOLIDAY_SETTINGS_KEY, setting)
    {
        eprintln!("gentle-shell-gpui: could not save the holiday greeting state: {error}");
    }
    (kind, kind)
}

pub(crate) fn health_checked(cx: &mut App) {
    if cx.has_global::<State>() {
        let state = cx.global_mut::<State>();
        state.health_checked = true;
        // The installed release can span both holidays. Keep any real upgrade
        // request intact, including its range of release notes.
        if state.pending.is_none()
            && let Some(event) = holiday_on((state.today)())
            && let Some(path) = &state.path
            && themes::read_key(path, SETTINGS_KEY)
                .as_ref()
                .and_then(seen_version)
                == Some(state.installed)
            && themes::read_key(path, HOLIDAY_SETTINGS_KEY) != Some(holiday_setting(event))
        {
            state.pending_holiday = Some(event);
        }
    }
}

impl State {
    fn has_offer(&self) -> bool {
        self.pending.is_some()
            || self
                .pending_holiday
                .is_some_and(|event| holiday_on((self.today)()) == Some(event))
    }
}

pub(crate) fn auto_pending(cx: &App) -> bool {
    cx.try_global::<State>()
        .is_some_and(|state| state.health_checked && state.has_offer())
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
        pending_holiday: None,
        health_checked: true,
        fetch: Arc::new(move |_| fetch().map_err(|()| network::Error::Unreachable)),
        // An ordinary day, whenever the tests run.
        today: || (2026, 6, 15),
    });
}

pub(crate) struct WhatsNewView {
    request: Request,
    fetch: Fetch,
    status: Status,
    focus: FocusHandle,
    job: Task<()>,
    /// The greeting on screen; `None` shows the notes.
    holiday: Option<Holiday>,
    /// Whether the greeting's envelope was opened.
    opened: bool,
    /// The greeting the notes offer to play again.
    replay: Option<Holiday>,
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
        let automatic = state.has_offer();
        state.pending_holiday = None;
        let request = state.pending.take().unwrap_or(Request {
            installed: state.installed,
            after: None,
        });
        let path = state.path.clone();
        let (holiday, replay) = deliver_holiday(path.as_deref(), automatic, (state.today)());
        let mut view = Self {
            request,
            fetch: state.fetch.clone(),
            status: Status::Loading,
            focus: cx.focus_handle(),
            job: Task::ready(()),
            holiday,
            opened: false,
            replay,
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

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use gpui_kit::{AppContext as _, Modifiers, VisualTestContext, WindowOptions};
    use serde_json::{Value, json};

    use super::{PathBuf, State, WhatsNewView, inject};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "osdy-holiday-{}-{}",
                std::process::id(),
                crate::features::usage::now_ms()
            ));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn settings(&self) -> PathBuf {
            self.0.join("settings.json")
        }

        fn read(&self) -> Value {
            serde_json::from_slice(&std::fs::read(self.settings()).unwrap()).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Simulate a launch, then open notes manually if startup has no offer.
    /// `after` is the previous version, or `None` when there was no upgrade.
    fn launch(
        scratch: &Scratch,
        after: Option<&str>,
        today: fn() -> (i64, u32, u32),
        cx: &mut TestAppContext,
    ) -> VisualTestContext {
        let handle = cx.update(|cx| {
            inject(scratch.settings(), "2.4.0", after, || Ok(Vec::new()), cx);
            cx.global_mut::<State>().today = today;
            super::health_checked(cx);
            let (handle, _) = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let view = cx.new(|cx| WhatsNewView::new(window, cx));
                cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
            })
            .unwrap();
            handle
        });
        let cx = VisualTestContext::from_window(handle, cx);
        cx.run_until_parked();
        cx
    }

    fn click(selector: &'static str, cx: &mut VisualTestContext) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is on screen"));
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn an_upgrade_delivers_each_holiday_once_and_the_notes_replay_it(cx: &mut TestAppContext) {
        let scratch = Scratch::new();
        std::fs::write(scratch.settings(), json!({"unrelated": true}).to_string()).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            cx.set_reduce_motion(true);
        });

        // Opening the notes by hand delivers nothing, and offers no replay.
        let mut manual = launch(&scratch, None, || (2026, 12, 24), cx);
        assert!(manual.debug_bounds("whats-new-screen").is_some());
        assert!(manual.debug_bounds("holiday-open").is_none());
        assert!(manual.debug_bounds("holiday-replay").is_none());
        assert_eq!(scratch.read(), json!({"unrelated": true}));

        // An upgrade does, and records it before anything is closed.
        let mut upgrade = launch(&scratch, Some("2.3.0"), || (2026, 12, 24), cx);
        assert!(upgrade.debug_bounds("whats-new-screen").is_none());
        assert_eq!(
            scratch.read(),
            json!({"unrelated": true, "holidayGreeting": {"seen": "christmas-2026"}})
        );
        click("holiday-open", &mut upgrade);
        click("holiday-notes", &mut upgrade);
        assert!(upgrade.debug_bounds("whats-new-screen").is_some());
        click("holiday-replay", &mut upgrade);
        assert!(upgrade.debug_bounds("whats-new-screen").is_none());
        assert!(
            upgrade.debug_bounds("holiday-open").is_some(),
            "sealed again"
        );

        // Later launches the same Christmas, upgraded or not, only replay it.
        for after in [Some("2.3.1"), None] {
            let mut again = launch(&scratch, after, || (2026, 12, 25), cx);
            assert!(again.debug_bounds("whats-new-screen").is_some());
            click("holiday-replay", &mut again);
            assert!(again.debug_bounds("holiday-open").is_some());
        }

        // After it, no replay; New Year is a delivery of its own, once.
        let mut between = launch(&scratch, Some("2.3.1"), || (2026, 12, 26), cx);
        assert!(between.debug_bounds("whats-new-screen").is_some());
        assert!(between.debug_bounds("holiday-replay").is_none());
        // The same installed version delivers New Year without another upgrade.
        super::mark_seen(&scratch.settings(), "2.4.0");
        let mut eve = launch(&scratch, None, || (2026, 12, 31), cx);
        assert!(eve.debug_bounds("holiday-open").is_some());
        for today in [|| (2026, 12, 31), || (2027, 1, 1), || (2027, 1, 2)] {
            cx.update(|cx| {
                inject(scratch.settings(), "2.4.0", None, || Ok(Vec::new()), cx);
                cx.global_mut::<State>().today = today;
                super::health_checked(cx);
                assert!(!super::auto_pending(cx));
            });
        }
        let mut later = launch(&scratch, None, || (2026, 12, 31), cx);
        assert!(later.debug_bounds("whats-new-screen").is_some());
        click("holiday-replay", &mut later);
        assert!(later.debug_bounds("holiday-open").is_some());
        let mut day = launch(&scratch, None, || (2027, 1, 1), cx);
        assert!(day.debug_bounds("whats-new-screen").is_some());
        assert!(day.debug_bounds("holiday-replay").is_some());

        // Onboarding can defer a same-version offer past the end of Christmas.
        let before = scratch.read();
        cx.update(|cx| {
            inject(scratch.settings(), "2.4.0", None, || Ok(Vec::new()), cx);
            cx.global_mut::<State>().today = || (2027, 12, 25);
            super::health_checked(cx);
            assert!(super::auto_pending(cx));
            cx.global_mut::<State>().today = || (2027, 12, 26);
            assert!(
                !super::auto_pending(cx),
                "expired holiday must not open notes"
            );
        });
        assert_eq!(scratch.read(), before);
    }
}
