//! A floating agent popped out of its page into a desktop window of its own:
//! a floating window moved by its header and resized by its edges. It shows
//! the same live conversation as the card it came from; docking it (its button
//! or closing the window) puts the card back, and ending it stops the agent
//! like the card's ✕.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::SessionView;
use crate::shared::i18n::t;
use crate::shared::ui;

/// The window's first size, beside the page's card width.
const SIZE: (f32, f32) = (440., 680.);
const MIN_SIZE: (f32, f32) = (320., 360.);

/// What the window asks of the page that owns the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentWindowEvent {
    /// Back into the page as a card; the window has closed itself.
    Dock,
    /// End the agent; the window has closed itself.
    End,
}

pub struct AgentWindow {
    session: Entity<SessionView>,
    subtitle: &'static str,
    /// Set once the window reported how it closed: a later close says nothing.
    reported: bool,
    _owner_released: Subscription,
}

impl EventEmitter<AgentWindowEvent> for AgentWindow {}

impl AgentWindow {
    /// Opens `session` in its own window for `owner`, the page whose card it
    /// was; the window closes with `owner`.
    pub fn open<T: 'static>(
        owner: &Entity<T>,
        session: Entity<SessionView>,
        subtitle: &'static str,
        cx: &mut App,
    ) -> anyhow::Result<(AnyWindowHandle, Entity<AgentWindow>)> {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size(px(SIZE.0), px(SIZE.1)), cx)),
            window_min_size: Some(size(px(MIN_SIZE.0), px(MIN_SIZE.1))),
            // Like the desktop pet, use the backend's topmost window kind.
            kind: WindowKind::PopUp,
            titlebar: Some(TitlebarOptions {
                title: Some(t("Agent").into()),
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
        let owner = owner.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| {
                // The page closing (its tab, the app window) takes this along.
                let owner_released = cx.observe_release_in(&owner, window, |_, _, window, _| {
                    window.remove_window();
                });
                AgentWindow {
                    session: session.clone(),
                    subtitle,
                    reported: false,
                    _owner_released: owner_released,
                }
            });
            // The traffic light's close docks the agent; it keeps working.
            let closing = view.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = closing.update(cx, |this, cx| this.report(AgentWindowEvent::Dock, cx));
                true
            });
            session.update(cx, |session, cx| session.move_to_window(window, cx));
            let composer = session.read(cx).composer();
            composer.update(cx, |c, cx| c.focus(window, cx));
            view
        })
    }

    fn report(&mut self, event: AgentWindowEvent, cx: &mut Context<Self>) {
        if !self.reported {
            self.reported = true;
            cx.emit(event);
        }
    }

    fn close(&mut self, event: AgentWindowEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.report(event, cx);
        window.remove_window();
    }
}

impl Render for AgentWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, icon: IconName, tip: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .cursor_pointer()
                .text_color(ui::muted())
                .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
                })
                .child(Icon::new(icon).small())
        };
        // Clear of the traffic lights on macOS.
        let lights = if cfg!(target_os = "macos") { 72. } else { 12. };
        v_flex()
            .size_full()
            .bg(ui::popover_bg())
            .text_color(ui::fg())
            .child(
                h_flex()
                    .id("agent-window-header")
                    .flex_none()
                    .h(px(38.))
                    .gap_2()
                    .pl(px(lights))
                    .pr_3()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .child(Icon::new(IconName::Bot).small().text_color(ui::petal()))
                    .child(div().text_sm().child(t("Agent")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(self.subtitle),
                    )
                    .child(
                        button(
                            "agent-window-dock",
                            IconName::PanelRight,
                            t("Back into the page"),
                        )
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close(AgentWindowEvent::Dock, window, cx)
                        })),
                    )
                    .child(
                        button("agent-window-end", IconName::X, t("End this agent"))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close(AgentWindowEvent::End, window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(self.session.clone())
                    .child(self.session.read(cx).live_layer()),
            )
    }
}
