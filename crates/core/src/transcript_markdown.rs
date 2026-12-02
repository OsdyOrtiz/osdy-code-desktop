//! A conversation as Markdown and the user images it links to, without file I/O.

use std::{borrow::Cow, fmt::Write as _};

use serde_json::Value;

use crate::transcript::{Block, Item, UserImage};

pub struct Export<'a> {
    pub markdown: String,
    pub image_directory: String,
    /// Original user images and their file names within `image_directory`.
    pub images: Vec<(&'a UserImage, String)>,
}

pub fn format<'a>(items: &'a [Item], stem: &str) -> Export<'a> {
    let image_directory = format!("{stem}-images");
    let image_link_directory = link_segment(&image_directory);
    let mut images = Vec::new();
    let mut out = String::new();
    for item in items {
        match item {
            Item::User {
                text,
                images: user_images,
            } => {
                out.push_str("## You\n\n");
                paragraph(&mut out, text);
                for image in user_images {
                    let number = images.len() + 1;
                    let extension = match image.mime_type.as_str() {
                        "image/png" => "png",
                        "image/jpeg" => "jpg",
                        "image/gif" => "gif",
                        "image/webp" => "webp",
                        _ => "bin",
                    };
                    let name = format!("{number}.{extension}");
                    let _ = writeln!(out, "![image {number}]({image_link_directory}/{name})\n");
                    images.push((image, name));
                }
            }
            Item::Assistant { blocks, error, .. } => {
                // Tool-call markers aren't content; their entries follow as Items.
                let mut visible = blocks
                    .iter()
                    .filter(|block| match block {
                        Block::Text(text) | Block::Thinking(text) => !text.trim().is_empty(),
                        Block::ToolCall => false,
                    })
                    .peekable();
                if visible.peek().is_some() || error.is_some() {
                    out.push_str("## Agent\n\n");
                }
                for block in visible {
                    match block {
                        Block::Text(text) => paragraph(&mut out, text),
                        Block::Thinking(text) => {
                            out.push_str("<details>\n<summary>Thinking</summary>\n\n");
                            paragraph(&mut out, text);
                            out.push_str("</details>\n\n");
                        }
                        Block::ToolCall => (),
                    }
                }
                if let Some(error) = error {
                    notice(&mut out, error);
                }
            }
            Item::Tool {
                name,
                args,
                details,
                output,
                ..
            } => {
                let subject = crate::tools::summarize(name, args, details).subject;
                if subject.ends_with('…')
                    && let Some(argument) = tool_argument(name, args)
                {
                    if argument.contains(['\r', '\n']) {
                        inline_code(&mut out, name);
                        code_block(&mut out, &argument);
                    } else {
                        inline_code(&mut out, &format!("{name} {argument}"));
                    }
                } else if !subject.is_empty() {
                    inline_code(&mut out, &format!("{name} {subject}"));
                } else if args.is_null() || args.as_object().is_some_and(|args| args.is_empty()) {
                    inline_code(&mut out, name);
                } else {
                    inline_code(&mut out, &format!("{name} {args}"));
                }
                code_block(&mut out, output);
            }
            Item::Shell {
                command, output, ..
            } => {
                inline_code(&mut out, &format!("!{command}"));
                code_block(&mut out, output);
            }
            Item::Notice { text, .. } => notice(&mut out, text),
            Item::Custom { text, .. } => paragraph(&mut out, text),
            Item::CommandOutput { command, notices } => {
                inline_code(&mut out, command);
                for (_, text) in notices {
                    notice(&mut out, text);
                }
            }
        }
    }
    Export {
        markdown: out,
        image_directory,
        images,
    }
}

fn tool_argument<'a>(name: &str, args: &'a Value) -> Option<Cow<'a, str>> {
    let keys: &[&str] = match name {
        "bash" => &["command"],
        "read" | "write" | "edit" | "ls" => &["path"],
        "grep" | "find" => &["pattern"],
        "todo" => &["action"],
        "browser" => &["url", "target", "js", "text", "op"],
        "screen" => &["command", "text", "op"],
        _ => &[
            "path", "command", "query", "url", "pattern", "prompt", "task",
        ],
    };
    let arg = |value: &Value| !value.is_null() && value.as_str() != Some("");
    let value = if let Some(object) = args.as_object() {
        keys.iter()
            .find_map(|key| object.get(*key).filter(|value| arg(value)))
            .or_else(|| object.values().find(|value| arg(value)))?
    } else {
        Some(args).filter(|value| arg(value))?
    };
    Some(
        value
            .as_str()
            .map_or_else(|| Cow::Owned(value.to_string()), Cow::Borrowed),
    )
}

fn paragraph(out: &mut String, text: &str) {
    if !text.trim().is_empty() {
        crate::markdown::push_with_closed_fence(out, text);
        out.push_str("\n\n");
    }
}

fn notice(out: &mut String, text: &str) {
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let _ = writeln!(
            out,
            "*{}*\n",
            line.replace('\\', "\\\\").replace('*', "\\*")
        );
    }
}

fn backticks(text: &str, minimum: usize) -> String {
    let longest = text
        .as_bytes()
        .split(|&byte| byte != b'`')
        .map(<[u8]>::len)
        .max()
        .unwrap_or(0);
    "`".repeat(minimum.max(longest + 1))
}

fn inline_code(out: &mut String, text: &str) {
    let text = text.replace(['\r', '\n'], " ");
    let fence = backticks(&text, 1);
    // The parser removes one space on both ends; pad to keep literal
    // backticks separate from delimiters and preserve boundary spaces.
    let pad = if text.starts_with(['`', ' ']) || text.ends_with(['`', ' ']) {
        " "
    } else {
        ""
    };
    let _ = writeln!(out, "{fence}{pad}{text}{pad}{fence}\n");
}

fn code_block(out: &mut String, text: &str) {
    if !text.is_empty() {
        let fence = backticks(text, 3);
        let newline = if text.ends_with('\n') { "" } else { "\n" };
        let _ = writeln!(out, "{fence}\n{text}{newline}{fence}\n");
    }
}

fn link_segment(segment: &str) -> String {
    let mut encoded = String::new();
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{Block, NoticeLevel, ToolStatus};
    use serde_json::{Value, json};

    fn tool(path: &str, output: &str) -> Item {
        tool_call("read", json!({"path": path, "offset": 1}), output)
    }

    fn tool_call(name: &str, args: Value, output: &str) -> Item {
        Item::Tool {
            call_id: "tool-1".into(),
            name: name.into(),
            args,
            status: ToolStatus::Done,
            output: output.into(),
            images: vec![UserImage::new("image/png", "tool-image".into())],
            details: Value::Null,
            duration_ms: None,
        }
    }

    fn shell(command: &str, output: &str) -> Item {
        Item::Shell {
            command: command.into(),
            output: output.into(),
            exit_code: Some(0),
            running: false,
        }
    }

    #[test]
    fn formats_the_conversation_in_transcript_order() {
        let items = [
            Item::User {
                text: "What changed?".into(),
                images: vec![],
            },
            Item::Assistant {
                blocks: vec![Block::Thinking("Check the file.".into()), Block::ToolCall],
                streaming: false,
                error: None,
            },
            tool("src/main.rs", "fn main() {}\n"),
            Item::Assistant {
                blocks: vec![Block::Text("Nothing **yet**.".into())],
                streaming: false,
                error: None,
            },
            shell("git status", "clean"),
            Item::Notice {
                level: NoticeLevel::Info,
                text: "Ready *now*.".into(),
            },
            Item::Custom {
                kind: "helper".into(),
                text: "Helper finished.".into(),
                details: Value::Null,
            },
            Item::CommandOutput {
                command: "/doctor".into(),
                notices: vec![(NoticeLevel::Warning, "Check config.".into())],
            },
        ];
        let export = format(&items, "chat");
        assert_eq!(
            export.markdown,
            concat!(
                "## You\n\nWhat changed?\n\n",
                "## Agent\n\n<details>\n<summary>Thinking</summary>\n\nCheck the file.\n\n</details>\n\n",
                "`read src/main.rs`\n\n```\nfn main() {}\n```\n\n",
                "## Agent\n\nNothing **yet**.\n\n",
                "`!git status`\n\n```\nclean\n```\n\n",
                "*Ready \\*now\\*.*\n\nHelper finished.\n\n`/doctor`\n\n*Check config.*\n\n",
            ),
        );
        assert!(export.images.is_empty());
    }

    #[test]
    fn numbers_user_images_in_order_and_links_to_the_sibling_directory() {
        let user = |images| Item::User {
            text: String::new(),
            images,
        };
        let items = [
            user(vec![UserImage::new("image/png", "first".into())]),
            tool("x", ""),
            user(vec![
                UserImage::new("image/jpeg", "second".into()),
                UserImage::new("image/gif", "third".into()),
                UserImage::new("image/webp", "fourth".into()),
            ]),
        ];
        let export = format(&items, "my chat #1");
        assert_eq!(export.image_directory, "my chat #1-images");
        assert_eq!(
            export
                .images
                .iter()
                .map(|(image, name)| (name.as_str(), &*image.data))
                .collect::<Vec<_>>(),
            [
                ("1.png", "first"),
                ("2.jpg", "second"),
                ("3.gif", "third"),
                ("4.webp", "fourth")
            ],
        );
        let links: Vec<_> = export
            .markdown
            .lines()
            .filter(|line| line.starts_with("!["))
            .collect();
        assert_eq!(
            links,
            [
                "![image 1](my%20chat%20%231-images/1.png)",
                "![image 2](my%20chat%20%231-images/2.jpg)",
                "![image 3](my%20chat%20%231-images/3.gif)",
                "![image 4](my%20chat%20%231-images/4.webp)",
            ]
        );
    }

    #[test]
    fn export_keeps_the_screen_click_summary() {
        let click = tool_call(
            "screen",
            json!({"op": "click", "window": 885, "x": 36, "y": 212}),
            "ok",
        );
        assert_eq!(
            format(&[click], "chat").markdown,
            "`screen click 885 · 36,212`\n\n```\nok\n```\n\n",
        );
    }

    #[test]
    fn export_keeps_the_whole_main_bash_argument() {
        let bash =
            |command: &str| tool_call("bash", json!({"timeout": 5, "command": command}), "ok");
        let single_line = format!("echo {} tail", "x".repeat(130));
        let multi_line = "echo first\nprintf '```'\necho last";
        assert_eq!(
            format(&[bash(&single_line), bash(multi_line)], "chat").markdown,
            format!(
                "`bash {single_line}`\n\n```\nok\n```\n\n`bash`\n\n````\n{multi_line}\n````\n\n```\nok\n```\n\n"
            ),
        );
    }

    #[test]
    fn open_fences_do_not_hide_the_image_link_or_following_items() {
        let items = [
            Item::User {
                text: "  ````md\n```\nuser code".into(),
                images: vec![UserImage::new("image/png", "image".into())],
            },
            Item::Assistant {
                blocks: vec![Block::Text("~~~sh\r\nagent code\r\n".into())],
                streaming: false,
                error: None,
            },
            Item::Custom {
                kind: "helper".into(),
                text: "```\ncustom code".into(),
                details: Value::Null,
            },
            Item::Notice {
                level: NoticeLevel::Info,
                text: "Done".into(),
            },
        ];
        assert_eq!(
            format(&items, "chat").markdown,
            concat!(
                "## You\n\n  ````md\n```\nuser code\n````\n\n![image 1](chat-images/1.png)\n\n",
                "## Agent\n\n~~~sh\r\nagent code\r\n~~~\n\n",
                "```\ncustom code\n```\n\n*Done*\n\n",
            ),
        );
    }

    #[test]
    fn only_spaces_and_tabs_can_follow_a_closing_fence() {
        for (suffix, closer) in [("\u{a0}", "\n```"), (" \t", "")] {
            let text = format!("```text\nexample\n```{suffix}");
            let items = [
                Item::User {
                    text: text.clone(),
                    images: vec![],
                },
                Item::Notice {
                    level: NoticeLevel::Info,
                    text: "Done".into(),
                },
            ];
            assert_eq!(
                format(&items, "chat").markdown,
                format!("## You\n\n{text}{closer}\n\n*Done*\n\n"),
            );
        }
    }

    #[test]
    fn backticks_do_not_break_code_spans_or_output_fences() {
        let items = [
            tool("a``b`", "first\n`````\nlast"),
            shell("echo `date`", "```\n"),
        ];
        assert_eq!(
            format(&items, "chat").markdown,
            concat!(
                "``` read a``b` ```\n\n``````\nfirst\n`````\nlast\n``````\n\n",
                "`` !echo `date` ``\n\n````\n```\n````\n\n",
            ),
        );
    }
}
