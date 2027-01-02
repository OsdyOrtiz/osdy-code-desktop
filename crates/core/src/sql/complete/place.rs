//! Where the cursor is: the word it is in, its statement and the tables that
//! statement reads, and from them what fits there.

use super::ItemKind;
use super::offers::{Offer, Offers};
use super::words::WORDS;
use crate::sql::batches::split;
use crate::sql::functions::KNOWN;
use crate::sql::ident;
use crate::sql::schema::{Column, Kind as ObjectKind, Object, Schema};
use crate::sql::tokens::{
    Kind, Token, closing, names_a_query, pieces, reserved, statement_starts, tokens,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// The word at the cursor.
pub(super) struct Typed {
    /// Where the cursor's batch starts.
    pub(super) batch: usize,
    /// The part before the cursor, without quotes.
    pub(super) text: String,
    /// It has them: only a name can be meant.
    pub(super) quoted: bool,
    pub(super) range: Range<usize>,
    /// Nothing is before it in its line.
    pub(super) starts_line: bool,
}

impl Typed {
    /// `None` in a text, a comment or a number.
    pub(super) fn at(script: &str, cursor: usize) -> Option<Self> {
        let before = &script[..cursor];
        // The last batch, unless a `GO` closed it: then, the cursor's line.
        let last = split(before).pop().map(|batch| {
            let start = line_start(before, batch.line);
            (start, start + batch.sql.len())
        });
        let line = before.rfind('\n').map_or(0, |at| at + 1);
        let batch = last.map_or(
            line,
            |(start, end)| if end == cursor { start } else { line },
        );

        let pieces = pieces(&before[batch..]);
        let here = |text: &str, range: Range<usize>| Self {
            batch,
            text: text.to_owned(),
            quoted: false,
            starts_line: script[..range.start]
                .trim_end_matches([' ', '\t'])
                .ends_with('\n'),
            range,
        };
        let nothing = here("", cursor..cursor);
        let Some(last) = pieces.last().filter(|last| batch + last.end() == cursor) else {
            return Some(nothing);
        };
        let start = batch + last.start;
        match last.kind {
            Kind::Comment | Kind::Text => last.closed().then_some(nothing),
            Kind::Symbol => {
                let number = last.symbol(".")
                    && pieces.len() > 1
                    && pieces[pieces.len() - 2].end() == last.start
                    && is_number(&pieces[pieces.len() - 2]);
                (!number).then_some(nothing)
            }
            Kind::Word if is_number(last) => None,
            Kind::Word => {
                let word = word_len(&script[start..]);
                Some(here(last.text, start..start + word))
            }
            Kind::Quoted if last.closed() => Some(nothing),
            Kind::Quoted => {
                let close = if last.text.starts_with('[') { ']' } else { '"' };
                let doubled = format!("{close}{close}");
                let text = last.text[1..].replace(&doubled, &close.to_string());
                // The rest of the name, when its other end is in sight.
                let rest = &script[cursor..];
                let name = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '_');
                let more = rest.find(|c| !name(c)).unwrap_or(rest.len());
                let end = match rest[more..].starts_with(close) {
                    true => cursor + more + 1,
                    false => cursor,
                };
                Some(Self {
                    quoted: true,
                    ..here(&text, start..end)
                })
            }
        }
    }
}

fn line_start(text: &str, line: usize) -> usize {
    match line {
        0 => 0,
        _ => {
            let mut ends = text.match_indices('\n');
            ends.nth(line - 1).map_or(text.len(), |(at, _)| at + 1)
        }
    }
}

/// The length of the word at the start of `text`.
fn word_len(text: &str) -> usize {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '@' | '#' | '$');
    text.find(|c| !word(c)).unwrap_or(text.len())
}

fn is_number(token: &Token) -> bool {
    token.kind == Kind::Word && token.text.starts_with(|c: char| c.is_ascii_digit())
}

/// A name without its quotes; `None` for what isn't one.
fn name(token: &Token) -> Option<String> {
    match token.kind {
        Kind::Quoted if token.text.len() > 1 && token.closed() => {
            let inner = &token.text[1..token.text.len() - 1];
            Some(match token.text.starts_with('[') {
                true => inner.replace("]]", "]"),
                false => inner.replace("\"\"", "\""),
            })
        }
        Kind::Word if !is_number(token) => Some(token.text.to_owned()),
        _ => None,
    }
}

/// `name` as it is written in a script.
pub(in crate::sql) fn written(name: &str) -> String {
    let mut chars = name.chars();
    let regular = chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '#' | '@'))
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '@' | '#' | '$'))
        && !reserved(name);
    if regular {
        name.to_owned()
    } else {
        ident(name)
    }
}

pub(super) fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || !a.is_ascii() && a.to_lowercase() == b.to_lowercase()
}

/// The one called `name`, or without it, the first in another case.
fn meant<T>(all: impl Iterator<Item = T>, name: &str, called: impl Fn(&T) -> &str) -> Option<T> {
    all.filter(|one| same(called(one), name))
        .min_by_key(|one| called(one) != name)
}

/// What a query reads from.
struct Source<'a> {
    /// The alias, or the table's name.
    name: String,
    columns: Columns<'a>,
    /// Its place among the tokens.
    at: usize,
    /// It's what the statement writes to: a `FROM` can give it an alias.
    target: bool,
}

#[derive(Clone)]
enum Columns<'a> {
    Of(&'a Object),
    /// A query's, by name.
    Named(Vec<String>),
}

impl Columns<'_> {
    /// Names and types.
    fn each(&self) -> Box<dyn Iterator<Item = (&str, &str)> + '_> {
        match self {
            Self::Of(object) => Box::new(own_columns(object).map(|c| (&*c.name, &*c.kind))),
            Self::Named(names) => Box::new(names.iter().map(|name| (&**name, ""))),
        }
    }
}

fn own_columns(object: &Object) -> impl Iterator<Item = &Column> {
    object.columns.iter().filter(|c| !c.name.starts_with('@'))
}

fn parameters(object: &Object) -> impl Iterator<Item = &Column> {
    object.columns.iter().filter(|c| c.name.starts_with('@'))
}

/// What the words before the cursor ask for.
#[derive(PartialEq)]
enum Wanted {
    Tables,
    Procedures,
    /// The name of something new.
    Nothing,
    Any,
}

/// The cursor among its batch's tokens.
pub(super) struct Place<'a> {
    tokens: Vec<Token<'a>>,
    /// The cursor's own token, an empty symbol in the typed word's place.
    at: usize,
    /// The statement's tokens.
    statement: Range<usize>,
    schema: &'a Schema,
    /// The table of the trigger the batch creates.
    trigger: Option<&'a Object>,
    /// The queries named in the statement's `WITH`.
    queries: Vec<(String, Columns<'a>)>,
    /// See [`Typed::starts_line`].
    starts_line: bool,
}

impl<'a> Place<'a> {
    pub(super) fn new(
        mut tokens: Vec<Token<'a>>,
        after: &'a str,
        schema: &'a Schema,
        starts_line: bool,
    ) -> Self {
        let at = tokens.len();
        tokens.push(Token {
            kind: Kind::Symbol,
            text: "",
            start: 0,
        });
        tokens.extend(self::tokens(after));
        let starts = statement_starts(&tokens);
        let next = starts.partition_point(|&start| start < at.max(1));
        let start = if next == 0 { 0 } else { starts[next - 1] };
        let end = starts.get(next).copied().unwrap_or(tokens.len());
        let mut place = Self {
            tokens,
            at,
            statement: start..end,
            schema,
            trigger: None,
            queries: Vec::new(),
            starts_line,
        };
        place.trigger = place.trigger_table();
        place.name_queries();
        place
    }

    fn token(&self, at: usize) -> Option<&Token<'a>> {
        self.tokens[..self.statement.end].get(at)
    }

    fn is(&self, at: usize, words: &[&str]) -> bool {
        self.token(at).is_some_and(|token| token.is_any(words))
    }

    fn symbol(&self, at: usize, symbol: &str) -> bool {
        self.token(at).is_some_and(|token| token.symbol(symbol))
    }

    /// The parenthesis that closes the one at `open`, or the statement's end.
    fn close(&self, open: usize) -> usize {
        let tokens = &self.tokens[..self.statement.end];
        closing(tokens, open).unwrap_or(tokens.len())
    }

    /// The tokens of `range` outside any parenthesis opened in it.
    fn outside(&self, range: Range<usize>) -> Vec<usize> {
        let mut depth = 0;
        let mut found = Vec::new();
        for at in range {
            if self.symbol(at, ")") {
                depth -= 1;
            }
            if depth <= 0 {
                found.push(at);
            }
            if self.symbol(at, "(") {
                depth += 1;
            }
        }
        found
    }

    /// The dotted name at `at`, and where it ends.
    fn path(&self, at: usize) -> (Vec<String>, usize) {
        let mut parts = Vec::new();
        let mut next = at;
        while let Some(part) = self.token(next).and_then(name) {
            parts.push(part);
            next += 1;
            if !self.symbol(next, ".") {
                break;
            }
            next += 1;
        }
        (parts, next)
    }

    fn find(&self, path: &[String], wanted: impl Fn(ObjectKind) -> bool) -> Option<&'a Object> {
        let (schema, name) = match path {
            [name] => (None, name),
            [schema, name] => (Some(schema), name),
            // Another database's.
            _ => return None,
        };
        let found = self.schema.objects.iter().filter(|object| {
            wanted(object.kind)
                && same(&object.name, name)
                && schema.is_none_or(|schema| same(&object.schema, schema))
        });
        // Where cases are told apart, only the exact one is meant.
        found.min_by_key(|object| {
            let schema_is_exact = schema.is_none_or(|schema| *schema == object.schema);
            (
                !schema_is_exact,
                object.name != *name,
                !same(&object.schema, "dbo"),
            )
        })
    }

    /// What a table's name reads from.
    fn resolve(&self, path: &[String]) -> Option<Columns<'a>> {
        if let [name] = path {
            let query = meant(self.queries.iter(), name, |(query, _)| query);
            if let Some((_, columns)) = query {
                return Some(columns.clone());
            }
            if same(name, "inserted") || same(name, "deleted") {
                return self.trigger.map(Columns::Of);
            }
        }
        self.find(path, is_table).map(Columns::Of)
    }

    fn trigger_table(&self) -> Option<&'a Object> {
        let words = &self.tokens;
        let kind = match words.get(1)?.is("OR") {
            true => 3,
            false => 1,
        };
        if !words[0].is_any(&["CREATE", "ALTER"]) || !words.get(kind)?.is("TRIGGER") {
            return None;
        }
        let on = words.iter().position(|word| word.is("ON"))?;
        let mut path = Vec::new();
        for pair in words[on + 1..].chunks(2) {
            path.push(name(&pair[0])?);
            if !pair.get(1).is_some_and(|dot| dot.symbol(".")) {
                break;
            }
        }
        self.find(&path, is_table)
    }

    fn name_queries(&mut self) {
        let start = self.statement.start;
        if !self.is(start, &["WITH"]) || !names_a_query(&self.tokens, start) {
            return;
        }
        let mut at = start + 1;
        while let Some(query) = self.token(at).and_then(name) {
            at += 1;
            let mut columns = None;
            if self.symbol(at, "(") {
                let close = self.close(at);
                columns = Some(self.names_between(at + 1..close));
                at = close + 1;
            }
            if self.is(at, &["AS"]) && self.symbol(at + 1, "(") {
                let close = self.close(at + 1);
                let columns = columns.unwrap_or_else(|| self.selected(at + 2..close));
                self.queries.push((query, Columns::Named(columns)));
                at = close + 1;
            }
            if !self.symbol(at, ",") {
                break;
            }
            at += 1;
        }
    }

    fn names_between(&self, range: Range<usize>) -> Vec<String> {
        range.filter_map(|at| name(&self.tokens[at])).collect()
    }

    /// The names a query gives its columns. The ones without a name, and those
    /// of a `*`, are missing.
    fn selected(&self, query: Range<usize>) -> Vec<String> {
        if !self.is(query.start, &["SELECT"]) {
            return Vec::new();
        }
        #[rustfmt::skip]
        let ends = &[
            "FROM", "INTO", "WHERE", "UNION", "EXCEPT", "INTERSECT", "ORDER",
        ];
        let mut list = self.outside(query.start + 1..query.end);
        let end = list.iter().position(|&at| self.is(at, ends));
        list.truncate(end.unwrap_or(list.len()));
        list.split(|&at| self.symbol(at, ","))
            .filter_map(|item| {
                // `name = value`, or the last word.
                let assigned = item.get(1).is_some_and(|&at| self.symbol(at, "="));
                let at = *if assigned { item.first() } else { item.last() }?;
                let word = &self.tokens[at];
                let kept = word.kind == Kind::Word && reserved(word.text);
                name(word).filter(|name| !kept && !name.starts_with('@'))
            })
            .collect()
    }

    /// The source at `at`: `schema.table AS alias`, `(SELECT …) alias`.
    fn source(&self, at: usize, target: bool) -> Option<Source<'a>> {
        let (path, columns, mut next);
        if self.symbol(at, "(") {
            let close = self.close(at);
            path = Vec::new();
            columns = Some(Columns::Named(self.selected(at + 1..close)));
            next = close + 1;
        } else {
            (path, next) = self.path(at);
            if path.is_empty() {
                return None;
            }
            columns = self.resolve(&path);
            if self.symbol(next, "(") && !target {
                next = self.close(next) + 1;
            }
        }
        if self.is(next, &["AS"]) {
            next += 1;
        }
        let alias = self.token(next).filter(|token| {
            let word = token.kind == Kind::Word;
            !(word && (reserved(token.text) || token.is_any(&["USING", "OUTPUT"])))
        });
        let name = match alias.and_then(name) {
            Some(alias) => alias,
            None => path.last()?.clone(),
        };
        Some(Source {
            name,
            columns: columns?,
            at,
            target,
        })
    }

    /// The ranges the cursor sees, from its own query outwards.
    fn queries_around(&self) -> Vec<Range<usize>> {
        let mut open = Vec::new();
        for at in self.statement.start..self.at {
            if self.symbol(at, "(") {
                open.push(at);
            } else if self.symbol(at, ")") {
                open.pop();
            }
        }
        let mut ranges = Vec::new();
        let mut inside = self.at;
        for open in open.into_iter().rev() {
            ranges.push(self.query(open + 1..self.close(open), inside));
            inside = open;
            // A query named in a `WITH` stands on its own.
            if open > 0 && self.is(open - 1, &["AS"]) {
                return ranges;
            }
        }
        ranges.push(self.query(self.statement.clone(), inside));
        ranges
    }

    /// The part of `range` around `inside` that is one query.
    fn query(&self, range: Range<usize>, inside: usize) -> Range<usize> {
        let edges = &["SELECT", "UNION", "EXCEPT", "INTERSECT"];
        let (mut start, mut end) = (range.start, range.end);
        for at in self.outside(range) {
            if self.is(at, edges) {
                if at > inside {
                    end = at;
                    break;
                }
                start = at;
            }
        }
        start..end
    }

    fn sources(&self, query: &Range<usize>) -> Vec<Source<'a>> {
        let mut found: Vec<Source> = Vec::new();
        let mut listed = false;
        let selects = self.is(query.start, &["SELECT"]);
        let creates = self.is(query.start, &["CREATE"]);
        let mut index = false;
        for at in self.outside(query.clone()) {
            let Some(token) = self.token(at) else { break };
            index |= token.is("INDEX");
            let (reads, writes) = if token.kind == Kind::Symbol {
                (listed && token.symbol(","), false)
            } else if token.is("FROM") {
                (!self.is(at.wrapping_sub(1), &["DISTINCT"]), false)
            } else if token.is("TABLE") {
                (false, self.is(at.wrapping_sub(1), &["ALTER"]))
            } else if token.is("ON") {
                (false, creates && index)
            } else {
                let writes = token.is_any(&["UPDATE", "DELETE", "INSERT", "MERGE"])
                    || token.is("INTO") && !selects;
                (token.is_any(&["JOIN", "APPLY", "USING"]), writes)
            };
            let ends = &["WHERE", "GROUP", "HAVING", "ORDER", "SET", "WHEN", "OPTION"];
            listed = listed && !token.is_any(ends) || token.is("FROM") && reads;
            if (reads || writes) && !self.is(at + 1, &["INTO", "FROM", "SET", "TOP"]) {
                found.extend(self.source(at + 1, writes));
            }
        }
        let read: HashSet<String> = found
            .iter()
            .filter(|source| !source.target)
            .map(|source| source.name.to_lowercase())
            .collect();
        found.retain(|source| !source.target || !read.contains(&source.name.to_lowercase()));
        found
    }

    /// What goes at `at`, where a name starts.
    fn wanted(&self, at: usize) -> Wanted {
        let Some(mut before) = at.checked_sub(1).filter(|&at| at >= self.statement.start) else {
            return Wanted::Any;
        };
        if self.symbol(before, "=") && before >= 2 && self.is(before - 2, &["EXEC", "EXECUTE"]) {
            return Wanted::Procedures;
        }
        if self.symbol(before, ",") {
            return match self.after_from(before) {
                true => Wanted::Tables,
                false => Wanted::Any,
            };
        }
        let created = |at: usize| self.is(at.wrapping_sub(1), &["CREATE"]);
        // `DROP TABLE IF EXISTS`, `CREATE OR ALTER VIEW`.
        if self.is(before, &["EXISTS"]) && before >= 2 && self.is(before - 1, &["IF"]) {
            before -= 2;
        }
        if self.is(
            before,
            &["TABLE", "VIEW", "PROC", "PROCEDURE", "FUNCTION", "TRIGGER"],
        ) {
            return if created(before) {
                Wanted::Nothing
            } else if self.is(before, &["PROC", "PROCEDURE"]) {
                Wanted::Procedures
            } else if self.is(before, &["TABLE", "VIEW"]) {
                Wanted::Tables
            } else {
                Wanted::Any
            };
        }
        if self.is(before, &["EXEC", "EXECUTE"]) {
            return Wanted::Procedures;
        }
        let first = self.statement.start;
        let on = self.is(before, &["ON"])
            && self.is(first, &["CREATE", "ALTER"])
            && (first..before).any(|at| self.is(at, &["INDEX", "TRIGGER"]));
        #[rustfmt::skip]
        let words = &[
            "FROM", "JOIN", "APPLY", "INTO", "INSERT", "UPDATE", "DELETE", "MERGE", "USING",
            "REFERENCES",
        ];
        let other = &["DISTINCT", "ON", "FOR", "AFTER", "OF"];
        let named = self.is(before, words) && !self.is(before.wrapping_sub(1), other);
        if on || named {
            Wanted::Tables
        } else {
            Wanted::Any
        }
    }

    /// Whether the comma at `comma` separates the tables of a `FROM`.
    fn after_from(&self, comma: usize) -> bool {
        let Some(query) = self.queries_around().into_iter().next() else {
            return false;
        };
        let other = &[
            "SELECT", "WHERE", "GROUP", "HAVING", "ORDER", "SET", "OPTION", "OUTPUT",
        ];
        let outside = self.outside(query.start..comma.max(query.start));
        let clause = outside.into_iter().rev().find_map(|at| {
            let from = self.is(at, &["FROM"]);
            (from || self.is(at, other)).then_some(from)
        });
        clause == Some(true)
    }

    pub(super) fn offer(&self, offers: &mut Offers<'a>) {
        // The dotted name the cursor ends.
        let mut start = self.at;
        let mut path = Vec::new();
        while start >= 2
            && self.symbol(start - 1, ".")
            && let Some(part) = name(&self.tokens[start - 2])
        {
            path.insert(0, part);
            start -= 2;
        }
        if start > 0 && self.symbol(start - 1, ".") {
            return;
        }
        let wanted = self.wanted(start);
        if path.is_empty() {
            if wanted == Wanted::Any
                && let Some(words) = self.followers()
            {
                for word in words {
                    offers.follower(word);
                }
                return;
            }
            match wanted {
                Wanted::Nothing => {}
                Wanted::Tables => self.offer_tables(offers),
                Wanted::Procedures => {
                    self.offer_objects(offers, |kind| kind == ObjectKind::Procedure);
                    self.offer_schemas(offers);
                    self.offer_typed_variables(offers);
                }
                Wanted::Any => self.offer_any(offers),
            }
        } else {
            self.offer_members(offers, &path, wanted);
        }
    }

    /// The words that can come next where a value or a table has just ended,
    /// and so an alias, a name nobody knows, can too. `None` anywhere else.
    fn followers(&self) -> Option<Vec<&'static str>> {
        let query = self.queries_around().into_iter().next()?;
        #[rustfmt::skip]
        let reads = &[
            "SELECT", "UPDATE", "DELETE", "INSERT", "MERGE", "WITH", "PARTITION", "ORDER",
        ];
        if !self.is(query.start, reads) || self.at <= query.start {
            return None;
        }
        let previous = self.at - 1;
        let mut words = Vec::new();
        let mut cases = 0;
        let mut clause = None;
        for at in self.outside(query.start..self.at).into_iter().rev() {
            if self.is(at, &["END"]) {
                cases += 1;
            } else if self.is(at, &["CASE"]) {
                cases -= 1;
            } else if let Some(token) = self.token(at).filter(|token| token.is_any(CLAUSES)) {
                clause = Some((at, token));
                break;
            }
        }
        let (at, clause) = clause?;
        if self.is(previous, &["AS"]) {
            return Some(words);
        }
        if !self.ends_something(previous) || previous == at {
            return None;
        }
        if cases < 0 {
            words.extend(["WHEN", "THEN", "ELSE", "END"]);
            words.extend(CONDITION);
        } else if clause.is_any(&["FROM", "JOIN", "APPLY"]) {
            words.extend(["AS", "ON", "WITH", "PIVOT", "UNPIVOT"]);
            words.extend(JOINS);
            words.extend(ENDINGS);
        } else if clause.is_any(&["WHERE", "HAVING", "ON"]) {
            words.extend(CONDITION);
            words.extend(JOINS);
            words.extend(ENDINGS);
            words.push("OUTPUT");
        } else {
            words.extend(match clause.text.to_ascii_uppercase().as_str() {
                "SELECT" => &["AS", "FROM", "INTO", "OVER", "COLLATE"][..],
                "GROUP" => &["WITH"],
                "ORDER" => &[
                    "ASC",
                    "DESC",
                    "OFFSET",
                    "ROWS",
                    "FETCH NEXT",
                    "ONLY",
                    "COLLATE",
                ],
                "PARTITION" => &["ORDER BY"],
                "SET" => &["FROM", "WHERE", "OUTPUT", "OPTION"],
                "UPDATE" => &["SET", "WITH", "OUTPUT"],
                "INSERT" | "INTO" => &[
                    "VALUES", "SELECT", "OUTPUT", "DEFAULT", "EXEC", "WITH", "FROM", "AS", "USING",
                ],
                "DELETE" => &["FROM", "WHERE", "OUTPUT", "OPTION", "WITH"],
                "MERGE" => &["AS", "USING", "WITH"],
                "USING" => &["AS", "ON", "WITH"],
                _ => return None,
            });
            if clause.is_any(&["SELECT", "GROUP", "ORDER"]) {
                words.extend(ENDINGS);
            }
        }
        if self.is(self.statement.start, &["MERGE"]) {
            words.push("WHEN");
        }
        if self.starts_line {
            words.extend(STARTERS);
        }
        let mut seen = HashSet::new();
        words.retain(|word| seen.insert(*word));
        Some(words)
    }

    /// Whether a value, a table or an alias ends at `at`.
    fn ends_something(&self, at: usize) -> bool {
        let Some(token) = self.token(at) else {
            return false;
        };
        // `TOP 10`, `TOP (10)`.
        let mut start = at;
        if token.symbol(")") {
            let mut depth = 0;
            for before in (self.statement.start..=at).rev() {
                depth += i32::from(self.symbol(before, ")"));
                depth -= i32::from(self.symbol(before, "("));
                if depth == 0 {
                    start = before;
                    break;
                }
            }
        }
        if start > 0 && self.is(start - 1, &["TOP"]) {
            return false;
        }
        match token.kind {
            Kind::Symbol if token.symbol("*") => {
                let before = at.wrapping_sub(1);
                self.is(before, &["SELECT", "DISTINCT", "ALL"])
                    || self.symbol(before, ",")
                    || self.symbol(before, ".")
            }
            Kind::Symbol => token.symbol(")"),
            Kind::Word if reserved(token.text) => token.is_any(&["NULL", "END", "ASC", "DESC"]),
            Kind::Word => !token.is_any(&["OUTPUT", "MATCHED", "APPLY", "USING", "PARTITION"]),
            _ => true,
        }
    }

    /// What follows `path.`
    fn offer_members(&self, offers: &mut Offers<'a>, path: &[String], wanted: Wanted) {
        let in_schema = |offers: &mut Offers<'a>, wanted: fn(ObjectKind) -> bool| {
            if let [schema] = path {
                let objects = || self.schema.objects.iter();
                let exact = objects().any(|o| o.schema == *schema);
                let is_in = |o: &&Object| match exact {
                    true => o.schema == *schema,
                    false => same(&o.schema, schema),
                };
                for object in objects().filter(is_in).filter(|o| wanted(o.kind)) {
                    offers.add(0, &object.name, Offer::Member(object));
                }
            }
        };
        match wanted {
            Wanted::Nothing => {}
            Wanted::Tables => in_schema(offers, is_table),
            Wanted::Procedures => in_schema(offers, |kind| kind == ObjectKind::Procedure),
            Wanted::Any => {
                let source = match path {
                    [name] => (self.queries_around().iter())
                        .find_map(|q| meant(self.sources(q).into_iter(), name, |s| &s.name))
                        .map(|source| source.columns),
                    _ => None,
                };
                match source.or_else(|| self.resolve(path)) {
                    Some(columns) => {
                        for (name, kind) in columns.each() {
                            offers.column(0, name, written(name), kind);
                        }
                    }
                    None => in_schema(offers, |kind| kind == ObjectKind::ScalarFunction),
                }
            }
        }
    }

    fn offer_tables(&self, offers: &mut Offers<'a>) {
        for (query, _) in &self.queries {
            offers.text(0, query, written(query), "WITH", ItemKind::Table);
        }
        if self.trigger.is_some() {
            for name in ["inserted", "deleted"] {
                offers.text(0, name, name.into(), "", ItemKind::Table);
            }
        }
        self.offer_objects(offers, is_table);
        self.offer_schemas(offers);
        self.offer_typed_variables(offers);
        // `DELETE FROM a` and `INSERT INTO a` can go without their word.
        for (verb, word) in [("DELETE", "FROM"), ("INSERT", "INTO"), ("MERGE", "INTO")] {
            if self.is(self.at.wrapping_sub(1), &[verb]) {
                offers.text(7, word, word.into(), "", ItemKind::Keyword);
            }
        }
    }

    /// `EXEC @result = …` and a table variable, where a name goes.
    fn offer_typed_variables(&self, offers: &mut Offers<'a>) {
        if offers.typed.starts_with('@') {
            offers.variables(self.variables());
        }
    }

    fn offer_objects(&self, offers: &mut Offers<'a>, wanted: fn(ObjectKind) -> bool) {
        for object in self.schema.objects.iter().filter(|o| wanted(o.kind)) {
            offers.add(3, &object.name, Offer::Object(object));
        }
    }

    fn offer_schemas(&self, offers: &mut Offers<'a>) {
        let mut seen = HashSet::new();
        for object in &self.schema.objects {
            if seen.insert(object.schema.as_str()) {
                offers.add(4, &object.schema, Offer::Schema(&object.schema));
            }
        }
    }

    fn offer_any(&self, offers: &mut Offers<'a>) {
        if self.offer_arguments(offers) {
            return;
        }
        let around = self.queries_around();
        if self.is(self.at.wrapping_sub(1), &["ON"]) {
            self.offer_links(offers, &around[0]);
        }
        if !offers.typed.starts_with('@') {
            let sources: Vec<_> = around
                .iter()
                .flat_map(|query| self.sources(query))
                .collect();
            let mut times: HashMap<String, usize> = HashMap::new();
            for (name, _) in sources.iter().flat_map(|source| source.columns.each()) {
                *times.entry(name.to_lowercase()).or_default() += 1;
            }
            for source in &sources {
                for (name, kind) in source.columns.each() {
                    let mut insert = written(name);
                    if times[&name.to_lowercase()] > 1 {
                        insert = format!("{}.{insert}", written(&source.name));
                    }
                    offers.column(1, name, insert, kind);
                }
            }
            self.offer_objects(offers, |kind| kind == ObjectKind::ScalarFunction);
            // `CHAR` is there as the type.
            for known in KNOWN.iter().filter(|known| !WORDS.contains(&known.name)) {
                let (name, group) = (known.name, if known.rare { 7 } else { 5 });
                offers.text(
                    group,
                    name,
                    name.into(),
                    &known.arguments,
                    ItemKind::Function,
                );
            }
            for word in WORDS {
                offers.text(6, word, (*word).into(), "", ItemKind::Keyword);
            }
        }
        offers.variables(self.variables());
    }

    /// Where an `EXEC`'s argument goes: its parameters by name, or a value.
    /// False anywhere else, or when a word that isn't a variable is typed.
    fn offer_arguments(&self, offers: &mut Offers<'a>) -> bool {
        let start = self.statement.start;
        if !self.is(start, &["EXEC", "EXECUTE"])
            || !(offers.typed.is_empty() || offers.typed.starts_with('@'))
        {
            return false;
        }
        let returned = self.symbol(start + 2, "=");
        let (path, end) = self.path(if returned { start + 3 } else { start + 1 });
        let previous = self.at - 1;
        let value = self.symbol(previous, "=") && previous >= end;
        let argument = self.at == end || self.symbol(previous, ",");
        let procedure = self.find(&path, |kind| kind == ObjectKind::Procedure);
        let Some(procedure) = procedure.filter(|_| value || argument) else {
            return false;
        };
        if !value {
            let given = |name: &str| {
                let mut at = end..self.statement.end;
                at.any(|at| self.symbol(at + 1, "=") && same(self.tokens[at].text, name))
            };
            for column in parameters(procedure).filter(|c| !given(&c.name)) {
                let (name, kind) = (&column.name, &column.kind);
                offers.text(0, name, name.clone(), kind, ItemKind::Variable);
            }
        }
        offers.variables(self.variables());
        true
    }

    /// The conditions foreign keys give between the table just joined and the
    /// ones before it.
    fn offer_links(&self, offers: &mut Offers<'a>, query: &Range<usize>) {
        let mut sources = self.sources(query);
        sources.retain(|source| source.at < self.at);
        sources.sort_by_key(|source| source.at);
        let Some(joined) = sources.pop() else { return };
        for other in sources.iter().rev() {
            for link in &self.schema.links {
                for (from, to) in [(&joined, other), (other, &joined)] {
                    if !is_end(&from.columns, &link.from) || !is_end(&to.columns, &link.to) {
                        continue;
                    }
                    let (a, b) = (written(&from.name), written(&to.name));
                    let pairs = link.columns.iter();
                    let pairs =
                        pairs.map(|(x, y)| format!("{a}.{} = {b}.{}", written(x), written(y)));
                    let condition = pairs.collect::<Vec<_>>().join(" AND ");
                    offers.first(condition, &link.name);
                }
            }
        }
    }

    /// The variables declared before the cursor in its batch, with their types.
    fn variables(&self) -> Vec<(String, String)> {
        let mut found: Vec<(String, String)> = Vec::new();
        let mut declares = self.tokens[0].is_any(&["CREATE", "ALTER"]);
        let mut depth = 0;
        for at in 0..self.at {
            let token = &self.tokens[at];
            if token.symbol("(") {
                depth += 1;
            } else if token.symbol(")") {
                depth -= 1;
            }
            let previous = at.checked_sub(1).map(|at| &self.tokens[at]);
            if token.is("DECLARE") {
                (declares, depth) = (true, 0);
            } else if token.symbol(";") || depth == 0 && token.is_any(VARIABLES_END) {
                declares = false;
            }
            let listed = previous.is_some_and(|previous| {
                // A procedure's first parameter follows its name.
                previous.symbol(",") || previous.symbol("(") || previous.kind != Kind::Symbol
            });
            if declares && listed && token.text.starts_with('@') && depth <= 1 {
                found.push((token.text.to_owned(), self.declared_type(at + 1)));
            }
        }
        found
    }

    /// The type written at `at`, up to its value or the next variable.
    fn declared_type(&self, at: usize) -> String {
        let mut kind = String::new();
        let mut depth = 0;
        for token in self.tokens[..self.at].iter().skip(at) {
            let closed = depth == 0 && (token.symbol(")") || token.symbol(","));
            let words = &["AS", "OUT", "OUTPUT", "READONLY", "NOT", "NULL"];
            if kind.is_empty() && token.is("AS") {
                continue;
            }
            if closed || token.symbol("=") || token.symbol(";") || token.is_any(words) {
                break;
            }
            if depth == 0 && (token.is_any(VARIABLES_END) || kind.len() > 60) {
                break;
            }
            if token.symbol("(") {
                depth += 1;
            } else if token.symbol(")") {
                depth -= 1;
            } else if token.kind != Kind::Symbol && kind.ends_with(char::is_alphanumeric) {
                kind.push(' ');
            }
            kind.push_str(token.text);
        }
        kind
    }
}

/// The words that tell what part of its query a place is in.
#[rustfmt::skip]
const CLAUSES: &[&str] = &[
    "SELECT", "FROM", "JOIN", "APPLY", "ON", "WHERE", "GROUP", "HAVING", "ORDER", "PARTITION",
    "SET", "UPDATE", "INSERT", "INTO", "DELETE", "MERGE", "USING", "VALUES", "OPTION", "OUTPUT",
    "MATCHED", "FOR", "OFFSET", "FETCH",
];

#[rustfmt::skip]
const JOINS: &[&str] = &[
    "JOIN", "INNER JOIN", "LEFT JOIN", "RIGHT JOIN", "FULL JOIN", "CROSS JOIN", "CROSS APPLY",
    "OUTER APPLY",
];

/// What can come after any part of a query.
#[rustfmt::skip]
const ENDINGS: &[&str] = &[
    "WHERE", "GROUP BY", "HAVING", "ORDER BY", "UNION", "UNION ALL", "EXCEPT", "INTERSECT", "FOR",
    "OPTION",
];

#[rustfmt::skip]
const CONDITION: &[&str] = &[
    "AND", "OR", "NOT", "IN", "IS NULL", "IS NOT NULL", "LIKE", "BETWEEN", "COLLATE", "ESCAPE",
];

/// What starts a statement.
#[rustfmt::skip]
const STARTERS: &[&str] = &[
    "SELECT", "INSERT INTO", "UPDATE", "DELETE FROM", "MERGE", "TRUNCATE TABLE", "WITH", "DECLARE",
    "SET", "IF", "ELSE", "BEGIN", "END", "WHILE", "BREAK", "CONTINUE", "RETURN", "GOTO", "PRINT",
    "RAISERROR", "THROW", "BEGIN TRY", "END TRY", "BEGIN CATCH", "END CATCH", "BEGIN TRANSACTION",
    "COMMIT", "ROLLBACK", "SAVE TRANSACTION", "EXEC", "CREATE", "ALTER", "DROP", "GRANT", "REVOKE",
    "DENY", "USE", "GO", "OPEN", "CLOSE", "FETCH NEXT", "DEALLOCATE", "WAITFOR DELAY",
];

/// Words that end a list of variables or parameters.
const VARIABLES_END: &[&str] = &[
    "BEGIN", "DELETE", "ELSE", "END", "EXEC", "EXECUTE", "IF", "INSERT", "MERGE", "PRINT",
    "RETURN", "RETURNS", "SELECT", "SET", "UPDATE", "WHILE", "WITH",
];

fn is_table(kind: ObjectKind) -> bool {
    use ObjectKind::*;
    matches!(kind, Table | View | TableFunction)
}

fn is_end(columns: &Columns, (schema, name): &(String, String)) -> bool {
    matches!(columns, Columns::Of(o) if (&o.schema, &o.name) == (schema, name))
}
