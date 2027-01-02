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
    /// `-- …` or `/* … */`; only [`pieces`] gives them.
    Comment,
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

    pub fn end(&self) -> usize {
        self.start + self.text.len()
    }

    /// Whether a quoted text or a comment has its end. A `--` comment has
    /// none: it is always open where its text stops.
    pub fn closed(&self) -> bool {
        match self.kind {
            Kind::Word | Kind::Symbol => true,
            _ => skip_quoted(&format!("{} ", self.text), 0) == Some(self.text.len()),
        }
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
    let mut found = pieces(sql);
    found.retain(|token| token.kind != Kind::Comment);
    found
}

/// [`tokens`] with the comments among them.
pub(super) fn pieces(sql: &str) -> Vec<Token<'_>> {
    pieces_from(sql, 0).collect()
}

/// The [`pieces`] from `start` on, a place where one could start: what comes
/// before it never changes them.
pub(super) fn pieces_from(sql: &str, mut start: usize) -> impl Iterator<Item = Token<'_>> {
    let bytes = sql.as_bytes();
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '@' | '#' | '$');
    std::iter::from_fn(move || {
        while let Some(c) = sql[start..].chars().next() {
            let (kind, end) = if let Some(end) = skip_quoted(sql, start) {
                let kind = match bytes[start] {
                    b'\'' => Kind::Text,
                    b'[' | b'"' => Kind::Quoted,
                    _ => Kind::Comment,
                };
                (kind, end)
            } else if word(c) {
                let len = sql[start..].find(|c| !word(c)).unwrap_or(sql.len() - start);
                (Kind::Word, start + len)
            } else {
                (Kind::Symbol, start + c.len_utf8())
            };
            let token = Token {
                kind,
                text: &sql[start..end],
                start,
            };
            start = end;
            if !c.is_whitespace() {
                return Some(token);
            }
        }
        None
    })
}

/// The words T-SQL keeps for itself: a name spelled like one needs its
/// brackets.
#[rustfmt::skip]
pub(super) const RESERVED: &[&str] = &[
    "ADD", "ALL", "ALTER", "AND", "ANY", "AS", "ASC", "AUTHORIZATION", "BACKUP", "BEGIN",
    "BETWEEN", "BREAK", "BROWSE", "BULK", "BY", "CASCADE", "CASE", "CHECK", "CHECKPOINT",
    "CLOSE", "CLUSTERED", "COALESCE", "COLLATE", "COLUMN", "COMMIT", "COMPUTE", "CONSTRAINT",
    "CONTAINS", "CONTAINSTABLE", "CONTINUE", "CONVERT", "CREATE", "CROSS", "CURRENT",
    "CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP", "CURRENT_USER", "CURSOR", "DATABASE",
    "DBCC", "DEALLOCATE", "DECLARE", "DEFAULT", "DELETE", "DENY", "DESC", "DISK", "DISTINCT",
    "DISTRIBUTED", "DOUBLE", "DROP", "DUMP", "ELSE", "END", "ERRLVL", "ESCAPE", "EXCEPT", "EXEC",
    "EXECUTE", "EXISTS", "EXIT", "EXTERNAL", "FETCH", "FILE", "FILLFACTOR", "FOR", "FOREIGN",
    "FREETEXT", "FREETEXTTABLE", "FROM", "FULL", "FUNCTION", "GOTO", "GRANT", "GROUP", "HAVING",
    "HOLDLOCK", "IDENTITY", "IDENTITYCOL", "IDENTITY_INSERT", "IF", "IN", "INDEX", "INNER",
    "INSERT", "INTERSECT", "INTO", "IS", "JOIN", "KEY", "KILL", "LEFT", "LIKE", "LINENO", "LOAD",
    "MERGE", "NATIONAL", "NOCHECK", "NONCLUSTERED", "NOT", "NULL", "NULLIF", "OF", "OFF",
    "OFFSETS", "ON", "OPEN", "OPENDATASOURCE", "OPENQUERY", "OPENROWSET", "OPENXML", "OPTION",
    "OR", "ORDER", "OUTER", "OVER", "PERCENT", "PIVOT", "PLAN", "PRECISION", "PRIMARY", "PRINT",
    "PROC", "PROCEDURE", "PUBLIC", "RAISERROR", "READ", "READTEXT", "RECONFIGURE", "REFERENCES",
    "REPLICATION", "RESTORE", "RESTRICT", "RETURN", "REVERT", "REVOKE", "RIGHT", "ROLLBACK",
    "ROWCOUNT", "ROWGUIDCOL", "RULE", "SAVE", "SCHEMA", "SECURITYAUDIT", "SELECT",
    "SEMANTICKEYPHRASETABLE", "SEMANTICSIMILARITYDETAILSTABLE", "SEMANTICSIMILARITYTABLE",
    "SESSION_USER", "SET", "SETUSER", "SHUTDOWN", "SOME", "STATISTICS", "SYSTEM_USER", "TABLE",
    "TABLESAMPLE", "TEXTSIZE", "THEN", "TO", "TOP", "TRAN", "TRANSACTION", "TRIGGER", "TRUNCATE",
    "TRY_CONVERT", "TSEQUAL", "UNION", "UNIQUE", "UNPIVOT", "UPDATE", "UPDATETEXT", "USE", "USER",
    "VALUES", "VARYING", "VIEW", "WAITFOR", "WHEN", "WHERE", "WHILE", "WITH", "WITHIN",
    "WRITETEXT",
];

pub(super) fn reserved(word: &str) -> bool {
    RESERVED
        .iter()
        .any(|known| known.eq_ignore_ascii_case(word))
}

/// The index of the token that closes the parenthesis at `open`.
pub(super) fn closing(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        if token.symbol("(") {
            depth += 1;
        } else if token.symbol(")") {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

/// Reserved words that begin a statement wherever they are, but for the cases
/// [`begins`] knows.
#[rustfmt::skip]
const STARTS: &[&str] = &[
    "ALTER", "BACKUP", "BEGIN", "BREAK", "BULK", "CHECKPOINT", "CLOSE", "COMMIT", "CONTINUE",
    "CREATE", "DBCC", "DEALLOCATE", "DECLARE", "DELETE", "DENY", "DROP", "ELSE", "END", "EXEC",
    "EXECUTE", "FETCH", "GOTO", "GRANT", "IF", "INSERT", "KILL", "MERGE", "OPEN", "PRINT",
    "RAISERROR", "RECONFIGURE", "RESTORE", "RETURN", "REVERT", "REVOKE", "ROLLBACK", "SAVE",
    "SELECT", "SET", "SHUTDOWN", "TRUNCATE", "UPDATE", "USE", "WAITFOR", "WHILE", "WITH",
];

/// What the statement being read still expects to find inside itself.
#[derive(Default)]
struct Pending {
    /// The query after `WITH … AS (…)`.
    query: bool,
    /// The `SELECT` or `VALUES` of an `INSERT`.
    rows: bool,
    /// The `SET` of an `UPDATE` or an `ALTER DATABASE`.
    set: bool,
    /// It creates or alters something.
    defines: bool,
    alters: bool,
}

/// The indexes of a batch's `tokens` that start a statement, the first one
/// among them. T-SQL needs no `;`, so it's told by its words; `BEGIN`, `ELSE`,
/// `END` and a `label:` count as statements of their own.
pub(super) fn statement_starts(tokens: &[Token]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut pending = Pending::default();
    let mut cases = 0;
    for (at, token) in tokens.iter().enumerate() {
        let after_label = at >= 2 && tokens[at - 1].symbol(":") && starts.last() == Some(&(at - 2));
        let first = at == 0 || tokens[at - 1].symbol(";") || after_label;
        if first || begins(tokens, at, cases, &mut pending) {
            starts.push(at);
            cases = 0;
            let next = |word: &str| tokens.get(at + 1).is_some_and(|next| next.is(word));
            pending = Pending {
                query: token.is("WITH"),
                rows: token.is("INSERT"),
                set: token.is("UPDATE") && !next("STATISTICS")
                    || token.is("ALTER") && next("DATABASE"),
                defines: token.is_any(&["CREATE", "ALTER"]),
                alters: token.is("ALTER"),
            };
        } else if token.is("CASE") {
            cases += 1;
        } else if token.is("END") && cases > 0 {
            cases -= 1;
        } else if token.is("VALUES") {
            pending.rows = false;
        }
    }
    starts
}

/// Whether the token at `at`, which has another before it in its statement,
/// begins the next one.
fn begins(tokens: &[Token], at: usize, cases: usize, pending: &mut Pending) -> bool {
    let token = &tokens[at];
    let previous = &tokens[at - 1];
    let next = tokens.get(at + 1);
    let next_is = |words: &[&str]| next.is_some_and(|next| next.is_any(words));
    let next_symbol = |symbol| next.is_some_and(|next| next.symbol(symbol));
    if token.kind != Kind::Word
        || previous.symbol(".")
        || previous.symbol("(")
        || previous.symbol(",")
        || next_symbol(".")
    {
        return false;
    }
    if next_symbol(":") && !tokens.get(at + 2).is_some_and(|next| next.symbol(":")) {
        return true;
    }
    if token.is("THROW") {
        // Not reserved: a column can have the name.
        return cases == 0 && previous.is_any(&["BEGIN", "CATCH", "ELSE", "END", "TRY"]);
    }
    let permission = &[
        "GRANT", "DENY", "REVOKE", "WITH", "OF", "AFTER", "THEN", "FOR",
    ];
    if !token.is_any(STARTS) || previous.is_any(permission) {
        return false;
    }
    // The query a `WITH` or an `INSERT` was waiting for.
    if token.is_any(&["SELECT", "INSERT", "UPDATE", "DELETE", "MERGE"])
        && std::mem::take(&mut pending.query)
    {
        pending.rows = token.is("INSERT");
        pending.set = token.is("UPDATE");
        return false;
    }
    if token.is("SELECT") {
        let joined = previous.is_any(&["UNION", "ALL", "EXCEPT", "INTERSECT"]);
        return !std::mem::take(&mut pending.rows) && !joined;
    }
    if token.is_any(&["UPDATE", "DELETE"]) {
        // `IF UPDATE(a)`, `ON DELETE CASCADE`.
        let column = token.is("UPDATE") && next_symbol("(");
        return !column && !(previous.is("ON") && pending.defines);
    }
    if token.is("INSERT") {
        return !previous.is("BULK");
    }
    if token.is("MERGE") {
        return !next_is(&["JOIN", "UNION"]);
    }
    if token.is("SET") {
        // `ON DELETE SET NULL`, `THEN UPDATE SET`.
        return !std::mem::take(&mut pending.set) && !previous.is_any(&["DELETE", "UPDATE"]);
    }
    if token.is("WITH") {
        return names_a_query(tokens, at);
    }
    if token.is("IF") {
        // `DROP TABLE IF EXISTS a`.
        let tested = tokens.get(at + 2).is_some_and(|token| token.symbol("("));
        return !next_is(&["EXISTS"]) || tested;
    }
    if token.is_any(&["ELSE", "END"]) {
        return cases == 0;
    }
    if token.is("FETCH") {
        return !previous.is_any(&["ROW", "ROWS"]);
    }
    if token.is("ALTER") {
        return !previous.is("OR") && !(pending.alters && next_is(&["COLUMN", "INDEX", "ROLE"]));
    }
    if token.is("DROP") {
        // `ALTER TABLE a DROP b`, `ALTER ROLE a DROP MEMBER b`.
        let objects = &[
            "DATABASE",
            "FUNCTION",
            "INDEX",
            "LOGIN",
            "PROC",
            "PROCEDURE",
            "ROLE",
            "SCHEMA",
            "SEQUENCE",
            "SYNONYM",
            "TABLE",
            "TRIGGER",
            "TYPE",
            "USER",
            "VIEW",
        ];
        return !pending.alters || next_is(objects);
    }
    true
}

/// Whether the `WITH` at `at` names queries (`WITH a (x) AS (…`) instead of
/// giving options.
pub(super) fn names_a_query(tokens: &[Token], at: usize) -> bool {
    let named = tokens
        .get(at + 1)
        .is_some_and(|name| matches!(name.kind, Kind::Word | Kind::Quoted));
    let mut after = at + 2;
    if !named {
        return false;
    }
    if tokens.get(after).is_some_and(|token| token.symbol("(")) {
        if tokens[at + 1].is("XMLNAMESPACES") {
            return true;
        }
        let Some(close) = closing(tokens, after) else {
            return false;
        };
        after = close + 1;
    }
    let is_body = |body: &[Token]| body[0].is("AS") && body[1].symbol("(");
    tokens.get(after..after + 2).is_some_and(is_body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_have_the_comments_and_know_the_open_ones() {
        let found = pieces("a /* b */ 'c' -- d\n[e");
        let texts: Vec<_> = found.iter().map(|t| (t.text, t.closed())).collect();
        assert_eq!(
            texts,
            [
                ("a", true),
                ("/* b */", true),
                ("'c'", true),
                ("-- d", false),
                ("[e", false)
            ]
        );
    }

    #[test]
    fn statements_start_without_semicolons() {
        for (script, starts) in [
            ("SELECT 1 SELECT 2; x y", vec!["SELECT", "SELECT", "x"]),
            ("SELECT 1 UNION ALL SELECT 2", vec!["SELECT"]),
            (
                "WITH a AS (SELECT 1) SELECT 1 SELECT 2",
                vec!["WITH", "SELECT"],
            ),
            ("INSERT a SELECT 1 SELECT 2", vec!["INSERT", "SELECT"]),
            ("INSERT a VALUES (1) SELECT 2", vec!["INSERT", "SELECT"]),
            ("UPDATE a SET b = 1 SET @c = 1", vec!["UPDATE", "SET"]),
            ("SET NOCOUNT ON UPDATE a SET b = 1", vec!["SET", "UPDATE"]),
            (
                "IF UPDATE(a) SELECT CASE 1 WHEN 1 THEN 1 ELSE 2 END ELSE PRINT 1",
                vec!["IF", "SELECT", "ELSE", "PRINT"],
            ),
            (
                "CREATE TABLE a (b int REFERENCES c ON DELETE SET NULL ON UPDATE CASCADE) DELETE a",
                vec!["CREATE", "DELETE"],
            ),
            (
                "ALTER TABLE a DROP COLUMN b DROP TABLE IF EXISTS c",
                vec!["ALTER", "DROP"],
            ),
            (
                "CREATE OR ALTER PROC a WITH EXECUTE AS OWNER AS BEGIN SELECT 1 END",
                vec!["CREATE", "BEGIN", "SELECT", "END"],
            ),
            (
                "MERGE a USING b ON 1 = 1 WHEN MATCHED THEN UPDATE SET c = 1",
                vec!["MERGE"],
            ),
            (
                "x: SELECT 1 FROM a WITH (NOLOCK) GOTO x",
                vec!["x", "SELECT", "GOTO"],
            ),
        ] {
            let tokens = tokens(script);
            let found: Vec<_> = statement_starts(&tokens)
                .iter()
                .map(|&at| tokens[at].text)
                .collect();
            assert_eq!(found, starts, "{script}");
        }
    }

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
