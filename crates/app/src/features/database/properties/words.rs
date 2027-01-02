//! How a database's page says sizes, dates and what deserves attention.

use gentle_core::sql::properties::{
    Backups, Facts, File, FileKind, Growth, Issue, NEARLY_FULL, Stamp, State, Stuck,
};
use gentle_core::sql::scripts::{BackupKind, Recovery};
use gentle_core::usage::time::{DAY, days_from_civil};
use gpui_kit::SharedString;

use super::super::design::grouped;
use super::super::forms::Form;
use crate::shared::i18n::t;

/// "142.6 GB": what the disks count in, with a decimal unless it is zero.
pub(in super::super) fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    // Rounded, so that 1,023.96 is the next one's 1.
    while (value * 10.).round() >= 10_240. && unit + 1 < UNITS.len() {
        (value, unit) = (value / 1024., unit + 1);
    }
    let tenths = (value * 10.).round() as u64;
    let whole = grouped(tenths / 10);
    match tenths % 10 {
        0 => format!("{whole} {}", UNITS[unit]),
        tenth => format!("{whole}.{tenth} {}", UNITS[unit]),
    }
}

/// "14.2", of 100.
pub(super) fn percent(part: u64, whole: u64) -> f64 {
    match whole {
        0 => 0.,
        _ => part as f64 / whole as f64 * 100.,
    }
}

/// "3 days", "8 hours", "12 min"; less than a minute is none.
fn amount(seconds: u64) -> Option<String> {
    let (text, count) = match seconds {
        0..60 => return None,
        60..3600 => ("{count} min", seconds / 60),
        3600..7200 => ("{count} hour", 1),
        7200..86_400 => ("{count} hours", seconds / 3600),
        86_400..172_800 => ("{count} day", 1),
        _ => ("{count} days", seconds / DAY as u64),
    };
    Some(t(text).replace("{count}", &grouped(count)))
}

pub(super) fn ago(seconds: u64) -> String {
    match amount(seconds) {
        Some(amount) => t("{amount} ago").replace("{amount}", &amount),
        None => t("just now").into(),
    }
}

/// `yyyy-mm-dd hh:mm:ss` taken apart; `None` if it isn't one.
fn parts(at: &str) -> Option<([i64; 3], &str)> {
    let (date, time) = at.split_once(' ')?;
    let mut numbers = date.splitn(3, '-').map(|part| part.parse().ok());
    let date = [numbers.next()??, numbers.next()??, numbers.next()??];
    ((1..=12).contains(&date[1])).then_some((date, time.get(..5)?))
}

fn day([year, month, day]: [i64; 3], now: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let text = format!("{day} {}", t(MONTHS[month as usize - 1]));
    match parts(now) {
        Some(([this, ..], _)) if this == year => text,
        _ => format!("{text} {year}"),
    }
}

/// "today, 02:00", "Sun 6 Dec, 01:00", by the server's clock, which says `now`.
pub(super) fn moment(at: &str, now: &str) -> String {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let Some((date, time)) = parts(at) else {
        return at.into();
    };
    if parts(now).is_some_and(|(today, _)| today == date) {
        return t("today, {time}").replace("{time}", time);
    }
    // 1970-01-01 was a Thursday.
    let week = (days_from_civil(date[0], date[1], date[2]) + 3).rem_euclid(7);
    format!("{} {}, {time}", t(DAYS[week as usize]), day(date, now))
}

/// "14 Mar 2021".
pub(super) fn date(at: &str) -> String {
    parts(at).map_or_else(|| at.into(), |(date, _)| day(date, ""))
}

pub(super) fn state(state: &State) -> SharedString {
    t(match state {
        State::Online => "Online",
        State::Offline => "Offline",
        State::Restoring => "Restoring",
        State::Recovering => "Recovering",
        State::RecoveryPending => "Recovery pending",
        State::Suspect => "Suspect",
        State::Emergency => "Emergency",
        State::Other(other) => return other.clone().into(),
    })
    .into()
}

pub(super) fn recovery(recovery: Recovery) -> &'static str {
    t(match recovery {
        Recovery::Full => "Full",
        Recovery::Simple => "Simple",
        Recovery::BulkLogged => "Bulk-logged",
    })
}

pub(super) fn kind(kind: FileKind) -> &'static str {
    t(match kind {
        FileKind::Data => "Data",
        FileKind::Log => "Log",
        FileKind::Other => "Other",
    })
}

/// How a file grows, and up to what or why it doesn't. `true`: it stopped.
pub(super) fn growth(file: &File) -> (String, String, bool) {
    let step = match file.growth {
        Growth::Never => String::new(),
        Growth::Bytes(bytes) => size(bytes),
        Growth::Percent(percent) => format!("{percent} %"),
    };
    let no_more = || t("no longer grows").to_owned();
    match file.stuck() {
        Some(Stuck::Fixed) => (
            t("doesn't grow").into(),
            t("fixed size").into(),
            // Someone wanted it so.
            false,
        ),
        Some(Stuck::Limit) => {
            let limit = size(file.limit.unwrap_or(file.size));
            (
                no_more(),
                t("limit of {size}").replace("{size}", &limit),
                true,
            )
        }
        Some(Stuck::Disk) => (
            no_more(),
            t("{size} don't fit in the disk").replace("{size}", &step),
            true,
        ),
        None => {
            let limit = match file.limit {
                Some(limit) => t("up to {size}").replace("{size}", &size(limit)),
                None => t("without a limit").into(),
            };
            (step, limit, false)
        }
    }
}

/// Up to when it can be recovered, and what that leaves out. `true`: too long
/// ago.
pub(super) fn reach(backups: &Backups, facts: Option<&Facts>) -> (String, String, bool) {
    let now = facts.map_or("", |facts| facts.read_at.as_str());
    let Some(reach) = &backups.reach else {
        return (
            t("It was never backed up").into(),
            t("By this server's history").into(),
            true,
        );
    };
    let when = moment(&reach.at, now);
    if reach.seconds >= gentle_core::sql::properties::OLD_DAYS * DAY as u64 {
        let lost = amount(reach.seconds).unwrap_or_default();
        return (
            t("{amount} of changes would be lost today").replace("{amount}", &lost),
            t("It can only be recovered up to {when}").replace("{when}", &when),
            true,
        );
    }
    let about = match facts {
        Some(facts) if facts.state != State::Online => {
            t("By the server's history of backups").to_owned()
        }
        _ => t("{ago}, if the files of its backups are well").replace("{ago}", &ago(reach.seconds)),
    };
    let mut letters = about.chars();
    let first = letters.next().map(|letter| letter.to_uppercase());
    let about = first.into_iter().flatten().chain(letters).collect();
    (
        t("It can be recovered up to {when}").replace("{when}", &when),
        about,
        false,
    )
}

/// Where an issue leads.
pub(super) enum Way {
    Backup(BackupKind),
    Form(Form),
    Activity,
}

pub(super) struct Said {
    pub(super) title: String,
    pub(super) text: String,
    pub(super) way: Option<(&'static str, Way)>,
}

pub(super) fn issue(issue: &Issue, facts: &Facts, backups: Option<&Backups>) -> Said {
    let name = &facts.name;
    let full = || Some(("Full backup…", Way::Backup(BackupKind::Full)));
    let of_log = || Some(("Log backup…", Way::Backup(BackupKind::Log)));
    let used = |used: u64, limit: u64| (percent(used, limit).floor() as u64).to_string();
    let say = |title: &'static str, text: &'static str, way| Said {
        title: t(title).replace("{name}", name),
        text: t(text).replace("{name}", name),
        way,
    };
    match issue {
        Issue::NotOnline(State::Offline) => {
            let online = Form::SetState {
                database: name.clone(),
                offline: false,
            };
            say(
                "{name} is offline",
                "Nobody can use it. Its files are still on the server; here is what can be known without opening it.",
                Some(("Bring online…", Way::Form(online))),
            )
        }
        Issue::NotOnline(other) => {
            let text = match other {
                State::Restoring => {
                    "A backup is being restored in it, or more are expected. Until that ends nobody can use it."
                }
                State::Recovering => {
                    "The server is getting it ready. It opens by itself when it ends."
                }
                State::RecoveryPending => {
                    "The server couldn't start to open it: a file or memory is missing. Its error log says why."
                }
                State::Suspect => {
                    "The server couldn't open it and it may be damaged. Its error log says why."
                }
                State::Emergency => "Only an administrator can read it, to repair it.",
                _ => "Nobody can use it as it is now.",
            };
            let mut said = say("{name} isn't online: {state}", text, None);
            said.title = said.title.replace("{state}", &state(other));
            said
        }
        Issue::LogNearlyFull {
            used: taken,
            limit,
            wait,
        } => {
            let never = backups.is_some_and(|backups| backups.log.is_none());
            let (text, way) = match wait.as_str() {
                "LOG_BACKUP" if never => (
                    "It can't pass {limit}: once full, the database stops taking changes. Only a log backup empties it, and there was never one.",
                    of_log(),
                ),
                "LOG_BACKUP" => (
                    "It can't pass {limit}: once full, the database stops taking changes. Only a log backup empties it.",
                    of_log(),
                ),
                "ACTIVE_TRANSACTION" => (
                    "It can't pass {limit}: once full, the database stops taking changes. An open transaction keeps it from being emptied.",
                    Some(("See the activity", Way::Activity)),
                ),
                "NOTHING" => (
                    "It can't pass {limit}: once full, the database stops taking changes. Nothing keeps the server from reusing its room.",
                    None,
                ),
                _ => (
                    "It can't pass {limit}: once full, the database stops taking changes. The server says that it waits for {wait}.",
                    None,
                ),
            };
            let mut said = say("The log is {percent} % full", text, way);
            said.title = said.title.replace("{percent}", &used(*taken, *limit));
            said.text = (said.text.replace("{limit}", &size(*limit))).replace("{wait}", wait);
            said
        }
        Issue::DataNearlyFull {
            files,
            used: taken,
            limit,
        } => {
            let title = match files.len() {
                1 => "The file {files} is {percent} % full",
                _ => "The files {files} are {percent} % full",
            };
            let mut said = say(
                title,
                "It can't pass {limit}: once full, nothing more can be written in its tables. It takes a larger limit, room in the disk or another file.",
                None,
            );
            said.title = (said.title.replace("{files}", &files.join(", ")))
                .replace("{percent}", &used(*taken, *limit));
            said.text = said.text.replace("{limit}", &size(*limit));
            said
        }
        Issue::NeverBackedUp => say(
            "It was never backed up",
            "If the database were lost, everything in it would be. This server's history has no full backup of it.",
            full(),
        ),
        Issue::OldBackup(stamp) => {
            let when = moment(&stamp.at, &facts.read_at);
            // The log's may go on from it.
            let goes_on = backups
                .and_then(|backups| backups.reach.as_ref())
                .is_some_and(|reach| reach.seconds + (DAY as u64) < stamp.seconds);
            let text = match goes_on {
                true => {
                    "To bring the database back it would take every log backup since {when}, and none can be missing."
                }
                false => "If the database were lost, everything written since {when} would be too.",
            };
            let mut said = say("The last backup is {amount} old", text, full());
            let old = amount(stamp.seconds).unwrap_or_default();
            said.title = said.title.replace("{amount}", &old);
            said.text = said.text.replace("{when}", &when);
            said
        }
        Issue::NoLogBackups { last, needs_full } => {
            let title = match last {
                Some(_) => "The last log backup is {amount} old",
                None => "Its log was never backed up",
            };
            let (text, way) = match needs_full {
                true => (
                    "With {recovery} recovery it needs them, and the server takes none until there is a full backup.",
                    full(),
                ),
                false => (
                    "With {recovery} recovery it needs them: without them the log only grows, and what was written since the last backup can't be recovered.",
                    of_log(),
                ),
            };
            let mut said = say(title, text, way);
            let old = last.as_ref().and_then(|stamp| amount(stamp.seconds));
            said.title = said.title.replace("{amount}", &old.unwrap_or_default());
            let model = recovery(facts.recovery).to_lowercase();
            said.text = said.text.replace("{recovery}", &model);
            said
        }
        Issue::DiskNearlyFull(volume) => {
            let mut said = say(
                "The disk {disk} is nearly full",
                "{free} are left of {total}. If it fills up, its files can't grow.",
                None,
            );
            said.title = said.title.replace("{disk}", &volume.mount);
            said.text = (said.text.replace("{free}", &size(volume.free)))
                .replace("{total}", &size(volume.total));
            said
        }
    }
}

/// One of the last backups: how long ago, when and how large.
pub(super) fn backup(stamp: &Stamp, bytes: u64, now: &str) -> (String, String) {
    let about = format!("{} · {}", moment(&stamp.at, now), size(bytes));
    (ago(stamp.seconds), about)
}

/// Whether a file is among those an issue is about.
pub(super) fn is_full(file: &File, issues: &[Issue]) -> bool {
    let most = match file.stuck() {
        Some(_) => file.size,
        None => file.limit.unwrap_or(u64::MAX),
    };
    let near = |used: u64| percent(used, most) >= NEARLY_FULL as f64;
    issues.iter().any(|issue| match issue {
        Issue::LogNearlyFull { .. } => file.kind == FileKind::Log && file.used.is_some_and(near),
        Issue::DataNearlyFull { files, .. } => {
            file.kind == FileKind::Data && files.contains(&file.name) && file.used.is_some_and(near)
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::{ago, date, moment, size};

    #[test]
    fn sizes_and_dates_read_as_in_the_rest_of_the_app() {
        let gigabyte = 1024. * 1024. * 1024.;
        for (bytes, text) in [
            (0., "0 B"),
            (1023., "1,023 B"),
            (8192., "8 KB"),
            (142.6 * gigabyte, "142.6 GB"),
            (1023.96 * gigabyte, "1 TB"),
            (5000. * 1024. * gigabyte, "5,000 TB"),
        ] {
            assert_eq!(size(bytes as u64), text);
        }
        let now = "2026-12-10 10:42:00";
        assert_eq!(moment("2026-12-10 02:00:09", now), "today, 02:00");
        assert_eq!(moment("2026-12-06 01:00:00", now), "Sun 6 Dec, 01:00");
        assert_eq!(moment("2025-02-28 23:59:59", now), "Fri 28 Feb 2025, 23:59");
        assert_eq!(moment("?", now), "?");
        assert_eq!(date("2021-03-14 08:00:00"), "14 Mar 2021");
        for (seconds, text) in [
            (59, "just now"),
            (720, "12 min ago"),
            (3600, "1 hour ago"),
            (23 * 86_400, "23 days ago"),
        ] {
            assert_eq!(ago(seconds), text);
        }
    }
}
