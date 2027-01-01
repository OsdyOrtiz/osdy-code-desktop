//! Engram's local HTTP API: where it listens, blocking requests and the two
//! queries the browser needs. Runs on the background executor.

use std::time::Duration;

use crate::shared::i18n::Message;
use gentle_core::engram::{Observation, encode, parse_observations, recent_page};
use gpui_kit::App;
use serde_json::Value;

/// The server, and how long an answer may take.
#[derive(Clone)]
pub(crate) struct Engram {
    /// Empty: none, which is what every test has unless it plays one.
    base: String,
    wait: Duration,
}

/// Why there is no answer to use.
#[derive(Debug)]
pub(crate) enum Refusal {
    Down,
    Unread(String),
    NoJson(u16),
    /// What it says of the error, when it says something.
    Status(u16, Value),
}

impl From<Refusal> for Message {
    fn from(refusal: Refusal) -> Self {
        let status = |text, status: u16| Message::with(text, [("{status}", status.to_string())]);
        match refusal {
            Refusal::Down => Message::new(DOWN),
            Refusal::Unread(error) => Message::raw(error),
            Refusal::NoJson(code) => status("Engram answered {status} without JSON", code),
            Refusal::Status(code, said) => match said["error"].as_str() {
                Some(error) => Message::raw(error),
                None => status("Engram answered {status}", code),
            },
        }
    }
}

pub(crate) const DOWN: &str =
    "Engram is not running. Gentle Shell starts it with the first session.";

impl Engram {
    /// `ENGRAM_URL`, else `ENGRAM_PORT` on loopback, else Engram's default port.
    pub(crate) fn here() -> Self {
        let url = std::env::var("ENGRAM_URL").unwrap_or_default();
        let base = if url.trim().is_empty() {
            let port = std::env::var("ENGRAM_PORT")
                .ok()
                .filter(|p| p.parse::<u16>().is_ok())
                .unwrap_or_else(|| "7437".into());
            format!("http://127.0.0.1:{port}")
        } else {
            url.trim_end_matches('/').to_string()
        };
        Self {
            base,
            wait: Duration::from_secs(8),
        }
    }

    /// The one the Database screen's assistant uses, whose calls wait less.
    /// Never the person's in a test.
    pub(crate) fn of(cx: &App) -> Self {
        #[cfg(test)]
        return (cx.try_global::<Self>().cloned()).unwrap_or_else(|| Self::at(String::new()));
        #[cfg(not(test))]
        {
            let _ = cx;
            Self {
                wait: BRIEF,
                ..Self::here()
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn at(base: String) -> Self {
        Self { base, wait: BRIEF }
    }

    pub(super) fn get(&self, path: &str) -> Result<Value, Refusal> {
        self.send("GET", path, None)
    }

    /// Blocking.
    pub(super) fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, Refusal> {
        if self.base.is_empty() {
            return Err(Refusal::Down);
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(self.wait))
            .build()
            .into();
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base));
        if let Ok(token) = std::env::var("ENGRAM_HTTP_TOKEN")
            && !token.is_empty()
        {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let sent = match body {
            Some(body) => {
                let request = request.header("Content-Type", "application/json");
                let request = request.body(body.to_string());
                let request = request.map_err(|e| Refusal::Unread(e.to_string()))?;
                agent.run(request)
            }
            None => {
                let request = request.body(());
                let request = request.map_err(|e| Refusal::Unread(e.to_string()))?;
                agent.run(request)
            }
        };
        let mut response = sent.map_err(|_| Refusal::Down)?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|e| Refusal::Unread(e.to_string()))?;
        let json = serde_json::from_str(&body).map_err(|_| Refusal::NoJson(status))?;
        match status {
            200..300 => Ok(json),
            _ => Err(Refusal::Status(status, json)),
        }
    }
}

/// The Database screen's assistant waits 10 s for an answer that takes some
/// calls.
const BRIEF: Duration = Duration::from_millis(1500);

#[cfg(test)]
impl gpui_kit::Global for Engram {}

fn get(path: &str) -> Result<Value, Message> {
    Engram::here().get(path).map_err(Into::into)
}

/// The project Engram assigns to `cwd` (`GET /project/current`).
pub(super) fn current_project(cwd: &std::path::Path) -> Option<String> {
    let json = get(&format!(
        "/project/current?cwd={}",
        encode(&cwd.to_string_lossy())
    ))
    .ok()?;
    json["project"]
        .as_str()
        .filter(|p| !p.is_empty())
        .map(str::to_string)
}

/// The `shown` newest observations for an empty search, else `/search`'s best
/// matches, and whether Engram holds more to browse. Neither route takes an
/// offset; `/search` also stops at Engram's result cap, so only the empty
/// search browses further (by asking again for more).
pub(super) fn load(
    project: Option<&str>,
    query: &str,
    shown: usize,
) -> Result<(Vec<Observation>, bool), Message> {
    let scope = match project {
        Some(p) => format!("project={}", encode(p)),
        None => "all_projects=true".into(),
    };
    let recent = query.trim().is_empty();
    let path = if recent {
        format!("/observations/recent?{scope}&limit={}", shown + 1)
    } else {
        format!("/search?q={}&{scope}&limit=40", encode(query.trim()))
    };
    match get(&path) {
        Ok(value) if recent => Ok(recent_page(parse_observations(value), shown)),
        Ok(value) => Ok((parse_observations(value), false)),
        // A project Engram has never seen simply has no memories yet.
        Err(error)
            if project.is_some()
                && error
                    .render_in(gentle_core::i18n::Language::English)
                    .contains("not found") =>
        {
            Ok((Vec::new(), false))
        }
        Err(error) => Err(error),
    }
}

/// One observation (`GET /observations/{id}`), for a memory the session
/// status points at that the loaded page doesn't hold.
pub(super) fn observation(id: i64) -> Option<Observation> {
    serde_json::from_value(get(&format!("/observations/{id}")).ok()?).ok()
}
