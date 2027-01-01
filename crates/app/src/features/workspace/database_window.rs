//! The Database screen in a window of its own, for another monitor. It is the
//! same live screen; the workspace opens the window and takes the screen back
//! when it closes, however that happens.

use super::*;
use crate::features::database::DatabaseScreen;

const SIZE: (f32, f32) = (1180., 760.);
const MIN_SIZE: (f32, f32) = (640., 420.);

pub(super) struct DatabaseWindow {
    screen: Entity<DatabaseScreen>,
}

/// A form or a question that is open would go with the window, and with a form
/// its script: it is answered first.
fn may_close(window: &mut Window, cx: &mut App) -> bool {
    !window.has_active_dialog(cx)
}

impl DatabaseWindow {
    pub(super) fn open(
        screen: Entity<DatabaseScreen>,
        cx: &mut App,
    ) -> anyhow::Result<AnyWindowHandle> {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size(px(SIZE.0), px(SIZE.1)), cx)),
            window_min_size: Some(size(px(MIN_SIZE.0), px(MIN_SIZE.1))),
            titlebar: Some(TitlebarOptions {
                title: Some(t("Database").into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(14.), px(11.))),
            }),
            window_background: WindowBackgroundAppearance::Opaque,
            app_id: Some("io.github.osdyortiz.osdy-code-desktop".into()),
            #[cfg(target_os = "linux")]
            icon: crate::platform::icons::window_icon(),
            ..TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            window.on_window_should_close(cx, may_close);
            screen.update(cx, |screen, cx| screen.move_to_window(true, window, cx));
            cx.new(|_| Self { screen })
        });
        opened.map(|(handle, _)| handle)
    }

    fn close(window: &mut Window, cx: &mut App) {
        if may_close(window, cx) {
            window.remove_window();
        }
    }
}

impl Render for DatabaseWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        type Act = fn(&mut DatabaseScreen, &mut Window, &mut Context<DatabaseScreen>);
        let screen = self.screen.clone();
        let act = |act: Act| {
            let screen = screen.clone();
            move |window: &mut Window, cx: &mut App| {
                screen.update(cx, |screen, cx| act(screen, window, cx));
            }
        };
        let new = act(DatabaseScreen::new_query);
        let (close, close_tab) = (
            act(DatabaseScreen::close_query),
            act(DatabaseScreen::close_query),
        );
        let next = act(|screen, window, cx| screen.cycle_query(true, window, cx));
        let prev = act(|screen, window, cx| screen.cycle_query(false, window, cx));
        let column = act(|screen, _, cx| screen.toggle_column(cx));
        v_flex()
            .size_full()
            // The panels' ground, on a window that is never glass.
            .bg(ui::popover_bg().blend(crate::shared::themes::palette(|p| p.scene_ground)))
            .text_color(ui::fg())
            // What the workspace gives to the screen while it shows there.
            .on_action(move |_: &NewTab, window, cx| new(window, cx))
            .on_action(move |_: &ClosePane, window, cx| close(window, cx))
            .on_action(move |_: &CloseTab, window, cx| close_tab(window, cx))
            .on_action(move |_: &NextTab, window, cx| next(window, cx))
            .on_action(move |_: &PrevTab, window, cx| prev(window, cx))
            .on_action(move |_: &ToggleSidebar, window, cx| column(window, cx))
            .child(
                div().w_full().flex_none().child(
                    TitleBar::new()
                        .on_close_window(|_, window, cx| Self::close(window, cx))
                        .h(rems(render::TITLE_BAR_HEIGHT / 16.))
                        .bg(ui::top_bar())
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .pr_2()
                                .gap_2()
                                .child(
                                    Icon::new(IconName::Database)
                                        .small()
                                        .text_color(ui::muted()),
                                )
                                .child(div().text_sm().child(t("Database")))
                                .child(div().flex_1())
                                .child(
                                    div()
                                        // Clicks here are not title-bar drags.
                                        .occlude()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .child(
                                            Button::new("database-window-dock")
                                                .debug_selector(|| "database-window-dock".into())
                                                .ghost()
                                                .xsmall()
                                                .icon(Icon::new(IconName::PanelLeft))
                                                .label(t("Bring back"))
                                                .tooltip(t("Show it in the main window again"))
                                                .on_click(|_, window, cx| Self::close(window, cx)),
                                        ),
                                ),
                        ),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_1p5()
                    .pt(rems(render::bar_gap() / 16.))
                    .pb_1p5()
                    .child(self.screen.clone()),
            )
    }
}
