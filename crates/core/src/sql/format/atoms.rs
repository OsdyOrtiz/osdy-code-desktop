//! A script's smallest parts, and the words that go in capitals.

use crate::sql::tokens::{Kind, Token, pieces, reserved};

/// Words that aren't reserved, so they can be a name's, told by the ones
/// around them: after one of the first, before one of the last, or both.
pub(super) const IN_CONTEXT: &[(&str, &[&str], &[&str])] = &[
    ("APPLY", &["CROSS", "OUTER"], &[]),
    ("FOLLOWING", &["UNBOUNDED"], &[]),
    ("NEXT", &["FETCH"], &[]),
    ("NOCOUNT", &["SET"], &["ON", "OFF"]),
    ("PARTITION", &[], &["BY"]),
    ("PRECEDING", &["UNBOUNDED"], &[]),
    ("RANGE", &[], &["UNBOUNDED"]),
    ("ROW", &["CURRENT"], &[]),
    ("ROWS", &[], &["UNBOUNDED"]),
    ("UNBOUNDED", &[], &["PRECEDING", "FOLLOWING"]),
    ("XACT_ABORT", &["SET"], &["ON", "OFF"]),
];

/// The ones only the layout can tell, at their place in a statement.
#[rustfmt::skip]
pub(super) const IN_PLACE: &[&str] = &[
    "AUTO", "CATCH", "JSON", "MATCHED", "OFFSET", "ONLY", "OUTPUT", "PATH", "RETURNS", "ROW",
    "ROWS", "SOURCE", "TARGET", "THROW", "TIES", "TRY", "USING", "XML",
];

/// Whether formatting may put `word` in capitals.
pub(super) fn known(word: &str) -> bool {
    let context = IN_CONTEXT.iter().map(|(word, ..)| word);
    let mut others = context.chain(IN_PLACE);
    reserved(word) || others.any(|known| known.eq_ignore_ascii_case(word))
}

/// [`pieces`] with the ones white space would break put together: `1.5e-3`,
/// `<>`, `N'…'`.
pub(super) fn atoms(sql: &str) -> Vec<Token<'_>> {
    #[rustfmt::skip]
    const PAIRS: &[&str] = &[
        "<>", "<=", ">=", "!=", "!<", "!>", "+=", "-=", "*=", "/=", "%=", "&=", "^=", "|=", "||",
        "::",
    ];
    let pieces = pieces(sql);
    let mut found: Vec<Token> = Vec::new();
    let mut at = 0;
    while let Some(piece) = pieces.get(at) {
        let next = pieces.get(at + 1).filter(|next| next.start == piece.end());
        let after_name = found.last().is_some_and(|last| {
            last.end() == piece.start && (last.kind != Kind::Symbol || last.symbol(")"))
        });
        let mut end = piece.end();
        if let Some(next) = next {
            let text = &sql[piece.start..next.end()];
            if piece.text.eq_ignore_ascii_case("N") && next.text.starts_with('\'')
                || PAIRS.contains(&text)
            {
                end = next.end();
            } else if !after_name || !piece.symbol(".") {
                end = end.max(piece.start + number(&sql[piece.start..]));
            }
        }
        at += 1;
        while pieces.get(at).is_some_and(|piece| piece.start < end) {
            at += 1;
        }
        // A number ends where a piece does; `1.5abc` is left in its pieces.
        let whole = pieces[at - 1].end() == end;
        if !whole {
            at = pieces.partition_point(|other| other.start <= piece.start);
            end = piece.end();
        }
        let text = &sql[piece.start..end];
        let kind = match piece.kind {
            Kind::Word if text.ends_with('\'') => Kind::Text,
            Kind::Symbol if text.ends_with(|c: char| c.is_ascii_digit()) => Kind::Word,
            kind => kind,
        };
        found.push(Token {
            kind,
            text,
            start: piece.start,
        });
    }
    found
}

/// How long the number `text` starts with is; 0 without one.
fn number(text: &str) -> usize {
    let digits = |at: usize| text[at..].bytes().take_while(u8::is_ascii_digit).count();
    let whole = digits(0);
    let mut end = whole;
    if text[end..].starts_with('.') {
        let decimals = digits(end + 1);
        if whole + decimals == 0 {
            return 0;
        }
        end += 1 + decimals;
    }
    if end > 0 && text[end..].starts_with(['e', 'E']) {
        let sign = usize::from(text[end + 1..].starts_with(['+', '-']));
        let exponent = digits(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    end
}

/// What goes between two values, or before one.
pub(super) fn operator(token: &Token) -> bool {
    let first = token.text.starts_with(|c| "=<>+-*/%&|^~!".contains(c));
    token.kind == Kind::Symbol && first && token.text != "!"
}
