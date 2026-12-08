use std::time::Duration;

use super::protocol::{Agents, Event};

pub const INVENTORY_INTERVAL: Duration = Duration::from_millis(500);

pub fn event_due(since_last: Duration) -> bool {
    since_last >= INVENTORY_INTERVAL
}

/// Compare inventory values independently of the trigger. The first read
/// sets the baseline; a client asks for it with `list_agents`.
#[derive(Default)]
pub struct Inventory(Option<Agents>);

impl Inventory {
    pub fn observe(&mut self, agents: Agents) -> Option<Event> {
        if self.0.as_ref() == Some(&agents) {
            return None;
        }
        let event = self.0.as_ref().map(|_| Event::AgentsChanged {
            workspaces: agents.workspaces.clone(),
        });
        self.0 = Some(agents);
        event
    }
}

/// Tab allocators are window-local. Scope their ids without using a
/// workspace name, index or root: tabs can move between spaces.
pub fn tab_id(window: u64, tab: usize) -> String {
    format!("t{window}.{tab}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::protocol::Workspace;

    fn inventory(name: &str) -> Agents {
        Agents {
            workspaces: vec![Workspace {
                id: "w1".into(),
                name: name.into(),
                root: "/project".into(),
                tabs: vec![],
            }],
        }
    }

    #[test]
    fn tab_identity_is_stable_and_scoped_to_its_window() {
        let id = tab_id(1, 23);
        assert_eq!(tab_id(1, 23), id);
        assert_ne!(tab_id(1, 24), id);
        assert_ne!(tab_id(2, 23), id);
        assert_ne!(tab_id(12, 3), id);
    }

    #[test]
    fn only_a_changed_snapshot_produces_an_event() {
        let mut seen = Inventory::default();
        let before = inventory("Work");
        let after = inventory("Work renamed");
        assert_eq!(seen.observe(before.clone()), None);
        assert_eq!(seen.observe(before), None);
        assert_eq!(
            seen.observe(after.clone()),
            Some(Event::AgentsChanged {
                workspaces: after.workspaces.clone()
            })
        );
        assert_eq!(seen.observe(after), None);
    }

    #[test]
    fn inventory_events_are_at_least_half_a_second_apart() {
        assert!(!event_due(Duration::from_millis(499)));
        assert!(event_due(Duration::from_millis(500)));
        assert!(event_due(Duration::from_secs(1)));
    }
}
