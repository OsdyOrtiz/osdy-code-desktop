//! A script with its lines and spaces in order. Only white space and the case
//! of the language's words change: the result is read again and compared, and
//! anything else gives the script up.
//!
//! The style: four spaces; the words T-SQL reserves in capitals, and a few
//! more where the ones around them tell what they are (`ROWS ONLY`), but
//! never names, types or the functions that aren't reserved words; a clause
//! per line; a column per line when there are several; `AND` and `OR` on their
//! own lines. A short `SELECT` of one thing, and whatever isn't known here,
//! stay in one line.

mod atoms;
mod layout;
#[cfg(test)]
mod tests;

use super::batches::split;
use super::tokens::{Kind, Token};
use atoms::{atoms, known};
use layout::Layout;

/// The script formatted, every line after its first one's indentation. `None`
/// when it can't be read safely (a quote, a comment or a parenthesis without
/// its other end) or formatting it would change more than white space and the
/// case of the language's words.
pub fn format(script: &str) -> Option<String> {
    let lone_return = |(at, _)| script.as_bytes().get(at + 1) != Some(&b'\n');
    if script.match_indices('\r').any(lone_return) {
        return None;
    }
    if script.trim().is_empty() {
        return Some(script.to_owned());
    }
    let first = script.lines().find(|line| !line.trim().is_empty())?;
    let writer = Writer {
        base: &first[..first.len() - first.trim_start().len()],
        newline: if script.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        },
    };

    let mut out = String::new();
    let mut from = 0;
    // An empty line above what comes next.
    let mut blank = false;
    let ends = script.match_indices('\n').map(|(at, _)| at + 1);
    let lines: Vec<_> = std::iter::once(0).chain(ends).collect();
    for batch in split(script) {
        let start = lines[batch.line];
        writer.separators(&script[from..start], blank, &mut out);
        Layout::new(&batch.sql)?.write(&writer, &mut out);
        from = start + batch.sql.len();
        blank = newlines(&batch.sql[batch.sql.trim_end().len()..]) > 1;
    }
    writer.separators(&script[from..], blank, &mut out);
    if script.ends_with('\n') {
        out.push_str(writer.newline);
    }
    same_script(script, &out).then_some(out)
}

/// Whether two scripts are the same but for white space and the case of the
/// language's words.
fn same_script(a: &str, b: &str) -> bool {
    let same = |(a, b): (&Token, &Token)| {
        a.kind == b.kind
            && match a.kind {
                Kind::Comment => a.text.trim_end() == b.text.trim_end(),
                Kind::Word if known(b.text) => a.text.eq_ignore_ascii_case(b.text),
                _ => a.text == b.text,
            }
    };
    let (batches, others) = (split(a), split(b));
    let whole = |a: &str, b: &str| {
        let (a, b) = (atoms(a), atoms(b));
        a.len() == b.len() && a.iter().zip(&b).all(same)
    };
    batches.len() == others.len()
        && batches.iter().zip(&others).all(|(a, b)| a.count == b.count && whole(&a.sql, &b.sql))
        // The `GO` lines, and what they leave out.
        && whole(a, b)
}

fn newlines(text: &str) -> usize {
    text.matches('\n').count()
}

struct Writer<'a> {
    /// The indentation of every line.
    base: &'a str,
    newline: &'a str,
}

impl Writer<'_> {
    /// The lines between two batches, `GO` and what never runs, as they are.
    fn separators(&self, text: &str, mut blank: bool, out: &mut String) {
        for line in text.lines() {
            if line.trim().is_empty() {
                blank = true;
                continue;
            }
            self.next_line(blank, out);
            out.push_str(line.trim_end());
            blank = false;
        }
    }

    fn next_line(&self, blank: bool, out: &mut String) {
        if !out.is_empty() {
            out.push_str(self.newline);
            if blank {
                out.push_str(self.newline);
            }
        }
    }

    fn line(&self, depth: usize, blank: bool, out: &mut String) {
        self.next_line(blank, out);
        out.push_str(self.base);
        out.push_str(&"    ".repeat(depth));
    }
}
