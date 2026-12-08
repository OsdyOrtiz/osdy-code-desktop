//! The bridge's WebSocket server: one thread accepts, one thread per phone.
//! A connection must say `hello` with a paired device's token (or `pair`)
//! within 10 seconds; the desktop pings every 20 seconds and drops a phone
//! it hasn't heard from in 40. Dropping the [`Server`] closes everything.

use std::io::ErrorKind;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gentle_core::remote::devices::Devices;
use gentle_core::remote::protocol::{
    self, Desktop, DeviceRef, ErrorCode, Method, Request, VERSION, Welcome, close,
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
/// How long a thread waits before looking at the stop flag again.
const TICK: Duration = Duration::from_millis(200);
const MAX_FRAME: usize = 1 << 20;

/// What a connection needs to recognize a phone.
#[derive(Clone)]
pub struct Identity {
    /// `remote-devices.json`, read at every `hello` so a revoked device is
    /// refused at once; `None` (no data folder): no device is paired.
    pub devices: Option<PathBuf>,
    pub desktop: Desktop,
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
            .spawn(move || accept(&listener, &identity, &flag))?;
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

fn accept(listener: &TcpListener, identity: &Identity, stop: &Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let (identity, stop) = (identity.clone(), stop.clone());
                let _ = std::thread::Builder::new()
                    .name("remote-connection".into())
                    .spawn(move || serve(stream, &identity, &stop));
            }
            // `WouldBlock`: nobody is connecting; anything else is retried.
            Err(_) => std::thread::sleep(TICK),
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

fn serve(stream: TcpStream, identity: &Identity, stop: &AtomicBool) {
    // An accepted socket may inherit the listener's non-blocking mode;
    // reads wait at most a tick so the loop can look at the clock and `stop`.
    if stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_read_timeout(Some(TICK)))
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
        match socket.read() {
            Ok(Message::Text(text)) => {
                heard = Instant::now();
                let (frame, closing) = answer(text.as_str(), &mut device, identity);
                if socket.send(Message::text(frame)).is_err() {
                    return;
                }
                if let Some((code, reason)) = closing {
                    return close(&mut socket, CloseCode::from(code), reason);
                }
            }
            // Pings, pongs, binary frames, and a close the next read finishes.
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
            if socket.send(Message::Ping(Default::default())).is_err() {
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
) -> (String, Option<(u16, &'static str)>) {
    let request = match Request::parse(text) {
        Ok(request) => request,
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
        (false, Method::Pair { .. }) => (
            protocol::error(
                id,
                ErrorCode::PairingExpired,
                "No pairing QR is open on the computer",
                None,
            ),
            Some((close::PAIRING, "No pairing QR is open")),
        ),
        (false, _) => (
            protocol::error(
                id,
                ErrorCode::Unauthorized,
                "Say hello with a paired device's token first",
                None,
            ),
            None,
        ),
        (true, _) => (
            protocol::error(id, ErrorCode::Unsupported, "Not available yet", None),
            None,
        ),
    }
}

/// The id of the paired device `token` belongs to.
fn paired(store: Option<&Path>, token: &str) -> Option<String> {
    let devices = Devices::parse(&std::fs::read_to_string(store?).ok()?).ok()?;
    devices
        .find(&token_hash(token))
        .map(|device| device.id.clone())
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
        Server::start(
            SocketAddr::from(([127, 0, 0, 1], 0)),
            Identity {
                devices: Some(dir.join("remote-devices.json")),
                desktop: Desktop {
                    name: "Osdy's Mac".into(),
                    version: "9.9.9".into(),
                },
            },
        )
        .unwrap()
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
