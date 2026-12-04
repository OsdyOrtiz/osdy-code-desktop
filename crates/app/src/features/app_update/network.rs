//! GitHub requests: the `releases/latest` lookup, `SHA256SUMS`, and the
//! archive download, hashed while it streams to disk.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::time::Duration;

use super::release::{Release, hex, parse_release};
use super::{Phase, Problem, SUMS, fail};

pub(crate) const RELEASES_API: &str =
    "https://api.github.com/repos/OsdyOrtiz/osdy-code-desktop/releases";
const USER_AGENT: &str = concat!("gentle-shell-gpui/", env!("CARGO_PKG_VERSION"));
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);

fn agent(download: bool) -> ureq::Agent {
    http_agent(download, false)
}

pub(crate) fn notes_agent() -> ureq::Agent {
    http_agent(false, true)
}

fn http_agent(download: bool, no_redirects: bool) -> ureq::Agent {
    let mut config = ureq::Agent::config_builder().http_status_as_error(false);
    if no_redirects {
        config = config.max_redirects(0);
    }
    let config = if download {
        config
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_per_read(Some(Duration::from_secs(60)))
    } else {
        config.timeout_global(Some(CHECK_TIMEOUT))
    };
    config.build().into()
}

fn get(agent: &ureq::Agent, url: &str) -> Result<ureq::http::Response<ureq::Body>, Problem> {
    let response = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| Problem::new("Couldn't reach GitHub").cause(e))?;
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        Ok(response)
    } else {
        Err(Problem::new("GitHub answered HTTP {status} for {url}")
            .arg("{status}", status)
            .arg("{url}", url))
    }
}

pub(crate) fn github_get(
    agent: &ureq::Agent,
    url: &str,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
}

pub(super) fn fetch_release() -> Result<Release, Problem> {
    fetch_release_with(|url| {
        github_get(&agent(false), url).map_err(|e| Problem::new("Couldn't reach GitHub").cause(e))
    })
}

fn fetch_release_with(
    request: impl FnOnce(&str) -> Result<ureq::http::Response<ureq::Body>, Problem>,
) -> Result<Release, Problem> {
    let mut response = request(&format!("{RELEASES_API}/latest"))?;
    match response.status().as_u16() {
        200..=299 => {}
        404 => return Err(Problem::new("No release has been published yet.")),
        403 | 429 => {
            return Err(Problem::new(
                "GitHub's rate limit was hit; try again in a while.",
            ));
        }
        status => {
            return Err(Problem::new("GitHub answered HTTP {status}.").arg("{status}", status));
        }
    }
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| Problem::new("Couldn't read GitHub's answer").cause(e))?;
    parse_release(&body)
        .ok_or_else(|| Problem::new("GitHub's latest release is not a stable vX.Y.Z release."))
}

/// Stream `url` into `dest`, hashing on the way; returns the sha256 hex.
pub(super) fn download(
    url: &str,
    dest: &Path,
    size: u64,
    progress: &mut dyn FnMut(Phase),
) -> Result<String, Problem> {
    use sha2::{Digest as _, Sha256};
    let mut response = get(&agent(true), url)?;
    let total = response
        .body()
        .content_length()
        .or((size > 0).then_some(size));
    let mut reader = response.body_mut().as_reader();
    let mut file = fs::File::create(dest).map_err(fail("Couldn't create the download file"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let (mut done, mut reported) = (0u64, 0u64);
    progress(Phase::Downloading(0, total));
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| Problem::new("The download was interrupted").cause(e))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if total.is_some_and(|t| done > t) {
            return Err(Problem::new(
                "The download is larger than announced; stopped.",
            ));
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(fail("Couldn't write the download"))?;
        if done - reported >= 256 * 1024 {
            reported = done;
            progress(Phase::Downloading(done, total));
        }
    }
    file.sync_all()
        .map_err(fail("Couldn't write the download"))?;
    progress(Phase::Downloading(done, total));
    Ok(hex(&hasher.finalize()))
}

pub(super) fn fetch_text(url: &str) -> Result<String, Problem> {
    get(&agent(false), url)?
        .body_mut()
        .read_to_string()
        .map_err(|e| {
            Problem::new("Couldn't read {file}")
                .arg("{file}", SUMS)
                .cause(e)
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn fork_identity_checks_its_own_latest_release() {
        let mut endpoint = String::new();
        let result = super::fetch_release_with(|url| {
            endpoint = url.to_owned();
            Err(super::Problem::new("no network in this test"))
        });
        assert_eq!(
            endpoint,
            "https://api.github.com/repos/OsdyOrtiz/osdy-code-desktop/releases/latest"
        );
        assert_eq!(
            result.err(),
            Some(super::Problem::new("no network in this test"))
        );
        assert_eq!(
            super::Problem::with_releases("manual update")
                .link
                .as_deref(),
            Some("https://github.com/OsdyOrtiz/osdy-code-desktop/releases")
        );
    }
}
