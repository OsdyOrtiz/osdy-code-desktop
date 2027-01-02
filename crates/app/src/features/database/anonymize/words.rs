//! What the page says in more than one place.

use gentle_core::sql::anonymize::Rule;
use gentle_core::sql::anonymize::rules::List;
use gentle_core::sql::anonymize::run::Why;
use gentle_core::sql::anonymize::script::{
    Coverage, Decision, Failure, NO_MATCHES, Problem, Refusal, Trouble,
};
use gentle_core::sql::connection::{Auth, Connection};
use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::*;

use super::parts::{grouped, heading, noted};
use crate::shared::i18n::t;
use crate::shared::ui;

/// `one` or `many`, with its `{count}`.
pub(super) fn count(count: usize, one: &'static str, many: &'static str) -> String {
    let text = t(if count == 1 { one } else { many });
    text.replace("{count}", &grouped(count as u64))
}

pub(super) fn rows(count: u64) -> String {
    let text = t(if count == 1 {
        "{count} row"
    } else {
        "{count} rows"
    });
    text.replace("{count}", &grouped(count))
}

/// `[dbo].[a]` as it is read: `dbo.a`. One with a bracket stays as it was.
pub(super) fn plain(place: &str) -> String {
    match place.contains("]]") {
        true => place.into(),
        false => place.replace("].[", ".").replace(['[', ']'], ""),
    }
}

/// Who confirms: the login of the connection.
pub(super) fn person(on: &Connection) -> String {
    match &on.auth {
        Auth::Sql { user } => user.clone(),
        Auth::Windows => t("you").into(),
    }
}

/// Where a step is: a table, or what one of the lists of invented values has.
pub(super) fn place(place: &str) -> String {
    let Some(list) = List::ALL.into_iter().find(|list| list.table() == place) else {
        return plain(place);
    };
    let what = match list {
        List::Number => "numbers",
        List::Phone => "phones",
        List::Email => "emails",
        List::Name => "names",
        List::Given => "first names",
        List::Surname => "surnames",
        List::Company => "companies",
        List::Address => "addresses",
        List::Day => "dates",
    };
    t(what).to_owned()
}

/// An error by its number, its step and its place.
pub(super) fn failure(failure: &Failure) -> String {
    let what = match &*failure.place {
        "" => t(failure.purpose).to_owned(),
        at => format!("{} · {}", t(failure.purpose), place(at)),
    };
    t("Error {number} in “{step}”: {what}")
        .replace("{number}", &failure.number.to_string())
        .replace("{step}", t(failure.phase.label()))
        .replace("{what}", &what)
}

/// The numbers of an error because a disk is full.
const FULL: [u32; 3] = [1101, 1105, 9002];

/// Why it was cut, and what to do about it.
pub(super) fn why(why: &Why) -> (String, String) {
    let text = |title: &'static str, more: &'static str| (t(title).into(), t(more).into());
    match why {
        Why::Failed(error) if FULL.contains(&error.number) => (
            format!(
                "{} {}",
                t("There is no room left on the server's disk."),
                failure(error)
            ),
            t("Free some and start again.").into(),
        ),
        Why::Failed(error) => (failure(error), String::new()),
        Why::Stopped => text("You stopped it", ""),
        Why::Lost => text(
            "The connection was lost",
            "The server undoes by itself what was halfway.",
        ),
        Why::Record => text(
            "This computer couldn't write its record",
            "It says which databases were made, in case the app closes: nothing goes on without it. Check the disk and the permissions of the app's folder.",
        ),
        Why::Rejected(why) => (t(why.text()).into(), String::new()),
        Why::Unanswered => text("The server didn't answer what was asked", ""),
        Why::Found(found) => {
            let found = found.iter().map(|(problem, times)| {
                let place = plain(&problem.place);
                format!(
                    "{place}: {} ({})",
                    t(problem.trouble.text()),
                    grouped(*times)
                )
            });
            let found: Vec<_> = found.take(8).collect();
            (
                t("The new database isn't right, and it can't be used").into(),
                format!(
                    "{} {}",
                    found.join(" "),
                    t("It is an error of the app, not of your decisions: it would be so again.")
                ),
            )
        }
        Why::Changed => text(
            "The structure isn't the one you decided on",
            "Somebody changed it meanwhile. Start from the beginning to decide on what is there now.",
        ),
        Why::Refused(refused) => (refusal(refused), String::new()),
        Why::NoRoom => text(
            "The server's disk is nearly full",
            "It stopped before the next table. Free some room and start again.",
        ),
        Why::StillThere => text(
            "The copy with the real data is still on the server",
            "Try to drop it again.",
        ),
    }
}

pub(super) fn refusal(why: &Refusal) -> String {
    t(match why {
        Refusal::Undecided(_) => "A column has no decision.",
        Refusal::NotOffered(_) => "A column can't take what was chosen.",
        Refusal::KeyDisagrees(_) => "The columns of a foreign key would change in different ways.",
        Refusal::Unknown(_) => "The structure has something that nobody described.",
        Refusal::Names => "The names of the databases can't be used.",
        Refusal::Found(problem) => problem.trouble.text(),
        Refusal::Unanswered(_) => "The server didn't answer what was asked",
        Refusal::Changed => "The structure isn't the one you decided on",
        Refusal::NotOurs => "It isn't the database of this run.",
    })
    .into()
}

/// What a person should know of a rule, if something.
pub(super) fn about_rule(decision: &Decision) -> Option<&'static str> {
    Some(match decision {
        Decision::Rule(Rule::Email) => "It ends in .invalid: a message never gets to anyone.",
        Decision::Rule(Rule::Phone) => {
            "It starts with 0, so it is nobody's. The code of the country stays. An application that checks the first digit refuses it."
        }
        Decision::Rule(Rule::Number) => {
            "It keeps its signs and how many digits it has, so the size of an amount can be told. Invented numbers may not pass a check digit."
        }
        Decision::Rule(Rule::Date) => {
            "It moves up to 180 days: the year and the age can almost be told."
        }
        Decision::Rule(Rule::Name | Rule::Given | Rule::Surname) => {
            "It doesn't look at the gender of the real name, nor match the person's email."
        }
        Decision::Rule(Rule::Address) => "It doesn't keep the city.",
        _ => return None,
    })
}

/// What was found, as a whole.
pub(super) fn found(trouble: Trouble, count: usize) -> String {
    if trouble == Trouble::Personal {
        return self::count(
            count,
            "{count} column that looks personal, or that the app can't tell, stays with its real data.",
            "{count} columns that look personal, or that the app can't tell, stay with their real data.",
        );
    }
    let text = t(trouble.text());
    let places = self::count(count, "{count} place", "{count} places");
    format!("{text} {places}.")
}

fn is_found(found: &[(Problem, u64)]) -> bool {
    found.iter().any(|(problem, _)| {
        matches!(
            problem.trouble,
            Trouble::RealValue
                | Trouble::EmailInside
                | Trouble::NameInside
                | Trouble::NumberInside
                | Trouble::WordInside
                | Trouble::InCode
        )
    })
}

/// What was looked at of what stays as it is, and when.
pub(super) fn looked(coverage: &Coverage) -> String {
    if coverage.columns == 0 {
        return t("No column with text or long numbers stays as it is.").into();
    }
    count(
        coverage.columns,
        "Before creating the new database, and not again at the end, known names, emails, phones and numbers were looked for in the column that stays as it is and in the code that is copied.",
        "Before creating the new database, and not again at the end, known names, emails, phones and numbers were looked for in the {count} columns with text or long numbers that stay as they are and in the code that is copied.",
    )
}

/// [`looked`], with what came of it.
pub(super) fn coverage(coverage: &Coverage, found: &[(Problem, u64)], done: bool) -> Vec<Div> {
    let looked = looked(coverage);
    let mut lines = vec![match (coverage.columns, is_found(found)) {
        (0, _) => noted(IconName::Info, ui::muted(), looked),
        (_, false) => noted(
            IconName::CircleCheck,
            ui::success(),
            format!("{looked} {}", t(NO_MATCHES)),
        )
        .debug_selector(|| "database-anonymize-no-matches".into()),
        (_, true) => noted(
            IconName::TriangleAlert,
            ui::warning(),
            format!(
                "{looked} {}",
                t(if done {
                    "There were matches, and you left them so."
                } else {
                    "There were matches: they are among what was found."
                })
            ),
        ),
    }];
    if !coverage.sampled.is_empty() {
        let names = coverage.sampled.iter().take(6).map(|name| plain(name));
        let mut names = names.collect::<Vec<_>>().join(", ");
        if coverage.sampled.len() > 6 {
            names.push('…');
        }
        lines.push(noted(
            IconName::Info,
            ui::muted(),
            t("Inside the texts of these tables only a million rows were looked at: {names}.")
                .replace("{names}", &names),
        ));
    }
    lines
}

/// The limits, always the same ones (ADR-0013).
pub(super) const LIMITS: [&str; 7] = [
    "Someone who knows your customers could recognize one by their amounts, their dates or their city, which stay as they are.",
    "Procedures, views and functions are copied as they are: if they have a name or an email written in their code, it is still there.",
    "In the columns you left as they are nothing changes, even if someone wrote a personal detail in them. A surname alone, or a name written in another way, isn't found.",
    "Invented numbers may not pass a check digit.",
    "Shifted dates are near the real ones: the age almost doesn't change.",
    "Neither the server's disk nor its tempdb is wiped: what was there may be recovered from the disk.",
    "The original, and its backups, still have everything.",
];

pub(super) fn limits() -> Div {
    let all = LIMITS.iter();
    v_flex()
        .debug_selector(|| "database-anonymize-limits".into())
        .gap_2()
        .child(heading(t("What this doesn't guarantee")))
        .children(all.map(|text| noted(IconName::Info, ui::muted(), t(text))))
}
