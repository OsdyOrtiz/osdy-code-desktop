//! The window's draggable pet. It animates from every agent's activity
//! (`super::activity`), speaks and sounds only for the agent in the visible
//! tab, and repaints itself for animation frames and changes in pointer
//! direction.

use std::time::{Duration, Instant};

use gentle_core::pet_voice::{Bubble, BubbleEvent, BubblePacer, MessageLevel, SoundCue};
use gentle_core::pets::{
    self, AgentSignals, CELL_HEIGHT, CELL_WIDTH, Cell, FAILED_HOLD_MS, PetState, SpriteVersion,
};
use gpui_kit::*;

use super::voice;

use crate::features::session::SessionView;

/// What the pet needs to know about an agent's turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub running: bool,
    pub awaiting_user: bool,
    pub reviewing: bool,
    /// The last turn ended in an error.
    pub failed: bool,
}

/// How far the pet stays from the window's right and bottom edges; the
/// bottom clears the composer's buttons.
const RIGHT: Pixels = px(18.);
const BOTTOM: Pixels = px(132.);
const LOOK_HOLD: Duration = Duration::from_secs(3);
pub(super) const BUBBLE_WIDTH: Pixels = px(244.);
pub(super) const BUBBLE_HEIGHT: Pixels = px(48.);
pub(super) const BUBBLE_GAP: Pixels = px(4.);

struct Drag {
    grab: Point<Pixels>,
    pointer: Point<Pixels>,
    state: PetState,
}

struct Pointer {
    position: Point<Pixels>,
    moved_at: Instant,
}

pub(super) fn sprite_size(scale: f32) -> Size<Pixels> {
    let (width, height) = pets::sprite_size(scale);
    size(px(width), px(height))
}

fn pet_size(scale: f32, viewport: Size<Pixels>) -> Size<Pixels> {
    let fit = scale
        .min(f32::from(viewport.width) / CELL_WIDTH as f32)
        .min(f32::from(viewport.height) / CELL_HEIGHT as f32);
    sprite_size(fit)
}

fn clamped(offset: (f32, f32), pet: Size<Pixels>, viewport: Size<Pixels>) -> (f32, f32) {
    pets::clamp_offset(
        offset,
        (pet.width.into(), pet.height.into()),
        (viewport.width.into(), viewport.height.into()),
    )
}

impl Drag {
    fn offset(&self, pet: Size<Pixels>, viewport: Size<Pixels>) -> (f32, f32) {
        let origin = self.pointer - self.grab;
        clamped(
            (
                (viewport.width - pet.width - origin.x).into(),
                (viewport.height - pet.height - origin.y).into(),
            ),
            pet,
            viewport,
        )
    }
}

fn look_at(position: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<Cell> {
    let center = bounds.center();
    pets::look_cell(
        (position.x - center.x).into(),
        (position.y - center.y).into(),
        f32::from(bounds.size.width) / 2.,
    )
}

pub struct PetOverlay {
    session: Option<EntityId>,
    followed: Option<WeakEntity<SessionView>>,
    _observe: Option<Subscription>,
    _settings: Subscription,
    _activity: Subscription,
    turn: Turn,
    /// When the turn on record started failing.
    failed_since: Option<Instant>,
    state: PetState,
    /// When `state` started, so its loop begins at the first frame.
    since: Instant,
    drag: Option<Drag>,
    pointer: Option<Pointer>,
    look: Option<Cell>,
    _tick: Task<()>,
    message_level: MessageLevel,
    bubbles: BubblePacer,
    last_bubble: Option<Bubble>,
    bubble_clock: Instant,
    _bubble_tick: Task<()>,
    looking_at_tab: bool,
    #[cfg(any(target_os = "macos", windows))]
    desktop: Option<super::desktop::Sprite>,
}

impl PetOverlay {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            session: None,
            followed: None,
            _observe: None,
            _settings: cx.observe_global::<super::Pets>(|this, cx| {
                this.update_message_level(super::settings(cx).messages);
                if this.shows_pet(cx) {
                    this.refresh_bubble(false, cx);
                }
                cx.notify();
            }),
            _activity: super::activity::observe(cx, |this, cx| {
                if this.shows_pet(cx) {
                    this.refresh_bubble(false, cx);
                }
                cx.notify();
            }),
            turn: Turn::default(),
            failed_since: None,
            state: PetState::Idle,
            since: Instant::now(),
            drag: None,
            pointer: None,
            look: None,
            _tick: Task::ready(()),
            message_level: super::settings(cx).messages,
            bubbles: BubblePacer::default(),
            last_bubble: None,
            bubble_clock: Instant::now(),
            _bubble_tick: Task::ready(()),
            looking_at_tab: false,
            #[cfg(any(target_os = "macos", windows))]
            desktop: None,
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    pub(super) fn desktop(window: &Window, cx: &mut Context<Self>) -> Self {
        let mut pet = Self::new(cx);
        pet.desktop = Some(super::desktop::Sprite::new(window, cx));
        pet
    }

    #[cfg(any(target_os = "macos", windows))]
    pub(super) fn poll_desktop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desktop) = self.desktop.as_mut() else {
            return;
        };
        let (pointer, changed) = desktop.poll(window, cx);
        let sprite = desktop.bounds();
        let moved = pointer.is_some_and(|position| {
            self.track_pointer(position)
                && self.state == PetState::Idle
                && !cx.reduce_motion()
                && super::sheet(cx).is_some_and(|sheet| sheet.version == SpriteVersion::V2)
                && look_at(position, sprite) != self.look
        });
        if changed || moved {
            cx.notify();
        }
    }

    /// Follow `session` (the visible tab's agent), or none.
    pub fn follow(
        &mut self,
        session: Option<Entity<SessionView>>,
        looking_at_tab: bool,
        cx: &mut Context<Self>,
    ) {
        self.looking_at_tab = looking_at_tab;
        let id = session.as_ref().map(Entity::entity_id);
        if id == self.session {
            return;
        }
        self.session = id;
        self.followed = session.as_ref().map(Entity::downgrade);
        self.clear_bubble();
        self.turn = Turn::default();
        self.failed_since = None;
        self._observe = session
            .as_ref()
            .map(|session| cx.observe(session, |this, session, cx| this.read(&session, cx)));
        if let Some(session) = session {
            self.set_turn(session.read(cx).pet_turn(), cx);
        }
        if self.shows_pet(cx) {
            self.refresh_bubble(false, cx);
        }
        cx.notify();
    }

    fn read(&mut self, session: &Entity<SessionView>, cx: &mut Context<Self>) {
        let previous = self.visible_state(cx);
        let turn = session.read(cx).pet_turn();
        self.set_turn(turn, cx);
        let state = self.visible_state(cx);
        self.update_message_level(super::settings(cx).messages);
        if !self.shows_pet(cx) {
            return;
        }
        if let Some(cue) = SoundCue::for_transition(previous, state) {
            let looking = Some(self.looking_at_tab);
            #[cfg(any(target_os = "macos", windows))]
            let looking = if self.is_desktop() {
                super::desktop::source_active(self.session, cx)
            } else {
                looking
            };
            if let Some(looking) = looking {
                voice::play(cue, super::settings(cx).sound.enabled, looking, cx);
            }
        }
        self.refresh_bubble(true, cx);
    }

    /// Offer another agent's waiting question first. Only a change in the
    /// visible agent (`visible`) offers its own bubble: switching tabs, a
    /// settings change or another agent's activity must not replay an old
    /// tool result from its transcript.
    fn refresh_bubble(&mut self, visible: bool, cx: &mut Context<Self>) {
        let state = self.visible_state(cx);
        let elsewhere = if state == PetState::Waiting {
            None
        } else {
            super::activity::waiting_elsewhere(self.session, cx).and_then(|place| {
                self.message_level
                    .select(BubbleEvent::WaitingElsewhere(&place))
            })
        };
        if elsewhere.is_none() && !visible {
            return;
        }
        let candidate = elsewhere.or_else(|| {
            self.followed
                .as_ref()
                .and_then(WeakEntity::upgrade)
                .and_then(|session| session.read(cx).pet_bubble(self.message_level, state))
        });
        let Some(candidate) = candidate else {
            self.last_bubble = None;
            return;
        };
        if self.last_bubble.as_ref() == Some(&candidate) {
            return;
        }
        let now = self.bubble_ms();
        if self.bubbles.offer(candidate.clone(), now) {
            self.last_bubble = Some(candidate);
            if let Some(ms) = self.bubbles.remaining_ms(now) {
                self._bubble_tick = cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(ms))
                        .await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                });
            }
            cx.notify();
        }
    }

    fn is_desktop(&self) -> bool {
        #[cfg(any(target_os = "macos", windows))]
        return self.desktop.is_some();
        #[cfg(not(any(target_os = "macos", windows)))]
        false
    }

    fn shows_pet(&self, cx: &App) -> bool {
        self.is_desktop() == super::desktop_placement(cx) && super::sheet(cx).is_some()
    }

    fn bubble_ms(&self) -> u64 {
        self.bubble_clock.elapsed().as_millis() as u64
    }

    fn clear_bubble(&mut self) {
        self.bubbles.clear();
        self.last_bubble = None;
        self._bubble_tick = Task::ready(());
    }

    fn update_message_level(&mut self, level: MessageLevel) {
        if level != self.message_level {
            self.message_level = level;
            self.clear_bubble();
        }
    }

    fn set_turn(&mut self, turn: Turn, cx: &mut Context<Self>) {
        if turn == self.turn {
            return;
        }
        if !turn.failed {
            self.failed_since = None;
        } else if !self.turn.failed {
            self.failed_since = Some(Instant::now());
        }
        self.turn = turn;
        cx.notify();
    }

    /// The visible agent alone; its bubble and sounds follow this.
    fn visible_signals(&self, cx: &App) -> AgentSignals {
        AgentSignals {
            running: self.turn.running,
            awaiting_user: self.turn.awaiting_user,
            reviewing: self.turn.reviewing,
            background: false,
            failed_ago_ms: self.failed_ago(cx),
        }
    }

    fn visible_state(&self, cx: &App) -> PetState {
        pets::state_for(self.visible_signals(cx))
    }

    /// Every agent, the visible one included even before it reports.
    fn signals(&self, cx: &App) -> AgentSignals {
        AgentSignals::merge([super::activity::signals(cx), self.visible_signals(cx)])
    }

    /// What the pet plays when nobody drags it.
    pub(crate) fn agent_state(&self, cx: &App) -> PetState {
        pets::state_for(self.signals(cx))
    }

    fn failed_ago(&self, cx: &App) -> Option<u64> {
        if !self.turn.failed {
            return None;
        }
        self.session
            .and_then(|id| super::activity::failed_ago(id, cx))
            .unwrap_or_else(|| {
                self.failed_since
                    .map(|since| since.elapsed().as_millis() as u64)
            })
    }

    #[cfg(test)]
    pub(crate) fn state_for_test(&self) -> PetState {
        self.state
    }

    fn look_remaining(&self) -> Option<Duration> {
        LOOK_HOLD.checked_sub(self.pointer.as_ref()?.moved_at.elapsed())
    }

    fn track_pointer(&mut self, position: Point<Pixels>) -> bool {
        if self
            .pointer
            .as_ref()
            .is_some_and(|p| p.position == position)
        {
            return false;
        }
        self.pointer = Some(Pointer {
            position,
            moved_at: Instant::now(),
        });
        true
    }

    fn drop_pet(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        drag.pointer = position;
        let mut settings = super::settings(cx).clone();
        let viewport = window.viewport_size();
        let offset = drag.offset(pet_size(super::size(cx).scale(), viewport), viewport);
        if settings.position != Some(offset) {
            settings.position = Some(offset);
            super::set(settings, cx);
        }
        cx.notify();
        cx.stop_propagation();
    }
}

impl Render for PetOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let desktop = self.is_desktop();
        self.update_message_level(super::settings(cx).messages);
        let Some(sheet) = super::sheet(cx).filter(|_| desktop == super::desktop_placement(cx))
        else {
            self.drag = None;
            self.pointer = None;
            self.look = None;
            self._tick = Task::ready(());
            self.clear_bubble();
            return div().into_any_element();
        };
        let signals = self.signals(cx);
        let failed_ago = signals.failed_ago_ms;
        let drag_state = self.drag.as_ref().map(|drag| drag.state);
        #[cfg(any(target_os = "macos", windows))]
        let drag_state = drag_state.or_else(|| self.desktop.as_ref()?.drag_state());
        let state = drag_state.unwrap_or_else(|| pets::state_for(signals));
        if state != self.state {
            self.state = state;
            self.since = Instant::now();
        }
        let viewport = window.viewport_size();
        #[cfg(any(target_os = "macos", windows))]
        let viewport = self
            .desktop
            .as_ref()
            .map_or(viewport, |sprite| sprite.viewport());
        let settings = super::settings(cx);
        let pet = pet_size(super::size(cx).scale(), viewport);
        let (right, bottom) = self.drag.as_ref().map_or_else(
            || {
                clamped(
                    settings.position.unwrap_or((RIGHT.into(), BOTTOM.into())),
                    pet,
                    viewport,
                )
            },
            |drag| drag.offset(pet, viewport),
        );
        let bounds = Bounds::new(
            point(
                viewport.width - pet.width - px(right),
                viewport.height - pet.height - px(bottom),
            ),
            pet,
        );
        #[cfg(any(target_os = "macos", windows))]
        let bounds = self
            .desktop
            .as_ref()
            .map_or(bounds, |sprite| sprite.bounds());

        let bubble = self
            .bubbles
            .visible(self.bubble_ms())
            .map(voice::text)
            .map(|text| {
                let scale = if desktop {
                    1.
                } else {
                    f32::from(window.rem_size()) / 16.
                };
                let width = (BUBBLE_WIDTH * scale).min(viewport.width);
                let height = (BUBBLE_HEIGHT * scale).min(viewport.height);
                let x = (bounds.center().x - width / 2.).clamp(px(0.), viewport.width - width);
                let above = bounds.origin.y - height - BUBBLE_GAP;
                let below = bounds.origin.y + bounds.size.height + BUBBLE_GAP;
                // Dragging the pet flush to the top can leave no room above it.
                let y = if above < px(0.) && below + height <= viewport.height {
                    below
                } else {
                    above.max(px(0.))
                };
                (Bounds::new(point(x, y), size(width, height)), text)
            });
        let bubble_card = bubble.as_ref().map(|(bounds, text)| {
            voice::card(text.clone())
                .debug_selector(|| "pet-bubble".into())
                .absolute()
                .left(bounds.origin.x)
                .top(bounds.origin.y)
                .w(bounds.size.width)
                .h(bounds.size.height)
        });
        let reduce_motion = cx.reduce_motion();
        let can_look = state == PetState::Idle
            && drag_state.is_none()
            && !reduce_motion
            && sheet.version == SpriteVersion::V2;
        let look_remaining = self.look_remaining().filter(|_| can_look);
        self.look = look_remaining.and_then(|_| look_at(self.pointer.as_ref()?.position, bounds));
        let elapsed = self.since.elapsed().as_millis() as u64;
        let (cell, next_frame) = self.look.map_or_else(
            || pets::frame_at(state, elapsed, reduce_motion),
            |cell| (cell, None),
        );
        // Wake for the next frame, or when a failure stops showing.
        let failure_ends = failed_ago
            .filter(|_| state == PetState::Failed)
            .map(|ago| FAILED_HOLD_MS.saturating_sub(ago));
        let wake = match (next_frame, failure_ends) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self._tick = if let Some(mut remaining) = look_remaining.filter(|_| self.look.is_some()) {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(remaining).await;
                    let Ok(Some(next)) = this.update(cx, |this, cx| {
                        // More motion in the same sector extends the hold without a repaint.
                        let next = this.look_remaining();
                        if next.is_none() {
                            cx.notify();
                        }
                        next
                    }) else {
                        break;
                    };
                    remaining = next;
                }
            })
        } else if let Some(ms) = wake {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms.max(1)))
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
        } else {
            Task::ready(())
        };
        let Some(image) = sheet.cell(cell) else {
            return div().into_any_element();
        };
        #[cfg(any(target_os = "macos", windows))]
        if let Some(sprite) = self.desktop.as_mut() {
            sprite.set_bubble(bubble.map(|(bounds, _)| bounds));
            let sprite = div()
                .absolute()
                .left(bounds.origin.x)
                .top(bounds.origin.y)
                .w(bounds.size.width)
                .h(bounds.size.height)
                .cursor_grab()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        if this
                            .desktop
                            .as_mut()
                            .is_some_and(|sprite| sprite.pick_up(window))
                        {
                            this.pointer = None;
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }),
                )
                .child(
                    img(ImageSource::Render(image))
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .w(bounds.size.width)
                        .h(bounds.size.height),
                );
            return div()
                .size_full()
                .child(sprite)
                .children(bubble_card)
                .into_any_element();
        }
        let entity = cx.entity();
        let sprite = div()
            .debug_selector(|| "pet-overlay".into())
            .absolute()
            .right(px(right))
            .bottom(px(bottom))
            .w(pet.width)
            .h(pet.height)
            .occlude()
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.drag = Some(Drag {
                        grab: event.position - bounds.origin,
                        pointer: event.position,
                        state: PetState::Idle,
                    });
                    this.pointer = None;
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(
                img(ImageSource::Render(image))
                    .debug_selector(|| "pet-overlay-artwork".into())
                    .size_full(),
            )
            // Track look and active drags even when the pointer is outside the pet.
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, (), window, _| {
                        let moved = entity.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            moved.update(cx, |this, cx| {
                                if let Some(drag) = &mut this.drag {
                                    if event.position != drag.pointer {
                                        let dx = event.position.x - drag.pointer.x;
                                        drag.state = pets::drag_state(dx.into(), drag.state);
                                        drag.pointer = event.position;
                                        cx.notify();
                                    }
                                    cx.stop_propagation();
                                } else if this.track_pointer(event.position)
                                    && can_look
                                    && look_at(event.position, bounds) != this.look
                                {
                                    cx.notify();
                                }
                            });
                        });
                        let released = entity.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            // Release can arrive before a frame has painted the drag.
                            if phase == DispatchPhase::Capture
                                && event.button == MouseButton::Left
                                && released.read(cx).drag.is_some()
                            {
                                released.update(cx, |this, cx| {
                                    this.drop_pet(event.position, window, cx)
                                });
                            }
                        });
                    },
                )
                .absolute(),
            );
        div()
            .debug_selector(|| "pet-overlay-viewport".into())
            .absolute()
            .size_full()
            .child(sprite)
            .children(bubble_card)
            .into_any_element()
    }
}
