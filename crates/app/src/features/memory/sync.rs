//! The header's **Sync**: `engram sync` in the workspace folder, then whether
//! git ignores the `.engram/` it wrote (so the chunk would never be shared),
//! and **Stop ignoring**, which appends `!.engram/` to the repo's `.gitignore`.
//! Blocking; runs on the background executor.

use std::path::Path;

use crate::shared::i18n::{Message, t};
use gentle_core::engram::{IgnoreRule, parse_check_ignore, sync_summary, with_unignore};

/// What a successful sync reported, and the rule ignoring `.engram/`, if any.
#[derive(Clone)]
pub(super) struct SyncReport {
    pub summary: String,
    pub ignored: Option<IgnoreRule>,
}

/// Runs `engram sync` in `cwd`, as from a terminal in the project folder:
/// exports the project's new memories as a chunk to `.engram/`.
pub(super) fn sync(cwd: &Path) -> Result<SyncReport, Message> {
    let program = crate::features::setup::engram_program()
        .ok_or_else(|| Message::new("Engram is not installed."))?;
    let output = pi_rpc::command(program)
        .arg("sync")
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| Message::raw(e.to_string()))?;
    let summary = sync_summary(
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    );
    if !output.status.success() {
        return Err(summary.map(Message::raw).unwrap_or_else(|| {
            Message::with(
                "engram sync failed ({status})",
                [("{status}", output.status.to_string())],
            )
        }));
    }
    Ok(SyncReport {
        summary: summary.unwrap_or_else(|| t("Engram sync finished.").to_string()),
        ignored: ignored(cwd),
    })
}

/// The rule making git ignore `cwd/.engram/`; `None` when it isn't ignored,
/// `cwd` is not in a repository or git is missing.
fn ignored(cwd: &Path) -> Option<IgnoreRule> {
    let output = pi_rpc::command("git")
        .arg("-C")
        .arg(cwd)
        .args(["check-ignore", "-v", ".engram/"])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    // 0: ignored; 1: not ignored; 128: not a repository.
    if output.status.code() != Some(0) {
        return None;
    }
    parse_check_ignore(&String::from_utf8_lossy(&output.stdout))
}

/// Appends `!.engram/` to the `.gitignore` at the repository's root, then
/// asks git again: `Ok(Some(rule))` when another rule still wins (a deeper
/// `.gitignore`, or an ignored parent folder), which the user fixes by hand.
pub(super) fn unignore(cwd: &Path) -> Result<Option<IgnoreRule>, Message> {
    let output = pi_rpc::command("git")
        .arg("-C")
        .arg(cwd)
        .args(["rev-parse", "--show-toplevel"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| Message::raw(e.to_string()))?;
    if !output.status.success() {
        return Err(Message::new("This folder is not in a git repository."));
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let path = Path::new(&root).join(".gitignore");
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Message::raw(e.to_string())),
    };
    let updated = with_unignore(&existing);
    if updated != existing {
        std::fs::write(&path, updated).map_err(|e| Message::raw(e.to_string()))?;
    }
    Ok(ignored(cwd))
}
