//! `GO`: the line that ends a batch. It is the client's word, not the
//! server's, so the script is cut here before anything is sent.

use super::tokens::{skip_quoted, tokens};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub sql: String,
    /// The 0-based line of the script this batch starts at: the server counts
    /// its error lines from the batch's own first line.
    pub line: usize,
    /// `GO 5` runs the batch five times.
    pub count: u32,
}

/// The script's batches, without the blank ones.
pub fn split(script: &str) -> Vec<Batch> {
    let mut batches = Vec::new();
    let (mut from, mut from_line, mut line) = (0, 0, 0);
    let mut at = 0;
    let mut line_start = true;
    let mut push = |sql: &str, line: usize, count: u32| {
        if !sql.trim().is_empty() && count > 0 {
            batches.push(Batch {
                sql: sql.to_owned(),
                line,
                count,
            });
        }
    };
    while at < script.len() {
        if line_start {
            line_start = false;
            let end = script[at..].find('\n').map_or(script.len(), |n| at + n);
            if let Some(count) = separator(&script[at..end]) {
                push(&script[from..at], from_line, count);
                at = (end + 1).min(script.len());
                line += 1;
                (from, from_line, line_start) = (at, line, true);
                continue;
            }
        }
        if let Some(end) = skip_quoted(script, at) {
            line += script[at..end].matches('\n').count();
            at = end;
            continue;
        }
        let c = script[at..].chars().next().unwrap_or('\n');
        if c == '\n' {
            line += 1;
            line_start = true;
        }
        at += c.len_utf8();
    }
    push(&script[from..], from_line, 1);
    batches
}

/// How many times a `GO` line runs the batch above it; `None` for a line that
/// isn't one.
fn separator(line: &str) -> Option<u32> {
    let mut pairs = line.as_bytes().windows(2);
    if !pairs.any(|pair| pair.eq_ignore_ascii_case(b"go")) {
        return None;
    }
    // The `;` is missing when a comment stays open past the line.
    let line = format!("{line}\n;");
    match tokens(&line).as_slice() {
        [go, count @ .., end] if go.is("GO") && end.symbol(";") => match count {
            [] => Some(1),
            [count] => count.text.parse().ok(),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(script: &str) -> Vec<(String, usize, u32)> {
        split(script)
            .into_iter()
            .map(|b| (b.sql.trim().to_owned(), b.line, b.count))
            .collect()
    }

    #[test]
    fn go_on_its_own_line_ends_a_batch() {
        assert_eq!(
            cut("CREATE TABLE a(i int)\r\nGO\r\n  go 3 -- thrice\nSELECT 1\nGo 2\nSELECT 2"),
            [
                ("CREATE TABLE a(i int)".to_owned(), 0, 1),
                ("SELECT 1".to_owned(), 3, 2),
                ("SELECT 2".to_owned(), 5, 1),
            ]
        );
    }

    #[test]
    fn go_inside_text_comments_or_names_is_not_a_separator() {
        for script in [
            "SELECT '\nGO\n'",
            "/*\nGO\n*/ SELECT 1",
            "SELECT 1 AS\ngoal",
            "SELECT 1 GO",
            "SELECT [\nGO\n]",
        ] {
            assert_eq!(cut(script).len(), 1, "{script}");
        }
    }

    #[test]
    fn a_comment_after_go_only_joins_it_when_it_closes_there() {
        assert_eq!(
            cut("SELECT 1\nGO /* done */\nSELECT 2\nGO 2 /* x */ -- y\nSELECT 3"),
            [
                ("SELECT 1".to_owned(), 0, 1),
                ("SELECT 2".to_owned(), 2, 2),
                ("SELECT 3".to_owned(), 4, 1),
            ]
        );
        let open = "SELECT 1\nGO /* a /* b */\nGO\n*/";
        assert_eq!(
            cut(&format!("{open}\nGO\nSELECT 2")),
            [(open.to_owned(), 0, 1), ("SELECT 2".to_owned(), 5, 1)]
        );
    }

    #[test]
    fn lines_inside_quotes_count_for_the_next_batch() {
        assert_eq!(cut("SELECT 'a\nb'\nGO\nSELECT 2")[1].1, 3);
    }

    #[test]
    fn a_batch_repeated_zero_times_or_blank_does_not_run() {
        assert!(cut("SELECT 1\nGO 0\n\nGO\n").is_empty());
    }

    #[test]
    fn a_comment_can_come_before_go_on_its_line() {
        assert_eq!(cut("SELECT 1\n/* a */ GO 3 -- b\nSELECT 2")[0].2, 3);
        assert_eq!(cut("SELECT 1\n/* a */ GO\nSELECT 2")[1].1, 2);
        assert_eq!(cut("SELECT 1\n/* GO */ SELECT 2\n/* a */ GOTO x").len(), 1);
    }
}
