//! A conversation as the phone receives it: [`transcript::Item`]s in the
//! contract's wire form (docs/remote-protocol.md, "Item"), and what to send
//! after it changed.

use serde::Serialize;

use crate::transcript::{self, NoticeLevel, ToolStatus};

/// Longest text an item carries, in bytes; a longer one is cut and its
/// item marked `truncated`.
pub const TEXT_LIMIT: usize = 16 * 1024;

/// Most items a snapshot carries: the conversation's last ones.
pub const SNAPSHOT_ITEMS: usize = 200;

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
        #[serde(skip_serializing_if = "is_false")]
        truncated: bool,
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
    },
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
pub fn items(items: &[transcript::Item]) -> Vec<Item> {
    items
        .iter()
        .filter(|item| transcript::assistant_visible(item))
        .map(item)
        .collect()
}

fn item(item: &transcript::Item) -> Item {
    use transcript::Item as Source;
    match item {
        Source::User { text, .. } => {
            let (text, truncated) = head(text);
            Item::User { text, truncated }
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
            ..
        } => {
            let (args, args_cut) = head(&serde_json::to_string_pretty(args).unwrap_or_default());
            let (output, output_cut) = tail(output);
            Item::Tool {
                call_id: call_id.clone(),
                name: name.clone(),
                args,
                status: match status {
                    ToolStatus::Running => Status::Running,
                    ToolStatus::Done => Status::Done,
                    ToolStatus::Failed => Status::Failed,
                },
                output,
                duration_ms: *duration_ms,
                truncated: args_cut || output_cut,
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
        Source::Custom { text, .. } => message(text),
        Source::CommandOutput { notices, .. } => {
            let lines: Vec<&str> = notices.iter().map(|(_, text)| text.as_str()).collect();
            message(&lines.join("\n"))
        }
    }
}

fn message(text: &str) -> Item {
    let (text, truncated) = head(text);
    Item::Message { text, truncated }
}

/// `text` cut to [`TEXT_LIMIT`] bytes keeping its start, and whether it was.
fn head(text: &str) -> (String, bool) {
    if text.len() <= TEXT_LIMIT {
        return (text.to_owned(), false);
    }
    let end = (0..=TEXT_LIMIT)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    (text[..end].to_owned(), true)
}

/// `text` cut to [`TEXT_LIMIT`] bytes keeping its end (a command's errors
/// and summary come last), and whether it was.
fn tail(text: &str) -> (String, bool) {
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
    use serde_json::{Value, json};

    use super::*;
    use crate::transcript::Block as Source;

    fn assistant(blocks: Vec<Source>, streaming: bool) -> transcript::Item {
        transcript::Item::Assistant {
            blocks,
            streaming,
            error: None,
        }
    }

    fn json_of(items: &[transcript::Item]) -> Value {
        serde_json::to_value(super::items(items)).unwrap()
    }

    fn message(text: &str) -> Item {
        Item::Message {
            text: text.into(),
            truncated: false,
        }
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
                {"kind": "user", "text": "run the tests"},
                {"kind": "assistant", "blocks": [
                    {"type": "thinking", "text": "Let me look"},
                    {"type": "text", "text": "Done."}
                ], "streaming": false, "error": "aborted"},
                {"kind": "tool", "callId": "c1", "name": "bash", "args": "{\n  \"command\": \"cargo test\"\n}",
                 "status": "failed", "output": "1 failed", "durationMs": 1200},
                {"kind": "tool", "callId": "c2", "name": "read", "args": "{}", "status": "running", "output": ""},
                {"kind": "shell", "command": "ls", "output": "a\nb", "status": "done"},
                {"kind": "notice", "severity": "warning", "text": "Retrying"},
                {"kind": "message", "text": "Helper answer"},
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
        let items = super::items(&[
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
        ]);
        let Item::User { text, truncated } = &items[0] else {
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
                truncated: false
            }
        );
        assert_eq!(serde_json::to_value(&items[0]).unwrap()["truncated"], true);
    }

    #[test]
    fn a_cut_in_any_tool_field_marks_the_item() {
        let items = super::items(&[transcript::Item::Tool {
            call_id: "c".into(),
            name: "write".into(),
            args: json!({"content": "x".repeat(TEXT_LIMIT)}),
            status: ToolStatus::Done,
            output: "ok".into(),
            images: vec![],
            details: Value::Null,
            duration_ms: None,
        }]);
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
