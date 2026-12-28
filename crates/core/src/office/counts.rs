use crate::i18n::{Language, tr};

pub fn counts_text(
    language: Language,
    sessions: usize,
    working: usize,
    needs_you: usize,
) -> String {
    let part = |count: usize, one, many| {
        tr(language, if count == 1 { one } else { many }).replace("{count}", &count.to_string())
    };
    let mut text = part(sessions, "{count} session", "{count} sessions");
    text.push_str(" · ");
    text.push_str(&part(
        working,
        "{count} subagent working",
        "{count} subagents working",
    ));
    if needs_you != 0 {
        text.push_str(" · ");
        text.push_str(&part(needs_you, "{count} needs you", "{count} need you"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_counts_are_pluralized_in_both_languages() {
        use Language::{English, Spanish};
        assert_eq!(
            counts_text(English, 1, 1, 1),
            "1 session · 1 subagent working · 1 needs you"
        );
        assert_eq!(
            counts_text(Spanish, 1, 1, 1),
            "1 sesión · 1 subagente trabajando · 1 te necesita"
        );
        assert_eq!(
            counts_text(English, 4, 11, 2),
            "4 sessions · 11 subagents working · 2 need you"
        );
        assert_eq!(
            counts_text(Spanish, 4, 11, 2),
            "4 sesiones · 11 subagentes trabajando · 2 te necesitan"
        );
        assert_eq!(
            counts_text(English, 2, 0, 0),
            "2 sessions · 0 subagents working"
        );
        assert_eq!(
            counts_text(Spanish, 2, 0, 0),
            "2 sesiones · 0 subagentes trabajando"
        );
    }
}
