//! What is written on this computer before a run makes anything: a file for
//! each one, with the names of its databases and nothing of their contents
//! (ADR-0013). It is what says, if the app dies, that there is real data left
//! on a server.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use anyhow::{Result, ensure};
use gentle_core::sql::anonymize::run::Record;

use crate::features::database::library::save_private;

/// Their folder in the app's own.
const FOLDER: &str = "database-anonymize";

/// The runs that a page of this app has in its hands.
static HELD: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn held() -> MutexGuard<'static, BTreeSet<String>> {
    HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// While it lives, its run isn't one that was left behind.
pub(super) struct Held(String);

impl Held {
    /// `None` when another page has it.
    pub(super) fn new(run: &str) -> Option<Self> {
        held().insert(run.into()).then(|| Self(run.into()))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        held().remove(&self.0);
    }
}

fn path(data: &Path, run: &str) -> Result<PathBuf> {
    // It names a file.
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    ensure!(!run.is_empty() && run.chars().all(plain), "not a run");
    Ok(data.join(FOLDER).join(format!("{run}.json")))
}

/// Only for this account's eyes.
pub(super) fn save(data: &Path, record: &Record) -> Result<()> {
    save_private(&path(data, &record.run)?, &serde_json::to_vec(record)?)
}

pub(super) fn forget(data: &Path, run: &str) -> Result<()> {
    match std::fs::remove_file(path(data, run)?) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// The ones left behind: of every server, and of no page. What can't be read
/// stays where it is.
pub(super) fn left(data: &Path) -> Vec<Record> {
    let files = std::fs::read_dir(data.join(FOLDER));
    let files = files.into_iter().flatten().flatten();
    let records = files.filter_map(|file| {
        let path = file.path();
        let json = path.extension().is_some_and(|end| end == "json");
        let text = std::fs::read(&path).ok().filter(|_| json)?;
        serde_json::from_slice::<Record>(&text).ok()
    });
    let held = held().clone();
    records.filter(|one| !held.contains(&one.run)).collect()
}
