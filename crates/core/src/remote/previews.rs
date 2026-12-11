//! `list_previews` and `open_preview`: the loopback dev servers an agent
//! printed, which the desktop serves to the phone through a proxy
//! ([`super::proxy`]).

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use serde::Serialize;

/// The most previews an agent keeps, newest first.
pub const MAX_PREVIEWS: usize = 16;

/// A loopback `http` origin: the only upstream a preview proxy forwards to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    /// `localhost`, `127.0.0.1` or `[::1]`, lowercase.
    host: String,
    port: u16,
}

impl Origin {
    /// The origin of a loopback `http` URL; `None` for `https`, any other
    /// host, user info or a bad port.
    pub fn parse(url: &str) -> Option<Self> {
        let rest = url
            .get(..7)
            .filter(|scheme| scheme.eq_ignore_ascii_case("http://"))
            .map(|_| &url[7..])?;
        let authority = rest.split(['/', '?', '#']).next()?;
        if authority.contains('@') {
            return None;
        }
        let (host, port) = if let Some(after) = authority.strip_prefix('[') {
            let (host, port) = after.split_once(']')?;
            (format!("[{}]", host.to_ascii_lowercase()), port)
        } else {
            let at = authority.find(':').unwrap_or(authority.len());
            (authority[..at].to_ascii_lowercase(), &authority[at..])
        };
        if !matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") {
            return None;
        }
        let port = match port {
            "" | ":" => 80,
            port => {
                let digits = port.strip_prefix(':')?;
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                digits.parse::<u16>().ok().filter(|port| *port != 0)?
            }
        };
        Some(Self { host, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// `host:port` (`host` alone for port 80), the upstream's `Host`.
    pub fn authority(&self) -> String {
        if self.port == 80 {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// `http://host:port`, without a path.
    pub fn url(&self) -> String {
        format!("http://{}", self.authority())
    }

    /// Where to connect, in order: `localhost` may be either loopback.
    pub fn addresses(&self) -> Vec<SocketAddr> {
        let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, self.port));
        match self.host.as_str() {
            "127.0.0.1" => vec![v4],
            "[::1]" => vec![v6],
            _ => vec![v4, v6],
        }
    }

    /// Opaque and the same for this origin whatever the URL's path.
    pub fn id(&self) -> String {
        // FNV-1a: stable across runs, unlike the std hasher.
        let hash = self
            .url()
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        format!("p{hash:016x}")
    }
}

/// The path and query of a URL (no fragment), `/` when it has none.
pub fn path_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let tail = rest
        .find(['/', '?', '#'])
        .map_or("", |at| &rest[at..])
        .split('#')
        .next()
        .unwrap_or_default();
    if tail.starts_with('/') {
        tail.to_owned()
    } else {
        format!("/{tail}")
    }
}

/// Keep `url` as the agent's newest preview when it is a loopback `http`
/// URL: it replaces one of the same origin, and only the newest
/// [`MAX_PREVIEWS`] stay. `urls` runs oldest to newest.
pub fn remember(urls: &mut Vec<String>, url: &str) {
    let Some(origin) = Origin::parse(url) else {
        return;
    };
    urls.retain(|kept| Origin::parse(kept).as_ref() != Some(&origin));
    urls.push(url.to_owned());
    if urls.len() > MAX_PREVIEWS {
        urls.drain(..urls.len() - MAX_PREVIEWS);
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Preview {
    pub id: String,
    pub url: String,
}

/// `list_previews`' result.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Previews {
    pub previews: Vec<Preview>,
}

/// The previews of URLs kept by [`remember`], newest first.
pub fn list(urls: &[String]) -> Previews {
    Previews {
        previews: urls
            .iter()
            .rev()
            .filter_map(|url| {
                Some(Preview {
                    id: Origin::parse(url)?.id(),
                    url: url.clone(),
                })
            })
            .collect(),
    }
}

/// The origin and path of the preview `id` among `urls`.
pub fn find(urls: &[String], id: &str) -> Option<(Origin, String)> {
    urls.iter().rev().find_map(|url| {
        let origin = Origin::parse(url)?;
        (origin.id() == id).then(|| (origin, path_of(url)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_are_loopback_http_only() {
        let origin = Origin::parse("http://LocalHost:5173/app?x=1").unwrap();
        assert_eq!(origin.authority(), "localhost:5173");
        assert_eq!(origin.url(), "http://localhost:5173");
        assert_eq!(
            Origin::parse("http://127.0.0.1").unwrap().authority(),
            "127.0.0.1"
        );
        assert_eq!(
            Origin::parse("http://[::1]:3000/").unwrap().url(),
            "http://[::1]:3000"
        );
        for url in [
            "https://localhost:5173/",
            "http://example.com:5173/",
            "http://localhost.evil.com/",
            "http://user@localhost:3000/",
            "http://localhost:0/",
            "http://localhost:99999/",
            "http://localhost:+80/",
            "http://[::2]:80/",
            "ftp://localhost/",
        ] {
            assert_eq!(Origin::parse(url), None, "{url}");
        }
    }

    #[test]
    fn localhost_tries_both_loopbacks() {
        let ports = |url: &str| Origin::parse(url).unwrap().addresses();
        assert_eq!(
            ports("http://localhost:5173"),
            vec![
                "127.0.0.1:5173".parse().unwrap(),
                "[::1]:5173".parse().unwrap()
            ]
        );
        assert_eq!(
            ports("http://127.0.0.1:80"),
            vec!["127.0.0.1:80".parse().unwrap()]
        );
        assert_eq!(ports("http://[::1]:1"), vec!["[::1]:1".parse().unwrap()]);
    }

    #[test]
    fn a_path_keeps_its_query_but_not_its_fragment() {
        assert_eq!(path_of("http://localhost:5173"), "/");
        assert_eq!(path_of("http://localhost:5173/"), "/");
        assert_eq!(path_of("http://localhost:5173/app?x=1#top"), "/app?x=1");
        assert_eq!(path_of("http://localhost:5173?x=1"), "/?x=1");
        assert_eq!(path_of("http://localhost:5173#top"), "/");
    }

    #[test]
    fn previews_dedupe_by_origin_newest_first_and_cap_at_sixteen() {
        let mut urls = Vec::new();
        remember(&mut urls, "http://localhost:5173/");
        remember(&mut urls, "http://localhost:3000/");
        remember(&mut urls, "https://localhost:8443/");
        remember(&mut urls, "http://example.com/");
        remember(&mut urls, "http://LOCALHOST:5173/login");
        let listed = list(&urls).previews;
        assert_eq!(
            listed.iter().map(|p| p.url.as_str()).collect::<Vec<_>>(),
            ["http://LOCALHOST:5173/login", "http://localhost:3000/"]
        );
        // The id is the origin's, whatever the path or case.
        assert_eq!(
            listed[0].id,
            Origin::parse("http://localhost:5173/").unwrap().id()
        );
        assert_ne!(listed[0].id, listed[1].id);
        // Another loopback name is another origin.
        remember(&mut urls, "http://127.0.0.1:5173/");
        assert_eq!(list(&urls).previews.len(), 3);

        for port in 4000..4020 {
            remember(&mut urls, &format!("http://localhost:{port}/"));
        }
        let listed = list(&urls).previews;
        assert_eq!(listed.len(), MAX_PREVIEWS);
        assert_eq!(listed[0].url, "http://localhost:4019/");
        assert_eq!(listed[15].url, "http://localhost:4004/");
    }

    #[test]
    fn find_returns_the_origin_and_path() {
        let mut urls = Vec::new();
        remember(&mut urls, "http://localhost:5173/app?x=1");
        let id = list(&urls).previews[0].id.clone();
        let (origin, path) = find(&urls, &id).unwrap();
        assert_eq!(origin.url(), "http://localhost:5173");
        assert_eq!(path, "/app?x=1");
        assert_eq!(find(&urls, "p0000000000000000"), None);
    }

    #[test]
    fn the_list_serializes_as_documented() {
        let mut urls = Vec::new();
        remember(&mut urls, "http://localhost:5173/");
        let id = Origin::parse("http://localhost:5173").unwrap().id();
        assert!(id.starts_with('p') && id.len() == 17);
        assert_eq!(
            serde_json::to_value(list(&urls)).unwrap(),
            serde_json::json!({"previews":[{"id":id,"url":"http://localhost:5173/"}]})
        );
    }
}
