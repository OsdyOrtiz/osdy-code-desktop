//! A conversation as the phone receives it: [`transcript::Item`]s in the
//! contract's wire form (docs/remote-protocol.md, "Item"), and what to send
//! after it changed.

use serde::Serialize;
use serde_json::Value;

use crate::transcript::{self, NoticeLevel, ToolStatus, UserImage};

/// Longest text an item carries, in bytes; a longer one is cut and its
/// item marked `truncated`.
pub const TEXT_LIMIT: usize = 16 * 1024;

/// Most items a snapshot carries: the conversation's last ones.
pub const SNAPSHOT_ITEMS: usize = 200;

/// Most images an item names: its first ones; more mark it `truncated`.
pub const MAX_IMAGES: usize = 8;

/// An image of a user message or a tool result, as the phone names it to
/// download it with `transcript_image`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImageRef {
    /// The SHA-256 of the image's bytes, lowercase hex.
    pub id: String,
    /// Detected from the bytes.
    pub mime: &'static str,
    pub size: u64,
}

/// The [`ImageRef`] of base64 image data; `None` when it doesn't decode.
/// Hashing and decoding are the app's.
pub type Digest<'a> = &'a dyn Fn(&str) -> Option<ImageRef>;

/// One conversation row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Item {
    User {
        text: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        images: Vec<ImageRef>,
        #[serde(skip_serializing_if = "is_false")]
        truncated: bool,
    },
    Assistant {
        blocks: Vec<Block>,
        streaming: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(skip_serializing_if = "is_false")]
        truncated: bool,
    },
    Tool {
        call_id: String,
        name: String,
        /// The call's arguments as pretty JSON.
        args: String,
        status: Status,
        output: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        images: Vec<ImageRef>,
        #[serde(skip_serializing_if = "is_false")]
        truncated: bool,
        /// A `gentle_ui` call's surface, once known.
        #[serde(skip_serializing_if = "Option::is_none")]
        ui: Option<UiRef>,
    },
    /// A `!command`.
    Shell {
        command: String,
        output: String,
        status: Status,
        #[serde(skip_serializing_if = "is_false")]
        truncated: bool,
    },
    Notice {
        severity: Severity,
        text: String,
        #[serde(skip_serializing_if = "is_false")]
        truncated: bool,
    },
    /// A visible extension message, or what an extension command reported.
    Message {
        text: String,
        #[serde(skip_serializing_if = "is_false")]
        truncated: bool,
        /// The extension's message type (`customType`), so the phone draws
        /// the desktop's card for it; absent for command output.
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        custom_type: Option<String>,
        /// Only the fields the desktop's card shows, for the types it knows.
        #[serde(skip_serializing_if = "Option::is_none")]
        details: Option<Value>,
        /// A `gentle-ui.event` message's surface and version.
        #[serde(skip_serializing_if = "Option::is_none")]
        ui: Option<UiRef>,
    },
}

/// The generative UI surface an item belongs to (docs/remote-protocol.md,
/// "Generative UI"): taken from the item's result details or call
/// arguments, never from the cut `args` text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UiRef {
    pub id: String,
    /// What a `gentle_ui` call does to it; `None` on messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<UiAction>,
    /// The version the item records, once it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    /// A template the user inserted: a new surface living at its message.
    #[serde(skip_serializing_if = "is_false")]
    pub inserted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAction {
    Show,
    Update,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Block {
    #[serde(rename = "type")]
    pub kind: BlockKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Text,
    Thinking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// The wire form of a conversation's items. Rows the window doesn't show
/// either (a finished assistant message that only announced tool calls)
/// are left out.
pub fn items(items: &[transcript::Item], digest: Digest) -> Vec<Item> {
    items
        .iter()
        .filter(|item| transcript::assistant_visible(item))
        .map(|source| item(source, digest))
        .collect()
}

/// The image of the conversation's items that they name as `id`: only
/// those [`items`] sends.
pub fn find_image<'a>(
    items: &'a [transcript::Item],
    id: &str,
    digest: Digest,
) -> Option<&'a UserImage> {
    items
        .iter()
        .filter_map(|item| match item {
            transcript::Item::User { images, .. } | transcript::Item::Tool { images, .. } => {
                Some(images)
            }
            _ => None,
        })
        .flat_map(|images| sent(images, digest).take(MAX_IMAGES))
        .find_map(|(image, sent)| (sent.id == id).then_some(image))
}

/// The images that decode, with their references, in order.
fn sent<'a>(
    images: &'a [UserImage],
    digest: Digest<'_>,
) -> impl Iterator<Item = (&'a UserImage, &'a ImageRef)> {
    images.iter().filter_map(move |image| {
        image
            .remote
            .0
            .get_or_init(|| digest(&image.data))
            .as_ref()
            .map(|sent| (image, sent))
    })
}

/// An item's first [`MAX_IMAGES`] references, and whether it had more.
fn refs(images: &[UserImage], digest: Digest) -> (Vec<ImageRef>, bool) {
    let mut refs: Vec<ImageRef> = sent(images, digest)
        .take(MAX_IMAGES + 1)
        .map(|(_, sent)| sent.clone())
        .collect();
    let cut = refs.len() > MAX_IMAGES;
    refs.truncate(MAX_IMAGES);
    (refs, cut)
}

fn item(item: &transcript::Item, digest: Digest) -> Item {
    use transcript::Item as Source;
    match item {
        Source::User { text, images } => {
            let (text, text_cut) = head(text);
            let (images, images_cut) = refs(images, digest);
            Item::User {
                text,
                images,
                truncated: text_cut || images_cut,
            }
        }
        Source::Assistant {
            blocks,
            streaming,
            error,
        } => {
            let mut truncated = false;
            let blocks = blocks
                .iter()
                .filter_map(|block| {
                    let (kind, text) = match block {
                        transcript::Block::Text(text) => (BlockKind::Text, text),
                        transcript::Block::Thinking(text) => (BlockKind::Thinking, text),
                        transcript::Block::ToolCall => return None,
                    };
                    let (text, cut) = head(text);
                    truncated |= cut;
                    Some(Block { kind, text })
                })
                .collect();
            Item::Assistant {
                blocks,
                streaming: *streaming,
                error: error.clone(),
                truncated,
            }
        }
        Source::Tool {
            call_id,
            name,
            args,
            status,
            output,
            duration_ms,
            images,
            details,
        } => {
            let (args_text, args_cut) =
                head(&serde_json::to_string_pretty(args).unwrap_or_default());
            let (output, output_cut) = tail(output);
            let (images, images_cut) = refs(images, digest);
            Item::Tool {
                call_id: call_id.clone(),
                name: name.clone(),
                args: args_text,
                status: match status {
                    ToolStatus::Running => Status::Running,
                    ToolStatus::Done => Status::Done,
                    ToolStatus::Failed => Status::Failed,
                },
                output,
                duration_ms: *duration_ms,
                images,
                truncated: args_cut || output_cut || images_cut,
                ui: (name == crate::genui::TOOL)
                    .then(|| tool_ui(args, details))
                    .flatten(),
            }
        }
        Source::Shell {
            command,
            output,
            exit_code,
            running,
        } => {
            let status = if *running {
                Status::Running
            } else if *exit_code == Some(0) {
                Status::Done
            } else {
                Status::Failed
            };
            let (command, command_cut) = head(command);
            let (output, output_cut) = tail(output);
            Item::Shell {
                command,
                output,
                status,
                truncated: command_cut || output_cut,
            }
        }
        Source::Notice { level, text } => {
            let (text, truncated) = head(text);
            Item::Notice {
                severity: match level {
                    NoticeLevel::Info => Severity::Info,
                    NoticeLevel::Warning => Severity::Warning,
                    NoticeLevel::Error => Severity::Error,
                },
                text,
                truncated,
            }
        }
        Source::Custom {
            kind,
            text,
            details,
        } => {
            let (text, truncated) = head(text);
            let custom_type = (!kind.is_empty()).then(|| head_slice(kind, FIELD_LIMIT).to_owned());
            Item::Message {
                text,
                truncated,
                details: card_details(kind, details),
                custom_type,
                ui: (kind == crate::genui::EVENT_MESSAGE)
                    .then(|| event_ui(details))
                    .flatten(),
            }
        }
        Source::CommandOutput { notices, .. } => {
            let lines: Vec<&str> = notices.iter().map(|(_, text)| text.as_str()).collect();
            message(&lines.join("\n"))
        }
    }
}

/// A `gentle_ui` call's surface: the id its result recorded, or for
/// `update` and `close` the one its arguments name (a `show` may get
/// another id than the one asked for).
fn tool_ui(args: &Value, details: &Value) -> Option<UiRef> {
    let action = match args.get("action")?.as_str()? {
        "show" => UiAction::Show,
        "update" => UiAction::Update,
        "close" => UiAction::Close,
        _ => return None,
    };
    let recorded = crate::genui::snapshot(details);
    let id = match &recorded {
        Some(snapshot) => snapshot.id.clone(),
        None if action == UiAction::Show => return None,
        None => args.get("id")?.as_str()?.to_owned(),
    };
    if !super::genui::valid_surface_id(&id) {
        return None;
    }
    Some(UiRef {
        id,
        action: Some(action),
        version: recorded.map(|snapshot| snapshot.version),
        inserted: false,
    })
}

/// A `gentle-ui.event` message's surface (a docs request's `surface`) and
/// the version it records.
fn event_ui(details: &Value) -> Option<UiRef> {
    let id = details
        .get("id")
        .or_else(|| details.get("surface"))?
        .as_str()
        .filter(|id| super::genui::valid_surface_id(id))?;
    Some(UiRef {
        id: id.to_owned(),
        action: None,
        version: Some(details.get("version")?.as_u64()?),
        inserted: details.get("inserted") == Some(&Value::Bool(true)),
    })
}

fn message(text: &str) -> Item {
    let (text, truncated) = head(text);
    Item::Message {
        text,
        truncated,
        custom_type: None,
        details: None,
        ui: None,
    }
}

/// Longest string kept in a card's details.
const FIELD_LIMIT: usize = 512;

/// The details the desktop's card reads (session/view/cards.rs), and no
/// other field: extensions may put paths or output in theirs.
fn card_details(kind: &str, details: &Value) -> Option<Value> {
    let (key, fields): (&str, &[&str]) = match kind {
        "gentle-jobs.notice" => (
            "gentleJobs",
            &["label", "command", "status", "exitCode", "kind", "event"],
        ),
        "gentle-agents.result" | "gentle-agents.message" | "gentle-agents.orchestrator-message" => {
            ("gentleAgents", &["agent", "status"])
        }
        _ => return None,
    };
    let source = details.get(key)?.as_object()?;
    let kept: serde_json::Map<String, Value> = fields
        .iter()
        .filter_map(|field| {
            let value = match source.get(*field)? {
                Value::String(text) => Value::String(head_slice(text, FIELD_LIMIT).to_owned()),
                number @ Value::Number(_) => number.clone(),
                _ => return None,
            };
            Some(((*field).to_owned(), value))
        })
        .collect();
    Some(serde_json::json!({ key: kept }))
}

/// `text` cut to [`TEXT_LIMIT`] bytes keeping its start, and whether it was.
fn head(text: &str) -> (String, bool) {
    let kept = head_slice(text, TEXT_LIMIT);
    (kept.to_owned(), kept.len() != text.len())
}

pub(super) fn head_slice(text: &str, limit: usize) -> &str {
    &text[..text.floor_char_boundary(limit)]
}

/// `text` cut to [`TEXT_LIMIT`] bytes keeping its end (a command's errors
/// and summary come last), and whether it was.
pub(super) fn tail(text: &str) -> (String, bool) {
    if text.len() <= TEXT_LIMIT {
        return (text.to_owned(), false);
    }
    let start = (text.len() - TEXT_LIMIT..text.len())
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(text.len());
    (text[start..].to_owned(), true)
}

/// What a followed conversation needs sent now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    Unchanged,
    /// Send the items from this index on (counted from the conversation's
    /// first item, including those a snapshot left out).
    Patch {
        from: usize,
    },
    /// The change starts before what the phone holds: send a new snapshot.
    Snapshot,
}

/// Compares `current` with the items last sent (`sent`, the whole
/// conversation as it was converted then), of which the phone holds the
/// ones from index `omitted` on.
pub fn update(sent: &[Item], omitted: usize, current: &[Item]) -> Update {
    let same = sent
        .iter()
        .zip(current)
        .take_while(|(sent, current)| sent == current)
        .count();
    if same == sent.len() && same == current.len() {
        Update::Unchanged
    } else if same < omitted {
        Update::Snapshot
    } else {
        Update::Patch { from: same }
    }
}

/// How many of a conversation's first items a snapshot of `len` items
/// leaves out.
pub fn omitted(len: usize) -> usize {
    len.saturating_sub(SNAPSHOT_ITEMS)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::transcript::Block as Source;

    fn assistant(blocks: Vec<Source>, streaming: bool) -> transcript::Item {
        transcript::Item::Assistant {
            blocks,
            streaming,
            error: None,
        }
    }

    /// A stand-in for the app's hashing: data starting with `!` doesn't
    /// decode.
    fn digest(data: &str) -> Option<ImageRef> {
        (!data.starts_with('!')).then(|| ImageRef {
            id: format!("sha-{data}"),
            mime: "image/png",
            size: data.len() as u64,
        })
    }

    fn json_of(items: &[transcript::Item]) -> Value {
        serde_json::to_value(super::items(items, &digest)).unwrap()
    }

    fn images(data: &[&str]) -> Vec<transcript::UserImage> {
        data.iter()
            .map(|data| transcript::UserImage::new("image/png", (*data).into()))
            .collect()
    }

    fn tool_with(images: Vec<transcript::UserImage>) -> transcript::Item {
        transcript::Item::Tool {
            call_id: "c".into(),
            name: "browser".into(),
            args: json!({}),
            status: ToolStatus::Done,
            output: "ok".into(),
            images,
            details: Value::Null,
            duration_ms: None,
        }
    }

    fn message(text: &str) -> Item {
        Item::Message {
            text: text.into(),
            truncated: false,
            custom_type: None,
            details: None,
            ui: None,
        }
    }

    fn gentle_ui(args: Value, status: ToolStatus, details: Value) -> transcript::Item {
        transcript::Item::Tool {
            call_id: "c".into(),
            name: "gentle_ui".into(),
            args,
            status,
            output: "ok".into(),
            images: vec![],
            details,
            duration_ms: None,
        }
    }

    fn ui_of(item: transcript::Item) -> Value {
        json_of(&[item])[0]
            .get("ui")
            .cloned()
            .unwrap_or(Value::Null)
    }

    #[test]
    fn gentle_ui_calls_name_their_surface_and_action() {
        let done = ToolStatus::Done;
        let running = ToolStatus::Running;
        let surface = |id: &str, version: u64| json!({"id": id, "version": version, "kind": "table", "spec": {}});
        // show: the result's id, which may differ from the one asked for.
        assert_eq!(
            ui_of(gentle_ui(
                json!({"action": "show", "id": "taken"}),
                done,
                surface("ui-3", 1)
            )),
            json!({"id": "ui-3", "action": "show", "version": 1})
        );
        // A running show doesn't know its id yet.
        assert_eq!(
            ui_of(gentle_ui(
                json!({"action": "show", "id": "board"}),
                running,
                Value::Null
            )),
            Value::Null
        );
        // update and close name it from their arguments while running.
        assert_eq!(
            ui_of(gentle_ui(
                json!({"action": "update", "id": "board", "patch": {}}),
                running,
                Value::Null
            )),
            json!({"id": "board", "action": "update"})
        );
        assert_eq!(
            ui_of(gentle_ui(
                json!({"action": "update", "id": "board"}),
                done,
                surface("board", 4)
            )),
            json!({"id": "board", "action": "update", "version": 4})
        );
        assert_eq!(
            ui_of(gentle_ui(
                json!({"action": "close", "id": "board"}),
                done,
                json!({"id": "board", "version": 4, "kind": "table", "spec": null, "closed": true})
            )),
            json!({"id": "board", "action": "close", "version": 4})
        );
        // Unknown action, an id that isn't a surface id, a failed call
        // without a result, or another tool: no ui.
        for item in [
            gentle_ui(json!({"action": "fly", "id": "board"}), done, Value::Null),
            gentle_ui(json!({"id": "board"}), done, Value::Null),
            gentle_ui(
                json!({"action": "update", "id": "Not A Slug"}),
                running,
                Value::Null,
            ),
            gentle_ui(json!({"action": "update"}), ToolStatus::Failed, Value::Null),
            gentle_ui(json!("not an object"), done, Value::Null),
            tool_with(vec![]),
        ] {
            assert_eq!(ui_of(item), Value::Null);
        }
        // The args text keeps its old form.
        let sent = json_of(&[gentle_ui(
            json!({"action": "update", "id": "b"}),
            running,
            Value::Null,
        )]);
        assert_eq!(
            sent[0]["args"],
            "{\n  \"action\": \"update\",\n  \"id\": \"b\"\n}"
        );
    }

    #[test]
    fn gentle_ui_event_messages_name_their_surface_and_version() {
        let event = |details: Value| transcript::Item::Custom {
            kind: "gentle-ui.event".into(),
            text: "The user edited".into(),
            details,
        };
        assert_eq!(
            json_of(
                &[event(json!({"id": "board", "version": 5, "kind": "kanban",
                "spec": {"columns": []}, "changes": [], "summary": [], "baseVersion": 4}))]
            ),
            json!([{"kind": "message", "text": "The user edited", "type": "gentle-ui.event",
                    "ui": {"id": "board", "version": 5}}])
        );
        assert_eq!(
            ui_of(event(
                json!({"id": "tpl", "version": 1, "inserted": true, "spec": {}})
            )),
            json!({"id": "tpl", "version": 1, "inserted": true})
        );
        // A docs request names the surface it is about.
        assert_eq!(
            ui_of(event(
                json!({"request": "docs", "surface": "board", "version": 5})
            )),
            json!({"id": "board", "version": 5})
        );
        for details in [
            json!({"id": "board"}),
            json!({"version": 5}),
            json!({"id": "", "version": 5}),
            json!({"id": "board", "version": "5"}),
            Value::Null,
        ] {
            assert_eq!(ui_of(event(details.clone())), Value::Null, "{details}");
        }
        // Another extension's message with the same fields: no ui.
        let other = transcript::Item::Custom {
            kind: "other.thing".into(),
            text: "x".into(),
            details: json!({"id": "board", "version": 5}),
        };
        assert_eq!(ui_of(other), Value::Null);
    }

    #[test]
    fn extension_messages_carry_their_type_and_only_the_card_details() {
        let source = vec![
            transcript::Item::Custom {
                kind: "gentle-jobs.notice".into(),
                text: "Background job job-1 exited with code 134".into(),
                details: json!({"gentleJobs": {
                    "label": "API backend :5092", "command": "dotnet run", "status": "exited",
                    "exitCode": 134, "kind": "job", "event": "exit", "cwd": "/private/path",
                    "output": "secret tail"
                }, "other": {"x": 1}}),
            },
            transcript::Item::Custom {
                kind: "gentle-agents.result".into(),
                text: "Explorer found 3 files".into(),
                details: json!({"gentleAgents": {"agent": "explorer", "status": "completed", "prompt": "p"}}),
            },
            transcript::Item::Custom {
                kind: "some-extension.thing".into(),
                text: "Hello".into(),
                details: json!({"anything": "here"}),
            },
        ];
        assert_eq!(
            json_of(&source),
            json!([
                {"kind": "message", "text": "Background job job-1 exited with code 134",
                 "type": "gentle-jobs.notice",
                 "details": {"gentleJobs": {"label": "API backend :5092", "command": "dotnet run",
                   "status": "exited", "exitCode": 134, "kind": "job", "event": "exit"}}},
                {"kind": "message", "text": "Explorer found 3 files", "type": "gentle-agents.result",
                 "details": {"gentleAgents": {"agent": "explorer", "status": "completed"}}},
                {"kind": "message", "text": "Hello", "type": "some-extension.thing"},
            ])
        );
    }

    #[test]
    fn every_item_kind_has_its_wire_form() {
        let source = vec![
            transcript::Item::User {
                text: "run the tests".into(),
                images: vec![transcript::UserImage::new("image/png", "AAAA".into())],
            },
            transcript::Item::Assistant {
                blocks: vec![
                    Source::Thinking("Let me look".into()),
                    Source::ToolCall,
                    Source::Text("Done.".into()),
                ],
                streaming: false,
                error: Some("aborted".into()),
            },
            transcript::Item::Tool {
                call_id: "c1".into(),
                name: "bash".into(),
                args: json!({"command": "cargo test"}),
                status: ToolStatus::Failed,
                output: "1 failed".into(),
                images: vec![],
                details: Value::Null,
                duration_ms: Some(1200),
            },
            transcript::Item::Tool {
                call_id: "c2".into(),
                name: "read".into(),
                args: json!({}),
                status: ToolStatus::Running,
                output: String::new(),
                images: vec![],
                details: Value::Null,
                duration_ms: None,
            },
            transcript::Item::Shell {
                command: "ls".into(),
                output: "a\nb".into(),
                exit_code: Some(0),
                running: false,
            },
            transcript::Item::Notice {
                level: NoticeLevel::Warning,
                text: "Retrying".into(),
            },
            transcript::Item::Custom {
                kind: "gentle-agents.result".into(),
                text: "Helper answer".into(),
                details: Value::Null,
            },
            transcript::Item::CommandOutput {
                command: "/gentle:doctor".into(),
                notices: vec![
                    (NoticeLevel::Info, "Engram: ok".into()),
                    (NoticeLevel::Error, "Node: missing".into()),
                ],
            },
        ];
        assert_eq!(
            json_of(&source),
            json!([
                {"kind": "user", "text": "run the tests",
                 "images": [{"id": "sha-AAAA", "mime": "image/png", "size": 4}]},
                {"kind": "assistant", "blocks": [
                    {"type": "thinking", "text": "Let me look"},
                    {"type": "text", "text": "Done."}
                ], "streaming": false, "error": "aborted"},
                {"kind": "tool", "callId": "c1", "name": "bash", "args": "{\n  \"command\": \"cargo test\"\n}",
                 "status": "failed", "output": "1 failed", "durationMs": 1200},
                {"kind": "tool", "callId": "c2", "name": "read", "args": "{}", "status": "running", "output": ""},
                {"kind": "shell", "command": "ls", "output": "a\nb", "status": "done"},
                {"kind": "notice", "severity": "warning", "text": "Retrying"},
                {"kind": "message", "text": "Helper answer", "type": "gentle-agents.result"},
                {"kind": "message", "text": "Engram: ok\nNode: missing"}
            ])
        );
    }

    #[test]
    fn a_shell_command_is_done_only_when_it_exited_with_zero() {
        let shell = |exit_code, running| transcript::Item::Shell {
            command: "make".into(),
            output: String::new(),
            exit_code,
            running,
        };
        let status = |item| json_of(&[item])[0]["status"].clone();
        assert_eq!(status(shell(None, true)), "running");
        assert_eq!(status(shell(Some(0), false)), "done");
        assert_eq!(status(shell(Some(2), false)), "failed");
        // Stopped before it reported an exit code.
        assert_eq!(status(shell(None, false)), "failed");
    }

    #[test]
    fn every_notice_level_has_its_severity() {
        for (level, severity) in [
            (NoticeLevel::Info, "info"),
            (NoticeLevel::Warning, "warning"),
            (NoticeLevel::Error, "error"),
        ] {
            let item = transcript::Item::Notice {
                level,
                text: "x".into(),
            };
            assert_eq!(json_of(&[item])[0]["severity"], severity);
        }
    }

    #[test]
    fn rows_the_window_hides_are_left_out() {
        let source = vec![
            assistant(vec![Source::ToolCall], false),
            assistant(vec![Source::Text("  ".into())], false),
            // Still streaming: the window shows "Working…".
            assistant(vec![], true),
        ];
        assert_eq!(
            json_of(&source),
            json!([{"kind": "assistant", "blocks": [], "streaming": true}])
        );
    }

    #[test]
    fn long_texts_keep_their_start_and_outputs_their_end() {
        // "é" is two bytes: the cut must not split it.
        let long = format!("{}{}", "é".repeat(TEXT_LIMIT / 2), "tail");
        let items = super::items(
            &[
                transcript::Item::User {
                    text: long.clone(),
                    images: vec![],
                },
                transcript::Item::Shell {
                    command: "make".into(),
                    output: format!("head{long}"),
                    exit_code: Some(1),
                    running: false,
                },
                transcript::Item::User {
                    text: "é".repeat(TEXT_LIMIT / 2),
                    images: vec![],
                },
            ],
            &digest,
        );
        let Item::User {
            text, truncated, ..
        } = &items[0]
        else {
            panic!("{:?}", items[0])
        };
        assert!(*truncated);
        assert!(text.len() <= TEXT_LIMIT && text.len() > TEXT_LIMIT - 2);
        assert!(long.starts_with(text.as_str()));
        let Item::Shell {
            output, truncated, ..
        } = &items[1]
        else {
            panic!("{:?}", items[1])
        };
        assert!(*truncated);
        assert!(output.len() <= TEXT_LIMIT && output.ends_with("tail"));
        // Exactly at the limit: not cut.
        assert_eq!(
            items[2],
            Item::User {
                text: "é".repeat(TEXT_LIMIT / 2),
                images: vec![],
                truncated: false
            }
        );
        assert_eq!(serde_json::to_value(&items[0]).unwrap()["truncated"], true);
    }

    #[test]
    fn a_cut_in_any_tool_field_marks_the_item() {
        let items = super::items(
            &[transcript::Item::Tool {
                call_id: "c".into(),
                name: "write".into(),
                args: json!({"content": "x".repeat(TEXT_LIMIT)}),
                status: ToolStatus::Done,
                output: "ok".into(),
                images: vec![],
                details: Value::Null,
                duration_ms: None,
            }],
            &digest,
        );
        let Item::Tool {
            args,
            output,
            truncated,
            ..
        } = &items[0]
        else {
            panic!("{:?}", items[0])
        };
        assert!(*truncated && args.len() == TEXT_LIMIT && args.starts_with("{\n"));
        assert_eq!(output, "ok");
    }

    #[test]
    fn user_and_tool_items_name_their_images_and_omit_none() {
        let source = vec![
            transcript::Item::User {
                text: "look".into(),
                images: images(&["one", "!broken", "two"]),
            },
            tool_with(images(&["shot"])),
            transcript::Item::User {
                text: "no images".into(),
                images: vec![],
            },
            // Nothing decodes: no field either.
            tool_with(images(&["!x"])),
        ];
        assert_eq!(
            json_of(&source),
            json!([
                {"kind": "user", "text": "look", "images": [
                    {"id": "sha-one", "mime": "image/png", "size": 3},
                    {"id": "sha-two", "mime": "image/png", "size": 3}
                ]},
                {"kind": "tool", "callId": "c", "name": "browser", "args": "{}", "status": "done",
                 "output": "ok", "images": [{"id": "sha-shot", "mime": "image/png", "size": 4}]},
                {"kind": "user", "text": "no images"},
                {"kind": "tool", "callId": "c", "name": "browser", "args": "{}", "status": "done",
                 "output": "ok"}
            ])
        );
    }

    #[test]
    fn an_item_names_at_most_its_first_eight_images() {
        let names: Vec<String> = (0..=MAX_IMAGES).map(|i| format!("i{i}")).collect();
        let all: Vec<&str> = names.iter().map(String::as_str).collect();
        let expected: Vec<Value> = all[..MAX_IMAGES]
            .iter()
            .map(|name| json!({"id": format!("sha-{name}"), "mime": "image/png", "size": 2}))
            .collect();
        for item in [
            transcript::Item::User {
                text: "many".into(),
                images: images(&all),
            },
            tool_with(images(&all)),
        ] {
            let sent = json_of(&[item])[0].clone();
            assert_eq!(sent["images"], json!(expected));
            assert_eq!(sent["truncated"], true);
        }
        // Exactly eight, or more that don't all decode: not cut.
        let mut eight = all[..MAX_IMAGES].to_vec();
        let exact = json_of(&[tool_with(images(&eight))])[0].clone();
        assert_eq!(exact["images"], json!(expected));
        assert!(exact.get("truncated").is_none());
        eight.push("!bad");
        assert!(
            json_of(&[tool_with(images(&eight))])[0]
                .get("truncated")
                .is_none()
        );
    }

    #[test]
    fn only_images_the_items_name_are_found() {
        let names: Vec<String> = (0..=MAX_IMAGES).map(|i| format!("i{i}")).collect();
        let all: Vec<&str> = names.iter().map(String::as_str).collect();
        let source = vec![
            transcript::Item::User {
                text: "look".into(),
                images: images(&["!broken", "mine"]),
            },
            tool_with(images(&all)),
        ];
        let found = |id: &str| find_image(&source, id, &digest).map(|image| &*image.data);
        assert_eq!(found("sha-mine"), Some("mine"));
        assert_eq!(found("sha-i0"), Some("i0"));
        assert_eq!(found("sha-i7"), Some("i7"));
        // Past the item's first eight, undecodable, or not in the
        // conversation.
        assert_eq!(found("sha-i8"), None);
        assert_eq!(found("sha-!broken"), None);
        assert_eq!(found("sha-other"), None);
        assert_eq!(find_image(&[], "sha-mine", &digest), None);
    }

    #[test]
    fn an_image_is_hashed_once_and_its_clones_share_it() {
        let calls = std::cell::Cell::new(0);
        let counting = |data: &str| {
            calls.set(calls.get() + 1);
            digest(data)
        };
        let source = vec![transcript::Item::User {
            text: "x".into(),
            images: images(&["once"]),
        }];
        let copy = source.clone();
        super::items(&source, &counting);
        super::items(&copy, &counting);
        find_image(&copy, "sha-once", &counting).unwrap();
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn only_the_changed_suffix_is_patched() {
        let sent = vec![message("a"), message("b"), message("c")];
        assert_eq!(update(&sent, 0, &sent), Update::Unchanged);
        // Appended.
        let more = [sent.clone(), vec![message("d")]].concat();
        assert_eq!(update(&sent, 0, &more), Update::Patch { from: 3 });
        // The last item changed while streaming.
        let edited = vec![message("a"), message("b"), message("c2")];
        assert_eq!(update(&sent, 0, &edited), Update::Patch { from: 2 });
        // Shrank: the phone drops what's past `from`.
        assert_eq!(update(&sent, 0, &sent[..1]), Update::Patch { from: 1 });
        assert_eq!(update(&sent, 0, &[]), Update::Patch { from: 0 });
    }

    #[test]
    fn a_change_before_what_the_phone_holds_needs_a_snapshot() {
        let sent = vec![message("a"), message("b"), message("c")];
        let edited = vec![message("a2"), message("b"), message("c")];
        assert_eq!(update(&sent, 1, &edited), Update::Snapshot);
        // From the first item the phone holds on, a patch is enough.
        let edited = vec![message("a"), message("b2"), message("c")];
        assert_eq!(update(&sent, 1, &edited), Update::Patch { from: 1 });
    }

    #[test]
    fn a_snapshot_carries_the_last_items() {
        assert_eq!(omitted(0), 0);
        assert_eq!(omitted(SNAPSHOT_ITEMS), 0);
        assert_eq!(omitted(SNAPSHOT_ITEMS + 41), 41);
    }
}
