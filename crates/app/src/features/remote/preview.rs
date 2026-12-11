//! Preview proxies (docs/remote-protocol.md, Previews): one per dev-server
//! origin, on the bridge's Tailscale address, letting only a browser that
//! came in with a one-time token reach the loopback dev server. A thread
//! per admitted connection, like the bridge itself; all stop with the
//! bridge's listener or when a device is revoked, and one stops when its
//! origin leaves every agent's previews.

use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gentle_core::remote::previews::Origin;
use gentle_core::remote::protocol::ErrorCode;
use gentle_core::remote::proxy::{self, Admission, Body, MAX_HEAD, Route, Tickets};

use super::server::lock;
use crate::features::browser::manual::new_grant;

/// How long an idle read waits before looking at `stop` again.
const TICK: Duration = Duration::from_millis(200);
/// How long a browser may take to send a request head.
const REQUEST_WITHIN: Duration = Duration::from_secs(10);
/// How long a dev server may take to answer (a first compile can be slow),
/// and may then send nothing before the response is dropped.
const RESPONSE_WITHIN: Duration = Duration::from_secs(120);
/// How long a WebSocket may carry nothing either way before it is closed.
const TUNNEL_IDLE: Duration = Duration::from_secs(10 * 60);
/// How long a write may stall before the connection is dropped.
const WRITE_WITHIN: Duration = Duration::from_secs(10);
/// How long connecting to the loopback dev server may take.
const CONNECT_WITHIN: Duration = Duration::from_secs(2);

const NOT_RUNNING: &str = "The dev server is not running";

/// The bridge listener's proxies, by upstream origin.
pub struct Previews {
    ip: IpAddr,
    /// The bridge listener's: set, every proxy stops.
    stop: Arc<AtomicBool>,
    state: Mutex<PreviewState>,
    /// All proxies' connections, counted before each gets a thread.
    admission: Arc<Mutex<Admission>>,
}

#[derive(Default)]
struct PreviewState {
    proxies: HashMap<Origin, Arc<Proxy>>,
    live: HashSet<Origin>,
    generation: u64,
}

struct Proxy {
    /// `http://<ip>:<port>`, what the browser sees.
    origin: String,
    upstream: Origin,
    cookie: String,
    secret: String,
    tickets: Mutex<Tickets>,
    /// Set, the proxy stops listening and its connections end.
    closed: AtomicBool,
    connections: Mutex<Connections>,
}

#[derive(Default)]
struct Connections {
    next_id: u64,
    sockets: HashMap<u64, (TcpStream, Option<TcpStream>)>,
}

impl Proxy {
    fn close(&self) {
        let mut connections = lock(&self.connections);
        self.closed.store(true, Ordering::Relaxed);
        for (_, (client, upstream)) in connections.sockets.drain() {
            let _ = client.shutdown(Shutdown::Both);
            if let Some(upstream) = upstream {
                let _ = upstream.shutdown(Shutdown::Both);
            }
        }
        *lock(&self.tickets) = Tickets::default();
    }

    fn register(
        self: &Arc<Self>,
        client: &TcpStream,
        peer: IpAddr,
        admission: &Arc<Mutex<Admission>>,
    ) -> Option<Arc<Registered>> {
        let admitted = Admitted::new(admission, peer)?;
        let mut connections = lock(&self.connections);
        if self.closed.load(Ordering::Relaxed) {
            return None;
        }
        let id = connections.next_id;
        connections.next_id += 1;
        connections
            .sockets
            .insert(id, (client.try_clone().ok()?, None));
        Some(Arc::new(Registered {
            proxy: self.clone(),
            id,
            _admitted: admitted,
        }))
    }
}

/// The socket handles stay registered until both relay directions have left.
struct Registered {
    proxy: Arc<Proxy>,
    id: u64,
    _admitted: Admitted,
}

impl Registered {
    fn attach_upstream(&self, stream: &TcpStream) -> bool {
        let mut connections = lock(&self.proxy.connections);
        if let Some((_, upstream)) = connections.sockets.get_mut(&self.id)
            && let Ok(clone) = stream.try_clone()
        {
            *upstream = Some(clone);
            return true;
        }
        // Invalidation can happen during connect_timeout, before there is
        // an upstream socket to shut down. Never give that socket to a relay.
        let _ = stream.shutdown(Shutdown::Both);
        false
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        lock(&self.proxy.connections).sockets.remove(&self.id);
    }
}

impl Previews {
    /// Proxies listen on `ip` until `stop` is set.
    pub fn new(ip: IpAddr, stop: Arc<AtomicBool>) -> Self {
        Self {
            ip,
            stop,
            state: Default::default(),
            admission: Default::default(),
        }
    }

    /// A revocation invalidates every proxy and every pending open.
    pub fn close_all(&self) {
        lock(&self.state).close_all();
    }

    /// Stops the bridge and its previews without allowing them to reopen.
    pub fn stop(&self) {
        let mut state = lock(&self.state);
        self.stop.store(true, Ordering::Relaxed);
        state.close_all();
    }

    /// Stops the proxies of origins not in `live`, the agents' previews.
    pub fn retain(&self, live: HashSet<Origin>) {
        let mut state = lock(&self.state);
        let mut retired = !state.live.is_subset(&live);
        state.proxies.retain(|origin, proxy| {
            if live.contains(origin) {
                true
            } else {
                proxy.close();
                retired = true;
                false
            }
        });
        state.live = live;
        if retired {
            // An open may still be waiting on inventory and not yet know
            // its origin. Retry pending opens against the new list.
            state.generation += 1;
        }
    }

    pub fn begin_open(&self) -> PendingOpen<'_> {
        PendingOpen {
            previews: self,
            generation: lock(&self.state).generation,
        }
    }

    #[cfg(test)]
    pub fn open(&self, upstream: &Origin, path: &str) -> Result<String, (ErrorCode, String)> {
        self.begin_open().open(upstream, path)
    }
}

impl Drop for Previews {
    fn drop(&mut self) {
        self.stop();
    }
}

impl PreviewState {
    fn close_all(&mut self) {
        self.generation += 1;
        for (_, proxy) in self.proxies.drain() {
            proxy.close();
        }
    }
}

pub struct PendingOpen<'a> {
    previews: &'a Previews,
    generation: u64,
}

impl PendingOpen<'_> {
    /// Probe without the state lock, then publish the listener and ticket
    /// under that lock only if nothing invalidated the request in between.
    pub fn open(self, upstream: &Origin, path: &str) -> Result<String, (ErrorCode, String)> {
        let not_ready = |message: &str| (ErrorCode::NotReady, message.to_owned());
        let previews = self.previews;
        let reachable = connect(upstream, &previews.stop).is_some();
        let mut state = lock(&previews.state);
        if previews.stop.load(Ordering::Relaxed) || self.generation != state.generation {
            return Err(not_ready("The preview is no longer available"));
        }
        if !reachable {
            return Err(not_ready(NOT_RUNNING));
        }
        let token = new_grant().ok_or_else(|| not_ready("Could not make a preview link"))?;
        let proxy = match state.proxies.entry(upstream.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let proxy = start(previews.ip, upstream.clone(), previews.admission.clone())
                    .map_err(|error| not_ready(&format!("Could not start the preview: {error}")))?;
                entry.insert(proxy)
            }
        };
        lock(&proxy.tickets).issue(token.clone(), Instant::now());
        Ok(proxy::entry_url(&proxy.origin, &token, path))
    }
}

/// A connection [`Admission`] let in, released when its thread ends.
struct Admitted {
    admission: Arc<Mutex<Admission>>,
    peer: IpAddr,
}

impl Admitted {
    fn new(admission: &Arc<Mutex<Admission>>, peer: IpAddr) -> Option<Self> {
        lock(admission).admit(peer).then(|| Self {
            admission: admission.clone(),
            peer,
        })
    }
}

impl Drop for Admitted {
    fn drop(&mut self) {
        lock(&self.admission).release(self.peer);
    }
}

fn start(
    ip: IpAddr,
    upstream: Origin,
    admission: Arc<Mutex<Admission>>,
) -> std::io::Result<Arc<Proxy>> {
    let listener = TcpListener::bind(SocketAddr::new(ip, 0))?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let secret = new_grant().ok_or_else(|| std::io::Error::other("no system randomness"))?;
    let proxy = Arc::new(Proxy {
        origin: format!("http://{address}"),
        upstream,
        cookie: proxy::cookie_name(address.port()),
        secret,
        tickets: Default::default(),
        closed: AtomicBool::new(false),
        connections: Default::default(),
    });
    let serving = proxy.clone();
    std::thread::Builder::new()
        .name("remote-preview-accept".into())
        .spawn(move || {
            while !serving.closed.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        // Past the caps the connection closes here, threadless.
                        let Some(registered) = serving.register(&stream, peer.ip(), &admission)
                        else {
                            continue;
                        };
                        let _ = std::thread::Builder::new()
                            .name("remote-preview".into())
                            .spawn(move || serve(stream, &registered));
                    }
                    // `WouldBlock`: nobody is connecting; anything else is retried.
                    Err(_) => std::thread::sleep(TICK),
                }
            }
        })?;
    Ok(proxy)
}

/// The first loopback address of `origin` that takes a connection.
fn connect(origin: &Origin, halt: &AtomicBool) -> Option<TcpStream> {
    origin
        .addresses()
        .iter()
        .take_while(|_| !halt.load(Ordering::Relaxed))
        .find_map(|address| TcpStream::connect_timeout(address, CONNECT_WITHIN).ok())
}

/// A head and the bytes after it, read until its blank line.
fn read_head(
    stream: &mut TcpStream,
    stop: &AtomicBool,
    within: Duration,
) -> Result<(Vec<u8>, usize), Vec<u8>> {
    let started = Instant::now();
    let mut buffer = Vec::new();
    let mut chunk = [0; 8 * 1024];
    loop {
        if let Some(end) = proxy::head_end(&buffer) {
            return if end <= MAX_HEAD {
                Ok((buffer, end))
            } else {
                Err(buffer)
            };
        }
        if buffer.len() > MAX_HEAD || stop.load(Ordering::Relaxed) || started.elapsed() > within {
            return Err(buffer);
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(buffer),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error) if waiting(&error) => {}
            Err(_) => return Err(buffer),
        }
    }
}

fn waiting(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

fn prepare(stream: &TcpStream) -> bool {
    stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_read_timeout(Some(TICK)))
        .and_then(|()| stream.set_write_timeout(Some(WRITE_WITHIN)))
        .is_ok()
}

/// Sends `response` and closes.
fn answer(mut client: TcpStream, response: &[u8]) {
    let _ = client.write_all(response);
    finish(&client);
}

/// Closes after a response. What the browser still sends is read for a
/// moment first, and dropped: closing with unread bytes would reset the
/// connection and could lose the response.
fn finish(mut client: &TcpStream) {
    let _ = client.shutdown(Shutdown::Write);
    let until = Instant::now() + Duration::from_secs(1);
    let mut chunk = [0; 8 * 1024];
    while Instant::now() < until {
        match client.read(&mut chunk) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) if waiting(&error) => {}
            Err(_) => break,
        }
    }
}

fn serve(mut client: TcpStream, registered: &Arc<Registered>) {
    let proxy = &registered.proxy;
    let halt = &proxy.closed;
    if halt.load(Ordering::Relaxed) || !prepare(&client) {
        return;
    }
    let (buffer, end) = match read_head(&mut client, halt, REQUEST_WITHIN) {
        Ok(head) => head,
        Err(bytes) => return answer(client, &proxy::bad_request(&bytes)),
    };
    let bad = || proxy::bad_request(&buffer[..end]);
    let Some(mut head) = proxy::parse_request(&buffer[..end]) else {
        return answer(client, &bad());
    };
    match proxy::route(proxy::target(&head)) {
        Route::BadEntry => return answer(client, &bad()),
        Route::Entry { token, next } => {
            let response = if lock(&proxy.tickets).redeem(&token, Instant::now()) {
                proxy::enter(&proxy.cookie, &proxy.secret, &next)
            } else {
                proxy::entry_error(
                    403,
                    "Forbidden",
                    "This preview link expired or was already used. Open the preview again from Osdy Code Go.",
                )
            };
            return answer(client, &response);
        }
        Route::Forward => {}
    }
    if !proxy::has_cookie(&head, &proxy.cookie, &proxy.secret) {
        return answer(
            client,
            &proxy::plain(403, "Forbidden", "Open this preview from Osdy Code Go."),
        );
    }
    // The framing is settled before the dev server is dialed: one with two
    // readings could smuggle a second request past the checks above.
    let upgrade = proxy::is_upgrade(&head);
    let Some(body) = proxy::request_body(&head).filter(|body| !upgrade || body.is_done()) else {
        return answer(client, &bad());
    };
    if upgrade && !proxy::allowed_origin(&head, &proxy.origin) {
        return answer(
            client,
            &proxy::plain(
                403,
                "Forbidden",
                "Only the preview's own pages may connect.",
            ),
        );
    }
    let Some(mut upstream) = connect(&proxy.upstream, halt).filter(prepare) else {
        return answer(client, &proxy::plain(502, "Bad Gateway", NOT_RUNNING));
    };
    if !registered.attach_upstream(&upstream) {
        return;
    }
    proxy::rewrite_request(&mut head, &proxy.upstream, &proxy.origin);
    if upstream.write_all(&head.render()).is_err() {
        let _ = upstream.shutdown(Shutdown::Both);
        return answer(client, &proxy::plain(502, "Bad Gateway", NOT_RUNNING));
    }
    let after = &buffer[end..];
    if upgrade {
        tunnel(client, upstream, after, registered);
    } else {
        relay(client, upstream, after, body, registered);
    }
}

/// One request's body, and nothing after it, then the response; whatever
/// else the browser sends is dropped.
fn relay(
    mut client: TcpStream,
    mut upstream: TcpStream,
    after: &[u8],
    mut body: Body,
    registered: &Arc<Registered>,
) {
    let proxy = &registered.proxy;
    let sent = body
        .feed(after)
        .map(|taken| upstream.write_all(&after[..taken]).is_ok());
    if sent != Ok(true) {
        let _ = upstream.shutdown(Shutdown::Both);
        let response = if sent.is_err() {
            proxy::plain(400, "Bad Request", "Bad request")
        } else {
            proxy::plain(502, "Bad Gateway", NOT_RUNNING)
        };
        return answer(client, &response);
    }
    if !body.is_done() {
        // The rest of the body while the response comes: a dev server may
        // answer before reading it all.
        let (Ok(from), Ok(to)) = (client.try_clone(), upstream.try_clone()) else {
            let _ = upstream.shutdown(Shutdown::Both);
            return;
        };
        let sending = registered.clone();
        let _ = std::thread::Builder::new()
            .name("remote-preview-send".into())
            .spawn(move || send_body(&from, &to, body, &sending.proxy.closed));
    }
    if let Some((head, rest, _)) = respond(&mut upstream, proxy) {
        if client
            .write_all(&head)
            .and_then(|()| client.write_all(&rest))
            .is_ok()
        {
            pipe(
                &upstream,
                &client,
                &proxy.closed,
                RESPONSE_WITHIN,
                &Mutex::new(Instant::now()),
            );
        }
    } else {
        let _ = client.write_all(&proxy::plain(502, "Bad Gateway", NOT_RUNNING));
    }
    let _ = upstream.shutdown(Shutdown::Both);
    finish(&client);
}

/// An upgrade: the WebSocket's bytes (`early`, those that came with the
/// head, first) go both ways only once the dev server switched protocols
/// (`101`); any other answer is relayed and the connection closed.
fn tunnel(
    mut client: TcpStream,
    mut upstream: TcpStream,
    early: &[u8],
    registered: &Arc<Registered>,
) {
    let proxy = &registered.proxy;
    let Some((head, rest, status)) = respond(&mut upstream, proxy) else {
        let _ = upstream.shutdown(Shutdown::Both);
        return answer(client, &proxy::plain(502, "Bad Gateway", NOT_RUNNING));
    };
    let switched = status == 101;
    let sent = client
        .write_all(&head)
        .and_then(|()| client.write_all(&rest))
        .is_ok();
    if sent && !switched {
        pipe(
            &upstream,
            &client,
            &proxy.closed,
            RESPONSE_WITHIN,
            &Mutex::new(Instant::now()),
        );
    } else if sent
        && upstream.write_all(early).is_ok()
        && let (Ok(from), Ok(to)) = (client.try_clone(), upstream.try_clone())
    {
        let active = Arc::new(Mutex::new(Instant::now()));
        let (sending, sent_at) = (registered.clone(), active.clone());
        let _ = std::thread::Builder::new()
            .name("remote-preview-send".into())
            .spawn(move || {
                pipe(&from, &to, &sending.proxy.closed, TUNNEL_IDLE, &sent_at);
                let _ = from.shutdown(Shutdown::Both);
                let _ = to.shutdown(Shutdown::Both);
            });
        pipe(&upstream, &client, &proxy.closed, TUNNEL_IDLE, &active);
    }
    let _ = upstream.shutdown(Shutdown::Both);
    if switched {
        let _ = client.shutdown(Shutdown::Both);
    } else {
        finish(&client);
    }
}

/// The dev server's response head, rewritten for the browser, the bytes
/// that came after it, and its status.
fn respond(upstream: &mut TcpStream, proxy: &Proxy) -> Option<(Vec<u8>, Vec<u8>, u16)> {
    let (buffer, end) = read_head(upstream, &proxy.closed, RESPONSE_WITHIN).ok()?;
    let (mut head, status) = proxy::parse_response(&buffer[..end])?;
    proxy::rewrite_response(&mut head, status, &proxy.upstream, &proxy.origin);
    Some((head.render(), buffer[end..].to_vec(), status))
}

/// Copies what is left of `body` from `from` to `to`, and nothing after
/// it. A bad chunk, or nothing for [`RESPONSE_WITHIN`], ends both.
fn send_body(mut from: &TcpStream, mut to: &TcpStream, mut body: Body, halt: &AtomicBool) {
    let mut chunk = [0; 16 * 1024];
    let mut active = Instant::now();
    while !body.is_done() && !halt.load(Ordering::Relaxed) {
        match from.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                active = Instant::now();
                let Ok(taken) = body.feed(&chunk[..read]) else {
                    break;
                };
                if to.write_all(&chunk[..taken]).is_err() {
                    return;
                }
            }
            Err(error) if waiting(&error) && active.elapsed() < RESPONSE_WITHIN => {}
            Err(_) => break,
        }
    }
    if !body.is_done() {
        let _ = from.shutdown(Shutdown::Both);
        let _ = to.shutdown(Shutdown::Both);
    }
}

/// Copies `from` to `to` until either closes, `halt` is set, or no bytes
/// went for `idle` (`active` is when they last did, shared by both
/// directions of a WebSocket).
fn pipe(
    mut from: &TcpStream,
    mut to: &TcpStream,
    halt: &AtomicBool,
    idle: Duration,
    active: &Mutex<Instant>,
) {
    let mut chunk = [0; 16 * 1024];
    while !halt.load(Ordering::Relaxed) {
        match from.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                *lock(active) = Instant::now();
                if to.write_all(&chunk[..read]).is_err() {
                    break;
                }
            }
            Err(error) if waiting(&error) && lock(active).elapsed() < idle => {}
            Err(_) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::sync::mpsc;

    use super::*;

    /// A dev server on 127.0.0.1: each connection's head goes to `heads`;
    /// a WebSocket upgrade gets `101` and an echo, anything else a redirect
    /// to its own origin.
    fn dev_server() -> (Origin, mpsc::Receiver<String>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (heads, received) = mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let heads = heads.clone();
                std::thread::spawn(move || {
                    stream.set_read_timeout(Some(TICK)).unwrap();
                    let never = AtomicBool::new(false);
                    let Ok((buffer, end)) = read_head(&mut stream, &never, REQUEST_WITHIN) else {
                        return; // `open`'s liveness probe sends nothing.
                    };
                    let head = String::from_utf8(buffer[..end].to_vec()).unwrap();
                    let upgrade = head.contains("Upgrade: websocket");
                    let _ = heads.send(head);
                    if upgrade {
                        // The echo stays open until the proxy closes it.
                        stream.set_read_timeout(None).unwrap();
                        stream
                            .write_all(b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n")
                            .unwrap();
                        let mut chunk = [0; 64];
                        while let Ok(read) = stream.read(&mut chunk) {
                            if read == 0 || stream.write_all(&chunk[..read]).is_err() {
                                break;
                            }
                        }
                    } else {
                        let _ = stream.write_all(
                            format!(
                                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/next\r\n\
                                 Content-Length: 2\r\nConnection: keep-alive\r\n\r\nok"
                            )
                            .as_bytes(),
                        );
                    }
                });
            }
        });
        let origin = Origin::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        (origin, received)
    }

    /// A dev server that records everything each connection sends (an
    /// empty string for `open`'s probe) and, once it is quiet for a moment,
    /// answers `200 ok`.
    fn recorder() -> (Origin, mpsc::Receiver<String>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sent, received) = mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let sent = sent.clone();
                std::thread::spawn(move || {
                    stream
                        .set_read_timeout(Some(Duration::from_millis(300)))
                        .unwrap();
                    let (mut bytes, mut chunk) = (Vec::new(), [0; 1024]);
                    while let Ok(read) = stream.read(&mut chunk) {
                        if read == 0 {
                            break;
                        }
                        bytes.extend_from_slice(&chunk[..read]);
                    }
                    if !bytes.is_empty() {
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                    }
                    let _ = sent.send(String::from_utf8_lossy(&bytes).into_owned());
                });
            }
        });
        let origin = Origin::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        (origin, received)
    }

    /// The next request a [`recorder`] received.
    fn next_request(received: &mpsc::Receiver<String>) -> String {
        loop {
            let request = received.recv_timeout(Duration::from_secs(5)).unwrap();
            if !request.is_empty() {
                return request;
            }
        }
    }

    /// A proxy for `upstream` and its cookie, after `open`'s probe reached
    /// the dev server.
    fn entered(
        previews: &Previews,
        upstream: &Origin,
        received: &mpsc::Receiver<String>,
    ) -> (String, String) {
        let (proxy, target) = split(&previews.open(upstream, "/").unwrap());
        assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), "");
        let entered = get(&proxy, &target, "");
        let cookie = entered
            .lines()
            .find_map(|line| line.strip_prefix("Set-Cookie: "))
            .and_then(|cookie| cookie.split(';').next())
            .unwrap()
            .to_owned();
        (proxy, cookie)
    }

    #[test]
    fn ambiguous_or_unsupported_requests_get_400_before_the_dev_server_is_dialed() {
        let (upstream, received) = recorder();
        let (previews, _stop) = previews();
        let (proxy, cookie) = entered(&previews, &upstream, &received);
        for headers in [
            "Content-Length: 5\r\nContent-Length: 5\r\n",
            "Content-Length: 5\r\nContent-Length: 6\r\n",
            "Transfer-Encoding: chunked\r\nContent-Length: 5\r\n",
            "Transfer-Encoding: gzip\r\n",
            "Transfer-Encoding: gzip, chunked\r\n",
        ] {
            let response = exchange(
                &proxy,
                &format!("POST / HTTP/1.1\r\nCookie: {cookie}\r\n{headers}\r\nhello"),
            );
            assert!(
                response.starts_with("HTTP/1.1 400 Bad Request\r\n"),
                "{headers:?}: {response}"
            );
        }
        for version in ["HTTP/1.2", "HTTP/1.10", "HTTP/2"] {
            let response = exchange(
                &proxy,
                &format!("GET / {version}\r\nCookie: {cookie}\r\n\r\n"),
            );
            assert!(
                response.starts_with("HTTP/1.1 400 Bad Request\r\n"),
                "{version}: {response}"
            );
        }
        // Not even a connection reached the dev server.
        assert!(received.recv_timeout(Duration::from_millis(500)).is_err());
    }

    #[test]
    fn nothing_after_a_requests_body_reaches_the_dev_server() {
        let (upstream, received) = recorder();
        let (previews, _stop) = previews();
        let (proxy, cookie) = entered(&previews, &upstream, &received);
        let host = upstream.authority();
        for (framing, body) in [
            ("", ""),
            ("Content-Length: 5\r\n", "hello"),
            (
                "Transfer-Encoding: chunked\r\n",
                "5\r\nhello\r\n0\r\nX-Trailer: t\r\n\r\n",
            ),
        ] {
            let response = exchange(
                &proxy,
                &format!(
                    "POST /a HTTP/1.1\r\nCookie: {cookie}\r\n{framing}\r\n{body}\
                     GET /b HTTP/1.1\r\nCookie: {cookie}\r\n\r\n"
                ),
            );
            assert_eq!(
                response,
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
            );
            assert_eq!(
                next_request(&received),
                format!(
                    "POST /a HTTP/1.1\r\n{framing}Host: {host}\r\nConnection: close\r\n\r\n{body}"
                )
            );
        }
    }

    #[test]
    fn an_upgrade_the_dev_server_refuses_is_answered_and_closed() {
        let (upstream, received) = recorder();
        let (previews, _stop) = previews();
        let (proxy, cookie) = entered(&previews, &upstream, &received);
        // The bytes after the head would be the WebSocket's: never sent
        // without a `101`.
        let response = exchange(
            &proxy,
            &format!(
                "GET /hmr HTTP/1.1\r\n{UPGRADE}Cookie: {cookie}\r\nOrigin: http://{proxy}\r\n\r\nping"
            ),
        );
        assert_eq!(
            response,
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
        );
        let request = next_request(&received);
        assert!(request.starts_with("GET /hmr HTTP/1.1\r\n"), "{request}");
        assert!(request.ends_with("\r\n\r\n"), "{request}");
    }

    #[test]
    fn a_websocket_from_another_origin_is_forbidden() {
        let (upstream, received) = recorder();
        let (previews, _stop) = previews();
        let (proxy, cookie) = entered(&previews, &upstream, &received);
        for origin in ["http://evil.com", "null", "http://localhost:5173"] {
            let response = get(
                &proxy,
                "/hmr",
                &format!("{UPGRADE}Cookie: {cookie}\r\nOrigin: {origin}\r\n"),
            );
            assert!(
                response.starts_with("HTTP/1.1 403 Forbidden\r\n"),
                "{origin}: {response}"
            );
        }
        assert!(received.recv_timeout(Duration::from_millis(500)).is_err());
    }

    #[test]
    fn connections_past_a_peers_cap_close_at_once() {
        let (upstream, _received) = recorder();
        let (previews, _stop) = previews();
        let (proxy, _) = split(&previews.open(&upstream, "/").unwrap());
        // Connections that send nothing hold their slot.
        let held: Vec<_> = (0..proxy::MAX_PER_PEER)
            .map(|_| TcpStream::connect(&proxy).unwrap())
            .collect();
        let mut extra = TcpStream::connect(&proxy).unwrap();
        extra
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let closed = match extra.read(&mut [0; 64]) {
            Ok(read) => read == 0,
            Err(error) => !waiting(&error),
        };
        assert!(closed, "the connection past the cap stays open");
        drop(held);
        let answered = || {
            let mut stream = TcpStream::connect(&proxy).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut response = String::new();
            stream.write_all(b"GET / HTTP/1.1\r\n\r\n").is_ok()
                && stream.read_to_string(&mut response).is_ok()
                && response.starts_with("HTTP/1.1 403 Forbidden\r\n")
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !answered() {
            assert!(Instant::now() < deadline, "no slot came free");
            std::thread::sleep(TICK);
        }
    }

    /// Waits until nothing listens at `proxy`.
    fn assert_stops_listening(proxy: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(proxy).is_ok() {
            assert!(Instant::now() < deadline, "the proxy still listens");
            std::thread::sleep(TICK);
        }
    }

    #[test]
    fn closing_all_ends_the_proxies_their_cookies_and_their_websockets() {
        let (upstream, _heads) = dev_server();
        let (previews, _stop) = previews();
        let (proxy, target) = split(&previews.open(&upstream, "/").unwrap());
        let entered = get(&proxy, &target, "");
        let cookie = entered
            .lines()
            .find_map(|line| line.strip_prefix("Set-Cookie: "))
            .and_then(|cookie| cookie.split(';').next())
            .unwrap()
            .to_owned();
        let mut socket = TcpStream::connect(&proxy).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        socket
            .write_all(format!("GET /hmr HTTP/1.1\r\n{UPGRADE}Cookie: {cookie}\r\n\r\n").as_bytes())
            .unwrap();
        let mut head = vec![0; "HTTP/1.1 101 ".len()];
        socket.read_exact(&mut head).unwrap();
        assert_eq!(head, b"HTTP/1.1 101 ");

        previews.close_all();
        // The WebSocket ends, and the proxy with it.
        let mut rest = Vec::new();
        let ended = match socket.read_to_end(&mut rest) {
            Ok(_) => true,
            Err(error) => !waiting(&error),
        };
        assert!(ended, "the WebSocket is still open");
        assert_stops_listening(&proxy);
        // A new link gets a new proxy, where the old cookie doesn't work.
        let (again, _) = split(&previews.open(&upstream, "/").unwrap());
        let old = cookie.split_once('=').unwrap().1;
        let port = again.rsplit(':').next().unwrap();
        assert!(
            get(
                &again,
                "/",
                &format!("Cookie: osdy_preview_{port}={old}\r\n")
            )
            .starts_with("HTTP/1.1 403 Forbidden\r\n")
        );
    }

    #[test]
    fn a_proxy_retires_when_its_origin_leaves_the_previews() {
        let (kept, _) = dev_server();
        let (gone, _) = dev_server();
        let (previews, _stop) = previews();
        let (retired, _) = split(&previews.open(&gone, "/").unwrap());
        let (proxy, target) = split(&previews.open(&kept, "/").unwrap());
        previews.retain(HashSet::from([kept]));
        assert_stops_listening(&retired);
        assert!(get(&proxy, &target, "").starts_with("HTTP/1.1 302 Found\r\n"));
    }

    #[test]
    fn a_quiet_relay_ends_after_its_idle_time() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let _quiet = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (from, _) = listener.accept().unwrap();
        let _other = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (to, _) = listener.accept().unwrap();
        assert!(prepare(&from));
        let started = Instant::now();
        let never = AtomicBool::new(false);
        pipe(
            &from,
            &to,
            &never,
            Duration::from_millis(300),
            &Mutex::new(Instant::now()),
        );
        let took = started.elapsed();
        assert!(
            took >= Duration::from_millis(300) && took < Duration::from_secs(3),
            "{took:?}"
        );
    }

    fn previews() -> (Previews, Arc<AtomicBool>) {
        let stop = Arc::new(AtomicBool::new(false));
        (
            Previews::new(Ipv4Addr::LOCALHOST.into(), stop.clone()),
            stop,
        )
    }

    /// The proxy's origin and the link's target.
    fn split(url: &str) -> (String, String) {
        let rest = url.strip_prefix("http://").unwrap();
        let at = rest.find('/').unwrap();
        (rest[..at].to_owned(), rest[at..].to_owned())
    }

    /// Everything the proxy answers until it closes.
    fn exchange(proxy: &str, request: &str) -> String {
        let mut stream = TcpStream::connect(proxy).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    fn get(proxy: &str, target: &str, headers: &str) -> String {
        exchange(
            proxy,
            &format!("GET {target} HTTP/1.1\r\nHost: {proxy}\r\n{headers}\r\n"),
        )
    }

    const UPGRADE: &str = "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: k\r\n";

    #[test]
    fn a_link_lets_in_one_browser_which_reaches_the_dev_server() {
        let (upstream, heads) = dev_server();
        let (previews, _stop) = previews();
        let url = previews.open(&upstream, "/app?x=1").unwrap();
        let (proxy, target) = split(&url);
        assert!(target.starts_with("/__osdy_preview?token="), "{target}");
        assert!(target.ends_with("&next=%2Fapp%3Fx%3D1"), "{target}");
        let port = proxy.rsplit(':').next().unwrap();
        let forbidden = "HTTP/1.1 403 Forbidden\r\n";

        // Without the cookie nothing reaches the dev server.
        assert!(get(&proxy, "/", "").starts_with(forbidden));
        assert!(get(&proxy, "/hmr", UPGRADE).starts_with(forbidden));
        assert!(
            get(
                &proxy,
                "/",
                &format!("Cookie: osdy_preview_{port}=guess\r\n")
            )
            .starts_with(forbidden)
        );
        assert!(heads.try_recv().is_err());

        // The link sets the cookie and goes to `next`, once.
        let entered = get(&proxy, &target, "");
        assert!(
            entered.starts_with("HTTP/1.1 302 Found\r\nLocation: /app?x=1\r\n"),
            "{entered}"
        );
        let cookie = entered
            .lines()
            .find_map(|line| line.strip_prefix("Set-Cookie: "))
            .and_then(|cookie| cookie.split(';').next())
            .unwrap()
            .to_owned();
        assert!(cookie.starts_with(&format!("osdy_preview_{port}=")));
        assert!(entered.contains("; Path=/; HttpOnly; SameSite=Lax\r\n"));
        assert!(entered.contains("\r\nCache-Control: no-store\r\n"));
        assert!(entered.contains("\r\nReferrer-Policy: no-referrer\r\n"));
        assert!(
            get(&proxy, &target, "").starts_with(forbidden),
            "single use"
        );

        // With it, requests reach the dev server as its own.
        let response = get(
            &proxy,
            "/page",
            &format!("Cookie: theme=dark; {cookie}\r\nOrigin: http://{proxy}\r\n"),
        );
        let head = heads.recv_timeout(Duration::from_secs(5)).unwrap();
        let upstream_host = upstream.authority();
        assert_eq!(
            head,
            format!(
                "GET /page HTTP/1.1\r\nCookie: theme=dark\r\nOrigin: http://{upstream_host}\r\n\
                 Host: {upstream_host}\r\nConnection: close\r\n\r\n"
            )
        );
        assert_eq!(
            response,
            format!(
                "HTTP/1.1 302 Found\r\nLocation: http://{proxy}/next\r\nContent-Length: 2\r\n\
                 Connection: close\r\n\r\nok"
            )
        );

        // A WebSocket upgrade with the cookie stays open both ways.
        let mut socket = TcpStream::connect(&proxy).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        socket
            .write_all(format!("GET /hmr HTTP/1.1\r\n{UPGRADE}Cookie: {cookie}\r\n\r\n").as_bytes())
            .unwrap();
        let switched =
            "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n";
        let mut received = vec![0; switched.len()];
        socket.read_exact(&mut received).unwrap();
        assert_eq!(String::from_utf8(received).unwrap(), switched);
        let head = heads.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            head.contains("Connection: Upgrade\r\n") && !head.contains("close"),
            "{head}"
        );
        socket.write_all(b"ping").unwrap();
        let mut echo = [0; 4];
        socket.read_exact(&mut echo).unwrap();
        assert_eq!(&echo, b"ping");
    }

    #[test]
    fn bad_requests_and_links_get_400_and_a_link_is_per_open() {
        let (upstream, _heads) = dev_server();
        let (previews, _stop) = previews();
        let first = previews.open(&upstream, "/").unwrap();
        let second = previews.open(&upstream, "/").unwrap();
        let (proxy, target) = split(&first);
        // One proxy per origin, a new token per open.
        assert_eq!(split(&second).0, proxy);
        assert_ne!(split(&second).1, target);
        let bad = "HTTP/1.1 400 Bad Request\r\n";
        assert!(exchange(&proxy, "GET http://evil.com/ HTTP/1.1\r\n\r\n").starts_with(bad));
        assert!(exchange(&proxy, "nonsense\r\n\r\n").starts_with(bad));
        let token = target.split('&').next().unwrap();
        assert!(get(&proxy, &format!("{token}&next=%2F%2Fevil.com"), "").starts_with(bad));
        let oversized = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(2 * MAX_HEAD));
        assert!(exchange(&proxy, &oversized).starts_with(bad));
        // The bad `next` didn't spend the token.
        assert!(get(&proxy, &target, "").starts_with("HTTP/1.1 302 Found\r\n"));
    }

    #[test]
    fn invalidation_prevents_in_flight_opens_from_publishing() {
        let (upstream, _) = dev_server();
        let live = || HashSet::from([upstream.clone()]);
        let (previews, _) = previews();
        let pending = previews.begin_open();
        previews.close_all();
        assert!(matches!(
            pending.open(&upstream, "/"),
            Err((ErrorCode::NotReady, _))
        ));

        previews.retain(live());
        let pending = previews.begin_open();
        previews.retain(HashSet::new());
        assert!(matches!(
            pending.open(&upstream, "/"),
            Err((ErrorCode::NotReady, _))
        ));

        previews.retain(live());
        let (proxy, target) = split(&previews.open(&upstream, "/").unwrap());
        assert!(get(&proxy, &target, "").starts_with("HTTP/1.1 302 Found\r\n"));
        let pending = previews.begin_open();
        previews.stop();
        assert!(matches!(
            pending.open(&upstream, "/"),
            Err((ErrorCode::NotReady, _))
        ));
        assert_stops_listening(&proxy);
    }

    #[test]
    fn invalidation_shuts_both_sockets_and_refuses_a_late_upstream() {
        let pair = || {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (socket, _) = listener.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            (socket, peer)
        };
        for invalidate in [Previews::close_all, Previews::stop, |p: &Previews| {
            p.retain(HashSet::new())
        }] {
            let (origin, _) = dev_server();
            let (previews, _) = previews();
            previews.open(&origin, "/").unwrap();
            let proxy = lock(&previews.state).proxies[&origin].clone();
            let (client, mut browser) = pair();
            let (upstream, mut dev) = pair();
            let registered = proxy
                .register(
                    &client,
                    IpAddr::from(Ipv4Addr::LOCALHOST),
                    &previews.admission,
                )
                .unwrap();
            assert!(registered.attach_upstream(&upstream));
            let (pending, mut pending_browser) = pair();
            let registered_pending = proxy
                .register(
                    &pending,
                    IpAddr::from(Ipv4Addr::LOCALHOST),
                    &previews.admission,
                )
                .unwrap();
            invalidate(&previews);
            // These socket handles are still alive: only shutdown can wake the peers.
            let (late, mut late_dev) = pair();
            assert!(!registered_pending.attach_upstream(&late));
            for peer in [&mut browser, &mut dev, &mut pending_browser, &mut late_dev] {
                assert_eq!(peer.read(&mut [0]).unwrap(), 0);
            }
        }
    }

    #[test]
    fn entry_errors_have_the_same_privacy_headers_as_the_redirect() {
        let (upstream, _) = dev_server();
        let (previews, _) = previews();
        let (proxy, target) = split(&previews.open(&upstream, "/").unwrap());
        for (request, status) in [
            (get(&proxy, proxy::ENTRY_PATH, ""), "400 Bad Request"),
            (
                get(&proxy, "/__osdy_preview?token=example&next=%2F", ""),
                "403 Forbidden",
            ),
            (
                exchange(&proxy, "GET /__osdy_preview HTTP/1.2\r\n\r\n"),
                "400 Bad Request",
            ),
            (
                exchange(
                    &proxy,
                    &format!(
                        "GET /__osdy_preview HTTP/1.1\r\nX: {}\r\n\r\n",
                        "a".repeat(MAX_HEAD)
                    ),
                ),
                "400 Bad Request",
            ),
        ] {
            assert!(request.starts_with(&format!("HTTP/1.1 {status}\r\n")));
            assert!(request.contains("\r\nCache-Control: no-store\r\n"));
            assert!(request.contains("\r\nReferrer-Policy: no-referrer\r\n"));
            assert!(!request.contains("Set-Cookie:"));
        }
        assert!(get(&proxy, &target, "").starts_with("HTTP/1.1 302 Found\r\n"));
    }

    #[test]
    fn a_stopped_dev_server_is_not_ready_and_stopping_closes_the_proxies() {
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let (previews, _) = previews();
        let gone = Origin::parse(&format!("http://127.0.0.1:{port}")).unwrap();
        assert_eq!(
            previews.open(&gone, "/"),
            Err((ErrorCode::NotReady, NOT_RUNNING.to_owned()))
        );

        let (upstream, _heads) = dev_server();
        let (proxy, _) = split(&previews.open(&upstream, "/").unwrap());
        previews.stop();
        assert_stops_listening(&proxy);
        assert!(matches!(
            previews.open(&upstream, "/"),
            Err((ErrorCode::NotReady, _))
        ));
    }
}
