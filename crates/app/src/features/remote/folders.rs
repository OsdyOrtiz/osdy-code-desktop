//! `list_dir`: one level of an agent's folder for the phone, listed like the
//! desktop's file tree. Blocking I/O: call off the UI thread.

use std::path::Path;

use gentle_core::remote::folders::{self, Entry, Folder, Kind};
use gentle_core::remote::protocol::ErrorCode;

use crate::features::files::list_dir;

use super::server::InventoryReply;

/// List `path` under `root`. Each name must be a folder the desktop's tree
/// lists (not ignored, not `.git`), and the folder must resolve inside
/// `root` after following symlinks.
pub(super) fn list(root: &Path, path: &str) -> InventoryReply {
    let not_found = || InventoryReply::Error(ErrorCode::NotFound, format!("No folder \"{path}\""));
    let Some(names) = folders::components(path) else {
        return InventoryReply::Error(ErrorCode::BadRequest, "Invalid folder path".into());
    };
    let Ok(root) = root.canonicalize() else {
        return not_found();
    };
    let mut dir = root.clone();
    for name in names {
        if !list_dir(&dir, false)
            .iter()
            .any(|entry| entry.is_dir && entry.name == name)
        {
            return not_found();
        }
        dir.push(name);
    }
    let Ok(dir) = dir.canonicalize() else {
        return not_found();
    };
    if !dir.starts_with(&root) {
        return not_found();
    }
    InventoryReply::Folder(Folder::bounded(list_dir(&dir, false).into_iter().map(
        |entry| Entry {
            name: entry.name,
            kind: if entry.is_dir { Kind::Dir } else { Kind::File },
        },
    )))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};

    use super::*;
    use crate::features::remote::FixtureFolder;

    fn listed(root: &Path, path: &str) -> Value {
        match list(root, path) {
            InventoryReply::Folder(folder) => serde_json::to_value(folder).unwrap(),
            InventoryReply::Error(code, _) => json!({"error": code}),
            _ => panic!("unexpected reply"),
        }
    }

    #[test]
    fn lists_one_level_sorted_like_the_tree_and_respecting_ignore_rules() {
        let root = FixtureFolder::new("list-dir");
        fs::write(root.join(".gitignore"), "target/\n*.log\n").unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::create_dir_all(root.join("src/nested")).unwrap();
        fs::create_dir_all(root.join("Assets")).unwrap();
        for file in ["b.rs", "A.md", "debug.log", "src/lib.rs", "src/trace.log"] {
            fs::write(root.join(file), "x").unwrap();
        }
        assert_eq!(
            listed(&root, ""),
            json!({"entries":[
                {"name":"Assets","kind":"dir"},
                {"name":"src","kind":"dir"},
                {"name":".gitignore","kind":"file"},
                {"name":"A.md","kind":"file"},
                {"name":"b.rs","kind":"file"},
            ]})
        );
        assert_eq!(
            listed(&root, "src"),
            json!({"entries":[{"name":"nested","kind":"dir"},{"name":"lib.rs","kind":"file"}]})
        );
        assert_eq!(listed(&root, "src/nested"), json!({"entries":[]}));
        let not_found = json!({"error":"not_found"});
        for path in [
            "target",
            "target/debug",
            ".git",
            "b.rs",
            "missing",
            "src/lib.rs",
        ] {
            assert_eq!(listed(&root, path), not_found, "{path}");
        }
        assert_eq!(listed(&root.join("gone"), ""), not_found);
    }

    #[test]
    fn a_large_folder_is_cut_and_marked() {
        let root = FixtureFolder::new("list-dir-many");
        for i in 0..501 {
            fs::write(root.join(format!("f{i:03}")), "").unwrap();
        }
        let folder = listed(&root, "");
        assert_eq!(folder["truncated"], true);
        let entries = folder["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 500);
        assert_eq!(entries[499]["name"], "f499");
    }

    #[test]
    fn escapes_are_rejected_lexically_or_after_resolving_symlinks() {
        let base = FixtureFolder::new("list-dir-escape");
        let root = base.join("project");
        fs::create_dir_all(root.join("inner")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        fs::write(base.join("outside/secret.txt"), "x").unwrap();
        for path in ["..", "../outside", "/", "inner/../..", "inner/"] {
            assert_eq!(
                listed(&root, path),
                json!({"error":"bad_request"}),
                "{path}"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("outside"), root.join("escape")).unwrap();
            std::os::unix::fs::symlink(root.join("inner"), root.join("alias")).unwrap();
            // Listed like the tree does, but never followed outside the root.
            assert_eq!(
                listed(&root, ""),
                json!({"entries":[
                    {"name":"alias","kind":"dir"},
                    {"name":"escape","kind":"dir"},
                    {"name":"inner","kind":"dir"},
                ]})
            );
            assert_eq!(listed(&root, "escape"), json!({"error":"not_found"}));
            assert_eq!(listed(&root, "alias"), json!({"entries":[]}));
        }
    }
}
