//! `list_dir` and `read_file`: the phone's view of an agent's file tree.
//! Blocking I/O: call off the UI thread.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};

use gentle_core::remote::folders::{self, Entry, Folder, Kind};
use gentle_core::remote::protocol::ErrorCode;

use crate::features::files::{FileView, list_dir};
use crate::features::git;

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
    if names.iter().any(|name| git_component(name)) {
        return not_found();
    }
    let hidden_dirs = hidden_dirs(&root);
    let mut dir = root.clone();
    if !visible(&root, &dir, &hidden_dirs) {
        return not_found();
    }
    for name in names {
        if !listed(&dir, true, |display, _| display == name) {
            return not_found();
        }
        dir.push(name);
        if canonical_inside(&root, &dir, &hidden_dirs).is_none() {
            return not_found();
        }
    }
    let Some(dir) = canonical_inside(&root, &dir, &hidden_dirs) else {
        return not_found();
    };
    InventoryReply::Folder(Folder::bounded(
        list_dir(&dir, false)
            .into_iter()
            .filter(|entry| {
                !git_component(&entry.name) && visible(&root, &entry.path, &hidden_dirs)
            })
            .map(|entry| Entry {
                name: entry.name,
                kind: if entry.is_dir { Kind::Dir } else { Kind::File },
            }),
    ))
}

fn listed(dir: &Path, is_dir: bool, matches: impl Fn(&str, &Path) -> bool) -> bool {
    list_dir(dir, false)
        .iter()
        .any(|entry| entry.is_dir == is_dir && matches(&entry.name, &entry.path))
}

fn git_component(name: &str) -> bool {
    name.eq_ignore_ascii_case(".git")
}

/// What is never listed or read: the repository's Git folders and the app's.
fn hidden_dirs(cwd: &Path) -> Vec<PathBuf> {
    [git::absolute_git_dir(cwd), git::common_dir(cwd)]
        .into_iter()
        .flatten()
        .filter_map(|dir| dir.canonicalize().ok())
        .chain(own_dirs())
        .collect()
}

/// The app's own data folder, resolved: phones get nothing of it by a path. It
/// holds the database assistant's conversations, with the rows it was shown.
pub(super) fn own_dirs() -> impl Iterator<Item = PathBuf> {
    let dirs = crate::shared::data_dir::app().into_iter();
    #[cfg(test)]
    let dirs = dirs.chain(OWN.lock().unwrap().clone());
    dirs.filter_map(|dir| resolved(&dir))
}

/// `path` without links, as far as it exists.
fn resolved(path: &Path) -> Option<PathBuf> {
    let path = std::path::absolute(path).ok()?;
    path.ancestors().find_map(|there| {
        let gone = path.strip_prefix(there).ok()?;
        Some(there.canonicalize().ok()?.join(gone))
    })
}

/// Folders that tests take for the app's.
#[cfg(test)]
static OWN: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub(super) fn own(dir: &Path) {
    OWN.lock().unwrap().push(dir.to_owned());
}

/// Whether `path` is in the app's own data folder: without links, or as it is
/// written, since what was there before may have the name of a link now. What is
/// gone, the folder too, is where it was.
pub(super) fn is_own(path: &Path) -> bool {
    let own: Vec<_> = own_dirs().collect();
    let hidden = |path: PathBuf| own.iter().any(|dir| path.starts_with(dir));
    let Ok(path) = std::path::absolute(path) else {
        return false;
    };
    let mut written = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => _ = written.pop(),
            part => written.push(part),
        }
    }
    // Any of its folders can be the link.
    resolved(&path).is_some_and(hidden)
        || written.ancestors().any(|there| {
            let rest = written.strip_prefix(there).unwrap_or(Path::new(""));
            there
                .canonicalize()
                .is_ok_and(|there| hidden(there.join(rest)))
        })
}

fn visible(root: &Path, path: &Path, hidden_dirs: &[PathBuf]) -> bool {
    path.strip_prefix(root).is_ok_and(|relative| {
        !relative
            .components()
            .any(|part| part.as_os_str().to_str().is_some_and(git_component))
    }) && !hidden_dirs.iter().any(|hidden| path.starts_with(hidden))
}

fn canonical_inside(root: &Path, path: &Path, hidden_dirs: &[PathBuf]) -> Option<PathBuf> {
    let path = path.canonicalize().ok()?;
    visible(root, &path, hidden_dirs).then_some(path)
}

pub(super) fn open_without_following_leaf(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // A replaced leaf must not be followed or block on a named pipe.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options.open(path)
}

pub(super) fn read(root: &Path, path: &str) -> InventoryReply {
    let not_found = || InventoryReply::Error(ErrorCode::NotFound, format!("No file \"{path}\""));
    let unreadable =
        || InventoryReply::Error(ErrorCode::NotReady, "Could not read the file".into());
    let Some(names) = folders::components(path) else {
        return InventoryReply::Error(ErrorCode::BadRequest, "Invalid file path".into());
    };
    let Ok(cwd) = std::path::absolute(root) else {
        return not_found();
    };
    let Ok(root) = cwd.canonicalize() else {
        return not_found();
    };
    if names.iter().any(|name| git_component(name)) {
        return not_found();
    }
    let hidden_dirs = hidden_dirs(&root);
    let target_now = || file_target(&cwd, &root, &names, &hidden_dirs);
    let Some(target) = target_now() else {
        return not_found();
    };
    let Ok(file) = open_without_following_leaf(&target) else {
        return if target_now().as_ref() == Some(&target) {
            unreadable()
        } else {
            not_found()
        };
    };
    let Ok(meta) = file.metadata() else {
        return unreadable();
    };
    if !meta.is_file() {
        return not_found();
    }
    let Ok(opened) = opened_path(&file) else {
        return unreadable();
    };
    if opened != target || target_now().as_ref() != Some(&target) {
        return not_found();
    }
    match FileView::read_prefix(file, meta.len()) {
        Ok(preview) => InventoryReply::FilePreview(preview),
        Err(_) => unreadable(),
    }
}

fn file_target(
    cwd: &Path,
    root: &Path,
    names: &[&str],
    hidden_dirs: &[PathBuf],
) -> Option<PathBuf> {
    if !visible(root, root, hidden_dirs) {
        return None;
    }
    let mut lexical = root.to_path_buf();
    let mut resolved = lexical.clone();
    let mut links = 40;
    for (index, &name) in names.iter().enumerate() {
        let is_dir = index + 1 < names.len();
        // An alias and its resolved target must both be visible in the tree.
        // Use the on-disk name, not a lossy display name from the listing.
        if lexical != resolved
            && !listed(&lexical, is_dir, |_, entry| {
                entry.file_name() == Some(name.as_ref())
            })
        {
            return None;
        }
        lexical.push(name);
        resolved = resolve_target(cwd, root, resolved, Path::new(name), is_dir, &mut links)?;
        if !visible(root, &resolved, hidden_dirs) {
            return None;
        }
    }
    // The filesystem must agree with the walk's resolved target, including
    // path semantics such as a link target ending in a directory separator.
    let actual = canonical_inside(root, &lexical, hidden_dirs)?;
    (actual == resolved && fs::metadata(&lexical).ok()?.is_file()).then_some(actual)
}

fn resolve_target(
    cwd: &Path,
    root: &Path,
    mut dir: PathBuf,
    relative: &Path,
    is_dir: bool,
    links: &mut usize,
) -> Option<PathBuf> {
    let mut components = relative.components().peekable();
    while let Some(part) = components.next() {
        let want_dir = is_dir || components.peek().is_some();
        let name = match part {
            Component::Normal(name) => name.to_str()?,
            Component::CurDir => continue,
            Component::ParentDir if dir != root => {
                dir.pop();
                continue;
            }
            _ => return None,
        };
        let entry = dir.join(name);
        if git_component(name) || !listed(&dir, want_dir, |_, child| child == entry) {
            return None;
        }
        let kind = fs::symlink_metadata(&entry).ok()?.file_type();
        if kind.is_symlink() {
            *links = links.checked_sub(1)?;
            let target = fs::read_link(entry).ok()?;
            dir = if target.is_absolute() {
                let relative = target
                    .strip_prefix(root)
                    .or_else(|_| target.strip_prefix(cwd))
                    .ok()?;
                resolve_target(cwd, root, root.to_path_buf(), relative, want_dir, links)?
            } else {
                resolve_target(cwd, root, dir, &target, want_dir, links)?
            };
        } else if (want_dir && kind.is_dir()) || (!want_dir && kind.is_file()) {
            dir = entry;
        } else {
            return None;
        }
    }
    Some(dir)
}

// Verify the object we will read, not just the name passed to open.
#[cfg(target_os = "linux")]
pub(super) fn opened_path(file: &File) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd as _;
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(target_os = "macos")]
pub(super) fn opened_path(file: &File) -> io::Result<PathBuf> {
    use std::ffi::{CStr, OsStr};
    use std::os::{fd::AsRawFd as _, unix::ffi::OsStrExt as _};

    let mut path = [0; libc::MAXPATHLEN as usize];
    // SAFETY: the descriptor is live and F_GETPATH takes a MAXPATHLEN buffer.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, path.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let path = CStr::from_bytes_until_nul(&path).map_err(io::Error::other)?;
    Ok(PathBuf::from(OsStr::from_bytes(path.to_bytes())))
}

#[cfg(windows)]
pub(super) fn opened_path(file: &File) -> io::Result<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::{
        ffi::OsStringExt as _,
        io::{AsRawHandle as _, RawHandle},
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFinalPathNameByHandleW(file: RawHandle, path: *mut u16, len: u32, flags: u32) -> u32;
    }
    let mut path = vec![0; 32768];
    // SAFETY: the handle is live and the UTF-16 output buffer holds `len` units.
    // Flags 0 ask for the normalized DOS-volume path, as in canonicalize().
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            path.as_mut_ptr(),
            path.len() as u32,
            0,
        )
    } as usize;
    if len == 0 || len >= path.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(OsString::from_wide(&path[..len])))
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

    /// The data folder inside a project, as with `GENTLE_SHELL_GPUI_DATA_DIR` or
    /// an agent in the person's own folder.
    #[test]
    fn nothing_of_the_apps_own_folder_reaches_a_phone() {
        let root = FixtureFolder::new("list-dir-own");
        fs::create_dir_all(root.join("app/database-agent/sessions")).unwrap();
        fs::create_dir_all(root.join("app-notes")).unwrap();
        for file in [
            "app/settings.json",
            "app/database-agent/sessions/a.jsonl",
            "app-notes/a.md",
        ] {
            fs::write(root.join(file), "x").unwrap();
        }
        #[cfg(unix)]
        for (target, link) in [
            ("app/database-agent", "chats"),
            ("app/settings.json", "set.json"),
        ] {
            std::os::unix::fs::symlink(root.join(target), root.join(link)).unwrap();
        }
        let read_it = |root: &Path, path: &str| match read(root, path) {
            InventoryReply::FilePreview(_) => "read".to_owned(),
            InventoryReply::Error(code, _) => serde_json::to_value(code).unwrap().to_string(),
            _ => panic!("unexpected reply"),
        };
        assert_eq!(read_it(&root, "app/settings.json"), "read");

        super::own(&root.join("app"));
        super::own(&root.join("later"));
        let not_found = json!({"error":"not_found"});
        for folder in [
            "app",
            "app/database-agent/sessions",
            "chats",
            "chats/sessions",
        ] {
            assert_eq!(listed(&root, folder), not_found, "{folder}");
        }
        for file in [
            "app/settings.json",
            "app/database-agent/sessions/a.jsonl",
            "chats/sessions/a.jsonl",
            "set.json",
        ] {
            assert_eq!(read_it(&root, file), "\"not_found\"", "{file}");
        }
        // An agent that works in there.
        let inside = root.join("app/database-agent");
        assert_eq!(listed(&inside, ""), not_found);
        assert_eq!(read_it(&inside, "sessions/a.jsonl"), "\"not_found\"");

        let names = listed(&root, "").to_string();
        assert!(!names.contains("\"app\""), "{names}");
        assert!(names.contains("app-notes"), "{names}");
        assert_eq!(read_it(&root, "app-notes/a.md"), "read");
        for (path, own) in [
            ("app", true),
            ("app/gone/file", true),
            ("later/a/b", true),
            ("later-not", false),
            ("app-notes", false),
            ("gone", false),
        ] {
            assert_eq!(is_own(&root.join(path)), own, "{path}");
        }
        // As written, and where it leads.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("app-notes"), root.join("app/out")).unwrap();
            for (path, own) in [
                ("app/out", true),
                ("app/out/a.md", true),
                ("app-notes/../app/out/a.md", true),
                ("app/../app-notes/a.md", false),
                ("app-notes/a.md", false),
                ("chats/gone", true),
            ] {
                assert_eq!(is_own(&root.join(path)), own, "{path}");
            }
        }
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
