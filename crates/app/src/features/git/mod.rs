//! Git for the right rail, the sidebar's Changes and Branches tabs and the
//! Git pane. Runs `git`; call everything here off the UI thread.
//!
//! The output parsers and their models are `gentle_core::git`. Here, the
//! parent runs `git` and finds the top level; `snapshot` builds the right
//! rail's change list, `changes` reads and acts on the work tree for the
//! Changes tab, `refs` lists and acts on the Branches tab's refs, `log`
//! reads the commits for the Git pane, and `ops` runs the Git pane's actions.

use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use super::files::Text;

type GitResult<T> = Result<T, Text>;

mod changes;
mod log;
pub mod ops;
mod refs;
mod snapshot;

pub(crate) use changes::default_remote;
pub use changes::{
    commit, discard, last_commit_message, push, stage, stage_tracked, staged_diff, stash_count,
    stash_push, unstage, unstage_all, work_tree,
};
pub use gentle_core::git::log::{Commit, Graph, GraphMode};
pub use gentle_core::git::refs::{RefEntry, RefsSnapshot, Worktree};
pub use gentle_core::git::status::{
    ChangeGroup, EntryKind, GitSnapshot, StatusEntry, WorkTree, change_groups,
};
#[cfg(test)]
pub(in crate::features) use log::tests::branched_repo;
pub use log::{History, Scope, earlier, history, history_mode};
pub(in crate::features) use log::{graph_mode_from, save_graph_mode_to};
pub(crate) use log::{in_progress, remote_names};
pub use refs::{
    DIRTY_WORKTREE, StashAction, WorktreeRemoval, add_worktree, checkout_remote,
    default_worktree_path, linked_worktree_label, preview_prune_worktrees, prune_worktrees,
    refs_snapshot, remove_worktree, stash, worktree_removal,
};
pub(crate) use refs::{delete_branch, list_worktrees, stashes};
pub use snapshot::snapshot;

fn git_command(cwd: &Path, env: &[(&str, &str)]) -> std::process::Command {
    let command = crate::features::backend::git(cwd, env);
    #[cfg(test)]
    let command = {
        let mut command = command;
        for key in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
        ] {
            command.env_remove(key);
        }
        command
    };
    command
}

pub(crate) fn git(cwd: &Path, args: &[&str]) -> Option<String> {
    let mut command = git_command(cwd, &[]);
    command
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let out = command.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Read the rewrite rules as seen with the proposed URL in place (including
/// conditional includes). Status 1 without a diagnostic means no matches.
fn url_rewrites(cwd: &Path, name: &str, url: &str) -> Option<String> {
    let output = git_command(cwd, &[])
        .args([
            "-c",
            &format!("remote.{name}.url={url}"),
            "config",
            "--null",
            "--get-regexp",
            r"^url\..*\.(insteadof|pushinsteadof)$",
        ])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if output.status.success() || (output.status.code() == Some(1) && output.stderr.is_empty()) {
        String::from_utf8(output.stdout).ok()
    } else {
        None
    }
}

/// Stop an in-flight history walk if its dock is hidden.
fn walk(cwd: &Path, args: &[&str], stop: Option<&async_channel::Receiver<()>>) -> Option<String> {
    let Some(stop) = stop else {
        return git(cwd, args);
    };
    if stop.is_closed() {
        return None;
    }
    let child = smol::process::Command::from(git_command(cwd, &[]))
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let out = smol::block_on(smol::future::race(
        async {
            let _ = stop.recv().await;
            None
        },
        async { child.output().await.ok() },
    ))?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn rev_parse_path(cwd: &Path, args: &[&str]) -> Option<PathBuf> {
    let output = git(cwd, args)?;
    let path = output.strip_suffix('\n')?;
    (!path.is_empty()).then(|| crate::features::backend::host_path(cwd, path))
}

/// The repository's top level for any path inside it.
pub fn toplevel(cwd: &Path) -> Option<PathBuf> {
    rev_parse_path(cwd, &["rev-parse", "--show-toplevel"])
}

pub(crate) fn absolute_git_dir(cwd: &Path) -> Option<PathBuf> {
    rev_parse_path(cwd, &["rev-parse", "--absolute-git-dir"])
}

/// Shared mutation identity of a main and its linked worktrees.
pub(crate) fn common_dir(toplevel: &Path) -> Option<PathBuf> {
    let host = rev_parse_path(
        toplevel,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    Some(host.canonicalize().unwrap_or(host))
}

/// Ask the same Git backend what both transports would use. `get-url`
/// requires a repository-local remote, so put only the proposed URL and the
/// applicable rewrite config in a temporary bare repository.
pub(crate) fn effective_remote_urls(top: &Path, name: &str, url: &str) -> Option<[String; 2]> {
    let rules = url_rewrites(top, name, url)?;
    if rules.is_empty() {
        return Some([url.to_owned(), url.to_owned()]);
    }

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).ok()?;
    let dir = std::env::temp_dir().join(format!(
        "osdy-remote-url-{:032x}",
        u128::from_ne_bytes(nonce)
    ));
    std::fs::create_dir(&dir).ok()?;
    let dir = Scratch(dir);
    let there = |path: &Path| crate::features::backend::there(top, path);
    let git_dir = there(&dir.0);
    let git_dir_arg = format!("--git-dir={git_dir}");
    let config = there(&dir.0.join("config"));
    let global = there(&dir.0.join("no-global-config"));
    let objects = there(&dir.0.join("objects"));
    // Feed each rule as an ordered Git config entry. Writing them with
    // `git config --add` can group keys by subsection and change tie order.
    let mut overrides = Vec::new();
    for (index, rule) in rules.split_terminator('\0').enumerate() {
        let (key, value) = rule.split_once('\n')?;
        overrides.push((format!("GIT_CONFIG_KEY_{index}"), key));
        overrides.push((format!("GIT_CONFIG_VALUE_{index}"), value));
    }
    let count = (overrides.len() / 2).to_string();
    let mut env = vec![
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", &global),
        ("GIT_CONFIG_COUNT", count.as_str()),
        ("GIT_CONFIG_PARAMETERS", ""),
        ("GIT_COMMON_DIR", &git_dir),
        ("GIT_OBJECT_DIRECTORY", &objects),
    ];
    env.extend(overrides.iter().map(|(key, value)| (key.as_str(), *value)));
    let run = |args: &[&str]| {
        let mut command = git_command(top, &env);
        let output = command
            .arg(&git_dir_arg)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        output.status.success().then_some(output.stdout)
    };
    run(&["init", "--bare", "--template="])?;
    run(&[
        "config",
        "--file",
        &config,
        "--add",
        "remote.check.url",
        url,
    ])?;
    let read = |args: &[&str]| {
        let output = String::from_utf8(run(args)?).ok()?;
        Some(output.strip_suffix('\n')?.to_owned())
    };
    Some([
        read(&["remote", "get-url", "--", "check"])?,
        read(&["remote", "get-url", "--push", "--", "check"])?,
    ])
}

/// The checkout folder name, only when `cwd` is inside a linked worktree.
pub fn linked_worktree(cwd: &Path) -> Option<String> {
    let paths = git(
        cwd,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
            "--show-toplevel",
        ],
    )?;
    let mut paths = paths.lines();
    let (git_dir, common_dir, toplevel) = (paths.next()?, paths.next()?, paths.next()?);
    if paths.next().is_some() {
        return None;
    }
    gentle_core::git::repo::linked_worktree_name(git_dir, common_dir, toplevel)
}

/// The last year's commit times (Unix seconds) on every ref, merges aside,
/// for the Git pane's activity strip.
pub fn activity(toplevel: &Path, stop: Option<&async_channel::Receiver<()>>) -> Vec<i64> {
    use gentle_core::git::activity::{LOG_ARGS, WEEKS, parse_times};
    // A week of slack: the grid starts on a Sunday up to a week before.
    let since = format!("--since={} days ago", WEEKS * 7 + 7);
    let mut args = LOG_ARGS.to_vec();
    args.push(&since);
    walk(toplevel, &args, stop)
        .map(|raw| parse_times(&raw))
        .unwrap_or_default()
}

/// A git setting as the repository sees it (`user.email`, `github.user`).
pub fn config(toplevel: &Path, key: &str) -> Option<String> {
    git(toplevel, &["config", key])
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// The shortened path of the repository when `root` is a folder inside a
/// larger one (its top level is above it); `None` when `root` is the top level.
pub fn repository_path(root: &Path, toplevel: &Path) -> Option<String> {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let home = dirs::home_dir();
    gentle_core::git::repo::nested_repository(
        &root.to_string_lossy(),
        &toplevel.to_string_lossy(),
        home.as_deref().map(|h| h.to_string_lossy()).as_deref(),
        cfg!(any(windows, target_os = "macos")),
    )
}

/// Run `git` for its effect. The error is git's own message; credentials
/// are never prompted for (there is no terminal to answer).
fn run(cwd: &Path, args: &[&str]) -> GitResult<String> {
    run_output(cwd, args, &[]).map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_output(cwd: &Path, args: &[&str], env: &[(&str, &str)]) -> GitResult<Output> {
    let mut vars = vec![("GIT_TERMINAL_PROMPT", "0")];
    vars.extend_from_slice(env);
    let mut command = git_command(cwd, &vars);
    command.args(args).stdin(Stdio::null());
    let out = command.output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(out)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let message = if stderr.trim().is_empty() {
            stdout
        } else {
            stderr
        };
        Err(message.trim().to_string().into())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A fresh repository under the temp folder, named after `test`, with one
    /// commit and three changes: `same.txt` rewritten with the same content
    /// and an older mtime (its index entry is stat-dirty, so a git command
    /// that refreshes the index rewrites `.git/index`), `edit.txt` edited
    /// (one line added, one replaced: 2 added, 1 removed) and `new.txt`
    /// untracked (one line). `None` without git.
    pub(super) fn stat_dirty_repo(test: &str) -> Option<PathBuf> {
        pi_rpc::command("git").arg("--version").output().ok()?;
        let dir = std::env::temp_dir().join(format!(
            "gs-git-{test}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let sh = |args: &[&str]| run(&dir, args).unwrap();
        sh(&["init", "-q", "-b", "main"]);
        sh(&["config", "user.email", "t@example.com"]);
        sh(&["config", "user.name", "T"]);
        sh(&["config", "commit.gpgsign", "false"]);
        let same = dir.join("same.txt");
        std::fs::write(&same, "one\n").unwrap();
        std::fs::write(dir.join("edit.txt"), "a\nb\n").unwrap();
        sh(&["add", "same.txt", "edit.txt"]);
        sh(&["commit", "-q", "-m", "first"]);
        std::fs::write(dir.join("edit.txt"), "a\nc\nd\n").unwrap();
        std::fs::write(dir.join("new.txt"), "x\n").unwrap();
        std::fs::write(&same, "one\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&same)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
            .unwrap();
        Some(dir)
    }

    pub(crate) fn with_linked_repo(test: impl FnOnce(&Path, &Path)) {
        use std::sync::atomic::{AtomicU64, Ordering};

        static NEXT: AtomicU64 = AtomicU64::new(0);
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(std::env::temp_dir().join(format!(
            "gentle-worktree-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        let main = scratch.0.join("main");
        let linked = scratch.0.join("linked");
        std::fs::create_dir_all(&main).unwrap();
        let sh = |args: &[&str]| run(&main, args).unwrap();
        sh(&["init", "-q", "-b", "main"]);
        sh(&["config", "user.email", "t@example.com"]);
        sh(&["config", "user.name", "T"]);
        sh(&["config", "commit.gpgsign", "false"]);
        sh(&["commit", "-qm", "base", "--allow-empty"]);
        sh(&["worktree", "add", "-qb", "topic", "../linked"]);
        test(&main, &linked);
    }

    #[test]
    fn linked_worktree_returns_only_the_linked_checkout_folder_name() {
        with_linked_repo(|main, linked| {
            assert_eq!(linked_worktree(linked).as_deref(), Some("linked"));
            assert_eq!(linked_worktree(main), None);
            assert_eq!(linked_worktree(main.parent().unwrap()), None);
        });
    }

    #[test]
    fn worktree_rows_report_own_status_and_skip_missing_folders() {
        use gentle_core::git::refs::WorktreeStatus;

        with_linked_repo(|main, linked| {
            run(linked, &["branch", "--set-upstream-to=main"]).unwrap();
            run(linked, &["commit", "-qm", "ahead", "--allow-empty"]).unwrap();
            run(main, &["commit", "-qm", "behind", "--allow-empty"]).unwrap();
            let loose = linked.join("loose");
            std::fs::create_dir(&loose).unwrap();
            std::fs::write(loose.join("a"), "a").unwrap();
            std::fs::write(loose.join("b"), "b").unwrap();
            run(main, &["worktree", "add", "-qb", "stale", "../stale"]).unwrap();
            std::fs::remove_dir_all(main.with_file_name("stale")).unwrap();

            let rows = refs_snapshot(main).unwrap().worktrees;
            let state = |branch: &str| {
                &rows
                    .iter()
                    .find(|w| w.branch.as_deref() == Some(branch))
                    .unwrap()
                    .status
            };
            assert_eq!(
                *state("main"),
                Some(WorktreeStatus {
                    changed: 0,
                    upstream: None
                })
            );
            assert_eq!(
                *state("topic"),
                Some(WorktreeStatus {
                    changed: 2,
                    upstream: Some((1, 1))
                })
            );
            assert_eq!(*state("stale"), None);
        });
    }

    #[test]
    fn worktree_tab_label_is_only_for_linked_worktrees() {
        with_linked_repo(|main, linked| {
            let sub = linked.join("sub");
            std::fs::create_dir(&sub).unwrap();
            assert_eq!(linked_worktree_label(main), None);
            assert_eq!(linked_worktree_label(main.parent().unwrap()), None);
            assert_eq!(linked_worktree_label(&sub).as_deref(), Some("topic"));
            run(linked, &["switch", "--detach", "-q"]).unwrap();
            let head = git(linked, &["rev-parse", "HEAD"]).unwrap();
            assert_eq!(linked_worktree_label(&sub).as_deref(), Some(&head[..7]));
        });
    }

    #[test]
    fn worktree_add_rejects_invalid_branch_duplicate_branch_and_existing_folder() {
        with_linked_repo(|main, linked| {
            let path = main.with_file_name("custom");
            let before = refs_snapshot(main).unwrap();
            let cases: [(&str, &Path, &str); 5] = [
                ("", &path, "Enter a branch name."),
                ("bad..name", &path, "Enter a valid Git branch name."),
                ("@{-1}", &path, "Enter a valid Git branch name."),
                ("topic", &path, "That branch already exists."),
                ("new", linked, "The destination folder already exists."),
            ];
            for (branch, folder, error) in cases {
                assert_eq!(
                    add_worktree(main, branch, true, None, Some(folder))
                        .unwrap_err()
                        .render(),
                    error
                );
                assert_eq!(refs_snapshot(main).unwrap(), before);
                assert!(!path.exists());
                assert!(linked.is_dir());
            }
        });
    }

    #[test]
    fn worktree_add_honors_explicit_base_and_folder_and_keeps_head_default() {
        with_linked_repo(|main, linked| {
            run(
                linked,
                &["commit", "-qm", "different base", "--allow-empty"],
            )
            .unwrap();
            let explicit = main.with_file_name("my folder");
            assert_eq!(
                add_worktree(
                    main,
                    "explicit",
                    true,
                    Some("refs/heads/topic"),
                    Some(&explicit)
                )
                .unwrap(),
                explicit
            );
            assert_eq!(
                git(&explicit, &["rev-parse", "HEAD"]),
                git(linked, &["rev-parse", "HEAD"])
            );
            run(
                main,
                &[
                    "update-ref",
                    "refs/remotes/origin/topic",
                    "refs/heads/topic",
                ],
            )
            .unwrap();
            let remote = main.with_file_name("remote-base");
            add_worktree(
                main,
                "from-remote",
                true,
                Some("refs/remotes/origin/topic"),
                Some(&remote),
            )
            .unwrap();
            assert_eq!(
                git(&remote, &["rev-parse", "HEAD"]),
                git(linked, &["rev-parse", "HEAD"])
            );

            let default = add_worktree(linked, "default", true, None, None).unwrap();
            // The same folder, whatever separators Git printed (Windows'
            // `git worktree list` uses forward slashes).
            assert_eq!(
                default.canonicalize().unwrap(),
                main.canonicalize()
                    .unwrap()
                    .with_file_name("main.worktrees")
                    .join("default")
            );
            assert_eq!(
                git(&default, &["rev-parse", "HEAD"]),
                git(linked, &["rev-parse", "HEAD"])
            );
        });
    }

    #[test]
    fn worktree_remove_blocks_dirty_and_keeps_files_and_registration() {
        with_linked_repo(|main, linked| {
            std::fs::write(linked.join("wip.txt"), "unsaved").unwrap();
            let before = refs_snapshot(main).unwrap();
            assert_eq!(worktree_removal(main, linked).unwrap().changes, ["wip.txt"]);
            assert_eq!(
                remove_worktree(main, linked, Some("topic"))
                    .unwrap_err()
                    .render(),
                "This worktree has uncommitted changes. Commit or discard them before removing it."
            );
            assert_eq!(
                std::fs::read_to_string(linked.join("wip.txt")).unwrap(),
                "unsaved"
            );
            assert_eq!(refs_snapshot(main).unwrap(), before);
        });
    }

    #[test]
    fn worktree_remove_only_deletes_branch_when_requested_and_git_allows_it() {
        with_linked_repo(|main, linked| {
            assert!(remove_worktree(main, linked, None).unwrap().is_none());
            assert!(!linked.exists());
            assert!(git(main, &["show-ref", "--verify", "refs/heads/topic"]).is_some());
            add_worktree(main, "topic", false, None, Some(linked)).unwrap();
            assert!(
                remove_worktree(main, linked, Some("topic"))
                    .unwrap()
                    .is_none()
            );
            assert!(!linked.exists());
            assert!(git(main, &["show-ref", "--verify", "refs/heads/topic"]).is_none());

            add_worktree(main, "unmerged", true, None, Some(linked)).unwrap();
            run(linked, &["commit", "-qm", "unmerged", "--allow-empty"]).unwrap();
            let refusal = remove_worktree(linked, linked, Some("unmerged"))
                .unwrap()
                .unwrap();
            assert!(refusal.render().contains("unmerged"));
            assert!(!linked.exists());
            assert!(git(main, &["show-ref", "--verify", "refs/heads/unmerged"]).is_some());
        });
    }

    /// The real git commands against a throwaway repository.
    #[test]
    fn smoke_against_temp_repo() {
        if pi_rpc::command("git").arg("--version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "gentle-git-smoke-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let sh = |args: &[&str]| run(&dir, args).unwrap();
        sh(&["init", "-q", "-b", "main"]);
        sh(&["config", "user.email", "t@example.com"]);
        sh(&["config", "user.name", "T"]);
        sh(&["config", "commit.gpgsign", "false"]);
        let top = toplevel(&dir).unwrap();

        // Before the first commit: no HEAD, nothing to unstage against.
        std::fs::write(dir.join("a file.txt"), "one\n").unwrap();
        let tree = work_tree(&top).unwrap();
        assert_eq!(tree.branch.head.as_deref(), Some("main"));
        assert_eq!(tree.branch.oid, None);
        assert_eq!(tree.entries[0].unstaged(), Some('?'));
        stage(&top, &["a file.txt".into()]).unwrap();
        assert_eq!(work_tree(&top).unwrap().entries[0].staged(), Some('A'));
        unstage_all(&top).unwrap();
        assert_eq!(work_tree(&top).unwrap().entries[0].unstaged(), Some('?'));
        stage(&top, &["a file.txt".into()]).unwrap();
        assert!(commit(&top, "", "", false).is_err());
        commit(&top, "feat: first", "Body line.", false).unwrap();
        assert_eq!(
            last_commit_message(&top),
            Some(("feat: first".into(), "Body line.".into()))
        );

        // The Unstaged group's "Stage all": tracked edits only, new files stay.
        std::fs::write(dir.join("a file.txt"), "edit\n").unwrap();
        std::fs::write(dir.join("loose.txt"), "x\n").unwrap();
        stage_tracked(&top).unwrap();
        let sides: Vec<_> = work_tree(&top)
            .unwrap()
            .entries
            .iter()
            .map(|e| (e.path.clone(), e.staged(), e.unstaged()))
            .collect();
        assert_eq!(
            sides,
            vec![
                ("a file.txt".to_string(), Some('M'), None),
                ("loose.txt".to_string(), None, Some('?')),
            ]
        );
        unstage_all(&top).unwrap();
        discard(&top, &work_tree(&top).unwrap().entries[0], false).unwrap();
        std::fs::remove_file(dir.join("loose.txt")).unwrap();
        assert!(work_tree(&top).unwrap().entries.is_empty());

        // Staged and unstaged halves of one file, then a rename.
        std::fs::write(dir.join("a file.txt"), "two\n").unwrap();
        stage(&top, &["a file.txt".into()]).unwrap();
        std::fs::write(dir.join("a file.txt"), "three\n").unwrap();
        let entry = work_tree(&top).unwrap().entries.remove(0);
        assert_eq!((entry.staged(), entry.unstaged()), (Some('M'), Some('M')));
        assert!(staged_diff(&top, 10_000).unwrap().contains("+two"));
        discard(&top, &entry, false).unwrap();
        let entry = work_tree(&top).unwrap().entries.remove(0);
        assert_eq!((entry.staged(), entry.unstaged()), (Some('M'), None));
        unstage(&top, &["a file.txt".into()]).unwrap();
        discard(&top, &work_tree(&top).unwrap().entries[0], false).unwrap();
        assert!(work_tree(&top).unwrap().entries.is_empty());
        sh(&["mv", "a file.txt", "b file.txt"]);
        let entry = work_tree(&top).unwrap().entries.remove(0);
        assert_eq!(entry.staged(), Some('R'));
        assert_eq!(entry.orig.as_deref(), Some("a file.txt"));
        discard(&top, &entry, true).unwrap();
        assert!(work_tree(&top).unwrap().entries.is_empty());
        commit(&top, "", "", true).unwrap();

        // Stash, refs and the footer numbers.
        std::fs::write(dir.join("new.txt"), "x\n").unwrap();
        stash_push(&top, "parked").unwrap();
        sh(&["branch", "feature/x"]);
        sh(&["tag", "v0.1"]);
        let refs = refs_snapshot(&top).unwrap();
        assert_eq!(refs.head.branch.as_deref(), Some("main"));
        assert_eq!(refs.head.upstream, None);
        assert_eq!(refs.head.commits, 1);
        assert!(!refs.head.dirty);
        assert_eq!(refs.branches.len(), 2);
        assert!(refs.branches.iter().any(|b| b.current && b.name == "main"));
        assert_eq!(refs.tags[0].name, "v0.1");
        assert_eq!(refs.stashes[0].message, "parked");
        assert_eq!(refs.worktrees.len(), 1);
        assert_eq!(refs.worktrees[0].branch.as_deref(), Some("main"));
        assert!(refs.worktrees[0].main && refs.worktrees[0].current);
        stash(&top, StashAction::Pop, &refs.stashes[0].name).unwrap();
        assert_eq!(work_tree(&top).unwrap().entries[0].path, "new.txt");
        assert!(push(&top).unwrap_err().render().contains("no remote"));
        stash_push(&top, "parked again").unwrap();

        // Worktrees: beside the repository, even when made from a linked one.
        let feature = add_worktree(&top, "feature/x", false, None, None).unwrap();
        let siblings = top.with_file_name(format!(
            "{}.worktrees",
            top.file_name().unwrap().to_string_lossy()
        ));
        assert_eq!(feature, siblings.join("feature-x"));
        let fix = add_worktree(&feature, "fix", true, None, None).unwrap();
        assert_eq!(fix, siblings.join("fix"));
        let refs = refs_snapshot(&top).unwrap();
        assert_eq!(refs.worktrees.len(), 3);
        assert!(refs.branches.iter().any(|b| b.name == "fix"));
        sh(&["branch", "available"]);
        let linked_refs = refs_snapshot(&feature).unwrap();
        assert!(linked_refs.worktrees[0].main && !linked_refs.worktrees[0].current);
        let current: Vec<_> = linked_refs.worktrees.iter().filter(|w| w.current).collect();
        assert_eq!(current.len(), 1);
        assert!(!current[0].main);
        assert_eq!(current[0].path, feature);
        for occupied in ["main", "feature/x", "fix"] {
            assert!(linked_refs.branch_has_worktree(occupied), "{occupied}");
        }
        assert!(!linked_refs.branch_has_worktree("available"));
        // A branch checked out elsewhere can't get a second worktree.
        assert!(add_worktree(&top, "fix", false, None, None).is_err());
        // Changes of its own keep a worktree; without them it goes, its
        // branch stays.
        std::fs::write(fix.join("wip.txt"), "x\n").unwrap();
        assert!(remove_worktree(&top, &fix, None).is_err());
        std::fs::remove_file(fix.join("wip.txt")).unwrap();
        remove_worktree(&top, &fix, None).unwrap();
        assert!(!fix.exists());
        assert!(
            refs_snapshot(&top)
                .unwrap()
                .branches
                .iter()
                .any(|b| b.name == "fix")
        );
        // Preview is read-only and includes every entry, not just the menu row.
        assert!(preview_prune_worktrees(&top).unwrap().is_empty());
        let second = add_worktree(&top, "available", false, None, None).unwrap();
        std::fs::remove_dir_all(&feature).unwrap();
        let first_preview = preview_prune_worktrees(&top).unwrap();
        assert_eq!(first_preview.len(), 1);
        assert!(first_preview[0].starts_with("worktrees/feature-x: "));
        std::fs::remove_dir_all(&second).unwrap();
        let before = refs_snapshot(&top).unwrap().worktrees;
        assert_eq!(before.len(), 3);
        assert_eq!(before.iter().filter(|w| w.prunable).count(), 2);
        let preview = preview_prune_worktrees(&top).unwrap();
        assert_eq!(preview.len(), 2);
        assert!(preview[0].starts_with("worktrees/available: "));
        assert_eq!(preview[1], first_preview[0]);
        assert_eq!(refs_snapshot(&top).unwrap().worktrees, before);
        assert!(prune_worktrees(&top, &first_preview).is_err());
        assert_eq!(refs_snapshot(&top).unwrap().worktrees, before);
        prune_worktrees(&top, &preview).unwrap();
        let remaining = refs_snapshot(&top).unwrap().worktrees;
        assert_eq!(remaining, vec![before[0].clone()]);
        assert!(preview_prune_worktrees(&top).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&siblings);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
