//! The Branches tab: every ref, stash, worktree and submodule with HEAD's
//! footer numbers, and the stash and remote-checkout actions.

use std::path::{Path, PathBuf};

use gentle_core::git::refs::{
    HeadInfo, REF_FORMAT, RefKind, RefsSnapshot, STASH_FORMAT, Stash, Worktree, WorktreeStatus,
    mark_current_worktree, parse_left_right, parse_refs, parse_stashes, parse_submodules,
    parse_worktree_prune, parse_worktrees, worktree_path,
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
    let stashes = stashes(toplevel);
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

pub(crate) fn stashes(toplevel: &Path) -> Vec<Stash> {
    git(toplevel, &["stash", "list", STASH_FORMAT])
        .map(|raw| parse_stashes(&raw))
        .unwrap_or_default()
}

pub(crate) fn list_worktrees(cwd: &Path) -> Vec<Worktree> {
    let mut trees = git(cwd, &["worktree", "list", "--porcelain"])
        .map(|raw| parse_worktrees(&raw))
        .unwrap_or_default();
    for tree in &mut trees {
        tree.path = backend::host_path(cwd, &tree.path.to_string_lossy());
    }
    trees
}

fn read_worktree_status(path: &Path) -> GitResult<gentle_core::git::status::WorkTree> {
    run(
        path,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ],
    )
    .map(|raw| parse_status_v2(&raw))
}

fn worktree_status(
    path: &Path,
    branches: &[gentle_core::git::refs::RefEntry],
) -> Option<WorktreeStatus> {
    let status = read_worktree_status(path).ok()?;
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

/// The same sibling-folder policy from either the main or a linked worktree.
pub fn default_worktree_path(main: &Path, branch: &str) -> PathBuf {
    worktree_path(main, branch, Path::exists)
}

/// Create a linked worktree. The old defaults still use HEAD for a new
/// branch and the suggested folder beside the main worktree.
pub fn add_worktree(
    toplevel: &Path,
    branch: &str,
    new: bool,
    base: Option<&str>,
    destination: Option<&Path>,
) -> GitResult<PathBuf> {
    if branch.is_empty() {
        return Err("Enter a branch name.".into());
    }
    // Git expands @{-1} as a convenience. The form requires a literal name.
    if git(toplevel, &["check-ref-format", "--branch", branch])
        .is_none_or(|name| name.trim_end_matches(['\r', '\n']) != branch)
    {
        return Err("Enter a valid Git branch name.".into());
    }
    let trees = list_worktrees(toplevel);
    let local_ref = format!("refs/heads/{branch}");
    let exists = git(toplevel, &["show-ref", "--verify", "--quiet", &local_ref]).is_some();
    if new && exists {
        return Err("That branch already exists.".into());
    }
    if !new && !exists {
        return Err("That local branch no longer exists.".into());
    }
    if trees
        .iter()
        .any(|tree| tree.branch.as_deref() == Some(branch))
    {
        return Err("That branch already has a worktree.".into());
    }
    if destination.is_some_and(|folder| folder.as_os_str().is_empty()) {
        return Err("Enter a destination folder.".into());
    }
    let main = trees.first().map_or(toplevel, |tree| tree.path.as_path());
    let path = destination.map_or_else(
        || default_worktree_path(main, branch),
        |folder| toplevel.join(folder),
    );
    if destination.is_some() && std::fs::symlink_metadata(&path).is_ok() {
        return Err("The destination folder already exists.".into());
    }
    let folder = backend::for_tab(toplevel)
        .path(&path.to_string_lossy())
        .ok_or_else(|| Text::from("Git cannot reach the destination folder."))?;
    let args = if new {
        vec![
            "worktree",
            "add",
            "-b",
            branch,
            "--",
            &folder,
            base.unwrap_or("HEAD"),
        ]
    } else {
        vec!["worktree", "add", "--", &folder, branch]
    };
    run(toplevel, &args)?;
    Ok(path)
}

pub const DIRTY_WORKTREE: &str =
    "This worktree has uncommitted changes. Commit or discard them before removing it.";

pub struct WorktreeRemoval {
    pub branch: Option<String>,
    pub changes: Vec<String>,
    pub roots: Vec<PathBuf>,
    pub index: usize,
}

pub fn worktree_removal(toplevel: &Path, path: &Path) -> GitResult<WorktreeRemoval> {
    let trees = list_worktrees(toplevel);
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let roots: Vec<_> = trees
        .iter()
        .map(|tree| {
            tree.path
                .canonicalize()
                .unwrap_or_else(|_| tree.path.clone())
        })
        .collect();
    let index = roots
        .iter()
        .position(|root| root == &path)
        .filter(|&index| !trees[index].main && !trees[index].locked && !trees[index].prunable)
        .ok_or_else(|| Text::from("This worktree is no longer available for removal."))?;
    let status = read_worktree_status(&path)?;
    Ok(WorktreeRemoval {
        branch: status.branch.head,
        changes: status.entries.into_iter().map(|entry| entry.path).collect(),
        roots,
        index,
    })
}

/// Never force removal or branch deletion. A branch deletion failure is
/// separate: by then removal has succeeded and must not be retried.
pub fn remove_worktree(
    toplevel: &Path,
    path: &Path,
    delete: Option<&str>,
) -> GitResult<Option<Text>> {
    let preview = worktree_removal(toplevel, path)?;
    if !preview.changes.is_empty() {
        return Err(DIRTY_WORKTREE.into());
    }
    if delete.is_some() && delete != preview.branch.as_deref() {
        return Err("The worktree branch changed. Review its removal again.".into());
    }
    let main = &preview.roots[0];
    run(
        main,
        &[
            "worktree",
            "remove",
            "--",
            &backend::there(main, &preview.roots[preview.index]),
        ],
    )?;
    Ok(delete.and_then(|branch| delete_branch(main, branch).err()))
}

pub(crate) fn delete_branch(toplevel: &Path, branch: &str) -> GitResult<()> {
    run(toplevel, &["branch", "-d", "--", branch]).map(drop)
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
