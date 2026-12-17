//! The remote bridge's contract, v1 (docs/remote-protocol.md): the requests
//! a phone sends, the results, errors and events the desktop answers with,
//! and the types they carry. The field names here are the contract; the
//! tests pin them.

use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};

use super::accounts::Accounts;
use super::activity::{Activity, valid_id};
use super::composer::{Composer, Model};
use super::engram;
use super::folders;
use super::genui;
use super::git::Git;
use super::git_detail;
use super::images;
use super::pal::Pal;
use super::profiles;
use super::review::{self, Review};
use super::uploads;
use super::usage;
use super::wire::{Item, TEXT_LIMIT, head_slice};
use crate::background::Light;
use crate::gentle_state::PermissionMode;
use crate::i18n::Language;
use crate::usage::stats::StatsRange;

/// The protocol version this desktop speaks.
pub const VERSION: u32 = 1;

/// Maximum size in bytes of a WebSocket text frame.
pub const MAX_FRAME: usize = 1 << 20;

const MAX_REQUEST_ID_BYTES: usize = 256;

/// WebSocket close codes the desktop ends a connection with.
pub mod close {
    /// Unknown or revoked token, or the device was revoked while connected.
    pub const UNAUTHORIZED: u16 = 4001;
    /// Pairing refused on the desktop, or its code expired or was used.
    pub const PAIRING: u16 = 4002;
    /// The phone speaks a protocol version this desktop doesn't.
    pub const UNSUPPORTED_PROTOCOL: u16 = 4003;
    /// No `pair` or `hello` within 10 seconds of connecting.
    pub const HANDSHAKE_TIMEOUT: u16 = 4008;
}

// ── Requests ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Android,
    Ios,
}

/// The phone, as it introduces itself when pairing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    pub platform: Platform,
}

/// How the phone answers a dialog: exactly one of these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Value(String),
    Confirmed(bool),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Method {
    Pair {
        protocol: u32,
        code: String,
        device: DeviceInfo,
    },
    Hello {
        protocol: u32,
        token: String,
    },
    ListAgents,
    StartTab {
        tab_id: String,
    },
    Subscribe {
        agent_id: String,
    },
    Unsubscribe {
        agent_id: String,
    },
    GetJobOutput {
        agent_id: String,
        job_id: String,
    },
    /// Stops one of the agent's background jobs, as the desktop's job row does.
    CancelJob {
        agent_id: String,
        job_id: String,
    },
    /// One redacted read of a listed subagent's tool steps.
    GetSubagentActivity {
        agent_id: String,
        subagent_id: String,
    },
    /// `attachments`: finished upload ids, distinct, at most
    /// [`uploads::MAX_PENDING`]; empty when the phone sent none.
    Prompt {
        agent_id: String,
        text: String,
        attachments: Vec<String>,
    },
    Stop {
        agent_id: String,
    },
    Answer {
        agent_id: String,
        request_id: String,
        reply: Reply,
    },
    SetPermissionMode {
        agent_id: String,
        mode: PermissionMode,
    },
    /// `provider` picks among several providers offering `model`.
    SetModel {
        agent_id: String,
        model: String,
        provider: Option<String>,
    },
    SetThinkingLevel {
        agent_id: String,
        level: String,
    },
    Compact {
        agent_id: String,
    },
    /// `name` is an account row's name, checked against the feed by the app.
    SwitchAccount {
        agent_id: String,
        name: String,
    },
    /// `None` refreshes every account.
    AccountUsage {
        agent_id: String,
        name: Option<String>,
    },
    /// The desktop's Usage & stats screen for `range`; `refresh` asks for
    /// fresh subscription usage, as its Refresh button does.
    UsageStats {
        range: StatsRange,
        refresh: bool,
    },
    SetReviewMode {
        agent_id: String,
        enabled: bool,
        scope: review::Scope,
    },
    ConfirmReviewMode {
        agent_id: String,
        token: String,
    },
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
    /// Close a desktop tab as the desktop's own close does.
    CloseSession {
        tab_id: String,
    },
    WorkspaceGroup(WorkspaceGroupMethod),
    /// The agent's model profiles, as the desktop's Profiles screen shows
    /// them.
    GetProfiles {
        agent_id: String,
    },
    /// One of the Profiles screen's operations, for the agent's session.
    ProfileAction {
        agent_id: String,
        action: profiles::Action,
    },
    /// Part of a live Pal or catalog preview spritesheet.
    PalSprite {
        sprite: String,
        offset: u64,
    },
    ListPals {
        cursor: Option<usize>,
    },
    SelectPal {
        pal_id: String,
    },
    /// Part of a conversation image; the app checks `source` against the
    /// agent's conversation or folder.
    TranscriptImage {
        agent_id: String,
        source: images::Source,
        offset: u64,
    },
    /// `None` stops pushes to this device.
    RegisterPush {
        expo_token: Option<String>,
        language: Option<Language>,
    },
    /// `path` is checked by [`folders::components`].
    ListDir {
        agent_id: String,
        path: String,
    },
    Git(git_detail::Request),
    ReadFile {
        agent_id: String,
        path: String,
    },
    EngramMemories {
        agent_id: String,
        query: engram::Query,
    },
    /// `id` is positive.
    EngramMemory {
        agent_id: String,
        id: i64,
    },
    EngramSync {
        agent_id: String,
    },
    EngramUnignore {
        agent_id: String,
    },
    ListPreviews {
        agent_id: String,
    },
    /// `preview_id` is a [`super::previews::Preview`]'s `id`, unchecked.
    OpenPreview {
        agent_id: String,
        preview_id: String,
    },
    /// The agent's generative UI surfaces; `id`: only that one.
    GenuiSurfaces {
        agent_id: String,
        id: Option<String>,
    },
    /// The user's edits to a surface, for the extension.
    GenuiEvent {
        agent_id: String,
        event: genui::Event,
    },
    /// `size` is at most [`uploads::MAX_UPLOAD_BYTES`].
    UploadBegin {
        agent_id: String,
        name: String,
        size: u64,
    },
    /// `data` is base64, decoded by the app.
    UploadChunk {
        upload_id: String,
        offset: u64,
        data: String,
    },
    UploadEnd {
        upload_id: String,
    },
    UploadCancel {
        upload_id: String,
    },
    Terminal(TerminalMethod),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalMethod {
    Open {
        workspace_id: String,
        size: TerminalSize,
    },
    Attach {
        terminal_id: String,
        size: TerminalSize,
    },
    Input {
        terminal_id: String,
        data: String,
    },
    Resize {
        terminal_id: String,
        size: TerminalSize,
    },
    Detach {
        terminal_id: String,
    },
    Close {
        terminal_id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct TerminalSize {
    pub cols: u16,
    pub rows: u16,
}

impl TerminalSize {
    fn checked(self) -> Result<Self, (ErrorCode, String)> {
        if !(2..=500).contains(&self.cols) {
            return Err(bad("cols must be between 2 and 500"));
        }
        if !(1..=300).contains(&self.rows) {
            return Err(bad("rows must be between 1 and 300"));
        }
        Ok(self)
    }
}

/// A request from the phone: `{"id", "method", "params"}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub method: Method,
}

/// A frame that isn't a request the desktop can run. Answer it with
/// [`error`] and this `id`: `None` when no usable id was supplied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    pub id: Option<String>,
    /// The method the frame named, when it named one: a request before
    /// `hello` is unauthorized whatever its params.
    pub method: Option<String>,
    pub code: ErrorCode,
    pub message: String,
}

impl Request {
    pub fn parse(frame: &str) -> Result<Self, Rejected> {
        let frame: Value = serde_json::from_str(frame).map_err(|e| Rejected {
            id: None,
            method: None,
            code: ErrorCode::BadRequest,
            message: format!("Not JSON: {e}"),
        })?;
        let id = frame.get("id").and_then(Value::as_str);
        if id.is_some_and(|id| id.len() > MAX_REQUEST_ID_BYTES) {
            // Reject the envelope before classifying the method for auth.
            return Err(Rejected {
                id: None,
                method: None,
                code: ErrorCode::BadRequest,
                message: format!("A request id must be at most {MAX_REQUEST_ID_BYTES} bytes"),
            });
        }
        let named = frame.get("method").and_then(Value::as_str);
        let reject = |(code, message)| Rejected {
            id: id.map(str::to_owned),
            method: named.map(str::to_owned),
            code,
            message,
        };
        let Some(request_id) = id else {
            return Err(reject(bad("A request needs a string \"id\"")));
        };
        let Some(name) = named else {
            return Err(reject(bad("A request needs a string \"method\"")));
        };
        let method = Method::parse(name, frame.get("params").cloned()).map_err(reject)?;
        Ok(Self {
            id: request_id.to_owned(),
            method,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceGroupMethod {
    Create {
        workspace_id: String,
        name: String,
        badge: GroupBadgePatch,
    },
    Update {
        group_id: String,
        name: Option<String>,
        badge: GroupBadgePatch,
    },
    Delete {
        group_id: String,
    },
    Move {
        workspace_id: String,
        group_id: Option<String>,
    },
}

/// Omitted attributes leave the saved badge alone; explicit null clears them.
/// The desktop validates the strings against its saved badge enums.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct GroupBadgePatch {
    #[serde(default, deserialize_with = "present")]
    pub icon: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub color: Option<Option<String>>,
}

impl Method {
    /// `params` is `None` when the frame omits it.
    fn parse(name: &str, params: Option<Value>) -> Result<Self, (ErrorCode, String)> {
        let omitted = params.is_none();
        let params = params.unwrap_or(Value::Null);
        Ok(match name {
            "pair" => {
                let PairParams {
                    protocol,
                    code,
                    device,
                } = parse_params(params)?;
                Self::Pair {
                    protocol,
                    code,
                    device,
                }
            }
            "hello" => {
                let HelloParams { protocol, token } = parse_params(params)?;
                Self::Hello { protocol, token }
            }
            "list_agents" => Self::ListAgents,
            "start_tab" => {
                let TabParams { tab_id } = parse_params(params)?;
                Self::StartTab { tab_id }
            }
            "subscribe" => Self::Subscribe {
                agent_id: parse_params::<AgentParams>(params)?.agent_id,
            },
            "unsubscribe" => Self::Unsubscribe {
                agent_id: parse_params::<AgentParams>(params)?.agent_id,
            },
            "get_job_output" => {
                let JobOutputParams { agent_id, job_id } = parse_params(params)?;
                if !valid_id(&agent_id) || !valid_id(&job_id) {
                    return Err(bad(
                        "agentId and jobId must be non-empty and at most 512 bytes",
                    ));
                }
                Self::GetJobOutput { agent_id, job_id }
            }
            "cancel_job" => {
                let JobOutputParams { agent_id, job_id } = parse_object_params(params)?;
                if !valid_id(&agent_id) || !valid_id(&job_id) {
                    return Err(bad(
                        "agentId and jobId must be non-empty and at most 512 bytes",
                    ));
                }
                Self::CancelJob { agent_id, job_id }
            }
            "get_subagent_activity" => {
                let SubagentActivityParams {
                    agent_id,
                    subagent_id,
                } = parse_object_params(params)?;
                if !valid_id(&agent_id) || !valid_id(&subagent_id) {
                    return Err(bad(
                        "agentId and subagentId must be non-empty and at most 512 bytes",
                    ));
                }
                Self::GetSubagentActivity {
                    agent_id,
                    subagent_id,
                }
            }
            "prompt" => {
                let PromptParams {
                    agent_id,
                    text,
                    attachments,
                } = parse_params(params)?;
                if attachments.len() > uploads::MAX_PENDING
                    || attachments.iter().any(|id| !valid_id(id))
                    || (1..attachments.len()).any(|i| attachments[..i].contains(&attachments[i]))
                {
                    return Err(bad(&format!(
                        "attachments must be at most {} distinct upload ids",
                        uploads::MAX_PENDING
                    )));
                }
                Self::Prompt {
                    agent_id,
                    text,
                    attachments,
                }
            }
            "stop" => Self::Stop {
                agent_id: parse_params::<AgentParams>(params)?.agent_id,
            },
            "answer" => {
                let AnswerParams {
                    agent_id,
                    request_id,
                    value,
                    confirmed,
                    cancelled,
                } = parse_params(params)?;
                let reply = match (value, confirmed, cancelled) {
                    (Some(value), None, None) => Reply::Value(value),
                    (None, Some(confirmed), None) => Reply::Confirmed(confirmed),
                    (None, None, Some(true)) => Reply::Cancelled,
                    _ => {
                        return Err(bad(
                            "An answer carries exactly one of value, confirmed or cancelled: true",
                        ));
                    }
                };
                Self::Answer {
                    agent_id,
                    request_id,
                    reply,
                }
            }
            "set_permission_mode" => {
                let ModeParams { agent_id, mode } = parse_params(params)?;
                let Some(mode) = PermissionMode::ALL.into_iter().find(|m| m.id() == mode) else {
                    return Err(bad(&format!("Unknown permission mode \"{mode}\"")));
                };
                Self::SetPermissionMode { agent_id, mode }
            }
            "set_model" => {
                let ModelParams {
                    agent_id,
                    model,
                    provider,
                } = parse_params(params)?;
                if !valid_id(&model) || provider.as_deref().is_some_and(|p| !valid_id(p)) {
                    return Err(bad(
                        "model and provider must be non-empty and at most 512 bytes",
                    ));
                }
                Self::SetModel {
                    agent_id,
                    model,
                    provider,
                }
            }
            "set_thinking_level" => {
                let LevelParams { agent_id, level } = parse_params(params)?;
                if !valid_id(&level) {
                    return Err(bad("level must be non-empty and at most 512 bytes"));
                }
                Self::SetThinkingLevel { agent_id, level }
            }
            "compact" => Self::Compact {
                agent_id: parse_params::<AgentParams>(params)?.agent_id,
            },
            "switch_account" => {
                let AccountParams { agent_id, name } = parse_params(params)?;
                account_name_checked(&name)?;
                Self::SwitchAccount { agent_id, name }
            }
            "account_usage" => {
                let UsageParams { agent_id, name } = parse_params(params)?;
                if let Some(name) = &name {
                    account_name_checked(name)?;
                }
                Self::AccountUsage { agent_id, name }
            }
            "usage_stats" => {
                // Every param is optional, so the phone may omit them all;
                // a present `params` (`null` included) must be an object.
                let params = if omitted { json!({}) } else { params };
                let UsageStatsParams { range, refresh } = parse_object_params(params)?;
                let range = match range {
                    None => StatsRange::All,
                    Some(range) => usage::parse_range(&range)
                        .ok_or_else(|| bad("range must be \"all\", \"30d\" or \"7d\""))?,
                };
                Self::UsageStats { range, refresh }
            }
            "set_review_mode" => {
                let ReviewParams {
                    agent_id,
                    enabled,
                    scope,
                } = parse_params(params)?;
                Self::SetReviewMode {
                    agent_id,
                    enabled,
                    scope,
                }
            }
            "confirm_review_mode" => {
                let ConfirmParams { agent_id, token } = parse_params(params)?;
                if !valid_id(&token) {
                    return Err(bad("token must be non-empty and at most 512 bytes"));
                }
                Self::ConfirmReviewMode { agent_id, token }
            }
            "list_sessions" => {
                let SessionsParams {
                    workspace_id,
                    cursor,
                } = parse_params(params)?;
                Self::ListSessions {
                    workspace_id,
                    cursor,
                }
            }
            "resume_session" => {
                let ResumeParams {
                    workspace_id,
                    session_id,
                } = parse_params(params)?;
                Self::ResumeSession {
                    workspace_id,
                    session_id,
                }
            }
            "new_session" => Self::NewSession {
                workspace_id: parse_object_params::<NewSessionParams>(params)?.workspace_id,
            },
            "create_workspace_group" => {
                let CreateGroupParams {
                    workspace_id,
                    name,
                    badge,
                } = parse_object_params(params)?;
                Self::WorkspaceGroup(WorkspaceGroupMethod::Create {
                    workspace_id,
                    name: group_name(name)?,
                    badge: badge_patch(badge)?,
                })
            }
            "update_workspace_group" => {
                let UpdateGroupParams {
                    group_id,
                    name,
                    badge,
                } = parse_object_params(params)?;
                if name.is_none() && badge.is_none() {
                    return Err(bad("Supply name or badge"));
                }
                Self::WorkspaceGroup(WorkspaceGroupMethod::Update {
                    group_id,
                    name: name.map(group_name).transpose()?,
                    badge: badge_patch(badge)?,
                })
            }
            "delete_workspace_group" => {
                let GroupParams { group_id } = parse_object_params(params)?;
                Self::WorkspaceGroup(WorkspaceGroupMethod::Delete { group_id })
            }
            "move_workspace_to_group" => {
                let MoveGroupParams {
                    workspace_id,
                    group_id,
                } = parse_object_params(params)?;
                Self::WorkspaceGroup(WorkspaceGroupMethod::Move {
                    workspace_id,
                    group_id,
                })
            }
            "close_session" => Self::CloseSession {
                tab_id: parse_object_params::<TabParams>(params)?.tab_id,
            },
            "get_profiles" => Self::GetProfiles {
                agent_id: parse_object_params::<AgentParams>(params)?.agent_id,
            },
            "profile_action" => {
                let (agent_id, action) =
                    profiles::parse_action(params).map_err(|message| bad(&message))?;
                Self::ProfileAction { agent_id, action }
            }
            "pal_sprite" => {
                let PalSpriteParams { sprite, offset } = parse_object_params(params)?;
                if !valid_id(&sprite) {
                    return Err(bad("sprite must be non-empty and at most 512 bytes"));
                }
                Self::PalSprite { sprite, offset }
            }
            "list_pals" => {
                let params = if omitted { json!({}) } else { params };
                let ListPalsParams { cursor } = parse_object_params(params)?;
                let cursor = cursor
                    .map(|cursor| {
                        if cursor.len() <= 1024
                            && let Ok(offset) = cursor.parse::<usize>()
                            && offset > 0
                            && offset.to_string() == cursor
                        {
                            return Ok(offset);
                        }
                        Err(bad("Invalid Pal catalog cursor"))
                    })
                    .transpose()?;
                Self::ListPals { cursor }
            }
            "select_pal" => {
                let SelectPalParams { pal_id } = parse_object_params(params)?;
                if !super::pal::catalog_id(&pal_id) {
                    return Err(bad("palId must be non-empty and at most 512 bytes"));
                }
                Self::SelectPal { pal_id }
            }
            "transcript_image" => {
                let TranscriptImageParams {
                    agent_id,
                    image,
                    src,
                    offset,
                } = parse_object_params(params)?;
                if !valid_id(&agent_id) {
                    return Err(bad("agentId must be non-empty and at most 512 bytes"));
                }
                let source = match (image, src) {
                    (Some(image), None) if valid_id(&image) => images::Source::Image(image),
                    (None, Some(src)) if !src.is_empty() => images::Source::Src(src),
                    _ => {
                        return Err(bad(
                            "Exactly one of image (at most 512 bytes) and src, non-empty",
                        ));
                    }
                };
                Self::TranscriptImage {
                    agent_id,
                    source,
                    offset,
                }
            }
            "register_push" => {
                let PushParams {
                    expo_token,
                    language,
                } = parse_params(params)?;
                Self::RegisterPush {
                    expo_token,
                    language: language.as_str().and_then(|id| {
                        Language::ALL
                            .into_iter()
                            .find(|language| language.id() == id)
                    }),
                }
            }
            "list_dir" => {
                let ListDirParams { agent_id, path } = parse_params(params)?;
                if folders::components(&path).is_none() {
                    return Err(bad(
                        "path must be relative to the agent's folder, without empty, . or .. names",
                    ));
                }
                Self::ListDir { agent_id, path }
            }
            "read_file" => {
                let ListDirParams { agent_id, path } = parse_object_params(params)?;
                if !valid_id(&agent_id) {
                    return Err(bad("agentId must be non-empty and at most 512 bytes"));
                }
                if path.len() > 4096 || path.contains('\0') || folders::components(&path).is_none()
                {
                    return Err(bad("Invalid file path"));
                }
                Self::ReadFile { agent_id, path }
            }
            "git_status" | "git_diff" | "git_log" | "git_commit" | "git_refs" | "git_action" => {
                Self::Git(git_detail::parse(name, params)?)
            }
            "engram_memories" => {
                let (agent_id, query) =
                    engram::parse_memories(params).map_err(|message| bad(&message))?;
                Self::EngramMemories { agent_id, query }
            }
            "engram_memory" => {
                let EngramMemoryParams { agent_id, id } = parse_object_params(params)?;
                if !valid_id(&agent_id) {
                    return Err(bad("agentId must be non-empty and at most 512 bytes"));
                }
                if id < 1 {
                    return Err(bad("id must be a positive integer"));
                }
                Self::EngramMemory { agent_id, id }
            }
            "engram_sync" | "engram_unignore" => {
                let agent_id = parse_object_params::<AgentParams>(params)?.agent_id;
                if !valid_id(&agent_id) {
                    return Err(bad("agentId must be non-empty and at most 512 bytes"));
                }
                if name == "engram_sync" {
                    Self::EngramSync { agent_id }
                } else {
                    Self::EngramUnignore { agent_id }
                }
            }
            "list_previews" => {
                let agent_id = parse_object_params::<AgentParams>(params)?.agent_id;
                if !valid_id(&agent_id) {
                    return Err(bad("agentId must be non-empty and at most 512 bytes"));
                }
                Self::ListPreviews { agent_id }
            }
            "open_preview" => {
                let OpenPreviewParams {
                    agent_id,
                    preview_id,
                } = parse_object_params(params)?;
                if !valid_id(&agent_id) {
                    return Err(bad("agentId must be non-empty and at most 512 bytes"));
                }
                if !valid_id(&preview_id) {
                    return Err(bad("previewId must be non-empty and at most 512 bytes"));
                }
                Self::OpenPreview {
                    agent_id,
                    preview_id,
                }
            }
            "genui_surfaces" => {
                let (agent_id, id) =
                    genui::parse_surfaces(params).map_err(|message| bad(&message))?;
                Self::GenuiSurfaces { agent_id, id }
            }
            "genui_event" => {
                let (agent_id, event) =
                    genui::parse_event(params).map_err(|message| bad(&message))?;
                Self::GenuiEvent { agent_id, event }
            }
            "upload_begin" => {
                let UploadBeginParams {
                    agent_id,
                    name,
                    size,
                } = parse_params(params)?;
                if !valid_id(&agent_id) {
                    return Err(bad("agentId must be non-empty and at most 512 bytes"));
                }
                if size > uploads::MAX_UPLOAD_BYTES {
                    return Err(bad(&format!(
                        "size must be at most {} bytes",
                        uploads::MAX_UPLOAD_BYTES
                    )));
                }
                Self::UploadBegin {
                    agent_id,
                    name,
                    size,
                }
            }
            "upload_chunk" => {
                let UploadChunkParams {
                    upload_id,
                    offset,
                    data,
                } = parse_params(params)?;
                upload_id_checked(&upload_id)?;
                Self::UploadChunk {
                    upload_id,
                    offset,
                    data,
                }
            }
            "upload_end" => {
                let UploadParams { upload_id } = parse_params(params)?;
                upload_id_checked(&upload_id)?;
                Self::UploadEnd { upload_id }
            }
            "upload_cancel" => {
                let UploadParams { upload_id } = parse_params(params)?;
                upload_id_checked(&upload_id)?;
                Self::UploadCancel { upload_id }
            }
            "term_open" => {
                let params: TerminalOpenParams = parse_object_params(params)?;
                Self::Terminal(TerminalMethod::Open {
                    workspace_id: params.workspace_id,
                    size: params.size.checked()?,
                })
            }
            "term_attach" | "term_resize" => {
                let TerminalSizedParams { terminal_id, size } = parse_object_params(params)?;
                let size = size.checked()?;
                Self::Terminal(if name == "term_attach" {
                    TerminalMethod::Attach { terminal_id, size }
                } else {
                    TerminalMethod::Resize { terminal_id, size }
                })
            }
            "term_input" => {
                let TerminalInputParams { terminal_id, data } = parse_object_params(params)?;
                if data.len() > 65536 {
                    return Err(bad("data must be at most 65536 bytes"));
                }
                Self::Terminal(TerminalMethod::Input { terminal_id, data })
            }
            "term_detach" | "term_close" => {
                let TerminalParams { terminal_id } = parse_object_params(params)?;
                Self::Terminal(if name == "term_detach" {
                    TerminalMethod::Detach { terminal_id }
                } else {
                    TerminalMethod::Close { terminal_id }
                })
            }
            _ => {
                return Err((
                    ErrorCode::UnknownMethod,
                    format!("Unknown method \"{name}\""),
                ));
            }
        })
    }
}

fn upload_id_checked(id: &str) -> Result<(), (ErrorCode, String)> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(bad("uploadId must be non-empty and at most 512 bytes"))
    }
}

fn account_name_checked(name: &str) -> Result<(), (ErrorCode, String)> {
    if valid_id(name) {
        Ok(())
    } else {
        Err(bad("name must be non-empty and at most 512 bytes"))
    }
}

fn bad(message: &str) -> (ErrorCode, String) {
    (ErrorCode::BadRequest, message.to_owned())
}

fn parse_params<T: DeserializeOwned>(params: Value) -> Result<T, (ErrorCode, String)> {
    serde_json::from_value(params).map_err(|e| bad(&format!("Bad params: {e}")))
}

/// [`parse_params`] that refuses positional (array) params, which serde
/// would otherwise read field by field.
fn parse_object_params<T: DeserializeOwned>(params: Value) -> Result<T, (ErrorCode, String)> {
    if !params.is_object() {
        return Err(bad("params must be an object"));
    }
    parse_params(params)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalOpenParams {
    workspace_id: String,
    #[serde(flatten)]
    size: TerminalSize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalSizedParams {
    terminal_id: String,
    #[serde(flatten)]
    size: TerminalSize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalInputParams {
    terminal_id: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalParams {
    terminal_id: String,
}

#[derive(Deserialize)]
struct PairParams {
    protocol: u32,
    code: String,
    device: DeviceInfo,
}

#[derive(Deserialize)]
struct HelloParams {
    protocol: u32,
    token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TabParams {
    tab_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentParams {
    agent_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobOutputParams {
    agent_id: String,
    job_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubagentActivityParams {
    agent_id: String,
    subagent_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EngramMemoryParams {
    agent_id: String,
    id: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenPreviewParams {
    agent_id: String,
    preview_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListDirParams {
    agent_id: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PromptParams {
    agent_id: String,
    text: String,
    #[serde(default)]
    attachments: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadBeginParams {
    agent_id: String,
    name: String,
    size: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadChunkParams {
    upload_id: String,
    offset: u64,
    data: String,
}

#[derive(Deserialize)]
struct PalSpriteParams {
    sprite: String,
    offset: u64,
}

#[derive(Deserialize)]
struct ListPalsParams {
    #[serde(default, deserialize_with = "present_session_cursor")]
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SelectPalParams {
    pal_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptImageParams {
    agent_id: String,
    image: Option<String>,
    src: Option<String>,
    offset: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadParams {
    upload_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnswerParams {
    agent_id: String,
    request_id: String,
    value: Option<String>,
    confirmed: Option<bool>,
    cancelled: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModeParams {
    agent_id: String,
    mode: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelParams {
    agent_id: String,
    model: String,
    #[serde(default)]
    provider: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LevelParams {
    agent_id: String,
    level: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountParams {
    agent_id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageParams {
    agent_id: String,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewParams {
    agent_id: String,
    enabled: bool,
    scope: review::Scope,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfirmParams {
    agent_id: String,
    token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionsParams {
    workspace_id: String,
    #[serde(default, deserialize_with = "present_session_cursor")]
    cursor: Option<String>,
}

fn present_session_cursor<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResumeParams {
    workspace_id: String,
    session_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewSessionParams {
    workspace_id: String,
}

fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn group_name(name: String) -> Result<String, (ErrorCode, String)> {
    let name = name.trim();
    if name.is_empty() {
        return Err(bad("name must not be empty"));
    }
    Ok(name.to_owned())
}

fn badge_patch(badge: Option<Value>) -> Result<GroupBadgePatch, (ErrorCode, String)> {
    match badge {
        Some(badge) if badge.is_object() => parse_params(badge),
        Some(_) => Err(bad("badge must be an object")),
        None => Ok(GroupBadgePatch::default()),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateGroupParams {
    workspace_id: String,
    name: String,
    #[serde(default, deserialize_with = "present")]
    badge: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateGroupParams {
    group_id: String,
    #[serde(default, deserialize_with = "present")]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    badge: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GroupParams {
    group_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveGroupParams {
    workspace_id: String,
    #[serde(deserialize_with = "Option::deserialize")]
    group_id: Option<String>,
}

#[derive(Deserialize)]
struct UsageStatsParams {
    // Present means a string: `null` is not omission.
    #[serde(default, deserialize_with = "present_session_cursor")]
    range: Option<String>,
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushParams {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    expo_token: Option<String>,
    // The optional hint must never make an otherwise valid registration fail.
    #[serde(default)]
    language: Value,
}

// ── Answers ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadRequest,
    UnknownMethod,
    NotFound,
    NotReady,
    StaleRequest,
    GitFailed,
    GitConflict,
    Unsupported,
    Unauthorized,
    PairingRefused,
    PairingExpired,
    UnsupportedProtocol,
}

/// A successful response: `{"id", "result"}`.
pub fn result(id: &str, result: &impl Serialize) -> String {
    json!({"id": id, "result": result}).to_string()
}

/// A failed response: `{"id", "error": {"code", "message", "data"?}}`.
pub fn error(id: Option<&str>, code: ErrorCode, message: &str, data: Option<Value>) -> String {
    let mut error = json!({"code": code, "message": message});
    if let Some(data) = data {
        error["data"] = data;
    }
    let frame = json!({"id": id, "error": error}).to_string();
    if frame.len() <= MAX_FRAME {
        frame
    } else {
        // A bounded request id alone doesn't bound the details: parse
        // errors can also quote a method name that fills the input frame.
        json!({"id": id, "error": {"code": code, "message": "Error details exceed the frame limit"}})
            .to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Desktop {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceRef {
    pub id: String,
}

/// `pair`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Paired {
    pub token: String,
    pub device: DeviceRef,
    pub desktop: Desktop,
}

/// `hello`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Welcome {
    pub device: DeviceRef,
    pub desktop: Desktop,
}

/// `list_agents`' result.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Agents {
    pub workspaces: Vec<Workspace>,
    pub groups: Vec<WorkspaceGroup>,
}

/// `start_tab`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub agent_ids: Vec<String>,
}

/// `set_permission_mode`'s result: the mode the agent confirmed, and
/// whether it was also saved as the default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModeSet {
    #[serde(serialize_with = "mode")]
    pub mode: PermissionMode,
    pub persisted: bool,
}

/// `set_model`'s result: the model the agent switched to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelSet {
    pub model: Model,
}

/// `set_thinking_level`'s result: the level the agent accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LevelSet {
    pub level: String,
}

/// `set_review_mode`'s result when Gentle Shell asks to confirm first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewConfirm {
    pub confirm: review::Confirm,
}

/// The review mode once a change was applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewSet {
    pub state: review::State,
}

/// `upload_begin`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadStarted {
    pub upload_id: String,
    pub chunk_size: u64,
}

/// `upload_chunk`'s result: the bytes received so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChunkReceived {
    pub received: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UploadKind {
    Image,
    File,
}

/// `upload_end`'s result: how the desktop will send the upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Uploaded {
    pub kind: UploadKind,
    pub name: String,
    pub size: u64,
}

/// `list_sessions`' result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sessions {
    pub sessions: Vec<Session>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// `resume_session`'s and `new_session`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resumed {
    pub tab_id: String,
    pub agent_ids: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct TerminalOpened {
    pub terminal: Terminal,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct TerminalAttached {
    pub offset: u64,
    pub snapshot: String,
}

// ── Events ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "event",
    content = "data",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    AgentsChanged(Agents),
    Snapshot {
        agent_id: String,
        epoch: u64,
        omitted: usize,
        items: Vec<Item>,
        #[serde(skip_serializing_if = "Option::is_none")]
        activity: Option<Activity>,
        #[serde(skip_serializing_if = "Option::is_none")]
        git: Option<Git>,
        #[serde(skip_serializing_if = "Option::is_none")]
        composer: Option<Composer>,
        #[serde(skip_serializing_if = "Option::is_none")]
        accounts: Option<Accounts>,
        #[serde(skip_serializing_if = "Option::is_none")]
        review: Option<Review>,
    },
    Patch {
        agent_id: String,
        epoch: u64,
        from: usize,
        items: Vec<Item>,
        running: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        activity: Option<Activity>,
        #[serde(skip_serializing_if = "Option::is_none")]
        git: Option<Git>,
        #[serde(skip_serializing_if = "Option::is_none")]
        composer: Option<Composer>,
        /// `Some(None)`, sent as `null`: no longer available.
        #[serde(skip_serializing_if = "Option::is_none")]
        accounts: Option<Option<Accounts>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        review: Option<Option<Review>>,
    },
    DialogOpened {
        agent_id: String,
        dialog: Dialog,
    },
    DialogClosed {
        agent_id: String,
        request_id: String,
    },
    /// The Pal the desktop shows; `None`, sent as `null`: none.
    Pal {
        pal: Option<Pal>,
    },
    TermOutput {
        terminal_id: String,
        offset: u64,
        data: String,
    },
    TermSize {
        terminal_id: String,
        cols: u16,
        rows: u16,
    },
    TermResync {
        terminal_id: String,
    },
    TermExit {
        terminal_id: String,
        code: Option<i32>,
    },
}

impl Event {
    /// The event as a text frame: `{"event", "data"}`.
    pub fn frame(&self) -> String {
        json!(self).to_string()
    }
}

// ── Types ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub root: String,
    /// Omitted when the person set neither attribute.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub tabs: Vec<Tab>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkspaceGroup {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
    pub collapsed: bool,
}

/// A workspace badge's attributes the person set: `color` as `#RRGGBB`,
/// `icon` as its snake_case name. An unset attribute is omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Badge {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// A tab restored but not opened yet has `started: false` and no agents.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tab {
    pub id: String,
    pub title: String,
    pub started: bool,
    pub agents: Vec<Agent>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub terminals: Vec<Terminal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Terminal {
    pub id: String,
    pub title: String,
    pub cwd: String,
    #[serde(flatten)]
    pub size: TerminalSize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Agent {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub state: AgentState,
    /// `None`, nothing going on, goes out as `"idle"`.
    #[serde(serialize_with = "light")]
    pub light: Option<Light>,
    pub running: bool,
    /// `None` when the agent's Gentle Shell doesn't report it.
    #[serde(serialize_with = "optional_mode")]
    pub mode: Option<PermissionMode>,
    pub dialogs: Vec<Dialog>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Starting,
    Ready,
    Failed,
}

/// A dialog or approval waiting on the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dialog {
    pub id: String,
    pub title: String,
    #[serde(flatten)]
    pub kind: DialogKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

impl Dialog {
    /// Fit the event with its actual envelope. `None` means the dialog must
    /// stay on the desktop: it is either too large or ambiguous to answer.
    pub fn fit(
        agent_id: &str,
        id: String,
        title: String,
        kind: DialogKind,
        timeout_ms: Option<u64>,
    ) -> Option<Self> {
        let mut limit = TEXT_LIMIT;
        let mut event = Event::DialogOpened {
            agent_id: agent_id.into(),
            dialog: Self {
                id,
                title,
                kind,
                timeout_ms,
                truncated: false,
            },
        };
        loop {
            let Event::DialogOpened { dialog, .. } = &mut event else {
                unreachable!();
            };
            if dialog.select_options_collide(limit) {
                return None;
            }
            dialog.cut(limit);
            if event.frame().len() <= MAX_FRAME {
                let Event::DialogOpened { dialog, .. } = event else {
                    unreachable!();
                };
                return Some(dialog);
            }
            if limit == 0 {
                return None;
            }
            limit /= 2;
        }
    }

    fn select_options_collide(&self, limit: usize) -> bool {
        let DialogKind::Select { options } = &self.kind else {
            return false;
        };
        if options.iter().all(|option| option.len() <= limit) {
            return false;
        }
        let mut originals = HashMap::new();
        options.iter().any(|option| {
            let head = head_slice(option, limit);
            // Shortening further cannot undo a prefix collision.
            originals
                .insert(head, option)
                .is_some_and(|previous| previous != option)
        })
    }

    /// Cut display text only. Inventory can use this even when the cut
    /// options collide, since replies use the options from `dialog_opened`.
    pub(super) fn cut(&mut self, limit: usize) {
        let mut cut = |text: &mut String| {
            let len = head_slice(text, limit).len();
            self.truncated |= len < text.len();
            text.truncate(len);
        };
        cut(&mut self.title);
        match &mut self.kind {
            DialogKind::Select { options } => {
                for option in options {
                    cut(option);
                }
            }
            DialogKind::Confirm { message } => cut(message),
            DialogKind::Input {
                placeholder: Some(text),
            }
            | DialogKind::Editor {
                prefill: Some(text),
            } => cut(text),
            _ => {}
        }
    }

    /// Translate the displayed text using the original options in the same
    /// order. A phone cannot submit an unlisted value for a truncated select.
    pub fn select_reply(&self, originals: &[String], value: String) -> Option<String> {
        let DialogKind::Select { options } = &self.kind else {
            return None;
        };
        if !self.truncated {
            return Some(value);
        }
        let index = options.iter().position(|option| option == &value)?;
        originals.get(index).cloned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DialogKind {
    Select {
        options: Vec<String>,
    },
    Confirm {
        message: String,
    },
    Input {
        #[serde(skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
    },
    Editor {
        #[serde(skip_serializing_if = "Option::is_none")]
        prefill: Option<String>,
    },
}

/// A saved conversation of a workspace's folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    /// Its name, or its first message when it has none.
    pub title: String,
    /// ISO 8601.
    pub modified: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_count: Option<u64>,
    /// The tab that already has it open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
}

fn light<S: Serializer>(light: &Option<Light>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(match light {
        Some(Light::NeedsYou) => "needs_you",
        Some(Light::Working) => "working",
        Some(Light::Subagents) => "subagents",
        Some(Light::Jobs) => "jobs",
        None => "idle",
    })
}

fn mode<S: Serializer>(mode: &PermissionMode, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(mode.id())
}

fn optional_mode<S: Serializer>(
    mode: &Option<PermissionMode>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match mode {
        Some(mode) => serializer.serialize_str(mode.id()),
        None => serializer.serialize_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::wire;

    fn parse(frame: Value) -> Result<Request, Rejected> {
        Request::parse(&frame.to_string())
    }

    fn method(frame: Value) -> Method {
        parse(frame).expect("a valid request").method
    }

    fn rejected(frame: &str) -> (Option<String>, ErrorCode) {
        let rejected = Request::parse(frame).expect_err("a rejected frame");
        assert!(!rejected.message.is_empty());
        (rejected.id, rejected.code)
    }

    fn frame_value(frame: String) -> Value {
        serde_json::from_str(&frame).expect("frames are JSON")
    }

    #[test]
    fn parses_terminal_requests_and_rejects_invalid_dimensions_or_input() {
        let request =
            |method, params| parse(json!({"id": "r", "method": method, "params": params}));
        let terminal_id = || "t".to_owned();
        for (name, params, expected) in [
            (
                "term_open",
                json!({"workspaceId":"w", "cols":2, "rows":1}),
                TerminalMethod::Open {
                    workspace_id: "w".into(),
                    size: TerminalSize { cols: 2, rows: 1 },
                },
            ),
            (
                "term_attach",
                json!({"terminalId":"t", "cols":500, "rows":300}),
                TerminalMethod::Attach {
                    terminal_id: terminal_id(),
                    size: TerminalSize {
                        cols: 500,
                        rows: 300,
                    },
                },
            ),
            (
                "term_input",
                json!({"terminalId":"t", "data":"é".repeat(32768)}),
                TerminalMethod::Input {
                    terminal_id: terminal_id(),
                    data: "é".repeat(32768),
                },
            ),
            (
                "term_resize",
                json!({"terminalId":"t", "cols":48, "rows":30}),
                TerminalMethod::Resize {
                    terminal_id: terminal_id(),
                    size: TerminalSize { cols: 48, rows: 30 },
                },
            ),
            (
                "term_detach",
                json!({"terminalId":"t"}),
                TerminalMethod::Detach {
                    terminal_id: terminal_id(),
                },
            ),
            (
                "term_close",
                json!({"terminalId":"t"}),
                TerminalMethod::Close {
                    terminal_id: terminal_id(),
                },
            ),
        ] {
            assert_eq!(
                request(name, params).unwrap(),
                Request {
                    id: "r".into(),
                    method: Method::Terminal(expected)
                }
            );
            let err = request(name, json!([])).unwrap_err();
            assert_eq!(
                (err.id.as_deref(), err.code, err.message.as_str()),
                (Some("r"), ErrorCode::BadRequest, "params must be an object")
            );
        }
        for (name, id) in [
            ("term_open", "workspaceId"),
            ("term_attach", "terminalId"),
            ("term_resize", "terminalId"),
        ] {
            for (cols, rows, expected) in [
                (1, 1, "cols must be between 2 and 500"),
                (501, 1, "cols must be between 2 and 500"),
                (2, 0, "rows must be between 1 and 300"),
                (2, 301, "rows must be between 1 and 300"),
            ] {
                let err = request(name, json!({(id):"t", "cols":cols, "rows":rows})).unwrap_err();
                assert_eq!(
                    (err.id.as_deref(), err.code, err.message.as_str()),
                    (Some("r"), ErrorCode::BadRequest, expected)
                );
            }
        }
        let err = request(
            "term_input",
            json!({"terminalId":"t", "data":"é".repeat(32769)}),
        )
        .unwrap_err();
        assert_eq!(
            (err.id.as_deref(), err.code, err.message.as_str()),
            (
                Some("r"),
                ErrorCode::BadRequest,
                "data must be at most 65536 bytes"
            )
        );
    }

    #[test]
    fn terminal_replies_inventory_and_events_have_the_documented_fields() {
        let terminal = Terminal {
            id: "t4".into(),
            title: "zsh".into(),
            cwd: "/project".into(),
            size: TerminalSize { cols: 48, rows: 30 },
        };
        let expected = json!({"id":"t4","title":"zsh","cwd":"/project","cols":48,"rows":30});
        assert_eq!(
            frame_value(result(
                "r20",
                &TerminalOpened {
                    terminal: terminal.clone()
                }
            )),
            json!({"id":"r20","result":{"terminal": expected}})
        );
        assert_eq!(
            frame_value(result(
                "r21",
                &TerminalAttached {
                    offset: 512,
                    snapshot: "\x1b[H\x1b[2Jprompt".into()
                }
            )),
            json!({"id":"r21","result":{"offset":512,"snapshot":"\x1b[H\x1b[2Jprompt"}})
        );
        let mut tab = Tab {
            id: "tab".into(),
            title: "zsh".into(),
            started: true,
            agents: vec![],
            terminals: vec![],
        };
        assert_eq!(
            json!(tab),
            json!({"id":"tab","title":"zsh","started":true,"agents":[]})
        );
        tab.terminals.push(terminal);
        assert_eq!(
            json!(tab),
            json!({"id":"tab","title":"zsh","started":true,"agents":[],"terminals":[expected]})
        );
        for (event, name, data) in [
            (
                Event::TermOutput {
                    terminal_id: "t4".into(),
                    offset: 512,
                    data: "bHMNCg==".into(),
                },
                "term_output",
                json!({"terminalId":"t4","offset":512,"data":"bHMNCg=="}),
            ),
            (
                Event::TermSize {
                    terminal_id: "t4".into(),
                    cols: 48,
                    rows: 30,
                },
                "term_size",
                json!({"terminalId":"t4","cols":48,"rows":30}),
            ),
            (
                Event::TermResync {
                    terminal_id: "t4".into(),
                },
                "term_resync",
                json!({"terminalId":"t4"}),
            ),
            (
                Event::TermExit {
                    terminal_id: "t4".into(),
                    code: None,
                },
                "term_exit",
                json!({"terminalId":"t4","code":null}),
            ),
            (
                Event::TermExit {
                    terminal_id: "t4".into(),
                    code: Some(5),
                },
                "term_exit",
                json!({"terminalId":"t4","code":5}),
            ),
        ] {
            assert_eq!(
                frame_value(event.frame()),
                json!({"event": name, "data": data})
            );
        }
    }

    #[test]
    fn parses_every_method_with_its_params() {
        let cases = [
            (
                json!({"id": "1", "method": "pair", "params": {"protocol": 1, "code": "abc", "device": {"name": "Pixel 8", "platform": "android"}}}),
                Method::Pair {
                    protocol: 1,
                    code: "abc".into(),
                    device: DeviceInfo {
                        name: "Pixel 8".into(),
                        platform: Platform::Android,
                    },
                },
            ),
            (
                json!({"id": "1", "method": "hello", "params": {"protocol": 1, "token": "t"}}),
                Method::Hello {
                    protocol: 1,
                    token: "t".into(),
                },
            ),
            (
                json!({"id": "1", "method": "list_agents"}),
                Method::ListAgents,
            ),
            (
                json!({"id": "1", "method": "list_agents", "params": {}}),
                Method::ListAgents,
            ),
            (
                json!({"id": "1", "method": "start_tab", "params": {"tabId": "t1"}}),
                Method::StartTab {
                    tab_id: "t1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "subscribe", "params": {"agentId": "a1"}}),
                Method::Subscribe {
                    agent_id: "a1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "unsubscribe", "params": {"agentId": "a1"}}),
                Method::Unsubscribe {
                    agent_id: "a1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "prompt", "params": {"agentId": "a1", "text": "run the tests"}}),
                Method::Prompt {
                    agent_id: "a1".into(),
                    text: "run the tests".into(),
                    attachments: vec![],
                },
            ),
            (
                json!({"id": "1", "method": "prompt", "params": {"agentId": "a1", "text": "look", "attachments": []}}),
                Method::Prompt {
                    agent_id: "a1".into(),
                    text: "look".into(),
                    attachments: vec![],
                },
            ),
            (
                json!({"id": "1", "method": "prompt", "params": {"agentId": "a1", "text": "", "attachments": ["u1", "u2"]}}),
                Method::Prompt {
                    agent_id: "a1".into(),
                    text: String::new(),
                    attachments: vec!["u1".into(), "u2".into()],
                },
            ),
            (
                json!({"id": "1", "method": "upload_begin", "params": {"agentId": "a1", "name": "report.pdf", "size": 1234}}),
                Method::UploadBegin {
                    agent_id: "a1".into(),
                    name: "report.pdf".into(),
                    size: 1234,
                },
            ),
            (
                json!({"id": "1", "method": "upload_chunk", "params": {"uploadId": "u1", "offset": 0, "data": "aGk="}}),
                Method::UploadChunk {
                    upload_id: "u1".into(),
                    offset: 0,
                    data: "aGk=".into(),
                },
            ),
            (
                json!({"id": "1", "method": "upload_end", "params": {"uploadId": "u1"}}),
                Method::UploadEnd {
                    upload_id: "u1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "upload_cancel", "params": {"uploadId": "u1"}}),
                Method::UploadCancel {
                    upload_id: "u1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "stop", "params": {"agentId": "a1"}}),
                Method::Stop {
                    agent_id: "a1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "answer", "params": {"agentId": "a1", "requestId": "r1", "value": "Yes"}}),
                Method::Answer {
                    agent_id: "a1".into(),
                    request_id: "r1".into(),
                    reply: Reply::Value("Yes".into()),
                },
            ),
            (
                json!({"id": "1", "method": "answer", "params": {"agentId": "a1", "requestId": "r1", "confirmed": false}}),
                Method::Answer {
                    agent_id: "a1".into(),
                    request_id: "r1".into(),
                    reply: Reply::Confirmed(false),
                },
            ),
            (
                json!({"id": "1", "method": "answer", "params": {"agentId": "a1", "requestId": "r1", "cancelled": true}}),
                Method::Answer {
                    agent_id: "a1".into(),
                    request_id: "r1".into(),
                    reply: Reply::Cancelled,
                },
            ),
            (
                json!({"id": "1", "method": "list_sessions", "params": {"workspaceId": "w1"}}),
                Method::ListSessions {
                    workspace_id: "w1".into(),
                    cursor: None,
                },
            ),
            (
                json!({"id": "1", "method": "list_sessions", "params": {"workspaceId": "w1", "cursor": "c2"}}),
                Method::ListSessions {
                    workspace_id: "w1".into(),
                    cursor: Some("c2".into()),
                },
            ),
            (
                json!({"id": "1", "method": "resume_session", "params": {"workspaceId": "w1", "sessionId": "s1"}}),
                Method::ResumeSession {
                    workspace_id: "w1".into(),
                    session_id: "s1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "new_session", "params": {"workspaceId": "w1"}}),
                Method::NewSession {
                    workspace_id: "w1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "close_session", "params": {"tabId": "t9"}}),
                Method::CloseSession {
                    tab_id: "t9".into(),
                },
            ),
            (
                json!({"id": "1", "method": "get_profiles", "params": {"agentId": "a3"}}),
                Method::GetProfiles {
                    agent_id: "a3".into(),
                },
            ),
            (
                json!({"id": "1", "method": "profile_action", "params": {"agentId": "a3", "op": "delete", "profile": "fast"}}),
                Method::ProfileAction {
                    agent_id: "a3".into(),
                    action: profiles::Action::Delete {
                        profile: "fast".into(),
                    },
                },
            ),
            (
                json!({"id": "1", "method": "usage_stats"}),
                Method::UsageStats {
                    range: StatsRange::All,
                    refresh: false,
                },
            ),
            (
                json!({"id": "1", "method": "usage_stats", "params": {}}),
                Method::UsageStats {
                    range: StatsRange::All,
                    refresh: false,
                },
            ),
            (
                json!({"id": "1", "method": "usage_stats", "params": {"range": "30d", "refresh": true}}),
                Method::UsageStats {
                    range: StatsRange::Month,
                    refresh: true,
                },
            ),
            (
                json!({"id": "1", "method": "usage_stats", "params": {"range": "7d"}}),
                Method::UsageStats {
                    range: StatsRange::Week,
                    refresh: false,
                },
            ),
            (
                json!({"id": "1", "method": "register_push", "params": {"expoToken": "ExponentPushToken[x]"}}),
                Method::RegisterPush {
                    expo_token: Some("ExponentPushToken[x]".into()),
                    language: None,
                },
            ),
            (
                json!({"id": "1", "method": "register_push", "params": {"expoToken": null}}),
                Method::RegisterPush {
                    expo_token: None,
                    language: None,
                },
            ),
            (
                json!({"id": "1", "method": "list_dir", "params": {"agentId": "a1", "path": ""}}),
                Method::ListDir {
                    agent_id: "a1".into(),
                    path: String::new(),
                },
            ),
            (
                json!({"id": "1", "method": "list_dir", "params": {"agentId": "a1", "path": "crates/core"}}),
                Method::ListDir {
                    agent_id: "a1".into(),
                    path: "crates/core".into(),
                },
            ),
            (
                json!({"id": "1", "method": "engram_memories", "params": {"agentId": "a1", "scope": "all", "query": "auth", "limit": 120}}),
                Method::EngramMemories {
                    agent_id: "a1".into(),
                    query: engram::Query {
                        scope: engram::Scope::All,
                        query: "auth".into(),
                        limit: 120,
                    },
                },
            ),
            (
                json!({"id": "1", "method": "engram_memory", "params": {"agentId": "a1", "id": 42}}),
                Method::EngramMemory {
                    agent_id: "a1".into(),
                    id: 42,
                },
            ),
            (
                json!({"id": "1", "method": "engram_sync", "params": {"agentId": "a1"}}),
                Method::EngramSync {
                    agent_id: "a1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "engram_unignore", "params": {"agentId": "a1"}}),
                Method::EngramUnignore {
                    agent_id: "a1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "cancel_job", "params": {"agentId": "a1", "jobId": "job-1"}}),
                Method::CancelJob {
                    agent_id: "a1".into(),
                    job_id: "job-1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "get_subagent_activity", "params": {"agentId": "a1", "subagentId": "task-2", "extra": 1}}),
                Method::GetSubagentActivity {
                    agent_id: "a1".into(),
                    subagent_id: "task-2".into(),
                },
            ),
            (
                json!({"id": "1", "method": "list_previews", "params": {"agentId": "a1", "extra": 1}}),
                Method::ListPreviews {
                    agent_id: "a1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "open_preview", "params": {"agentId": "a1", "previewId": "p1"}}),
                Method::OpenPreview {
                    agent_id: "a1".into(),
                    preview_id: "p1".into(),
                },
            ),
            (
                json!({"id": "1", "method": "genui_surfaces", "params": {"agentId": "a1"}}),
                Method::GenuiSurfaces {
                    agent_id: "a1".into(),
                    id: None,
                },
            ),
            (
                json!({"id": "1", "method": "genui_surfaces", "params": {"agentId": "a1", "id": "ui-2"}}),
                Method::GenuiSurfaces {
                    agent_id: "a1".into(),
                    id: Some("ui-2".into()),
                },
            ),
            (
                json!({"id": "1", "method": "genui_event", "params": {"agentId": "a1", "id": "ui-2",
                    "version": 3, "changes": [], "summary": ["Sorted"], "spec": {"rows": []}, "note": "n"}}),
                Method::GenuiEvent {
                    agent_id: "a1".into(),
                    event: genui::Event {
                        id: "ui-2".into(),
                        version: 3,
                        changes: vec![],
                        summary: vec!["Sorted".into()],
                        spec: json!({"rows": []}),
                        note: Some("n".into()),
                    },
                },
            ),
            (
                json!({"id": "1", "method": "set_model", "params": {"agentId": "a1", "model": "gpt-5"}}),
                Method::SetModel {
                    agent_id: "a1".into(),
                    model: "gpt-5".into(),
                    provider: None,
                },
            ),
            (
                json!({"id": "1", "method": "set_model", "params": {"agentId": "a1", "model": "gpt-5", "provider": "openai"}}),
                Method::SetModel {
                    agent_id: "a1".into(),
                    model: "gpt-5".into(),
                    provider: Some("openai".into()),
                },
            ),
            (
                json!({"id": "1", "method": "set_thinking_level", "params": {"agentId": "a1", "level": "high"}}),
                Method::SetThinkingLevel {
                    agent_id: "a1".into(),
                    level: "high".into(),
                },
            ),
            (
                json!({"id": "1", "method": "compact", "params": {"agentId": "a1"}}),
                Method::Compact {
                    agent_id: "a1".into(),
                },
            ),
        ];
        for (frame, expected) in cases {
            assert_eq!(method(frame.clone()), expected, "{frame}");
        }
        assert_eq!(
            parse(json!({"id": "r7", "method": "list_agents"}))
                .unwrap()
                .id,
            "r7"
        );
    }

    #[test]
    fn parses_every_permission_mode_by_its_id() {
        for mode in PermissionMode::ALL {
            let frame = json!({"id": "1", "method": "set_permission_mode", "params": {"agentId": "a1", "mode": mode.id()}});
            assert_eq!(
                method(frame),
                Method::SetPermissionMode {
                    agent_id: "a1".into(),
                    mode,
                }
            );
        }
    }

    #[test]
    fn push_registration_requires_an_explicit_string_or_null() {
        for params in [json!({}), json!({"expoToken": 7})] {
            let error = parse(json!({"id": "push", "method": "register_push", "params": params}))
                .unwrap_err();
            assert_eq!(error.id.as_deref(), Some("push"));
            assert_eq!(error.code, ErrorCode::BadRequest);
        }
    }

    #[test]
    fn usage_stats_rejects_a_bad_range_or_refresh() {
        for params in [
            json!({"range": "90d"}),
            json!({"range": ""}),
            json!({"range": null}),
            json!({"range": 7}),
            json!({"refresh": "yes"}),
            json!({"refresh": null}),
        ] {
            let error =
                parse(json!({"id": "u", "method": "usage_stats", "params": params})).unwrap_err();
            assert_eq!(error.id.as_deref(), Some("u"), "{params}");
            assert_eq!(error.code, ErrorCode::BadRequest, "{params}");
        }
        let error = parse(json!({"id": "u", "method": "usage_stats", "params": {"range": "90d"}}))
            .unwrap_err();
        assert_eq!(error.message, r#"range must be "all", "30d" or "7d""#);
    }

    #[test]
    fn usage_stats_rejects_explicit_null_params() {
        let error =
            Request::parse(r#"{"id":"u","method":"usage_stats","params":null}"#).unwrap_err();
        assert_eq!(error.id.as_deref(), Some("u"));
        assert_eq!(error.code, ErrorCode::BadRequest);
        assert_eq!(error.message, "params must be an object");
    }

    #[test]
    fn new_remote_methods_reject_positional_params() {
        for (method, params) in [
            ("usage_stats", json!([])),
            ("usage_stats", json!(["7d", true])),
            ("usage_stats", json!(null)),
            ("new_session", json!(["w1"])),
            ("new_session", json!(null)),
            ("close_session", json!(["t9"])),
            ("close_session", json!(null)),
        ] {
            let error = parse(json!({"id": "p", "method": method, "params": params})).unwrap_err();
            assert_eq!(error.id.as_deref(), Some("p"), "{method} {params}");
            assert_eq!(error.code, ErrorCode::BadRequest, "{method} {params}");
            assert_eq!(
                error.message, "params must be an object",
                "{method} {params}"
            );
        }
        // Unknown object fields are still ignored.
        assert_eq!(
            parse(json!({"id": "p", "method": "new_session", "params": {"workspaceId": "w1", "extra": 1}}))
                .unwrap()
                .method,
            Method::NewSession {
                workspace_id: "w1".into()
            }
        );
    }

    #[test]
    fn close_session_requires_a_tab_id() {
        for params in [json!({}), json!({"tabId": 9}), json!({"agentId": "a3"})] {
            let error =
                parse(json!({"id": "x", "method": "close_session", "params": params})).unwrap_err();
            assert_eq!(error.id.as_deref(), Some("x"), "{params}");
            assert_eq!(error.code, ErrorCode::BadRequest, "{params}");
        }
        // Unknown object fields are ignored.
        assert_eq!(
            parse(
                json!({"id": "x", "method": "close_session", "params": {"tabId": "t9", "extra": 1}})
            )
            .unwrap()
            .method,
            Method::CloseSession {
                tab_id: "t9".into()
            }
        );
    }

    #[test]
    fn new_session_requires_a_workspace_id() {
        for params in [json!({}), json!({"workspaceId": 1}), json!(null)] {
            let error =
                parse(json!({"id": "n", "method": "new_session", "params": params})).unwrap_err();
            assert_eq!(error.code, ErrorCode::BadRequest, "{params}");
        }
    }

    #[test]
    fn workspace_group_methods_accept_the_documented_objects() {
        for (method, params) in [
            (
                "create_workspace_group",
                json!({"workspaceId": "w1", "name": "  Work "}),
            ),
            (
                "create_workspace_group",
                json!({"workspaceId": "w1", "name": "Work", "badge": {"icon": "map_pin", "color": null}}),
            ),
            (
                "update_workspace_group",
                json!({"groupId": "g1", "name": "Office"}),
            ),
            (
                "update_workspace_group",
                json!({"groupId": "g1", "badge": {"icon": null}}),
            ),
            (
                "update_workspace_group",
                json!({"groupId": "g1", "badge": {}}),
            ),
            ("delete_workspace_group", json!({"groupId": "g1"})),
            (
                "move_workspace_to_group",
                json!({"workspaceId": "w1", "groupId": "g1"}),
            ),
            (
                "move_workspace_to_group",
                json!({"workspaceId": "w1", "groupId": null}),
            ),
        ] {
            assert_eq!(
                parse(json!({"id": "g", "method": method, "params": params}))
                    .unwrap()
                    .id,
                "g"
            );
        }
    }

    #[test]
    fn workspace_group_methods_keep_badge_clear_distinct_from_omission() {
        let params = json!({"groupId": "g1", "name": "  Team  ", "badge": {"icon": null}});
        assert_eq!(
            parse(json!({"id": "g", "method": "update_workspace_group", "params": params}))
                .unwrap()
                .method,
            Method::WorkspaceGroup(WorkspaceGroupMethod::Update {
                group_id: "g1".into(),
                name: Some("Team".into()),
                badge: GroupBadgePatch {
                    icon: Some(None),
                    color: None
                },
            })
        );
        assert_eq!(
            parse(json!({"id": "g", "method": "move_workspace_to_group", "params": {"workspaceId": "w1", "groupId": null}})).unwrap().method,
            Method::WorkspaceGroup(WorkspaceGroupMethod::Move { workspace_id: "w1".into(), group_id: None })
        );
    }

    #[test]
    fn workspace_group_methods_reject_missing_malformed_and_empty_fields() {
        for (method, params) in [
            ("create_workspace_group", json!({"name": "Work"})),
            (
                "create_workspace_group",
                json!({"workspaceId": 1, "name": "Work"}),
            ),
            ("create_workspace_group", json!({"workspaceId": "w1"})),
            (
                "create_workspace_group",
                json!({"workspaceId": "w1", "name": " \t "}),
            ),
            (
                "create_workspace_group",
                json!({"workspaceId": "w1", "name": "Work", "badge": null}),
            ),
            ("update_workspace_group", json!({"name": "Work"})),
            ("update_workspace_group", json!({"groupId": "g1"})),
            (
                "update_workspace_group",
                json!({"groupId": "g1", "name": " \t "}),
            ),
            (
                "update_workspace_group",
                json!({"groupId": "g1", "name": null, "badge": {}}),
            ),
            (
                "update_workspace_group",
                json!({"groupId": "g1", "badge": []}),
            ),
            (
                "update_workspace_group",
                json!({"groupId": "g1", "badge": {"icon": 1}}),
            ),
            (
                "update_workspace_group",
                json!({"groupId": "g1", "badge": {"color": false}}),
            ),
            ("delete_workspace_group", json!({})),
            ("delete_workspace_group", json!({"groupId": null})),
            ("delete_workspace_group", json!(["g1"])),
            ("move_workspace_to_group", json!({"groupId": null})),
            ("move_workspace_to_group", json!({"workspaceId": "w1"})),
            (
                "move_workspace_to_group",
                json!({"workspaceId": "w1", "groupId": true}),
            ),
        ] {
            let error = parse(json!({"id": "g", "method": method, "params": params})).unwrap_err();
            assert_eq!(error.id.as_deref(), Some("g"), "{method} {params}");
            assert_eq!(error.code, ErrorCode::BadRequest, "{method} {params}");
        }
    }

    #[test]
    fn profile_methods_reject_malformed_params() {
        for (method, params) in [
            ("get_profiles", json!({})),
            ("get_profiles", json!(["a3"])),
            ("profile_action", json!({"agentId": "a3"})),
            ("profile_action", json!({"agentId": "a3", "op": "fly"})),
            ("profile_action", json!(["a3", "unlink"])),
        ] {
            let error = parse(json!({"id": "p", "method": method, "params": params})).unwrap_err();
            assert_eq!(error.id.as_deref(), Some("p"), "{method} {params}");
            assert_eq!(error.code, ErrorCode::BadRequest, "{method} {params}");
        }
    }

    #[test]
    fn genui_methods_reject_malformed_params() {
        for (method, params) in [
            ("genui_surfaces", json!(["a1"])),
            ("genui_surfaces", json!(null)),
            ("genui_surfaces", json!({})),
            (
                "genui_surfaces",
                json!({"agentId": "a1", "id": "Not a slug"}),
            ),
            ("genui_event", json!(["a1", "ui-1", 1, [], [], {}])),
            ("genui_event", json!(null)),
            (
                "genui_event",
                json!({"agentId": "a1", "id": "ui-1", "version": 1, "changes": [], "summary": [], "spec": []}),
            ),
            (
                "genui_event",
                json!({"agentId": "a1", "id": "ui-1", "version": -1, "changes": [], "summary": [], "spec": {}}),
            ),
        ] {
            let error = parse(json!({"id": "g", "method": method, "params": params})).unwrap_err();
            assert_eq!(error.id.as_deref(), Some("g"), "{method} {params}");
            assert_eq!(error.code, ErrorCode::BadRequest, "{method} {params}");
        }
        // Omitted params are not an object either.
        let error = Request::parse(r#"{"id":"g","method":"genui_surfaces"}"#).unwrap_err();
        assert_eq!(error.message, "params must be an object");
    }

    #[test]
    fn pal_sprite_names_the_sheet_and_an_offset() {
        assert_eq!(
            method(
                json!({"id": "s", "method": "pal_sprite", "params": {"sprite": "ab12", "offset": 524288, "extra": 1}})
            ),
            Method::PalSprite {
                sprite: "ab12".into(),
                offset: 524288,
            }
        );
        for params in [
            json!({"sprite": "ab12"}),
            json!({"offset": 0}),
            json!({"sprite": "", "offset": 0}),
            json!({"sprite": "ab12", "offset": -1}),
            json!(["ab12", 0]),
        ] {
            let error =
                parse(json!({"id": "s", "method": "pal_sprite", "params": params})).unwrap_err();
            assert_eq!(error.id.as_deref(), Some("s"), "{params}");
            assert_eq!(error.code, ErrorCode::BadRequest, "{params}");
        }
    }

    #[test]
    fn transcript_image_names_an_image_or_a_markdown_source() {
        assert_eq!(
            method(json!({"id": "i", "method": "transcript_image",
                "params": {"agentId": "a1", "image": "ab12", "offset": 524288, "extra": 1}})),
            Method::TranscriptImage {
                agent_id: "a1".into(),
                source: images::Source::Image("ab12".into()),
                offset: 524288,
            }
        );
        // A source is any non-empty text; the app decides what it serves.
        let long = "x".repeat(513);
        assert_eq!(
            method(json!({"id": "i", "method": "transcript_image",
                "params": {"agentId": "a1", "src": long, "offset": 0}})),
            Method::TranscriptImage {
                agent_id: "a1".into(),
                source: images::Source::Src(long.clone()),
                offset: 0,
            }
        );
        for params in [
            json!({"agentId": "a1", "offset": 0}),
            json!({"agentId": "a1", "image": "ab12", "src": "a.png", "offset": 0}),
            json!({"agentId": "a1", "image": "", "offset": 0}),
            json!({"agentId": "a1", "image": long, "offset": 0}),
            json!({"agentId": "a1", "src": "", "offset": 0}),
            json!({"agentId": "a1", "image": 7, "offset": 0}),
            json!({"agentId": "a1", "image": "ab12"}),
            json!({"agentId": "a1", "image": "ab12", "offset": -1}),
            json!({"agentId": "", "image": "ab12", "offset": 0}),
            json!({"agentId": long, "image": "ab12", "offset": 0}),
            json!({"image": "ab12", "offset": 0}),
            json!(["a1", "ab12", 0]),
            Value::Null,
        ] {
            let error = parse(json!({"id": "i", "method": "transcript_image", "params": params}))
                .unwrap_err();
            assert_eq!(error.id.as_deref(), Some("i"), "{params}");
            assert_eq!(error.code, ErrorCode::BadRequest, "{params}");
        }
    }

    #[test]
    fn an_unknown_method_is_rejected_with_its_id() {
        assert_eq!(
            rejected(r#"{"id": "9", "method": "format_disk", "params": {}}"#),
            (Some("9".into()), ErrorCode::UnknownMethod)
        );
    }

    #[test]
    fn an_explicit_null_session_cursor_is_not_omission() {
        let parse = |params| {
            Request::parse(&json!({"id":"r","method":"list_sessions","params":params}).to_string())
        };
        assert_eq!(
            parse(json!({"workspaceId":"w"})).unwrap().method,
            Method::ListSessions {
                workspace_id: "w".into(),
                cursor: None
            }
        );
        assert_eq!(
            parse(json!({"workspaceId":"w","cursor":"50"}))
                .unwrap()
                .method,
            Method::ListSessions {
                workspace_id: "w".into(),
                cursor: Some("50".into())
            }
        );
        let rejected = parse(json!({"workspaceId":"w","cursor":null})).unwrap_err();
        assert_eq!(rejected.id.as_deref(), Some("r"));
        assert_eq!(rejected.code, ErrorCode::BadRequest);
        assert_eq!(
            rejected.message,
            "Bad params: invalid type: null, expected a string"
        );
    }

    #[test]
    fn a_request_id_longer_than_256_bytes_is_not_echoed() {
        let id = "é".repeat(128);
        let parse = |id: &str, method: &str| {
            Request::parse(
                &json!({"id":id,"method":method,"params":{"protocol":1,"token":"test"}})
                    .to_string(),
            )
        };
        assert_eq!(parse(&id, "list_agents").unwrap().id, id);
        let too_long = format!("{id}x");
        for method in ["hello", "list_agents", "list_sessions", "future_method"] {
            let rejected = parse(&too_long, method).unwrap_err();
            assert_eq!(rejected.id, None);
            assert_eq!(rejected.code, ErrorCode::BadRequest);
            assert_eq!(rejected.message, "A request id must be at most 256 bytes");
        }
    }

    #[test]
    fn a_frame_sized_unknown_method_gets_a_bounded_error() {
        let envelope = json!({"id":"r","method":""}).to_string();
        let frame = json!({"id":"r","method":"a".repeat(MAX_FRAME - envelope.len())}).to_string();
        assert_eq!(frame.len(), MAX_FRAME);
        let rejected = Request::parse(&frame).unwrap_err();
        let reply = error(
            rejected.id.as_deref(),
            rejected.code,
            &rejected.message,
            None,
        );
        assert!(reply.len() <= MAX_FRAME);
        assert_eq!(
            serde_json::from_str::<Value>(&reply).unwrap(),
            json!({"id":"r","error":{"code":"unknown_method","message":"Error details exceed the frame limit"}})
        );
    }

    #[test]
    fn malformed_frames_are_bad_requests() {
        let bad = |frame: &str| rejected(frame);
        // Without an id to echo, the error goes out with `id: null`.
        assert_eq!(bad("not json"), (None, ErrorCode::BadRequest));
        assert_eq!(bad(r#"["prompt"]"#), (None, ErrorCode::BadRequest));
        assert_eq!(
            bad(r#"{"method": "list_agents"}"#),
            (None, ErrorCode::BadRequest)
        );
        let with_id = |frame: &str| {
            assert_eq!(
                bad(frame),
                (Some("1".into()), ErrorCode::BadRequest),
                "{frame}"
            )
        };
        with_id(r#"{"id": "1"}"#);
        with_id(r#"{"id": "1", "method": "prompt", "params": {"agentId": "a1"}}"#);
        with_id(r#"{"id": "1", "method": "prompt", "params": {"agentId": 3, "text": "x"}}"#);
        with_id(
            r#"{"id": "1", "method": "pair", "params": {"protocol": 1, "code": "c", "device": {"name": "n", "platform": "symbian"}}}"#,
        );
        with_id(
            r#"{"id": "1", "method": "set_permission_mode", "params": {"agentId": "a1", "mode": "SUPER-YOLO"}}"#,
        );
        with_id(
            r#"{"id": "1", "method": "set_permission_mode", "params": {"agentId": "a1", "mode": "turbo"}}"#,
        );
    }

    #[test]
    fn an_answer_carries_exactly_one_reply() {
        let answer = |reply: Value| {
            let mut params = json!({"agentId": "a1", "requestId": "r1"});
            for (key, value) in reply.as_object().unwrap() {
                params[key] = value.clone();
            }
            rejected(&json!({"id": "1", "method": "answer", "params": params}).to_string())
        };
        let bad = (Some("1".to_string()), ErrorCode::BadRequest);
        assert_eq!(answer(json!({})), bad);
        assert_eq!(answer(json!({"value": "a", "confirmed": true})), bad);
        assert_eq!(answer(json!({"confirmed": true, "cancelled": true})), bad);
        assert_eq!(answer(json!({"cancelled": false})), bad);
    }

    #[test]
    fn results_and_errors_echo_the_request_id() {
        assert_eq!(
            frame_value(result("r7", &json!({}))),
            json!({"id": "r7", "result": {}})
        );
        assert_eq!(
            frame_value(result(
                "r1",
                &Paired {
                    token: "tok".into(),
                    device: DeviceRef { id: "d1".into() },
                    desktop: Desktop {
                        name: "MacBook".into(),
                        version: "2.9.0".into(),
                    },
                }
            )),
            json!({"id": "r1", "result": {"token": "tok", "device": {"id": "d1"}, "desktop": {"name": "MacBook", "version": "2.9.0"}}})
        );
        assert_eq!(
            frame_value(error(Some("r7"), ErrorCode::NotFound, "No agent a3", None)),
            json!({"id": "r7", "error": {"code": "not_found", "message": "No agent a3"}})
        );
        assert_eq!(
            frame_value(error(
                None,
                ErrorCode::UnsupportedProtocol,
                "Update Osdy Code Go",
                Some(json!({"supported": [VERSION]}))
            )),
            json!({"id": null, "error": {"code": "unsupported_protocol", "message": "Update Osdy Code Go", "data": {"supported": [1]}}})
        );
    }

    fn value(result: impl Serialize) -> Value {
        serde_json::to_value(result).unwrap()
    }

    #[test]
    fn results_name_their_fields_as_the_contract_does() {
        assert_eq!(
            value(&Welcome {
                device: DeviceRef { id: "d1".into() },
                desktop: Desktop {
                    name: "PC".into(),
                    version: "2.9.0".into()
                },
            }),
            json!({"device": {"id": "d1"}, "desktop": {"name": "PC", "version": "2.9.0"}})
        );
        assert_eq!(
            value(&Started {
                agent_ids: vec!["a1".into()]
            }),
            json!({"agentIds": ["a1"]})
        );
        assert_eq!(
            value(&ModeSet {
                mode: PermissionMode::SuperYolo,
                persisted: true
            }),
            json!({"mode": "super-yolo", "persisted": true})
        );
        assert_eq!(
            value(&Sessions {
                sessions: vec![
                    Session {
                        id: "s1".into(),
                        title: "Fix login".into(),
                        modified: "2026-12-07T10:00:00Z".into(),
                        message_count: Some(12),
                        tab_id: Some("t1".into()),
                    },
                    Session {
                        id: "s2".into(),
                        title: "Old".into(),
                        modified: "2026-12-01T09:00:00Z".into(),
                        message_count: None,
                        tab_id: None,
                    },
                ],
                next_cursor: Some("c2".into()),
            }),
            json!({"sessions": [
                {"id": "s1", "title": "Fix login", "modified": "2026-12-07T10:00:00Z", "messageCount": 12, "tabId": "t1"},
                {"id": "s2", "title": "Old", "modified": "2026-12-01T09:00:00Z"}
            ], "nextCursor": "c2"})
        );
        assert_eq!(
            value(&Sessions {
                sessions: vec![],
                next_cursor: None
            }),
            json!({"sessions": []})
        );
        assert_eq!(
            value(&Resumed {
                tab_id: "t1".into(),
                agent_ids: vec!["a1".into()]
            }),
            json!({"tabId": "t1", "agentIds": ["a1"]})
        );
    }

    fn agent(light: Option<Light>, mode: Option<PermissionMode>, dialogs: Vec<Dialog>) -> Agent {
        Agent {
            id: "a1".into(),
            title: "Fix the login flow".into(),
            cwd: "/Users/osdy/project".into(),
            state: AgentState::Ready,
            light,
            running: true,
            mode,
            dialogs,
        }
    }

    #[test]
    fn a_large_select_fits_the_frame_with_every_option() {
        let options = (0..200)
            .map(|index| format!("{index:03}{}", "x".repeat(16 * 1024 - 3)))
            .collect::<Vec<_>>();
        let frame = Event::DialogOpened {
            agent_id: "a1".into(),
            dialog: Dialog::fit(
                "a1",
                "req".into(),
                "t".repeat(16 * 1024),
                DialogKind::Select { options },
                None,
            )
            .unwrap(),
        }
        .frame();
        assert!(frame.len() <= MAX_FRAME, "frame was {} bytes", frame.len());
        let frame: Value = serde_json::from_str(&frame).unwrap();
        let dialog = &frame["data"]["dialog"];
        assert_eq!(dialog["truncated"], true);
        assert_eq!(dialog["title"], "t".repeat(4096));
        let options = dialog["options"].as_array().unwrap();
        assert_eq!(options.len(), 200);
        for (index, option) in options.iter().enumerate() {
            assert_eq!(option, &format!("{index:03}{}", "x".repeat(4096 - 3)));
        }
    }

    #[test]
    fn cut_select_options_that_collide_stay_on_the_desktop() {
        let options = (0..200)
            .map(|index| {
                let prefix = if index < 2 { 0 } else { index };
                format!(
                    "{prefix:03}{}{index:03}{}",
                    "x".repeat(5000),
                    "x".repeat(16 * 1024 - 5006)
                )
            })
            .collect();
        assert!(
            Dialog::fit(
                "a1",
                "req".into(),
                "Choose".into(),
                DialogKind::Select { options },
                None
            )
            .is_none()
        );
    }

    #[test]
    fn an_oversized_dialog_with_no_text_left_to_cut_stays_on_the_desktop() {
        assert!(
            Dialog::fit(
                "a1",
                "r".repeat(MAX_FRAME),
                String::new(),
                DialogKind::Input { placeholder: None },
                None
            )
            .is_none()
        );
    }

    #[test]
    fn a_truncated_select_reply_maps_to_the_original_option() {
        let choice = "a".repeat(16 * 1024 - 1);
        let originals = vec![format!("{choice}é"), "Other".into()];
        let dialog = Dialog::fit(
            "a1",
            "req".into(),
            "Choose".into(),
            DialogKind::Select {
                options: originals.clone(),
            },
            None,
        )
        .unwrap();
        assert_eq!(
            dialog.select_reply(&originals, choice),
            Some(originals[0].clone())
        );
        assert_eq!(
            dialog.select_reply(&originals, "Other".into()),
            Some("Other".into())
        );
        assert_eq!(dialog.select_reply(&originals, originals[0].clone()), None);
    }

    #[test]
    fn dialog_text_keeps_the_head_on_a_utf8_boundary() {
        let head = "a".repeat(16 * 1024 - 1);
        let long = format!("{head}é");
        let exact = "b".repeat(16 * 1024);
        for (kind, field, expected) in [
            (
                DialogKind::Confirm {
                    message: long.clone(),
                },
                "message",
                json!(head),
            ),
            (
                DialogKind::Select {
                    options: vec![exact.clone(), long.clone()],
                },
                "options",
                json!([exact, head]),
            ),
            (
                DialogKind::Input {
                    placeholder: Some(long.clone()),
                },
                "placeholder",
                json!(head),
            ),
            (
                DialogKind::Editor {
                    prefill: Some(long.clone()),
                },
                "prefill",
                json!(head),
            ),
        ] {
            let dialog = Dialog::fit("a1", "req".into(), long.clone(), kind, Some(25)).unwrap();
            let frame = serde_json::to_value(dialog).unwrap();
            assert_eq!(frame["title"], head);
            assert_eq!(frame[field], expected);
            assert_eq!(frame["truncated"], true);
            assert_eq!(frame["id"], "req");
            assert_eq!(frame["timeoutMs"], 25);
        }
        let dialog = Dialog::fit(
            "a1",
            "req".into(),
            exact.clone(),
            DialogKind::Select {
                options: vec![exact.clone()],
            },
            None,
        )
        .unwrap();
        let frame = serde_json::to_value(dialog).unwrap();
        assert_eq!(
            frame,
            json!({"id":"req","kind":"select","title":exact,"options":[exact]})
        );
    }

    #[test]
    fn workspaces_tabs_and_agents_serialize_as_the_contract_shows() {
        let confirm = Dialog {
            id: "req-12".into(),
            title: "Run rm -rf build?".into(),
            kind: DialogKind::Confirm {
                message: "The agent wants to run a command".into(),
            },
            timeout_ms: Some(30_000),
            truncated: false,
        };
        let event = Event::AgentsChanged(Agents {
            groups: vec![],
            workspaces: vec![Workspace {
                id: "w1".into(),
                name: "osdy".into(),
                root: "/Users/osdy/project".into(),
                badge: None,
                group: None,
                tabs: vec![
                    Tab {
                        id: "t1".into(),
                        title: "Login".into(),
                        started: true,
                        agents: vec![agent(
                            Some(Light::NeedsYou),
                            Some(PermissionMode::Yolo),
                            vec![confirm],
                        )],
                        terminals: vec![],
                    },
                    Tab {
                        id: "t2".into(),
                        title: "Docs".into(),
                        started: false,
                        agents: vec![],
                        terminals: vec![],
                    },
                ],
            }],
        });
        assert_eq!(
            frame_value(event.frame()),
            json!({"event": "agents_changed", "data": {"groups": [], "workspaces": [{
                "id": "w1", "name": "osdy", "root": "/Users/osdy/project",
                "tabs": [
                    {"id": "t1", "title": "Login", "started": true, "agents": [{
                        "id": "a1", "title": "Fix the login flow", "cwd": "/Users/osdy/project",
                        "state": "ready", "light": "needs_you", "running": true, "mode": "yolo",
                        "dialogs": [{"id": "req-12", "title": "Run rm -rf build?", "kind": "confirm",
                                     "message": "The agent wants to run a command", "timeoutMs": 30000}]
                    }]},
                    {"id": "t2", "title": "Docs", "started": false, "agents": []}
                ]
            }]}})
        );
    }

    #[test]
    fn every_light_state_and_missing_mode_has_its_wire_name() {
        let lights = [
            (Some(Light::NeedsYou), "needs_you"),
            (Some(Light::Working), "working"),
            (Some(Light::Subagents), "subagents"),
            (Some(Light::Jobs), "jobs"),
            (None, "idle"),
        ];
        for (light, name) in lights {
            let value = serde_json::to_value(agent(light, None, vec![])).unwrap();
            assert_eq!(value["light"], name);
            assert_eq!(value["mode"], Value::Null);
        }
        for (state, name) in [
            (AgentState::Starting, "starting"),
            (AgentState::Ready, "ready"),
            (AgentState::Failed, "failed"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), name);
        }
    }

    #[test]
    fn each_dialog_kind_carries_only_its_own_fields() {
        let dialog = |kind, timeout_ms| {
            serde_json::to_value(Dialog {
                id: "r".into(),
                title: "T".into(),
                kind,
                timeout_ms,
                truncated: false,
            })
            .unwrap()
        };
        assert_eq!(
            dialog(
                DialogKind::Select {
                    options: vec!["Yes".into(), "No".into()]
                },
                None
            ),
            json!({"id": "r", "title": "T", "kind": "select", "options": ["Yes", "No"]})
        );
        assert_eq!(
            dialog(DialogKind::Input { placeholder: None }, None),
            json!({"id": "r", "title": "T", "kind": "input"})
        );
        assert_eq!(
            dialog(
                DialogKind::Input {
                    placeholder: Some("Name".into())
                },
                None
            ),
            json!({"id": "r", "title": "T", "kind": "input", "placeholder": "Name"})
        );
        assert_eq!(
            dialog(
                DialogKind::Editor {
                    prefill: Some("draft".into())
                },
                Some(5)
            ),
            json!({"id": "r", "title": "T", "kind": "editor", "prefill": "draft", "timeoutMs": 5})
        );
    }

    #[test]
    fn job_output_requires_nonempty_bounded_string_ids() {
        for params in [
            json!({"jobId":"job-1"}),
            json!({"agentId":"a1","jobId":1}),
            json!({"agentId":"","jobId":"job-1"}),
            json!({"agentId":"a1","jobId":""}),
            json!({"agentId":"a1","jobId":"é".repeat(257)}),
        ] {
            let request = json!({"id":"j","method":"get_job_output","params":params});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("j"));
            assert_eq!(rejected.code, ErrorCode::BadRequest);
        }
        let request = json!({"id":"j","method":"get_job_output","params":{"agentId":"a1","jobId":"é".repeat(256)}});
        assert!(Request::parse(&request.to_string()).is_ok());
    }

    #[test]
    fn subagent_activity_rejects_bad_params() {
        for params in [
            json!({"agentId": "a1"}),
            json!({"subagentId": "task-2"}),
            json!({"agentId": "a1", "subagentId": 2}),
            json!({"agentId": "", "subagentId": "task-2"}),
            json!({"agentId": "a1", "subagentId": ""}),
            json!({"agentId": "a1", "subagentId": "t".repeat(513)}),
            json!(["a1", "task-2"]),
        ] {
            let request = json!({"id": "s", "method": "get_subagent_activity", "params": params});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("s"), "{params}");
            assert_eq!(rejected.code, ErrorCode::BadRequest, "{params}");
        }
        let request = json!({"id":"s","method":"get_subagent_activity","params":{"agentId":"a1","subagentId":"é".repeat(256)}});
        assert!(Request::parse(&request.to_string()).is_ok());
    }

    #[test]
    fn cancel_job_rejects_bad_params() {
        for params in [
            json!({"agentId": "a1"}),
            json!({"jobId": "job-1"}),
            json!({"agentId": "", "jobId": "job-1"}),
            json!({"agentId": "a1", "jobId": ""}),
            json!({"agentId": "a1", "jobId": "j".repeat(513)}),
            json!(["a1", "job-1"]),
        ] {
            let request = json!({"id": "c", "method": "cancel_job", "params": params});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("c"), "{params}");
            assert_eq!(rejected.code, ErrorCode::BadRequest, "{params}");
        }
    }

    #[test]
    fn engram_requests_reject_bad_params() {
        for (method, params) in [
            ("engram_memories", json!({"agentId":"a1"})),
            ("engram_memories", json!({"agentId":"a1","scope":"mine"})),
            ("engram_memories", json!(["a1", "all"])),
            ("engram_memories", Value::Null),
            ("engram_memory", json!({"agentId":"a1"})),
            ("engram_memory", json!({"agentId":"a1","id":0})),
            ("engram_memory", json!({"agentId":"a1","id":"7"})),
            ("engram_memory", json!({"agentId":"","id":7})),
            ("engram_sync", json!({})),
            ("engram_sync", json!({"agentId":""})),
            ("engram_unignore", json!(["a1"])),
        ] {
            let request = json!({"id":"e","method":method,"params":params});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("e"), "{method} {params}");
            assert_eq!(rejected.code, ErrorCode::BadRequest, "{method} {params}");
        }
    }

    #[test]
    fn preview_requests_reject_bad_params() {
        let long = "x".repeat(513);
        for (method, params) in [
            ("list_previews", json!({})),
            ("list_previews", json!({"agentId":""})),
            ("list_previews", json!({"agentId":long})),
            ("list_previews", json!(["a1"])),
            ("list_previews", Value::Null),
            ("open_preview", json!({"agentId":"a1"})),
            ("open_preview", json!({"agentId":"a1","previewId":""})),
            ("open_preview", json!({"agentId":"a1","previewId":long})),
            ("open_preview", json!({"agentId":"","previewId":"p1"})),
            ("open_preview", json!({"agentId":"a1","previewId":7})),
            ("open_preview", json!(["a1", "p1"])),
        ] {
            let request = json!({"id":"v","method":method,"params":params});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("v"), "{method} {params}");
            assert_eq!(rejected.code, ErrorCode::BadRequest, "{method} {params}");
        }
    }

    #[test]
    fn list_dir_rejects_paths_that_escape_the_agent_folder() {
        for params in [
            json!({"agentId":"a1"}),
            json!({"agentId":"a1","path":null}),
            json!({"agentId":"a1","path":".."}),
            json!({"agentId":"a1","path":"src/../../x"}),
            json!({"agentId":"a1","path":"/etc"}),
            json!({"agentId":"a1","path":"src/"}),
            json!({"agentId":"a1","path":"./src"}),
        ] {
            let request = json!({"id":"d","method":"list_dir","params":params});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("d"), "{params}");
            assert_eq!(rejected.code, ErrorCode::BadRequest, "{params}");
        }
        let rejected = Request::parse(
            &json!({"id":"d","method":"list_dir","params":{"agentId":"a1","path":"../secrets"}})
                .to_string(),
        )
        .unwrap_err();
        assert_eq!(
            rejected.message,
            "path must be relative to the agent's folder, without empty, . or .. names"
        );
    }

    #[test]
    fn composer_commands_require_bounded_nonempty_string_values() {
        for (method, params) in [
            ("set_model", json!({"agentId":"a1"})),
            ("set_model", json!({"agentId":"a1","model":""})),
            ("set_model", json!({"agentId":"a1","model":7})),
            ("set_model", json!({"agentId":"a1","model":"m".repeat(513)})),
            (
                "set_model",
                json!({"agentId":"a1","model":"m","provider":""}),
            ),
            (
                "set_model",
                json!({"agentId":"a1","model":"m","provider":3}),
            ),
            ("set_model", json!({"model":"m"})),
            ("set_thinking_level", json!({"agentId":"a1"})),
            ("set_thinking_level", json!({"agentId":"a1","level":""})),
            ("set_thinking_level", json!({"agentId":"a1","level":null})),
            (
                "set_thinking_level",
                json!({"agentId":"a1","level":"l".repeat(513)}),
            ),
            ("compact", json!({})),
            ("compact", json!({"agentId":1})),
        ] {
            let request = json!({"id":"c","method":method,"params":params});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("c"), "{request}");
            assert_eq!(rejected.code, ErrorCode::BadRequest, "{request}");
        }
        let exact = json!({"id":"c","method":"set_model","params":{
            "agentId":"a1","model":"m".repeat(512),"provider":"p".repeat(512),
        }});
        assert!(Request::parse(&exact.to_string()).is_ok());
    }

    #[test]
    fn prompt_attachments_are_bounded_distinct_upload_ids() {
        for attachments in [
            json!(null),
            json!("u1"),
            json!([1]),
            json!([""]),
            json!(["u".repeat(513)]),
            json!(["u1", "u1"]),
            json!(["u1", "u2", "u3", "u4", "u5", "u6", "u7", "u8", "u9"]),
        ] {
            let request = json!({"id":"p","method":"prompt","params":{
                "agentId":"a1","text":"look","attachments":attachments,
            }});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("p"), "{request}");
            assert_eq!(rejected.code, ErrorCode::BadRequest, "{request}");
        }
        let eight = json!({"id":"p","method":"prompt","params":{
            "agentId":"a1","text":"","attachments":["1","2","3","4","5","6","7","8"],
        }});
        assert!(Request::parse(&eight.to_string()).is_ok());
        let rejected = Request::parse(
            &json!({"id":"p","method":"prompt","params":{"agentId":"a1","text":"x","attachments":["u1","u1"]}})
                .to_string(),
        )
        .unwrap_err();
        assert_eq!(
            rejected.message,
            "attachments must be at most 8 distinct upload ids"
        );
    }

    #[test]
    fn uploads_require_their_params_and_a_bounded_size() {
        for (method, params) in [
            ("upload_begin", json!({"agentId":"a1","name":"a.txt"})),
            ("upload_begin", json!({"agentId":"a1","size":1})),
            ("upload_begin", json!({"name":"a.txt","size":1})),
            (
                "upload_begin",
                json!({"agentId":"a1","name":"a.txt","size":-1}),
            ),
            (
                "upload_begin",
                json!({"agentId":"a1","name":"a.txt","size":104_857_601u64}),
            ),
            ("upload_chunk", json!({"uploadId":"u1","offset":0})),
            ("upload_chunk", json!({"uploadId":"u1","data":""})),
            ("upload_chunk", json!({"offset":0,"data":""})),
            ("upload_end", json!({})),
            ("upload_end", json!({"uploadId":""})),
            (
                "upload_chunk",
                json!({"uploadId":"u".repeat(513),"offset":0,"data":""}),
            ),
            ("upload_begin", json!({"agentId":"","name":"a","size":1})),
            ("upload_cancel", json!({"uploadId":3})),
        ] {
            let request = json!({"id":"u","method":method,"params":params});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("u"), "{request}");
            assert_eq!(rejected.code, ErrorCode::BadRequest, "{request}");
        }
        let largest = json!({"id":"u","method":"upload_begin","params":{
            "agentId":"a1","name":"a.bin","size":104_857_600u64,
        }});
        assert!(Request::parse(&largest.to_string()).is_ok());
    }

    #[test]
    fn upload_results_name_their_fields_as_the_contract_does() {
        assert_eq!(
            value(&UploadStarted {
                upload_id: "u1".into(),
                chunk_size: 524_288,
            }),
            json!({"uploadId": "u1", "chunkSize": 524_288})
        );
        assert_eq!(
            value(&ChunkReceived { received: 10 }),
            json!({"received": 10})
        );
        assert_eq!(
            value(&Uploaded {
                kind: UploadKind::Image,
                name: "a.png".into(),
                size: 3,
            }),
            json!({"kind": "image", "name": "a.png", "size": 3})
        );
        assert_eq!(
            value(&Uploaded {
                kind: UploadKind::File,
                name: "a.pdf".into(),
                size: 4,
            }),
            json!({"kind": "file", "name": "a.pdf", "size": 4})
        );
    }

    #[test]
    fn composer_results_name_their_fields_as_the_contract_does() {
        assert_eq!(
            value(&ModelSet {
                model: Model {
                    id: "gpt-5".into(),
                    name: "GPT-5".into(),
                    provider: "openai".into(),
                },
            }),
            json!({"model": {"id": "gpt-5", "name": "GPT-5", "provider": "openai"}})
        );
        assert_eq!(
            value(&LevelSet {
                level: "high".into()
            }),
            json!({"level": "high"})
        );
    }

    #[test]
    fn snapshots_and_patches_carry_the_composer_when_present() {
        let wire = json!({"models": [], "model": null, "compacting": false});
        let snapshot = Event::Snapshot {
            agent_id: "a1".into(),
            epoch: 1,
            omitted: 0,
            items: vec![],
            activity: None,
            git: None,
            composer: Some(Composer::default()),
            accounts: None,
            review: None,
        };
        assert_eq!(frame_value(snapshot.frame())["data"]["composer"], wire);
        let patch = Event::Patch {
            agent_id: "a1".into(),
            epoch: 1,
            from: 0,
            items: vec![],
            running: false,
            activity: None,
            git: None,
            composer: Some(Composer::default()),
            accounts: None,
            review: None,
        };
        assert_eq!(frame_value(patch.frame())["data"]["composer"], wire);
    }

    #[test]
    fn snapshots_and_patches_carry_git_when_present() {
        use crate::git::status::{FileChange, GitSnapshot};

        let git = Git::bounded(Some(&GitSnapshot {
            branch: None,
            files: vec![FileChange {
                path: "a.rs".into(),
                status: 'M',
                added: Some(1),
                removed: Some(2),
            }],
        }));
        let wire = json!({"branch": null, "changes": [{"path": "a.rs", "status": "modified", "added": 1, "removed": 2}]});
        let snapshot = Event::Snapshot {
            agent_id: "a1".into(),
            epoch: 1,
            omitted: 0,
            items: vec![],
            activity: None,
            git: Some(git.clone()),
            composer: None,
            accounts: None,
            review: None,
        };
        assert_eq!(frame_value(snapshot.frame())["data"]["git"], wire);
        let patch = Event::Patch {
            agent_id: "a1".into(),
            epoch: 1,
            from: 0,
            items: vec![],
            running: false,
            activity: None,
            git: Some(git),
            composer: None,
            accounts: None,
            review: None,
        };
        assert_eq!(frame_value(patch.frame())["data"]["git"], wire);
    }

    #[test]
    fn account_and_review_commands_parse_with_their_params() {
        let cases = [
            (
                json!({"id":"1","method":"switch_account","params":{"agentId":"a1","name":"Work account"}}),
                Method::SwitchAccount {
                    agent_id: "a1".into(),
                    name: "Work account".into(),
                },
            ),
            (
                json!({"id":"1","method":"account_usage","params":{"agentId":"a1","name":"Personal"}}),
                Method::AccountUsage {
                    agent_id: "a1".into(),
                    name: Some("Personal".into()),
                },
            ),
            (
                json!({"id":"1","method":"account_usage","params":{"agentId":"a1"}}),
                Method::AccountUsage {
                    agent_id: "a1".into(),
                    name: None,
                },
            ),
            (
                json!({"id":"1","method":"set_review_mode","params":{"agentId":"a1","enabled":false,"scope":"repository"}}),
                Method::SetReviewMode {
                    agent_id: "a1".into(),
                    enabled: false,
                    scope: review::Scope::Repository,
                },
            ),
            (
                json!({"id":"1","method":"set_review_mode","params":{"agentId":"a1","enabled":true,"scope":"global"}}),
                Method::SetReviewMode {
                    agent_id: "a1".into(),
                    enabled: true,
                    scope: review::Scope::Global,
                },
            ),
            (
                json!({"id":"1","method":"confirm_review_mode","params":{"agentId":"a1","token":"r1"}}),
                Method::ConfirmReviewMode {
                    agent_id: "a1".into(),
                    token: "r1".into(),
                },
            ),
        ];
        for (frame, expected) in cases {
            assert_eq!(method(frame.clone()), expected, "{frame}");
        }
        let exact = json!({"id":"c","method":"switch_account","params":{
            "agentId":"a1","name":"n".repeat(512),
        }});
        assert!(Request::parse(&exact.to_string()).is_ok());
    }

    #[test]
    fn account_and_review_commands_reject_bad_params() {
        for (method, params) in [
            ("switch_account", json!({"agentId":"a1"})),
            ("switch_account", json!({"agentId":"a1","name":""})),
            ("switch_account", json!({"agentId":"a1","name":7})),
            (
                "switch_account",
                json!({"agentId":"a1","name":"n".repeat(513)}),
            ),
            ("switch_account", json!({"name":"A"})),
            ("account_usage", json!({"agentId":"a1","name":""})),
            ("account_usage", json!({"agentId":"a1","name":3})),
            (
                "account_usage",
                json!({"agentId":"a1","name":"n".repeat(513)}),
            ),
            ("account_usage", json!({})),
            ("set_review_mode", json!({"agentId":"a1","enabled":false})),
            ("set_review_mode", json!({"agentId":"a1","scope":"global"})),
            (
                "set_review_mode",
                json!({"agentId":"a1","enabled":"no","scope":"global"}),
            ),
            (
                "set_review_mode",
                json!({"agentId":"a1","enabled":true,"scope":"clone"}),
            ),
            (
                "set_review_mode",
                json!({"agentId":"a1","enabled":true,"scope":"default"}),
            ),
            ("confirm_review_mode", json!({"agentId":"a1"})),
            ("confirm_review_mode", json!({"agentId":"a1","token":""})),
            ("confirm_review_mode", json!({"agentId":"a1","token":1})),
            (
                "confirm_review_mode",
                json!({"agentId":"a1","token":"t".repeat(513)}),
            ),
        ] {
            let request = json!({"id":"c","method":method,"params":params});
            let rejected = Request::parse(&request.to_string()).unwrap_err();
            assert_eq!(rejected.id.as_deref(), Some("c"), "{request}");
            assert_eq!(rejected.code, ErrorCode::BadRequest, "{request}");
        }
    }

    #[test]
    fn review_results_name_their_fields_as_the_contract_does() {
        assert_eq!(
            value(&ReviewConfirm {
                confirm: review::Confirm::new("Turn it off?", "Sure.", "r1".into()),
            }),
            json!({"confirm": {"text": "Turn it off?\n\nSure.", "token": "r1"}})
        );
        assert_eq!(
            value(&ReviewSet {
                state: review::State::Disabled,
            }),
            json!({"state": "disabled"})
        );
    }

    #[test]
    fn snapshots_carry_accounts_and_review_and_patches_can_clear_them() {
        let feed = crate::codex_accounts::parse(
            r#"{"v":1,"active":null,"accounts":[{"name":"A","active":false,"binding":null,"quota":null}]}"#,
        )
        .unwrap();
        let accounts = Accounts::from_feed(&feed);
        let review = Review {
            state: review::State::Enabled,
            scope: Some(review::Source::Default),
            changing: false,
        };
        let snapshot = Event::Snapshot {
            agent_id: "a1".into(),
            epoch: 1,
            omitted: 0,
            items: vec![],
            activity: None,
            git: None,
            composer: None,
            accounts: Some(accounts.clone()),
            review: Some(review.clone()),
        };
        let data = &frame_value(snapshot.frame())["data"];
        assert_eq!(
            data["accounts"],
            json!({"active": null, "accounts": [{"name": "A", "active": false}]})
        );
        assert_eq!(
            data["review"],
            json!({"state": "enabled", "scope": "default"})
        );
        let patch = |accounts, review| {
            frame_value(
                Event::Patch {
                    agent_id: "a1".into(),
                    epoch: 1,
                    from: 0,
                    items: vec![],
                    running: false,
                    activity: None,
                    git: None,
                    composer: None,
                    accounts,
                    review,
                }
                .frame(),
            )["data"]
                .clone()
        };
        let cleared = patch(Some(None), Some(None));
        assert_eq!(cleared["accounts"], Value::Null);
        assert_eq!(cleared["review"], Value::Null);
        assert!(cleared.get("accounts").is_some() && cleared.get("review").is_some());
        let unchanged = patch(None, None);
        assert!(unchanged.get("accounts").is_none() && unchanged.get("review").is_none());
        assert_eq!(
            patch(Some(Some(accounts)), None)["accounts"]["accounts"][0]["name"],
            "A"
        );
    }

    #[test]
    fn conversation_and_dialog_events_name_their_fields_in_camel_case() {
        let items = vec![wire::Item::Message {
            text: "hi".into(),
            truncated: false,
            custom_type: None,
            details: None,
            ui: None,
        }];
        assert_eq!(
            frame_value(
                Event::Snapshot {
                    agent_id: "a1".into(),
                    epoch: 2,
                    omitted: 5,
                    items: items.clone(),
                    activity: None,
                    git: None,
                    composer: None,
                    accounts: None,
                    review: None,
                }
                .frame()
            ),
            json!({"event": "snapshot", "data": {"agentId": "a1", "epoch": 2, "omitted": 5, "items": [{"kind": "message", "text": "hi"}]}})
        );
        assert_eq!(
            frame_value(
                Event::Patch {
                    agent_id: "a1".into(),
                    epoch: 2,
                    from: 41,
                    items,
                    running: true,
                    activity: None,
                    git: None,
                    composer: None,
                    accounts: None,
                    review: None,
                }
                .frame()
            ),
            json!({"event": "patch", "data": {"agentId": "a1", "epoch": 2, "from": 41, "items": [{"kind": "message", "text": "hi"}], "running": true}})
        );
        assert_eq!(
            frame_value(
                Event::DialogClosed {
                    agent_id: "a1".into(),
                    request_id: "req-12".into(),
                }
                .frame()
            ),
            json!({"event": "dialog_closed", "data": {"agentId": "a1", "requestId": "req-12"}})
        );
        let opened = Event::DialogOpened {
            agent_id: "a1".into(),
            dialog: Dialog {
                id: "req-13".into(),
                title: "Continue?".into(),
                kind: DialogKind::Confirm {
                    message: "Sure?".into(),
                },
                timeout_ms: None,
                truncated: false,
            },
        };
        assert_eq!(
            frame_value(opened.frame()),
            json!({"event": "dialog_opened", "data": {"agentId": "a1", "dialog": {"id": "req-13", "title": "Continue?", "kind": "confirm", "message": "Sure?"}}})
        );
    }
}
