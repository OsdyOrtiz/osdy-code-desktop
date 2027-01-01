//! How the activity says times, states and what each one waits for.

use gentle_core::sql::activity::{Blocker, Chain, Resource, Session, State, Wait, Want};
use gpui_kit::assets::IconName;
use gpui_kit::*;

use super::super::design::grouped;
use super::{ActivityPage, Own};
use crate::shared::i18n::t;
use crate::shared::ui;

/// "48 s", "6 min 12 s", "2 h 05 min", "3 d 4 h".
pub(super) fn time(seconds: u64) -> String {
    let (minutes, hours, days) = (seconds / 60, seconds / 3600, seconds / 86_400);
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{minutes} min {:02} s", seconds % 60),
        3600..86_400 => format!("{hours} h {:02} min", minutes % 60),
        _ => format!("{} d {} h", grouped(days), hours % 24),
    }
}

/// The time of `yyyy-mm-dd hh:mm:ss`, or of one with a `T`.
pub(super) fn clock(at: &str) -> &str {
    at.get(11..19).unwrap_or(at)
}

pub(super) fn state(page: &ActivityPage, session: &Session) -> (IconName, Hsla, &'static str) {
    if page.undoing(session).is_some() {
        return (IconName::Undo2, ui::danger(), t("Undoing"));
    }
    match session.state {
        State::Waiting => (IconName::Clock, ui::warning(), t("Waiting")),
        State::Idle => (IconName::Moon, ui::muted(), t("Idle")),
        _ => (IconName::Play, ui::success(), t("Running")),
    }
}

/// What the head of a chain is doing.
pub(super) fn head(page: &ActivityPage, session: &Session) -> String {
    if let Some(done) = page.undoing(session) {
        return match done {
            Some(done) => t("Undoing its changes · {done} %").replace("{done}", &done.to_string()),
            None => t("Undoing its changes").into(),
        };
    }
    t(match (session.state, &session.transaction) {
        (State::Idle, Some(_)) => "Idle, with an open transaction",
        (State::Idle, None) => "Idle",
        (State::Waiting, _) => "Waiting",
        (_, Some(_)) => "Running, with an open transaction",
        (_, None) => "Running",
    })
    .into()
}

/// Who holds the others up when it isn't a session of the list.
pub(super) fn absent(blocker: Blocker, complete: bool) -> String {
    let text = match blocker {
        Blocker::Session(_) if complete => "It is no longer in the list: it may have just left",
        Blocker::Session(_) => "This login can't see it",
        Blocker::Distributed => "A distributed transaction that no session has any more",
        Blocker::Recovery => "A transaction that is undone when its database recovers",
        Blocker::Unknown => "The server can't say right now who it is",
    };
    t(text).into()
}

pub(super) fn want(wait: &Wait) -> &'static str {
    match wait.want() {
        Some(Want::Read) => t("to read"),
        Some(Want::Write) => t("to change"),
        Some(Want::Structure) => t("for its structure"),
        None => "",
    }
}

/// What a session waits for, as short as it can be said.
pub(super) fn resource(page: &ActivityPage, resource: Option<&Resource>) -> String {
    match resource {
        Some(Resource::Other(text)) => text.clone(),
        Some(resource) => match page.name(resource) {
            Some(name) => format!("{}.{}", name.schema, name.name),
            None => t("an object without a name here").into(),
        },
        None => t("something the server doesn't name").into(),
    }
}

/// The tables among what is held, each once.
pub(super) fn names(page: &ActivityPage, held: &[Resource]) -> String {
    let names = held.iter().filter_map(|resource| page.name(resource));
    let mut names: Vec<_> = names
        .map(|name| format!("{}.{}", name.schema, name.name))
        .collect();
    names.sort();
    names.dedup();
    names.join(", ")
}

/// `SRV-01 · SQL Agent · database ventas`, without what the client didn't say.
pub(super) fn about(session: &Session) -> String {
    let database = match session.database.as_str() {
        "" => String::new(),
        name => t("database {name}").replace("{name}", name),
    };
    let parts = [session.host.trim(), session.program.trim(), &database];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(" · ")
}

pub(super) fn own(own: &Own) -> String {
    let of = match own {
        Own::Query(_, name) => name.as_str(),
        Own::Explorer => t("Explorer"),
        Own::Activity => t("Activity"),
        Own::Other => return t("This app").into(),
    };
    format!("{} · {of}", t("This app"))
}

/// How many wait behind a session, if it is in this chain.
pub(super) fn behind(chain: &Chain, id: i32) -> Option<usize> {
    if chain.head == Blocker::Session(id) {
        return Some(chain.lines.len());
    }
    let line = chain.lines.iter().find(|line| line.session == id)?;
    Some(line.blocks)
}

#[cfg(test)]
mod tests {
    use super::{clock, time};

    #[test]
    fn times_say_two_units_at_most() {
        for (seconds, text) in [
            (0, "0 s"),
            (59, "59 s"),
            (372, "6 min 12 s"),
            (7500, "2 h 05 min"),
            (273_600, "3 d 4 h"),
        ] {
            assert_eq!(time(seconds), text);
        }
        assert_eq!(clock("2026-12-14 10:42:15"), "10:42:15");
        assert_eq!(clock("2026-12-14T10:31:02.117"), "10:31:02");
        assert_eq!(clock("?"), "?");
    }
}
