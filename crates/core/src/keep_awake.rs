//! App-wide display inhibition policy. Platform effects stay in the app.

#[derive(Debug, PartialEq, Eq)]
pub enum Transition {
    Acquire,
    Release,
}

pub struct KeepAwake<SessionId> {
    enabled: bool,
    working: std::collections::HashSet<SessionId>,
    shutting_down: bool,
}

impl<SessionId> Default for KeepAwake<SessionId> {
    fn default() -> Self {
        Self {
            enabled: false,
            working: Default::default(),
            shutting_down: false,
        }
    }
}

impl<SessionId: Eq + std::hash::Hash> KeepAwake<SessionId> {
    pub fn set_enabled(&mut self, enabled: bool) -> Option<Transition> {
        self.update(|state| state.enabled = enabled)
    }

    pub fn set_working(&mut self, session: SessionId, working: bool) -> Option<Transition> {
        self.update(|state| {
            if working {
                state.working.insert(session);
            } else {
                state.working.remove(&session);
            }
        })
    }

    pub fn shutdown(&mut self) -> Option<Transition> {
        self.update(|state| {
            state.shutting_down = true;
            state.working.clear();
        })
    }

    fn update(&mut self, change: impl FnOnce(&mut Self)) -> Option<Transition> {
        if self.shutting_down {
            return None;
        }
        let held = self.enabled && !self.working.is_empty();
        change(self);
        match (held, self.enabled && !self.working.is_empty()) {
            (false, true) => Some(Transition::Acquire),
            (true, false) => Some(Transition::Release),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KeepAwake, Transition::*};

    #[test]
    fn enabling_and_disabling_applies_to_sessions_already_working() {
        let mut state = KeepAwake::default();
        assert_eq!(state.set_working(1, true), None);
        assert_eq!(state.set_enabled(true), Some(Acquire));
        assert_eq!(state.set_enabled(true), None);
        assert_eq!(state.set_enabled(false), Some(Release));
        assert_eq!(state.set_enabled(false), None);
        assert_eq!(state.set_enabled(true), Some(Acquire));
        assert_eq!(state.set_working(1, false), Some(Release));
    }

    #[test]
    fn holds_until_the_last_working_session_leaves() {
        let mut state = KeepAwake::default();
        assert_eq!(state.set_enabled(true), None);
        assert_eq!(state.set_working(7, true), Some(Acquire));
        assert_eq!(state.set_working(7, true), None);
        assert_eq!(state.set_working(42, true), None);
        assert_eq!(state.set_working(7, false), None);
        assert_eq!(state.set_working(7, false), None);
        assert_eq!(state.set_working(42, false), Some(Release));
        assert_eq!(state.set_working(42, true), Some(Acquire));
    }

    #[test]
    fn shutdown_releases_once_and_ignores_late_activity() {
        let mut state = KeepAwake::default();
        assert_eq!(state.set_enabled(true), None);
        assert_eq!(state.set_working(1, true), Some(Acquire));
        assert_eq!(state.shutdown(), Some(Release));
        assert_eq!(state.shutdown(), None);
        assert_eq!(state.set_working(2, true), None);
        assert_eq!(state.set_enabled(true), None);
    }
}
