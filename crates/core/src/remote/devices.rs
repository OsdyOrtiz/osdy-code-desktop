//! The phones paired with this computer, as `remote-devices.json` in the
//! app's data folder keeps them: each one's name and the SHA-256 of its
//! token, never the token itself.

use serde::Deserialize;

use super::protocol::Platform;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    /// The token's SHA-256, lowercase hex.
    pub token_sha256: String,
    pub paired_at_ms: u64,
    #[serde(default)]
    pub last_seen_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Devices {
    #[serde(default)]
    pub devices: Vec<Device>,
}

impl Devices {
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// The device a token belongs to, by the token's SHA-256.
    pub fn find(&self, token_sha256: &str) -> Option<&Device> {
        self.devices
            .iter()
            .find(|device| device.token_sha256 == token_sha256)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STORE: &str = r#"{"devices": [
        {"id": "d1", "name": "Pixel 8", "platform": "android", "tokenSha256": "aa11", "pairedAtMs": 1, "lastSeenMs": 5},
        {"id": "d2", "name": "iPhone", "platform": "ios", "tokenSha256": "bb22", "pairedAtMs": 2}
    ]}"#;

    #[test]
    fn a_token_finds_its_device_by_its_hash() {
        let devices = Devices::parse(STORE).unwrap();
        let found = devices.find("bb22").unwrap();
        assert_eq!(
            (found.id.as_str(), found.name.as_str(), found.platform),
            ("d2", "iPhone", Platform::Ios)
        );
        assert_eq!(found.last_seen_ms, None);
        assert_eq!(devices.find("aa11").unwrap().last_seen_ms, Some(5));
        assert!(devices.find("cc33").is_none());
        assert!(devices.find("").is_none());
    }

    #[test]
    fn an_empty_store_has_no_devices() {
        assert_eq!(Devices::parse("{}").unwrap(), Devices::default());
    }

    #[test]
    fn a_damaged_store_is_an_error() {
        assert!(Devices::parse("{\"devices\": [{\"id\": 1}]}").is_err());
        assert!(Devices::parse("").is_err());
    }
}
