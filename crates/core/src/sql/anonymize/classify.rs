//! From the description of a database to what each column seems to hold. In
//! doubt a column is undecided: changing one for nothing costs a click,
//! leaving one as is by mistake is the leak this is all about.

use std::collections::{BTreeMap, HashMap};

use super::{
    Column, ColumnId, DataType, Finding, ForeignKey, Group, Kind, Reason, Rule, SAMPLE_TEXT, Table,
    names, offered, shapes,
};

/// Under these values a sample doesn't confirm anything.
const ENOUGH: usize = 20;
/// Of each ten values, the ones that make something sure and the ones that
/// make it worth asking.
const SURE: usize = 8;
const SOME: usize = 3;
/// A longer text is written by hand.
const SHORT_TEXT: u32 = 255;
/// As one with these words, in a fifth of the sample.
const MANY_WORDS: usize = 4;

/// What can hardly be anything else, and what could.
const STRONG: [Kind; 4] = [Kind::Email, Kind::Identity, Kind::Account, Kind::Ip];
const WEAK: [Kind; 4] = [Kind::Phone, Kind::Person, Kind::Address, Kind::Identity];
/// Of those, the ones that tell a single person.
const SOMEONE: [Kind; 3] = [Kind::Phone, Kind::Person, Kind::Identity];

/// What each column of each table seems to hold, in their order. The columns
/// tied by foreign keys get a single answer. `year`: this one, at the server.
pub fn classify(tables: &[Table], keys: &[ForeignKey], year: u32) -> Vec<Vec<Finding>> {
    let groups = groups(tables, keys);
    let rules = common_rules(tables, &groups);
    let mut found: Vec<Vec<Finding>> = tables
        .iter()
        .enumerate()
        .map(|(table, described)| {
            let columns = 0..described.columns.len();
            let id = |column| ColumnId { table, column };
            columns
                .map(|column| alone(described, column, &rules[&id(column)], year))
                .collect()
        })
        .collect();
    ask_for_namesakes(tables, &mut found);
    for group in groups.iter().filter(|group| group.len() > 1) {
        let members: Vec<_> = group.iter().map(|id| &found[id.table][id.column]).collect();
        let mut agreed = agree(&members);
        for (at, id) in group.iter().enumerate() {
            agreed.follows = (at > 0).then_some(group[0]);
            found[id.table][id.column] = agreed.clone();
        }
    }
    found
}

/// The other columns to offer the choice made for one: they have its name and
/// its kind, aren't tied to another and can take a rule.
pub fn alike(tables: &[Table], found: &[Vec<Finding>], id: ColumnId) -> Vec<ColumnId> {
    let name = |id: ColumnId| tables[id.table].columns[id.column].name.to_lowercase();
    let same = |other: &ColumnId| {
        let theirs = &found[other.table][other.column];
        *other != id
            && theirs.kind == found[id.table][id.column].kind
            && theirs.follows.is_none()
            && name(*other) == name(id)
    };
    ids(tables).filter(same).collect()
}

fn ids(tables: &[Table]) -> impl Iterator<Item = ColumnId> {
    let tables = tables.iter().enumerate();
    tables.flat_map(|(table, described)| {
        (0..described.columns.len()).map(move |column| ColumnId { table, column })
    })
}

/// The columns tied by foreign keys, also through others; the one that decides
/// is first: one that is pointed to and points to none, or the first when they
/// go round in circles.
fn groups(tables: &[Table], keys: &[ForeignKey]) -> Vec<Vec<ColumnId>> {
    let mut group: BTreeMap<ColumnId, usize> =
        ids(tables).enumerate().map(|(at, id)| (id, at)).collect();
    let pairs = || {
        let pairs = keys.iter().flat_map(|key| &key.0);
        pairs.filter(|(from, to)| from != to)
    };
    for (from, to) in pairs() {
        // A table that wasn't described has nothing to decide.
        let (Some(&kept), Some(&gone)) = (group.get(to), group.get(from)) else {
            continue;
        };
        let moved = group.values_mut().filter(|group| **group == gone);
        moved.for_each(|group| *group = kept);
    }
    let mut groups: BTreeMap<usize, Vec<ColumnId>> = BTreeMap::new();
    for (id, group) in group {
        groups.entry(group).or_default().push(id);
    }
    let mut groups: Vec<_> = groups.into_values().collect();
    let points = |id: &ColumnId| pairs().any(|(from, _)| from == id);
    for group in groups.iter_mut().filter(|group| group.len() > 1) {
        let leader = group.iter().position(|id| !points(id)).unwrap_or(0);
        group[..=leader].rotate_right(1);
    }
    groups
}

/// The rules every column of a group can take. What one can't repeat, none of
/// them can.
fn common_rules(tables: &[Table], groups: &[Vec<ColumnId>]) -> HashMap<ColumnId, Vec<Rule>> {
    let mut rules = HashMap::new();
    for group in groups {
        let unique = group.iter().any(|id| {
            let mut unique = tables[id.table].unique.iter();
            unique.any(|columns| columns == &[id.column])
        });
        let mut common: Option<Vec<Rule>> = None;
        for id in group {
            let own = offered(&tables[id.table].columns[id.column], unique);
            common = Some(match common {
                Some(common) => common
                    .into_iter()
                    .filter(|rule| own.contains(rule))
                    .collect(),
                None => own,
            });
        }
        let common = common.unwrap_or_default();
        rules.extend(group.iter().map(|id| (*id, common.clone())));
    }
    rules
}

/// One answer for the columns of a group; the first is the one they point to.
fn agree(members: &[&Finding]) -> Finding {
    let leader = members[0];
    // Without values there is nothing to disagree with: what they have is in
    // the one they point to.
    let silent = |found: &Finding| {
        found.kind == Kind::Nothing && matches!(found.reason, Reason::NoValues | Reason::FewValues)
    };
    let others = members[1..].iter().copied().filter(|found| !silent(found));
    let said: Vec<_> = std::iter::once(leader).chain(others).collect();
    let changes = || {
        said.iter()
            .filter(|found| matches!(found.group, Group::Change(_)))
    };
    let undecided = said.iter().find(|found| found.group == Group::Undecided);
    let same = changes().all(|found| found.group == leader.group);
    match (leader.group, undecided, changes().next()) {
        (Group::Change(_), _, _) if same => leader.clone(),
        (_, Some(undecided), _) => (*undecided).clone(),
        (_, None, Some(change)) => Finding {
            group: Group::Undecided,
            reason: Reason::KeyDisagrees,
            ..(*change).clone()
        },
        (_, None, None) => leader.clone(),
    }
}

/// A column without signs, called as one whose data has them in another
/// table, is asked too.
fn ask_for_namesakes(tables: &[Table], found: &mut [Vec<Finding>]) {
    let key = |id: ColumnId| {
        let column = &tables[id.table].columns[id.column];
        let common = names::words(&column.name).is_common();
        let text = matches!(column.data, DataType::Text(_));
        (!common).then(|| (column.name.to_lowercase(), text))
    };
    let mut personal = HashMap::new();
    for id in ids(tables) {
        let found = &found[id.table][id.column];
        let by_data = matches!(
            found.reason,
            Reason::Sample | Reason::SomeValues | Reason::Contradiction
        );
        if let Some(key) = key(id).filter(|_| by_data) {
            personal.entry(key).or_insert(found.kind);
        }
    }
    for id in ids(tables) {
        let found = &mut found[id.table][id.column];
        if found.reason == Reason::NoSigns
            && let Some(kind) = key(id).and_then(|key| personal.get(&key))
        {
            found.kind = *kind;
            found.group = Group::Undecided;
            found.reason = Reason::SameName;
        }
    }
}

/// A column without looking at the others, but for the surnames of its table.
fn alone(table: &Table, at: usize, rules: &[Rule], year: u32) -> Finding {
    let column = &table.columns[at];
    let data = column.data;
    let sampled = column.sample.values();
    let values: Vec<String> = sampled
        .iter()
        .map(|value| shapes::written(data, value))
        .collect();
    let values: Vec<&str> = values.iter().map(String::as_str).collect();
    let finding = |kind, group, reason, matched| Finding {
        kind,
        group,
        reason,
        matched,
        values: values.len(),
        rules: rules.to_vec(),
        follows: None,
    };
    let stays = |reason| finding(Kind::Nothing, Group::Stays, reason, 0);
    let ask = |kind, reason, matched| finding(kind, Group::Undecided, reason, matched);
    let count = |is: &dyn Fn(&str) -> bool| values.iter().filter(|value| is(value)).count();
    let share = |matched: usize, of_ten: usize| matched * 10 >= values.len() * of_ten;
    let sure = |matched: usize| values.len() >= ENOUGH && share(matched, SURE);

    if column.computed || data == DataType::RowVersion {
        return stays(Reason::ServerWrites);
    }
    if column.empty {
        return stays(Reason::EmptyTable);
    }
    if column.encrypted {
        return ask(Kind::Opaque, Reason::Encrypted, 0);
    }
    match data {
        DataType::Xml => return ask(Kind::Xml, Reason::Xml, 0),
        DataType::Json => return ask(Kind::Json, Reason::Json, 0),
        DataType::Binary => return ask(Kind::Binary, Reason::Binary, 0),
        DataType::Opaque => return ask(Kind::Opaque, Reason::Unreadable, 0),
        _ => {}
    }

    let named = named(table, column, &values);
    if named == Some(Kind::Sensitive) {
        return ask(Kind::Sensitive, Reason::Sensitive, 0);
    }
    if values.is_empty() && (named.is_some() || may_identify(data)) {
        return ask(named.unwrap_or(Kind::Nothing), Reason::NoValues, 0);
    }
    if data == DataType::Date && named.is_none() {
        let matched = shapes::births(&values, year);
        if matched > 0 {
            return ask(Kind::Birth, Reason::LooksLikeBirths, matched);
        }
    }
    if !may_identify(data) && named.is_none() {
        return stays(Reason::NoSigns);
    }
    if values.iter().any(|value| value.starts_with(['{', '['])) {
        return ask(Kind::Json, Reason::Json, 0);
    }
    if values.iter().any(|value| value.starts_with('<')) {
        return ask(Kind::Xml, Reason::Xml, 0);
    }

    let foreign = count(&shapes::is_other_script);
    if foreign > 0 {
        let kind = named.unwrap_or(Kind::Nothing);
        return ask(kind, Reason::OtherScript, foreign);
    }

    let strong = most(&STRONG, |kind| {
        count(&|value| shapes::is_strong(kind, value, false))
    });
    let strong = strong.filter(|(_, matched)| sure(*matched));
    let can = |kind: Kind| kind.rule().filter(|rule| rules.contains(rule));
    // A user name that is an email is one.
    let named = named.filter(|kind| {
        *kind != Kind::Username || strong.is_none_or(|(strong, _)| strong != Kind::Email)
    });
    if let Some(kind) = named {
        let Some(rule) = kind.rule() else {
            let reason = match kind {
                Kind::FreeText => Reason::FreeText,
                _ => Reason::MayNameSomeone,
            };
            return ask(kind, reason, 0);
        };
        if let Some((_, matched)) = strong.filter(|(strong, _)| strong.rule() != Some(rule)) {
            return ask(kind, Reason::Contradiction, matched);
        }
        if can(kind).is_none() {
            return ask(kind, Reason::DoesNotFit, 0);
        }
        let mut matched = count(&|value| shapes::agrees(kind, value));
        if matches!(kind, Kind::Person | Kind::Given | Kind::Surname) {
            // `Silla ejecutiva` could be one: some have to be of the region.
            let known = count(&shapes::has_known_name);
            matched = if share(known, SOME) { matched } else { known };
        }
        return if sure(matched) {
            finding(kind, Group::Change(rule), Reason::NameAndSample, matched)
        } else if values.len() < ENOUGH {
            ask(kind, Reason::FewValues, matched)
        } else {
            ask(kind, Reason::OnlyName, matched)
        };
    }

    if let Some((kind, matched)) = strong {
        return match can(kind) {
            Some(rule) => finding(kind, Group::Change(rule), Reason::Sample, matched),
            None => ask(kind, Reason::DoesNotFit, matched),
        };
    }
    let inside = most(&STRONG, |kind| {
        count(&|value| shapes::is_strong(kind, value, true))
    });
    if let Some((kind, matched)) = inside {
        return ask(kind, Reason::SomeValues, matched);
    }
    let weak = |kind| count(&|value| shapes::is_weak(kind, value));
    let text = matches!(data, DataType::Text(_));
    // In a text, one is enough; a number of eight digits may be anything.
    let someone = most(&SOMEONE, weak).filter(|_| text);
    let weak = most(&WEAK, weak).filter(|(_, matched)| share(*matched, SOME));
    if let Some((kind, matched)) = weak.or(someone) {
        return ask(kind, Reason::SomeValues, matched);
    }
    if let DataType::Text(length) = data {
        let by_hand = count(&|value| {
            shapes::word_count(value) >= MANY_WORDS || value.chars().count() >= SAMPLE_TEXT
        });
        if length.is_none_or(|length| length > SHORT_TEXT) || share(by_hand, 2) {
            return ask(Kind::FreeText, Reason::FreeText, by_hand);
        }
        if values.len() < ENOUGH && table.rows > column.sample.rows() as u64 {
            return ask(Kind::Nothing, Reason::FewValues, 0);
        }
    }
    stays(Reason::NoSigns)
}

/// What a column's name says of it.
fn named(table: &Table, column: &Column, values: &[&str]) -> Option<Kind> {
    let words = names::words(&column.name);
    let kind = words.kind(column.data)?;
    let number = !matches!(column.data, DataType::Text(_) | DataType::Date);
    let digits = |value: &&str| value.bytes().filter(u8::is_ascii_digit).count();
    // `CuentaId`: the key of an account, not its number.
    if number
        && kind != Kind::Sensitive
        && words.refers()
        && !values.is_empty()
        && values.iter().map(digits).max() < Some(7)
    {
        return None;
    }
    let is_surname =
        |column: &Column| names::words(&column.name).kind(column.data) == Some(Kind::Surname);
    let given =
        kind == Kind::Person && words.is_plain_name() && table.columns.iter().any(is_surname);
    Some(if given { Kind::Given } else { kind })
}

/// Whether someone's number or name fits in it, so that no values in the
/// sample means nothing.
fn may_identify(data: DataType) -> bool {
    match data {
        DataType::Text(_) | DataType::Float => true,
        DataType::Integer(max) => max >= shapes::SHORTEST_PHONE,
        DataType::Decimal { precision, .. } => precision >= 7,
        _ => false,
    }
}

/// The kind with the most values, the first of them on a tie.
fn most(kinds: &[Kind], count: impl Fn(Kind) -> usize) -> Option<(Kind, usize)> {
    let counts = kinds.iter().map(|kind| (*kind, count(*kind)));
    let most = counts.rev().max_by_key(|(_, matched)| *matched);
    most.filter(|(_, matched)| *matched > 0)
}
