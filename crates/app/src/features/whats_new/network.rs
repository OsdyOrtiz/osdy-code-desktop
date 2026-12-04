//! Anonymous GETs to the same GitHub repository as the updater.

use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use gentle_core::version::stable_parts;
use gentle_core::whats_new::{ReleaseNotes, parse_release, parse_releases, select_releases};

use crate::features::app_update::{RELEASES_API, github_get, notes_agent};

use super::Request;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Error {
    Unreachable,
    RateLimited,
    Missing,
    InvalidResponse,
}

static RETRY_AT: Mutex<Option<SystemTime>> = Mutex::new(None);

pub(super) fn fetch(request: &Request) -> Result<Vec<ReleaseNotes>, Error> {
    let installed = request.installed;
    if stable_parts(installed).is_none() {
        return Err(Error::Missing);
    }
    let agent = notes_agent();
    let tag = |prefix| format!("{RELEASES_API}/tags/{prefix}{installed}");
    let (body, _) = match get(&agent, &tag("v")) {
        Err(Error::Missing) => get(&agent, &tag(""))?,
        result => result?,
    };
    let release = parse_release(&body)
        .map_err(|_| Error::InvalidResponse)?
        .filter(|release| release.version == installed)
        .ok_or(Error::Missing)?;
    let Some(after) = request.after.as_deref() else {
        return Ok(vec![release]);
    };

    // The API orders by creation time, not semver. Don't stop when an old
    // tag appears, or trust the server's pagination URL as a request target.
    let mut releases = vec![release];
    for page in 1.. {
        let (body, more) = get(&agent, &format!("{RELEASES_API}?per_page=100&page={page}"))?;
        releases.extend(parse_releases(&body).map_err(|_| Error::InvalidResponse)?);
        if !more {
            break;
        }
    }
    Ok(select_releases(releases, Some(after), installed))
}

fn get(agent: &ureq::Agent, url: &str) -> Result<(String, bool), Error> {
    if RETRY_AT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .is_some_and(|until| until > SystemTime::now())
    {
        return Err(Error::RateLimited);
    }
    let mut response = github_get(agent, url).map_err(|_| Error::Unreachable)?;
    let headers = response.headers();
    match response.status().as_u16() {
        200..=299 => {}
        404 => return Err(Error::Missing),
        403 | 429 => {
            let seconds = |key| {
                headers
                    .get(key)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.parse::<u64>().ok())
            };
            let now = SystemTime::now();
            let delay = now.checked_add(Duration::from_secs(seconds("retry-after").unwrap_or(60)));
            let reset = (seconds("x-ratelimit-remaining") == Some(0))
                .then(|| {
                    SystemTime::UNIX_EPOCH
                        .checked_add(Duration::from_secs(seconds("x-ratelimit-reset")?))
                })
                .flatten();
            *RETRY_AT.lock().unwrap_or_else(|error| error.into_inner()) = delay.max(reset);
            return Err(Error::RateLimited);
        }
        _ => return Err(Error::InvalidResponse),
    }
    let more = headers
        .get("link")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|links| links.contains("rel=\"next\""));
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|_| Error::InvalidResponse)?;
    Ok((body, more))
}
