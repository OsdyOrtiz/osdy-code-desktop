//! `remote-devices.json`, the phones paired with this computer: read at every
//! `hello`. One lock serializes pairing, revocation and push registration changes.

use std::path::Path;
use std::sync::Mutex;

use gentle_core::i18n::Language;
use gentle_core::remote::devices::{Device, Devices};

static WRITING: Mutex<()> = Mutex::new(());

/// The paired devices; a missing file is none. A damaged one is an error,
/// so it is never overwritten.
pub fn read(path: &Path) -> Result<Devices, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Devices::parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Devices::default()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn add(path: &Path, device: Device) -> Result<(), String> {
    change(path, |devices| {
        devices.add(device);
        true
    })
    .map(|_| ())
}

/// Save a phone paired over the relay in place of the previous one: the ids
/// replaced, for the caller to revoke.
pub fn add_relay(path: &Path, device: Device) -> Result<Vec<String>, String> {
    let mut replaced = Vec::new();
    change(path, |devices| {
        replaced = devices.add_relay(device);
        true
    })?;
    Ok(replaced)
}

/// Forget a device; `false` when it wasn't paired.
pub fn remove(path: &Path, id: &str) -> Result<bool, String> {
    change(path, |devices| devices.remove(id))
}

/// Update an existing device's push registration. When clearing after an Expo
/// reply, require the sent token to still be registered and leave the language alone.
pub(super) fn set_push_token(
    path: &Path,
    id: &str,
    token: Option<String>,
    language: Option<Language>,
    if_current: Option<&str>,
) -> Result<bool, String> {
    change(path, |devices| {
        let Some(device) = devices.devices.iter_mut().find(|device| device.id == id) else {
            return false;
        };
        if if_current.is_some_and(|sent| device.expo_token.as_deref() != Some(sent)) {
            return false;
        }
        device.expo_token = token;
        if if_current.is_none() {
            device.push_language = language;
        }
        true
    })
}

fn change(path: &Path, edit: impl FnOnce(&mut Devices) -> bool) -> Result<bool, String> {
    let _writing = WRITING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut devices = read(path)?;
    if !edit(&mut devices) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, devices.to_json())
        .and_then(|()| std::fs::rename(&temp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&temp);
            e.to_string()
        })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use gentle_core::remote::protocol::Platform;

    use super::*;
    use crate::features::remote::FixtureFolder;

    fn device(id: &str) -> Device {
        Device {
            id: id.into(),
            name: format!("Phone {id}"),
            platform: Platform::Android,
            token_sha256: format!("hash-{id}"),
            paired_at_ms: 1,
            last_seen_ms: None,
            expo_token: None,
            push_language: None,
            relay: None,
        }
    }

    #[test]
    fn pairing_and_revoking_are_saved() {
        let dir = FixtureFolder::new("devices-save");
        let path = dir.join("data").join("remote-devices.json");
        assert_eq!(read(&path).unwrap(), Devices::default());
        add(&path, device("a")).unwrap();
        add(&path, device("b")).unwrap();
        assert_eq!(remove(&path, "a"), Ok(true));
        assert_eq!(remove(&path, "a"), Ok(false));
        let saved = read(&path).unwrap();
        assert_eq!(saved.devices, vec![device("b")]);
    }

    #[test]
    fn a_misspelled_device_list_is_not_overwritten() {
        let dir = FixtureFolder::new("devices-misspelled");
        let path = dir.join("remote-devices.json");
        let original = serde_json::json!({"devicse": [device("old")]}).to_string();
        std::fs::write(&path, &original).unwrap();
        let result = add(&path, device("new"));
        let after = std::fs::read(&path).unwrap();

        assert_eq!(
            (result.is_err(), after.as_slice()),
            (true, original.as_bytes())
        );
    }

    #[test]
    fn a_damaged_store_is_left_as_it_is() {
        let dir = FixtureFolder::new("devices-damaged");
        let path = dir.join("remote-devices.json");
        std::fs::write(&path, "{not json").unwrap();
        assert!(add(&path, device("a")).is_err());
        assert!(remove(&path, "a").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not json");
    }
}
