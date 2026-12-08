//! Expo posts are blocking and only run on the background executor.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gentle_core::remote::push::{self, Kind, Ticket};
use serde_json::Value;

use super::devices;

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

pub(super) fn deliver(
    path: &Path,
    workspace: &str,
    kind: Kind,
    connected: &HashSet<String>,
    send: &Sender,
) {
    let store = match devices::read(path) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("gentle-shell-gpui: could not read devices for Expo push: {error}");
            return;
        }
    };
    for (id, token) in push::recipients(&store, connected) {
        match send(push::body(token, workspace, kind)) {
            Ok(reply) => match push::ticket(&reply) {
                Ticket::Accepted => {}
                Ticket::DeviceNotRegistered => {
                    eprintln!("gentle-shell-gpui: Expo device is no longer registered");
                    if let Err(error) = devices::set_push_token(path, id, None, Some(token)) {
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
