//! What a plan says, in sentences made here from its facts.

use gentle_core::sql::plan::{Kind, Object, Operator, Plan, Statement, Warning};

use super::super::design::grouped;
use super::super::results::seconds;
use crate::shared::i18n::t;

/// Rows as the optimizer expects them: it gives parts of one.
pub(super) fn count(rows: f64) -> String {
    grouped(rows.round() as u64)
}

pub(super) fn percent(share: f64) -> String {
    format!("{} %", (share * 100.).round())
}

/// In the optimizer's own unit; most of them are small.
pub(super) fn cost(cost: f64) -> String {
    if cost < 1. {
        format!("{cost:.4}")
    } else {
        format!(
            "{}.{:02}",
            grouped(cost as u64),
            (cost.fract() * 100.) as u64
        )
    }
}

/// What a step is called: SQL Server's name when there is no other.
pub(super) fn name(step: &Operator) -> String {
    step.name
        .map_or_else(|| step.technical(), |name| t(name).into())
}

/// The part of the sentence that says where the cost is.
fn doing(step: &Operator) -> String {
    let table = step.object.as_ref().map(Object::table);
    let text = match (step.kind, &table) {
        (Kind::Scan, Some(_)) => "reading the whole of {table}",
        (Kind::Seek, Some(_)) => "seeking in {table}",
        (Kind::Lookup, Some(_)) => "fetching the rest of each row of {table}",
        (Kind::Insert | Kind::Change, Some(_)) => "writing in {table}",
        (Kind::Join, _) => "joining rows",
        (Kind::Aggregate, _) => "grouping rows",
        (Kind::Sort, _) => "sorting rows",
        _ => "the step “{step}”",
    };
    t(text)
        .replace("{step}", &name(step))
        .replace("{table}", &table.unwrap_or_default())
}

/// `None` when nothing of it costs.
pub(super) fn lead(statement: &Statement) -> Option<String> {
    let summary = statement.summary();
    let step = &statement.operators[summary.operator];
    (summary.share > 0.).then(|| {
        t("{share} of the cost is in {step}")
            .replace("{share}", &percent(summary.share))
            .replace("{step}", &doing(step))
    })
}

/// What the costliest step reads and hands over, in how long, and the index it
/// would do with.
pub(super) fn rest(statement: &Statement) -> String {
    let summary = statement.summary();
    let step = &statement.operators[summary.operator];
    let ran = step.actual.is_some();
    let writes = matches!(step.kind, Kind::Insert | Kind::Change);
    let reads = summary.rows_read.filter(|read| *read > summary.rows_kept);
    let text = match (writes, reads, ran) {
        (true, _, true) => "It wrote {kept} rows.",
        (true, _, false) => "It writes about {kept} rows.",
        (false, Some(_), true) => "It read its {read} rows to keep {kept}.",
        (false, Some(_), false) => "It reads its {read} rows to keep about {kept}.",
        (false, None, true) => "{kept} rows came out of it.",
        (false, None, false) => "About {kept} rows come out of it.",
    };
    let mut text = t(text)
        .replace("{kept}", &count(summary.rows_kept))
        .replace("{read}", &count(reads.unwrap_or_default()));
    let took = (summary.elapsed_ms.zip(statement.elapsed_ms)).filter(|(_, all)| *all > 0);
    if let Some((own, all)) = took {
        text.push(' ');
        text += &t("It took {own} of the {all}.")
            .replace("{own}", &seconds(own))
            .replace("{all}", &seconds(all));
    }
    if let Some(index) = summary.missing_index {
        text.push(' ');
        text += &t("There is no index by {columns}.").replace("{columns}", &index.keys.join(", "));
    }
    text
}

/// Where the estimates went most wrong, and what came of it.
pub(super) fn missed(statement: &Statement, at: usize) -> String {
    let step = &statement.operators[at];
    let mut text = t("In “{step}”, {expected} rows were expected and {rows} came.")
        .replace("{step}", &name(step))
        .replace("{expected}", &count(step.estimated_rows))
        .replace("{rows}", &count(step.rows()));
    let spills = |step: &&Operator| {
        let mut warnings = step.warnings.iter();
        warnings.any(|warning| matches!(warning, Warning::Spill { .. }))
    };
    // The result has those of the whole statement.
    if let Some(spilled) = statement.operators.iter().skip(1).find(spills) {
        text.push(' ');
        text +=
            &t("“{step}” ran out of memory and wrote to tempdb.").replace("{step}", &name(spilled));
    }
    text
}

fn warning(warning: &Warning) -> String {
    match warning {
        Warning::Spill {
            pages, granted_kb, ..
        } => {
            let mut text = t("It ran out of memory and wrote to tempdb.").to_owned();
            if let Some(pages) = pages {
                text.push(' ');
                text += &t("It wrote {size} KB.").replace("{size}", &grouped(pages * 8));
            }
            if let Some(granted) = granted_kb {
                text.push(' ');
                text += &t("It had {size} KB of memory.").replace("{size}", &grouped(*granted));
            }
            text
        }
        Warning::NoJoinPredicate => {
            t("It joins every row of one side with every row of the other: no condition relates them.").into()
        }
        Warning::Conversion { seek, expression } => t(if *seek {
            "It converts a type, and so it can't seek in an index: {expression}"
        } else {
            "It converts a type, which spoils the estimates: {expression}"
        })
        .replace("{expression}", expression),
        Warning::NoStatistics(columns) => t("There are no statistics of {columns}: its rows are a guess.")
            .replace("{columns}", &columns.join(", ")),
        Warning::MemoryGrant {
            granted_kb,
            used_kb,
            ..
        } => t("It was given {granted} KB of memory and used {used} KB.")
            .replace("{granted}", &grouped(*granted_kb))
            .replace("{used}", &grouped(*used_kb)),
        Warning::Other(name) => t("SQL Server warns: {name}").replace("{name}", name),
    }
}

/// What to look at in a step.
pub(super) fn warnings(statement: &Statement, step: &Operator) -> Vec<String> {
    let mut all: Vec<_> = step.warnings.iter().map(warning).collect();
    if let Some(times) = step.estimate_miss() {
        let mut text = t("{count} times more rows came than expected.")
            .replace("{count}", &grouped(times.round() as u64));
        let object = step.object.as_ref();
        let mut statistics = statement.statistics.iter();
        let old = statistics.find(|old| {
            object.is_some_and(|o| {
                (&o.database, &o.schema, &o.name) == (&old.database, &old.schema, &old.table)
            })
        });
        if let Some((old, object)) = old.zip(object) {
            let day = old.updated.split('T').next().unwrap_or_default();
            text.push(' ');
            text += &t("The statistics of {table} are from {date}.")
                .replace("{table}", &object.table())
                .replace("{date}", day);
        }
        all.push(text);
    }
    all
}

/// What brings up to date the statistics that the step at `at`, or what feeds
/// it, relied on. To run in `database`; `None` when they aren't known.
pub(super) fn statistics_script(
    statement: &Statement,
    at: usize,
    database: &str,
) -> Option<String> {
    let mut left = vec![at];
    let mut scripts = Vec::new();
    while let Some(at) = left.pop() {
        let step = &statement.operators[at];
        left.extend(step.children.iter().rev());
        let Some(o) = &step.object else {
            continue;
        };
        let own = statement.statistics.iter().filter(|of| {
            (&of.database, &of.schema, &of.table) == (&o.database, &o.schema, &o.name)
        });
        for script in own.map(|of| of.script(database)) {
            if !scripts.contains(&script) {
                scripts.push(script);
            }
        }
    }
    (!scripts.is_empty()).then(|| scripts.join("\n"))
}

/// The indexes the server misses, with what they cost in comments.
pub(super) fn index_script(statement: &Statement, database: &str) -> String {
    let scripts = statement.missing_indexes.iter();
    let scripts: Vec<_> = scripts.map(|index| index.script(database)).collect();
    format!(
        "-- {}\n-- {}\n{}",
        t("It takes up space, and each write to the table takes a little longer."),
        t("Creating it can block the table while it lasts."),
        scripts.join("\n\n")
    )
}

/// How it came about, and how long it took.
pub(super) fn kind(plan: &Plan) -> String {
    match (plan.actual(), plan.elapsed_ms()) {
        (true, Some(ms)) => format!("{} · {}", t("Actual"), seconds(ms)),
        (true, None) => t("Actual").into(),
        (false, _) => t("Estimated · nothing ran").into(),
    }
}
