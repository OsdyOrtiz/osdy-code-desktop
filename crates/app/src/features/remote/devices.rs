//! `remote-devices.json`, the phones paired with this computer: read at every
//! `hello`. One lock serializes pairing, revocation and push token changes.

use std::path::Path;
use std::sync::Mutex;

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

/// Forget a device; `false` when it wasn't paired.
pub fn remove(path: &Path, id: &str) -> Result<bool, String> {
    change(path, |devices| devices.remove(id))
}

/// Update only an existing device's push token. When clearing after an Expo
/// reply, require the token sent in that request to still be registered.
pub(super) fn set_push_token(
    path: &Path,
    id: &str,
    token: Option<String>,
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

    fn device(id: &str) -> Device {
        Device {
            id: id.into(),
            name: format!("Phone {id}"),
            platform: Platform::Android,
            token_sha256: format!("hash-{id}"),
            paired_at_ms: 1,
            last_seen_ms: None,
            expo_token: None,
        }
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "osdy-remote-devices-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn pairing_and_revoking_are_saved() {
        let dir = folder("save");
        let path = dir.join("data").join("remote-devices.json");
        assert_eq!(read(&path).unwrap(), Devices::default());
        add(&path, device("a")).unwrap();
        add(&path, device("b")).unwrap();
        assert_eq!(remove(&path, "a"), Ok(true));
        assert_eq!(remove(&path, "a"), Ok(false));
        let saved = read(&path).unwrap();
        assert_eq!(saved.devices, vec![device("b")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_misspelled_device_list_is_not_overwritten() {
        let dir = folder("misspelled");
        let path = dir.join("remote-devices.json");
        let original = serde_json::json!({"devicse": [device("old")]}).to_string();
        std::fs::write(&path, &original).unwrap();
        let result = add(&path, device("new"));
        let after = std::fs::read(&path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();

        assert_eq!(
            (result.is_err(), after.as_slice()),
            (true, original.as_bytes())
        );
    }

    #[test]
    fn a_damaged_store_is_left_as_it_is() {
        let dir = folder("damaged");
        let path = dir.join("remote-devices.json");
        std::fs::write(&path, "{not json").unwrap();
        assert!(add(&path, device("a")).is_err());
        assert!(remove(&path, "a").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not json");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
