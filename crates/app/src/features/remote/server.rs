//! The bridge's WebSocket server: one thread accepts, one thread per phone.
//! A connection must say `hello` with a paired device's token (or `pair`)
//! within 10 seconds; the desktop pings every 20 seconds and drops a phone
//! it hasn't heard from in 40. Dropping the [`Server`] closes everything;
//! a phone that stops reading is dropped once a write stalls 10 seconds.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use gentle_core::attachments::AttachedFile;
use gentle_core::remote::devices::{Device, RelayKeys};
use gentle_core::remote::images;
use gentle_core::remote::inventory::{change_frame, event_due, reply_frame};
use gentle_core::remote::pairing::{CODE_LIFETIME_MS, Pairing};
use gentle_core::remote::pal::{self, Pal};
use gentle_core::remote::protocol::{
    self, Desktop, DeviceInfo, DeviceRef, ErrorCode, MAX_FRAME, Method, Paired, Request,
    TerminalMethod, TerminalSize, VERSION, Welcome, close,
};
use gentle_core::remote::subscription::{Conversation, Subscription};
use gentle_core::remote::terminals::{Delivery, OUTPUT_INTERVAL};
use serde_json::json;
use tungstenite::handshake::server::{ErrorResponse, Request as Upgrade, Response};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::{HandshakeError, Message, WebSocket};

use super::preview::Previews;
use super::relay;
use super::uploads::{self, Uploads};
use crate::features::session::Attachment;
use crate::features::terminal::TerminalFeed;

const PATH: &str = "/v1";
const HELLO_WITHIN: Duration = Duration::from_secs(10);
pub(super) const PING_EVERY: Duration = Duration::from_secs(20);
pub(super) const SILENT_FOR: Duration = Duration::from_secs(40);
/// How long a frame may take to reach a phone before it is dropped.
const WRITE_WITHIN: Duration = Duration::from_secs(10);
/// How long a thread waits before looking at the stop flag again.
pub(super) const TICK: Duration = Duration::from_millis(200);
/// Give workers a chance to send a close frame before cutting off the TCP stream.
const GRACE: Duration = Duration::from_secs(2);
const INVENTORY_WAIT: Duration = Duration::from_secs(2);
pub const INVENTORY_QUEUE: usize = 16;
const DIALOG_BATCH: usize = 64;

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
    pub inventory: async_channel::Sender<InventoryAsk>,
    /// Ordered transitions, separate from the coalesced inventory.
    pub(super) dialog_listeners: Mutex<Vec<async_channel::Sender<Arc<String>>>>,
    /// A broadcast slot, not a queue: slow phones pick up only the latest
    /// inventory, independently, and never make GPUI wait on a socket.
    pub latest_inventory: Mutex<Option<Arc<String>>>,
    /// The latest `pal` event, broadcast the same way.
    pub latest_pal: Mutex<Option<Arc<String>>>,
    /// The live sheet in [`Self::latest_pal`]; catalog previews are separate.
    pub pal_sprite: Mutex<Option<Arc<PalSprite>>>,
    /// The UI updates only agents with a live connection holding their slot.
    pub transcripts: Mutex<HashMap<String, Weak<Transcript>>>,
    /// The open pairing QR's code; `None` while no QR is open.
    pub pairing: Mutex<Option<Pairing>>,
    /// Where `pair` asks the computer's user to allow a phone.
    pub asks: async_channel::Sender<Ask>,
    /// Server changes that the bridge handles on GPUI.
    pub changed: async_channel::Sender<Change>,
    /// Devices revoked while the app runs: their connections close `4001`.
    pub(super) revoked: Mutex<HashSet<String>>,
    pub(super) preview_registries: Mutex<Vec<Weak<Previews>>>,
    /// The listener's live registry, including any listener still closing its sockets.
    pub(super) connections: Mutex<Vec<Weak<ConnectionRegistry>>>,
    /// Which phone the internet route lets in.
    pub(super) relay: relay::Invited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Paired,
    Connections,
    /// The internet route's status changed.
    Relay,
}

/// The route a connection arrived by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Via {
    /// The listener, on Tailscale or the local network.
    Direct,
    /// A relay circuit, with the phone's Noise static key from its handshake
    /// and the QR its registration invited, if any: only that QR's code
    /// pairs on this circuit.
    Relay {
        phone: [u8; 32],
        invitation: Option<u64>,
    },
}

/// A connection's frames: the direct WebSocket, or relay records inside Noise.
pub(super) trait Link {
    fn read(&mut self) -> tungstenite::Result<Message>;
    fn send(&mut self, message: Message) -> tungstenite::Result<()>;
    fn flush(&mut self) -> tungstenite::Result<()>;
    fn close(&mut self, frame: CloseFrame) -> tungstenite::Result<()>;
}

/// How long a read waits before the loop looks at the clock again.
pub(super) trait ReadTimeout {
    fn set_read_timeout(&mut self, timeout: Duration) -> std::io::Result<()>;
}

impl<S: std::io::Read + std::io::Write> Link for WebSocket<S> {
    fn read(&mut self) -> tungstenite::Result<Message> {
        WebSocket::read(self)
    }

    fn send(&mut self, message: Message) -> tungstenite::Result<()> {
        WebSocket::send(self, message)
    }

    fn flush(&mut self) -> tungstenite::Result<()> {
        WebSocket::flush(self)
    }

    fn close(&mut self, frame: CloseFrame) -> tungstenite::Result<()> {
        WebSocket::close(self, Some(frame))
    }
}

impl ReadTimeout for WebSocket<TcpStream> {
    fn set_read_timeout(&mut self, timeout: Duration) -> std::io::Result<()> {
        self.get_ref().set_read_timeout(Some(timeout))
    }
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

/// The shown Pal's spritesheet, as stored, named by its SHA-256.
pub struct PalSprite {
    pub(super) hash: String,
    pub(super) bytes: Cow<'static, [u8]>,
    pub(super) mime: &'static str,
}

impl PalSprite {
    pub fn new(bytes: Cow<'static, [u8]>) -> Self {
        Self {
            hash: sha256_hex(&bytes),
            mime: pal::mime(&bytes),
            bytes,
        }
    }
}

type Transcript = Mutex<Arc<Conversation>>;
type TranscriptSlot = Arc<Transcript>;

struct Follow {
    transcript: TranscriptSlot,
    subscription: Subscription,
    snapshot: bool,
}

struct TerminalFollow {
    feed: TerminalFeed,
    phone_size: TerminalSize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InventoryOp {
    Control(Method),
    Terminal {
        method: TerminalMethod,
        request_id: String,
        input_size: Option<TerminalSize>,
    },
    List,
    Start(String),
    Follow(String),
    ListenDialogs,
    ListSessions {
        workspace_id: String,
        cursor: Option<String>,
    },
    ResumeSession {
        workspace_id: String,
        session_id: String,
    },
    NewSession {
        workspace_id: String,
    },
    CloseSession {
        tab_id: String,
    },
    WorkspaceGroup(protocol::WorkspaceGroupMethod),
    Usage {
        range: gentle_core::usage::stats::StatsRange,
        refresh: bool,
    },
    /// `get_profiles` (no action) or `profile_action`.
    Profiles {
        agent_id: String,
        action: Option<gentle_core::remote::profiles::Action>,
    },
    ListDir {
        agent_id: String,
        path: String,
    },
    ReadFile {
        agent_id: String,
        path: String,
    },
    Git {
        request: gentle_core::remote::git_detail::Request,
        request_id: String,
    },
    ListPals(Option<usize>),
    SelectPal(String),
    CatalogSprite(String),
    /// `engram_memories`, `engram_memory`, `engram_sync` or `engram_unignore`.
    Engram {
        agent_id: String,
        op: EngramOp,
    },
    /// The agent's dev-server URLs, for `list_previews` or `open_preview`.
    Previews {
        agent_id: String,
    },
    /// `genui_surfaces`: the agent's surfaces (`id`: only that one).
    GenuiSurfaces {
        agent_id: String,
        id: Option<String>,
    },
    /// `genui_event`: the user's edits, answered with the extension's
    /// outcome.
    GenuiEvent {
        agent_id: String,
        event: gentle_core::remote::genui::Event,
    },
    /// `transcript_image`: the conversation's image the phone names.
    TranscriptImage {
        agent_id: String,
        image: String,
    },
    /// `transcript_image`: the agent's folder, for a Markdown image.
    AgentFolder {
        agent_id: String,
    },
    /// A `prompt` with the uploads it references.
    Prompt {
        agent_id: String,
        text: String,
        images: Vec<Attachment>,
        files: Vec<AttachedFile>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum EngramOp {
    Memories(gentle_core::remote::engram::Query),
    Memory(i64),
    Sync,
    Unignore,
}

pub enum InventoryReply {
    Done,
    TerminalOpened(protocol::TerminalOpened),
    TerminalAttached(protocol::TerminalAttached, TerminalFeed),
    ModeSet(protocol::ModeSet),
    ModelSet(protocol::ModelSet),
    LevelSet(protocol::LevelSet),
    ReviewConfirm(protocol::ReviewConfirm),
    ReviewSet(protocol::ReviewSet),
    JobOutput(gentle_core::remote::activity::JobOutput),
    SubagentActivity(gentle_core::remote::activity::SubagentActivity),
    Folder(gentle_core::remote::folders::Folder),
    FilePreview(crate::features::files::CheckedPreview),
    PalCatalog(pal::Catalog),
    PalSelected(String),
    CatalogSprite(Option<PalSprite>),
    Agents(protocol::Agents),
    Listening(DialogListener),
    Started(protocol::Started),
    Sessions(protocol::Sessions),
    Resumed(protocol::Resumed),
    GroupCreated(String),
    Usage(Box<gentle_core::remote::usage::UsageReport>),
    Profiles(Box<gentle_core::remote::profiles::Profiles>),
    ProfileDone(Box<gentle_core::remote::profiles::ActionDone>),
    /// An `engram_*` result, already serialized.
    Engram(serde_json::Value),
    /// The agent's dev-server URLs, oldest first.
    Previews(Vec<String>),
    /// The named conversation image's base64 data; `None` when the
    /// conversation names no such image.
    Image(Option<Arc<str>>),
    AgentFolder(PathBuf),
    /// The agent's surfaces at their latest version.
    GenuiSurfaces(Vec<gentle_core::genui::Snapshot>),
    /// The surface accepted edits left, or the extension's reason for
    /// refusing them.
    GenuiOutcome(Result<gentle_core::genui::Snapshot, String>),
    Git(Result<serde_json::Value, super::git::Failure>),
    Following {
        agent_id: String,
        transcript: TranscriptSlot,
    },
    Error(ErrorCode, String),
}

pub struct InventoryAsk {
    pub op: InventoryOp,
    pub answer: mpsc::Sender<InventoryReply>,
    // None only while processing on the background executor.
    deadline: Arc<Mutex<Option<Instant>>>,
    stop: Arc<AtomicBool>,
    device: String,
}

impl InventoryAsk {
    pub(super) fn new(
        op: InventoryOp,
        stop: &Arc<AtomicBool>,
        device: &str,
    ) -> (Self, mpsc::Receiver<InventoryReply>) {
        let (answer, reply) = mpsc::channel();
        let ask = Self {
            op,
            answer,
            deadline: Arc::new(Mutex::new(Some(Instant::now() + INVENTORY_WAIT))),
            stop: stop.clone(),
            device: device.to_owned(),
        };
        (ask, reply)
    }

    /// Don't start a tab for a request that expired in the GPUI queue, or
    /// for a connection whose server stopped or whose device was revoked.
    pub fn is_current(&self, shared: &Shared) -> bool {
        lock(&self.deadline).is_none_or(|deadline| Instant::now() < deadline)
            && !self.stop.load(Ordering::Relaxed)
            && !is_revoked(Some(&self.device), shared)
    }

    pub fn begin_scan(&self) -> bool {
        let mut deadline = lock(&self.deadline);
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return false;
        }
        *deadline = None;
        true
    }

    pub fn await_ui(&self) {
        *lock(&self.deadline) = Some(Instant::now() + INVENTORY_WAIT);
    }
}

pub struct DialogListener {
    shared: Arc<Shared>,
    pub(super) receiver: async_channel::Receiver<Arc<String>>,
}

impl Drop for DialogListener {
    fn drop(&mut self) {
        let mut listeners = lock(&self.shared.dialog_listeners);
        self.receiver.close();
        listeners.retain(|listener| !listener.is_closed());
    }
}

impl Shared {
    pub(super) fn track_connections(&self, connections: &Connections) {
        let mut registries = lock(&self.connections);
        registries.retain(|registry| registry.strong_count() != 0);
        registries.push(Arc::downgrade(connections));
    }

    fn track_previews(&self, previews: &Arc<Previews>) {
        let mut registries = lock(&self.preview_registries);
        registries.retain(|registry| registry.strong_count() != 0);
        registries.push(Arc::downgrade(previews));
    }

    pub(super) fn revoke(&self, device: String) -> bool {
        let mut revoked = lock(&self.revoked);
        if !revoked.insert(device) {
            return false;
        }
        // Keep new preview opens from passing the device check until all
        // older attempts and sockets have been invalidated.
        let mut registries = lock(&self.preview_registries);
        registries.retain(|registry| {
            let Some(previews) = registry.upgrade() else {
                return false;
            };
            previews.close_all();
            true
        });
        true
    }

    pub(super) fn connected_devices(&self) -> HashSet<String> {
        let mut devices = HashSet::new();
        for connections in lock(&self.connections).iter().filter_map(Weak::upgrade) {
            devices.extend(
                lock(&connections)
                    .values()
                    .filter_map(|conn| conn.device.clone()),
            );
        }
        devices
    }

    pub(super) fn is_connected(&self, device: &str) -> bool {
        lock(&self.connections)
            .iter()
            .filter_map(Weak::upgrade)
            .any(|connections| {
                lock(&connections)
                    .values()
                    .any(|conn| conn.device.as_deref() == Some(device))
            })
    }

    pub(super) fn publish_inventory(&self, agents: protocol::Agents) {
        let frame = change_frame(agents);
        *lock(&self.latest_inventory) = frame.map(Arc::new);
    }

    pub(super) fn listen_dialogs(
        self: &Arc<Self>,
        workspaces: Vec<protocol::Workspace>,
    ) -> DialogListener {
        let (send, receiver) = async_channel::unbounded();
        let mut listeners = lock(&self.dialog_listeners);
        for agent in workspaces
            .into_iter()
            .flat_map(|workspace| workspace.tabs)
            .flat_map(|tab| tab.agents)
        {
            for dialog in agent.dialogs {
                let event = protocol::Event::DialogOpened {
                    agent_id: agent.id.clone(),
                    dialog,
                };
                let _ = send.try_send(Arc::new(event.frame()));
            }
        }
        listeners.push(send);
        DialogListener {
            shared: self.clone(),
            receiver,
        }
    }

    /// Make `pal` the state phones get, with the sheet `pal_sprite` serves.
    pub(super) fn publish_pal(&self, pal: Option<(Pal, Arc<PalSprite>)>) {
        let (pal, sprite) = pal.unzip();
        let frame = protocol::Event::Pal { pal }.frame();
        if lock(&self.latest_pal)
            .as_deref()
            .is_some_and(|latest| *latest == frame)
        {
            return;
        }
        // The sheet first: a phone that reads the event can ask for it.
        *lock(&self.pal_sprite) = sprite;
        *lock(&self.latest_pal) = Some(Arc::new(frame));
    }

    pub(super) fn publish_dialog(&self, event: protocol::Event) {
        let listeners = lock(&self.dialog_listeners);
        if listeners.is_empty() {
            return;
        }
        let frame = Arc::new(event.frame());
        for listener in &*listeners {
            let _ = listener.try_send(frame.clone());
        }
    }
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

pub(super) type ConnectionRegistry = Mutex<HashMap<u64, Conn>>;
pub(super) type Connections = Arc<ConnectionRegistry>;

pub(super) struct Conn {
    stream: TcpStream,
    device: Option<String>,
    doomed_since: Option<Instant>,
}

pub(super) struct Registration<'a> {
    connections: &'a Connections,
    shared: &'a Shared,
    id: u64,
}

impl<'a> Registration<'a> {
    /// Track `stream` under `id`, unless the connections already stopped: a
    /// worker scheduled after the final sweep must not register a late socket.
    pub(super) fn new(
        stream: &TcpStream,
        connections: &'a Connections,
        shared: &'a Shared,
        id: u64,
        stop: &AtomicBool,
    ) -> Option<Self> {
        let clone = stream.try_clone().ok()?;
        let mut registry = lock(connections);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        registry.insert(
            id,
            Conn {
                stream: clone,
                device: None,
                doomed_since: None,
            },
        );
        Some(Self {
            connections,
            shared,
            id,
        })
    }

    fn authenticate(&self, device: &str) {
        lock(self.connections).get_mut(&self.id).unwrap().device = Some(device.to_owned());
        let _ = self.shared.changed.try_send(Change::Connections);
    }
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        let was_authenticated = lock(self.connections)
            .remove(&self.id)
            .is_some_and(|conn| conn.device.is_some());
        if was_authenticated {
            let _ = self.shared.changed.try_send(Change::Connections);
        }
    }
}

pub struct Server {
    address: SocketAddr,
    connections: Connections,
    previews: Arc<Previews>,
}

impl Server {
    /// Listen on `address` (port 0: one the system picks).
    pub fn start(address: SocketAddr, identity: Identity) -> std::io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        sweep_uploads(&identity);
        let connections = Connections::default();
        identity.shared.track_connections(&connections);
        let registry = connections.clone();
        // Preview proxies listen on the same address and stop with it.
        let previews = Arc::new(Previews::new(address.ip(), stop.clone()));
        identity.shared.track_previews(&previews);
        let accepting = previews.clone();
        std::thread::Builder::new()
            .name("remote-accept".into())
            .spawn(move || accept(listener, &identity, &stop, registry, accepting))?;
        Ok(Self {
            address,
            connections,
            previews,
        })
    }

    /// The preview proxies, for retiring those no agent lists any more.
    pub(super) fn previews(&self) -> &Previews {
        &self.previews
    }

    /// Where it listens, with the port the system picked.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub(super) fn has_authenticated_connections(&self) -> bool {
        has_authenticated(&self.connections)
    }
}

/// Whether any of `connections` said `hello` or paired: an active phone.
pub(super) fn has_authenticated(connections: &Connections) -> bool {
    lock(connections).values().any(|conn| conn.device.is_some())
}

impl Drop for Server {
    fn drop(&mut self) {
        self.previews.stop();
    }
}

/// The SHA-256 of a device token, lowercase hex: what `remote-devices.json`
/// keeps instead of the token.
pub fn token_hash(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

/// What is kept for a token paired over the relay: never equal to a
/// [`token_hash`], so versions that don't know the relay, which compare only
/// that, can't take the token on a direct route.
pub(super) fn relay_token_hash(token: &str) -> String {
    format!("relay:{}", token_hash(token))
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn accept(
    listener: TcpListener,
    identity: &Identity,
    stop: &Arc<AtomicBool>,
    connections: Connections,
    previews: Arc<Previews>,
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
                let (identity, stop, connections, previews) = (
                    identity.clone(),
                    stop.clone(),
                    connections.clone(),
                    previews.clone(),
                );
                let _ = std::thread::Builder::new()
                    .name("remote-connection".into())
                    .spawn(move || serve(stream, &identity, &stop, &connections, id, &previews));
            }
            // `WouldBlock`: nobody is connecting; anything else is retried.
            Err(_) => std::thread::sleep(TICK),
        }
    }
    drop(listener);
    cut_off(&connections);
}

/// End the connections a stopped route leaves, after giving their workers a
/// chance to say goodbye.
pub(super) fn cut_off(connections: &Connections) {
    if !lock(connections).is_empty() {
        std::thread::sleep(GRACE);
        for conn in lock(connections).values() {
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

pub(super) fn idle(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
}

/// `<data dir>/remote-uploads`, beside `remote-devices.json`.
fn uploads_folder(identity: &Identity) -> Option<PathBuf> {
    let data = identity.devices.as_deref()?.parent()?;
    Some(data.join(uploads::FOLDER))
}

/// Remove the uploads earlier runs left behind.
pub(super) fn sweep_uploads(identity: &Identity) {
    if let Some(folder) = uploads_folder(identity) {
        uploads::sweep(&folder, std::time::SystemTime::now());
    }
}

pub(super) fn is_revoked(device: Option<&str>, shared: &Shared) -> bool {
    device.is_some_and(|id| lock(&shared.revoked).contains(id))
}

fn serve(
    stream: TcpStream,
    identity: &Identity,
    stop: &Arc<AtomicBool>,
    connections: &Connections,
    id: u64,
    previews: &Previews,
) {
    let Some(registration) = Registration::new(&stream, connections, &identity.shared, id, stop)
    else {
        return;
    };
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
    session(
        &mut socket,
        identity,
        stop,
        &registration,
        Some(previews),
        Via::Direct,
        accepted,
    );
}

/// One connection after its transport opened, `accepted` at that time:
/// `pair` or `hello`, then requests, events and keepalive until it ends.
/// Without `previews` (the relay), `open_preview` is refused before any proxy.
pub(super) fn session(
    socket: &mut (impl Link + ReadTimeout),
    identity: &Identity,
    stop: &Arc<AtomicBool>,
    registration: &Registration,
    previews: Option<&Previews>,
    via: Via,
    accepted: Instant,
) {
    let id = registration.id;
    let mut device: Option<String> = None;
    let (mut heard, mut pinged) = (Instant::now(), Instant::now());
    let mut seen_inventory: Option<Arc<String>> = None;
    let mut seen_pal: Option<Arc<String>> = None;
    let mut last_event: Option<Instant> = None;
    let mut follows = HashMap::<String, Follow>::new();
    let mut terminals = HashMap::<String, TerminalFollow>::new();
    let mut terminal_output_sent = HashMap::<String, Instant>::new();
    let mut terminal_tick = false;
    let mut dialogs = None::<DialogListener>;
    let mut uploads = Uploads::new(uploads_folder(identity), format!("{}-{id}", now_ms()));
    let mut waiting = Vec::<Waiting>::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            return close(socket, CloseCode::Away, "Remote access was turned off");
        }
        if is_revoked(device.as_deref(), &identity.shared) {
            return close(
                socket,
                CloseCode::from(close::UNAUTHORIZED),
                "This device was revoked",
            );
        }
        if let Some(dialogs) = &dialogs {
            // Read requests too, even during sustained extension activity.
            for _ in 0..DIALOG_BATCH {
                let Ok(frame) = dialogs.receiver.try_recv() else {
                    break;
                };
                if !deliver(
                    socket,
                    Message::text(frame.as_ref().clone()),
                    stop,
                    device.as_deref(),
                    &identity.shared,
                ) {
                    return;
                }
            }
        }
        terminal_output_sent.retain(|_, sent| sent.elapsed() < OUTPUT_INTERVAL);
        let mut terminal_exits = Vec::new();
        for (terminal_id, terminal) in &terminals {
            let since_output = terminal_output_sent.get(terminal_id).map(Instant::elapsed);
            let delivery = terminal.feed.lock().next(since_output);
            let Some(delivery) = delivery else { continue };
            let sent_output = matches!(delivery, Delivery::Output { .. });
            if matches!(delivery, Delivery::Exit(_)) {
                terminal_exits.push(terminal_id.clone());
            }
            let frame = terminal_frame(terminal_id.clone(), delivery);
            if !deliver(
                socket,
                Message::text(frame),
                stop,
                device.as_deref(),
                &identity.shared,
            ) {
                return;
            }
            if sent_output {
                terminal_output_sent.insert(terminal_id.clone(), Instant::now());
            }
        }
        for terminal_id in terminal_exits {
            terminals.remove(&terminal_id);
        }
        for (agent, follow) in &mut follows {
            let current = lock(&follow.transcript).clone();
            if let Some(frame) = follow.subscription.observe(
                agent,
                current,
                Instant::now(),
                std::mem::take(&mut follow.snapshot),
            ) {
                if !deliver(
                    socket,
                    Message::text(frame.text),
                    stop,
                    device.as_deref(),
                    &identity.shared,
                ) {
                    return;
                }
                if frame.is_patch {
                    follow.subscription.patch_delivered(Instant::now());
                }
            }
        }
        if device.is_some() && last_event.is_none_or(|time| event_due(time.elapsed())) {
            let latest = lock(&identity.shared.latest_inventory).clone();
            if let Some(frame) = latest
                && !seen_inventory
                    .as_ref()
                    .is_some_and(|seen| Arc::ptr_eq(seen, &frame))
            {
                if !deliver(
                    socket,
                    Message::text(frame.as_ref().clone()),
                    stop,
                    device.as_deref(),
                    &identity.shared,
                ) {
                    return;
                }
                seen_inventory = Some(frame);
                last_event = Some(Instant::now());
            }
        }
        if device.is_some() {
            // Unseen right after `hello`, so the phone gets the current Pal.
            let latest = lock(&identity.shared.latest_pal).clone();
            if let Some(frame) = latest
                && !seen_pal
                    .as_ref()
                    .is_some_and(|seen| Arc::ptr_eq(seen, &frame))
            {
                if !deliver(
                    socket,
                    Message::text(frame.as_ref().clone()),
                    stop,
                    device.as_deref(),
                    &identity.shared,
                ) {
                    return;
                }
                seen_pal = Some(frame);
            }
        }
        let mut index = 0;
        while index < waiting.len() {
            let Some(reply) = waiting[index].reply() else {
                index += 1;
                continue;
            };
            let request = waiting.remove(index);
            let frame = inventory_frame(&request.id, reply, &mut follows);
            if !deliver(
                socket,
                Message::text(frame),
                stop,
                device.as_deref(),
                &identity.shared,
            ) {
                return;
            }
        }
        let has_terminals = !terminals.is_empty();
        if has_terminals != terminal_tick {
            terminal_tick = has_terminals;
            let read_timeout = if terminal_tick { OUTPUT_INTERVAL } else { TICK };
            if socket.set_read_timeout(read_timeout).is_err() {
                return;
            }
        }
        match socket.read() {
            // A frame after the deadline doesn't get to say hello.
            Ok(Message::Text(_)) if device.is_none() && accepted.elapsed() >= HELLO_WITHIN => {}
            Ok(Message::Text(text)) => {
                let opening = device.is_none();
                let Some(answered) = answer(
                    text.as_str(),
                    &mut device,
                    &mut dialogs,
                    identity,
                    stop,
                    &mut follows,
                    &mut terminals,
                    &mut uploads,
                    &mut waiting,
                    previews,
                    via,
                ) else {
                    return;
                };
                // Pairing waited for the user, maybe minutes: that isn't the phone's silence.
                heard = Instant::now();
                if opening && let Some(device_id) = device.as_deref() {
                    seen_inventory = lock(&identity.shared.latest_inventory).clone();
                    // Pairing already seeded its listener before saving the device.
                    if dialogs.is_none() {
                        let Some(listener) = seed_dialogs(device_id, &identity.shared, stop) else {
                            if is_revoked(Some(device_id), &identity.shared) {
                                continue;
                            }
                            // Don't acknowledge a connection that missed its initial dialogs.
                            return;
                        };
                        dialogs = Some(listener);
                    }
                    if !is_revoked(Some(device_id), &identity.shared) {
                        registration.authenticate(device_id);
                    }
                }
                if is_revoked(device.as_deref(), &identity.shared) {
                    continue;
                }
                // A deferred reply goes out once the desktop answers it.
                if let Answered::Now((frame, closing)) = answered {
                    if !deliver(
                        socket,
                        Message::text(frame),
                        stop,
                        device.as_deref(),
                        &identity.shared,
                    ) {
                        return;
                    }
                    if let Some((code, reason)) = closing {
                        return close(socket, CloseCode::from(code), reason);
                    }
                }
            }
            Ok(Message::Binary(_)) => {
                return close(socket, CloseCode::Unsupported, "Only text frames");
            }
            // Pings, pongs, and a close the next read finishes.
            Ok(_) => heard = Instant::now(),
            Err(error) if idle(&error) => {}
            Err(_) => return,
        }
        if device.is_none() && accepted.elapsed() >= HELLO_WITHIN {
            return close(
                socket,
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
                socket,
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
type ReplyFrame = (String, Option<(u16, &'static str)>);

enum Answered {
    Now(ReplyFrame),
    /// The request waits in [`Waiting`]; the connection keeps reading.
    Later,
}

/// A request the desktop answers while the connection goes on: its reply
/// is sent, under its id, once it comes.
struct Waiting {
    id: String,
    reply: mpsc::Receiver<InventoryReply>,
    deadline: Deadline,
}

/// When an [`InventoryAsk`]'s reply stops being awaited; `None` while the
/// desktop reads without one.
type Deadline = Arc<Mutex<Option<Instant>>>;

impl Waiting {
    /// The desktop's reply, or `not_ready` once none can come in time.
    fn reply(&self) -> Option<InventoryReply> {
        match self.reply.try_recv() {
            Ok(reply) => Some(reply),
            Err(mpsc::TryRecvError::Empty)
                if lock(&self.deadline).is_none_or(|deadline| Instant::now() < deadline) =>
            {
                None
            }
            Err(_) => Some(late()),
        }
    }
}

/// `None` drops the connection without sending an authentication reply.
#[allow(clippy::too_many_arguments)]
fn answer(
    text: &str,
    device: &mut Option<String>,
    dialogs: &mut Option<DialogListener>,
    identity: &Identity,
    stop: &Arc<AtomicBool>,
    follows: &mut HashMap<String, Follow>,
    terminals: &mut HashMap<String, TerminalFollow>,
    uploads: &mut Uploads,
    waiting: &mut Vec<Waiting>,
    previews: Option<&Previews>,
    via: Via,
) -> Option<Answered> {
    let request = match Request::parse(text) {
        Ok(request) => request,
        Err(rejected)
            if device.is_none()
                && rejected
                    .method
                    .as_deref()
                    .is_some_and(|method| !matches!(method, "hello" | "pair")) =>
        {
            return Some(Answered::Now((unauthorized(rejected.id.as_deref()), None)));
        }
        Err(rejected) => {
            let frame = protocol::error(
                rejected.id.as_deref(),
                rejected.code,
                &rejected.message,
                None,
            );
            return Some(Answered::Now((frame, None)));
        }
    };
    let id = Some(request.id.as_str());
    Some(Answered::Now(match (device.is_some(), request.method) {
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
        (false, Method::Hello { token, .. }) => {
            match paired(identity.devices.as_deref(), &token, via) {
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
            }
        }
        (
            false,
            Method::Pair {
                code,
                device: phone,
                ..
            },
        ) => {
            return pair(
                &request.id,
                &code,
                phone,
                device,
                dialogs,
                identity,
                stop,
                via,
            )
            .map(Answered::Now);
        }
        (false, _) => (unauthorized(id), None),
        (
            true,
            Method::RegisterPush {
                expo_token,
                language,
            },
        ) => {
            let saved =
                identity.devices.as_deref().is_some_and(
                    |path| match super::devices::set_push_token(
                        path,
                        device.as_deref().unwrap(),
                        expo_token,
                        language,
                        None,
                    ) {
                        Ok(saved) => saved,
                        Err(error) => {
                            eprintln!("gentle-shell-gpui: could not save the push token: {error}");
                            false
                        }
                    },
                );
            let frame = if saved {
                protocol::result(&request.id, &json!({}))
            } else {
                protocol::error(
                    id,
                    ErrorCode::NotReady,
                    "Could not save the push token",
                    None,
                )
            };
            (frame, None)
        }
        (true, Method::PalSprite { sprite, offset }) => {
            let current = lock(&identity.shared.pal_sprite).clone();
            let current = current.filter(|current| current.hash == sprite);
            let catalog = current.is_none().then(|| {
                ask_inventory(
                    InventoryOp::CatalogSprite(sprite),
                    device.as_deref().unwrap(),
                    &identity.shared,
                    stop,
                )
            });
            let sheet = current.as_deref().or(match &catalog {
                Some(InventoryReply::CatalogSprite(sheet)) => sheet.as_ref(),
                _ => None,
            });
            (pal_sprite(&request.id, sheet, offset), None)
        }
        (
            true,
            Method::TranscriptImage {
                agent_id,
                source,
                offset,
            },
        ) => {
            let device = device.as_deref().unwrap();
            let (found, missing) = match source {
                images::Source::Image(image) => {
                    let op = InventoryOp::TranscriptImage {
                        agent_id,
                        image: image.clone(),
                    };
                    let data = match ask_inventory(op, device, &identity.shared, stop) {
                        InventoryReply::Image(data) => data,
                        reply => {
                            let frame = inventory_frame(&request.id, reply, follows);
                            return Some(Answered::Now((frame, None)));
                        }
                    };
                    let found = data
                        .and_then(|data| super::images::decode(&data))
                        .map(|bytes| {
                            let mime = pal::mime(&bytes);
                            (bytes, mime)
                        });
                    (found, format!("No image {image} in the conversation"))
                }
                images::Source::Src(src) => {
                    let op = InventoryOp::AgentFolder { agent_id };
                    let root = match ask_inventory(op, device, &identity.shared, stop) {
                        InventoryReply::AgentFolder(root) => root,
                        reply => {
                            let frame = inventory_frame(&request.id, reply, follows);
                            return Some(Answered::Now((frame, None)));
                        }
                    };
                    (
                        super::images::markdown_image(&root, &src),
                        "No image at that source in the agent's folder".to_owned(),
                    )
                }
            };
            let frame = match found {
                Some((bytes, mime)) => chunk_frame(&request.id, &bytes, mime, offset, "image's"),
                None => protocol::error(id, ErrorCode::NotFound, &missing, None),
            };
            (frame, None)
        }
        (true, Method::ListPreviews { agent_id }) => {
            let op = InventoryOp::Previews { agent_id };
            let reply = ask_inventory(op, device.as_deref().unwrap(), &identity.shared, stop);
            (inventory_frame(&request.id, reply, follows), None)
        }
        (
            true,
            Method::OpenPreview {
                agent_id,
                preview_id,
            },
        ) => {
            let device = device.as_deref().unwrap();
            // A direct URL is unreachable over the relay: no proxy, no grant.
            let Some(previews) = previews else {
                let frame = protocol::error(
                    id,
                    ErrorCode::Unsupported,
                    "Previews are not available over Relay",
                    None,
                );
                return Some(Answered::Now((frame, None)));
            };
            let pending = {
                let revoked = lock(&identity.shared.revoked);
                if revoked.contains(device) {
                    return None;
                }
                previews.begin_open()
            };
            let op = InventoryOp::Previews { agent_id };
            let reply = ask_inventory(op, device, &identity.shared, stop);
            let InventoryReply::Previews(urls) = reply else {
                return Some(Answered::Now((
                    inventory_frame(&request.id, reply, follows),
                    None,
                )));
            };
            let opened = gentle_core::remote::previews::find(&urls, &preview_id)
                .ok_or_else(|| (ErrorCode::NotFound, format!("No preview {preview_id}")))
                .and_then(|(origin, path)| pending.open(&origin, &path));
            let frame = match opened {
                Ok(url) => protocol::result(&request.id, &json!({ "url": url })),
                Err((code, message)) => protocol::error(id, code, &message, None),
            };
            (frame, None)
        }
        (
            true,
            Method::GenuiSurfaces {
                agent_id,
                id: surface,
            },
        ) => {
            let op = InventoryOp::GenuiSurfaces {
                agent_id,
                id: surface,
            };
            let reply = ask_inventory(op, device.as_deref().unwrap(), &identity.shared, stop);
            (inventory_frame(&request.id, reply, follows), None)
        }
        (true, method @ (Method::GenuiEvent { .. } | Method::Git(_))) => {
            // The extension's answer and Git commands can take time: don't hold the socket.
            let op = match method {
                Method::GenuiEvent { agent_id, event } => {
                    InventoryOp::GenuiEvent { agent_id, event }
                }
                Method::Git(request_data) => InventoryOp::Git {
                    request: request_data,
                    request_id: request.id.clone(),
                },
                _ => unreachable!(),
            };
            let device = device.as_deref().unwrap();
            let Some((reply, deadline)) = queue_inventory(op, device, &identity.shared, stop)
            else {
                return Some(Answered::Now((
                    inventory_frame(&request.id, late(), follows),
                    None,
                )));
            };
            waiting.push(Waiting {
                id: request.id,
                reply,
                deadline,
            });
            return Some(Answered::Later);
        }
        (true, Method::Unsubscribe { agent_id }) => {
            follows.remove(&agent_id);
            (protocol::result(&request.id, &json!({})), None)
        }
        (
            true,
            Method::UploadBegin {
                agent_id,
                name,
                size,
            },
        ) => (
            uploads::frame(&request.id, uploads.begin(agent_id, &name, size)),
            None,
        ),
        (
            true,
            Method::UploadChunk {
                upload_id,
                offset,
                data,
            },
        ) => (
            uploads::frame(&request.id, uploads.chunk(&upload_id, offset, &data)),
            None,
        ),
        (true, Method::UploadEnd { upload_id }) => {
            (uploads::frame(&request.id, uploads.end(&upload_id)), None)
        }
        (true, Method::UploadCancel { upload_id }) => (
            uploads::frame(&request.id, uploads.cancel(&upload_id).map(|()| json!({}))),
            None,
        ),
        (
            true,
            method @ (Method::ListAgents
            | Method::StartTab { .. }
            | Method::Subscribe { .. }
            | Method::GetJobOutput { .. }
            | Method::GetSubagentActivity { .. }
            | Method::CancelJob { .. }
            | Method::Prompt { .. }
            | Method::Stop { .. }
            | Method::Answer { .. }
            | Method::SetPermissionMode { .. }
            | Method::SetModel { .. }
            | Method::SetThinkingLevel { .. }
            | Method::Compact { .. }
            | Method::SwitchAccount { .. }
            | Method::AccountUsage { .. }
            | Method::SetReviewMode { .. }
            | Method::ConfirmReviewMode { .. }
            | Method::ListSessions { .. }
            | Method::ResumeSession { .. }
            | Method::NewSession { .. }
            | Method::CloseSession { .. }
            | Method::WorkspaceGroup(_)
            | Method::UsageStats { .. }
            | Method::GetProfiles { .. }
            | Method::ProfileAction { .. }
            | Method::ListDir { .. }
            | Method::ReadFile { .. }
            | Method::ListPals { .. }
            | Method::SelectPal { .. }
            | Method::EngramMemories { .. }
            | Method::EngramMemory { .. }
            | Method::EngramSync { .. }
            | Method::EngramUnignore { .. }),
        ) => {
            let mut referenced = Vec::new();
            let op = match method {
                Method::Prompt {
                    agent_id,
                    text,
                    attachments,
                } if !attachments.is_empty() => {
                    let (images, files) = match uploads.resolve(&agent_id, &attachments) {
                        Ok(found) => found,
                        Err((code, message)) => {
                            return Some(Answered::Now((
                                protocol::error(id, code, &message, None),
                                None,
                            )));
                        }
                    };
                    referenced = attachments;
                    InventoryOp::Prompt {
                        agent_id,
                        text,
                        images,
                        files,
                    }
                }
                Method::StartTab { tab_id } => InventoryOp::Start(tab_id),
                Method::Subscribe { agent_id } => InventoryOp::Follow(agent_id),
                Method::ListAgents => InventoryOp::List,
                Method::ListSessions {
                    workspace_id,
                    cursor,
                } => InventoryOp::ListSessions {
                    workspace_id,
                    cursor,
                },
                Method::ResumeSession {
                    workspace_id,
                    session_id,
                } => InventoryOp::ResumeSession {
                    workspace_id,
                    session_id,
                },
                Method::NewSession { workspace_id } => InventoryOp::NewSession { workspace_id },
                Method::CloseSession { tab_id } => InventoryOp::CloseSession { tab_id },
                Method::WorkspaceGroup(method) => InventoryOp::WorkspaceGroup(method),
                method @ (Method::UsageStats { .. }
                | Method::GetProfiles { .. }
                | Method::ProfileAction { .. }
                | Method::EngramMemories { .. }
                | Method::EngramMemory { .. }
                | Method::EngramSync { .. }
                | Method::EngramUnignore { .. }) => {
                    // Reading usage or running a profile operation can take
                    // a while: don't hold the socket.
                    let op = match method {
                        Method::UsageStats { range, refresh } => {
                            InventoryOp::Usage { range, refresh }
                        }
                        Method::GetProfiles { agent_id } => InventoryOp::Profiles {
                            agent_id,
                            action: None,
                        },
                        Method::ProfileAction { agent_id, action } => InventoryOp::Profiles {
                            agent_id,
                            action: Some(action),
                        },
                        Method::EngramMemories { agent_id, query } => InventoryOp::Engram {
                            agent_id,
                            op: EngramOp::Memories(query),
                        },
                        Method::EngramMemory { agent_id, id } => InventoryOp::Engram {
                            agent_id,
                            op: EngramOp::Memory(id),
                        },
                        Method::EngramSync { agent_id } => InventoryOp::Engram {
                            agent_id,
                            op: EngramOp::Sync,
                        },
                        Method::EngramUnignore { agent_id } => InventoryOp::Engram {
                            agent_id,
                            op: EngramOp::Unignore,
                        },
                        _ => unreachable!("matched above"),
                    };
                    let device = device.as_deref().unwrap();
                    let Some((reply, deadline)) =
                        queue_inventory(op, device, &identity.shared, stop)
                    else {
                        return Some(Answered::Now((
                            inventory_frame(&request.id, late(), follows),
                            None,
                        )));
                    };
                    waiting.push(Waiting {
                        id: request.id,
                        reply,
                        deadline,
                    });
                    return Some(Answered::Later);
                }
                Method::ListDir { agent_id, path } => InventoryOp::ListDir { agent_id, path },
                Method::ReadFile { agent_id, path } => InventoryOp::ReadFile { agent_id, path },
                Method::ListPals { cursor } => InventoryOp::ListPals(cursor),
                Method::SelectPal { pal_id } => InventoryOp::SelectPal(pal_id),
                method => InventoryOp::Control(method),
            };
            let reply = ask_inventory(op, device.as_deref().unwrap(), &identity.shared, stop);
            if matches!(reply, InventoryReply::Done) {
                uploads.sent(&referenced);
            }
            (inventory_frame(&request.id, reply, follows), None)
        }
        (true, Method::Terminal(method)) => {
            let input_size = match &method {
                TerminalMethod::Input { terminal_id, .. } => {
                    terminals.get(terminal_id).map(|entry| entry.phone_size)
                }
                _ => None,
            };
            let reply = ask_inventory(
                InventoryOp::Terminal {
                    method: method.clone(),
                    request_id: request.id.clone(),
                    input_size,
                },
                device.as_deref().unwrap(),
                &identity.shared,
                stop,
            );
            match (method, &reply) {
                (
                    TerminalMethod::Attach { terminal_id, size },
                    InventoryReply::TerminalAttached(_, feed),
                ) => {
                    terminals.insert(
                        terminal_id,
                        TerminalFollow {
                            feed: feed.clone(),
                            phone_size: size,
                        },
                    );
                }
                (TerminalMethod::Resize { terminal_id, size }, InventoryReply::Done) => {
                    if let Some(entry) = terminals.get_mut(&terminal_id) {
                        entry.phone_size = size;
                    }
                }
                (TerminalMethod::Detach { terminal_id }, InventoryReply::Done) => {
                    terminals.remove(&terminal_id);
                }
                _ => {}
            }
            (inventory_frame(&request.id, reply, follows), None)
        }
        (true, _) => (
            protocol::error(id, ErrorCode::Unsupported, "Not available yet", None),
            None,
        ),
    }))
}

fn terminal_frame(terminal_id: String, delivery: Delivery) -> String {
    use base64::Engine as _;
    use protocol::Event;
    let event = match delivery {
        Delivery::Output { offset, bytes } => Event::TermOutput {
            terminal_id,
            offset,
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
        },
        Delivery::Size(TerminalSize { cols, rows }) => Event::TermSize {
            terminal_id,
            cols,
            rows,
        },
        Delivery::Resync => Event::TermResync { terminal_id },
        Delivery::Exit(code) => Event::TermExit { terminal_id, code },
    };
    event.frame()
}

/// The response frame for the desktop's `reply` to request `request_id`.
fn inventory_frame(
    request_id: &str,
    reply: InventoryReply,
    follows: &mut HashMap<String, Follow>,
) -> String {
    let id = Some(request_id);
    match reply {
        InventoryReply::Done => protocol::result(request_id, &json!({})),
        InventoryReply::TerminalOpened(opened) => protocol::result(request_id, &opened),
        InventoryReply::TerminalAttached(attached, _) => protocol::result(request_id, &attached),
        InventoryReply::ModeSet(mode) => protocol::result(request_id, &mode),
        InventoryReply::ModelSet(model) => protocol::result(request_id, &model),
        InventoryReply::LevelSet(level) => protocol::result(request_id, &level),
        InventoryReply::ReviewConfirm(confirm) => protocol::result(request_id, &confirm),
        InventoryReply::ReviewSet(set) => protocol::result(request_id, &set),
        InventoryReply::JobOutput(output) => protocol::result(request_id, &output),
        InventoryReply::SubagentActivity(read) => protocol::result(request_id, &read),
        InventoryReply::Folder(folder) => {
            let result = protocol::result(request_id, &folder);
            if result.len() > MAX_FRAME {
                protocol::error(
                    id,
                    ErrorCode::NotReady,
                    "The folder listing exceeds the frame limit",
                    None,
                )
            } else {
                result
            }
        }
        InventoryReply::Agents(agents) => reply_frame(request_id, agents).unwrap_or_else(|| {
            protocol::error(
                id,
                ErrorCode::NotReady,
                "The agent inventory exceeds the frame limit",
                None,
            )
        }),
        InventoryReply::Listening(_) => {
            unreachable!("only authentication requests a dialog listener")
        }
        InventoryReply::Started(started) => protocol::result(request_id, &started),
        InventoryReply::Sessions(sessions) => {
            let result = protocol::result(request_id, &sessions);
            if result.len() > MAX_FRAME {
                protocol::error(
                    id,
                    ErrorCode::NotReady,
                    "The session page exceeds the frame limit",
                    None,
                )
            } else {
                result
            }
        }
        InventoryReply::Resumed(resumed) => protocol::result(request_id, &resumed),
        InventoryReply::GroupCreated(id) => protocol::result(request_id, &json!({"groupId": id})),
        InventoryReply::Usage(report) => {
            let result = protocol::result(request_id, &report);
            if result.len() > MAX_FRAME {
                protocol::error(
                    id,
                    ErrorCode::NotReady,
                    "The usage report exceeds the frame limit",
                    None,
                )
            } else {
                result
            }
        }
        InventoryReply::FilePreview(checked) => protocol::result(request_id, &checked.preview),
        InventoryReply::PalCatalog(catalog) => protocol::result(request_id, &catalog),
        InventoryReply::PalSelected(id) => protocol::result(request_id, &json!({"selectedId": id})),
        InventoryReply::CatalogSprite(_) => unreachable!("only pal_sprite asks for the sheet"),
        InventoryReply::Profiles(profiles) => bounded(request_id, &profiles, "profiles"),
        InventoryReply::ProfileDone(done) => bounded(request_id, &done, "profiles"),
        InventoryReply::Engram(result) => bounded(request_id, &result, "memories"),
        InventoryReply::Previews(urls) => bounded(
            request_id,
            &gentle_core::remote::previews::list(&urls),
            "previews",
        ),
        InventoryReply::GenuiSurfaces(snapshots) => {
            gentle_core::remote::genui::surfaces_frame(request_id, snapshots)
        }
        InventoryReply::GenuiOutcome(outcome) => {
            gentle_core::remote::genui::outcome_frame(request_id, outcome)
        }
        InventoryReply::Git(Ok(value)) => bounded(request_id, &value, "Git results"),
        InventoryReply::Git(Err(failure)) => {
            protocol::error(id, failure.code, &failure.message, failure.data)
        }
        InventoryReply::Error(code, message) => protocol::error(id, code, &message, None),
        InventoryReply::Image(_) | InventoryReply::AgentFolder(_) => {
            unreachable!("only transcript_image asks for these")
        }
        InventoryReply::Following {
            agent_id,
            transcript,
        } => {
            // The loop delivers this reply before sending the snapshot.
            let follow = follows.entry(agent_id).or_insert_with(|| Follow {
                transcript: transcript.clone(),
                subscription: Subscription::default(),
                snapshot: true,
            });
            follow.transcript = transcript;
            follow.snapshot = true;
            protocol::result(request_id, &json!({}))
        }
    }
}

/// `result` as a response, or `not_ready` when it cannot fit a frame.
fn bounded(request_id: &str, result: &impl serde::Serialize, what: &str) -> String {
    let frame = protocol::result(request_id, result);
    if frame.len() > MAX_FRAME {
        protocol::error(
            Some(request_id),
            ErrorCode::NotReady,
            &format!("The {what} exceed the frame limit"),
            None,
        )
    } else {
        frame
    }
}

/// `pal_sprite`'s response: part of a live or catalog sheet.
fn pal_sprite(request_id: &str, sprite: Option<&PalSprite>, offset: u64) -> String {
    let Some(sprite) = sprite else {
        return protocol::error(
            Some(request_id),
            ErrorCode::NotFound,
            "Unknown or stale sprite; use the latest pal event's",
            None,
        );
    };
    chunk_frame(request_id, &sprite.bytes, sprite.mime, offset, "sprite's")
}

/// A `{data, offset, total, mime}` response with `bytes` from `offset`
/// (`pal_sprite`, `transcript_image`); `bad_request` at or past their end,
/// naming them as `whose` (`sprite's`).
fn chunk_frame(
    request_id: &str,
    bytes: &[u8],
    mime: &'static str,
    offset: u64,
    whose: &str,
) -> String {
    use base64::Engine as _;
    let total = bytes.len();
    let Some(range) = pal::chunk_range(total, offset) else {
        return protocol::error(
            Some(request_id),
            ErrorCode::BadRequest,
            &format!("offset must be below the {whose} {total} bytes"),
            None,
        );
    };
    let chunk = pal::Chunk {
        data: base64::engine::general_purpose::STANDARD.encode(&bytes[range]),
        offset,
        total: total as u64,
        mime,
    };
    protocol::result(request_id, &chunk)
}

fn seed_dialogs(device: &str, shared: &Shared, stop: &Arc<AtomicBool>) -> Option<DialogListener> {
    match ask_inventory(InventoryOp::ListenDialogs, device, shared, stop) {
        InventoryReply::Listening(listener) => Some(listener),
        _ => None,
    }
}

fn ask_inventory(
    op: InventoryOp,
    device: &str,
    shared: &Shared,
    stop: &Arc<AtomicBool>,
) -> InventoryReply {
    if let Some((reply, deadline)) = queue_inventory(op, device, shared, stop) {
        while !stop.load(Ordering::Relaxed) && !is_revoked(Some(device), shared) {
            let wait = lock(&deadline).map_or(TICK, |deadline| {
                deadline.saturating_duration_since(Instant::now()).min(TICK)
            });
            if wait.is_zero() {
                break;
            }
            match reply.recv_timeout(wait) {
                Ok(reply) => return reply,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    late()
}

/// Hand `op` to the desktop: its reply's receiver and deadline, `None` when
/// it can't take it now.
fn queue_inventory(
    op: InventoryOp,
    device: &str,
    shared: &Shared,
    stop: &Arc<AtomicBool>,
) -> Option<(mpsc::Receiver<InventoryReply>, Deadline)> {
    let (ask, reply) = InventoryAsk::new(op, stop, device);
    let deadline = ask.deadline.clone();
    (ask.is_current(shared) && shared.inventory.try_send(ask).is_ok()).then_some((reply, deadline))
}

fn late() -> InventoryReply {
    InventoryReply::Error(
        ErrorCode::NotReady,
        "The desktop did not answer in time".into(),
    )
}

fn unauthorized(id: Option<&str>) -> String {
    protocol::error(
        id,
        ErrorCode::Unauthorized,
        "Say hello with a paired device's token first",
        None,
    )
}

/// `pair`: spend the QR code, ask the desktop user, and seed dialog replay
/// before saving the phone with a new token. Over the relay only its own
/// QR's code pairs, and the device is bound to the handshake's phone key.
#[allow(clippy::too_many_arguments)]
fn pair(
    id: &str,
    code: &str,
    phone: DeviceInfo,
    device: &mut Option<String>,
    dialogs: &mut Option<DialogListener>,
    identity: &Identity,
    stop: &Arc<AtomicBool>,
    via: Via,
) -> Option<ReplyFrame> {
    let refuse = |code, message: &'static str| {
        Some((
            protocol::error(Some(id), code, message, None),
            Some((close::PAIRING, message)),
        ))
    };
    let (redeemed, relay) = match via {
        Via::Direct => {
            let redeemed = lock(&identity.shared.pairing)
                .as_mut()
                .is_some_and(|pairing| pairing.redeem(code, now_ms()).is_ok());
            (redeemed, None)
        }
        Via::Relay { phone, invitation } => {
            let keys = identity
                .shared
                .relay
                .redeem(invitation, code)
                .map(|admission| RelayKeys {
                    noise: gentle_core::remote::relay::hex(&phone),
                    admission,
                });
            (keys.is_some(), keys)
        }
    };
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
    let listener = seed_dialogs(&device_id, &identity.shared, stop)?;
    let new_device = Device {
        id: device_id.clone(),
        name: phone.name,
        platform: phone.platform,
        token_sha256: match via {
            Via::Direct => token_hash(&token),
            Via::Relay { .. } => relay_token_hash(&token),
        },
        paired_at_ms: now_ms(),
        last_seen_ms: None,
        expo_token: None,
        push_language: None,
        relay,
    };
    let saved = if new_device.relay.is_some() {
        super::devices::add_relay(store, new_device).map(|replaced| {
            for id in replaced {
                identity.shared.revoke(id);
            }
            identity.shared.relay.changed();
        })
    } else {
        super::devices::add(store, new_device)
    };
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
    let _ = identity.shared.changed.try_send(Change::Paired);
    *device = Some(device_id);
    *dialogs = Some(listener);
    Some((protocol::result(id, &paired), None))
}

/// The id of the paired device `token` belongs to, on the route it was
/// paired: over the relay, only with that phone's Noise key.
fn paired(store: Option<&Path>, token: &str, via: Via) -> Option<String> {
    let devices = super::devices::read(store?).ok()?;
    let device = devices.find(&match via {
        Via::Direct => token_hash(token),
        Via::Relay { .. } => relay_token_hash(token),
    })?;
    let allowed = match (via, &device.relay) {
        (Via::Direct, None) => true,
        (Via::Relay { phone, .. }, Some(keys)) => {
            keys.noise == gentle_core::remote::relay::hex(&phone)
        }
        _ => false,
    };
    allowed.then(|| device.id.clone())
}

/// Send `message`, a tick at a time so a phone that stops reading can't hold
/// the thread: `false` (drop the connection) on stop, revoke, or write timeout.
fn deliver(
    socket: &mut impl Link,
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
fn close(socket: &mut impl Link, code: CloseCode, reason: &str) {
    let _ = socket.close(CloseFrame {
        code,
        reason: reason.to_owned().into(),
    });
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
    use std::io;
    use std::net::TcpStream;
    use std::path::Path;
    use std::time::Duration;

    use serde_json::{Value, json};
    use tungstenite::protocol::frame::coding::CloseCode;
    use tungstenite::stream::MaybeTlsStream;
    use tungstenite::{Message, WebSocket};

    use gentle_core::remote::profiles::{
        Action as ProfileAction, ActionDone, Export, Profiles, ScreenState,
    };
    use gentle_core::remote::usage::{
        Limit, Provider, ProviderStatus, Stats, Subscription, SubscriptionState, UsageReport,
        Window,
    };
    use gentle_core::usage::stats::{StatsRange, aggregate_stats};

    use super::super::{FixtureFolder, devices};
    use super::*;

    type Client = WebSocket<MaybeTlsStream<TcpStream>>;

    /// A data folder with one paired phone whose token is `secret`.
    fn folder(name: &str) -> FixtureFolder {
        let dir = FixtureFolder::new(name);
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
        async_channel::Receiver<Change>,
    ) {
        let (inventory, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let parts = start_with_inventory(dir, inventory);
        drop(requests);
        parts
    }

    fn start_with_inventory(
        dir: &Path,
        inventory: async_channel::Sender<InventoryAsk>,
    ) -> (
        Server,
        Arc<Shared>,
        async_channel::Receiver<Ask>,
        async_channel::Receiver<Change>,
    ) {
        start_with_pending_dialogs(dir, inventory, Arc::default())
    }

    fn sharing_state(
        inventory: async_channel::Sender<InventoryAsk>,
        asks: async_channel::Sender<Ask>,
        changed: async_channel::Sender<Change>,
    ) -> Shared {
        Shared {
            inventory,
            dialog_listeners: Default::default(),
            latest_inventory: Mutex::new(None),
            latest_pal: Mutex::new(None),
            pal_sprite: Mutex::new(None),
            transcripts: Default::default(),
            pairing: Mutex::new(None),
            asks,
            changed,
            revoked: Mutex::new(HashSet::new()),
            preview_registries: Default::default(),
            connections: Default::default(),
            relay: Default::default(),
        }
    }

    fn start_with_pending_dialogs(
        dir: &Path,
        inventory: async_channel::Sender<InventoryAsk>,
        pending: Arc<Mutex<Vec<protocol::Workspace>>>,
    ) -> (
        Server,
        Arc<Shared>,
        async_channel::Receiver<Ask>,
        async_channel::Receiver<Change>,
    ) {
        let (changed, heard) = async_channel::unbounded();
        let (asks, asked) = async_channel::unbounded();
        let (requests, ui) = async_channel::bounded(INVENTORY_QUEUE);
        let shared = Arc::new(sharing_state(requests, asks, changed));
        let weak = Arc::downgrade(&shared);
        std::thread::spawn(move || {
            while let Ok(ask) = ui.recv_blocking() {
                if ask.op == InventoryOp::ListenDialogs {
                    let Some(shared) = weak.upgrade() else { break };
                    let pending = lock(&pending);
                    let listener = shared.listen_dialogs(pending.clone());
                    let _ = ask.answer.send(InventoryReply::Listening(listener));
                } else {
                    let _ = inventory.try_send(ask);
                }
            }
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

    fn authenticate(server: &Server) -> Client {
        let mut client = connect(server);
        send(&mut client, hello("secret"));
        assert_eq!(reply(&mut client)["result"]["device"]["id"], "d1");
        client
    }

    #[test]
    fn push_registration_updates_only_the_authenticated_device_and_requires_a_field() {
        let dir = folder("register-push");
        let path = dir.join("remote-devices.json");
        let original = std::fs::read_to_string(&path).unwrap();
        let mut store: Value = serde_json::from_str(&original).unwrap();
        store["devices"].as_array_mut().unwrap().push(json!({
            "id": "other", "name": "Other", "platform": "ios",
            "tokenSha256": token_hash("other"), "pairedAtMs": 2, "expoToken": "other-token"
        }));
        std::fs::write(&path, store.to_string()).unwrap();
        let request = |params: Value| json!({"id":"push","method":"register_push","params":params});
        let server = start(&dir);
        let mut client = connect(&server);
        send(&mut client, request(json!({"expoToken":"phone-token"})));
        assert_eq!(
            reply(&mut client),
            json!({"id":"push","error":{"code":"unauthorized",
            "message":"Say hello with a paired device's token first"}})
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), store.to_string());

        send(&mut client, hello("secret"));
        assert_eq!(reply(&mut client)["result"]["device"]["id"], "d1");
        send(&mut client, request(json!({"expoToken":"phone-token"})));
        assert_eq!(reply(&mut client), json!({"id":"push","result":{}}));
        store["devices"][0]["expoToken"] = json!("phone-token");
        let registered = std::fs::read_to_string(&path).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&registered).unwrap(), store);
        for (language, expected) in [
            (Some(json!("es")), Some("es")),
            (Some(json!("en")), Some("en")),
            (Some(json!("es")), Some("es")),
            (Some(json!("es-AR")), None),
            (Some(json!("es")), Some("es")),
            (Some(json!(7)), None),
            (Some(json!("es")), Some("es")),
            (Some(json!({"es":null})), None),
            (Some(json!("es")), Some("es")),
            (None, None),
        ] {
            let mut params = json!({"expoToken":"phone-token"});
            if let Some(language) = language {
                params["language"] = language;
            }
            send(&mut client, request(params));
            assert_eq!(reply(&mut client), json!({"id":"push","result":{}}));
            if let Some(expected) = expected {
                store["devices"][0]["pushLanguage"] = json!(expected);
            } else {
                store["devices"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("pushLanguage");
            }
            assert_eq!(
                serde_json::from_str::<Value>(&std::fs::read_to_string(&path).unwrap()).unwrap(),
                store
            );
        }

        let registered = std::fs::read_to_string(&path).unwrap();
        send(&mut client, request(json!({"language":"es"})));
        assert_eq!(
            reply(&mut client),
            json!({"id":"push","error":{"code":"bad_request",
            "message":"Bad params: missing field `expoToken`"}})
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), registered);

        send(&mut client, request(json!({"expoToken":null})));
        assert_eq!(reply(&mut client), json!({"id":"push","result":{}}));
        store["devices"][0]
            .as_object_mut()
            .unwrap()
            .remove("expoToken");
        assert_eq!(
            serde_json::from_str::<Value>(&std::fs::read_to_string(&path).unwrap()).unwrap(),
            store
        );
    }

    #[test]
    fn push_registration_does_not_overwrite_a_damaged_store() {
        let dir = folder("register-damaged");
        let server = start(&dir);
        let mut client = authenticate(&server);
        let path = dir.join("remote-devices.json");
        std::fs::write(&path, "{not json").unwrap();
        send(
            &mut client,
            json!({"id":"push","method":"register_push","params":{"expoToken":"phone-token"}}),
        );
        assert_eq!(
            reply(&mut client),
            json!({"id":"push","error":{"code":"not_ready",
            "message":"Could not save the push token"}})
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not json");
    }

    fn install_bridge(
        dir: &Path,
        bridge: &mut super::super::Bridge,
    ) -> async_channel::Receiver<Change> {
        let (server, _, _, changes) = start_sharing(dir);
        // Socket workers use a separate Shared so they don't wake GPUI's test scheduler.
        bridge.shared.track_connections(&server.connections);
        bridge.server = Some(server);
        bridge.enabled = Some(Arc::new(()));
        changes
    }

    #[gpui::test]
    fn the_bridge_holds_one_inhibitor_until_the_last_phone_leaves_or_it_stops(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::super::{Bridge, apply};
        use std::{cell::Cell, rc::Rc};

        let dir = folder("phone-keep-awake");
        let events = Rc::new(Cell::new((0, 0)));
        let (unauthed, changes) = cx.update(|cx| {
            let mut bridge = Bridge::new(cx);
            bridge.awake_events = Some(events.clone());
            let changes = install_bridge(&dir, &mut bridge);
            let client = connect(bridge.server.as_ref().unwrap());
            cx.set_global(bridge);
            (client, changes)
        });
        let forward_change = |cx: &mut gpui::TestAppContext| {
            // GPUI's deterministic test scheduler forbids waking it from the
            // real socket worker. Relay the existing signal on the test thread.
            let deadline = Instant::now() + Duration::from_secs(2);
            let change = loop {
                if let Ok(change) = changes.try_recv() {
                    break change;
                }
                assert!(Instant::now() < deadline, "missing connection notification");
                std::thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(change, Change::Connections);
            cx.update(|cx| {
                cx.global::<Bridge>()
                    .shared
                    .changed
                    .try_send(change)
                    .unwrap()
            });
            cx.run_until_parked();
        };
        assert!(changes.is_empty());
        assert_eq!(events.get(), (0, 0));
        let authenticate_phone = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| authenticate(cx.global::<Bridge>().server.as_ref().unwrap()))
        };
        let first = authenticate_phone(cx);
        forward_change(cx);
        assert_eq!(events.get(), (1, 0));
        let second = authenticate_phone(cx);
        forward_change(cx);
        assert_eq!(events.get(), (1, 0));
        drop(first);
        forward_change(cx);
        assert_eq!(events.get(), (1, 0));
        drop(second);
        forward_change(cx);
        assert_eq!(events.get(), (1, 1));
        let mut last = authenticate_phone(cx);
        forward_change(cx);
        assert_eq!(events.get(), (2, 1));
        cx.update(|cx| apply(false, cx));
        assert_eq!(events.get(), (2, 2));
        assert_eq!(closed_with(&mut last), CloseCode::Away);
        drop(unauthed);
    }

    fn push_routing_ids(
        cx: &mut gpui::TestAppContext,
        dir: &Path,
        tokens: &[&str],
    ) -> (Value, Vec<Value>) {
        // Serve the real UI inventory without waking the GPUI test scheduler
        // from the socket thread, as in install_bridge.
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(dir, tx);
        let mut observer = authenticate(&server);
        let inventory = request_inventory(
            &mut observer,
            &requests,
            cx.update(|cx| super::super::inventory::list(cx)),
        );
        assert_eq!(inventory["id"], "l");
        let devices = tokens
            .iter()
            .map(|token| {
                let mut phone = connect(&server);
                send(&mut phone, hello(token));
                let device = reply(&mut phone)["result"]["device"]["id"].clone();
                assert!(device.is_string());
                device
            })
            .collect();
        (inventory["result"]["workspaces"].clone(), devices)
    }

    #[gpui::test]
    fn session_pushes_are_content_free_and_skip_connected_or_unregistered_phones(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::super::Bridge;
        use crate::features::workspace::with_remote_test_workspace;

        let dir = folder("session-push");
        let path = dir.join("remote-devices.json");
        let mut initial: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        initial["devices"][0]["expoToken"] = json!("connected");
        for (id, token, language) in [
            ("expired", Some("expired-token"), None),
            ("away", Some("away-token"), Some("es")),
            ("english", Some("english-token"), Some("en")),
            ("no-token", None, None),
        ] {
            let mut device = json!({"id":id,"name":id,"platform":"ios","tokenSha256":token_hash(id),"pairedAtMs":1});
            if let Some(token) = token {
                device["expoToken"] = json!(token);
            }
            if let Some(language) = language {
                device["pushLanguage"] = json!(language);
            }
            initial["devices"].as_array_mut().unwrap().push(device);
        }
        std::fs::write(&path, initial.to_string()).unwrap();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let _phone = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
            let observed = sent.clone();
            let mut bridge = Bridge::with_push_sender(
                cx,
                Some(path.clone()),
                Arc::new(move |body| {
                    let ticket = if body["to"] == "expired-token" {
                        json!({"data":{"status":"error","details":{"error":"DeviceNotRegistered"}}})
                    } else {
                        json!({"data":{"status":"ok","id":"ticket"}})
                    };
                    lock(&observed).push(body);
                    Ok(ticket)
                }),
            );
            install_bridge(&dir, &mut bridge);
            let phone = authenticate(bridge.server.as_ref().unwrap());
            cx.set_global(bridge);
            phone
        });
        let root = dir.join("missing-cwd");
        let agent_window = std::rc::Rc::new(std::cell::RefCell::new(None));
        let selected = agent_window.clone();
        with_remote_test_workspace(cx, root.clone(), vec![], move |workspace, window, cx| {
            let scope = window.window_handle().window_id().as_u64();
            let owner = &workspace.remote_workspaces(scope, cx)[1];
            let started = workspace
                .resume_remote_tab(&owner.id, root.join("unused.jsonl"), window, cx)
                .unwrap();
            let agent = workspace
                .remote_session(&started.agent_ids[0])
                .unwrap()
                .clone();
            *selected.borrow_mut() = Some((agent.clone(), window.window_handle()));
            agent.update(cx, |view, cx| {
                view.receive_for_test(
                    vec![pi_rpc::Incoming::Ui(pi_rpc::UiRequest {
                        id: "desktop-only".into(),
                        timeout: None,
                        method: pi_rpc::UiMethod::Select {
                            title: "private dialog".into(),
                            options: ["a", "b"]
                                .map(|suffix| format!("{}{suffix}", "x".repeat(16 * 1024)))
                                .into(),
                        },
                    })],
                    window,
                    cx,
                )
            });
        });
        cx.run_until_parked();
        let (agent, handle) = agent_window.borrow_mut().take().unwrap();
        cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| {
                    agent.update(cx, |view, cx| {
                        view.receive_for_test(
                            vec![
                                pi_rpc::Incoming::Event(
                                    json!({"type":"agent_end","text":"private output"}),
                                ),
                                pi_rpc::Incoming::Event(
                                    json!({"type":"agent_settled","aborted":true}),
                                ),
                                pi_rpc::Incoming::Event(
                                    json!({"type":"agent_settled","output":"private output"}),
                                ),
                            ],
                            window,
                            cx,
                        )
                    });
                })
                .unwrap();
        });
        cx.run_until_parked();
        let (workspaces, devices) = push_routing_ids(cx, &dir, &["expired", "away", "english"]);
        let [expired, away, english] = devices.as_slice() else {
            unreachable!();
        };
        let owner = &workspaces[1];
        assert_eq!(owner["name"], "Saved");
        let workspace = &owner["id"];
        let agent = &owner["tabs"][0]["agents"][0]["id"];
        assert!(workspace.is_string() && agent.is_string());

        let mut actual = lock(&sent).clone();
        actual.sort_by_key(Value::to_string);
        let mut expected = [
            ("away-token", "te necesita", "needs_you", away),
            ("expired-token", "needs you", "needs_you", expired),
            ("english-token", "needs you", "needs_you", english),
            ("away-token", "terminó", "finished", away),
            ("english-token", "finished", "finished", english),
        ]
        .map(|(to, body, kind, device)| {
            json!({"to":to,"title":"Saved","body":body,"data":{
                "kind":kind,"device":device,"workspaceId":workspace,"agentId":agent
            }})
        });
        expected.sort_by_key(Value::to_string);
        assert_eq!(actual, expected);
        initial["devices"][1]
            .as_object_mut()
            .unwrap()
            .remove("expoToken");
        assert_eq!(
            serde_json::from_str::<Value>(&std::fs::read_to_string(&path).unwrap()).unwrap(),
            initial
        );
    }

    fn push_batch_store(dir: &Path) -> PathBuf {
        let path = dir.join("remote-devices.json");
        for (id, name, token) in [("d1", "First", "first"), ("d2", "Next", "next")] {
            devices::add(
                &path,
                Device {
                    id: id.into(),
                    name: name.into(),
                    platform: protocol::Platform::Ios,
                    token_sha256: token_hash(token),
                    paired_at_ms: 1,
                    last_seen_ms: None,
                    expo_token: Some(format!("{token}-token")),
                    push_language: None,
                    relay: None,
                },
            )
            .unwrap();
        }
        path
    }

    fn assert_next_phone_skipped(
        name: &str,
        during_first_post: impl Fn(&Path, &Server, &Shared) + Send + Sync + 'static,
    ) {
        use super::super::push;
        use gentle_core::remote::push::{Kind, Target};

        let dir = FixtureFolder::new(name);
        let path = push_batch_store(&dir);
        let (server, shared, _, _) = start_sharing(&dir);
        let permit = Arc::new(());
        let active = Arc::downgrade(&permit);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let send: push::Sender = {
            let (sent, shared, path) = (sent.clone(), shared.clone(), path.clone());
            Arc::new(move |body| {
                let token = body["to"].as_str().unwrap().to_owned();
                if token == "first-token" {
                    during_first_post(&path, &server, &shared);
                }
                lock(&sent).push(token);
                Ok(json!({"data":{"status":"ok","id":"ticket"}}))
            })
        };
        let target = Target {
            workspace_name: "Work".into(),
            workspace_id: "w1".into(),
            agent_id: None,
        };
        push::deliver(&path, &target, Kind::Finished, &shared, &active, &send);
        assert_eq!(*lock(&sent), ["first-token"]);
    }

    #[test]
    fn revocation_during_an_earlier_post_skips_the_next_phone() {
        assert_next_phone_skipped("revoked-during-push", |_, _, shared| {
            shared.revoke("d2".into());
        });
    }

    #[test]
    fn removal_during_an_earlier_post_skips_the_next_phone() {
        assert_next_phone_skipped("removed-during-push", |path, _, _| {
            assert_eq!(devices::remove(path, "d2"), Ok(true));
        });
    }

    #[test]
    fn registration_changed_during_an_earlier_post_skips_the_next_phone() {
        assert_next_phone_skipped("token-changed-during-push", |path, _, _| {
            assert_eq!(
                devices::set_push_token(path, "d2", Some("new-token".into()), None, None),
                Ok(true)
            );
        });
    }

    #[test]
    fn authentication_during_an_earlier_post_skips_the_next_phone() {
        let connected = Mutex::new(None);
        assert_next_phone_skipped("connected-during-push", move |_, server, _| {
            let mut phone = connect(server);
            send(&mut phone, hello("next"));
            assert_eq!(reply(&mut phone)["result"]["device"]["id"], "d2");
            *lock(&connected) = Some(phone);
        });
    }

    #[gpui::test]
    fn turning_off_during_an_earlier_post_skips_the_next_phone(cx: &mut gpui::TestAppContext) {
        use super::super::{Bridge, apply, push};
        use gentle_core::remote::push::{Kind, Target};

        let dir = FixtureFolder::new("off-during-push");
        let path = push_batch_store(&dir);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (started, posting) = mpsc::channel();
        let (resume, resumed) = mpsc::channel();
        let resumed = Mutex::new(resumed);
        let (shared, active, sender) = cx.update(|cx| {
            let observed = sent.clone();
            let mut bridge = Bridge::with_push_sender(
                cx,
                Some(path.clone()),
                Arc::new(move |body| {
                    let token = body["to"].as_str().unwrap().to_owned();
                    if token == "first-token" {
                        started.send(()).unwrap();
                        lock(&resumed).recv_timeout(Duration::from_secs(5)).unwrap();
                    }
                    lock(&observed).push(token);
                    Ok(json!({"data":{"status":"ok","id":"ticket"}}))
                }),
            );
            install_bridge(&dir, &mut bridge);
            let delivery = (
                bridge.shared.clone(),
                Arc::downgrade(bridge.enabled.as_ref().unwrap()),
                bridge.push_sender.clone(),
            );
            cx.set_global(bridge);
            delivery
        });
        let target = Target {
            workspace_name: "Work".into(),
            workspace_id: "w1".into(),
            agent_id: None,
        };
        std::thread::scope(|scope| {
            scope
                .spawn(|| push::deliver(&path, &target, Kind::Finished, &shared, &active, &sender));
            posting.recv_timeout(Duration::from_secs(5)).unwrap();
            cx.update(|cx| apply(false, cx));
            resume.send(()).unwrap();
        });
        assert_eq!(*lock(&sent), ["first-token"]);
    }

    #[cfg(unix)]
    #[gpui::test]
    fn a_floating_agent_sends_a_content_free_push_for_its_owning_workspace(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::super::Bridge;
        use crate::features::workspace::with_remote_test_workspace;

        let dir = folder("floating-push");
        let path = dir.join("remote-devices.json");
        assert_eq!(
            devices::set_push_token(&path, "d1", Some("away-token".into()), None, None),
            Ok(true)
        );
        let sent = Arc::new(Mutex::new(Vec::new()));
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
            let observed = sent.clone();
            let mut bridge = Bridge::with_push_sender(
                cx,
                Some(path),
                Arc::new(move |body| {
                    lock(&observed).push(body);
                    Ok(json!({"data":{"status":"ok","id":"ticket"}}))
                }),
            );
            install_bridge(&dir, &mut bridge);
            cx.set_global(bridge);
        });
        with_remote_test_workspace(cx, dir.to_path_buf(), vec![], |workspace, window, cx| {
            let agent = workspace.remote_test_floating_agent(1, window, cx);
            agent.update(cx, |agent, cx| {
                agent.receive_for_test(
                    vec![pi_rpc::Incoming::Event(
                        json!({"type":"agent_settled","output":"private output"}),
                    )],
                    window,
                    cx,
                )
            });
        });
        cx.run_until_parked();
        let (workspaces, devices) = push_routing_ids(cx, &dir, &["secret"]);
        let owner = &workspaces[1];
        assert_eq!(owner["name"], "Saved");
        assert_eq!(owner["tabs"][0]["agents"], json!([]));
        assert!(owner["id"].is_string());
        assert_eq!(
            *lock(&sent),
            [
                json!({"to":"away-token","title":"Saved","body":"finished","data":{
                    "kind":"finished","device":devices[0],"workspaceId":owner["id"]
                }})
            ]
        );
    }

    fn workspaces(name: &str) -> Vec<protocol::Workspace> {
        vec![protocol::Workspace {
            id: "w1".into(),
            name: name.into(),
            root: "/project".into(),
            badge: None,
            group: None,
            tabs: vec![protocol::Tab {
                id: "tab1".into(),
                title: "Saved".into(),
                started: false,
                agents: vec![],
                terminals: vec![],
            }],
        }]
    }

    #[test]
    fn terminal_stream_belongs_to_the_authenticated_connection() {
        use alacritty_terminal::sync::FairMutex;
        use gentle_core::remote::terminals::Feed;

        let dir = folder("terminal-stream");
        let (tx, rx) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, shared, _, _) = start_with_inventory(&dir, tx);
        let mut first = connect(&server);
        let request = |name, params| json!({"id":"r","method":name,"params":params});
        let attach = || {
            request(
                "term_attach",
                json!({"terminalId":"t4","cols":48,"rows":30}),
            )
        };
        send(&mut first, attach());
        assert_eq!(
            reply(&mut first),
            json!({"id":"r","error":{"code":"unauthorized","message":"Say hello with a paired device's token first"}})
        );
        assert!(rx.is_empty());
        send(&mut first, hello("secret"));
        assert_eq!(reply(&mut first)["result"]["device"]["id"], "d1");
        let mut second = authenticate(&server);
        let next = || {
            smol::block_on(smol::future::race(
                async { rx.recv().await.unwrap() },
                async {
                    smol::Timer::after(INVENTORY_WAIT).await;
                    panic!("no terminal request reached the UI")
                },
            ))
        };
        let size = TerminalSize { cols: 48, rows: 30 };
        send(&mut first, attach());
        let ask = next();
        assert_eq!(
            ask.op,
            InventoryOp::Terminal {
                method: TerminalMethod::Attach {
                    terminal_id: "t4".into(),
                    size
                },
                request_id: "r".into(),
                input_size: None
            }
        );
        let feed = Arc::new(FairMutex::new(Feed::new(512)));
        feed.lock().push(b"ls\r\n");
        ask.answer
            .send(InventoryReply::TerminalAttached(
                protocol::TerminalAttached {
                    offset: 512,
                    snapshot: "prompt".into(),
                },
                feed.clone(),
            ))
            .unwrap();
        assert_eq!(
            reply(&mut first),
            json!({"id":"r","result":{"offset":512,"snapshot":"prompt"}})
        );
        assert_eq!(
            reply(&mut first),
            json!({"event":"term_output","data":{"terminalId":"t4","offset":512,"data":"bHMNCg=="}})
        );

        feed.lock().size(TerminalSize { cols: 80, rows: 25 });
        assert_eq!(
            reply(&mut first),
            json!({"event":"term_size","data":{"terminalId":"t4","cols":80,"rows":25}})
        );
        feed.lock().push(&vec![0; (512 << 10) + 1]);
        assert_eq!(
            reply(&mut first),
            json!({"event":"term_resync","data":{"terminalId":"t4"}})
        );

        let input = || request("term_input", json!({"terminalId":"t4","data":"ls\r"}));
        send(&mut second, input());
        let ask = next();
        assert!(matches!(
            ask.op,
            InventoryOp::Terminal {
                input_size: None,
                ..
            }
        ));
        ask.answer
            .send(InventoryReply::Error(
                ErrorCode::BadRequest,
                "Attach to the terminal first".into(),
            ))
            .unwrap();
        assert_eq!(
            reply(&mut second),
            json!({"id":"r","error":{"code":"bad_request","message":"Attach to the terminal first"}})
        );
        send(&mut first, input());
        let ask = next();
        assert!(matches!(ask.op, InventoryOp::Terminal { input_size: Some(s), .. } if s == size));
        ask.answer.send(InventoryReply::Done).unwrap();
        assert_eq!(reply(&mut first), json!({"id":"r","result":{}}));

        send(
            &mut first,
            request("term_detach", json!({"terminalId":"t4"})),
        );
        next().answer.send(InventoryReply::Done).unwrap();
        assert_eq!(reply(&mut first), json!({"id":"r","result":{}}));
        assert_eq!(Arc::strong_count(&feed), 1);
        // A fresh attachment can resume at a later offset without keeping the old queue.
        send(&mut first, attach());
        let feed = Arc::new(FairMutex::new(Feed::new(520)));
        next()
            .answer
            .send(InventoryReply::TerminalAttached(
                protocol::TerminalAttached {
                    offset: 520,
                    snapshot: "new".into(),
                },
                feed.clone(),
            ))
            .unwrap();
        assert_eq!(
            reply(&mut first),
            json!({"id":"r","result":{"offset":520,"snapshot":"new"}})
        );
        feed.lock().exit(Some(2));
        assert_eq!(
            reply(&mut first),
            json!({"event":"term_exit","data":{"terminalId":"t4","code":2}})
        );
        send(&mut first, input());
        let ask = next();
        assert!(matches!(
            ask.op,
            InventoryOp::Terminal {
                input_size: None,
                ..
            }
        ));
        ask.answer
            .send(InventoryReply::Error(
                ErrorCode::NotFound,
                "No terminal t4".into(),
            ))
            .unwrap();
        assert_eq!(
            reply(&mut first),
            json!({"id":"r","error":{"code":"not_found","message":"No terminal t4"}})
        );
        assert_eq!(Arc::strong_count(&feed), 1);

        send(&mut second, attach());
        next()
            .answer
            .send(InventoryReply::TerminalAttached(
                protocol::TerminalAttached {
                    offset: 0,
                    snapshot: String::new(),
                },
                feed.clone(),
            ))
            .unwrap();
        assert_eq!(
            reply(&mut second),
            json!({"id":"r","result":{"offset":0,"snapshot":""}})
        );
        shared.revoke("d1".into());
        assert_eq!(
            closed_with(&mut second),
            CloseCode::from(close::UNAUTHORIZED)
        );
    }

    #[test]
    fn authenticated_list_agents_returns_the_ui_inventory() {
        let dir = folder("inventory");
        let (tx, rx) = async_channel::bounded::<InventoryAsk>(1);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut client = authenticate(&server);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let ask = rx.recv_blocking().unwrap();
                assert_eq!(ask.op, InventoryOp::List);
                ask.answer
                    .send(InventoryReply::Agents(protocol::Agents {
                        workspaces: workspaces("Work"),
                        groups: vec![],
                    }))
                    .unwrap();
            });
            send(&mut client, json!({"id": "l", "method": "list_agents"}));
            let result = reply(&mut client);
            rx.close();
            assert_eq!(
                result,
                json!({"id": "l", "result": {"workspaces": workspaces("Work"), "groups": []}})
            );
        });
    }

    fn oversized_inventory(irreducible: bool) -> protocol::Agents {
        let mut workspaces = workspaces("Work");
        let tab = &mut workspaces[0].tabs[0];
        tab.started = true;
        tab.agents.push(protocol::Agent {
            id: "a1".into(),
            title: "Agent".into(),
            cwd: "/project".into(),
            state: protocol::AgentState::Ready,
            light: None,
            running: false,
            mode: None,
            dialogs: ["first", "second"]
                .into_iter()
                .map(|id| {
                    let (id, options) = if irreducible {
                        (
                            format!("{id}{}", "x".repeat(MAX_FRAME / 2)),
                            vec!["OK".into()],
                        )
                    } else {
                        (id.into(), vec!["x".repeat(16 * 1024); 36])
                    };
                    protocol::Dialog::fit(
                        "a1",
                        id,
                        "Choose".into(),
                        protocol::DialogKind::Select { options },
                        None,
                    )
                    .unwrap()
                })
                .collect(),
        });
        protocol::Agents {
            workspaces,
            groups: vec![],
        }
    }

    fn request_inventory(
        client: &mut Client,
        requests: &async_channel::Receiver<InventoryAsk>,
        agents: protocol::Agents,
    ) -> Value {
        send(client, json!({"id":"l","method":"list_agents"}));
        let ask = requests.recv_blocking().unwrap();
        assert_eq!(ask.op, InventoryOp::List);
        ask.answer.send(InventoryReply::Agents(agents)).unwrap();
        reply(client)
    }

    #[test]
    fn list_agents_fits_oversized_dialogs_and_rejects_an_irreducible_inventory() {
        let dir = folder("bounded-inventory-reply");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut client = authenticate(&server);
        client.set_config(|config| config.max_frame_size = Some(MAX_FRAME));
        let fitted = request_inventory(&mut client, &requests, oversized_inventory(false));
        assert_eq!(fitted["id"], "l");
        assert_fitted_dialogs(&fitted["result"]);

        let rejected = request_inventory(&mut client, &requests, oversized_inventory(true));
        assert_eq!(
            rejected,
            json!({"id":"l","error":{"code":"not_ready","message":"The agent inventory exceeds the frame limit"}})
        );
    }

    #[test]
    fn agents_changed_fits_oversized_dialogs_and_skips_an_irreducible_inventory() {
        let dir = folder("bounded-inventory-event");
        let (server, shared, _, _) = start_sharing(&dir);
        let mut client = authenticate(&server);

        client.set_config(|config| config.max_frame_size = Some(MAX_FRAME));
        shared.publish_inventory(oversized_inventory(true));
        // A first request can arrive while the server is between checking
        // for updates and reading. The next one must not be preceded by an event.
        for id in ["u1", "u2"] {
            send(&mut client, follow_request(id, "unsubscribe", "a1"));
            assert_eq!(reply(&mut client), json!({"id":id,"result":{}}));
        }

        shared.publish_inventory(oversized_inventory(false));
        let fitted = reply(&mut client);
        assert_eq!(fitted["event"], "agents_changed");
        assert_fitted_dialogs(&fitted["data"]);
    }

    fn assert_fitted_dialogs(inventory: &Value) {
        let dialogs = inventory["workspaces"][0]["tabs"][0]["agents"][0]["dialogs"]
            .as_array()
            .unwrap();
        assert_eq!(dialogs.len(), 2);
        for (dialog, id) in dialogs.iter().zip(["first", "second"]) {
            assert_eq!(dialog["id"], id);
            assert_eq!(dialog["kind"], "select");
            assert_eq!(dialog["truncated"], true);
            assert_eq!(dialog["options"].as_array().unwrap().len(), 36);
        }
    }

    #[test]
    fn start_tab_returns_agent_ids_or_not_found() {
        let dir = folder("start-tab");
        let (tx, rx) = async_channel::bounded::<InventoryAsk>(1);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut client = authenticate(&server);
        for (tab, expected) in [
            (
                "tab1",
                json!({"id": "s", "result": {"agentIds": ["a1", "a2"]}}),
            ),
            (
                "tab1",
                json!({"id": "s", "result": {"agentIds": ["a1", "a2"]}}),
            ),
            (
                "missing",
                json!({"id": "s", "error": {"code": "not_found", "message": "No tab missing"}}),
            ),
        ] {
            send(
                &mut client,
                json!({"id": "s", "method": "start_tab", "params": {"tabId": tab}}),
            );
            // The phone cannot receive the reply until the fake GPUI side answers.
            let until = Instant::now() + Duration::from_secs(1);
            while rx.is_empty() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            if let Ok(ask) = rx.try_recv() {
                assert_eq!(ask.op, InventoryOp::Start(tab.into()));
                let answer = if tab == "missing" {
                    InventoryReply::Error(ErrorCode::NotFound, "No tab missing".into())
                } else {
                    InventoryReply::Started(protocol::Started {
                        agent_ids: vec!["a1".into(), "a2".into()],
                    })
                };
                ask.answer.send(answer).unwrap();
            }
            assert_eq!(reply(&mut client), expected);
        }
    }

    #[test]
    fn remote_session_requests_require_authentication_and_report_errors() {
        let dir = folder("session-errors");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut guest = connect(&server);
        let mut phone = authenticate(&server);
        for (method, params, code, message) in [
            (
                "list_sessions",
                json!({"workspaceId":"missing"}),
                ErrorCode::NotFound,
                "No workspace missing",
            ),
            (
                "list_sessions",
                json!({"workspaceId":"w1","cursor":"invalid"}),
                ErrorCode::BadRequest,
                "Invalid session cursor",
            ),
            (
                "resume_session",
                json!({"workspaceId":"missing","sessionId":"s1"}),
                ErrorCode::NotFound,
                "No workspace missing",
            ),
            (
                "resume_session",
                json!({"workspaceId":"w1","sessionId":"missing"}),
                ErrorCode::NotFound,
                "No session missing",
            ),
            (
                "new_session",
                json!({"workspaceId":"missing"}),
                ErrorCode::NotFound,
                "No workspace missing",
            ),
            (
                "close_session",
                json!({"tabId":"missing"}),
                ErrorCode::NotFound,
                "No tab missing",
            ),
            (
                "usage_stats",
                json!({"range":"90d"}),
                ErrorCode::BadRequest,
                r#"range must be "all", "30d" or "7d""#,
            ),
            (
                "get_profiles",
                json!({"agentId":"missing"}),
                ErrorCode::NotFound,
                "No agent missing",
            ),
            (
                "profile_action",
                json!({"agentId":"a1","op":"delete","profile":"fast"}),
                ErrorCode::BadRequest,
                "Profile fast is active. Apply another profile before deleting it.",
            ),
        ] {
            let frame = json!({"id":"r","method":method,"params":params});
            send(&mut guest, frame.clone());
            assert_eq!(
                reply(&mut guest),
                json!({"id":"r","error":{"code":"unauthorized","message":"Say hello with a paired device's token first"}})
            );
            assert!(requests.is_empty());
            send(&mut phone, frame);
            let until = Instant::now() + Duration::from_millis(300);
            while requests.is_empty() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            if let Ok(ask) = requests.try_recv() {
                ask.answer
                    .send(InventoryReply::Error(code, message.into()))
                    .unwrap();
            }
            assert_eq!(
                reply(&mut phone),
                json!({"id":"r","error":{"code":code,"message":message}})
            );
        }
    }

    #[test]
    fn session_history_uses_the_same_reply_channel_after_the_gpui_wait() {
        let dir = folder("session-results");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut phone = authenticate(&server);
        for (method, params, op, answer, expected) in [
            (
                "list_sessions",
                json!({"workspaceId":"w1","cursor":"50"}),
                InventoryOp::ListSessions {
                    workspace_id: "w1".into(),
                    cursor: Some("50".into()),
                },
                InventoryReply::Sessions(protocol::Sessions {
                    sessions: vec![protocol::Session {
                        id: "s1".into(),
                        title: "History".into(),
                        modified: "2024-02-29T23:59:59.456Z".into(),
                        message_count: None,
                        tab_id: Some("t1".into()),
                    }],
                    next_cursor: Some("100".into()),
                }),
                json!({"id":"r","result":{"sessions":[{"id":"s1","title":"History","modified":"2024-02-29T23:59:59.456Z","tabId":"t1"}],"nextCursor":"100"}}),
            ),
            (
                "resume_session",
                json!({"workspaceId":"w1","sessionId":"s1"}),
                InventoryOp::ResumeSession {
                    workspace_id: "w1".into(),
                    session_id: "s1".into(),
                },
                InventoryReply::Resumed(protocol::Resumed {
                    tab_id: "t1".into(),
                    agent_ids: vec!["a1".into()],
                }),
                json!({"id":"r","result":{"tabId":"t1","agentIds":["a1"]}}),
            ),
            (
                "new_session",
                json!({"workspaceId":"w1"}),
                InventoryOp::NewSession {
                    workspace_id: "w1".into(),
                },
                InventoryReply::Resumed(protocol::Resumed {
                    tab_id: "t2".into(),
                    agent_ids: vec!["a2".into()],
                }),
                json!({"id":"r","result":{"tabId":"t2","agentIds":["a2"]}}),
            ),
            (
                "close_session",
                json!({"tabId":"t2"}),
                InventoryOp::CloseSession {
                    tab_id: "t2".into(),
                },
                InventoryReply::Done,
                json!({"id":"r","result":{}}),
            ),
            (
                "usage_stats",
                json!({"range":"7d","refresh":true}),
                InventoryOp::Usage {
                    range: StatsRange::Week,
                    refresh: true,
                },
                InventoryReply::Usage(Box::new(usage_report(SubscriptionState::Loading))),
                json!({"id":"r","result":{
                    "subscription":{"providers":[],"loading":true},
                    "stats":{"range":"7d","totals":{"tokens":0,"cost":0.0,"sessions":0,"messages":0,"activeDays":0,
                        "input":0,"output":0,"cacheRead":0,"cacheWrite":0},"daily":[],"models":[],"projects":[]},
                }}),
            ),
            (
                "get_profiles",
                json!({"agentId":"a1"}),
                InventoryOp::Profiles {
                    agent_id: "a1".into(),
                    action: None,
                },
                InventoryReply::Profiles(Box::new(empty_profiles())),
                json!({"id":"r","result":empty_profiles_json()}),
            ),
            (
                "profile_action",
                json!({"agentId":"a1","op":"export","profile":"fast"}),
                InventoryOp::Profiles {
                    agent_id: "a1".into(),
                    action: Some(ProfileAction::Export {
                        profile: "fast".into(),
                    }),
                },
                InventoryReply::ProfileDone(Box::new(ActionDone {
                    state: empty_profiles(),
                    message: None,
                    confirm: None,
                    export: Some(Export {
                        file_name: "profiles.export.json".into(),
                        text: "{}\n".into(),
                    }),
                })),
                json!({"id":"r","result":{"state":empty_profiles_json(),
                    "export":{"fileName":"profiles.export.json","text":"{}\n"}}}),
            ),
            (
                "engram_memories",
                json!({"agentId":"a1","scope":"project"}),
                InventoryOp::Engram {
                    agent_id: "a1".into(),
                    op: EngramOp::Memories(gentle_core::remote::engram::Query {
                        scope: gentle_core::remote::engram::Scope::Project,
                        query: String::new(),
                        limit: 60,
                    }),
                },
                InventoryReply::Engram(json!({"project":null,"items":[]})),
                json!({"id":"r","result":{"project":null,"items":[]}}),
            ),
            (
                "engram_memory",
                json!({"agentId":"a1","id":7}),
                InventoryOp::Engram {
                    agent_id: "a1".into(),
                    op: EngramOp::Memory(7),
                },
                InventoryReply::Error(ErrorCode::NotFound, "No memory 7".into()),
                json!({"id":"r","error":{"code":"not_found","message":"No memory 7"}}),
            ),
            (
                "engram_sync",
                json!({"agentId":"a1"}),
                InventoryOp::Engram {
                    agent_id: "a1".into(),
                    op: EngramOp::Sync,
                },
                InventoryReply::Engram(json!({"ok":true,"message":"Synced"})),
                json!({"id":"r","result":{"ok":true,"message":"Synced"}}),
            ),
            (
                "engram_unignore",
                json!({"agentId":"a1"}),
                InventoryOp::Engram {
                    agent_id: "a1".into(),
                    op: EngramOp::Unignore,
                },
                InventoryReply::Engram(json!({"ok":true,"message":"Added"})),
                json!({"id":"r","result":{"ok":true,"message":"Added"}}),
            ),
            (
                "genui_surfaces",
                json!({"agentId":"a1"}),
                InventoryOp::GenuiSurfaces {
                    agent_id: "a1".into(),
                    id: None,
                },
                InventoryReply::GenuiSurfaces(vec![gentle_core::genui::Snapshot {
                    id: "ui-1".into(),
                    version: 2,
                    kind: "table".into(),
                    title: "Rows".into(),
                    spec: json!({"rows": []}),
                    closed: false,
                }]),
                json!({"id":"r","result":{"surfaces":[
                    {"id":"ui-1","version":2,"kind":"table","title":"Rows","spec":{"rows":[]}}
                ]}}),
            ),
            (
                "genui_surfaces",
                json!({"agentId":"a1","id":"gone"}),
                InventoryOp::GenuiSurfaces {
                    agent_id: "a1".into(),
                    id: Some("gone".into()),
                },
                InventoryReply::Error(ErrorCode::NotFound, "No surface gone".into()),
                json!({"id":"r","error":{"code":"not_found","message":"No surface gone"}}),
            ),
            (
                "genui_event",
                json!({"agentId":"a1","id":"ui-1","version":2,"changes":[{"op":"sort"}],
                    "summary":"Sorted by name","spec":{"rows":[1]}}),
                InventoryOp::GenuiEvent {
                    agent_id: "a1".into(),
                    event: gentle_core::remote::genui::Event {
                        id: "ui-1".into(),
                        version: 2,
                        changes: vec![json!({"op":"sort"})],
                        summary: vec!["Sorted by name".into()],
                        spec: json!({"rows":[1]}),
                        note: None,
                    },
                },
                InventoryReply::GenuiOutcome(Ok(gentle_core::genui::Snapshot {
                    id: "ui-1".into(),
                    version: 3,
                    kind: "table".into(),
                    title: String::new(),
                    spec: json!({"rows":[1]}),
                    closed: false,
                })),
                json!({"id":"r","result":{"ok":true,"current":
                    {"id":"ui-1","version":3,"kind":"table","spec":{"rows":[1]}}}}),
            ),
            (
                "genui_event",
                json!({"agentId":"a1","id":"ui-1","version":1,"changes":[],"summary":[],"spec":{}}),
                InventoryOp::GenuiEvent {
                    agent_id: "a1".into(),
                    event: gentle_core::remote::genui::Event {
                        id: "ui-1".into(),
                        version: 1,
                        changes: vec![],
                        summary: vec![],
                        spec: json!({}),
                        note: None,
                    },
                },
                InventoryReply::GenuiOutcome(Err("The agent changed this table meanwhile".into())),
                json!({"id":"r","result":{"ok":false,"error":"The agent changed this table meanwhile"}}),
            ),
            (
                "genui_event",
                json!({"agentId":"a1","id":"ui-1","version":1,"changes":[],"summary":[],"spec":{}}),
                InventoryOp::GenuiEvent {
                    agent_id: "a1".into(),
                    event: gentle_core::remote::genui::Event {
                        id: "ui-1".into(),
                        version: 1,
                        changes: vec![],
                        summary: vec![],
                        spec: json!({}),
                        note: None,
                    },
                },
                InventoryReply::Error(
                    ErrorCode::Unsupported,
                    "The gentle-ui extension is not available".into(),
                ),
                json!({"id":"r","error":{"code":"unsupported","message":"The gentle-ui extension is not available"}}),
            ),
        ] {
            send(
                &mut phone,
                json!({"id":"r","method":method,"params":params}),
            );
            let until = Instant::now() + Duration::from_secs(1);
            let ask = loop {
                if let Ok(ask) = requests.try_recv() {
                    break ask;
                }
                assert!(Instant::now() < until, "missing GPUI request for {method}");
                std::thread::sleep(Duration::from_millis(5));
            };
            assert_eq!(ask.op, op);
            assert!(ask.begin_scan());
            if method == "list_sessions" {
                std::thread::sleep(INVENTORY_WAIT + TICK);
            } else {
                ask.await_ui();
            }
            ask.answer.send(answer).unwrap();
            assert_eq!(reply(&mut phone), expected);
        }
    }

    #[test]
    fn previews_list_and_open_the_agents_dev_servers() {
        let dir = folder("previews");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut guest = connect(&server);
        let mut phone = authenticate(&server);
        // Listening is enough: the backlog takes `open_preview`'s probe.
        let live = TcpListener::bind("127.0.0.1:0").unwrap();
        let live = format!("http://localhost:{}/app", live.local_addr().unwrap().port());
        let stopped = TcpListener::bind("127.0.0.1:0").unwrap();
        let gone = format!("http://127.0.0.1:{}/", stopped.local_addr().unwrap().port());
        drop(stopped);
        let urls = vec![gone.clone(), live.clone()];
        let id = |url: &str| {
            gentle_core::remote::previews::Origin::parse(url)
                .unwrap()
                .id()
        };
        let mut ask = |method: &str, params: Value, answer: InventoryReply| {
            let frame = json!({"id":"v","method":method,"params":params});
            send(&mut guest, frame.clone());
            assert_eq!(
                reply(&mut guest),
                json!({"id":"v","error":{"code":"unauthorized","message":"Say hello with a paired device's token first"}})
            );
            send(&mut phone, frame);
            let until = Instant::now() + Duration::from_secs(1);
            let ask = loop {
                if let Ok(ask) = requests.try_recv() {
                    break ask;
                }
                assert!(Instant::now() < until, "missing GPUI request for {method}");
                std::thread::sleep(Duration::from_millis(5));
            };
            assert_eq!(
                ask.op,
                InventoryOp::Previews {
                    agent_id: "a1".into()
                }
            );
            ask.answer.send(answer).unwrap();
            reply(&mut phone)
        };
        assert_eq!(
            ask(
                "list_previews",
                json!({"agentId":"a1"}),
                InventoryReply::Previews(urls.clone())
            ),
            json!({"id":"v","result":{"previews":[
                {"id":id(&live),"url":live},
                {"id":id(&gone),"url":gone},
            ]}})
        );
        let opened = ask(
            "open_preview",
            json!({"agentId":"a1","previewId":id(&live)}),
            InventoryReply::Previews(urls.clone()),
        );
        let url = opened["result"]["url"].as_str().unwrap();
        assert!(url.starts_with("http://127.0.0.1:"), "{opened}");
        assert!(url.contains("/__osdy_preview?token="), "{opened}");
        assert!(url.ends_with("&next=%2Fapp"), "{opened}");
        for (params, answer, expected) in [
            (
                json!({"agentId":"a1","previewId":id(&gone)}),
                InventoryReply::Previews(urls.clone()),
                json!({"id":"v","error":{"code":"not_ready","message":"The dev server is not running"}}),
            ),
            (
                json!({"agentId":"a1","previewId":id(&gone)}),
                InventoryReply::Previews(vec!["http://127.0.0.1:1/".into()]),
                json!({"id":"v","error":{"code":"not_found","message":format!("No preview {}", id(&gone))}}),
            ),
            (
                json!({"agentId":"a1","previewId":"p1"}),
                InventoryReply::Error(ErrorCode::NotFound, "No agent a1".into()),
                json!({"id":"v","error":{"code":"not_found","message":"No agent a1"}}),
            ),
        ] {
            assert_eq!(ask("open_preview", params, answer), expected);
        }
    }

    #[test]
    fn revoking_a_device_closes_the_preview_proxies_and_cancels_a_pending_open() {
        let dir = folder("revoke-previews");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, shared, _, _) = start_with_inventory(&dir, tx);
        let mut phone = authenticate(&server);
        let live = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = gentle_core::remote::previews::Origin::parse(&format!(
            "http://127.0.0.1:{}/",
            live.local_addr().unwrap().port()
        ))
        .unwrap();
        let url = server.previews().open(&origin, "/").unwrap();
        let proxy = url["http://".len()..].split('/').next().unwrap().to_owned();
        assert!(TcpStream::connect(&proxy).is_ok());
        send(
            &mut phone,
            json!({"id":"v", "method":"open_preview", "params":{"agentId":"a1", "previewId":origin.id()}}),
        );
        let deadline = Instant::now() + Duration::from_secs(1);
        let ask = loop {
            if let Ok(ask) = requests.try_recv() {
                break ask;
            }
            assert!(Instant::now() < deadline, "missing inventory request");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(
            ask.op,
            InventoryOp::Previews {
                agent_id: "a1".into()
            }
        );
        // The other device is revoked while this phone is waiting for inventory.
        assert!(shared.revoke("d2".into()));
        ask.answer
            .send(InventoryReply::Previews(vec![origin.url()]))
            .unwrap();
        assert_eq!(
            reply(&mut phone),
            json!({"id":"v","error":{"code":"not_ready","message":"The preview is no longer available"}})
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(&proxy).is_ok() {
            assert!(
                Instant::now() < deadline,
                "the proxy outlived the revocation"
            );
            std::thread::sleep(TICK);
        }
    }

    #[test]
    fn transcript_image_serves_the_conversations_images_and_folder_files_in_chunks() {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD;
        let dir = folder("transcript-image");
        let agent = FixtureFolder::new("transcript-image-agent");
        let (tx, requests) = async_channel::bounded::<InventoryAsk>(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(pal::CHUNK_SIZE + 3, 7);
        std::fs::write(agent.join("shot.png"), &png).unwrap();
        let image = sha256_hex(&png);
        let (known, encoded): (String, Arc<str>) = (image.clone(), STANDARD.encode(&png).into());
        let root = agent.to_path_buf();
        std::thread::spawn(move || {
            while let Ok(ask) = requests.recv_blocking() {
                let answer = match ask.op {
                    InventoryOp::TranscriptImage { agent_id, image } if agent_id == "a1" => {
                        InventoryReply::Image((image == known).then(|| encoded.clone()))
                    }
                    InventoryOp::AgentFolder { agent_id } if agent_id == "a1" => {
                        InventoryReply::AgentFolder(root.clone())
                    }
                    InventoryOp::TranscriptImage { agent_id, .. }
                    | InventoryOp::AgentFolder { agent_id } => {
                        InventoryReply::Error(ErrorCode::NotFound, format!("No agent {agent_id}"))
                    }
                    op => panic!("unexpected {op:?}"),
                };
                let _ = ask.answer.send(answer);
            }
        });
        let mut guest = connect(&server);
        let mut phone = authenticate(&server);
        let ask = |client: &mut Client, params: Value| {
            send(
                client,
                json!({"id":"i","method":"transcript_image","params":params}),
            );
            reply(client)
        };
        assert_eq!(
            ask(&mut guest, json!({"agentId":"a1","image":image,"offset":0}))["error"]["code"],
            "unauthorized"
        );
        let total = png.len() as u64;
        for source in [json!({"image": image}), json!({"src": "shot.png"})] {
            let mut received = Vec::new();
            for (offset, len) in [(0, pal::CHUNK_SIZE), (pal::CHUNK_SIZE as u64, 3)] {
                let mut params = source.clone();
                params["agentId"] = "a1".into();
                params["offset"] = offset.into();
                let chunk = ask(&mut phone, params);
                let data = chunk["result"]["data"].as_str().unwrap();
                let decoded = STANDARD.decode(data).unwrap();
                assert_eq!(decoded.len(), len);
                assert_eq!(
                    chunk,
                    json!({"id":"i","result":{"data":data,"offset":offset,"total":total,"mime":"image/png"}})
                );
                assert!(chunk.to_string().len() <= MAX_FRAME);
                received.extend(decoded);
            }
            assert_eq!(received, png, "{source}");
            let mut params = source.clone();
            params["agentId"] = "a1".into();
            params["offset"] = total.into();
            assert_eq!(
                ask(&mut phone, params),
                json!({"id":"i","error":{"code":"bad_request",
                    "message":format!("offset must be below the image's {total} bytes")}})
            );
        }
        let error =
            |code: &str, message: &str| json!({"id":"i","error":{"code":code,"message":message}});
        for (params, expected) in [
            (
                json!({"agentId":"a1","image":"0000","offset":0}),
                error("not_found", "No image 0000 in the conversation"),
            ),
            (
                json!({"agentId":"a2","image":image,"offset":0}),
                error("not_found", "No agent a2"),
            ),
            (
                json!({"agentId":"a2","src":"shot.png","offset":0}),
                error("not_found", "No agent a2"),
            ),
            (
                json!({"agentId":"a1","src":"../shot.png","offset":0}),
                error("not_found", "No image at that source in the agent's folder"),
            ),
            (
                json!({"agentId":"a1","src":"https://example.com/shot.png","offset":0}),
                error("not_found", "No image at that source in the agent's folder"),
            ),
        ] {
            assert_eq!(ask(&mut phone, params.clone()), expected, "{params}");
        }
        // Malformed requests never reach the desktop's UI thread.
        assert_eq!(
            ask(
                &mut phone,
                json!({"agentId":"a1","image":image,"src":"shot.png","offset":0})
            )["error"]["code"],
            "bad_request"
        );
    }

    fn empty_profiles() -> Profiles {
        Profiles::snapshot(ScreenState {
            file: &Default::default(),
            agents: &[],
            models: &[],
            session: None,
            pin: None,
            shown: None,
            pi_default: None,
            notices: vec![],
            language: gentle_core::i18n::Language::English,
        })
    }

    fn empty_profiles_json() -> Value {
        json!({"profiles":[],"agents":[],"models":[],
            "thinkingLevels":["off","minimal","low","medium","high","xhigh","max"],
            "default":null,"session":null,"pin":null,"shown":null,"notices":[]})
    }

    fn usage_report(subscription: SubscriptionState) -> UsageReport {
        let mut summary = aggregate_stats(&[], StatsRange::Week, 0, 0);
        summary.daily.clear();
        UsageReport {
            subscription: Subscription::bounded(subscription),
            stats: Stats::bounded(&summary, StatsRange::Week, true, vec![]),
        }
    }

    #[test]
    fn pending_usage_does_not_block_pong_on_the_same_socket() {
        let dir = folder("pending-usage");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut phone = authenticate(&server);
        send(
            &mut phone,
            json!({"id":"u","method":"usage_stats","params":{}}),
        );
        let ask = next_ask(&requests);
        // The desktop reads as its screen does, with no deadline meanwhile.
        assert!(ask.begin_scan());
        phone.send(Message::Ping(Default::default())).unwrap();
        loop {
            match phone.read().unwrap() {
                Message::Pong(_) => break,
                Message::Ping(_) => {}
                other => panic!("expected the pong before the usage reply, got {other:?}"),
            }
        }
        // Other requests on the socket are answered meanwhile too.
        send(
            &mut phone,
            json!({"id":"x","method":"unsubscribe","params":{"agentId":"a1"}}),
        );
        assert_eq!(reply(&mut phone), json!({"id":"x","result":{}}));
        ask.answer
            .send(InventoryReply::Usage(Box::new(usage_report(
                SubscriptionState::Loading,
            ))))
            .unwrap();
        let answered = reply(&mut phone);
        assert_eq!(answered["id"], "u");
        assert_eq!(answered["result"]["subscription"]["loading"], true);
    }

    #[test]
    fn an_oversized_usage_report_is_not_ready() {
        let dir = folder("oversized-usage");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut phone = authenticate(&server);
        // Every list and text at its cap: about 2 MiB of meters.
        let text = "x".repeat(512);
        let window = Window {
            label: text.clone(),
            percent: 100,
            resets_at: None,
            used: None,
            budget: None,
        };
        let limit = Limit {
            name: text.clone(),
            limit_reached: false,
            windows: vec![window; 16],
        };
        let provider = Provider {
            id: "p".into(),
            title: text,
            status: ProviderStatus::Ok,
            plan: None,
            message: None,
            fetched_at: None,
            refresh: None,
            limits: vec![limit; 16],
        };
        let report = usage_report(SubscriptionState::Loaded {
            providers: vec![provider; 16],
            others: vec![],
        });
        send(
            &mut phone,
            json!({"id":"r","method":"usage_stats","params":{}}),
        );
        let ask = next_ask(&requests);
        ask.answer
            .send(InventoryReply::Usage(Box::new(report)))
            .unwrap();
        assert_eq!(
            reply(&mut phone),
            json!({"id":"r","error":{"code":"not_ready","message":"The usage report exceeds the frame limit"}})
        );
    }

    #[test]
    fn oversized_history_page_has_a_bounded_reply() {
        let dir = folder("oversized-history");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut phone = authenticate(&server);
        let request = |id| json!({"id":id,"method":"list_sessions","params":{"workspaceId":"w"}});
        let id = "\0".repeat(256); // Six JSON bytes for each decoded byte.
        let too_long = "x".repeat(MAX_FRAME - request("").to_string().len());
        let bad = request(too_long.as_str());
        assert_eq!(bad.to_string().len(), MAX_FRAME);
        send(&mut phone, bad);
        let rejected = phone.read().unwrap().into_text().unwrap();
        assert!(rejected.len() <= MAX_FRAME, "{} bytes", rejected.len());
        assert_eq!(
            serde_json::from_str::<Value>(&rejected).unwrap(),
            json!({"id":null,"error":{"code":"bad_request","message":"A request id must be at most 256 bytes"}})
        );
        assert!(requests.is_empty());

        send(&mut phone, request(id.as_str()));
        let until = Instant::now() + Duration::from_secs(1);
        let ask = loop {
            if let Ok(ask) = requests.try_recv() {
                break ask;
            }
            assert!(Instant::now() < until, "missing GPUI request");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(
            ask.op,
            InventoryOp::ListSessions {
                workspace_id: "w".into(),
                cursor: None
            }
        );
        ask.answer
            .send(InventoryReply::Sessions(protocol::Sessions {
                sessions: vec![protocol::Session {
                    id: "s".into(),
                    title: "x".repeat(MAX_FRAME),
                    modified: "2024-01-01T00:00:00.000Z".into(),
                    message_count: Some(1),
                    tab_id: None,
                }],
                next_cursor: None,
            }))
            .unwrap();
        let fallback = phone.read().unwrap().into_text().unwrap();
        assert!(fallback.len() <= MAX_FRAME, "{} bytes", fallback.len());
        assert_eq!(
            serde_json::from_str::<Value>(&fallback).unwrap(),
            json!({"id":id,"error":{"code":"not_ready","message":"The session page exceeds the frame limit"}})
        );
    }

    #[test]
    fn oversized_request_ids_are_rejected_before_and_after_authentication() {
        let dir = folder("request-id-limit");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut guest = connect(&server);
        let mut phone = authenticate(&server);
        let id = "x".repeat(257);
        let denied = json!({"id":null,"error":{"code":"bad_request","message":"A request id must be at most 256 bytes"}});
        send(
            &mut guest,
            json!({"id":id,"method":"hello","params":{"protocol":1,"token":"secret"}}),
        );
        assert_eq!(reply(&mut guest), denied);
        send(&mut guest, json!({"id":"valid","method":"list_agents"}));
        assert_eq!(
            reply(&mut guest),
            json!({"id":"valid","error":{"code":"unauthorized","message":"Say hello with a paired device's token first"}})
        );
        for client in [&mut guest, &mut phone] {
            send(client, json!({"id":id,"method":"list_agents"}));
            assert_eq!(reply(client), denied);
        }
        assert!(requests.is_empty());
    }

    #[test]
    fn an_unresponsive_ui_returns_not_ready() {
        let dir = folder("unresponsive-ui");
        let (tx, _rx) = async_channel::bounded::<InventoryAsk>(1);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut client = authenticate(&server);
        send(&mut client, json!({"id": "l", "method": "list_agents"}));
        assert_eq!(
            reply(&mut client),
            json!({"id": "l", "error": {"code": "not_ready", "message": "The desktop did not answer in time"}})
        );
    }

    #[test]
    fn inventory_events_reach_all_authenticated_phones_and_coalesce() {
        let dir = folder("inventory-events");
        let (server, shared, _, _) = start_sharing(&dir);
        let mut first = authenticate(&server);
        let mut second = authenticate(&server);
        let mut guest = connect(&server);
        let inventory = |name| protocol::Agents {
            workspaces: workspaces(name),
            groups: vec![],
        };
        let event = |name| protocol::Event::AgentsChanged(inventory(name));
        let publish = |name| shared.publish_inventory(inventory(name));
        publish("First");
        for phone in [&mut first, &mut second] {
            assert_eq!(reply(phone), json!(event("First")));
        }
        let earliest = Instant::now() + Duration::from_millis(500);
        publish("Intermediate");
        publish("Latest");
        for phone in [&mut first, &mut second] {
            assert_eq!(reply(phone), json!(event("Latest")));
        }
        // Allow for the time it took the client to read the prior event.
        assert!(Instant::now() + Duration::from_millis(50) >= earliest);
        send(&mut guest, json!({"id": "g", "method": "list_agents"}));
        assert_eq!(
            reply(&mut guest),
            json!({"id": "g", "error": {"code": "unauthorized", "message": "Say hello with a paired device's token first"}})
        );
    }

    fn test_pal(bytes: &[u8]) -> (Pal, Arc<PalSprite>) {
        let sprite = Arc::new(PalSprite::new(Cow::Owned(bytes.to_vec())));
        let manifest = gentle_core::pets::parse_manifest(
            r#"{"id":"osdy-bit","displayName":"Osdy Bit","spriteVersionNumber":2,"spritesheetPath":"s.webp"}"#,
        )
        .unwrap();
        let pal = Pal::new(
            &manifest,
            sprite.hash.clone(),
            gentle_core::pets::PetState::Idle,
        );
        (pal, sprite)
    }

    #[test]
    fn phones_get_the_pal_after_hello_and_each_change() {
        let dir = folder("pal-events");
        let (server, shared, _, _) = start_sharing(&dir);
        let (pal, sprite) = test_pal(b"sheet");
        shared.publish_pal(Some((pal.clone(), sprite)));
        let mut phone = authenticate(&server);
        let mut guest = connect(&server);
        assert_eq!(
            reply(&mut phone),
            json!({"event":"pal","data":{"pal":{"id":"osdy-bit","name":"Osdy Bit","version":2,
                "sprite":sha256_hex(b"sheet"),"pose":"idle","row":0,"frames":[280,110,110,140,140,320]}}})
        );
        let mut running = pal;
        running.pose = "running";
        shared.publish_pal(Some((
            running,
            Arc::new(PalSprite::new(Cow::Borrowed(b"sheet"))),
        )));
        assert_eq!(reply(&mut phone)["data"]["pal"]["pose"], "running");
        shared.publish_pal(None);
        assert_eq!(
            reply(&mut phone),
            json!({"event":"pal","data":{"pal":null}})
        );
        // A phone that hasn't said hello gets nothing until it asks.
        send(
            &mut guest,
            json!({"id":"g","method":"pal_sprite","params":{"sprite":"x","offset":0}}),
        );
        assert_eq!(reply(&mut guest)["error"]["code"], "unauthorized");
    }

    #[test]
    fn pal_sprite_serves_only_the_current_sheet_in_bounded_chunks() {
        use base64::Engine as _;
        let dir = folder("pal-sprite");
        let (server, shared, _, _) = start_sharing(&dir);
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(pal::CHUNK_SIZE + 3, 7);
        let (pal, sprite) = test_pal(&bytes);
        let hash = sprite.hash.clone();
        shared.publish_pal(Some((pal, sprite)));
        let mut phone = authenticate(&server);
        assert_eq!(reply(&mut phone)["event"], "pal");
        let ask = |phone: &mut Client, id: &str, sprite: &str, offset: u64| {
            send(
                phone,
                json!({"id":id,"method":"pal_sprite","params":{"sprite":sprite,"offset":offset}}),
            );
            reply(phone)
        };
        let total = bytes.len() as u64;
        let mut received = Vec::new();
        for (offset, len) in [(0, pal::CHUNK_SIZE), (pal::CHUNK_SIZE as u64, 3)] {
            let chunk = ask(&mut phone, "c", &hash, offset);
            let data = chunk["result"]["data"].as_str().unwrap();
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap();
            assert_eq!(decoded.len(), len);
            assert_eq!(
                chunk,
                json!({"id":"c","result":{"data":data,"offset":offset,"total":total,"mime":"image/png"}})
            );
            assert!(chunk.to_string().len() <= MAX_FRAME);
            received.extend(decoded);
        }
        assert_eq!(received, bytes);
        assert_eq!(
            ask(&mut phone, "end", &hash, total),
            json!({"id":"end","error":{"code":"bad_request",
                "message":format!("offset must be below the sprite's {total} bytes")}})
        );
        let stale = json!({"code":"not_found","message":"Unknown or stale sprite; use the latest pal event's"});
        assert_eq!(ask(&mut phone, "other", "0000", 0)["error"], stale);
        shared.publish_pal(None);
        assert_eq!(reply(&mut phone)["data"]["pal"], Value::Null);
        assert_eq!(ask(&mut phone, "gone", &hash, 0)["error"], stale);
    }

    // Relay socket requests on the test thread; GPUI's deterministic executor
    // cannot be woken directly by a real socket worker.
    fn request_through_app(
        cx: &mut gpui::TestAppContext,
        phone: &mut Client,
        requests: &async_channel::Receiver<InventoryAsk>,
        ui: &Arc<Shared>,
        frame: Value,
    ) -> Value {
        std::thread::scope(|scope| {
            let (send_reply, got_reply) = mpsc::channel();
            scope.spawn(move || {
                send(phone, frame);
                send_reply.send(reply(phone)).unwrap();
            });
            loop {
                if let Ok(ask) = requests.try_recv() {
                    cx.update(|_| ui.inventory.try_send(ask).unwrap());
                    cx.run_until_parked();
                }
                match got_reply.recv_timeout(Duration::from_millis(1)) {
                    Ok(frame) => break frame,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(error) => panic!("request failed: {error}"),
                }
            }
        })
    }

    fn response_error(frame: Value, code: &str) {
        let message = frame["error"]["message"].as_str().unwrap_or_default();
        assert_eq!(frame["id"], "r");
        assert_eq!(frame["error"]["code"], code, "{frame}");
        assert!(!message.is_empty());
        assert_eq!(
            frame,
            json!({"id":"r","error":{"code":code,"message":message}})
        );
    }

    #[gpui::test]
    fn workspace_groups_over_the_wire(cx: &mut gpui::TestAppContext) {
        use crate::features::workspace::with_remote_test_workspace;
        use crate::features::workspaces::{SavedPane, SavedTab};
        use crate::shared::pane::{PaneKind, PaneTree};

        let dir = folder("workspace-groups-wire");
        let root = dir.join("missing-project");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let bridge = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
            super::super::Bridge::with_push_sender(cx, None, Arc::new(|_| unreachable!()))
        });
        let agent = SavedTab {
            layout: PaneTree::Leaf(SavedPane {
                kind: PaneKind::Agent,
                cwd: root.clone(),
                path: None,
                session: None,
                browser: None,
                database: None,
            }),
            pinned: false,
            focused: 0,
        };
        with_remote_test_workspace(cx, root.clone(), vec![agent], |workspace, window, cx| {
            let scope = window.window_handle().window_id().as_u64();
            let tab = &workspace.remote_workspaces(scope, cx)[1].tabs[0];
            workspace.start_remote_tab(&tab.id, window, cx).unwrap();
        });
        with_remote_test_workspace(cx, root, vec![], |_, _, _| {});

        let frame = |method, params| json!({"id":"r", "method":method, "params":params});
        let list = frame("list_agents", json!({}));
        let create = |workspace: &Value, name, badge| {
            frame(
                "create_workspace_group",
                json!({"workspaceId":workspace,"name":name,"badge":badge}),
            )
        };
        let update = |group: &Value, badge| {
            frame(
                "update_workspace_group",
                json!({"groupId":group,"badge":badge}),
            )
        };
        let remove = |group: &Value| frame("delete_workspace_group", json!({"groupId":group}));
        let move_to = |workspace: &Value, group: &Value| {
            frame(
                "move_workspace_to_group",
                json!({"workspaceId":workspace,"groupId":group}),
            )
        };
        let mut guest = connect(&server);
        send(&mut guest, create(&json!("w1"), "Work", json!({})));
        response_error(reply(&mut guest), "unauthorized");
        let mut phone = authenticate(&server);
        let mut ask = |cx: &mut gpui::TestAppContext, frame| {
            request_through_app(cx, &mut phone, &requests, &bridge.shared, frame)
        };
        let before = ask(cx, list.clone());
        // Check routing before checking the new inventory fields, so the red run catches the missing methods.
        response_error(
            ask(cx, create(&json!("missing"), "Work", json!({}))),
            "not_found",
        );
        assert_eq!(before["result"]["groups"], json!([]));
        let spaces = before["result"]["workspaces"].as_array().unwrap();
        let (member, other, foreign) = (&spaces[1]["id"], &spaces[0]["id"], &spaces[3]["id"]);
        assert_eq!(spaces[1]["tabs"][0]["agents"].as_array().unwrap().len(), 1);
        response_error(
            ask(cx, create(member, "Work", json!({"icon":"spaceship"}))),
            "bad_request",
        );
        response_error(
            ask(cx, create(member, "Work", json!({"color":"#00AA00"}))),
            "bad_request",
        );
        assert_eq!(ask(cx, list.clone()), before);

        let made = ask(
            cx,
            create(member, "  Work  ", json!({"icon":"map_pin","color":"teal"})),
        );
        let group = &made["result"]["groupId"];
        assert!(group.is_string(), "{made}");
        assert_eq!(made, json!({"id":"r","result":{"groupId":group}}));
        let created = ask(cx, list.clone());
        let color = created["result"]["groups"][0]["badge"]["color"]
            .as_str()
            .unwrap();
        assert!(
            color.starts_with('#')
                && color.len() == 7
                && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
        );
        assert_eq!(
            created["result"]["groups"],
            json!([{"id":group,"name":"Work","collapsed":false,"badge":{"icon":"map_pin","color":color}}])
        );
        assert_eq!(created["result"]["workspaces"][1]["group"], *group);
        let duplicate = ask(cx, create(other, "work", json!({})));
        let second = &duplicate["result"]["groupId"];
        assert!(second.is_string());
        let remote = ask(cx, create(foreign, "Work", json!({})));
        let foreign_group = &remote["result"]["groupId"];
        assert!(foreign_group.is_string());
        assert_ne!(group, foreign_group);

        let ok = json!({"id":"r","result":{}});
        assert_eq!(
            ask(
                cx,
                frame(
                    "update_workspace_group",
                    json!({"groupId":group,"name":" work 2 ","badge":{"icon":null},"collapsed":true})
                )
            ),
            ok
        );
        let changed = ask(cx, list.clone());
        assert_eq!(
            changed["result"]["groups"],
            json!([
                {"id":group,"name":"work 2 2","badge":{"color":color},"collapsed":false},
                {"id":second,"name":"work 2","collapsed":false},
                {"id":foreign_group,"name":"Work","collapsed":false}
            ])
        );
        response_error(
            ask(
                cx,
                update(group, json!({"icon":"not_an_icon","color":null})),
            ),
            "bad_request",
        );
        response_error(
            ask(cx, update(&json!("missing"), json!({"color":null}))),
            "not_found",
        );
        response_error(ask(cx, remove(&json!("missing"))), "not_found");
        response_error(ask(cx, move_to(member, &json!("missing"))), "not_found");
        response_error(ask(cx, move_to(&json!("missing"), group)), "not_found");
        assert_eq!(
            ask(cx, move_to(member, foreign_group)),
            json!({"id":"r","error":{"code":"bad_request","message":"A workspace can only join a group in its own window"}})
        );
        assert_eq!(ask(cx, list.clone()), changed);
        assert_eq!(ask(cx, update(group, json!({"color":null}))), ok);
        assert_eq!(ask(cx, move_to(other, group)), ok);
        let moved = ask(cx, list.clone());
        assert_eq!(
            moved["result"]["groups"][0],
            json!({"id":group,"name":"work 2 2","collapsed":false})
        );
        assert_eq!(moved["result"]["workspaces"][0]["group"], *group);
        assert_eq!(
            moved["result"]["groups"][1],
            json!({"id":second,"name":"work 2","collapsed":false})
        );
        assert_eq!(ask(cx, move_to(other, &Value::Null)), ok);
        assert_eq!(ask(cx, remove(group)), ok);
        let mut expected = before;
        expected["result"]["groups"] = json!([
            {"id":second,"name":"work 2","collapsed":false},
            {"id":foreign_group,"name":"Work","collapsed":false}
        ]);
        expected["result"]["workspaces"][3]["group"] = foreign_group.clone();
        assert_eq!(ask(cx, list), expected);
    }

    #[gpui::test]
    fn file_preview_requests_obey_tree_visibility_and_bound_utf8(cx: &mut gpui::TestAppContext) {
        use crate::features::workspace::with_remote_test_workspace;
        use std::fs;

        let dir = folder("file-preview-wire");
        let root = dir.join("project");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let bridge = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
            super::super::Bridge::with_push_sender(cx, None, Arc::new(|_| unreachable!()))
        });
        let (agent_tx, agent_rx) = mpsc::channel();
        let cwd = root.clone();
        with_remote_test_workspace(cx, cwd.clone(), vec![], move |workspace, window, cx| {
            let scope = window.window_handle().window_id().as_u64();
            let owner = &workspace.remote_workspaces(scope, cx)[1];
            let started = workspace
                .resume_remote_tab(&owner.id, cwd.join("unused.jsonl"), window, cx)
                .unwrap();
            agent_tx.send(started.agent_ids[0].clone()).unwrap();
        });
        let agent = agent_rx.try_recv().unwrap();
        let file = |params| json!({"id":"r","method":"read_file","params":params});
        let read = |path: &str| file(json!({"agentId":agent,"path":path,"extra":true}));
        let mut guest = connect(&server);
        send(&mut guest, read("empty"));
        response_error(reply(&mut guest), "unauthorized");
        let mut phone = authenticate(&server);
        let mut request = |cx: &mut gpui::TestAppContext, frame| {
            request_through_app(cx, &mut phone, &requests, &bridge.shared, frame)
        };
        // Restore a tab whose folder is absent so a real backend never starts.
        response_error(request(cx, read("empty")), "not_found");
        for name in ["project/src", "project/.git", "project/ignored", "outside"] {
            fs::create_dir_all(dir.join(name)).unwrap();
        }
        fs::write(root.join(".gitignore"), "ignored/\n*.log\nname-�\n").unwrap();
        for path in [
            "project/.git/hidden",
            "project/ignored/hidden",
            "project/src/debug.log",
            "outside/sample",
        ] {
            fs::write(dir.join(path), "fixture\n").unwrap();
        }
        fs::write(root.join("src/hello.txt"), "hello\n").unwrap();
        fs::write(root.join("empty"), "").unwrap();
        // Windows reserves `nul` as a device name.
        let nul_file = if cfg!(windows) { "contains-nul" } else { "nul" };
        fs::write(root.join(nul_file), b"a\0b").unwrap();
        fs::write(root.join("invalid"), [b'a', 0xc3]).unwrap();
        let cap = 128 * 1024;
        let text = "x".repeat(cap - 1);
        fs::write(root.join("cut"), format!("{text}é!")).unwrap();
        fs::write(root.join("escaped"), "\u{1}".repeat(cap + 1)).unwrap();
        let mut exact = vec![b'x'; cap];
        exact[8192] = 0;
        fs::write(root.join("exact"), &exact).unwrap();
        let exact_text = String::from_utf8(exact.clone()).unwrap();
        exact.push(0xff);
        fs::write(root.join("binary-after-cut"), exact).unwrap();
        for i in 0..500 {
            fs::write(root.join(format!("src/a{i:03}")), "").unwrap();
        }
        for (path, expected) in [
            (
                "src/hello.txt",
                json!({"kind":"text","text":"hello\n","size":6}),
            ),
            ("empty", json!({"kind":"text","text":"","size":0})),
            (nul_file, json!({"kind":"binary","size":3})),
            ("invalid", json!({"kind":"binary","size":2})),
            (
                "cut",
                json!({"kind":"text","text":text,"size":cap+2,"truncated":true}),
            ),
            (
                "escaped",
                json!({"kind":"text","text":"\u{1}".repeat(cap),"size":cap+1,"truncated":true}),
            ),
            ("exact", json!({"kind":"text","text":exact_text,"size":cap})),
            (
                "binary-after-cut",
                json!({"kind":"text","text":exact_text,"size":cap+1,"truncated":true}),
            ),
        ] {
            let frame = request(cx, read(path));
            assert!(frame.to_string().len() <= MAX_FRAME);
            assert_eq!(frame, json!({"id":"r","result":expected}), "{path}");
        }
        for path in [
            "..",
            "src/../empty",
            "/etc",
            "src/",
            "x\0y",
            &"é".repeat(2049),
        ] {
            response_error(request(cx, read(path)), "bad_request");
        }
        for params in [
            json!([agent, "empty"]),
            json!({"agentId":agent}),
            json!({"agentId":"","path":"empty"}),
            json!({"agentId":"é".repeat(257),"path":"empty"}),
        ] {
            response_error(request(cx, file(params)), "bad_request");
        }
        for path in [
            "",
            "src",
            "gone",
            ".git/hidden",
            "ignored/hidden",
            "src/debug.log",
        ] {
            response_error(request(cx, read(path)), "not_found");
        }
        assert_eq!(
            request(cx, file(json!({"agentId":"missing","path":"empty"}))),
            json!({"id":"r","error":{"code":"not_found","message":"No agent missing"}})
        );
        assert_eq!(
            request(
                cx,
                json!({"id":"r","method":"list_dir","params":{"agentId":agent,"path":"src"}})
            ),
            json!({"id":"r","result":{"entries":(0..500).map(|i| json!({"name":format!("a{i:03}"),"kind":"file"})).collect::<Vec<_>>(),"truncated":true}})
        );
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::ffi::OsStrExt as _;
            // A display name does not make differently encoded entries equal.
            let raw = std::ffi::OsStr::from_bytes(b"name-\xff");
            fs::write(root.join(raw), "different name").unwrap();
            fs::write(root.join("name-�"), "ignored fixture").unwrap();
            response_error(request(cx, read("name-�")), "not_found");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(root.join("src"), root.join("link")).unwrap();
            symlink(root.join("gone"), root.join("dangling")).unwrap();
            symlink("empty/", root.join("dangling-directory")).unwrap();
            symlink(dir.join("outside"), root.join("outside")).unwrap();
            symlink(root.join(".git/hidden"), root.join("hidden-link")).unwrap();
            symlink(root.join("ignored"), root.join("ignored-link")).unwrap();
            for path in [
                "dangling",
                "dangling-directory",
                "outside/sample",
                "hidden-link",
                "ignored-link/hidden",
            ] {
                response_error(request(cx, read(path)), "not_found");
            }
            assert_eq!(
                request(cx, read("link/hello.txt")),
                json!({"id":"r","result":{"kind":"text","text":"hello\n","size":6}})
            );
        }
        assert_eq!(fs::read(root.join("src/hello.txt")).unwrap(), b"hello\n");
        assert_eq!(fs::read(root.join(".git/hidden")).unwrap(), b"fixture\n");
    }

    struct GitPhone {
        phone: Client,
        requests: async_channel::Receiver<InventoryAsk>,
        bridge: super::super::Bridge,
        _server: Server,
        dir: FixtureFolder,
        root: PathBuf,
        agent: String,
    }

    impl GitPhone {
        fn new(cx: &mut gpui::TestAppContext, name: &str) -> Self {
            use crate::features::workspace::with_remote_test_workspace;

            let dir = folder(name);
            let root = dir.join("project");
            let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
            let (server, _, _, _) = start_with_inventory(&dir, tx);
            let bridge = cx.update(|cx| {
                gpui_kit::init(cx);
                crate::shared::themes::init(cx);
                crate::features::browser::init(cx);
                crate::features::hydration::init(cx);
                crate::features::active_break::init(cx);
                cx.set_reduce_motion(true);
                super::super::Bridge::with_push_sender(cx, None, Arc::new(|_| unreachable!()))
            });
            let (agent_tx, agent_rx) = mpsc::channel();
            let cwd = root.join("nested");
            with_remote_test_workspace(cx, cwd.clone(), vec![], move |workspace, window, cx| {
                let scope = window.window_handle().window_id().as_u64();
                let owner = &workspace.remote_workspaces(scope, cx)[1];
                let started = workspace
                    .resume_remote_tab(&owner.id, cwd.join("unused.jsonl"), window, cx)
                    .unwrap();
                agent_tx.send(started.agent_ids[0].clone()).unwrap();
            });
            let agent = agent_rx.try_recv().unwrap();
            let phone = authenticate(&server);
            Self {
                phone,
                requests,
                bridge,
                _server: server,
                dir,
                root,
                agent,
            }
        }

        fn setup(&self) {
            std::fs::create_dir_all(self.root.join("nested")).unwrap();
            self.git(&["init", "--initial-branch=main"]);
            // Keep checkout bytes identical to the LF fixtures on every runner.
            self.git(&["config", "core.autocrlf", "false"]);
            self.git(&["config", "user.name", "Fixture"]);
            self.git(&["config", "user.email", "fixture@example.invalid"]);
            self.git(&["config", "commit.gpgsign", "false"]);
            self.git(&["config", "tag.gpgsign", "false"]);
            self.git(&["config", "core.hooksPath", ".git/no-hooks"]);
            // Stash's clean step must not remove the nested agent cwd.
            self.write(".git/info/exclude", "/nested/keep\n");
            self.write("nested/keep", "");
        }

        fn write(&self, name: &str, body: &str) {
            std::fs::write(self.root.join(name), body).unwrap();
        }

        fn git(&self, args: &[&str]) -> String {
            let output = std::process::Command::new("git")
                .current_dir(&self.root)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_COMMON_DIR")
                .env("GIT_TERMINAL_PROMPT", "0")
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        }

        fn ask(&mut self, cx: &mut gpui::TestAppContext, method: &str, mut params: Value) -> Value {
            if params.get("agentId").is_none() {
                params["agentId"] = json!(self.agent);
            }
            request_through_app(
                cx,
                &mut self.phone,
                &self.requests,
                &self.bridge.shared,
                json!({"id":"r","method":method,"params":params}),
            )
        }

        fn result(&mut self, cx: &mut gpui::TestAppContext, method: &str, params: Value) -> Value {
            let frame = self.ask(cx, method, params);
            assert_eq!(frame["id"], "r", "{frame}");
            assert!(frame.to_string().len() <= MAX_FRAME);
            assert!(frame.get("error").is_none(), "{method}: {frame}");
            frame["result"].clone()
        }

        fn action(&mut self, cx: &mut gpui::TestAppContext, params: Value) {
            assert_eq!(self.result(cx, "git_action", params), json!({}));
        }
    }

    #[gpui::test]
    fn git_wire_reads_page_and_validate_selectors(cx: &mut gpui::TestAppContext) {
        let mut repo = GitPhone::new(cx, "git-reads-wire");
        response_error(
            repo.ask(cx, "git_status", json!({"agentId":"missing"})),
            "not_found",
        );
        response_error(repo.ask(cx, "git_status", json!({})), "not_found");
        repo.setup();
        let unborn = repo.result(cx, "git_status", json!({}));
        assert_eq!(
            unborn["head"],
            json!({"branch":"main","oid":null,"upstream":null,"ahead":0,"behind":0,"dirty":false})
        );
        assert_eq!(unborn["entries"], json!([]));
        assert_eq!(unborn["inProgress"], Value::Null);
        assert!(unborn["lfs"].is_boolean());
        assert_eq!(
            repo.result(cx, "git_log", json!({})),
            json!({"scope":"head","total":0,"commits":[]})
        );
        response_error(repo.ask(cx, "git_commit", json!({})), "not_found");
        repo.write("a.txt", "old\n");
        repo.write("b.txt", "old\n");
        repo.git(&["add", "."]);
        repo.git(&["commit", "-m", "root"]);
        let root = repo.git(&["rev-parse", "HEAD"]);
        repo.git(&["branch", "spare"]);
        repo.write("a.txt", "index\n");
        repo.git(&["add", "a.txt"]);
        repo.write("a.txt", "worktree\n");
        repo.write("b.txt", "other\n");
        let page = repo.result(cx, "git_status", json!({"limit":1,"extra":true}));
        assert_eq!(
            page["entries"],
            json!([{"path":"a.txt","kind":"tracked","index":"M","worktree":"M","staged":{"added":1,"removed":1},"unstaged":{"added":1,"removed":1}}])
        );
        let cursor = &page["nextCursor"];
        assert_eq!(
            repo.result(cx, "git_status", json!({"cursor":cursor}))["entries"][0]["path"],
            "b.txt"
        );
        response_error(
            repo.ask(cx, "git_refs", json!({"kind":"branches","cursor":cursor})),
            "bad_request",
        );
        repo.write(".git/info/attributes", "a.txt diff=blocked\n");
        repo.git(&["config", "diff.blocked.textconv", "this-should-not-run"]);
        for (mode, removed, added) in [
            ("head", "old", "worktree"),
            ("staged", "old", "index"),
            ("unstaged", "index", "worktree"),
            ("commit", "/dev/null", "old"),
        ] {
            let mut params = json!({"path":"a.txt","mode":mode});
            if mode == "commit" {
                params["commit"] = json!(root);
            }
            let diff = repo.result(cx, "git_diff", params);
            assert_eq!(diff["kind"], "text");
            let patch = diff["patch"].as_str().unwrap();
            let removed = if mode == "commit" {
                "--- /dev/null\n".into()
            } else {
                format!("-{removed}\n")
            };
            assert!(patch.contains(&removed), "{patch}");
            assert!(patch.ends_with(&format!("+{added}\n")), "{patch}");
        }
        let page = repo.result(cx, "git_commit", json!({"limit":1}));
        assert_eq!(page["hash"], root);
        assert_eq!(page["message"], "root");
        assert_eq!(
            page["files"],
            json!([{"path":"a.txt","status":"A","added":1,"removed":0}])
        );
        let cursor = &page["nextCursor"];
        let tail = repo.result(cx, "git_commit", json!({"cursor":cursor}));
        assert_eq!(tail["files"][0]["path"], "b.txt");
        assert!(tail.get("nextCursor").is_none());
        repo.git(&["commit", "-m", "second"]);
        response_error(
            repo.ask(cx, "git_commit", json!({"cursor":cursor})),
            "bad_request",
        );
        let log = repo.result(cx, "git_log", json!({"limit":1,"mode":"first_parent"}));
        assert_eq!(log["total"], 2);
        assert_eq!(log["commits"][0]["subject"], "second");
        let log = repo.result(
            cx,
            "git_log",
            json!({"cursor":log["nextCursor"],"mode":"first_parent"}),
        );
        assert_eq!(log["commits"][0]["hash"], root);
        assert!(log.get("nextCursor").is_none());
        let refs = repo.result(cx, "git_refs", json!({"kind":"branches","limit":1}));
        let tail = repo.result(
            cx,
            "git_refs",
            json!({"kind":"branches","cursor":refs["nextCursor"]}),
        );
        let mut branches = [&refs["entries"][0]["name"], &tail["entries"][0]["name"]];
        branches.sort_by_key(|name| name.as_str());
        assert_eq!(branches, [&json!("main"), &json!("spare")]);
        let before = repo.result(cx, "git_status", json!({}));
        for (method, params) in [
            ("git_action", json!({"op":"stage","paths":["../a.txt"]})),
            ("git_action", json!({"op":"switch_branch","branch":"-f"})),
            ("git_action", json!({"op":"not_an_op"})),
            ("git_diff", json!({"path":".git/config","mode":"head"})),
            ("git_status", json!({"limit":101})),
        ] {
            response_error(repo.ask(cx, method, params), "bad_request");
        }
        assert_eq!(repo.result(cx, "git_status", json!({})), before);
        repo.write("large.txt", &"payload\n".repeat(25_000));
        let large = repo.result(cx, "git_diff", json!({"path":"large.txt","mode":"head"}));
        let patch = large["patch"].as_str().unwrap();
        assert!(patch.contains("@@ -0,0 +1,25000 @@\n"));
        assert!(patch.ends_with("+payload\n"));
        assert!(patch.len() <= 128 * 1024);
        assert_eq!(large["truncated"], true);
        repo.write("binary.txt", "one\0two");
        assert_eq!(
            repo.result(
                cx,
                "git_diff",
                json!({"path":"binary.txt","mode":"unstaged"})
            ),
            json!({"kind":"binary"})
        );
        repo.write("literal[1]", "literal\n");
        repo.write("literal1", "other\n");
        let literal = repo.result(cx, "git_diff", json!({"path":"literal[1]","mode":"head"}));
        assert!(literal["patch"].as_str().unwrap().contains("+literal\n"));
        assert!(!literal["patch"].as_str().unwrap().contains("+other\n"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(repo.root.join("b.txt"), repo.root.join("link")).unwrap();
            let diff = repo.result(cx, "git_diff", json!({"path":"link","mode":"head"}));
            assert!(!diff["patch"].as_str().unwrap().contains("+other\n"));
        }
    }

    #[gpui::test]
    fn git_wire_mutates_changes_branches_and_stashes(cx: &mut gpui::TestAppContext) {
        let mut repo = GitPhone::new(cx, "git-changes-wire");
        repo.setup();
        repo.write("a", "root\n");
        repo.action(cx, json!({"op":"stage","paths":["a"]}));
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["entries"][0]["index"],
            "A"
        );
        repo.action(cx, json!({"op":"unstage","paths":["a"]}));
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["entries"][0]["kind"],
            "untracked"
        );
        repo.action(cx, json!({"op":"stage","paths":["a"]}));
        repo.action(cx, json!({"op":"commit","summary":"root"}));
        let root = repo.result(cx, "git_commit", json!({}))["hash"].clone();
        repo.write("a", "dirty\n");
        repo.write("extra", "untracked\n");
        repo.action(cx, json!({"op":"stage_tracked"}));
        let status = repo.result(cx, "git_status", json!({}));
        assert_eq!(status["entries"][0]["index"], "M");
        assert_eq!(status["entries"][1]["kind"], "untracked");
        repo.action(cx, json!({"op":"unstage_all"}));
        repo.action(cx, json!({"op":"discard","path":"a","side":"unstaged"}));
        repo.action(cx, json!({"op":"discard","path":"extra","side":"unstaged"}));
        assert_eq!(
            std::fs::read_to_string(repo.root.join("a")).unwrap(),
            "root\n"
        );
        assert!(!repo.root.join("extra").exists());
        repo.action(cx, json!({"op":"create_branch","name":"spare","at":root}));
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["head"]["branch"],
            "spare"
        );
        repo.action(cx, json!({"op":"switch_branch","branch":"main"}));
        repo.action(cx, json!({"op":"delete_branch","branch":"spare"}));
        assert_eq!(
            repo.result(cx, "git_refs", json!({"kind":"branches"}))["entries"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        repo.write("a", "first\n");
        repo.action(cx, json!({"op":"stash_push","message":"first"}));
        let first = repo.result(cx, "git_refs", json!({"kind":"stashes"}))["entries"][0].clone();
        repo.write("a", "second\n");
        repo.action(cx, json!({"op":"stash_push","message":"second"}));
        let before = repo.result(cx, "git_refs", json!({"kind":"stashes"}));
        let stale = repo.ask(
            cx,
            "git_action",
            json!({"op":"stash_drop","name":first["name"],"hash":first["hash"]}),
        );
        response_error(stale, "not_found");
        assert_eq!(
            repo.result(cx, "git_refs", json!({"kind":"stashes"})),
            before
        );
        let second = &before["entries"][0];
        let first = &before["entries"][1];
        repo.action(
            cx,
            json!({"op":"stash_apply","name":first["name"],"hash":first["hash"]}),
        );
        assert_eq!(
            std::fs::read_to_string(repo.root.join("a")).unwrap(),
            "first\n"
        );
        repo.action(cx, json!({"op":"discard","path":"a","side":"unstaged"}));
        repo.action(
            cx,
            json!({"op":"stash_drop","name":first["name"],"hash":first["hash"]}),
        );
        repo.action(
            cx,
            json!({"op":"stash_pop","name":second["name"],"hash":second["hash"]}),
        );
        assert_eq!(
            std::fs::read_to_string(repo.root.join("a")).unwrap(),
            "second\n"
        );
        assert_eq!(
            repo.result(cx, "git_refs", json!({"kind":"stashes"}))["entries"],
            json!([])
        );
        let bare = repo.dir.join("origin.git");
        repo.git(&["init", "--bare", bare.to_str().unwrap()]);
        repo.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
        repo.action(cx, json!({"op":"stage","paths":["a"]}));
        repo.action(cx, json!({"op":"commit_push","summary":"published"}));
        let published = repo.result(cx, "git_commit", json!({}));
        assert_eq!(published["message"], "published");
        assert_eq!(
            published["hash"],
            repo.git(&[
                "--git-dir",
                bare.to_str().unwrap(),
                "rev-parse",
                "refs/heads/main"
            ])
        );
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["head"]["upstream"],
            "origin/main"
        );
        repo.write("a", "again\n");
        repo.action(cx, json!({"op":"stage","paths":["a"]}));
        repo.action(cx, json!({"op":"commit","summary":"another commit"}));
        repo.action(cx, json!({"op":"push"}));
        assert_eq!(
            repo.git(&["rev-parse", "HEAD"]),
            repo.git(&[
                "--git-dir",
                bare.to_str().unwrap(),
                "rev-parse",
                "refs/heads/main"
            ])
        );
        repo.git(&[
            "remote",
            "set-url",
            "--push",
            "origin",
            repo.dir.join("missing.git").to_str().unwrap(),
        ]);
        repo.write("a", "stays committed\n");
        repo.action(cx, json!({"op":"stage","paths":["a"]}));
        let failed = repo.ask(
            cx,
            "git_action",
            json!({"op":"commit_push","summary":"retained"}),
        );
        assert_eq!(failed["error"]["code"], "git_failed");
        assert_eq!(failed["error"]["data"], json!({"completed":"commit"}));
        assert_eq!(
            repo.result(cx, "git_commit", json!({}))["message"],
            "retained"
        );
    }

    #[gpui::test]
    fn git_wire_history_network_and_conflict_actions(cx: &mut gpui::TestAppContext) {
        let mut repo = GitPhone::new(cx, "git-history-wire");
        repo.setup();
        repo.write("a", "root\n");
        repo.git(&["add", "a"]);
        repo.git(&["commit", "-m", "root"]);
        let root = repo.git(&["rev-parse", "HEAD"]);
        repo.git(&["switch", "-c", "feature"]);
        repo.write("a", "feature\n");
        repo.git(&["commit", "-am", "feature", "-m", "body"]);
        let feature = repo.git(&["rev-parse", "HEAD"]);
        repo.git(&["switch", "main"]);
        repo.write("a", "main\n");
        repo.git(&["commit", "-am", "main"]);
        let main = repo.git(&["rev-parse", "HEAD"]);
        let conflict = |repo: &mut GitPhone, cx: &mut gpui::TestAppContext| {
            let response = repo.ask(
                cx,
                "git_action",
                json!({"op":"cherry_pick","commit":feature}),
            );
            assert_eq!(response["id"], "r");
            assert_eq!(response["error"]["code"], "git_conflict", "{response}");
            assert!(!response["error"]["message"].as_str().unwrap().is_empty());
            assert_eq!(
                response["error"]["data"],
                json!({"inProgress":"cherry_pick","hasConflicts":true})
            );
        };
        conflict(&mut repo, cx);
        repo.action(cx, json!({"op":"abort","operation":"cherry_pick"}));
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["head"]["oid"],
            main
        );
        conflict(&mut repo, cx);
        repo.write("a", "resolved\n");
        repo.action(cx, json!({"op":"stage","paths":["a"]}));
        repo.action(cx, json!({"op":"continue","operation":"cherry_pick"}));
        assert_eq!(
            repo.result(cx, "git_commit", json!({}))["message"],
            "feature\n\nbody"
        );
        repo.action(cx, json!({"op":"reword","subject":"resolved"}));
        let reworded = repo.result(cx, "git_commit", json!({}));
        assert_eq!(reworded["message"], "resolved\n\nbody");
        repo.action(cx, json!({"op":"revert","commit":reworded["hash"]}));
        assert_eq!(
            std::fs::read_to_string(repo.root.join("a")).unwrap(),
            "main\n"
        );
        repo.action(
            cx,
            json!({"op":"reset","commit":root,"mode":"keep_changes"}),
        );
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["entries"][0]["worktree"],
            "M"
        );
        repo.action(
            cx,
            json!({"op":"reset","commit":root,"mode":"discard_changes"}),
        );
        assert_eq!(
            std::fs::read_to_string(repo.root.join("a")).unwrap(),
            "root\n"
        );
        let bare = repo.dir.join("origin.git");
        repo.git(&["init", "--bare", bare.to_str().unwrap()]);
        repo.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
        repo.git(&["push", "-u", "origin", "main"]);
        repo.git(&["push", "origin", "feature:main"]);
        repo.action(cx, json!({"op":"fetch"}));
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["head"]["behind"],
            1
        );
        repo.action(cx, json!({"op":"pull","mode":"ff_only"}));
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["head"]["oid"],
            feature
        );
        repo.action(
            cx,
            json!({"op":"create_tag","name":"v1","at":root,"message":"release"}),
        );
        repo.action(cx, json!({"op":"push_tag","tag":"v1"}));
        repo.action(cx, json!({"op":"delete_tag","tag":"v1"}));
        assert_eq!(
            repo.result(cx, "git_refs", json!({"kind":"tags"}))["entries"],
            json!([])
        );
        assert_eq!(
            repo.git(&[
                "--git-dir",
                bare.to_str().unwrap(),
                "rev-parse",
                "v1^{commit}"
            ]),
            root
        );
        repo.git(&["push", "origin", "feature:refs/heads/tracking"]);
        repo.action(cx, json!({"op":"fetch"}));
        repo.action(
            cx,
            json!({"op":"checkout_remote","branch":"origin/tracking"}),
        );
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["head"]["upstream"],
            "origin/tracking"
        );
        repo.action(cx, json!({"op":"checkout_detached","commit":root}));
        assert_eq!(
            repo.result(cx, "git_status", json!({}))["head"]["branch"],
            Value::Null
        );
    }

    #[test]
    fn git_wire_needs_pairing_and_waits_without_blocking_the_socket() {
        let dir = folder("git-wait-wire");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut guest = connect(&server);
        for method in [
            "git_status",
            "git_diff",
            "git_log",
            "git_commit",
            "git_refs",
            "git_action",
        ] {
            send(&mut guest, json!({"id":"r","method":method}));
            response_error(reply(&mut guest), "unauthorized");
        }
        let mut phone = authenticate(&server);
        send(
            &mut phone,
            json!({"id":"fetch","method":"git_action","params":{"agentId":"a1","op":"fetch"}}),
        );
        let fetch = next_ask(&requests);
        assert!(matches!(fetch.op, InventoryOp::Git { .. }));
        assert!(fetch.begin_scan());
        send(&mut phone, follow_request("other", "unsubscribe", "a1"));
        assert_eq!(reply(&mut phone), json!({"id":"other","result":{}}));
        fetch
            .answer
            .send(InventoryReply::Git(Ok(json!({}))))
            .unwrap();
        assert_eq!(reply(&mut phone), json!({"id":"fetch","result":{}}));
    }

    #[gpui::test]
    fn git_wire_mutation_refreshes_the_existing_subscription(cx: &mut gpui::TestAppContext) {
        let mut repo = GitPhone::new(cx, "git-patch-wire");
        repo.setup();
        repo.write("a", "root\n");
        repo.action(cx, json!({"op":"stage","paths":["a"]}));
        repo.action(cx, json!({"op":"commit","summary":"root"}));
        let commit = repo.result(cx, "git_commit", json!({}))["hash"].clone();
        assert_eq!(repo.result(cx, "subscribe", json!({})), json!({}));
        let snapshot = reply(&mut repo.phone);
        assert_eq!(snapshot["event"], "snapshot");
        assert_eq!(
            snapshot["data"]["git"],
            json!({"branch":"main","changes":[]})
        );
        let shared = repo.bridge.shared.clone();
        let _watch = cx.update(|cx| {
            cx.spawn(async move |cx| super::super::inventory::watch(cx, shared).await)
        });
        repo.action(
            cx,
            json!({"op":"create_branch","name":"updated","at":commit}),
        );
        cx.run_until_parked();
        cx.executor()
            .advance_clock(gentle_core::remote::inventory::INVENTORY_INTERVAL);
        cx.run_until_parked();
        let patch = reply(&mut repo.phone);
        assert_eq!(patch["event"], "patch");
        assert_eq!(
            patch["data"]["git"],
            json!({"branch":"updated","changes":[]})
        );
        assert_eq!(patch["data"]["items"], json!([]));
    }

    #[cfg(unix)]
    #[test]
    fn git_worktree_root_preserves_trailing_whitespace() {
        let fixture = FixtureFolder::new("git-root-whitespace");
        let root = fixture.join("project ");
        std::fs::create_dir(&root).unwrap();
        assert!(
            pi_rpc::command("git")
                .args(["init", "-q"])
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(
            crate::features::git::toplevel(&root).and_then(|path| path.canonicalize().ok()),
            Some(root.canonicalize().unwrap())
        );
    }

    #[gpui::test]
    fn git_wire_rejects_empty_push_rewrite_without_editing_config(cx: &mut gpui::TestAppContext) {
        let mut repo = GitPhone::new(cx, "git-empty-push-rewrite");
        repo.setup();
        let config = repo.root.join(".git/config");
        for key in [
            "url.file:///nonexistent/.pushInsteadOf",
            "url.file:///nonexistent/.insteadOf",
        ] {
            repo.git(&["config", key, ""]);
            let before = std::fs::read(&config).unwrap();
            assert_eq!(
                (repo.ask(
                    cx,
                    "git_action",
                    json!({"op":"add_remote","name":"other","url":"https://example.invalid/repo"}),
                ), std::fs::read(&config).unwrap() == before),
                (json!({"id":"r","error":{"code":"bad_request","message":"Remote URLs must use HTTPS or SSH without embedded credentials"}}), true)
            );
            repo.git(&["config", "--unset", key]);
        }
    }

    fn assert_file_methods_hide(cx: &mut gpui::TestAppContext, repo: &mut GitPhone, dir: &str) {
        let path = format!("{dir}/config");
        assert_eq!(
            (
                repo.ask(cx, "read_file", json!({"path":path})),
                repo.ask(cx, "list_dir", json!({"path":dir})),
                repo.ask(cx, "list_dir", json!({"path":path})),
            ),
            (
                json!({"id":"r","error":{"code":"not_found","message":format!("No file \"{path}\"")}}),
                json!({"id":"r","error":{"code":"not_found","message":format!("No folder \"{dir}\"")}}),
                json!({"id":"r","error":{"code":"not_found","message":format!("No folder \"{path}\"")}}),
            )
        );
    }

    #[gpui::test]
    fn file_methods_hide_case_variants_of_git_metadata(cx: &mut gpui::TestAppContext) {
        let mut repo = GitPhone::new(cx, "file-variant-metadata");
        repo.setup();
        for dir in [".GIT", ".Git"] {
            std::fs::create_dir_all(repo.root.join("nested").join(dir)).unwrap();
            repo.write(&format!("nested/{dir}/config"), "fixture");
        }
        for dir in [".GIT", ".Git"] {
            assert_file_methods_hide(cx, &mut repo, dir);
        }
        repo.write("nested/visible", "fixture");
        assert_eq!(
            repo.result(cx, "list_dir", json!({"path":""})),
            json!({"entries":[{"name":"visible","kind":"file"}]})
        );
    }

    #[gpui::test]
    fn file_methods_hide_the_actual_git_directory(cx: &mut gpui::TestAppContext) {
        let mut repo = GitPhone::new(cx, "file-actual-metadata");
        std::fs::create_dir_all(repo.root.join("nested")).unwrap();
        repo.git(&["-C", "nested", "init", "--separate-git-dir", "metadata"]);
        assert_file_methods_hide(cx, &mut repo, "metadata");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("metadata", repo.root.join("nested/alias")).unwrap();
            assert_file_methods_hide(cx, &mut repo, "alias");
        }
    }

    #[gpui::test]
    fn git_wire_remote_rewrites_and_nonforced_worktree_removal(cx: &mut gpui::TestAppContext) {
        let mut repo = GitPhone::new(cx, "git-remote-worktree-wire");
        repo.setup();
        repo.write("a", "root\n");
        repo.git(&["add", "a"]);
        repo.git(&["commit", "-m", "root"]);
        for url in [
            "/tmp/another",
            "ext::command",
            "https://secret@example.invalid/repo",
            "ssh://git:secret@example.invalid/repo",
            "C:/local/repo",
            "https://example.invalid/repo?token=secret",
        ] {
            response_error(
                repo.ask(
                    cx,
                    "git_action",
                    json!({"op":"add_remote","name":"other","url":url}),
                ),
                "bad_request",
            );
        }
        repo.git(&[
            "config",
            "url.file:///nonexistent/.insteadOf",
            "https://rewritten.invalid/",
        ]);
        repo.git(&[
            "config",
            "url.file:///nonexistent/.pushInsteadOf",
            "https://push-rewritten.invalid/",
        ]);
        for url in [
            "https://rewritten.invalid/repo",
            "https://push-rewritten.invalid/repo",
        ] {
            response_error(
                repo.ask(
                    cx,
                    "git_action",
                    json!({"op":"add_remote","name":"other","url":url}),
                ),
                "bad_request",
            );
        }
        assert_eq!(
            repo.result(cx, "git_refs", json!({"kind":"remotes"}))["entries"],
            json!([])
        );
        repo.action(
            cx,
            json!({"op":"add_remote","name":"other","url":"ssh://git@example.invalid/repo"}),
        );
        assert_eq!(
            repo.result(cx, "git_refs", json!({"kind":"remotes"}))["entries"],
            json!([{"name":"other"}])
        );
        let linked = repo.dir.join("linked");
        repo.git(&["worktree", "add", "-b", "linked", linked.to_str().unwrap()]);
        let worktrees = repo.result(cx, "git_refs", json!({"kind":"worktrees"}));
        let path = &worktrees["entries"][1]["path"];
        assert_eq!(worktrees["entries"][1]["branch"], "linked");
        std::fs::write(linked.join("a"), "uncommitted\n").unwrap();
        response_error(
            repo.ask(
                cx,
                "git_action",
                json!({"op":"remove_worktree","path":path,"deleteBranch":"linked"}),
            ),
            "git_failed",
        );
        assert_eq!(
            std::fs::read_to_string(linked.join("a")).unwrap(),
            "uncommitted\n"
        );
        std::fs::write(linked.join("a"), "root\n").unwrap();
        repo.action(
            cx,
            json!({"op":"remove_worktree","path":path,"deleteBranch":"linked"}),
        );
        assert_eq!(
            repo.result(cx, "git_refs", json!({"kind":"worktrees"}))["entries"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            repo.result(cx, "git_refs", json!({"kind":"branches"}))["entries"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let prune = repo.result(cx, "git_refs", json!({"kind":"worktree_prune"}));
        assert_eq!(prune, json!({"kind":"worktree_prune","entries":[]}));
        repo.action(
            cx,
            json!({"op":"prune_worktrees","entries":prune["entries"]}),
        );
    }

    #[gpui::test]
    fn pal_catalog_requests_page_select_and_serve_previews_with_the_live_pal_off(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::features::pets;
        use base64::Engine as _;
        use gentle_core::pets::{PetSize, Place};
        use std::fs;

        let dir = folder("pal-catalog-wire");
        let store = dir.join("settings.json");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let bridge = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            super::super::Bridge::with_push_sender(cx, None, Arc::new(|_| unreachable!()))
        });
        let list = || json!({"id":"r","method":"list_pals"});
        let select =
            |id: &str| json!({"id":"r","method":"select_pal","params":{"palId":id,"extra":0}});
        let sprite = |hash: &str, offset| json!({"id":"r","method":"pal_sprite","params":{"sprite":hash,"offset":offset}});
        let mut guest = connect(&server);
        for frame in [list(), select("second-pet"), sprite("x", 0)] {
            send(&mut guest, frame);
            response_error(reply(&mut guest), "unauthorized");
        }
        let mut phone = authenticate(&server);
        let mut request = |cx: &mut gpui::TestAppContext, frame| {
            request_through_app(cx, &mut phone, &requests, &bridge.shared, frame)
        };
        response_error(request(cx, list()), "not_ready");
        response_error(request(cx, select("second-pet")), "not_ready");
        let original = cx.update(|cx| {
            pets::install_test_pet(store.clone(), cx);
            pets::add_test_package(&dir, cx);
            pets::add_remote_catalog_fixtures(cx);
            let mut settings = pets::settings(cx).clone();
            settings.enabled = false;
            settings.pet = None;
            settings.place = Place::Desktop;
            settings.size = PetSize::LARGE;
            settings.position = Some((12., 34.));
            pets::set(settings.clone(), cx);
            settings
        });
        cx.run_until_parked();
        let first = request(cx, list());
        assert_eq!(first["id"], "r");
        assert_eq!(first["result"]["selectedId"], "test-pet");
        assert_eq!(first["result"]["truncated"], true);
        let rows = first["result"]["pals"].as_array().unwrap();
        assert_eq!(rows.len(), 50);
        assert_eq!(
            rows[0],
            json!({"id":"test-pet","name":"test-pet","preview":null})
        );
        let bytes = fs::read(dir.join("source/atlas.png")).unwrap();
        let hash = sha256_hex(&bytes);
        assert_eq!(
            rows[1],
            json!({"id":"second-pet","name":"Second Pet","preview":{"sprite":hash,"version":1}})
        );
        assert_eq!(
            rows[2],
            json!({"id":"extra-00","name":"é".repeat(255) + "x","preview":null})
        );
        assert_eq!(rows[49]["id"], "extra-47");
        let cursor = first["result"]["nextCursor"].as_str().unwrap();
        let page = |cursor: Value| json!({"id":"r","method":"list_pals","params":{"cursor":cursor,"extra":true}});
        assert_eq!(
            request(cx, page(json!(cursor))),
            json!({"id":"r","result":{"selectedId":"test-pet","pals":[
                {"id":"extra-48","name":"extra-48","preview":null}, {"id":"extra-49","name":"extra-49","preview":null}
            ]}})
        );
        for cursor in [
            Value::Null,
            json!(1),
            json!("bad"),
            json!("999"),
            json!("x".repeat(1025)),
        ] {
            response_error(request(cx, page(cursor)), "bad_request");
        }
        for frame in [
            select(""),
            select(&"x".repeat(513)),
            json!({"id":"r","method":"list_pals","params":null}),
            json!({"id":"r","method":"select_pal","params":["second-pet"]}),
            json!({"id":"r","method":"select_pal","params":{}}),
            sprite("", 0),
        ] {
            response_error(request(cx, frame), "bad_request");
        }
        let stored = fs::read(&store).unwrap();
        response_error(request(cx, select("absent")), "not_found");
        assert_eq!(cx.update(|cx| pets::settings(cx).clone()), original);
        assert_eq!(fs::read(&store).unwrap(), stored);
        let data = base64::engine::general_purpose::STANDARD
            .encode(&bytes[1..bytes.len().min(1 + pal::CHUNK_SIZE)]);
        assert_eq!(
            request(cx, sprite(&hash, 1)),
            json!({"id":"r","result":{"data":data,"offset":1,"total":bytes.len(),"mime":"image/png"}})
        );
        response_error(request(cx, sprite(&hash, bytes.len())), "bad_request");
        #[cfg(unix)]
        {
            let atlas = dir.join("source/atlas.png");
            let outside = dir.join("outside.png");
            fs::rename(&atlas, &outside).unwrap();
            std::os::unix::fs::symlink(&outside, &atlas).unwrap();
            assert_eq!(
                (
                    request(cx, sprite(&hash, 0)),
                    request(cx, list())["result"]["pals"][1]["preview"].clone(),
                ),
                (
                    json!({"id":"r","error":{"code":"not_found","message":"Unknown or stale sprite; use the latest pal event's"}}),
                    Value::Null,
                )
            );
            fs::rename(&outside, &atlas).unwrap();
        }
        assert_eq!(
            request(cx, select("second-pet")),
            json!({"id":"r","result":{"selectedId":"second-pet"}})
        );
        let mut selected = original;
        selected.pet = Some("second-pet".into());
        assert_eq!(cx.update(|cx| pets::settings(cx).clone()), selected);
        assert_eq!(request(cx, list())["result"]["selectedId"], "second-pet");
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&store).unwrap()).unwrap()["pets"],
            selected.to_json()
        );
        fs::write(&store, "{}").unwrap();
        assert_eq!(
            request(cx, select("second-pet")),
            json!({"id":"r","result":{"selectedId":"second-pet"}})
        );
        assert_eq!(fs::read(&store).unwrap(), b"{}");
        let atlas = dir.join("source/atlas.png");
        fs::OpenOptions::new()
            .write(true)
            .open(&atlas)
            .unwrap()
            .set_len(pal::MAX_SPRITE_BYTES + 1)
            .unwrap();
        assert_eq!(
            request(cx, list())["result"]["pals"][1]["preview"],
            Value::Null
        );
        fs::write(atlas, b"no longer an atlas").unwrap();
        response_error(request(cx, sprite(&hash, 0)), "not_found");
        assert_eq!(
            request(cx, list())["result"]["pals"][1]["preview"],
            Value::Null
        );
    }

    fn follow_request(id: &str, method: &str, agent: &str) -> Value {
        json!({"id": id, "method": method, "params": {"agentId": agent}})
    }

    fn conversation(id: u64, text: &str, running: bool) -> Arc<Conversation> {
        Arc::new(Conversation {
            id,
            items: vec![gentle_core::remote::wire::Item::User {
                text: text.into(),
                images: vec![],
                truncated: false,
            }],
            running,
            activity: Default::default(),
            git: Default::default(),
            composer: Default::default(),
            accounts: None,
            review: None,
        })
    }

    fn following_phone() -> (FixtureFolder, Server, Client, TranscriptSlot) {
        let dir = folder("following");
        let (tx, rx) = async_channel::bounded::<InventoryAsk>(1);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let slot = Arc::new(Mutex::new(conversation(42, "initial", false)));
        let fake = slot.clone();
        std::thread::spawn(move || {
            while let Ok(ask) = rx.recv_blocking() {
                let answer = match ask.op {
                    InventoryOp::Follow(agent_id) if agent_id == "a1" => {
                        InventoryReply::Following {
                            agent_id,
                            transcript: fake.clone(),
                        }
                    }
                    InventoryOp::Follow(agent) => {
                        InventoryReply::Error(ErrorCode::NotFound, format!("No agent {agent}"))
                    }
                    InventoryOp::ListDir { agent_id, path } => {
                        assert_eq!(agent_id, "a1");
                        if path == "src" {
                            use gentle_core::remote::folders::{Entry, Folder, Kind};
                            InventoryReply::Folder(Folder::bounded([Entry {
                                name: "main.rs".into(),
                                kind: Kind::File,
                            }]))
                        } else {
                            InventoryReply::Error(
                                ErrorCode::NotFound,
                                format!("No folder \"{path}\""),
                            )
                        }
                    }
                    InventoryOp::Control(Method::CancelJob { agent_id, job_id }) => {
                        assert_eq!(agent_id, "a1");
                        if job_id == "job-1" {
                            InventoryReply::Done
                        } else {
                            InventoryReply::Error(ErrorCode::NotFound, format!("No job {job_id}"))
                        }
                    }
                    InventoryOp::Control(Method::GetSubagentActivity {
                        agent_id,
                        subagent_id,
                    }) => {
                        assert_eq!(agent_id, "a1");
                        if subagent_id == "task-2" {
                            use gentle_core::activity::{Thread, ThreadItem};
                            InventoryReply::SubagentActivity(
                                gentle_core::remote::activity::SubagentActivity::from_thread(
                                    &subagent_id,
                                    &Thread {
                                        dropped: 0,
                                        items: vec![ThreadItem::Tool {
                                            name: "read".into(),
                                            args: "PRIVATE-SENTINEL".into(),
                                            running: true,
                                            is_error: false,
                                            output: None,
                                        }],
                                    },
                                    false,
                                ),
                            )
                        } else {
                            InventoryReply::Error(
                                ErrorCode::NotFound,
                                format!("No subagent {subagent_id}"),
                            )
                        }
                    }
                    InventoryOp::Control(Method::GetJobOutput { agent_id, job_id }) => {
                        assert_eq!(agent_id, "a1");
                        if job_id == "job-1" {
                            let output = (1..=21)
                                .map(|n| n.to_string())
                                .collect::<Vec<_>>()
                                .join("\n");
                            InventoryReply::JobOutput(
                                gentle_core::remote::activity::JobOutput::bounded(&output, false),
                            )
                        } else {
                            InventoryReply::Error(ErrorCode::NotFound, format!("No job {job_id}"))
                        }
                    }
                    other => panic!("unexpected request: {other:?}"),
                };
                let _ = ask.answer.send(answer);
            }
        });
        let client = authenticate(&server);
        (dir, server, client, slot)
    }

    fn snapshot(epoch: u64, text: &str) -> Value {
        json!({"event": "snapshot", "data": {"agentId": "a1", "epoch": epoch, "omitted": 0,
            "items": [{"kind": "user", "text": text}],
            "activity": {"subagents": [], "jobs": [], "todos": []},
            "git": {"branch": null, "changes": []},
            "composer": {"models": [], "model": null, "compacting": false}}})
    }

    fn patch(epoch: u64, text: &str, running: bool) -> Value {
        json!({"event": "patch", "data": {"agentId": "a1", "epoch": epoch, "from": 0,
            "items": [{"kind": "user", "text": text}], "running": running}})
    }

    fn subscribe(client: &mut Client) {
        send(client, follow_request("s", "subscribe", "a1"));
        assert_eq!(reply(client), json!({"id": "s", "result": {}}));
        assert_eq!(reply(client), snapshot(1, "initial"));
    }

    #[test]
    fn subscribe_needs_authentication_and_a_known_agent() {
        let (_dir, server, mut phone, _) = following_phone();
        let mut guest = connect(&server);
        send(&mut guest, follow_request("s", "subscribe", "a1"));
        assert_eq!(
            reply(&mut guest),
            json!({"id": "s", "error": {"code": "unauthorized",
            "message":"Say hello with a paired device's token first"}})
        );
        send(&mut phone, follow_request("m", "subscribe", "missing"));
        assert_eq!(
            reply(&mut phone),
            json!({"id": "m", "error":{"code":"not_found","message":"No agent missing"}})
        );
        subscribe(&mut phone);
    }

    #[test]
    fn subscribed_phone_gets_snapshot_then_patch_and_a_new_epoch() {
        let (_dir, _server, mut phone, state) = following_phone();
        subscribe(&mut phone);
        *lock(&state) = conversation(42, "updated", true);
        assert_eq!(reply(&mut phone), patch(1, "updated", true));
        *lock(&state) = conversation(43, "updated", true);
        assert_eq!(reply(&mut phone), snapshot(2, "updated"));
        *lock(&state) = conversation(43, "updated", false);
        assert_eq!(
            reply(&mut phone),
            json!({"event":"patch","data":{
                "agentId":"a1", "epoch":2, "from":1, "items":[], "running":false,
            }})
        );
    }

    #[test]
    fn activity_changes_are_sent_without_a_transcript_change_and_can_clear_the_lists() {
        use gentle_core::remote::activity::Activity;
        use gentle_core::tools::TodoTask;

        let (_dir, _server, mut phone, state) = following_phone();
        subscribe(&mut phone);
        let mut updated = conversation(42, "initial", false);
        Arc::get_mut(&mut updated).unwrap().activity = Activity::bounded(
            [],
            [],
            &[TodoTask {
                id: Some(1),
                title: "Ship".into(),
                status: "blocked".into(),
                note: Some("Review".into()),
            }],
            false,
        );
        *lock(&state) = updated;
        let event = |todos| {
            json!({"event":"patch","data":{
                "agentId":"a1", "epoch":1, "from":1, "items":[], "running":false,
                "activity":{"subagents":[], "jobs":[], "todos":todos},
            }})
        };
        assert_eq!(
            reply(&mut phone),
            event(json!([{"id":1,"title":"Ship","status":"blocked","note":"Review"}]))
        );
        *lock(&state) = conversation(42, "initial", false);
        assert_eq!(reply(&mut phone), event(json!([])));
        assert_no_transcript(&mut phone);
    }

    #[test]
    fn job_output_requests_return_a_bounded_tail_or_not_found_without_subscribing() {
        let (_dir, server, mut phone, _) = following_phone();
        let mut guest = connect(&server);
        let request = |job_id| {
            json!({"id":"j","method":"get_job_output","params":{
                "agentId":"a1","jobId":job_id,
            }})
        };
        send(&mut guest, request("job-1"));
        assert_eq!(
            reply(&mut guest),
            json!({"id":"j","error":{
                "code":"unauthorized","message":"Say hello with a paired device's token first",
            }})
        );
        send(&mut phone, request("job-1"));
        assert_eq!(
            reply(&mut phone),
            json!({"id":"j","result":{
                "output":(2..=21).map(|n| n.to_string()).collect::<Vec<_>>().join("\n"), "truncated":true,
            }})
        );
        send(&mut phone, request("missing"));
        assert_eq!(
            reply(&mut phone),
            json!({"id":"j","error":{"code":"not_found","message":"No job missing"}})
        );
        assert_no_transcript(&mut phone);
    }

    #[test]
    fn subagent_activity_needs_authentication_and_answers_without_subscribing() {
        let (_dir, server, mut phone, _) = following_phone();
        let mut guest = connect(&server);
        let request = |subagent_id| {
            json!({"id":"a","method":"get_subagent_activity","params":{
                "agentId":"a1","subagentId":subagent_id,
            }})
        };
        send(&mut guest, request("task-2"));
        assert_eq!(
            reply(&mut guest),
            json!({"id":"a","error":{
                "code":"unauthorized","message":"Say hello with a paired device's token first",
            }})
        );
        send(&mut phone, request("task-2"));
        assert_eq!(
            reply(&mut phone),
            json!({"id":"a","result":{
                "subagentId":"task-2","tools":[{"kind":"read","state":"running"}],
            }})
        );
        send(&mut phone, request("task-3"));
        assert_eq!(
            reply(&mut phone),
            json!({"id":"a","error":{"code":"not_found","message":"No subagent task-3"}})
        );
        assert_no_transcript(&mut phone);
    }

    #[test]
    fn cancel_job_needs_authentication_and_reaches_the_agent_without_subscribing() {
        let (_dir, server, mut phone, _) = following_phone();
        let mut guest = connect(&server);
        let request = |job_id| json!({"id":"c","method":"cancel_job","params":{"agentId":"a1","jobId":job_id}});
        send(&mut guest, request("job-1"));
        assert_eq!(
            reply(&mut guest),
            json!({"id":"c","error":{
                "code":"unauthorized","message":"Say hello with a paired device's token first",
            }})
        );
        send(&mut phone, request("job-1"));
        assert_eq!(reply(&mut phone), json!({"id":"c","result":{}}));
        send(&mut phone, request("missing"));
        assert_eq!(
            reply(&mut phone),
            json!({"id":"c","error":{"code":"not_found","message":"No job missing"}})
        );
        assert_no_transcript(&mut phone);
    }

    #[test]
    fn list_dir_needs_authentication_and_answers_without_subscribing() {
        let (_dir, server, mut phone, _) = following_phone();
        let mut guest = connect(&server);
        let request = |path: &str| json!({"id":"d","method":"list_dir","params":{"agentId":"a1","path":path}});
        send(&mut guest, request("src"));
        assert_eq!(
            reply(&mut guest),
            json!({"id":"d","error":{
                "code":"unauthorized","message":"Say hello with a paired device's token first",
            }})
        );
        send(&mut phone, request("src"));
        assert_eq!(
            reply(&mut phone),
            json!({"id":"d","result":{"entries":[{"name":"main.rs","kind":"file"}]}})
        );
        send(&mut phone, request("missing"));
        assert_eq!(
            reply(&mut phone),
            json!({"id":"d","error":{"code":"not_found","message":"No folder \"missing\""}})
        );
        // Escapes never reach the desktop's UI thread.
        send(&mut phone, request("../etc"));
        assert_eq!(
            reply(&mut phone),
            json!({"id":"d","error":{"code":"bad_request",
                "message":"path must be relative to the agent's folder, without empty, . or .. names"}})
        );
        assert_no_transcript(&mut phone);
    }

    #[test]
    fn engram_requests_need_authentication() {
        let (_dir, server, _phone, _) = following_phone();
        let mut guest = connect(&server);
        for (method, params) in [
            ("engram_memories", json!({"agentId":"a1","scope":"all"})),
            ("engram_memory", json!({"agentId":"a1","id":7})),
            ("engram_sync", json!({"agentId":"a1"})),
            ("engram_unignore", json!({"agentId":"a1"})),
        ] {
            send(
                &mut guest,
                json!({"id":"e","method":method,"params":params}),
            );
            assert_eq!(
                reply(&mut guest),
                json!({"id":"e","error":{
                    "code":"unauthorized","message":"Say hello with a paired device's token first",
                }}),
                "{method}"
            );
        }
    }

    #[test]
    fn genui_requests_need_authentication() {
        let (_dir, server, _phone, _) = following_phone();
        let mut guest = connect(&server);
        for (method, params) in [
            ("genui_surfaces", json!({"agentId":"a1"})),
            (
                "genui_event",
                json!({"agentId":"a1","id":"ui-1","version":1,"changes":[],"summary":[],"spec":{}}),
            ),
            // Even with bad params.
            ("genui_event", json!(["a1"])),
        ] {
            send(
                &mut guest,
                json!({"id":"g","method":method,"params":params}),
            );
            assert_eq!(
                reply(&mut guest),
                json!({"id":"g","error":{
                    "code":"unauthorized","message":"Say hello with a paired device's token first",
                }}),
                "{method}"
            );
        }
    }

    #[test]
    fn a_waiting_genui_event_doesnt_hold_up_other_requests() {
        let dir = folder("genui-waits");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut phone = authenticate(&server);
        let next_ask = || {
            let until = Instant::now() + Duration::from_secs(1);
            loop {
                if let Ok(ask) = requests.try_recv() {
                    break ask;
                }
                assert!(Instant::now() < until, "missing GPUI request");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        send(
            &mut phone,
            json!({"id":"e","method":"genui_event","params":{"agentId":"a1","id":"ui-1",
                "version":1,"changes":[],"summary":[],"spec":{}}}),
        );
        let event = next_ask();
        assert!(matches!(event.op, InventoryOp::GenuiEvent { .. }));
        // The extension's answer can take seconds: the desktop holds it.
        assert!(event.begin_scan());
        send(
            &mut phone,
            json!({"id":"s","method":"genui_surfaces","params":{"agentId":"a1"}}),
        );
        let surfaces = next_ask();
        surfaces
            .answer
            .send(InventoryReply::GenuiSurfaces(vec![]))
            .unwrap();
        assert_eq!(
            reply(&mut phone),
            json!({"id":"s","result":{"surfaces":[]}})
        );
        event
            .answer
            .send(InventoryReply::Error(
                ErrorCode::NotReady,
                "The extension did not answer in time".into(),
            ))
            .unwrap();
        assert_eq!(
            reply(&mut phone),
            json!({"id":"e","error":{"code":"not_ready","message":"The extension did not answer in time"}})
        );
    }

    fn assert_no_transcript(client: &mut Client) {
        let MaybeTlsStream::Plain(stream) = client.get_ref() else {
            panic!("expected loopback TCP");
        };
        stream.set_read_timeout(Some(TICK * 2)).unwrap();
        assert!(matches!(client.read(), Err(error) if idle(&error)));
        let MaybeTlsStream::Plain(stream) = client.get_ref() else {
            unreachable!()
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
    }

    #[test]
    fn unsubscribe_and_disconnect_are_local_to_each_phone() {
        let (_dir, server, mut first, state) = following_phone();
        let mut second = authenticate(&server);
        subscribe(&mut first);
        subscribe(&mut second);
        send(&mut first, follow_request("u", "unsubscribe", "a1"));
        assert_eq!(reply(&mut first), json!({"id":"u","result":{}}));
        send(&mut first, follow_request("u", "unsubscribe", "missing"));
        assert_eq!(reply(&mut first), json!({"id":"u","result":{}}));
        *lock(&state) = conversation(42, "live", true);
        assert_eq!(reply(&mut second), patch(1, "live", true));
        assert_no_transcript(&mut first);
        drop(second);
        let mut reconnected = authenticate(&server);
        assert_no_transcript(&mut reconnected);
    }

    #[test]
    fn a_busy_subscribed_phone_gets_the_final_state_within_the_rate_cap() {
        let (_dir, _server, mut phone, state) = following_phone();
        subscribe(&mut phone);
        let started = Instant::now();
        *lock(&state) = conversation(42, "first", true);
        // Wake the connection instead of relying on its 200 ms read tick.
        phone.send(Message::Pong(Default::default())).unwrap();
        assert_eq!(reply(&mut phone), patch(1, "first", true));
        *lock(&state) = conversation(42, "intermediate", true);
        *lock(&state) = conversation(42, "final", false);
        phone.send(Message::Pong(Default::default())).unwrap();
        assert_eq!(reply(&mut phone), patch(1, "final", false));
        assert!(started.elapsed() >= Duration::from_millis(100));
        assert_no_transcript(&mut phone);
    }

    #[test]
    fn remote_prompt() {
        control_cases(
            "prompt",
            json!({"text":"!plain text"}),
            &[None, Some(ErrorCode::NotFound), Some(ErrorCode::NotReady)],
        );
        control_cases("prompt", json!({"text":"/plain text"}), &[None]);
    }

    #[test]
    fn remote_stop() {
        control_cases(
            "stop",
            json!({}),
            &[None, Some(ErrorCode::NotFound), Some(ErrorCode::NotReady)],
        );
    }

    #[test]
    fn remote_answer() {
        control_cases(
            "answer",
            json!({"requestId":"req","value":"text"}),
            &[
                None,
                Some(ErrorCode::NotFound),
                Some(ErrorCode::StaleRequest),
                Some(ErrorCode::BadRequest),
            ],
        );
        control_cases(
            "answer",
            json!({"requestId":"req","confirmed":false}),
            &[None],
        );
        control_cases(
            "answer",
            json!({"requestId":"req","cancelled":true}),
            &[None],
        );
    }

    #[test]
    fn remote_permission_mode() {
        for mode in ["normal", "auto", "yolo", "super-yolo"] {
            control_cases("set_permission_mode", json!({"mode":mode}), &[None]);
        }
        control_cases(
            "set_permission_mode",
            json!({"mode":"normal"}),
            &[
                Some(ErrorCode::NotFound),
                Some(ErrorCode::NotReady),
                Some(ErrorCode::Unsupported),
            ],
        );
    }

    #[test]
    fn remote_account_and_review_commands() {
        let errors = [
            None,
            Some(ErrorCode::NotFound),
            Some(ErrorCode::NotReady),
            Some(ErrorCode::BadRequest),
        ];
        control_cases("switch_account", json!({"name":"Work"}), &errors);
        control_cases("account_usage", json!({"name":"Work"}), &errors);
        control_cases("account_usage", json!({}), &[None]);
        control_cases(
            "set_review_mode",
            json!({"enabled":false,"scope":"repository"}),
            &errors,
        );
        control_cases(
            "set_review_mode",
            json!({"enabled":true,"scope":"global"}),
            &[None],
        );
        control_cases("confirm_review_mode", json!({"token":"r1"}), &errors);
    }

    #[test]
    fn account_and_review_commands_need_authentication_and_valid_params() {
        let dir = folder("account-review-auth");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut guest = connect(&server);
        for method in [
            "switch_account",
            "account_usage",
            "set_review_mode",
            "confirm_review_mode",
        ] {
            send(
                &mut guest,
                json!({"id":"g","method":method,"params":{"agentId":"a1","name":"Work",
                    "enabled":true,"scope":"global","token":"r1"}}),
            );
            assert_eq!(
                reply(&mut guest),
                json!({"id":"g","error":{"code":"unauthorized",
                    "message":"Say hello with a paired device's token first"}})
            );
        }
        let mut phone = authenticate(&server);
        for (params, method, message) in [
            (
                json!({"agentId":"a1","name":""}),
                "switch_account",
                "name must be non-empty and at most 512 bytes",
            ),
            (
                json!({"agentId":"a1","token":""}),
                "confirm_review_mode",
                "token must be non-empty and at most 512 bytes",
            ),
        ] {
            send(
                &mut phone,
                json!({"id":"b","method":method,"params":params}),
            );
            assert_eq!(
                reply(&mut phone),
                json!({"id":"b","error":{"code":"bad_request","message":message}})
            );
        }
        // Malformed params never reach the desktop's UI thread.
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn remote_composer_commands() {
        let errors = [
            None,
            Some(ErrorCode::NotFound),
            Some(ErrorCode::NotReady),
            Some(ErrorCode::BadRequest),
        ];
        control_cases("set_model", json!({"model":"gpt-5"}), &errors);
        control_cases(
            "set_model",
            json!({"model":"gpt-5","provider":"openai"}),
            &[None],
        );
        control_cases("set_thinking_level", json!({"level":"high"}), &errors);
        control_cases(
            "compact",
            json!({}),
            &[None, Some(ErrorCode::NotFound), Some(ErrorCode::NotReady)],
        );
    }

    #[test]
    fn uploads_need_authentication() {
        let dir = folder("upload-auth");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut guest = connect(&server);
        for (method, params) in [
            (
                "upload_begin",
                json!({"agentId":"a1","name":"a.txt","size":1}),
            ),
            (
                "upload_chunk",
                json!({"uploadId":"u1","offset":0,"data":"YQ=="}),
            ),
            ("upload_end", json!({"uploadId":"u1"})),
            ("upload_cancel", json!({"uploadId":"u1"})),
        ] {
            send(
                &mut guest,
                json!({"id":"g","method":method,"params":params}),
            );
            assert_eq!(
                reply(&mut guest),
                json!({"id":"g","error":{"code":"unauthorized",
                    "message":"Say hello with a paired device's token first"}})
            );
        }
        assert!(!dir.join(super::super::uploads::FOLDER).exists());
        assert!(requests.try_recv().is_err());
    }

    /// Upload `bytes` in one chunk and finish it; the upload's id.
    fn upload(phone: &mut Client, name: &str, bytes: &[u8]) -> String {
        use base64::Engine as _;
        send(
            phone,
            json!({"id":"b","method":"upload_begin","params":{"agentId":"a1","name":name,"size":bytes.len()}}),
        );
        let begun = reply(phone);
        assert_eq!(begun["result"]["chunkSize"], 524_288, "{begun}");
        let id = begun["result"]["uploadId"].as_str().unwrap().to_owned();
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        send(
            phone,
            json!({"id":"c","method":"upload_chunk","params":{"uploadId":id,"offset":0,"data":data}}),
        );
        assert_eq!(
            reply(phone),
            json!({"id":"c","result":{"received":bytes.len()}})
        );
        send(
            phone,
            json!({"id":"e","method":"upload_end","params":{"uploadId":id}}),
        );
        assert_eq!(reply(phone)["result"]["name"], name);
        id
    }

    fn next_ask(requests: &async_channel::Receiver<InventoryAsk>) -> InventoryAsk {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Ok(ask) = requests.try_recv() {
                return ask;
            }
            assert!(
                Instant::now() < deadline,
                "the prompt never reached the desktop"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_prompt_with_an_unknown_upload_never_reaches_the_desktop() {
        let dir = folder("upload-unknown");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut phone = authenticate(&server);
        send(
            &mut phone,
            json!({"id":"p","method":"prompt","params":{"agentId":"a1","text":"look","attachments":["u1"]}}),
        );
        assert_eq!(
            reply(&mut phone),
            json!({"id":"p","error":{"code":"bad_request","message":"No upload u1 waiting for a prompt"}})
        );
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn uploads_go_with_one_prompt_and_its_files_outlive_the_connection() {
        const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        let dir = folder("upload-prompt");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut phone = authenticate(&server);
        let file = upload(&mut phone, "notes.txt", b"hello");
        let image = upload(&mut phone, "photo.png", PNG);
        upload(&mut phone, "draft.txt", b"draft");
        let prompt = json!({"id":"p","method":"prompt","params":{
            "agentId":"a1","text":"look","attachments":[file, image],
        }});
        let mut sent_file = None;
        // A refused prompt keeps its uploads for another try.
        for outcome in [
            InventoryReply::Error(ErrorCode::NotReady, "failed".into()),
            InventoryReply::Done,
        ] {
            send(&mut phone, prompt.clone());
            let ask = next_ask(&requests);
            let InventoryOp::Prompt {
                agent_id,
                text,
                images,
                files,
            } = &ask.op
            else {
                panic!("expected a prompt, got {:?}", ask.op);
            };
            assert_eq!((agent_id.as_str(), text.as_str()), ("a1", "look"));
            assert_eq!(
                images,
                &[
                    crate::features::session::Attachment::from_bytes("photo.png", PNG.to_vec())
                        .unwrap()
                ]
            );
            assert_eq!(files.len(), 1);
            assert_eq!((files[0].name.as_str(), files[0].bytes), ("notes.txt", 5));
            assert!(
                files[0]
                    .path
                    .starts_with(dir.join(super::super::uploads::FOLDER))
            );
            sent_file = Some(files[0].path.clone());
            let done = matches!(outcome, InventoryReply::Done);
            ask.answer.send(outcome).unwrap();
            assert_eq!(
                reply(&mut phone),
                if done {
                    json!({"id":"p","result":{}})
                } else {
                    json!({"id":"p","error":{"code":"not_ready","message":"failed"}})
                }
            );
        }
        // Sent uploads leave the connection.
        send(&mut phone, prompt);
        assert_eq!(reply(&mut phone)["error"]["code"], "bad_request");
        assert!(requests.try_recv().is_err());
        send(
            &mut phone,
            json!({"id":"x","method":"upload_cancel","params":{"uploadId":file}}),
        );
        assert_eq!(reply(&mut phone)["error"]["code"], "not_found");
        let unsent_path = dir
            .join(super::super::uploads::FOLDER)
            .read_dir()
            .unwrap()
            .flatten()
            .map(|entry| entry.path().join("draft.txt"))
            .find(|path| path.exists())
            .expect("the unsent upload is stored");
        drop(phone);
        let sent_file = sent_file.unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while unsent_path.exists() {
            assert!(
                Instant::now() < deadline,
                "the unsent upload outlived its connection"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(std::fs::read(&sent_file).unwrap(), b"hello");
    }

    #[test]
    fn composer_commands_need_authentication_and_valid_params() {
        let dir = folder("composer-auth");
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut guest = connect(&server);
        for method in ["set_model", "set_thinking_level", "compact"] {
            send(
                &mut guest,
                json!({"id":"g","method":method,"params":{"agentId":"a1","model":"m","level":"high"}}),
            );
            assert_eq!(
                reply(&mut guest),
                json!({"id":"g","error":{"code":"unauthorized",
                    "message":"Say hello with a paired device's token first"}})
            );
        }
        let mut phone = authenticate(&server);
        send(
            &mut phone,
            json!({"id":"b","method":"set_thinking_level","params":{"agentId":"a1","level":""}}),
        );
        assert_eq!(
            reply(&mut phone),
            json!({"id":"b","error":{"code":"bad_request",
                "message":"level must be non-empty and at most 512 bytes"}})
        );
        // Malformed params never reach the desktop's UI thread.
        assert!(requests.try_recv().is_err());
    }

    fn control_cases(method: &str, mut params: Value, errors: &[Option<ErrorCode>]) {
        let dir = folder(method);
        let (tx, requests) = async_channel::bounded(INVENTORY_QUEUE);
        let (server, _, _, _) = start_with_inventory(&dir, tx);
        let mut phone = authenticate(&server);
        params["agentId"] = json!("a1");
        for error in errors {
            let (outcome, expected) = if let Some(code) = error {
                (
                    InventoryReply::Error(*code, "failed".into()),
                    json!({"id":"r","error":{"code":code,"message":"failed"}}),
                )
            } else if method == "set_permission_mode" {
                // Deliberately not an echo of the requested mode.
                (
                    InventoryReply::ModeSet(protocol::ModeSet {
                        mode: gentle_core::gentle_state::PermissionMode::Yolo,
                        persisted: false,
                    }),
                    json!({"id":"r","result":{"mode":"yolo","persisted":false}}),
                )
            } else if method == "set_model" {
                (
                    InventoryReply::ModelSet(protocol::ModelSet {
                        model: gentle_core::remote::composer::Model {
                            id: "gpt-5".into(),
                            name: "GPT-5".into(),
                            provider: "openai".into(),
                        },
                    }),
                    json!({"id":"r","result":{"model":{"id":"gpt-5","name":"GPT-5","provider":"openai"}}}),
                )
            } else if method == "set_thinking_level" {
                (
                    InventoryReply::LevelSet(protocol::LevelSet {
                        level: "high".into(),
                    }),
                    json!({"id":"r","result":{"level":"high"}}),
                )
            } else if method == "set_review_mode" {
                (
                    InventoryReply::ReviewConfirm(protocol::ReviewConfirm {
                        confirm: gentle_core::remote::review::Confirm::new(
                            "Turn it off?",
                            "Sure.",
                            "r1".into(),
                        ),
                    }),
                    json!({"id":"r","result":{"confirm":{"text":"Turn it off?\n\nSure.","token":"r1"}}}),
                )
            } else if method == "confirm_review_mode" {
                (
                    InventoryReply::ReviewSet(protocol::ReviewSet {
                        state: gentle_core::remote::review::State::Disabled,
                    }),
                    json!({"id":"r","result":{"state":"disabled"}}),
                )
            } else {
                (InventoryReply::Done, json!({"id":"r","result":{}}))
            };
            let frame = json!({"id":"r","method":method,"params":params});
            let parsed = Request::parse(&frame.to_string()).unwrap();
            send(&mut phone, frame);
            let deadline = Instant::now() + Duration::from_secs(1);
            while Instant::now() < deadline {
                if let Ok(ask) = requests.try_recv() {
                    assert_eq!(ask.op, InventoryOp::Control(parsed.method));
                    ask.answer.send(outcome).unwrap();
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(reply(&mut phone), expected);
        }
    }

    #[test]
    fn a_dialog_burst_preserves_all_transitions_in_order() {
        let dir = folder("dialog-burst");
        let (_server, shared, _, _) = start_sharing(&dir);
        let listener = shared.listen_dialogs(vec![]);
        for index in 0..70 {
            shared.publish_dialog(protocol::Event::DialogClosed {
                agent_id: "a1".into(),
                request_id: format!("req-{index}"),
            });
        }
        assert!(!listener.receiver.is_closed());
        for index in 0..70 {
            let frame = listener.receiver.try_recv().unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&frame).unwrap(),
                json!({"event":"dialog_closed","data":{"agentId":"a1","requestId":format!("req-{index}")}})
            );
        }
        assert!(listener.receiver.is_empty());
    }

    #[test]
    fn a_large_editor_dialog_stays_within_the_frame_limit() {
        let dir = folder("large-editor");
        let (_server, shared, _, _) = start_sharing(&dir);
        let listener = shared.listen_dialogs(vec![]);
        for prefill in ["x".repeat(MAX_FRAME), "normal draft".into()] {
            let expected = if prefill.len() == MAX_FRAME {
                json!({"id":"req","title":"Edit","kind":"editor",
                    "prefill":"x".repeat(16 * 1024),"truncated":true})
            } else {
                json!({"id":"req","title":"Edit","kind":"editor","prefill":prefill})
            };
            shared.publish_dialog(protocol::Event::DialogOpened {
                agent_id: "a1".into(),
                dialog: protocol::Dialog::fit(
                    "a1",
                    "req".into(),
                    "Edit".into(),
                    protocol::DialogKind::Editor {
                        prefill: Some(prefill),
                    },
                    None,
                )
                .unwrap(),
            });
            let frame = listener.receiver.try_recv().unwrap();
            assert!(frame.len() <= MAX_FRAME, "frame was {} bytes", frame.len());
            assert_eq!(
                serde_json::from_str::<Value>(&frame).unwrap(),
                json!({"event":"dialog_opened","data":{"agentId":"a1","dialog":expected}})
            );
        }
    }

    #[test]
    fn remote_dialog_events() {
        let dir = folder("dialogs");
        let (server, shared, _, _) = start_sharing(&dir);
        let mut first = authenticate(&server);
        let mut second = authenticate(&server);
        let mut unpaired = connect(&server);
        shared.publish_dialog(protocol::Event::DialogOpened {
            agent_id: "a1".into(),
            dialog: protocol::Dialog::fit(
                "a1",
                "req".into(),
                "Confirm".into(),
                protocol::DialogKind::Confirm {
                    message: "Proceed?".into(),
                },
                Some(25),
            )
            .unwrap(),
        });
        shared.publish_dialog(protocol::Event::DialogClosed {
            agent_id: "a1".into(),
            request_id: "req".into(),
        });
        for phone in [&mut first, &mut second] {
            assert_eq!(
                reply(phone),
                json!({"event":"dialog_opened","data":{"agentId":"a1","dialog":{"id":"req","kind":"confirm","title":"Confirm","message":"Proceed?","timeoutMs":25}}})
            );
            assert_eq!(
                reply(phone),
                json!({"event":"dialog_closed","data":{"agentId":"a1","requestId":"req"}})
            );
        }
        send(&mut unpaired, hello("secret"));
        assert_eq!(reply(&mut unpaired)["result"]["device"]["id"], "d1");
        send(
            &mut unpaired,
            json!({"id":"after","method":"unsubscribe","params":{"agentId":"a1"}}),
        );
        assert_eq!(reply(&mut unpaired), json!({"id":"after","result":{}}));
    }

    #[test]
    fn authentication_replays_only_pending_dialogs_before_live_transitions() {
        for opening in [hello("secret"), pair("qr-code")] {
            let dir = folder("pending-dialogs");
            let (tx, _rx) = async_channel::bounded(INVENTORY_QUEUE);
            let mut workspaces = oversized_inventory(false).workspaces;
            let agent = &mut workspaces[0].tabs[0].agents[0];
            agent.dialogs.reverse();
            let confirm = |id: &str| {
                protocol::Dialog::fit(
                    &agent.id,
                    id.into(),
                    "Confirm".into(),
                    protocol::DialogKind::Confirm {
                        message: "Proceed?".into(),
                    },
                    None,
                )
                .unwrap()
            };
            let (gone, third) = (confirm("gone"), confirm("third"));
            let opened = |dialog| protocol::Event::DialogOpened {
                agent_id: "a1".into(),
                dialog,
            };
            let first_two = agent.dialogs.clone();
            agent.dialogs.insert(0, gone.clone());
            let pending = Arc::new(Mutex::new(workspaces));
            let (server, shared, asked, _) = start_with_pending_dialogs(&dir, tx, pending.clone());
            shared.publish_dialog(opened(gone));
            let mut client = connect(&server);
            {
                let mut pending = lock(&pending);
                pending[0].tabs[0].agents[0].dialogs.remove(0);
                shared.publish_dialog(protocol::Event::DialogClosed {
                    agent_id: "a1".into(),
                    request_id: "gone".into(),
                });
            }

            let approving = (opening["method"] == "pair").then(|| {
                *lock(&shared.pairing) = Some(Pairing::open("qr-code".into(), now_ms()));
                answer_next(asked, true)
            });
            send(&mut client, opening.clone());
            let auth = reply(&mut client);
            assert_eq!(auth["id"], opening["id"]);
            assert!(auth["result"]["device"]["id"].is_string());
            if let Some(approving) = approving {
                approving.join().unwrap();
                assert!(auth["result"]["token"].is_string());
            }

            {
                let mut pending = lock(&pending);
                pending[0].tabs[0].agents[0].dialogs.push(third.clone());
                shared.publish_dialog(opened(third.clone()));
            }
            for dialog in first_two.into_iter().chain([third]) {
                let frame = reply(&mut client);
                assert_eq!(frame["event"], "dialog_opened");
                assert_eq!(frame["data"]["dialog"]["id"], dialog.id);
                assert_eq!(frame, json!(opened(dialog)));
            }
            send(&mut client, follow_request("after", "unsubscribe", "a1"));
            assert_eq!(reply(&mut client), json!({"id":"after","result":{}}));
        }
    }

    #[test]
    fn pair_seed_timeout_leaves_no_device() {
        let dir = folder("pair-seed-timeout");
        let store = dir.join("remote-devices.json");
        let before = std::fs::read(&store).unwrap();
        let (tx, _rx) = async_channel::bounded(INVENTORY_QUEUE);
        let pending = Arc::new(Mutex::new(Vec::new()));
        let pause_seed = lock(&pending); // Hold the mock UI at the replay snapshot.
        let (server, shared, asked, saved) = start_with_pending_dialogs(&dir, tx, pending.clone());
        *lock(&shared.pairing) = Some(Pairing::open("qr-code".into(), now_ms()));
        let approving = answer_next(asked, true);
        let mut client = connect(&server);
        send(&mut client, pair("qr-code"));
        match client.read() {
            Ok(Message::Close(_)) => {}
            Err(error) if !idle(&error) => {}
            other => panic!("expected disconnect before any auth reply, got {other:?}"),
        }
        drop(pause_seed);
        approving.join().unwrap();
        assert_eq!(std::fs::read(&store).unwrap(), before);
        assert!(saved.is_empty());
    }

    #[test]
    fn a_save_failure_refuses_pairing_without_notifying() {
        let dir = folder("pair-save-failure");
        let store = dir.join("remote-devices.json");
        let damaged = b"{";
        std::fs::write(&store, damaged).unwrap();
        let (server, shared, asked, saved) = start_sharing(&dir);
        *lock(&shared.pairing) = Some(Pairing::open("qr-code".into(), now_ms()));
        let approving = answer_next(asked, true);
        let mut client = connect(&server);
        send(&mut client, pair("qr-code"));
        assert_eq!(
            reply(&mut client),
            json!({"id":"p","error":{"code":"pairing_refused","message":"This computer can't save devices"}})
        );
        assert_eq!(closed_with(&mut client), CloseCode::from(close::PAIRING));
        approving.join().unwrap();
        assert_eq!(std::fs::read(&store).unwrap(), damaged);
        assert!(saved.is_empty());
        assert!(lock(&shared.dialog_listeners).is_empty());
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
    }

    #[test]
    fn a_token_paired_over_the_relay_is_refused_directly() {
        for hash in [relay_token_hash("relay-token"), token_hash("relay-token")] {
            let dir = folder("relay-direct");
            let store = json!({"devices": [{
                "id": "r1", "name": "Pixel 9", "platform": "android",
                "tokenSha256": hash, "pairedAtMs": 2,
                "relay": {"noise": "ab".repeat(32), "admission": "cd".repeat(32)}
            }]});
            std::fs::write(dir.join("remote-devices.json"), store.to_string()).unwrap();
            let server = start(&dir);
            let mut client = connect(&server);
            send(&mut client, hello("relay-token"));
            assert_eq!(reply(&mut client)["error"]["code"], "unauthorized");
            assert_eq!(closed_with(&mut client), CloseCode::from(4001));
        }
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
        assert_eq!(heard.try_recv(), Ok(Change::Paired));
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
        // The connection is authenticated: subscribe reaches the desktop
        // request path, but this fixture has no UI to answer it.
        send(&mut client, follow_request("2", "subscribe", "a1"));
        assert_eq!(
            reply(&mut client),
            json!({"id": "2", "error": {"code": "not_ready", "message": "The desktop did not answer in time"}})
        );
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
    }

    #[test]
    fn a_revoked_device_is_disconnected() {
        let dir = folder("revoked");
        let (server, shared, _asked, _heard) = start_sharing(&dir);
        let mut client = connect(&server);
        send(&mut client, hello("secret"));
        reply(&mut client);
        shared.revoke("d1".into());
        assert_eq!(closed_with(&mut client), CloseCode::from(4001));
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
                inventory: async_channel::bounded(INVENTORY_QUEUE).0,
                dialog_listeners: Default::default(),
                latest_inventory: Mutex::new(None),
                latest_pal: Mutex::new(None),
                pal_sprite: Mutex::new(None),
                transcripts: Default::default(),
                pairing: Mutex::new(None),
                asks: async_channel::unbounded().0,
                changed: async_channel::unbounded().0,
                connections: Default::default(),
                relay: Default::default(),
                preview_registries: Default::default(),
                revoked: Mutex::new(if revoke {
                    HashSet::from(["d1".into()])
                } else {
                    HashSet::new()
                }),
            }),
        };
        let stop = Arc::new(AtomicBool::new(!revoke));
        let result = std::thread::scope(|scope| {
            let previews = Arc::new(Previews::new(address.ip(), stop.clone()));
            scope.spawn(|| accept(listener, &identity, &stop, connections, previews));
            let result = client.read(&mut [0]);
            stop.store(true, Ordering::Relaxed);
            result
        });
        assert_eq!(result.unwrap(), 0);
        drop(worker);
    }

    struct StalledWrite<F> {
        writes: usize,
        on_retry: F,
    }

    impl<F> io::Read for StalledWrite<F> {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("delivery unexpectedly read from the phone");
        }
    }

    impl<F: FnMut()> io::Write for StalledWrite<F> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            if self.writes == 1 {
                assert_eq!(bytes, b"\x81\x05reply");
                return Ok(1);
            }
            // The first timeout interrupts send; subsequent writes are flush retries.
            assert_eq!(bytes, b"\x05reply");
            if self.writes > 2 {
                (self.on_retry)();
            }
            Err(ErrorKind::TimedOut.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            panic!("the stalled write finished");
        }
    }

    fn assert_stalled_write_drops(mut on_retry: impl FnMut(&AtomicBool, &Shared)) -> Duration {
        let stop = AtomicBool::new(false);
        let shared = sharing_state(
            async_channel::bounded(INVENTORY_QUEUE).0,
            async_channel::unbounded().0,
            async_channel::unbounded().0,
        );
        let mut socket = WebSocket::from_raw_socket(
            StalledWrite {
                writes: 0,
                on_retry: || on_retry(&stop, &shared),
            },
            tungstenite::protocol::Role::Server,
            None,
        );
        let started = Instant::now();
        assert!(
            !deliver(
                &mut socket,
                Message::text("reply"),
                &stop,
                Some("d1"),
                &shared,
            ),
            "delivery did not drop the stalled phone"
        );
        assert!(
            socket.get_ref().writes >= 3,
            "the partial write was not retried"
        );
        started.elapsed()
    }

    #[test]
    fn turning_off_drops_a_phone_that_stopped_reading() {
        let elapsed = assert_stalled_write_drops(|stop, _| {
            assert!(!stop.swap(true, Ordering::Relaxed), "retried after stop");
        });
        assert!(elapsed < GRACE);
    }

    #[test]
    fn revoking_drops_a_stalled_phone_within_grace() {
        let elapsed = assert_stalled_write_drops(|_, shared| {
            assert!(shared.revoke("d1".into()), "retried after revoke");
        });
        assert!(elapsed < GRACE);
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
    }

    #[test]
    fn a_write_stalled_10_seconds_drops_the_phone() {
        let started = Instant::now();
        let timeout = Duration::from_secs(10);
        let elapsed = assert_stalled_write_drops(|_, _| {
            assert!(
                started.elapsed() < timeout + GRACE,
                "delivery did not time out"
            );
            std::thread::sleep(TICK);
        });
        assert!(elapsed >= timeout, "delivery timed out too early");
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
    }
}
