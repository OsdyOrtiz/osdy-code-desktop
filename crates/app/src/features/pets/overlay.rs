//! The pet in a window's bottom-right corner. It follows the agent of the
//! visible tab and repaints only itself, once per animation frame.

use std::time::{Duration, Instant};

use gentle_core::pets::{AgentSignals, CELL_HEIGHT, CELL_WIDTH, FAILED_HOLD_MS, PetState};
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
}

impl Render for PetOverlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(sheet) = super::sheet(cx) else {
            self._tick = Task::ready(());
            return div().into_any_element();
        };
        let failed_ago = self
            .failed_since
            .map(|since| since.elapsed().as_millis() as u64);
        let state = gentle_core::pets::state_for(AgentSignals {
            running: self.turn.running,
            awaiting_user: self.turn.awaiting_user,
            reviewing: self.turn.reviewing,
            failed_ago_ms: failed_ago,
        });
        if state != self.state {
            self.state = state;
            self.since = Instant::now();
        }
        let reduce_motion = cx.reduce_motion();
        let elapsed = self.since.elapsed().as_millis() as u64;
        let (cell, next_frame) = gentle_core::pets::frame_at(state, elapsed, reduce_motion);
        // Wake for the next frame, or when a failure stops showing.
        let failure_ends = failed_ago
            .filter(|_| state == PetState::Failed)
            .map(|ago| FAILED_HOLD_MS.saturating_sub(ago));
        let wake = match (next_frame, failure_ends) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self._tick = match wake {
            Some(ms) => cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms.max(1)))
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }),
            None => Task::ready(()),
        };
        let Some(image) = sheet.cell(cell) else {
            return div().into_any_element();
        };
        let scale = super::settings(cx).size.scale();
        // No mouse handlers: clicks reach whatever is under the pet.
        img(ImageSource::Render(image))
            .debug_selector(|| "pet-overlay".into())
            .absolute()
            .right(RIGHT)
            .bottom(BOTTOM)
            .w(px(CELL_WIDTH as f32 * scale))
            .h(px(CELL_HEIGHT as f32 * scale))
            .into_any_element()
    }
}
