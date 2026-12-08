//! The bridge's WebSocket server: one thread accepts, one thread per phone.
//! A connection must say `hello` with a paired device's token (or `pair`)
//! within 10 seconds; the desktop pings every 20 seconds and drops a phone
//! it hasn't heard from in 40. Dropping the [`Server`] closes everything;
//! a phone that stops reading is dropped once a write stalls 10 seconds.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gentle_core::remote::devices::Device;
use gentle_core::remote::pairing::{CODE_LIFETIME_MS, Pairing};
use gentle_core::remote::protocol::{
    self, Desktop, DeviceInfo, DeviceRef, ErrorCode, Method, Paired, Request, VERSION, Welcome,
    close,
};
use serde_json::json;
use tungstenite::handshake::server::{ErrorResponse, Request as Upgrade, Response};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::{HandshakeError, Message, WebSocket};

const PATH: &str = "/v1";
const HELLO_WITHIN: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(20);
const SILENT_FOR: Duration = Duration::from_secs(40);
/// How long a frame may take to reach a phone before it is dropped.
const WRITE_WITHIN: Duration = Duration::from_secs(10);
/// How long a thread waits before looking at the stop flag again.
const TICK: Duration = Duration::from_millis(200);
/// Give workers a chance to send a close frame before cutting off the TCP stream.
const GRACE: Duration = Duration::from_secs(2);
const MAX_FRAME: usize = 1 << 20;

/// What a connection needs to recognize a phone.
#[derive(Clone)]
pub struct Identity {
    /// `remote-devices.json`, read at every `hello` so a revoked device is
    /// refused at once; `None` (no data folder): no device is paired.
    pub devices: Option<PathBuf>,
    pub desktop: Desktop,
    pub shared: Arc<Shared>,
}

/// What the bridge's screen and its connections share.
pub struct Shared {
    /// The open pairing QR's code; `None` while no QR is open.
    pub pairing: Mutex<Option<Pairing>>,
    /// Where `pair` asks the computer's user to allow a phone.
    pub asks: async_channel::Sender<Ask>,
    /// Told after a phone is saved, so the screen lists it.
    pub paired: async_channel::Sender<()>,
    /// Devices revoked while the app runs: their connections close `4001`.
    pub revoked: Mutex<HashSet<String>>,
}

/// A phone with the QR's code waiting for the user to allow it. Dropping
/// it unanswered refuses the phone.
pub struct Ask {
    /// The code of the QR the phone scanned: an ask from a QR that has
    /// since closed is refused.
    pub code: String,
    pub device: DeviceInfo,
    pub answer: mpsc::Sender<bool>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Milliseconds since the Unix epoch, the clock pairing codes use.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

type Connections = Arc<Mutex<HashMap<u64, Conn>>>;

struct Conn {
    stream: TcpStream,
    device: Option<String>,
    doomed_since: Option<Instant>,
}

struct Registration<'a> {
    connections: &'a Connections,
    id: u64,
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        lock(self.connections).remove(&self.id);
    }
}

pub struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Server {
    /// Listen on `address` (port 0: one the system picks).
    pub fn start(address: SocketAddr, identity: Identity) -> std::io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::Builder::new()
            .name("remote-accept".into())
            .spawn(move || accept(listener, &identity, &flag, Default::default()))?;
        Ok(Self { address, stop })
    }

    /// Where it listens, with the port the system picked.
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The SHA-256 of a device token, lowercase hex: what `remote-devices.json`
/// keeps instead of the token.
pub fn token_hash(token: &str) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn accept(
    listener: TcpListener,
    identity: &Identity,
    stop: &Arc<AtomicBool>,
    connections: Connections,
) {
    let mut next_id = 0;
    while !stop.load(Ordering::Relaxed) {
        {
            let revoked = lock(&identity.shared.revoked);
            if !revoked.is_empty() {
                let now = Instant::now();
                for conn in lock(&connections).values_mut() {
                    if conn.device.as_ref().is_some_and(|id| revoked.contains(id))
                        && now.duration_since(*conn.doomed_since.get_or_insert(now)) >= GRACE
                    {
                        let _ = conn.stream.shutdown(Shutdown::Both);
                    }
                }
            }
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let id = next_id;
                next_id += 1;
                let (identity, stop, connections) =
                    (identity.clone(), stop.clone(), connections.clone());
                let _ = std::thread::Builder::new()
                    .name("remote-connection".into())
                    .spawn(move || serve(stream, &identity, &stop, &connections, id));
            }
            // `WouldBlock`: nobody is connecting; anything else is retried.
            Err(_) => std::thread::sleep(TICK),
        }
    }
    drop(listener);
    if !lock(&connections).is_empty() {
        std::thread::sleep(GRACE);
        for conn in lock(&connections).values() {
            let _ = conn.stream.shutdown(Shutdown::Both);
        }
    }
}

/// The WebSocket upgrade, only on [`PATH`].
// The signature is tungstenite's `Callback`, error response included.
#[allow(clippy::result_large_err)]
fn only_v1(request: &Upgrade, response: Response) -> Result<Response, ErrorResponse> {
    if request.uri().path() == PATH {
        return Ok(response);
    }
    let mut refusal = ErrorResponse::new(Some("Not found".into()));
    *refusal.status_mut() = tungstenite::http::StatusCode::NOT_FOUND;
    Err(refusal)
}

fn idle(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
}

fn is_revoked(device: Option<&str>, shared: &Shared) -> bool {
    device.is_some_and(|id| lock(&shared.revoked).contains(id))
}

fn serve(
    stream: TcpStream,
    identity: &Identity,
    stop: &AtomicBool,
    connections: &Connections,
    id: u64,
) {
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    {
        let mut connections = lock(connections);
        // A worker scheduled after the final sweep must not register a late socket.
        if stop.load(Ordering::Relaxed) {
            return;
        }
        connections.insert(
            id,
            Conn {
                stream: clone,
                device: None,
                doomed_since: None,
            },
        );
    }
    let _registration = Registration { connections, id };
    // An accepted socket may inherit the listener's non-blocking mode;
    // reads wait at most a tick so the loop can look at the clock and `stop`.
    if stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_read_timeout(Some(TICK)))
        .and_then(|()| stream.set_write_timeout(Some(TICK)))
        .is_err()
    {
        return;
    }
    let accepted = Instant::now();
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let mut handshake = tungstenite::accept_hdr_with_config(stream, only_v1, Some(config));
    let mut socket = loop {
        match handshake {
            Ok(socket) => break socket,
            Err(HandshakeError::Interrupted(mid))
                if accepted.elapsed() < HELLO_WITHIN && !stop.load(Ordering::Relaxed) =>
            {
                handshake = mid.handshake();
            }
            Err(_) => return,
        }
    };
    let mut device: Option<String> = None;
    let (mut heard, mut pinged) = (Instant::now(), Instant::now());
    loop {
        if stop.load(Ordering::Relaxed) {
            return close(&mut socket, CloseCode::Away, "Remote access was turned off");
        }
        if is_revoked(device.as_deref(), &identity.shared) {
            return close(
                &mut socket,
                CloseCode::from(close::UNAUTHORIZED),
                "This device was revoked",
            );
        }
        match socket.read() {
            // A frame after the deadline doesn't get to say hello.
            Ok(Message::Text(_)) if device.is_none() && accepted.elapsed() >= HELLO_WITHIN => {}
            Ok(Message::Text(text)) => {
                heard = Instant::now();
                let opening = device.is_none();
                let (frame, closing) = answer(text.as_str(), &mut device, identity, stop);
                if opening && device.is_some() {
                    lock(connections).get_mut(&id).unwrap().device = device.clone();
                }
                if is_revoked(device.as_deref(), &identity.shared) {
                    continue;
                }
                if !deliver(
                    &mut socket,
                    Message::text(frame),
                    stop,
                    device.as_deref(),
                    &identity.shared,
                ) {
                    return;
                }
                if let Some((code, reason)) = closing {
                    return close(&mut socket, CloseCode::from(code), reason);
                }
            }
            Ok(Message::Binary(_)) => {
                return close(&mut socket, CloseCode::Unsupported, "Only text frames");
            }
            // Pings, pongs, and a close the next read finishes.
            Ok(_) => heard = Instant::now(),
            Err(error) if idle(&error) => {}
            Err(_) => return,
        }
        if device.is_none() && accepted.elapsed() >= HELLO_WITHIN {
            return close(
                &mut socket,
                CloseCode::from(close::HANDSHAKE_TIMEOUT),
                "Say hello within 10 seconds",
            );
        }
        if heard.elapsed() >= SILENT_FOR {
            return;
        }
        if pinged.elapsed() >= PING_EVERY {
            pinged = Instant::now();
            if !deliver(
                &mut socket,
                Message::Ping(Default::default()),
                stop,
                device.as_deref(),
                &identity.shared,
            ) {
                return;
            }
        }
    }
}

/// The reply to one text frame, and the close code that follows it, if any.
fn answer(
    text: &str,
    device: &mut Option<String>,
    identity: &Identity,
    stop: &AtomicBool,
) -> (String, Option<(u16, &'static str)>) {
    let request = match Request::parse(text) {
        Ok(request) => request,
        Err(rejected)
            if device.is_none()
                && rejected
                    .method
                    .as_deref()
                    .is_some_and(|method| !matches!(method, "hello" | "pair")) =>
        {
            return (unauthorized(rejected.id.as_deref()), None);
        }
        Err(rejected) => {
            let frame = protocol::error(
                rejected.id.as_deref(),
                rejected.code,
                &rejected.message,
                None,
            );
            return (frame, None);
        }
    };
    let id = Some(request.id.as_str());
    match (device.is_some(), request.method) {
        (_, Method::Hello { protocol, .. } | Method::Pair { protocol, .. })
            if protocol != VERSION =>
        {
            (
                protocol::error(
                    id,
                    ErrorCode::UnsupportedProtocol,
                    "This computer speaks another version of the protocol",
                    Some(json!({"supported": [VERSION]})),
                ),
                Some((close::UNSUPPORTED_PROTOCOL, "Unsupported protocol")),
            )
        }
        (false, Method::Hello { token, .. }) => match paired(identity.devices.as_deref(), &token) {
            Some(found) => {
                let welcome = Welcome {
                    device: DeviceRef { id: found.clone() },
                    desktop: identity.desktop.clone(),
                };
                *device = Some(found);
                (protocol::result(&request.id, &welcome), None)
            }
            None => (
                protocol::error(
                    id,
                    ErrorCode::Unauthorized,
                    "Unknown or revoked device",
                    None,
                ),
                Some((close::UNAUTHORIZED, "Unknown or revoked device")),
            ),
        },
        (
            false,
            Method::Pair {
                code,
                device: phone,
                ..
            },
        ) => pair(&request.id, &code, phone, device, identity, stop),
        (false, _) => (unauthorized(id), None),
        (true, _) => (
            protocol::error(id, ErrorCode::Unsupported, "Not available yet", None),
            None,
        ),
    }
}

fn unauthorized(id: Option<&str>) -> String {
    protocol::error(
        id,
        ErrorCode::Unauthorized,
        "Say hello with a paired device's token first",
        None,
    )
}

/// `pair`: spend the open QR's code, ask the computer's user, and save the
/// phone with a new token.
fn pair(
    id: &str,
    code: &str,
    phone: DeviceInfo,
    device: &mut Option<String>,
    identity: &Identity,
    stop: &AtomicBool,
) -> (String, Option<(u16, &'static str)>) {
    let refuse = |code, message: &'static str| {
        (
            protocol::error(Some(id), code, message, None),
            Some((close::PAIRING, message)),
        )
    };
    let redeemed = lock(&identity.shared.pairing)
        .as_mut()
        .is_some_and(|pairing| pairing.redeem(code, now_ms()).is_ok());
    if !redeemed {
        return refuse(
            ErrorCode::PairingExpired,
            "No pairing QR is open, or its code expired or was used",
        );
    }
    let (answer, answered) = mpsc::channel();
    let ask = Ask {
        code: code.to_owned(),
        device: phone.clone(),
        answer,
    };
    if identity.shared.asks.try_send(ask).is_err() {
        return refuse(
            ErrorCode::PairingRefused,
            "Pairing was refused on the computer",
        );
    }
    let asked = Instant::now();
    let allowed = loop {
        match answered.recv_timeout(TICK) {
            Ok(allowed) => break allowed,
            Err(RecvTimeoutError::Timeout)
                if !stop.load(Ordering::Relaxed)
                    && asked.elapsed() < Duration::from_millis(CODE_LIFETIME_MS) => {}
            Err(_) => break false,
        }
    };
    if !allowed {
        return refuse(
            ErrorCode::PairingRefused,
            "Pairing was refused on the computer",
        );
    }
    let (Some(store), Some(token), Some(grant)) = (
        identity.devices.as_deref(),
        crate::features::browser::manual::new_grant(),
        crate::features::browser::manual::new_grant(),
    ) else {
        return refuse(
            ErrorCode::PairingRefused,
            "This computer can't save devices",
        );
    };
    let device_id: String = grant.chars().take(12).collect();
    let saved = super::devices::add(
        store,
        Device {
            id: device_id.clone(),
            name: phone.name,
            platform: phone.platform,
            token_sha256: token_hash(&token),
            paired_at_ms: now_ms(),
            last_seen_ms: None,
        },
    );
    if let Err(error) = saved {
        eprintln!("gentle-shell-gpui: could not save the paired device: {error}");
        return refuse(
            ErrorCode::PairingRefused,
            "This computer can't save devices",
        );
    }
    let paired = Paired {
        token,
        device: DeviceRef {
            id: device_id.clone(),
        },
        desktop: identity.desktop.clone(),
    };
    let _ = identity.shared.paired.try_send(());
    *device = Some(device_id);
    (protocol::result(id, &paired), None)
}

/// The id of the paired device `token` belongs to.
fn paired(store: Option<&Path>, token: &str) -> Option<String> {
    super::devices::read(store?)
        .ok()?
        .find(&token_hash(token))
        .map(|device| device.id.clone())
}

/// Send `message`, a tick at a time so a phone that stops reading can't hold
/// the thread: `false` (drop the connection) on stop, revoke, or write timeout.
fn deliver(
    socket: &mut WebSocket<TcpStream>,
    message: Message,
    stop: &AtomicBool,
    device: Option<&str>,
    shared: &Shared,
) -> bool {
    let cancelled = || stop.load(Ordering::Relaxed) || is_revoked(device, shared);
    if cancelled() {
        return false;
    }
    let started = Instant::now();
    let mut sent = socket.send(message);
    loop {
        match sent {
            Ok(()) => return true,
            Err(error) if idle(&error) && !cancelled() && started.elapsed() < WRITE_WITHIN => {
                // The rest of the frame waits in tungstenite's buffer.
                sent = socket.flush();
            }
            Err(_) => return false,
        }
    }
}

/// Send a close frame and give the phone a moment to answer it.
fn close(socket: &mut WebSocket<TcpStream>, code: CloseCode, reason: &str) {
    let _ = socket.close(Some(CloseFrame {
        code,
        reason: reason.to_owned().into(),
    }));
    let until = Instant::now() + Duration::from_secs(1);
    while Instant::now() < until {
        match socket.read() {
            Err(error) if idle(&error) => {}
            Err(_) => return,
            Ok(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;
    use std::path::Path;
    use std::time::Duration;

    use serde_json::{Value, json};
    use tungstenite::protocol::frame::coding::CloseCode;
    use tungstenite::stream::MaybeTlsStream;
    use tungstenite::{Message, WebSocket};

    use super::*;

    type Client = WebSocket<MaybeTlsStream<TcpStream>>;

    /// A data folder with one paired phone whose token is `secret`.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "osdy-remote-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = json!({"devices": [{
            "id": "d1", "name": "Pixel 8", "platform": "android",
            "tokenSha256": token_hash("secret"), "pairedAtMs": 1
        }]});
        std::fs::write(dir.join("remote-devices.json"), store.to_string()).unwrap();
        dir
    }

    fn start(dir: &Path) -> Server {
        start_sharing(dir).0
    }

    /// A server, what it shares with the screen, and the screen's ends of
    /// the pairing questions and of "a phone was saved".
    fn start_sharing(
        dir: &Path,
    ) -> (
        Server,
        Arc<Shared>,
        async_channel::Receiver<Ask>,
        async_channel::Receiver<()>,
    ) {
        let (asks, asked) = async_channel::unbounded();
        let (paired, heard) = async_channel::unbounded();
        let shared = Arc::new(Shared {
            pairing: Mutex::new(None),
            asks,
            paired,
            revoked: Mutex::new(HashSet::new()),
        });
        let server = Server::start(
            SocketAddr::from(([127, 0, 0, 1], 0)),
            Identity {
                devices: Some(dir.join("remote-devices.json")),
                desktop: Desktop {
                    name: "Osdy's Mac".into(),
                    version: "9.9.9".into(),
                },
                shared: shared.clone(),
            },
        )
        .unwrap();
        (server, shared, asked, heard)
    }

    /// The screen: answer the next phone that asks, `allow`ing it or not.
    fn answer_next(
        asked: async_channel::Receiver<Ask>,
        allow: bool,
    ) -> std::thread::JoinHandle<DeviceInfo> {
        std::thread::spawn(move || {
            let ask = asked.recv_blocking().unwrap();
            assert_eq!(ask.code, "qr-code");
            ask.answer.send(allow).unwrap();
            ask.device
        })
    }

    fn pair(code: &str) -> Value {
        json!({"id": "p", "method": "pair", "params": {"protocol": 1, "code": code, "device": {"name": "Galaxy", "platform": "android"}}})
    }

    fn connect(server: &Server) -> Client {
        let (client, _) = tungstenite::connect(format!("ws://{}/v1", server.address())).unwrap();
        if let MaybeTlsStream::Plain(stream) = client.get_ref() {
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
        }
        client
    }

    fn send(client: &mut Client, frame: Value) {
        client.send(Message::text(frame.to_string())).unwrap();
    }

    /// The next text frame, as JSON.
    fn reply(client: &mut Client) -> Value {
        loop {
            match client.read().unwrap() {
                Message::Text(text) => return serde_json::from_str(text.as_str()).unwrap(),
                Message::Ping(_) | Message::Pong(_) => {}
                other => panic!("expected a text frame, got {other:?}"),
            }
        }
    }

    /// The close code the desktop ends the connection with.
    fn closed_with(client: &mut Client) -> CloseCode {
        loop {
            match client.read().unwrap() {
                Message::Close(Some(frame)) => return frame.code,
                Message::Ping(_) | Message::Pong(_) => {}
                other => panic!("expected a close frame, got {other:?}"),
            }
        }
    }

    fn hello(token: &str) -> Value {
        json!({"id": "h", "method": "hello", "params": {"protocol": 1, "token": token}})
    }

    #[test]
    fn a_paired_token_is_welcomed() {
        let dir = folder("welcome");
        let server = start(&dir);
        let mut client = connect(&server);
        send(&mut client, hello("secret"));
        assert_eq!(
            reply(&mut client),
            json!({"id": "h", "result": {"device": {"id": "d1"}, "desktop": {"name": "Osdy's Mac", "version": "9.9.9"}}})
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unknown_token_is_refused_and_closed() {
        let dir = folder("unknown");
        let server = start(&dir);
        let mut client = connect(&server);
        send(&mut client, hello("guess"));
        let error = reply(&mut client);
        assert_eq!(
            (&error["id"], &error["error"]["code"]),
            (&json!("h"), &json!("unauthorized"))
        );
        assert_eq!(closed_with(&mut client), CloseCode::from(4001));
        // Without a device store, no token is valid.
        std::fs::remove_file(dir.join("remote-devices.json")).unwrap();
        let mut client = connect(&server);
        send(&mut client, hello("secret"));
        assert_eq!(reply(&mut client)["error"]["code"], "unauthorized");
        assert_eq!(closed_with(&mut client), CloseCode::from(4001));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn another_protocol_version_is_refused_with_the_supported_ones() {
        let dir = folder("version");
        let server = start(&dir);
        let mut client = connect(&server);
        send(
            &mut client,
            json!({"id": "h", "method": "hello", "params": {"protocol": 2, "token": "secret"}}),
        );
        let error = reply(&mut client);
        assert_eq!(error["error"]["code"], "unsupported_protocol");
        assert_eq!(error["error"]["data"], json!({"supported": [1]}));
        assert_eq!(closed_with(&mut client), CloseCode::from(4003));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn requests_before_hello_are_unauthorized() {
        let dir = folder("before");
        let server = start(&dir);
        let mut client = connect(&server);
        send(&mut client, json!({"id": "1", "method": "list_agents"}));
        assert_eq!(
            reply(&mut client),
            json!({"id": "1", "error": {"code": "unauthorized", "message": "Say hello with a paired device's token first"}})
        );
        // The connection stays open for the hello.
        send(&mut client, hello("secret"));
        assert_eq!(reply(&mut client)["result"]["device"]["id"], "d1");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_malformed_frame_is_a_bad_request() {
        let dir = folder("malformed");
        let server = start(&dir);
        let mut client = connect(&server);
        client.send(Message::text("hello?")).unwrap();
        let error = reply(&mut client);
        assert_eq!(
            (&error["id"], &error["error"]["code"]),
            (&Value::Null, &json!("bad_request"))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pairing_without_an_open_qr_is_refused() {
        let dir = folder("pair");
        let server = start(&dir);
        let mut client = connect(&server);
        send(
            &mut client,
            json!({"id": "p", "method": "pair", "params": {"protocol": 1, "code": "c", "device": {"name": "Pixel", "platform": "android"}}}),
        );
        assert_eq!(reply(&mut client)["error"]["code"], "pairing_expired");
        assert_eq!(closed_with(&mut client), CloseCode::from(4002));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_allowed_phone_is_saved_and_can_say_hello() {
        let dir = folder("pair-allowed");
        let (server, shared, asked, heard) = start_sharing(&dir);
        *lock(&shared.pairing) = Some(Pairing::open("qr-code".into(), now_ms()));
        let screen = answer_next(asked, true);
        let mut client = connect(&server);
        send(&mut client, pair("qr-code"));
        let paired = reply(&mut client);
        // The screen hears that a phone was saved.
        assert_eq!(heard.try_recv(), Ok(()));
        assert_eq!(
            screen.join().unwrap(),
            DeviceInfo {
                name: "Galaxy".into(),
                platform: gentle_core::remote::protocol::Platform::Android
            }
        );
        let token = paired["result"]["token"].as_str().unwrap().to_owned();
        let id = paired["result"]["device"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(token.len(), 43);
        assert_eq!(
            paired["result"]["desktop"],
            json!({"name": "Osdy's Mac", "version": "9.9.9"})
        );
        // The connection is authenticated: other methods pass the gate.
        send(&mut client, json!({"id": "2", "method": "list_agents"}));
        assert_eq!(reply(&mut client)["error"]["code"], "unsupported");
        // The store keeps the token's hash, never the token.
        let store = std::fs::read_to_string(dir.join("remote-devices.json")).unwrap();
        assert!(!store.contains(&token));
        let saved = super::super::devices::read(&dir.join("remote-devices.json")).unwrap();
        let device = saved.find(&token_hash(&token)).unwrap();
        assert_eq!(
            (device.id.as_str(), device.name.as_str()),
            (id.as_str(), "Galaxy")
        );
        assert_eq!(saved.devices.len(), 2);
        // A new connection says hello with the token.
        let mut again = connect(&server);
        send(&mut again, hello(&token));
        assert_eq!(reply(&mut again)["result"]["device"]["id"], json!(id));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_refused_phone_is_closed_and_not_saved() {
        let dir = folder("pair-refused");
        let (server, shared, asked, heard) = start_sharing(&dir);
        let store = dir.join("remote-devices.json");
        let before = std::fs::read(&store).unwrap();
        *lock(&shared.pairing) = Some(Pairing::open("qr-code".into(), now_ms()));
        let screen = answer_next(asked, false);
        let mut client = connect(&server);
        send(&mut client, pair("qr-code"));
        assert_eq!(
            reply(&mut client),
            json!({"id": "p", "error": {"code": "pairing_refused", "message": "Pairing was refused on the computer"}})
        );
        assert_eq!(closed_with(&mut client), CloseCode::from(4002));
        screen.join().unwrap();
        assert_eq!(std::fs::read(&store).unwrap(), before);
        assert!(heard.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_qr_code_pairs_once_and_a_wrong_code_is_not_asked() {
        let dir = folder("pair-once");
        let (server, shared, asked, _heard) = start_sharing(&dir);
        *lock(&shared.pairing) = Some(Pairing::open("qr-code".into(), now_ms()));
        let mut wrong = connect(&server);
        send(&mut wrong, pair("guess"));
        assert_eq!(reply(&mut wrong)["error"]["code"], "pairing_expired");
        assert_eq!(closed_with(&mut wrong), CloseCode::from(4002));
        assert!(asked.is_empty());
        let screen = answer_next(asked, true);
        let mut first = connect(&server);
        send(&mut first, pair("qr-code"));
        assert!(reply(&mut first)["result"]["token"].is_string());
        screen.join().unwrap();
        let mut second = connect(&server);
        send(&mut second, pair("qr-code"));
        assert_eq!(reply(&mut second)["error"]["code"], "pairing_expired");
        assert_eq!(closed_with(&mut second), CloseCode::from(4002));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_revoked_device_is_disconnected() {
        let dir = folder("revoked");
        let (server, shared, _asked, _heard) = start_sharing(&dir);
        let mut client = connect(&server);
        send(&mut client, hello("secret"));
        reply(&mut client);
        lock(&shared.revoked).insert("d1".into());
        assert_eq!(closed_with(&mut client), CloseCode::from(4001));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_the_v1_path_is_served() {
        let dir = folder("path");
        let server = start(&dir);
        let refused = tungstenite::connect(format!("ws://{}/v2", server.address()));
        let Err(tungstenite::Error::Http(response)) = refused else {
            panic!("expected an HTTP refusal, got {refused:?}");
        };
        assert_eq!(response.status(), 404);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn requests_before_hello_are_unauthorized_even_with_bad_params() {
        let dir = folder("auth-before-params");
        let server = start(&dir);
        let mut client = connect(&server);
        let store = dir.join("remote-devices.json");
        let before = std::fs::read(&store).unwrap();
        send(
            &mut client,
            json!({"id": "p", "method": "prompt", "params": {}}),
        );
        assert_eq!(
            reply(&mut client),
            json!({"id": "p", "error": {"code": "unauthorized", "message": "Say hello with a paired device's token first"}})
        );
        assert_eq!(std::fs::read(&store).unwrap(), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_connection_without_hello_closes_with_4008() {
        let dir = folder("hello-deadline");
        let server = start(&dir);
        let mut client = connect(&server);
        if let MaybeTlsStream::Plain(stream) = client.get_ref() {
            stream
                .set_read_timeout(Some(HELLO_WITHIN + Duration::from_secs(2)))
                .unwrap();
        }
        assert_eq!(closed_with(&mut client), CloseCode::from(4008));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_binary_frame_is_refused() {
        let dir = folder("binary");
        let server = start(&dir);
        let mut client = connect(&server);
        send(&mut client, hello("secret"));
        reply(&mut client);
        client.send(Message::binary(vec![1, 2, 3])).unwrap();
        assert_eq!(closed_with(&mut client), CloseCode::Unsupported);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stopping_shuts_down_every_registered_socket() {
        assert_registered_socket_closes(false);
    }

    #[test]
    fn revoking_shuts_down_the_registered_socket() {
        assert_registered_socket_closes(true);
    }

    // Keep the worker's side open without running a protocol handler: this
    // tests the accept thread's fallback independently of graceful close.
    fn assert_registered_socket_closes(revoke: bool) {
        use std::io::Read;

        let address = SocketAddr::from(([127, 0, 0, 1], 0));
        let listener = TcpListener::bind(address).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (worker, _) = listener.accept().unwrap();
        listener.set_nonblocking(true).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let connections = Arc::new(Mutex::new(HashMap::from([(
            0,
            Conn {
                stream: worker.try_clone().unwrap(),
                device: Some("d1".into()),
                doomed_since: None,
            },
        )])));
        let identity = Identity {
            devices: None,
            desktop: Desktop {
                name: String::new(),
                version: String::new(),
            },
            shared: Arc::new(Shared {
                pairing: Mutex::new(None),
                asks: async_channel::unbounded().0,
                paired: async_channel::unbounded().0,
                revoked: Mutex::new(if revoke {
                    HashSet::from(["d1".into()])
                } else {
                    HashSet::new()
                }),
            }),
        };
        let stop = Arc::new(AtomicBool::new(!revoke));
        let result = std::thread::scope(|scope| {
            scope.spawn(|| accept(listener, &identity, &stop, connections));
            let result = client.read(&mut [0]);
            stop.store(true, Ordering::Relaxed);
            result
        });
        assert_eq!(result.unwrap(), 0);
        drop(worker);
    }

    /// A paired phone that sends until the desktop's replies back up.
    fn stalled(server: &Server) -> Client {
        let mut client = connect(server);
        send(&mut client, hello("secret"));
        reply(&mut client);
        if let MaybeTlsStream::Plain(stream) = client.get_ref() {
            stream
                .set_write_timeout(Some(Duration::from_secs(1)))
                .unwrap();
        }
        // Each answer echoes the id, so the replies fill both buffers.
        let id = "x".repeat(512 * 1024);
        let frame = json!({"id": id, "method": "list_agents"}).to_string();
        while client.send(Message::text(frame.clone())).is_ok() {}
        client
    }

    /// Reading what was left: the desktop dropped the connection mid-write
    /// instead of finishing it and closing politely.
    fn assert_dropped(client: &mut Client) {
        loop {
            match client.read() {
                Ok(Message::Close(frame)) => panic!("the stalled write finished: {frame:?}"),
                Ok(_) => {}
                Err(error) if idle(&error) => panic!("the phone is still connected"),
                Err(_) => return,
            }
        }
    }

    #[test]
    fn turning_off_drops_a_phone_that_stopped_reading() {
        let dir = folder("stalled-off");
        let server = start(&dir);
        let mut client = stalled(&server);
        drop(server);
        std::thread::sleep(Duration::from_secs(2));
        assert_dropped(&mut client);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn revoking_drops_a_stalled_phone_within_grace() {
        let dir = folder("stalled-revoked");
        let (server, shared, _asked, _heard) = start_sharing(&dir);
        let mut client = stalled(&server);
        lock(&shared.revoked).insert("d1".into());
        std::thread::sleep(GRACE + Duration::from_secs(1));
        assert_dropped(&mut client);
        drop(server);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A phone sending a frame a byte at a time keeps the desktop's read
    /// busy; turning off still ends the connection after the grace.
    #[test]
    fn a_trickling_frame_cannot_outlive_turning_off() {
        use std::io::{Read as _, Write as _};
        let dir = folder("trickle");
        let server = start(&dir);
        let mut client = connect(&server);
        send(&mut client, hello("secret"));
        reply(&mut client);
        let MaybeTlsStream::Plain(stream) = client.get_ref() else {
            unreachable!()
        };
        let (mut writer, mut reader) = (stream.try_clone().unwrap(), stream.try_clone().unwrap());
        // A masked text frame declaring 1000 bytes, then its payload slowly.
        writer
            .write_all(&[0x81, 0x80 | 126, 0x03, 0xE8, 1, 2, 3, 4])
            .unwrap();
        std::thread::spawn(move || {
            for _ in 0..600 {
                if writer.write_all(b"x").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        std::thread::sleep(Duration::from_millis(500));
        drop(server);
        reader
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let deadline = Instant::now() + GRACE + Duration::from_secs(3);
        let mut buffer = [0; 1024];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
            assert!(
                Instant::now() < deadline,
                "the trickling phone is still connected"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_write_stalled_10_seconds_drops_the_phone() {
        let dir = folder("stalled-on");
        let server = start(&dir);
        let mut client = stalled(&server);
        std::thread::sleep(WRITE_WITHIN + Duration::from_secs(3));
        assert_dropped(&mut client);
        drop(server);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn dropping_the_server_closes_its_connections() {
        let dir = folder("drop");
        let server = start(&dir);
        let address = server.address();
        let mut client = connect(&server);
        send(&mut client, hello("secret"));
        reply(&mut client);
        drop(server);
        assert_eq!(closed_with(&mut client), CloseCode::Away);
        // Nothing listens there any more.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(address).is_ok() {
            assert!(std::time::Instant::now() < deadline, "still listening");
            std::thread::sleep(Duration::from_millis(50));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
