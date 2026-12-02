//! notifications.json IO: the cached policy, re-read only when the file
//! changes, and the atomic write behind [`apply`].
//!
//! Playing a sound always reads the file: Gentle Shell's Desktop
//! `notifications` store never carries a sound file's path (it sends the
//! `"file"` marker), so only the file can say what to play. Configuration
//! uses that store for switches when the active tab's Shell serves it. Sound
//! edits always go through [`apply`] so a path never has to leave the file.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gentle_core::notifications::{Change, Policy};
use pi_rpc::file_cache::Stamp;
use serde_json::Value;

/// `<gentle-ai config home>/notifications.json`.
pub fn policy_file() -> PathBuf {
    pi_rpc::resolve_homes().config.join("notifications.json")
}

static POLICY: Mutex<Option<(PathBuf, Option<Stamp>, Policy)>> = Mutex::new(None);

/// The current policy, re-read only when the file changes.
pub fn policy() -> Policy {
    let file = policy_file();
    let stamp = Stamp::of(&file);
    let mut cached = POLICY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((path, at, policy)) = cached.as_ref()
        && *path == file
        && *at == stamp
        && stamp.is_some()
    {
        return policy.clone();
    }
    let policy = Policy::from_read(file.clone(), std::fs::read_to_string(&file));
    *cached = Some((file, stamp, policy.clone()));
    policy
}

/// Apply `change` and write the file the way `writeNotificationSettings`
/// does: one JSON line, private temp file, atomic rename.
pub fn apply(change: Change) -> std::io::Result<PathBuf> {
    let file = policy_file();
    write_change(&file, change)?;
    *POLICY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(file)
}

fn write_change(file: &Path, change: Change) -> std::io::Result<()> {
    // Never base a write on the playback cache or the last RPC snapshot.
    let read = match std::fs::read_to_string(file) {
        Err(error) if change.is_sound_edit() && error.kind() != std::io::ErrorKind::NotFound => {
            return Err(error);
        }
        read => read,
    };
    let current = Policy::from_read(file.to_path_buf(), read);
    write_file(file, &current.changed(change))
}

fn write_file(path: &Path, value: &Value) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let temp = dir.join(format!(
        "notifications.json.{}-{nanos}.tmp",
        std::process::id()
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = (|| {
        use std::io::Write as _;
        let mut file = options.open(&temp)?;
        file.write_all(format!("{value}\n").as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::notifications::{Alert, FileSound, default_file, parse};

    #[test]
    fn sound_edits_write_the_latest_file_and_preserve_other_settings() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("alerts-sound-test-{}-{nanos}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let path = dir.join("notifications.json");
        let audio = dir.join("my alert.wav");
        let alert = Alert::TurnEnded;
        let mut expected = default_file();
        expected["enabled"] = true.into();
        expected["audio"]["events"]["agent.attention"] = "builtin:error".into();
        write_file(&path, &expected).unwrap();

        let selected = Change::FileSound(alert, FileSound::new(&audio).unwrap());
        write_change(&path, selected).unwrap();
        expected["audio"]["events"][alert.event()] = format!("file:{}", audio.display()).into();
        let read = || parse(&std::fs::read_to_string(&path).unwrap(), cfg!(windows)).unwrap();
        assert_eq!(read(), expected);

        // An independent writer's intervening changes must not be reverted.
        expected["audio"]["coalesceWindowMs"] = 72.into();
        write_file(&path, &expected).unwrap();
        write_change(&path, Change::RestoreSound(alert)).unwrap();
        expected["audio"]["events"][alert.event()] = "builtin:success".into();
        assert_eq!(read(), expected);
    }

    #[test]
    fn written_files_parse_back() {
        let dir = std::env::temp_dir().join(format!("alerts-test-{}", std::process::id()));
        let path = dir.join("notifications.json");
        let mut value = default_file();
        value["enabled"] = true.into();
        write_file(&path, &value).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.ends_with('\n') && !raw.trim_end().contains('\n'));
        assert!(raw.starts_with(r#"{"schema":"gentle-shell.notifications/v1","enabled":true"#));
        assert_eq!(parse(&raw, false), Some(value));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
