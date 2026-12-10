//! A subscribed agent's Git state as the phone sees it: the branch and the
//! working-tree changes of the desktop's cached [`GitSnapshot`], bounded.

use serde::Serialize;

use super::activity::FIELD_LIMIT;
use super::wire::head_slice;
use crate::git::status::GitSnapshot;

const CHANGE_LIMIT: usize = 100;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Git {
    /// `None` on a detached HEAD or outside a repository.
    branch: Option<String>,
    changes: Vec<Change>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Change {
    path: String,
    status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    added: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    removed: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
}

impl Git {
    /// `None`, no repository or not read yet, has no branch and no changes.
    pub fn bounded(snapshot: Option<&GitSnapshot>) -> Self {
        let Some(snapshot) = snapshot else {
            return Self::default();
        };
        let mut truncated = snapshot.files.len() > CHANGE_LIMIT;
        let branch = snapshot.branch.as_deref().map(|branch| {
            let head = head_slice(branch, FIELD_LIMIT);
            truncated |= head.len() < branch.len();
            head.to_owned()
        });
        let changes = snapshot
            .files
            .iter()
            .take(CHANGE_LIMIT)
            .filter(|file| {
                let fits = file.path.len() <= FIELD_LIMIT;
                truncated |= !fits;
                fits
            })
            .map(|file| Change {
                path: file.path.clone(),
                // `parse_status` collapses every other code to M.
                status: match file.status {
                    'A' => Status::Added,
                    'D' => Status::Deleted,
                    'R' => Status::Renamed,
                    '?' => Status::Untracked,
                    _ => Status::Modified,
                },
                added: file.added,
                removed: file.removed,
            })
            .collect();
        Self {
            branch,
            changes,
            truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::*;
    use crate::git::status::FileChange;

    fn change(path: &str, status: char, added: Option<u64>, removed: Option<u64>) -> FileChange {
        FileChange {
            path: path.into(),
            status,
            added,
            removed,
        }
    }

    #[test]
    fn every_desktop_status_has_its_wire_name_and_unknown_counts_are_omitted() {
        let snapshot = GitSnapshot {
            branch: Some("feature/x".into()),
            files: vec![
                change("src/a.rs", 'M', Some(3), Some(1)),
                change("new.rs", 'A', Some(2), Some(0)),
                change("gone.rs", 'D', Some(0), Some(9)),
                change("moved.rs", 'R', Some(1), Some(1)),
                change("notes.md", '?', Some(12), Some(0)),
                change("logo.png", 'M', None, None),
                change("big.txt", '?', None, Some(0)),
            ],
        };
        assert_eq!(
            to_value(Git::bounded(Some(&snapshot))).unwrap(),
            json!({"branch":"feature/x","changes":[
                {"path":"src/a.rs","status":"modified","added":3,"removed":1},
                {"path":"new.rs","status":"added","added":2,"removed":0},
                {"path":"gone.rs","status":"deleted","added":0,"removed":9},
                {"path":"moved.rs","status":"renamed","added":1,"removed":1},
                {"path":"notes.md","status":"untracked","added":12,"removed":0},
                {"path":"logo.png","status":"modified"},
                {"path":"big.txt","status":"untracked","removed":0},
            ]})
        );
    }

    #[test]
    fn a_detached_head_or_no_repository_has_a_null_branch() {
        let detached = GitSnapshot {
            branch: None,
            files: vec![change("a.rs", 'M', Some(1), Some(0))],
        };
        assert_eq!(
            to_value(Git::bounded(Some(&detached))).unwrap(),
            json!({"branch":null,"changes":[{"path":"a.rs","status":"modified","added":1,"removed":0}]})
        );
        assert_eq!(
            to_value(Git::bounded(None)).unwrap(),
            json!({"branch":null,"changes":[]})
        );
    }

    #[test]
    fn the_list_the_branch_and_long_paths_are_bounded_and_marked() {
        let files = (0..101)
            .map(|i| change(&format!("f{i}"), 'M', None, None))
            .collect();
        let git = to_value(Git::bounded(Some(&GitSnapshot {
            branch: Some("main".into()),
            files,
        })))
        .unwrap();
        assert_eq!(git["truncated"], true);
        let changes = git["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 100);
        assert_eq!(changes[99]["path"], "f99");

        let exact = GitSnapshot {
            branch: Some("b".repeat(512)),
            files: vec![change(&"p".repeat(512), 'M', None, None)],
        };
        assert_eq!(
            to_value(Git::bounded(Some(&exact))).unwrap(),
            json!({"branch":"b".repeat(512),"changes":[{"path":"p".repeat(512),"status":"modified"}]})
        );
        let long = GitSnapshot {
            branch: Some("b".repeat(511) + "é"),
            files: vec![
                change(&"p".repeat(513), 'M', None, None),
                change("kept.rs", 'A', None, None),
            ],
        };
        assert_eq!(
            to_value(Git::bounded(Some(&long))).unwrap(),
            json!({"branch":"b".repeat(511),"changes":[{"path":"kept.rs","status":"added"}],"truncated":true})
        );
    }
}
