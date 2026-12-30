//! A script's words, without its comments and with quoted text set apart, so a
//! `DELETE` in a string or a `[where]` column is never taken for a keyword.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// An unquoted word: a keyword, a name, `@variable`, `#temp`.
    Word,
    /// `[name]` or `"name"`.
    Quoted,
    /// `'text'`.
    Text,
    Symbol,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Token<'a> {
    pub kind: Kind,
    pub text: &'a str,
    pub start: usize,
}

impl Token<'_> {
    pub fn is(&self, keyword: &str) -> bool {
        self.kind == Kind::Word && self.text.eq_ignore_ascii_case(keyword)
    }

    pub fn is_any(&self, keywords: &[&str]) -> bool {
        keywords.iter().any(|keyword| self.is(keyword))
    }

    pub fn symbol(&self, symbol: &str) -> bool {
        self.kind == Kind::Symbol && self.text == symbol
    }
}

/// Where the piece of SQL starting at `start` ends when it is a comment or a
/// quoted text (unclosed ones reach the end), and `None` for anything else.
/// Block comments nest, as in T-SQL.
pub(super) fn skip_quoted(sql: &str, start: usize) -> Option<usize> {
    let bytes = sql.as_bytes();
    let close = match (bytes[start], bytes.get(start + 1)) {
        (b'-', Some(b'-')) => {
            return Some(sql[start..].find('\n').map_or(sql.len(), |at| start + at));
        }
        (b'/', Some(b'*')) => {
            let (mut depth, mut at) = (1, start + 2);
            while at < bytes.len() {
                match (bytes[at], bytes.get(at + 1)) {
                    (b'/', Some(b'*')) => {
                        depth += 1;
                        at += 2;
                    }
                    (b'*', Some(b'/')) => {
                        depth -= 1;
                        at += 2;
                        if depth == 0 {
                            return Some(at);
                        }
                    }
                    _ => at += 1,
                }
            }
            return Some(sql.len());
        }
        (b'\'', _) => b'\'',
        (b'"', _) => b'"',
        (b'[', _) => b']',
        _ => return None,
    };
    let mut at = start + 1;
    while at < bytes.len() {
        if bytes[at] == close {
            if bytes.get(at + 1) != Some(&close) {
                return Some(at + 1);
            }
            at += 1;
        }
        at += 1;
    }
    Some(sql.len())
}

pub(super) fn tokens(sql: &str) -> Vec<Token<'_>> {
    let bytes = sql.as_bytes();
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '@' | '#' | '$');
    let mut found = Vec::new();
    let mut start = 0;
    while let Some(c) = sql[start..].chars().next() {
        let (kind, end) = if let Some(end) = skip_quoted(sql, start) {
            let kind = match bytes[start] {
                b'\'' => Kind::Text,
                b'[' | b'"' => Kind::Quoted,
                _ => {
                    start = end;
                    continue;
                }
            };
            (kind, end)
        } else if word(c) {
            let len = sql[start..].find(|c| !word(c)).unwrap_or(sql.len() - start);
            (Kind::Word, start + len)
        } else {
            (Kind::Symbol, start + c.len_utf8())
        };
        if !c.is_whitespace() {
            found.push(Token {
                kind,
                text: &sql[start..end],
                start,
            });
        }
        start = end;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_vanish_and_quotes_stay_whole() {
        let sql = "SELECT [a]]b], 'it''s' /* x /* y */ DROP */ -- z\nFROM #t";
        let texts: Vec<_> = tokens(sql).iter().map(|t| t.text).collect();
        assert_eq!(texts, ["SELECT", "[a]]b]", ",", "'it''s'", "FROM", "#t"]);
    }

    #[test]
    fn unclosed_quotes_and_accents_do_not_panic() {
        for sql in ["'ñandú", "[ñ", "/* ñ", "-- ñ", "SELECT ñ€", "\"", "'", "/*"] {
            tokens(sql);
        }
    }
}
