//! `Render` for the workspace window.

use super::*;
use crate::shared::i18n::t;
use gentle_core::workspaces::{
    SIDEBAR_MIN_WIDTH,
    layout::{CHAT_MIN_WIDTH, DockOverlay, WidthAllocation},
};
use gpui_kit::component::Selectable as _;
use sidebar_motion::ROW_GAP;

/// The title bar's height; overlay screens open below it.
pub(super) const TITLE_BAR_HEIGHT: f32 = 36.;

/// Between the title bar and the panels, in px at 100 %: as between panels,
/// once the bar has a color to stand off.
pub(super) fn bar_gap() -> f32 {
    if ui::is_zoned() { ROW_GAP } else { 0. }
}

/// Under this window width, in px at 100 %, "Projects | Database" are only
/// icons.
const PLACE_LABELS: f32 = 900.;

/// Paint and clip the content inside the width allocated by the row.
fn sidebar_surface(side: Side, content: impl IntoElement) -> Div {
    let surface = match side {
        Side::Tabs => ui::leading(),
        Side::Files => ui::trailing(),
    };
    div()
        .size_full()
        .min_w_0()
        .debug_selector(|| match side {
            Side::Tabs => "tabs-slide-surface".into(),
            Side::Files => "files-slide-surface".into(),
        })
        .rounded_xl()
        .bg(surface)
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .overflow_hidden()
        .child(content)
}

fn drag_saved_width(
    action: Option<gentle_core::workspaces::SidebarDrag>,
    pointer: f32,
    saved: f32,
    rendered: f32,
    limit: f32,
    written: Option<f32>,
) -> Option<f32> {
    let Some(gentle_core::workspaces::SidebarDrag::Width(width)) = action else {
        return None;
    };
    // Dragging outward from an already constrained edge must not turn a
    // temporary painted width into a smaller saved preference. A saved width
    // this gesture wrote itself, ahead of the next paint, is not that edge.
    (saved <= rendered || pointer < rendered || written == Some(saved)).then_some(width.min(limit))
}

impl Workspace {
    fn sidebar_handle(&self, side: Side, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, revision) = match side {
            Side::Tabs => ("tabs-resize-handle", self.tabs_sidebar_motion.revision),
            Side::Files => ("files-resize-handle", self.files_sidebar_motion.revision),
        };
        let workspace = cx.entity().downgrade();
        ui::resize_handle(
            id,
            self.sidebar_drag_active(side, cx),
            !cx.has_active_drag(),
        )
        .absolute()
        .top_0()
        .bottom_0()
        .when(matches!(side, Side::Tabs), |d| d.right(rems(-6. / 16.)))
        .when(matches!(side, Side::Files), |d| d.left(rems(-6. / 16.)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_drag(
            SidebarDrag::new(side, cx.entity_id(), revision),
            move |drag, _, _, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.sidebar_motion_mut(side).active_drag =
                        std::rc::Rc::downgrade(&drag.revision);
                    cx.notify();
                });
                cx.new(|_| Invisible)
            },
        )
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
            if event.click_count() == 2 {
                let width = match side {
                    Side::Tabs => &mut this.tabs_sidebar_width,
                    Side::Files => &mut this.files_sidebar_width,
                };
                *width = gentle_core::workspaces::SIDEBAR_DEFAULT_WIDTH;
                this.schedule_save(cx);
                cx.notify();
            }
        }))
        .tooltip(|window, cx| {
            Tooltip::new(crate::shared::i18n::t(
                "Drag to resize · double-click to reset",
            ))
            .build(window, cx)
        })
    }

    fn resize_sidebar(
        &mut self,
        event: &DragMoveEvent<SidebarDrag>,
        window: &Window,
        cx: &mut Context<Self>,
        layout: WidthAllocation,
    ) {
        // The row survives the handle unmounting. A missed mouse-up can
        // leave GPUI's active payload in place even when left is no longer held.
        let drag = event.drag(cx);
        if drag.owner != cx.entity_id() {
            return;
        }
        let scale = f32::from(window.rem_size()) / 16.;
        let x = event.event.position.x;
        let (distance, open, revision) = match drag.side {
            Side::Tabs => (
                x - event.bounds.left(),
                self.tabs_sidebar_visible(),
                self.tabs_sidebar_motion.revision,
            ),
            Side::Files if self.sidebar.is_some() => (
                event.bounds.right() - x,
                self.sidebar_visible,
                self.files_sidebar_motion.revision,
            ),
            Side::Files => return,
        };
        // Manual toggles take precedence over any in-flight gesture.
        if drag.revision.get() != revision {
            return;
        }
        let pointer = f32::from(distance) / scale - layout.outer_gaps / 2.;
        let window_width = f32::from(window.viewport_size().width) / scale;
        let side = drag.side;
        let chat_slack = if layout.tabs_compact && !self.sidebar_compact {
            // Fallback does not give width released by the tabs to Files.
            0.
        } else {
            (layout.chat_width - CHAT_MIN_WIDTH).max(0.)
        };
        let (saved, rendered, growth) = match side {
            Side::Tabs => (
                self.tabs_sidebar_width,
                if layout.tabs_compact {
                    0.
                } else {
                    layout.tabs.width
                },
                // The navigator can grow at the expense of the right dock.
                chat_slack + (layout.right_dock.width - SIDEBAR_MIN_WIDTH).max(0.),
            ),
            Side::Files => (
                self.files_sidebar_width,
                layout.right_dock.width,
                chat_slack,
            ),
        };
        let held = event.event.pressed_button == Some(MouseButton::Left);
        let action =
            drag.gesture
                .borrow_mut()
                .update(pointer, window_width, open && rendered > 0., held);
        let drag_revision = drag.revision.clone();
        let written = drag.written.get();
        if let Some(w) =
            drag_saved_width(action, pointer, saved, rendered, rendered + growth, written)
        {
            drag.written.set(Some(w));
            match side {
                Side::Tabs => self.resize_tab_sidebar(w, cx),
                Side::Files if saved != w => {
                    self.files_sidebar_width = w;
                    self.schedule_save(cx);
                    cx.notify();
                }
                Side::Files => {}
            }
        }
        if !held {
            self.sidebar_motion_mut(side).active_drag = Default::default();
            cx.notify();
        }
        drag_revision.set(match side {
            Side::Tabs => self.tabs_sidebar_motion.revision,
            Side::Files => self.files_sidebar_motion.revision,
        });
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let showing_osdy_pal = matches!(
            &self.overlay,
            Some((Overlay::Settings(view), _)) if view.read(cx).showing_osdy_pal()
        );
        crate::shared::diagnostics::render("Workspace");
        if self.tab_search_language != crate::shared::i18n::language() {
            for pane in self.panes.values_mut() {
                pane.sync_chrome(cx);
            }
            self.refresh_stage_summaries(cx);
            if let Some((Overlay::Palette(view), _)) = &self.overlay {
                view.update(cx, |palette, cx| {
                    palette.refresh_card_title(|id| self.stage_title(id), cx);
                });
            }
        }
        crate::shared::i18n::sync_placeholder(
            &self.tab_search,
            "Search tabs",
            &mut self.tab_search_language,
            window,
            cx,
        );
        // Follow keyboard focus into panes (a terminal focused by its own click).
        if let Some(tab) = self.tab()
            && let Some(inside) = tab.leaves().into_iter().find(|id| {
                self.panes
                    .get(id)
                    .is_some_and(|p| p.item.focus.contains_focused(window, cx))
            })
            && Some(inside) != tab.focused()
            && let Some(tab) = self.tab_mut()
        {
            tab.state.set_focused(inside);
            cx.emit(WorkspaceEvent::ActivePaneChanged);
        }
        self.acknowledge_completion(window);
        // In the workspace's place: the rows under the title bar aren't drawn,
        // and what floats or docks over them waits.
        let database = self.database.screen().cloned();
        let has_files_sidebar = self.sidebar.is_some();
        let has_workspace = self.current_space().is_some();
        let vertical_tabs = self.tabs_sidebar_visible();
        let scale = f32::from(window.rem_size()) / 16.;
        let window_px_at_100 = f32::from(window.viewport_size().width) / scale;
        let now = std::time::Instant::now();
        let files_moving = self.files_sidebar_motion.advance(now, cx.reduce_motion());
        if files_moving && has_files_sidebar {
            ui::request_animation_frame(window);
        }
        let files_fraction = self.files_sidebar_fraction(now);
        let layout = self.sidebar_layout(window_px_at_100, scale, files_fraction, cx);
        self.files_dock_placement(layout);
        let files_width = layout.right_dock.width * files_fraction;
        let files_gap = layout.right_dock.gap * files_fraction;
        let files_resizing = self.sidebar_drag_active(Side::Files, cx);
        let files_sidebar = self.sidebar.clone().filter(|_| files_width > 0.);
        // The dock can disappear without changing the user's visibility preference.
        if self.sidebar_visible
            && (database.is_some()
                || (files_sidebar.is_none() && layout.overlay != Some(DockOverlay::Files)))
            && let Some(tree) = self
                .sidebar
                .clone()
                .and_then(|view| view.downcast::<crate::features::files::FileTreeView>().ok())
        {
            tree.update(cx, |tree, cx| tree.pause_history(cx));
        }
        // Native web views would cover a screen or a dialog opened over
        // them, and swallow the pointer while a pane is dragged over them;
        // device cards stop capturing while covered.
        let covered = self.overlay.is_some()
            || database.is_some()
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
            || cx.has_active_drag()
            || crate::features::browser::popovers_open(cx);
        let automatic_overlay = layout.overlay.is_some();
        let overlay_covered =
            automatic_overlay && (self.open_menu.is_some() || self.badge_picker.is_some());
        let browser_overlay = self.apply_dock_placement(covered || overlay_covered, layout, cx);
        let devices_docked = layout.devices.width > 0.;
        let devices = self.devices.read(cx);
        let devices_overlay = layout.overlay == Some(DockOverlay::Devices);
        let devices_floating = !automatic_overlay
            && devices.visible()
            && devices.mode() == crate::shared::floating::Mode::Floating;
        let dock_overlay = match layout.overlay {
            Some(DockOverlay::Files) => self.sidebar.clone().map(|view| {
                let width = if self.files_sidebar_compact {
                    gentle_core::workspaces::layout::COMPACT_TABS_WIDTH
                } else {
                    self.files_sidebar_width
                };
                div().w(rems(width / 16.)).h_full().child(sidebar_surface(
                    Side::Files,
                    view.cached(StyleRefinement::default().size_full()),
                ))
            }),
            Some(DockOverlay::Browser) => browser_overlay.map(|view| {
                let frame = crate::features::browser::opening_frame(cx);
                div().w(px(frame.w)).h(px(frame.h)).child(view)
            }),
            Some(DockOverlay::Devices) => Some(
                div()
                    .w(px(crate::features::devices::DOCK_WIDTH))
                    .h_full()
                    .child(self.devices.clone()),
            ),
            None => None,
        }
        .filter(|_| database.is_none());
        let browser_surfaces = self.sync_web_views(
            covered,
            automatic_overlay,
            dock_overlay.is_some(),
            window,
            cx,
        );
        let dock_overlay = dock_overlay.map(|overlay| {
            // Only the card takes hits, never a backdrop. The chat row
            // keeps the tabs and title-bar controls outside the overlay.
            overlay
                .debug_selector(|| "responsive-dock-overlay".into())
                .absolute()
                .right_0()
                .bottom_0()
                .max_w_full()
                .max_h_full()
                .occlude()
                .rounded_xl()
                .bg(ui::panel())
                .overflow_hidden()
                .when(!browser_surfaces.is_empty(), |overlay| {
                    overlay.child(
                        // Measure the constrained card, then re-place even
                        // Browser panes that GPUI reused from its cache.
                        canvas(
                            move |bounds, window, cx| {
                                for surface in &browser_surfaces {
                                    surface.update(cx, |surface, cx| {
                                        surface.set_dock_overlay(Some(bounds), window, cx);
                                    });
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                })
        });
        // Browser cards: floating over the window, or docked in a column at
        // its right, whose divider may be being dragged.
        let floating_stages: Vec<AnyElement> = self
            .stages
            .iter()
            .filter_map(|stage| stage.element(cx))
            .collect();
        let browser_dock = self.render_browser_dock(layout, scale, cx);
        if automatic_overlay {
            self.browser_dock_drag = None;
        }
        let browser_dock_drag = self.browser_dock_drag_layer(cx);
        // While the surge plays, the window shakes before the rose hatches:
        // the root moves in place and asks for the next frame, so the element
        // tree (and every element's state) stays the same.
        let (shake_x, shake_y) = match self.surge {
            Some((_, started, level)) => {
                ui::request_animation_frame(window);
                crate::shared::surge::shake_at(started.elapsed(), level)
            }
            None => (0., 0.),
        };
        // The desktop pet follows the last active workspace; the overlay follows this one.
        let visible = self.visible_session();
        #[cfg(any(target_os = "macos", windows))]
        crate::features::pets::desktop::follow(visible.as_ref(), window, cx);
        self.pet.update(cx, |pet, cx| {
            pet.follow(visible, window.is_window_active(), cx)
        });
        v_flex()
            .size_full()
            .text_color(ui::fg())
            // Only an empty workspace needs the root to own the keyboard: a
            // pane's or an overlay's own focusable elements take it in every
            // other state, and an unconditional grab here would steal focus
            // from a pane when the pointer hits blank chrome.
            .when(self.tab().is_none(), |root| root.track_focus(&self.focus))
            // A click in a web page (a device, the browser card) takes the
            // keyboard away from GPUI; any click that reaches GPUI takes it back.
            .capture_any_mouse_down(|_, window, _| {
                crate::features::browser::reclaim_keyboard(window)
            })
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_show_in_pane))
            .on_action(cx.listener(Self::on_close_viewer))
            .on_action(cx.listener(Self::on_open_commit_diff))
            .on_action(cx.listener(Self::on_ask_agent))
            .on_action(cx.listener(Self::on_open_terminal_at))
            .on_action(cx.listener(Self::on_new_terminal_tab))
            .on_action(cx.listener(Self::on_new_canvas_tab))
            .on_action(cx.listener(Self::on_new_browser_tab))
            .on_action(cx.listener(Self::on_new_browser_card))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
            .on_action(cx.listener(Self::on_split_right))
            .on_action(cx.listener(Self::on_tile_pane))
            .on_action(cx.listener(Self::on_split_down))
            .on_action(cx.listener(Self::on_new_agent_pane))
            .on_action(cx.listener(Self::on_new_terminal_pane))
            .on_action(cx.listener(Self::on_close_pane))
            .on_action(cx.listener(Self::on_reopen_closed))
            .on_action(cx.listener(Self::on_focus_next_pane))
            .on_action(cx.listener(Self::on_focus_prev_pane))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_open_providers))
            .on_action(cx.listener(Self::on_open_sessions))
            .on_action(cx.listener(Self::on_open_palette))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_open_osdy_pal))
            .on_action(cx.listener(Self::on_open_whats_new))
            .on_action(cx.listener(Self::on_open_workspaces))
            .on_action(cx.listener(Self::on_open_explorer))
            .on_action(cx.listener(Self::on_open_database))
            .on_action(cx.listener(Self::on_close_overlay))
            .key_context("GentleWorkspace")
            .relative()
            .left(px(shake_x))
            .top(px(shake_y))
            // The theme's backdrop, first so everything draws over it.
            .children(crate::shared::backdrop::layer(TITLE_BAR_HEIGHT, window, cx))
            .child(
                div()
                    .debug_selector(|| "title-bar".into())
                    .w_full()
                    .flex_none()
                    // Windows hands the app the press that starts a native
                    // title-bar move (and may never send its release): keep
                    // it from also starting a window-wide text selection that
                    // follows the cursor into the transcript. Bubbling, so the
                    // TitleBar still starts the move and its buttons still work.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        gpui_kit::base::GlobalState::init(cx);
                        gpui_kit::base::GlobalState::suppress_text_selection(cx);
                    })
                    .child(
                        TitleBar::new()
                            // Linux draws its own close button, which would remove
                            // the window without the platform's should-close check.
                            .on_close_window(
                                cx.listener(|this, _, window, cx| this.request_quit(window, cx)),
                            )
                            .h(rems(TITLE_BAR_HEIGHT / 16.))
                            .bg(ui::top_bar())
                            .child(
                                h_flex()
                                    // Fill gpui-component's bar without counting toward
                                    // its width: `w_full` there resolves against the
                                    // content and pushed the buttons out of the window.
                                    .flex_1()
                                    .w_0()
                                    .min_w_0()
                                    .pr_2()
                                    .gap_3()
                                    .justify_between()
                                    .child(
                                        h_flex()
                                            .id("title-bar-chip-strip")
                                            .gap_2()
                                            .flex_1()
                                            // Width 0: the tabs take what the buttons leave.
                                            .w_0()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .child(self.render_place_switch(
                                                window_px_at_100 < PLACE_LABELS,
                                                cx,
                                            ))
                                            .when(has_workspace && database.is_none(), |row| {
                                                row.on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(
                                                |this, event: &MouseDownEvent, window, cx| {
                                                    cx.stop_propagation();
                                                    this.open_empty_area_menu(
                                                        event.position,
                                                        window,
                                                        cx,
                                                    );
                                                },
                                            ),
                                        )
                                        .child(self.render_workspace_chip(cx))
                                            })
                                            .when(vertical_tabs && database.is_none(), |row| {
                                                row.child(self.new_tab_button(
                                                    "title-new-tab",
                                                    None,
                                                    cx,
                                                ))
                                            })
                                            .when(
                                                has_workspace
                                                    && !vertical_tabs
                                                    && database.is_none(),
                                                |row| {
                                                    row.child(
                                                        div()
                                                            .flex_none()
                                                            .w(px(1.))
                                                            .h(rems(14. / 16.))
                                                            .bg(ui::border()),
                                                    )
                                                    .child(self.render_tabs(cx))
                                                },
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_none()
                                            .gap_1()
                                            // Without this, Windows answers clicks on these
                                            // buttons as title-bar drags (HTCAPTION).
                                            .occlude()
                                            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                            // Tern keeps pane layout in the title bar, so
                                            // panes carry no header: one menu acts on the
                                            // focused pane, each entry with its shortcut.
                                            .when(self.tab().is_some() && database.is_none(), |d| {
                                                d.child(self.render_layout_menu(cx)).child(
                                                    div()
                                                        .w(px(1.))
                                                        .h(rems(14. / 16.))
                                                        .mx_1()
                                                        .bg(ui::border()),
                                                )
                                            })
                                            .when(!cfg!(target_os = "macos"), |d| {
                                                d.child(self.render_help_menu(cx))
                                            })
                                            .when_some(
                                                crate::features::app_update::badge(cx),
                                                |d, (label, tip, pending)| {
                                                    // A pending update gets a
                                                    // breathing dot after its
                                                    // label, the same yellow in
                                                    // every theme (asked for);
                                                    // still with reduced motion.
                                                    let dot = div()
                                                        .flex_shrink_0()
                                                        .size(rems(6. / 16.))
                                                        .rounded_full()
                                                        .bg(gpui::hsla(48. / 360., 0.96, 0.53, 1.));
                                                    let dot = if cx.reduce_motion() {
                                                        dot
                                                    } else {
                                                        ui::pulse(dot)
                                                    };
                                                    let pill = ui::chip(label, ui::accent())
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .when(pending, |c| c.child(dot));
                                                    let reduce = cx.reduce_motion();
                                                    let button = div()
                                                        .id("app-update-pill")
                                                        .cursor_pointer()
                                                        .hover(|s| s.opacity(0.8))
                                                        .tooltip(move |window, cx| {
                                                            Tooltip::new(tip.clone())
                                                                .build(window, cx)
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            |_, _, cx| cx.stop_propagation(),
                                                        )
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.open_app_updates(window, cx)
                                                            },
                                                        ))
                                                        .child(pill);
                                                    // It rises in once when it
                                                    // appears, then only the dot
                                                    // moves.
                                                    d.child(if reduce {
                                                        button.into_any_element()
                                                    } else {
                                                        ui::appear(
                                                            "app-update-pill-in",
                                                            div().child(button),
                                                        )
                                                        .into_any_element()
                                                    })
                                                },
                                            )
                                            .children(crate::features::music::title_button(
                                                &self.music,
                                                cx,
                                            ))
                                            .children(self.render_devices_button(
                                                database.is_none()
                                                    && (devices_docked
                                                        || devices_floating
                                                        || devices_overlay),
                                                cx,
                                            ))
                                            .children(self.render_tray(cx))
                                            .when(has_workspace, |row| {
                                                row.child(self.render_memory_button(cx))
                                            })
                                            .child({
                                                let weak = cx.entity().downgrade();
                                                div()
                                                    .debug_selector(|| "title-notices".into())
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation()
                                                    })
                                                    .child(notices::bell(
                                                        &self.notices,
                                                        Rc::new({
                                                            let weak = weak.clone();
                                                            move |pane, window, cx| {
                                                                let _ =
                                                                    weak.update(cx, |this, cx| {
                                                                        this.reveal_pane(
                                                                            pane, window, cx,
                                                                        )
                                                                    });
                                                            }
                                                        }),
                                                        Rc::new(move |origin, cx| {
                                                            weak.upgrade().map_or(
                                                                notices::Reach::Open,
                                                                |this| {
                                                                    this.read(cx)
                                                                        .notice_reach(origin)
                                                                },
                                                            )
                                                        }),
                                                        cx,
                                                    ))
                                            })
                                            .child(self.render_usage_and_workspace_agents(cx))
                                            .child(
                                                div()
                                                    .debug_selector(|| "title-osdy-pal".into())
                                                    .child(
                                                        view::title_button(
                                                            "title-osdy-pal",
                                                            IconName::PawPrint,
                                                        )
                                                        .selected(showing_osdy_pal)
                                                        .tooltip(t("Osdy Pal"))
                                                        .accessibility_label(t("Osdy Pal"))
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.open_osdy_pal(window, cx);
                                                            },
                                                        )),
                                                    ),
                                            )
                                            .when(has_workspace, |row| {
                                                row.child(
                                                    Button::new("open-palette")
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(Icon::new(IconName::Command))
                                                        .tooltip(
                                                            crate::shared::i18n::t(
                                                                "Commands ({shortcut})",
                                                            )
                                                            .replace(
                                                                "{shortcut}",
                                                                &ui::shortcut("K"),
                                                            ),
                                                        )
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.on_open_palette(
                                                                    &OpenPalette,
                                                                    window,
                                                                    cx,
                                                                )
                                                            },
                                                        )),
                                                )
                                            })
                                            // The screens behind one menu; it's lit while
                                            // one of them is open.
                                            .child(self.render_screens_menu(cx)),
                                    ),
                            ),
                    ),
            )
            .child(match &database {
                Some(screen) => div()
                    .flex_1()
                    .min_h_0()
                    .px(rems(layout.outer_gaps / 2. / 16.))
                    .pt(rems(bar_gap() / 16.))
                    .pb_1p5()
                    .child(
                        AnyView::from(screen.clone())
                            .cached(StyleRefinement::default().size_full()),
                    ),
                None => h_flex()
                    .flex_1()
                    .min_h_0()
                    .px(rems(layout.outer_gaps / 2. / 16.))
                    .pt(rems(bar_gap() / 16.))
                    .pb_1p5()
                    .gap(rems(ROW_GAP / 16.))
                    .on_drag_move(cx.listener(
                        move |this, event: &DragMoveEvent<SidebarDrag>, window, cx| {
                            this.resize_sidebar(event, window, cx, layout);
                        },
                    ))
                    .when(vertical_tabs, |row| {
                        row.child(
                            div()
                                .id("vertical-tab-panel")
                                .debug_selector(|| "tabs-slide-row".into())
                                .w(rems(layout.tabs.width / 16.))
                                .min_w_0()
                                .max_w(rems(layout.tabs.width / 16.))
                                .mr(rems((layout.tabs.gap - ROW_GAP) / 16.))
                                .flex_none()
                                .h_full()
                                .relative()
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.open_empty_area_menu(event.position, window, cx);
                                    }),
                                )
                                .child(sidebar_surface(
                                    Side::Tabs,
                                    self.render_tab_sidebar(layout.tabs_compact, cx),
                                ))
                                .when(!layout.tabs_compact && layout.tabs.width > 0., |column| {
                                    column.child(self.sidebar_handle(Side::Tabs, cx))
                                }),
                        )
                    })
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .debug_selector(|| "sidebar-adjacent-body".into())
                            .child(self.render_body(window, cx))
                            .children(dock_overlay),
                    )
                    .children(browser_dock)
                    .when(devices_docked, |row| row.child(self.devices.clone()))
                    // Ctrl/Cmd+B toggles only the right Files/Changes/Branches sidebar.
                    .when_some(files_sidebar, |row, view| {
                        row.child(
                            div()
                                .id("files-sidebar-panel")
                                .w(rems(files_width / 16.))
                                .min_w_0()
                                .max_w(rems(files_width / 16.))
                                .ml(rems((files_gap - ROW_GAP) / 16.))
                                .flex_none()
                                .h_full()
                                .relative()
                                .child(sidebar_surface(
                                    Side::Files,
                                    view.cached(StyleRefinement::default().size_full()),
                                ))
                                .when(
                                    !self.files_sidebar_compact
                                        && (files_resizing
                                            || (self.sidebar_visible && !files_moving)),
                                    |column| column.child(self.sidebar_handle(Side::Files, cx)),
                                ),
                        )
                    }),
            })
            .children(floating_stages.into_iter().filter(|_| database.is_none()))
            .children(self.render_badge_picker(window, cx))
            .children(self.render_context_menu(cx))
            .when(devices_floating && database.is_none(), |root| {
                root.child(self.devices.clone())
            })
            .children(browser_dock_drag)
            // Keep the live companion behind its studio so it can't intercept
            // preview or inspector input.
            .when(showing_osdy_pal, |root| root.child(self.pet.clone()))
            .children(self.overlay.as_ref().map(|(overlay, _)| {
                let (view, full_window) = match overlay {
                    Overlay::Providers(view) => (view.clone().into_any_element(), false),
                    Overlay::Sessions(view) => (view.clone().into_any_element(), false),
                    Overlay::ManualEditor(view) => (view.clone().into_any_element(), false),
                    Overlay::Palette(view) => (view.clone().into_any_element(), false),
                    Overlay::Explorer(view) => (view.clone().into_any_element(), false),
                    Overlay::Usage(view) => (view.clone().into_any_element(), false),
                    Overlay::WhatsNew(view) => (view.clone().into_any_element(), false),
                    Overlay::WorkspaceAgents(view) => (view.clone().into_any_element(), false),
                    Overlay::Memory(view) => (view.clone().into_any_element(), false),
                    Overlay::Docs(view) => (view.clone().into_any_element(), false),
                    Overlay::Settings(view) => (view.clone().into_any_element(), false),
                    Overlay::Profiles(view) => (view.clone().into_any_element(), false),
                    Overlay::CodexAccounts(view) => (view.clone().into_any_element(), false),
                    Overlay::Review(view) => (view.clone().into_any_element(), false),
                    Overlay::Worktree(view) => (view.clone().into_any_element(), false),
                    // First-run screens still cover the whole window.
                    Overlay::Onboarding(view) => (view.clone().into_any_element(), true),
                    Overlay::Welcome(view) => (view.clone().into_any_element(), true),
                };
                if full_window {
                    return view;
                }
                // Below the title bar, so its buttons can switch screens.
                div()
                    .absolute()
                    .top(rems(TITLE_BAR_HEIGHT / 16.))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .child(view)
                    .into_any_element()
            }))
            .when_some(self.surge, |root, (run, _, level)| {
                root.child(crate::shared::surge::overlay(run, level))
            })
            .when_some(crate::features::hydration::playing(cx), |root, run| {
                root.child(crate::features::hydration::overlay(run, cx))
            })
            .when_some(crate::features::active_break::playing(cx), |root, run| {
                root.child(
                    div()
                        .absolute()
                        .top(rems(TITLE_BAR_HEIGHT / 16. + 0.75))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(crate::features::active_break::overlay(run, cx)),
                )
            })
            .when(!showing_osdy_pal, |root| root.child(self.pet.clone()))
    }
}

impl Workspace {
    /// Memory follows the same agent selection as the other workspace screens,
    /// even when a non-agent pane has focus.
    fn render_memory_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = cx.entity().downgrade();
        div()
            .id("title-memory-tooltip")
            .debug_selector(|| "title-memory".into())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .tooltip(move |window, cx| {
                // Read the live status instead of redrawing the chrome on every
                // extension status update.
                let session = workspace
                    .upgrade()
                    .and_then(|ws| ws.read(cx).active_session());
                let tip = session
                    .as_ref()
                    .and_then(|session| session.read(cx).engram_status())
                    .map_or_else(
                        || t("Open Memory").to_string(),
                        |(status, target)| {
                            let opens = match (target.observation, target.project) {
                                (Some(id), _) => {
                                    t("Open memory #{id}").replace("{id}", &id.to_string())
                                }
                                (None, Some(project)) => {
                                    t("Open {project}'s memories").replace("{project}", &project)
                                }
                                (None, None) => t("Open Memory").to_string(),
                            };
                            format!("{status}\n{opens}")
                        },
                    );
                Tooltip::new(tip).build(window, cx)
            })
            .child(
                view::title_button("title-memory", IconName::Brain)
                    .selected(matches!(self.overlay, Some((Overlay::Memory(_), _))))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if matches!(this.overlay, Some((Overlay::Memory(_), _))) {
                            this.close_overlay(window, cx);
                        } else {
                            let (cwd, target) = this.active_session().map_or_else(
                                || (this.active_cwd(cx), Default::default()),
                                |session| {
                                    let session = session.read(cx);
                                    let target = session.engram_status().map(|(_, target)| target);
                                    (Some(session.cwd().clone()), target.unwrap_or_default())
                                },
                            );
                            if let Some(cwd) = cwd {
                                this.open_memory(cwd, target, window, cx);
                            }
                        }
                    })),
            )
    }

    /// The title bar's device panel button, while "Use devices" is on.
    fn render_devices_button(&self, open: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !crate::features::devices::hub(cx).read(cx).prefs().enabled {
            return None;
        }
        Some(
            div()
                // Clicks here are not title-bar drags.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Button::new("title-devices")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::Smartphone))
                        .when(open, |b| b.text_color(ui::petal()))
                        .tooltip(crate::shared::i18n::t("Devices: simulators and emulators"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            // Hidden with the workspace, it isn't to be closed.
                            let hidden = this.database.shown;
                            this.show_projects(cx);
                            this.devices.update(cx, |panel, cx| match hidden {
                                true => panel.show(cx),
                                false => panel.toggle(cx),
                            })
                        })),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::drag_saved_width;
    use gentle_core::workspaces::{SidebarGesture, shown_sidebar_width};

    #[test]
    fn drag_at_window_cap_preserves_saved_width() {
        // Tabs and Files both measure the pointer as a width from their outer
        // edge, so one rule covers both sidebars.
        let mut gesture = SidebarGesture::default();
        let saved = 420.;
        let rendered = shown_sidebar_width(saved, 800.);
        assert_eq!(rendered, 320.);
        for pointer in [320., 370.] {
            let action = gesture.update(pointer, 800., true, true);
            assert_eq!(
                drag_saved_width(action, pointer, saved, rendered, rendered, None),
                None
            );
        }
        let action = gesture.update(300., 800., true, true);
        assert_eq!(
            drag_saved_width(action, 300., saved, rendered, rendered, None),
            Some(300.)
        );
    }

    /// Several moves can land before the row paints again: a saved width
    /// above the painted one that this same gesture wrote is not a capped
    /// edge, so the next outward move still saves.
    #[test]
    fn moves_before_a_redraw_keep_saving_the_gestures_own_width() {
        let mut gesture = SidebarGesture::default();
        let rendered = 260.;
        let action = gesture.update(410., 1600., true, true);
        assert_eq!(
            drag_saved_width(action, 410., 350., rendered, 1000., Some(350.)),
            Some(410.)
        );
        // A saved width the gesture didn't write still reads as capped.
        let action = gesture.update(420., 1600., true, true);
        assert_eq!(
            drag_saved_width(action, 420., 480., rendered, 1000., Some(350.)),
            None
        );
    }
}
