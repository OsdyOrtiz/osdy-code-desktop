//! GPUI side of inventory and live transcripts. Connection threads never
//! hold GUI entities; tabs and agents are resolved by runtime id on GPUI.

use std::sync::{Arc, Mutex, Weak};

use gentle_core::remote::inventory::{INVENTORY_INTERVAL, Inventory};
use gentle_core::remote::protocol::{Agents, ErrorCode};
use gentle_core::remote::{subscription::Conversation, wire};
use gpui_kit::{AnyWindowHandle, App, AsyncApp, base::Root};

use crate::features::workspace::Workspace;

use super::server::{InventoryAsk, InventoryOp, InventoryReply, Shared, lock};

fn windows(cx: &App) -> Vec<AnyWindowHandle> {
    let mut windows = cx.windows();
    // GPUI's window iteration order isn't part of the inventory.
    windows.sort_unstable_by_key(|handle| handle.window_id().as_u64());
    windows
}

fn workspace(root: &Root) -> Option<gpui_kit::Entity<Workspace>> {
    root.view().clone().downcast().ok()
}

pub(super) fn list(cx: &App) -> Agents {
    let workspaces = windows(cx)
        .into_iter()
        .filter_map(|handle| {
            handle
                .read::<Root, _, _>(cx, |root, cx| {
                    Some(
                        workspace(root.read(cx))?
                            .read(cx)
                            .remote_workspaces(handle.window_id().as_u64(), cx),
                    )
                })
                .ok()
                .flatten()
        })
        .flatten()
        .collect();
    Agents { workspaces }
}

pub(super) fn transcript(agent_id: &str, cx: &App) -> Option<Conversation> {
    windows(cx).into_iter().find_map(|handle| {
        handle
            .read::<Root, _, _>(cx, |root, cx| {
                let workspace = workspace(root.read(cx))?;
                let session = workspace.read(cx).remote_session(agent_id)?.read(cx);
                let (items, running, id) = session.remote_transcript();
                Some(Conversation {
                    id,
                    items: wire::items(items),
                    running,
                })
            })
            .ok()
            .flatten()
    })
}

fn follow(agent_id: String, cx: &App, shared: &Shared) -> InventoryReply {
    let Some(current) = transcript(&agent_id, cx) else {
        return InventoryReply::Error(ErrorCode::NotFound, format!("No agent {agent_id}"));
    };
    let mut slots = lock(&shared.transcripts);
    let slot = slots.entry(agent_id.clone()).or_default();
    let transcript = if let Some(transcript) = slot.upgrade() {
        publish(&transcript, current);
        transcript
    } else {
        let transcript = Arc::new(Mutex::new(Arc::new(current)));
        *slot = Arc::downgrade(&transcript);
        transcript
    };
    InventoryReply::Following {
        agent_id,
        transcript,
    }
}

fn start_tab(id: &str, cx: &mut App) -> InventoryReply {
    for handle in windows(cx) {
        let result = handle.update(cx, |root, window, cx| {
            let root = root.downcast::<Root>().ok()?;
            let workspace = workspace(root.read(cx))?;
            Some(workspace.update(cx, |workspace, cx| {
                workspace.start_remote_tab(id, window, cx)
            }))
        });
        match result {
            Ok(Some(Ok(started))) => return InventoryReply::Started(started),
            Ok(Some(Err(ErrorCode::NotReady))) => {
                return InventoryReply::Error(
                    ErrorCode::NotReady,
                    "Open this tab on the desktop first".into(),
                );
            }
            _ => {}
        }
    }
    InventoryReply::Error(ErrorCode::NotFound, format!("No tab {id}"))
}

pub(super) async fn answer(
    cx: &mut AsyncApp,
    shared: Arc<Shared>,
    requests: async_channel::Receiver<InventoryAsk>,
) {
    while let Ok(ask) = requests.recv().await {
        cx.update(|cx| {
            if !ask.is_current(&shared) {
                return;
            }
            let reply = match ask.op {
                InventoryOp::List => InventoryReply::Agents(list(cx)),
                InventoryOp::Start(id) => start_tab(&id, cx),
                InventoryOp::Follow(id) => follow(id, cx, &shared),
            };
            let _ = ask.answer.send(reply);
        });
    }
}

pub(super) async fn watch(cx: &mut AsyncApp, shared: Arc<Shared>) {
    let mut inventory = Inventory::default();
    loop {
        // Chrome events do not cover every backend or transcript change.
        cx.update(|cx| {
            if let Some(event) = inventory.observe(list(cx)) {
                *lock(&shared.latest_inventory) = Some(Arc::new(event.frame()));
            }
            refresh_transcripts(cx, &shared);
        });
        cx.background_executor().timer(INVENTORY_INTERVAL).await;
    }
}

fn refresh_transcripts(cx: &App, shared: &Shared) {
    let active = {
        let mut slots = lock(&shared.transcripts);
        slots.retain(|_, slot| slot.strong_count() != 0);
        slots
            .iter()
            .filter_map(|(id, slot)| Some((id.clone(), Weak::upgrade(slot)?)))
            .collect::<Vec<_>>()
    };
    for (id, slot) in active {
        if let Some(current) = transcript(&id, cx) {
            publish(&slot, current);
        }
    }
}

fn publish(slot: &Mutex<Arc<Conversation>>, current: Conversation) {
    // Only GPUI publishes. Don't block a connection on comparing long rows.
    let latest = lock(slot).clone();
    if latest.as_ref() != &current {
        *lock(slot) = Arc::new(current);
    }
}
