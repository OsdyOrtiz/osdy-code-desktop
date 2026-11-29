//! Workspace presentation of the same page and controls a browser card uses.

use std::path::PathBuf;

use gentle_core::web::BLANK_PAGE;
use gentle_core::web_browsers::is_web_url;

use super::*;
use crate::features::workspaces::SavedBrowser;
use crate::shared::pane::PaneId;

pub struct BrowserTabChanged;

pub struct BrowserView {
    panel: Entity<BrowserPanel>,
    shown: bool,
    _observe: Subscription,
}

impl EventEmitter<BrowserTabChanged> for BrowserView {}

impl BrowserView {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let panel = cx.new(|cx| {
            let mut panel = BrowserPanel::new(BLANK_PAGE.into(), None, cx);
            panel.set_repository(Some(root.display().to_string()));
            panel.tab_address = Some(Address::new(window, cx));
            panel.surface.update(cx, |surface, cx| {
                surface.follow_navigation(cx);
                surface.hide(cx);
            });
            cx.observe(&panel.surface, |panel, surface, cx| {
                panel.set_url(surface.read(cx).url().into(), cx);
            })
            .detach();
            panel
        });
        let mut last = Self::snapshot_panel(panel.read(cx), cx);
        let observe = cx.observe(&panel, move |_, panel, cx| {
            let current = Self::snapshot_panel(panel.read(cx), cx);
            if current != last {
                last = current;
                cx.emit(BrowserTabChanged);
            }
        });
        Self {
            panel,
            shown: false,
            _observe: observe,
        }
    }

    pub fn title(&self, cx: &App) -> SharedString {
        self.panel.read(cx).title().into()
    }

    pub fn tab_name(id: PaneId) -> String {
        format!("tab-{id}")
    }

    pub fn panel(&self) -> &Entity<BrowserPanel> {
        &self.panel
    }

    pub fn set_shown(&mut self, shown: bool, covered: bool, cx: &mut Context<Self>) {
        self.panel.update(cx, |panel, cx| {
            panel.set_covered(covered, cx);
            if self.shown != shown {
                if shown {
                    panel.show(cx);
                } else {
                    panel.hide(cx);
                }
            }
        });
        self.shown = shown;
    }

    fn snapshot_panel(panel: &BrowserPanel, cx: &App) -> SavedBrowser {
        SavedBrowser {
            url: panel.url().to_string(),
            profile: panel.profile(cx).key(),
        }
    }

    pub fn snapshot(&self, cx: &App) -> SavedBrowser {
        Self::snapshot_panel(self.panel.read(cx), cx)
    }

    pub fn restore(&mut self, saved: &SavedBrowser, cx: &mut Context<Self>) {
        self.panel.update(cx, |panel, cx| {
            panel.set_profile(Profile::parse(&saved.profile), cx);
            if allowed_address(&saved.url) {
                panel.navigate(saved.url.clone(), None, cx);
            }
        });
    }
}

impl Focusable for BrowserView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.panel.read(cx).focus.clone()
    }
}

impl Render for BrowserView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.panel.clone()
    }
}

pub(super) fn allowed_address(url: &str) -> bool {
    url == BLANK_PAGE || is_web_url(url)
}

pub(super) struct Address {
    input: Entity<InputState>,
    displayed: String,
    _enter: Subscription,
}

impl Address {
    pub(super) fn new(window: &mut Window, cx: &mut Context<BrowserPanel>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let enter = cx.subscribe_in(&input, window, |panel, input, event, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                let value = input.read(cx).value();
                let url = value.trim();
                if allowed_address(url) {
                    panel.navigate(url.to_string(), None, cx);
                }
            }
        });
        Self {
            input,
            displayed: String::new(),
            _enter: enter,
        }
    }

    pub(super) fn element(&self) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .child(Input::new(&self.input).appearance(false).small())
            .into_any_element()
    }

    pub(super) fn sync(&mut self, url: &str, window: &mut Window, cx: &mut App) {
        if self.displayed != url {
            self.displayed = url.into();
            self.input
                .update(cx, |input, cx| input.set_value(url, window, cx));
        }
    }
}
