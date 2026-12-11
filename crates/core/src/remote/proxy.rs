//! The preview proxy's rules (docs/remote-protocol.md, Previews): HTTP/1.1
//! heads read and rewritten between the phone's browser and a loopback dev
//! server, the one-time entry tokens and the proxy's cookie. The app owns
//! the sockets.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use super::previews::Origin;

/// The most bytes a request or response head may take.
pub const MAX_HEAD: usize = 64 * 1024;
/// How long an entry token works, once.
pub const TOKEN_LIFETIME: Duration = Duration::from_secs(2 * 60);
/// The route that turns a token into the proxy's cookie.
pub const ENTRY_PATH: &str = "/__osdy_preview";

/// Where a head ends: the index just past its blank line.
pub fn head_end(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|at| at + 4)
}

/// A request or status line and its headers, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub line: String,
    pub headers: Vec<(String, String)>,
}

impl Head {
    /// A head up to its blank line; `None` when malformed (not UTF-8, a
    /// header without a name or `:`, or a folded line).
    fn parse(bytes: &[u8]) -> Option<Self> {
        let end = head_end(bytes)?;
        let text = std::str::from_utf8(&bytes[..end - 4]).ok()?;
        let mut lines = text.split("\r\n");
        let line = lines.next()?.to_owned();
        let mut headers = Vec::new();
        for header in lines {
            let (name, value) = header.split_once(':')?;
            if name.is_empty() || !name.bytes().all(is_token) {
                return None;
            }
            if value.bytes().any(|b| b.is_ascii_control() && b != b'\t') {
                return None;
            }
            headers.push((name.to_owned(), value.trim().to_owned()));
        }
        Some(Self { line, headers })
    }

    /// The first value of `name`, any letter case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.values(name).next()
    }

    fn values<'a, 'b>(&'a self, name: &'b str) -> impl Iterator<Item = &'a str> + use<'a, 'b> {
        self.headers
            .iter()
            .filter(move |(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn remove(&mut self, name: &str) {
        self.headers
            .retain(|(key, _)| !key.eq_ignore_ascii_case(name));
    }

    /// Replaces every `name` with one header.
    fn set(&mut self, name: &str, value: String) {
        self.remove(name);
        self.headers.push((name.to_owned(), value));
    }

    pub fn render(&self) -> Vec<u8> {
        let mut out = format!("{}\r\n", self.line);
        for (name, value) in &self.headers {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
        out.push_str("\r\n");
        out.into_bytes()
    }
}

fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

/// A request head in origin form (`GET /path HTTP/1.1`): the only form the
/// proxy forwards, so the upstream never comes from the request.
pub fn parse_request(bytes: &[u8]) -> Option<Head> {
    let head = Head::parse(bytes)?;
    let mut parts = head.line.split(' ');
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    let valid = parts.next().is_none()
        && !method.is_empty()
        && method.bytes().all(is_token)
        && target.starts_with('/')
        && target.bytes().all(|b| b.is_ascii_graphic())
        && matches!(version, "HTTP/1.0" | "HTTP/1.1");
    valid.then_some(head)
}

/// Where a request's body ends (RFC 9112, section 6): the proxy relays
/// that many bytes, and none after them, to the upstream.
#[derive(Debug, PartialEq, Eq)]
pub struct Body(Framing);

#[derive(Debug, PartialEq, Eq)]
enum Framing {
    /// Bytes still to come of a `Content-Length` body.
    Length(u64),
    /// A chunk-size line so far.
    Size(Vec<u8>),
    /// Bytes still to come of the current chunk.
    Data(u64),
    /// The CRLF after a chunk: `true` once its CR came.
    DataEnd(bool),
    /// The trailer section: its size so far and the current line.
    Trailers(usize, Vec<u8>),
    Done,
}

/// The body `head` frames; `None` when its framing is ambiguous or
/// unsupported: more than one `Content-Length` or a bad one, a
/// `Transfer-Encoding` other than exactly `chunked` (or on HTTP/1.0), or
/// both headers.
pub fn request_body(head: &Head) -> Option<Body> {
    let encodings: Vec<_> = head.values("transfer-encoding").collect();
    let lengths: Vec<_> = head.values("content-length").collect();
    let framing = match (encodings.as_slice(), lengths.as_slice()) {
        ([], []) => Framing::Done,
        ([], [length]) => {
            if length.is_empty() || !length.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            match length.parse().ok()? {
                0 => Framing::Done,
                length => Framing::Length(length),
            }
        }
        ([encoding], [])
            if encoding.eq_ignore_ascii_case("chunked") && !head.line.ends_with("HTTP/1.0") =>
        {
            Framing::Size(Vec::new())
        }
        _ => return None,
    };
    Some(Body(framing))
}

/// A body with a bad chunk.
#[derive(Debug, PartialEq, Eq)]
pub struct BadChunk;

/// The longest chunk-size line, extensions included.
const MAX_SIZE_LINE: usize = 1024;

impl Body {
    /// Whether the body ended: the proxy reads nothing more.
    pub fn is_done(&self) -> bool {
        self.0 == Framing::Done
    }

    /// How many of `bytes` belong to the body; the rest come after it.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<usize, BadChunk> {
        let mut at = 0;
        while at < bytes.len() {
            match &mut self.0 {
                Framing::Done => break,
                Framing::Length(left) | Framing::Data(left) => {
                    let take = (bytes.len() - at).min(usize::try_from(*left).unwrap_or(usize::MAX));
                    *left -= take as u64;
                    at += take;
                    if *left == 0 {
                        self.0 = match self.0 {
                            Framing::Length(_) => Framing::Done,
                            _ => Framing::DataEnd(false),
                        };
                    }
                }
                Framing::DataEnd(cr) => {
                    match (*cr, bytes[at]) {
                        (false, b'\r') => *cr = true,
                        (true, b'\n') => self.0 = Framing::Size(Vec::new()),
                        _ => return Err(BadChunk),
                    }
                    at += 1;
                }
                Framing::Size(line) => {
                    let byte = bytes[at];
                    at += 1;
                    if let Some(line) = line_end(line, byte, MAX_SIZE_LINE)? {
                        self.0 = match chunk_size(&line)? {
                            0 => Framing::Trailers(0, Vec::new()),
                            size => Framing::Data(size),
                        };
                    }
                }
                Framing::Trailers(total, line) => {
                    *total += 1;
                    if *total > MAX_HEAD {
                        return Err(BadChunk);
                    }
                    let byte = bytes[at];
                    at += 1;
                    if line_end(line, byte, MAX_HEAD)?.is_some_and(|line| line.is_empty()) {
                        self.0 = Framing::Done;
                    }
                }
            }
        }
        Ok(at)
    }
}

/// Adds `byte` to `line`: the line without its CRLF once it ends. A bare CR
/// or LF, another control byte, or more than `max` bytes is a bad chunk.
fn line_end(line: &mut Vec<u8>, byte: u8, max: usize) -> Result<Option<Vec<u8>>, BadChunk> {
    let after_cr = line.last() == Some(&b'\r');
    match byte {
        b'\n' if after_cr => {
            line.pop();
            return Ok(Some(std::mem::take(line)));
        }
        _ if after_cr => return Err(BadChunk),
        b'\r' => {}
        b'\t' => {}
        byte if byte.is_ascii_control() => return Err(BadChunk),
        _ => {}
    }
    line.push(byte);
    if line.len() > max {
        return Err(BadChunk);
    }
    Ok(None)
}

/// A chunk-size line's size: 1 to 16 hex digits, then nothing or `;` and
/// extensions.
fn chunk_size(line: &[u8]) -> Result<u64, BadChunk> {
    let digits = line.split(|&b| b == b';').next().unwrap_or_default();
    if digits.is_empty() || digits.len() > 16 || !digits.iter().all(u8::is_ascii_hexdigit) {
        return Err(BadChunk);
    }
    let digits = std::str::from_utf8(digits).map_err(|_| BadChunk)?;
    u64::from_str_radix(digits, 16).map_err(|_| BadChunk)
}

/// A request's target (path and query).
pub fn target(head: &Head) -> &str {
    head.line.split(' ').nth(1).unwrap_or_default()
}

/// A status head and its code.
pub fn parse_response(bytes: &[u8]) -> Option<(Head, u16)> {
    let head = Head::parse(bytes)?;
    let mut parts = head.line.splitn(3, ' ');
    let version = parts.next()?;
    let status = parts.next()?;
    if !version.starts_with("HTTP/1.") || status.len() != 3 {
        return None;
    }
    let status = status.parse().ok()?;
    Some((head, status))
}

fn has_token(value: &str, token: &str) -> bool {
    value
        .split(',')
        .any(|part| part.trim().eq_ignore_ascii_case(token))
}

/// A WebSocket (or other) upgrade: `Connection: upgrade` and an `Upgrade`.
pub fn is_upgrade(head: &Head) -> bool {
    head.header("upgrade").is_some() && head.values("connection").any(|v| has_token(v, "upgrade"))
}

/// Whether an upgrade may go through: without an `Origin`, or with exactly
/// `proxy_origin`, so another site's page can't open the dev server's
/// WebSocket with the proxy's cookie.
pub fn allowed_origin(head: &Head, proxy_origin: &str) -> bool {
    let origins: Vec<_> = head.values("origin").collect();
    match origins.as_slice() {
        [] => true,
        [origin] => *origin == proxy_origin,
        _ => false,
    }
}

const COOKIE_PREFIX: &str = "osdy_preview_";

/// The proxy's cookie on port `port`.
pub fn cookie_name(port: u16) -> String {
    format!("{COOKIE_PREFIX}{port}")
}

/// Rewrites a request for `upstream`: `Host` is the upstream's, `Origin` and
/// `Referer` from `proxy_origin` become the upstream's (a `Referer` to the
/// entry route, which carried a token, is removed), every proxy's cookie
/// is removed (browsers send one host's cookies to all its ports), and a
/// request that isn't an upgrade closes its connection after the response,
/// so each request comes through the proxy's check and rewrite.
pub fn rewrite_request(head: &mut Head, upstream: &Origin, proxy_origin: &str) {
    let upgrade = is_upgrade(head);
    head.headers
        .retain(|(name, value)| !(name.eq_ignore_ascii_case("referer") && is_entry_referer(value)));
    head.set("Host", upstream.authority());
    for (name, value) in &mut head.headers {
        if name.eq_ignore_ascii_case("origin") && value.eq_ignore_ascii_case(proxy_origin) {
            *value = upstream.url();
        } else if name.eq_ignore_ascii_case("referer")
            && let Some(rest) = strip_origin(value, proxy_origin)
        {
            *value = format!("{}{rest}", upstream.url());
        } else if name.eq_ignore_ascii_case("cookie") {
            *value = value
                .split(';')
                .map(str::trim)
                .filter(|pair| !pair.is_empty() && !pair.starts_with(COOKIE_PREFIX))
                .collect::<Vec<_>>()
                .join("; ");
        }
    }
    head.headers
        .retain(|(name, value)| !(name.eq_ignore_ascii_case("cookie") && value.is_empty()));
    if !upgrade {
        head.remove("Keep-Alive");
        head.remove("Proxy-Connection");
        head.set("Connection", "close".into());
    }
}

/// Match the path, not the authority: another preview port also uses this route.
fn is_entry_referer(value: &str) -> bool {
    let path = value.split(['?', '#']).next().unwrap_or_default();
    let path = if let Some((_, authority_and_path)) = path.split_once("://") {
        authority_and_path
            .find('/')
            .map_or("", |at| &authority_and_path[at..])
    } else {
        path
    };
    path == ENTRY_PATH
}

/// `url` after `origin` when it starts with it (any letter case) and the
/// origin ends there.
fn strip_origin<'a>(url: &'a str, origin: &str) -> Option<&'a str> {
    let head = url.get(..origin.len())?;
    let rest = &url[origin.len()..];
    (head.eq_ignore_ascii_case(origin) && (rest.is_empty() || rest.starts_with(['/', '?', '#'])))
        .then_some(rest)
}

/// Rewrites a response for the phone: a `Location` on the upstream's port
/// of a loopback host points at `proxy_origin` instead, and unless the
/// connection was upgraded (`101`) it closes after this response.
pub fn rewrite_response(head: &mut Head, status: u16, upstream: &Origin, proxy_origin: &str) {
    for (name, value) in &mut head.headers {
        if name.eq_ignore_ascii_case("location")
            && let Some(origin) = Origin::parse(value)
            && origin.port() == upstream.port()
        {
            let rest = &value["http://".len()..];
            let at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            *value = format!("{proxy_origin}{}", &rest[at..]);
        }
    }
    if status != 101 {
        head.remove("Keep-Alive");
        head.set("Connection", "close".into());
    }
}

/// Whether `head` carries the proxy's cookie `name` with value `secret`.
pub fn has_cookie(head: &Head, name: &str, secret: &str) -> bool {
    head.values("cookie")
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .any(|(key, value)| key.trim() == name && same_secret(value.trim(), secret))
}

/// Compares without stopping at the first difference.
pub fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |diff, (x, y)| diff | (x ^ y))
            == 0
}

/// What a request on the proxy asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    /// The entry route with its token and a local `next`.
    Entry { token: String, next: String },
    /// The entry route without a token or with a `next` off the proxy.
    BadEntry,
    /// Anything else, for the dev server.
    Forward,
}

/// The route of a request target.
pub fn route(target: &str) -> Route {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != ENTRY_PATH {
        return Route::Forward;
    }
    let (mut token, mut next) = (None, None);
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "token" => token = Some(value.to_owned()),
            "next" => next = decode(value),
            _ => {}
        }
    }
    match (token, next) {
        (Some(token), Some(next)) if !token.is_empty() && is_local_path(&next) => {
            Route::Entry { token, next }
        }
        _ => Route::BadEntry,
    }
}

/// A path on this host: one leading `/` (never `//` or a backslash, which
/// browsers read as another host) and printable ASCII only.
pub fn is_local_path(next: &str) -> bool {
    next.starts_with('/')
        && !next.starts_with("//")
        && !next.contains('\\')
        && next.bytes().all(|b| b.is_ascii_graphic())
}

/// Percent-decodes; `None` for a bad escape or bytes that aren't UTF-8.
fn decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                at += 3;
            }
            b'+' => {
                out.push(b' ');
                at += 1;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Percent-encodes everything but unreserved characters.
pub fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The link `open_preview` returns.
pub fn entry_url(proxy_origin: &str, token: &str, next: &str) -> String {
    format!(
        "{proxy_origin}{ENTRY_PATH}?token={}&next={}",
        encode(token),
        encode(next)
    )
}

/// One-time entry tokens, each working once until it expires, on the
/// monotonic clock so a changed system time neither extends nor ends them.
#[derive(Debug, Default)]
pub struct Tickets(Vec<(String, Instant)>);

impl Tickets {
    pub fn issue(&mut self, token: String, now: Instant) {
        self.0.retain(|(_, expires)| now < *expires);
        self.0.push((token, now + TOKEN_LIFETIME));
    }

    /// Whether `token` is a live ticket; it then stops working.
    pub fn redeem(&mut self, token: &str, now: Instant) -> bool {
        self.0.retain(|(_, expires)| now < *expires);
        // Every ticket is compared, so the time says nothing of which matched.
        let found = self.0.iter().fold(None, |found, (ticket, _)| {
            if same_secret(ticket, token) {
                Some(ticket.clone())
            } else {
                found
            }
        });
        if let Some(found) = &found {
            self.0.retain(|(ticket, _)| ticket != found);
        }
        found.is_some()
    }
}

/// The most connections all of a bridge's proxies serve at once.
pub const MAX_CONNECTIONS: usize = 64;
/// The most connections one peer address may hold at once.
pub const MAX_PER_PEER: usize = 16;

/// The proxies' connections being served, counted before a thread starts
/// for one: past [`MAX_CONNECTIONS`] or [`MAX_PER_PEER`] a connection is
/// closed at once.
#[derive(Debug, Default)]
pub struct Admission {
    total: usize,
    peers: HashMap<IpAddr, usize>,
}

impl Admission {
    /// Whether `peer` may open one more; if so, it counts until
    /// [`Self::release`].
    pub fn admit(&mut self, peer: IpAddr) -> bool {
        let held = self.peers.get(&peer).copied().unwrap_or_default();
        if self.total >= MAX_CONNECTIONS || held >= MAX_PER_PEER {
            return false;
        }
        self.peers.insert(peer, held + 1);
        self.total += 1;
        true
    }

    pub fn release(&mut self, peer: IpAddr) {
        if let Some(held) = self.peers.get_mut(&peer) {
            *held -= 1;
            self.total -= 1;
            if *held == 0 {
                self.peers.remove(&peer);
            }
        }
    }
}

const ENTRY_PRIVACY: &str = "Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n";

/// A short plain-text answer that closes the connection.
pub fn plain(status: u16, reason: &str, body: &str) -> Vec<u8> {
    text_answer(status, reason, body, "")
}

/// A rejected entry link must not expose its URL either.
pub fn entry_error(status: u16, reason: &str, body: &str) -> Vec<u8> {
    text_answer(status, reason, body, ENTRY_PRIVACY)
}

/// Use entry privacy even when only the target of a malformed head is recognizable.
pub fn bad_request(bytes: &[u8]) -> Vec<u8> {
    let entry = bytes
        .split(|b| b.is_ascii_control() && *b != b'\t')
        .next()
        .and_then(|line| line.split(|b| *b == b' ').nth(1))
        .and_then(|target| target.split(|b| *b == b'?').next())
        == Some(ENTRY_PATH.as_bytes());
    if entry {
        entry_error(400, "Bad Request", "Bad request")
    } else {
        plain(400, "Bad Request", "Bad request")
    }
}

fn text_answer(status: u16, reason: &str, body: &str, headers: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\n\
         {headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// The entry route's answer: the cookie, then `next`.
pub fn enter(cookie: &str, secret: &str, next: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {next}\r\n\
         Set-Cookie: {cookie}={secret}; Path=/; HttpOnly; SameSite=Lax\r\n\
         {ENTRY_PRIVACY}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    const PROXY: &str = "http://100.64.0.1:53817";

    fn upstream() -> Origin {
        Origin::parse("http://localhost:5173/").unwrap()
    }

    fn request(text: &str) -> Head {
        parse_request(text.as_bytes()).expect(text)
    }

    fn rewritten(text: &str) -> String {
        let mut head = request(text);
        rewrite_request(&mut head, &upstream(), PROXY);
        String::from_utf8(head.render()).unwrap()
    }

    #[test]
    fn heads_end_at_the_blank_line() {
        assert_eq!(head_end(b"GET / HTTP/1.1\r\n\r\nbody"), Some(18));
        assert_eq!(head_end(b"GET / HTTP/1.1\r\nHost: x\r\n"), None);
    }

    #[test]
    fn requests_must_be_well_formed_and_in_origin_form() {
        let head = request("GET /app?x=1 HTTP/1.1\r\nHost: a\r\nX-Empty:\r\n\r\n");
        assert_eq!(target(&head), "/app?x=1");
        assert_eq!(head.header("HOST"), Some("a"));
        assert_eq!(head.header("x-empty"), Some(""));
        for bad in [
            "GET http://evil.com/ HTTP/1.1\r\n\r\n",
            "GET evil.com:80 HTTP/1.1\r\n\r\n",
            "CONNECT localhost:22 HTTP/1.1\r\n\r\n",
            "GET / HTTP/2\r\n\r\n",
            "GET / HTTP/1.2\r\n\r\n",
            "GET / HTTP/1.\r\n\r\n",
            "GET / HTTP/1.10\r\n\r\n",
            "GET / http/1.1\r\n\r\n",
            "GET /  HTTP/1.1\r\n\r\n",
            "GET /\r\n\r\n",
            "GET / HTTP/1.1\r\nNo colon\r\n\r\n",
            "GET / HTTP/1.1\r\nBad Name: x\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: a\r\n folded\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: a\rb\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: a\r\n",
        ] {
            assert_eq!(parse_request(bad.as_bytes()), None, "{bad:?}");
        }
        assert_eq!(parse_request(b"GET /\xff HTTP/1.1\r\n\r\n"), None);
        assert!(parse_request(b"GET / HTTP/1.0\r\n\r\n").is_some());
    }

    #[test]
    fn a_referer_to_the_entry_route_never_reaches_the_upstream() {
        assert_eq!(
            rewritten(
                "GET /app HTTP/1.1\r\nReferer: http://100.64.0.1:53818/__osdy_preview?token=example\r\n\r\n"
            ),
            "GET /app HTTP/1.1\r\nHost: localhost:5173\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(
            rewritten(
                "GET /app HTTP/1.1\r\nReferer: http://100.64.0.1:53818/app?next=/__osdy_preview\r\n\r\n"
            ),
            "GET /app HTTP/1.1\r\nReferer: http://100.64.0.1:53818/app?next=/__osdy_preview\r\nHost: localhost:5173\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(
            rewritten(
                "GET /app HTTP/1.1\r\nReferer: http://100.64.0.1:53817/__osdy_preview?token=t&next=%2F\r\n\r\n"
            ),
            "GET /app HTTP/1.1\r\nHost: localhost:5173\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(
            rewritten(
                "GET /app HTTP/1.1\r\nReferer: http://100.64.0.1:53817/__osdy_preview\r\n\r\n"
            ),
            "GET /app HTTP/1.1\r\nHost: localhost:5173\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(
            rewritten(
                "GET /app HTTP/1.1\r\nReferer: http://100.64.0.1:53817/__osdy_preview/x\r\n\r\n"
            ),
            "GET /app HTTP/1.1\r\nReferer: http://localhost:5173/__osdy_preview/x\r\n\
             Host: localhost:5173\r\nConnection: close\r\n\r\n"
        );
    }

    #[test]
    fn a_request_reaches_the_upstream_as_its_own() {
        assert_eq!(
            rewritten(
                "POST /api HTTP/1.1\r\nHost: 100.64.0.1:53817\r\nOrigin: http://100.64.0.1:53817\r\n\
                 Referer: http://100.64.0.1:53817/app?x=1\r\n\
                 Cookie: theme=dark; osdy_preview_53817=s3cret; sid=1\r\n\
                 Connection: keep-alive\r\nKeep-Alive: timeout=5\r\nContent-Length: 2\r\n\r\n"
            ),
            "POST /api HTTP/1.1\r\nOrigin: http://localhost:5173\r\n\
             Referer: http://localhost:5173/app?x=1\r\nCookie: theme=dark; sid=1\r\n\
             Content-Length: 2\r\nHost: localhost:5173\r\nConnection: close\r\n\r\n"
        );
    }

    #[test]
    fn only_the_proxy_origin_is_rewritten_and_no_proxy_cookie_passes() {
        assert_eq!(
            rewritten(
                "GET / HTTP/1.1\r\nOrigin: http://evil.com\r\nReferer: http://100.64.0.1:538170/x\r\n\
                 Cookie: osdy_preview_53817=s\r\nCookie: osdy_preview_1=other; preview=keep\r\n\r\n"
            ),
            "GET / HTTP/1.1\r\nOrigin: http://evil.com\r\nReferer: http://100.64.0.1:538170/x\r\n\
             Cookie: preview=keep\r\nHost: localhost:5173\r\nConnection: close\r\n\r\n"
        );
    }

    #[test]
    fn an_upgrade_keeps_its_connection_headers() {
        let text = "GET /hmr HTTP/1.1\r\nHost: 100.64.0.1:53817\r\nConnection: Upgrade\r\n\
                    Upgrade: websocket\r\nSec-WebSocket-Key: k\r\nOrigin: http://100.64.0.1:53817\r\n\r\n";
        assert!(is_upgrade(&request(text)));
        assert_eq!(
            rewritten(text),
            "GET /hmr HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
             Sec-WebSocket-Key: k\r\nOrigin: http://localhost:5173\r\nHost: localhost:5173\r\n\r\n"
        );
        assert!(!is_upgrade(&request(
            "GET / HTTP/1.1\r\nUpgrade: websocket\r\n\r\n"
        )));
        assert!(is_upgrade(&request(
            "GET / HTTP/1.1\r\nConnection: keep-alive, upgrade\r\nUpgrade: websocket\r\n\r\n"
        )));
    }

    #[test]
    fn locations_to_the_upstream_come_back_to_the_proxy() {
        let rewrite = |text: &str| {
            let (mut head, status) = parse_response(text.as_bytes()).unwrap();
            rewrite_response(&mut head, status, &upstream(), PROXY);
            String::from_utf8(head.render()).unwrap()
        };
        assert_eq!(
            rewrite(
                "HTTP/1.1 302 Found\r\nLocation: http://localhost:5173/login?x=1\r\nConnection: keep-alive\r\n\r\n"
            ),
            "HTTP/1.1 302 Found\r\nLocation: http://100.64.0.1:53817/login?x=1\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(
            rewrite("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:5173\r\n\r\n"),
            "HTTP/1.1 302 Found\r\nLocation: http://100.64.0.1:53817\r\nConnection: close\r\n\r\n"
        );
        for location in [
            "/login",
            "http://localhost:3000/",
            "https://localhost:5173/",
            "http://example.com/",
        ] {
            assert_eq!(
                rewrite(&format!(
                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\n\r\n"
                )),
                format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nConnection: close\r\n\r\n")
            );
        }
        assert_eq!(
            rewrite(
                "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n"
            ),
            "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n"
        );
        assert_eq!(parse_response(b"HTTP/1.1 20 OK\r\n\r\n"), None);
        assert_eq!(parse_response(b"SSH-2.0\r\n\r\n"), None);
    }

    #[test]
    fn the_cookie_must_match_exactly() {
        let with = |cookie: &str| {
            has_cookie(
                &request(&format!("GET / HTTP/1.1\r\nCookie: {cookie}\r\n\r\n")),
                "osdy_preview_53817",
                "s3cret",
            )
        };
        assert!(with("a=1; osdy_preview_53817=s3cret"));
        assert!(!with("osdy_preview_53817=s3cre"));
        assert!(!with("osdy_preview_53817=s3cret2"));
        assert!(!with("osdy_preview_1=s3cret"));
        assert!(!with("osdy_preview_53817"));
        assert!(!has_cookie(
            &request("GET / HTTP/1.1\r\n\r\n"),
            "osdy_preview_53817",
            "s3cret"
        ));
    }

    #[test]
    fn tickets_work_once_and_expire_on_the_monotonic_clock() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut tickets = Tickets::default();
        tickets.issue("one".into(), at(1_000));
        tickets.issue("two".into(), at(1_000));
        assert!(!tickets.redeem("wrong", at(1_000)));
        assert!(!tickets.redeem("", at(1_000)));
        assert!(tickets.redeem("one", at(1_000)));
        assert!(!tickets.redeem("one", at(1_001)), "single use");
        assert!(tickets.redeem("two", at(1_000) + TOKEN_LIFETIME - Duration::from_millis(1)));
        tickets.issue("three".into(), start);
        assert!(!tickets.redeem("three", start + TOKEN_LIFETIME), "expired");
    }

    /// The body `head` frames, fed `bytes` in pieces of `step`: what it
    /// takes, or `None` when the framing or a chunk is bad.
    fn framed(head: &str, bytes: &str, step: usize) -> Option<String> {
        let mut body = request_body(&request(head))?;
        let mut taken = String::new();
        for piece in bytes.as_bytes().chunks(step.max(1)) {
            let took = body.feed(piece).ok()?;
            taken.push_str(std::str::from_utf8(&piece[..took]).unwrap());
            if body.is_done() {
                break;
            }
        }
        body.is_done().then_some(taken)
    }

    #[test]
    fn a_body_ends_where_its_framing_says_and_no_later() {
        let post = |headers: &str| format!("POST / HTTP/1.1\r\n{headers}\r\n");
        let extra = "GET /admin HTTP/1.1\r\n\r\n";
        for step in [1, 3, 1000] {
            assert_eq!(framed(&post(""), extra, step).as_deref(), Some(""));
            assert_eq!(
                framed(&post("Content-Length: 0\r\n"), extra, step).as_deref(),
                Some("")
            );
            assert_eq!(
                framed(
                    &post("Content-Length: 5\r\n"),
                    &format!("hello{extra}"),
                    step
                )
                .as_deref(),
                Some("hello")
            );
            let chunks = "5;name=v\r\nhello\r\nA\r\n0123456789\r\n0\r\nX-Trailer: t\r\n\r\n";
            for te in ["chunked", "Chunked"] {
                assert_eq!(
                    framed(
                        &post(&format!("Transfer-Encoding: {te}\r\n")),
                        &format!("{chunks}{extra}"),
                        step
                    )
                    .as_deref(),
                    Some(chunks)
                );
            }
            assert_eq!(
                framed(
                    &post("Transfer-Encoding: chunked\r\n"),
                    &format!("0\r\n\r\n{extra}"),
                    step
                )
                .as_deref(),
                Some("0\r\n\r\n")
            );
            // Not yet complete: still waiting.
            assert_eq!(framed(&post("Content-Length: 5\r\n"), "hel", step), None);
            for bad in [
                "5\nhello\r\n0\r\n\r\n",
                "5\r\nhelloX\r\n0\r\n\r\n",
                "z\r\nhello\r\n0\r\n\r\n",
                "\r\nhello\r\n0\r\n\r\n",
                " 5\r\nhello\r\n0\r\n\r\n",
                "-5\r\nhello\r\n0\r\n\r\n",
                "11111111111111111\r\n",
                "0\r\nX: a\rb\r\n\r\n",
                "0\r\nX: a\n\r\n",
            ] {
                assert_eq!(
                    framed(&post("Transfer-Encoding: chunked\r\n"), bad, step),
                    None,
                    "{bad:?}"
                );
            }
        }
    }

    #[test]
    fn ambiguous_framing_is_refused() {
        for headers in [
            "Content-Length: 5\r\nContent-Length: 5\r\n",
            "Content-Length: 5\r\nContent-Length: 6\r\n",
            "Content-Length: 5, 5\r\n",
            "Content-Length: +5\r\n",
            "Content-Length: -1\r\n",
            "Content-Length: \r\n",
            "Content-Length: 0x5\r\n",
            "Content-Length: 99999999999999999999\r\n",
            "Transfer-Encoding: chunked\r\nContent-Length: 5\r\n",
            "Content-Length: 5\r\nTransfer-Encoding: chunked\r\n",
            "Transfer-Encoding: gzip\r\n",
            "Transfer-Encoding: gzip, chunked\r\n",
            "Transfer-Encoding: chunked, chunked\r\n",
            "Transfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n",
            "Transfer-Encoding: identity\r\n",
            "Transfer-Encoding: \r\n",
        ] {
            let head = request(&format!("POST / HTTP/1.1\r\n{headers}\r\n"));
            assert_eq!(request_body(&head), None, "{headers:?}");
        }
        // HTTP/1.0 has no chunked encoding.
        let head = request("POST / HTTP/1.0\r\nTransfer-Encoding: chunked\r\n\r\n");
        assert_eq!(request_body(&head), None);
        let head = request("POST / HTTP/1.0\r\nContent-Length: 2\r\n\r\n");
        assert!(request_body(&head).is_some());
    }

    #[test]
    fn an_upgrade_must_come_from_the_proxy_origin_or_none() {
        let allowed = |origins: &str| {
            allowed_origin(
                &request(&format!("GET /hmr HTTP/1.1\r\n{origins}\r\n")),
                PROXY,
            )
        };
        assert!(allowed(""));
        assert!(allowed("Origin: http://100.64.0.1:53817\r\n"));
        for origins in [
            "Origin: http://evil.com\r\n",
            "Origin: null\r\n",
            "Origin: http://100.64.0.1:53818\r\n",
            "Origin: http://100.64.0.1:53817/\r\n",
            "Origin: HTTP://100.64.0.1:53817\r\n",
            "Origin: http://100.64.0.1:53817\r\nOrigin: http://evil.com\r\n",
        ] {
            assert!(!allowed(origins), "{origins:?}");
        }
    }

    #[test]
    fn admission_caps_connections_per_peer_and_in_all() {
        let peer = |n: u8| IpAddr::from([100, 64, 0, n]);
        let mut admission = Admission::default();
        for _ in 0..MAX_PER_PEER {
            assert!(admission.admit(peer(1)));
        }
        assert!(!admission.admit(peer(1)), "one peer's cap");
        admission.release(peer(1));
        assert!(admission.admit(peer(1)), "a released slot is free again");
        for n in 2..=(MAX_CONNECTIONS / MAX_PER_PEER) as u8 {
            for _ in 0..MAX_PER_PEER {
                assert!(admission.admit(peer(n)));
            }
        }
        assert!(!admission.admit(peer(200)), "the global cap");
        admission.release(peer(2));
        assert!(admission.admit(peer(200)));
    }

    #[test]
    fn the_entry_route_needs_a_token_and_a_local_next() {
        let url = entry_url(PROXY, "Ab-_9", "/app?x=1&y=2");
        assert_eq!(
            url,
            "http://100.64.0.1:53817/__osdy_preview?token=Ab-_9&next=%2Fapp%3Fx%3D1%26y%3D2"
        );
        assert_eq!(
            route(&url[PROXY.len()..]),
            Route::Entry {
                token: "Ab-_9".into(),
                next: "/app?x=1&y=2".into()
            }
        );
        for target in [
            "/__osdy_preview",
            "/__osdy_preview?token=t",
            "/__osdy_preview?next=%2F",
            "/__osdy_preview?token=&next=%2F",
            "/__osdy_preview?token=t&next=https%3A%2F%2Fevil.com",
            "/__osdy_preview?token=t&next=%2F%2Fevil.com",
            "/__osdy_preview?token=t&next=%2F%5Cevil.com",
            "/__osdy_preview?token=t&next=%2Fa%0D%0ASet-Cookie%3Ax",
            "/__osdy_preview?token=t&next=%2Fa%20b",
            "/__osdy_preview?token=t&next=%zz",
            "/__osdy_preview?token=t&next=evil",
        ] {
            assert_eq!(route(target), Route::BadEntry, "{target}");
        }
        assert_eq!(route("/"), Route::Forward);
        assert_eq!(route("/__osdy_preview/x"), Route::Forward);
        assert_eq!(route("/__osdy_previews?token=t"), Route::Forward);
    }

    #[test]
    fn answers_close_their_connection() {
        assert_eq!(
            String::from_utf8(plain(
                403,
                "Forbidden",
                "Open this preview from Osdy Code Go"
            ))
            .unwrap(),
            "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain; charset=utf-8\r\n\
             Content-Length: 35\r\nConnection: close\r\n\r\nOpen this preview from Osdy Code Go"
        );
        assert_eq!(
            String::from_utf8(enter("osdy_preview_1", "s", "/app")).unwrap(),
            "HTTP/1.1 302 Found\r\nLocation: /app\r\n\
             Set-Cookie: osdy_preview_1=s; Path=/; HttpOnly; SameSite=Lax\r\n\
             Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        );
    }
}
