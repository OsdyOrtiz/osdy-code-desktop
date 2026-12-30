//! Remote access (docs/adr/0005-remote-access-over-tailscale.md): the bridge
//! Osdy Code Go connects to. Off until turned on in Configuration › Remote
//! access; while on, it listens only on this computer's Tailscale address,
//! or on its local network one when that route is chosen
//! (docs/adr/0008-local-network-access.md), which it looks for again every
//! 30 seconds. On the internet route nothing listens: it connects out to a
//! relay ([`relay`]).

mod devices;
mod folders;
mod git;
mod images;
mod inventory;
mod lan;
mod preview;
mod push;
mod qr;
mod relay;
mod server;
mod tailscale;
mod uploads;

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gentle_core::remote::devices::Device;
use gentle_core::remote::pairing::{CODE_LIFETIME_MS, Pairing, qr_url};
use gentle_core::remote::protocol::{Desktop, DeviceInfo};
use gentle_core::remote::push::Kind;
use gentle_core::remote::relay::Access;
use gentle_core::remote::route::Route;
use gentle_core::remote::tailscale::Node;
use gpui_kit::{App, AsyncApp, BorrowAppContext as _, Global, RenderImage, Task};
use serde_json::Value;

use crate::features::browser::manual::new_grant;
use crate::platform::keep_awake::Inhibitor;
use crate::shared::{data_dir, themes};
pub(crate) use inventory::{windows as workspace_windows, workspace as root_workspace};
pub use relay::RelayStatus;
pub(crate) use server::InventoryReply;
use server::{Ask, Change, INVENTORY_QUEUE, Identity, Server, Shared, lock, now_ms};
pub use tailscale::Missing;

pub(crate) fn agent_id(id: gpui_kit::EntityId) -> String {
    // A live entity's generational id stays with the pane across restarts.
    format!("a{}", id.as_u64())
}

pub(crate) fn publish_dialog(event: gentle_core::remote::protocol::Event, cx: &App) {
    if let Some(bridge) = cx.try_global::<Bridge>() {
        bridge.shared.publish_dialog(event);
    }
}

pub(crate) fn publish_push(agent: gpui_kit::EntityId, kind: Kind, cx: &mut App) {
    let Some(bridge) = cx.try_global::<Bridge>() else {
        return;
    };
    let Some(active) = bridge.enabled.as_ref().map(Arc::downgrade) else {
        return;
    };
    // The emitting SessionView may be borrowed until this update finishes.
    cx.defer(move |cx| {
        if active.strong_count() == 0 {
            return;
        }
        let Some(bridge) = cx.try_global::<Bridge>() else {
            return;
        };
        let Some(path) = bridge.devices.clone() else {
            return;
        };
        let Some(target) = inventory::notification_target(agent, cx) else {
            return;
        };
        let shared = bridge.shared.clone();
        let send = bridge.push_sender.clone();
        cx.background_executor()
            .spawn(async move {
                push::deliver(&path, &target, kind, &shared, &active, &send);
            })
            .detach();
    });
}

const ENABLED_KEY: &str = "remoteAccess";
const PORT_KEY: &str = "remoteAccessPort";
const ROUTE_KEY: &str = "remoteAccessRoute";
/// The internet route's relay link, as its operator shared it.
const RELAY_KEY: &str = "remoteAccessRelay";
const LOOK_AGAIN: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    /// Looking for this computer's address on the chosen route.
    Starting,
    /// No address to listen on; looked for again every 30 seconds.
    Waiting(Missing),
    Listening(SocketAddrV4),
    /// The address is there but couldn't be listened on (its port taken, …).
    Failed {
        address: SocketAddrV4,
        error: String,
    },
    /// On the internet route, which has no listener.
    Relay(RelayStatus),
}

pub struct Bridge {
    // Only the bridge owns this activation. Pending push work holds a weak
    // reference, so turning off (even briefly) cancels its remaining posts.
    enabled: Option<Arc<()>>,
    route: Route,
    status: Status,
    server: Option<Server>,
    /// The internet route while it runs.
    relay: Option<relay::Relay>,
    relay_keys: RelayKeys,
    keychain: relay::CredentialStore,
    desktop_name: String,
    shared: Arc<Shared>,
    qr: Option<OpenQr>,
    pending: Option<Ask>,
    _watch: Task<()>,
    _asks: Task<()>,
    _changes: Task<()>,
    devices: Option<PathBuf>,
    settings: Option<PathBuf>,
    tailscale: fn() -> Result<Node, Missing>,
    local_address: fn() -> Option<Ipv4Addr>,
    push_sender: push::Sender,
    awake: Option<Awake>,
    #[cfg(test)]
    awake_events: Option<std::rc::Rc<std::cell::Cell<(usize, usize)>>>,
    _inventory_requests: Task<()>,
    _inventory_poll: Task<()>,
}

/// This computer's identity on the relay: loaded once, by one load at a
/// time, so two never create different keys.
enum RelayKeys {
    Idle,
    /// Loading to completion, even if the route is turned off meanwhile.
    Loading,
    Ready(Box<relay::Keys>),
}

// Remember the acquisition attempt for this group of connections, even when
// the platform cannot inhibit sleep. Only the GPUI thread owns this guard.
enum Awake {
    System {
        _guard: Option<Inhibitor>,
    },
    #[cfg(test)]
    Test {
        _guard: TestInhibitor,
    },
}

#[cfg(test)]
struct TestInhibitor(std::rc::Rc<std::cell::Cell<(usize, usize)>>);

#[cfg(test)]
impl Drop for TestInhibitor {
    fn drop(&mut self) {
        let (acquired, released) = self.0.get();
        self.0.set((acquired, released + 1));
    }
}

struct OpenQr {
    url: String,
    image: Arc<RenderImage>,
    _expiry: Task<()>,
}

impl Global for Bridge {}

pub fn init(cx: &mut App) {
    let bridge = Bridge::new(cx);
    install(bridge, cx);
}

/// Start `bridge` as its settings left it.
fn install(mut bridge: Bridge, cx: &mut App) {
    bridge.route = Route::from_setting(bridge.read(ROUTE_KEY).as_ref());
    let enabled = bridge.read(ENABLED_KEY).and_then(|value| value.as_bool()) == Some(true);
    cx.set_global(bridge);
    if enabled {
        apply(true, cx);
    }
}

impl Bridge {
    fn new(cx: &mut App) -> Self {
        Self::with_push_sender(cx, devices_path(), Arc::new(push::post))
    }

    fn with_push_sender(cx: &mut App, devices: Option<PathBuf>, push_sender: push::Sender) -> Self {
        let (asks, requests) = async_channel::unbounded();
        let (changed, changes) = async_channel::unbounded();
        let (inventory, inventory_requests) = async_channel::bounded(INVENTORY_QUEUE);
        let shared = Arc::new(Shared {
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
        });
        let inventory_shared = shared.clone();
        Self {
            enabled: None,
            route: Route::default(),
            status: Status::Off,
            server: None,
            relay: None,
            relay_keys: RelayKeys::Idle,
            keychain: relay::CredentialStore::platform(),
            desktop_name: String::new(),
            shared,
            qr: None,
            pending: None,
            _watch: Task::ready(()),
            _asks: cx.spawn(async move |cx| {
                while let Ok(ask) = requests.recv().await {
                    cx.update_global::<Bridge, _>(|bridge, _| {
                        let open = lock(&bridge.shared.pairing)
                            .as_ref()
                            .is_some_and(|pairing| pairing.code() == ask.code)
                            || bridge.shared.relay.is_open(&ask.code);
                        if bridge.pending.is_none() && open {
                            bridge.pending = Some(ask);
                        }
                    });
                }
            }),
            _changes: cx.spawn(async move |cx| {
                while let Ok(change) = changes.recv().await {
                    cx.update_global::<Bridge, _>(|bridge, _| {
                        if change == Change::Connections {
                            bridge.sync_awake();
                        }
                    });
                }
            }),
            devices,
            settings: themes::store_path(),
            tailscale: tailscale::node,
            local_address: lan::local_address,
            push_sender,
            awake: None,
            #[cfg(test)]
            awake_events: None,
            _inventory_requests: cx.spawn(async move |cx| {
                inventory::answer(cx, inventory_shared, inventory_requests).await
            }),
            _inventory_poll: Task::ready(()),
        }
    }

    fn read(&self, key: &str) -> Option<Value> {
        themes::read_key(self.settings.as_deref()?, key)
    }

    fn write(&self, key: &str, value: Value) {
        if let Some(path) = &self.settings
            && let Err(err) = themes::write_key(path, key, value)
        {
            eprintln!("gentle-shell-gpui: could not save {key}: {err}");
        }
    }

    fn close_pairing(&mut self) {
        *lock(&self.shared.pairing) = None;
        self.shared.relay.close();
        self.qr = None;
        self.pending = None;
    }

    fn stop_listening(&mut self) {
        self.close_pairing();
        self.server = None;
        self.relay = None;
        self.awake = None;
    }

    fn status(&self) -> Status {
        match &self.relay {
            Some(relay) => Status::Relay(relay.status()),
            None => self.status.clone(),
        }
    }

    /// Run the internet route on the saved relay link, once the identity is
    /// loaded: a load already running starts it when done.
    fn start_relay(&mut self, cx: &mut App) {
        let link = self.read(RELAY_KEY);
        let Some(access) = link.and_then(|link| Access::parse(link.as_str()?)) else {
            self.status = Status::Relay(RelayStatus::NoLink);
            return;
        };
        self.status = Status::Relay(RelayStatus::Connecting);
        match &self.relay_keys {
            RelayKeys::Ready(keys) => {
                let identity = Identity {
                    devices: self.devices.clone(),
                    desktop: Desktop {
                        name: "Osdy Code".to_owned(),
                        version: env!("CARGO_PKG_VERSION").to_owned(),
                    },
                    shared: self.shared.clone(),
                };
                match relay::Relay::start(access, (**keys).clone(), identity) {
                    Ok(relay) => self.relay = Some(relay),
                    Err(error) => {
                        self.status = Status::Relay(RelayStatus::Unavailable(error.to_string()));
                    }
                }
            }
            RelayKeys::Loading => {}
            RelayKeys::Idle => {
                self.relay_keys = RelayKeys::Loading;
                let load = relay::load_keys(&self.keychain, cx);
                cx.spawn(async move |cx| {
                    let keys = load.await;
                    cx.update_global::<Bridge, _>(|bridge, cx| bridge.relay_loaded(keys, cx));
                })
                .detach();
            }
        }
    }

    fn relay_loaded(&mut self, keys: Result<relay::Keys, String>, cx: &mut App) {
        let wanted = self.status == Status::Relay(RelayStatus::Connecting);
        match keys {
            Ok(keys) => {
                self.relay_keys = RelayKeys::Ready(Box::new(keys));
                if wanted {
                    self.start_relay(cx);
                }
            }
            Err(error) => {
                // Nothing was replaced; turning the route on reads again.
                self.relay_keys = RelayKeys::Idle;
                if wanted {
                    self.status = Status::Relay(RelayStatus::Unavailable(error));
                }
            }
        }
    }

    fn sync_awake(&mut self) {
        let connected = self
            .server
            .as_ref()
            .is_some_and(Server::has_authenticated_connections)
            || self
                .relay
                .as_ref()
                .is_some_and(relay::Relay::has_authenticated_connections);
        if !connected {
            self.awake = None;
        } else if self.awake.is_none() {
            #[cfg(test)]
            if let Some(events) = &self.awake_events {
                let (acquired, released) = events.get();
                events.set((acquired + 1, released));
                self.awake = Some(Awake::Test {
                    _guard: TestInhibitor(events.clone()),
                });
                return;
            }
            self.awake = Some(Awake::System {
                _guard: Inhibitor::acquire(),
            });
        }
    }
}

pub fn open_pairing(cx: &mut App) {
    cx.update_global::<Bridge, _>(|bridge, cx| {
        if bridge.qr.is_some() {
            return;
        }
        let (url, image) = match bridge.status() {
            Status::Listening(address) => {
                let Some(code) = new_grant() else { return };
                let url = qr_url(*address.ip(), address.port(), &bridge.desktop_name, &code);
                let Some(image) = qr::render_image(&url) else {
                    return;
                };
                *lock(&bridge.shared.pairing) = Some(Pairing::open(code, now_ms()));
                (url, image)
            }
            Status::Relay(RelayStatus::Waiting) => {
                let Some(relay) = &bridge.relay else { return };
                let Some((url, invitation)) = new_grant().and_then(|code| relay.invite(code))
                else {
                    return;
                };
                let Some(image) = qr::render_image(&url) else {
                    return;
                };
                // The paired phone may have come in meanwhile.
                if !relay.publish(&bridge.shared, invitation) {
                    return;
                }
                (url, image)
            }
            _ => return,
        };
        let expiry = cx
            .background_executor()
            .timer(Duration::from_millis(CODE_LIFETIME_MS));
        bridge.qr = Some(OpenQr {
            url,
            image,
            _expiry: cx.spawn(async move |cx| {
                expiry.await;
                cx.update(close_pairing);
            }),
        });
    });
}

#[cfg(test)]
pub(crate) fn open_test_qr(cx: &mut App) {
    let mut bridge = Bridge::new(cx);
    bridge.status = Status::Listening("100.64.0.1:47615".parse().unwrap());
    cx.set_global(bridge);
    open_pairing(cx);
}

#[cfg(test)]
pub(crate) fn queue_test_pair_ask(cx: &App) -> std::sync::mpsc::Receiver<bool> {
    let bridge = cx.global::<Bridge>();
    let code = lock(&bridge.shared.pairing)
        .as_ref()
        .expect("open test QR")
        .code()
        .to_owned();
    let (answer, response) = std::sync::mpsc::channel();
    bridge
        .shared
        .asks
        .try_send(Ask {
            code,
            device: DeviceInfo {
                name: "Galaxy".to_owned(),
                platform: gentle_core::remote::protocol::Platform::Android,
            },
            answer,
        })
        .expect("queue test pairing ask");
    response
}

pub fn close_pairing(cx: &mut App) {
    if cx.try_global::<Bridge>().is_some() {
        cx.update_global::<Bridge, _>(|bridge, _| bridge.close_pairing());
    }
}

pub fn pairing_url(cx: &App) -> Option<&str> {
    Some(&cx.try_global::<Bridge>()?.qr.as_ref()?.url)
}

/// A QR image of any URL, drawn like the pairing code.
pub fn qr_image(url: &str) -> Option<Arc<RenderImage>> {
    qr::render_image(url)
}

pub fn pairing_image(cx: &App) -> Option<Arc<RenderImage>> {
    Some(cx.try_global::<Bridge>()?.qr.as_ref()?.image.clone())
}

pub fn pending_ask(cx: &App) -> Option<DeviceInfo> {
    Some(cx.try_global::<Bridge>()?.pending.as_ref()?.device.clone())
}

pub fn answer_ask(allow: bool, cx: &mut App) {
    cx.update_global::<Bridge, _>(|bridge, _| {
        if let Some(ask) = bridge.pending.take() {
            let _ = ask.answer.send(allow);
            bridge.close_pairing();
        }
    });
}

pub fn paired_devices(_cx: &App) -> Vec<Device> {
    devices_path()
        .and_then(|path| devices::read(&path).ok())
        .map_or_else(Vec::new, |store| store.devices)
}

pub fn revoke(id: &str, cx: &mut App) {
    let Some(path) = devices_path() else { return };
    match devices::remove(&path, id) {
        Ok(_) => cx.update_global::<Bridge, _>(|bridge, _| {
            bridge.shared.revoke(id.to_owned());
            bridge.shared.relay.changed();
        }),
        Err(error) => eprintln!("gentle-shell-gpui: could not revoke the paired device: {error}"),
    }
}

pub fn enabled(cx: &App) -> bool {
    cx.try_global::<Bridge>()
        .is_some_and(|bridge| bridge.enabled.is_some())
}

pub fn status(cx: &App) -> Status {
    cx.try_global::<Bridge>()
        .map_or(Status::Off, Bridge::status)
}

/// Configuration's switch: save it and start or stop the bridge.
pub fn set_enabled(enabled: bool, cx: &mut App) {
    cx.global::<Bridge>()
        .write(ENABLED_KEY, Value::Bool(enabled));
    apply(enabled, cx);
}

pub fn route(cx: &App) -> Route {
    cx.try_global::<Bridge>()
        .map_or_else(Route::default, |bridge| bridge.route)
}

/// Configuration's route: save it and, while on, start the bridge again on it.
pub fn set_route(route: Route, cx: &mut App) {
    if self::route(cx) == route {
        return;
    }
    cx.update_global::<Bridge, _>(|bridge, _| {
        bridge.write(ROUTE_KEY, Value::from(route.setting()));
        bridge.route = route;
    });
    if enabled(cx) {
        apply(true, cx);
    }
}

/// The host of the saved relay link. The rest of the link is the relay's
/// key, which is never shown again.
pub fn relay_host(cx: &App) -> Option<String> {
    let link = cx.try_global::<Bridge>()?.read(RELAY_KEY)?;
    Some(Access::parse(link.as_str()?)?.host().to_owned())
}

/// Configuration's relay link: save it and, on the internet route while on,
/// start again on it. `false`, changing nothing, when it isn't one.
pub fn set_relay_link(link: &str, cx: &mut App) -> bool {
    if Access::parse(link).is_none() {
        return false;
    }
    cx.global::<Bridge>()
        .write(RELAY_KEY, Value::from(link.trim()));
    if enabled(cx) && route(cx) == Route::Relay {
        apply(true, cx);
    }
    true
}

fn apply(enabled: bool, cx: &mut App) {
    // Replacing the task cancels a look in flight; dropping the server or
    // the relay closes its connections.
    let watch = if enabled {
        cx.spawn(async move |cx| watch(cx).await)
    } else {
        Task::ready(())
    };
    cx.update_global::<Bridge, _>(|bridge, cx| {
        bridge.enabled = enabled.then(|| Arc::new(()));
        bridge.stop_listening();
        bridge._inventory_poll = if enabled {
            let shared = bridge.shared.clone();
            cx.spawn(async move |cx| inventory::watch(cx, shared).await)
        } else {
            Task::ready(())
        };
        bridge.status = if enabled {
            Status::Starting
        } else {
            Status::Off
        };
        bridge._watch = watch;
    });
}

async fn watch(cx: &mut AsyncApp) {
    loop {
        let (route, tailscale, local_address) = cx.update(|cx| {
            let bridge = cx.global::<Bridge>();
            (bridge.route, bridge.tailscale, bridge.local_address)
        });
        let background = cx.background_executor();
        let found = match route {
            Route::Tailscale => background.spawn(async move { tailscale() }).await,
            Route::Lan => {
                let look = async move { lan::node(local_address()) };
                background.spawn(look).await
            }
            // Its own thread looks again; there is no address to follow.
            Route::Relay => {
                return cx.update_global::<Bridge, _>(|bridge, cx| bridge.start_relay(cx));
            }
        };
        match found {
            Ok(node) => listen(node, cx).await,
            Err(missing) => cx.update_global::<Bridge, _>(|bridge, _| {
                bridge.stop_listening();
                bridge.status = Status::Waiting(missing);
            }),
        }
        cx.background_executor().timer(LOOK_AGAIN).await;
    }
}

/// Listen on `node`'s address, unless the bridge already does.
async fn listen(node: Node, cx: &mut AsyncApp) {
    let (listening, shared, devices) = cx.update(|cx| {
        let bridge = cx.global::<Bridge>();
        let listening = bridge
            .server
            .as_ref()
            .is_some_and(|server| server.address().ip() == node.address);
        (listening, bridge.shared.clone(), bridge.devices.clone())
    });
    if listening {
        return;
    }
    cx.update_global::<Bridge, _>(|bridge, _| {
        bridge.stop_listening();
        bridge.status = Status::Starting;
    });
    let saved = cx
        .update(|cx| cx.global::<Bridge>().read(PORT_KEY))
        .and_then(|value| value.as_u64())
        .and_then(|port| u16::try_from(port).ok());
    let address = SocketAddrV4::new(node.address, saved.unwrap_or(0));
    let desktop_name = if node.name.is_empty() {
        "Osdy Code".to_owned()
    } else {
        node.name
    };
    let identity = Identity {
        devices,
        desktop: Desktop {
            name: desktop_name.clone(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
        shared,
    };
    let started = cx
        .background_executor()
        .spawn(async move { Server::start(SocketAddr::V4(address), identity) })
        .await;
    cx.update_global::<Bridge, _>(|bridge, _| match started {
        Ok(server) => {
            let SocketAddr::V4(bound) = server.address() else {
                return;
            };
            if saved.is_none() {
                bridge.write(PORT_KEY, Value::from(bound.port()));
            }
            bridge.status = Status::Listening(bound);
            bridge.desktop_name = desktop_name;
            bridge.server = Some(server);
            bridge.sync_awake();
        }
        Err(error) => {
            bridge.status = Status::Failed {
                address,
                error: error.to_string(),
            };
        }
    });
}

/// `remote-devices.json`: the phones paired with this computer. `None`
/// without a data folder, where no phone is paired.
fn devices_path() -> Option<std::path::PathBuf> {
    data_dir::app().map(|dir| dir.join("remote-devices.json"))
}

/// A bridge with its own settings file, started as they say. It reaches no
/// network until a test gives it addresses.
#[cfg(test)]
pub(crate) fn install_test_bridge(settings: Value, cx: &mut App) -> FixtureFolder {
    let dir = FixtureFolder::new("settings");
    let path = dir.join("settings.json");
    std::fs::write(&path, settings.to_string()).unwrap();
    let mut bridge = Bridge::with_push_sender(cx, None, Arc::new(|_| unreachable!()));
    bridge.settings = Some(path);
    bridge.tailscale = || panic!("asked Tailscale");
    bridge.local_address = || panic!("asked for the local address");
    bridge.keychain = relay::CredentialStore {
        read: std::rc::Rc::new(|_, _| panic!("read the credential store")),
        write: std::rc::Rc::new(|_, _, _| panic!("wrote the credential store")),
    };
    install(bridge, cx);
    dir
}

#[cfg(test)]
pub(crate) struct FixtureFolder(std::path::PathBuf);

#[cfg(test)]
impl FixtureFolder {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir()
            .join(format!("osdy-remote-{name}-{}-{nanos}", std::process::id(),));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

#[cfg(test)]
impl std::ops::Deref for FixtureFolder {
    type Target = std::path::Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(test)]
impl Drop for FixtureFolder {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0)
            && !std::thread::panicking()
        {
            panic!("could not remove fixture {}: {error}", self.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::remote::protocol::Platform;
    use gpui::TestAppContext;
    use serde_json::json;
    use std::sync::mpsc;

    #[cfg(unix)]
    #[gpui::test]
    fn session_dialog_transitions_and_answers_by_id(cx: &mut TestAppContext) {
        use crate::features::session::SessionView;
        use gentle_core::remote::protocol::{ErrorCode, Reply};
        use pi_rpc::{Incoming, UiMethod, UiRequest};

        let events = cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            let bridge = Bridge::new(cx);
            let events = bridge.shared.listen_dialogs(vec![]);
            cx.set_global(bridge);
            events
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
            view.suppress_backend_start();
            view
        });
        let backend = crate::features::session::TestBackend::start(&view, cx);
        let events = &events.receiver;
        let agent = agent_id(view.entity_id());
        let open = |id: &str, timeout| {
            Incoming::Ui(UiRequest {
                id: id.into(),
                timeout,
                method: UiMethod::Confirm {
                    title: id.into(),
                    message: "Proceed?".into(),
                },
            })
        };
        let event = || -> Value {
            serde_json::from_str(&events.try_recv().expect("dialog event")).unwrap()
        };
        let opened = |id: &str, timeout: Option<u64>| {
            let mut dialog = json!({"id":id,"kind":"confirm","title":id,"message":"Proceed?"});
            if let Some(timeout) = timeout {
                dialog["timeoutMs"] = json!(timeout);
            }
            json!({"event":"dialog_opened","data":{"agentId":agent,"dialog":dialog}})
        };
        let closed =
            |id: &str| json!({"event":"dialog_closed","data":{"agentId":agent,"requestId":id}});

        view.update_in(cx, |view, window, cx| {
            view.receive_for_test(
                vec![
                    open("front", Some(100)),
                    open("second", None),
                    Incoming::Ui(UiRequest {
                        id: "desktop-only".into(),
                        timeout: None,
                        method: UiMethod::Select {
                            title: "Ambiguous after cutting".into(),
                            options: ["a", "b"]
                                .map(|suffix| format!("{}{suffix}", "x".repeat(16 * 1024)))
                                .into(),
                        },
                    }),
                ],
                window,
                cx,
            );
            assert_eq!(event(), opened("front", Some(100)));
            assert_eq!(event(), opened("second", None));
            assert!(
                events.is_empty(),
                "desktop-only dialog emitted dialog_opened"
            );
            assert_eq!(
                view.answer_dialog_by_id("desktop-only", Reply::Cancelled, window, cx),
                Err(ErrorCode::NotFound)
            );
            assert_eq!(
                view.remote_agent(agent.clone()).dialogs[0].timeout_ms,
                Some(100)
            );
            assert_eq!(
                view.answer_dialog_by_id("second", Reply::Value("wrong shape".into()), window, cx),
                Err(ErrorCode::BadRequest)
            );
            assert!(events.is_empty());
            assert_eq!(
                view.answer_dialog_by_id("second", Reply::Confirmed(false), window, cx),
                Ok(())
            );
            assert_eq!(event(), closed("second"));
            assert_eq!(
                view.answer_dialog_by_id("second", Reply::Cancelled, window, cx),
                Err(ErrorCode::StaleRequest)
            );
            assert!(events.is_empty());
            assert_eq!(
                view.remote_agent(agent.clone())
                    .dialogs
                    .iter()
                    .map(|dialog| dialog.id.as_str())
                    .collect::<Vec<_>>(),
                ["front"]
            );
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(event(), closed("front"));
        view.update_in(cx, |view, window, cx| {
            let inventory = view.remote_agent(agent.clone());
            assert!(inventory.dialogs.is_empty());
            assert_eq!(
                inventory.light,
                Some(gentle_core::background::Light::NeedsYou)
            );
            view.receive_for_test(vec![open("exit", None)], window, cx);
            assert_eq!(event(), opened("exit", None));
            view.receive_for_test(vec![Incoming::Exited(None)], window, cx);
            assert!(view.remote_agent(agent.clone()).dialogs.is_empty());
        });
        assert_eq!(event(), closed("exit"));
        assert!(events.is_empty());
        backend.stop(&view, cx);
    }

    #[gpui::test]
    fn inventory_lists_and_starts_an_existing_background_split_tab(cx: &mut TestAppContext) {
        use crate::features::workspace::with_remote_test_workspace;
        use crate::features::workspaces::{SavedPane, SavedTab};
        use crate::shared::pane::{PaneKind, PaneTree, SplitAxis};
        use gentle_core::remote::protocol::{AgentState, ErrorCode};

        // A missing folder makes the real startup path settle without a child process.
        let root = std::env::temp_dir().join(format!("osdy-remote-missing-{}", now_ms()));
        assert!(!root.exists());
        let agent = SavedPane {
            kind: PaneKind::Agent,
            cwd: root.clone(),
            path: None,
            session: None,
            browser: None,
            database: None,
        };
        let split = SavedTab {
            layout: PaneTree::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(PaneTree::Leaf(agent.clone())),
                second: Box::new(PaneTree::Leaf(agent.clone())),
            },
            pinned: false,
            focused: 0,
        };
        let legacy = SavedTab {
            layout: PaneTree::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(PaneTree::Leaf(agent.clone())),
                second: Box::new(PaneTree::Leaf(SavedPane {
                    kind: PaneKind::Browser,
                    ..agent
                })),
            },
            pinned: false,
            focused: 0,
        };
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
        });
        with_remote_test_workspace(cx, root.clone(), vec![split.clone()], |_, _, _| {});
        with_remote_test_workspace(
            cx,
            root.clone(),
            vec![split, legacy],
            move |workspace, window, cx| {
                let scope = window.window_handle().window_id().as_u64();
                let before = workspace.remote_workspaces(scope, cx);
                assert_eq!(before.len(), 2);
                assert_eq!((&*before[0].name, &*before[1].name), ("Open", "Saved"));
                assert!(before[0].tabs.is_empty());
                assert_eq!(before[1].root, root.to_string_lossy());
                assert_eq!(before[1].tabs.len(), 2);
                let tab = &before[1].tabs[0];
                assert!(!tab.started);
                assert!(tab.agents.is_empty());
                let legacy = &before[1].tabs[1];
                assert_eq!(
                    workspace.start_remote_tab("unknown", window, cx),
                    Err(ErrorCode::NotFound)
                );
                assert_eq!(
                    workspace.start_remote_tab(&legacy.id, window, cx),
                    Err(ErrorCode::NotReady)
                );
                assert_eq!(workspace.remote_workspaces(scope, cx), before);

                let started = workspace.start_remote_tab(&tab.id, window, cx).unwrap();
                assert_eq!(started.agent_ids.len(), 2);
                assert_ne!(started.agent_ids[0], started.agent_ids[1]);
                let after = workspace.remote_workspaces(scope, cx);
                assert_eq!((&after[0], &after[1].id), (&before[0], &before[1].id));
                assert_eq!(after[1].tabs.len(), 2);
                assert_eq!(&after[1].tabs[1], legacy);
                let built = &after[1].tabs[0];
                assert_eq!(built.id, tab.id);
                assert!(built.started);
                for (agent, id) in built.agents.iter().zip(&started.agent_ids) {
                    assert_eq!(&agent.id, id);
                    assert_eq!(agent.cwd, root.to_string_lossy());
                    assert_eq!(agent.state, AgentState::Failed);
                    assert_eq!(agent.light, None);
                    assert!(!agent.running);
                    assert_eq!(agent.mode, None);
                    assert!(agent.dialogs.is_empty());
                }
                assert_eq!(workspace.start_remote_tab(&tab.id, window, cx), Ok(started));
                assert_eq!(workspace.remote_workspaces(scope, cx), after);
            },
        );
        cx.update(|cx| {
            let inventory = inventory::list(cx);
            assert_eq!(inventory.workspaces.len(), 4);
            let first = &inventory.workspaces[1];
            let second = &inventory.workspaces[3];
            assert_eq!(first.root, second.root);
            assert_ne!(first.id, second.id);
            assert_ne!(first.tabs[0].id, second.tabs[0].id);
            assert!(!first.tabs[0].started);
            assert!(second.tabs[0].started);
            let agent = &second.tabs[0].agents[0];
            let transcript = inventory::transcript(&agent.id, cx).expect("live agent transcript");
            assert!(transcript.items.is_empty());
            assert_eq!(transcript.running, agent.running);
            assert!(inventory::transcript("missing", cx).is_none());
        });
    }

    #[gpui::test]
    fn new_remote_resume_does_not_activate_the_destination_space(cx: &mut TestAppContext) {
        use crate::features::workspace::{remote_test_selection, with_remote_test_workspace};
        use gentle_core::remote::protocol::ErrorCode;

        // Missing cwd exercises real startup without launching a backend.
        let root = std::env::temp_dir().join(format!("osdy-remote-resume-missing-{}", now_ms()));
        assert!(!root.exists());
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
        });
        with_remote_test_workspace(cx, root.clone(), vec![], move |workspace, window, cx| {
            let scope = window.window_handle().window_id().as_u64();
            let before = workspace.remote_workspaces(scope, cx);
            let selection = remote_test_selection(workspace);
            assert_eq!(selection, (0, None));
            let path = root.join("new.jsonl");
            assert_eq!(
                workspace.resume_remote_tab("unknown", path.clone(), window, cx),
                Err(ErrorCode::NotFound)
            );
            assert_eq!(workspace.remote_workspaces(scope, cx), before);
            let resumed = workspace
                .resume_remote_tab(&before[1].id, path.clone(), window, cx)
                .unwrap();
            let after = workspace.remote_workspaces(scope, cx);
            assert_eq!(after[0], before[0]);
            assert_eq!(after[1].tabs.len(), 1);
            let tab = &after[1].tabs[0];
            assert_eq!(tab.id, resumed.tab_id);
            assert!(tab.started);
            assert_eq!(resumed.agent_ids, [tab.agents[0].id.clone()]);
            assert_eq!(
                workspace.remote_open_files(scope, cx),
                [(resumed.tab_id, path)]
            );
            assert_eq!(remote_test_selection(workspace), selection);

            // The selected workspace is still empty: its first remote resume
            // gives it a tab, not a different selected workspace.
            let first = workspace
                .resume_remote_tab(&before[0].id, root.join("first.jsonl"), window, cx)
                .unwrap();
            let (selected_space, selected_tab) = remote_test_selection(workspace);
            assert_eq!(selected_space, selection.0);
            let selected_id = gentle_core::remote::inventory::tab_id(scope, selected_tab.unwrap());
            assert_eq!(selected_id, first.tab_id);
            let now = workspace.remote_workspaces(scope, cx);
            assert_eq!(now[0].tabs.len(), 1);
            assert_eq!(now[0].tabs[0].id, first.tab_id);
            assert_eq!(now[1], after[1]);

            let second = workspace
                .resume_remote_tab(&before[0].id, root.join("second.jsonl"), window, cx)
                .unwrap();
            assert_eq!(
                remote_test_selection(workspace),
                (selected_space, selected_tab)
            );
            let now = workspace.remote_workspaces(scope, cx);
            assert_eq!(now[0].tabs.len(), 2);
            assert_eq!(now[0].tabs[0].id, first.tab_id);
            assert_eq!(now[0].tabs[1].id, second.tab_id);
        });
    }

    #[gpui::test]
    fn new_remote_session_opens_an_agent_tab_without_changing_the_selection(
        cx: &mut TestAppContext,
    ) {
        use crate::features::workspace::{remote_test_selection, with_remote_test_workspace};
        use gentle_core::remote::protocol::ErrorCode;

        // Missing cwd exercises real startup without launching a backend.
        let root = std::env::temp_dir().join(format!("osdy-remote-new-missing-{}", now_ms()));
        assert!(!root.exists());
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
        });
        with_remote_test_workspace(cx, root.clone(), vec![], move |workspace, window, cx| {
            let scope = window.window_handle().window_id().as_u64();
            let before = workspace.remote_workspaces(scope, cx);
            let selection = remote_test_selection(workspace);
            assert_eq!(
                workspace.new_remote_tab("unknown", window, cx),
                Err(ErrorCode::NotFound)
            );
            assert_eq!(workspace.remote_workspaces(scope, cx), before);

            let opened = workspace.new_remote_tab(&before[1].id, window, cx).unwrap();
            let after = workspace.remote_workspaces(scope, cx);
            assert_eq!(after[0], before[0]);
            assert_eq!(after[1].tabs.len(), 1);
            let tab = &after[1].tabs[0];
            assert_eq!(tab.id, opened.tab_id);
            assert!(tab.started);
            assert_eq!(opened.agent_ids, [tab.agents[0].id.clone()]);
            assert_eq!(remote_test_selection(workspace), selection);
            // A new conversation, not a saved one.
            assert!(workspace.remote_open_files(scope, cx).is_empty());
        });
    }

    #[gpui::test]
    fn remote_close_closes_only_that_tab_without_a_desktop_dialog(cx: &mut TestAppContext) {
        use crate::features::workspace::{remote_test_selection, with_remote_test_workspace};
        use crate::features::workspaces::{SavedPane, SavedTab};
        use crate::shared::pane::{PaneKind, PaneTree};
        use gentle_core::remote::protocol::ErrorCode;
        use gpui_kit::component::WindowExt as _;

        // Missing cwd exercises real startup without launching a backend.
        let root = std::env::temp_dir().join(format!("osdy-remote-close-missing-{}", now_ms()));
        assert!(!root.exists());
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
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
        });
        with_remote_test_workspace(
            cx,
            root.clone(),
            vec![agent.clone(), agent],
            move |workspace, window, cx| {
                let scope = window.window_handle().window_id().as_u64();
                let before = workspace.remote_workspaces(scope, cx);
                let selection = remote_test_selection(workspace);
                let (built, restored) = (&before[1].tabs[0], &before[1].tabs[1]);
                assert_eq!(
                    workspace.close_remote_tab("unknown", window, cx),
                    Err(ErrorCode::NotFound)
                );
                assert_eq!(workspace.remote_workspaces(scope, cx), before);

                // A started tab: its agent goes with it, the rest stays.
                let started = workspace.start_remote_tab(&built.id, window, cx).unwrap();
                assert_eq!(started.agent_ids.len(), 1);
                assert_eq!(workspace.close_remote_tab(&built.id, window, cx), Ok(()));
                let after = workspace.remote_workspaces(scope, cx);
                assert_eq!(after[0], before[0]);
                assert_eq!(after[1].id, before[1].id);
                assert_eq!(after[1].tabs, std::slice::from_ref(restored));
                assert!(workspace.remote_session(&started.agent_ids[0]).is_none());
                assert_eq!(remote_test_selection(workspace), selection);
                assert_eq!(
                    workspace.close_remote_tab(&built.id, window, cx),
                    Err(ErrorCode::NotFound)
                );

                // A restored tab that never started, and the workspace's
                // last: the workspace stays, with no question on the desktop.
                assert!(!restored.started);
                assert_eq!(workspace.close_remote_tab(&restored.id, window, cx), Ok(()));
                let after = workspace.remote_workspaces(scope, cx);
                assert_eq!(after.len(), 2);
                assert_eq!(after[0], before[0]);
                assert_eq!(after[1].id, before[1].id);
                assert!(after[1].tabs.is_empty());
                assert!(!window.has_active_dialog(cx));
                assert_eq!(remote_test_selection(workspace), selection);
            },
        );
        cx.update(|cx| {
            let inventory = inventory::list(cx);
            assert_eq!(inventory.workspaces.len(), 2);
            assert!(inventory.workspaces.iter().all(|w| w.tabs.is_empty()));
        });
    }

    fn listening(cx: &mut App) {
        cx.update_global::<Bridge, _>(|bridge, _| {
            bridge.status = Status::Listening("100.64.0.1:47615".parse().unwrap());
            bridge.desktop_name = "Work Mac".into();
        });
    }

    fn current_code(cx: &App) -> String {
        lock(&cx.global::<Bridge>().shared.pairing)
            .as_ref()
            .unwrap()
            .code()
            .to_owned()
    }

    fn ask(cx: &App, code: String) -> mpsc::Receiver<bool> {
        let (answer, response) = mpsc::channel();
        assert!(
            cx.global::<Bridge>()
                .shared
                .asks
                .try_send(Ask {
                    code,
                    device: DeviceInfo {
                        name: "Galaxy".into(),
                        platform: Platform::Android
                    },
                    answer,
                })
                .is_ok()
        );
        response
    }

    #[gpui::test]
    fn pairing_is_listening_only_and_expires(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let bridge = Bridge::new(cx);
            cx.set_global(bridge);
            open_pairing(cx);
            assert!(pairing_url(cx).is_none());
            listening(cx);
            open_pairing(cx);
            assert!(pairing_url(cx).is_some_and(|url| {
                url.starts_with(
                    "osdy-remote://pair?v=1&host=100.64.0.1&port=47615&name=Work%20Mac&code=",
                )
            }));
        });
        cx.run_until_parked();
        cx.executor()
            .advance_clock(Duration::from_millis(CODE_LIFETIME_MS - 1));
        cx.update(|cx| assert!(pairing_url(cx).is_some()));
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(pairing_url(cx).is_none());
            assert!(lock(&cx.global::<Bridge>().shared.pairing).is_none());
        });
    }

    #[gpui::test]
    fn only_the_current_qr_asks_and_answering_closes_it(cx: &mut TestAppContext) {
        let stale = cx.update(|cx| {
            let bridge = Bridge::new(cx);
            cx.set_global(bridge);
            listening(cx);
            open_pairing(cx);
            let old_code = current_code(cx);
            close_pairing(cx);
            open_pairing(cx);
            ask(cx, old_code)
        });
        cx.run_until_parked();
        assert_eq!(stale.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        for allow in [true, false] {
            let response = cx.update(|cx| {
                assert!(pending_ask(cx).is_none());
                open_pairing(cx);
                ask(cx, current_code(cx))
            });
            cx.run_until_parked();
            cx.update(|cx| {
                assert_eq!(
                    pending_ask(cx),
                    Some(DeviceInfo {
                        name: "Galaxy".into(),
                        platform: Platform::Android
                    })
                );
                answer_ask(allow, cx);
                assert!(pending_ask(cx).is_none());
                assert!(pairing_url(cx).is_none());
                assert!(lock(&cx.global::<Bridge>().shared.pairing).is_none());
            });
            assert_eq!(response.try_recv(), Ok(allow));
        }
    }

    #[gpui::test]
    fn cancelling_or_turning_off_refuses_a_pending_phone(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let bridge = Bridge::new(cx);
            cx.set_global(bridge);
            listening(cx);
        });
        for turn_off in [false, true] {
            let response = cx.update(|cx| {
                open_pairing(cx);
                ask(cx, current_code(cx))
            });
            cx.run_until_parked();
            cx.update(|cx| {
                assert!(pending_ask(cx).is_some());
                if turn_off {
                    apply(false, cx);
                } else {
                    close_pairing(cx);
                }
                assert!(pending_ask(cx).is_none());
                assert!(pairing_url(cx).is_none());
                assert!(lock(&cx.global::<Bridge>().shared.pairing).is_none());
            });
            assert_eq!(response.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        }
        cx.update(|cx| assert_eq!(status(cx), Status::Off));
    }

    #[gpui::test]
    fn a_save_notification_reaches_bridge_observers(cx: &mut TestAppContext) {
        let seen = std::rc::Rc::new(std::cell::Cell::new(0));
        let (paired, _observer) = cx.update(|cx| {
            let bridge = Bridge::new(cx);
            let paired = bridge.shared.changed.clone();
            cx.set_global(bridge);
            let seen = seen.clone();
            let observer = cx.observe_global::<Bridge>(move |_| seen.set(seen.get() + 1));
            (paired, observer)
        });
        cx.run_until_parked();
        let before = seen.get();
        paired.try_send(server::Change::Paired).unwrap();
        cx.run_until_parked();
        assert_eq!(seen.get(), before + 1);
    }

    /// Where the bridge listens or tried to: a test can't count on the
    /// machine having a given private address.
    fn address(cx: &App) -> Option<Ipv4Addr> {
        match status(cx) {
            Status::Listening(address) | Status::Failed { address, .. } => Some(*address.ip()),
            _ => None,
        }
    }

    fn look_again(cx: &mut TestAppContext) {
        cx.executor().advance_clock(LOOK_AGAIN);
        cx.run_until_parked();
    }

    fn work_mac() -> Result<Node, Missing> {
        Ok(Node {
            address: Ipv4Addr::LOCALHOST,
            name: "Work Mac".into(),
        })
    }

    #[gpui::test]
    fn the_saved_lan_route_follows_the_local_address_without_tailscale(cx: &mut TestAppContext) {
        let _dir = cx.update(|cx| {
            let dir = install_test_bridge(
                json!({"remoteAccess": true, "remoteAccessRoute": "lan", "remoteAccessPort": 47615}),
                cx,
            );
            assert_eq!(route(cx), Route::Lan);
            cx.global_mut::<Bridge>().local_address = || Some(Ipv4Addr::new(10, 255, 255, 254));
            dir
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(address(cx), Some(Ipv4Addr::new(10, 255, 255, 254)));
            // As if listening on the address it had.
            let bridge = cx.global_mut::<Bridge>();
            let identity = Identity {
                devices: None,
                desktop: Desktop {
                    name: String::new(),
                    version: String::new(),
                },
                shared: bridge.shared.clone(),
            };
            let old = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            bridge.server = Some(Server::start(old, identity).unwrap());
            bridge.local_address = || Some(Ipv4Addr::new(10, 255, 255, 253));
        });
        look_again(cx);
        cx.update(|cx| {
            assert_eq!(address(cx), Some(Ipv4Addr::new(10, 255, 255, 253)));
            let server = cx.global::<Bridge>().server.as_ref();
            assert!(server.is_none_or(|server| server.address().ip() != Ipv4Addr::LOCALHOST));
        });
    }

    #[gpui::test]
    fn the_lan_route_listens_nowhere_without_a_private_address(cx: &mut TestAppContext) {
        let found: [fn() -> Option<Ipv4Addr>; 5] = [
            || None,
            || Some(Ipv4Addr::LOCALHOST),
            || Some(Ipv4Addr::UNSPECIFIED),
            || Some(Ipv4Addr::new(100, 64, 0, 1)),
            || Some(Ipv4Addr::new(192, 0, 2, 7)),
        ];
        // It was listening, so a lost address also has to close it.
        let _dir = cx.update(|cx| {
            let dir = install_test_bridge(json!({"remoteAccess": true}), cx);
            cx.global_mut::<Bridge>().tailscale = work_mac;
            dir
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(cx.global::<Bridge>().server.is_some());
            cx.global_mut::<Bridge>().route = Route::Lan;
        });
        for look in found {
            cx.update(|cx| cx.global_mut::<Bridge>().local_address = look);
            look_again(cx);
            cx.update(|cx| {
                assert_eq!(status(cx), Status::Waiting(Missing::NoLocalAddress));
                assert!(cx.global::<Bridge>().server.is_none());
            });
        }
    }

    #[gpui::test]
    fn changing_the_route_while_on_restarts_the_bridge(cx: &mut TestAppContext) {
        let dir = cx.update(|cx| {
            let dir = install_test_bridge(json!({"remoteAccess": true, "theme": "Kept"}), cx);
            let bridge = cx.global_mut::<Bridge>();
            bridge.tailscale = work_mac;
            bridge.local_address = || Some(Ipv4Addr::new(10, 255, 255, 254));
            dir
        });
        cx.run_until_parked();
        cx.update(|cx| {
            open_pairing(cx);
            let (url, before) = (pairing_url(cx).unwrap().to_owned(), status(cx));
            set_route(Route::Tailscale, cx);
            assert_eq!(pairing_url(cx), Some(url.as_str()));
            assert_eq!(status(cx), before);

            set_route(Route::Lan, cx);
            assert_eq!(route(cx), Route::Lan);
            assert_eq!(pairing_url(cx), None);
            assert_eq!(status(cx), Status::Starting);
            assert!(cx.global::<Bridge>().server.is_none());
        });
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(address(cx), Some(Ipv4Addr::new(10, 255, 255, 254))));
        let path = dir.join("settings.json");
        assert_eq!(themes::read_key(&path, ROUTE_KEY), Some(json!("lan")));
        assert_eq!(themes::read_key(&path, "theme"), Some(json!("Kept")));
    }

    #[gpui::test]
    fn changing_the_route_while_off_only_saves_it(cx: &mut TestAppContext) {
        let dir = cx.update(|cx| {
            let dir = install_test_bridge(json!({}), cx);
            set_route(Route::Lan, cx);
            dir
        });
        look_again(cx);
        cx.update(|cx| {
            assert_eq!((route(cx), status(cx)), (Route::Lan, Status::Off));
            assert!(!enabled(cx));
        });
        let path = dir.join("settings.json");
        assert_eq!(themes::read_key(&path, ROUTE_KEY), Some(json!("lan")));
        assert_eq!(themes::read_key(&path, ENABLED_KEY), None);
    }

    #[gpui::test]
    fn without_a_saved_route_the_bridge_keeps_listening_on_tailscale(cx: &mut TestAppContext) {
        let dir = cx.update(|cx| {
            let dir = install_test_bridge(json!({"remoteAccess": true}), cx);
            cx.global_mut::<Bridge>().tailscale = work_mac;
            dir
        });
        cx.run_until_parked();
        let url = cx.update(|cx| {
            let Status::Listening(address) = status(cx) else {
                panic!("not listening: {:?}", status(cx));
            };
            assert_eq!(*address.ip(), Ipv4Addr::LOCALHOST);
            assert_eq!(
                themes::read_key(&dir.join("settings.json"), PORT_KEY),
                Some(json!(address.port()))
            );
            open_pairing(cx);
            pairing_url(cx).unwrap().to_owned()
        });
        assert!(url.contains("host=127.0.0.1&") && url.contains("name=Work%20Mac&"));
        // The same address on the next look: the server and its QR stay.
        look_again(cx);
        cx.update(|cx| {
            assert_eq!(pairing_url(cx), Some(url.as_str()));
            cx.global_mut::<Bridge>().tailscale = || Err(Missing::NotInstalled);
        });
        look_again(cx);
        cx.update(|cx| {
            assert_eq!(status(cx), Status::Waiting(Missing::NotInstalled));
            assert_eq!(pairing_url(cx), None);
        });
    }

    type Items = std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, Vec<u8>>>>;
    type Writes = std::rc::Rc<std::cell::Cell<usize>>;

    /// A keychain in memory whose reads wait until `gate` closes. Without
    /// `items`, one that can't be read.
    fn keychain(
        items: Option<Items>,
        writes: &Writes,
        gate: async_channel::Receiver<()>,
    ) -> relay::CredentialStore {
        let (stored, writes) = (items.clone(), writes.clone());
        relay::CredentialStore {
            read: std::rc::Rc::new(move |cx, item| {
                let gate = gate.clone();
                let found = items
                    .as_ref()
                    .map(|items| items.borrow().get(item).cloned());
                cx.background_executor().spawn(async move {
                    let _ = gate.recv().await;
                    let found = found.ok_or_else(|| anyhow::anyhow!("the store is locked"))?;
                    Ok(found.map(|bytes| ("user".to_owned(), bytes)))
                })
            }),
            write: std::rc::Rc::new(move |_, item, bytes| {
                writes.set(writes.get() + 1);
                if let Some(items) = &stored {
                    items.borrow_mut().insert(item.to_owned(), bytes.to_vec());
                }
                Task::ready(Ok(()))
            }),
        }
    }

    const ADMISSION: &str = "osdy-code-desktop-relay://admission";

    /// A relay that accepts and says nothing: the route stays connecting, so
    /// its thread never wakes GPUI's test scheduler. Turn the bridge off
    /// before it ends.
    struct SilentRelay(std::net::TcpListener, Vec<std::net::TcpStream>);

    impl SilentRelay {
        fn start() -> (Self, String) {
            let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let address = listener.local_addr().unwrap();
            let key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwd-_8";
            (Self(listener, vec![]), format!("http://{address}/#{key}"))
        }

        fn reached(&mut self) {
            self.1.push(self.0.accept().unwrap().0);
        }
    }

    fn connecting() -> Status {
        Status::Relay(RelayStatus::Connecting)
    }

    fn open_gate() -> async_channel::Receiver<()> {
        async_channel::unbounded().1
    }

    #[gpui::test]
    fn the_relay_route_connects_out_and_listens_nowhere(cx: &mut TestAppContext) {
        let (mut relay, link) = SilentRelay::start();
        let writes = Writes::default();
        let dir = cx.update(|cx| {
            let settings = json!({"remoteAccess": true, "remoteAccessRoute": "relay", "remoteAccessRelay": link});
            let dir = install_test_bridge(settings, cx);
            cx.global_mut::<Bridge>().keychain =
                keychain(Some(Items::default()), &writes, open_gate());
            dir
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!((route(cx), status(cx)), (Route::Relay, connecting()));
            let bridge = cx.global_mut::<Bridge>();
            assert!(bridge.relay.is_some() && bridge.server.is_none());
            bridge.tailscale = work_mac;
        });
        assert_eq!(writes.get(), 2, "one new key each");
        relay.reached();

        // To a direct route and back: never both.
        cx.update(|cx| set_route(Route::Tailscale, cx));
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(matches!(status(cx), Status::Listening(_)));
            assert!(cx.global::<Bridge>().relay.is_none());
            open_pairing(cx);
            assert!(pairing_url(cx).is_some());
            set_route(Route::Relay, cx);
            assert!(pairing_url(cx).is_none());
            assert!(cx.global::<Bridge>().server.is_none());
        });
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(status(cx), connecting()));
        relay.reached();
        let path = dir.join("settings.json");
        assert_eq!(themes::read_key(&path, ROUTE_KEY), Some(json!("relay")));

        // Off: nothing runs, and on again keeps the identity.
        cx.update(|cx| {
            set_enabled(false, cx);
            assert_eq!(status(cx), Status::Off);
            assert!(cx.global::<Bridge>().relay.is_none());
            set_enabled(true, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(status(cx), connecting());
            set_enabled(false, cx);
        });
        assert_eq!(writes.get(), 2);
    }

    #[gpui::test]
    fn without_a_valid_relay_link_it_connects_nowhere(cx: &mut TestAppContext) {
        for saved in [json!(null), json!(7), json!("https://relay.example.com/")] {
            // The test bridge's keychain and addresses panic when asked.
            let _dir = cx.update(|cx| {
                let settings = json!({"remoteAccess": true, "remoteAccessRoute": "relay", "remoteAccessRelay": saved});
                install_test_bridge(settings, cx)
            });
            look_again(cx);
            cx.update(|cx| {
                assert_eq!(status(cx), Status::Relay(RelayStatus::NoLink));
                let bridge = cx.global::<Bridge>();
                assert!(bridge.relay.is_none() && bridge.server.is_none());
            });
        }
    }

    #[gpui::test]
    fn saving_a_relay_link_connects_to_it_and_a_wrong_one_changes_nothing(cx: &mut TestAppContext) {
        let (mut relay, link) = SilentRelay::start();
        let dir = cx.update(|cx| {
            let settings = json!({"remoteAccess": true, "remoteAccessRoute": "relay"});
            let dir = install_test_bridge(settings, cx);
            cx.global_mut::<Bridge>().keychain =
                keychain(Some(Items::default()), &Writes::default(), open_gate());
            dir
        });
        cx.run_until_parked();
        let path = dir.join("settings.json");
        cx.update(|cx| {
            assert!(!set_relay_link("http://relay.example.com/#key", cx));
            assert_eq!(status(cx), Status::Relay(RelayStatus::NoLink));
            assert_eq!(themes::read_key(&path, RELAY_KEY), None);
            assert!(set_relay_link(&format!(" {link}\n"), cx));
        });
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(status(cx), connecting()));
        assert_eq!(themes::read_key(&path, RELAY_KEY), Some(json!(link)));
        relay.reached();
        // Another link connects there instead.
        let (mut other, other_link) = SilentRelay::start();
        cx.update(|cx| assert!(set_relay_link(&other_link, cx)));
        cx.run_until_parked();
        other.reached();
        cx.update(|cx| set_enabled(false, cx));
    }

    #[gpui::test]
    fn overlapping_activations_create_only_the_missing_key_once(cx: &mut TestAppContext) {
        let (_relay, link) = SilentRelay::start();
        let (items, writes) = (Items::default(), Writes::default());
        items.borrow_mut().insert(ADMISSION.into(), vec![7; 32]);
        let (open, gate) = async_channel::unbounded();
        let _dir = cx.update(|cx| {
            let settings = json!({"remoteAccessRoute": "relay", "remoteAccessRelay": link});
            let dir = install_test_bridge(settings, cx);
            cx.global_mut::<Bridge>().keychain = keychain(Some(items.clone()), &writes, gate);
            dir
        });
        for enabled in [true, false, true] {
            cx.update(|cx| set_enabled(enabled, cx));
            cx.run_until_parked();
        }
        cx.update(|cx| {
            assert_eq!(status(cx), connecting());
            assert!(cx.global::<Bridge>().relay.is_none());
        });
        assert_eq!(writes.get(), 0, "written before the reads answered");
        open.close();
        cx.run_until_parked();
        assert_eq!(writes.get(), 1);
        assert_eq!(items.borrow()[ADMISSION], vec![7; 32]);
        cx.update(|cx| {
            assert!(cx.global::<Bridge>().relay.is_some());
            set_enabled(false, cx);
        });
    }

    #[gpui::test]
    fn an_identity_that_cannot_be_read_is_never_replaced(cx: &mut TestAppContext) {
        let (_relay, link) = SilentRelay::start();
        let writes = Writes::default();
        let _dir = cx.update(|cx| {
            let settings = json!({"remoteAccess": true, "remoteAccessRoute": "relay", "remoteAccessRelay": link});
            let dir = install_test_bridge(settings, cx);
            cx.global_mut::<Bridge>().keychain = keychain(None, &writes, open_gate());
            dir
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let why = RelayStatus::Unavailable("the store is locked".into());
            assert_eq!(status(cx), Status::Relay(why));
            assert!(cx.global::<Bridge>().relay.is_none());
        });
        assert_eq!(writes.get(), 0);
    }
}
