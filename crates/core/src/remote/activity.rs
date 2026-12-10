//! Bounded, read-only activity projected from a single subscribed session.

use serde::Serialize;

use super::wire::{head_slice, tail};
use crate::tools::TodoTask;

const LIST_LIMIT: usize = 32;
pub(super) const FIELD_LIMIT: usize = 512;
const OUTPUT_LINES: usize = 20;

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
            for text in [&mut row.model, &mut row.last_step].into_iter().flatten() {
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
                    {"id":"b","name":"reviewer","status":"running","model":"model","lastStep":"running","elapsedMs":42},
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
