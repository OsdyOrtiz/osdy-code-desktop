//! GPUI side of inventory and live transcripts. Connection threads never
//! hold GUI entities; tabs and agents are resolved by runtime id on GPUI.

use std::borrow::Cow;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use gentle_core::pets::{PetLocation, PetPackage};
use gentle_core::remote::inventory::{INVENTORY_INTERVAL, Inventory};
use gentle_core::remote::pal::{self, Pal};
use gentle_core::remote::previews::{self, Origin};
use gentle_core::remote::protocol::{
    Agents, ErrorCode, Event, Method, Resumed, Session, Sessions, WorkspaceGroupMethod,
};
use gentle_core::remote::{push::Target, sessions, subscription::Conversation, wire};
use gentle_core::sessions::SessionSummary;
use gpui_kit::{AnyWindowHandle, App, AsyncApp, Context, Window, base::Root};

use crate::features::pets;
use crate::features::profiles::RemoteReply;
use crate::features::session::SessionView;
use crate::features::sessions::{Scope, discovery};
use crate::features::workspace::Workspace;
use crate::features::workspaces::BadgePatch;

use super::folders::{open_without_following_leaf, opened_path};
use super::preview::Previews;
use super::server::{EngramOp, InventoryAsk, InventoryOp, InventoryReply, PalSprite, Shared, lock};

pub(crate) fn windows(cx: &App) -> Vec<AnyWindowHandle> {
    let mut windows = cx.windows();
    // GPUI's window iteration order isn't part of the inventory.
    windows.sort_unstable_by_key(|handle| handle.window_id().as_u64());
    windows
}

pub(crate) fn workspace(root: &Root) -> Option<gpui_kit::Entity<Workspace>> {
    root.view().clone().downcast().ok()
}

pub(super) fn list(cx: &App) -> Agents {
    let mut agents = Agents::default();
    for handle in windows(cx) {
        let _ = handle.read::<Root, _, _>(cx, |root, cx| {
            if let Some(entity) = workspace(root.read(cx)) {
                let workspace = entity.read(cx);
                agents
                    .workspaces
                    .extend(workspace.remote_workspaces(handle.window_id().as_u64(), cx));
                agents.groups.extend(workspace.remote_groups());
            }
        });
    }
    agents
}

pub(super) fn notification_target(agent: gpui_kit::EntityId, cx: &App) -> Option<Target> {
    windows(cx).into_iter().find_map(|handle| {
        handle
            .read::<Root, _, _>(cx, |root, cx| {
                workspace(root.read(cx))?
                    .read(cx)
                    .notification_target(agent, cx)
            })
            .ok()
            .flatten()
    })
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
                    items: wire::items(items, &super::images::digest),
                    running,
                    activity: session.remote_activity(),
                    git: session.remote_git(),
                    composer: session.remote_composer(cx),
                    accounts: session.remote_accounts(),
                    review: session.remote_review(),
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

fn agent_cwd(agent_id: &str, cx: &App) -> Option<PathBuf> {
    windows(cx).into_iter().find_map(|handle| {
        handle
            .read::<Root, _, _>(cx, |root, cx| {
                let workspace = workspace(root.read(cx))?;
                let session = workspace.read(cx).remote_session(agent_id)?.read(cx);
                Some(session.cwd().clone())
            })
            .ok()
            .flatten()
    })
}

/// `transcript_image`: the base64 data of the image the agent's conversation
/// names `image`.
fn conversation_image(agent_id: &str, image: &str, cx: &App) -> InventoryReply {
    windows(cx)
        .into_iter()
        .find_map(|handle| {
            handle
                .read::<Root, _, _>(cx, |root, cx| {
                    let workspace = workspace(root.read(cx))?;
                    let session = workspace.read(cx).remote_session(agent_id)?.read(cx);
                    let (items, ..) = session.remote_transcript();
                    let found = wire::find_image(items, image, &super::images::digest);
                    Some(InventoryReply::Image(found.map(|found| found.data.clone())))
                })
                .ok()
                .flatten()
        })
        .unwrap_or_else(|| no_agent(agent_id))
}

/// `genui_surfaces`: the agent's generative UI surfaces at their latest
/// version, rebuilt from its conversation as the desktop's own are.
fn genui_surfaces(agent_id: &str, id: Option<&str>, cx: &App) -> InventoryReply {
    let found = windows(cx).into_iter().find_map(|handle| {
        handle
            .read::<Root, _, _>(cx, |root, cx| {
                let workspace = workspace(root.read(cx))?;
                let session = workspace.read(cx).remote_session(agent_id)?.read(cx);
                let (items, ..) = session.remote_transcript();
                Some(gentle_core::remote::genui::latest(items))
            })
            .ok()
            .flatten()
    });
    let Some(mut surfaces) = found else {
        return no_agent(agent_id);
    };
    if let Some(id) = id {
        surfaces.retain(|surface| surface.id == id);
        if surfaces.is_empty() {
            return InventoryReply::Error(ErrorCode::NotFound, format!("No surface {id}"));
        }
    }
    InventoryReply::GenuiSurfaces(surfaces)
}

/// `genui_event`: the user's edits through the agent's extension, answered
/// once it does (or doesn't in time).
fn genui_event(ask: InventoryAsk, cx: &mut App) {
    let InventoryOp::GenuiEvent { agent_id, .. } = &ask.op else {
        unreachable!("only generative UI events are dispatched here")
    };
    let Some((handle, session)) = agent_session(agent_id, cx) else {
        let _ = ask.answer.send(no_agent(agent_id));
        return;
    };
    // The extension answers later than the GPUI wait; the session bounds it.
    if !ask.begin_scan() {
        return;
    }
    let InventoryAsk {
        op: InventoryOp::GenuiEvent { event, .. },
        answer,
        ..
    } = ask
    else {
        unreachable!()
    };
    let _ = handle.update(cx, |_, _, cx| {
        session.update(cx, |session, cx| {
            session.remote_genui_event(event, answer, cx);
        })
    });
}

/// Merge the agent's output and the live panes of its workspace, using
/// inventory membership rather than cwd (two workspaces can share a root).
fn agent_previews(agent_id: &str, agents: &Agents, cx: &App) -> Option<Vec<String>> {
    let owner = agents.workspaces.iter().find(|workspace| {
        workspace
            .tabs
            .iter()
            .any(|tab| tab.agents.iter().any(|agent| agent.id == agent_id))
    })?;
    previews_in_workspace(agent_id, owner, cx)
}

fn previews_in_workspace(
    agent_id: &str,
    owner: &gentle_core::remote::protocol::Workspace,
    cx: &App,
) -> Option<Vec<String>> {
    windows(cx).into_iter().find_map(|handle| {
        handle
            .read::<Root, _, _>(cx, |root, cx| {
                let workspace = workspace(root.read(cx))?;
                let workspace = workspace.read(cx);
                let session = workspace.remote_session(agent_id)?.read(cx);
                let mut printed = session
                    .previews()
                    .map(|(order, url)| (order, url.to_owned()))
                    .collect::<Vec<_>>();
                for terminal in owner.tabs.iter().flat_map(|tab| &tab.terminals) {
                    if let Some((_, pane)) = workspace.remote_terminal(&terminal.id, cx) {
                        printed.extend(pane.read(cx).preview_urls());
                    }
                }
                printed.sort_unstable_by_key(|(order, _)| *order);
                let mut urls = Vec::new();
                for (_, url) in printed {
                    previews::remember(&mut urls, &url);
                }
                Some(urls)
            })
            .ok()
            .flatten()
    })
}

/// Stops the proxy once its origin is no longer listed by any agent.
fn retain_previews(proxies: &Previews, agents: &Agents, cx: &App) {
    let live = agents
        .workspaces
        .iter()
        .flat_map(|workspace| {
            workspace
                .tabs
                .iter()
                .flat_map(|tab| &tab.agents)
                .filter_map(|agent| previews_in_workspace(&agent.id, workspace, cx))
        })
        .flatten()
        .filter_map(|url| Origin::parse(&url))
        .collect();
    proxies.retain(live);
}

fn files(ask: InventoryAsk, shared: Arc<Shared>, cx: &App) {
    let (InventoryOp::ListDir { agent_id, .. } | InventoryOp::ReadFile { agent_id, .. }) = &ask.op
    else {
        unreachable!("only file tree requests are dispatched here")
    };
    let Some(cwd) = agent_cwd(agent_id, cx) else {
        let _ = ask.answer.send(no_agent(agent_id));
        return;
    };
    if !ask.begin_scan() {
        return;
    }
    cx.background_executor()
        .spawn(async move {
            let reply = match &ask.op {
                InventoryOp::ListDir { path, .. } => super::folders::list(&cwd, path),
                InventoryOp::ReadFile { path, .. } => super::folders::read(&cwd, path),
                _ => unreachable!(),
            };
            if ask.is_current(&shared) {
                let _ = ask.answer.send(reply);
            }
        })
        .detach();
}

fn pal_unavailable() -> InventoryReply {
    InventoryReply::Error(
        ErrorCode::NotReady,
        "The desktop Pal library is unavailable".into(),
    )
}

fn select_pal(id: &str, cx: &mut App) -> InventoryReply {
    if !cx.has_global::<pets::Pets>() {
        return pal_unavailable();
    }
    if !pets::packages(cx)
        .iter()
        .any(|package| package.manifest.id == id)
    {
        return InventoryReply::Error(ErrorCode::NotFound, format!("No Pal {id}"));
    }
    pets::select(id, cx);
    InventoryReply::PalSelected(id.to_owned())
}

fn read_pal_library(ask: InventoryAsk, shared: Arc<Shared>, cx: &App) {
    if !cx.has_global::<pets::Pets>() {
        let _ = ask.answer.send(pal_unavailable());
        return;
    }
    let packages = pets::packages(cx);
    let selected = pets::settings(cx)
        .pick(packages)
        .map(|p| p.manifest.id.clone());
    let packages = packages.to_vec();
    if !ask.begin_scan() {
        return;
    }
    cx.background_executor()
        .spawn(async move {
            let reply = match &ask.op {
                InventoryOp::ListPals(cursor) => pal_page(*cursor, selected, &packages),
                InventoryOp::CatalogSprite(hash) => {
                    InventoryReply::CatalogSprite(packages.iter().find_map(|package| {
                        if !pal::catalog_id(&package.manifest.id) {
                            return None;
                        }
                        let sprite = PalSprite::new(sprite_file(package).ok()?);
                        (sprite.hash == *hash && pets::valid_preview_atlas(package, &sprite.bytes))
                            .then_some(sprite)
                    }))
                }
                _ => unreachable!(),
            };
            if ask.is_current(&shared) {
                let _ = ask.answer.send(reply);
            }
        })
        .detach();
}

/// The phone reads cached package entries, so check the current target and
/// the opened file before reading any bytes.
fn sprite_file(package: &PetPackage) -> io::Result<Cow<'static, [u8]>> {
    let bytes = match &package.location {
        PetLocation::Builtin(files) => Cow::Borrowed(files.spritesheet),
        PetLocation::Imported(dir) | PetLocation::Codex(dir) => {
            let outside = || io::Error::other("the spritesheet is outside its package");
            if !dir.symlink_metadata()?.is_dir() {
                return Err(outside());
            }
            let root = dir.canonicalize()?;
            let target = root
                .join(&package.manifest.spritesheet_path)
                .canonicalize()?;
            if !target.starts_with(&root) {
                return Err(outside());
            }
            let file = open_without_following_leaf(&target)?;
            if opened_path(&file)? != target
                || !dir.symlink_metadata()?.is_dir()
                || dir.canonicalize()? != root
            {
                return Err(outside());
            }
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("the spritesheet is not a regular file"));
            }
            let mut bytes = Vec::new();
            file.take(pal::MAX_SPRITE_BYTES + 1)
                .read_to_end(&mut bytes)?;
            Cow::Owned(bytes)
        }
    };
    if bytes.len() as u64 > pal::MAX_SPRITE_BYTES {
        return Err(io::Error::other(format!(
            "the spritesheet is over {} bytes",
            pal::MAX_SPRITE_BYTES
        )));
    }
    Ok(bytes)
}

fn pal_page(
    cursor: Option<usize>,
    selected: Option<String>,
    packages: &[PetPackage],
) -> InventoryReply {
    if cursor.is_some_and(|offset| offset >= packages.len()) {
        return InventoryReply::Error(ErrorCode::BadRequest, "Invalid Pal catalog cursor".into());
    }
    let mut truncated = selected.as_ref().is_some_and(|id| !pal::catalog_id(id));
    let selected_id = selected.filter(|id| pal::catalog_id(id));
    let mut pals = Vec::new();
    let mut next_cursor = None;
    for (index, package) in packages.iter().enumerate().skip(cursor.unwrap_or(0)) {
        let manifest = &package.manifest;
        if !pal::catalog_id(&manifest.id) {
            truncated = true;
            continue;
        }
        if pals.len() == 50 {
            next_cursor = Some(index.to_string());
            break;
        }
        let name = &manifest.display_name;
        let end = name.floor_char_boundary(512);
        truncated |= end < name.len();
        let preview = sprite_file(package).ok().and_then(|bytes| {
            pets::valid_preview_atlas(package, &bytes)
                .then(|| pal::Preview::new(PalSprite::new(bytes).hash, manifest.version))
        });
        pals.push(pal::Choice {
            id: manifest.id.clone(),
            name: name[..end].to_owned(),
            preview,
        });
    }
    InventoryReply::PalCatalog(pal::Catalog {
        pals,
        selected_id,
        next_cursor,
        truncated,
    })
}

/// `engram_*`: the Memory screen's reads and Sync for the agent's folder,
/// off the GUI thread (Engram's API and `engram sync` can take a while).
fn engram(ask: InventoryAsk, shared: Arc<Shared>, cx: &App) {
    let InventoryOp::Engram { agent_id, .. } = &ask.op else {
        unreachable!("only Engram requests are dispatched here")
    };
    let Some(cwd) = agent_cwd(agent_id, cx) else {
        let _ = ask.answer.send(no_agent(agent_id));
        return;
    };
    if !ask.begin_scan() {
        return;
    }
    cx.background_executor()
        .spawn(async move {
            use crate::features::memory::remote;
            let InventoryOp::Engram { op, .. } = &ask.op else {
                unreachable!()
            };
            fn value(result: &impl serde::Serialize) -> serde_json::Value {
                serde_json::to_value(result).expect("Engram results serialize")
            }
            let reply = match op {
                EngramOp::Memories(query) => match remote::memories(&cwd, query) {
                    Ok(memories) => InventoryReply::Engram(value(&memories)),
                    Err(error) => {
                        InventoryReply::Error(ErrorCode::NotReady, error.render().to_string())
                    }
                },
                EngramOp::Memory(id) => match remote::memory(*id) {
                    Some(memory) => InventoryReply::Engram(value(&memory)),
                    None => InventoryReply::Error(ErrorCode::NotFound, format!("No memory {id}")),
                },
                EngramOp::Sync => InventoryReply::Engram(value(&remote::sync(&cwd))),
                EngramOp::Unignore => InventoryReply::Engram(value(&remote::unignore(&cwd))),
            };
            if ask.is_current(&shared) {
                let _ = ask.answer.send(reply);
            }
        })
        .detach();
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

pub(super) fn agent_session(
    agent_id: &str,
    cx: &App,
) -> Option<(AnyWindowHandle, gpui_kit::Entity<SessionView>)> {
    windows(cx).into_iter().find_map(|handle| {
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
    })
}

fn no_agent(agent_id: &str) -> InventoryReply {
    InventoryReply::Error(ErrorCode::NotFound, format!("No agent {agent_id}"))
}

fn prompted(sent: Result<(), (ErrorCode, String)>) -> InventoryReply {
    match sent {
        Ok(()) => InventoryReply::Done,
        Err((code, message)) => InventoryReply::Error(code, message),
    }
}

fn control(method: Method, answer: std::sync::mpsc::Sender<InventoryReply>, cx: &mut App) {
    let agent_id = match &method {
        Method::Prompt { agent_id, .. }
        | Method::Stop { agent_id }
        | Method::Answer { agent_id, .. }
        | Method::SetPermissionMode { agent_id, .. }
        | Method::SetModel { agent_id, .. }
        | Method::SetThinkingLevel { agent_id, .. }
        | Method::Compact { agent_id }
        | Method::SwitchAccount { agent_id, .. }
        | Method::AccountUsage { agent_id, .. }
        | Method::SetReviewMode { agent_id, .. }
        | Method::ConfirmReviewMode { agent_id, .. }
        | Method::GetJobOutput { agent_id, .. }
        | Method::GetSubagentActivity { agent_id, .. }
        | Method::CancelJob { agent_id, .. } => agent_id,
        _ => unreachable!("only agent control methods are dispatched here"),
    };
    let Some((handle, session)) = agent_session(agent_id, cx) else {
        let _ = answer.send(no_agent(agent_id));
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        session.update(cx, |session, cx| {
            let reply = match method {
                Method::GetJobOutput { job_id, .. } => {
                    session.remote_job_output(job_id, answer, cx);
                    return;
                }
                Method::GetSubagentActivity { subagent_id, .. } => {
                    session.remote_subagent_activity(subagent_id, answer, cx);
                    return;
                }
                Method::SetPermissionMode { mode, .. } => {
                    session.remote_set_permission_mode(mode, answer, cx);
                    return;
                }
                Method::SetModel {
                    model, provider, ..
                } => {
                    session.remote_set_model(&model, provider.as_deref(), answer, cx);
                    return;
                }
                Method::SetThinkingLevel { level, .. } => {
                    session.remote_set_thinking_level(level, answer, cx);
                    return;
                }
                Method::Compact { .. } => session.remote_compact(cx),
                Method::CancelJob { job_id, .. } => session.remote_cancel_job(job_id, cx),
                Method::SwitchAccount { name, .. } => {
                    session.remote_switch_account(&name, answer, cx);
                    return;
                }
                Method::AccountUsage { name, .. } => {
                    session.remote_account_usage(name.as_deref(), answer, cx);
                    return;
                }
                Method::SetReviewMode { enabled, scope, .. } => {
                    session.remote_set_review_mode(enabled, scope, answer, cx);
                    return;
                }
                Method::ConfirmReviewMode { token, .. } => {
                    session.remote_confirm_review_mode(&token, answer, cx);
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
                Method::Prompt { text, .. } => {
                    prompted(session.remote_prompt(text, Vec::new(), &[], cx))
                }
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

fn workspace_folder(id: &str, cx: &App) -> Option<(AnyWindowHandle, PathBuf)> {
    windows(cx).into_iter().find_map(|handle| {
        handle
            .read::<Root, _, _>(cx, |root, cx| {
                let folder = workspace(root.read(cx))?
                    .read(cx)
                    .remote_workspace_root(id)?;
                Some((handle, folder.to_owned()))
            })
            .ok()
            .flatten()
    })
}

fn open_session_files(cx: &App) -> Vec<(String, PathBuf)> {
    windows(cx)
        .into_iter()
        .filter_map(|handle| {
            handle
                .read::<Root, _, _>(cx, |root, cx| {
                    Some(
                        workspace(root.read(cx))?
                            .read(cx)
                            .remote_open_files(handle.window_id().as_u64(), cx),
                    )
                })
                .ok()
                .flatten()
        })
        .flatten()
        .collect()
}

fn project_sessions(agent_home: &Path, folder: &Path) -> Vec<SessionSummary> {
    let mut rows = discovery::list_sessions(agent_home, folder, Scope::Project);
    // Per-project directory names flatten punctuation and can collide. The
    // summary leaves cwd empty for a missing or non-string header field.
    rows.retain(|row| !row.cwd.as_os_str().is_empty() && discovery::same_file(folder, &row.cwd));
    rows
}

fn session_page(
    rows: &[SessionSummary],
    cursor: Option<&str>,
    open: &[(String, PathBuf)],
) -> InventoryReply {
    let Ok((range, next_cursor)) = sessions::session_page(cursor, rows.len()) else {
        return InventoryReply::Error(ErrorCode::BadRequest, "Invalid session cursor".into());
    };
    InventoryReply::Sessions(Sessions {
        sessions: rows[range]
            .iter()
            .map(|row| Session {
                id: row.id.clone(),
                title: row.title(),
                modified: sessions::iso_modified(row.modified_ms),
                message_count: (!row.truncated).then_some(row.message_count as u64),
                tab_id: sessions::open_tab(&row.path, open, discovery::same_file)
                    .map(str::to_owned),
            })
            .collect(),
        next_cursor,
    })
}

fn no_workspace(id: &str) -> InventoryReply {
    InventoryReply::Error(ErrorCode::NotFound, format!("No workspace {id}"))
}

fn history(ask: InventoryAsk, shared: Arc<Shared>, cx: &mut App) {
    let (workspace_id, listing) = match &ask.op {
        InventoryOp::ListSessions {
            workspace_id,
            cursor,
        } => (workspace_id, Some(cursor)),
        InventoryOp::ResumeSession { workspace_id, .. } => (workspace_id, None),
        _ => unreachable!("only history requests are dispatched here"),
    };
    let Some((_, folder)) = workspace_folder(workspace_id, cx) else {
        let _ = ask.answer.send(no_workspace(workspace_id));
        return;
    };
    let executor = cx.background_executor().clone();
    if let Some(cursor) = listing {
        let cursor = cursor.clone();
        let open = open_session_files(cx);
        if !ask.is_current(&shared) || !ask.begin_scan() {
            return;
        }
        executor
            .spawn(async move {
                let rows = project_sessions(&pi_rpc::resolve_homes().agent, &folder);
                let reply = session_page(&rows, cursor.as_deref(), &open);
                if ask.is_current(&shared) {
                    let _ = ask.answer.send(reply);
                }
            })
            .detach();
    } else if ask.is_current(&shared) && ask.begin_scan() {
        let scan = executor.spawn(async move {
            let InventoryOp::ResumeSession { session_id, .. } = &ask.op else {
                unreachable!()
            };
            let path = project_sessions(&pi_rpc::resolve_homes().agent, &folder)
                .into_iter()
                .find(|row| row.id == *session_id)
                .map(|row| row.path);
            ask.await_ui();
            (ask, folder, path)
        });
        cx.spawn(async move |cx| {
            let (ask, folder, path) = scan.await;
            cx.update(|cx| finish_resume(ask, &shared, &folder, path, cx));
        })
        .detach();
    }
}

fn finish_resume(
    ask: InventoryAsk,
    shared: &Shared,
    folder: &Path,
    path: Option<PathBuf>,
    cx: &mut App,
) {
    if !ask.is_current(shared) {
        return;
    }
    let InventoryOp::ResumeSession {
        workspace_id,
        session_id,
    } = &ask.op
    else {
        unreachable!()
    };
    let Some((handle, _)) = workspace_folder(workspace_id, cx).filter(|(_, root)| root == folder)
    else {
        let _ = ask.answer.send(no_workspace(workspace_id));
        return;
    };
    let Some(path) = path else {
        let _ = ask.answer.send(InventoryReply::Error(
            ErrorCode::NotFound,
            format!("No session {session_id}"),
        ));
        return;
    };
    // Re-read the open tabs on GPUI: the desktop (or another phone) may have
    // opened the file during the scan. Check and insert in a single update.
    let open = open_session_files(cx);
    let tab = sessions::open_tab(&path, &open, discovery::same_file);
    if !ask.is_current(shared) {
        return;
    }
    let reply = if let Some(tab_id) = tab {
        match start_tab(tab_id, cx) {
            InventoryReply::Started(started) => InventoryReply::Resumed(Resumed {
                tab_id: tab_id.to_owned(),
                agent_ids: started.agent_ids,
            }),
            error => error,
        }
    } else {
        let resumed = handle
            .update(cx, |root, window, cx| {
                let workspace = workspace(root.downcast::<Root>().ok()?.read(cx))?;
                workspace
                    .update(cx, |workspace, cx| {
                        workspace.resume_remote_tab(workspace_id, path, window, cx)
                    })
                    .ok()
            })
            .ok()
            .flatten();
        resumed.map_or_else(|| no_workspace(workspace_id), InventoryReply::Resumed)
    };
    let _ = ask.answer.send(reply);
}

/// A new agent tab in the workspace, as the desktop's New Tab opens one.
fn new_session(workspace_id: &str, cx: &mut App) -> InventoryReply {
    for handle in windows(cx) {
        let opened = handle.update(cx, |root, window, cx| {
            let workspace = workspace(root.downcast::<Root>().ok()?.read(cx))?;
            workspace
                .update(cx, |workspace, cx| {
                    workspace.new_remote_tab(workspace_id, window, cx)
                })
                .ok()
        });
        if let Ok(Some(opened)) = opened {
            return InventoryReply::Resumed(opened);
        }
    }
    no_workspace(workspace_id)
}

/// Close the tab as the desktop's own close does, once confirmed.
fn close_session(id: &str, cx: &mut App) -> InventoryReply {
    for handle in windows(cx) {
        let result = handle.update(cx, |root, window, cx| {
            let root = root.downcast::<Root>().ok()?;
            let workspace = workspace(root.read(cx))?;
            Some(workspace.update(cx, |workspace, cx| {
                workspace.close_remote_tab(id, window, cx)
            }))
        });
        match result {
            Ok(Some(Ok(()))) => return InventoryReply::Done,
            Ok(Some(Err(ErrorCode::NotReady))) => {
                return InventoryReply::Error(
                    ErrorCode::NotReady,
                    "This tab has unsaved changes on the desktop; close it there".into(),
                );
            }
            _ => {}
        }
    }
    InventoryReply::Error(ErrorCode::NotFound, format!("No tab {id}"))
}

fn group_target<T>(
    id: &str,
    cx: &App,
    lookup: impl Fn(&Workspace, &str) -> Option<T>,
) -> Option<(AnyWindowHandle, T)> {
    windows(cx).into_iter().find_map(|handle| {
        handle
            .read::<Root, _, _>(cx, |root, cx| {
                let entity = workspace(root.read(cx))?;
                Some((handle, lookup(entity.read(cx), id)?))
            })
            .ok()
            .flatten()
    })
}

fn edit_group_window(
    handle: AnyWindowHandle,
    cx: &mut App,
    edit: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> InventoryReply,
) -> InventoryReply {
    handle
        .update(cx, |root, window, cx| {
            let entity = workspace(root.downcast::<Root>().ok()?.read(cx))?;
            entity.update(cx, |workspace, cx| {
                workspace
                    .remote_groups_ready()
                    .then(|| edit(workspace, window, cx))
            })
        })
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            InventoryReply::Error(
                ErrorCode::NotReady,
                "The workspace window is not ready".into(),
            )
        })
}

fn workspace_group(method: WorkspaceGroupMethod, cx: &mut App) -> InventoryReply {
    let bad_badge = |message: &str| InventoryReply::Error(ErrorCode::BadRequest, message.into());
    let no_group = |id: &str| InventoryReply::Error(ErrorCode::NotFound, format!("No group {id}"));
    match method {
        WorkspaceGroupMethod::Create {
            workspace_id,
            name,
            badge,
        } => {
            let badge = match BadgePatch::try_from(badge) {
                Ok(patch) => patch.apply(Default::default()),
                Err(message) => return bad_badge(message),
            };
            let Some((handle, index)) =
                group_target(&workspace_id, cx, Workspace::remote_space_index)
            else {
                return no_workspace(&workspace_id);
            };
            edit_group_window(handle, cx, |workspace, _, cx| {
                match workspace.create_remote_workspace_group(index, &name, badge, cx) {
                    Some(id) => InventoryReply::GroupCreated(id),
                    None => InventoryReply::Error(
                        ErrorCode::NotReady,
                        "Could not allocate a workspace group id".into(),
                    ),
                }
            })
        }
        WorkspaceGroupMethod::Update {
            group_id,
            name,
            badge,
        } => {
            let patch = match BadgePatch::try_from(badge) {
                Ok(patch) => patch,
                Err(message) => return bad_badge(message),
            };
            let Some((handle, id)) = group_target(&group_id, cx, Workspace::remote_group_local_id)
            else {
                return no_group(&group_id);
            };
            edit_group_window(handle, cx, |workspace, _, cx| {
                if let Some(name) = name {
                    workspace.rename_workspace_group(id, &name, cx);
                }
                workspace.patch_workspace_group_badge(id, patch, cx);
                InventoryReply::Done
            })
        }
        WorkspaceGroupMethod::Delete { group_id } => {
            let Some((handle, id)) = group_target(&group_id, cx, Workspace::remote_group_local_id)
            else {
                return no_group(&group_id);
            };
            edit_group_window(handle, cx, |workspace, window, cx| {
                workspace.delete_workspace_group(id, window, cx);
                InventoryReply::Done
            })
        }
        WorkspaceGroupMethod::Move {
            workspace_id,
            group_id,
        } => {
            let Some((handle, index)) =
                group_target(&workspace_id, cx, Workspace::remote_space_index)
            else {
                return no_workspace(&workspace_id);
            };
            let group = if let Some(group_id) = group_id {
                let Some((owner, id)) =
                    group_target(&group_id, cx, Workspace::remote_group_local_id)
                else {
                    return no_group(&group_id);
                };
                if owner != handle {
                    return InventoryReply::Error(
                        ErrorCode::BadRequest,
                        "A workspace can only join a group in its own window".into(),
                    );
                }
                Some(id)
            } else {
                None
            };
            edit_group_window(handle, cx, |workspace, _, cx| {
                workspace.set_workspace_group(index, group, cx);
                InventoryReply::Done
            })
        }
    }
}

/// The Usage screen's data, read through the agent that screen would use in
/// the desktop's active window (else its first one).
fn usage(ask: InventoryAsk, shared: Arc<Shared>, cx: &mut App) {
    let InventoryOp::Usage { range, refresh } = ask.op else {
        unreachable!("only usage requests are dispatched here")
    };
    let handle = cx
        .active_window()
        .filter(|active| windows(cx).contains(active))
        .or_else(|| windows(cx).into_iter().next());
    let session = handle.and_then(|handle| {
        handle
            .update(cx, |root, window, cx| {
                let workspace = workspace(root.downcast::<Root>().ok()?.read(cx))?;
                workspace.update(cx, |workspace, cx| {
                    workspace.remote_usage_session(window, cx)
                })
            })
            .ok()
            .flatten()
    });
    if !ask.begin_scan() {
        return;
    }
    cx.spawn(async move |cx| {
        let report = crate::features::usage::remote_report(session, range, refresh, cx).await;
        if ask.is_current(&shared) {
            let _ = ask.answer.send(InventoryReply::Usage(Box::new(report)));
        }
    })
    .detach();
}

/// `get_profiles` and `profile_action`: the agent's Profiles screen, run
/// on its window without being shown.
fn profiles(ask: InventoryAsk, shared: Arc<Shared>, cx: &mut App) {
    let InventoryOp::Profiles { agent_id, action } = &ask.op else {
        unreachable!("only profile requests are dispatched here")
    };
    let Some((handle, session)) = agent_session(agent_id, cx) else {
        let _ = ask.answer.send(no_agent(agent_id));
        return;
    };
    let action = action.clone();
    let task = handle.update(cx, |root, window, cx| {
        let overlay = root
            .downcast::<Root>()
            .ok()
            .and_then(|root| workspace(root.read(cx)))
            .and_then(|workspace| workspace.read(cx).profiles_overlay());
        crate::features::profiles::remote_request(session, overlay, action, window, cx)
    });
    let Ok(task) = task else {
        let _ = ask.answer.send(InventoryReply::Error(
            ErrorCode::NotReady,
            "The agent isn't ready".into(),
        ));
        return;
    };
    if !ask.begin_scan() {
        return;
    }
    cx.spawn(async move |_| {
        let reply = match task.await {
            Ok(RemoteReply::State(state)) => InventoryReply::Profiles(state),
            Ok(RemoteReply::Done(done)) => InventoryReply::ProfileDone(done),
            Err((code, message)) => InventoryReply::Error(code, message),
        };
        if ask.is_current(&shared) {
            let _ = ask.answer.send(reply);
        }
    })
    .detach();
}

/// How long the shell must be silent before a snapshot, and the longest a
/// busy shell can delay one (well within the request deadline).
const ATTACH_QUIET: Duration = Duration::from_millis(200);
const ATTACH_WAIT: Duration = Duration::from_secs(1);
const ATTACH_POLL: Duration = Duration::from_millis(25);

/// `term_attach`: snapshot once the shell pauses, so the grid holds every
/// byte read so far and the stream continues from a clean point. A shell
/// that never pauses is attached after `ATTACH_WAIT` anyway.
fn attach_when_quiet(ask: InventoryAsk, shared: Arc<Shared>, cx: &mut App) {
    use gentle_core::remote::protocol::TerminalMethod::Attach;
    let InventoryOp::Terminal {
        method: Attach { terminal_id, size },
        request_id,
        ..
    } = &ask.op
    else {
        unreachable!("only terminal attaches are dispatched here")
    };
    let (terminal_id, size, request_id) = (terminal_id.clone(), *size, request_id.clone());
    let view = windows(cx).into_iter().find_map(|handle| {
        handle
            .update(cx, |root, _, cx| {
                let workspace = workspace(root.downcast::<Root>().ok()?.read(cx))?;
                workspace
                    .read(cx)
                    .remote_terminal(&terminal_id, cx)
                    .map(|(_, view)| view)
            })
            .ok()
            .flatten()
    });
    let Some(view) = view else {
        let _ = ask.answer.send(InventoryReply::Error(
            ErrorCode::NotFound,
            format!("No terminal {terminal_id}"),
        ));
        return;
    };
    if !ask.begin_scan() {
        return;
    }
    // Weak: closing the pane while the phone waits ends the shell and the
    // attach, instead of this wait keeping the terminal alive.
    let view = view.downgrade();
    cx.spawn(async move |cx| {
        let started = Instant::now();
        loop {
            if !ask.is_current(&shared) {
                return;
            }
            let give_up = started.elapsed() >= ATTACH_WAIT;
            // Check the silence and attach in one update: no PTY byte can be
            // parsed in between on this thread's turn.
            let attached = view.update(cx, |view, cx| {
                (give_up || view.output_quiet_for() >= ATTACH_QUIET)
                    .then(|| view.remote_attach(size, &request_id, cx))
            });
            match attached {
                Ok(Some((result, feed))) => {
                    let _ = ask
                        .answer
                        .send(InventoryReply::TerminalAttached(result, feed));
                    return;
                }
                Ok(None) => {}
                Err(_) => {
                    let _ = ask.answer.send(InventoryReply::Error(
                        ErrorCode::NotFound,
                        format!("No terminal {terminal_id}"),
                    ));
                    return;
                }
            }
            cx.background_executor().timer(ATTACH_POLL).await;
        }
    })
    .detach();
}

fn terminal(
    method: gentle_core::remote::protocol::TerminalMethod,
    request_id: &str,
    input_size: Option<gentle_core::remote::protocol::TerminalSize>,
    cx: &mut App,
) -> InventoryReply {
    use gentle_core::remote::protocol::{TerminalMethod::*, TerminalOpened};
    if let Open { workspace_id, size } = &method {
        for handle in windows(cx) {
            let opened = handle.update(cx, |root, window, cx| {
                let workspace = workspace(root.downcast::<Root>().ok()?.read(cx))?;
                Some(workspace.update(cx, |workspace, cx| {
                    workspace.open_remote_terminal(workspace_id, *size, window, cx)
                }))
            });
            match opened {
                Ok(Some(Ok(terminal))) => {
                    return InventoryReply::TerminalOpened(TerminalOpened { terminal });
                }
                Ok(Some(Err(ErrorCode::NotReady))) => {
                    return InventoryReply::Error(
                        ErrorCode::NotReady,
                        "Could not start the terminal".into(),
                    );
                }
                _ => {}
            }
        }
        return no_workspace(workspace_id);
    }
    let terminal_id = match &method {
        Attach { terminal_id, .. }
        | Input { terminal_id, .. }
        | Resize { terminal_id, .. }
        | Detach { terminal_id }
        | Close { terminal_id } => terminal_id.clone(),
        Open { .. } => unreachable!(),
    };
    for handle in windows(cx) {
        let result = handle.update(cx, |root, window, cx| {
            let workspace = workspace(root.downcast::<Root>().ok()?.read(cx))?;
            let (pane, view) = workspace.read(cx).remote_terminal(&terminal_id, cx)?;
            Some(match &method {
                Attach { size, .. } => {
                    let (result, feed) =
                        view.update(cx, |view, cx| view.remote_attach(*size, request_id, cx));
                    InventoryReply::TerminalAttached(result, feed)
                }
                Input { data, .. } => {
                    let Some(size) = input_size else {
                        return Some(InventoryReply::Error(
                            ErrorCode::BadRequest,
                            "Attach to the terminal first".into(),
                        ));
                    };
                    view.update(cx, |view, cx| view.remote_input(size, data.clone(), cx));
                    InventoryReply::Done
                }
                Resize { size, .. } => {
                    view.update(cx, |view, cx| view.remote_resize(*size, cx));
                    InventoryReply::Done
                }
                Detach { .. } => InventoryReply::Done,
                Close { .. } => {
                    workspace.update(cx, |workspace, cx| {
                        workspace.close_pane_now(pane, window, cx)
                    });
                    InventoryReply::Done
                }
                Open { .. } => unreachable!(),
            })
        });
        if let Ok(Some(reply)) = result {
            return reply;
        }
    }
    InventoryReply::Error(ErrorCode::NotFound, format!("No terminal {terminal_id}"))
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
                InventoryOp::Terminal {
                    method: gentle_core::remote::protocol::TerminalMethod::Attach { .. },
                    ..
                } => return attach_when_quiet(ask, shared.clone(), cx),
                InventoryOp::Terminal {
                    method,
                    request_id,
                    input_size,
                } => terminal(method, &request_id, input_size, cx),
                InventoryOp::List => InventoryReply::Agents(list(cx)),
                InventoryOp::ListenDialogs => {
                    // Dialog transitions also run on GPUI. There is no await between
                    // reading the live queues and seeding and registering the listener.
                    InventoryReply::Listening(shared.listen_dialogs(list(cx).workspaces))
                }
                InventoryOp::Start(id) => start_tab(&id, cx),
                InventoryOp::Follow(id) => follow(id, cx, &shared),
                InventoryOp::ListSessions { .. } | InventoryOp::ResumeSession { .. } => {
                    return history(ask, shared.clone(), cx);
                }
                InventoryOp::ListDir { .. } | InventoryOp::ReadFile { .. } => {
                    return files(ask, shared.clone(), cx);
                }
                InventoryOp::ListPals(_) | InventoryOp::CatalogSprite(_) => {
                    return read_pal_library(ask, shared.clone(), cx);
                }
                InventoryOp::SelectPal(ref id) => select_pal(id, cx),
                InventoryOp::NewSession { ref workspace_id } => new_session(workspace_id, cx),
                InventoryOp::CloseSession { ref tab_id } => close_session(tab_id, cx),
                InventoryOp::WorkspaceGroup(method) => workspace_group(method, cx),
                InventoryOp::Usage { .. } => return usage(ask, shared.clone(), cx),
                InventoryOp::Profiles { .. } => return profiles(ask, shared.clone(), cx),
                InventoryOp::Engram { .. } => return engram(ask, shared.clone(), cx),
                InventoryOp::Previews { ref agent_id } => {
                    match agent_previews(agent_id, &list(cx), cx) {
                        Some(urls) => InventoryReply::Previews(urls),
                        None => no_agent(agent_id),
                    }
                }
                InventoryOp::TranscriptImage {
                    ref agent_id,
                    ref image,
                } => conversation_image(agent_id, image, cx),
                InventoryOp::GenuiSurfaces {
                    ref agent_id,
                    ref id,
                } => genui_surfaces(agent_id, id.as_deref(), cx),
                InventoryOp::GenuiEvent { .. } => return genui_event(ask, cx),
                InventoryOp::Git { .. } => return super::git::handle(ask, shared.clone(), cx),
                InventoryOp::AgentFolder { ref agent_id } => match agent_cwd(agent_id, cx) {
                    Some(cwd) => InventoryReply::AgentFolder(cwd),
                    None => no_agent(agent_id),
                },
                InventoryOp::Prompt {
                    agent_id,
                    text,
                    images,
                    files,
                } => {
                    let Some((handle, session)) = agent_session(&agent_id, cx) else {
                        let _ = ask.answer.send(no_agent(&agent_id));
                        return;
                    };
                    let _ = handle.update(cx, |_, _, cx| {
                        session.update(cx, |session, cx| {
                            let sent = session.remote_prompt(text, images, &files, cx);
                            let _ = ask.answer.send(prompted(sent));
                        })
                    });
                    return;
                }
            };
            let _ = ask.answer.send(reply);
        });
    }
}

pub(super) async fn watch(cx: &mut AsyncApp, shared: Arc<Shared>) {
    let mut inventory = Inventory::default();
    let mut pal = PalWatch::default();
    loop {
        // Chrome events do not cover every backend or transcript change.
        cx.update(|cx| {
            let agents = list(cx);
            if let Some(server) = cx
                .try_global::<super::Bridge>()
                .and_then(|bridge| bridge.server.as_ref())
            {
                retain_previews(server.previews(), &agents, cx);
            }
            if let Some(Event::AgentsChanged(agents)) = inventory.observe(agents) {
                shared.publish_inventory(agents);
            }
            refresh_transcripts(cx, &shared);
        });
        pal.refresh(cx, &shared).await;
        cx.background_executor().timer(INVENTORY_INTERVAL).await;
    }
}

/// The Pal phones were last given, and its sheet, read once per loaded Pal.
#[derive(Default)]
struct PalWatch {
    sheet: Option<Arc<pets::Sheet>>,
    sprite: Option<Arc<PalSprite>>,
}

impl PalWatch {
    async fn refresh(&mut self, cx: &mut AsyncApp, shared: &Shared) {
        let Some((sheet, pose)) = cx.update(|cx| pets::remote(cx)) else {
            *self = Self::default();
            return shared.publish_pal(None);
        };
        // A new selection, or the same one loaded again: read its sheet.
        if !self
            .sheet
            .as_ref()
            .is_some_and(|known| Arc::ptr_eq(known, &sheet))
        {
            let package = sheet.package().clone();
            self.sprite = cx
                .background_executor()
                .spawn(async move {
                    match sprite_file(&package) {
                        Ok(bytes) => Some(Arc::new(PalSprite::new(bytes))),
                        Err(error) => {
                            eprintln!(
                                "gentle-shell-gpui: could not read the Pal's spritesheet for phones: {error}"
                            );
                            None
                        }
                    }
                })
                .await;
            self.sheet = Some(sheet.clone());
        }
        shared.publish_pal(self.sprite.clone().map(|sprite| {
            let pal = Pal::new(&sheet.package().manifest, sprite.hash.clone(), pose);
            (pal, sprite)
        }));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::remote::FixtureFolder;
    use gentle_core::sessions::session_dir_name;
    use serde_json::json;

    #[test]
    fn history_scans_only_the_requested_folder_newest_first_and_projects_open_files() {
        let dir = FixtureFolder::new("project-history");
        let cwd = dir.join("a-b");
        let collision = dir.join("a/b");
        let other = dir.join("other");
        for folder in [&cwd, &collision, &other] {
            std::fs::create_dir_all(folder).unwrap();
        }
        assert_eq!(session_dir_name(&cwd), session_dir_name(&collision));
        let write = |folder: &Path, id: &str, at: &str, name: Option<&str>| {
            let directory = dir.join("sessions").join(session_dir_name(folder));
            std::fs::create_dir_all(&directory).unwrap();
            let path = directory.join(format!("{id}.jsonl"));
            let header = json!({"type":"session", "id":id, "cwd":folder, "timestamp":at});
            let message =
                json!({"type":"message", "message":{"role":"user", "content":"First message"}});
            let mut lines = format!("{header}\n{message}\n");
            if let Some(name) = name {
                lines.push_str(&format!(
                    "{}\n",
                    json!({"type":"session_info", "name":name})
                ));
            }
            std::fs::write(&path, lines).unwrap();
            path
        };
        let newest = "2024-02-29T23:59:59.456Z";
        let older = "2024-02-29T23:59:58.000Z";
        write(&other, "other", newest, None);
        write(&collision, "collision", newest, None);
        write(&cwd, "old", older, None);
        let open = write(&cwd, "recent", newest, Some("My conversation"));
        let parent = open.parent().unwrap();
        let alias = parent
            .join("..")
            .join(parent.file_name().unwrap())
            .join(open.file_name().unwrap());
        assert_ne!(open, alias);
        let mut rows = project_sessions(&dir, &cwd);
        rows[1].truncated = true;
        let InventoryReply::Sessions(page) =
            session_page(&rows, None, &[("open-tab".into(), alias)])
        else {
            panic!("expected the first session page");
        };
        assert_eq!(
            serde_json::to_value(page).unwrap(),
            json!({"sessions":[
                {"id":"recent","title":"My conversation","modified":newest,"messageCount":1,"tabId":"open-tab"},
                {"id":"old","title":"First message","modified":older}
            ]})
        );
    }

    #[test]
    fn ambiguous_bucket_requires_a_matching_cwd() {
        let dir = FixtureFolder::new("ambiguous-bucket");
        let first = dir.join("a-b");
        let second = dir.join("a/b");
        assert_eq!(session_dir_name(&first), session_dir_name(&second));
        let bucket = dir.join("sessions").join(session_dir_name(&first));
        std::fs::create_dir_all(&bucket).unwrap();
        let files = [
            ("absent", json!({"type":"session","id":"absent"})),
            ("empty", json!({"type":"session","id":"empty","cwd":""})),
            (
                "non-string",
                json!({"type":"session","id":"non-string","cwd":77}),
            ),
        ]
        .map(|(id, header)| {
            let path = bucket.join(format!("{id}.jsonl"));
            let bytes = format!("{header}\n").into_bytes();
            std::fs::write(&path, &bytes).unwrap();
            (path, bytes)
        });
        for folder in [first, second] {
            // The same project scan supplies the list and the resume lookup.
            let rows = project_sessions(&dir, &folder);
            assert!(
                rows.is_empty(),
                "unexpected sessions in {folder:?}: {rows:?}"
            );
        }
        for (path, bytes) in files {
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
    }

    #[gpui::test]
    fn a_followed_session_projects_its_actual_helper_job_and_todo_feeds(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::features::remote::Bridge;
        use crate::features::workspace::with_remote_test_workspace;
        use gentle_core::remote::subscription::Subscription;
        use pi_rpc::{Incoming, UiMethod, UiRequest};
        use std::time::Instant;

        let dir = FixtureFolder::new("remote-activity");
        let root = dir.join("missing-cwd");
        let shared = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
            Bridge::new(cx).shared.clone()
        });
        let session = std::rc::Rc::new(std::cell::RefCell::new(None));
        let selected = session.clone();
        with_remote_test_workspace(cx, root.clone(), vec![], move |workspace, window, cx| {
            let scope = window.window_handle().window_id().as_u64();
            let owner = &workspace.remote_workspaces(scope, cx)[1];
            let started = workspace
                .resume_remote_tab(&owner.id, root.join("unused.jsonl"), window, cx)
                .unwrap();
            let id = &started.agent_ids[0];
            let agent = workspace.remote_session(id).unwrap().clone();
            *selected.borrow_mut() = Some((id.clone(), agent, window.window_handle()));
        });
        let (id, agent, handle) = session.borrow_mut().take().unwrap();
        cx.update(|cx| {
            let InventoryReply::Following { transcript, .. } = follow(id.clone(), cx, &shared) else {
                panic!("expected a followed session");
            };
            let mut phone = Subscription::default();
            let read = |phone: &mut Subscription| {
                let frame = phone.observe(&id, lock(&transcript).clone(), Instant::now(), false).unwrap();
                serde_json::from_str::<serde_json::Value>(&frame.text).unwrap()
            };
            let first = read(&mut phone);
            assert_eq!(first["data"]["activity"], json!({"subagents":[],"jobs":[],"todos":[]}));
            // The tab's folder is missing, so not a repository.
            assert_eq!(first["data"]["git"], json!({"branch":null,"changes":[]}));
            // No backend yet: no model, no context ring, no plan windows.
            assert_eq!(first["data"]["composer"], json!({"models":[],"model":null,"compacting":false}));
            // No accounts feed and no review switch: both absent.
            assert!(first["data"].get("accounts").is_none() && first["data"].get("review").is_none());
            handle.update(cx, |_, window, cx| {
                agent.update(cx, |view, cx| view.receive_for_test(vec![
                    Incoming::Ui(UiRequest {
                        id:"widget".into(), timeout:None,
                        method: UiMethod::SetWidget {
                            key:"gentle-agents".into(), placement:None,
                            lines:Some(vec![json!({
                                "schema":"gentle-agents.activity/v1",
                                "tasks":[{"summary":{"id":"helper-1","agent":"reviewer","status":"completed",
                                    "startedAt":100,"endedAt":142,"lastStep":"completed"}}],
                            }).to_string()]),
                        },
                    }),
                    Incoming::Ui(UiRequest {
                        id:"accounts".into(), timeout:None,
                        method: UiMethod::SetWidget {
                            key: gentle_core::codex_accounts::WIDGET_KEY.into(), placement:None,
                            lines:Some(vec![json!({"v":1,"active":"Work","accounts":[
                                {"name":"Work","active":true,"binding":null,"quota":"5h 68% left"},
                            ]}).to_string()]),
                        },
                    }),
                    Incoming::Event(json!({"type":"tool_execution_end","toolName":"bash_background","toolCallId":"job-call",
                        "result":{"details":{"gentleJobs":{"jobId":"job-1","label":"cargo test","status":"running"}}}})),
                    Incoming::Event(json!({"type":"tool_execution_end","toolName":"todo","toolCallId":"todo-call",
                        "result":{"details":{"gentleTodo":{"tasks":[{"id":7,"title":"Run tests","status":"pending"}]}}}})),
                ], window, cx));
            }).unwrap();
            refresh_transcripts(cx, &shared);
            let refreshed = read(&mut phone);
            assert_eq!(refreshed["event"], "patch");
            assert_eq!(refreshed["data"]["activity"], json!({
                "subagents":[{"id":"helper-1","name":"reviewer","status":"completed","lastStep":"completed","elapsedMs":42}],
                "jobs":[{"id":"job-1","label":"cargo test","status":"running"}],
                "todos":[{"id":7,"title":"Run tests","status":"pending"}],
            }));
            assert_eq!(refreshed["data"]["accounts"], json!({"active":"Work","accounts":[
                {"name":"Work","active":true,"usage":"5h 68% left"},
            ]}));
            assert!(refreshed["data"].get("review").is_none());
        });
    }

    fn preview_workspace(cx: &mut gpui::TestAppContext, root: PathBuf) {
        use crate::features::terminal::TestPty;
        use crate::features::workspace::with_remote_test_workspace;
        use gentle_core::remote::protocol::TerminalSize;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
            cx.set_global(TestPty);
        });
        with_remote_test_workspace(cx, root.clone(), vec![], move |workspace, window, cx| {
            let scope = window.window_handle().window_id().as_u64();
            let spaces = workspace.remote_workspaces(scope, cx);
            for i in [0, 1, 1] {
                workspace
                    .resume_remote_tab(&spaces[i].id, root.join("unused.jsonl"), window, cx)
                    .unwrap();
            }
            workspace
                .open_remote_terminal(
                    &spaces[1].id,
                    TerminalSize { cols: 80, rows: 24 },
                    window,
                    cx,
                )
                .unwrap();
        });
    }

    fn listed_previews(agent: &str, cx: &App) -> gentle_core::remote::previews::Previews {
        previews::list(&agent_previews(agent, &list(cx), cx).unwrap())
    }

    fn assert_previews(agent: &str, urls: &[&str], cx: &App) {
        use gentle_core::remote::previews::Preview;
        let expected = urls
            .iter()
            .map(|url| Preview {
                id: Origin::parse(url).unwrap().id(),
                url: (*url).to_owned(),
            })
            .collect::<Vec<_>>();
        assert_eq!(listed_previews(agent, cx).previews, expected);
    }

    fn print_in_terminal(terminal_id: &str, bytes: &[u8], cx: &App) {
        let handle = windows(cx)[0];
        handle
            .read::<Root, _, _>(cx, |root, cx| {
                let workspace = workspace(root.read(cx)).unwrap();
                let (_, terminal) = workspace.read(cx).remote_terminal(terminal_id, cx).unwrap();
                terminal.read(cx).receive_pty_for_test(bytes);
            })
            .unwrap();
    }

    #[gpui::test]
    fn terminal_previews_are_listed_across_tabs_only_in_their_workspace(
        cx: &mut gpui::TestAppContext,
    ) {
        use gentle_core::remote::protocol::TerminalMethod;

        let dir = FixtureFolder::new("terminal-previews");
        preview_workspace(cx, dir.join("missing-cwd"));
        cx.update(|cx| {
            let agents = list(cx);
            let other = &agents.workspaces[0].tabs[0].agents[0].id;
            let same = &agents.workspaces[1].tabs;
            let first = &same[0].agents[0].id;
            let second = &same[1].agents[0].id;
            let term = &same[2].terminals[0].id;
            print_in_terminal(
                term,
                b"https://localhost:5173/ http://example.com:5173/\r\n",
                cx,
            );
            print_in_terminal(term, b"\x1b]2;title http://localhost:5173/\x1b", cx);
            print_in_terminal(term, b"\\\r\n", cx);
            let oversized = format!("http://localhost:5173/{}\r\n", "x".repeat(8192));
            print_in_terminal(term, oversized.as_bytes(), cx);
            for agent in [other, first, second] {
                assert_previews(agent, &[], cx);
            }
            print_in_terminal(term, b"Local: http://localhost:5173/\r\n", cx);
            assert_previews(first, &["http://localhost:5173/"], cx);
            assert_previews(second, &["http://localhost:5173/"], cx);
            // These workspaces have the same root; only their IDs distinguish them.
            assert_previews(other, &[], cx);

            // An actual proxy stays at the same address while the pane lists it.
            let upstream = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", upstream.local_addr().unwrap());
            let origin = Origin::parse(&url).unwrap();
            print_in_terminal(term, format!("{url}\r\n").as_bytes(), cx);
            let proxies = Previews::new(std::net::Ipv4Addr::LOCALHOST.into(), Default::default());
            retain_previews(&proxies, &list(cx), cx);
            let first_open = proxies.open(&origin, "/").unwrap();
            retain_previews(&proxies, &list(cx), cx);
            let next_open = proxies.open(&origin, "/").unwrap();
            assert_eq!(first_open.split('/').nth(2), next_open.split('/').nth(2));
            let pending = proxies.begin_open();

            assert!(matches!(
                terminal(
                    TerminalMethod::Close {
                        terminal_id: term.clone()
                    },
                    "close",
                    None,
                    cx
                ),
                InventoryReply::Done
            ));
            for agent in [other, first, second] {
                assert_previews(agent, &[], cx);
            }
            retain_previews(&proxies, &list(cx), cx);
            assert_eq!(
                pending.open(&origin, "/"),
                Err((
                    ErrorCode::NotReady,
                    "The preview is no longer available".into()
                ))
            );
        });
    }

    #[gpui::test]
    fn terminal_preview_does_not_wait_for_a_newline(cx: &mut gpui::TestAppContext) {
        let dir = FixtureFolder::new("terminal-preview-no-newline");
        preview_workspace(cx, dir.join("missing-cwd"));
        cx.update(|cx| {
            let agents = list(cx);
            let tabs = &agents.workspaces[1].tabs;
            let agent = &tabs[0].agents[0].id;
            let term = &tabs[2].terminals[0].id;
            print_in_terminal(term, b"http://localhost:5173/", cx);
            assert_previews(agent, &["http://localhost:5173/"], cx);
            print_in_terminal(term, b"canvas", cx);
            assert_previews(agent, &["http://localhost:5173/canvas"], cx);

            print_in_terminal(term, b" http://localhost:30", cx);
            assert_previews(
                agent,
                &["http://localhost:30", "http://localhost:5173/canvas"],
                cx,
            );
            print_in_terminal(term, b"00/", cx);
            assert_previews(
                agent,
                &["http://localhost:3000/", "http://localhost:5173/canvas"],
                cx,
            );
        });
    }

    #[gpui::test]
    fn terminal_previews_merge_with_agent_output_by_recency(cx: &mut gpui::TestAppContext) {
        use pi_rpc::Incoming;

        let dir = FixtureFolder::new("merged-previews");
        preview_workspace(cx, dir.join("missing-cwd"));
        cx.update(|cx| {
            let agents = list(cx);
            let tabs = &agents.workspaces[1].tabs;
            let agent = &tabs[0].agents[0].id;
            let other_agent = &tabs[1].agents[0].id;
            let term = &tabs[2].terminals[0].id;
            let print_in_agent = |url: &str, cx: &mut App| {
                let (handle, session) = agent_session(agent, cx).unwrap();
                handle
                    .update(cx, |_, window, cx| {
                        session.update(cx, |session, cx| {
                            session.receive_for_test(
                                vec![Incoming::Event(json!({
                                    "type": "tool_execution_end", "toolName": "bash",
                                    "result": {"content": [{"type": "text", "text": url}]},
                                }))],
                                window,
                                cx,
                            );
                        })
                    })
                    .unwrap();
            };

            let agent_first = "http://localhost:5173/agent";
            let distinct = "http://localhost:3000/";
            let terminal_url = "http://localhost:5173/";
            print_in_agent(agent_first, cx);
            print_in_agent(distinct, cx);
            assert_previews(agent, &[distinct, agent_first], cx);

            // Split both a color escape and the URL across reads.
            print_in_terminal(term, b"Local: \x1b[32", cx);
            print_in_terminal(term, b"mhttp://local", cx);
            assert_previews(agent, &[distinct, agent_first], cx);
            print_in_terminal(term, b"host:5173/\x1b[0m", cx);
            assert_previews(agent, &[terminal_url, distinct], cx);
            assert_previews(other_agent, &[terminal_url], cx);

            let agent_latest = "http://LOCALHOST:5173/again";
            print_in_agent(agent_latest, cx);
            // Completing the unchanged terminal token doesn't make it newer.
            print_in_terminal(term, b"\r\n", cx);
            assert_previews(agent, &[agent_latest, distinct], cx);
            assert_previews(other_agent, &[terminal_url], cx);

            // The limit applies to the merged list, not to each source separately.
            let newer = (6000..6015)
                .map(|port| format!("http://localhost:{port}/"))
                .collect::<Vec<_>>();
            print_in_terminal(term, newer.join(",").as_bytes(), cx);
            print_in_terminal(term, b"\r\n", cx);
            let expected = newer
                .iter()
                .rev()
                .map(String::as_str)
                .chain([agent_latest])
                .collect::<Vec<_>>();
            assert_previews(agent, &expected, cx);
            assert!(matches!(
                terminal(
                    gentle_core::remote::protocol::TerminalMethod::Close {
                        terminal_id: term.clone()
                    },
                    "close",
                    None,
                    cx
                ),
                InventoryReply::Done
            ));
            assert_previews(agent, &[agent_latest, distinct], cx);
            assert_previews(other_agent, &[], cx);
        });
    }

    fn assert_canvas_preview(cx: &mut gpui::TestAppContext, url: &str, incoming: pi_rpc::Incoming) {
        assert_canvas_notices(cx, url, |_| vec![incoming]);
    }

    fn assert_canvas_notices(
        cx: &mut gpui::TestAppContext,
        url: &str,
        records: impl FnOnce(&mut SessionView) -> Vec<pi_rpc::Incoming>,
    ) {
        use crate::features::browser::CanvasNotice;
        use crate::features::session::SessionEvent;
        use std::cell::RefCell;
        use std::rc::Rc;

        let dir = FixtureFolder::new("canvas-preview");
        preview_workspace(cx, dir.join("missing-cwd"));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (agent, other, _subscription) = cx.update(|cx| {
            let agents = list(cx);
            let tabs = &agents.workspaces[1].tabs;
            let agent = tabs[0].agents[0].id.clone();
            let other = tabs[1].agents[0].id.clone();
            let (handle, session) = agent_session(&agent, cx).unwrap();
            let seen = seen.clone();
            let subscription = cx.subscribe(&session, move |_, event: &SessionEvent, _| {
                if let SessionEvent::DesignCanvas(canvas) = event {
                    seen.borrow_mut().push(canvas.clone());
                }
            });
            handle
                .update(cx, |_, window, cx| {
                    session.update(cx, |session, cx| {
                        let incoming = records(session);
                        session.receive_for_test(incoming, window, cx);
                    });
                })
                .unwrap();
            (agent, other, subscription)
        });
        assert_eq!(
            *seen.borrow(),
            [CanvasNotice::Open {
                url: url.into(),
                refreshed: false
            }]
        );
        cx.update(|cx| {
            assert_previews(&agent, &[url], cx);
            assert_previews(&other, &[], cx);
        });
    }

    #[gpui::test]
    fn canvas_previews_include_a_design_tool_result(cx: &mut gpui::TestAppContext) {
        let url = "http://127.0.0.1:4100/test-canvas/d/landing/";
        assert_canvas_preview(
            cx,
            url,
            pi_rpc::Incoming::Event(json!({
                "type": "tool_execution_end", "toolName": "gentle_design",
                "result": { "details": { "url": url } },
            })),
        );
    }

    #[gpui::test]
    fn canvas_previews_include_a_canvas_notification(cx: &mut gpui::TestAppContext) {
        let url = "http://127.0.0.1:4101/test-canvas/d/landing/";
        assert_canvas_preview(
            cx,
            url,
            pi_rpc::Incoming::Ui(pi_rpc::UiRequest {
                id: "design".into(),
                timeout: None,
                method: pi_rpc::UiMethod::Notify {
                    message: format!("Design canvas: {url}"),
                    notify_type: None,
                },
            }),
        );
    }

    #[gpui::test]
    fn canvas_previews_include_an_advertised_design_canvas_event(cx: &mut gpui::TestAppContext) {
        use pi_rpc::desktop_rpc::{PROMPT_COMMAND, SCHEMA, WIDGET_KEY};
        use pi_rpc::{Incoming, UiMethod, UiRequest};

        let url = "http://localhost:4102/test-canvas/d/landing/";
        let widget = |record: serde_json::Value| {
            Incoming::Ui(UiRequest {
                id: "design".into(),
                timeout: None,
                method: UiMethod::SetWidget {
                    key: WIDGET_KEY.into(),
                    lines: Some(vec![record.to_string()]),
                    placement: None,
                },
            })
        };
        assert_canvas_notices(cx, url, |session| {
            let request = session.expect_desktop_capabilities_for_test();
            vec![
                widget(json!({
                    "schema": SCHEMA, "kind": "response", "requestId": request, "ok": true,
                    "data": {"schema": SCHEMA, "command": PROMPT_COMMAND, "widget": WIDGET_KEY,
                        "methods": ["capabilities", "get_design_canvas"], "events": ["design_canvas"]},
                })),
                widget(json!({
                    "schema": SCHEMA, "kind": "event", "seq": 1, "event": "design_canvas",
                    "data": {"transition": "open", "running": true, "slug": "landing",
                        "url": url, "connectedClients": 0, "designs": []},
                })),
            ]
        });
    }

    #[gpui::test]
    fn phones_follow_the_shown_pal_its_pose_selection_and_switch(cx: &mut gpui::TestAppContext) {
        use crate::features::remote::Bridge;
        use std::cell::RefCell;
        use std::rc::Rc;

        let dir = FixtureFolder::new("remote-pal");
        // `install_test_pet` places its sheet, `unused.webp`, next to the store.
        let sheet = b"RIFF\x10\0\0\0WEBPVP8L test sheet";
        std::fs::write(dir.join("unused.webp"), sheet).unwrap();
        let shared = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            pets::install_test_pet(dir.join("settings.json"), cx);
            Bridge::new(cx).shared.clone()
        });
        let watch = Rc::new(RefCell::new(PalWatch::default()));
        let refresh = |cx: &mut gpui::TestAppContext| {
            let (watch, sharing) = (watch.clone(), shared.clone());
            cx.update(|cx| {
                cx.spawn(async move |cx| {
                    let mut state = watch.take();
                    state.refresh(cx, &sharing).await;
                    *watch.borrow_mut() = state;
                })
                .detach()
            });
            cx.run_until_parked();
            let frame = lock(&shared.latest_pal).clone().expect("a pal event");
            serde_json::from_str::<serde_json::Value>(&frame).unwrap()
        };
        let served = |shared: &Shared| {
            lock(&shared.pal_sprite)
                .as_ref()
                .map(|sprite| (sprite.bytes.to_vec(), sprite.mime))
        };
        let first = refresh(cx);
        let hash = first["data"]["pal"]["sprite"].as_str().unwrap().to_owned();
        assert_eq!(hash.len(), 64);
        assert_eq!(
            first,
            json!({"event":"pal","data":{"pal":{"id":"test-pet","name":"test-pet","version":2,
                "sprite":hash,"pose":"idle","row":0,"frames":[280,110,110,140,140,320]}}})
        );
        assert_eq!(served(&shared), Some((sheet.to_vec(), "image/webp")));
        // Every agent together, as the desktop's Pal plays it.
        let agent = gpui_kit::EntityId::from(1u64);
        let turn = pets::Turn {
            running: true,
            ..Default::default()
        };
        cx.update(|cx| pets::report(agent, turn, false, "project", cx));
        let running = refresh(cx);
        assert_eq!(
            (
                &running["data"]["pal"]["pose"],
                &running["data"]["pal"]["row"],
                &running["data"]["pal"]["sprite"]
            ),
            (&json!("running"), &json!(7), &json!(hash))
        );
        cx.update(|cx| {
            let mut settings = pets::settings(cx).clone();
            settings.enabled = false;
            pets::set(settings, cx);
        });
        assert_eq!(refresh(cx), json!({"event":"pal","data":{"pal":null}}));
        assert_eq!(served(&shared), None);
        cx.update(|cx| {
            pets::add_test_package(&dir, cx);
            let mut settings = pets::settings(cx).clone();
            settings.enabled = true;
            settings.pet = Some("second-pet".into());
            pets::set(settings, cx);
        });
        cx.run_until_parked();
        let second = refresh(cx);
        let atlas = std::fs::read(dir.join("source/atlas.png")).unwrap();
        assert_eq!(
            (
                &second["data"]["pal"]["id"],
                &second["data"]["pal"]["name"],
                &second["data"]["pal"]["version"],
            ),
            (&json!("second-pet"), &json!("Second Pet"), &json!(1))
        );
        assert_ne!(second["data"]["pal"]["sprite"], json!(hash));
        assert_eq!(served(&shared), Some((atlas, "image/png")));
    }

    #[gpui::test]
    fn resume_reuses_a_restored_tab_across_windows_without_duplicating_it(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::features::remote::Bridge;
        use crate::features::workspace::with_remote_test_workspace;
        use crate::features::workspaces::{SavedPane, SavedTab};
        use crate::shared::pane::{PaneKind, PaneTree};
        use std::sync::atomic::AtomicBool;

        let dir = FixtureFolder::new("resume-restored");
        let root = dir.join("missing-cwd"); // Keep the real start path from spawning a backend.
        let file = dir.join("saved.jsonl");
        std::fs::write(&file, "").unwrap();
        let shared = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
            Bridge::new(cx).shared.clone()
        });
        let saved = SavedTab {
            layout: PaneTree::Leaf(SavedPane {
                kind: PaneKind::Agent,
                cwd: root.clone(),
                path: None,
                session: Some(file.clone()),
                browser: None,
                database: None,
            }),
            pinned: false,
            focused: 0,
        };
        with_remote_test_workspace(cx, root.clone(), vec![saved], |_, _, _| {});
        with_remote_test_workspace(cx, root.clone(), vec![], |_, _, _| {});
        cx.update(|cx| {
            let before = list(cx).workspaces;
            let original = &before[1].tabs[0];
            assert!(!original.started);
            assert_eq!(open_session_files(cx), [(original.id.clone(), file.clone())]);
            let target = &before[3];
            let run = |path, stopped, cx: &mut App| {
                let op = InventoryOp::ResumeSession { workspace_id: target.id.clone(), session_id: "saved".into() };
                let (ask, reply) = InventoryAsk::new(op, &Arc::new(AtomicBool::new(stopped)), "test-device");
                finish_resume(ask, &shared, &root, path, cx);
                reply.try_recv()
            };
            assert!(matches!(run(None, false, cx), Ok(InventoryReply::Error(ErrorCode::NotFound, message)) if message == "No session saved"));
            assert!(run(Some(file.clone()), true, cx).is_err());
            assert_eq!(list(cx).workspaces, before);
            let Ok(InventoryReply::Resumed(resumed)) = run(Some(file.clone()), false, cx) else {
                panic!("expected the restored tab");
            };
            assert_eq!(resumed.tab_id, original.id);
            let after = list(cx).workspaces;
            assert_eq!(&after[2..], &before[2..]);
            let built = &after[1].tabs[0];
            assert!(built.started);
            assert_eq!(resumed.agent_ids, [built.agents[0].id.clone()]);
            assert!(matches!(run(Some(file.clone()), false, cx), Ok(InventoryReply::Resumed(again)) if again == resumed));
            assert_eq!(list(cx).workspaces, after);
        });
    }
}
