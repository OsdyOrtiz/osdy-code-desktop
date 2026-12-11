//! Preview proxies (docs/remote-protocol.md, Previews): one per dev-server
//! origin, on the bridge's Tailscale address, letting only a browser that
//! came in with a one-time token reach the loopback dev server. A thread
//! per connection, like the bridge itself; all stop with the bridge's
//! listener.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gentle_core::remote::previews::Origin;
use gentle_core::remote::protocol::ErrorCode;
use gentle_core::remote::proxy::{self, MAX_HEAD, Route, Tickets};

use super::server::{lock, now_ms};
use crate::features::browser::manual::new_grant;

/// How long an idle read waits before looking at `stop` again.
const TICK: Duration = Duration::from_millis(200);
/// How long a browser may take to send a request head.
const REQUEST_WITHIN: Duration = Duration::from_secs(10);
/// How long a dev server may take to answer (a first compile can be slow).
const RESPONSE_WITHIN: Duration = Duration::from_secs(120);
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
    proxies: Mutex<HashMap<Origin, Arc<Proxy>>>,
}

struct Proxy {
    /// `http://<ip>:<port>`, what the browser sees.
    origin: String,
    upstream: Origin,
    cookie: String,
    secret: String,
    tickets: Mutex<Tickets>,
}

impl Previews {
    /// Proxies listen on `ip` until `stop` is set.
    pub fn new(ip: IpAddr, stop: Arc<AtomicBool>) -> Self {
        Self {
            ip,
            stop,
            proxies: Default::default(),
        }
    }

    /// `open_preview`'s link to `path` on `upstream`, through its proxy,
    /// started when it has none.
    pub fn open(&self, upstream: &Origin, path: &str) -> Result<String, (ErrorCode, String)> {
        let not_ready = |message: &str| (ErrorCode::NotReady, message.to_owned());
        if connect(upstream).is_none() {
            return Err(not_ready(NOT_RUNNING));
        }
        let proxy = {
            let mut proxies = lock(&self.proxies);
            match proxies.get(upstream) {
                Some(proxy) => proxy.clone(),
                None => {
                    let proxy =
                        start(self.ip, upstream.clone(), self.stop.clone()).map_err(|error| {
                            not_ready(&format!("Could not start the preview: {error}"))
                        })?;
                    proxies.insert(upstream.clone(), proxy.clone());
                    proxy
                }
            }
        };
        let token = new_grant().ok_or_else(|| not_ready("Could not make a preview link"))?;
        lock(&proxy.tickets).issue(token.clone(), now_ms());
        Ok(proxy::entry_url(&proxy.origin, &token, path))
    }
}

fn start(ip: IpAddr, upstream: Origin, stop: Arc<AtomicBool>) -> std::io::Result<Arc<Proxy>> {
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
    });
    let serving = proxy.clone();
    std::thread::Builder::new()
        .name("remote-preview-accept".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let (proxy, stop) = (serving.clone(), stop.clone());
                        let _ = std::thread::Builder::new()
                            .name("remote-preview".into())
                            .spawn(move || serve(stream, &proxy, &stop));
                    }
                    // `WouldBlock`: nobody is connecting; anything else is retried.
                    Err(_) => std::thread::sleep(TICK),
                }
            }
        })?;
    Ok(proxy)
}

/// The first loopback address of `origin` that takes a connection.
fn connect(origin: &Origin) -> Option<TcpStream> {
    origin
        .addresses()
        .iter()
        .find_map(|address| TcpStream::connect_timeout(address, CONNECT_WITHIN).ok())
}

/// A head and the bytes after it, read until its blank line.
fn read_head(
    stream: &mut TcpStream,
    stop: &AtomicBool,
    within: Duration,
) -> Result<(Vec<u8>, usize), ()> {
    let started = Instant::now();
    let mut buffer = Vec::new();
    let mut chunk = [0; 8 * 1024];
    loop {
        if let Some(end) = proxy::head_end(&buffer) {
            return (end <= MAX_HEAD).then_some((buffer, end)).ok_or(());
        }
        if buffer.len() > MAX_HEAD || stop.load(Ordering::Relaxed) || started.elapsed() > within {
            return Err(());
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(()),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error) if waiting(&error) => {}
            Err(_) => return Err(()),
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

/// Sends `response` and closes. What the browser still sends is read for a
/// moment first: closing with unread bytes would reset the connection and
/// could lose the response.
fn answer(mut client: TcpStream, response: &[u8]) {
    let _ = client.write_all(response);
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

fn serve(mut client: TcpStream, proxy: &Proxy, stop: &Arc<AtomicBool>) {
    if !prepare(&client) {
        return;
    }
    let bad = || proxy::plain(400, "Bad Request", "Bad request");
    let Ok((buffer, end)) = read_head(&mut client, stop, REQUEST_WITHIN) else {
        return answer(client, &bad());
    };
    let Some(mut head) = proxy::parse_request(&buffer[..end]) else {
        return answer(client, &bad());
    };
    match proxy::route(proxy::target(&head)) {
        Route::BadEntry => return answer(client, &bad()),
        Route::Entry { token, next } => {
            let response = if lock(&proxy.tickets).redeem(&token, now_ms()) {
                proxy::enter(&proxy.cookie, &proxy.secret, &next)
            } else {
                proxy::plain(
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
    let Some(mut upstream) = connect(&proxy.upstream).filter(prepare) else {
        return answer(client, &proxy::plain(502, "Bad Gateway", NOT_RUNNING));
    };
    proxy::rewrite_request(&mut head, &proxy.upstream, &proxy.origin);
    if upstream
        .write_all(&head.render())
        .and_then(|()| upstream.write_all(&buffer[end..]))
        .is_err()
    {
        return answer(client, &proxy::plain(502, "Bad Gateway", NOT_RUNNING));
    }
    // The request's body (or the WebSocket's frames) while the response comes.
    let Ok(to_upstream) = upstream.try_clone() else {
        return;
    };
    let (from_client, sending) = (client.try_clone(), stop.clone());
    let _ = std::thread::Builder::new()
        .name("remote-preview-send".into())
        .spawn(move || {
            if let Ok(from_client) = from_client {
                pipe(&from_client, &to_upstream, &sending);
            }
            let _ = to_upstream.shutdown(Shutdown::Write);
        });
    let response = read_head(&mut upstream, stop, RESPONSE_WITHIN)
        .ok()
        .and_then(|(buffer, end)| {
            let (head, status) = proxy::parse_response(&buffer[..end])?;
            Some((head, status, buffer, end))
        });
    match response {
        Some((mut head, status, buffer, end)) => {
            proxy::rewrite_response(&mut head, status, &proxy.upstream, &proxy.origin);
            if client
                .write_all(&head.render())
                .and_then(|()| client.write_all(&buffer[end..]))
                .is_ok()
            {
                pipe(&upstream, &client, stop);
            }
        }
        None => {
            let _ = client.write_all(&proxy::plain(502, "Bad Gateway", NOT_RUNNING));
        }
    }
    let _ = client.shutdown(Shutdown::Both);
    let _ = upstream.shutdown(Shutdown::Both);
}

/// Copies `from` to `to` until either closes or `stop` is set.
fn pipe(mut from: &TcpStream, mut to: &TcpStream, stop: &AtomicBool) {
    let mut chunk = [0; 16 * 1024];
    while !stop.load(Ordering::Relaxed) {
        match from.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                if to.write_all(&chunk[..read]).is_err() {
                    break;
                }
            }
            Err(error) if waiting(&error) => {}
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
    fn a_stopped_dev_server_is_not_ready_and_stopping_closes_the_proxies() {
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let (previews, stop) = previews();
        let gone = Origin::parse(&format!("http://127.0.0.1:{port}")).unwrap();
        assert_eq!(
            previews.open(&gone, "/"),
            Err((ErrorCode::NotReady, NOT_RUNNING.to_owned()))
        );

        let (upstream, _heads) = dev_server();
        let (proxy, _) = split(&previews.open(&upstream, "/").unwrap());
        stop.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(&proxy).is_ok() {
            assert!(Instant::now() < deadline, "the proxy still listens");
            std::thread::sleep(TICK);
        }
    }
}
