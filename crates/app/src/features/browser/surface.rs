//! A web page drawn by the system's web view where GPUI lays this element
//! out. The browser card puts one in its body, the device panel one per
//! device tab and generative UI one per expanded HTML surface (sandboxed).
//! The native view sits above everything GPUI draws, so it hides while a
//! screen or a dialog covers the window, and it only exists while the
//! surface is shown: a hidden page costs no web process.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gentle_core::browser::Profile;
use gentle_core::workspaces::layout::{BrowserFrame, exposed_browser_frame};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{NativeFailure, PUMP_EVERY, PUMP_IDLE, Sandbox, chrome, native, page_background};
use crate::shared::ui;

thread_local! {
    /// The GTK pump every live native view shares (see [`shared_pump`]).
    static PUMP: RefCell<Weak<Task<()>>> = const { RefCell::new(Weak::new()) };
}

/// A share of the one GTK pump: the first live view starts it, dropping the
/// last share stops it. One loop serves every view, so its cost doesn't
/// grow with the cards and device tabs open.
fn shared_pump(cx: &App) -> Rc<Task<()>> {
    PUMP.with(|pump| {
        if let Some(task) = pump.borrow().upgrade() {
            return task;
        }
        let task = Rc::new(cx.spawn(async move |cx| {
            loop {
                let every = if cx.update(|cx| cx.active_window().is_some()) {
                    PUMP_EVERY
                } else {
                    PUMP_IDLE
                };
                cx.background_executor().timer(every).await;
                crate::shared::diagnostics::tick();
                native::pump();
            }
        }));
        *pump.borrow_mut() = Rc::downgrade(&task);
        task
    })
}

pub struct WebSurface {
    url: String,
    /// Runs before the page's own scripts, on every load.
    script: Option<String>,
    /// Set for a page the app serves itself, locked down (see [`Sandbox`]).
    sandbox: Option<Sandbox>,
    /// Where the page keeps its cookies and storage.
    profile: Profile,
    /// An agent drives it: out of sight it keeps its native view (and its
    /// page) instead of dropping them.
    live: bool,
    /// A screen covers the window: the native view must not show over it.
    covered: bool,
    /// The workspace's bottom-right responsive card, measured after layout.
    dock_overlay: Option<BrowserFrame>,
    /// Unclipped layout bounds, also available when GPUI reuses a cached pane.
    layout_bounds: Option<Bounds<Pixels>>,
    manual_placement_epoch: u64,
    manual_clipped: bool,
    #[cfg(all(test, unix))]
    pub(in crate::features) manual_fixture: Option<Rc<RefCell<super::manual::Fixture>>>,
    /// Not on screen (the card is in the tray, the tab isn't active): no
    /// native view exists, unless it is live.
    hidden: bool,
    /// The native web view, created after the surface is first laid out.
    view: Option<native::NativeView>,
    external: Option<chrome::Chrome>,
    /// The view is being built (see `place`).
    creating: bool,
    host: Option<AnyWindowHandle>,
    build_epoch: u64,
    failed: Option<NativeFailure>,
    /// This view's share of the GTK pump while a native view exists (Linux).
    _pump: Option<Rc<Task<()>>>,
    /// Re-places the view when the window moves (Windows hosts it in a popup
    /// positioned in screen coordinates).
    _window_moves: Option<Subscription>,
    /// New-window requests (`target="_blank"`) load here; see
    /// [`Self::follow_popups`].
    popups: Option<(super::Popups, Task<()>)>,
    /// Where Esc the page didn't use goes; see [`Self::relay_escape`].
    escapes: Option<super::Escapes>,
    /// Browser tabs keep the address reached by native links and redirects.
    page_loads: Option<(async_channel::Sender<String>, Task<()>)>,
}

/// The size a page out of sight is laid out at (an agent's parked page).
const PARKED: (f32, f32) = (1280., 800.);

impl WebSurface {
    pub fn new(url: String, script: Option<String>) -> Self {
        Self {
            url,
            script,
            sandbox: None,
            profile: Profile::Shared,
            live: false,
            covered: false,
            dock_overlay: None,
            layout_bounds: None,
            manual_placement_epoch: 0,
            manual_clipped: true,
            #[cfg(all(test, unix))]
            manual_fixture: None,
            hidden: false,
            view: None,
            external: None,
            creating: false,
            host: None,
            build_epoch: 0,
            failed: None,
            _pump: None,
            _window_moves: None,
            popups: None,
            escapes: None,
            page_loads: None,
        }
    }

    /// Load what the page asks to open in a new window (`target="_blank"`,
    /// `window.open`) here instead: a browser card has no other window, and
    /// an agent following a link must land somewhere it can see. Takes
    /// effect on the next native view.
    pub fn follow_popups(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = async_channel::bounded::<String>(8);
        let task = cx.spawn(async move |this, cx| {
            while let Ok(url) = rx.recv().await {
                if this.update(cx, |s, cx| s.load(url, cx)).is_err() {
                    return;
                }
            }
        });
        self.popups = Some((tx, task));
    }

    pub(in crate::features) fn url(&self) -> &str {
        &self.url
    }

    pub(super) fn follow_navigation(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = async_channel::bounded(1);
        let task = Self::watch_navigation(rx, cx);
        self.page_loads = Some((tx, task));
    }

    fn watch_navigation(rx: async_channel::Receiver<String>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Ok(url) = rx.recv().await {
                if this
                    .update(cx, |surface, cx| {
                        if surface.url != url {
                            surface.url = url;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
    }

    pub(super) fn set_external(
        &mut self,
        browser: chrome::Chrome,
        navigation: (
            async_channel::Sender<String>,
            async_channel::Receiver<String>,
        ),
        cx: &mut Context<Self>,
    ) {
        self.invalidate_manual_placement();
        self.layout_bounds = None;
        self.view = None;
        self._pump = None;
        self.failed = None;
        // Navigation events only relay later loads: start at the attached page.
        self.url = browser.url.clone();
        self.external = Some(browser);
        self.page_loads = Some((navigation.0, Self::watch_navigation(navigation.1, cx)));
        cx.notify();
    }

    #[cfg(test)]
    pub(in crate::features) fn test_external(&mut self, cx: &mut Context<Self>) {
        let navigation = async_channel::bounded(1);
        self.set_external(
            chrome::Chrome::test_browser(navigation.0.clone(), gentle_core::web::BLANK_PAGE),
            navigation,
            cx,
        );
    }

    pub(in crate::features) fn external_page(&self) -> Option<&chrome::Page> {
        self.external.as_ref().map(|browser| &browser.page)
    }

    pub(in crate::features) fn close_external(&mut self) -> Option<async_channel::Receiver<()>> {
        self.external.as_mut().and_then(chrome::Chrome::close)
    }

    /// Send Esc the page didn't use to `escapes` (the browser card restores
    /// itself): the web view keeps the keyboard, so it never reaches the
    /// app otherwise. Takes effect on the next native view.
    pub fn relay_escape(&mut self, escapes: super::Escapes) {
        self.escapes = Some(escapes);
    }

    /// The page has the keyboard (it was clicked).
    pub fn has_keyboard(&self) -> bool {
        self.view.as_ref().is_some_and(|view| view.has_keyboard())
    }

    /// An isolated page served by `sandbox`, starting at `url` (one of its
    /// [`super::sandbox_url`]s).
    pub fn sandboxed(url: String, sandbox: Sandbox) -> Self {
        Self {
            sandbox: Some(sandbox),
            ..Self::new(url, None)
        }
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Keep the page's data in `profile`: a different one starts the page
    /// again in that store.
    pub fn set_profile(&mut self, profile: Profile, cx: &mut Context<Self>) {
        if self.external.is_none() && self.profile != profile {
            self.profile = profile;
            self.invalidate_manual_placement();
            self.view = None;
            self._pump = None;
            self.failed = None;
            cx.notify();
        }
    }

    /// While live, hiding keeps the page running out of sight.
    pub fn set_live(&mut self, live: bool, cx: &mut Context<Self>) {
        self.live = live;
        if !live && self.hidden {
            self.hide(cx);
        }
    }

    /// The native or external page is available.
    pub fn is_running(&self) -> bool {
        self.external_page()
            .map_or_else(|| self.view.is_some(), |page| !page.is_closed())
    }

    /// Keep this surface's identity and profile, but rebuild the native child
    /// in the destination. A queued build and its relays belong to the old host.
    pub(super) fn move_to_host(&mut self, host: AnyWindowHandle, cx: &mut Context<Self>) {
        if let Some(url) = self.view.as_ref().and_then(native::NativeView::url)
            && super::tab::allowed_address(&url)
            && (url != gentle_core::web::BLANK_PAGE || self.url == url)
        {
            self.url = url;
        }
        self.host = Some(host);
        self.build_epoch = self.build_epoch.wrapping_add(1);
        self.creating = false;
        self.view = None;
        self._pump = None;
        self._window_moves = None;
        self.failed = None;
        self.layout_bounds = None;
        self.dock_overlay = None;
        self.invalidate_manual_placement();
        if self.popups.is_some() {
            self.follow_popups(cx);
        }
        if self.page_loads.is_some() && self.external.is_none() {
            self.follow_navigation(cx);
        }
        cx.notify();
    }

    pub(super) fn host_window(&self) -> Option<AnyWindowHandle> {
        self.host
    }

    fn belongs_to(&self, window: &Window) -> bool {
        self.host.is_none_or(|host| host == window.window_handle())
    }

    /// Make sure the page runs, even out of sight (an agent drives it): a
    /// view is built at [`PARKED`] size when none exists.
    pub fn ensure_running(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.belongs_to(window)
            || self.external.is_some()
            || self.view.is_some()
            || self.creating
            || self.failed.is_some()
        {
            return;
        }
        let (w, h) = PARKED;
        self.build(
            Bounds::new(point(px(0.), px(0.)), size(px(w), px(h))),
            false,
            window,
            cx,
        );
    }

    /// Why the page can't run, if it can't.
    pub fn failure(&self) -> Option<String> {
        self.failed
            .as_ref()
            .map(|error| error.render_in(gentle_core::i18n::Language::English))
    }

    /// Run `script`; `done` gets its value as JSON text or an evaluation error.
    /// False when no view runs.
    pub fn evaluate_with(
        &self,
        script: &str,
        done: impl Fn(Result<String, String>) + Send + 'static,
    ) -> bool {
        if let Some(page) = self.external_page().cloned() {
            let script = script.to_owned();
            smol::spawn(async move {
                let result = page.evaluate(&script).await;
                done(result);
            })
            .detach();
            return true;
        }
        match &self.view {
            Some(view) => {
                view.evaluate_with(script, move |value| done(Ok(value)));
                true
            }
            None => false,
        }
    }

    pub(in crate::features) fn manual_browser_error(&self) -> Option<serde_json::Value> {
        use gentle_core::browser::error;
        match self.external_page() {
            Some(page) if page.is_closed() => Some(error("closed", chrome::CLOSED)),
            Some(_) => None,
            #[cfg(all(test, unix))]
            None if self.manual_fixture.is_some() => None,
            None => Some(error(
                "unsupported",
                "Use Generate manual to open an external browser for this tab.",
            )),
        }
    }

    pub(in crate::features) fn manual_placement(
        &self,
        window: &Window,
    ) -> Option<super::manual::Placement> {
        if let Some(page) = self.external_page() {
            return (!page.is_closed())
                .then_some(super::manual::Placement::External(page.identity()));
        }
        if self.hidden || self.covered {
            return None;
        }
        #[cfg(all(test, unix))]
        if self.manual_fixture.is_some() {
            return Some(super::manual::Placement::Native {
                epoch: self.manual_placement_epoch,
                frame: [0., 0., 400., 200.],
            });
        }
        let bounds = self.layout_bounds?;
        let viewport = window.viewport_size();
        if self.manual_clipped
            || bounds.size.width <= px(0.)
            || bounds.size.height <= px(0.)
            || bounds.left() < px(0.)
            || bounds.top() < px(0.)
            || bounds.right() > viewport.width
            || bounds.bottom() > viewport.height
            || exposed_browser_frame(browser_frame(bounds), self.dock_overlay)
                != Some(browser_frame(bounds))
        {
            return None;
        }
        let frame = self.view.as_ref()?.manual_frame(window, bounds)?;
        (frame.iter().all(|v| v.is_finite()) && frame[2] > 0. && frame[3] > 0.).then_some(
            super::manual::Placement::Native {
                epoch: self.manual_placement_epoch,
                frame,
            },
        )
    }

    fn invalidate_manual_placement(&mut self) {
        self.manual_placement_epoch = self.manual_placement_epoch.wrapping_add(1);
    }

    /// A PNG of the page; false when no view runs.
    pub fn screenshot(&self, done: super::Shot) -> bool {
        if let Some(page) = self.external_page().cloned() {
            smol::spawn(async move {
                let result = match page
                    .evaluate(gentle_core::manual_browser::SETTLE_ANIMATIONS)
                    .await
                {
                    Ok(_) => page.screenshot().await,
                    Err(message) => Err(message),
                };
                done(result);
            })
            .detach();
            return true;
        }
        match &self.view {
            Some(view) => {
                view.screenshot(done);
                true
            }
            None => false,
        }
    }

    /// Forget the profile's website data (signs the page out).
    pub fn clear_data(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.view {
            view.clear_data();
            view.reload();
        }
        cx.notify();
    }

    /// Run `script` in the page, if its view exists (nothing otherwise: a
    /// view built later loads the page afresh).
    pub fn evaluate(&self, script: &str) {
        if let Some(view) = &self.view {
            view.evaluate(script);
        }
    }

    /// Show `url`, or reload when it is already showing.
    pub fn navigate(&mut self, url: String, cx: &mut Context<Self>) {
        if url == self.url {
            self.reload(cx);
        } else {
            self.load(url, cx);
        }
    }

    /// Load `url` even when it is the address showing (an agent's `goto`
    /// after a form posted there, a link opening in a new window): a
    /// fresh GET, not a reload.
    pub fn load(&mut self, url: String, cx: &mut Context<Self>) {
        if let Some(page) = self.external_page().cloned() {
            smol::spawn(async move {
                let _ = page.navigate(&url).await;
            })
            .detach();
            return;
        }
        if let Some(view) = &self.view {
            view.load_url(&url);
        }
        self.url = url;
        cx.notify();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.external_page().cloned() {
            smol::spawn(async move {
                let _ = page.reload().await;
            })
            .detach();
            return;
        }
        if let Some(view) = &self.view {
            view.reload();
        }
        cx.notify();
    }

    /// Something opened or closed over the page (a screen, a dialog), or
    /// its element stopped being drawn (another tab). Covering hides the
    /// native view right away, without waiting for a frame that may never
    /// draw this element; uncovering shows it at the next placement.
    pub fn set_covered(&mut self, covered: bool, cx: &mut Context<Self>) {
        if self.covered != covered {
            self.covered = covered;
            self.invalidate_manual_placement();
            if covered && let Some(view) = &mut self.view {
                view.conceal();
            }
            cx.notify();
        }
    }

    /// Reposition a workspace Browser page even if its pane was reused from
    /// the render cache. Overlay changes only place the existing native view.
    pub(crate) fn set_dock_overlay(
        &mut self,
        bounds: Option<Bounds<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.belongs_to(window) {
            return;
        }
        let overlay = bounds.map(browser_frame);
        if self.dock_overlay != overlay {
            self.dock_overlay = overlay;
            self.invalidate_manual_placement();
            if let Some(bounds) = self.layout_bounds
                && self.view.is_some()
                && !self.covered
            {
                self.place(bounds, window, cx);
            }
        }
    }

    /// Off screen: drop the native view, and the web process behind it,
    /// unless an agent drives the page (then it only hides). Showing it again
    /// builds a fresh view on the current URL.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        if !self.hidden || self.layout_bounds.is_some() {
            self.invalidate_manual_placement();
        }
        self.hidden = true;
        self.layout_bounds = None;
        if self.live {
            if let Some(view) = &mut self.view {
                view.conceal();
            }
        } else {
            self.view = None;
            self._pump = None;
        }
        cx.notify();
    }

    pub fn show(&mut self, cx: &mut Context<Self>) {
        self.hidden = false;
        cx.notify();
    }

    /// Place the native view over this element. The first call builds it in
    /// a task instead: that runs outside GPUI's update, which matters because
    /// WebView2 pumps the thread's messages while it starts and GPUI's window
    /// procedure would re-enter a borrowed window and abort the app.
    fn place(&mut self, bounds: Bounds<Pixels>, window: &Window, cx: &mut Context<Self>) {
        if !self.belongs_to(window)
            || self.external.is_some()
            || self.failed.is_some()
            || self.creating
            || self.hidden
        {
            return;
        }
        if self.layout_bounds != Some(bounds) {
            self.invalidate_manual_placement();
        }
        self.layout_bounds = Some(bounds);
        if let Some(view) = &mut self.view {
            if self.covered || self.dock_overlay.is_none() {
                view.place(window, bounds, !self.covered);
            } else if let Some(frame) =
                exposed_browser_frame(browser_frame(bounds), self.dock_overlay)
            {
                let clipped = Bounds::new(
                    point(px(frame.left), px(frame.top)),
                    size(px(frame.right - frame.left), px(frame.bottom - frame.top)),
                );
                view.place(window, clipped, true);
            } else {
                view.place(window, bounds, false);
            }
            return;
        }
        self.build(bounds, true, window, cx);
    }

    /// Build the native view in a task, then place it at `bounds` (shown when
    /// `shown`, the next frame places a shown one anyway).
    fn build(
        &mut self,
        bounds: Bounds<Pixels>,
        shown: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let host = match native::host(window) {
            Ok(host) => host,
            Err(error) => {
                self.failed = Some(error);
                cx.notify();
                return;
            }
        };
        self.creating = true;
        let url = self.url.clone();
        let script = self.script.clone();
        let sandbox = self.sandbox.clone();
        let profile = self.profile.clone();
        let relays = super::Relays {
            popups: self.popups.as_ref().map(|(tx, _)| tx.clone()),
            escapes: self.escapes.clone(),
            page_loads: self.page_loads.as_ref().map(|(tx, _)| tx.clone()),
        };
        let background = page_background();
        let handle = window.window_handle();
        let epoch = self.build_epoch;
        cx.spawn(async move |this, cx| {
            if !matches!(
                this.update(cx, |surface, _| surface.build_epoch == epoch),
                Ok(true)
            ) || !cx.update(|cx| cx.windows().contains(&handle))
            {
                return;
            }
            let view = native::NativeView::new(
                host,
                &url,
                background,
                script.as_deref(),
                sandbox.as_ref(),
                &profile,
                relays,
            );
            // A surface dropped meanwhile drops the view, and its popup with
            // it; one hidden meanwhile (and not driven) drops it right here.
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |surface, cx| {
                    if surface.build_epoch != epoch {
                        return;
                    }
                    surface.creating = false;
                    if surface.external.is_some() || (surface.hidden && !surface.live) {
                        return;
                    }
                    match view {
                        Ok(mut view) => {
                            // The page moved on while the view was starting.
                            if surface.url != url {
                                view.load_url(&surface.url);
                            }
                            // A parked page gets its size right away; a shown
                            // one is placed by the next frame.
                            if !shown {
                                view.place(window, bounds, false);
                            }
                            surface.view = Some(view);
                            // GTK's loop only needs pumping while a view
                            // exists; `hide` drops the pump with the view.
                            if native::NEEDS_PUMP {
                                surface._pump = Some(shared_pump(cx));
                            }
                        }
                        Err(error) => surface.failed = Some(error),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}

fn browser_frame(bounds: Bounds<Pixels>) -> BrowserFrame {
    BrowserFrame {
        left: bounds.left().as_f32(),
        top: bounds.top().as_f32(),
        right: bounds.right().as_f32(),
        bottom: bounds.bottom().as_f32(),
    }
}

impl Render for WebSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.belongs_to(window) && self._window_moves.is_none() {
            self._window_moves = Some(cx.observe_window_bounds(window, |this, _, cx| {
                this.invalidate_manual_placement();
                cx.notify();
            }));
        }
        let this = cx.entity();
        let note = self.failed.as_ref().map(NativeFailure::render);
        div()
            .size_full()
            .relative()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let clip = window.content_mask().bounds;
                        let clipped = bounds.left() < clip.left()
                            || bounds.top() < clip.top()
                            || bounds.right() > clip.right()
                            || bounds.bottom() > clip.bottom();
                        this.update(cx, |surface, cx| {
                            if surface.manual_clipped != clipped {
                                surface.manual_clipped = clipped;
                                surface.invalidate_manual_placement();
                            }
                            surface.place(bounds, window, cx);
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .when_some(note, |d, note| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p_4()
                        .text_size(rems(12. / 16.))
                        .text_color(ui::muted())
                        .child(note),
                )
            })
    }
}
