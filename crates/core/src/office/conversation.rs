//! What Osdy Office's side panel shows of a session's conversation: what was
//! said, without reasoning, tool calls or their output.

use crate::attachments::summary;
use crate::transcript::{Block, Item, NoticeLevel};

/// The panel draws every message it is given, so it gets only the last ones.
const MESSAGES: usize = 40;
const TEXT_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    You,
    Agent,
    /// What the app or an extension command said.
    Notice,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Its item's place in the transcript.
    pub index: usize,
    pub voice: Voice,
    pub text: String,
    /// Images that came with it.
    pub images: usize,
    /// `text` is only the beginning.
    pub cut: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Excerpt {
    pub messages: Vec<Message>,
    /// There are older messages than these.
    pub earlier: bool,
}

/// The last messages of a conversation, oldest first.
pub fn excerpt(items: &[Item]) -> Excerpt {
    let mut newest = items.iter().enumerate().rev().flat_map(said);
    let mut messages: Vec<_> = newest.by_ref().take(MESSAGES).collect();
    messages.reverse();
    Excerpt {
        messages,
        earlier: newest.next().is_some(),
    }
}

/// What an item says, last first.
fn said((index, item): (usize, &Item)) -> impl Iterator<Item = Message> {
    let (mut after, mut images) = (None, 0);
    let (voice, text) = match item {
        Item::User { text, images: sent } => {
            images = sent.len();
            (Voice::You, summary(text))
        }
        Item::Assistant { blocks, error, .. } => {
            after = error.clone().map(|error| (Voice::Error, error));
            let texts: Vec<_> = blocks
                .iter()
                .filter_map(|block| match block {
                    Block::Text(text) => Some(text.as_str()),
                    Block::Thinking(_) | Block::ToolCall => None,
                })
                .collect();
            (Voice::Agent, texts.join("\n\n"))
        }
        Item::Notice { level, text } => match level {
            NoticeLevel::Info => (Voice::Notice, String::new()),
            NoticeLevel::Warning => (Voice::Notice, text.clone()),
            NoticeLevel::Error => (Voice::Error, text.clone()),
        },
        Item::CommandOutput { notices, .. } => {
            let lines: Vec<_> = notices.iter().map(|(_, text)| text.as_str()).collect();
            (Voice::Notice, lines.join("\n"))
        }
        Item::Tool { .. } | Item::Shell { .. } | Item::Custom { .. } => {
            (Voice::Notice, String::new())
        }
    };
    after
        .into_iter()
        .chain([(voice, text)])
        .filter(move |(_, text)| images > 0 || !text.trim().is_empty())
        .map(move |(voice, mut text)| {
            let end = text.floor_char_boundary(TEXT_BYTES);
            let cut = end < text.len();
            text.truncate(end);
            Message {
                index,
                voice,
                text,
                images,
                cut,
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::ToolStatus;

    fn said(text: &str, streaming: bool) -> Item {
        Item::Assistant {
            blocks: vec![
                Block::Thinking("private reasoning".into()),
                Block::Text(text.into()),
                Block::ToolCall,
            ],
            streaming,
            error: None,
        }
    }

    fn you(text: &str) -> Item {
        Item::User {
            text: text.into(),
            images: Vec::new(),
        }
    }

    fn lines(excerpt: &Excerpt) -> Vec<(usize, Voice, &str)> {
        excerpt
            .messages
            .iter()
            .map(|m| (m.index, m.voice, m.text.as_str()))
            .collect()
    }

    #[test]
    fn an_excerpt_keeps_what_was_said_and_drops_reasoning_and_tools() {
        let items = [
            you("Fix the form"),
            said("I'll look.", false),
            Item::Tool {
                call_id: "1".into(),
                name: "read".into(),
                args: serde_json::json!({"path": "secret.txt"}),
                status: ToolStatus::Done,
                output: "file contents".into(),
                images: Vec::new(),
                details: Default::default(),
                duration_ms: None,
            },
            said("  ", false),
            Item::Notice {
                level: NoticeLevel::Info,
                text: "Model changed".into(),
            },
            Item::CommandOutput {
                command: "/gentle:doctor".into(),
                notices: vec![
                    (NoticeLevel::Info, "Node: ok".into()),
                    (NoticeLevel::Warning, "npm: old".into()),
                ],
            },
            Item::Notice {
                level: NoticeLevel::Error,
                text: "Not delivered".into(),
            },
            Item::Assistant {
                blocks: vec![Block::Text("Half".into())],
                streaming: false,
                error: Some("overloaded".into()),
            },
            said("Writing the", true),
        ];
        let shown = excerpt(&items);
        assert_eq!(
            lines(&shown),
            [
                (0, Voice::You, "Fix the form"),
                (1, Voice::Agent, "I'll look."),
                (5, Voice::Notice, "Node: ok\nnpm: old"),
                (6, Voice::Error, "Not delivered"),
                (7, Voice::Agent, "Half"),
                (7, Voice::Error, "overloaded"),
                (8, Voice::Agent, "Writing the"),
            ]
        );
        assert!(!shown.earlier);
    }

    #[test]
    fn an_excerpt_is_the_end_of_a_long_conversation_and_says_what_it_cut() {
        let mut items: Vec<_> = (0..MESSAGES + 1).map(|i| you(&i.to_string())).collect();
        let shown = excerpt(&items[1..]);
        assert_eq!((shown.messages.len(), shown.earlier), (MESSAGES, false));
        let shown = excerpt(&items);
        assert_eq!((shown.messages.len(), shown.earlier), (MESSAGES, true));
        assert_eq!(shown.messages[0].index, 1);

        items.push(said(&"é".repeat(TEXT_BYTES), false));
        let last = excerpt(&items).messages.pop().unwrap();
        assert_eq!((last.text.len(), last.cut), (TEXT_BYTES, true));
    }
}
