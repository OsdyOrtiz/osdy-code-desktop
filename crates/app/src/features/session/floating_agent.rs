//! Shared card chrome for the floating conversations in canvas and browser tabs.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::SessionView;
use super::agent_window::{AgentWindow, AgentWindowEvent};
use crate::shared::i18n::t;
use crate::shared::ui;

pub const AGENT_W: f32 = 420.;

pub struct FloatingAgent {
    pub session: Entity<SessionView>,
    /// Hidden keeps it running; the button shows it again.
    pub shown: bool,
    popped: Option<PoppedAgent>,
}

struct PoppedAgent {
    handle: AnyWindowHandle,
    // Closing drops the window root before queued events are delivered.
    _view: Entity<AgentWindow>,
    _events: Subscription,
}

impl FloatingAgent {
    pub fn new(session: Entity<SessionView>, shown: bool) -> Self {
        Self {
            session,
            shown,
            popped: None,
        }
    }

    pub fn pop_out<T: 'static>(
        &mut self,
        subtitle: &'static str,
        window: &mut Window,
        cx: &mut Context<T>,
        on_event: impl Fn(&mut T, AgentWindowEvent, &mut Window, &mut Context<T>) + 'static,
    ) {
        if !self.shown || self.popped() {
            return;
        }
        match AgentWindow::open(&cx.entity(), self.session.clone(), subtitle, cx) {
            Ok((handle, view)) => {
                let events = cx.subscribe_in(&view, window, move |owner, _, event, window, cx| {
                    on_event(owner, *event, window, cx);
                });
                self.popped = Some(PoppedAgent {
                    handle,
                    _view: view,
                    _events: events,
                });
                self.shown = false;
            }
            Err(err) => eprintln!("gentle-shell-gpui: could not open the agent window: {err}"),
        }
    }

    pub fn popped(&self) -> bool {
        self.popped.is_some()
    }

    pub fn docked(&mut self, window: &mut Window, cx: &mut App) {
        self.popped = None;
        self.session
            .update(cx, |session, cx| session.move_to_window(window, cx));
        self.shown = true;
        self.focus(window, cx);
    }

    pub fn with_popped_window(&self, cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) {
        if let Some(popped) = &self.popped {
            let _ = popped.handle.update(cx, |_, window, cx| f(window, cx));
        }
    }

    pub fn raise_window(&self, cx: &mut App) {
        self.with_popped_window(cx, |window, cx| {
            window.activate_window();
            self.focus(window, cx);
        });
    }

    pub fn close_window(&self, cx: &mut App) {
        self.with_popped_window(cx, |window, _| window.remove_window());
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let composer = self.session.read(cx).composer();
        composer.update(cx, |c, cx| c.focus(window, cx));
    }

    /// The page owns the card's placement: over a canvas or beside a web view.
    pub fn card(
        &self,
        [card_id, hide_id, pop_id, end_id]: [&'static str; 4],
        subtitle: &'static str,
        hide: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        pop: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        end: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Stateful<Div> {
        let button = |id: &'static str, icon: IconName, tip: &'static str| {
            div()
                .id(id)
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
        v_flex()
            .id(card_id)
            // Pointer and wheel stay in the card, off the page under it.
            .occlude()
            .overflow_hidden()
            .rounded(px(14.))
            .bg(ui::popover_bg())
            .border_1()
            .border_color(ui::border_strong().opacity(0.6))
            .shadow(vec![BoxShadow {
                color: ui::backdrop().opacity(0.3),
                offset: point(px(0.), px(8.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .child(Icon::new(IconName::Bot).small().text_color(ui::petal()))
                    .child(div().text_sm().text_color(ui::fg()).child(t("Agent")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(subtitle),
                    )
                    .child(
                        button(hide_id, IconName::Minus, t("Hide (keeps working)")).on_click(hide),
                    )
                    .child(
                        button(pop_id, IconName::ExternalLink, t("Open in its own window"))
                            .debug_selector(move || pop_id.into())
                            .on_click(pop),
                    )
                    .child(button(end_id, IconName::X, t("End this agent")).on_click(end)),
            )
            // Its live indicators, over it (see `SessionView::live_layer`).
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
