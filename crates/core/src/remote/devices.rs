//! The phones paired with this computer, as `remote-devices.json` in the
//! app's data folder keeps them: each one's name and the SHA-256 of its
//! token, never the token itself.

use serde::{Deserialize, Serialize};

use super::protocol::Platform;
use crate::i18n::Language;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    /// The token's SHA-256, lowercase hex.
    pub token_sha256: String,
    pub paired_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expo_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push_language: Option<Language>,
    /// Keys bound when the phone paired over the relay; `None`: a direct one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<RelayKeys>,
}

/// A phone's public keys from a relay pairing, lowercase hex: its Noise
/// static key, which `hello` over the relay must match, and its admission
/// key, which the desktop registers so the relay admits that phone.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayKeys {
    pub noise: String,
    pub admission: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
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

    /// The store as `remote-devices.json` keeps it.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("plain data always serializes")
    }

    pub fn add(&mut self, device: Device) {
        self.devices.push(device);
    }

    /// The admission key of the phone paired over the relay: the one the
    /// desktop registers. With more than one stored (an edited file), none:
    /// revoking one must not enable another.
    pub fn relay_phone(&self) -> Option<&str> {
        let mut phones = self.devices.iter().filter_map(|d| d.relay.as_ref());
        let phone = phones.next()?;
        phones.next().is_none().then_some(phone.admission.as_str())
    }

    /// Add a phone paired over the relay in place of the previous one, as a
    /// computer keeps one: the ids replaced, for the caller to revoke.
    pub fn add_relay(&mut self, device: Device) -> Vec<String> {
        let replaced = self
            .devices
            .iter()
            .filter(|device| device.relay.is_some())
            .map(|device| device.id.clone())
            .collect();
        self.devices.retain(|device| device.relay.is_none());
        self.devices.push(device);
        replaced
    }

    /// Forget a device; `false` when none has that id.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.devices.len();
        self.devices.retain(|device| device.id != id);
        self.devices.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STORE: &str = r#"{"devices": [
        {"id": "d1", "name": "Pixel 8", "platform": "android", "tokenSha256": "aa11", "pairedAtMs": 1, "lastSeenMs": 5, "extraPhoneField": true},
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
    fn a_written_store_reads_back_the_same() {
        let mut devices = Devices::parse(STORE).unwrap();
        devices.add(Device {
            id: "d3".into(),
            name: "Galaxy".into(),
            platform: Platform::Android,
            token_sha256: "cc33".into(),
            paired_at_ms: 3,
            last_seen_ms: None,
            expo_token: None,
            push_language: None,
            relay: None,
        });
        let json = devices.to_json();
        assert_eq!(Devices::parse(&json).unwrap(), devices);
        assert_eq!(devices.find("cc33").unwrap().id, "d3");
        let stored: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            stored["devices"][2],
            serde_json::json!({"id": "d3", "name": "Galaxy", "platform": "android", "tokenSha256": "cc33", "pairedAtMs": 3})
        );
        assert_eq!(stored["devices"][0]["lastSeenMs"], 5);
    }

    #[test]
    fn push_registrations_round_trip_without_adding_fields_to_old_records() {
        let mut store: serde_json::Value = serde_json::from_str(STORE).unwrap();
        store["devices"][0]["expoToken"] = serde_json::json!("ExponentPushToken[one]");
        store["devices"][0]["pushLanguage"] = serde_json::json!("es");
        let devices = Devices::parse(&store.to_string()).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&devices.to_json()).unwrap();
        assert_eq!(Devices::parse(&saved.to_string()).unwrap(), devices);
        assert_eq!(saved["devices"][0]["expoToken"], "ExponentPushToken[one]");
        assert_eq!(saved["devices"][0]["pushLanguage"], "es");
        assert!(saved["devices"][1].get("expoToken").is_none());
        assert!(saved["devices"][1].get("pushLanguage").is_none());
    }

    fn relay_device(id: &str, admission: &str) -> Device {
        Device {
            id: id.into(),
            name: format!("Phone {id}"),
            platform: Platform::Android,
            token_sha256: format!("hash-{id}"),
            paired_at_ms: 1,
            last_seen_ms: None,
            expo_token: None,
            push_language: None,
            relay: Some(RelayKeys {
                noise: "ee".repeat(32),
                admission: admission.repeat(32),
            }),
        }
    }

    #[test]
    fn relay_keys_round_trip_and_old_records_stay_direct() {
        let mut devices = Devices::parse(STORE).unwrap();
        assert_eq!(devices.relay_phone(), None);
        devices.add(relay_device("r1", "11"));
        let saved: serde_json::Value = serde_json::from_str(&devices.to_json()).unwrap();
        assert_eq!(
            saved["devices"][2]["relay"],
            serde_json::json!({"noise": "ee".repeat(32), "admission": "11".repeat(32)})
        );
        assert!(saved["devices"][0].get("relay").is_none());
        assert_eq!(Devices::parse(&devices.to_json()).unwrap(), devices);
        assert_eq!(devices.relay_phone(), Some("11".repeat(32).as_str()));
    }

    #[test]
    fn a_relay_pairing_replaces_only_the_previous_relay_phone() {
        let mut devices = Devices::parse(STORE).unwrap();
        assert!(devices.add_relay(relay_device("r1", "11")).is_empty());
        assert_eq!(devices.add_relay(relay_device("r2", "22")), ["r1"]);
        let ids: Vec<&str> = devices.devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["d1", "d2", "r2"]);
        assert_eq!(devices.relay_phone(), Some("22".repeat(32).as_str()));
        assert!(devices.remove("r2"));
        assert_eq!(devices.relay_phone(), None);
    }

    #[test]
    fn more_than_one_stored_relay_phone_registers_none() {
        let mut devices = Devices::parse(STORE).unwrap();
        devices.add(relay_device("r1", "11"));
        devices.add(relay_device("r2", "22"));
        assert_eq!(devices.relay_phone(), None);
    }

    #[test]
    fn removing_a_device_keeps_the_others() {
        let mut devices = Devices::parse(STORE).unwrap();
        assert!(devices.remove("d1"));
        assert!(devices.find("aa11").is_none());
        assert_eq!(devices.find("bb22").unwrap().id, "d2");
        assert!(!devices.remove("d1"));
        assert_eq!(devices.devices.len(), 1);
    }

    #[test]
    fn an_empty_store_has_no_devices() {
        assert_eq!(Devices::parse("{}").unwrap(), Devices::default());
    }

    #[test]
    fn a_store_with_unknown_fields_is_an_error() {
        assert!(Devices::parse(r#"{"devicse": []}"#).is_err());
    }

    #[test]
    fn a_damaged_store_is_an_error() {
        assert!(Devices::parse("{\"devices\": [{\"id\": 1}]}").is_err());
        assert!(Devices::parse("").is_err());
    }
}
