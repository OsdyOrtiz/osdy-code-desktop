//! What every live agent is doing, so the Pal animates from all of them:
//! every tab, workspace and window, floating agents included. Each
//! `SessionView` reports here when its chrome syncs and leaves on release.

use std::time::Instant;

use gentle_core::pets::AgentSignals;
use gpui_kit::{App, EntityId, Global};

use super::Turn;

#[derive(Clone, PartialEq)]
struct Agent {
    id: EntityId,
    turn: Turn,
    /// Subagents or background jobs are running.
    background: bool,
    /// When its last turn started showing as failed.
    failed_since: Option<Instant>,
    /// Its folder's name, to say where it waits.
    place: String,
}

impl Agent {
    fn signals(&self) -> AgentSignals {
        AgentSignals {
            running: self.turn.running,
            awaiting_user: self.turn.awaiting_user,
            reviewing: self.turn.reviewing,
            background: self.background,
            failed_ago_ms: self.failed_ago(),
        }
    }

    fn failed_ago(&self) -> Option<u64> {
        self.failed_since
            .map(|since| since.elapsed().as_millis() as u64)
    }
}

#[derive(Default)]
struct Activity {
    agents: Vec<Agent>,
}

impl Global for Activity {}

fn agent(id: EntityId, cx: &App) -> Option<&Agent> {
    cx.try_global::<Activity>()?
        .agents
        .iter()
        .find(|agent| agent.id == id)
}

/// The recorded failure age, distinguishing an agent that hasn't reported
/// from one that has reported but isn't failing.
pub(super) fn failed_ago(id: EntityId, cx: &App) -> Option<Option<u64>> {
    Some(agent(id, cx)?.failed_ago())
}

/// Record what agent `id` does now. Observers of the Pal hear only real
/// changes, since chrome syncs run on every streamed event.
pub(crate) fn report(id: EntityId, turn: Turn, background: bool, place: &str, cx: &mut App) {
    let current = agent(id, cx);
    let failed_since = match current {
        Some(agent) if turn.failed && agent.turn.failed => agent.failed_since,
        _ => turn.failed.then(Instant::now),
    };
    let agent = Agent {
        id,
        turn,
        background,
        failed_since,
        place: place.to_owned(),
    };
    if current == Some(&agent) {
        return;
    }
    let agents = &mut cx.default_global::<Activity>().agents;
    match agents.iter_mut().find(|known| known.id == id) {
        Some(known) => *known = agent,
        None => agents.push(agent),
    }
}

/// Agent `id` is gone.
pub(crate) fn forget(id: EntityId, cx: &mut App) {
    let known = cx
        .try_global::<Activity>()
        .is_some_and(|activity| activity.agents.iter().any(|agent| agent.id == id));
    if known {
        cx.global_mut::<Activity>()
            .agents
            .retain(|agent| agent.id != id);
    }
}

/// Every agent as one.
pub(crate) fn signals(cx: &App) -> AgentSignals {
    cx.try_global::<Activity>()
        .map_or_else(AgentSignals::default, |activity| {
            AgentSignals::merge(activity.agents.iter().map(Agent::signals))
        })
}

/// The folder of an agent other than `visible` that waits for the person.
pub(super) fn waiting_elsewhere(visible: Option<EntityId>, cx: &App) -> Option<String> {
    cx.try_global::<Activity>()?
        .agents
        .iter()
        .find(|agent| agent.turn.awaiting_user && Some(agent.id) != visible)
        .map(|agent| agent.place.clone())
}

/// Observe changes to any agent's activity.
pub(super) fn observe<T: 'static>(
    cx: &mut gpui_kit::Context<T>,
    mut changed: impl FnMut(&mut T, &mut gpui_kit::Context<T>) + 'static,
) -> gpui_kit::Subscription {
    cx.observe_global::<Activity>(move |this, cx| changed(this, cx))
}
