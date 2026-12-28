//! Osdy Office, the desktop's isometric session view.

mod creator;
mod feed;
mod panel;
mod scene;

use std::time::{Duration, Instant};

use gentle_core::office::{
    counts_text,
    world::{CastMember, Characters, DESKS, World},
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

use creator::{CharacterCreator, CreatorEvent};
pub(crate) use feed::{Detail, Member, OfficeSession, Question, Target};

/// Below this width, in points at 100%, the panel goes under the scene.
const NARROW: f32 = 860.;
const POLL: Duration = Duration::from_millis(500);
const WALK: Duration = Duration::from_millis(33);
const IDLE: Duration = Duration::from_millis(125);

/// The characters every window's office shows.
struct Cast(Characters);

impl Global for Cast {}

/// The creator, over the office while it is open.
struct Editing {
    creator: Entity<CharacterCreator>,
    _events: Subscription,
}

pub(crate) struct OfficeView {
    world: World,
    sessions: Vec<OfficeSession>,
    selected: Option<String>,
    zoomed: bool,
    scene: scene::Scene,
    panel: Entity<panel::OfficePanel>,
    editing: Option<Editing>,
    narrow: bool,
    focus: FocusHandle,
    shown: bool,
    reduced_motion: bool,
    ticker: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

impl Focusable for OfficeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OfficeView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        if !cx.has_global::<Cast>() {
            cx.set_global(Cast(creator::load(creator::saved_file().as_deref())));
        }
        Self {
            world: World::new(cx.global::<Cast>().0.clone()),
            sessions: Vec::new(),
            selected: None,
            zoomed: false,
            scene: scene::Scene::default(),
            panel: cx.new(|cx| panel::OfficePanel::new(window, cx)),
            editing: None,
            narrow: false,
            focus: cx.focus_handle(),
            shown: false,
            reduced_motion: cx.reduce_motion(),
            ticker: None,
            _subscriptions: [
                cx.observe_global::<Cast>(|this, cx| {
                    this.world.set_characters(cx.global::<Cast>().0.clone());
                    this.sync_panel(cx);
                    cx.notify();
                }),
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
                        changed = view.poll(cx);
                        next_poll = now + POLL;
                    }
                    let reduced = cx.reduce_motion();
                    if reduced && (changed || reduced != view.reduced_motion) {
                        view.world.settle_motion();
                        changed = true;
                    }
                    view.reduced_motion = reduced;
                    let motion = !reduced && !view.sessions.is_empty() && view.editing.is_none();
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

    /// Whether the scene changed; the panel redraws itself.
    fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.adopt(feed::sessions(cx));
        self.sync_panel(cx);
        changed
    }

    fn session(&self) -> Option<&OfficeSession> {
        let id = self.selected.as_ref()?;
        self.sessions.iter().find(|s| s.state.id == *id)
    }

    fn sync_panel(&self, cx: &mut Context<Self>) {
        let characters = self.world.characters();
        let shown = self.session().map(|session| panel::Shown {
            title: session.title.clone(),
            workspace: session.workspace.clone(),
            boss: self
                .world
                .boss(&session.state.id)
                .map(CastMember::Boss)
                .map(|boss| (characters.name(boss).to_owned(), *characters.look(boss))),
            roles: characters.roles,
            working: self.world.working_helpers(&session.state.id),
            target: session.target.clone(),
            detail: session.target.as_ref().and_then(|t| t.detail(cx)),
        });
        self.panel.update(cx, |panel, cx| panel.show(shown, cx));
    }

    fn adopt(&mut self, sessions: Vec<OfficeSession>) -> bool {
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
            self.sync_panel(cx);
            cx.notify();
        }
    }

    /// Open the creator on the chosen session's boss.
    fn edit_characters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The choice can change while the creator is open.
        let session = self.selected.clone();
        let boss = session.as_deref().and_then(|id| self.world.boss(id));
        let member = CastMember::Boss(boss.unwrap_or_default());
        let creator =
            cx.new(|cx| CharacterCreator::new(creator::saved_file(), member, boss, window, cx));
        creator.focus_handle(cx).focus(window, cx);
        let events = cx.subscribe_in(&creator, window, move |this, _, event, window, cx| {
            if let CreatorEvent::Saved { characters, boss } = event {
                if let (Some(id), Some(boss)) = (&session, boss) {
                    this.world.set_boss(id, *boss);
                }
                cx.set_global(Cast((**characters).clone()));
            }
            this.editing = None;
            this.focus.focus(window, cx);
            cx.notify();
        });
        self.editing = Some(Editing {
            creator,
            _events: events,
        });
        cx.notify();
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
            .child(
                h_flex()
                    .flex_none()
                    .gap_1p5()
                    .child(
                        Button::new("office-characters")
                            .debug_selector(|| "office-characters".into())
                            .small()
                            .label(t("Characters"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.edit_characters(window, cx);
                            })),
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
                    }),
            )
    }
}

impl Render for OfficeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("OfficeView");
        if let Some(editing) = &self.editing {
            return div()
                .size_full()
                .track_focus(&self.focus)
                .child(editing.creator.clone());
        }
        let mut stage = div()
            .id("office-stage")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .rounded_xl()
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
        let (narrow, view) = (self.narrow, cx.weak_entity());
        let measure = canvas(
            move |bounds, window, cx| {
                let now = bounds.size.width / window.rem_size() * 16. < NARROW;
                if now != narrow {
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.narrow = now;
                            cx.notify();
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .size_full()
            .flex()
            .when(narrow, |office| office.flex_col())
            .gap_1p5()
            .track_focus(&self.focus)
            .child(measure)
            .child(stage)
            .when(!self.sessions.is_empty(), |office| {
                office.child(
                    div()
                        .map(|side| {
                            if narrow {
                                side.flex_1().min_h_0().w_full()
                            } else {
                                side.flex_none().w(rems(23.)).h_full()
                            }
                        })
                        // Cached: the scene's frames don't rebuild the conversation.
                        .child(
                            AnyView::from(self.panel.clone())
                                .cached(StyleRefinement::default().size_full()),
                        ),
                )
            })
    }
}

/// A folder of a test, removed when it ends.
#[cfg(test)]
pub(in crate::features) struct TestDir(std::path::PathBuf);

#[cfg(test)]
impl TestDir {
    pub(in crate::features) fn new() -> Self {
        let name = format!("gs-office-{}", getrandom::u64().unwrap());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    pub(in crate::features) fn join(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

#[cfg(test)]
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
