use std::time::Duration;

use super::protocol::{self, Agents, Event, MAX_FRAME, Workspace};
use super::wire::TEXT_LIMIT;

pub fn reply_frame(id: &str, agents: Agents) -> Option<String> {
    fit(
        agents,
        |agents| &mut agents.workspaces,
        |agents| protocol::result(id, agents),
    )
}

pub fn change_frame(agents: Agents) -> Option<String> {
    fit(
        Event::AgentsChanged(agents),
        |event| match event {
            Event::AgentsChanged(agents) => &mut agents.workspaces,
            _ => unreachable!("only inventory events use inventory fitting"),
        },
        Event::frame,
    )
}

/// Check the full envelope on every pass. Never remove a dialog or option.
fn fit<T>(
    mut inventory: T,
    workspaces: impl Fn(&mut T) -> &mut [Workspace],
    frame: impl Fn(&T) -> String,
) -> Option<String> {
    let original = frame(&inventory);
    if original.len() <= MAX_FRAME {
        return Some(original);
    }
    for limit in [TEXT_LIMIT / 2, 0] {
        for dialog in workspaces(&mut inventory)
            .iter_mut()
            .flat_map(|workspace| &mut workspace.tabs)
            .flat_map(|tab| &mut tab.agents)
            .flat_map(|agent| &mut agent.dialogs)
        {
            dialog.cut(limit);
        }
        let fitted = frame(&inventory);
        if fitted.len() <= MAX_FRAME {
            return Some(fitted);
        }
    }
    None
}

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
        let event = self
            .0
            .as_ref()
            .map(|_| Event::AgentsChanged(agents.clone()));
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
    use crate::remote::protocol::{
        Agent, AgentState, Badge, Dialog, DialogKind, Tab, WorkspaceGroup,
    };
    use serde_json::Value;

    fn with_dialogs(options: Vec<String>) -> Agents {
        let mut agents = inventory("Work");
        agents.workspaces[0].tabs.push(Tab {
            id: "t1".into(),
            title: "Work".into(),
            started: true,
            terminals: vec![],
            agents: vec![Agent {
                id: "a1".into(),
                title: "Agent".into(),
                cwd: "/project".into(),
                state: AgentState::Ready,
                light: None,
                running: false,
                mode: None,
                dialogs: ["d1", "d2"]
                    .into_iter()
                    .map(|id| {
                        Dialog::fit(
                            "a1",
                            id.into(),
                            "Pick".into(),
                            DialogKind::Select {
                                options: options.clone(),
                            },
                            Some(3000),
                        )
                        .unwrap()
                    })
                    .collect(),
            }],
        });
        agents
    }

    fn frames(agents: Agents, id: &str) -> [Option<String>; 2] {
        [reply_frame(id, agents.clone()), change_frame(agents)]
    }

    fn assert_fitted(agents: Agents, count: usize, empty: bool) {
        // The reply must account for JSON escaping in the actual echoed id.
        let id = "\0".repeat(256);
        for (key, frame) in ["result", "data"].into_iter().zip(frames(agents, &id)) {
            let frame = frame.unwrap();
            assert!(frame.len() <= MAX_FRAME, "{key}: {} bytes", frame.len());
            let json: Value = serde_json::from_str(&frame).unwrap();
            let dialogs = json[key]["workspaces"][0]["tabs"][0]["agents"][0]["dialogs"]
                .as_array()
                .unwrap();
            assert_eq!(dialogs.len(), 2);
            for (dialog, id) in dialogs.iter().zip(["d1", "d2"]) {
                assert_eq!(dialog["id"], id);
                assert_eq!(dialog["kind"], "select");
                assert_eq!(dialog["timeoutMs"], 3000);
                assert_eq!(dialog["truncated"], true);
                let options = dialog["options"].as_array().unwrap();
                assert_eq!(options.len(), count);
                assert!(
                    options
                        .iter()
                        .all(|text| text.as_str().unwrap().is_empty() == empty)
                );
            }
        }
    }

    #[test]
    fn aggregate_of_two_individually_fitted_dialogs_is_fitted_for_both_envelopes() {
        let text = "é".repeat(8 * 1024);
        let agents = with_dialogs(vec![text; 36]);
        assert!(protocol::result("r", &agents).len() > MAX_FRAME);
        assert_fitted(agents, 36, false);
    }

    #[test]
    fn inventory_can_reduce_options_to_empty_strings_without_dropping_any() {
        let options = ["x", "y"]
            .into_iter()
            .cycle()
            .take(150_000)
            .map(str::to_owned)
            .collect();
        assert_fitted(with_dialogs(options), 150_000, true);
    }

    #[test]
    fn inventories_that_cannot_fit_at_the_minimum_have_no_frame() {
        let mut agents = with_dialogs(vec!["Yes".into(), "No".into()]);
        for dialog in &mut agents.workspaces[0].tabs[0].agents[0].dialogs {
            dialog.id = "x".repeat(MAX_FRAME / 2);
        }
        assert_eq!(
            frames(agents, "r").map(|frame| frame.map(|s| s.len())),
            [None, None]
        );
    }

    #[test]
    fn an_inventory_that_fits_is_sent_unchanged() {
        let agents = with_dialogs(vec!["Yes".into(), "No".into()]);
        let expected = [
            Some(protocol::result("r", &agents)),
            Some(Event::AgentsChanged(agents.clone()).frame()),
        ];
        assert_eq!(frames(agents, "r"), expected);
    }

    fn inventory(name: &str) -> Agents {
        Agents {
            workspaces: vec![Workspace {
                id: "w1".into(),
                name: name.into(),
                root: "/project".into(),
                badge: None,
                group: None,
                tabs: vec![],
            }],
            groups: vec![],
        }
    }

    fn badge(color: Option<&str>, icon: Option<&str>) -> Option<Badge> {
        Some(Badge {
            color: color.map(str::to_owned),
            icon: icon.map(str::to_owned),
        })
    }

    #[test]
    fn badges_carry_only_the_attributes_the_person_set() {
        let mut agents = inventory("Work");
        agents.workspaces.push(agents.workspaces[0].clone());
        agents.workspaces.push(agents.workspaces[0].clone());
        agents.workspaces[0].badge = badge(Some("#A1B2C3"), Some("rocket"));
        agents.workspaces[1].badge = badge(None, Some("map_pin"));
        let json: Value = serde_json::from_str(&protocol::result("r", &agents)).unwrap();
        let spaces = json["result"]["workspaces"].as_array().unwrap();
        assert_eq!(
            spaces[0]["badge"],
            serde_json::json!({"color": "#A1B2C3", "icon": "rocket"})
        );
        assert_eq!(spaces[1]["badge"], serde_json::json!({"icon": "map_pin"}));
        assert!(spaces[2].as_object().unwrap().get("badge").is_none());
    }

    #[test]
    fn a_badge_change_alone_produces_an_event_for_that_workspace_only() {
        let mut seen = Inventory::default();
        let mut before = inventory("Work");
        before.workspaces.push(before.workspaces[0].clone());
        before.workspaces[1].id = "w2".into();
        before.workspaces[0].badge = badge(Some("#A1B2C3"), Some("rocket"));
        before.workspaces[1].badge = badge(Some("#112233"), Some("leaf"));
        assert_eq!(seen.observe(before.clone()), None);
        let mut after = before.clone();
        after.workspaces[0].badge = badge(Some("#445566"), Some("rocket"));
        let Some(Event::AgentsChanged(Agents { workspaces, .. })) = seen.observe(after.clone())
        else {
            panic!("a color change must produce an event");
        };
        assert_eq!(workspaces[0].badge, badge(Some("#445566"), Some("rocket")));
        assert_eq!(workspaces[1], before.workspaces[1]);
        let mut icon = after.clone();
        icon.workspaces[0].badge = badge(Some("#445566"), Some("bug"));
        let Some(Event::AgentsChanged(Agents { workspaces, .. })) = seen.observe(icon) else {
            panic!("an icon change must produce an event");
        };
        assert_eq!(workspaces[0].badge, badge(Some("#445566"), Some("bug")));
        assert_eq!(workspaces[1], before.workspaces[1]);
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
            Some(Event::AgentsChanged(after.clone()))
        );
        assert_eq!(seen.observe(after), None);
    }

    #[test]
    fn workspace_group_inventory_always_includes_the_groups_array() {
        for (key, frame) in ["result", "data"]
            .into_iter()
            .zip(frames(inventory("Work"), "r"))
        {
            let json: Value = serde_json::from_str(&frame.unwrap()).unwrap();
            assert_eq!(json[key]["groups"], serde_json::json!([]));
            assert!(json[key]["workspaces"][0].get("group").is_none());
        }
    }

    #[test]
    fn workspace_group_inventory_lists_empty_groups_and_optional_membership() {
        let mut agents = inventory("Work");
        agents.groups = vec![
            WorkspaceGroup {
                id: "empty".into(),
                name: "Empty".into(),
                badge: None,
                collapsed: true,
            },
            WorkspaceGroup {
                id: "group".into(),
                name: "Projects".into(),
                badge: badge(Some("#A1B2C3"), Some("map_pin")),
                collapsed: false,
            },
        ];
        agents.workspaces[0].group = Some("group".into());
        for (key, frame) in ["result", "data"].into_iter().zip(frames(agents, "r")) {
            let json: Value = serde_json::from_str(&frame.unwrap()).unwrap();
            assert_eq!(
                json[key]["groups"],
                serde_json::json!([
                    {"id":"empty","name":"Empty","collapsed":true},
                    {"id":"group","name":"Projects","badge":{"icon":"map_pin","color":"#A1B2C3"},"collapsed":false}
                ])
            );
            assert_eq!(json[key]["workspaces"][0]["group"], "group");
        }
    }

    #[test]
    fn workspace_group_changes_alone_produce_inventory_events() {
        let mut current = inventory("Work");
        let mut seen = Inventory::default();
        assert_eq!(seen.observe(current.clone()), None);
        let mut group = WorkspaceGroup {
            id: "group".into(),
            name: "Projects".into(),
            badge: None,
            collapsed: false,
        };
        let mut changed = |current: &Agents| {
            assert_eq!(
                seen.observe(current.clone()),
                Some(Event::AgentsChanged(current.clone()))
            );
            assert_eq!(seen.observe(current.clone()), None);
        };
        current.groups.push(group.clone());
        changed(&current);
        group.name = "Renamed".into();
        current.groups[0] = group.clone();
        changed(&current);
        group.badge = badge(Some("#112233"), Some("leaf"));
        current.groups[0] = group.clone();
        changed(&current);
        group.collapsed = true;
        current.groups[0] = group;
        changed(&current);
        current.workspaces[0].group = Some("group".into());
        changed(&current);
        current.workspaces[0].group = None;
        changed(&current);
        current.groups.clear();
        changed(&current);
    }

    #[test]
    fn inventory_events_are_at_least_half_a_second_apart() {
        assert!(!event_due(Duration::from_millis(499)));
        assert!(event_due(Duration::from_millis(500)));
        assert!(event_due(Duration::from_secs(1)));
    }
}
