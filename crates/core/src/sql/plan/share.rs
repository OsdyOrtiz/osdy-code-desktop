//! A plan as text for the assistant, and the script's values that text carries.

use std::collections::HashSet;
use std::fmt::Write;

use super::{Detail, Operator, Statement, Warning, cut, is_comparison, one_line};
use crate::sql::library::masked;
use crate::sql::tokens::{Kind, Token, tokens};

/// The steps that are written, the costliest ones.
const MAX_STEPS: usize = 100;
const MAX_STATEMENT: usize = 4_000;
const MAX_PART: usize = 400;

/// What the assistant would get of a statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    pub text: String,
    /// Every value of the script that `text` carries, each one once. The
    /// length of a type and the style of a `CONVERT` are not counted.
    pub literals: Vec<Literal>,
}

/// A value and where it is: `f.Vence <` and `'2026-12-01'`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Literal {
    pub context: String,
    pub value: String,
}

#[derive(Default)]
struct Writer {
    text: String,
    literals: Vec<Literal>,
    /// The values already listed, `0` and `0.00` being the same.
    seen: HashSet<String>,
}

impl Writer {
    /// Anything that comes from the script goes through here, so the list
    /// can't lack a value the text has.
    fn sql(&mut self, sql: &str, most: usize) {
        // Before it is cut, which could leave out what announces one.
        let sql = cut(&masked(sql).0, most);
        let found = literals(&sql);
        let fresh: Vec<_> = found
            .into_iter()
            .filter(|l| !self.seen.contains(&same(&l.value)))
            .collect();
        self.seen.extend(fresh.iter().map(|l| same(&l.value)));
        let mut once = HashSet::new();
        self.literals
            .extend(fresh.into_iter().filter(|l| once.insert(l.clone())));
        self.text.push_str(&sql);
    }

    fn plain(&mut self, text: std::fmt::Arguments) {
        let _ = self.text.write_fmt(text);
    }

    fn step(&mut self, at: usize, step: &Operator, actual: bool) {
        self.plain(format_args!("\n#{at} {}", step.technical()));
        if let Some(object) = &step.object {
            self.plain(format_args!(" on {}", object.table()));
            if let Some(index) = &object.index {
                self.plain(format_args!(" (index {index})"));
            }
        }
        if let Some(parent) = step.parent {
            self.plain(format_args!(", feeds #{parent}"));
        }
        self.plain(format_args!(
            ": {:.0}% of the cost, {:.0} rows expected",
            step.share * 100.0,
            step.estimated_rows
        ));
        match &step.actual {
            Some(ran) => {
                self.plain(format_args!(", {} rows out", ran.rows));
                if let Some(read) = ran.rows_read {
                    self.plain(format_args!(", {read} rows read"));
                }
                if let Some(ms) = ran.elapsed_ms {
                    self.plain(format_args!(", {ms} ms of its own"));
                }
            }
            None if actual => {}
            None => {
                if let Some(read) = step.estimated_rows_read {
                    self.plain(format_args!(", {read:.0} rows read"));
                }
            }
        }
        for (detail, sql) in &step.details {
            self.plain(format_args!("\n  {}: ", detail.label()));
            self.sql(sql, MAX_PART);
        }
        if !step.columns.is_empty() {
            self.plain(format_args!("\n  {}: ", Detail::COLUMNS));
            self.sql(&step.columns.join(", "), MAX_PART);
        }
        for warning in &step.warnings {
            self.plain(format_args!("\n  Warning: "));
            match warning {
                Warning::Spill { level, pages, .. } => {
                    self.plain(format_args!("ran out of memory and wrote to tempdb"));
                    if let Some(level) = level {
                        self.plain(format_args!(", spill level {level}"));
                    }
                    if let Some(pages) = pages {
                        self.plain(format_args!(", {pages} pages"));
                    }
                }
                Warning::NoJoinPredicate => self.plain(format_args!("no join predicate")),
                Warning::Conversion { seek, expression } => {
                    let harm = if *seek {
                        "an index seek"
                    } else {
                        "the row estimates"
                    };
                    self.plain(format_args!("a type conversion may harm {harm}: "));
                    self.sql(expression, MAX_PART);
                }
                Warning::NoStatistics(columns) => {
                    self.plain(format_args!("no statistics on "));
                    self.sql(&columns.join(", "), MAX_PART);
                }
                Warning::MemoryGrant {
                    kind,
                    granted_kb,
                    used_kb,
                } => self.plain(format_args!(
                    "memory grant, {kind}: {granted_kb} KB granted, {used_kb} KB used"
                )),
                Warning::Other(name) => self.plain(format_args!("{name}")),
            }
        }
    }
}

impl Statement {
    /// The plan in a few lines, in English, for the assistant: the statement
    /// without its comments, the parameters, the steps and the indexes the
    /// server suggests. No rows, and no server, login or database name.
    pub fn to_share(&self) -> Share {
        let mut out = Writer::default();
        out.plain(format_args!(
            "{}",
            if self.actual {
                "Actual plan: the statement ran"
            } else {
                "Estimated plan: nothing ran"
            }
        ));
        if let Some(ms) = self.elapsed_ms {
            out.plain(format_args!(", {ms} ms"));
        }
        out.plain(format_args!(
            ". SQL Server's estimated cost: {:.4}, {:.0}% of the script.\n\n",
            self.cost,
            self.share * 100.0
        ));
        out.sql(&one_line(&self.text), MAX_STATEMENT);
        out.plain(format_args!("\n"));
        for parameter in &self.parameters {
            for (value, when) in [
                (&parameter.runtime, "ran with"),
                (&parameter.compiled, "compiled for"),
            ] {
                if let Some(value) = value {
                    out.plain(format_args!("\nParameter {when}: "));
                    out.sql(&format!("{} = {value}", parameter.name), MAX_PART);
                }
            }
        }
        out.plain(format_args!(
            "\nSteps (rows flow from each one to the one it feeds):"
        ));
        let mut steps: Vec<_> = (1..self.operators.len()).collect();
        steps.sort_by(|a, b| self.operators[*b].cost.total_cmp(&self.operators[*a].cost));
        let left = steps.len().saturating_sub(MAX_STEPS - 1);
        steps.truncate(MAX_STEPS - 1);
        steps.push(0);
        steps.sort_unstable();
        for at in steps {
            out.step(at, &self.operators[at], self.actual);
        }
        if left > 0 {
            out.plain(format_args!("\n{left} cheaper steps left out."));
        }
        for index in self.missing_indexes.iter().take(5) {
            out.plain(format_args!(
                "\n\nIndex suggested by SQL Server, {:.0}% less cost by its own estimate:\n{}",
                index.impact,
                index.script(&index.database)
            ));
        }
        Share {
            text: out.text,
            literals: out.literals,
        }
    }
}

/// What makes two spellings the same value.
fn same(value: &str) -> String {
    value
        .parse::<f64>()
        .map_or_else(|_| value.to_owned(), |number| number.to_string())
}

/// The types whose parentheses hold a length.
const SIZED: &[&str] = &[
    "char",
    "varchar",
    "nchar",
    "nvarchar",
    "binary",
    "varbinary",
    "decimal",
    "numeric",
    "float",
    "time",
    "datetime2",
    "datetimeoffset",
];
const CONVERTS: &[&str] = &["CONVERT", "TRY_CONVERT", "CONVERT_IMPLICIT"];

fn literals(sql: &str) -> Vec<Literal> {
    let tokens = tokens(sql);
    let mut found: Vec<Literal> = Vec::new();
    // The open parentheses: the word before each and the commas so far.
    let mut open: Vec<(Option<usize>, usize)> = Vec::new();
    // The last token that says what a value is for.
    let mut anchor: Option<usize> = None;
    let mut at = 0;
    while at < tokens.len() {
        let token = tokens[at];
        let digits = |t: &Token| {
            t.kind == Kind::Word
                && t.text
                    .trim_start_matches('$')
                    .starts_with(|c: char| c.is_ascii_digit())
        };
        let mut end = at + 1;
        let text =
            token.kind == Kind::Text || (token.kind == Kind::Quoted && token.text.starts_with('"'));
        let number = digits(&token);
        if number {
            // `800.00` is three tokens, `1.` two.
            while end < tokens.len()
                && tokens[end].start == tokens[end - 1].end()
                && (tokens[end].symbol(".")
                    || (tokens[end - 1].symbol(".") && digits(&tokens[end])))
            {
                end += 1;
            }
        }
        if text || number {
            let within = open
                .last()
                .and_then(|(word, commas)| Some((tokens[(*word)?], *commas)));
            let measure = number
                && within.is_some_and(|(word, commas)| {
                    word.is_any(SIZED) || (word.is_any(CONVERTS) && commas > 1)
                });
            if !measure {
                let negative = number
                    && at > 0
                    && tokens[at - 1].symbol("-")
                    && !(at > 1
                        && (tokens[at - 2].symbol(")") || (tokens[at - 2].kind != Kind::Symbol)));
                let start = if negative {
                    tokens[at - 1].start
                } else {
                    token.start
                };
                let both = anchor.is_some_and(|a| tokens[a].is("AND"));
                let context = match found.last() {
                    Some(last) if both && last.context.ends_with("BETWEEN") => last.context.clone(),
                    _ => anchor.map_or_else(String::new, |anchor| context(sql, &tokens, anchor)),
                };
                found.push(Literal {
                    context,
                    value: sql[start..tokens[end - 1].end()].to_owned(),
                });
            }
        } else if token.symbol("(") {
            open.push((
                at.checked_sub(1)
                    .filter(|at| tokens[*at].kind == Kind::Word),
                0,
            ));
        } else if token.symbol(")") {
            open.pop();
        } else if token.symbol(",") {
            match open.last_mut() {
                Some((_, commas)) => *commas += 1,
                None => anchor = None,
            }
        } else if !(token.symbol("-")
            || token.symbol("+")
            || (token.is("N")
                && tokens
                    .get(end)
                    .is_some_and(|t| t.start == token.end() && t.kind == Kind::Text)))
        {
            anchor = Some(at);
        }
        at = end;
    }
    found
}

/// `f.Vence <`, `x IN`, `TOP`: what stands before a value.
fn context(sql: &str, tokens: &[Token], anchor: usize) -> String {
    let word = tokens[anchor].is_any(&["LIKE", "IN", "BETWEEN"]);
    if !word && !is_comparison(&tokens[anchor]) {
        let token = tokens[anchor];
        return if token.kind == Kind::Word {
            token.text.to_owned()
        } else {
            String::new()
        };
    }
    let mut operator = anchor;
    while operator > 0
        && (tokens[operator - 1].is("NOT") || (!word && is_comparison(&tokens[operator - 1])))
    {
        operator -= 1;
    }
    let named = |at: usize| matches!(tokens[at].kind, Kind::Word | Kind::Quoted);
    let mut name = operator;
    while name > 0
        && (named(name - 1) && (name == operator || tokens[name].symbol("."))
            || (tokens[name - 1].symbol(".") && name < operator && named(name)))
    {
        name -= 1;
    }
    let said = &sql[tokens[operator].start..tokens[anchor].end()];
    if name == operator {
        return said.to_owned();
    }
    format!(
        "{} {said}",
        &sql[tokens[name].start..tokens[operator - 1].end()]
    )
}
