//! GPUI side of inventory and live transcripts. Connection threads never
//! hold GUI entities; tabs and agents are resolved by runtime id on GPUI.

use std::sync::{Arc, Mutex, Weak};

use gentle_core::remote::inventory::{INVENTORY_INTERVAL, Inventory};
use gentle_core::remote::protocol::{Agents, ErrorCode, Method};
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

fn control(method: Method, answer: std::sync::mpsc::Sender<InventoryReply>, cx: &mut App) {
    let agent_id = match &method {
        Method::Prompt { agent_id, .. }
        | Method::Stop { agent_id }
        | Method::Answer { agent_id, .. }
        | Method::SetPermissionMode { agent_id, .. } => agent_id,
        _ => unreachable!("only agent control methods are dispatched here"),
    };
    let Some((handle, session)) = windows(cx).into_iter().find_map(|handle| {
        let session = handle
            .read::<Root, _, _>(cx, |root, cx| {
                workspace(root.read(cx))?
                    .read(cx)
                    .remote_session(agent_id)
                    .cloned()
            })
            .ok()
            .flatten()?;
        Some((handle, session))
    }) else {
        let _ = answer.send(InventoryReply::Error(
            ErrorCode::NotFound,
            format!("No agent {agent_id}"),
        ));
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        session.update(cx, |session, cx| {
            let reply = match method {
                Method::SetPermissionMode { mode, .. } => {
                    session.remote_set_permission_mode(mode, answer, cx);
                    return;
                }
                Method::Answer {
                    request_id, reply, ..
                } => match session.answer_dialog_by_id(&request_id, reply, window, cx) {
                    Ok(()) => InventoryReply::Done,
                    Err(ErrorCode::StaleRequest) => InventoryReply::Error(
                        ErrorCode::StaleRequest,
                        format!("No pending dialog {request_id}"),
                    ),
                    Err(ErrorCode::NotFound) => InventoryReply::Error(
                        ErrorCode::NotFound,
                        format!("No remote dialog {request_id}"),
                    ),
                    Err(ErrorCode::NotReady) => {
                        InventoryReply::Error(ErrorCode::NotReady, "The agent isn't ready".into())
                    }
                    Err(code) => InventoryReply::Error(
                        code,
                        "The reply does not match the dialog kind".into(),
                    ),
                },
                Method::Prompt { text, .. } => match session.remote_prompt(text, cx) {
                    Ok(()) => InventoryReply::Done,
                    Err(_) => {
                        InventoryReply::Error(ErrorCode::NotReady, "The agent isn't ready".into())
                    }
                },
                _ if !session.remote_ready() => {
                    InventoryReply::Error(ErrorCode::NotReady, "The agent isn't ready".into())
                }
                Method::Stop { .. } => {
                    session.stop(cx);
                    InventoryReply::Done
                }
                _ => unreachable!("only agent control methods are dispatched here"),
            };
            let _ = answer.send(reply);
        });
    });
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
                InventoryOp::Control(method) => return control(method, ask.answer, cx),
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
