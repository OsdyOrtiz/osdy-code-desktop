//! A result as a chart: which columns, added up how, and its axes.
//!
//! [`Choice::automatic`] picks what to draw, the person changes it, and
//! [`Chart::new`] works it out. Any column can be X; [`measures`] can be Y.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::results::ResultSet;
use crate::genui::chart::Axis;
use crate::genui::timeline::{month_label_in, short_date_in};
use crate::i18n::Language;
use crate::usage::stats::{decimal_in, parse_day_key};
use crate::usage::time::{civil_from_days, parse_iso_ms};

/// The categories that show before "see all", and the dates drawn as bars
/// before they become a line.
pub const CAP: usize = 12;
/// The most columns one chart has in Y.
pub const MAX_Y: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bars,
    Horizontal,
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Y {
    /// How many rows there are, whatever the [`Aggregate`].
    Rows,
    Column(usize),
}

/// What is drawn for the rows with the same X. As in SQL, `NULL` doesn't count;
/// with nothing but `NULL` there is no value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aggregate {
    Sum,
    Average,
    Min,
    Max,
    /// The values that aren't `NULL`.
    Count,
}

/// What to draw. Its columns are places in the result it was made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub kind: Kind,
    pub x: usize,
    /// From one to [`MAX_Y`].
    pub y: Vec<Y>,
    pub aggregate: Aggregate,
    /// Every category and not only the [`CAP`] largest.
    pub all: bool,
}

/// Why nothing is drawn without asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    Rows,
    /// No numeric column. What can be drawn instead: the rows of each value.
    Numbers(Choice),
}

/// What can be Y: the numeric columns, then counting the rows.
pub fn measures(set: &ResultSet) -> Vec<Y> {
    let columns = (0..set.columns.len()).filter(|at| set.is_number(*at));
    columns.map(Y::Column).chain([Y::Rows]).collect()
}

impl Choice {
    /// X is the first column that isn't a number, and Y the first number with
    /// up to two more of its kind (whole, or with decimals).
    ///
    /// Numbers that only name something (ids, codes, the year) are never Y here:
    /// with no others, the rows are counted. With nothing but numbers, X is the
    /// first of those, or else the first column.
    pub fn automatic(set: &ResultSet) -> Result<Self, Missing> {
        if set.rows.is_empty() {
            return Err(Missing::Rows);
        }
        let columns = 0..set.columns.len();
        if !columns.clone().any(|at| set.is_number(at)) {
            return Err(Missing::Numbers(Self::counting(set)));
        }
        let x = (columns.clone().find(|at| !set.is_number(*at)))
            .or_else(|| columns.clone().find(|at| names_something(set, *at)))
            .unwrap_or_default();
        let mut y: Vec<_> = columns
            .filter(|at| *at != x && set.is_number(*at) && !names_something(set, *at))
            .collect();
        let Some(first) = y.first() else {
            return Ok(Self::counting(set));
        };
        let kind = whole(set, *first);
        y.retain(|at| whole(set, *at) == kind);
        y.truncate(3);
        Ok(Self::new(set, x, y.into_iter().map(Y::Column).collect()))
    }

    /// The rows of each value of the first column with repeated ones that aren't
    /// all the same: counting names that are unique says nothing.
    fn counting(set: &ResultSet) -> Self {
        let columns = 0..set.columns.len();
        let texts = columns.clone().filter(|at| !set.is_number(*at));
        let ids = columns.filter(|at| set.is_number(*at) && names_something(set, *at));
        let columns: Vec<_> = texts.chain(ids).collect();
        let repeats = |at: &&usize| (2..set.rows.len()).contains(&distinct(set, **at));
        let x = columns.iter().find(repeats).or(columns.first());
        Self::new(set, x.copied().unwrap_or_default(), vec![Y::Rows])
    }

    /// Names in horizontal bars; what has an order in bars, and in a line when
    /// there are more than [`CAP`].
    fn new(set: &ResultSet, x: usize, y: Vec<Y>) -> Self {
        let kind = match Scale::of(set, x) {
            Scale::Names => Kind::Horizontal,
            _ if distinct(set, x) > CAP => Kind::Line,
            _ => Kind::Bars,
        };
        Self {
            kind,
            x,
            y,
            aggregate: Aggregate::Sum,
            all: false,
        }
    }

    /// Adds a Y or takes it out; `false` if it would leave none or too many.
    pub fn toggle(&mut self, y: Y) -> bool {
        match self.y.iter().position(|other| *other == y) {
            Some(_) if self.y.len() == 1 => return false,
            Some(at) => drop(self.y.remove(at)),
            None if self.y.len() == MAX_Y => return false,
            None => self.y.push(y),
        }
        true
    }
}

/// Whether a column of numbers names something instead of measuring it, going
/// by its name ([`is_id`], [`is_period`]): adding those up means nothing.
fn names_something(set: &ResultSet, column: usize) -> bool {
    is_id(&set.columns[column]) || is_period(&set.columns[column])
}

/// A part of a date, and nothing else: `anio` but not `total_anio`.
fn is_period(name: &str) -> bool {
    const PERIODS: [&str; 14] = [
        "anio",
        "año",
        "year",
        "mes",
        "month",
        "dia",
        "día",
        "day",
        "semana",
        "week",
        "trimestre",
        "quarter",
        "hora",
        "hour",
    ];
    PERIODS.contains(&&*name.trim().to_lowercase())
}

/// A name that starts or ends with the word id or code (`Id`, `ClienteId`,
/// `id_cliente`, `CodigoPostal`), or that is just a number or a folio.
fn is_id(name: &str) -> bool {
    const ENDS: [&str; 5] = ["id", "codigo", "código", "cod", "code"];
    const WHOLE: [&str; 5] = ["numero", "número", "nro", "number", "folio"];
    let mut words = vec![String::new()];
    let letters: Vec<_> = name.chars().collect();
    for (at, letter) in letters.iter().enumerate() {
        // `ClienteId` and `IDCliente` are two words each.
        let after_lower = at > 0 && letters[at - 1].is_lowercase();
        let before_lower = letters.get(at + 1).is_some_and(|next| next.is_lowercase());
        let starts = letter.is_uppercase() && (after_lower || before_lower);
        if starts || !letter.is_alphanumeric() {
            words.push(String::new());
        }
        if letter.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(letter.to_lowercase());
        }
    }
    words.retain(|word| !word.is_empty());
    match words.as_slice() {
        [] => false,
        [word] => [&ENDS[..], &WHOLE[..]].concat().contains(&&**word),
        [first, .., last] => ENDS.contains(&&**first) || ENDS.contains(&&**last),
    }
}

fn values(set: &ResultSet, column: usize) -> impl Iterator<Item = &str> {
    (set.rows.iter()).filter_map(move |row| row[column].as_deref())
}

fn distinct(set: &ResultSet, column: usize) -> usize {
    values(set, column).collect::<HashSet<_>>().len()
}

fn whole(set: &ResultSet, column: usize) -> bool {
    values(set, column).all(|value| !value.contains(['.', 'E']))
}

/// How the values of X follow each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scale {
    /// Nothing but their place in the result, or their size.
    Names,
    Numbers,
    Dates {
        /// All of them the first of a month, at no time: the day isn't said.
        months: bool,
        /// Some isn't at midnight.
        times: bool,
    },
}

impl Scale {
    fn of(set: &ResultSet, column: usize) -> Self {
        if values(set, column).next().is_none() {
            return Self::Names;
        }
        if set.is_number(column) {
            return if is_id(&set.columns[column]) {
                Self::Names
            } else {
                Self::Numbers
            };
        }
        let (mut months, mut times) = (true, false);
        for value in values(set, column) {
            let Some((day, time, _)) = date(value) else {
                return Self::Names;
            };
            months &= civil_from_days(day).2 == 1;
            times |= time.contains(|digit| ('1'..='9').contains(&digit));
        }
        Self::Dates {
            months: months && !times,
            times,
        }
    }
}

/// The day, the time and the offset of a date as the driver writes it:
/// `2024-01-31`, `2024-01-31 10:20:00.000`, `2024-01-31 10:20:00 +02:00`.
fn date(text: &str) -> Option<(i64, &str, &str)> {
    let day = parse_day_key(text.get(..10)?)?;
    let Some(rest) = text[10..].strip_prefix(' ') else {
        return (text.len() == 10).then_some((day, "", ""));
    };
    let (time, offset) = rest.split_once(' ').unwrap_or((rest, ""));
    parse_iso_ms(&text[..11 + time.len()])?;
    (offset.is_empty() || offset.starts_with(['+', '-'])).then_some((day, time, offset))
}

/// A value drawn: exact while its decimals allow it (as SQL Server's
/// `decimal(38)` does), a float beyond that and for averages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Amount {
    /// `units` with the point `scale` digits from its end.
    Exact {
        units: i128,
        scale: u32,
    },
    Float(f64),
}

impl Amount {
    const ONE: Self = Self::Exact { units: 1, scale: 0 };

    fn parse(text: &str) -> Option<Self> {
        let (whole, decimals) = text.split_once('.').unwrap_or((text, ""));
        let digits = [whole, decimals].concat();
        match digits.parse() {
            Ok(units) => Some(Self::Exact {
                units,
                scale: decimals.len() as u32,
            }),
            Err(_) => text.parse().ok().map(Self::Float),
        }
    }

    /// Where it is drawn.
    pub fn number(self) -> f64 {
        match self {
            Self::Exact { units, scale } => units as f64 / 10f64.powi(scale as i32),
            Self::Float(number) => number,
        }
    }

    /// Both with the same decimals, if they fit.
    fn aligned(self, other: Self) -> Option<(i128, i128, u32)> {
        let (Self::Exact { units: a, scale: m }, Self::Exact { units: b, scale: n }) =
            (self, other)
        else {
            return None;
        };
        let scale = m.max(n);
        let widen = |units: i128, by| units.checked_mul(10i128.checked_pow(scale - by)?);
        Some((widen(a, m)?, widen(b, n)?, scale))
    }

    fn plus(self, other: Self) -> Self {
        let exact = self.aligned(other).and_then(|(a, b, scale)| {
            let units = a.checked_add(b)?;
            Some(Self::Exact { units, scale })
        });
        exact.unwrap_or_else(|| {
            let sum = self.number() + other.number();
            Self::Float(sum.clamp(f64::MIN, f64::MAX))
        })
    }

    fn compare(self, other: Self) -> Ordering {
        match self.aligned(other) {
            Some((a, b, _)) => a.cmp(&b),
            None => self.number().total_cmp(&other.number()),
        }
    }

    /// Every digit that isn't a needless zero, and at least cents when it has
    /// decimals: `842,000.50`, `1,234.5678`. An average, to the
    /// cent, or with three digits below one.
    pub fn full(self, language: Language) -> String {
        let Self::Exact { units, scale } = self else {
            let number = self.number();
            return scientific(number)
                .unwrap_or_else(|| rounded(language, number, places(number).max(2)));
        };
        let scale = scale as usize;
        let digits = format!("{:0>width$}", units.unsigned_abs(), width = scale + 1);
        let (whole, decimals) = digits.split_at(digits.len() - scale);
        let kept = decimals.trim_end_matches('0').len().max(scale.min(2));
        let mut text = String::from(if units < 0 { "-" } else { "" });
        for (at, digit) in whole.chars().enumerate() {
            // As `decimal_in`, which would round it to a float.
            if language == Language::Spanish && at > 0 && (whole.len() - at).is_multiple_of(3) {
                text.push(',');
            }
            text.push(digit);
        }
        if kept > 0 {
            text.push('.');
            text.push_str(&decimals[..kept]);
        }
        text
    }
}

/// The decimals that leave three digits that say something.
fn places(number: f64) -> usize {
    if number == 0. {
        return 0;
    }
    (2. - number.abs().log10().floor()).max(0.) as usize
}

/// Half away from zero, as people round, and by the decimals it is written
/// with: a float's own aren't those, and `format!` rounds half to even.
fn rounded(language: Language, number: f64, decimals: usize) -> String {
    let number = match Amount::parse(&number.to_string()) {
        Some(Amount::Exact { units, scale }) if scale as usize > decimals => {
            let step = 10i128.pow(scale - decimals as u32);
            let units = (units + units.signum() * step / 2) / step;
            let scale = decimals as u32;
            Amount::Exact { units, scale }.number()
        }
        _ => number,
    };
    decimal_in(language, number, decimals)
}

/// A number that would be mostly zeros: `1.2e300`.
fn scientific(number: f64) -> Option<String> {
    let plain = number == 0. || (1e-6..1e15).contains(&number.abs());
    (!plain).then(|| format!("{number:.1e}"))
}

/// A number for an axis, or next to its bar when it doesn't fit whole: `1.25 M`, `84.2 mil` (`84.2k` in
/// English), `950.5`, `0.025`.
pub fn short(language: Language, number: f64) -> String {
    if let Some(text) = scientific(number) {
        return text;
    }
    let spanish = language == Language::Spanish;
    let (number, decimals, unit) = match number.abs() {
        1e9.. if !spanish => (number / 1e9, 2, "B"),
        1e6.. => (number / 1e6, 2, if spanish { " M" } else { "M" }),
        1e4.. => (number / 1e3, 1, if spanish { " mil" } else { "k" }),
        // `-0.` is zero too.
        _ => (number + 0., places(number).max(1), ""),
    };
    let text = rounded(language, number, decimals);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}{unit}")
}

/// The values of a Y for some rows, added up as they come. Those of two
/// categories together are what their rows give, so an average is never the
/// average of averages.
#[derive(Clone, Copy, Default)]
struct Tally {
    count: u32,
    /// The sum, the least or the most.
    amount: Option<Amount>,
}

impl Tally {
    fn add(&mut self, other: Self, aggregate: Aggregate) {
        self.count += other.count;
        self.amount = match (self.amount, other.amount) {
            (Some(a), Some(b)) => Some(match aggregate {
                Aggregate::Min if b.compare(a).is_lt() => b,
                Aggregate::Max if b.compare(a).is_gt() => b,
                Aggregate::Min | Aggregate::Max => a,
                _ => a.plus(b),
            }),
            (a, b) => a.or(b),
        };
    }

    fn of(row: &[Option<String>], y: Y, aggregate: Aggregate) -> Self {
        let amount = match y {
            Y::Rows => Some(Amount::ONE),
            Y::Column(at) => match (&row[at], aggregate) {
                (None, Aggregate::Count) => Some(Amount::Exact { units: 0, scale: 0 }),
                (Some(_), Aggregate::Count) => Some(Amount::ONE),
                (value, _) => value.as_deref().and_then(Amount::parse),
            },
        };
        let count = u32::from(amount.is_some());
        Self { count, amount }
    }

    fn value(self, aggregate: Aggregate) -> Option<Amount> {
        let amount = self.amount?;
        Some(match aggregate {
            Aggregate::Average => Amount::Float(amount.number() / f64::from(self.count)),
            _ => amount,
        })
    }
}

/// How each Y is added up: the rows are always counted.
fn aggregate_of(choice: &Choice, y: Y) -> Aggregate {
    match y {
        Y::Rows => Aggregate::Count,
        Y::Column(_) => choice.aggregate,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// As the server sent it; `None` is `NULL`.
    pub x: Option<String>,
    /// One per Y of the choice. `None` has nothing to draw: a gap in a line.
    pub y: Vec<Option<Amount>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    /// Dates and numbers of X in their order; names by their first Y, the
    /// largest first, or in the result's order in a line.
    pub points: Vec<Point>,
    /// The different values of X, drawn or not.
    pub categories: usize,
    /// Some X is in several rows: the aggregate matters.
    pub repeats: bool,
    /// More than [`CAP`] names in bars: they can be cut or all seen.
    pub capped: bool,
    /// Each Y of the names left out, all together: the sum of their sums, the
    /// average of their rows, the least, the most or the count of them. Empty
    /// when none is.
    pub rest: Vec<Option<Amount>>,
    /// Rows left out because their X is `NULL`, which has no place among dates
    /// or numbers. Among names it is one more.
    pub without_x: usize,
    scale: Scale,
}

impl Chart {
    pub fn new(set: &ResultSet, choice: &Choice) -> Self {
        let scale = Scale::of(set, choice.x);
        let names = scale == Scale::Names;
        let order = match names {
            true => (0..set.rows.len()).collect(),
            false => set.sorted(choice.x, false),
        };
        let mut places = HashMap::new();
        let mut groups: Vec<(Option<&str>, Vec<Tally>)> = Vec::new();
        let mut without_x = 0;
        for row in order {
            let row = &set.rows[row];
            let x = row[choice.x].as_deref();
            if x.is_none() && !names {
                without_x += 1;
                continue;
            }
            let at = *places.entry(x).or_insert(groups.len());
            if at == groups.len() {
                groups.push((x, vec![Tally::default(); choice.y.len()]));
            }
            for (tally, y) in groups[at].1.iter_mut().zip(&choice.y) {
                let aggregate = aggregate_of(choice, *y);
                tally.add(Tally::of(row, *y, aggregate), aggregate);
            }
        }
        let worth = |tallies: &[Tally]| -> Vec<_> {
            let each = tallies.iter().zip(&choice.y);
            each.map(|(tally, y)| tally.value(aggregate_of(choice, *y)))
                .collect()
        };
        let categories = groups.len();
        let by_size = names && choice.kind != Kind::Line;
        if by_size {
            let mut sized: Vec<_> = (groups.into_iter())
                .map(|group| (worth(&group.1[..1])[0], group))
                .collect();
            sized.sort_by(|(a, _), (b, _)| match (a, b) {
                (Some(a), Some(b)) => b.compare(*a),
                _ => b.is_some().cmp(&a.is_some()),
            });
            groups = sized.into_iter().map(|(_, group)| group).collect();
        }
        let capped = by_size && categories > CAP;
        let mut rest = Vec::new();
        if capped && !choice.all {
            let mut others = vec![Tally::default(); choice.y.len()];
            for (_, tallies) in groups.drain(CAP..) {
                for ((other, tally), y) in others.iter_mut().zip(tallies).zip(&choice.y) {
                    other.add(tally, aggregate_of(choice, *y));
                }
            }
            rest = worth(&others);
        }
        let point = |(x, tallies): &(Option<&str>, Vec<Tally>)| Point {
            x: x.map(str::to_owned),
            y: worth(tallies),
        };
        Self {
            points: groups.iter().map(point).collect(),
            categories,
            repeats: categories < set.rows.len() - without_x,
            capped,
            rest,
            without_x,
            scale,
        }
    }

    fn amounts(&self) -> impl Iterator<Item = Amount> {
        self.points
            .iter()
            .flat_map(|point| &point.y)
            .flatten()
            .copied()
    }

    /// From zero, with about `count` round ticks; none between two whole numbers
    /// when that is all there is.
    pub fn axis(&self, count: usize) -> Axis {
        let numbers = self.amounts().map(Amount::number);
        let (low, high) = numbers.fold((0f64, 0f64), |(low, high), number| {
            (low.min(number), high.max(number))
        });
        let high = if low == high { 1. } else { high };
        let mut axis = Axis::nice(low, high, count);
        if (self.amounts()).all(|amount| matches!(amount, Amount::Exact { scale: 0, .. })) {
            axis.ticks.retain(|tick| tick.fract() == 0.);
        }
        axis
    }

    /// The first Y that can't be told from zero next to the others: sixty times
    /// less than the largest.
    pub fn too_small(&self) -> Option<usize> {
        let most = |y: usize| {
            let amounts = self.points.iter().filter_map(|point| point.y[y]);
            amounts.fold(0., |most, amount| amount.number().abs().max(most))
        };
        let sizes: Vec<_> = (0..self.points.first()?.y.len()).map(most).collect();
        let largest = sizes.iter().copied().fold(0., f64::max);
        sizes
            .iter()
            .position(|size| *size > 0. && size * 60. < largest)
    }

    /// The points a line needs to look the same in about `most` of them: the
    /// lowest and the highest of each stretch. Every one when there are fewer.
    pub fn outline(&self, y: usize, most: usize) -> Vec<usize> {
        if self.points.len() <= most {
            return (0..self.points.len()).collect();
        }
        let stretch = self.points.len().div_ceil((most / 2).max(1));
        let mut kept = Vec::new();
        for start in (0..self.points.len()).step_by(stretch) {
            let all = start..self.points.len().min(start + stretch);
            let value = |at: &usize| self.points[*at].y[y].map(Amount::number);
            let size =
                |a: &usize, b: &usize| value(a).partial_cmp(&value(b)).unwrap_or(Ordering::Equal);
            let some = all.filter(|at| value(at).is_some());
            let ends = [some.clone().min_by(size), some.max_by(size)];
            // A stretch with nothing but `NULL` is still a gap.
            let mut ends = ends.map(|end| end.unwrap_or(start));
            ends.sort_unstable();
            kept.extend(ends);
        }
        kept.dedup();
        kept
    }

    /// The X of a point in full: `4 ene 2026`, `ene 2026` when all are months.
    pub fn label(&self, point: usize, language: Language) -> String {
        let x = self.points[point].x.as_deref().unwrap_or("NULL");
        let (Scale::Dates { months, .. }, Some((day, time, offset))) = (self.scale, date(x)) else {
            return x.to_owned();
        };
        if months {
            return month_label_in(day, language);
        }
        let comma = if language == Language::English {
            ","
        } else {
            ""
        };
        let year = civil_from_days(day).0;
        let mut text = format!("{}{comma} {year}", short_date_in(day, language));
        if self.timed() {
            let (time, fraction) = time.split_once('.').unwrap_or((time, ""));
            let fraction = fraction.trim_end_matches('0');
            let point = if fraction.is_empty() { "" } else { "." };
            let time = match fraction.is_empty() {
                true => time.strip_suffix(":00").unwrap_or(time),
                false => time,
            };
            text.push_str(&format!(" {time}{point}{fraction}"));
            if !offset.is_empty() {
                text.push_str(&format!(" {offset}"));
            }
        }
        text
    }

    /// The same for the axis: `4 ene`, `ene`, `4 ene 10:20`. The year goes apart,
    /// in [`Self::year`].
    pub fn tick(&self, point: usize, language: Language) -> String {
        let x = self.points[point].x.as_deref().unwrap_or("NULL");
        let (Scale::Dates { months, .. }, Some((day, time, _))) = (self.scale, date(x)) else {
            return x.to_owned();
        };
        if months {
            let label = month_label_in(day, language);
            return label.split(' ').next().unwrap_or_default().to_owned();
        }
        let day = short_date_in(day, language);
        match time.get(..5).filter(|_| self.timed()) {
            Some(time) => format!("{day} {time}"),
            None => day,
        }
    }

    /// Of a date, to write it under the first tick and where it changes.
    pub fn year(&self, point: usize) -> Option<i64> {
        let day = date(self.points[point].x.as_deref()?)?.0;
        matches!(self.scale, Scale::Dates { .. }).then(|| civil_from_days(day).0)
    }

    fn timed(&self) -> bool {
        matches!(self.scale, Scale::Dates { times: true, .. })
    }
}

#[cfg(test)]
mod tests;
