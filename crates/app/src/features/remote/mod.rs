//! Remote access (docs/adr/0005-remote-access-over-tailscale.md): the bridge
//! Osdy Code Go connects to. Off until turned on in Configuration › Remote
//! access; while on, it listens only on this computer's Tailscale address,
//! which it looks for again every 30 seconds.

mod server;
mod tailscale;

use std::net::{SocketAddr, SocketAddrV4};
use std::time::Duration;

use gentle_core::remote::protocol::Desktop;
use gentle_core::remote::tailscale::Node;
use gpui_kit::{App, AsyncApp, BorrowAppContext as _, Global, Task};
use serde_json::Value;

use crate::shared::{data_dir, themes};
use server::{Identity, Server};
pub use tailscale::Missing;

const ENABLED_KEY: &str = "remoteAccess";
const PORT_KEY: &str = "remoteAccessPort";
const LOOK_AGAIN: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    /// Looking for this computer's Tailscale address.
    Starting,
    /// No address to listen on; looked for again every 30 seconds.
    Waiting(Missing),
    Listening(SocketAddrV4),
    /// The address is there but couldn't be listened on (its port taken, …).
    Failed {
        address: SocketAddrV4,
        error: String,
    },
}

pub struct Bridge {
    enabled: bool,
    status: Status,
    server: Option<Server>,
    _watch: Task<()>,
}

impl Global for Bridge {}

pub fn init(cx: &mut App) {
    cx.set_global(Bridge {
        enabled: false,
        status: Status::Off,
        server: None,
        _watch: Task::ready(()),
    });
    if read(ENABLED_KEY).and_then(|value| value.as_bool()) == Some(true) {
        apply(true, cx);
    }
}

pub fn enabled(cx: &App) -> bool {
    cx.try_global::<Bridge>()
        .is_some_and(|bridge| bridge.enabled)
}

pub fn status(cx: &App) -> Status {
    cx.try_global::<Bridge>()
        .map_or(Status::Off, |bridge| bridge.status.clone())
}

/// Configuration's switch: save it and start or stop the bridge.
pub fn set_enabled(enabled: bool, cx: &mut App) {
    write(ENABLED_KEY, Value::Bool(enabled));
    apply(enabled, cx);
}

fn apply(enabled: bool, cx: &mut App) {
    // Replacing the task cancels a look in flight; dropping the server
    // closes its connections.
    let watch = if enabled {
        cx.spawn(async move |cx| watch(cx).await)
    } else {
        Task::ready(())
    };
    cx.update_global::<Bridge, _>(|bridge, _| {
        bridge.enabled = enabled;
        bridge.server = None;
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
        let found = cx
            .background_executor()
            .spawn(async { tailscale::node() })
            .await;
        match found {
            Ok(node) => listen(node, cx).await,
            Err(missing) => cx.update_global::<Bridge, _>(|bridge, _| {
                bridge.server = None;
                bridge.status = Status::Waiting(missing);
            }),
        }
        cx.background_executor().timer(LOOK_AGAIN).await;
    }
}

/// Listen on `node`'s address, unless the bridge already does.
async fn listen(node: Node, cx: &mut AsyncApp) {
    let listening = cx.update(|cx| {
        let bridge = cx.global::<Bridge>();
        bridge
            .server
            .as_ref()
            .is_some_and(|server| server.address().ip() == node.address)
    });
    if listening {
        return;
    }
    cx.update_global::<Bridge, _>(|bridge, _| bridge.server = None);
    let saved = read(PORT_KEY)
        .and_then(|value| value.as_u64())
        .and_then(|port| u16::try_from(port).ok());
    let address = SocketAddrV4::new(node.address, saved.unwrap_or(0));
    let identity = Identity {
        devices: devices_path(),
        desktop: Desktop {
            name: if node.name.is_empty() {
                "Osdy Code".to_owned()
            } else {
                node.name
            },
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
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
                write(PORT_KEY, Value::from(bound.port()));
            }
            bridge.status = Status::Listening(bound);
            bridge.server = Some(server);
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

fn read(key: &str) -> Option<Value> {
    themes::read_key(&themes::store_path()?, key)
}

fn write(key: &str, value: Value) {
    if let Some(path) = themes::store_path()
        && let Err(err) = themes::write_key(&path, key, value)
    {
        eprintln!("gentle-shell-gpui: could not save {key}: {err}");
    }
}
