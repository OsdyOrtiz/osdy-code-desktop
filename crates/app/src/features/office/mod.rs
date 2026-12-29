//! Osdy Office, the desktop's isometric session view.

mod creator;
mod feed;
mod panel;
mod scene;

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gentle_core::office::{
    counts_text,
    world::{Assignments, CastMember, Characters, DESKS, World},
};
use gpui_kit::base::Root;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::remote::root_workspace;
use crate::features::workspace::Workspace;
use crate::shared::{
    i18n::{language, t},
    ui,
};

use creator::{CharacterCreator, CreatorEvent};
pub(crate) use feed::{ConversationId, Detail, Member, OfficeSession, Question, Target};

/// Below this width, in points at 100%, the panel goes under the scene.
const NARROW: f32 = 860.;
const POLL: Duration = Duration::from_millis(500);
const WALK: Duration = Duration::from_millis(33);
const IDLE: Duration = Duration::from_millis(125);

/// What every window's office shows alike.
struct Cast {
    characters: Characters,
    /// The bosses chosen in the creator, by office id. Not saved to disk.
    bosses: HashMap<String, usize>,
}

impl Global for Cast {}

/// What the last office to look at the sessions gave each one. The others go
/// on from it, and it only has the sessions open then.
#[derive(Default)]
struct Shared(Assignments);

impl Global for Shared {}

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
            cx.set_global(Cast {
                characters: creator::load(creator::saved_file().as_deref()),
                bosses: HashMap::new(),
            });
        }
        Self {
            world: World::new(cx.global::<Cast>().characters.clone()),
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
                    this.world
                        .set_characters(cx.global::<Cast>().characters.clone());
                    this.seat_chosen_bosses(cx);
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
        let changed = self.adopt(feed::sessions(cx), cx);
        self.sync_panel(cx);
        changed
    }

    /// Sessions without a chosen boss keep the one they were given.
    fn seat_chosen_bosses(&mut self, cx: &App) {
        for (id, boss) in &cx.global::<Cast>().bosses {
            self.world.set_boss(id, *boss);
        }
    }

    #[cfg(test)]
    pub(crate) fn selected_for_test(&self) -> Option<String> {
        self.selected.clone()
    }

    fn session(&self) -> Option<&OfficeSession> {
        let id = self.selected.as_ref()?;
        self.sessions.iter().find(|s| s.state.id == *id)
    }

    fn sync_panel(&self, cx: &mut Context<Self>) {
        let characters = self.world.characters();
        let shown = self.session().map(|session| {
            let id = &session.state.id;
            let detail = session.target.as_ref().and_then(|t| t.detail(cx));
            let team = detail.iter().flat_map(|detail| &detail.team);
            panel::Shown {
                id: id.clone(),
                title: session.title.clone(),
                workspace: session.workspace.clone(),
                boss: self
                    .world
                    .boss(id)
                    .map(CastMember::Boss)
                    .map(|boss| (characters.name(boss).to_owned(), *characters.look(boss))),
                people: team
                    .filter_map(|member| {
                        let (name, look) = self.world.helper_person(id, &member.id)?;
                        Some((member.id.clone(), (name.to_owned(), look)))
                    })
                    .collect(),
                working: self.world.working_helpers(id),
                target: session.target.clone(),
                detail,
            }
        });
        self.panel.update(cx, |panel, cx| panel.show(shown, cx));
    }

    fn adopt(&mut self, sessions: Vec<OfficeSession>, cx: &mut App) -> bool {
        let shared = &cx.default_global::<Shared>().0;
        let agreed = *shared == self.world.assignments();
        if agreed && self.sessions == sessions {
            return false;
        }
        // A title change updates the sign, without resyncing the simulation.
        let states = |sessions: &[OfficeSession]| -> Vec<_> {
            sessions.iter().map(|s| s.state.clone()).collect()
        };
        let new = states(&sessions);
        if !agreed || states(&self.sessions) != new {
            self.world.sync_from(shared.clone(), &new);
            self.seat_chosen_bosses(cx);
            cx.set_global(Shared(self.world.assignments()));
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

    /// Choose the office `id`, just opened from here. Not from inside an
    /// update of a window, whose sessions couldn't be read: defer it.
    pub(crate) fn show_office(&mut self, id: String, cx: &mut Context<Self>) {
        self.poll(cx);
        if self.sessions.iter().any(|s| s.state.id == id) {
            self.choose(id, false, cx);
        }
        cx.notify();
    }

    /// Open sessions in the project this office's window shows, leaving the
    /// ones it has alone.
    fn session_buttons(&self, cx: &Context<Self>) -> [Button; 2] {
        let button = |id: &'static str,
                      label: &'static str,
                      open: fn(
            &mut Workspace,
            WeakEntity<OfficeView>,
            &mut Window,
            &mut Context<Workspace>,
        )| {
            Button::new(id)
                .debug_selector(move || id.into())
                .small()
                .label(t(label))
                .on_click(cx.listener(move |_, _, window, cx| {
                    cx.stop_propagation();
                    let office = cx.weak_entity();
                    // This office is being updated until the click ends.
                    window.defer(cx, move |window, cx| {
                        let workspace = window
                            .root::<Root>()
                            .flatten()
                            .and_then(|root| root_workspace(root.read(cx)));
                        if let Some(workspace) = workspace {
                            workspace.update(cx, |ws, cx| open(ws, office, window, cx));
                        }
                    });
                }))
        };
        [
            button(
                "office-new-session",
                "New session",
                Workspace::new_office_session,
            ),
            button(
                "office-resume-session",
                "Resume session",
                Workspace::open_office_sessions,
            ),
        ]
    }

    /// Open the creator on the chosen session's boss.
    fn edit_characters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The choice can change while the creator is open.
        let session = self.selected.clone();
        let boss_before = session.as_deref().and_then(|id| self.world.boss(id));
        let member = CastMember::Boss(boss_before.unwrap_or_default());
        let creator = cx.new(|cx| {
            CharacterCreator::new(creator::saved_file(), member, boss_before, window, cx)
        });
        creator.focus_handle(cx).focus(window, cx);
        let events = cx.subscribe_in(&creator, window, move |this, _, event, window, cx| {
            if let CreatorEvent::Saved { characters, boss } = event {
                let chosen = boss.filter(|chosen| Some(*chosen) != boss_before);
                let cast = cx.global_mut::<Cast>();
                if let (Some(id), Some(boss)) = (&session, chosen) {
                    cast.bosses.insert(id.clone(), boss);
                }
                if let Some(characters) = characters {
                    cast.characters = (**characters).clone();
                }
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
            .flex_wrap()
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
                    .min_w_0()
                    .flex_wrap()
                    .gap_1p5()
                    .children(self.session_buttons(cx))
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
            let [new, resume] = self.session_buttons(cx);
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
                        h_flex()
                            .flex_wrap()
                            .justify_center()
                            .gap_1p5()
                            .child(new.primary())
                            .child(resume),
                    ),
            );
        } else {
            stage = stage
                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    if let Some(id) = this.scene.hit(&this.world, event.position()) {
                        this.choose(id.to_owned(), event.click_count() >= 2, cx);
                    }
                }))
                .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                    if this.zoomed {
                        return;
                    }
                    let delta = event.delta.pixel_delta(window.line_height());
                    let (mut x, mut y) = (f32::from(delta.x), f32::from(delta.y));
                    if event.modifiers.shift && x == 0. {
                        (x, y) = (y, 0.);
                    }
                    let factor = window.scale_factor();
                    this.world.scroll((x * factor, y * factor));
                    cx.notify();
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
