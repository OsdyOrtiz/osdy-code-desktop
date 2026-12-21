//! Finding session files on disk (per-cwd folders or a flat `sessionDir`) and
//! summarizing them in parallel, newest first.

use std::collections::{HashMap, hash_map::Entry};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use gentle_core::sessions::{
    SessionSummary, file_session_id, project_name, session_dir_name, sort_newest_first,
};
use pi_rpc::desktop_rpc::SessionEntry;
use serde_json::Value;

use super::Scope;
use super::summary::cached_summary;

/// `settings.json`'s `sessionDir`, with `~` expanded like Pi's `normalizePath`.
fn configured_session_dir(agent_home: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(agent_home.join("settings.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let dir = value.get("sessionDir")?.as_str()?.trim();
    if dir.is_empty() {
        return None;
    }
    let home = dirs::home_dir();
    Some(match (dir, home) {
        ("~", Some(home)) => home,
        (d, Some(home)) if d.starts_with("~/") => home.join(&d[2..]),
        (d, _) => PathBuf::from(d),
    })
}

fn jsonl_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl") && p.is_file())
        .collect()
}

/// Session files to inspect for `scope`, plus whether headers must match `cwd`.
fn candidate_files(agent_home: &Path, cwd: &Path, scope: Scope) -> (Vec<PathBuf>, bool) {
    if let Some(custom) = configured_session_dir(agent_home) {
        return (jsonl_files(&custom), scope == Scope::Project);
    }
    let root = agent_home.join("sessions");
    match scope {
        Scope::Project => (jsonl_files(&root.join(session_dir_name(cwd))), false),
        Scope::All => {
            let Ok(entries) = std::fs::read_dir(&root) else {
                return (Vec::new(), false);
            };
            let files = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .flat_map(|d| jsonl_files(&d))
                .collect();
            (files, false)
        }
    }
}

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((dunce::canonicalize(a), dunce::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// Sessions for `scope`, newest first. Blocking: call off the UI thread.
pub(crate) fn list_sessions(agent_home: &Path, cwd: &Path, scope: Scope) -> Vec<SessionSummary> {
    let (files, filter_cwd) = candidate_files(agent_home, cwd, scope);
    let mut sessions: Vec<SessionSummary> = read_summaries(&files)
        .into_iter()
        .filter(|s| !filter_cwd || s.cwd == cwd)
        .collect();
    sort_newest_first(&mut sessions);
    sessions
}

/// Match an id within its project, preferring a filename that names that id.
fn index_session(index: &mut HashMap<String, SessionSummary>, session: SessionSummary) {
    let named = |s: &SessionSummary| file_session_id(&s.path) == Some(s.id.as_str());
    match index.entry(session.id.clone()) {
        Entry::Vacant(entry) => {
            entry.insert(session);
        }
        Entry::Occupied(mut entry) if named(&session) && !named(entry.get()) => {
            entry.insert(session);
        }
        _ => {}
    }
}

#[cfg(test)]
pub(super) fn find_session(agent_home: &Path, id: &str) -> Option<SessionSummary> {
    let mut index = HashMap::new();
    for session in list_sessions(agent_home, Path::new(""), Scope::All) {
        index_session(&mut index, session);
    }
    index.remove(id)
}

/// Shell rows carry project names and ids, not paths. Keep the precise local
/// project separate from the named projects, just as switching by id does.
#[derive(Default)]
pub(super) struct ShellSessionFiles {
    local: HashMap<String, SessionSummary>,
    by_project: HashMap<String, HashMap<String, SessionSummary>>,
}

impl ShellSessionFiles {
    /// Blocking: call off the UI thread.
    pub(super) fn read(agent: &Path, cwd: &Path, scope: Scope) -> Self {
        let mut files = Self::default();
        for session in list_sessions(agent, cwd, Scope::Project) {
            index_session(&mut files.local, session);
        }
        if scope == Scope::All {
            for session in list_sessions(agent, cwd, Scope::All) {
                let project = files
                    .by_project
                    .entry(project_name(&session.cwd))
                    .or_default();
                index_session(project, session);
            }
        }
        files
    }

    pub(super) fn resolve(
        &self,
        cwd: &Path,
        scope: Scope,
        entry: &SessionEntry,
    ) -> Option<&SessionSummary> {
        if scope == Scope::Project {
            return self.local.get(&entry.id);
        }
        // "All" still tries this exact folder first when the names agree.
        (entry.project == project_name(cwd))
            .then(|| self.local.get(&entry.id))
            .flatten()
            .or_else(|| self.by_project.get(&entry.project)?.get(&entry.id))
    }
}

/// Parse `files` on a few threads; unreadable or non-session files are dropped.
fn read_summaries(files: &[PathBuf]) -> Vec<SessionSummary> {
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8)
        .min(files.len());
    if workers <= 1 {
        return files.iter().filter_map(|f| cached_summary(f)).collect();
    }
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(files.len()));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(file) = files.get(i) else { break };
                    if let Some(summary) = cached_summary(file) {
                        out.lock().unwrap_or_else(|e| e.into_inner()).push(summary);
                    }
                }
            });
        }
    });
    out.into_inner().unwrap_or_else(|e| e.into_inner())
}
