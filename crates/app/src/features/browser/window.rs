//! Desktop host for a browser card or tab's native page. The workspace still
//! owns the panel, its browser identity, and the tab's chat and manual editor.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::BrowserPanel;
use crate::shared::{i18n::t, ui};

pub(super) struct BrowserWindow {
    panel: WeakEntity<BrowserPanel>,
    ready: bool,
    _changes: Subscription,
    _panel_released: Subscription,
    _home_closed: Subscription,
}

impl BrowserWindow {
    pub(super) fn open(
        panel: Entity<BrowserPanel>,
        title: String,
        home: AnyWindowHandle,
        cx: &mut App,
    ) -> anyhow::Result<AnyWindowHandle> {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size(px(920.), px(680.)), cx)),
            window_min_size: Some(size(px(400.), px(280.))),
            kind: WindowKind::PopUp,
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(12.), px(13.))),
            }),
            focus: true,
            show: true,
            is_movable: true,
            is_resizable: true,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Opaque,
            app_id: Some("io.github.osdyortiz.osdy-code-desktop".into()),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let popup = window.window_handle();
            let closing = panel.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = closing.update(cx, |panel, cx| panel.dock(cx));
                true
            });
            cx.new(|cx: &mut Context<Self>| {
                let released =
                    cx.observe_release_in(&panel, window, move |_, panel, window, cx| {
                        // Drop the native child before destroying its host.
                        panel
                            .surface
                            .update(cx, |surface, cx| surface.move_to_host(home, cx));
                        window.remove_window();
                    });
                let closing = panel.downgrade();
                let home_closed = cx.on_window_closed(move |cx, closed| {
                    if closed == home.window_id() {
                        let _ = closing.update(cx, |panel, cx| panel.dock(cx));
                        let _ = popup.update(cx, |_, window, _| window.remove_window());
                    }
                });
                BrowserWindow {
                    panel: panel.downgrade(),
                    // GPUI draws once during open_window, while the panel
                    // still has the update that requested this window.
                    ready: false,
                    _changes: cx.observe(&panel, |this, _, cx| {
                        this.ready = true;
                        cx.notify();
                    }),
                    _panel_released: released,
                    _home_closed: home_closed,
                }
            })
        })
        .map(|(handle, _)| handle)
    }
}

impl Render for BrowserWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel.clone();
        let content = self
            .ready
            .then(|| {
                panel
                    .update(cx, |panel, cx| panel.detached_content(cx))
                    .ok()
            })
            .flatten();
        let lights = if cfg!(target_os = "macos") { 72. } else { 12. };
        v_flex()
            .size_full()
            .bg(ui::popover_bg())
            .text_color(ui::fg())
            .child(
                h_flex()
                    .id("browser-window-header")
                    .flex_none()
                    .h(px(38.))
                    .pl(px(lights))
                    .pr_3()
                    .justify_end()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .child(
                        h_flex()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                Button::new("browser-window-dock")
                                    .debug_selector(|| "browser-window-dock".into())
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::PanelRight))
                                    .tooltip(t("Back into the page"))
                                    .on_click(move |_, window, cx| {
                                        let _ = panel.update(cx, |panel, cx| panel.dock(cx));
                                        window.remove_window();
                                    }),
                            ),
                    ),
            )
            .children(content)
    }
}
