//! The window's draggable pet. It follows the agent in the visible tab and
//! repaints itself for animation frames and changes in pointer direction.

use std::time::{Duration, Instant};

use gentle_core::pets::{
    self, AgentSignals, CELL_HEIGHT, CELL_WIDTH, Cell, FAILED_HOLD_MS, PetState, SpriteVersion,
};
use gpui_kit::*;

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

struct Drag {
    grab: Point<Pixels>,
    pointer: Point<Pixels>,
    state: PetState,
}

struct Pointer {
    position: Point<Pixels>,
    moved_at: Instant,
}

fn pet_size(scale: f32, viewport: Size<Pixels>) -> Size<Pixels> {
    let (width, height) = (CELL_WIDTH as f32, CELL_HEIGHT as f32);
    let fit = scale
        .min(f32::from(viewport.width) / width)
        .min(f32::from(viewport.height) / height);
    size(px(width * fit), px(height * fit))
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
    _observe: Option<Subscription>,
    _settings: Subscription,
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
}

impl PetOverlay {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            session: None,
            _observe: None,
            _settings: cx.observe_global::<super::Pets>(|_, cx| cx.notify()),
            turn: Turn::default(),
            failed_since: None,
            state: PetState::Idle,
            since: Instant::now(),
            drag: None,
            pointer: None,
            look: None,
            _tick: Task::ready(()),
        }
    }

    /// Follow `session` (the visible tab's agent), or none.
    pub fn follow(&mut self, session: Option<Entity<SessionView>>, cx: &mut Context<Self>) {
        let id = session.as_ref().map(Entity::entity_id);
        if id == self.session {
            return;
        }
        self.session = id;
        self._observe = session
            .as_ref()
            .map(|session| cx.observe(session, |this, session, cx| this.read(&session, cx)));
        match session {
            Some(session) => self.read(&session, cx),
            None => self.set_turn(Turn::default(), cx),
        }
    }

    fn read(&mut self, session: &Entity<SessionView>, cx: &mut Context<Self>) {
        let turn = session.read(cx).pet_turn();
        self.set_turn(turn, cx);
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
        let offset = drag.offset(pet_size(settings.size.scale(), viewport), viewport);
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
        let Some(sheet) = super::sheet(cx) else {
            self.drag = None;
            self.pointer = None;
            self.look = None;
            self._tick = Task::ready(());
            return div().into_any_element();
        };
        let failed_ago = self
            .failed_since
            .map(|since| since.elapsed().as_millis() as u64);
        let state = self.drag.as_ref().map_or_else(
            || {
                pets::state_for(AgentSignals {
                    running: self.turn.running,
                    awaiting_user: self.turn.awaiting_user,
                    reviewing: self.turn.reviewing,
                    failed_ago_ms: failed_ago,
                })
            },
            |drag| drag.state,
        );
        if state != self.state {
            self.state = state;
            self.since = Instant::now();
        }
        let viewport = window.viewport_size();
        let settings = super::settings(cx);
        let pet = pet_size(settings.size.scale(), viewport);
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
        let reduce_motion = cx.reduce_motion();
        let can_look = state == PetState::Idle
            && self.drag.is_none()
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
        let entity = cx.entity();
        div()
            .debug_selector(|| "pet-overlay".into())
            .absolute()
            .right(px(right))
            .bottom(px(bottom))
            .w(pet.width)
            .h(pet.height)
            .occlude()
            .cursor_grab()
            .child(img(ImageSource::Render(image)).size_full())
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        let pressed = entity.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble
                                && event.button == MouseButton::Left
                                && hitbox.is_hovered(window)
                            {
                                pressed.update(cx, |this, cx| {
                                    this.drag = Some(Drag {
                                        grab: event.position - bounds.origin,
                                        pointer: event.position,
                                        state: PetState::Idle,
                                    });
                                    this.pointer = None;
                                    cx.notify();
                                    cx.stop_propagation();
                                });
                            }
                        });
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
                            if phase == DispatchPhase::Capture && event.button == MouseButton::Left
                            {
                                released.update(cx, |this, cx| {
                                    this.drop_pet(event.position, window, cx)
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }
}
