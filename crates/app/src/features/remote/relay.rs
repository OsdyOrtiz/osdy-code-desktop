//! The internet route: this computer connects out to the relay, registers
//! the one phone that may come in, and runs that phone's session (the same
//! one the listener runs) inside a Noise IK channel the relay can't read.
//! Nothing listens. The relay is untrusted: anything unexpected from it ends
//! the connection, and none of its text is shown or logged.

use std::net::{TcpStream, ToSocketAddrs as _};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer as _, SigningKey};
use gentle_core::remote::pairing::Pairing;
use gentle_core::remote::relay::{
    self, Access, Control, MAX_MESSAGE, NOISE, Reassembly, Record, hex, retry_delay,
};
use gpui_kit::{App, Task};
use tungstenite::client::IntoClientRequest as _;
use tungstenite::http::{HeaderValue, StatusCode, header::AUTHORIZATION};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{HandshakeError, Message, WebSocket};

use super::server::{
    Change, Connections, Identity, Link, PING_EVERY, ReadTimeout, Registration, SILENT_FOR, Shared,
    TICK, Via, cut_off, has_authenticated, idle, lock, now_ms, session, sha256_hex, sweep_uploads,
};
use crate::shared::data_dir;

/// Connecting and each message before the session must finish within this.
const OPENING: Duration = Duration::from_secs(10);
/// How often a non-blocking upgrade looks at its socket again.
const UPGRADE_TICK: Duration = Duration::from_millis(20);

/// The credential store's items: one per key, never a file.
const ITEM: &str = "osdy-code-desktop-relay://";
const ITEM_USER: &str = "osdy-code-desktop";

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

/// This computer's identity on the relay: the admission key its route is
/// named after and the Noise static key phones pin.
#[derive(Clone)]
pub(super) struct Keys {
    admission: SigningKey,
    noise_private: [u8; 32],
    noise_public: [u8; 32],
}

impl Keys {
    /// The route: the admission public key in lowercase hex.
    fn route(&self) -> String {
        hex(self.admission.verifying_key().as_bytes())
    }

    /// The stored items, accepted only when the stored Noise public key is
    /// the one its private key derives: a damaged pin is never published.
    fn from_items(admission: &[u8], noise: &[u8]) -> Option<Self> {
        use snow::resolvers::CryptoResolver as _;
        let admission: [u8; 32] = admission.try_into().ok()?;
        if noise.len() != 64 {
            return None;
        }
        let (private, public) = noise.split_at(32);
        let mut dh =
            snow::resolvers::DefaultResolver.resolve_dh(&snow::params::DHChoice::Curve25519)?;
        dh.set(private);
        if dh.pubkey() != public {
            return None;
        }
        Some(Self {
            admission: SigningKey::from_bytes(&admission),
            noise_private: private.try_into().ok()?,
            noise_public: public.try_into().ok()?,
        })
    }

    fn new_admission() -> Option<Vec<u8>> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).ok()?;
        Some(seed.to_vec())
    }

    fn new_noise() -> Option<Vec<u8>> {
        let keypair = snow::Builder::new(NOISE.parse().ok()?)
            .generate_keypair()
            .ok()?;
        Some([keypair.private, keypair.public].concat())
    }
}

type ReadItem = dyn Fn(&App, &str) -> Task<anyhow::Result<Option<(String, Vec<u8>)>>>;
type WriteItem = dyn Fn(&App, &str, &[u8]) -> Task<anyhow::Result<()>>;

/// Where the identity is kept: the platform credential store (Keychain,
/// Credential Manager, Secret Service) through GPUI.
#[derive(Clone)]
pub(super) struct CredentialStore {
    pub read: Rc<ReadItem>,
    pub write: Rc<WriteItem>,
}

impl CredentialStore {
    pub fn platform() -> Self {
        Self {
            read: Rc::new(|cx, item| cx.read_credentials(item)),
            write: Rc::new(|cx, item, bytes| cx.write_credentials(item, ITEM_USER, bytes)),
        }
    }
}

/// The admission and Noise items' names. A copy with its own data folder is
/// another computer to the relay, so it has its own.
fn items(own_folder: Option<&Path>) -> [String; 2] {
    let copy = own_folder.map_or(String::new(), |folder| {
        format!("/{}", sha256_hex(folder.as_os_str().as_encoded_bytes()))
    });
    ["admission", "noise"].map(|key| format!("{ITEM}{key}{copy}"))
}

/// Read the identity from `store`, creating a key only where the store
/// holds none. A store that can't be read or written leaves the route
/// unavailable: no file fallback, and nothing is replaced. The caller runs
/// one load at a time, to completion.
pub(super) fn load_keys(store: &CredentialStore, cx: &App) -> Task<Result<Keys, String>> {
    let own_folder = data_dir::app().filter(|_| data_dir::overridden());
    let [admission, noise] = items(own_folder.as_deref());
    let reads = [&admission, &noise].map(|item| (store.read)(cx, item));
    let write = store.write.clone();
    cx.spawn(async move |cx| {
        let [read_admission, read_noise] = reads;
        let mut keys = Vec::new();
        for (item, read, create) in [
            (
                admission,
                read_admission,
                Keys::new_admission as fn() -> Option<Vec<u8>>,
            ),
            (noise, read_noise, Keys::new_noise),
        ] {
            let bytes = match read.await.map_err(|error| error.to_string())? {
                Some((_, bytes)) => bytes,
                None => {
                    let bytes = create().ok_or("could not generate a key")?;
                    cx.update(|cx| write(cx, &item, &bytes))
                        .await
                        .map_err(|error| error.to_string())?;
                    bytes
                }
            };
            keys.push(bytes);
        }
        Keys::from_items(&keys[0], &keys[1]).ok_or_else(|| "the stored keys are damaged".to_owned())
    })
}

/// An open QR: its one-time code and the public half of the admission key it
/// invites with. The seed itself lives only in the QR shown on screen.
pub(super) struct Invitation {
    /// Unique per QR: a circuit admitted for one QR can't spend another's code.
    id: u64,
    pairing: Pairing,
    admission: String,
}

/// Which phone the relay may let in: the open QR's, or else the paired one.
#[derive(Default)]
pub(super) struct Invited {
    invitation: Mutex<Option<Invitation>>,
    /// Bumped whenever that phone may have changed (a QR opened or closed, a
    /// phone paired or was revoked): the desktop registers again.
    generation: AtomicU64,
}

impl Invited {
    pub fn changed(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// The QR closed.
    pub fn close(&self) {
        if lock(&self.invitation).take().is_some() {
            self.changed();
        }
    }

    /// Whether the open QR's code is `code`.
    pub fn is_open(&self, code: &str) -> bool {
        lock(&self.invitation)
            .as_ref()
            .is_some_and(|invitation| invitation.pairing.code() == code)
    }

    /// Spend `code` on a circuit registered for `invitation`: the admission
    /// key that QR invited, once.
    pub fn redeem(&self, invitation: Option<u64>, code: &str) -> Option<String> {
        let mut open = lock(&self.invitation);
        let open = open.as_mut().filter(|open| Some(open.id) == invitation)?;
        open.pairing.redeem(code, now_ms()).ok()?;
        Some(open.admission.clone())
    }
}

/// A fresh QR for `route` on the relay at `host`: its URL and what it invites.
fn invite(
    host: &str,
    route: &str,
    noise_public: &[u8; 32],
    code: String,
) -> Option<(String, Invitation)> {
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).ok()?;
    let url = relay::qr_url(
        host,
        route,
        &URL_SAFE_NO_PAD.encode(noise_public),
        &URL_SAFE_NO_PAD.encode(seed),
        &code,
    );
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let invitation = Invitation {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        pairing: Pairing::open(code, now_ms()),
        admission: hex(SigningKey::from_bytes(&seed).verifying_key().as_bytes()),
    };
    Some((url, invitation))
}

/// Where the internet route is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelayStatus {
    /// No relay link saved, or not a valid one: it connects nowhere.
    NoLink,
    /// No identity from the platform's credential store, or no thread.
    Unavailable(String),
    Connecting,
    /// Registered and waiting for a phone.
    Waiting,
    /// A phone's encrypted session is open.
    Connected,
    /// The relay refused the link's key; tried again later.
    Refused,
    /// The relay can't be reached or ended the registration; tried again later.
    Unreachable,
}

/// The running route: dropping it stops the registration and its session.
pub(super) struct Relay {
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<RelayStatus>>,
    /// Sessions on this route; a waiting registration is never one.
    connections: Connections,
    host: String,
    route: String,
    noise_public: [u8; 32],
}

impl Relay {
    pub fn start(access: Access, keys: Keys, identity: Identity) -> std::io::Result<Self> {
        sweep_uploads(&identity);
        let connections = Connections::default();
        identity.shared.track_connections(&connections);
        let relay = Self {
            stop: Arc::default(),
            status: Arc::new(Mutex::new(RelayStatus::Connecting)),
            connections: connections.clone(),
            host: access.host().to_owned(),
            route: keys.route(),
            noise_public: keys.noise_public,
        };
        let worker = Worker {
            connections,
            access,
            route: relay.route.clone(),
            keys,
            identity,
            stop: relay.stop.clone(),
            status: relay.status.clone(),
        };
        std::thread::Builder::new()
            .name("remote-relay".into())
            .spawn(move || worker.run())?;
        Ok(relay)
    }

    pub fn status(&self) -> RelayStatus {
        lock(&self.status).clone()
    }

    /// A fresh QR with `code`, not open until [`Self::publish`].
    pub fn invite(&self, code: String) -> Option<(String, Invitation)> {
        invite(&self.host, &self.route, &self.noise_public, code)
    }

    /// Open `invitation` (its QR already rendered) only while waiting for a
    /// phone. Checked under the lock the worker holds to enter a session: a
    /// QR is never shown while another phone holds the circuit, and a circuit
    /// still opening is abandoned for it. `false`: not opened.
    pub fn publish(&self, shared: &Shared, invitation: Invitation) -> bool {
        let mut open = lock(&shared.relay.invitation);
        if open.is_some() || *lock(&self.status) != RelayStatus::Waiting {
            return false;
        }
        *open = Some(invitation);
        shared.relay.changed();
        true
    }

    /// A phone said `hello` or paired: like a direct phone, it keeps the
    /// computer awake. Waiting for one never does.
    pub fn has_authenticated_connections(&self) -> bool {
        has_authenticated(&self.connections)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // A frame the relay never finishes would keep its session reading.
        let connections = self.connections.clone();
        std::thread::spawn(move || cut_off(&connections));
    }
}

/// What one registration admits, read at one generation.
struct Snapshot {
    generation: u64,
    phone: Option<String>,
    /// The open QR whose invited key this registration names.
    invitation: Option<u64>,
}

struct Worker {
    connections: Connections,
    access: Access,
    route: String,
    keys: Keys,
    identity: Identity,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<RelayStatus>>,
}

/// `Err`: why the attempt failed. `Ok(None)`: it was cancelled.
type Step<T> = Result<Option<T>, RelayStatus>;

fn unreachable<E>(_: E) -> RelayStatus {
    RelayStatus::Unreachable
}

impl Worker {
    fn run(self) {
        let mut failures = 0;
        let mut id = 0;
        while !self.stopped() {
            let generation = self.generation();
            let ended = self.attempt(id);
            id += 1;
            let Err(why) = ended else {
                failures = 0;
                continue;
            };
            if self.stopped() {
                return;
            }
            self.set(why);
            let until = Instant::now() + retry_delay(failures);
            failures = failures.saturating_add(1);
            while Instant::now() < until && !self.stopped() && self.generation() == generation {
                std::thread::sleep(TICK);
            }
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn generation(&self) -> u64 {
        self.identity
            .shared
            .relay
            .generation
            .load(Ordering::Relaxed)
    }

    fn set(&self, status: RelayStatus) {
        let mut current = lock(&self.status);
        if *current != status {
            *current = status;
            let _ = self.identity.shared.changed.try_send(Change::Relay);
        }
    }

    /// The phone to register: the open QR's, or else the paired one. The
    /// generation is read with the QR and before the file; a change after it
    /// (a revocation) makes this snapshot stale.
    fn snapshot(&self) -> Snapshot {
        let (generation, invited) = {
            let open = lock(&self.identity.shared.relay.invitation);
            let invited = open.as_ref().map(|open| (open.id, open.admission.clone()));
            (self.generation(), invited)
        };
        if let Some((id, key)) = invited {
            return Snapshot {
                generation,
                phone: Some(key),
                invitation: Some(id),
            };
        }
        let phone = self
            .identity
            .devices
            .as_deref()
            .and_then(|path| super::devices::read(path).ok())
            .and_then(|devices| devices.relay_phone().map(str::to_owned));
        Snapshot {
            generation,
            phone,
            invitation: None,
        }
    }

    /// Become Connected, unless the registration went stale: under the lock
    /// [`Relay::publish`] takes, so a QR and this session never both win. No
    /// I/O inside.
    fn enter_session(&self, generation: u64) -> bool {
        let _open = lock(&self.identity.shared.relay.invitation);
        if self.stopped() || self.generation() != generation {
            return false;
        }
        self.set(RelayStatus::Connected);
        true
    }

    /// One registration and, if its phone comes, its session. `Ok`: register
    /// again now (the session ended or the registration changed).
    fn attempt(&self, id: u64) -> Result<(), RelayStatus> {
        let snapshot = self.snapshot();
        let request = relay::register_request(&self.route, snapshot.phone.as_deref())
            .ok_or(RelayStatus::Unreachable)?;
        // Turning the route off or changing who it admits ends any wait.
        let stale = || self.stopped() || self.generation() != snapshot.generation;
        let opening = Opening { stale: &stale };
        self.set(RelayStatus::Connecting);
        let Some(mut ws) = opening.connect(&self.access, &self.route)? else {
            return Ok(());
        };
        macro_rules! step {
            ($result:expr) => {
                match $result? {
                    Some(value) => value,
                    None => {
                        finish(&mut ws);
                        return Ok(());
                    }
                }
            };
        }
        step!(opening.send(&mut ws, Message::text(request.clone())));
        let challenge = match step!(opening.next(&mut ws)) {
            Message::Binary(challenge) if challenge.len() == 32 => challenge,
            _ => return Err(RelayStatus::Unreachable),
        };
        let signature = self
            .keys
            .admission
            .sign(&relay::proof(&request, &challenge));
        step!(opening.send(&mut ws, Message::binary(signature.to_bytes().to_vec())));
        if step!(opening.control(&mut ws)) != Control::Registered {
            return Err(RelayStatus::Unreachable);
        }
        self.set(RelayStatus::Waiting);
        step!(opening.incoming(&mut ws, PING_EVERY, SILENT_FOR));
        step!(opening.send(&mut ws, Message::text("accept")));
        let Control::Ready(nonce) = step!(opening.control(&mut ws)) else {
            return Err(RelayStatus::Unreachable);
        };
        let (noise, phone) =
            step!(opening.handshake(&mut ws, &self.keys, &relay::prologue(&self.route, &nonce)));
        if !self.enter_session(snapshot.generation) {
            finish(&mut ws);
            return Ok(());
        }
        let stream = tcp(&ws).ok_or(RelayStatus::Unreachable)?;
        let Some(registration) = Registration::new(
            stream,
            &self.connections,
            &self.identity.shared,
            id,
            &self.stop,
        ) else {
            return Ok(());
        };
        let mut link = RelayLink {
            ws,
            noise,
            inbound: Reassembly::default(),
        };
        session(
            &mut link,
            &self.identity,
            &self.stop,
            &registration,
            None,
            Via::Relay {
                phone,
                invitation: snapshot.invitation,
            },
            Instant::now(),
        );
        finish(&mut link.ws);
        Ok(())
    }
}

/// One registration's opening: every read and write waits a tick at a time,
/// at most 10 seconds per message, and gives up (`Ok(None)`) as soon as the
/// registration is stale or the route stops.
struct Opening<'a> {
    stale: &'a dyn Fn() -> bool,
}

impl Opening<'_> {
    /// The upgraded socket, its certificate checked (unless the link is a
    /// local test's `http://`).
    fn connect(&self, access: &Access, route: &str) -> Step<Socket> {
        let mut request = access
            .url(route)
            .into_client_request()
            .map_err(unreachable)?;
        let mut authorization =
            HeaderValue::from_str(&access.authorization()).map_err(unreachable)?;
        authorization.set_sensitive(true);
        request.headers_mut().insert(AUTHORIZATION, authorization);
        let Some(stream) = self.dial(access)? else {
            return Ok(None);
        };
        // Non-blocking until upgraded: on Windows a read that times out is
        // `TimedOut`, which tungstenite's handshake takes for a failure.
        stream
            .set_nonblocking(true)
            .and_then(|()| stream.set_nodelay(true))
            .map_err(unreachable)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let deadline = Instant::now() + OPENING;
        let mut handshake =
            tungstenite::client_tls_with_config(request, stream, Some(config), None);
        let ws = loop {
            match handshake {
                Ok((ws, _)) => break ws,
                Err(HandshakeError::Interrupted(mid)) => {
                    if (self.stale)() {
                        return Ok(None);
                    }
                    if Instant::now() >= deadline {
                        return Err(RelayStatus::Unreachable);
                    }
                    std::thread::sleep(UPGRADE_TICK);
                    handshake = mid.handshake();
                }
                Err(HandshakeError::Failure(tungstenite::Error::Http(response)))
                    if response.status() == StatusCode::UNAUTHORIZED =>
                {
                    return Err(RelayStatus::Refused);
                }
                Err(HandshakeError::Failure(_)) => return Err(RelayStatus::Unreachable),
            }
        };
        let stream = tcp(&ws).ok_or(RelayStatus::Unreachable)?;
        stream
            .set_nonblocking(false)
            .and_then(|()| stream.set_read_timeout(Some(TICK)))
            .and_then(|()| stream.set_write_timeout(Some(TICK)))
            .map_err(unreachable)?;
        Ok(Some(ws))
    }

    /// A TCP connection to the relay. Looking its name up and connecting
    /// can't be interrupted, so a thread of their own does it.
    fn dial(&self, access: &Access) -> Step<TcpStream> {
        let (host, port) = access.address();
        let host = host.to_owned();
        let (sender, dialed) = mpsc::channel();
        std::thread::Builder::new()
            .name("remote-relay-dial".into())
            .spawn(move || {
                let _ = sender.send(connect_any(&host, port));
            })
            .map_err(unreachable)?;
        let deadline = Instant::now() + OPENING;
        loop {
            match dialed.recv_timeout(TICK) {
                Ok(stream) => return stream.map(Some).map_err(unreachable),
                Err(RecvTimeoutError::Timeout) if (self.stale)() => return Ok(None),
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                Err(_) => return Err(RelayStatus::Unreachable),
            }
        }
    }

    fn send(&self, ws: &mut Socket, message: Message) -> Step<()> {
        let deadline = Instant::now() + OPENING;
        let mut sent = ws.send(message);
        loop {
            match sent {
                Ok(()) => return Ok(Some(())),
                Err(_) if (self.stale)() => return Ok(None),
                Err(error) if idle(&error) && Instant::now() < deadline => sent = ws.flush(),
                Err(_) => return Err(RelayStatus::Unreachable),
            }
        }
    }

    /// The next text or binary message.
    fn next(&self, ws: &mut Socket) -> Step<Message> {
        let deadline = Instant::now() + OPENING;
        while Instant::now() < deadline {
            if (self.stale)() {
                return Ok(None);
            }
            match ws.read() {
                Ok(Message::Ping(_) | Message::Pong(_)) => {}
                Ok(message @ (Message::Text(_) | Message::Binary(_))) => return Ok(Some(message)),
                Err(error) if idle(&error) => {}
                _ => return Err(RelayStatus::Unreachable),
            }
        }
        Err(RelayStatus::Unreachable)
    }

    fn control(&self, ws: &mut Socket) -> Step<Control> {
        match self.next(ws)? {
            None => Ok(None),
            Some(Message::Text(text)) => Control::parse(&text)
                .map(Some)
                .ok_or(RelayStatus::Unreachable),
            Some(_) => Err(RelayStatus::Unreachable),
        }
    }

    /// Wait for the registered phone, pinging the relay every `ping` and
    /// giving up after `silence` without hearing from it.
    fn incoming(&self, ws: &mut Socket, ping: Duration, silence: Duration) -> Step<()> {
        let (mut heard, mut pinged) = (Instant::now(), Instant::now());
        loop {
            if (self.stale)() {
                return Ok(None);
            }
            match ws.read() {
                Ok(Message::Text(text)) if Control::parse(&text) == Some(Control::Incoming) => {
                    // A phone admitted under an older snapshot gets no circuit.
                    return Ok((!(self.stale)()).then_some(()));
                }
                Ok(Message::Ping(_) | Message::Pong(_)) => heard = Instant::now(),
                Err(error) if idle(&error) => {}
                _ => return Err(RelayStatus::Unreachable),
            }
            if heard.elapsed() >= silence {
                return Err(RelayStatus::Unreachable);
            }
            if pinged.elapsed() >= ping {
                pinged = Instant::now();
                if self.send(ws, Message::Ping(Default::default()))?.is_none() {
                    return Ok(None);
                }
            }
        }
    }

    /// The responder side of Noise IK: empty payloads both ways, bound to
    /// the circuit by `prologue`. The phone's static key, for pairing and
    /// `hello`.
    fn handshake(
        &self,
        ws: &mut Socket,
        keys: &Keys,
        prologue: &str,
    ) -> Step<(snow::TransportState, [u8; 32])> {
        let mut state = snow::Builder::new(NOISE.parse().map_err(unreachable::<snow::Error>)?)
            .local_private_key(&keys.noise_private)
            .and_then(|builder| builder.prologue(prologue.as_bytes()))
            .and_then(|builder| builder.build_responder())
            .map_err(unreachable)?;
        let first = match self.next(ws)? {
            None => return Ok(None),
            Some(Message::Binary(first)) => first,
            Some(_) => return Err(RelayStatus::Unreachable),
        };
        let mut payload = vec![0; first.len()];
        if state
            .read_message(&first, &mut payload)
            .map_err(unreachable)?
            != 0
        {
            return Err(RelayStatus::Unreachable);
        }
        let mut reply = vec![0; MAX_MESSAGE];
        let length = state.write_message(&[], &mut reply).map_err(unreachable)?;
        reply.truncate(length);
        if self.send(ws, Message::binary(reply))?.is_none() {
            return Ok(None);
        }
        let phone: [u8; 32] = state
            .get_remote_static()
            .and_then(|key| key.try_into().ok())
            .ok_or(RelayStatus::Unreachable)?;
        let transport = state.into_transport_mode().map_err(unreachable)?;
        Ok(Some((transport, phone)))
    }
}

/// Connect to the first of `host`'s addresses that answers, sharing
/// [`OPENING`] among them.
fn connect_any(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let addresses: Vec<_> = (host, port).to_socket_addrs()?.collect();
    let mut failed = std::io::ErrorKind::NotFound.into();
    for address in &addresses {
        match TcpStream::connect_timeout(address, OPENING / addresses.len() as u32) {
            Ok(stream) => return Ok(stream),
            Err(error) => failed = error,
        }
    }
    Err(failed)
}

/// The TCP stream under the WebSocket and its TLS.
fn tcp(ws: &Socket) -> Option<&TcpStream> {
    match ws.get_ref() {
        MaybeTlsStream::Plain(stream) => Some(stream),
        MaybeTlsStream::Rustls(stream) => Some(&stream.sock),
        _ => None,
    }
}

/// Close the relay socket, best effort: the relay ends the circuit with it.
fn finish(ws: &mut Socket) {
    let _ = ws.close(None);
    let _ = ws.flush();
}

/// Remote frames as records inside one circuit's Noise transport.
struct RelayLink {
    ws: Socket,
    noise: snow::TransportState,
    inbound: Reassembly,
}

fn broken() -> tungstenite::Error {
    tungstenite::Error::Io(std::io::ErrorKind::InvalidData.into())
}

fn waiting() -> tungstenite::Error {
    tungstenite::Error::Io(std::io::ErrorKind::WouldBlock.into())
}

impl RelayLink {
    /// Queue `record` encrypted; a write that stalls leaves it in
    /// tungstenite's buffer for the next flush.
    fn queue(&mut self, record: &[u8]) -> tungstenite::Result<()> {
        let mut message = vec![0; record.len() + 16];
        let length = self
            .noise
            .write_message(record, &mut message)
            .map_err(|_| broken())?;
        message.truncate(length);
        match self.ws.write(Message::binary(message)) {
            Err(error) if !idle(&error) => Err(error),
            _ => Ok(()),
        }
    }
}

impl Link for RelayLink {
    fn read(&mut self) -> tungstenite::Result<Message> {
        let bytes = match self.ws.read()? {
            Message::Binary(bytes) => bytes,
            // The relay's own keepalive says nothing about the phone.
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => return Err(waiting()),
            Message::Close(_) => return Err(tungstenite::Error::ConnectionClosed),
            Message::Text(_) => return Err(broken()),
        };
        let mut record = vec![0; bytes.len()];
        let length = self
            .noise
            .read_message(&bytes, &mut record)
            .map_err(|_| broken())?;
        match self.inbound.push(&record[..length]).map_err(|_| broken())? {
            // Back to the session between fragments: stop, revocation and
            // deadlines can't wait for a frame's end.
            None => Err(waiting()),
            Some(Record::Text(text)) => Ok(Message::text(text)),
            Some(Record::Ping) => {
                self.queue(&relay::pong_record())?;
                let _ = self.ws.flush();
                Ok(Message::Ping(Default::default()))
            }
            Some(Record::Pong) => Ok(Message::Pong(Default::default())),
            Some(Record::Close(..)) => Err(tungstenite::Error::ConnectionClosed),
        }
    }

    fn send(&mut self, message: Message) -> tungstenite::Result<()> {
        let records = match message {
            Message::Text(text) => relay::text_records(&text),
            Message::Ping(_) => vec![relay::ping_record()],
            _ => return Err(broken()),
        };
        for record in records {
            self.queue(&record)?;
        }
        self.ws.flush()
    }

    fn flush(&mut self) -> tungstenite::Result<()> {
        self.ws.flush()
    }

    fn close(&mut self, frame: CloseFrame) -> tungstenite::Result<()> {
        self.queue(&relay::close_record(frame.code.into(), &frame.reason))?;
        self.ws.flush()
    }
}

impl ReadTimeout for RelayLink {
    fn set_read_timeout(&mut self, timeout: Duration) -> std::io::Result<()> {
        match tcp(&self.ws) {
            Some(stream) => stream.set_read_timeout(Some(timeout)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
