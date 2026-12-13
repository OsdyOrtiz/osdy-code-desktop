//! `list_dir`: a phone-supplied folder path, checked to stay inside the
//! agent's folder, and one listed level, bounded.

use std::path::{Component, Path};

use serde::Serialize;

const ENTRY_LIMIT: usize = 500;

/// The names of a `/`-separated relative path; `""` is the folder itself.
/// `None` for an absolute or drive path, or an empty, `.` or `..` name, or
/// a name the platform reads as more than one path component.
pub fn components(path: &str) -> Option<Vec<&str>> {
    if path.is_empty() {
        return Some(Vec::new());
    }
    path.split('/')
        .map(|name| {
            let mut parts = Path::new(name).components();
            match (parts.next(), parts.next()) {
                (Some(Component::Normal(part)), None) if part == name => Some(name),
                _ => None,
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Dir,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
}

/// The read-only prefix (or binary notice) returned by `read_file`.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FilePreview {
    Text {
        text: String,
        size: u64,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
    Binary {
        size: u64,
    },
}

/// `list_dir`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Folder {
    entries: Vec<Entry>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

impl Folder {
    /// Keep the first entries in the order given.
    pub fn bounded(entries: impl IntoIterator<Item = Entry>) -> Self {
        let mut entries = entries.into_iter();
        let kept = entries.by_ref().take(ENTRY_LIMIT).collect();
        Self {
            entries: kept,
            truncated: entries.next().is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::*;

    #[test]
    fn relative_names_are_accepted_and_escapes_rejected() {
        assert_eq!(components(""), Some(vec![]));
        assert_eq!(components("src"), Some(vec!["src"]));
        assert_eq!(
            components("crates/core/.github"),
            Some(vec!["crates", "core", ".github"])
        );
        assert_eq!(components("a b/..c"), Some(vec!["a b", "..c"]));
        for path in [
            "..", "../x", "a/../b", "a/..", ".", "./a", "a/./b", "/", "/etc", "a/", "a//b", "/a",
        ] {
            assert_eq!(components(path), None, "{path:?}");
        }
        #[cfg(windows)]
        for path in ["C:", "C:/x", r"a\b", r"\\server\share", r"..\x"] {
            assert_eq!(components(path), None, "{path:?}");
        }
    }

    #[test]
    fn a_folder_keeps_its_order_and_marks_a_cut_list() {
        let entry = |name: &str, kind| Entry {
            name: name.into(),
            kind,
        };
        assert_eq!(
            to_value(Folder::bounded([
                entry("src", Kind::Dir),
                entry("a.rs", Kind::File)
            ]))
            .unwrap(),
            json!({"entries":[{"name":"src","kind":"dir"},{"name":"a.rs","kind":"file"}]})
        );
        assert_eq!(
            to_value(Folder::bounded([])).unwrap(),
            json!({"entries":[]})
        );
        let many = (0..501).map(|i| entry(&format!("f{i}"), Kind::File));
        let folder = to_value(Folder::bounded(many)).unwrap();
        assert_eq!(folder["truncated"], true);
        assert_eq!(folder["entries"].as_array().unwrap().len(), 500);
        assert_eq!(folder["entries"][499]["name"], "f499");
        let exact = (0..500).map(|i| entry(&format!("f{i}"), Kind::File));
        assert!(
            to_value(Folder::bounded(exact))
                .unwrap()
                .get("truncated")
                .is_none()
        );
    }
}
