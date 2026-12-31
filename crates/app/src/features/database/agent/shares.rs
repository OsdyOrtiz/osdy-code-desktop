//! What the person shared with the assistant: samples taken when they pressed
//! Share, each only as long as the result, or the run whose messages they are,
//! stays on the screen.

use std::sync::{Arc, Weak};
use std::time::Duration;

use gentle_core::sql::agent::{share_messages, share_rows};
use gentle_core::sql::results::ResultSet;
use gpui_kit::{App, EntityId};

use crate::features::database::query::Query;
use crate::features::database::results::{Entry, Results};

/// A query: its server's view and its id there.
pub(super) type Place = (EntityId, usize);

#[derive(Default)]
pub(super) struct Shares(Vec<Share>);

struct Share {
    query: Place,
    of: Of,
    text: Arc<str>,
}

enum Of {
    /// Weak: it isn't kept for this, and no other result can pass for it.
    Rows(Weak<ResultSet>),
    Messages(Said),
}

/// The messages of a run, which has no identity of its own.
#[derive(PartialEq)]
struct Said {
    elapsed: Duration,
    lines: Vec<String>,
}

impl Said {
    /// `None` until the run ends, and when it said nothing.
    fn of(results: &Results) -> Option<Self> {
        let elapsed = results.finished.as_ref()?.elapsed;
        let lines: Vec<_> = results.messages.iter().map(line).collect();
        (!lines.is_empty()).then_some(Self { elapsed, lines })
    }
}

fn line(entry: &Entry) -> String {
    match entry {
        Entry::Affected(rows) => format!("{rows} rows affected"),
        Entry::Said(message) => {
            let kind = if message.error { "Error" } else { "Message" };
            let line = (message.line).map_or(String::new(), |line| format!(", line {}", line + 1));
            let within = (message.procedure.as_deref())
                .map_or(String::new(), |name| format!(", procedure {name}"));
            format!("{kind} {}{line}{within}: {}", message.number, message.text)
        }
    }
}

impl Shares {
    /// The result that `query` shows, as its filter leaves it. False when there
    /// is none.
    pub(super) fn share_result(&mut self, place: Place, query: &Query, cx: &App) -> bool {
        let Some(part) = query.results.part(cx) else {
            return false;
        };
        let rows = part.rows.as_ref().map(|rows| rows.as_slice());
        let text = share_rows(&part.set, rows);
        self.0.retain(|share| match &share.of {
            Of::Rows(set) => set
                .upgrade()
                .is_some_and(|set| !Arc::ptr_eq(&set, &part.set)),
            Of::Messages(_) => true,
        });
        self.0.push(Share {
            query: place,
            of: Of::Rows(Arc::downgrade(&part.set)),
            text,
        });
        true
    }

    /// What the query's last run said. False when it said nothing.
    pub(super) fn share_messages(&mut self, place: Place, query: &Query) -> bool {
        let Some(said) = Said::of(&query.results) else {
            return false;
        };
        self.0
            .retain(|share| share.query != place || matches!(share.of, Of::Rows(_)));
        self.0.push(Share {
            query: place,
            text: share_messages(&said.lines),
            of: Of::Messages(said),
        });
        true
    }

    /// Only the result that `query` shows.
    pub(super) fn stop_result(&mut self, place: Place, query: &Query) {
        let results = &query.results;
        if let Some(set) = results.sets.get(results.shown) {
            self.0.retain(|share| {
                share.query != place
                    || !matches!(&share.of, Of::Rows(of) if of.as_ptr() == Arc::as_ptr(set))
            });
        }
    }

    pub(super) fn stop_messages(&mut self, place: Place) {
        self.0
            .retain(|share| share.query != place || matches!(share.of, Of::Rows(_)));
    }

    /// Of the query. What the assistant already read stays in its conversation.
    pub(super) fn stop(&mut self, place: Place) {
        self.0.retain(|share| share.query != place);
    }

    pub(super) fn rows(&self, place: Place, set: &Arc<ResultSet>) -> Option<Arc<str>> {
        let share = self.0.iter().find(|share| {
            share.query == place
                && matches!(&share.of, Of::Rows(of) if of.as_ptr() == Arc::as_ptr(set))
        });
        Some(share?.text.clone())
    }

    pub(super) fn messages(&self, place: Place, results: &Results) -> Option<Arc<str>> {
        let now = Said::of(results)?;
        let share = self.0.iter().find(|share| {
            share.query == place && matches!(&share.of, Of::Messages(said) if *said == now)
        });
        Some(share?.text.clone())
    }
}
