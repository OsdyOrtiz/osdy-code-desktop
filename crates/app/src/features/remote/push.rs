//! Expo posts are blocking and only run on the background executor.

use std::path::Path;
use std::sync::{Arc, Weak};
use std::time::Duration;

use gentle_core::remote::devices::Devices;
use gentle_core::remote::push::{self, Kind, Target, Ticket};
use serde_json::Value;

use super::{
    devices,
    server::{Shared, is_revoked},
};

pub(super) type Sender = Arc<dyn Fn(Value) -> Result<Value, &'static str> + Send + Sync>;

pub(super) fn post(body: Value) -> Result<Value, &'static str> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .max_redirects(0)
        .build()
        .into();
    let mut response = agent
        .post("https://exp.host/--/api/v2/push/send")
        .header("Content-Type", "application/json")
        .send(body.to_string().as_bytes())
        .map_err(|_| "could not post the notification to Expo")?;
    if !response.status().is_success() {
        return Err("Expo returned an unsuccessful HTTP status");
    }
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|_| "could not read the Expo response")?;
    serde_json::from_str(&text).map_err(|_| "could not parse the Expo response")
}

fn read_devices(path: &Path) -> Option<Devices> {
    match devices::read(path) {
        Ok(store) => Some(store),
        Err(error) => {
            eprintln!("gentle-shell-gpui: could not read devices for Expo push: {error}");
            None
        }
    }
}

pub(super) fn deliver(
    path: &Path,
    target: &Target,
    kind: Kind,
    shared: &Shared,
    active: &Weak<()>,
    send: &Sender,
) {
    let Some(store) = read_devices(path) else {
        return;
    };
    for (id, token) in push::recipients(&store, &shared.connected_devices()) {
        if active.strong_count() == 0 {
            break;
        }
        // The preceding POST may have blocked while a phone connected,
        // replaced its token, or was revoked. Never send to a stale recipient.
        let Some(current) = read_devices(path) else {
            break;
        };
        let Some(device) = current
            .devices
            .iter()
            .find(|device| device.id == id && device.expo_token.as_deref() == Some(token))
        else {
            continue;
        };
        if is_revoked(Some(id), shared) || shared.is_connected(id) {
            continue;
        }
        if active.strong_count() == 0 {
            break;
        }
        match send(push::body(token, id, target, kind, device.push_language)) {
            Ok(reply) => match push::ticket(&reply) {
                Ticket::Accepted => {}
                Ticket::DeviceNotRegistered => {
                    eprintln!("gentle-shell-gpui: Expo device is no longer registered");
                    if let Err(error) = devices::set_push_token(path, id, None, None, Some(token)) {
                        eprintln!(
                            "gentle-shell-gpui: could not clear the Expo push token: {error}"
                        );
                    }
                }
                Ticket::Failed => {
                    eprintln!("gentle-shell-gpui: Expo rejected the push notification")
                }
            },
            Err(error) => eprintln!("gentle-shell-gpui: {error}"),
        }
    }
}
