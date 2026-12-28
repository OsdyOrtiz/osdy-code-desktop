//! `office-characters.json` in the app's data folder: the names and looks
//! changed in the creator (format in `gentle_core::office::world`).

use std::io;
use std::path::Path;
use std::sync::Mutex;

use gentle_core::office::world::Characters;

/// Every window saves to the same file: one read-merge-write at a time.
static WRITE: Mutex<()> = Mutex::new(());

fn read(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn invalid(error: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

/// The saved characters, or the defaults when none were saved yet.
pub(super) fn load(path: &Path) -> io::Result<Characters> {
    match read(path)? {
        Some(text) => Characters::from_saved(&text).map_err(invalid),
        None => Ok(Characters::default()),
    }
}

/// Save what `edited` changed since `base` over the file as it is now, and
/// return the characters it holds. A file that isn't understood stays as is.
pub(super) fn save(path: &Path, base: &Characters, edited: &Characters) -> io::Result<Characters> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let current = read(path)?;
    let (text, characters) =
        Characters::merge_saved(current.as_deref(), base, edited).map_err(invalid)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    // Renamed over the file, so a crash mid-write leaves the old one whole.
    let temp = dir.join(format!("office-characters.json.{}.tmp", std::process::id()));
    let written = std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written.map(|()| characters)
}
