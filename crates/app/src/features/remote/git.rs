//! The phone's Git detail views and fixed actions. Only the GUI thread
//! resolves agents or handles tabs; repository work goes off that thread.

use std::collections::BTreeSet;
use std::io::{Read as _, Seek as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gentle_core::git::log::RefLabel;
use gentle_core::git::ops::{CommitFile, InProgress, PullMode, ResetMode, replace_subject};
use gentle_core::git::refs::{RefEntry, Worktree};
use gentle_core::remote::folders::FilePreview;
use gentle_core::remote::git_detail::{
    self as wire, Action, DiffMode, LogMode, LogScope, Operation, Page, Query, RefKind, Side,
};
use gentle_core::remote::protocol::{self, ErrorCode, MAX_FRAME};
use gpui_kit::{App, base::Root};
use serde_json::{Value, json};

use crate::features::files::{self, PatchComparison, Text};
use crate::features::git::{self, Commit, EntryKind, GraphMode, Scope, StatusEntry, ops};

use super::inventory::{agent_session, list, windows, workspace};
use super::server::{InventoryAsk, InventoryOp, InventoryReply, Shared, lock, sha256_hex};

type Reply = Result<Value, Failure>;

pub struct Failure {
    pub code: ErrorCode,
    pub message: String,
    pub data: Option<Value>,
}

impl Failure {
    fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

fn bad(message: &str) -> Failure {
    Failure::new(ErrorCode::BadRequest, message)
}
fn missing(message: &str) -> Failure {
    Failure::new(ErrorCode::NotFound, message)
}
fn not_ready(message: &str) -> Failure {
    Failure::new(ErrorCode::NotReady, message)
}

// The Git common directory, not the checkout, owns shared refs and stashes.
static MUTATING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

struct Mutation(PathBuf);

impl Mutation {
    fn start(common: PathBuf) -> Result<Self, Failure> {
        if !lock(&MUTATING).insert(common.clone()) {
            return Err(not_ready(
                "A Git action is already running in this repository",
            ));
        }
        Ok(Self(common))
    }
}

impl Drop for Mutation {
    fn drop(&mut self) {
        lock(&MUTATING).remove(&self.0);
    }
}

pub(super) fn handle(ask: InventoryAsk, shared: Arc<Shared>, cx: &mut App) {
    let InventoryOp::Git { request, .. } = &ask.op else {
        unreachable!()
    };
    let Some((window, session)) = agent_session(&request.agent_id, cx) else {
        let _ = ask.answer.send(InventoryReply::Git(Err(Failure::new(
            ErrorCode::NotFound,
            format!("No agent {}", request.agent_id),
        ))));
        return;
    };
    let cwd = session.read(cx).cwd().clone();
    if !ask.begin_scan() {
        return;
    }
    cx.spawn(async move |cx| {
        let executor = cx.background_executor().clone();
        let root = executor
            .spawn({
                let cwd = cwd.clone();
                async move { git::toplevel(&cwd) }
            })
            .await;
        let reply = async {
            let top = root.ok_or_else(|| missing("No Git worktree for this agent"))?;
            let InventoryOp::Git {
                request,
                request_id,
            } = &ask.op
            else {
                unreachable!()
            };
            let current = cx.update(|cx| {
                agent_session(&request.agent_id, cx)
                    .is_some_and(|(_, view)| view.read(cx).cwd() == &cwd)
            });
            if !ask.is_current(&shared) || !current {
                return Err(not_ready("The Git request is no longer current"));
            }
            let Query::Action { action } = &request.query else {
                let (agent, query, id) = (
                    request.agent_id.clone(),
                    request.query.clone(),
                    request_id.clone(),
                );
                return executor
                    .spawn(async move { read(&top, &agent, &id, query) })
                    .await;
            };
            let action = action.clone();
            let candidates = cx.update(agent_folders);
            let (guard, refresh, preview) = executor
                .spawn({
                    let (top, action) = (top.clone(), action.clone());
                    async move {
                        let common = git::common_dir(&top)
                            .ok_or_else(|| not_ready("Could not identify the Git repository"))?;
                        let guard = Mutation::start(common)?;
                        let refresh = affected_agents(&top, candidates);
                        let preview = match action {
                            Action::RemoveWorktree {
                                path,
                                delete_branch,
                            } => removal(&top, &path, delete_branch.as_deref()).map(Some),
                            _ => Ok(None),
                        };
                        Ok::<_, Failure>((guard, refresh, preview))
                    }
                })
                .await?;
            let result = async {
                let current = cx.update(|cx| {
                    agent_session(&request.agent_id, cx)
                        .is_some_and(|(_, view)| view.read(cx).cwd() == &cwd)
                });
                if !ask.is_current(&shared) || !current {
                    return Err(not_ready("The Git request is no longer current"));
                }
                if let Some(preview) = preview? {
                    cx.update(|cx| close_worktree_tabs(&preview, cx))?;
                }
                match executor.spawn(async move { act(&top, action) }).await? {
                    Outcome::Reply(value) => Ok(value),
                    Outcome::Created(path) => {
                        let label = path.to_str().filter(|p| worktree_path(p));
                        let opened = cx.update(|cx| {
                            window.update(cx, |root, window, cx| {
                                let workspace = workspace(root.downcast::<Root>().ok()?.read(cx))?;
                                workspace.update(cx, |workspace, cx| {
                                    workspace.open_created_worktree(path.clone(), None, window, cx)
                                });
                                Some(())
                            })
                        });
                        match (label, opened) {
                            (Some(path), Ok(Some(()))) => Ok(json!({"path":path})),
                            (None, _) => {
                                Err(not_ready("The new worktree path cannot be represented"))
                            }
                            _ => Err(not_ready(
                                "The worktree was created but the desktop could not open its tab",
                            )),
                        }
                    }
                }
            }
            .await;
            cx.update(|cx| {
                for id in refresh {
                    if let Some((_, session)) = agent_session(&id, cx) {
                        session.update(cx, |session, cx| session.refresh_branch(cx));
                    }
                }
            });
            drop(guard);
            result
        }
        .await;
        let _ = ask.answer.send(InventoryReply::Git(reply));
    })
    .detach();
}

fn agent_folders(cx: &mut App) -> Vec<(String, PathBuf)> {
    list(cx)
        .workspaces
        .into_iter()
        .flat_map(|w| w.tabs)
        .flat_map(|t| t.agents)
        .filter_map(|agent| {
            let (_, session) = agent_session(&agent.id, cx)?;
            Some((agent.id, session.read(cx).cwd().clone()))
        })
        .collect()
}

fn affected_agents(top: &Path, candidates: Vec<(String, PathBuf)>) -> Vec<String> {
    let roots: Vec<_> = git::list_worktrees(top)
        .into_iter()
        .map(|tree| tree.path.canonicalize().unwrap_or(tree.path))
        .collect();
    let root = top.canonicalize().unwrap_or_else(|_| top.to_path_buf());
    candidates
        .into_iter()
        .filter_map(|(id, cwd)| {
            let cwd = cwd.canonicalize().unwrap_or(cwd);
            (cwd.starts_with(&root) || roots.iter().any(|root| cwd.starts_with(root))).then_some(id)
        })
        .collect()
}

fn close_worktree_tabs(preview: &git::WorktreeRemoval, cx: &mut App) -> Result<(), Failure> {
    let handles = windows(cx);
    for handle in &handles {
        let ok = handle
            .read::<Root, _, _>(cx, |root, cx| {
                workspace(root.read(cx))
                    .is_none_or(|w| w.read(cx).check_remote_worktree_tabs(preview, cx))
            })
            .map_err(|_| not_ready("Could not check the desktop's open tabs"))?;
        if !ok {
            return Err(Failure::new(
                ErrorCode::GitFailed,
                "A worktree tab has an active agent or unsaved edits",
            ));
        }
    }
    for handle in handles {
        handle
            .update(cx, |root, window, cx| {
                let Some(root) = root.downcast::<Root>().ok() else {
                    return;
                };
                if let Some(w) = workspace(root.read(cx)) {
                    w.update(cx, |w, cx| {
                        w.close_remote_worktree_tabs(preview, window, cx)
                    });
                }
            })
            .map_err(|_| not_ready("Could not close the worktree's tabs"))?;
    }
    Ok(())
}

/// Offset into the desktop view, tied to the exact method, agent, selectors
/// and (when applicable) resolved tip. No server-side page state is needed.
struct Paging {
    key: String,
    offset: usize,
    limit: usize,
}

impl Paging {
    fn new(page: &Page, view: Value, total: usize) -> Result<Self, Failure> {
        let key = sha256_hex(view.to_string().as_bytes());
        let offset = match &page.cursor {
            None => 0,
            Some(cursor) => cursor
                .split_once(':')
                .and_then(|(binding, number)| {
                    let offset = number.parse::<usize>().ok()?;
                    (binding == key && offset > 0 && offset < total && offset.to_string() == number)
                        .then_some(offset)
                })
                .ok_or_else(|| bad("Invalid or stale Git cursor"))?,
        };
        Ok(Self {
            key,
            offset,
            limit: page.limit(),
        })
    }

    fn finish(
        &self,
        id: &str,
        mut result: Value,
        field: &str,
        total: usize,
        rows: impl Iterator<Item = Option<(Value, bool)>>,
        mut truncated: bool,
    ) -> Reply {
        let mut output = Vec::new();
        let mut next = self.offset;
        // Budget the envelope including the worst cursor and optional flag.
        // A row's serialized size accounts for escaping, unlike its text cap.
        result[field] = json!([]);
        result["nextCursor"] = json!(format!("{}:{total}", self.key));
        result["truncated"] = json!(true);
        let mut size = protocol::result(id, &result).len();
        for row in rows.take(self.limit) {
            if let Some((row, cut)) = row {
                let len = row.to_string().len() + usize::from(!output.is_empty());
                if size + len > MAX_FRAME {
                    break;
                }
                size += len;
                output.push(row);
                truncated |= cut;
            } else {
                truncated = true;
            }
            next += 1;
        }
        if next == self.offset && next < total {
            return Err(not_ready("The Git page cannot fit a frame"));
        }
        result[field] = json!(output);
        if next < total {
            result["nextCursor"] = json!(format!("{}:{next}", self.key));
        } else {
            result.as_object_mut().unwrap().remove("nextCursor");
        }
        if !truncated {
            result.as_object_mut().unwrap().remove("truncated");
        }
        Ok(result)
    }
}

fn cut<'a>(text: &'a str, max: usize, truncated: &mut bool) -> &'a str {
    if text.len() > max {
        *truncated = true;
        &text[..text.floor_char_boundary(max)]
    } else {
        text
    }
}

fn label<'a>(text: &'a str, truncated: &mut bool) -> &'a str {
    cut(text, wire::TEXT_LIMIT, truncated)
}

fn optional_selector<'a>(
    value: Option<&'a str>,
    valid: impl Fn(&str) -> bool,
    truncated: &mut bool,
) -> Option<&'a str> {
    value.filter(|v| {
        let keep = valid(v);
        *truncated |= !keep;
        keep
    })
}

fn read(top: &Path, agent: &str, id: &str, query: Query) -> Reply {
    match query {
        Query::Status { page } => status(top, agent, id, &page),
        Query::Diff { path, mode, commit } => diff(top, &path, mode, commit.as_deref()),
        Query::Log {
            scope,
            branch,
            mode,
            page,
        } => log(top, agent, id, scope, branch, mode, &page),
        Query::Commit { commit, page } => commit_details(top, agent, id, commit.as_deref(), &page),
        Query::Refs { kind, page } => refs(top, agent, id, kind, &page),
        Query::Action { .. } => unreachable!(),
    }
}

fn status(top: &Path, agent: &str, id: &str, page: &Page) -> Reply {
    let mut tree = tree(top)?;
    // Git lists nothing through a link: the names are enough.
    let own: Vec<_> = super::folders::own_dirs().collect();
    let root = top.canonicalize().unwrap_or_else(|_| top.to_path_buf());
    tree.entries.retain(|row| {
        let path = root.join(&row.path);
        !own.iter().any(|dir| path.starts_with(dir))
    });
    for row in &mut tree.entries {
        row.orig.take_if(|old| is_own(top, old));
    }
    let branch = &tree.branch;
    let total = tree.entries.len();
    let paging = Paging::new(page, json!(["status", agent, top]), total)?;
    let mut truncated = false;
    let upstream = optional_selector(branch.upstream.as_deref(), wire::ref_name, &mut truncated);
    let head = json!({
        "branch": optional_selector(branch.head.as_deref(), wire::ref_name, &mut truncated),
        "oid": optional_selector(branch.oid.as_deref(), wire::oid, &mut truncated),
        "upstream": upstream, "ahead": branch.ahead, "behind": branch.behind, "dirty": total != 0,
    });
    let result = json!({"head":head,"inProgress":git::in_progress(top).map(operation),"lfs":ops::lfs_available(top)});
    paging.finish(
        id,
        result,
        "entries",
        total,
        tree.entries.iter().skip(paging.offset).map(status_row),
        truncated,
    )
}

fn tree(top: &Path) -> Result<git::WorkTree, Failure> {
    git::work_tree(top).ok_or_else(|| not_ready("Could not read Git status"))
}

fn status_row(entry: &StatusEntry) -> Option<(Value, bool)> {
    if !wire::path(&entry.path) || entry.orig.as_deref().is_some_and(|old| !wire::path(old)) {
        return None;
    }
    let (kind, index, worktree) = match entry.kind {
        EntryKind::Tracked => ("tracked", entry.index, entry.worktree),
        EntryKind::Conflict => ("conflict", entry.index, entry.worktree),
        EntryKind::Untracked => ("untracked", '?', '?'),
    };
    let mut row = json!({"path":entry.path,"kind":kind,"index":index,"worktree":worktree});
    if let Some(old) = &entry.orig {
        row["oldPath"] = json!(old);
    }
    for (side, counts) in [
        ("staged", entry.staged_lines),
        ("unstaged", entry.unstaged_lines),
    ] {
        if let Some((added, removed)) = counts {
            row[side] = json!({"added":added,"removed":removed});
        }
    }
    Some((row, false))
}

fn operation(op: InProgress) -> Operation {
    match op {
        InProgress::Merge => Operation::Merge,
        InProgress::Rebase => Operation::Rebase,
        InProgress::CherryPick => Operation::CherryPick,
        InProgress::Revert => Operation::Revert,
    }
}

fn log(
    top: &Path,
    agent: &str,
    id: &str,
    scope: LogScope,
    branch: Option<String>,
    mode: LogMode,
    page: &Page,
) -> Reply {
    let requested = match scope {
        LogScope::Head => Scope::Head,
        LogScope::Branch => Scope::Branch(branch.clone().expect("validated branch scope")),
        LogScope::All => Scope::All,
    };
    let graph = match (scope, mode) {
        (LogScope::All, _) | (_, LogMode::Full) => GraphMode::Full,
        (_, LogMode::FirstParent) => GraphMode::FirstParent,
    };
    let mut history = git::history_mode(
        top,
        &requested,
        if page.cursor.is_some() {
            1
        } else {
            page.limit()
        },
        graph,
        None,
    )
    .ok_or_else(|| not_ready("Could not read Git history"))?;
    let tip = if matches!(history.scope, Scope::All) {
        None
    } else {
        history.commits.first().map(|commit| commit.hash.clone())
    };
    let actual = match &history.scope {
        Scope::Head => "head",
        Scope::Branch(_) => "branch",
        Scope::All => "all",
    };
    let paging = Paging::new(
        page,
        json!([
            "log",
            agent,
            top,
            format!("{scope:?}"),
            branch,
            format!("{mode:?}"),
            actual,
            tip
        ]),
        history.total,
    )?;
    let mut result = json!({"scope":actual,"total":history.total});
    if let Scope::Branch(name) = &history.scope {
        result["branch"] = json!(name);
    }
    let commits = if paging.offset == 0 {
        std::mem::take(&mut history.commits)
    } else if let Some(tip) = &tip {
        git::earlier(
            top,
            &history.scope,
            tip,
            paging.offset,
            page.limit(),
            graph,
            None,
        )
        .ok_or_else(|| bad("Invalid or stale Git cursor"))?
    } else {
        let reread = git::history_mode(
            top,
            &Scope::All,
            paging.offset.saturating_add(page.limit()),
            graph,
            None,
        )
        .ok_or_else(|| not_ready("Could not read Git history"))?;
        if paging.offset >= reread.total {
            return Err(bad("Invalid or stale Git cursor"));
        }
        history.total = reread.total;
        result["total"] = json!(history.total);
        reread.commits.into_iter().skip(paging.offset).collect()
    };
    paging.finish(
        id,
        result,
        "commits",
        history.total,
        commits.iter().map(commit_row),
        false,
    )
}

fn commit_row(commit: &Commit) -> Option<(Value, bool)> {
    if !wire::oid(&commit.hash) {
        return None;
    }
    let mut truncated =
        commit.parents.len() > 32 || commit.refs.len() > 32 || commit.coauthors.len() > 32;
    let parents: Vec<_> = commit
        .parents
        .iter()
        .take(32)
        .filter(|p| {
            let keep = wire::oid(p);
            truncated |= !keep;
            keep
        })
        .collect();
    let refs: Vec<_> = commit
        .refs
        .iter()
        .take(32)
        .filter_map(|r| {
            let (kind, name) = match r {
                RefLabel::Branch(name) => ("branch", name),
                RefLabel::Remote(name) => ("remote", name),
                RefLabel::Tag(name) => ("tag", name),
            };
            optional_selector(Some(name), wire::ref_name, &mut truncated)
                .map(|name| json!({"kind":kind,"name":name}))
        })
        .collect();
    let coauthors: Vec<_> = commit
        .coauthors
        .iter()
        .take(32)
        .map(|a| label(a, &mut truncated))
        .collect();
    let mut row = json!({"hash":commit.hash,"parents":parents,"refs":refs,"coauthors":coauthors,
        "subject":label(&commit.subject, &mut truncated), "author":label(&commit.author, &mut truncated),"time":commit.time,"head":commit.head});
    if let Some(s) = commit.stat {
        row["stat"] = json!({"files":s.files,"insertions":s.insertions,"deletions":s.deletions});
    }
    Some((row, truncated))
}

/// Resolve the internal HEAD or a full object id to a commit, not a tag or
/// shorthand that happens to resolve to one.
fn resolve_commit(top: &Path, selector: Option<&str>) -> Result<String, Failure> {
    if let Some(oid) = selector {
        let format = git::git(top, &["rev-parse", "--show-object-format"])
            .ok_or_else(|| not_ready("Could not read the Git object format"))?;
        let len = match format.trim_end() {
            "sha1" => 40,
            "sha256" => 64,
            _ => return Err(not_ready("Unknown Git object format")),
        };
        if oid.len() != len {
            return Err(bad(
                "Commit id does not match the repository's object format",
            ));
        }
    }
    let rev = format!("{}^{{commit}}", selector.unwrap_or("HEAD"));
    let hash = git::git(top, &["rev-parse", "--verify", "--end-of-options", &rev])
        .map(|raw| raw.trim_end().to_owned())
        .filter(|hash| wire::oid(hash) && selector.is_none_or(|oid| oid == hash))
        .ok_or_else(|| missing("No such Git commit"))?;
    Ok(hash)
}

fn parents(top: &Path, hash: &str) -> Result<Vec<String>, Failure> {
    git::git(top, &["show", "--no-patch", "--format=%P", hash, "--"])
        .map(|value| value.split_ascii_whitespace().map(str::to_owned).collect())
        .ok_or_else(|| not_ready("Could not read the commit's parents"))
}

fn commit_details(top: &Path, agent: &str, id: &str, selected: Option<&str>, page: &Page) -> Reply {
    let hash = resolve_commit(top, selected).map_err(|err| {
        if selected.is_none() && page.cursor.is_some() && err.code == ErrorCode::NotFound {
            bad("Invalid or stale Git cursor")
        } else {
            err
        }
    })?;
    let message =
        ops::message(top, &hash).ok_or_else(|| not_ready("Could not read the commit message"))?;
    let parents = parents(top, &hash)?;
    let mut rows = ops::commit_files(top, &hash, parents.first().map(String::as_str));
    rows.retain(|row| !is_own(top, &row.path));
    for row in &mut rows {
        row.old_path.take_if(|old| is_own(top, old));
    }
    let paging = Paging::new(
        page,
        json!(["commit", agent, top, selected, hash]),
        rows.len(),
    )?;
    let mut truncated = false;
    let result = json!({"hash":hash,"message":cut(&message, wire::PATCH_LIMIT, &mut truncated)});
    paging.finish(
        id,
        result,
        "files",
        rows.len(),
        rows.iter().skip(paging.offset).map(commit_file),
        truncated,
    )
}

fn commit_file(file: &CommitFile) -> Option<(Value, bool)> {
    if !wire::path(&file.path) || file.old_path.as_deref().is_some_and(|p| !wire::path(p)) {
        return None;
    }
    let mut row = json!({"path":file.path,"status":file.status});
    if let Some(old) = &file.old_path {
        row["oldPath"] = json!(old);
    }
    if let Some(added) = file.added {
        row["added"] = json!(added);
    }
    if let Some(removed) = file.removed {
        row["removed"] = json!(removed);
    }
    Some((row, false))
}

fn refs(top: &Path, agent: &str, id: &str, kind: RefKind, page: &Page) -> Reply {
    if kind == RefKind::WorktreePrune {
        let entries = git::preview_prune_worktrees(top)
            .map_err(|_| not_ready("Could not read the worktree prune preview"))?;
        if serde_json::to_vec(&entries).is_ok_and(|bytes| bytes.len() <= wire::PRUNE_LIMIT) {
            return Ok(json!({"kind":kind,"entries":entries}));
        }
        return Err(not_ready("The worktree prune preview cannot fit in full"));
    }
    let rows: Vec<_> = match kind {
        RefKind::Remotes => git::remote_names(top).iter().map(|name| wire::ref_name(name).then(|| (json!({"name":name}), false))).collect(),
        RefKind::Stashes => git::stashes(top).iter().map(|s| {
            if !wire::selector(&s.name) || !wire::oid(&s.hash) { return None; }
            let mut truncated = false;
            let branch = s.branch.as_deref().map(|b| label(b, &mut truncated));
            Some((json!({"name":s.name,"hash":s.hash,"branch":branch,"message":label(&s.message, &mut truncated)}), truncated))
        }).collect(),
        _ => {
            let snapshot = git::refs_snapshot(top).ok_or_else(|| not_ready("Could not read Git refs"))?;
            match kind {
                RefKind::Branches => snapshot.branches.iter().map(ref_row).collect(),
                RefKind::RemoteBranches => snapshot.remotes.iter().map(ref_row).collect(),
                RefKind::Tags => snapshot.tags.iter().map(ref_row).collect(),
                RefKind::Worktrees => snapshot.worktrees.iter().map(worktree_row).collect(),
                RefKind::Submodules => snapshot.submodules.iter().map(|row| {
                    if !wire::path(&row.path) { return None; }
                    let mut truncated = false;
                    let mut value = json!({"path":row.path,"sha":label(&row.sha, &mut truncated),"state":row.state});
                    if let Some(describe) = &row.describe { value["describe"] = json!(label(describe, &mut truncated)); }
                    Some((value, truncated))
                }).collect(),
                RefKind::Remotes | RefKind::Stashes | RefKind::WorktreePrune => unreachable!(),
            }
        }
    };
    let total = rows.len();
    let paging = Paging::new(page, json!(["refs", agent, top, kind]), total)?;
    paging.finish(
        id,
        json!({"kind":kind}),
        "entries",
        total,
        rows.into_iter().skip(paging.offset),
        false,
    )
}

fn ref_row(row: &RefEntry) -> Option<(Value, bool)> {
    if !wire::ref_name(&row.name) {
        return None;
    }
    let mut truncated = false;
    let value = json!({"name":row.name,"sha":label(&row.sha, &mut truncated),"subject":label(&row.subject, &mut truncated),
        "current":row.current,"upstream":optional_selector(row.upstream.as_deref(), wire::ref_name, &mut truncated),
        "ahead":row.ahead,"behind":row.behind,"gone":row.gone});
    Some((value, truncated))
}

fn worktree_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 4096 && !path.contains('\0')
}

fn worktree_row(tree: &Worktree) -> Option<(Value, bool)> {
    let path = tree.path.to_str().filter(|p| worktree_path(p))?;
    if tree
        .branch
        .as_deref()
        .is_some_and(|name| !wire::ref_name(name))
    {
        return None;
    }
    let mut truncated = false;
    let head = optional_selector(tree.head.as_deref(), wire::oid, &mut truncated);
    let mut row = json!({"path":path,"head":head,"branch":tree.branch,"main":tree.main,"current":tree.current,
        "detached":tree.detached,"bare":tree.bare,"locked":tree.locked,"prunable":tree.prunable});
    if let Some(status) = &tree.status {
        row["status"] = json!({"changed":status.changed});
        if let Some((ahead, behind)) = status.upstream {
            row["status"]["upstream"] = json!({"ahead":ahead,"behind":behind});
        }
    }
    Some((row, truncated))
}

fn safe_worktree_path(top: &Path, path: &str) -> bool {
    if !wire::path(path) {
        return false;
    }
    let mut current = top.to_path_buf();
    let mut names = path.split('/').peekable();
    while let Some(name) = names.next() {
        current.push(name);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if names.peek().is_some() && !plain_directory(&meta) => return false,
            Ok(_) => {}
            // Removed paths are still used by Git. No later component
            // exists to follow in a missing parent directory.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) => return false,
        }
    }
    true
}

fn plain_directory(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        // An NTFS junction can look like a directory without being a symlink.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    meta.is_dir()
}

fn tree_has_path(top: &Path, rev: &str, path: &str) -> bool {
    git::git(
        top,
        &[
            "--literal-pathspecs",
            "ls-tree",
            "-z",
            "--name-only",
            "--full-tree",
            rev,
            "--",
            path,
        ],
    )
    .is_some_and(|raw| raw.split('\0').any(|entry| entry == path))
}

fn index_has_path(top: &Path, path: &str) -> bool {
    git::git(top, &["--literal-pathspecs", "ls-files", "-z", "--", path])
        .is_some_and(|raw| raw.split('\0').any(|entry| entry == path))
}

/// Whether a path of the repository is in the app's own data folder.
fn is_own(top: &Path, path: &str) -> bool {
    super::folders::is_own(&top.join(path))
}

fn diff(top: &Path, path: &str, mode: DiffMode, selected: Option<&str>) -> Reply {
    let unknown = || missing("No such file in the selected Git view");
    // Of a renamed file, the patch has the old one's text too.
    let hides = |old: Option<&str>| is_own(top, path) || old.is_some_and(|old| is_own(top, old));
    let patch = if mode == DiffMode::Commit {
        let hash = resolve_commit(top, selected)?;
        let parents = parents(top, &hash)?;
        let parent = parents.first().map(String::as_str);
        let rows = ops::commit_files(top, &hash, parent);
        let row = rows.iter().find(|row| row.path == path);
        if hides(row.and_then(|row| row.old_path.as_deref()))
            || (row.is_none() && !tree_has_path(top, &hash, path))
        {
            return Err(unknown());
        }
        let old = row
            .and_then(|r| r.old_path.as_deref())
            .filter(|p| wire::path(p));
        files::file_patch(
            top,
            path,
            old,
            PatchComparison::Commit {
                commit: &hash,
                parent,
            },
        )
    } else {
        if mode != DiffMode::Staged && !safe_worktree_path(top, path) {
            return Err(unknown());
        }
        let tree = tree(top)?;
        let row = tree.entries.iter().find(|row| row.path == path);
        if hides(row.and_then(|row| row.orig.as_deref())) {
            return Err(unknown());
        }
        if row.is_some_and(|row| row.kind == EntryKind::Untracked) {
            if mode == DiffMode::Staged {
                return Err(unknown());
            }
            return untracked(top, path);
        }
        if row.is_none()
            && !index_has_path(top, path)
            && (mode == DiffMode::Unstaged || !tree_has_path(top, "HEAD", path))
        {
            return Err(unknown());
        }
        let old = row.and_then(|r| r.orig.as_deref()).filter(|p| {
            mode != DiffMode::Unstaged
                && wire::path(p)
                && (mode == DiffMode::Staged || safe_worktree_path(top, p))
        });
        let comparison = match mode {
            DiffMode::Head => PatchComparison::Head,
            DiffMode::Staged => PatchComparison::Staged,
            DiffMode::Unstaged => PatchComparison::Unstaged,
            DiffMode::Commit => unreachable!(),
        };
        files::file_patch(top, path, old, comparison)
    }
    .ok_or_else(|| not_ready("Could not read the Git patch"))?;
    if patch.lines().any(|line| {
        line == "GIT binary patch"
            || (line.starts_with("Binary files ") && line.ends_with(" differ"))
    }) {
        return Ok(json!({"kind":"binary"}));
    }
    Ok(text_patch(&patch, false))
}

fn untracked(top: &Path, path: &str) -> Reply {
    let link = top.join(path);
    let metadata =
        std::fs::symlink_metadata(&link).map_err(|_| missing("No such untracked Git file"))?;
    if metadata.is_symlink() {
        // Git stores a link's spelling as its content; never open its target.
        let target =
            std::fs::read_link(&link).map_err(|_| not_ready("Could not read the Git link"))?;
        return Ok(target.to_str().map_or_else(
            || json!({"kind":"binary"}),
            |target| text_patch(&files::untracked_patch(path, target, "120000", None), false),
        ));
    }
    if !metadata.is_file() {
        return Err(missing("No such untracked Git file"));
    }
    let mut checked = match super::folders::read(top, path) {
        InventoryReply::FilePreview(checked) => checked,
        InventoryReply::Error(code, message) => return Err(Failure::new(code, message)),
        _ => unreachable!("read_file reply"),
    };
    let FilePreview::Text {
        text, truncated, ..
    } = checked.preview
    else {
        return Ok(json!({"kind":"binary"}));
    };
    // Only the hunk header needs information past the preview. Count on
    // the already verified handle, without reopening or buffering the file.
    let full_lines = truncated
        .then(|| count_lines(&mut checked.file))
        .transpose()
        .map_err(|_| not_ready("Could not read the Git patch"))?;
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt as _;
        if metadata.permissions().mode() & 0o100 != 0 {
            "100755"
        } else {
            "100644"
        }
    };
    #[cfg(not(unix))]
    let mode = "100644";
    Ok(text_patch(
        &files::untracked_patch(path, &text, mode, full_lines),
        truncated,
    ))
}

fn count_lines(file: &mut std::fs::File) -> std::io::Result<u64> {
    file.rewind()?;
    let mut buf = [0; 16 * 1024];
    let mut lines = 0;
    let mut last = b'\n';
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(lines + u64::from(last != b'\n'));
        }
        lines += buf[..n].iter().filter(|&&byte| byte == b'\n').count() as u64;
        last = buf[n - 1];
    }
}

fn text_patch(patch: &str, truncated: bool) -> Value {
    if patch.len() <= wire::PATCH_LIMIT && !truncated {
        return json!({"kind":"text","patch":patch});
    }
    let mut cut_off = false;
    let prefix = cut(patch, wire::PATCH_LIMIT, &mut cut_off);
    let prefix = if cut_off {
        prefix
            .rsplit_once('\n')
            .map_or(prefix, |(line, _)| &prefix[..line.len() + 1])
    } else {
        prefix
    };
    json!({"kind":"text","patch":prefix,"truncated":true})
}

fn selected_entry<'a>(
    top: &Path,
    entries: &'a [StatusEntry],
    path: &str,
    side: Side,
) -> Result<&'a StatusEntry, Failure> {
    entries
        .iter()
        .find(|row| {
            row.path == path
                && match side {
                    Side::Staged => row.staged().is_some(),
                    Side::Unstaged => row.unstaged().is_some(),
                }
        })
        .filter(|row| {
            safe_worktree_path(top, path)
                && row
                    .orig
                    .as_deref()
                    .is_none_or(|p| safe_worktree_path(top, p))
        })
        .ok_or_else(|| missing("No such path on the requested side of Git status"))
}

fn selected_paths(top: &Path, paths: &[String], side: Side) -> Result<Vec<String>, Failure> {
    let tree = tree(top)?;
    let mut selected = Vec::new();
    for path in paths {
        let row = selected_entry(top, &tree.entries, path, side)?;
        for name in std::iter::once(&row.path).chain(row.orig.iter()) {
            if !selected.contains(name) {
                selected.push(name.clone());
            }
        }
    }
    Ok(selected)
}

fn require_ref(top: &Path, namespace: &str, name: &str) -> Result<(), Failure> {
    let full = format!("refs/{namespace}/{name}");
    git::git(top, &["show-ref", "--verify", "--quiet", &full])
        .map(|_| ())
        .ok_or_else(|| missing("No such Git ref"))
}

fn check_stash(top: &Path, name: &str, hash: &str) -> Result<(), Failure> {
    if git::stashes(top)
        .iter()
        .any(|row| row.name == name && row.hash == hash)
    {
        Ok(())
    } else {
        Err(missing("The selected stash no longer exists at that name"))
    }
}

fn removal(top: &Path, path: &str, delete: Option<&str>) -> Result<git::WorktreeRemoval, Failure> {
    let row = git::list_worktrees(top)
        .into_iter()
        .find(|tree| tree.path.to_str() == Some(path))
        .ok_or_else(|| missing("No such Git worktree"))?;
    if row.main || row.locked || row.prunable || row.bare {
        return Err(Failure::new(
            ErrorCode::GitFailed,
            "This worktree is not available for removal",
        ));
    }
    let preview =
        git::worktree_removal(top, &row.path).map_err(|error| failed(top, &error, false))?;
    if !preview.changes.is_empty() {
        return Err(Failure::new(ErrorCode::GitFailed, git::DIRTY_WORKTREE));
    }
    if delete.is_some() && delete != preview.branch.as_deref() {
        return Err(missing("The selected worktree branch no longer matches"));
    }
    Ok(preview)
}

enum Outcome {
    Reply(Value),
    Created(PathBuf),
}

fn act(top: &Path, action: Action) -> Result<Outcome, Failure> {
    use Action::*;
    let commit_push = matches!(action, CommitPush { .. });
    let stash_action = match &action {
        StashApply { .. } => Some(git::StashAction::Apply),
        StashPop { .. } => Some(git::StashAction::Pop),
        StashDrop { .. } => Some(git::StashAction::Drop),
        _ => None,
    };
    let push_tag = matches!(action, PushTag { .. });
    let revert = matches!(action, Revert { .. });
    let abort = matches!(action, Abort { .. });
    let may_conflict = matches!(
        &action,
        Pull { .. }
            | StashApply { .. }
            | StashPop { .. }
            | CherryPick { .. }
            | Revert { .. }
            | Continue { .. }
    );
    let done = match action {
        Stage { paths } => git::stage(top, &selected_paths(top, &paths, Side::Unstaged)?),
        StageTracked => git::stage_tracked(top),
        Unstage { paths } => git::unstage(top, &selected_paths(top, &paths, Side::Staged)?),
        UnstageAll => git::unstage_all(top),
        Discard { path, side } => {
            let status = tree(top)?;
            let row = selected_entry(top, &status.entries, &path, side)?;
            git::discard(top, row, side == Side::Staged)
        }
        Commit { message } | CommitPush { message } => {
            if message.amend {
                resolve_commit(top, None)?;
            }
            ops_commit(top, &message)?;
            if commit_push {
                git::push(top).map_err(|error| {
                    let mut failure = failed(top, &error, false);
                    failure.data = Some(json!({"completed":"commit"}));
                    failure
                })?;
            }
            Ok(())
        }
        GenerateCommitMessage => {
            let (summary, description) =
                files::generate_message(top).map_err(|error| failed(top, &error, false))?;
            let mut truncated = false;
            let mut out = json!({"summary":cut(&summary, wire::MESSAGE_LIMIT, &mut truncated),
                "description":cut(&description, wire::MESSAGE_LIMIT, &mut truncated)});
            if truncated {
                out["truncated"] = json!(true);
            }
            return Ok(Outcome::Reply(out));
        }
        StashPush { message } => git::stash_push(top, &message),
        StashApply { name, hash } | StashPop { name, hash } | StashDrop { name, hash } => {
            check_stash(top, &name, &hash)?;
            git::stash(top, stash_action.expect("stash action"), &name)
        }
        Fetch => ops::fetch_all(top),
        Pull { mode } => ops::pull(
            top,
            match mode {
                wire::Pull::Merge => PullMode::Merge,
                wire::Pull::FfOnly => PullMode::FastForwardOnly,
                wire::Pull::Rebase => PullMode::Rebase,
            },
        ),
        Push => git::push(top),
        CreateBranch { name, at, checkout } => ops::create_branch(
            top,
            &name,
            &resolve_commit(top, Some(&at))?,
            checkout.unwrap_or(true),
        ),
        SwitchBranch { branch } => {
            require_ref(top, "heads", &branch)?;
            ops::switch(top, &branch)
        }
        CheckoutRemote { branch } => {
            require_ref(top, "remotes", &branch)?;
            git::checkout_remote(top, &format!("refs/remotes/{branch}"))
        }
        DeleteBranch { branch } => {
            require_ref(top, "heads", &branch)?;
            git::delete_branch(top, &branch)
        }
        CheckoutDetached { commit } => {
            ops::checkout_detached(top, &resolve_commit(top, Some(&commit))?)
        }
        CreateTag { name, at, message } => {
            ops::create_tag(top, &name, &resolve_commit(top, Some(&at))?, &message)
        }
        PushTag { tag } | DeleteTag { tag } => {
            require_ref(top, "tags", &tag)?;
            if push_tag {
                let remotes = git::remote_names(top);
                let remote = git::default_remote(&remotes).ok_or_else(|| {
                    Failure::new(ErrorCode::GitFailed, "This repository has no remote")
                })?;
                if !wire::ref_name(remote) {
                    return Err(Failure::new(
                        ErrorCode::GitFailed,
                        "Invalid default remote name",
                    ));
                }
                ops::push_tag(top, remote, &tag)
            } else {
                ops::delete_tag(top, &tag)
            }
        }
        CherryPick { commit } | Revert { commit } => {
            let hash = resolve_commit(top, Some(&commit))?;
            let merge = parents(top, &hash)?.len() > 1;
            if revert {
                ops::revert(top, &hash, merge)
            } else {
                ops::cherry_pick(top, &hash, merge)
            }
        }
        Reset { commit, mode } => ops::reset(
            top,
            &resolve_commit(top, Some(&commit))?,
            match mode {
                wire::Reset::KeepChanges => ResetMode::KeepChanges,
                wire::Reset::DiscardChanges => ResetMode::DiscardChanges,
            },
        ),
        Reword { subject } => {
            let hash = resolve_commit(top, None)?;
            let old = ops::message(top, &hash)
                .ok_or_else(|| not_ready("Could not read the commit message"))?;
            ops::reword_head(top, &replace_subject(&old, &subject))
        }
        AddRemote { name, url } => {
            validate_remote(top, &name, &url)?;
            ops::add_remote(top, &name, &url)
        }
        Lfs { action } => {
            if !ops::lfs_available(top) {
                return Err(Failure::new(
                    ErrorCode::Unsupported,
                    "Git LFS is not installed",
                ));
            }
            let remotes = git::remote_names(top);
            let remote = git::default_remote(&remotes).filter(|r| wire::ref_name(r));
            ops::lfs(
                top,
                match action {
                    wire::Lfs::Checkout => ops::Lfs::Checkout,
                    wire::Lfs::Pull => ops::Lfs::Pull,
                    wire::Lfs::Push => ops::Lfs::Push,
                    wire::Lfs::Prune => ops::Lfs::Prune,
                },
                remote,
            )
        }
        Continue {
            operation: requested,
        }
        | Abort {
            operation: requested,
        } => {
            let live = git::in_progress(top)
                .filter(|live| operation(*live) == requested)
                .ok_or_else(|| {
                    Failure::new(
                        ErrorCode::GitFailed,
                        "The requested Git operation is no longer in progress",
                    )
                })?;
            if abort {
                ops::abort_in_progress(top, live)
            } else {
                ops::continue_in_progress(top, live)
            }
        }
        AddWorktree { branch, new, at } => {
            let base = if new {
                Some(resolve_commit(top, at.as_deref())?)
            } else {
                require_ref(top, "heads", &branch)?;
                None
            };
            let path = git::add_worktree(top, &branch, new, base.as_deref(), None)
                .map_err(|error| failed(top, &error, false))?;
            return Ok(Outcome::Created(path));
        }
        RemoveWorktree {
            path,
            delete_branch,
        } => {
            let warning = git::remove_worktree(top, Path::new(&path), delete_branch.as_deref())
                .map_err(|error| failed(top, &error, false))?;
            if let Some(warning) = warning {
                let mut truncated = false;
                let diagnostic = diagnostic(&warning);
                let mut result =
                    json!({"warning":cut(&diagnostic, wire::MESSAGE_LIMIT, &mut truncated)});
                if truncated {
                    result["truncated"] = json!(true);
                }
                return Ok(Outcome::Reply(result));
            }
            Ok(())
        }
        PruneWorktrees { entries } => git::prune_worktrees(top, &entries),
    };
    done.map_err(|error| failed(top, &error, may_conflict))?;
    Ok(Outcome::Reply(json!({})))
}

fn ops_commit(top: &Path, message: &wire::CommitMessage) -> Result<(), Failure> {
    git::commit(top, &message.summary, &message.description, message.amend)
        .map_err(|error| failed(top, &error, false))
}

fn failed(top: &Path, error: &Text, may_conflict: bool) -> Failure {
    let message = diagnostic(error);
    let message = cut(&message, wire::MESSAGE_LIMIT, &mut false);
    if may_conflict
        && git::work_tree(top).is_some_and(|tree| {
            tree.entries
                .iter()
                .any(|row| row.kind == EntryKind::Conflict)
        })
    {
        return Failure {
            code: ErrorCode::GitConflict,
            message: message.to_owned(),
            data: Some(
                json!({"inProgress":git::in_progress(top).map(operation),"hasConflicts":true}),
            ),
        };
    }
    Failure::new(ErrorCode::GitFailed, message)
}

fn diagnostic(error: &Text) -> String {
    let raw = error.render();
    let mut clean = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            // Consume ANSI control strings, including hyperlink targets.
            '\x1b' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    while let Some(c) = chars.next() {
                        if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\n' | '\t' => clean.push(ch),
            c if !c.is_control() => clean.push(c),
            _ => {}
        }
    }
    // Git and transport helpers can echo URLs containing userinfo, tokens,
    // signing query strings, or other local credentials. Don't expose URLs
    // or SSH userinfo in the remote diagnostic.
    let mut output = String::new();
    for word in clean.split_inclusive(char::is_whitespace) {
        if word.contains("://") || word.contains('@') {
            output.push_str("[redacted]");
            output.push_str(&word[word.trim_end().len()..]);
        } else {
            output.push_str(word);
        }
    }
    if output.trim().is_empty() {
        "Git operation failed".into()
    } else {
        output
    }
}

fn validate_remote(top: &Path, name: &str, url: &str) -> Result<(), Failure> {
    let invalid = || bad("Remote URLs must use HTTPS or SSH without embedded credentials");
    if !wire::remote_url(url) {
        return Err(invalid());
    }
    if git::remote_names(top).iter().any(|remote| remote == name) {
        return Err(Failure::new(
            ErrorCode::GitFailed,
            "That remote already exists",
        ));
    }
    let effective = git::effective_remote_urls(top, name, url)
        .ok_or_else(|| not_ready("Could not check the remote URL"))?;
    if !effective.iter().all(|url| wire::remote_url(url)) {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::remote::FixtureFolder;

    #[test]
    fn the_apps_own_folder_is_in_no_status_or_patch() {
        let root = FixtureFolder::new("git-own");
        let git = |args: &[&str]| {
            let ran = std::process::Command::new("git")
                .current_dir(&*root)
                .args(["-c", "user.name=a", "-c", "user.email=a@example.invalid"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(ran.status.success(), "{args:?}");
        };
        std::fs::create_dir_all(root.join("app")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        git(&["init", "-q"]);
        write("app/kept.txt", "PRIVATE one\n");
        write("plain.txt", "one\n");
        git(&["add", "."]);
        git(&["commit", "-qm", "all"]);
        write("app/kept.txt", "PRIVATE two\n");
        write("app/new.txt", "PRIVATE new\n");
        write("plain.txt", "two\n");
        let modes = [
            DiffMode::Head,
            DiffMode::Staged,
            DiffMode::Unstaged,
            DiffMode::Commit,
        ];
        let patch = |path: &str, mode| match diff(&root, path, mode, None) {
            Ok(told) => told.to_string(),
            Err(_) => String::new(),
        };
        assert!(patch("app/kept.txt", DiffMode::Head).contains("PRIVATE two"));
        assert!(patch("app/new.txt", DiffMode::Head).contains("PRIVATE new"));

        super::super::folders::own(&root.join("app"));
        for mode in modes {
            for path in ["app/kept.txt", "app/new.txt"] {
                assert_eq!(patch(path, mode), "", "{path}");
            }
        }
        assert!(patch("plain.txt", DiffMode::Head).contains("two"));
        // Moved out of it, the patch would have what it was.
        git(&["mv", "app/kept.txt", "moved.txt"]);
        for mode in modes {
            assert_eq!(patch("moved.txt", mode), "", "{mode:?}");
        }
        write("moved.txt", "PRIVATE one\n");
        git(&["add", "moved.txt"]);
        git(&["commit", "-qm", "moved"]);
        assert_eq!(patch("moved.txt", DiffMode::Commit), "");
        let page = || Page {
            cursor: None,
            limit: None,
        };
        let listed = commit_details(&root, "a", "r", None, &page())
            .ok()
            .unwrap()
            .to_string();
        assert!(
            listed.contains("moved.txt") && !listed.contains("app/"),
            "{listed}"
        );
        // What was there keeps the rule when its name leads somewhere else now.
        #[cfg(unix)]
        for name in ["app/kept.txt", "app/new.txt"] {
            use std::os::unix::fs::symlink;
            let _ = std::fs::remove_file(root.join(name));
            symlink("../plain.txt", root.join(name)).unwrap();
            for mode in modes {
                assert_eq!(patch(name, mode), "", "{name} {mode:?}");
            }
            let first = git::git(&root, &["rev-parse", "HEAD~1"]).unwrap();
            let old = diff(&root, name, DiffMode::Commit, Some(first.trim()));
            assert!(old.is_err(), "{name}");
            // The whole folder too.
            std::fs::rename(root.join("app"), root.join("app-was")).unwrap();
            symlink("app-was", root.join("app")).unwrap();
            let old = diff(&root, name, DiffMode::Commit, Some(first.trim()));
            assert!(old.is_err(), "{name}, by a link");
            std::fs::remove_file(root.join("app")).unwrap();
            std::fs::rename(root.join("app-was"), root.join("app")).unwrap();
        }
        write("moved.txt", "ours\n");
        assert!(patch("moved.txt", DiffMode::Unstaged).contains("ours"));
        // Its history stays its own once the folder is gone.
        std::fs::remove_dir_all(root.join("app")).unwrap();
        for mode in modes {
            assert_eq!(patch("app/kept.txt", mode), "", "{mode:?}");
        }
        let first = git::git(&root, &["rev-parse", "HEAD~1"]).unwrap();
        let old = diff(&root, "app/kept.txt", DiffMode::Commit, Some(first.trim()));
        assert!(old.is_err(), "the folder isn't there now");
        let page = Page {
            cursor: None,
            limit: None,
        };
        let status = status(&root, "a", "r", &page).ok().unwrap().to_string();
        assert!(!status.contains("app/"), "{status}");
        assert!(status.contains("plain.txt"));
    }
}
