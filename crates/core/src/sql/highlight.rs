//! Which part of the language each piece of a script is, for the colors of the
//! Database screen's editors.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use super::complete::words::WORDS;
use super::functions::KNOWN as FUNCTIONS;
use super::tokens::{Kind, RESERVED, Token, pieces_from};

/// What has a color of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Also the types.
    Keyword,
    Text,
    Number,
    Comment,
    Function,
    /// Of anything: a table, a column, an alias, a `@variable`, a `#temp`.
    Name,
    /// Also the words that compare or join conditions, and the commas.
    Operator,
}

/// Words of the language that neither its reserved ones nor the ones the editor
/// offers have: types, and what goes with `CREATE FUNCTION` or a window.
#[rustfmt::skip]
const MORE_WORDS: &[&str] = &[
    "BINARY", "CAST", "DEC", "FOLLOWING", "GEOGRAPHY", "GEOMETRY", "HIERARCHYID", "IMAGE",
    "INTEGER", "NTEXT", "PRECEDING", "RANGE", "RETURNS", "ROW", "ROWVERSION", "SMALLDATETIME",
    "SMALLMONEY", "SQL_VARIANT", "SYSNAME", "TEXT", "TIMESTAMP", "TRY_CAST", "UNBOUNDED",
];

/// The words that are operators.
const OPERATORS: &[&str] = &[
    "AND", "AS", "BETWEEN", "EXISTS", "HAVING", "IN", "IS", "LIKE", "NOT", "OR",
];

/// Of the functions, the ones with `AS` and a type in them, and the one that is
/// a type too: keywords.
const KEYWORDS: &[&str] = &["CAST", "CHAR", "TRY_CAST"];

#[derive(Default, Clone, Copy)]
struct Known {
    /// What it is without a parenthesis after it.
    part: Option<Part>,
    /// One of the server's functions.
    called: bool,
}

static KNOWN: LazyLock<HashMap<&str, Known>> = LazyLock::new(|| {
    let mut known = HashMap::<&str, Known>::new();
    let offered = WORDS.iter().flat_map(|words| words.split(' '));
    for word in RESERVED.iter().chain(MORE_WORDS).copied().chain(offered) {
        known.entry(word).or_default().part = Some(Part::Keyword);
    }
    for word in OPERATORS {
        known.entry(word).or_default().part = Some(Part::Operator);
    }
    // A value, as a name gives.
    known.entry("NULL").or_default().part = Some(Part::Name);
    for function in FUNCTIONS.iter() {
        known.entry(function.name).or_default().called = !KEYWORDS.contains(&function.name);
    }
    known
});

#[derive(Clone, Copy)]
struct Piece {
    kind: Kind,
    start: usize,
    end: usize,
}

/// A script open in an editor: a change only reads again the pieces it touches,
/// and a part is told when it is drawn.
#[derive(Default)]
pub struct Script {
    text: String,
    pieces: Vec<Piece>,
}

impl Script {
    /// The script says `text` now.
    pub fn set(&mut self, text: String) {
        let (old, new) = (self.text.as_bytes(), text.as_bytes());
        // What both start and end with, which may halve a character: no piece
        // is cut there.
        let equal = |(a, b): &(&u8, &u8)| a == b;
        let same = old.iter().zip(new).take_while(equal).count();
        let (from_end, other) = (old[same..].iter().rev(), new[same..].iter().rev());
        let changed = old.len() - from_end.zip(other).take_while(equal).count();
        // A piece is told by its own text and the byte after it: the ones that
        // end before the change are as they were.
        let first = self.pieces.partition_point(|piece| piece.end < same);
        let from = match (self.pieces.get(first), first.checked_sub(1)) {
            (Some(piece), _) if piece.start < same => piece.start,
            (_, Some(before)) => self.pieces[before].end,
            (_, None) => 0,
        };
        let moved = |at: usize| at + new.len() - old.len();
        let mut rest = first + self.pieces[first..].partition_point(|piece| piece.start < changed);
        let mut read = Vec::new();
        let mut caught_up = false;
        for token in pieces_from(&text, from) {
            let start = |rest: usize| self.pieces.get(rest).map(|piece| moved(piece.start));
            while start(rest).is_some_and(|start| start < token.start) {
                rest += 1;
            }
            // From a piece that didn't change on, none did.
            caught_up = start(rest) == Some(token.start);
            if caught_up {
                break;
            }
            read.push(Piece {
                kind: token.kind,
                start: token.start,
                end: token.end(),
            });
        }
        if !caught_up {
            rest = self.pieces.len();
        }
        for piece in &mut self.pieces[rest..] {
            (piece.start, piece.end) = (moved(piece.start), moved(piece.end));
        }
        self.pieces.splice(first..rest, read);
        self.text = text;
    }

    /// What `range` holds, in order; what has no color of its own isn't there.
    pub fn parts(&self, range: Range<usize>) -> Vec<(Range<usize>, Part)> {
        let first = self
            .pieces
            .partition_point(|piece| piece.end <= range.start);
        let mut found: Vec<(Range<usize>, Part)> = Vec::new();
        for (at, piece) in self.pieces.iter().enumerate().skip(first) {
            if piece.start >= range.end {
                break;
            }
            let Some(part) = self.part(at) else {
                continue;
            };
            let (start, end) = (piece.start.max(range.start), piece.end.min(range.end));
            match found.last_mut() {
                Some((last, same)) if last.end == start && *same == part => last.end = end,
                _ => found.push((start..end, part)),
            }
        }
        found
    }

    fn token(&self, at: usize) -> Token<'_> {
        let piece = self.pieces[at];
        Token {
            kind: piece.kind,
            text: &self.text[piece.start..piece.end],
            start: piece.start,
        }
    }

    /// The piece before `at` that isn't a comment.
    fn before(&self, at: usize) -> Option<usize> {
        (0..at)
            .rev()
            .find(|&at| self.pieces[at].kind != Kind::Comment)
    }

    fn after(&self, at: usize) -> Option<Token<'_>> {
        (at + 1..self.pieces.len())
            .find(|&at| self.pieces[at].kind != Kind::Comment)
            .map(|at| self.token(at))
    }

    /// The pieces that touch `at`, before and after it.
    fn touching(&self, at: usize) -> [Option<Token<'_>>; 2] {
        let token = self.token(at);
        let before = at.checked_sub(1).map(|at| self.token(at));
        let after = (at + 1 < self.pieces.len()).then(|| self.token(at + 1));
        [
            before.filter(|before| before.end() == token.start),
            after.filter(|after| after.start == token.end()),
        ]
    }

    fn part(&self, at: usize) -> Option<Part> {
        match self.pieces[at].kind {
            Kind::Comment => Some(Part::Comment),
            Kind::Text => Some(Part::Text),
            Kind::Quoted => Some(Part::Name),
            Kind::Symbol => self.symbol(at),
            Kind::Word => Some(self.word(at)),
        }
    }

    fn symbol(&self, at: usize) -> Option<Part> {
        let token = self.token(at);
        let [before, after] = self.touching(at);
        let digits = after.is_some_and(|after| starts_as_number(after.text));
        if token.symbol(".") {
            let number = match before {
                Some(before) if before.kind == Kind::Word => starts_as_number(before.text),
                Some(before) if before.kind == Kind::Quoted || before.symbol(".") => false,
                _ => digits,
            };
            return Some(if number { Part::Number } else { Part::Name });
        }
        // The sign of `1e-3`.
        let exponent = before.is_some_and(|before| {
            let text = before.text.to_ascii_lowercase();
            starts_as_number(&text) && text.ends_with('e') && !text.starts_with("0x")
        });
        if digits && exponent && matches!(token.text, "+" | "-") {
            return Some(Part::Number);
        }
        let operator = "=<>+-*/%&|^~!,();:".contains(token.text);
        operator.then_some(Part::Operator)
    }

    fn word(&self, at: usize) -> Part {
        let token = self.token(at);
        if starts_as_number(token.text) {
            return Part::Number;
        }
        let [_, after] = self.touching(at);
        if token.is("N") && after.is_some_and(|after| after.kind == Kind::Text) {
            return Part::Text;
        }
        let next = self.after(at);
        let followed = |symbol| next.is_some_and(|next| next.symbol(symbol));
        if token.text.starts_with(['@', '#']) || followed(".") {
            return Part::Name;
        }
        let dotted = self
            .before(at)
            .is_some_and(|before| self.token(before).symbol("."));
        let known = match dotted {
            true => None,
            false => KNOWN.get(&*token.text.to_ascii_uppercase()).copied(),
        };
        let known = known.unwrap_or_default();
        let called = followed("(") && (known.called || known.part.is_none());
        if called && !self.has_a_list(at) {
            return Part::Function;
        }
        let column = called.then_some(Part::Name);
        column.or(known.part).unwrap_or(Part::Name)
    }

    /// Whether the parenthesis after the name that ends at `at` has its columns,
    /// as in `INSERT INTO a (b)`, and not what a function is given.
    fn has_a_list(&self, mut at: usize) -> bool {
        // From `c` to the `a` of `a.b.c`.
        while let Some(dot) = self.before(at).filter(|&dot| self.token(dot).symbol(".")) {
            match self.before(dot) {
                Some(owner) => at = owner,
                None => return false,
            }
        }
        let Some(before) = self.before(at) else {
            return false;
        };
        let (token, earlier) = (self.token(before), self.before(before));
        let after_any =
            |at: Option<usize>, words: &[&str]| at.is_some_and(|at| self.token(at).is_any(words));
        token.is_any(&[
            "INDEX",
            "INSERT",
            "INTO",
            "REFERENCES",
            "STATISTICS",
            "TABLE",
            "VIEW",
            "WITH",
        ]) || token.is("AS") && earlier.is_some_and(|at| self.token(at).symbol(")"))
            || token.is("ON")
                && after_any(
                    earlier.and_then(|name| self.before(name)),
                    &["INDEX", "STATISTICS"],
                )
    }
}

/// `12`, `0xFF`, `$5`: a number, or what it starts with.
fn starts_as_number(word: &str) -> bool {
    word.strip_prefix('$')
        .unwrap_or(word)
        .starts_with(|c: char| c.is_ascii_digit())
}

#[cfg(test)]
mod tests;
