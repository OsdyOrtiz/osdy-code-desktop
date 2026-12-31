//! Where a batch's lines break, and writing them.

use super::atoms::{IN_CONTEXT, IN_PLACE, atoms, operator};
use super::{Writer, newlines};
use crate::sql::tokens::{Kind, Token, names_a_query, reserved, statement_starts};
use std::ops::Range;

/// A `SELECT` or a parenthesis up to this long can stay in one line.
const SHORT: usize = 80;
/// A list or a condition of a statement, up to this one.
const LONG: usize = 100;
/// A `CASE`, up to this one.
const SHORT_CASE: usize = 60;
/// Parentheses and `CASE`s one inside another; past this, nobody wrote it.
const DEEPEST: usize = 100;

/// What goes before a token.
#[derive(Clone, Copy, PartialEq)]
enum Gap {
    Glue,
    Space,
    /// A new line at this depth.
    Line(usize),
}

struct Comment<'a> {
    text: &'a str,
    /// On lines of its own.
    alone: bool,
    /// After an empty line.
    blank: bool,
}

/// The comments around a token.
#[derive(Default)]
struct Notes<'a> {
    before: Vec<Comment<'a>>,
    /// In its same line.
    after: Vec<&'a str>,
}

impl Notes<'_> {
    fn starts_line(&self) -> bool {
        let own = |comment: &Comment| comment.alone || comment.text.starts_with("--");
        self.before.iter().any(own)
    }

    fn ends_line(&self) -> bool {
        self.after.last().is_some_and(|text| text.starts_with("--"))
    }
}

/// How a parenthesis is always broken, however short.
#[derive(Clone, Copy, PartialEq)]
enum Broken {
    Query,
    List,
}

/// A block or an `IF` the statement being placed is inside of, with its depth.
enum Frame {
    Block(usize),
    /// And whether its `ELSE` was already read.
    If(usize, bool),
}

/// A batch's tokens and what goes before each one.
pub(super) struct Layout<'a> {
    /// Without the comments.
    tokens: Vec<Token<'a>>,
    texts: Vec<String>,
    notes: Vec<Notes<'a>>,
    /// The comments after the last token.
    last: Vec<Comment<'a>>,
    /// Newlines before each token in the script.
    newlines: Vec<usize>,
    gaps: Vec<Gap>,
    /// Whether each token starts a statement: only those keep the empty line
    /// they had above.
    first: Vec<bool>,
    /// Where a parenthesis or a `CASE` ends, at the token that opens it.
    ends: Vec<Option<usize>>,
    broken: Vec<Option<Broken>>,
    /// The characters before each token if everything was in one line, but for
    /// the comments, and how many of those wouldn't let it.
    widths: Vec<(usize, usize)>,
    /// The depth of the line being laid.
    line: usize,
}

impl<'a> Layout<'a> {
    pub(super) fn new(sql: &'a str) -> Option<Self> {
        let atoms = atoms(sql);
        let open = |last: &&Token| !last.closed() && !last.text.starts_with("--");
        if atoms.last().filter(open).is_some() {
            return None;
        }
        let mut layout = Self {
            tokens: Vec::new(),
            texts: Vec::new(),
            notes: Vec::new(),
            last: Vec::new(),
            newlines: Vec::new(),
            gaps: Vec::new(),
            first: Vec::new(),
            ends: Vec::new(),
            broken: Vec::new(),
            widths: Vec::new(),
            line: 0,
        };
        let mut waiting = Vec::new();
        let mut end = 0;
        for (at, atom) in atoms.iter().enumerate() {
            let before = newlines(&sql[end..atom.start]) + usize::from(at == 0);
            end = atom.end();
            if atom.kind != Kind::Comment {
                layout.newlines.push(before);
                layout.tokens.push(*atom);
                layout.notes.push(Notes {
                    before: std::mem::take(&mut waiting),
                    after: Vec::new(),
                });
                continue;
            }
            let after = atoms
                .get(at + 1)
                .map_or(1, |next| newlines(&sql[end..next.start]));
            let same_line = before == 0 && waiting.is_empty();
            match layout.notes.last_mut().filter(|_| same_line) {
                Some(notes) => notes.after.push(atom.text.trim_end()),
                None => waiting.push(Comment {
                    text: atom.text.trim_end(),
                    alone: before > 0 && (after > 0 || atom.text.starts_with("--")),
                    blank: before > 1,
                }),
            }
        }
        layout.last = waiting;
        layout.measure()?;
        layout.statements();
        Some(layout)
    }

    /// Everything in one line: the texts, the gaps, the pairs and the widths.
    fn measure(&mut self) -> Option<()> {
        let count = self.tokens.len();
        self.first = vec![false; count];
        self.broken = vec![None; count];
        self.ends = vec![None; count];
        let mut open = Vec::new();
        for at in 0..count {
            let token = &self.tokens[at];
            if token.symbol("(") || token.is("CASE") {
                open.push(at);
                if open.len() > DEEPEST {
                    return None;
                }
            } else if token.symbol(")") {
                // A `CASE` without its `END` isn't one.
                while self.tokens[*open.last()?].is("CASE") {
                    open.pop();
                }
                self.ends[open.pop()?] = Some(at);
            } else if token.is("END") {
                let case = open.pop_if(|open| self.tokens[*open].is("CASE"));
                if let Some(case) = case {
                    self.ends[case] = Some(at);
                }
            }
        }
        if open.iter().any(|&open| self.tokens[open].symbol("(")) {
            return None;
        }

        for at in 0..count {
            let text = self.tokens[at].text;
            self.texts.push(match self.in_capitals(at) {
                true => text.to_ascii_uppercase(),
                false => text.to_owned(),
            });
            self.gaps.push(self.gap(at));
        }
        let mut total = (0, 0);
        for at in 0..count {
            self.widths.push(total);
            let notes = &self.notes[at];
            total.0 += self.texts[at].chars().count();
            total.0 += usize::from(self.gaps[at] == Gap::Space);
            let ended = at > 0 && self.notes[at - 1].ends_line();
            total.1 += usize::from(notes.starts_line() || ended);
        }
        self.widths.push(total);
        Some(())
    }

    fn is(&self, at: usize, words: &[&str]) -> bool {
        self.tokens.get(at).is_some_and(|token| token.is_any(words))
    }

    fn symbol(&self, at: usize, symbol: &str) -> bool {
        self.tokens
            .get(at)
            .is_some_and(|token| token.symbol(symbol))
    }

    /// Like [`Self::is`], for the token before `at`.
    fn follows(&self, at: usize, words: &[&str]) -> bool {
        at > 0 && self.is(at - 1, words)
    }

    fn in_capitals(&self, at: usize) -> bool {
        let token = &self.tokens[at];
        let part = at > 0 && self.symbol(at - 1, ".") || self.symbol(at + 1, ".");
        if token.kind != Kind::Word || part {
            return false;
        }
        if reserved(token.text) {
            // The role's name, which some servers tell from `PUBLIC`.
            return !token.is("PUBLIC");
        }
        // `ROWS BETWEEN UNBOUNDED …`, not a column between two values.
        if token.is_any(&["ROWS", "RANGE"]) && self.is(at + 1, &["BETWEEN"]) {
            return self.is(at + 2, &["UNBOUNDED", "CURRENT"]);
        }
        IN_CONTEXT.iter().any(|(word, before, after)| {
            token.is(word)
                && (before.is_empty() || self.follows(at, before))
                && (after.is_empty() || self.is(at + 1, after))
        })
    }

    /// Puts in capitals the words of [`IN_PLACE`] in a range where they can't
    /// be names.
    fn capitals(&mut self, range: Range<usize>) {
        for at in range {
            if self.is(at, IN_PLACE) {
                self.texts[at].make_ascii_uppercase();
            }
        }
    }

    /// Whether the token at `at` is a sign of what follows it, not an
    /// operation between two values.
    fn sign(&self, at: usize) -> bool {
        if !self.symbol(at, "-") && !self.symbol(at, "+") {
            return self.symbol(at, "~");
        }
        let Some(before) = at.checked_sub(1).map(|at| &self.tokens[at]) else {
            return true;
        };
        #[rustfmt::skip]
        let values = &[
            "END", "NULL", "CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP", "CURRENT_USER",
            "SESSION_USER", "SYSTEM_USER", "USER", "IDENTITYCOL",
        ];
        match before.kind {
            Kind::Word => reserved(before.text) && !before.is_any(values),
            Kind::Symbol => operator(before) || before.symbol("(") || before.symbol(","),
            _ => false,
        }
    }

    /// What goes before a token in the middle of a line.
    fn gap(&self, at: usize) -> Gap {
        let Some(previous) = at.checked_sub(1).map(|at| &self.tokens[at]) else {
            return Gap::Glue;
        };
        let token = &self.tokens[at];
        // As the script has it.
        let kept = match previous.end() == token.start {
            true => Gap::Glue,
            false => Gap::Space,
        };
        if [",", ";", ")"].iter().any(|symbol| token.symbol(symbol)) || previous.symbol("(") {
            return Gap::Glue;
        }
        // Dots, colons and what isn't T-SQL's.
        let unknown = |token: &Token| {
            token.kind == Kind::Symbol && !operator(token) && !"(),;".contains(token.text)
        };
        if unknown(token) || unknown(previous) {
            return kept;
        }
        if operator(previous) {
            // `- -1` without its space is a comment.
            return match self.sign(at - 1) && previous.text != token.text {
                true => Gap::Glue,
                false => Gap::Space,
            };
        }
        if previous.symbol(",") || previous.symbol(")") || operator(token) {
            return Gap::Space;
        }
        if token.symbol("(") {
            #[rustfmt::skip]
            let function = &[
                "COALESCE", "CONTAINS", "CONTAINSTABLE", "CONVERT", "FREETEXT", "FREETEXTTABLE",
                "IDENTITY", "LEFT", "NULLIF", "OPENDATASOURCE", "OPENQUERY", "OPENROWSET",
                "OPENXML", "RAISERROR", "RIGHT", "TRY_CONVERT", "UPDATE",
            ];
            if previous.is_any(function) {
                return Gap::Glue;
            }
            let word = previous.kind == Kind::Word && reserved(previous.text);
            let mut name = at - 1;
            while name >= 2 && self.symbol(name - 1, ".") {
                name -= 2;
            }
            let filled = self.follows(name, &["INTO", "INSERT", "TABLE"]);
            return match word || filled || previous.is_any(&["APPLY", "USING"]) {
                true => Gap::Space,
                false => kept,
            };
        }
        Gap::Space
    }

    /// How long `from..to` is in one line; the longest when a comment breaks it.
    fn width(&self, from: usize, to: usize) -> usize {
        if from >= to {
            return 0;
        }
        let ((start, _), (end, breaks)) = (self.widths[from], self.widths[to]);
        match breaks > self.widths[from + 1].1 {
            true => usize::MAX,
            false => end - start,
        }
    }

    /// The tokens of `from..to` outside its parentheses and `CASE`s, with the
    /// ones that open them.
    fn outside(&self, from: usize, to: usize) -> Vec<usize> {
        let mut found = Vec::new();
        let mut at = from;
        while at < to {
            found.push(at);
            at = self.ends[at].filter(|&end| end < to).unwrap_or(at) + 1;
        }
        found
    }

    fn break_at(&mut self, at: usize, depth: usize) {
        self.gaps[at] = Gap::Line(depth);
    }

    fn statements(&mut self) {
        let mut starts = statement_starts(&self.tokens);
        let outside = self.outside(0, self.tokens.len());
        starts.retain(|start| outside.binary_search(start).is_ok());
        // `;WITH` and `;THROW` keep the mark they carry in front.
        for start in &mut starts {
            if *start > 0
                && self.symbol(*start - 1, ";")
                && self.newlines[*start - 1] > 0
                && self.is(*start, &["WITH", "THROW"])
            {
                *start -= 1;
            }
        }
        starts.dedup();

        let mut frames: Vec<Frame> = Vec::new();
        // The depth of the `IF`, `ELSE` or `WHILE` whose body comes next.
        let mut body = None;
        for (turn, &start) in starts.iter().enumerate() {
            let end = starts.get(turn + 1).copied().unwrap_or(self.tokens.len());
            let marked = self.symbol(start, ";") && end > start + 1;
            let head = start + usize::from(marked);
            if self.symbol(head, ";") && start > 0 {
                continue;
            }
            #[rustfmt::skip]
            let conversation = &[
                "CONVERSATION", "DIALOG", "DISTRIBUTED", "TRAN", "TRANSACTION",
            ];
            let block = !self.is(head + 1, conversation);
            let mut same_line = false;
            let depth = if self.is(head, &["END"]) && block {
                body = None;
                loop {
                    match frames.pop() {
                        Some(Frame::Block(depth)) => break depth,
                        Some(Frame::If(..)) => {}
                        None => break 0,
                    }
                }
            } else if self.is(head, &["ELSE"]) {
                while let Some(Frame::If(_, true)) = frames.last() {
                    frames.pop();
                }
                let depth = match frames.last_mut() {
                    Some(Frame::If(depth, read)) => {
                        *read = true;
                        *depth
                    }
                    Some(Frame::Block(depth)) => *depth + 1,
                    None => 0,
                };
                body = Some(depth);
                depth
            } else {
                let begins = self.is(head, &["BEGIN"]) && block;
                same_line = self.is(head, &["IF"]) && self.follows(start, &["ELSE"]);
                let depth = match body.take() {
                    Some(depth) if begins || same_line => depth,
                    Some(depth) => depth + 1,
                    None => {
                        while let Some(Frame::If(..)) = frames.last() {
                            frames.pop();
                        }
                        match frames.last() {
                            Some(Frame::Block(depth)) => depth + 1,
                            _ => 0,
                        }
                    }
                };
                if begins {
                    frames.push(Frame::Block(depth));
                } else if self.is(head, &["IF"]) {
                    frames.push(Frame::If(depth, false));
                }
                if self.is(head, &["IF", "WHILE"]) {
                    body = Some(depth);
                }
                depth
            };
            if self.is(head, &["BEGIN", "END"]) {
                self.capitals(head + 1..end.min(head + 2));
            }
            if !same_line {
                self.break_at(start, depth);
                self.first[start] = true;
            }
            if marked {
                self.gaps[head] = Gap::Glue;
            }
            self.line = depth;
            let ended = self.symbol(end - 1, ";");
            self.statement(head, end - usize::from(ended), depth);
        }
    }

    fn statement(&mut self, head: usize, end: usize, depth: usize) {
        #[rustfmt::skip]
        let queries = &[
            "SELECT", "INSERT", "DELETE", "MERGE", "FROM", "WHERE", "GROUP", "HAVING", "ORDER",
            "UNION", "EXCEPT", "INTERSECT", "JOIN", "INNER", "LEFT", "RIGHT", "FULL", "CROSS",
            "OUTER", "VALUES",
        ];
        let query = self.is(head, queries)
            || self.is(head, &["UPDATE"]) && !self.is(head + 1, &["STATISTICS"])
            || self.is(head, &["WITH"]) && names_a_query(&self.tokens, head);
        if query {
            return self.clauses(head, end, depth);
        }
        if self.is(head, &["CREATE", "ALTER"]) {
            self.definition(head, end, depth);
        } else if self.is(head, &["THROW"]) {
            self.capitals(head..head + 1);
        } else if self.is(head, &["IF", "WHILE"]) {
            if self.width(head, end) > LONG {
                self.conditions(head, end, depth + 1);
            }
        } else if self.is(head, &["DECLARE", "EXEC", "EXECUTE"]) {
            // A cursor's query.
            let query = self
                .outside(head, end)
                .into_iter()
                .find(|&at| self.is(at, &["SELECT"]));
            if let Some(query) = query {
                self.walk(head, query);
                self.break_at(query, depth);
                return self.clauses(query, end, depth);
            }
            if self.width(head, end) > LONG {
                self.commas(head, end, depth + 1);
            }
        }
        self.walk(head, end);
    }

    /// `CREATE` and `ALTER`: the header of what has a body, a table's columns.
    fn definition(&mut self, head: usize, end: usize, depth: usize) {
        let kind = head + if self.is(head + 1, &["OR"]) { 3 } else { 1 };
        let outside = self.outside(head, end);
        if self.is(kind, &["TABLE"]) && self.is(head, &["CREATE"]) {
            let columns = outside.iter().find(|&&at| self.symbol(at, "("));
            if let Some(&columns) = columns {
                self.broken[columns] = Some(Broken::List);
            }
        }
        if !self.is(kind, &["PROC", "PROCEDURE", "FUNCTION", "TRIGGER", "VIEW"]) {
            return;
        }
        let mut parameters = None;
        let mut options = None;
        for at in outside {
            let ends = at + 1 == end && self.is(at, &["AS"]);
            let returns = self.is(kind, &["FUNCTION"]) && self.is(at, &["RETURNS"]);
            let fires = self.is(kind, &["TRIGGER"]) && self.is(at, &["AFTER", "INSTEAD", "FOR"]);
            if returns {
                self.capitals(at..at + 1);
            }
            if ends || returns || fires || self.is(at, &["WITH"]) {
                self.break_at(at, depth);
                options.get_or_insert(at);
            } else if parameters.is_none()
                && self.is(kind, &["PROC", "PROCEDURE"])
                && self.tokens[at].text.starts_with('@')
            {
                self.break_at(at, depth + 1);
                parameters = Some(at);
            } else if self.symbol(at, "(")
                && self.ends[at].is_some_and(|c| self.width(at, c) > SHORT)
            {
                self.broken[at] = Some(Broken::List);
            }
        }
        if let Some(parameters) = parameters {
            self.commas(parameters, options.unwrap_or(end), depth + 1);
        }
    }

    /// A line for each part of a query or a statement that writes.
    fn clauses(&mut self, from: usize, to: usize, depth: usize) {
        if self.stays_in_line(from, to) {
            return;
        }
        let mut starts = vec![from];
        let mut verb = from;
        for at in self.outside(from, to) {
            let last = starts[starts.len() - 1];
            if at > last && self.starts_clause(at, last, &mut verb) {
                let mut start = at;
                #[rustfmt::skip]
                let kinds = &[
                    "INNER", "LEFT", "RIGHT", "FULL", "OUTER", "CROSS", "LOOP", "HASH", "MERGE",
                    "REMOTE",
                ];
                if self.is(at, &["JOIN", "APPLY"]) {
                    while start > last && self.follows(start, kinds) {
                        start -= 1;
                    }
                }
                if self.is(at, &["OUTPUT", "USING"]) {
                    self.capitals(at..at + 1);
                }
                if start > last {
                    self.break_at(start, depth);
                    starts.push(start);
                }
            }
        }
        starts.push(to);
        for pair in starts.windows(2) {
            self.clause(pair[0], pair[1], depth);
            self.walk(pair[0], pair[1]);
        }
    }

    /// Whether the word at `at` starts a clause. `last` starts the one before
    /// it, and `verb` is the statement's own: what some words mean depends on
    /// it.
    fn starts_clause(&self, at: usize, last: usize, verb: &mut usize) -> bool {
        let token = &self.tokens[at];
        let verbs = &["INSERT", "UPDATE", "DELETE", "MERGE"];
        if token.kind != Kind::Word || self.symbol(at - 1, ".") || self.symbol(at + 1, ".") {
            return false;
        }
        if token.is("SELECT") || token.is_any(verbs) && self.is(*verb, &["WITH"]) {
            *verb = at;
            return true;
        }
        let writes = self.is(*verb, verbs);
        let merges = self.is(*verb, &["MERGE"]);
        let listed = self.symbol(at - 1, ",") || self.symbol(at + 1, ",");
        match token.text.to_ascii_uppercase().as_str() {
            "WHERE" | "HAVING" | "UNION" | "EXCEPT" | "INTERSECT" | "PIVOT" | "UNPIVOT" => true,
            "FROM" => !self.follows(at, &["DELETE", "DISTINCT"]),
            "GROUP" | "ORDER" => self.is(at + 1, &["BY"]),
            "JOIN" => true,
            "APPLY" => self.follows(at, &["CROSS", "OUTER"]),
            "INTO" => self.is(*verb, &["SELECT"]),
            "OPTION" => self.symbol(at + 1, "("),
            "FOR" => self.is(at + 1, &["XML", "JSON", "BROWSE"]),
            "VALUES" => !merges && !self.follows(at, &["DEFAULT"]),
            "SET" => self.is(*verb, &["UPDATE"]),
            "WHEN" => merges,
            "USING" => merges && self.is(last, &["MERGE"]),
            "OUTPUT" => writes && self.is(at + 1, &["INSERTED", "DELETED", "$ACTION"]),
            "OFFSET" => {
                let sorts = operator(&self.tokens[at - 1]) || self.follows(at, &["BY"]);
                self.is(last, &["ORDER"]) && !listed && !sorts
            }
            _ => false,
        }
    }

    /// The lines inside a clause.
    fn clause(&mut self, from: usize, to: usize, depth: usize) {
        if self.is(from, &["WITH"]) {
            for at in self.outside(from, to) {
                if self.symbol(at, "(") && self.follows(at, &["AS"]) {
                    self.broken[at] = Some(Broken::Query);
                }
            }
            self.commas(from, to, depth);
        } else if self.is(from, &["SELECT"]) {
            let mut list = from + 1;
            while self.is(list, &["ALL", "DISTINCT", "TOP", "PERCENT"]) {
                list += if self.is(list, &["TOP"]) { 2 } else { 1 };
                list = self
                    .ends
                    .get(list - 1)
                    .copied()
                    .flatten()
                    .map_or(list, |close| close + 1);
            }
            if self.is(list, &["WITH"]) && self.is(list + 1, &["TIES"]) {
                self.capitals(list..list + 2);
                list += 2;
            }
            self.list(list, to, depth + 1);
        } else if self.is(from, &["SET"]) {
            self.list(from + 1, to, depth + 1);
        } else if self.is(from, &["VALUES"]) {
            if self
                .outside(from, to)
                .iter()
                .any(|&at| self.symbol(at, ","))
            {
                self.list(from + 1, to, depth + 1);
            }
        } else if self.is(from, &["GROUP", "ORDER"]) {
            if self.width(from, to) > LONG {
                self.list(from + 2, to, depth + 1);
            }
        } else if self.is(from, &["OFFSET"]) {
            self.capitals(from..to);
        } else if self.is(from, &["FOR"]) {
            self.capitals(from + 1..to.min(from + 3));
        } else if self.is(from, &["WHEN"]) {
            // `NOT MATCHED BY TARGET`.
            let words = &["NOT", "MATCHED", "BY", "TARGET", "SOURCE"];
            let condition = (from + 1..to).find(|&at| !self.is(at, words));
            self.capitals(from + 1..condition.unwrap_or(to));
            let mut action = to;
            for at in self.outside(from, to) {
                if self.follows(at, &["THEN"]) {
                    self.break_at(at, depth + 1);
                    action = at;
                } else if at > action && self.is(at, &["VALUES"]) {
                    self.break_at(at, depth + 1);
                } else if at == action + 1 && self.is(at, &["SET"]) {
                    let several = |&at: &usize| self.symbol(at, ",");
                    if self.outside(at, to).iter().any(several) {
                        self.list(at + 1, to, depth + 2);
                    }
                }
            }
        } else if self.is(from, &["INSERT"]) {
            for at in self.outside(from, to) {
                if self.symbol(at, "(") && self.ends[at].is_some_and(|c| self.width(at, c) > LONG) {
                    self.broken[at] = Some(Broken::List);
                }
            }
        } else if !self.is(from, &["OUTPUT", "UPDATE", "DELETE", "MERGE", "INTO"]) {
            self.conditions(from, to, depth + 1);
        }
    }

    /// A `SELECT` of one thing with, at most, a table and a condition.
    fn stays_in_line(&self, from: usize, to: usize) -> bool {
        #[rustfmt::skip]
        let more = &[
            "APPLY", "EXCEPT", "FOR", "GROUP", "HAVING", "INTERSECT", "INTO", "JOIN", "OPTION",
            "ORDER", "PIVOT", "UNION", "UNPIVOT",
        ];
        self.is(from, &["SELECT"])
            && self.width(from, to) <= SHORT
            && !(from + 1..to).any(|at| self.is(at, &["SELECT"]))
            && self.joined_conditions(from, to).is_empty()
            && !self
                .outside(from, to)
                .iter()
                .any(|&at| self.symbol(at, ",") || self.is(at, more))
    }

    /// A line for each thing in a list, unless it's a short one alone.
    fn list(&mut self, from: usize, to: usize, depth: usize) {
        let alone = !self
            .outside(from, to)
            .iter()
            .any(|&at| self.symbol(at, ","));
        if from < to && !(alone && self.width(from, to) <= SHORT) {
            self.break_at(from, depth);
            self.commas(from, to, depth);
        }
    }

    /// A line after each comma; before it when a `--` comment is in the way.
    fn commas(&mut self, from: usize, to: usize, depth: usize) {
        for at in self.outside(from, to) {
            if !self.symbol(at, ",") || at == from || at + 1 >= to {
                continue;
            }
            if self.notes[at - 1].ends_line() || self.notes[at].starts_line() {
                self.break_at(at, depth);
            } else {
                self.break_at(at + 1, depth);
            }
        }
    }

    /// The `AND`s and `OR`s of `from..to`, without a `BETWEEN`'s.
    fn joined_conditions(&self, from: usize, to: usize) -> Vec<usize> {
        let mut between = false;
        let mut found = self.outside(from, to);
        found.retain(|&at| {
            between |= self.is(at, &["BETWEEN"]);
            let and = self.is(at, &["AND"]);
            and && !std::mem::take(&mut between) || self.is(at, &["OR"])
        });
        found
    }

    fn conditions(&mut self, from: usize, to: usize, depth: usize) {
        for at in self.joined_conditions(from, to) {
            self.break_at(at, depth);
        }
    }

    /// The parentheses and `CASE`s of `from..to`, once its lines are known.
    fn walk(&mut self, from: usize, to: usize) {
        for at in self.outside(from, to) {
            if let Gap::Line(depth) = self.gaps[at] {
                self.line = depth;
            }
            let Some(close) = self.ends[at].filter(|&close| close < to) else {
                continue;
            };
            let line = self.line;
            if self.symbol(at, "(") {
                self.parenthesis(at, close, line);
            } else {
                self.case(at, close, line);
            }
            self.line = line;
        }
    }

    fn parenthesis(&mut self, open: usize, close: usize, line: usize) {
        let from = open + 1;
        if from == close {
            return;
        }
        let query = self.is(from, &["SELECT"])
            || self.is(from, &["WITH"]) && names_a_query(&self.tokens, from);
        let mut broken = self.broken[open];
        if broken.is_none() && self.follows(open, &["TABLE"]) {
            broken = Some(Broken::List);
        }
        if query {
            if broken.is_none() && self.stays_in_line(from, close) {
                return;
            }
            self.break_at(from, line + 1);
            self.line = line + 1;
            self.clauses(from, close, line + 1);
            return self.break_at(close, line);
        }
        if broken == Some(Broken::List) {
            self.break_at(from, line + 1);
            self.commas(from, close, line + 1);
            self.break_at(close, line);
        } else if self.width(open, close) > SHORT && !self.joined_conditions(from, close).is_empty()
        {
            self.break_at(from, line + 1);
            self.conditions(from, close, line + 1);
            self.break_at(close, line);
        }
        self.walk(from, close);
    }

    fn case(&mut self, case: usize, end: usize, line: usize) {
        if self.width(case, end + 1) > SHORT_CASE {
            for at in self.outside(case + 1, end) {
                if self.is(at, &["WHEN", "ELSE"]) {
                    self.break_at(at, line + 1);
                }
            }
            self.break_at(end, line);
        }
        self.walk(case + 1, end);
    }

    pub(super) fn write(&self, writer: &Writer, out: &mut String) {
        let mut line = 0;
        // After a comment that nothing can follow in its line.
        let mut ended = false;
        for (at, text) in self.texts.iter().enumerate() {
            let notes = &self.notes[at];
            let (depth, mut breaks) = match self.gaps[at] {
                Gap::Line(depth) => {
                    line = depth;
                    (depth, true)
                }
                _ if self.symbol(at, ";") => (line, false),
                _ => (line + 1, false),
            };
            let closes = at > 0 && breaks && (self.symbol(at, ")") || self.is(at, &["END"]));
            let mut commented = false;
            for comment in &notes.before {
                if breaks || ended || comment.alone {
                    let depth = depth + usize::from(closes);
                    writer.line(depth, self.first[at] && comment.blank, out);
                } else {
                    out.push(' ');
                }
                out.push_str(comment.text);
                ended = comment.alone || comment.text.starts_with("--");
                (breaks, commented) = (false, true);
            }
            if breaks || ended {
                writer.line(depth, self.first[at] && self.newlines[at] > 1, out);
            } else if self.gaps[at] == Gap::Space || commented && self.gaps[at] != Gap::Glue {
                out.push(' ');
            }
            out.push_str(text);
            for comment in &notes.after {
                out.push(' ');
                out.push_str(comment);
            }
            ended = notes.ends_line();
        }
        for comment in &self.last {
            writer.line(0, comment.blank, out);
            out.push_str(comment.text);
        }
    }
}
