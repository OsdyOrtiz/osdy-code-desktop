//! The Git pane's read: a branch's commits (or every ref's), how many there
//! are in all, the local branches to pick from, and the repository's state
//! around HEAD: changes, upstream, remotes and a command stopped midway.

use std::path::Path;

use gentle_core::git::avatar::github_repo;
use gentle_core::git::log::{Commit, GraphMode, LOG_ARGS, parse_log};
use gentle_core::git::ops::InProgress;
use gentle_core::git::refs::parse_left_right;

use super::{git, walk};
use crate::features::backend;
use crate::shared::themes;

/// Which commits the pane lists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Scope {
    /// HEAD's history.
    #[default]
    Head,
    /// One local branch's history.
    Branch(String),
    /// Every branch, remote branch and tag.
    All,
}

/// One read of the Git pane.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    /// Newest first, at most the limit asked for.
    pub commits: Vec<Commit>,
    /// Every commit the scope reaches, loaded or not.
    pub total: usize,
    /// The scope shown: a branch that no longer exists falls back to HEAD.
    pub scope: Scope,
    /// HEAD's branch; `None` on a detached HEAD.
    pub current: Option<String>,
    /// Local branches, most recently committed first.
    pub branches: std::sync::Arc<[String]>,
    /// The work tree has changes not yet committed. Read when HEAD is shown.
    pub dirty: bool,
    /// HEAD's upstream (`origin/main`) and how far HEAD is `(ahead, behind)` it.
    pub upstream: Option<(String, u32, u32)>,
    /// Remote names.
    pub remotes: Vec<String>,
    /// A merge, rebase, cherry-pick or revert waiting on the user.
    pub in_progress: Option<InProgress>,
    /// `(owner, repository)` when the main remote is on GitHub: its API
    /// names the accounts behind commit authors.
    pub github: Option<(String, String)>,
}

impl History {
    /// The branch the list follows, for the header: HEAD's for HEAD.
    pub fn branch(&self) -> Option<&str> {
        match &self.scope {
            Scope::Branch(name) => Some(name),
            Scope::Head => self.current.as_deref(),
            Scope::All => None,
        }
    }
}

/// The newest `limit` commits `scope` reaches. `None` outside a repository;
/// a repository without commits reads as an empty history.
pub fn history(toplevel: &Path, scope: &Scope, limit: usize) -> Option<History> {
    history_mode(toplevel, scope, limit, GraphMode::Full, None)
}

pub fn history_mode(
    toplevel: &Path,
    scope: &Scope,
    limit: usize,
    mode: GraphMode,
    stop: Option<&async_channel::Receiver<()>>,
) -> Option<History> {
    let current = git(toplevel, &["symbolic-ref", "--short", "-q", "HEAD"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let branches: Vec<String> = git(
        toplevel,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:lstrip=2)",
            "refs/heads",
        ],
    )?
    .lines()
    .map(str::to_string)
    .collect();
    // A branch deleted since it was picked falls back to HEAD; HEAD's own
    // branch is HEAD.
    let scope = match scope {
        Scope::Branch(name) if Some(name) == current.as_ref() => Scope::Head,
        Scope::Branch(name) if !branches.contains(name) => Scope::Head,
        other => other.clone(),
    };
    let local_ref;
    let revs: Vec<&str> = match &scope {
        Scope::Head => vec!["HEAD"],
        Scope::Branch(name) => {
            local_ref = format!("refs/heads/{name}");
            vec![&local_ref]
        }
        Scope::All => vec!["--all"],
    };
    let limit = format!("-n{limit}");
    let mut args = LOG_ARGS.to_vec();
    args.extend_from_slice(mode.walk_args());
    args.push(limit.as_str());
    args.extend(&revs);
    args.push("--");
    let commits = walk(toplevel, &args, stop)
        .map(|raw| parse_log(&raw))
        .unwrap_or_default();
    let mut count = vec!["rev-list", "--count"];
    count.extend_from_slice(mode.walk_args());
    count.extend(&revs);
    count.push("--");
    let total = walk(toplevel, &count, stop)
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(commits.len());
    let dirty = !matches!(scope, Scope::Branch(_))
        && git(
            toplevel,
            &[
                "--no-optional-locks",
                "status",
                "--porcelain",
                "--untracked-files=normal",
            ],
        )
        .is_some_and(|s| !s.trim().is_empty());
    let upstream = git(
        toplevel,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ],
    )
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
    .map(|name| {
        let (ahead, behind) = walk(
            toplevel,
            &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
            stop,
        )
        .and_then(|raw| parse_left_right(&raw))
        .unwrap_or((0, 0));
        (name, ahead, behind)
    });
    let remotes = remote_names(toplevel);
    let github = remotes
        .iter()
        .find(|r| *r == "origin")
        .or(remotes.first())
        .and_then(|remote| git(toplevel, &["remote", "get-url", remote]))
        .and_then(|url| github_repo(&url));
    Some(History {
        commits,
        total,
        scope,
        current,
        branches: branches.into(),
        dirty,
        upstream,
        remotes,
        github,
        in_progress: in_progress(toplevel),
    })
}

/// The `n` commits after the first `skip` that `tip` reaches, for "Load
/// earlier" to add to a read of `scope` that started at `tip`, without reading
/// again what that read holds. `None` when `scope` has no single tip (every
/// ref) or it no longer starts at `tip` (a new or amended commit, a deleted
/// branch): the page would not continue that read.
pub fn earlier(
    toplevel: &Path,
    scope: &Scope,
    tip: &str,
    skip: usize,
    n: usize,
    mode: GraphMode,
    stop: Option<&async_channel::Receiver<()>>,
) -> Option<Vec<Commit>> {
    let local_ref;
    let rev = match scope {
        Scope::Head => "HEAD",
        Scope::Branch(name) => {
            local_ref = format!("refs/heads/{name}");
            &local_ref
        }
        Scope::All => return None,
    };
    let now = git(
        toplevel,
        &["rev-parse", "--verify", "-q", &format!("{rev}^{{commit}}")],
    )?;
    if now.trim() != tip {
        return None;
    }
    let skip = format!("--skip={skip}");
    let limit = format!("-n{n}");
    let mut args = LOG_ARGS.to_vec();
    args.extend_from_slice(mode.walk_args());
    args.extend([skip.as_str(), limit.as_str(), tip, "--"]);
    walk(toplevel, &args, stop).map(|raw| parse_log(&raw))
}

pub(crate) fn remote_names(toplevel: &Path) -> Vec<String> {
    git(toplevel, &["remote"])
        .map(|raw| raw.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// The command git stopped in, from what its directory holds.
pub fn in_progress(toplevel: &Path) -> Option<InProgress> {
    let dir = git(toplevel, &["rev-parse", "--absolute-git-dir"])?;
    let dir = backend::host_path(toplevel, dir.trim());
    InProgress::detect(|name| dir.join(name).exists())
}

const GRAPH_MODES_KEY: &str = "gitGraphModes";

pub(in crate::features) fn graph_mode_from(settings: &Path, repository: &Path) -> GraphMode {
    let modes = themes::read_key(settings, GRAPH_MODES_KEY);
    match modes
        .as_ref()
        .and_then(|modes| modes.get(repository.to_string_lossy().as_ref()))
        .and_then(serde_json::Value::as_str)
    {
        Some("first-parent") => GraphMode::FirstParent,
        Some("full") => GraphMode::Full,
        _ => GraphMode::default(),
    }
}

/// The History view calls this on the UI thread, serializing updates to this map.
pub(in crate::features) fn save_graph_mode_to(
    settings: &Path,
    repository: &Path,
    mode: GraphMode,
) -> std::io::Result<()> {
    let mut modes = match themes::read_key(settings, GRAPH_MODES_KEY) {
        Some(serde_json::Value::Object(modes)) => modes,
        _ => serde_json::Map::new(),
    };
    let value = match mode {
        GraphMode::Smart => "smart",
        GraphMode::FirstParent => "first-parent",
        GraphMode::Full => "full",
    };
    modes.insert(repository.to_string_lossy().into_owned(), value.into());
    themes::write_key(settings, GRAPH_MODES_KEY, modes.into())
}

#[cfg(test)]
pub(in crate::features) mod tests {
    use std::path::PathBuf;

    use gentle_core::git::log::{append_page, layout};

    use super::{earlier as read_earlier, history_mode as read_history_mode, *};

    fn history_mode(dir: &Path, scope: &Scope, limit: usize, mode: GraphMode) -> Option<History> {
        read_history_mode(dir, scope, limit, mode, None)
    }

    fn earlier(
        dir: &Path,
        scope: &Scope,
        tip: &str,
        skip: usize,
        n: usize,
        mode: GraphMode,
    ) -> Option<Vec<Commit>> {
        read_earlier(dir, scope, tip, skip, n, mode, None)
    }

    /// A temporary folder, removed when dropped (also when an assertion fails).
    pub(in crate::features) struct TempRepo(pub PathBuf);

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl TempRepo {
        pub(in crate::features) fn commit_empty(&self, subject: &str) {
            super::super::run(&self.0, &["commit", "-qm", subject, "--allow-empty"]).unwrap();
        }

        fn new(test: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "gs-git-{test}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    /// A fresh repository under the temp folder, named after `test`, whose
    /// history merges and branches: `main` forks `feature` (merged) and
    /// `side` (merged, then tagged `v1`); `wip` forks after `feature`'s merge
    /// with two commits of its own. `None` without git.
    pub(in crate::features) fn branched_repo(test: &str) -> Option<TempRepo> {
        let repo = TempRepo::new(test);
        let dir = &repo.0;
        super::super::git_command(dir, &[])
            .arg("--version")
            .output()
            .ok()?;
        let sh = |args: &[&str]| super::super::run(dir, args).unwrap();
        let commit = |file: &str, subject: &str| {
            std::fs::write(dir.join(file), format!("{subject}\n")).unwrap();
            sh(&["add", file]);
            sh(&["commit", "-q", "-m", subject]);
        };
        sh(&["init", "-q", "-b", "main"]);
        sh(&["config", "user.email", "t@example.com"]);
        sh(&["config", "user.name", "T"]);
        sh(&["config", "commit.gpgsign", "false"]);
        commit("a.txt", "m1");
        commit("a.txt", "m2");
        sh(&["checkout", "-q", "-b", "feature"]);
        commit("f.txt", "f1");
        commit("f.txt", "f2");
        sh(&["checkout", "-q", "main"]);
        commit("a.txt", "m3");
        sh(&["checkout", "-q", "-b", "side"]);
        commit("s.txt", "s1");
        sh(&["checkout", "-q", "main"]);
        commit("a.txt", "m4");
        sh(&[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "Merge branch 'feature'",
            "feature",
        ]);
        sh(&["checkout", "-q", "-b", "wip"]);
        commit("w.txt", "w1");
        commit("w.txt", "w2");
        sh(&["checkout", "-q", "main"]);
        commit("a.txt", "m5");
        sh(&[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "Merge branch 'side'",
            "side",
        ]);
        sh(&["tag", "v1"]);
        commit("a.txt", "m6");
        Some(repo)
    }

    /// "Load earlier" adds the page read after the loaded commits from the
    /// commit they start at: for HEAD and for a branch it equals reading
    /// everything again, commit for commit (refs and stats included) and
    /// lane for lane, wherever the page starts.
    #[test]
    fn an_earlier_page_continues_the_loaded_history() {
        let Some(repo) = branched_repo("earlier") else {
            return;
        };
        let dir = &repo.0;
        for scope in [Scope::Head, Scope::Branch("wip".into())] {
            let all = history(dir, &scope, 100).unwrap().commits;
            assert!(all.iter().any(Commit::is_merge), "{scope:?}");
            for loaded in 1..all.len() {
                let read = history(dir, &scope, loaded).unwrap().commits;
                let page = earlier(dir, &scope, &read[0].hash, loaded, 3, GraphMode::Full).unwrap();
                let shown = append_page(&read, loaded, page).unwrap();

                let full = history(dir, &scope, loaded + 3).unwrap().commits;
                assert_eq!(shown, full, "{scope:?} after {loaded}");
                assert_eq!(layout(&shown), layout(&full), "{scope:?} after {loaded}");
            }
        }
    }

    /// A page is read only while the scope still starts at the commit the
    /// loaded list starts at: never for every ref, a deleted branch, an
    /// amended tip or a new commit on it. "Load earlier" then reads
    /// everything again, and that full read starts at the new tip.
    #[test]
    fn no_earlier_page_once_the_tip_moved_or_for_every_ref() {
        let Some(repo) = branched_repo("earlier-moved") else {
            return;
        };
        let dir = &repo.0;
        let sh = |args: &[&str]| super::super::run(dir, args).unwrap();
        let read = history(dir, &Scope::Head, 4).unwrap();
        let tip = read.commits[0].hash.clone();
        assert!(earlier(dir, &Scope::Head, &tip, 4, 3, GraphMode::Full).is_some());
        assert_eq!(earlier(dir, &Scope::All, &tip, 4, 3, GraphMode::Full), None);

        let wip = Scope::Branch("wip".into());
        let wip_tip = history(dir, &wip, 4).unwrap().commits[0].hash.clone();
        sh(&["branch", "-q", "-D", "wip"]);
        assert_eq!(earlier(dir, &wip, &wip_tip, 4, 3, GraphMode::Full), None);

        sh(&["commit", "-q", "--amend", "-m", "m6 amended"]);
        assert_eq!(
            earlier(dir, &Scope::Head, &tip, 4, 3, GraphMode::Full),
            None
        );
        let reread = history(dir, &Scope::Head, 7).unwrap();
        assert_eq!(reread.commits[0].subject, "m6 amended");
        assert_eq!(reread.total, read.total);

        let amended = reread.commits[0].hash.clone();
        std::fs::write(dir.join("a.txt"), "m7\n").unwrap();
        sh(&["commit", "-q", "-am", "m7"]);
        assert_eq!(
            earlier(dir, &Scope::Head, &amended, 4, 3, GraphMode::Full),
            None
        );
        let reread = history(dir, &Scope::Head, 7).unwrap();
        assert_eq!(reread.commits[0].subject, "m7");
        assert_eq!(reread.total, read.total + 1);
    }

    #[test]
    fn first_parent_history_counts_and_pages_the_same_walk() {
        let repo = branched_repo("first-parent").expect("git is required");
        let dir = &repo.0;
        let scope = Scope::Head;
        let full = history_mode(dir, &scope, 100, GraphMode::Full).unwrap();
        assert_eq!(full, history(dir, &scope, 100).unwrap());
        assert_eq!(full.total, 11);
        assert_eq!(full.commits.len(), full.total);
        assert!(full.commits.iter().any(|commit| commit.subject == "f1"));

        let mode = GraphMode::FirstParent;
        let main = history_mode(dir, &scope, 100, mode).unwrap();
        assert_eq!(main.total, 8);
        assert_eq!(
            main.commits
                .iter()
                .map(|c| c.subject.as_str())
                .collect::<Vec<_>>(),
            [
                "m6",
                "Merge branch 'side'",
                "m5",
                "Merge branch 'feature'",
                "m4",
                "m3",
                "m2",
                "m1"
            ]
        );
        assert_eq!(main.commits[1].parents, full.commits[1].parents);
        assert!(main.commits[1].is_merge());

        let first = history_mode(dir, &scope, 2, mode).unwrap();
        assert_eq!(first.commits, main.commits[..2]);
        assert_eq!(first.total, main.total);
        let tip = &first.commits[0].hash;
        let page = earlier(dir, &scope, tip, 2, first.total - 2, mode).unwrap();
        assert_eq!(append_page(&first.commits, 2, page).unwrap(), main.commits);
        assert_eq!(earlier(dir, &scope, tip, main.total, 3, mode), Some(vec![]));
    }

    #[test]
    fn graph_mode_defaults_to_smart_for_absent_and_unknown_choices() {
        let scratch = TempRepo::new("mode-default");
        let settings = scratch.0.join("settings.json");
        let repo = scratch.0.join("repo");
        assert_eq!(GraphMode::default(), GraphMode::Smart);
        assert_eq!(graph_mode_from(&settings, &repo), GraphMode::Smart);
        let key = repo.to_string_lossy();
        crate::shared::themes::write_key(
            &settings,
            GRAPH_MODES_KEY,
            serde_json::json!({ (key): "future-mode" }),
        )
        .unwrap();
        assert_eq!(graph_mode_from(&settings, &repo), GraphMode::Smart);
        assert_eq!(
            graph_mode_from(&settings, &scratch.0.join("other")),
            GraphMode::Smart
        );
    }

    #[test]
    fn graph_modes_persist_per_repository_without_overwriting_other_settings() {
        let scratch = TempRepo::new("mode-settings");
        let settings = scratch.0.join("settings.json");
        let first = scratch.0.join("first");
        let second = scratch.0.join("second");
        crate::shared::themes::write_key(&settings, "theme", "dark".into()).unwrap();

        save_graph_mode_to(&settings, &first, GraphMode::Full).unwrap();
        save_graph_mode_to(&settings, &second, GraphMode::FirstParent).unwrap();
        assert_eq!(graph_mode_from(&settings, &first), GraphMode::Full);
        assert_eq!(graph_mode_from(&settings, &second), GraphMode::FirstParent);
        save_graph_mode_to(&settings, &first, GraphMode::Smart).unwrap();
        assert_eq!(graph_mode_from(&settings, &first), GraphMode::Smart);
        assert_eq!(graph_mode_from(&settings, &second), GraphMode::FirstParent);
        assert_eq!(
            crate::shared::themes::read_key(&settings, "theme"),
            Some("dark".into())
        );
    }

    /// Reloading the Git pane reads whether HEAD is dirty: that read must
    /// not rewrite `.git/index` (and take `index.lock`) under the user's git.
    #[test]
    fn history_leaves_a_stat_dirty_index_unwritten() {
        let Some(dir) = super::super::tests::stat_dirty_repo("history") else {
            return;
        };
        let index = std::fs::read(dir.join(".git/index")).unwrap();

        let history = history(&dir, &Scope::Head, 10).unwrap();

        let unchanged = std::fs::read(dir.join(".git/index")).unwrap() == index;
        let _ = std::fs::remove_dir_all(&dir);
        assert!(history.dirty);
        assert_eq!(history.current.as_deref(), Some("main"));
        assert_eq!((history.commits.len(), history.total), (1, 1));
        assert!(unchanged, "history rewrote .git/index");
    }
}
