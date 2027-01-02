//! What the two forms that shrink say.

use gentle_core::sql::scripts::shrink::{MB, Wait, least};
use gentle_core::usage::stats::decimal_in;
use gpui_kit::*;

use super::super::fields::line;
use crate::shared::i18n::{language, t};
use crate::shared::ui;

/// In MB, as the scripts have them.
pub(super) fn size(bytes: u64) -> String {
    let size = bytes as f64 / MB as f64;
    let decimals = usize::from(size < 100. && !bytes.is_multiple_of(MB));
    format!("{} MB", decimal_in(language(), size, decimals))
}

/// The size typed for a file, in MB; `None` if it is no smaller than it is.
pub(super) fn sized(name: &str, typed: &str, used: u64, now: u64) -> Result<Option<u64>, String> {
    let Ok(size) = typed.trim().parse::<u64>() else {
        return Err(t("“{file}”: type a whole number of MB.").replace("{file}", name));
    };
    if size.saturating_mul(MB) >= now {
        return Ok(None);
    }
    let least = least(used);
    if size < least {
        return Err(t(
            "“{file}” can't be left at less than {least} MB: what is in use and some room.",
        )
        .replace("{file}", name)
        .replace("{least}", &least.to_string()));
    }
    Ok(Some(size))
}

/// Why a log keeps what it has; empty if nothing holds it.
pub(super) fn why(wait: &Wait) -> String {
    t(match wait {
        Wait::Nothing => return String::new(),
        Wait::LogBackup => "Its log waits for a backup of it: until then it keeps everything.",
        Wait::Transaction => {
            "Someone's transaction is open, and the log keeps all that came after it began."
        }
        Wait::Backup => "A backup or a restore is running, which needs the log.",
        Wait::Replication => "Replication or change data capture hasn't read the log yet.",
        Wait::Replica => "A replica or its mirror is behind, and the log keeps what it lacks.",
        Wait::Moment => "The server is about to let go of part of the log.",
        Wait::Other(reason) => {
            return t("The server keeps the log for another reason: {reason}.")
                .replace("{reason}", reason);
        }
    })
    .into()
}

/// Why a shrunk log is still larger than it was asked to be, or may be, and
/// what to do about it.
pub(super) fn kept(wait: &Wait) -> String {
    let what = match wait {
        Wait::Nothing => {
            return t("The server only cuts whole parts of the log, and the one left crosses that size or is in use. A smaller size, or trying again later, may take it further.").into();
        }
        Wait::LogBackup => "Back it up and shrink again. It may take doing both twice.",
        Wait::Transaction => "It has to end, or be undone, before shrinking.",
        Wait::Backup => "Wait until it ends.",
        Wait::Replication => "Check that its log reader, or its capture job, is running.",
        Wait::Replica => "Check that it is connected and catching up.",
        Wait::Moment => "Try again in a moment.",
        Wait::Other(_) => "Look it up as log_reuse_wait_desc.",
    };
    format!("{} {}", why(wait), t(what))
}

pub(super) fn allowed() -> &'static str {
    "It takes being db_owner of the database, or sysadmin."
}

/// `name: 2,110 MB → 259 MB`.
pub(super) fn came(name: &str, before: u64, after: u64) -> Div {
    let text = format!("{name}: {} → {}", size(before), size(after));
    let tone = match after < before {
        true => ui::success(),
        false => ui::warning(),
    };
    let selector = format!("database-form-came: {text}");
    line(text, tone).debug_selector(move || selector)
}

/// In place of the sizes after a run.
pub(super) fn not_read(failed: bool) -> Div {
    match failed {
        true => line(
            t("How much the files take now couldn't be read: what came of it isn't known."),
            ui::warning(),
        )
        .debug_selector(|| "database-form-unknown".into()),
        false => line(t("Reading how much the files take now…"), ui::muted()),
    }
}
