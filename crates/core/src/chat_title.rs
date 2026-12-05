//! Chat titles written by the session's model: which first messages ask for
//! one, the one-shot prompt that asks, and the title read from the reply.

/// The longest title kept, in characters.
pub const MAX_CHARS: usize = 60;
/// How much of the first message the model reads, in characters.
const MESSAGE_CHARS: usize = 2000;

/// Whether `text`, the first message of a conversation, asks the model for a
/// title: commands (`/…`) and shell runs (`!…`) are not a conversation yet.
pub fn wants_title(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && !text.starts_with('/') && !text.starts_with('!')
}

/// The one-shot request that names a conversation from its first message.
pub fn prompt(message: &str) -> String {
    let message = cut(message.trim(), MESSAGE_CHARS);
    format!(
        "Write a short title (3 to 6 words) for a chat that starts with the message below. \
         Use the language of the message. Reply with the title only: no quotes, no \
         trailing period, no label, no commentary.\n\n<message>\n{message}\n</message>\n"
    )
}

/// The title in a model `reply`: its first line of text without fences, a
/// `Title:` label, wrapping quotes, markdown emphasis or a trailing period;
/// whitespace collapsed and at most [`MAX_CHARS`] characters.
pub fn parse(reply: &str) -> Option<String> {
    let line = reply
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("```"))?;
    let line = line.trim_start_matches('#').trim();
    let line = ["Title:", "title:", "TITLE:", "Título:", "Titulo:"]
        .iter()
        .find_map(|label| line.strip_prefix(label))
        .unwrap_or(line);
    let line = line
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '*' | '_' | '“' | '”' | '«' | '»'))
        .trim()
        .trim_end_matches('.')
        .trim();
    let title = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = cut(&title, MAX_CHARS).trim_end().to_string();
    (!title.is_empty()).then_some(title)
}

/// The first `max` characters of `text`.
fn cut(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_asks_for_a_title_but_commands_do_not() {
        assert!(wants_title("fix the login bug"));
        assert!(wants_title("  explain this file "));
        assert!(!wants_title("/model"));
        assert!(!wants_title("  /compact now"));
        assert!(!wants_title("!ls -la"));
        assert!(!wants_title("   "));
        assert!(!wants_title(""));
    }

    #[test]
    fn the_prompt_quotes_the_message_and_caps_its_length() {
        let p = prompt("  arreglá el login  ");
        assert!(p.contains("<message>\narreglá el login\n</message>"));
        assert!(p.contains("Use the language of the message"));
        let long = "é".repeat(5000);
        let p = prompt(&long);
        assert_eq!(p.matches('é').count(), MESSAGE_CHARS);
    }

    #[test]
    fn the_title_is_the_first_line_without_decoration() {
        assert_eq!(parse("Fix login bug").as_deref(), Some("Fix login bug"));
        assert_eq!(
            parse("\n```\n\"Arreglar el login.\"\n```").as_deref(),
            Some("Arreglar el login")
        );
        assert_eq!(
            parse("Title: **Refactor parser**").as_deref(),
            Some("Refactor parser")
        );
        assert_eq!(
            parse("# Deploy   to   staging\nmore").as_deref(),
            Some("Deploy to staging")
        );
        assert_eq!(
            parse("«Títulos automáticos»").as_deref(),
            Some("Títulos automáticos")
        );
    }

    #[test]
    fn an_empty_reply_has_no_title() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("\n  \n```\n```"), None);
        assert_eq!(parse("\"\""), None);
    }

    #[test]
    fn a_long_title_is_cut_at_the_limit() {
        let title = parse(&"ñ".repeat(100)).unwrap();
        assert_eq!(title.chars().count(), MAX_CHARS);
    }
}
