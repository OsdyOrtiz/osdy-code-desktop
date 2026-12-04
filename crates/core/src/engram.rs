//! Engram's HTTP protocol, pure side: the observation model, decoding API
//! answers and percent-encoding query values. The app does the requests.
//! Also what gentle-engram's session status points at ([`status_target`]).

use serde::Deserialize;

/// Engram's `store.Observation` (internal/store/store.go), the fields shown here.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Observation {
    pub id: i64,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub content: String,
    pub project: Option<String>,
    #[serde(default)]
    pub scope: String,
    pub topic_key: Option<String>,
    #[serde(default)]
    pub revision_count: i64,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

pub fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn parse_observations(value: serde_json::Value) -> Vec<Observation> {
    match value {
        serde_json::Value::Array(items) => items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect(),
        _ => Vec::new(),
    }
}

/// Observations the Memory screen adds per step while browsing with an
/// empty search.
pub const RECENT_PAGE: usize = 60;

/// `/observations/recent` has no offset, so browsing further asks again for
/// the `shown` newest plus one: the extra row only tells whether Engram holds
/// more, and is dropped.
pub fn recent_page(mut items: Vec<Observation>, shown: usize) -> (Vec<Observation>, bool) {
    let more = items.len() > shown;
    items.truncate(shown);
    (items, more)
}

/// Structured sections commonly produced by Engram's `mem_save` format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    What,
    Why,
    Where,
    Learned,
}

impl SectionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::What => "What",
            Self::Why => "Why",
            Self::Where => "Where",
            Self::Learned => "Learned",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentSection {
    pub kind: SectionKind,
    pub body: String,
}

/// Parses Engram's `What` / `Why` / `Where` / `Learned` sections (with or without
/// `**...**` bold markers). Returns `None` if the content has non-empty text
/// before the first recognized section or contains no recognized sections, so
/// callers can fall back to full Markdown rendering.
pub fn parse_sections(content: &str) -> Option<Vec<ContentSection>> {
    let mut sections: Vec<ContentSection> = Vec::new();
    let mut current: Option<(SectionKind, Vec<&str>)> = None;

    for line in content.lines() {
        if let Some((kind, rest)) = parse_section_header(line) {
            if let Some((prev_kind, prev_lines)) = current.take() {
                push_section(&mut sections, prev_kind, &prev_lines);
            }
            let first = rest.trim();
            let lines = if first.is_empty() {
                Vec::new()
            } else {
                vec![first]
            };
            current = Some((kind, lines));
        } else if let Some((_, ref mut lines)) = current {
            lines.push(line);
        } else if !line.trim().is_empty() {
            return None;
        }
    }

    if let Some((kind, lines)) = current {
        push_section(&mut sections, kind, &lines);
    }

    (!sections.is_empty()).then_some(sections)
}

fn push_section(out: &mut Vec<ContentSection>, kind: SectionKind, lines: &[&str]) {
    let body = lines.join("\n").trim().to_string();
    if !body.is_empty() {
        out.push(ContentSection { kind, body });
    }
}

fn parse_section_header(line: &str) -> Option<(SectionKind, &str)> {
    let trimmed = line.trim_start();
    let (label, rest) = if let Some(after_open) = trimmed.strip_prefix("**") {
        if let Some((inner, after_close)) = after_open.split_once("**:") {
            (inner, after_close)
        } else if let Some((inner, after_close)) = after_open.split_once(":**") {
            (inner, after_close)
        } else {
            return None;
        }
    } else {
        trimmed.split_once(':')?
    };

    let kind = match label.trim().to_ascii_lowercase().as_str() {
        "what" => SectionKind::What,
        "why" => SectionKind::Why,
        "where" => SectionKind::Where,
        "learned" => SectionKind::Learned,
        _ => return None,
    };
    Some((kind, rest))
}

/// What the Memory screen opens on: a project's memories, and one of them
/// selected (its detail shown) when known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryTarget {
    pub project: Option<String>,
    pub observation: Option<i64>,
}

/// gentle-engram's session status (key `engram`, `🧠 <project> · <state>`)
/// as a place in the Memory screen: the project it names (`unknown` is
/// none) and, after a save, update, read or review, that observation.
/// A deleted one or a saved prompt is no observation to show. `None` for
/// any other text, `🧠 memory disabled` included.
pub fn status_target(status: &str) -> Option<MemoryTarget> {
    let (project, state) = status.trim().strip_prefix('🧠')?.split_once(" · ")?;
    let project = project.trim();
    let observation = ["saved #", "updated #", "observation #", "reviewed #"]
        .iter()
        .find_map(|verb| state.trim().strip_prefix("✓ ")?.strip_prefix(verb))
        .and_then(|id| id.parse().ok());
    Some(MemoryTarget {
        project: (!project.is_empty() && project != "unknown").then(|| project.to_string()),
        observation,
    })
}

/// The `.gitignore` line that stops ignoring Engram's sync folder.
pub const ENGRAM_UNIGNORE: &str = "!.engram/";

/// The rule that makes git ignore a path, from `git check-ignore -v`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreRule {
    /// The file holding the rule, as git names it.
    pub source: String,
    pub line: u32,
    pub pattern: String,
}

impl IgnoreRule {
    /// `source:line (pattern)`, for messages.
    pub fn describe(&self) -> String {
        format!("{}:{} ({})", self.source, self.line, self.pattern)
    }
}

/// Parses `git check-ignore -v`'s `<source>:<line>:<pattern>\t<path>`. A
/// negated pattern (`!…`) means the path is not ignored: `None`.
pub fn parse_check_ignore(stdout: &str) -> Option<IgnoreRule> {
    let line = stdout.lines().find(|l| !l.trim().is_empty())?;
    let (rule, _path) = line.split_once('\t')?;
    // The source may hold colons (`C:\…`); the first `:<digits>:` ends it.
    let bytes = rule.as_bytes();
    let (source_end, number_end) = (0..bytes.len()).find_map(|i| {
        if bytes[i] != b':' {
            return None;
        }
        let digits = bytes[i + 1..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let end = i + 1 + digits;
        (digits > 0 && bytes.get(end) == Some(&b':')).then_some((i, end))
    })?;
    let pattern = &rule[number_end + 1..];
    if pattern.starts_with('!') {
        return None;
    }
    Some(IgnoreRule {
        source: rule[..source_end].to_string(),
        line: rule[source_end + 1..number_end].parse().ok()?,
        pattern: pattern.to_string(),
    })
}

/// `existing` `.gitignore` text with [`ENGRAM_UNIGNORE`] appended on its own
/// line, unchanged when it already holds it. Nothing else is touched.
pub fn with_unignore(existing: &str) -> String {
    if existing.lines().any(|l| l.trim() == ENGRAM_UNIGNORE) {
        return existing.to_string();
    }
    let mut text = existing.to_string();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(ENGRAM_UNIGNORE);
    text.push('\n');
    text
}

/// The line to show after `engram sync`: its last non-empty output line
/// (stdout, else stderr), so the screen echoes what the CLI reported.
pub fn sync_summary(stdout: &str, stderr: &str) -> Option<String> {
    let last = |text: &str| {
        text.lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .map(str::to_string)
    };
    last(stdout).or_else(|| last(stderr))
}

#[cfg(test)]
mod tests {
    use super::{
        ContentSection, IgnoreRule, MemoryTarget, SectionKind, encode, parse_check_ignore,
        parse_observations, parse_sections, recent_page, status_target, sync_summary,
        with_unignore,
    };

    #[test]
    fn observations_and_search_results_parse() {
        // `/search` returns SearchResult = Observation + rank, flattened.
        let value = serde_json::json!([
            {"id": 7, "sync_id": "s", "session_id": "x", "type": "decision", "title": "Use GPUI", "content": "Because…",
             "project": "gentle-shell-gpui", "scope": "project", "topic_key": "arch/ui", "revision_count": 2,
             "duplicate_count": 0, "created_at": "2026-11-06T10:00:00Z", "updated_at": "2026-11-06T10:05:00Z", "rank": -1.5},
            {"unexpected": true}
        ]);
        let items = parse_observations(value);
        assert_eq!(items.len(), 1);
        assert_eq!(
            (
                items[0].id,
                items[0].kind.as_str(),
                items[0].topic_key.as_deref()
            ),
            (7, "decision", Some("arch/ui"))
        );
        assert!(parse_observations(serde_json::json!({"error": "x"})).is_empty());
    }

    #[test]
    fn a_recent_page_shows_what_was_asked_and_knows_if_more_remain() {
        let rows = |n: i64| -> Vec<_> {
            parse_observations(serde_json::Value::Array(
                (1..=n).map(|id| serde_json::json!({ "id": id })).collect(),
            ))
        };
        let ids = |(items, more): (Vec<super::Observation>, bool)| {
            (items.iter().map(|o| o.id).collect::<Vec<_>>(), more)
        };
        // The probe row past the page is not shown, and says there's more.
        assert_eq!(ids(recent_page(rows(3), 2)), (vec![1, 2], true));
        // Exactly a page, or less, is the end.
        assert_eq!(ids(recent_page(rows(2), 2)), (vec![1, 2], false));
        assert_eq!(ids(recent_page(rows(1), 2)), (vec![1], false));
    }

    #[test]
    fn query_values_are_percent_encoded() {
        assert_eq!(encode("/Users/a b/c&d"), "%2FUsers%2Fa%20b%2Fc%26d");
    }

    #[test]
    fn engram_status_points_at_its_project_and_observation() {
        let target = |project: Option<&str>, observation| {
            Some(MemoryTarget {
                project: project.map(str::to_string),
                observation,
            })
        };
        assert_eq!(
            status_target("🧠 gentle-shell-gpui · ✓ saved #42"),
            target(Some("gentle-shell-gpui"), Some(42))
        );
        assert_eq!(
            status_target("🧠 app · ✓ updated #7"),
            target(Some("app"), Some(7))
        );
        assert_eq!(
            status_target("🧠 app · ✓ observation #3"),
            target(Some("app"), Some(3))
        );
        assert_eq!(
            status_target("🧠 app · ✓ reviewed #9"),
            target(Some("app"), Some(9))
        );
        // Gone or not an observation: the project's memories.
        assert_eq!(
            status_target("🧠 app · ✓ deleted #4"),
            target(Some("app"), None)
        );
        assert_eq!(
            status_target("🧠 app · ✓ prompt #5"),
            target(Some("app"), None)
        );
        assert_eq!(
            status_target("🧠 app · ✓ 3 results"),
            target(Some("app"), None)
        );
        assert_eq!(status_target("🧠 app · ready"), target(Some("app"), None));
        assert_eq!(status_target("🧠 app · save…"), target(Some("app"), None));
        assert_eq!(status_target("🧠 unknown · offline"), target(None, None));
        assert_eq!(status_target("🧠 memory disabled"), None);
        assert_eq!(status_target("server ready"), None);
    }

    #[test]
    fn structured_sections_parse_bold_and_plain_headers() {
        let input = "\
**What**: Fixed N+1 query in UserList.
**Why**: N+1 caused 200ms overhead
on every page load.
**Where:** internal/repo/user_list.go
Learned: preload() avoids the N+1.";

        let sections = parse_sections(input).expect("should parse structured sections");
        assert_eq!(
            sections,
            vec![
                ContentSection {
                    kind: SectionKind::What,
                    body: "Fixed N+1 query in UserList.".to_string(),
                },
                ContentSection {
                    kind: SectionKind::Why,
                    body: "N+1 caused 200ms overhead\non every page load.".to_string(),
                },
                ContentSection {
                    kind: SectionKind::Where,
                    body: "internal/repo/user_list.go".to_string(),
                },
                ContentSection {
                    kind: SectionKind::Learned,
                    body: "preload() avoids the N+1.".to_string(),
                },
            ]
        );
    }

    #[test]
    fn freeform_markdown_falls_back_to_none() {
        assert_eq!(
            parse_sections("## Goal\nWorking on memory view\n\n- item 1"),
            None
        );
        assert_eq!(parse_sections("Intro line\n**What**: something"), None);
        assert_eq!(parse_sections("   \n  "), None);
    }

    #[test]
    fn sync_summary_is_the_last_line_reported() {
        assert_eq!(
            sync_summary("Exporting...\nExported 3 memories to .engram/\n\n", "warn"),
            Some("Exported 3 memories to .engram/".into())
        );
        assert_eq!(
            sync_summary("  \n", "error: not a project\n"),
            Some("error: not a project".into())
        );
        assert_eq!(sync_summary("", " \n"), None);
    }

    #[test]
    fn check_ignore_names_the_rule_or_nothing() {
        assert_eq!(
            parse_check_ignore(".gitignore:1:.*\t.engram/\n"),
            Some(IgnoreRule {
                source: ".gitignore".into(),
                line: 1,
                pattern: ".*".into(),
            })
        );
        assert_eq!(
            parse_check_ignore("C:\\Users\\me\\.gitignore_global:12:.engram:x\t.engram/"),
            Some(IgnoreRule {
                source: "C:\\Users\\me\\.gitignore_global".into(),
                line: 12,
                pattern: ".engram:x".into(),
            })
        );
        assert_eq!(parse_check_ignore(".gitignore:2:!.engram/\t.engram/"), None);
        assert_eq!(parse_check_ignore(""), None);
        assert_eq!(
            parse_check_ignore("sub/.gitignore:3:.engram\t.engram/").map(|r| r.describe()),
            Some("sub/.gitignore:3 (.engram)".into())
        );
    }

    #[test]
    fn unignore_appends_once_on_its_own_line() {
        assert_eq!(with_unignore(""), "!.engram/\n");
        assert_eq!(with_unignore("target\n.*"), "target\n.*\n!.engram/\n");
        assert_eq!(with_unignore(".*\n"), ".*\n!.engram/\n");
        assert_eq!(with_unignore(".*\n!.engram/\n"), ".*\n!.engram/\n");
    }
}
