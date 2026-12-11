//! The Memory screen's reads and Sync for the phone's `engram_*` requests
//! (docs/remote-protocol.md, Engram). Same client, same sync, same messages
//! as the screen; blocking, so callers run it on the background executor.

use std::path::Path;

use gentle_core::remote::engram::{Memories, Memory, Query, Scope, SyncDone};

use crate::shared::i18n::{Message, t};

use super::{client, sync};

/// `engram_memories`: the newest `limit` (or a search) in the agent's project
/// or every project, as the screen lists them. A project scope for a folder
/// Engram doesn't know lists nothing, as the screen does.
pub(crate) fn memories(cwd: &Path, query: &Query) -> Result<Memories, Message> {
    let project = client::current_project(cwd);
    let (items, more) = match (query.scope, project.as_deref()) {
        (Scope::Project, None) => (Vec::new(), false),
        (Scope::Project, Some(project)) => client::load(Some(project), &query.query, query.limit)?,
        (Scope::All, _) => client::load(None, &query.query, query.limit)?,
    };
    Ok(Memories {
        project,
        items: items.into_iter().map(Memory::row).collect(),
        more,
    })
}

/// `engram_memory`: one observation with its content.
pub(crate) fn memory(id: i64) -> Option<Memory> {
    client::observation(id).map(Memory::detail)
}

fn ignored_warning(rule: &gentle_core::engram::IgnoreRule) -> String {
    t("git ignores .engram/ ({rule}), so this sync won't be shared through the repository.")
        .replace("{rule}", &rule.describe())
}

/// `engram_sync`: the screen's Sync and the strip it shows afterwards.
pub(crate) fn sync(cwd: &Path) -> SyncDone {
    match sync::sync(cwd) {
        Ok(report) => SyncDone {
            ok: true,
            message: report.summary,
            ignored: report.ignored.as_ref().map(ignored_warning),
        },
        Err(error) => SyncDone {
            ok: false,
            message: error.render().to_string(),
            ignored: None,
        },
    }
}

/// `engram_unignore`: the strip's Stop ignoring and the line it adds.
pub(crate) fn unignore(cwd: &Path) -> SyncDone {
    match sync::unignore(cwd) {
        Ok(None) => SyncDone {
            ok: true,
            message: t(
                "Added !.engram/ to .gitignore: commit .engram/ to share these memories.",
            )
            .to_string(),
            ignored: None,
        },
        Ok(Some(rule)) => SyncDone {
            ok: true,
            message: t(
                "Added !.engram/ to .gitignore, but {rule} still ignores it: change that rule by hand.",
            )
            .replace("{rule}", &rule.describe()),
            ignored: Some(rule.describe()),
        },
        Err(error) => SyncDone {
            ok: false,
            message: error.render().to_string(),
            ignored: None,
        },
    }
}
