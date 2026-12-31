//! What the Database screen keeps of the scripts a person runs: the history
//! and the favorites, on this computer. A password in a script is masked here
//! before it is kept: they only go to the system's credential store.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::tokens::{Kind, Token, closing, pieces, reserved, skip_quoted};

/// A run, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub sql: String,
    pub server: String,
    pub database: String,
    /// Unix milliseconds.
    pub started: i64,
    pub elapsed_ms: u64,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Outcome {
    Done {
        rows: Option<u64>,
    },
    /// Only the first error's number: its text can quote values.
    Failed {
        number: u32,
    },
    Cancelled,
    /// The connection died.
    Lost,
}

impl Outcome {
    /// Whether two runs ended the same way, whatever their rows.
    fn is_like(self, other: Self) -> bool {
        match (self, other) {
            (Self::Done { .. }, Self::Done { .. }) => true,
            _ => self == other,
        }
    }
}

pub const MAX_ENTRIES: usize = 1_000;
/// All of the history's text.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// A longer script, a data dump more than a query, isn't kept: it would push
/// out the rest.
pub const MAX_SCRIPT: usize = 1024 * 1024;

/// Newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct History {
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorite {
    pub id: String,
    pub name: String,
    pub sql: String,
    /// The one it is for; `None` for any.
    #[serde(default)]
    pub database: Option<String>,
}

/// In the person's order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Favorites {
    favorites: Vec<Favorite>,
}

/// A favorite needs a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlankName;

/// What stands for a password, as in the scripts the forms show.
const MASK: &str = "N'********'";

/// In a name, or in a text, they announce a secret.
const SECRETS: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "passphrase",
    "secret",
    "key_source",
];

/// Procedures that take a password, most without naming it: every one whose page
/// in Microsoft's reference of system stored procedures has it as a parameter.
/// The rest say it in the property they are given.
#[rustfmt::skip]
const PROCEDURES: &[&str] = &[
    // Logins, application roles and linked servers.
    "sp_addapprole", "sp_addlinkedsrvlogin", "sp_addlogin", "sp_approlepassword",
    "sp_change_users_login", "sp_control_dbmasterkey_password", "sp_password", "sp_setapprole",
    "sp_xp_cmdshell_proxy_account",
    // Database Mail.
    "sysmail_add_account_sp", "sysmail_update_account_sp",
    // Log shipping.
    "sp_add_log_shipping_primary_database", "sp_add_log_shipping_secondary_primary",
    "sp_change_log_shipping_primary_database", "sp_change_log_shipping_secondary_primary",
    // Replication.
    "sp_adddistpublisher", "sp_adddistributiondb", "sp_adddistributor",
    "sp_adddynamicsnapshot_job", "sp_addlogreader_agent", "sp_addmergepublication",
    "sp_addmergepullsubscription_agent", "sp_addmergepushsubscription_agent",
    "sp_addmergesubscription", "sp_addpublication", "sp_addpublication_snapshot",
    "sp_addpullsubscription_agent", "sp_addpushsubscription_agent", "sp_addqreader_agent",
    "sp_addsubscriber", "sp_addsubscription", "sp_attachsubscription",
    "sp_changedistributor_password", "sp_changedynamicsnapshot_job", "sp_changelogreader_agent",
    "sp_changepublication_snapshot", "sp_changeqreader_agent",
    "sp_changereplicationserverpasswords", "sp_changesubscriber", "sp_changesubscriptiondtsinfo",
    "sp_changesubstatus", "sp_dsninfo", "sp_link_publication",
    "sp_mschange_logreader_agent_properties", "sp_mschange_snapshot_agent_properties",
    "sp_vupgrade_mergeobjects", "sp_vupgrade_replication",
];

/// Functions that take one.
const FUNCTIONS: &[&str] = &[
    "decryptbyasymkey",
    "decryptbycert",
    "decryptbykeyautoasymkey",
    "decryptbykeyautocert",
    "decryptbypassphrase",
    "encryptbypassphrase",
    "pwdcompare",
    "pwdencrypt",
    "signbyasymkey",
    "signbycert",
];

/// Words that start another statement.
const STARTS: &[&str] = &[
    "ALTER",
    "BACKUP",
    "BEGIN",
    "CLOSE",
    "COMMIT",
    "CREATE",
    "DECLARE",
    "DELETE",
    "DENY",
    "DROP",
    "ELSE",
    "END",
    "EXEC",
    "EXECUTE",
    "GO",
    "GRANT",
    "IF",
    "INSERT",
    "MERGE",
    "OPEN",
    "PRINT",
    "RAISERROR",
    "RESTORE",
    "RETURN",
    "REVOKE",
    "ROLLBACK",
    "SELECT",
    "SET",
    "TRUNCATE",
    "UPDATE",
    "USE",
    "WHILE",
];

/// The script with its passwords and secrets replaced by asterisks, and
/// whether it had any. In doubt it masks more, never less: a text or a comment
/// with a password inside goes whole, one that runs with everything it is
/// given, and a variable that takes part in one loses its value too. A password
/// that nothing announces (a procedure of one's own, an unnamed column) can't be
/// told from any text.
pub fn masked(script: &str) -> (String, bool) {
    let text = mask(script);
    let changed = text != script;
    (text, changed)
}

/// Whether a script had a password that wasn't kept: run as it is, it would use
/// the asterisks.
pub fn is_masked(script: &str) -> bool {
    script.contains(MASK)
}

fn mask(script: &str) -> String {
    let pieces = pieces(script);
    // A missing quote turns what is text and what isn't inside out: the script
    // ends inside one, a text's end touches what was in the next, or a name has
    // a whole statement in it.
    let open = |piece: &Token| !piece.text.starts_with("--") && !piece.closed();
    let glued = |piece: &Token| {
        let next = script[piece.end()..].chars().next();
        piece.kind == Kind::Text
            && next.is_some_and(|c| !c.is_whitespace() && !matches!(c, ',' | ';' | ')' | '+'))
            && carries(piece.text)
    };
    let swallowed = |piece: &Token| {
        piece.kind == Kind::Quoted && piece.text.contains('\'') && carries(piece.text)
    };
    let broken = |piece: &Token| glued(piece) || swallowed(piece);
    if pieces.last().is_some_and(open) || pieces.iter().any(broken) {
        let cut = announced(script).map(|(_, end)| format!("{} {MASK}", &script[..end]));
        return match cut {
            // What is before it may read well now.
            Some(cut) if cut != script => mask(&cut),
            _ => script.to_owned(),
        };
    }

    let mut masks: Vec<(Range<usize>, String)> = pieces
        .iter()
        .filter(|piece| piece.kind == Kind::Comment)
        .filter_map(|comment| in_comment(*comment))
        .collect();
    let mut tokens = pieces;
    tokens.retain(|piece| piece.kind != Kind::Comment);
    let secrets = Secrets {
        tokens: &tokens,
        found: Vec::new(),
        masked: HashSet::new(),
        asked: HashSet::new(),
        variables: Vec::new(),
        known: HashSet::new(),
        expressed: 0..0,
        given_to: 0..0,
        listed: 0..0,
        merged: 0,
        assignment: None,
        calls: Vec::new(),
    };
    masks.extend(secrets.find().into_iter().map(|range| (range, MASK.into())));
    masks.sort_by_key(|(range, _)| range.start);
    masks.dedup_by_key(|(range, _)| range.start);

    let mut text = String::new();
    let mut from = 0;
    for (range, mask) in masks {
        text.push_str(&script[from..range.start]);
        // `LIKE'x'` has no space to spare: `LIKEN'…'` would be another word.
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '@' | '#' | '$');
        if mask.starts_with('N') && text.ends_with(word) {
            text.push(' ');
        }
        text.push_str(&mask);
        if script[range.end..].starts_with('\'') {
            text.push(' ');
        }
        from = range.end;
    }
    text.push_str(&script[from..]);
    text
}

/// Where the first word that announces a secret starts and ends.
fn announced(text: &str) -> Option<(usize, usize)> {
    let text = text.to_ascii_lowercase();
    let words = [SECRETS, PROCEDURES, FUNCTIONS].into_iter().flatten();
    let places = words.filter_map(|word| {
        // A `Secretaria` is no secret.
        let mut places = text.match_indices(*word);
        let at =
            places.find(|(at, _)| *word != "secret" || !text[at + word.len()..].starts_with("ar"));
        at.map(|(at, _)| (at, at + word.len()))
    });
    // The longest of the ones that start there.
    places.min_by_key(|(start, end)| (*start, usize::MAX - end))
}

/// Whether a text or a comment looks like it has a password, and not only the
/// word: something is given to it.
fn carries(text: &str) -> bool {
    let Some((start, end)) = announced(text) else {
        return false;
    };
    let lower = text.to_ascii_lowercase();
    PROCEDURES.iter().any(|name| lower[start..].contains(name))
        || text[end..].contains(['=', ':', '('])
        || text[end..].matches('\'').count() > 1
}

/// What to put over a comment's rest, from the word that announces a secret.
fn in_comment(comment: Token) -> Option<(Range<usize>, String)> {
    let text = comment.text;
    let block = text.starts_with("/*");
    let end = if block {
        text.len() - 2
    } else {
        text.trim_end_matches('\r').len()
    };
    let inside = &text[2..end];
    let (_, word) = announced(inside).filter(|_| carries(inside))?;
    // Cut short, one with others inside would never close.
    let start = if block && inside.contains("/*") {
        2
    } else {
        2 + word
    };
    let space = if block { " " } else { "" };
    Some((
        comment.start + start..comment.start + end,
        format!(" {MASK}{space}"),
    ))
}

struct Secrets<'a> {
    tokens: &'a [Token<'a>],
    found: Vec<Range<usize>>,
    /// The tokens that are in `found`.
    masked: HashSet<usize>,
    /// Where the arguments that are masked whole start.
    asked: HashSet<usize>,
    /// The ones that are, or are in, a password: their values go too. In lower
    /// case, each once.
    variables: Vec<String>,
    known: HashSet<String>,
    /// What the last ones went over: what is inside was already masked, and a
    /// long script would be read again and again.
    expressed: Range<usize>,
    given_to: Range<usize>,
    listed: Range<usize>,
    /// Where the last `MERGE` ends.
    merged: usize,
    /// The last `variable =` of the statement being read, where its value
    /// starts and, once known, ends.
    assignment: Option<(usize, usize, Option<usize>)>,
    /// For each parenthesis open in it, the innermost call's.
    calls: Vec<Option<usize>>,
}

/// An `EXEC`, from its word or its procedure's name.
#[derive(Clone, Copy)]
struct Call {
    at: usize,
    /// It starts a batch, without the word.
    bare: bool,
}

impl Secrets<'_> {
    fn find(mut self) -> Vec<Range<usize>> {
        // A batch can start with a procedure's name, without `EXEC`.
        let mut call = Some(Call { at: 0, bare: true });
        let mut dynamic = Vec::new();
        for (at, token) in self.tokens.iter().enumerate() {
            self.read_on(at);
            if token.is("MERGE") {
                self.merge(at);
            }
            if token.is_any(STARTS) {
                call = if token.is("GO") {
                    Some(Call {
                        at: at + 1,
                        bare: true,
                    })
                } else {
                    let runs = token.is_any(&["EXEC", "EXECUTE"]);
                    runs.then_some(Call { at, bare: false })
                };
                if call.is_some() && self.symbol(at + 1, "(") {
                    dynamic.push(at);
                }
                continue;
            }
            let runs = call.is_some();
            if self.is_text(at) {
                let inside = &token.text[1..token.text.len() - 1];
                if let Some(call) = call.filter(|_| announced(inside).is_some()) {
                    // The text runs, or names what another argument is.
                    self.arguments(call.at, !call.bare, false);
                } else if carries(inside) || (announced(inside).is_some() && self.is_joined(at)) {
                    self.around(at);
                }
                continue;
            }
            let Some(name) = self.name(at) else {
                continue;
            };
            let called = self.symbol(at + 1, "(");
            if let Some(call) = call.filter(|_| name == "sp_executesql") {
                dynamic.push(call.at);
            }
            if PROCEDURES.contains(&&*name) {
                self.call(at + 1, runs);
            } else if FUNCTIONS.contains(&&*name) && called {
                self.value(at + 1);
            } else if called && matches!(&*name, "openrowset" | "opendatasource") {
                self.sign_in(at + 1);
            } else if name.starts_with("0x") && self.word(at + 1, &["HASHED"]) {
                self.add(at);
            } else if announced(&name).is_some() {
                if let Some(value) = self.given(at) {
                    let named = runs && name.starts_with('@');
                    if named && self.is_bare(value) {
                        self.add(value);
                    }
                    self.value(value);
                } else if let Some(values) = self.inserted(at + 1) {
                    self.list(values);
                } else if runs && !name.starts_with('@') && !self.symbol(at + 1, ".") {
                    // `EXEC SetPassword 'a', 'b'`.
                    self.call(at + 1, runs);
                }
            }
        }
        self.follow(dynamic);
        self.found
    }

    /// Mask what the source of the `MERGE` at `at` gives to a password: the
    /// columns of its `VALUES` or `SELECT` that are named as one, or that one is
    /// given; all of its literals when the script doesn't tell which they are.
    fn merge(&mut self, at: usize) {
        if at < self.merged {
            return;
        }
        let tokens = self.tokens;
        let mut using = at + 1;
        while !self.word(using, &["USING"]) {
            let ends = |token: &Token| token.symbol(";") || token.is_any(STARTS);
            if tokens.get(using).is_none_or(ends) {
                return;
            }
            using += 1;
        }
        let open = using + 1;
        if !self.symbol(open, "(") {
            return;
        }
        let close = closing(tokens, open).unwrap_or(tokens.len());
        let rest = tokens.get(close..).unwrap_or_default().iter();
        let own = rest.take_while(|token| !token.symbol(";") && !token.is_any(&["GO", "MERGE"]));
        self.merged = close + own.count();

        let passwords = self.given_passwords(open, close);
        if passwords.is_empty() {
            return;
        }
        let rows = self.source_rows(open + 1, close);
        // `AS s (Id, Password)`.
        let list = close + 2 + usize::from(self.word(close + 1, &["AS"]));
        let columns = match self.listed_at(list) {
            Some((columns, _)) => Some(columns),
            None if self.word(open + 1, &["SELECT"]) => {
                rows.as_ref().and_then(|rows| rows.first()).cloned()
            }
            None => None,
        };
        let told = rows.zip(columns).filter(|(rows, columns)| {
            let all = |item: &Range<usize>| !item.is_empty() && self.symbol(item.end - 1, "*");
            rows.iter()
                .all(|row| row.len() == columns.len() && !row.iter().any(all))
        });
        let Some((rows, columns)) = told else {
            for at in open..close {
                if self.is_text(at) || self.is_number(at) && !self.is_length(at) {
                    self.add(at);
                } else if self.is_variable(at) {
                    self.remember(at);
                }
            }
            return;
        };
        let named = |item: &Range<usize>| self.label(item).is_some_and(|l| passwords.contains(&l));
        let places: Vec<_> = (0..columns.len())
            .filter(|at| named(&columns[*at]))
            .collect();
        for row in &rows {
            for place in &places {
                self.value(row[*place].start);
            }
        }
    }

    /// The names, in lower case, that announce a password in the `MERGE` whose
    /// source is between `open` and `close`, and the ones in what it is given.
    fn given_passwords(&self, open: usize, close: usize) -> HashSet<String> {
        let mut found = HashSet::new();
        // Where the last value and the last `INSERT` that were read end.
        let (mut read, mut inserted) = (open, close);
        for at in open..self.merged {
            if let Some(name) = self.name(at).filter(|name| announced(name).is_some()) {
                found.insert(name);
                if let Some(from) = self.given(at).filter(|from| *from >= read) {
                    read = self.value_end(from);
                    found.extend((from..read).filter_map(|at| self.name(at)));
                }
            } else if at >= inserted && self.word(at, &["INSERT"]) && self.symbol(at + 1, "(") {
                // `INSERT (Id, Password) VALUES (s.Id, s.P)`.
                let Some((columns, end)) = self.listed_at(at + 1) else {
                    break;
                };
                inserted = end;
                if !self.word(end + 1, &["VALUES"]) {
                    continue;
                }
                let (values, _) = self.listed_at(end + 2).unwrap_or_default();
                for (column, value) in columns.iter().zip(values) {
                    let label = self.label(column);
                    if label.is_some_and(|label| announced(&label).is_some()) {
                        found.extend(value.filter_map(|at| self.name(at)));
                    }
                }
            }
        }
        found
    }

    /// Where the value that starts at `from`, in a `MERGE`, ends.
    fn value_end(&self, from: usize) -> usize {
        const AFTER: &[&str] = &["AND", "OR", "OUTPUT", "THEN", "WHEN"];
        let mut depth = 0;
        let tokens = self.tokens.iter().enumerate();
        for (at, token) in tokens.take(self.merged).skip(from) {
            if token.symbol("(") || token.is("CASE") {
                depth += 1;
            } else if depth == 0 && (token.symbol(",") || token.symbol(")") || token.is_any(AFTER))
            {
                return at;
            } else if token.symbol(")") || token.is("END") {
                depth -= 1;
            }
        }
        self.merged.max(from)
    }

    /// The columns of each row that a `VALUES`, or each `SELECT` of a union,
    /// gives; `None` when they come from another one inside.
    fn source_rows(&self, from: usize, to: usize) -> Option<Vec<Vec<Range<usize>>>> {
        if self.word(from, &["VALUES"]) {
            let rows = self.items(from + 1, to).into_iter();
            return rows.map(|row| Some(self.listed_at(row.start)?.0)).collect();
        }
        const UNIONS: &[&str] = &["UNION", "EXCEPT", "INTERSECT"];
        const AFTER: &[&str] = &["FROM", "WHERE", "GROUP", "HAVING", "ORDER", "OPTION", "FOR"];
        let mut rows = Vec::new();
        let mut at = from;
        loop {
            if !self.word(at, &["SELECT"]) {
                return None;
            }
            at += 1;
            at += usize::from(self.word(at, &["ALL", "DISTINCT"]));
            if self.word(at, &["TOP"]) {
                at = match self.symbol(at + 1, "(") {
                    true => closing(self.tokens, at + 1)? + 1,
                    false => at + 2,
                };
                at += usize::from(self.word(at, &["PERCENT"]));
                at += 2 * usize::from(self.word(at, &["WITH"]));
            }
            let start = at;
            let (mut depth, mut end) = (0, None);
            while at < to && !(depth == 0 && self.word(at, UNIONS)) {
                if self.symbol(at, "(") {
                    depth += 1;
                } else if self.symbol(at, ")") {
                    depth -= 1;
                } else if depth == 0 && self.word(at, AFTER) {
                    end = end.or(Some(at));
                } else if end.is_some() && self.word(at, &["SELECT", "VALUES"]) {
                    return None;
                }
                at += 1;
            }
            rows.push(self.items(start, end.unwrap_or(at)));
            if at >= to {
                return Some(rows);
            }
            at += 1 + usize::from(self.word(at + 1, &["ALL"]));
        }
    }

    /// The items of the list in the parenthesis at `open`, and where it closes.
    fn listed_at(&self, open: usize) -> Option<(Vec<Range<usize>>, usize)> {
        if !self.symbol(open, "(") {
            return None;
        }
        let close = closing(self.tokens, open)?;
        Some((self.items(open + 1, close), close))
    }

    /// What the commas between `from` and `to` separate.
    fn items(&self, from: usize, to: usize) -> Vec<Range<usize>> {
        let mut items = Vec::new();
        let (mut depth, mut start) = (0, from);
        for at in from..to {
            if self.symbol(at, "(") {
                depth += 1;
            } else if self.symbol(at, ")") {
                depth -= 1;
            } else if depth == 0 && self.symbol(at, ",") {
                items.push(start..at);
                start = at + 1;
            }
        }
        items.push(start..to);
        items
    }

    /// The name of a column in a list or a `SELECT`: `Id`, `s.Id`, `1 AS Id`,
    /// `1 Id`, `Id = 1`, `1 AS 'Id'`.
    fn label(&self, item: &Range<usize>) -> Option<String> {
        if item.len() > 2 && self.symbol(item.start + 1, "=") {
            return self.name(item.start);
        }
        let last = item.end.checked_sub(1).filter(|_| !item.is_empty())?;
        if self.tokens[last].kind == Kind::Text && self.word(last - 1, &["AS"]) {
            let text = self.tokens[last].text;
            return Some(text[1..text.len() - 1].to_ascii_lowercase());
        }
        self.name(last)
    }

    /// The name at `at`, without its delimiters and in lower case.
    fn name(&self, at: usize) -> Option<String> {
        let token = self.tokens.get(at)?;
        match token.kind {
            Kind::Word => Some(token.text.to_ascii_lowercase()),
            Kind::Quoted => Some(token.text[1..token.text.len() - 1].to_ascii_lowercase()),
            _ => None,
        }
    }

    /// Keep up with the statement that the token at `at` is in.
    fn read_on(&mut self, at: usize) {
        let token = &self.tokens[at];
        if token.symbol(";") || token.is_any(STARTS) && !token.is("END") {
            self.assignment = None;
            // A query inside a call isn't its text.
            self.calls.iter_mut().for_each(|call| *call = None);
        } else if token.symbol("(") {
            let word = at.checked_sub(1).map(|at| self.tokens[at]);
            let calls = word.is_some_and(|word| {
                let sources = word.is_any(&["OPENROWSET", "OPENDATASOURCE"]);
                word.kind == Kind::Word && !sources && !reserved(word.text)
            });
            let outer = self.calls.last().copied().flatten();
            self.calls.push(if calls { Some(at) } else { outer });
        } else if token.symbol(")") {
            self.calls.pop();
        } else if token.symbol("=")
            && let Some(name) = self.assigned(at)
        {
            self.assignment = Some((name, at + 1, None));
        }
    }

    /// Mask what the variables that carry a password are given, wherever it is,
    /// and what goes with one in a text that runs, at `dynamic`.
    fn follow(&mut self, dynamic: Vec<usize>) {
        let mut places: HashMap<String, Vec<usize>> = HashMap::new();
        let mut runs: HashMap<String, Vec<usize>> = HashMap::new();
        for at in (0..self.tokens.len()).filter(|at| self.is_variable(*at)) {
            let name = self.tokens[at].text.to_ascii_lowercase();
            places.entry(name).or_default().push(at);
        }
        let mut last = None;
        for at in dynamic {
            // Named twice in the same one.
            if last.replace(at) == Some(at) {
                continue;
            }
            let own = self.tokens[at + 1..].iter();
            let own = own.take_while(|token| !token.symbol(";") && !token.is_any(STARTS));
            for token in own.filter(|token| token.text.starts_with('@')) {
                let name = token.text.to_ascii_lowercase();
                runs.entry(name).or_default().push(at);
            }
        }
        let mut done = 0;
        while let Some(name) = self.variables.get(done).cloned() {
            done += 1;
            for at in places.remove(&name).unwrap_or_default() {
                if let Some(value) = self.given(at) {
                    self.value(value);
                }
            }
            for at in runs.remove(&name).unwrap_or_default() {
                self.arguments(at, true, false);
            }
        }
    }

    /// [`expression`](Self::expression), once.
    fn value(&mut self, at: usize) {
        if !self.expressed.contains(&at) {
            self.expression(at);
        }
    }

    /// What the procedure named before `from` is given, once.
    fn call(&mut self, from: usize, runs: bool) {
        if !self.given_to.contains(&from) {
            let end = self.arguments(from, runs, runs);
            self.given_to = from..end;
        }
    }

    /// Mask the text at `at` and what it makes one with: what is joined to it,
    /// all that a variable is given with it, or all of the call it is in.
    fn around(&mut self, at: usize) {
        if self.masked.contains(&at) {
            return;
        }
        if let Some((name, from, end)) = self.assignment {
            let end = end.unwrap_or_else(|| self.expression(from));
            self.assignment = Some((name, from, Some(end)));
            if end > at {
                // By pieces, the rest of the text may come apart.
                self.remember(name);
                return;
            }
        }
        let call = self.calls.last().copied().flatten();
        let first = call.unwrap_or_else(|| {
            let mut joined = at;
            while let Some(plus) = self.plus_before(joined) {
                joined = self.operand(plus);
            }
            joined
        });
        self.expression(first);
    }

    /// The `+` before the operand at `at`.
    fn plus_before(&self, at: usize) -> Option<usize> {
        let before = at.checked_sub(1)?;
        let before = match self.is_prefix(before) {
            true => before.checked_sub(1)?,
            false => before,
        };
        (self.symbol(before, "+") && before > 0).then_some(before)
    }

    /// Where the operand that ends before the `+` at `plus` starts.
    fn operand(&self, plus: usize) -> usize {
        let mut at = plus - 1;
        let mut depth = 0;
        // A call's parentheses, and its name.
        loop {
            if self.symbol(at, ")") {
                depth += 1;
            } else if self.symbol(at, "(") {
                depth -= 1;
            }
            if depth <= 0 || at == 0 {
                break;
            }
            at -= 1;
        }
        let named = self.symbol(at, "(") && at > 0 && self.tokens[at - 1].kind == Kind::Word;
        at -= usize::from(named);
        while at > 1 && self.symbol(at - 1, ".") {
            at -= 2;
        }
        at - usize::from(at > 0 && self.is_prefix(at - 1))
    }

    /// The variable that the `=` at `sign` gives a value to.
    fn assigned(&self, sign: usize) -> Option<usize> {
        // Its type can be between them.
        let mut near = (sign.saturating_sub(12)..sign).rev();
        let name = near.find(|at| self.is_variable(*at))?;
        (self.given(name) == Some(sign + 1)).then_some(name)
    }

    fn is_variable(&self, at: usize) -> bool {
        self.tokens.get(at).is_some_and(|token| {
            let text = token.text;
            token.kind == Kind::Word && text.starts_with('@') && !text.starts_with("@@")
        })
    }

    fn is_joined(&self, at: usize) -> bool {
        self.symbol(at + 1, "+") || self.plus_before(at).is_some()
    }

    /// What the variable at `at` is given goes too.
    fn remember(&mut self, at: usize) {
        let name = self.tokens[at].text.to_ascii_lowercase();
        if self.known.insert(name.clone()) {
            self.variables.push(name);
        }
    }

    fn symbol(&self, at: usize, symbol: &str) -> bool {
        self.tokens
            .get(at)
            .is_some_and(|token| token.symbol(symbol))
    }

    fn word(&self, at: usize, words: &[&str]) -> bool {
        self.tokens.get(at).is_some_and(|token| token.is_any(words))
    }

    /// A `'text'`, or a `"text"` that isn't part of a longer name.
    fn is_text(&self, at: usize) -> bool {
        self.tokens.get(at).is_some_and(|token| match token.kind {
            Kind::Text => true,
            Kind::Quoted if token.text.starts_with('"') => {
                let after_dot = at.checked_sub(1).is_some_and(|at| self.symbol(at, "."));
                !after_dot && !self.symbol(at + 1, ".")
            }
            _ => false,
        })
    }

    /// The `N` of `N'text'`.
    fn is_prefix(&self, at: usize) -> bool {
        let next = self.tokens.get(at + 1);
        self.word(at, &["N"])
            && next
                .is_some_and(|next| next.kind == Kind::Text && next.start == self.tokens[at].end())
    }

    /// `EXEC p x` passes the text `x`: a word that isn't a variable.
    fn is_bare(&self, at: usize) -> bool {
        let kept = ["NULL", "DEFAULT", "OUTPUT", "OUT"];
        self.tokens.get(at).is_some_and(|token| {
            matches!(token.kind, Kind::Word | Kind::Quoted)
                && !token.text.starts_with('@')
                && !token.is_any(&kept)
                && !token.is_any(STARTS)
                && !self.is_prefix(at)
        })
    }

    /// Mask the literal at `at`, with its prefix. An empty one is no secret.
    fn add(&mut self, at: usize) {
        let token = self.tokens[at];
        if token.kind == Kind::Text && token.text.len() == 2 {
            return;
        }
        if !self.masked.insert(at) {
            return;
        }
        let prefix = at.checked_sub(1).filter(|before| self.is_prefix(*before));
        let start = self.tokens[prefix.unwrap_or(at)].start;
        self.found.push(start..token.end());
    }

    /// A literal that isn't a text: `12`, `0xFF`, `$5`.
    fn is_number(&self, at: usize) -> bool {
        self.tokens.get(at).is_some_and(|token| {
            let digits = token.text.strip_prefix('$').unwrap_or(token.text);
            token.kind == Kind::Word && digits.starts_with(|c: char| c.is_ascii_digit())
        })
    }

    /// The `50` of `varchar(50)`, or one of `decimal(9, 2)`.
    fn is_length(&self, at: usize) -> bool {
        const SIZED: &[&str] = &[
            "binary",
            "char",
            "datetime2",
            "datetimeoffset",
            "decimal",
            "float",
            "nchar",
            "numeric",
            "nvarchar",
            "time",
            "varbinary",
            "varchar",
        ];
        let open = match at {
            3.. if self.symbol(at - 1, ",") => at - 3,
            1.. => at - 1,
            _ => return false,
        };
        open > 0 && self.symbol(open, "(") && self.word(open - 1, SIZED)
    }

    /// Mask the literals of the expression at `start`; returns where it ends.
    fn expression(&mut self, start: usize) -> usize {
        let mut depth = 0;
        let mut at = start;
        while let Some(token) = self.tokens.get(at) {
            let word = token.kind == Kind::Word;
            if token.symbol("(") || token.is("CASE") {
                depth += 1;
            } else if token.symbol(")") || token.is("END") {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            } else if depth == 0 && (token.symbol(",") || token.symbol(";")) {
                break;
            } else if self.is_text(at) || self.is_number(at) {
                if !self.is_length(at) {
                    self.add(at);
                }
            } else if self.is_variable(at) {
                self.remember(at);
            } else if depth == 0 && token.is("COLLATE") {
                // With its name.
                at += 1;
            } else if depth == 0 && word {
                // `@@SERVERNAME`, or the column of `@a = b = 'c'`.
                let goes_on = token.text.starts_with('@')
                    || self.is_prefix(at)
                    || ["(", ".", "="].iter().any(|next| self.symbol(at + 1, next))
                    || self.symbol(at.saturating_sub(1), ".");
                if !goes_on {
                    break;
                }
            }
            at += 1;
        }
        let end = at.min(self.tokens.len());
        if !(self.expressed.contains(&start) && end <= self.expressed.end) {
            self.expressed = start..end;
        }
        end
    }

    /// Mask the literals of expressions with commas between them.
    fn list(&mut self, mut at: usize) {
        loop {
            at = self.expression(at);
            if !self.symbol(at, ",") {
                return;
            }
            at += 1;
        }
    }

    /// Mask everything a procedure is given, up to the next statement. `first`:
    /// what is at `from` is its first argument.
    fn arguments(&mut self, from: usize, runs: bool, first: bool) -> usize {
        if !self.asked.insert(from) {
            return from;
        }
        for at in from..self.tokens.len() {
            let token = &self.tokens[at];
            if token.symbol(";") || (token.is_any(STARTS) && at > from) {
                return at;
            }
            let given = (first && at == from)
                || at > from && (self.symbol(at - 1, ",") || self.symbol(at - 1, "="));
            // The name of an argument isn't its value.
            if self.is_text(at) || runs && (self.is_number(at) || given && self.is_bare(at)) {
                self.add(at);
            } else if self.is_variable(at) && !self.symbol(at + 1, "=") {
                self.remember(at);
            }
        }
        self.tokens.len()
    }

    /// Mask the user and password of `'server';'user';'password'`.
    fn sign_in(&mut self, open: usize) {
        let mut depth = 0;
        for at in open..self.tokens.len() {
            if self.symbol(at, "(") {
                depth += 1;
            } else if self.symbol(at, ")") {
                depth -= 1;
                if depth == 0 {
                    return;
                }
            } else if self.is_text(at) && self.symbol(at - 1, ";") {
                self.add(at);
            }
        }
    }

    /// Where the value given to, or compared with, the name at `at` starts.
    fn given(&self, name: usize) -> Option<usize> {
        // `[Password].WRITE(N'…', 0, 5)`.
        let written = self.symbol(name + 1, ".") && self.word(name + 2, &["WRITE"]);
        if written && self.symbol(name + 3, "(") {
            return Some(name + 4).filter(|at| *at < self.tokens.len());
        }
        const COMPARES: &[&str] = &["LIKE", "IN", "NOT"];
        let mut at = name + 1;
        if self.tokens[name].text.starts_with('@') && !self.word(at, COMPARES) {
            // `@password AS nvarchar(50) = `.
            let mut end = at + usize::from(self.word(at, &["AS"]));
            const OF_A_TYPE: &[&str] =
                &["DOUBLE", "NATIONAL", "PRECISION", "VARYING", "NOT", "NULL"];
            let part = |at: usize| {
                let token = self.tokens.get(at).filter(|_| !self.is_variable(at));
                token.is_some_and(|token| match token.kind {
                    Kind::Word => !reserved(token.text) || token.is_any(OF_A_TYPE),
                    kind => kind == Kind::Quoted,
                })
            };
            while part(end) || self.symbol(end, ".") {
                end += 1;
            }
            if end > at && self.symbol(end, "(") {
                // `(max)`, `(9, 2)`.
                let most = (end + 5).min(self.tokens.len());
                while end < most && !self.symbol(end, ")") {
                    end += 1;
                }
                end += 1;
            }
            if self.symbol(end, "=") {
                at = end;
            }
        }
        let start = at;
        while ["=", "<", ">", "!"]
            .iter()
            .any(|sign| self.symbol(at, sign))
            || (self.symbol(at, "+") && self.symbol(at + 1, "="))
            || self.word(at, COMPARES)
        {
            at += 1;
        }
        (at > start && at < self.tokens.len()).then_some(at)
    }

    /// Where the values start when what is at `at` ends, or goes on with, the
    /// columns of an `INSERT`. All are masked, not only the password's.
    fn inserted(&mut self, at: usize) -> Option<usize> {
        if self.listed.contains(&at) {
            return None;
        }
        let rest = self.tokens.get(at..)?;
        let name =
            |token: &Token| matches!(token.kind, Kind::Word | Kind::Quoted) || token.symbol(",");
        if !(self.symbol(at, ",") || self.symbol(at, ")")) {
            return None;
        }
        let close = rest.iter().position(|token| !name(token));
        self.listed = at..at + close.map_or(rest.len(), |close| close + 1);
        let close = at + close?;
        let values = self.symbol(close, ")") && self.word(close + 1, &["VALUES", "SELECT"]);
        values.then_some(close + 2)
    }
}

/// The items of a saved list that this version can read. A damaged file is an
/// error, so that nobody writes over it.
fn readable<T: for<'a> Deserialize<'a>>(json: &str) -> Result<Vec<T>, serde_json::Error> {
    let items: Vec<serde_json::Value> = serde_json::from_str(json)?;
    Ok(items
        .into_iter()
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect())
}

/// Whether some of `fields` has `text`, whatever its case; a blank one is in
/// all.
fn has<'a>(text: &str, fields: impl IntoIterator<Item = &'a str>) -> bool {
    let text = text.trim().to_lowercase();
    let mut fields = fields.into_iter();
    text.is_empty() || fields.any(|field| field.to_lowercase().contains(&text))
}

impl Entry {
    fn size(&self) -> usize {
        self.sql.len() + self.server.len() + self.database.len()
    }
}

impl History {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        let mut history = Self {
            entries: readable(json)?,
        };
        history.trim();
        Ok(history)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Keep a run, with its passwords masked. The same script again on the
    /// same database, with the same end, updates the run before it, which keeps
    /// its id. `false`
    /// for one over [`MAX_SCRIPT`], which isn't kept.
    pub fn add(&mut self, mut entry: Entry) -> bool {
        if entry.sql.len() > MAX_SCRIPT {
            return false;
        }
        entry.sql = masked(&entry.sql).0;
        // By when they started: a long one can end after the next.
        let place = (self.entries).partition_point(|other| other.started > entry.started);
        let same = |other: &&mut Entry| {
            (&other.sql, &other.server, &other.database)
                == (&entry.sql, &entry.server, &entry.database)
                && other.outcome.is_like(entry.outcome)
        };
        if let Some(before) = self.entries.get_mut(place).filter(same) {
            before.started = entry.started;
            before.elapsed_ms = entry.elapsed_ms;
            before.outcome = entry.outcome;
            return true;
        }
        self.entries.insert(place, entry);
        self.trim();
        true
    }

    /// Drop the oldest ones past the limits.
    fn trim(&mut self) {
        self.entries.truncate(MAX_ENTRIES);
        let mut size = 0;
        let fits = self.entries.iter().take_while(|entry| {
            size += entry.size();
            size <= MAX_BYTES
        });
        let fits = fits.count();
        self.entries.truncate(fits);
    }

    /// The runs with `text` in their script, server or database.
    pub fn search(&self, text: &str) -> Vec<&Entry> {
        let entries = self.entries.iter();
        entries
            .filter(|entry| has(text, [&*entry.sql, &*entry.server, &*entry.database]))
            .collect()
    }

    pub fn remove(&mut self, id: &str) {
        self.entries.retain(|entry| entry.id != id);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

impl Favorites {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        Ok(Self {
            favorites: readable(json)?,
        })
    }

    pub fn all(&self) -> &[Favorite] {
        &self.favorites
    }

    /// Keep a script, last. Whether a password in it was masked, to say so.
    pub fn add(&mut self, mut favorite: Favorite) -> Result<bool, BlankName> {
        favorite.name = checked(&favorite.name)?;
        let (sql, changed) = masked(&favorite.sql);
        favorite.sql = sql;
        self.favorites.push(favorite);
        Ok(changed)
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), BlankName> {
        let name = checked(name)?;
        if let Some(favorite) = self.find(id) {
            favorite.name = name;
        }
        Ok(())
    }

    /// Another script under the same name. Whether a password was masked.
    pub fn replace(&mut self, id: &str, sql: &str, database: Option<String>) -> bool {
        let (sql, changed) = masked(sql);
        let Some(favorite) = self.find(id) else {
            return false;
        };
        favorite.sql = sql;
        favorite.database = database;
        changed
    }

    fn find(&mut self, id: &str) -> Option<&mut Favorite> {
        self.favorites.iter_mut().find(|favorite| favorite.id == id)
    }

    pub fn remove(&mut self, id: &str) {
        self.favorites.retain(|favorite| favorite.id != id);
    }

    /// Put it at `place`, counted without it; past the end, last.
    pub fn move_to(&mut self, id: &str, place: usize) {
        let from = self.favorites.iter().position(|favorite| favorite.id == id);
        if let Some(from) = from {
            let favorite = self.favorites.remove(from);
            let place = place.min(self.favorites.len());
            self.favorites.insert(place, favorite);
        }
    }

    /// The ones with `text` in their name, script or database.
    pub fn search(&self, text: &str) -> Vec<&Favorite> {
        let fields = |favorite: &Favorite| {
            let database = favorite.database.as_deref().unwrap_or_default();
            has(text, [&*favorite.name, &*favorite.sql, database])
        };
        let favorites = self.favorites.iter();
        favorites.filter(|favorite| fields(favorite)).collect()
    }
}

fn checked(name: &str) -> Result<String, BlankName> {
    let name = name.trim();
    if name.is_empty() {
        return Err(BlankName);
    }
    Ok(name.to_owned())
}

/// What names a script in a list: its first line with SQL on it, from there
/// on, or its first words when it is only comments.
pub fn headline(sql: &str) -> &str {
    let mut at = 0;
    let rest = loop {
        let rest = sql[at..].trim_start();
        at = sql.len() - rest.len();
        if !rest.starts_with("--") && !rest.starts_with("/*") {
            break rest;
        }
        at = skip_quoted(sql, at).unwrap_or(sql.len());
    };
    let text = if rest.is_empty() { sql.trim() } else { rest };
    text.lines().next().unwrap_or_default().trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_is_named_by_its_first_line_of_sql() {
        for (script, line) in [
            ("SELECT 1", "SELECT 1"),
            ("\r\n  \n\tSELECT a \r\nFROM t", "SELECT a"),
            ("-- Ventas\n/* a\n b */ SELECT 1 -- x\n", "SELECT 1 -- x"),
            ("\n -- Ventas \n-- b", "-- Ventas"),
            ("ñandú", "ñandú"),
            (" \n", ""),
            ("", ""),
        ] {
            assert_eq!(headline(script), line, "{script:?}");
        }
    }

    /// `•` stands for the mask in what is expected.
    fn check(script: &str, expected: &str) {
        let expected = expected.replace('•', "N'********'");
        let (text, changed) = masked(script);
        assert_eq!(text, expected, "{script}");
        assert_eq!(changed, text != script);
        // What was masked stays as it is, and isn't news again.
        assert_eq!(masked(&text), (text.clone(), false), "again: {script}");
    }

    #[test]
    fn passwords_and_secrets_are_masked_wherever_they_are_given() {
        for (script, expected) in [
            (
                "CREATE LOGIN [a] WITH PASSWORD = N'it''s', CHECK_POLICY = OFF;\nSELECT 'b'",
                "CREATE LOGIN [a] WITH PASSWORD = •, CHECK_POLICY = OFF;\nSELECT 'b'",
            ),
            (
                "alter login a with password='x' old_password = 'y' UNLOCK",
                "alter login a with password=• old_password = • UNLOCK",
            ),
            (
                "ALTER LOGIN a WITH PASSWORD /* = 1 */ = -- new\n  N'x' MUST_CHANGE",
                "ALTER LOGIN a WITH PASSWORD /* = 1 */ = -- new\n  • MUST_CHANGE",
            ),
            (
                "CREATE LOGIN a WITH PASSWORD = 0x0200AB HASHED, SID = 0x01",
                "CREATE LOGIN a WITH PASSWORD = • HASHED, SID = 0x01",
            ),
            (
                "OPEN SYMMETRIC KEY k DECRYPTION BY PASSWORD = 'x'; SELECT 'y'",
                "OPEN SYMMETRIC KEY k DECRYPTION BY PASSWORD = •; SELECT 'y'",
            ),
            (
                "CREATE CERTIFICATE c FROM FILE = 'f' WITH PRIVATE KEY (FILE = 'p', \
                 DECRYPTION BY PASSWORD = 'x', ENCRYPTION BY PASSWORD = 'y')",
                "CREATE CERTIFICATE c FROM FILE = 'f' WITH PRIVATE KEY (FILE = 'p', \
                 DECRYPTION BY PASSWORD = •, ENCRYPTION BY PASSWORD = •)",
            ),
            (
                "CREATE CREDENTIAL c WITH IDENTITY = 'u', SECRET = 'sig=x'",
                "CREATE CREDENTIAL c WITH IDENTITY = 'u', SECRET = •",
            ),
            (
                "CREATE SYMMETRIC KEY k WITH KEY_SOURCE = 'x', ALGORITHM = AES_256",
                "CREATE SYMMETRIC KEY k WITH KEY_SOURCE = •, ALGORITHM = AES_256",
            ),
            // Double quotes are a text too with QUOTED_IDENTIFIER off.
            (
                "ALTER LOGIN a WITH PASSWORD = \"x\"",
                "ALTER LOGIN a WITH PASSWORD = •",
            ),
            (
                "SELECT PWDCOMPARE(N'x', h), 'y'",
                "SELECT PWDCOMPARE(•, h), 'y'",
            ),
            (
                "SELECT DECRYPTBYCERT(CERT_ID('c'), d, N'x')",
                "SELECT DECRYPTBYCERT(CERT_ID(•), d, •)",
            ),
        ] {
            check(script, expected);
        }
    }

    #[test]
    fn a_password_in_a_column_or_a_variable_is_masked_too() {
        for (script, expected) in [
            (
                "DECLARE @UserPwd AS nvarchar(50) = N'x', @n int = 5",
                "DECLARE @UserPwd AS nvarchar(50) = •, @n int = 5",
            ),
            (
                "SET @password += 'a' + LOWER('b') + @c SELECT 'd'",
                "SET @password += • + LOWER(•) + @c SELECT 'd'",
            ),
            (
                "SELECT * FROM u WHERE [Password] <> 'x' AND Name = 'y'",
                "SELECT * FROM u WHERE [Password] <> • AND Name = 'y'",
            ),
            (
                "SELECT * FROM u WHERE pwd NOT IN ('x', 'y') OR pwd LIKE 'z'",
                "SELECT * FROM u WHERE pwd NOT IN (•, •) OR pwd LIKE •",
            ),
            (
                "SELECT * FROM u WHERE pwd LIKE'x'AND a = 1",
                "SELECT * FROM u WHERE pwd LIKE •AND a = 1",
            ),
            (
                "UPDATE u SET Password = CASE WHEN a = 1 THEN 'x' END, Name = 'y'",
                "UPDATE u SET Password = CASE WHEN a = • THEN • END, Name = 'y'",
            ),
            (
                "UPDATE u SET PasswordHash = HASHBYTES('SHA2_256', N'x') WHERE Id = 7",
                "UPDATE u SET PasswordHash = HASHBYTES(•, •) WHERE Id = 7",
            ),
            (
                "INSERT INTO u (Name, [Password]) VALUES ('ana', 'x'), ('eva', 'y'); PRINT 'z'",
                "INSERT INTO u (Name, [Password]) VALUES (•, •), (•, •); PRINT 'z'",
            ),
            (
                "INSERT u (Password, Name) SELECT 'x', 'ana' FROM t WHERE a = 'b'",
                "INSERT u (Password, Name) SELECT •, • FROM t WHERE a = 'b'",
            ),
            (
                "EXEC NewUser 'ana', @password = x1",
                "EXEC NewUser 'ana', @password = •",
            ),
        ] {
            check(script, expected);
        }
    }

    #[test]
    fn a_password_on_its_way_through_variables_is_masked_where_it_is_written() {
        for (script, expected) in [
            (
                "DECLARE @p nvarchar(50) = N'x', @n int = 5; EXEC sp_addlogin 'ana', @p",
                "DECLARE @p nvarchar(50) = •, @n int = 5; EXEC sp_addlogin •, @p",
            ),
            (
                "DECLARE @p sysname\nSET @P = 'x'\nEXEC NewUser @name = 'ana', @password = @p\nPRINT 'y'",
                "DECLARE @p sysname\nSET @P = •\nEXEC NewUser @name = 'ana', @password = @p\nPRINT 'y'",
            ),
            (
                "SELECT @a = 'x', @b = 'y'; SET @c = @a + 'z'; SELECT PWDCOMPARE(@c, h)",
                "SELECT @a = •, @b = 'y'; SET @c = @a + •; SELECT PWDCOMPARE(@c, h)",
            ),
            (
                "DECLARE @p varchar(9) = 'x'; INSERT u (Name, Password) VALUES (@n, @p)",
                "DECLARE @p varchar(9) = •; INSERT u (Name, Password) VALUES (@n, @p)",
            ),
            (
                "SET @p = 'x'; SELECT * FROM u WHERE Pwd = @p AND a = 'b'",
                "SET @p = •; SELECT * FROM u WHERE Pwd = @p AND a = 'b'",
            ),
            // By pieces, in a text that will run.
            (
                "SET @p = 'x'; SET @s = 'ALTER LOGIN a WITH PASSWORD = ''' + @p + ''''; EXEC (@s)",
                "SET @p = •; SET @s = • + @p + •; EXEC (@s)",
            ),
            (
                "DECLARE @s nvarchar(max) = N'ALTER LOGIN a WITH PASSWORD = '; \
                 SET @s += '''x'''; SET @s = @s + @q; SELECT @q = 'y'; PRINT 'z'",
                "DECLARE @s nvarchar(max) = •; \
                 SET @s += •; SET @s = @s + @q; SELECT @q = •; PRINT 'z'",
            ),
            (
                "SET @s = REPLACE('ALTER LOGIN a WITH PASSWORD = ''?''', '?', 'x')",
                "SET @s = REPLACE(•, •, •)",
            ),
            (
                "PRINT REPLACE('PASSWORD = ''?''', '?', 'x')",
                "PRINT REPLACE(•, •, •)",
            ),
            (
                "SET @s = 'x' + ' is the password of ' + @u",
                "SET @s = • + • + @u",
            ),
            (
                "SET @s = N'ALTER LOGIN a WITH PASSWORD = ' + QUOTENAME(@p); \
                 EXEC sp_executesql @s, N'@p sysname', @p = N'x'",
                "SET @s = • + QUOTENAME(@p); \
                 EXEC sp_executesql @s, •, @p = •",
            ),
        ] {
            check(script, expected);
        }
    }

    #[test]
    fn a_password_that_is_no_text_is_masked_however_deep_it_is() {
        for (script, expected) in [
            (
                "DECLARE @p sysname = CONVERT(sysname, 831426); EXEC dbo.SetThing @password=@p;",
                "DECLARE @p sysname = CONVERT(sysname, •); EXEC dbo.SetThing @password=@p;",
            ),
            (
                "SET @password = CONVERT(varchar(20), CAST(0x3132 AS varbinary(8)), 2) + 'a'",
                "SET @password = CONVERT(varchar(20), CAST(• AS varbinary(8)), •) + •",
            ),
            (
                "SET @pwd = LTRIM(STR(CONVERT(decimal(9, 2), 12.5))) + STR(-7) + STR($8)",
                "SET @pwd = LTRIM(STR(CONVERT(decimal(9, 2), •.•))) + STR(-•) + STR(•)",
            ),
            (
                "INSERT INTO u (Id, [Password]) VALUES (1, 831426), (2, (3))",
                "INSERT INTO u (Id, [Password]) VALUES (•, •), (•, (•))",
            ),
            (
                "SELECT * FROM u WHERE pwd IN (1, 2) AND a IN (3) AND PWDCOMPARE(N'x', 0x04) = 1",
                "SELECT * FROM u WHERE pwd IN (•, •) AND a IN (3) AND PWDCOMPARE(•, •) = •",
            ),
            ("EXEC sp_addlogin 'a', -831426", "EXEC sp_addlogin •, -•"),
            (
                "EXEC p @password = -$5, @n = 6",
                "EXEC p @password = -•, @n = 6",
            ),
            (
                "SET @p = 'a' COLLATE Latin1_General_BIN + 'b'; EXEC SetPassword @p",
                "SET @p = • COLLATE Latin1_General_BIN + •; EXEC SetPassword @p",
            ),
            (
                "UPDATE t SET @p = c = 'x', d = 'y' WHERE e = 1; EXEC SetPassword @p",
                "UPDATE t SET @p = c = •, d = 'y' WHERE e = 1; EXEC SetPassword @p",
            ),
            (
                "SET @p = (SELECT CASE WHEN @n = 1 THEN 11 ELSE IIF(1 = 1, 22, 33) END); \
                 EXEC SetPassword @p",
                "SET @p = (SELECT CASE WHEN @n = • THEN • ELSE IIF(• = •, •, •) END); \
                 EXEC SetPassword @p",
            ),
        ] {
            check(script, expected);
        }
    }

    #[test]
    fn a_password_written_in_place_or_by_a_merge_is_masked() {
        for (script, expected) in [
            (
                "UPDATE t SET [Password].WRITE(N'x', 0, 5), a.WRITE(N'y', 0, 5) WHERE id = 7",
                "UPDATE t SET [Password].WRITE(•, 0, 5), a.WRITE(N'y', 0, 5) WHERE id = 7",
            ),
            (
                "DECLARE @a varchar(9) = 'x'; UPDATE t SET pwd . write (@a + 'y', NULL, 0)",
                "DECLARE @a varchar(9) = •; UPDATE t SET pwd . write (@a + •, NULL, 0)",
            ),
            // By its place among the source's columns.
            (
                "MERGE t USING (VALUES (1, N'x', 'ana'), (2, 'y' + 'z', 'eva')) AS s (Id, [Password], Name) \
                 ON t.Id = s.Id WHEN MATCHED THEN UPDATE SET Password = s.Password, Name = 'n';",
                "MERGE t USING (VALUES (1, •, 'ana'), (2, • + •, 'eva')) AS s (Id, [Password], Name) \
                 ON t.Id = s.Id WHEN MATCHED THEN UPDATE SET Password = s.Password, Name = 'n';",
            ),
            (
                "MERGE INTO t WITH (HOLDLOCK) AS d USING (SELECT TOP (1) 1, CONCAT('x', 5), 'ana') s (Id, pwd, Name) \
                 ON 1 = 0 WHEN NOT MATCHED THEN INSERT (Id, pwd) VALUES (s.Id, s.pwd);",
                "MERGE INTO t WITH (HOLDLOCK) AS d USING (SELECT TOP (1) 1, CONCAT(•, •), 'ana') s (Id, pwd, Name) \
                 ON 1 = 0 WHEN NOT MATCHED THEN INSERT (Id, pwd) VALUES (s.Id, s.pwd);",
            ),
            // By its alias, in every branch.
            (
                "MERGE t USING (SELECT 1 AS Id, 'x' AS Password, Name = 'ana' UNION ALL SELECT 2, 'y', 'eva') AS s \
                 ON t.Id = s.Id WHEN MATCHED THEN UPDATE SET Password = s.Password;",
                "MERGE t USING (SELECT 1 AS Id, • AS Password, Name = 'ana' UNION ALL SELECT 2, •, 'eva') AS s \
                 ON t.Id = s.Id WHEN MATCHED THEN UPDATE SET Password = s.Password;",
            ),
            // The source's column has another name.
            (
                "MERGE t USING (VALUES (1, 'x', 'ana')) AS s (Id, P, Name) ON t.Id = s.Id \
                 WHEN MATCHED THEN UPDATE SET t.Password = HASHBYTES('SHA2_256', s.P);",
                "MERGE t USING (VALUES (1, •, 'ana')) AS s (Id, P, Name) ON t.Id = s.Id \
                 WHEN MATCHED THEN UPDATE SET t.Password = HASHBYTES(•, s.P);",
            ),
            (
                "MERGE t USING (SELECT 1 Id, 'x' P, 'ana' Name) s ON 1 = 0 \
                 WHEN NOT MATCHED THEN INSERT (Name, Password) VALUES (s.Name, s.P);",
                "MERGE t USING (SELECT 1 Id, • P, 'ana' Name) s ON 1 = 0 \
                 WHEN NOT MATCHED THEN INSERT (Name, Password) VALUES (s.Name, s.P);",
            ),
            (
                "DECLARE @p varchar(9) = 'x' MERGE t USING (SELECT 1 AS Id, @p AS Password) AS s ON 1 = 0 \
                 WHEN MATCHED THEN UPDATE SET Password = s.Password;",
                "DECLARE @p varchar(9) = • MERGE t USING (SELECT 1 AS Id, @p AS Password) AS s ON 1 = 0 \
                 WHEN MATCHED THEN UPDATE SET Password = s.Password;",
            ),
            // Its place can't be told.
            (
                "MERGE t USING (SELECT * FROM (VALUES (1, 'x')) AS v (Id, Password)) AS s ON t.Id = s.Id \
                 WHEN MATCHED THEN UPDATE SET Password = s.Password;",
                "MERGE t USING (SELECT * FROM (VALUES (•, •)) AS v (Id, Password)) AS s ON t.Id = s.Id \
                 WHEN MATCHED THEN UPDATE SET Password = s.Password;",
            ),
            (
                "MERGE t USING (SELECT v.a AS Password FROM (SELECT 'x' AS a) AS v) AS s ON 1 = 0 \
                 WHEN MATCHED THEN UPDATE SET Password = s.Password;",
                "MERGE t USING (SELECT v.a AS Password FROM (SELECT • AS a) AS v) AS s ON 1 = 0 \
                 WHEN MATCHED THEN UPDATE SET Password = s.Password;",
            ),
            (
                "MERGE t USING (VALUES (1, 'x', 'y')) AS s (Id, Password) ON 1 = 0 WHEN MATCHED THEN DELETE;",
                "MERGE t USING (VALUES (•, •, •)) AS s (Id, Password) ON 1 = 0 WHEN MATCHED THEN DELETE;",
            ),
        ] {
            check(script, expected);
        }
        // None goes through its source.
        for script in [
            "MERGE t USING (VALUES (1, 'ana')) AS s (Id, Name) ON t.Id = s.Id \
             WHEN MATCHED THEN UPDATE SET Name = s.Name WHEN NOT MATCHED THEN INSERT (Id, Name) VALUES (s.Id, 'x');",
            "MERGE t USING (VALUES (1, 'ana')) AS s (Id, Name) ON t.Id = s.Id \
             WHEN MATCHED THEN UPDATE SET Name = s.Name, PasswordChanged = GETDATE();",
            "MERGE t USING (SELECT Id, Password FROM web WHERE Kind = 'a' AND n > 3) AS s ON t.Id = s.Id \
             WHEN MATCHED THEN UPDATE SET Password = s.Password;",
            "MERGE t USING dbo.web AS s ON t.Id = s.Id AND s.Kind = 'a' \
             WHEN MATCHED THEN UPDATE SET Password = s.Password;",
            "SELECT 1 AS a, 'x' AS b FROM t INNER MERGE JOIN u ON t.Password = u.Password",
        ] {
            check(script, script);
        }
    }

    #[test]
    fn a_long_script_takes_a_time_like_its_length() {
        let scripts: [fn(usize) -> String; 14] = [
            |n| {
                let chain = (0..n).map(|n| format!("DECLARE @v{n} int = @v{};\n", n + 1));
                chain.collect::<String>() + "EXEC sp_addlogin @v0"
            },
            |n| {
                let chain = (0..n).map(|n| format!("EXEC sp_executesql @v{n}, @v{};", n + 1));
                chain.collect::<String>() + "EXEC sp_addlogin @v0"
            },
            |n| format!("INSERT a VALUES {}", "('password: x', 'b', 3),".repeat(n)),
            |n| format!("SELECT {}", "'password: x', ".repeat(n)),
            |n| {
                let sum = "1 + ".repeat(n);
                format!("SELECT @a = ({sum}1), {}", "'password: x', ".repeat(n))
            },
            |n| format!("SELECT {}", "PWDENCRYPT(".repeat(n)),
            |n| format!("SELECT {}1", "password = ".repeat(n)),
            |n| format!("INSERT a ({}b) VALUES (1)", "password, ".repeat(n)),
            |n| format!("EXEC {}", "sp_password ".repeat(n)),
            |n| {
                let rows = "(1, 'x'), ".repeat(n);
                format!(
                    "MERGE t USING (VALUES {rows}(1, 'x')) AS s (Id, Password) ON 1 = 0 \
                     WHEN MATCHED THEN UPDATE SET Password = s.Password;"
                )
            },
            |n| "MERGE t USING (SELECT Password ".repeat(n),
            |n| "MERGE t USING (VALUES (1, 'x')) AS s (Id, Password) ".repeat(n),
            |n| {
                let set = "Password = s.a, ".repeat(n);
                format!(
                    "MERGE t USING (SELECT 'x' AS a) AS s ON 1 = 0 WHEN MATCHED THEN UPDATE SET {set}b = 1;"
                )
            },
            |n| {
                let names = (0..n).map(|n| format!("Password{n}, ")).collect::<String>();
                let values = (0..n).map(|n| format!("s.c{n}, ")).collect::<String>();
                let given = (0..n).map(|n| format!("'x' AS c{n}, ")).collect::<String>();
                format!(
                    "MERGE t USING (SELECT {given}1 AS d) AS s ON 1 = 0 \
                     WHEN NOT MATCHED THEN INSERT ({names}e) VALUES ({values}1);"
                )
            },
        ];
        for (at, script) in scripts.iter().enumerate() {
            let time = |n| {
                let script = script(n);
                let once = || {
                    let started = std::time::Instant::now();
                    masked(&script);
                    started.elapsed()
                };
                (0..3).map(|_| once()).min().unwrap()
            };
            // Six times the script: 36 times the time if each looked at all.
            let (short, long) = (time(700), time(4_200));
            assert!(long < short * 14, "{at}: {short:?} {long:?}");
        }
    }

    #[test]
    fn what_the_password_procedures_take_is_masked() {
        for (script, expected) in [
            // Microsoft's own, by position.
            (
                "EXEC sp_addlogreader_agent 'corp\\ana', 'x', 1; PRINT 'y'",
                "EXEC sp_addlogreader_agent •, •, •; PRINT 'y'",
            ),
            (
                "EXEC sp_changedistributor_password 'x'",
                "EXEC sp_changedistributor_password •",
            ),
            (
                "EXEC msdb.dbo.sysmail_add_account_sp 'a', 'b', 'c', 'd', 'e', 'f', 'g', 25, 'u', 'x'",
                "EXEC msdb.dbo.sysmail_add_account_sp •, •, •, •, •, •, •, •, •, •",
            ),
            // The password is another argument's.
            (
                "EXEC sp_changepublication @publication = 'p', @property = 'ftp_password', @value = 'x'",
                "EXEC sp_changepublication @publication = •, @property = •, @value = •",
            ),
            // One of the person's that says it in its name.
            (
                "EXEC dbo.SetPassword 'ana', x; EXEC dbo.p 'a'",
                "EXEC dbo.SetPassword •, •; EXEC dbo.p 'a'",
            ),
            (
                "EXEC sp_addlogin 'ana', N'x', 'db' SELECT 'y'",
                "EXEC sp_addlogin •, •, • SELECT 'y'",
            ),
            (
                "sp_password x, 'y', @login\nGO\nPRINT 'z'",
                "sp_password •, •, @login\nGO\nPRINT 'z'",
            ),
            (
                "exec master..[sp_addlinkedsrvlogin] @rmtsrvname = 's', @rmtpassword = x;",
                "exec master..[sp_addlinkedsrvlogin] @rmtsrvname = •, @rmtpassword = •;",
            ),
            (
                "EXEC sp_setapprole 'r', {Encrypt N 'x'}, 'odbc'",
                "EXEC sp_setapprole •, {Encrypt N •}, •",
            ),
        ] {
            check(script, expected);
        }
    }

    #[test]
    fn a_text_with_a_password_inside_is_masked_whole() {
        for (script, expected) in [
            (
                "SELECT * FROM OPENROWSET('MSOLEDBSQL', 'Server=s;UID=u;Pwd = x', 'SELECT 1')",
                "SELECT * FROM OPENROWSET('MSOLEDBSQL', •, 'SELECT 1')",
            ),
            (
                "SELECT * FROM OPENDATASOURCE('SQLNCLI', 'Data Source=s;Password=x').d.dbo.t",
                "SELECT * FROM OPENDATASOURCE('SQLNCLI', •).d.dbo.t",
            ),
            (
                "SELECT * FROM OPENROWSET('SQLNCLI', 's';'u';'x', 'SELECT 1')",
                "SELECT * FROM OPENROWSET('SQLNCLI', 's';•;•, 'SELECT 1')",
            ),
            (
                "EXEC('ALTER LOGIN a WITH PASSWORD = ''x''') AT s",
                "EXEC(•) AT s",
            ),
            (
                "EXEC sp_executesql N'SELECT 1 WHERE @password LIKE 1', N'@a int'",
                "EXEC sp_executesql •, •",
            ),
            ("EXEC ('sp_addlogin a, b')", "EXEC (•)"),
            (
                "SET @s = 'WITH PASSWORD = ''' + 'x' + ''''; PRINT 'y'",
                "SET @s = • + • + •; PRINT 'y'",
            ),
            ("SET @j = N'{\"password\":\"x\"}'", "SET @j = •"),
        ] {
            check(script, expected);
        }
    }

    #[test]
    fn a_password_in_a_comment_goes_with_the_rest_of_it() {
        for (script, expected) in [
            (
                "-- ALTER LOGIN a WITH PASSWORD = 'x'\r\nSELECT 1",
                "-- ALTER LOGIN a WITH PASSWORD •\r\nSELECT 1",
            ),
            ("/* pwd: x\n */ SELECT 1", "/* pwd • */ SELECT 1"),
            ("/* a /* pwd = x */ */ SELECT 1", "/* • */ SELECT 1"),
        ] {
            check(script, expected);
        }
    }

    #[test]
    fn a_script_that_never_closes_its_quotes_is_cut_at_the_password() {
        for (script, expected) in [
            (
                "SELECT 1; ALTER LOGIN a WITH PASSWORD = 'x",
                "SELECT 1; ALTER LOGIN a WITH PASSWORD •",
            ),
            // The missing quote turns the texts inside out.
            (
                "PRINT 'a; ALTER LOGIN a WITH PASSWORD = 'x'; PRINT 1",
                "PRINT 'a; ALTER LOGIN a WITH PASSWORD •",
            ),
            (
                "SELECT [a; ALTER LOGIN a WITH PASSWORD = 'x'; SELECT [b]",
                "SELECT [a; ALTER LOGIN a WITH PASSWORD •",
            ),
            (
                "PRINT 'it's; ALTER LOGIN a WITH PASSWORD = 'x'; PRINT 'it's'",
                "PRINT 'it's; ALTER LOGIN a WITH PASSWORD •",
            ),
            ("/* EXEC sp_addlogin a, b", "/* EXEC sp_addlogin •"),
        ] {
            check(script, expected);
        }
    }

    #[test]
    fn everything_else_stays_as_it_was() {
        for script in [
            "",
            "SELECT 'it''s', N'ñ', 0x01 FROM a WHERE b = 'c' -- d = 'e'",
            "SELECT Password, SecretId FROM Passwords p JOIN u ON u.Password = p.Password WHERE a = 'b'",
            "SELECT u.[Password] AS 'Password' FROM u WHERE Kind = 'Secret'",
            "UPDATE u SET Password = NULL, Hint = 'a' WHERE Password = '' AND Id = 1",
            "SELECT * FROM a WHERE Secretaria = 'Ana'",
            "ALTER LOGIN a WITH PASSWORD = @p",
            "SELECT 'unclosedñ",
            "SELECT '",
            "SELECT * FROM OPENROWSET('SQLNCLI', 'Server=s;Trusted_Connection=yes', 'SELECT 1')",
            "CREATE TABLE u (Password nvarchar(50) NOT NULL)",
            "-- the password of each user\nSELECT 1",
            "EXEC p 'a', b, 1",
            "DECLARE @a int = 1, @b sysname = 'x'; EXEC p @a, @b; SELECT @a, 'y' WHERE @b = 'z'",
            "SET @s = 'SELECT ''a'''; EXEC sp_executesql @s, N'@a int', @a = 1",
            "IF @password IS NULL SELECT 'a' WHERE b = 'c'",
            "SELECT @password FROM t WHERE a = 'b'",
        ] {
            check(script, script);
        }
    }

    fn run(id: &str, sql: &str, started: i64) -> Entry {
        Entry {
            id: id.into(),
            sql: sql.into(),
            server: "db,1433".into(),
            database: "Sales".into(),
            started,
            elapsed_ms: 5,
            outcome: Outcome::Done { rows: Some(1) },
        }
    }

    fn ids(history: &History) -> Vec<&str> {
        history.entries().iter().map(|entry| &*entry.id).collect()
    }

    #[test]
    fn runs_are_kept_newest_first_and_masked() {
        let mut history = History::default();
        assert!(history.add(run("a", "SELECT 1", 10)));
        assert!(history.add(run("b", "ALTER LOGIN a WITH PASSWORD = 'x'", 30)));
        // It took longer than the one after it.
        assert!(history.add(run("c", "SELECT 2", 20)));
        assert_eq!(ids(&history), ["b", "c", "a"]);
        assert_eq!(
            history.entries()[0].sql,
            "ALTER LOGIN a WITH PASSWORD = N'********'"
        );
    }

    #[test]
    fn the_same_run_again_updates_the_last_one() {
        let mut history = History::default();
        let sql = "ALTER LOGIN a WITH PASSWORD = 'x'";
        history.add(run("a", sql, 10));
        let mut again = run("b", sql, 20);
        again.elapsed_ms = 7;
        history.add(again);
        let [entry] = history.entries() else {
            panic!("{history:?}");
        };
        assert_eq!((&*entry.id, entry.started, entry.elapsed_ms), ("a", 20, 7));
        let mut elsewhere = run("c", sql, 30);
        elsewhere.database = "Other".into();
        history.add(elsewhere);
        history.add(run("d", sql, 40));
        assert_eq!(ids(&history), ["d", "c", "a"]);
    }

    #[test]
    fn a_run_that_ended_otherwise_does_not_hide_the_one_before() {
        let mut history = History::default();
        let sql = "UPDATE a SET b = 1";
        let ended = |id, at, outcome| Entry {
            outcome,
            ..run(id, sql, at)
        };
        history.add(ended("a", 10, Outcome::Failed { number: 1205 }));
        history.add(ended("b", 20, Outcome::Failed { number: 208 }));
        history.add(ended("c", 30, Outcome::Failed { number: 208 }));
        history.add(ended("d", 40, Outcome::Done { rows: Some(1) }));
        // How many rows it had doesn't make it another end.
        history.add(ended("e", 50, Outcome::Done { rows: Some(2) }));
        history.add(ended("f", 60, Outcome::Lost));
        assert_eq!(ids(&history), ["f", "d", "b", "a"]);
        assert_eq!(
            history.entries()[1].outcome,
            Outcome::Done { rows: Some(2) }
        );
        assert_eq!(history.entries()[2].started, 30);
    }

    #[test]
    fn the_history_has_a_limit_in_runs_and_in_size() {
        let mut history = History::default();
        for at in 0..MAX_ENTRIES + 2 {
            history.add(run(&at.to_string(), &format!("SELECT {at}"), at as i64));
        }
        assert_eq!(history.entries().len(), MAX_ENTRIES);
        assert_eq!(history.entries().last().unwrap().id, "2");

        // One too long doesn't cost the others.
        assert!(!history.add(run("long", &"x".repeat(MAX_SCRIPT + 1), 9_000)));
        assert_eq!(history.entries().len(), MAX_ENTRIES);
        for at in 0..9 {
            let sql = format!("{at}{}", "x".repeat(MAX_SCRIPT - 1));
            assert!(history.add(run(&format!("big{at}"), &sql, 10_000 + at)));
        }
        // The names of the server and the database count too.
        assert_eq!(history.entries().len(), 7);
        assert_eq!(history.entries()[0].id, "big8");
    }

    #[test]
    fn runs_are_found_by_script_server_or_database() {
        let mut history = History::default();
        history.add(run("a", "SELECT * FROM Órdenes", 10));
        history.add(run("b", "SELECT 1", 20));
        let found = |text: &str| {
            let found = history.search(text).into_iter();
            found.map(|entry| entry.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(found(" órdenes "), ["a"]);
        assert_eq!(found("SALES"), ["b", "a"]);
        assert_eq!(found("1433"), ["b", "a"]);
        assert_eq!(found(" "), ["b", "a"]);
        assert!(found("zz").is_empty());
        history.remove("b");
        assert_eq!(ids(&history), ["a"]);
        history.clear();
        assert!(history.entries().is_empty());
    }

    #[test]
    fn what_another_version_wrote_does_not_cost_the_rest() {
        let mut history = History::default();
        for (at, outcome) in [
            Outcome::Done { rows: None },
            Outcome::Failed { number: 208 },
            Outcome::Cancelled,
            Outcome::Lost,
        ]
        .into_iter()
        .enumerate()
        {
            let mut entry = run(&at.to_string(), &format!("SELECT {at}"), at as i64);
            entry.outcome = outcome;
            history.add(entry);
        }
        let json = serde_json::to_string(&history).unwrap();
        assert!(
            json.contains(r#""outcome":{"kind":"failed","number":208}"#),
            "{json}"
        );
        assert_eq!(History::parse(&json).unwrap(), history);
        let json = json.replace("cancelled", "paused");
        assert_eq!(ids(&History::parse(&json).unwrap()), ["3", "1", "0"]);
        for damaged in ["", "[{", "{}"] {
            assert!(History::parse(damaged).is_err() && Favorites::parse(damaged).is_err());
        }

        let one = r#"{"id":"1","name":"a","sql":"SELECT 1"}"#;
        let favorites = Favorites::parse(&format!(r#"[{{"id":2}},{one}]"#)).unwrap();
        assert_eq!(favorites.all(), [favorite("1", "a", "SELECT 1")]);
        let json = serde_json::to_string(&favorites).unwrap();
        assert_eq!(Favorites::parse(&json).unwrap(), favorites);
    }

    fn favorite(id: &str, name: &str, sql: &str) -> Favorite {
        Favorite {
            id: id.into(),
            name: name.into(),
            sql: sql.into(),
            database: None,
        }
    }

    #[test]
    fn favorites_have_a_name_and_no_passwords() {
        let mut favorites = Favorites::default();
        assert_eq!(favorites.add(favorite("1", " a ", "SELECT 1")), Ok(false));
        let secret = "ALTER LOGIN a WITH PASSWORD = 'x'";
        assert_eq!(favorites.add(favorite("2", "a", secret)), Ok(true));
        assert_eq!(
            favorites.add(favorite("3", " ", "SELECT 1")),
            Err(BlankName)
        );
        assert_eq!(favorites.rename("1", "\t"), Err(BlankName));
        assert_eq!(favorites.rename("1", " b "), Ok(()));
        assert!(favorites.replace("1", secret, Some("Sales".into())));
        let masked = "ALTER LOGIN a WITH PASSWORD = N'********'";
        let mut first = favorite("1", "b", masked);
        first.database = Some("Sales".into());
        assert_eq!(favorites.all(), [first, favorite("2", "a", masked)]);
        assert!(!favorites.replace("1", "SELECT 1", None));
        assert_eq!(favorites.all()[0], favorite("1", "b", "SELECT 1"));
    }

    #[test]
    fn favorites_are_sorted_found_and_removed() {
        let mut favorites = Favorites::default();
        for (id, name) in [("1", "Ventas"), ("2", "Clientes"), ("3", "Stock")] {
            favorites
                .add(favorite(id, name, &format!("SELECT {id}")))
                .unwrap();
        }
        favorites.replace("3", "SELECT 3", Some("Almacén".into()));
        let ids = |favorites: Vec<&Favorite>| {
            favorites
                .iter()
                .map(|favorite| favorite.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(favorites.search("ventas")), ["1"]);
        assert_eq!(ids(favorites.search("select 2")), ["2"]);
        assert_eq!(ids(favorites.search("ALMACÉN")), ["3"]);
        favorites.move_to("1", 2);
        assert_eq!(ids(favorites.search("")), ["2", "3", "1"]);
        favorites.move_to("1", 0);
        favorites.move_to("2", 99);
        favorites.move_to("no", 0);
        assert_eq!(ids(favorites.search("")), ["1", "3", "2"]);
        favorites.remove("3");
        assert_eq!(ids(favorites.search("")), ["1", "2"]);
    }
}
