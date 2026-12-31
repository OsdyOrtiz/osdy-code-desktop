//! What the script's editor does to it at once: commenting lines out and back
//! in, and laying it out.

use std::ops::Range;

use super::tokens::{Token, pieces};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// What `text` replaces.
    pub range: Range<usize>,
    pub text: String,
    /// The same text selected, in the script after the edit.
    pub selection: Range<usize>,
}

/// Comment out the lines `selection` touches with `--`, or bring them back
/// when all of them already are. Blank lines stay as they are and don't count.
/// `None` when there is nothing but them.
pub fn toggle_comment(script: &str, selection: Range<usize>) -> Option<Edit> {
    let start = script[..selection.start].rfind('\n').map_or(0, |n| n + 1);
    // A selection of whole lines ends at the start of the next one, which
    // isn't selected.
    let last = match script[selection.clone()].strip_suffix('\n') {
        Some(rest) => selection.start + rest.len(),
        None => selection.end,
    };
    let end = script[last..].find('\n').map_or(script.len(), |n| last + n);
    let lines = || script[start..end].split('\n');
    let indent = |line: &str| line.len() - line.trim_start().len();
    let shared = |a: &str, b: &str| -> usize {
        let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b);
        same.map(|(c, _)| c.len_utf8()).sum()
    };
    let written = || lines().filter(|line| !line.trim().is_empty());

    // The indent they share, character by character: a tab isn't a space.
    let first = written().next()?;
    let column = written()
        .map(|line| shared(first, line).min(indent(line)))
        .min()?;
    let commented = written().all(|line| line.trim_start().starts_with("--"));
    let (mut text, mut from, mut to) = (String::new(), selection.start, selection.end);
    let mut at = start;
    for (n, line) in lines().enumerate() {
        if n > 0 {
            text.push('\n');
        }
        if line.trim().is_empty() {
            text.push_str(line);
        } else if commented {
            let mark = indent(line);
            let rest = &line[mark + 2..];
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            text.push_str(&line[..mark]);
            text.push_str(rest);
            let gone = line.len() - mark - rest.len();
            for (edge, was) in [(&mut from, selection.start), (&mut to, selection.end)] {
                *edge -= was.saturating_sub(at + mark).min(gone);
            }
        } else {
            text.push_str(&line[..column]);
            text.push_str("-- ");
            text.push_str(&line[column..]);
            // A selection from the line's start takes the mark in.
            from += if selection.start > at + column { 3 } else { 0 };
            to += if selection.end >= at + column { 3 } else { 0 };
        }
        at += line.len() + 1;
    }
    if selection.is_empty() {
        from = to;
    }
    Some(Edit {
        range: start..end,
        text,
        selection: from..to,
    })
}

/// Lay out the lines from the selection's first one to its end, or everything
/// without one. `None` when they can't be read safely; when they already are
/// laid out, the edit's text is the one it replaces.
pub fn format(script: &str, selection: Range<usize>) -> Option<Edit> {
    let range = if selection.is_empty() {
        0..script.len()
    } else {
        script[..selection.start].rfind('\n').map_or(0, |n| n + 1)..selection.end
    };
    // Alone, a part of a text, a comment or a name would read as something
    // else.
    let cuts = |piece: &Token| {
        let inside = |at| piece.start < at && at < piece.end();
        inside(range.start) || inside(range.end)
    };
    if pieces(script).iter().any(cuts) {
        return None;
    }
    // The blanks at its end keep it apart from what isn't selected.
    let written = script[range.clone()].trim_end().len();
    let range = match range.end < script.len() {
        true => range.start..range.start + written,
        false => range,
    };
    let text = super::format::format(&script[range.clone()])?;
    let selection = if selection.is_empty() {
        // Only the blanks change, so what is before the cursor still is.
        let written = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
        let before = written(&script[..selection.start]);
        let mut words = text.char_indices().filter(|(_, c)| !c.is_whitespace());
        let last = before.checked_sub(1).and_then(|last| words.nth(last));
        let cursor = last.map_or(0, |(at, c)| at + c.len_utf8());
        cursor..cursor
    } else {
        range.start..range.start + text.len()
    };
    Some(Edit {
        range,
        text,
        selection,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` marks both ends of the selection, or the cursor.
    fn toggled(marked: &str) -> String {
        let from = marked.find('|').unwrap();
        let rest = marked.replacen('|', "", 1);
        let to = rest.find('|').unwrap_or(from);
        let script = rest.replace('|', "");
        let Some(edit) = toggle_comment(&script, from..to) else {
            return marked.into();
        };
        let mut after = script.clone();
        after.replace_range(edit.range, &edit.text);
        let Range { start, end } = edit.selection;
        after.insert(end, '|');
        if start != end {
            after.insert(start, '|');
        }
        after
    }

    #[test]
    fn the_lines_touched_are_commented_at_their_common_indent() {
        assert_eq!(
            toggled("a\n  SEL|ECT 1\n\n    FROM| t\nb"),
            "a\n  -- SEL|ECT 1\n\n  --   FROM| t\nb"
        );
        // The next line's start isn't the next line.
        assert_eq!(toggled("|a\nb\n|c"), "|-- a\n-- b\n|c");
        assert_eq!(toggled("a\nñ|andú"), "a\n-- ñ|andú");
        assert_eq!(toggled("|a"), "-- |a");
    }

    #[test]
    fn commented_lines_come_back_as_they_were() {
        for marked in [
            "a\n  SEL|ECT 1\n\n    FROM| t\nb",
            "|a\nb\n|c",
            "a\nñ|andú",
            "|a",
            "\t|a|",
            "|\u{a0}a\r\n b\r\n|",
            "|\ta\n    b\n\t  c|",
            "|\t a\n\t\tb|",
        ] {
            assert_eq!(toggled(&toggled(marked)), marked);
        }
        assert_eq!(toggled("--|a"), "|a");
        assert_eq!(toggled("-|-  a"), "| a");
    }

    #[test]
    fn a_mix_is_commented_and_a_comment_inside_survives() {
        assert_eq!(toggled("|-- a\nb|"), "|-- -- a\n-- b|");
        assert_eq!(toggled("|-- -- a\n-- b|"), "|-- a\nb|");
    }

    #[test]
    fn blank_lines_alone_change_nothing() {
        for marked in ["|", "a\n|\nb", "|\n  \n|"] {
            assert_eq!(toggled(marked), marked);
        }
    }

    /// The script formatted, with `|` as in [`toggled`]; `None` when it is
    /// left as it is.
    fn formatted(marked: &str) -> Option<String> {
        let from = marked.find('|').unwrap();
        let rest = marked.replacen('|', "", 1);
        let to = rest.find('|').unwrap_or(from);
        let mut script = rest.replace('|', "");
        let edit = format(&script, from..to)?;
        script.replace_range(edit.range, &edit.text);
        let Range { start, end } = edit.selection;
        script.insert(end, '|');
        if start != end {
            script.insert(start, '|');
        }
        Some(script)
    }

    #[test]
    fn everything_is_formatted_and_the_cursor_stays_by_its_word() {
        let check = |marked: &str, expected: &str| {
            assert_eq!(formatted(marked).as_deref(), Some(expected), "{marked}");
        };
        check("select a|,b from t", "SELECT\n    a|,\n    b\nFROM t");
        check("|select ñ from t", "|SELECT ñ FROM t");
        check("select ñ from   t|", "SELECT ñ FROM t|");
        check("|", "|");
    }

    #[test]
    fn a_selection_is_formatted_from_its_first_lines_start_and_stays_selected() {
        assert_eq!(
            formatted("select  1\nselect |a from t|\nselect  2").as_deref(),
            Some("select  1\n|SELECT a FROM t|\nselect  2")
        );
        // The blanks before what isn't selected keep the words apart.
        for (marked, expected) in [
            ("|select  a |from t", "|SELECT a| from t"),
            ("|select  a -- x\n\n|from t", "|SELECT a -- x|\n\nfrom t"),
            ("a\n| \n|b", "a\n| \nb"),
        ] {
            assert_eq!(formatted(marked).as_deref(), Some(expected), "{marked}");
        }
    }

    #[test]
    fn formatted_text_is_its_own_replacement() {
        let script = "SELECT a FROM t";
        let edit = format(script, 0..0).unwrap();
        assert_eq!(&script[edit.range], edit.text);
    }

    #[test]
    fn what_cannot_be_read_safely_is_left_alone() {
        for marked in [
            "|select 'a",
            "select (|a",
            // Alone, each selection would read as SQL.
            "select '\n|select  a|\n'",
            "/*\n|select  a|\n*/",
            "|select a from or|ders",
        ] {
            assert_eq!(formatted(marked), None, "{marked}");
        }
    }
}
