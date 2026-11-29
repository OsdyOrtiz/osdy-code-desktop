//! The Branches tab: every ref, stash, worktree and submodule with HEAD's
//! footer numbers, and the stash and remote-checkout actions.

use std::path::{Path, PathBuf};

use gentle_core::git::refs::{
    HeadInfo, REF_FORMAT, RefKind, RefsSnapshot, Worktree, WorktreeStatus, mark_current_worktree,
    parse_left_right, parse_refs, parse_stashes, parse_submodules, parse_worktree_prune,
    parse_worktrees, worktree_path,
};
use gentle_core::git::status::parse_status_v2;

use super::{GitResult, git, run, run_output};
use crate::features::{backend, files::Text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StashAction {
    Apply,
    Pop,
    Drop,
}

pub fn stash(toplevel: &Path, action: StashAction, name: &str) -> GitResult<()> {
    let verb = match action {
        StashAction::Apply => "apply",
        StashAction::Pop => "pop",
        StashAction::Drop => "drop",
    };
    run(toplevel, &["stash", verb, "-q", name]).map(drop)
}

/// Everything the Branches tab lists; `None` outside a repository.
pub fn refs_snapshot(toplevel: &Path) -> Option<RefsSnapshot> {
    let status = git(
        toplevel,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=no",
        ],
    )?;
    let status = parse_status_v2(&status);
    let refs = git(
        toplevel,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            REF_FORMAT,
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )
    .map(|raw| parse_refs(&raw))
    .unwrap_or_default();
    let (mut branches, mut remotes, mut tags) = (Vec::new(), Vec::new(), Vec::new());
    for entry in refs {
        match entry.kind {
            RefKind::Branch => branches.push(entry),
            RefKind::Remote => remotes.push(entry),
            RefKind::Tag => tags.push(entry),
        }
    }
    let (ahead, behind) = status
        .branch
        .upstream
        .as_ref()
        .and_then(|_| {
            git(
                toplevel,
                &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
            )
        })
        .and_then(|raw| parse_left_right(&raw))
        .unwrap_or((0, 0));
    let commits = status
        .branch
        .oid
        .as_ref()
        .and_then(|_| git(toplevel, &["rev-list", "--count", "HEAD"]))
        .and_then(|raw| raw.trim().parse().ok())
        .unwrap_or(0);
    let head = HeadInfo {
        sha: status
            .branch
            .oid
            .as_ref()
            .map(|oid| oid.chars().take(7).collect()),
        branch: status.branch.head,
        upstream: status.branch.upstream,
        ahead,
        behind,
        commits,
        dirty: !status.entries.is_empty(),
    };
    let stashes = git(toplevel, &["stash", "list", "--format=%gd%x00%gs"])
        .map(|raw| parse_stashes(&raw))
        .unwrap_or_default();
    let mut worktrees = list_worktrees(toplevel);
    mark_current_worktree(&mut worktrees, toplevel);
    for tree in &mut worktrees {
        tree.canonical_path = tree.path.canonicalize().ok();
        if !tree.prunable && !tree.bare {
            tree.status = worktree_status(&tree.path, &branches);
        }
    }
    let submodules = if toplevel.join(".gitmodules").exists() {
        git(toplevel, &["submodule", "status"])
            .map(|raw| parse_submodules(&raw))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Some(RefsSnapshot {
        head,
        branches,
        remotes,
        tags,
        stashes,
        worktrees,
        submodules,
    })
}

fn list_worktrees(cwd: &Path) -> Vec<Worktree> {
    let mut trees = git(cwd, &["worktree", "list", "--porcelain"])
        .map(|raw| parse_worktrees(&raw))
        .unwrap_or_default();
    for tree in &mut trees {
        tree.path = backend::host_path(cwd, &tree.path.to_string_lossy());
    }
    trees
}

fn worktree_status(
    path: &Path,
    branches: &[gentle_core::git::refs::RefEntry],
) -> Option<WorktreeStatus> {
    let raw = git(
        path,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    let status = parse_status_v2(&raw);
    let upstream = status.branch.upstream.as_ref().and_then(|_| {
        let branch = status.branch.head.as_ref()?;
        let entry = branches.iter().find(|entry| &entry.name == branch)?;
        (!entry.gone).then_some((status.branch.ahead, status.branch.behind))
    });
    Some(WorktreeStatus {
        changed: status.entries.len(),
        upstream,
    })
}

/// Branch (or short detached HEAD) of a linked worktree, never the main one.
pub fn linked_worktree_label(cwd: &Path) -> Option<String> {
    let top = super::toplevel(cwd)?;
    let mut trees = list_worktrees(&top);
    mark_current_worktree(&mut trees, &top);
    let tree = trees.into_iter().find(|tree| tree.current && !tree.main)?;
    tree.branch
        .or_else(|| tree.head.map(|head| head.chars().take(7).collect()))
}

/// Check out a remote branch as a new local branch tracking it.
pub fn checkout_remote(toplevel: &Path, remote_branch: &str) -> GitResult<()> {
    run(toplevel, &["switch", "--track", remote_branch]).map(drop)
}

/// A linked worktree for `branch`, beside the main one
/// ([`worktree_path`]); `new` creates the branch there from HEAD. Returns the
/// new worktree's folder.
pub fn add_worktree(toplevel: &Path, branch: &str, new: bool) -> GitResult<PathBuf> {
    // From a linked worktree too, new ones go beside the main worktree
    // (`git worktree list` names it first).
    let main = git(toplevel, &["worktree", "list", "--porcelain"])
        .and_then(|raw| parse_worktrees(&raw).into_iter().next())
        .map_or_else(
            || toplevel.to_path_buf(),
            |main| backend::host_path(toplevel, &main.path.to_string_lossy()),
        );
    let path = worktree_path(&main, branch, |p| p.exists());
    let folder = backend::there(toplevel, &path);
    let args: Vec<&str> = if new {
        vec!["worktree", "add", "-b", branch, "--", &folder]
    } else {
        vec!["worktree", "add", "--", &folder, branch]
    };
    run(toplevel, &args)?;
    Ok(path)
}

/// Remove the linked worktree at `path`: its folder goes, its branch stays.
/// git refuses while it has changes of its own.
pub fn remove_worktree(toplevel: &Path, path: &Path) -> GitResult<()> {
    run(
        toplevel,
        &["worktree", "remove", "--", &backend::there(toplevel, path)],
    )
    .map(drop)
}

/// List exactly what Git would prune without modifying the repository.
pub fn preview_prune_worktrees(toplevel: &Path) -> GitResult<Vec<String>> {
    let out = run_output(
        toplevel,
        &["worktree", "prune", "--dry-run", "-v"],
        &[("LC_ALL", "C")],
    )?;
    // Git emits verbose prune entries on stderr. Also read stdout so an
    // unexpected diagnostic on either stream can't hide an entry.
    let mut bytes = out.stderr;
    bytes.extend(out.stdout);
    let entries = std::str::from_utf8(&bytes)
        .ok()
        .and_then(parse_worktree_prune)
        .ok_or_else(|| Text::from("Could not read Git's worktree prune preview."))?;
    Ok(entries.into_iter().map(str::to_owned).collect())
}

/// Prune only after confirmation, and refuse if Git reports a different
/// set of entries now than the one the user saw.
pub fn prune_worktrees(toplevel: &Path, confirmed: &[String]) -> GitResult<()> {
    if confirmed.is_empty() {
        return Ok(());
    }
    if preview_prune_worktrees(toplevel)? != confirmed {
        return Err("The prune list changed. Open Prune again to review it.".into());
    }
    run(toplevel, &["worktree", "prune"]).map(drop)
}
