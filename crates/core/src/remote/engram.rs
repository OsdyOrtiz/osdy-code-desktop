//! `engram_memories`, `engram_memory`, `engram_sync` and `engram_unignore`:
//! the desktop's Memory screen for the phone. The desktop reads Engram over
//! its local HTTP API; only what the screen shows reaches the phone.

use serde::{Deserialize, Serialize};

use super::wire::{TEXT_LIMIT, head_slice};
use crate::engram::{Observation, RECENT_PAGE};

/// The most observations one `engram_memories` may ask for while browsing.
pub const MAX_LIMIT: usize = 1000;

/// The screen's scope switch: the agent's project, or every project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Project,
    All,
}

/// `engram_memories`' parameters after validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub scope: Scope,
    /// Trimmed; empty browses the newest.
    pub query: String,
    /// How many of the newest to show while browsing.
    pub limit: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MemoriesParams {
    agent_id: String,
    scope: Scope,
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

/// Validates `engram_memories`' params into the agent id and the query.
pub fn parse_memories(params: serde_json::Value) -> Result<(String, Query), String> {
    if !params.is_object() {
        return Err("params must be an object".into());
    }
    let MemoriesParams {
        agent_id,
        scope,
        query,
        limit,
    } = serde_json::from_value(params).map_err(|e| format!("Bad params: {e}"))?;
    if !super::activity::valid_id(&agent_id) {
        return Err("agentId must be non-empty and at most 512 bytes".into());
    }
    let query = query.unwrap_or_default();
    if query.len() > 512 {
        return Err("query must be at most 512 bytes".into());
    }
    let limit = limit.unwrap_or(RECENT_PAGE);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(format!("limit must be between 1 and {MAX_LIMIT}"));
    }
    Ok((
        agent_id,
        Query {
            scope,
            query: query.trim().to_string(),
            limit,
        },
    ))
}

/// One row of the list, or with `content` the detail.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    topic_key: Option<String>,
    revision_count: i64,
    created_at: String,
    updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

fn cap(text: &mut String, limit: usize, truncated: &mut bool) {
    if text.len() > limit {
        text.truncate(head_slice(text, limit).len());
        *truncated = true;
    }
}

impl Memory {
    /// A list row: no content; texts capped at 512 bytes.
    pub fn row(observation: Observation) -> Self {
        Self::new(observation, false)
    }

    /// The detail: content kept up to 16 KiB from its start.
    pub fn detail(observation: Observation) -> Self {
        Self::new(observation, true)
    }

    fn new(observation: Observation, with_content: bool) -> Self {
        let Observation {
            id,
            kind,
            mut title,
            mut content,
            project,
            scope,
            topic_key,
            revision_count,
            created_at,
            updated_at,
        } = observation;
        let mut truncated = false;
        cap(&mut title, 512, &mut truncated);
        let content = with_content.then(|| {
            cap(&mut content, TEXT_LIMIT, &mut truncated);
            content
        });
        Self {
            id,
            kind,
            title,
            project,
            scope,
            topic_key,
            revision_count,
            created_at,
            updated_at,
            content,
            truncated,
        }
    }
}

/// `engram_memories`' result.
#[derive(Debug, PartialEq, Serialize)]
pub struct Memories {
    /// The agent's Engram project; `null` when Engram doesn't know its folder.
    pub project: Option<String>,
    pub items: Vec<Memory>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// `engram_sync`'s and `engram_unignore`'s result: the screen's strip.
#[derive(Debug, PartialEq, Serialize)]
pub struct SyncDone {
    pub ok: bool,
    /// The strip's text, in the desktop's language.
    pub message: String,
    /// After a sync: the warning that git ignores `.engram/`, which the phone
    /// shows with a **Stop ignoring** button. After `engram_unignore`: the
    /// rule that still ignores it, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignored: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn observation(title: &str, content: &str) -> Observation {
        Observation {
            id: 7,
            kind: "decision".into(),
            title: title.into(),
            content: content.into(),
            project: Some("osdy".into()),
            scope: "project".into(),
            topic_key: Some("odd/x".into()),
            revision_count: 2,
            created_at: "2026-01-01 10:00:00".into(),
            updated_at: "2026-01-02 10:00:00".into(),
        }
    }

    #[test]
    fn parses_memories_params_with_defaults() {
        let (agent, query) = parse_memories(json!({"agentId": "a1", "scope": "project"})).unwrap();
        assert_eq!(agent, "a1");
        assert_eq!(
            query,
            Query {
                scope: Scope::Project,
                query: String::new(),
                limit: RECENT_PAGE
            }
        );
        let (_, query) = parse_memories(
            json!({"agentId": "a1", "scope": "all", "query": "  auth  ", "limit": 120}),
        )
        .unwrap();
        assert_eq!(
            query,
            Query {
                scope: Scope::All,
                query: "auth".into(),
                limit: 120
            }
        );
    }

    #[test]
    fn rejects_invalid_memories_params() {
        for params in [
            json!({"scope": "project"}),
            json!({"agentId": "", "scope": "project"}),
            json!({"agentId": "a1"}),
            json!({"agentId": "a1", "scope": "mine"}),
            json!({"agentId": "a1", "scope": "all", "limit": 0}),
            json!({"agentId": "a1", "scope": "all", "limit": MAX_LIMIT + 1}),
            json!({"agentId": "a1", "scope": "all", "limit": "60"}),
            json!({"agentId": "a1", "scope": "all", "query": 3}),
            json!({"agentId": "a1", "scope": "all", "query": "x".repeat(513)}),
            json!(["a1", "all"]),
        ] {
            assert!(parse_memories(params.clone()).is_err(), "{params}");
        }
    }

    #[test]
    fn rows_leave_out_content_and_details_keep_it() {
        let row = serde_json::to_value(Memory::row(observation("T", "body"))).unwrap();
        assert_eq!(
            row,
            json!({"id": 7, "type": "decision", "title": "T", "project": "osdy", "scope": "project",
                   "topicKey": "odd/x", "revisionCount": 2, "createdAt": "2026-01-01 10:00:00",
                   "updatedAt": "2026-01-02 10:00:00"})
        );
        let detail = serde_json::to_value(Memory::detail(observation("T", "body"))).unwrap();
        assert_eq!(detail["content"], "body");
        assert!(detail.get("truncated").is_none());
    }

    #[test]
    fn caps_long_titles_and_content() {
        let detail = Memory::detail(observation(&"t".repeat(600), &"é".repeat(TEXT_LIMIT)));
        let value = serde_json::to_value(detail).unwrap();
        assert_eq!(value["title"].as_str().unwrap().len(), 512);
        assert!(value["content"].as_str().unwrap().len() <= TEXT_LIMIT);
        assert_eq!(value["truncated"], true);
    }

    #[test]
    fn memories_omit_more_when_false() {
        let value = serde_json::to_value(Memories {
            project: None,
            items: Vec::new(),
            more: false,
        })
        .unwrap();
        assert_eq!(value, json!({"project": null, "items": []}));
    }
}
