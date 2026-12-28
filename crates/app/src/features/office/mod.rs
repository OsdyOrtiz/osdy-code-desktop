//! Osdy Office, the desktop's isometric session view.

mod feed;
mod scene;

use std::time::{Duration, Instant};

use gentle_core::office::{
    counts_text,
    world::{DESKS, World},
};
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::workspace::NewTab;
use crate::shared::{
    i18n::{language, t},
    ui,
};

pub(crate) use feed::OfficeSession;

const POLL: Duration = Duration::from_millis(500);
const WALK: Duration = Duration::from_millis(33);
const IDLE: Duration = Duration::from_millis(125);

pub(crate) struct OfficeView {
    world: World,
    sessions: Vec<OfficeSession>,
    selected: Option<String>,
    zoomed: bool,
    scene: scene::Scene,
    focus: FocusHandle,
    shown: bool,
    reduced_motion: bool,
    ticker: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl Focusable for OfficeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OfficeView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            world: World::new(Default::default()),
            sessions: Vec::new(),
            selected: None,
            zoomed: false,
            scene: scene::Scene::default(),
            focus: cx.focus_handle(),
            shown: false,
            reduced_motion: cx.reduce_motion(),
            ticker: None,
            _subscriptions: [
                cx.observe_window_visibility(window, |this, _, window, cx| {
                    this.sync_ticker(window, cx)
                }),
                cx.on_release_in(window, |this, window, _| this.scene.drop_images(window)),
            ],
        }
    }

    pub(crate) fn set_shown(&mut self, shown: bool, window: &Window, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            self.sync_ticker(window, cx);
        }
    }

    fn sync_ticker(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.shown || !window.is_visible() {
            self.ticker = None;
            return;
        }
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn_in(window, async move |this, cx| {
            let mut next_poll = Instant::now();
            let mut last_frame = next_poll;
            let mut next_frame = next_poll;
            loop {
                let now = Instant::now();
                let Ok(motion) = this.update(cx, |view, cx| {
                    let mut changed = false;
                    if now >= next_poll {
                        changed = view.refresh(cx);
                        next_poll = now + POLL;
                    }
                    let reduced = cx.reduce_motion();
                    if reduced && (changed || reduced != view.reduced_motion) {
                        view.world.settle_motion();
                        changed = true;
                    }
                    view.reduced_motion = reduced;
                    let motion = !reduced && !view.sessions.is_empty();
                    if motion && now >= next_frame {
                        view.world.step((now - last_frame).as_secs_f32());
                        last_frame = now;
                        next_frame = now + if view.world.is_moving() { WALK } else { IDLE };
                        changed = true;
                    } else if !motion {
                        last_frame = now;
                        next_frame = now;
                    }
                    if changed {
                        cx.notify();
                    }
                    motion
                }) else {
                    break;
                };
                let next = if motion {
                    next_frame.min(next_poll)
                } else {
                    next_poll
                };
                cx.background_executor()
                    .timer(next.saturating_duration_since(Instant::now()))
                    .await;
            }
        }));
    }

    fn refresh(&mut self, cx: &App) -> bool {
        let sessions = feed::sessions(cx);
        if self.sessions == sessions {
            return false;
        }
        // A title change updates the sign, without resyncing the simulation.
        if !self
            .sessions
            .iter()
            .map(|s| &s.state)
            .eq(sessions.iter().map(|s| &s.state))
        {
            self.world
                .sync(&sessions.iter().map(|s| s.state.clone()).collect::<Vec<_>>());
        }
        if self
            .selected
            .as_ref()
            .is_none_or(|id| !sessions.iter().any(|s| s.state.id == *id))
        {
            self.selected = sessions.first().map(|s| s.state.id.clone());
            self.zoomed = false;
        }
        self.zoomed &= sessions.len() > 1;
        self.sessions = sessions;
        true
    }

    fn choose(&mut self, id: String, zoom: bool, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(&id) || (zoom && !self.zoomed && self.sessions.len() > 1)
        {
            self.selected = Some(id);
            self.zoomed |= zoom && self.sessions.len() > 1;
            cx.notify();
        }
    }

    fn zoom_target(&self) -> Option<&str> {
        self.selected.as_deref().filter(|_| self.zoomed)
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        let working = self
            .sessions
            .iter()
            .map(|s| self.world.working_helpers(&s.state.id))
            .sum();
        let need = self.sessions.iter().filter(|s| s.state.needs_you).count();
        h_flex()
            .absolute()
            .top_3()
            .left_3()
            .right_3()
            .justify_between()
            .items_start()
            .gap_3()
            .child(
                v_flex()
                    .rounded_xl()
                    .bg(ui::popover_bg())
                    .px_3()
                    .py_2()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Osdy Office"),
                    )
                    .child(div().text_xs().text_color(ui::muted()).child(counts_text(
                        language(),
                        self.sessions.len(),
                        working,
                        need,
                    ))),
            )
            .when(self.sessions.len() > 1, |bar| {
                bar.child(
                    Button::new("office-zoom")
                        .small()
                        .label(if self.zoomed {
                            t("See all")
                        } else {
                            t("Zoom in")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.zoomed = !this.zoomed;
                            cx.notify();
                        })),
                )
            })
    }
}

impl Render for OfficeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("OfficeView");
        let mut stage = div()
            .id("office-stage")
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .bg(ui::well())
            .text_color(ui::fg());
        if self.sessions.is_empty() {
            stage = stage.child(
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_4()
                    .child(
                        div()
                            .text_sm()
                            .text_color(ui::muted())
                            .child(t("Open an agent tab to see its office here.")),
                    )
                    .child(
                        Button::new("office-new-agent")
                            .primary()
                            .small()
                            .label(t("New agent tab"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(NewTab), cx)),
                    ),
            );
        } else {
            stage = stage
                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    if let Some(id) = this.scene.hit(&this.world, event.position()) {
                        this.choose(id.to_owned(), event.click_count() >= 2, cx);
                    }
                }))
                .child(scene::element(cx.entity()))
                .child(self.header(cx));
        }
        stage
    }
}
