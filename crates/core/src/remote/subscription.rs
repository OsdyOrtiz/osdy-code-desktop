//! The wire state of one phone's transcript subscription.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{
    activity::Activity,
    composer::Composer,
    git::Git,
    protocol::{Event, MAX_FRAME},
    wire::{self, Item, Update},
};

const PATCH_INTERVAL: Duration = Duration::from_millis(100);

#[derive(PartialEq, Eq)]
pub struct Conversation {
    pub id: u64,
    pub items: Vec<Item>,
    pub running: bool,
    pub activity: Activity,
    pub git: Git,
    pub composer: Composer,
}

pub struct Frame {
    pub text: String,
    pub is_patch: bool,
}

#[derive(Default)]
pub struct Subscription {
    sent: Option<Arc<Conversation>>,
    omitted: usize,
    epoch: u64,
    last_patch: Option<Instant>,
}

impl Subscription {
    /// Compare to the last state sent, not to intermediate samples. A patch
    /// inside the rate window leaves that baseline alone for the next tick.
    pub fn observe(
        &mut self,
        agent_id: &str,
        current: Arc<Conversation>,
        now: Instant,
        snapshot: bool,
    ) -> Option<Frame> {
        let activity_changed = self
            .sent
            .as_ref()
            .is_some_and(|sent| sent.activity != current.activity);
        let git_changed = self
            .sent
            .as_ref()
            .is_some_and(|sent| sent.git != current.git);
        let composer_changed = self
            .sent
            .as_ref()
            .is_some_and(|sent| sent.composer != current.composer);
        let from = match self.sent.as_ref().filter(|sent| sent.id == current.id) {
            None => {
                self.epoch += 1;
                None
            }
            Some(_) if snapshot => None,
            Some(sent) if Arc::ptr_eq(sent, &current) => return None,
            Some(sent) => match wire::update(&sent.items, self.omitted, &current.items) {
                Update::Snapshot => None,
                Update::Patch { from } => Some(from),
                Update::Unchanged
                    if sent.running != current.running
                        || activity_changed
                        || git_changed
                        || composer_changed =>
                {
                    Some(current.items.len())
                }
                Update::Unchanged => return None,
            },
        };
        if let Some(from) = from {
            if self
                .last_patch
                .is_some_and(|last| now.duration_since(last) < PATCH_INTERVAL)
            {
                return None;
            }
            let text = Event::Patch {
                agent_id: agent_id.to_owned(),
                epoch: self.epoch,
                from,
                items: current.items[from..].to_vec(),
                running: current.running,
                activity: activity_changed.then(|| current.activity.clone()),
                git: git_changed.then(|| current.git.clone()),
                composer: composer_changed.then(|| current.composer.clone()),
            }
            .frame();
            if text.len() <= MAX_FRAME {
                self.sent = Some(current);
                return Some(Frame {
                    text,
                    is_patch: true,
                });
            }
        }
        let (omitted, text) = fit_snapshot(agent_id, self.epoch, &current);
        self.omitted = omitted;
        self.sent = Some(current);
        Some(Frame {
            text,
            is_patch: false,
        })
    }

    /// Count from completed delivery so a stalled socket cannot compress
    /// two patches into the same rate window.
    pub fn patch_delivered(&mut self, now: Instant) {
        self.last_patch = Some(now);
    }
}

fn fit_snapshot(agent_id: &str, epoch: u64, current: &Conversation) -> (usize, String) {
    let items = &current.items;
    let encode = |omitted| {
        Event::Snapshot {
            agent_id: agent_id.to_owned(),
            epoch,
            omitted,
            items: items[omitted..].to_vec(),
            activity: Some(current.activity.clone()),
            git: Some(current.git.clone()),
            composer: Some(current.composer.clone()),
        }
        .frame()
    };
    let omitted = wire::omitted(items.len());
    let text = encode(omitted);
    if text.len() <= MAX_FRAME {
        return (omitted, text);
    }

    // The encoded size decreases as rows are dropped (including JSON escapes
    // and the changing number of digits in omitted). Keep the longest suffix.
    let (mut low, mut high) = (omitted + 1, items.len());
    let mut fitted = encode(high);
    while low < high {
        let mid = low + (high - low) / 2;
        let text = encode(mid);
        if text.len() <= MAX_FRAME {
            high = mid;
            fitted = text;
        } else {
            low = mid + 1;
        }
    }
    (high, fitted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn state(id: u64, items: &[&str], running: bool) -> Arc<Conversation> {
        Arc::new(Conversation {
            id,
            items: items
                .iter()
                .map(|text| Item::Message {
                    text: (*text).into(),
                    truncated: false,
                })
                .collect(),
            running,
            activity: Activity::default(),
            git: Git::default(),
            composer: Composer::default(),
        })
    }

    fn follow(sub: &mut Subscription, state: Arc<Conversation>, now: Instant) -> Value {
        let Some(frame) = sub.observe("a1", state, now, false) else {
            return Value::Null;
        };
        if frame.is_patch {
            sub.patch_delivered(now);
        }
        serde_json::from_str(&frame.text).unwrap()
    }

    #[test]
    fn snapshots_omit_earlier_rows_and_replace_changes_before_the_retained_rows() {
        let mut sub = Subscription::default();
        let now = Instant::now();
        let mut rows = vec!["shown"; 201];
        rows[0] = "omitted";
        let expected = json!({"event":"snapshot", "data":{
            "agentId":"a1", "epoch":1, "omitted":1,
            "items":vec![json!({"kind":"message", "text":"shown"}); 200],
            "activity":{"subagents":[],"jobs":[],"todos":[]},
            "git":{"branch":null,"changes":[]},
            "composer":{"models":[],"model":null,"compacting":false},
        }});
        assert_eq!(follow(&mut sub, state(3, &rows, false), now), expected);
        assert_eq!(follow(&mut sub, state(3, &rows, false), now), Value::Null);
        rows[0] = "edited";
        assert_eq!(follow(&mut sub, state(3, &rows, false), now), expected);
        rows[200] = "end";
        assert_eq!(
            follow(&mut sub, state(3, &rows, true), now),
            json!({"event":"patch", "data":{
                "agentId":"a1", "epoch":1, "from":200, "items":[{"kind":"message", "text":"end"}], "running":true,
            }})
        );
    }

    #[test]
    fn replacing_conversation_bumps_epoch_even_when_items_match() {
        let mut sub = Subscription::default();
        let now = Instant::now();
        assert_eq!(
            follow(&mut sub, state(3, &[], false), now)["data"]["epoch"],
            1
        );
        assert_eq!(
            follow(&mut sub, state(9, &[], false), now),
            json!({"event":"snapshot", "data":{
                "agentId":"a1", "epoch":2, "omitted":0, "items":[],
                "activity":{"subagents":[],"jobs":[],"todos":[]},
                "git":{"branch":null,"changes":[]},
                "composer":{"models":[],"model":null,"compacting":false},
            }})
        );
    }

    fn large_state(first: &str) -> Arc<Conversation> {
        // Control characters expand in JSON; fit the encoded frame, not raw text lengths.
        let text = "\u{1}".repeat(wire::TEXT_LIMIT);
        let mut rows = vec![text.as_str(); 70];
        rows[0] = first;
        rows[69] = "newest";
        state(3, &rows, false)
    }

    #[test]
    fn oversized_snapshot_omits_the_oldest_rows_and_keeps_the_newest() {
        let event = Subscription::default()
            .observe("a1", large_state("first"), Instant::now(), false)
            .unwrap();
        let frame = event.text;
        assert!(frame.len() <= MAX_FRAME, "{} bytes", frame.len());
        let snapshot: Value = serde_json::from_str(&frame).unwrap();
        let data = &snapshot["data"];
        let omitted = data["omitted"].as_u64().unwrap() as usize;
        let kept = data["items"].as_array().unwrap();
        assert!(omitted > 0);
        assert_eq!(omitted + kept.len(), 70);
        assert_eq!(kept.last().unwrap()["text"], "newest");
    }

    #[test]
    fn oversized_patch_falls_back_to_a_same_epoch_snapshot_and_updates_the_window() {
        let mut sub = Subscription::default();
        let now = Instant::now();
        follow(&mut sub, state(3, &["first"], false), now);
        let event = sub.observe("a1", large_state("first"), now, false).unwrap();
        let frame = event.text;
        let snapshot: Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(snapshot["event"], "snapshot");
        assert_eq!(snapshot["data"]["epoch"], 1);
        assert!(frame.len() <= MAX_FRAME);
        assert!(snapshot["data"]["omitted"].as_u64().unwrap() > 0);
        let replacement = follow(&mut sub, large_state("edited before retained window"), now);
        assert_eq!(replacement, snapshot);
        let mut changed = large_state("edited before retained window");
        Arc::get_mut(&mut changed).unwrap().items[69] = Item::Message {
            text: "small patch".into(),
            truncated: false,
        };
        assert_eq!(
            follow(&mut sub, changed, now),
            json!({"event":"patch", "data":{
                "agentId":"a1", "epoch":1, "from":69, "items":[{"kind":"message", "text":"small patch"}], "running":false,
            }})
        );
    }

    #[test]
    fn a_git_change_alone_sends_a_patch_with_only_the_new_git() {
        use crate::git::status::{FileChange, GitSnapshot};

        let mut sub = Subscription::default();
        let now = Instant::now();
        follow(&mut sub, state(3, &["start"], false), now);
        let with_git = |running| {
            let mut changed = state(3, &["start"], running);
            Arc::get_mut(&mut changed).unwrap().git = Git::bounded(Some(&GitSnapshot {
                branch: Some("main".into()),
                files: vec![FileChange {
                    path: "a.rs".into(),
                    status: '?',
                    added: Some(4),
                    removed: Some(0),
                }],
            }));
            changed
        };
        assert_eq!(
            follow(&mut sub, with_git(false), now),
            json!({"event":"patch", "data":{
                "agentId":"a1", "epoch":1, "from":1, "items":[], "running":false,
                "git":{"branch":"main","changes":[{"path":"a.rs","status":"untracked","added":4,"removed":0}]},
            }})
        );
        assert_eq!(
            follow(&mut sub, with_git(true), now + PATCH_INTERVAL),
            json!({"event":"patch", "data":{
                "agentId":"a1", "epoch":1, "from":1, "items":[], "running":true,
            }})
        );
    }

    #[test]
    fn a_composer_change_alone_sends_a_patch_with_only_the_new_composer() {
        use super::super::composer::{Parts, PlanWindow};

        let mut sub = Subscription::default();
        let now = Instant::now();
        follow(&mut sub, state(3, &["start"], false), now);
        let with_composer = |running| {
            let mut changed = state(3, &["start"], running);
            Arc::get_mut(&mut changed).unwrap().composer = Composer::bounded(Parts {
                models: vec![],
                model: None,
                thinking: None,
                context: None,
                compacting: true,
                plan: Some((
                    None,
                    vec![PlanWindow {
                        label: "5-hour limit".into(),
                        percent: 42,
                        resets_at: None,
                    }],
                )),
            });
            changed
        };
        assert_eq!(
            follow(&mut sub, with_composer(false), now),
            json!({"event":"patch", "data":{
                "agentId":"a1", "epoch":1, "from":1, "items":[], "running":false,
                "composer":{"models":[],"model":null,"compacting":true,
                    "plan":{"windows":[{"label":"5-hour limit","percent":42}]}},
            }})
        );
        // Unchanged afterwards: no composer, and no frame at all.
        assert_eq!(
            follow(&mut sub, with_composer(false), now + PATCH_INTERVAL),
            Value::Null
        );
        assert_eq!(
            follow(&mut sub, with_composer(true), now + PATCH_INTERVAL),
            json!({"event":"patch", "data":{
                "agentId":"a1", "epoch":1, "from":1, "items":[], "running":true,
            }})
        );
    }

    #[test]
    fn patches_coalesce_at_exact_boundary_and_running_alone_counts() {
        let mut sub = Subscription::default();
        let now = Instant::now();
        follow(&mut sub, state(3, &["start"], false), now);
        assert_eq!(
            follow(&mut sub, state(3, &["start"], true), now),
            json!({"event":"patch", "data":{
                "agentId":"a1", "epoch":1, "from":1, "items":[], "running":true,
            }})
        );
        assert_eq!(
            follow(
                &mut sub,
                state(3, &["start", "intermediate"], true),
                now + Duration::from_millis(10)
            ),
            Value::Null
        );
        let final_state = state(3, &["start", "final"], false);
        assert_eq!(
            follow(
                &mut sub,
                final_state.clone(),
                now + Duration::from_millis(99)
            ),
            Value::Null
        );
        assert_eq!(
            follow(
                &mut sub,
                final_state.clone(),
                now + Duration::from_millis(100)
            ),
            json!({"event":"patch", "data":{
                "agentId":"a1", "epoch":1, "from":1, "items":[{"kind":"message", "text":"final"}], "running":false,
            }})
        );
        assert_eq!(
            follow(&mut sub, final_state, now + Duration::from_secs(1)),
            Value::Null
        );
    }
}
