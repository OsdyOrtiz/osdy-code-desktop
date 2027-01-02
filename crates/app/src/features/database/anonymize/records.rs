//! What is written on this computer (ADR-0013). Before a run makes anything, a
//! file for each one, with the names of its databases and nothing of their
//! contents: it is what says, if the app dies, that there is real data left on
//! a server. And, when the person saves it, what was decided of a database's
//! columns.

use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use anyhow::{Result, ensure};
use gentle_core::sql::anonymize::run::Record;
use gentle_core::sql::anonymize::saved::Saved;
use sha2::{Digest as _, Sha256};

use crate::features::database::library::save_private;

/// Their folder in the app's own.
const FOLDER: &str = "database-anonymize";
/// The one of what was decided.
const COLUMNS: &str = "database-anonymize-columns";
/// Over these bytes it isn't one of ours: it isn't read, nor written.
const LARGEST: u64 = 4 << 20;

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
    remove(&path(data, run)?)
}

fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Of a server, by its own name, and a database. The file says neither.
fn columns_path(data: &Path, (server, database): (&str, &str)) -> PathBuf {
    let digest = Sha256::digest(serde_json::json!([server, database]).to_string());
    let name: String = digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    data.join(COLUMNS).join(format!("{name}.json"))
}

/// `None` when there is none; an error when it can't be read.
pub(super) fn columns(data: &Path, of: (&str, &str)) -> Result<Option<Saved>> {
    let file = match std::fs::File::open(columns_path(data, of)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut json = Vec::new();
    file.take(LARGEST + 1).read_to_end(&mut json)?;
    ensure!(json.len() as u64 <= LARGEST, "too large");
    Ok(Some(serde_json::from_slice(&json)?))
}

pub(super) fn save_columns(data: &Path, of: (&str, &str), saved: &Saved) -> Result<()> {
    let json = serde_json::to_vec(saved)?;
    ensure!(json.len() as u64 <= LARGEST, "too large");
    save_private(&columns_path(data, of), &json)
}

pub(super) fn forget_columns(data: &Path, of: (&str, &str)) -> Result<()> {
    remove(&columns_path(data, of))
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
