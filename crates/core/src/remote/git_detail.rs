//! Validated parameters for the Git detail requests. Repository-dependent
//! selector checks are made by the desktop, at the time of the operation.

use serde::Deserialize;
use serde_json::Value;

use super::{folders, protocol::ErrorCode};

pub const PRUNE_LIMIT: usize = 64 * 1024;
pub const TEXT_LIMIT: usize = 512;
pub const MESSAGE_LIMIT: usize = 16 * 1024;
pub const PATCH_LIMIT: usize = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub agent_id: String,
    #[serde(flatten)]
    pub query: Query,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Query {
    Status {
        #[serde(flatten)]
        page: Page,
    },
    Diff {
        path: String,
        mode: DiffMode,
        commit: Option<String>,
    },
    Log {
        #[serde(default)]
        scope: LogScope,
        branch: Option<String>,
        #[serde(default)]
        mode: LogMode,
        #[serde(flatten)]
        page: Page,
    },
    Commit {
        commit: Option<String>,
        #[serde(flatten)]
        page: Page,
    },
    Refs {
        kind: RefKind,
        #[serde(flatten)]
        page: Page,
    },
    Action {
        #[serde(flatten)]
        action: Action,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Page {
    pub cursor: Option<String>,
    pub limit: Option<usize>,
}

impl Page {
    pub fn limit(&self) -> usize {
        self.limit.unwrap_or(50)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffMode {
    Head,
    Staged,
    Unstaged,
    Commit,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogScope {
    #[default]
    Head,
    Branch,
    All,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogMode {
    #[default]
    Full,
    FirstParent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    Branches,
    RemoteBranches,
    Tags,
    Remotes,
    Stashes,
    Worktrees,
    Submodules,
    WorktreePrune,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Staged,
    Unstaged,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pull {
    #[default]
    Merge,
    FfOnly,
    Rebase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reset {
    KeepChanges,
    DiscardChanges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lfs {
    Checkout,
    Pull,
    Push,
    Prune,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Action {
    Stage {
        paths: Vec<String>,
    },
    StageTracked,
    Unstage {
        paths: Vec<String>,
    },
    UnstageAll,
    Discard {
        path: String,
        side: Side,
    },
    Commit {
        #[serde(flatten)]
        message: CommitMessage,
    },
    CommitPush {
        #[serde(flatten)]
        message: CommitMessage,
    },
    GenerateCommitMessage,
    StashPush {
        #[serde(default)]
        message: String,
    },
    StashApply {
        name: String,
        hash: String,
    },
    StashPop {
        name: String,
        hash: String,
    },
    StashDrop {
        name: String,
        hash: String,
    },
    Fetch,
    Pull {
        #[serde(default)]
        mode: Pull,
    },
    Push,
    CreateBranch {
        name: String,
        at: String,
        checkout: Option<bool>,
    },
    SwitchBranch {
        branch: String,
    },
    CheckoutRemote {
        branch: String,
    },
    DeleteBranch {
        branch: String,
    },
    CheckoutDetached {
        commit: String,
    },
    CreateTag {
        name: String,
        at: String,
        #[serde(default)]
        message: String,
    },
    PushTag {
        tag: String,
    },
    DeleteTag {
        tag: String,
    },
    CherryPick {
        commit: String,
    },
    Revert {
        commit: String,
    },
    Reset {
        commit: String,
        mode: Reset,
    },
    Reword {
        subject: String,
    },
    AddRemote {
        name: String,
        url: String,
    },
    Lfs {
        action: Lfs,
    },
    Continue {
        operation: Operation,
    },
    Abort {
        operation: Operation,
    },
    AddWorktree {
        branch: String,
        new: bool,
        at: Option<String>,
    },
    RemoveWorktree {
        path: String,
        delete_branch: Option<String>,
    },
    PruneWorktrees {
        entries: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CommitMessage {
    pub summary: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub amend: bool,
}

fn field(value: &str, limit: usize) -> bool {
    value.len() <= limit && !value.contains('\0')
}

pub fn selector(value: &str) -> bool {
    !value.is_empty() && field(value, TEXT_LIMIT)
}

pub fn path(value: &str) -> bool {
    !value.is_empty()
        && field(value, 4096)
        && folders::components(value).is_some_and(|parts| {
            parts.into_iter().all(|name| {
                !name.eq_ignore_ascii_case(".git")
                    && (!cfg!(windows)
                        || (!name.contains([':', '\\'])
                            && !name.ends_with([' ', '.'])
                            && !name.eq_ignore_ascii_case("git~1")))
            })
        })
}

pub fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn ref_name(value: &str) -> bool {
    selector(value)
        && value != "@"
        && !value.starts_with('-')
        && !value.ends_with('.')
        && !value.contains("..")
        && !value.contains("@{")
        && !value
            .bytes()
            .any(|b| b <= b' ' || b == 127 || b"~^:?*[\\".contains(&b))
        && value
            .split('/')
            .all(|s| !s.is_empty() && !s.starts_with('.') && !s.ends_with(".lock"))
}

fn branch_name(value: &str) -> bool {
    value != "HEAD" && ref_name(value)
}

/// Match Git's HTTPS and SSH transports without admitting helpers, local
/// paths, URL userinfo on HTTPS, or passwords on SSH.
pub fn remote_url(url: &str) -> bool {
    if !field(url, 2048)
        || url.bytes().any(|b| b <= b' ' || b == 127)
        || url.contains(['\\', '?', '#'])
    {
        return false;
    }
    let (authority, ssh, port_allowed) = if let Some(rest) = url.strip_prefix("https://") {
        (rest.split('/').next().unwrap_or_default(), false, true)
    } else if let Some(rest) = url.strip_prefix("ssh://") {
        (rest.split('/').next().unwrap_or_default(), true, true)
    } else {
        let Some((authority, path)) = url.split_once(':') else {
            return false;
        };
        // A drive-relative or absolute Windows path is not an SSH URL.
        if path.is_empty()
            || path.starts_with(':')
            || path.starts_with("//")
            || path.contains("://")
            || authority.len() == 1 && authority.as_bytes()[0].is_ascii_alphabetic()
        {
            return false;
        }
        (authority, true, false)
    };
    let host = match authority.split_once('@') {
        Some((user, host))
            if ssh
                && !user.starts_with('-')
                && !user.is_empty()
                && user
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) =>
        {
            host
        }
        Some(_) => return false,
        None => authority,
    };
    let valid_port = |port: &str| {
        !port.is_empty()
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|port| port > 0)
    };
    if let Some((ip, suffix)) = host.strip_prefix('[').and_then(|h| h.split_once(']')) {
        return ip.parse::<std::net::Ipv6Addr>().is_ok()
            && (suffix.is_empty()
                || port_allowed && suffix.strip_prefix(':').is_some_and(valid_port));
    }
    let host = match host.split_once(':') {
        Some((host, port)) if port_allowed && valid_port(port) => host,
        Some(_) => return false,
        None => host,
    };
    !host.is_empty()
        && !host.starts_with('-')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn stash_name(value: &str) -> bool {
    selector(value)
        && value
            .strip_prefix("stash@{")
            .and_then(|n| n.strip_suffix('}'))
            .is_some_and(|n| n.parse::<usize>().is_ok_and(|index| index.to_string() == n))
}

impl Action {
    fn valid(&self) -> bool {
        use Action::*;
        match self {
            Stage { paths } | Unstage { paths } => {
                (1..=32).contains(&paths.len())
                    && paths
                        .iter()
                        .enumerate()
                        .all(|(i, p)| path(p) && !paths[..i].contains(p))
            }
            Discard { path: p, .. } => path(p),
            Commit { message: m } | CommitPush { message: m } => {
                field(&m.summary, MESSAGE_LIMIT)
                    && field(&m.description, MESSAGE_LIMIT)
                    && (m.amend || !m.summary.trim().is_empty())
            }
            StashPush { message } => field(message, MESSAGE_LIMIT),
            StashApply { name, hash } | StashPop { name, hash } | StashDrop { name, hash } => {
                stash_name(name) && oid(hash)
            }
            CreateBranch { name, at, .. } => branch_name(name) && oid(at),
            SwitchBranch { branch } | DeleteBranch { branch } => branch_name(branch),
            CheckoutRemote { branch } => {
                ref_name(branch) && branch.contains('/') && !branch.ends_with("/HEAD")
            }
            CheckoutDetached { commit }
            | CherryPick { commit }
            | Revert { commit }
            | Reset { commit, .. } => oid(commit),
            CreateTag { name, at, message } => {
                ref_name(name) && oid(at) && field(message, MESSAGE_LIMIT)
            }
            PushTag { tag } | DeleteTag { tag } => ref_name(tag),
            Reword { subject } => field(subject, MESSAGE_LIMIT) && !subject.trim().is_empty(),
            AddRemote { name, url } => ref_name(name) && remote_url(url),
            AddWorktree { branch, new, at } => {
                branch_name(branch) && at.as_deref().is_none_or(|hash| *new && oid(hash))
            }
            RemoveWorktree {
                path,
                delete_branch,
            } => {
                !path.is_empty()
                    && field(path, 4096)
                    && delete_branch.as_deref().is_none_or(branch_name)
            }
            PruneWorktrees { entries } => {
                entries.iter().all(|e| !e.is_empty() && !e.contains('\0'))
                    && serde_json::to_vec(entries).is_ok_and(|bytes| bytes.len() <= PRUNE_LIMIT)
            }
            StageTracked
            | UnstageAll
            | GenerateCommitMessage
            | Fetch
            | Pull { .. }
            | Push
            | Lfs { .. }
            | Continue { .. }
            | Abort { .. } => true,
        }
    }
}

pub(super) fn parse(method: &str, params: Value) -> Result<Request, (ErrorCode, String)> {
    let bad = |message: &str| (ErrorCode::BadRequest, message.to_owned());
    let Value::Object(mut params) = params else {
        return Err(bad("params must be an object"));
    };
    let has_page_fields = params.contains_key("cursor") || params.contains_key("limit");
    // Inject the actual envelope's method, not a field supplied by the phone.
    params.insert(
        "method".into(),
        Value::String(method.trim_start_matches("git_").into()),
    );
    let request: Request =
        serde_json::from_value(Value::Object(params)).map_err(|_| bad("Invalid Git parameters"))?;
    if !selector(&request.agent_id) {
        return Err(bad("Invalid agentId"));
    }
    use Query::*;
    let valid = match &request.query {
        Diff {
            path: p,
            mode,
            commit,
        } => {
            path(p)
                && match mode {
                    DiffMode::Commit => commit.as_deref().is_some_and(oid),
                    _ => commit.is_none(),
                }
        }
        Log { scope, branch, .. } => match scope {
            LogScope::Branch => branch.as_deref().is_some_and(branch_name),
            _ => branch.is_none(),
        },
        Commit { commit, .. } => commit.as_deref().is_none_or(oid),
        Refs {
            kind: RefKind::WorktreePrune,
            ..
        } => !has_page_fields,
        Action { action } => action.valid(),
        _ => true,
    };
    if !valid {
        return Err(bad("Invalid Git parameters"));
    }
    match &request.query {
        Status { page } | Log { page, .. } | Commit { page, .. } | Refs { page, .. }
            if !(1..=100).contains(&page.limit())
                || page
                    .cursor
                    .as_deref()
                    .is_some_and(|c| c.is_empty() || !field(c, 1024)) =>
        {
            return Err(bad("Invalid Git page"));
        }
        _ => {}
    }
    Ok(request)
}
