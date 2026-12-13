//! Bounded, read-only activity projected from a single subscribed session.

use serde::Serialize;

use super::wire::{head_slice, tail};
use crate::activity::{Thread, ThreadItem};
use crate::tools::TodoTask;
use crate::transcript::{Item, steps::StepKind};

const LIST_LIMIT: usize = 32;
pub(super) const FIELD_LIMIT: usize = 512;
const OUTPUT_LINES: usize = 20;
const SUBAGENT_TOOLS: usize = 40;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Activity {
    subagents: Vec<Subagent>,
    jobs: Vec<Job>,
    todos: Vec<Todo>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    pub id: String,
    pub name: String,
    /// The helper's short task title, never its prompt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_step: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub label: String,
    pub status: JobStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<JobExitCode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Running,
    Exited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum JobExitCode {
    Code(i64),
    NoCode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Todo {
    id: u64,
    title: String,
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

impl Activity {
    pub fn bounded(
        subagents: impl IntoIterator<Item = Subagent>,
        jobs: impl IntoIterator<Item = Job>,
        todos: &[TodoTask],
        mut truncated: bool,
    ) -> Self {
        let subagents = bounded_list(subagents, &mut truncated, |mut row, cut| {
            if !valid_id(&row.id) {
                return None;
            }
            bound_text(&mut row.name, cut);
            bound_text(&mut row.status, cut);
            for text in [&mut row.label, &mut row.model, &mut row.last_step]
                .into_iter()
                .flatten()
            {
                bound_text(text, cut);
            }
            Some(row)
        });
        let jobs = bounded_list(jobs, &mut truncated, |mut row, cut| {
            if !valid_id(&row.id) {
                return None;
            }
            bound_text(&mut row.label, cut);
            Some(row)
        });
        let todos = bounded_list(todos, &mut truncated, |row, cut| {
            let id = row.id?;
            if !matches!(
                row.status.as_str(),
                "pending" | "in_progress" | "done" | "blocked" | "dropped"
            ) {
                return None;
            }
            let mut title = row.title.clone();
            let mut note = row.note.clone();
            bound_text(&mut title, cut);
            if let Some(note) = &mut note {
                bound_text(note, cut);
            }
            Some(Todo {
                id,
                title,
                status: row.status.clone(),
                note,
            })
        });
        Self {
            subagents,
            jobs,
            todos,
            truncated,
        }
    }
}

impl Activity {
    /// Whether `id` is one of the subagents this activity lists.
    pub fn lists_subagent(&self, id: &str) -> bool {
        self.subagents.iter().any(|row| row.id == id)
    }
}

/// A subagent's tool steps for the phone, reduced to category and state.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentActivity {
    subagent_id: String,
    tools: Vec<SubagentTool>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SubagentTool {
    kind: ToolKind,
    state: ToolState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum ToolKind {
    Read,
    Search,
    Edit,
    Command,
    Delegate,
    Web,
    Other,
}

impl ToolKind {
    /// The desktop's own step category ([`StepKind`]), never the name.
    fn of(name: &str) -> Self {
        match StepKind::of(name) {
            StepKind::Read => Self::Read,
            StepKind::Search => Self::Search,
            StepKind::Edit => Self::Edit,
            StepKind::Command => Self::Command,
            StepKind::Delegate => Self::Delegate,
            StepKind::Web => Self::Web,
            StepKind::Other => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum ToolState {
    Running,
    Done,
    Error,
}

impl SubagentActivity {
    /// Keep only `thread`'s tool steps, the last [`SUBAGENT_TOOLS`], each as
    /// the desktop's step category and its state: no name, argument, output
    /// or text leaves. `truncated`: the source held more than it sent.
    pub fn from_thread(subagent_id: &str, thread: &Thread, truncated: bool) -> Self {
        let mut tools: Vec<SubagentTool> = thread
            .items
            .iter()
            .filter_map(|item| match item {
                ThreadItem::Tool {
                    name,
                    running,
                    is_error,
                    ..
                } => Some(SubagentTool {
                    kind: ToolKind::of(name),
                    state: match (running, is_error) {
                        (true, _) => ToolState::Running,
                        (false, true) => ToolState::Error,
                        (false, false) => ToolState::Done,
                    },
                }),
                _ => None,
            })
            .collect();
        let cut = tools.len().saturating_sub(SUBAGENT_TOOLS);
        tools.drain(..cut);
        Self {
            subagent_id: subagent_id.to_owned(),
            tools,
            truncated: truncated || thread.dropped > 0 || cut > 0,
        }
    }
}

/// The titles the agent itself gave its helpers, by task id, in one pass
/// over the conversation: the explicit `label` argument of each of its
/// successful `subagent_run` / `subagent_continue` calls, bound to the task
/// that call's own result names (`details.gentleAgents.taskId`; a
/// continuation's `task_id` argument is its predecessor and binds nothing).
/// Gentle Shell's own task label falls back to the prompt's first sentence,
/// so it is never used. A bound call without a usable label, or calls that
/// disagree, leave the task without one.
pub fn explicit_labels(items: &[Item]) -> std::collections::HashMap<String, String> {
    use crate::transcript::ToolStatus;

    let mut bound: std::collections::HashMap<&str, Option<&str>> = Default::default();
    for item in items {
        let Item::Tool {
            name,
            args,
            status: ToolStatus::Done,
            details,
            ..
        } = item
        else {
            continue;
        };
        if !matches!(name.as_str(), "subagent_run" | "subagent_continue") {
            continue;
        }
        let Some(task_id) = details["gentleAgents"]["taskId"]
            .as_str()
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        let label = args["label"]
            .as_str()
            .map(str::trim)
            .filter(|label| !label.is_empty());
        bound
            .entry(task_id)
            .and_modify(|seen| {
                if *seen != label {
                    *seen = None;
                }
            })
            .or_insert(label);
    }
    bound
        .into_iter()
        .filter_map(|(id, label)| Some((id.to_owned(), label?.to_owned())))
        .collect()
}

fn bounded_list<T, U>(
    values: impl IntoIterator<Item = T>,
    truncated: &mut bool,
    mut project: impl FnMut(T, &mut bool) -> Option<U>,
) -> Vec<U> {
    let mut values = values.into_iter();
    let rows = values
        .by_ref()
        .take(LIST_LIMIT)
        .filter_map(|value| {
            let row = project(value, truncated);
            *truncated |= row.is_none();
            row
        })
        .collect();
    *truncated |= values.next().is_some();
    rows
}

fn bound_text(text: &mut String, truncated: &mut bool) {
    if text.len() > FIELD_LIMIT {
        text.truncate(head_slice(text, FIELD_LIMIT).len());
        *truncated = true;
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= FIELD_LIMIT
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct JobOutput {
    output: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

impl JobOutput {
    /// Gentle Shell already bounds its read; enforce both wire limits as well.
    pub fn bounded(output: &str, truncated: bool) -> Self {
        let (mut output, bytes_cut) = tail(output);
        let lines = output.strip_suffix('\n').unwrap_or(&output);
        let start = lines
            .rmatch_indices('\n')
            .nth(OUTPUT_LINES - 1)
            .map_or(0, |(i, _)| i + 1);
        if start != 0 {
            output = output.split_off(start);
        }
        Self {
            output,
            truncated: truncated || bytes_cut || start != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::*;

    #[test]
    fn activity_fields_keep_real_timing_and_codes_without_inventing_missing_values() {
        let agent = |id: &str, elapsed_ms: Option<u64>| Subagent {
            id: id.into(),
            name: "reviewer".into(),
            label: elapsed_ms.map(|_| "Review the login flow".into()),
            status: "running".into(),
            model: elapsed_ms.map(|_| "model".into()),
            last_step: Some("running".into()),
            elapsed_ms,
        };
        let job = |id: &str, status, ended_at, exit_code| Job {
            id: id.into(),
            label: "cargo test".into(),
            status,
            started_at: Some(1234),
            ended_at,
            exit_code,
        };
        let statuses = ["pending", "in_progress", "done", "blocked", "dropped"];
        let row = |(i, status): (usize, &str)| TodoTask {
            id: Some(i as u64 + 1),
            title: "Task".into(),
            status: status.into(),
            note: (status == "blocked").then(|| "Review".into()),
        };
        let rows: Vec<_> = statuses.into_iter().enumerate().map(row).collect();
        let activity = Activity::bounded(
            [agent("a", None), agent("b", Some(42))],
            [
                job("j1", JobStatus::Running, None, None),
                job(
                    "j2",
                    JobStatus::Exited,
                    Some(2345),
                    Some(JobExitCode::Code(0)),
                ),
                job(
                    "j3",
                    JobStatus::Exited,
                    Some(2346),
                    Some(JobExitCode::NoCode),
                ),
            ],
            &rows,
            false,
        );
        assert_eq!(
            to_value(activity).unwrap(),
            json!({
                "subagents": [
                    {"id":"a","name":"reviewer","status":"running","lastStep":"running"},
                    {"id":"b","name":"reviewer","label":"Review the login flow","status":"running","model":"model","lastStep":"running","elapsedMs":42},
                ],
                "jobs": [
                    {"id":"j1","label":"cargo test","status":"running","startedAt":1234},
                    {"id":"j2","label":"cargo test","status":"exited","startedAt":1234,"endedAt":2345,"exitCode":0},
                    {"id":"j3","label":"cargo test","status":"exited","startedAt":1234,"endedAt":2346,"exitCode":null},
                ],
                "todos":[
                    {"id":1,"title":"Task","status":"pending"},
                    {"id":2,"title":"Task","status":"in_progress"},
                    {"id":3,"title":"Task","status":"done"},
                    {"id":4,"title":"Task","status":"blocked","note":"Review"},
                    {"id":5,"title":"Task","status":"dropped"},
                ],
            })
        );
    }

    #[test]
    fn activity_marks_utf8_cuts_list_cuts_skipped_ids_and_upstream_truncation() {
        let tasks: Vec<_> = (0..33)
            .map(|id| TodoTask {
                id: Some(id),
                title: "a".repeat(511) + "é",
                status: "pending".into(),
                note: None,
            })
            .collect();
        let activity = to_value(Activity::bounded([], [], &tasks, false)).unwrap();
        assert_eq!(activity["truncated"], true);
        let todos = activity["todos"].as_array().unwrap();
        assert_eq!(todos.len(), 32);
        assert_eq!(
            todos[0],
            json!({"id":0,"title":"a".repeat(511),"status":"pending"})
        );
        assert_eq!(todos[31]["id"], 31);

        let invalid = Job {
            id: "é".repeat(257),
            label: "job".into(),
            status: JobStatus::Running,
            started_at: None,
            ended_at: None,
            exit_code: None,
        };
        let empty = json!({"subagents":[],"jobs":[],"todos":[]});
        let cut = json!({"subagents":[],"jobs":[],"todos":[],"truncated":true});
        assert_eq!(to_value(Activity::default()).unwrap(), empty);
        assert_eq!(
            to_value(Activity::bounded([], [invalid], &[], false)).unwrap(),
            cut
        );
        assert_eq!(to_value(Activity::bounded([], [], &[], true)).unwrap(), cut);
    }

    fn tool(name: &str, running: bool, is_error: bool) -> ThreadItem {
        ThreadItem::Tool {
            name: name.into(),
            args: "{\"path\":\"PRIVATE-SENTINEL-args\"}".into(),
            running,
            is_error,
            output: Some("PRIVATE-SENTINEL-output".into()),
        }
    }

    #[test]
    fn a_subagent_label_keeps_its_first_512_bytes_and_marks_the_cut() {
        let row = |label: &str| Subagent {
            id: "task-2".into(),
            name: "worker".into(),
            label: Some(label.into()),
            status: "running".into(),
            model: None,
            last_step: None,
            elapsed_ms: None,
        };
        let fits = to_value(Activity::bounded([row(&"a".repeat(512))], [], &[], false)).unwrap();
        assert_eq!(fits["subagents"][0]["label"], "a".repeat(512));
        assert_eq!(fits.get("truncated"), None);
        let cut = to_value(Activity::bounded(
            [row(&("a".repeat(511) + "é"))],
            [],
            &[],
            false,
        ))
        .unwrap();
        assert_eq!(cut["subagents"][0]["label"], "a".repeat(511));
        assert_eq!(cut["subagents"][0]["name"], "worker");
        assert_eq!(cut["truncated"], true);
    }

    fn run(label: serde_json::Value, details: serde_json::Value) -> Item {
        Item::Tool {
            call_id: "call".into(),
            name: "subagent_run".into(),
            args: json!({"agent": "explore", "task": "PRIVATE-SENTINEL-prompt", "label": label}),
            status: crate::transcript::ToolStatus::Done,
            output: "Started explore as task".into(),
            images: Vec::new(),
            details,
            duration_ms: None,
        }
    }

    fn continued(from: &str, label: &str, details: serde_json::Value) -> Item {
        Item::Tool {
            call_id: "cont".into(),
            name: "subagent_continue".into(),
            args: json!({"task_id": from, "prompt": "PRIVATE-SENTINEL-prompt", "label": label}),
            status: crate::transcript::ToolStatus::Done,
            output: "Started explore as task".into(),
            images: Vec::new(),
            details,
            duration_ms: None,
        }
    }

    fn bound(task_id: &str) -> serde_json::Value {
        // The installed producer's `taskDetails`: its own `label` is the
        // prompt's first sentence when the call gave none.
        json!({"gentleAgents": {"taskId": task_id, "agent": "explore", "status": "running",
            "label": "PRIVATE-SENTINEL-prompt"}})
    }

    #[test]
    fn explicit_labels_come_only_from_the_agents_own_bound_run_calls() {
        let mut items = vec![
            run(json!("  Map the auth module "), bound("task-a")),
            // No explicit label: the result's derived label is not used.
            run(serde_json::Value::Null, bound("task-b")),
            run(json!("   "), bound("task-c")),
            run(json!(42), bound("task-d")),
            // Conflicting calls bound to one task.
            run(json!("First"), bound("task-e")),
            run(json!("Second"), bound("task-e")),
            // Malformed or missing results bind nothing.
            run(json!("Orphan"), serde_json::Value::Null),
            run(json!("Numeric"), json!({"gentleAgents": {"taskId": 7}})),
            run(json!("Blank id"), json!({"gentleAgents": {"taskId": ""}})),
        ];
        // Another tool's details never bind a label.
        items.push(Item::Tool {
            call_id: "s".into(),
            name: "subagent_status".into(),
            args: json!({"task_id": "task-f", "label": "Status"}),
            status: crate::transcript::ToolStatus::Done,
            output: String::new(),
            images: Vec::new(),
            details: bound("task-f"),
            duration_ms: None,
        });
        // A continuation labels the NEW task its own result names, never
        // its predecessor.
        items.push(continued("task-a", "Follow up on auth", bound("task-g")));
        // A failed call binds nothing, even with a result.
        let mut failed = run(json!("Failed run"), bound("task-h"));
        if let Item::Tool { status, .. } = &mut failed {
            *status = crate::transcript::ToolStatus::Failed;
        }
        items.push(failed);
        let labels = explicit_labels(&items);
        assert_eq!(
            labels,
            [
                ("task-a".to_string(), "Map the auth module".to_string()),
                ("task-g".to_string(), "Follow up on auth".to_string()),
            ]
            .into_iter()
            .collect()
        );
        assert!(!format!("{labels:?}").contains("PRIVATE-SENTINEL"));
        // The same label twice is no conflict.
        let again = explicit_labels(&[
            run(json!("Same"), bound("task-a")),
            run(json!("Same"), bound("task-a")),
        ]);
        assert_eq!(again.get("task-a").map(String::as_str), Some("Same"));
    }

    #[test]
    fn subagent_activity_keeps_only_tool_categories_and_states() {
        let thread = Thread {
            dropped: 0,
            items: vec![
                ThreadItem::Text {
                    text: "PRIVATE-SENTINEL-text".into(),
                },
                ThreadItem::Thinking {
                    text: "PRIVATE-SENTINEL-thinking".into(),
                },
                ThreadItem::Note {
                    text: "PRIVATE-SENTINEL-note".into(),
                },
                ThreadItem::Other,
                tool("read", false, false),
                tool("grep", false, false),
                tool("edit", false, true),
                tool("bash", true, false),
                tool("subagent_run", false, false),
                tool("web_fetch", false, false),
                tool("PRIVATE-SENTINEL-name", true, true),
            ],
        };
        let value = to_value(SubagentActivity::from_thread("task-2", &thread, false)).unwrap();
        assert_eq!(
            value,
            json!({"subagentId":"task-2","tools":[
                {"kind":"read","state":"done"},
                {"kind":"search","state":"done"},
                {"kind":"edit","state":"error"},
                {"kind":"command","state":"running"},
                {"kind":"delegate","state":"done"},
                {"kind":"web","state":"done"},
                {"kind":"other","state":"running"},
            ]})
        );
        assert!(!value.to_string().contains("PRIVATE-SENTINEL"));
    }

    #[test]
    fn subagent_activity_keeps_the_last_40_tools_and_marks_every_cut() {
        let items = (0..41)
            .map(|n| tool(if n == 0 { "read" } else { "bash" }, false, false))
            .collect();
        let thread = Thread { dropped: 0, items };
        let value = to_value(SubagentActivity::from_thread("t", &thread, false)).unwrap();
        let tools = value["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 40);
        assert!(tools.iter().all(|t| t["kind"] == "command"));
        assert_eq!(value["truncated"], true);

        let one = |dropped, truncated| {
            let thread = Thread {
                dropped,
                items: vec![tool("read", false, false)],
            };
            to_value(SubagentActivity::from_thread("t", &thread, truncated)).unwrap()
        };
        assert_eq!(one(0, false).get("truncated"), None);
        assert_eq!(one(3, false)["truncated"], true);
        assert_eq!(one(0, true)["truncated"], true);
    }

    #[test]
    fn activity_lists_only_its_own_subagents() {
        let row = |id: &str| Subagent {
            id: id.into(),
            name: "worker".into(),
            label: None,
            status: "running".into(),
            model: None,
            last_step: None,
            elapsed_ms: None,
        };
        let activity = Activity::bounded([row("task-2"), row("")], [], &[], false);
        assert!(activity.lists_subagent("task-2"));
        assert!(!activity.lists_subagent("task-3"));
        assert!(!activity.lists_subagent(""));
    }

    #[test]
    fn the_output_cap_keeps_trailing_newlines_and_never_splits_utf8() {
        assert_eq!(
            to_value(JobOutput::bounded("", false)).unwrap(),
            json!({"output":""})
        );
        let text = format!("first\n{}", "last\n".repeat(20));
        assert_eq!(
            to_value(JobOutput::bounded(&text, false)).unwrap(),
            json!({
                "output": "last\n".repeat(20), "truncated":true,
            })
        );
        let text = "é".repeat(8193) + "!";
        assert_eq!(
            to_value(JobOutput::bounded(&text, false)).unwrap(),
            json!({
                "output": "é".repeat(8191) + "!", "truncated":true,
            })
        );
        assert_eq!(
            to_value(JobOutput::bounded("last", true)).unwrap(),
            json!({"output":"last","truncated":true})
        );
    }
}
