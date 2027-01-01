//! `database-history.json` and `database-favorites.json`: read and changed off
//! the window's thread, and only for this account's eyes. [`save`] also writes
//! the records of anonymized copies.

use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context as _, Result};
use serde::Serialize;

pub(super) type Parse<T> = fn(&str) -> Result<T, serde_json::Error>;

/// Between reading a file and writing it, nobody else changes it.
static CHANGING: Mutex<()> = Mutex::new(());

/// A missing file is an empty list; one that can't be read is an error.
pub(super) fn load<T: Default>(path: &Path, parse: Parse<T>) -> Result<T> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(error) => return Err(error).with_context(|| path.display().to_string()),
    };
    parse(&text).with_context(|| path.display().to_string())
}

/// Apply `change` to the list as it is on disk now, so that two windows don't
/// undo each other, and return what was saved. Never over a file that can't be
/// read: it may still be recovered by hand.
pub(super) fn update<T: Default + Serialize>(
    path: &Path,
    parse: Parse<T>,
    change: impl FnOnce(&mut T),
) -> Result<T> {
    let _alone = CHANGING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut list = load(path, parse)?;
    change(&mut list);
    save(path, &serde_json::to_vec(&list)?).with_context(|| path.display().to_string())?;
    Ok(list)
}

/// Written to a sibling and renamed over.
pub(in crate::features::database) fn save(path: &Path, json: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let nonce = getrandom::u64()?;
    let temp = path.with_extension(format!("json.{nonce:x}.tmp"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = (|| {
        let mut file = options.open(&temp)?;
        file.write_all(json)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    Ok(written?)
}
