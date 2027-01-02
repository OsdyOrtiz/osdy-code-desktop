//! What the Database screen's assistant keeps in Engram, in a project of its
//! own (`gentle_core::sql::agent::memory`): reading its notes, saving one,
//! undoing that, and reading another project's memories, which it never changes.
//! Blocking; runs on the background executor.

use std::path::Path;

use gentle_core::engram::{Observation, encode, parse_observations};
use gentle_core::sql::agent::memory::{ALL, About, FOUND_ELSEWHERE, Linked, PROJECT};
use serde_json::{Value, json};

use super::client::{DOWN, Engram, Refusal};

/// The one this was checked with.
const MIN_ENGRAM: (u64, u64) = (3, 9);

/// In English, for the model; `t` puts it in the person's language.
pub(crate) const OLD: &str = "This Engram is too old: it needs 3.9 or later.";
pub(crate) const STRANGE: &str = "Engram didn't answer as expected.";

/// Whether the assistant can have a memory, and why not.
pub(crate) fn check(engram: &Engram) -> Result<(), &'static str> {
    let health = engram.get("/health").map_err(why)?;
    let version = health["version"].as_str().unwrap_or_default();
    let mut parts = version.trim_start_matches('v').split('.');
    let mut part = || parts.next().and_then(|part| part.parse::<u64>().ok());
    match (part(), part()) {
        (Some(major), Some(minor)) if (major, minor) >= MIN_ENGRAM => Ok(()),
        _ => Err(OLD),
    }
}

fn why(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Down => DOWN,
        _ => STRANGE,
    }
}

/// Engram doesn't know a project before its first memory.
fn is_unknown_project(refusal: &Refusal) -> bool {
    matches!(refusal, Refusal::Status(404, said) if said["code"] == "unknown_project")
}

/// All of them, newest first.
pub(crate) fn read(engram: &Engram) -> Result<Vec<Observation>, &'static str> {
    check(engram)?;
    list(engram)
}

fn list(engram: &Engram) -> Result<Vec<Observation>, &'static str> {
    let path = format!("/observations/recent?project={PROJECT}&limit={ALL}");
    match engram.get(&path) {
        Ok(found) => Ok(parse_observations(found)),
        Err(refusal) if is_unknown_project(&refusal) => Ok(Vec::new()),
        Err(refusal) => Err(why(refusal)),
    }
}

/// A note to save.
#[derive(Clone)]
pub(crate) struct Draft {
    pub(crate) about: About,
    pub(crate) title: String,
    pub(crate) content: String,
    pub(crate) topic_key: String,
}

/// A note that was saved, and what it replaced.
#[derive(Clone)]
pub(crate) struct Saved {
    pub(crate) id: i64,
    content: String,
    before: Option<(String, String)>,
}

impl Saved {
    pub(crate) fn replaced(&self) -> bool {
        self.before.is_some()
    }
}

pub(crate) enum Unsaved {
    /// Nothing changed.
    No(&'static str),
    /// Engram stopped answering halfway.
    Unknown,
}

pub(crate) const REPEATED: &str = "Another note already says the same.";

/// Save `draft`, over the one of `all` with its topic if there is one. `folder`
/// is the app's own: without one, Engram ties the project to the folder it was
/// started in, which may be a repository's.
pub(crate) fn save(
    engram: &Engram,
    folder: &Path,
    all: &[Observation],
    draft: &Draft,
) -> Result<Saved, Unsaved> {
    let named = |one: &&Observation| one.topic_key.as_deref() == Some(&draft.topic_key);
    let before = (all.iter().find(named)).map(|one| (one.title.clone(), one.content.clone()));
    let session = json!({
        "id": PROJECT, "project": PROJECT, "directory": folder.to_string_lossy(),
    });
    engram
        .send("POST", "/sessions", Some(session))
        .map_err(|refusal| Unsaved::No(why(refusal)))?;
    let body = json!({
        "session_id": PROJECT,
        "project": PROJECT,
        "scope": "project",
        "type": match draft.about { About::Preference => "preference", About::Database => "decision" },
        "title": draft.title,
        "content": draft.content,
        "topic_key": draft.topic_key,
    });
    // Engram may have saved it and not have said so: what it has decides.
    match engram.send("POST", "/observations", Some(body)) {
        Ok(_) | Err(Refusal::Down | Refusal::Unread(_)) => {}
        Err(refusal) => return Err(Unsaved::No(why(refusal))),
    }
    let now = list(engram).map_err(|_| Unsaved::Unknown)?;
    match now.iter().find(named) {
        Some(one) if one.content == draft.content => Ok(Saved {
            id: one.id,
            content: one.content.clone(),
            before,
        }),
        _ if now.iter().any(|one| one.content == draft.content) => Err(Unsaved::No(REPEATED)),
        _ => Err(Unsaved::No(STRANGE)),
    }
}

pub(crate) const CHANGED: &str = "The note changed since: look at it in Memory.";

/// Take `saved` back: what it replaced, or nothing, is there again. Not when
/// another one went over it since.
pub(crate) fn undo(engram: &Engram, saved: &Saved) -> Result<(), &'static str> {
    let path = format!("/observations/{}", saved.id);
    let now = match engram.get(&path) {
        Ok(now) => now,
        // It is gone already.
        Err(Refusal::Status(404, _)) if saved.before.is_none() => return Ok(()),
        Err(Refusal::Status(404, _)) => return Err(CHANGED),
        Err(refusal) => return Err(why(refusal)),
    };
    if now["content"] != saved.content.as_str() || now["project"] != PROJECT {
        return Err(CHANGED);
    }
    let path = format!("{path}?expected_project={PROJECT}");
    let done = match &saved.before {
        Some((title, content)) => {
            let body = json!({ "title": title, "content": content });
            engram.send("PATCH", &path, Some(body))
        }
        None => engram.send("DELETE", &path, None),
    };
    done.map(drop).map_err(why)
}

/// The names of the projects Engram has, but the assistant's own.
pub(crate) fn projects(engram: &Engram) -> Result<Vec<String>, &'static str> {
    check(engram)?;
    let found = engram.get("/projects").map_err(why)?;
    let found = found["projects"].as_array().ok_or(STRANGE)?;
    let names = found.iter().filter_map(|one| one["name"].as_str());
    let mut names: Vec<_> = names
        .filter(|name| !name.is_empty() && *name != PROJECT)
        .map(str::to_owned)
        .collect();
    names.sort();
    Ok(names)
}

/// What the person's `project` has of `search`, or its newest memories.
pub(crate) fn look_in(engram: &Engram, project: &str, search: Option<&str>) -> Linked {
    let of = encode(project);
    let path = match search {
        Some(text) => format!(
            "/search?q={}&project={of}&limit={FOUND_ELSEWHERE}&match_mode=any",
            encode(text)
        ),
        None => format!("/observations/recent?project={of}&limit={FOUND_ELSEWHERE}"),
    };
    match engram.get(&path) {
        Ok(found @ Value::Array(_)) => Linked::Found(parse_observations(found)),
        Err(refusal) if is_unknown_project(&refusal) => Linked::Gone,
        _ => Linked::Failed,
    }
}

#[cfg(test)]
pub(crate) mod tests;
