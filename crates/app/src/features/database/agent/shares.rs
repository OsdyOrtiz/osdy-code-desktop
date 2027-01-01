//! What the person shared with the assistant: samples taken when they pressed
//! Share, each only as long as its result is the one shown, or its run the last
//! one. What the card says and what is sent both come from [`Shares::read`].

use std::sync::{Arc, Weak};

use gentle_core::sql::plan::Plan;

use gentle_core::sql::agent::{Sample, share_messages};
use gentle_core::sql::results::ResultSet;
use gpui_kit::{App, EntityId, Subscription};

use crate::features::database::query::Query;
use crate::features::database::results::Entry;

/// A query: its server's view and its id there.
pub(super) type Place = (EntityId, usize);

#[derive(Default)]
pub(super) struct Shares(Vec<Share>);

pub(super) struct Share {
    query: Place,
    of: Of,
    pub(super) text: Arc<str>,
    /// Ends it when its view changes, so that it doesn't come back.
    _watch: Subscription,
}

enum Of {
    /// Weak: it isn't kept for this, and no other result can pass for it.
    Rows {
        set: Weak<ResultSet>,
        /// What its filter left, by [`Results::filtering`].
        filtering: Option<usize>,
        /// How many of them the text has.
        count: usize,
    },
    /// The run they are of, by [`Query::ended`], and how many they were.
    Messages { run: usize, count: usize },
    /// A statement of a plan.
    Plan { plan: Weak<Plan>, statement: usize },
}

impl Of {
    /// Whether it is what `query` shows.
    fn is_shown(&self, query: &Query) -> bool {
        let results = &query.results;
        match self {
            Self::Rows { set, filtering, .. } => {
                let shown = results.sets.get(results.shown);
                shown.is_some_and(|shown| Arc::as_ptr(shown) == set.as_ptr())
                    && results.filtering() == *filtering
            }
            Self::Messages { run, count } => {
                has_messages(query) && query.ended == *run && results.messages.len() == *count
            }
            Self::Plan { plan, statement } => query.plan.shown().is_some_and(|shown| {
                Arc::as_ptr(&shown.plan) == plan.as_ptr() && shown.statement == *statement
            }),
        }
    }
}

/// Once a run ends, if it said something.
pub(super) fn has_messages(query: &Query) -> bool {
    query.results.finished.is_some() && !query.results.messages.is_empty()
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

impl Share {
    /// How many rows it has; none when it is of messages.
    pub(super) fn count(&self) -> usize {
        match self.of {
            Of::Rows { count, .. } => count,
            Of::Messages { .. } | Of::Plan { .. } => 0,
        }
    }
}

impl Shares {
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    /// The result that `query` shows, as its filter leaves it, if there is one.
    pub(super) fn share_result(
        &mut self,
        place: Place,
        query: &Query,
        watch: Subscription,
        cx: &App,
    ) {
        let results = &query.results;
        let (Some(set), Some(Sample { text, rows })) =
            (results.sets.get(results.shown), results.sample(cx))
        else {
            return;
        };
        self.stop_result(place);
        self.0.push(Share {
            query: place,
            of: Of::Rows {
                set: Arc::downgrade(set),
                filtering: results.filtering(),
                count: rows,
            },
            text,
            _watch: watch,
        });
    }

    /// What the query's last run said, if it said something.
    pub(super) fn share_messages(&mut self, place: Place, query: &Query, watch: Subscription) {
        if !has_messages(query) {
            return;
        }
        let lines: Vec<_> = query.results.messages.iter().map(line).collect();
        self.stop_messages(place);
        self.0.push(Share {
            query: place,
            of: Of::Messages {
                run: query.ended,
                count: lines.len(),
            },
            text: share_messages(&lines),
            _watch: watch,
        });
    }

    /// The plan that `query` shows, in the words the person was asked about.
    pub(super) fn share_plan(
        &mut self,
        place: Place,
        query: &Query,
        text: Arc<str>,
        watch: Subscription,
    ) {
        let Some(shown) = query.plan.shown() else {
            return;
        };
        self.0
            .retain(|share| share.query != place || !matches!(share.of, Of::Plan { .. }));
        self.0.push(Share {
            query: place,
            of: Of::Plan {
                plan: Arc::downgrade(&shown.plan),
                statement: shown.statement,
            },
            text,
            _watch: watch,
        });
    }

    pub(super) fn stop_result(&mut self, place: Place) {
        self.0
            .retain(|share| share.query != place || !matches!(share.of, Of::Rows { .. }));
    }

    pub(super) fn stop_messages(&mut self, place: Place) {
        self.0
            .retain(|share| share.query != place || !matches!(share.of, Of::Messages { .. }));
    }

    /// Of the query. What the assistant already read stays in its conversation.
    pub(super) fn stop(&mut self, place: Place) {
        self.0.retain(|share| share.query != place);
    }

    /// End those of `view` whose result or run isn't what their query shows, or
    /// whose query was closed; whether one did.
    pub(super) fn settle(&mut self, view: EntityId, queries: &[Query]) -> bool {
        let before = self.0.len();
        self.0.retain(|share| {
            let query = || queries.iter().find(|query| query.id == share.query.1);
            share.query.0 != view || query().is_some_and(|query| share.of.is_shown(query))
        });
        self.0.len() < before
    }

    /// What the assistant can read of `query`: the rows of the result it shows,
    /// and its last run's messages.
    pub(super) fn read(&self, place: Place, query: &Query) -> [Option<&Share>; 2] {
        [
            self.find(place, query, |of| matches!(of, Of::Rows { .. })),
            self.find(place, query, |of| matches!(of, Of::Messages { .. })),
        ]
    }

    /// The same of the plan it shows.
    pub(super) fn read_plan(&self, place: Place, query: &Query) -> Option<&Share> {
        self.find(place, query, |of| matches!(of, Of::Plan { .. }))
    }

    fn find(&self, place: Place, query: &Query, what: fn(&Of) -> bool) -> Option<&Share> {
        let mut shares = self.0.iter();
        shares.find(|share| share.query == place && what(&share.of) && share.of.is_shown(query))
    }
}
