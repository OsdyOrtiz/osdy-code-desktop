use gentle_core::office::world::SessionState;
use gpui_kit::{App, base::Root};

use crate::features::remote::{root_workspace, workspace_windows};

#[derive(PartialEq, Eq)]
pub(crate) struct OfficeSession {
    pub state: SessionState,
    pub title: String,
}

/// Read only the scene's inputs. A window for a floating panel isn't a workspace.
pub(super) fn sessions(cx: &App) -> Vec<OfficeSession> {
    let mut sessions = Vec::new();
    for window in workspace_windows(cx) {
        let _ = window.read::<Root, _, _>(cx, |root, cx| {
            if let Some(workspace) = root_workspace(root.read(cx)) {
                sessions.extend(
                    workspace
                        .read(cx)
                        .office_sessions(window.window_id().as_u64(), cx),
                );
            }
        });
    }
    sessions
}
