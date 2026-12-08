//! GPUI side of the inventory bridge. Connection threads never hold GUI
//! entities; the window and tab are resolved again for every start request.

use std::sync::Arc;

use gentle_core::remote::inventory::{INVENTORY_INTERVAL, Inventory};
use gentle_core::remote::protocol::{Agents, ErrorCode};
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
            };
            let _ = ask.answer.send(reply);
        });
    }
}

pub(super) async fn watch(cx: &mut AsyncApp, shared: Arc<Shared>) {
    let mut inventory = Inventory::default();
    loop {
        // Workspace chrome events do not cover every backend, mode or dialog
        // transition. Poll the inexpensive inventory values, not transcripts.
        if let Some(event) = inventory.observe(cx.update(|cx| list(cx))) {
            *lock(&shared.latest_inventory) = Some(Arc::new(event.frame()));
        }
        cx.background_executor().timer(INVENTORY_INTERVAL).await;
    }
}
