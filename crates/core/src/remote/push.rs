//! What an Expo push may contain and when a paired phone gets one.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::devices::Devices;
use crate::i18n::{Language, tr};

#[derive(Clone, Copy)]
pub enum Kind {
    NeedsYou,
    Finished,
}

pub fn recipients<'a>(
    devices: &'a Devices,
    connected: &'a HashSet<String>,
) -> impl Iterator<Item = (&'a str, &'a str)> {
    devices.devices.iter().filter_map(|device| {
        if connected.contains(&device.id) {
            return None;
        }
        Some((device.id.as_str(), device.expo_token.as_deref()?))
    })
}

pub fn body(token: &str, workspace: &str, kind: Kind, language: Option<Language>) -> Value {
    let (kind, label) = match kind {
        Kind::NeedsYou => ("needs_you", "needs you"),
        Kind::Finished => ("finished", "finished"),
    };
    json!({"to": token, "title": workspace, "body": tr(language.unwrap_or_default(), label), "data": {"kind": kind}})
}

#[derive(Debug, PartialEq, Eq)]
pub enum Ticket {
    Accepted,
    DeviceNotRegistered,
    Failed,
}

pub fn ticket(reply: &Value) -> Ticket {
    let data = &reply["data"];
    match data["status"].as_str() {
        Some("ok") => Ticket::Accepted,
        Some("error") if data["details"]["error"] == "DeviceNotRegistered" => {
            Ticket::DeviceNotRegistered
        }
        _ => Ticket::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_disconnected_paired_devices_with_tokens_are_recipients() {
        let devices = Devices::parse(r#"{"devices":[
            {"id":"d1","name":"One","platform":"android","tokenSha256":"1","pairedAtMs":1,"expoToken":"token-one"},
            {"id":"d2","name":"Two","platform":"ios","tokenSha256":"2","pairedAtMs":2,"expoToken":"token-two"},
            {"id":"d3","name":"Three","platform":"ios","tokenSha256":"3","pairedAtMs":3},
            {"id":"d4","name":"Four","platform":"android","tokenSha256":"4","pairedAtMs":4,"expoToken":"token-four"}
        ]}"#).unwrap();
        assert_eq!(
            recipients(&devices, &HashSet::from(["d2".into()])).collect::<Vec<_>>(),
            [("d1", "token-one"), ("d4", "token-four")]
        );
    }

    #[test]
    fn both_notifications_contain_only_the_workspace_and_kind() {
        for (language, needs_you, finished) in [
            (None, "needs you", "finished"),
            (Some(Language::English), "needs you", "finished"),
            (Some(Language::Spanish), "te necesita", "terminó"),
        ] {
            assert_eq!(
                body("token-one", "Working copy", Kind::NeedsYou, language),
                json!({"to":"token-one","title":"Working copy","body":needs_you,"data":{"kind":"needs_you"}})
            );
            assert_eq!(
                body("token-one", "Working copy", Kind::Finished, language),
                json!({"to":"token-one","title":"Working copy","body":finished,"data":{"kind":"finished"}})
            );
        }
    }

    #[test]
    fn only_a_device_not_registered_error_marks_the_token_for_removal() {
        assert_eq!(
            ticket(&json!({"data":{"status":"error","details":{"error":"DeviceNotRegistered"}}})),
            Ticket::DeviceNotRegistered
        );
        assert_eq!(
            ticket(&json!({"data":{"status":"ok","id":"ticket"}})),
            Ticket::Accepted
        );
        for reply in [
            json!({"data":{"status":"error","details":{"error":"MessageTooBig"}}}),
            json!({"data":{"status":"error","message":"DeviceNotRegistered"}}),
            json!({"data":{"status":"ok","details":{"error":"DeviceNotRegistered"}}}),
            json!({}),
        ] {
            assert_eq!(
                ticket(&reply),
                if reply["data"]["status"] == "ok" {
                    Ticket::Accepted
                } else {
                    Ticket::Failed
                }
            );
        }
    }
}
