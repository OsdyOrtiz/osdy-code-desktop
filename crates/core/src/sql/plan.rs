//! An execution plan: from the server's XML to what the Plan tab shows.
//!
//! [`Plan::parse`] takes the documents of a run (one for an estimated plan, one
//! per statement for an actual one). Every text here is data: the sentences
//! are the app's, which translates [`Operator::name`], [`Operator::about`] and
//! [`Detail::label`] with its `t()` ([`phrases`] lists them).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;

use roxmltree::{Document, Node, ParsingOptions};

use super::tokens::{self, Token, tokens};
use super::{ident, qualified};

mod share;
#[cfg(test)]
mod tests;
mod words;

pub use share::{Literal, Share};
pub use words::{Kind, phrases};

/// The most XML that is read, in all: past it a plan can't be looked at.
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_NODES: u32 = 1_000_000;
/// The longest condition that is kept: a list of thousands of values isn't read.
const MAX_TEXT: usize = 2_000;
/// The longest expression that takes the place of its `Expr1002`.
const MAX_EXPRESSION: usize = 300;
/// The arrows' thickness is measured against at least these many rows, so a
/// small plan has thin ones.
const THICK_ROWS: f64 = 20_000.0;
/// How many times more rows than expected make an estimate a miss.
const MISS: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// It isn't a plan, or it came cut.
    NotAPlan,
    /// More than this app reads.
    TooBig,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Those with a plan; a `DECLARE` or an `IF` has none.
    pub statements: Vec<Statement>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    /// As the server gives it: it may start with the `;` and the comments
    /// after the previous one.
    pub text: String,
    /// The optimizer's estimate, in its own unit.
    pub cost: f64,
    /// Its part of the script's cost, 0 to 1.
    pub share: f64,
    /// Whether it ran.
    pub actual: bool,
    pub elapsed_ms: Option<u64>,
    /// The first is the result; each one comes before those that feed it.
    pub operators: Vec<Operator>,
    /// The costliest operator.
    pub top: usize,
    /// The one with the most impact first.
    pub missing_indexes: Vec<MissingIndex>,
    pub parameters: Vec<Parameter>,
    /// The tables whose statistics the plan relied on.
    pub statistics: Vec<TableStatistics>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Operator {
    pub kind: Kind,
    /// SQL Server's names, never translated; see [`Operator::technical`].
    pub physical: String,
    pub logical: String,
    /// In plain words, a `t()` key; `None` for one this app doesn't know.
    pub name: Option<&'static str>,
    /// What it does, a `t()` key.
    pub about: Option<&'static str>,
    pub object: Option<Object>,
    /// Rows out, over all its executions, to compare with the actual ones.
    pub estimated_rows: f64,
    pub estimated_rows_read: Option<f64>,
    pub estimated_executions: f64,
    /// `None` in an estimated plan, or when the server didn't measure it.
    pub actual: Option<Actual>,
    /// Its own cost and its part of the statement's, 0 to 1.
    pub cost: f64,
    pub share: f64,
    /// With all that feeds it.
    pub subtree_cost: f64,
    pub subtree_share: f64,
    /// Disk and processor as the server gives them, for one execution: they
    /// add up to `cost` only when there is one.
    pub io: f64,
    pub cpu: f64,
    pub details: Vec<(Detail, String)>,
    /// The columns that go out.
    pub columns: Vec<String>,
    /// On the result, those of the whole statement.
    pub warnings: Vec<Warning>,
    /// The operator its rows go to: the arrow goes from this one to it.
    pub parent: Option<usize>,
    /// In the server's order.
    pub children: Vec<usize>,
    /// Its place in the diagram: column 0 is the result, at the left; the
    /// costliest path is on row 0. No two share a place.
    pub column: usize,
    pub row: usize,
    /// Which of its parent's arrows is its own, from the top.
    pub slot: usize,
    /// Its arrow's, 0 to 8, from its rows.
    pub thickness: u8,
    /// On the costliest path.
    pub hot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actual {
    /// Over every thread and execution.
    pub rows: u64,
    pub rows_read: Option<u64>,
    /// Of every thread: a parallel operator that runs once counts one in each.
    pub executions: u64,
    /// The threads that worked.
    pub threads: usize,
    /// Its own time, without its children's: the slowest thread's.
    pub elapsed_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Object {
    pub database: String,
    pub schema: String,
    pub name: String,
    pub index: Option<String>,
    pub alias: Option<String>,
}

/// What an operator does with its rows, next to the SQL of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Seek,
    /// After reading them.
    Filter,
    Keep,
    Join,
    /// What is compared besides the join's own columns.
    Residual,
    Group,
    Sort,
    Set,
}

impl Detail {
    /// The heading of [`Operator::columns`].
    pub const COLUMNS: &'static str = "Columns out";

    pub fn label(self) -> &'static str {
        match self {
            Self::Seek => "Seeks by",
            Self::Filter => "Filters after reading",
            Self::Keep => "Keeps only",
            Self::Join => "Joins on",
            Self::Residual => "Also compares",
            Self::Group => "Groups by",
            Self::Sort => "Sorts by",
            Self::Set => "Sets",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Warning {
    /// It ran out of memory and wrote to tempdb.
    Spill {
        level: Option<u64>,
        /// Pages of 8 KB.
        pages: Option<u64>,
        granted_kb: Option<u64>,
    },
    NoJoinPredicate,
    /// A type conversion that gets in the way of an index seek, or else of
    /// the estimates.
    Conversion {
        seek: bool,
        expression: String,
    },
    /// On these columns.
    NoStatistics(Vec<String>),
    MemoryGrant {
        /// The server's words: `Excessive Grant`, `Used More Than Granted`…
        kind: String,
        granted_kb: u64,
        used_kb: u64,
    },
    /// The server's name for one this app doesn't know.
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MissingIndex {
    /// How much less it would cost, in %, by the server's own estimate.
    pub impact: f64,
    pub database: String,
    pub schema: String,
    pub table: String,
    pub keys: Vec<String>,
    pub include: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    /// The value the plan was made for, and the one it ran with.
    pub compiled: Option<String>,
    pub runtime: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableStatistics {
    pub database: String,
    pub schema: String,
    pub table: String,
    /// When the oldest one was last updated, `2026-01-02T10:00:00` in the
    /// server's time.
    pub updated: String,
}

/// The facts of the sentence over the diagram, all of the costliest operator.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary<'a> {
    pub operator: usize,
    pub share: f64,
    pub object: Option<&'a Object>,
    /// The actual rows, or the expected ones in an estimated plan.
    pub rows_read: Option<f64>,
    pub rows_kept: f64,
    pub elapsed_ms: Option<u64>,
    /// The index the server misses on that same table.
    pub missing_index: Option<&'a MissingIndex>,
}

impl Plan {
    pub fn parse(documents: &[impl AsRef<str>]) -> Result<Self, Error> {
        if documents.iter().map(|d| d.as_ref().len()).sum::<usize>() > MAX_BYTES {
            return Err(Error::TooBig);
        }
        let mut statements = Vec::new();
        for document in documents {
            read_document(document.as_ref(), &mut statements)?;
        }
        let mut plan = Self { statements };
        let cost = plan.cost();
        for statement in &mut plan.statements {
            statement.share = part(statement.cost, cost);
        }
        Ok(plan)
    }

    /// Whether it ran.
    pub fn actual(&self) -> bool {
        self.statements.iter().any(|s| s.actual)
    }

    pub fn cost(&self) -> f64 {
        self.statements.iter().map(|s| s.cost).sum()
    }

    /// What the statements took; `None` when the server didn't say.
    pub fn elapsed_ms(&self) -> Option<u64> {
        let each = self.statements.iter().filter_map(|s| s.elapsed_ms);
        each.reduce(u64::saturating_add)
    }

    /// The lines of each statement in `script`, the one that was sent, from 1.
    /// `None` for one that isn't there as it was written: the server replaces
    /// the values of the simplest ones with parameters.
    pub fn lines(&self, script: &str) -> Vec<Option<RangeInclusive<usize>>> {
        let breaks: Vec<_> = script.match_indices('\n').map(|(at, _)| at).collect();
        let line = |at: usize| breaks.partition_point(|b| *b < at) + 1;
        let mut from = 0;
        let mut absent = HashSet::new();
        let each = self.statements.iter().map(|statement| {
            let words = tokens(&statement.text);
            let start = words.iter().find(|t| !t.symbol(";"))?.start;
            let text = statement.text[start..].trim_end();
            if absent.contains(text) {
                return None;
            }
            // From the start again: a loop repeats its statements.
            let ahead = script[from..].find(text).map(|at| from + at);
            let Some(at) = ahead.or_else(|| script.find(text)) else {
                absent.insert(text);
                return None;
            };
            from = at + text.len();
            Some(line(at)..=line(from - 1))
        });
        each.collect()
    }
}

impl Statement {
    /// Its text in one line, without comments.
    pub fn title(&self) -> String {
        one_line(&self.text)
    }

    pub fn summary(&self) -> Summary<'_> {
        let top = &self.operators[self.top];
        let object = top.object.as_ref();
        Summary {
            operator: self.top,
            share: top.share,
            object,
            rows_read: match &top.actual {
                Some(actual) => actual.rows_read.map(|rows| rows as f64),
                None => top.estimated_rows_read,
            },
            rows_kept: top.rows(),
            elapsed_ms: top.actual.as_ref().and_then(|a| a.elapsed_ms),
            missing_index: self.missing_indexes.iter().find(|index| {
                object.is_some_and(|o| {
                    (&o.database, &o.schema, &o.name)
                        == (&index.database, &index.schema, &index.table)
                })
            }),
        }
    }

    /// The operator where the estimates went most wrong, leaving aside those
    /// that only carry on the miss of one that feeds them.
    /// See [`Operator::estimate_miss`].
    pub fn worst_estimate(&self) -> Option<usize> {
        let missed = |at: &usize| self.operators[*at].estimate_miss();
        let begins = |at: &usize| {
            !self.operators[*at]
                .children
                .iter()
                .any(|c| missed(c).is_some())
        };
        let all = (1..self.operators.len()).filter(begins);
        let all = all.filter_map(|at| Some((at, missed(&at)?)));
        all.max_by(|a, b| a.1.total_cmp(&b.1)).map(|(at, _)| at)
    }
}

impl Operator {
    /// SQL Server's name for it: `Hash Match (Inner Join)`, `Index Seek`.
    pub fn technical(&self) -> String {
        if self.logical.is_empty() || self.physical.contains(&self.logical) {
            self.physical.clone()
        } else {
            format!("{} ({})", self.physical, self.logical)
        }
    }

    /// The rows that came out, or those expected when nothing ran.
    pub fn rows(&self) -> f64 {
        self.actual
            .as_ref()
            .map_or(self.estimated_rows, |a| a.rows as f64)
    }

    /// How many times more rows came out than expected, when they are more
    /// than ten times as many, over all its executions. Fewer rows are no
    /// miss: a `TOP` stops what feeds it. Less than one expected row is one.
    pub fn estimate_miss(&self) -> Option<f64> {
        let times = self.actual.as_ref()?.rows as f64 / self.estimated_rows.max(1.0);
        (times > MISS).then_some(times)
    }
}

impl Object {
    /// `dbo.Facturas`, to be read.
    pub fn table(&self) -> String {
        if self.schema.is_empty() {
            self.name.clone()
        } else {
            format!("{}.{}", self.schema, self.name)
        }
    }
}

impl MissingIndex {
    /// `IX_Table_key_key`, with what isn't a letter or a digit left out.
    pub fn name(&self) -> String {
        let parts = std::iter::once(&self.table).chain(&self.keys);
        let parts = parts.map(|part| {
            let words = part.split(|c: char| !(c.is_alphanumeric() || c == '_'));
            words
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join("_")
        });
        let name = format!("IX_{}", parts.collect::<Vec<_>>().join("_"));
        // The longest name SQL Server takes, in UTF-16 units.
        let mut units = 0;
        let fits = name.chars().take_while(|c| {
            units += c.len_utf16();
            units <= 128
        });
        fits.collect()
    }

    /// The `CREATE INDEX`, to run in `database`.
    pub fn script(&self, database: &str) -> String {
        let list = |names: &[String]| {
            let names: Vec<_> = names.iter().map(|name| ident(name)).collect();
            names.join(", ")
        };
        let mut script = format!(
            "CREATE NONCLUSTERED INDEX {}\nON {} ({})",
            ident(&self.name()),
            within(database, &self.database, &self.schema, &self.table),
            list(&self.keys)
        );
        if !self.include.is_empty() {
            script.push_str(&format!("\nINCLUDE ({})", list(&self.include)));
        }
        script + ";"
    }
}

impl TableStatistics {
    /// What updates them, to run in `database`.
    pub fn script(&self, database: &str) -> String {
        let table = within(database, &self.database, &self.schema, &self.table);
        format!("UPDATE STATISTICS {table};")
    }
}

/// A table as it is called from `current`.
fn within(current: &str, database: &str, schema: &str, table: &str) -> String {
    let table = qualified(schema, table);
    if database.is_empty() || database.to_lowercase() == current.to_lowercase() {
        table
    } else {
        format!("{}.{table}", ident(database))
    }
}

fn part(of: f64, all: f64) -> f64 {
    if all > 0.0 {
        (of / all).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

// ---- Reading ----

/// Whether the reader can take it in a bounded time: it compares each
/// attribute with the others of its tag and copies the namespaces of each tag
/// to those inside, so thousands of either, which no plan has, would hang it.
fn readable_xml(xml: &str) -> bool {
    let many = |text: &str, what: &str| text.matches(what).nth(256).is_some();
    !many(xml, "xmlns")
        && !xml
            .split('<')
            .any(|tag| many(tag, "=\"") || many(tag, "='"))
}

fn read_document(xml: &str, statements: &mut Vec<Statement>) -> Result<(), Error> {
    if !readable_xml(xml) {
        return Err(Error::NotAPlan);
    }
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_NODES,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(xml, options).map_err(|err| match err {
        roxmltree::Error::NodesLimitReached => Error::TooBig,
        _ => Error::NotAPlan,
    })?;
    if document.root_element().tag_name().name() != "ShowPlanXML" {
        return Err(Error::NotAPlan);
    }
    for plan in document.descendants().filter(|n| is(*n, "QueryPlan")) {
        // A cursor's plans are three levels inside it, the deepest case.
        let owner = plan.ancestors().skip(1).take(4);
        let owner = owner
            .into_iter()
            .find(|n| n.tag_name().name().starts_with("Stmt"));
        if let (Some(owner), Some(root)) = (owner, child(plan, "RelOp")) {
            statements.push(statement(owner, plan, root));
        }
    }
    Ok(())
}

fn is(node: Node, name: &str) -> bool {
    node.tag_name().name() == name
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| is(*n, name))
}

fn text(node: Node, name: &str) -> String {
    node.attribute(name).unwrap_or_default().to_owned()
}

/// A quantity: never negative, endless or not a number.
fn number(node: Node, name: &str) -> Option<f64> {
    let value: f64 = node.attribute(name)?.parse().ok()?;
    (value >= 0.0).then(|| value.min(1e30))
}

fn count(node: Node, name: &str) -> Option<u64> {
    node.attribute(name)?.parse().ok()
}

fn yes(node: Node, name: &str) -> bool {
    matches!(node.attribute(name), Some("1" | "true"))
}

/// A name without the brackets the server puts around it.
fn bare(name: &str) -> String {
    let inside = name.strip_prefix('[').and_then(|n| n.strip_suffix(']'));
    inside.map_or_else(|| name.to_owned(), |n| n.replace("]]", "]"))
}

fn named(node: Node, attribute: &str) -> String {
    bare(node.attribute(attribute).unwrap_or_default())
}

/// The elements of an operator with their depth under it, and the operators
/// that feed it.
type Parts<'a, 'i> = Vec<(usize, Node<'a, 'i>)>;

fn parts<'a, 'i>(operator: Node<'a, 'i>) -> (Parts<'a, 'i>, Vec<Node<'a, 'i>>) {
    let (mut own, mut feeds) = (Vec::new(), Vec::new());
    let mut left: Vec<_> = operator.children().rev().map(|n| (1, n)).collect();
    while let Some((depth, node)) = left.pop() {
        if is(node, "RelOp") {
            feeds.push(node);
        } else if node.is_element() {
            own.push((depth, node));
            left.extend(node.children().rev().map(|n| (depth + 1, n)));
        }
    }
    (own, feeds)
}

fn statement(owner: Node, plan: Node, root: Node) -> Statement {
    let mut operators = vec![result(owner, plan)];
    let mut pieces = vec![Parts::new()];
    let mut left = vec![(root, 0)];
    while let Some((node, parent)) = left.pop() {
        let (own, feeds) = parts(node);
        let at = operators.len();
        operators[parent].children.push(at);
        operators.push(operator(node, parent, &own));
        pieces.push(own);
        left.extend(feeds.into_iter().rev().map(|feed| (feed, at)));
    }

    // From the leaves up, so that an expression made of others has theirs.
    let mut expressions = HashMap::new();
    for own in pieces.iter().rev() {
        define(own, &mut expressions);
    }
    for (operator, own) in operators.iter_mut().zip(&pieces).skip(1) {
        describe(operator, own, &expressions);
    }
    let warned = child(plan, "Warnings");
    operators[0].warnings = warned.map_or_else(Vec::new, |node| warnings(node, &expressions));

    let elapsed_ms = child(plan, "QueryTimeStats").and_then(|n| count(n, "ElapsedTime"));
    let actual = elapsed_ms.is_some() || operators.iter().any(|o| o.actual.is_some());
    measure(&mut operators, &pieces, elapsed_ms);
    let cost = number(owner, "StatementSubTreeCost").unwrap_or(operators[1].subtree_cost);
    let top = place(&mut operators, cost);
    Statement {
        text: text(owner, "StatementText"),
        cost,
        share: 0.0,
        actual,
        elapsed_ms,
        operators,
        top,
        missing_indexes: missing_indexes(plan),
        parameters: parameters(plan),
        statistics: statistics(plan),
    }
}

fn result(owner: Node, plan: Node) -> Operator {
    let verb = text(owner, "StatementType");
    let changes = ["INSERT", "UPDATE", "DELETE", "MERGE"].contains(&verb.as_str());
    let (kind, name, about) = if changes {
        words::CHANGED
    } else {
        words::RESULT
    };
    let rows = number(owner, "StatementEstRows");
    let rows = rows.or_else(|| number(child(plan, "RelOp")?, "EstimateRows"));
    Operator {
        kind,
        physical: verb,
        logical: String::new(),
        name: Some(name),
        about: Some(about),
        object: None,
        estimated_rows: rows.unwrap_or(0.0),
        estimated_rows_read: None,
        estimated_executions: 1.0,
        actual: None,
        cost: 0.0,
        share: 0.0,
        subtree_cost: 0.0,
        subtree_share: 0.0,
        io: 0.0,
        cpu: 0.0,
        details: Vec::new(),
        columns: Vec::new(),
        warnings: Vec::new(),
        parent: None,
        children: Vec::new(),
        column: 0,
        row: 0,
        slot: 0,
        thickness: 0,
        hot: true,
    }
}

fn operator(node: Node, parent: usize, own: &Parts) -> Operator {
    let at_two = |name: &str| own.iter().find(|(depth, n)| *depth == 2 && is(*n, name));
    let lookup = own
        .iter()
        .any(|(depth, n)| *depth == 1 && yes(*n, "Lookup"));
    let (physical, logical) = if lookup {
        ("Key Lookup".to_owned(), String::new())
    } else {
        (text(node, "PhysicalOp"), text(node, "LogicalOp"))
    };
    let words = words::words(&physical, &logical);
    let amount = |name: &str| number(node, name).unwrap_or(0.0);
    let executions = 1.0 + amount("EstimateRebinds") + amount("EstimateRewinds");
    Operator {
        kind: words.map_or(Kind::Other, |w| w.0),
        name: words.map(|w| w.1),
        about: words.map(|w| w.2),
        physical,
        logical,
        object: at_two("Object").map(|(_, n)| Object {
            database: named(*n, "Database"),
            schema: named(*n, "Schema"),
            name: named(*n, "Table"),
            index: n.attribute("Index").map(bare),
            alias: n.attribute("Alias").map(bare),
        }),
        estimated_rows: amount("EstimateRows") * executions,
        estimated_rows_read: number(node, "EstimatedRowsRead").map(|rows| rows * executions),
        estimated_executions: executions,
        actual: ran(own),
        cost: 0.0,
        share: 0.0,
        subtree_cost: amount("EstimatedTotalSubtreeCost"),
        subtree_share: 0.0,
        io: amount("EstimateIO"),
        cpu: amount("EstimateCPU"),
        details: Vec::new(),
        columns: Vec::new(),
        warnings: Vec::new(),
        parent: Some(parent),
        children: Vec::new(),
        column: 0,
        row: 0,
        slot: 0,
        thickness: 0,
        hot: false,
    }
}

// ---- What ran ----

fn counters<'s, 'a, 'i>(own: &'s Parts<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> + 's {
    let threads = own
        .iter()
        .filter(|(_, n)| is(*n, "RunTimeCountersPerThread"));
    threads.map(|(_, n)| *n)
}

fn ran(own: &Parts) -> Option<Actual> {
    counters(own).next()?;
    let sum = |name: &str| {
        counters(own)
            .filter_map(|n| count(n, name))
            .reduce(u64::saturating_add)
    };
    Some(Actual {
        rows: sum("ActualRows").unwrap_or(0),
        rows_read: sum("ActualRowsRead"),
        executions: sum("ActualExecutions").unwrap_or(0),
        threads: counters(own)
            .filter(|n| count(*n, "ActualExecutions") > Some(0))
            .count(),
        elapsed_ms: None,
    })
}

/// Milliseconds by thread.
type Times = HashMap<u64, u64>;

fn slowest(times: &Times) -> u64 {
    times.values().copied().max().unwrap_or(0)
}

/// Each operator's own time. In row mode the server's counts what feeds it,
/// thread by thread; in batch mode it doesn't.
fn measure(operators: &mut [Operator], pieces: &[Parts], elapsed_ms: Option<u64>) {
    // With all that feeds them.
    let mut whole: Vec<Times> = vec![Times::new(); operators.len()];
    for at in (1..operators.len()).rev() {
        let mut below = Times::new();
        for child in &operators[at].children {
            let mut other = std::mem::take(&mut whole[*child]);
            if other.len() > below.len() {
                std::mem::swap(&mut below, &mut other);
            }
            for (thread, ms) in other {
                let sum = below.entry(thread).or_default();
                *sum = sum.saturating_add(ms);
            }
        }
        let times: Times = counters(&pieces[at])
            .filter_map(|n| Some((count(n, "Thread")?, count(n, "ActualElapsedms")?)))
            .collect();
        if times.is_empty() {
            // The server doesn't measure a compute scalar: what its child
            // gives goes through it.
            if let [only] = operators[at].children[..]
                && operators[at].physical == "Compute Scalar"
                && operators[at].actual.is_none()
            {
                operators[at].actual = operators[only].actual.clone().map(|child| Actual {
                    rows_read: None,
                    elapsed_ms: None,
                    ..child
                });
            }
            whole[at] = below;
            continue;
        }
        let batch =
            counters(&pieces[at]).any(|n| n.attribute("ActualExecutionMode") == Some("Batch"));
        let own = if batch {
            slowest(&times)
        } else if operators[at].physical == "Parallelism" {
            // Its threads aren't those that feed it.
            slowest(&times).saturating_sub(slowest(&below))
        } else {
            let own = times
                .iter()
                .map(|(t, ms)| ms.saturating_sub(below.get(t).copied().unwrap_or(0)));
            own.max().unwrap_or(0)
        };
        if let Some(actual) = &mut operators[at].actual {
            actual.elapsed_ms = Some(own);
        }
        whole[at] = if batch {
            for (thread, ms) in times {
                let sum = below.entry(thread).or_default();
                *sum = sum.saturating_add(ms);
            }
            below
        } else {
            times
        };
    }
    // The result: the rows of the last step, and the time that no step has.
    operators[0].actual = operators[1].actual.clone().map(|last| Actual {
        rows_read: None,
        elapsed_ms: elapsed_ms.map(|all| all.saturating_sub(slowest(&whole[1]))),
        ..last
    });
}

// ---- Costs and places ----

/// Fills the costs, the places and the arrows, and gives the costliest one.
fn place(operators: &mut [Operator], cost: f64) -> usize {
    operators[0].subtree_cost = cost;
    let mut top = 1;
    for at in 0..operators.len() {
        let fed: f64 = operators[at]
            .children
            .iter()
            .map(|c| operators[*c].subtree_cost)
            .sum();
        let operator = &mut operators[at];
        if at > 0 {
            operator.cost = (operator.subtree_cost - fed).max(0.0);
        }
        operator.share = part(operator.cost, cost);
        operator.subtree_share = part(operator.subtree_cost, cost);
        if operators[at].cost > operators[top].cost {
            top = at;
        }
    }
    let mut hot = Some(top);
    while let Some(at) = hot {
        operators[at].hot = true;
        hot = operators[at].parent;
    }

    let most = operators
        .iter()
        .map(Operator::rows)
        .fold(THICK_ROWS, f64::max);
    // The first child goes on its parent's row; each other one, with all that
    // feeds it, under everything placed so far.
    let mut last = 0;
    let mut left = vec![(0, Some(0))];
    while let Some((at, row)) = left.pop() {
        let row = row.unwrap_or_else(|| {
            last += 1;
            last
        });
        operators[at].row = row;
        operators[at].thickness = (8.0 * (operators[at].rows() / most).sqrt()).round() as u8;
        let column = operators[at].column + 1;
        let mut children = operators[at].children.clone();
        children.sort_by_key(|c| !operators[*c].hot);
        for (slot, child) in children.into_iter().enumerate().rev() {
            operators[child].column = column;
            operators[child].slot = slot;
            left.push((child, (slot == 0).then_some(row)));
        }
    }
    top
}

// ---- Details ----

/// What each `Expr1002` stands for, to be read in its place.
type Expressions = HashMap<String, String>;

fn define(own: &Parts, expressions: &mut Expressions) {
    for (_, node) in own.iter().filter(|(_, n)| is(*n, "DefinedValue")) {
        let (Some(column), Some(value)) = (child(*node, "ColumnReference"), scalar(*node)) else {
            continue;
        };
        let name = text(column, "Column");
        if !name.starts_with("Expr") || column.has_attribute("Table") {
            continue;
        }
        let value = readable(converted(value), expressions);
        if value.len() <= MAX_EXPRESSION {
            expressions.insert(name, value);
        }
    }
}

fn describe(operator: &mut Operator, own: &Parts, expressions: &Expressions) {
    let columns = |node: Node| -> Vec<String> {
        let each = node.children().filter(|n| is(*n, "ColumnReference"));
        each.map(|n| column(n, expressions)).collect()
    };
    let value = |node: Node| scalar(node).map(|sql| readable(sql, expressions));
    let mut details = Vec::new();
    // The columns of a join: one side's, then the other's.
    let mut sides = Vec::new();
    for (depth, node) in own {
        let detail = match (*depth, node.tag_name().name()) {
            (1, "OutputList") => {
                operator.columns = columns(*node);
                None
            }
            (1, "Warnings") => {
                operator.warnings = warnings(*node, expressions);
                None
            }
            (_, "SeekPredicateNew" | "SeekPredicate") => {
                seek(*node, expressions).map(|sql| (Detail::Seek, sql))
            }
            (2, "Predicate") => value(*node).map(|sql| match operator.kind {
                Kind::Join => (Detail::Join, sql),
                _ if operator.physical == "Filter" => (Detail::Keep, sql),
                _ => (Detail::Filter, sql),
            }),
            (2, "ProbeResidual" | "Residual") => value(*node).map(|sql| (Detail::Residual, sql)),
            (2, "SetPredicate") => value(*node).map(|sql| (Detail::Set, sql)),
            (2, "GroupBy") => Some((Detail::Group, columns(*node).join(", "))),
            (2, "HashKeysBuild") if operator.kind == Kind::Aggregate => {
                Some((Detail::Group, columns(*node).join(", ")))
            }
            (
                2,
                "HashKeysBuild" | "HashKeysProbe" | "InnerSideJoinColumns" | "OuterSideJoinColumns",
            ) => {
                sides.push(columns(*node));
                None
            }
            (2, "OrderBy") => {
                let each = node
                    .children()
                    .filter(|n| is(*n, "OrderByColumn"))
                    .filter_map(|n| {
                        let name = column(child(n, "ColumnReference")?, expressions);
                        Some(if yes(n, "Ascending") {
                            name
                        } else {
                            name + " DESC"
                        })
                    });
                Some((Detail::Sort, each.collect::<Vec<_>>().join(", ")))
            }
            _ => None,
        };
        details.extend(detail.filter(|(_, sql)| !sql.is_empty()));
    }
    if let [one, other] = &sides[..] {
        let pairs = |a: &[String], b: &[String]| {
            let pairs: Vec<_> = a.iter().zip(b).map(|(a, b)| format!("{a} = {b}")).collect();
            pairs.join(" AND ")
        };
        let on = pairs(one, other);
        if !on.is_empty() {
            // The server often repeats it, either way round.
            let back = pairs(other, one);
            details.retain(|(_, sql)| *sql != on && *sql != back);
            details.insert(0, (Detail::Join, on));
        }
    }
    if operator.kind == Kind::Scan && !details.iter().any(|(d, _)| *d == Detail::Filter) {
        operator.about = Some(words::ALL_ROWS);
    }
    for (_, sql) in &mut details {
        *sql = cut(sql, MAX_TEXT);
    }
    operator.details = merge_seeks(details);
}

/// Several seeks are several ranges of the same index: any of them.
fn merge_seeks(details: Vec<(Detail, String)>) -> Vec<(Detail, String)> {
    let (seeks, mut others): (Vec<_>, Vec<_>) =
        details.into_iter().partition(|(d, _)| *d == Detail::Seek);
    let seeks: Vec<_> = seeks.into_iter().map(|(_, sql)| sql).collect();
    if !seeks.is_empty() {
        others.insert(0, (Detail::Seek, cut(&seeks.join(" OR "), MAX_TEXT)));
    }
    others
}

fn seek(node: Node, expressions: &Expressions) -> Option<String> {
    let ranges = node
        .descendants()
        .filter(|n| ["Prefix", "StartRange", "EndRange"].contains(&n.tag_name().name()));
    let each = ranges.flat_map(|range| {
        let sign = match range.attribute("ScanType") {
            Some("LT") => "<",
            Some("LE") => "<=",
            Some("GT") => ">",
            Some("GE") => ">=",
            Some("NE") => "<>",
            _ => "=",
        };
        let columns = child(range, "RangeColumns")
            .into_iter()
            .flat_map(|n| n.children());
        let columns = columns.filter(|n| is(*n, "ColumnReference"));
        let values = child(range, "RangeExpressions")
            .into_iter()
            .flat_map(|n| n.children());
        let values = values.filter_map(|n| n.attribute("ScalarString"));
        let pairs = columns.zip(values);
        pairs.map(move |(c, v)| {
            format!(
                "{} {sign} {}",
                column(c, expressions),
                readable(v, expressions)
            )
        })
    });
    let each: Vec<_> = each.collect();
    (!each.is_empty()).then(|| each.join(" AND "))
}

fn warnings(node: Node, expressions: &Expressions) -> Vec<Warning> {
    let mut found = Vec::new();
    if yes(node, "NoJoinPredicate") {
        found.push(Warning::NoJoinPredicate);
    }
    // A spill comes in two elements: how deep, and how much.
    let (mut spilled, mut level, mut pages, mut granted_kb) = (false, None, None, None);
    for warning in node.children().filter(Node::is_element) {
        match warning.tag_name().name() {
            "SpillToTempDb" | "SpillOccurred" => {
                spilled = true;
                level = count(warning, "SpillLevel").or(level);
            }
            "SortSpillDetails" | "HashSpillDetails" | "ExchangeSpillDetails" => {
                spilled = true;
                pages = count(warning, "WritesToTempDb");
                granted_kb = count(warning, "GrantedMemoryKb");
            }
            "PlanAffectingConvert" => found.push(Warning::Conversion {
                seek: warning.attribute("ConvertIssue") == Some("Seek Plan"),
                expression: readable(
                    warning.attribute("Expression").unwrap_or_default(),
                    expressions,
                ),
            }),
            "ColumnsWithNoStatistics" => {
                let columns = warning.children().filter(|n| is(*n, "ColumnReference"));
                found.push(Warning::NoStatistics(
                    columns.map(|n| column(n, expressions)).collect(),
                ));
            }
            "MemoryGrantWarning" => found.push(Warning::MemoryGrant {
                kind: text(warning, "GrantWarningKind"),
                granted_kb: count(warning, "GrantedMemory").unwrap_or(0),
                used_kb: count(warning, "MaxUsedMemory").unwrap_or(0),
            }),
            other => found.push(Warning::Other(other.to_owned())),
        }
    }
    // The server repeats a conversion once for each side it compares.
    let mut seen = HashSet::new();
    found.retain(|warning| seen.insert(warning.clone()));
    if spilled {
        let after = usize::from(found.first() == Some(&Warning::NoJoinPredicate));
        found.insert(
            after,
            Warning::Spill {
                level,
                pages,
                granted_kb,
            },
        );
    }
    found
}

fn missing_indexes(plan: Node) -> Vec<MissingIndex> {
    let groups = child(plan, "MissingIndexes")
        .into_iter()
        .flat_map(|n| n.children());
    let each = groups.flat_map(|group| {
        let impact = number(group, "Impact").unwrap_or(0.0);
        group
            .children()
            .filter(|n| is(*n, "MissingIndex"))
            .map(move |index| {
                // What is compared for equality goes first in the key.
                let usage = |usage: &str| -> Vec<String> {
                    let groups = index
                        .children()
                        .filter(|n| n.attribute("Usage") == Some(usage));
                    let columns = groups.flat_map(|n| n.children()).filter(Node::is_element);
                    columns.map(|n| named(n, "Name")).collect()
                };
                MissingIndex {
                    impact,
                    database: named(index, "Database"),
                    schema: named(index, "Schema"),
                    table: named(index, "Table"),
                    keys: [usage("EQUALITY"), usage("INEQUALITY")].concat(),
                    include: usage("INCLUDE"),
                }
            })
    });
    let mut each: Vec<_> = each.filter(|index| !index.keys.is_empty()).collect();
    each.sort_by(|a, b| b.impact.total_cmp(&a.impact));
    each
}

fn parameters(plan: Node) -> Vec<Parameter> {
    let list = child(plan, "ParameterList")
        .into_iter()
        .flat_map(|n| n.children());
    let value = |node: Node, name: &str| Some(readable(node.attribute(name)?, &Expressions::new()));
    let each = list.filter(Node::is_element).map(|node| Parameter {
        name: text(node, "Column"),
        compiled: value(node, "ParameterCompiledValue"),
        runtime: value(node, "ParameterRuntimeValue"),
    });
    each.collect()
}

fn statistics(plan: Node) -> Vec<TableStatistics> {
    let used = child(plan, "OptimizerStatsUsage")
        .into_iter()
        .flat_map(|n| n.children());
    let mut oldest: BTreeMap<[String; 3], String> = BTreeMap::new();
    for node in used.filter(|n| n.has_attribute("LastUpdate")) {
        let table = ["Database", "Schema", "Table"].map(|part| named(node, part));
        let updated = text(node, "LastUpdate");
        let known = oldest.entry(table).or_insert_with(|| updated.clone());
        if updated < *known {
            *known = updated;
        }
    }
    let each = oldest
        .into_iter()
        .map(|([database, schema, table], updated)| TableStatistics {
            database,
            schema,
            table,
            updated,
        });
    each.collect()
}

// ---- The server's SQL, made readable ----

fn scalar<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    child(node, "ScalarOperator")?.attribute("ScalarString")
}

/// A name with brackets only where it needs them.
fn plain(name: &str) -> String {
    let regular = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit() || c == '$')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '@' | '#' | '$'))
        && !tokens::reserved(name);
    if regular {
        name.to_owned()
    } else {
        ident(name)
    }
}

fn column(node: Node, expressions: &Expressions) -> String {
    let name = text(node, "Column");
    match node.attribute("Alias").or_else(|| node.attribute("Table")) {
        Some(table) => format!("{}.{}", plain(&bare(table)), plain(&name)),
        None => expressions
            .get(&name)
            .cloned()
            .unwrap_or_else(|| plain(&name)),
    }
}

/// Up to `most` bytes, with an ellipsis when something is left out.
fn cut(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let end = (0..=most).rev().find(|at| text.is_char_boundary(*at));
    format!("{}…", &text[..end.unwrap_or(0)])
}

fn is_comparison(token: &Token) -> bool {
    ["=", "<", ">", "!"].iter().any(|sign| token.symbol(sign))
}

/// The value inside a `CONVERT_IMPLICIT(type,value,style)` that is all there is.
fn converted(sql: &str) -> &str {
    let words = tokens(sql);
    let whole = words.first().is_some_and(|t| t.is("CONVERT_IMPLICIT"))
        && words.len() > 2
        && tokens::closing(&words, 1) == Some(words.len() - 1);
    let mut depth = 0;
    let commas = words.iter().filter(|token| {
        depth += i32::from(token.symbol("(")) - i32::from(token.symbol(")"));
        depth == 1 && token.symbol(",")
    });
    match commas.collect::<Vec<_>>()[..] {
        [first, .., last] if whole => &sql[first.end()..last.start],
        _ => sql,
    }
}

/// `[ventas].[dbo].[Facturas].[Vence] as [f].[Vence]<(5)` as `f.Vence < 5`,
/// each `[Expr1002]` being what it stands for.
fn readable(sql: &str, expressions: &Expressions) -> String {
    let sql = &cut(sql, MAX_TEXT);
    let words = tokens(sql);
    let bracketed = |at: usize| words.get(at).is_some_and(|t| t.text.starts_with('['));
    // Where the name that starts at `at` ends.
    let name_end = |mut at: usize| {
        while words.get(at + 1).is_some_and(|t| t.symbol(".")) && bracketed(at + 2) {
            at += 2;
        }
        at + 1
    };
    let mut out = String::new();
    let mut at = 0;
    while at < words.len() {
        let token = words[at];
        let before = at.checked_sub(1).map(|at| words[at]);
        let sign = is_comparison(&token);
        let apart = before.is_some_and(|b| b.end() < token.start || is_comparison(&b) != sign);
        if apart && !out.ends_with(' ') {
            out.push(' ');
        }
        if bracketed(at) {
            let (mut start, mut end) = (at, name_end(at));
            if words.get(end).is_some_and(|t| t.is("as")) && bracketed(end + 1) {
                start = end + 1;
                end = name_end(start);
            }
            let names: Vec<_> = words[start..end]
                .iter()
                .step_by(2)
                .map(|t| bare(t.text))
                .collect();
            match &names[..] {
                [name] => out.push_str(
                    &expressions
                        .get(name)
                        .cloned()
                        .unwrap_or_else(|| plain(name)),
                ),
                names => {
                    let names: Vec<_> = names[names.len() - 2..].iter().map(|n| plain(n)).collect();
                    out.push_str(&names.join("."));
                }
            }
            at = end;
            continue;
        }
        // The server writes `(5)` for a 5.
        if token.symbol("(")
            && before.is_none_or(|b| b.kind == tokens::Kind::Symbol)
            && let Some(close) = (at + 2..words.len().min(at + 6)).find(|at| words[*at].symbol(")"))
        {
            let inside = &sql[token.end()..words[close].start];
            if inside.parse::<f64>().is_ok() {
                out.push_str(inside);
                at = close + 1;
                continue;
            }
        }
        out.push_str(token.text);
        at += 1;
    }
    out
}

/// A statement in one line, without its comments or the `;` before it.
fn one_line(sql: &str) -> String {
    let mut out = String::new();
    let mut end = None;
    for token in tokens(sql).iter().skip_while(|t| t.symbol(";")) {
        if end.is_some_and(|end| end < token.start) {
            out.push(' ');
        }
        out.push_str(token.text);
        end = Some(token.end());
    }
    out
}
