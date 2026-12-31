//! The folder where the assistant's extension leaves its calls (`<id>.req.json`)
//! and reads their answers (`<id>.res.json`). One per session, for this user
//! only, and gone with it: an answer may hold what the person shared.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gentle_core::sql::agent::Request;
use serde::Deserialize;
use serde_json::{Value, json};

const CALL: &str = ".req.json";
/// A call at its longest, with its text escaped.
const CALL_BYTES: u64 = 1024 * 1024;
/// The extension waits 10 s: later nobody hears the answer, and a call must not
/// write what the model was told didn't happen.
const FRESH_MS: u64 = 8_000;

pub(super) struct Mailbox(PathBuf);

impl Drop for Mailbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) struct Call {
    id: String,
    pub(super) request: Result<Request, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    tool: String,
    /// Unix milliseconds.
    at: u64,
    params: Value,
}

/// Where they are in the assistant's folder.
pub(super) fn all(home: &Path) -> PathBuf {
    home.join("mail")
}

/// Make `dir` for this user only, one that was there already too.
pub(super) fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

impl Mailbox {
    /// Remove the ones an app that didn't end well left: while it runs no other
    /// one uses the folder.
    pub(super) fn clear(home: &Path) {
        let _ = std::fs::remove_dir_all(all(home));
    }

    pub(super) fn create(home: &Path) -> io::Result<Self> {
        private_dir(&all(home))?;
        let name = format!("{:016x}", getrandom::u64().map_err(io::Error::other)?);
        let dir = all(home).join(name);
        private_dir(&dir)?;
        Ok(Self(dir))
    }

    pub(super) fn dir(&self) -> &Path {
        &self.0
    }
}

/// The calls waiting in `dir`, oldest first, each read and removed. Blocking.
pub(super) fn take(dir: &Path) -> Vec<Call> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    let mut ids: Vec<_> = names
        .filter_map(|name| Some(name.strip_suffix(CALL)?.to_owned()))
        .filter(|id| is_id(id))
        .collect();
    ids.sort();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| now.as_millis() as u64);
    ids.into_iter()
        .filter_map(|id| {
            let file = dir.join(format!("{id}{CALL}"));
            let read = read(&file);
            // Left there it would be answered twice.
            std::fs::remove_file(&file).ok()?;
            let request = match read {
                Ok(call) if now.saturating_sub(call.at) > FRESH_MS => return None,
                Ok(call) => Request::parse(&call.tool, call.params),
                Err(error) => Err(format!("The call couldn't be read: {error}")),
            };
            Some(Call { id, request })
        })
        .collect()
}

/// `<milliseconds>-<8 hexadecimal digits>`, as the extension names them: its
/// answer goes in a file with this name.
fn is_id(id: &str) -> bool {
    id.split_once('-').is_some_and(|(at, tag)| {
        !at.is_empty()
            && at.len() <= 16
            && at.bytes().all(|b| b.is_ascii_digit())
            && tag.len() == 8
            && tag.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

fn read(file: &Path) -> Result<Envelope, String> {
    let found = std::fs::symlink_metadata(file).map_err(|error| error.to_string())?;
    if !found.is_file() || found.len() > CALL_BYTES {
        return Err("it is too long".into());
    }
    let text = std::fs::read(file).map_err(|error| error.to_string())?;
    serde_json::from_slice(&text).map_err(|error| error.to_string())
}

/// Leave `answer` for the call. Nothing happens when the mailbox is gone.
/// Blocking.
pub(super) fn answer(dir: &Path, call: &str, answer: Result<String, String>) {
    let ok = answer.is_ok();
    let text = answer.unwrap_or_else(|error| error);
    let tmp = dir.join(format!("{call}.res.tmp"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let answer = json!({ "ok": ok, "text": text }).to_string();
    let written = (options.open(&tmp)).and_then(|mut file| file.write_all(answer.as_bytes()));
    // Renamed into place: the extension never reads half of it.
    if written.is_ok() {
        let _ = std::fs::rename(&tmp, dir.join(format!("{call}.res.json")));
    }
}

impl Call {
    pub(super) fn parts(self) -> (String, Result<Request, String>) {
        (self.id, self.request)
    }
}
