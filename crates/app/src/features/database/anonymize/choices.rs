//! What is decided of each column, and what is still missing. It has no value
//! of them: those are only in the run.

use std::collections::{BTreeMap, BTreeSet};

use gentle_core::sql::anonymize::run::Run;
use gentle_core::sql::anonymize::script::{Decision, Problem, Trouble};
use gentle_core::sql::anonymize::{ColumnId, DataType, Finding, Group, Kind, Reason, Rule, alike};

/// The lists of columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Undecided,
    Change,
    Stay,
    /// What isn't copied, which isn't of columns.
    Left,
}

/// The same for the columns that are called as the one just decided.
pub(super) struct Offer {
    pub(super) name: String,
    pub(super) decision: Decision,
    pub(super) columns: Vec<ColumnId>,
}

pub(super) struct Choices {
    /// For each column, but the ones that follow another.
    chosen: Vec<Vec<Option<Decision>>>,
    /// The ones somebody has to decide, in order.
    pub(super) asked: Vec<ColumnId>,
    /// The ones that go with another one.
    pub(super) followers: BTreeMap<ColumnId, Vec<ColumnId>>,
    /// What was found in the ones that are asked again.
    pub(super) troubles: BTreeMap<ColumnId, Vec<(Trouble, u64)>>,
    /// The person confirmed the ones that change, and the ones that stay.
    pub(super) changes_confirmed: bool,
    pub(super) stays_confirmed: bool,
}

/// What the server writes by itself.
fn is_servers(run: &Run, id: ColumnId) -> bool {
    let column = &run.tables()[id.table].columns[id.column];
    column.computed || column.data == DataType::RowVersion
}

pub(super) fn finding(run: &Run, id: ColumnId) -> &Finding {
    &run.findings()[id.table][id.column]
}

/// The one that decides for it.
pub(super) fn leader(run: &Run, id: ColumnId) -> ColumnId {
    finding(run, id).follows.unwrap_or(id)
}

/// The characters of its type; `None` when it has no end or isn't a text.
fn room(run: &Run, id: ColumnId) -> Option<usize> {
    match run.tables()[id.table].columns[id.column].data {
        DataType::Text(room) => room.map(|room| room as usize),
        _ => None,
    }
}

/// What a person would likely choose where nothing is proposed.
pub(super) fn suggested(finding: &Finding) -> Option<Rule> {
    let wanted = match finding.kind {
        Kind::FreeText | Kind::Json | Kind::Xml | Kind::Binary | Kind::Opaque => Rule::Empty,
        Kind::Sensitive => Rule::Number,
        Kind::Username => Rule::Name,
        Kind::FileName => Rule::Fixed,
        Kind::Nothing => return None,
        kind => kind.rule()?,
    };
    let rules = [wanted, Rule::Empty].into_iter();
    rules.into_iter().find(|rule| finding.rules.contains(rule))
}

/// Whether the app isn't sure of what it is, more than of what to do with it.
pub(super) fn is_doubtful(finding: &Finding) -> bool {
    matches!(
        finding.reason,
        Reason::OnlyName | Reason::Contradiction | Reason::SomeValues | Reason::FewValues
    ) && finding.kind != Kind::Nothing
}

impl Choices {
    pub(super) fn new(run: &Run) -> Self {
        let findings = run.findings().iter();
        let chosen = findings.map(|table| {
            let proposed = table.iter().map(|found| match found.group {
                _ if found.follows.is_some() => None,
                Group::Undecided => None,
                Group::Change(rule) => Some(Decision::Rule(rule)),
                Group::Stays => Some(Decision::Rule(Rule::Keep)),
            });
            proposed.collect()
        });
        let mut choices = Self {
            chosen: chosen.collect(),
            asked: Vec::new(),
            followers: BTreeMap::new(),
            troubles: BTreeMap::new(),
            changes_confirmed: false,
            stays_confirmed: false,
        };
        choices.ask(run);
        choices
    }

    /// Other tables may be copied now. Whether there is something more to
    /// decide: then nothing is confirmed any more.
    pub(super) fn ask(&mut self, run: &Run) {
        let copied = run.copied();
        let (mut asked, mut followers) = (BTreeSet::new(), BTreeMap::<_, Vec<_>>::new());
        for (table, described) in run.tables().iter().enumerate() {
            if !copied[table] {
                continue;
            }
            for column in 0..described.columns.len() {
                let id = ColumnId { table, column };
                if is_servers(run, id) {
                    continue;
                }
                let leads = leader(run, id);
                asked.insert(leads);
                if leads != id {
                    followers.entry(leads).or_default().push(id);
                }
            }
        }
        let asked: Vec<_> = asked.into_iter().collect();
        if asked.iter().any(|id| !self.asked.contains(id)) {
            self.changes_confirmed = false;
            self.stays_confirmed = false;
        }
        (self.asked, self.followers) = (asked, followers);
    }

    /// `None` also for one that says too little: a fixed text without it.
    pub(super) fn of(&self, run: &Run, id: ColumnId) -> Option<&Decision> {
        let chosen = self.shown(run, id)?;
        match chosen {
            Decision::Fixed(text) if text.is_empty() => None,
            chosen => Some(chosen),
        }
    }

    /// As it was chosen, finished or not.
    pub(super) fn shown(&self, run: &Run, id: ColumnId) -> Option<&Decision> {
        let id = leader(run, id);
        self.chosen[id.table][id.column].as_ref()
    }

    /// Of the ones that are asked.
    pub(super) fn in_tab(&self, run: &Run, tab: Tab, id: ColumnId) -> bool {
        let decision = self.of(run, id);
        tab == match decision {
            None => Tab::Undecided,
            Some(Decision::Rule(Rule::Keep)) => Tab::Stay,
            Some(_) => Tab::Change,
        }
    }

    /// The undecided ones, the ones that change and the ones that stay.
    pub(super) fn counts(&self, run: &Run) -> [usize; 3] {
        let mut counts = [0; 3];
        for id in &self.asked {
            let at = match self.of(run, *id) {
                None => 0,
                Some(Decision::Rule(Rule::Keep)) => 2,
                Some(_) => 1,
            };
            counts[at] += 1;
        }
        counts
    }

    /// Whether nothing is missing to go on.
    pub(super) fn is_whole(&self, run: &Run) -> bool {
        let [undecided, changed, stays] = self.counts(run);
        undecided == 0
            && (changed == 0 || self.changes_confirmed)
            && (stays == 0 || self.stays_confirmed)
    }

    /// The ones of `columns` that can take it do.
    pub(super) fn decide(&mut self, run: &Run, columns: &[ColumnId], decision: &Decision) {
        for id in columns {
            let found = finding(run, *id);
            let rule = match decision {
                Decision::Rule(rule) => *rule,
                Decision::Fixed(_) => Rule::Fixed,
            };
            if found.follows.is_some() || !found.rules.contains(&rule) {
                continue;
            }
            let own = match (decision, room(run, *id)) {
                // Each as long as it can take.
                (Decision::Fixed(text), Some(room)) => {
                    let mut left = room;
                    let fits = text.chars().take_while(|c| {
                        let fits = left >= c.len_utf16();
                        left = left.saturating_sub(c.len_utf16());
                        fits
                    });
                    Decision::Fixed(fits.collect())
                }
                _ => decision.clone(),
            };
            self.chosen[id.table][id.column] = Some(own);
            self.troubles.remove(id);
        }
    }

    /// The other ones with its name that could be decided as it was.
    pub(super) fn offer(&self, run: &Run, id: ColumnId) -> Option<Offer> {
        let decision = self.of(run, id)?;
        let rule = match decision {
            Decision::Rule(rule) => *rule,
            Decision::Fixed(_) => Rule::Fixed,
        };
        let mut columns = alike(run.tables(), run.findings(), id);
        columns.retain(|other| {
            self.asked.contains(other)
                && finding(run, *other).rules.contains(&rule)
                && self.of(run, *other) != Some(decision)
        });
        (!columns.is_empty()).then(|| Offer {
            name: run.tables()[id.table].columns[id.column].name.clone(),
            decision: decision.clone(),
            columns,
        })
    }

    /// Nobody decided the columns of these any more.
    pub(super) fn ask_again(&mut self, run: &Run, found: &[(Problem, u64)]) {
        for (problem, times) in found {
            for id in &problem.columns {
                let id = leader(run, *id);
                self.chosen[id.table][id.column] = None;
                let told = self.troubles.entry(id).or_default();
                if !told.contains(&(problem.trouble, *times)) {
                    told.push((problem.trouble, *times));
                }
            }
        }
    }

    /// Tells the run all of it.
    pub(super) fn tell(&self, run: &mut Run) {
        for id in &self.asked {
            let decision = self.of(run, *id).cloned();
            run.decide(&[*id], decision.as_ref());
        }
    }
}
