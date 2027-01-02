//! What is decided of each column, and what is still missing. It has no value
//! of them: those are only in the run.

use std::collections::{BTreeMap, BTreeSet};

use gentle_core::sql::anonymize::run::Run;
use gentle_core::sql::anonymize::saved::{Fit, Saved};
use gentle_core::sql::anonymize::script::{Decision, Problem, Trouble};
use gentle_core::sql::anonymize::{ColumnId, DataType, Finding, Group, Kind, Reason, Rule, alike};

use super::review::is_leak;
use crate::shared::i18n::t;

const KEEP: Decision = Decision::Rule(Rule::Keep);

/// What the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    All,
    Undecided,
    Change,
    Stay,
    /// The ones a saved configuration didn't have as they are now.
    New,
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
    /// The fixed texts that were looked for among the real values, with all
    /// that is decided now.
    passed: BTreeSet<ColumnId>,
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

/// What a person would likely choose to change it; `None` when it can't be.
pub(super) fn suggested(finding: &Finding) -> Option<Rule> {
    let wanted = match finding.kind {
        Kind::FreeText | Kind::Json | Kind::Xml | Kind::Binary | Kind::Opaque => Rule::Empty,
        Kind::Sensitive => Rule::Number,
        Kind::Username => Rule::Name,
        Kind::FileName => Rule::Fixed,
        // A code that is emptied says nothing to an application.
        Kind::Nothing => match finding.rules.contains(&Rule::Number) {
            true => Rule::Number,
            false => Rule::Date,
        },
        kind => kind.rule()?,
    };
    let mut rules = [wanted, Rule::Empty, Rule::Number, Rule::Date].into_iter();
    rules.find(|rule| finding.rules.contains(rule))
}

/// What a person chose by its name: a fixed text begins with one.
pub(super) fn chosen(rule: Rule) -> Decision {
    match rule {
        Rule::Fixed => Decision::Fixed(t("Reserved").into()),
        rule => Decision::Rule(rule),
    }
}

pub(super) fn can_change(run: &Run, id: ColumnId) -> bool {
    finding(run, id)
        .rules
        .iter()
        .any(|rule| *rule != Rule::Keep)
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
            passed: BTreeSet::new(),
        };
        choices.ask(run);
        choices
    }

    /// Other tables may be copied now.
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
        (self.asked, self.followers) = (asked.into_iter().collect(), followers);
        self.passed.clear();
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
        tab == match self.changes(run, id) {
            _ if tab == Tab::All => tab,
            None => Tab::Undecided,
            Some(false) => Tab::Stay,
            Some(true) => Tab::Change,
        }
    }

    /// Whether it changes; `None` if nobody decided.
    fn changes(&self, run: &Run, id: ColumnId) -> Option<bool> {
        self.of(run, id).map(|decision| *decision != KEEP)
    }

    /// The same of several, without the ones that can't change; `None` too when
    /// some do and some don't.
    pub(super) fn all_change(&self, run: &Run, ids: &[ColumnId]) -> Option<bool> {
        let can = ids.iter().filter(|id| can_change(run, **id));
        let mut each = can.map(|id| self.changes(run, *id));
        let first = each.next().unwrap_or(Some(false))?;
        each.all(|one| one == Some(first)).then_some(first)
    }

    /// The ones that stay as they are though they may be personal, with the
    /// ones that go with them.
    pub(super) fn personal(&self, run: &Run) -> usize {
        let stay = self.asked.iter().filter(|id| {
            finding(run, **id).may_be_personal() && self.changes(run, **id) == Some(false)
        });
        stay.map(|id| 1 + self.followers.get(id).map_or(0, Vec::len))
            .sum()
    }

    /// All of them change, each as it did or as it is suggested; or none does.
    pub(super) fn check(&mut self, run: &Run, ids: &[ColumnId], on: bool) {
        for id in ids {
            let rule = match on {
                true if self.changes(run, *id) == Some(true) => continue,
                true => suggested(finding(run, *id)),
                false => Some(Rule::Keep),
            };
            if let Some(rule) = rule {
                self.decide(run, &[*id], &chosen(rule));
            }
        }
    }

    /// The undecided ones, the ones that change and the ones that stay.
    pub(super) fn counts(&self, run: &Run) -> [usize; 3] {
        let mut counts = [0; 3];
        for id in &self.asked {
            let at = match self.changes(run, *id) {
                None => 0,
                Some(true) => 1,
                Some(false) => 2,
            };
            counts[at] += 1;
        }
        counts
    }

    /// Whether nothing is missing to go on.
    pub(super) fn is_whole(&self, run: &Run) -> bool {
        self.asked.iter().all(|id| self.of(run, *id).is_some())
    }

    /// The ones of `columns` that can take it do.
    pub(super) fn decide(&mut self, run: &Run, columns: &[ColumnId], decision: &Decision) {
        // Other values are looked for with other decisions.
        self.passed.clear();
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
        self.passed.clear();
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

    /// The run looked for the fixed texts, and this is all that it found.
    pub(super) fn looked_for(&mut self, run: &Run, found: &[(Problem, u64)]) {
        let has_value = |id: &ColumnId| {
            let mut found = found.iter();
            found.any(|(one, _)| is_leak(one.trouble) && one.columns.contains(id))
        };
        let asked = self.asked.iter().copied();
        let passed = asked.filter(|id| self.has_text(run, *id) && !has_value(id));
        self.passed = passed.collect();
    }

    fn has_text(&self, run: &Run, id: ColumnId) -> bool {
        matches!(self.of(run, id), Some(Decision::Fixed(_)))
    }

    /// The fixed texts that aren't saved yet.
    pub(super) fn unchecked_texts(&self, run: &Run) -> usize {
        let asked = self.asked.iter();
        asked
            .filter(|id| self.has_text(run, **id) && !self.passed.contains(id))
            .count()
    }

    /// To be written on this computer, without its day.
    pub(super) fn to_save(&self, run: &Run) -> Saved {
        Saved::new(
            String::new(),
            run.tables(),
            &run.types(),
            run.findings(),
            |id| self.of(run, id),
            |id| self.passed.contains(&id),
        )
    }

    /// What was saved, over what is proposed today.
    pub(super) fn take(&mut self, run: &Run, fit: &Fit) {
        *self = Self::new(run);
        for (id, way) in &fit.ways {
            match way {
                Some(way) => self.decide(run, &[*id], way),
                None => self.chosen[id.table][id.column] = None,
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
