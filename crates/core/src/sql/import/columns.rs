//! What each column holds, the type it gets and where it goes.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;

use super::{Cell, Row, Table};
use crate::sql::results::ResultSet;
use crate::sql::rows::{Kind, Misfit};
use crate::sql::table_script::{cell, data_type, flag, owner, type_columns, type_joins};
use crate::sql::{ident, schema};
use crate::usage::time::{civil_from_days, days_from_civil};

/// How numbers are written in a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberFormat {
    /// `1,234.56`.
    Point,
    /// `1.234,56`.
    Comma,
}

/// The order of a date that isn't `2024-04-03`, which always reads the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateOrder {
    /// `03/04/2024` is 3 April.
    DayMonth,
    /// `03/04/2024` is 4 March.
    MonthDay,
}

/// How a column's texts become values. What is `None` hasn't been decided: a
/// value that depends on it doesn't go in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reading {
    pub numbers: Option<NumberFormat>,
    pub dates: Option<DateOrder>,
}

/// A new table's column type. Written with `to_string`, as it is declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Bit,
    Int,
    BigInt,
    /// Precision and scale.
    Decimal(u8, u8),
    Float,
    Date,
    /// The decimals of its seconds.
    Time(u8),
    DateTime2(u8),
    Guid,
    /// `nvarchar`, `None` for `max`.
    Text(Option<u16>),
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bit => f.write_str("bit"),
            Self::Int => f.write_str("int"),
            Self::BigInt => f.write_str("bigint"),
            Self::Decimal(precision, scale) => write!(f, "decimal({precision},{scale})"),
            Self::Float => f.write_str("float"),
            Self::Date => f.write_str("date"),
            Self::Time(scale) => write!(f, "time({scale})"),
            Self::DateTime2(scale) => write!(f, "datetime2({scale})"),
            Self::Guid => f.write_str("uniqueidentifier"),
            Self::Text(Some(length)) => write!(f, "nvarchar({length})"),
            Self::Text(None) => f.write_str("nvarchar(max)"),
        }
    }
}

impl Type {
    fn is_valid(self) -> bool {
        match self {
            Self::Decimal(precision, scale) => (1..=38).contains(&precision) && scale <= precision,
            Self::Time(scale) | Self::DateTime2(scale) => scale <= 7,
            Self::Text(Some(length)) => (1..=4000).contains(&length),
            _ => true,
        }
    }
}

/// The type a column could have, from all of its values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub kind: Type,
    /// Some of its cells are empty.
    pub nullable: bool,
    pub reason: Reason,
    /// Up to three, shortened: of the values, or, when they aren't alike, of
    /// each kind found.
    pub examples: Vec<String>,
    pub reading: Reading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Nothing to tell by.
    Empty,
    Booleans,
    Integers,
    Decimals,
    /// Numbers of a spreadsheet with more digits than a decimal should copy:
    /// `0.30000000000000004`.
    LongDecimals,
    Dates,
    Times,
    DateTimes,
    Guids,
    /// Any other text.
    Text,
    /// Values of several kinds.
    Mixed,
    /// Digits that a number would lose or that aren't an amount: `00123`,
    /// `+34…`, a phone's or a card's.
    Codes,
    /// `1.234` or `1,234`: thousands or decimals. Text until someone says it.
    WhichNumbers,
    /// `03/04/2024`: day or month first. Text until someone says it.
    WhichDates,
}

/// A date, a time or both, as it is written.
struct Written {
    day: Option<WrittenDay>,
    ticks: Option<i64>,
}

enum WrittenDay {
    /// The year goes first.
    Known(i64),
    /// With the day first and with the month first.
    Either(Option<i64>, Option<i64>),
}

const SECOND: i64 = 10_000_000;

fn day(year: i64, month: i64, day: i64) -> Option<i64> {
    let days = days_from_civil(year, month, day);
    let (y, m, d) = civil_from_days(days);
    ((y, i64::from(m), i64::from(d)) == (year, month, day) && (1..=9999).contains(&year))
        .then_some(days)
}

fn digits(text: &str, most: usize) -> Option<i64> {
    let whole = (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    whole.then(|| text.parse().ok())?
}

impl WrittenDay {
    fn parse(text: &str) -> Option<Self> {
        let separator = text.chars().find(|c| matches!(c, '-' | '/' | '.'))?;
        let mut parts = text.split(separator);
        let [first, second, third] = [parts.next()?, parts.next()?, parts.next()?];
        if parts.next().is_some() {
            return None;
        }
        if first.len() == 4 {
            let known = day(digits(first, 4)?, digits(second, 2)?, digits(third, 2)?);
            return known.map(Self::Known);
        }
        // Two digits of a year don't say the century.
        let year = digits(third, 4).filter(|_| third.len() == 4)?;
        let (first, second) = (digits(first, 2)?, digits(second, 2)?);
        let (day_first, month_first) = (day(year, second, first), day(year, first, second));
        (day_first.is_some() || month_first.is_some())
            .then_some(Self::Either(day_first, month_first))
    }

    fn read(&self, order: Option<DateOrder>) -> Result<i64, Why> {
        match (self, order) {
            (Self::Known(day), _) => Ok(*day),
            (Self::Either(..), None) => Err(Why::DateOrder),
            (Self::Either(day, _), Some(DateOrder::DayMonth))
            | (Self::Either(_, day), Some(DateOrder::MonthDay)) => {
                day.ok_or(Why::Misfit(Misfit::Range))
            }
        }
    }
}

/// `h:mm[:ss[.fffffff]]`, with `AM` or `PM` or without it.
fn clock(text: &str) -> Option<i64> {
    let upper = text.trim_end().to_ascii_uppercase();
    let half = ["AM", "PM"].iter().position(|half| upper.ends_with(half));
    let text = match half {
        Some(_) => text.trim_end()[..upper.len() - 2].trim_end(),
        None => text,
    };
    let (text, decimals) = text.split_once('.').unwrap_or((text, "0"));
    let mut parts = text.split(':');
    let (hour, minute) = (parts.next()?, parts.next()?);
    let second = parts.next();
    if parts.next().is_some() || minute.len() != 2 || second.is_some_and(|s| s.len() != 2) {
        return None;
    }
    let (mut hour, minute) = (digits(hour, 2)?, digits(minute, 2)?);
    let second = digits(second.unwrap_or("0"), 2)?;
    if let Some(half) = half {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + 12 * half as i64;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Past seven they would be lost, unless they are zeros.
    let kept = match decimals.trim_end_matches('0') {
        "" if !decimals.is_empty() && decimals.len() < 20 => 0,
        kept => digits(kept, 7)? * 10_i64.pow(7 - kept.len() as u32),
    };
    Some(((hour * 60 + minute) * 60 + second) * SECOND + kept)
}

impl Written {
    fn parse(text: &str) -> Option<Self> {
        // The shortest are `1:00` and `1/1/2024`; an offset isn't read here.
        if !text.starts_with(|c: char| c.is_ascii_digit()) || text.len() < 4 || !text.is_ascii() {
            return None;
        }
        if let Some((first, rest)) = text.split_once([' ', 'T']) {
            // `1:00 PM`.
            if first.contains(':') {
                return Some(Self {
                    day: None,
                    ticks: Some(clock(text)?),
                });
            }
            return Some(Self {
                day: Some(WrittenDay::parse(first)?),
                ticks: Some(clock(rest.trim_start())?),
            });
        }
        if text.contains(':') {
            return Some(Self {
                day: None,
                ticks: Some(clock(text)?),
            });
        }
        Some(Self {
            day: Some(WrittenDay::parse(text)?),
            ticks: None,
        })
    }
}

/// A date or time that reads in only one way, as a cell.
pub(super) fn moment(text: &str) -> Option<Cell> {
    let written = Written::parse(text)?;
    let day = match written.day {
        None => None,
        Some(day) => Some(day.read(None).ok()? as i32),
    };
    Some(match (day, written.ticks) {
        (Some(day), None) => Cell::Date(day),
        (Some(day), Some(ticks)) => Cell::DateTime(day, ticks),
        (None, ticks) => Cell::Time(ticks?),
    })
}

fn day_text(day: i64) -> String {
    let (year, month, day) = civil_from_days(day);
    format!("{year:04}-{month:02}-{day:02}")
}

/// With the decimals it needs.
fn clock_text(ticks: i64) -> String {
    let seconds = ticks / SECOND;
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let mut text = format!("{hour:02}:{minute:02}:{second:02}");
    if ticks % SECOND > 0 {
        text.push_str(format!(".{:07}", ticks % SECOND).trim_end_matches('0'));
    }
    text
}

fn moment_text(day: i64, ticks: i64) -> String {
    format!("{} {}", day_text(day), clock_text(ticks))
}

impl Cell {
    /// The value as a text column gets it.
    pub fn text(&self) -> Cow<'_, str> {
        match self {
            Self::Empty => "".into(),
            Self::Text(text) => Cow::Borrowed(text),
            Self::Number(number) => {
                // Written whole, a very large one has hundreds of digits.
                let plain = *number == 0. || (1e-38..1e38).contains(&number.abs());
                if plain {
                    number.to_string().into()
                } else {
                    format!("{number:E}").into()
                }
            }
            Self::Bool(true) => "TRUE".into(),
            Self::Bool(false) => "FALSE".into(),
            Self::Date(day) => day_text((*day).into()).into(),
            Self::Time(ticks) => clock_text(*ticks).into(),
            Self::DateTime(day, ticks) => moment_text((*day).into(), *ticks).into(),
        }
    }
}

/// `text` with its digits and a point, if it is a number written like that.
fn number(text: &str, format: NumberFormat) -> Option<String> {
    let (decimal, thousands) = match format {
        NumberFormat::Point => ('.', ','),
        NumberFormat::Comma => (',', '.'),
    };
    let (mantissa, exponent) = match text.find(['e', 'E']) {
        Some(at) => text.split_at(at),
        None => (text, ""),
    };
    let unsigned = mantissa.trim_start_matches(['-', '+']);
    let sign = &mantissa[..mantissa.len() - unsigned.len()];
    if sign.len() > 1 {
        return None;
    }
    let (whole, decimals) = match unsigned.split_once(decimal) {
        Some((_, "")) => return None,
        Some((whole, decimals)) => (whole, Some(decimals)),
        None => (unsigned, None),
    };
    let numeric = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    let whole = if whole.contains(thousands) {
        let mut groups = whole.split(thousands);
        let first = groups.next()?;
        let grouped = (1..=3).contains(&first.len())
            && !first.starts_with('0')
            && groups.all(|group| group.len() == 3);
        grouped.then(|| whole.replace(thousands, ""))?
    } else {
        whole.to_owned()
    };
    if !numeric(&whole) || !decimals.is_none_or(numeric) || (whole.is_empty() && decimals.is_none())
    {
        return None;
    }
    let point = if decimals.is_some() { "." } else { "" };
    Some(format!(
        "{sign}{whole}{point}{}{exponent}",
        decimals.unwrap_or_default()
    ))
}

/// Whether a text reads as nothing but text.
pub(super) fn is_plain(text: &str) -> bool {
    let text = text.trim();
    let number = || {
        let is = |format| number(text, format).is_some();
        is(NumberFormat::Point) || is(NumberFormat::Comma)
    };
    let digit = text.contains(|c: char| c.is_ascii_digit());
    boolean(text).is_none()
        && !(digit && (number() || Written::parse(text).is_some()))
        && !is_guid(text)
}

fn boolean(text: &str) -> Option<bool> {
    // The second ones are Excel's in Spanish.
    let is = |words: [&str; 2]| words.iter().any(|word| text.eq_ignore_ascii_case(word));
    if is(["true", "verdadero"]) {
        Some(true)
    } else {
        is(["false", "falso"]).then_some(false)
    }
}

fn is_guid(text: &str) -> bool {
    text.len() == 36 && Kind::Guid.write(text).is_ok()
}

/// `text` as an example or an issue shows it.
pub(super) fn short(text: &str) -> String {
    const MOST: usize = 60;
    let mut short: String = text.chars().take(MOST).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    short.replace(char::is_control, " ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Boolean,
    Number,
    Code,
    Day,
    Time,
    Guid,
    Other,
}

/// The size numbers take when they are written in one format.
#[derive(Default)]
struct Digits {
    /// Some value can't be written like this.
    wrong: bool,
    whole: usize,
    decimals: usize,
}

/// What a column's values have in common.
#[derive(Default)]
struct Tally {
    blank: bool,
    /// Every class found, with its first values.
    classes: Vec<(Class, Vec<String>)>,
    /// The longest text, in UTF-16 units.
    longest: usize,
    /// With a decimal point and with a comma.
    numbers: [Digits; 2],
    which_numbers: bool,
    /// Not an `int`.
    big: bool,
    /// Too long to be anything but a `float`.
    float: bool,
    /// Some number that no phone or identifier is: short, or negative.
    amount: bool,
    /// Some date that can't be read with the day, or the month, first.
    wrong_dates: [bool; 2],
    split_dates: bool,
    which_dates: bool,
    with_time: bool,
    /// Decimals of a second.
    scale: u8,
}

impl Tally {
    fn add(&mut self, value: &Cell) {
        let text = value.text();
        // A text never has more units than bytes.
        if text.len() > self.longest {
            self.longest = self.longest.max(text.encode_utf16().count());
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.blank = true;
            return;
        }
        let class = match value {
            Cell::Empty | Cell::Text(_) => self.text(trimmed),
            Cell::Bool(_) => Class::Boolean,
            Cell::Number(number) => self.number(*number, trimmed),
            Cell::Date(_) => Class::Day,
            Cell::Time(ticks) => self.ticks(*ticks, Class::Time),
            Cell::DateTime(_, ticks) => {
                self.with_time = true;
                self.ticks(*ticks, Class::Day)
            }
        };
        let at = self.classes.iter().position(|(other, _)| *other == class);
        let at = at.unwrap_or_else(|| {
            self.classes.push((class, Vec::new()));
            self.classes.len() - 1
        });
        let examples = &mut self.classes[at].1;
        if examples.len() < 3 {
            let example = short(&text);
            if !examples.contains(&example) {
                examples.push(example);
            }
        }
    }

    fn ticks(&mut self, ticks: i64, class: Class) -> Class {
        let scale = match ticks % SECOND {
            0 => 0,
            rest if rest % 10_000 == 0 => 3,
            _ => 7,
        };
        self.scale = self.scale.max(scale);
        class
    }

    fn number(&mut self, number: f64, text: &str) -> Class {
        self.amount = true;
        if text.contains('E') {
            self.float = true;
            return Class::Number;
        }
        let digits = text.trim_start_matches('-');
        let (whole, decimals) = digits.split_once('.').unwrap_or((digits, ""));
        let zeros = |c| c == '0' || c == '.';
        let significant = digits.trim_matches(zeros).len() - usize::from(!decimals.is_empty());
        if decimals.is_empty() {
            self.big |= i32::try_from(number as i64).is_err();
            // From here on, a `bigint` ends.
            self.float |= number.abs() >= 9.2e18;
        } else {
            self.float |= significant > 15;
        }
        self.size(None, whole, decimals);
        Class::Number
    }

    /// Makes room for a number, in one of the formats or in both.
    fn size(&mut self, format: Option<usize>, whole: &str, decimals: &str) {
        for (at, digits) in self.numbers.iter_mut().enumerate() {
            if format.is_none_or(|format| format == at) {
                let whole = whole.trim_start_matches('0').len();
                digits.whole = digits.whole.max(whole);
                digits.decimals = digits.decimals.max(decimals.len());
            }
        }
    }

    fn text(&mut self, text: &str) -> Class {
        if !text.contains(|c: char| c.is_ascii_digit()) {
            return match boolean(text) {
                Some(_) => Class::Boolean,
                None => Class::Other,
            };
        }
        // An exponent can be a code's: `1E5`.
        if text.bytes().all(|b| b"0123456789+-.,".contains(&b)) {
            let point = number(text, NumberFormat::Point);
            let comma = number(text, NumberFormat::Comma);
            if point.is_some() || comma.is_some() {
                return self.written_number(text, [point, comma]);
            }
        }
        if let Some(written) = Written::parse(text) {
            if let Some(ticks) = written.ticks {
                self.with_time |= written.day.is_some();
                self.ticks(ticks, Class::Time);
            }
            return match written.day {
                None => Class::Time,
                Some(day) => {
                    if let WrittenDay::Either(day_first, month_first) = day {
                        self.split_dates = true;
                        self.wrong_dates[0] |= day_first.is_none();
                        self.wrong_dates[1] |= month_first.is_none();
                        self.which_dates |= day_first != month_first;
                    }
                    Class::Day
                }
            };
        }
        if is_guid(text) {
            Class::Guid
        } else {
            Class::Other
        }
    }

    fn written_number(&mut self, text: &str, formats: [Option<String>; 2]) -> Class {
        let is_code = |number: &String| {
            let digits = number.trim_start_matches('-');
            let whole = digits.split('.').next().unwrap_or_default();
            digits.starts_with('+')
                || (whole.len() > 1 && whole.starts_with('0'))
                || whole.len() > 15
        };
        if formats.iter().flatten().any(is_code) {
            return Class::Code;
        }
        self.which_numbers |= formats[0] != formats[1];
        for (at, number) in formats.iter().enumerate() {
            let Some(number) = number else {
                self.numbers[at].wrong = true;
                continue;
            };
            let digits = number.trim_start_matches('-');
            let (whole, decimals) = digits.split_once('.').unwrap_or((digits, ""));
            self.size(Some(at), whole, decimals);
            self.big |= number
                .parse::<i64>()
                .is_ok_and(|n| i32::try_from(n).is_err());
        }
        // Shorter than any phone, or not written as one.
        let plain = text.bytes().all(|b| b.is_ascii_digit());
        self.amount |= !plain || text.len() < 9;
        Class::Number
    }

    /// `said`: how someone wants its texts read, if they said so.
    fn finish(self, said: Reading) -> Proposal {
        let text = match self.longest {
            0 => 50,
            longest => {
                let steps = [50, 100, 200, 500, 1000, 2000, 4000];
                steps.into_iter().find(|step| longest <= *step).unwrap_or(0)
            }
        };
        let text = Type::Text((text > 0).then_some(text as u16));
        let mut reading = said;
        let (kind, reason) = match self.classes.as_slice() {
            [] => (text, Reason::Empty),
            [(Class::Boolean, _)] => (Type::Bit, Reason::Booleans),
            [(Class::Guid, _)] => (Type::Guid, Reason::Guids),
            [(Class::Time, _)] => (Type::Time(self.scale), Reason::Times),
            [(Class::Other, _)] => (text, Reason::Text),
            [(Class::Code, _)] => (text, Reason::Codes),
            [(Class::Day, _)] => match self.wrong_dates {
                [true, true] if said.dates.is_none() => (text, Reason::Mixed),
                [false, false] if self.which_dates && said.dates.is_none() => {
                    (text, Reason::WhichDates)
                }
                [wrong, _] => {
                    let order = if wrong {
                        DateOrder::MonthDay
                    } else {
                        DateOrder::DayMonth
                    };
                    reading.dates = said.dates.or(self.split_dates.then_some(order));
                    if self.with_time {
                        (Type::DateTime2(self.scale), Reason::DateTimes)
                    } else {
                        (Type::Date, Reason::Dates)
                    }
                }
            },
            [(Class::Number, _)] => match (&self.numbers, said.numbers) {
                ([point, comma], None) if point.wrong && comma.wrong => (text, Reason::Mixed),
                ([point, comma], None) if self.which_numbers && !point.wrong && !comma.wrong => {
                    (text, Reason::WhichNumbers)
                }
                ([point, comma], said) => {
                    let format = said.unwrap_or(if point.wrong {
                        NumberFormat::Comma
                    } else {
                        NumberFormat::Point
                    });
                    let digits = match format {
                        NumberFormat::Point => point,
                        NumberFormat::Comma => comma,
                    };
                    reading.numbers = said.or(self.which_numbers.then_some(format));
                    let precision = (digits.whole + digits.decimals).max(1);
                    if self.float || (precision > 38 && !self.which_numbers) {
                        (Type::Float, Reason::LongDecimals)
                    } else if precision > 38 {
                        (text, Reason::Codes)
                    } else if digits.decimals > 0 {
                        let kind = Type::Decimal(precision as u8, digits.decimals as u8);
                        (kind, Reason::Decimals)
                    } else if !self.amount {
                        (text, Reason::Codes)
                    } else if self.big {
                        (Type::BigInt, Reason::Integers)
                    } else {
                        (Type::Int, Reason::Integers)
                    }
                }
            },
            // `00123` among other numbers: all of them are codes.
            [
                (Class::Number | Class::Code, _),
                (Class::Number | Class::Code, _),
            ] => (text, Reason::Codes),
            _ => (text, Reason::Mixed),
        };
        let mut examples: Vec<_> = match self.classes.as_slice() {
            [(_, examples)] => examples.clone(),
            several => {
                let firsts = several.iter().filter_map(|(_, examples)| examples.first());
                firsts.cloned().collect()
            }
        };
        examples.truncate(3);
        Proposal {
            kind,
            nullable: self.blank || reason == Reason::Empty,
            reason,
            examples,
            reading,
        }
    }
}

/// A type for each column, from every row the table has.
pub fn propose(table: &Table) -> Vec<Proposal> {
    let columns = 0..table.headers.len();
    let mut tallies: Vec<_> = columns.map(|_| Tally::default()).collect();
    for row in &table.rows {
        for (at, tally) in tallies.iter_mut().enumerate() {
            tally.add(row.cell(at));
        }
    }
    let proposals = tallies.into_iter();
    proposals.map(|t| t.finish(Reading::default())).collect()
}

/// One column's type, once someone says how its texts read. What can't be read
/// like that doesn't change it: [`check`] tells it.
pub fn propose_as(table: &Table, column: usize, reading: Reading) -> Proposal {
    let mut tally = Tally::default();
    for row in &table.rows {
        tally.add(row.cell(column));
    }
    tally.finish(reading)
}

/// Everything an import needs to know besides the rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub database: String,
    pub schema: String,
    pub table: String,
    pub to: Destination,
    /// Which of the file's columns fills each of the destination's, in its
    /// order; `None` leaves it out of the script.
    pub fills: Vec<Option<Fill>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    New(NewTable),
    Existing(Existing),
}

/// One of the file's columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fill {
    pub column: usize,
    pub reading: Reading,
    pub blank: Blank,
}

/// What an empty cell is in a column of text. In any other it is `NULL`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Blank {
    #[default]
    Null,
    /// `''`.
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTable {
    pub columns: Vec<NewColumn>,
    /// The name of a first column that numbers the rows, if there is one.
    pub id: Option<String>,
    pub primary: PrimaryKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewColumn {
    pub name: String,
    pub kind: Type,
    /// Never in the primary key.
    pub nullable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrimaryKey {
    None,
    /// [`NewTable::id`].
    Id,
    /// By their place in [`NewTable::columns`].
    Columns(Vec<usize>),
}

/// A table that is there: [`Existing::parse`] reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Existing {
    pub columns: Vec<TableColumn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableColumn {
    pub column: schema::Column,
    /// Numbers itself. Filling it writes the file's numbers instead.
    pub identity: bool,
    /// Calculated by the server, or a `rowversion`: it can't be filled.
    pub computed: bool,
    /// Gets a value of its own when it isn't filled.
    pub default: bool,
    /// The system type under an alias, as it is declared.
    base: String,
    collation: String,
}

/// A table's columns, for [`Existing::parse`].
pub fn columns_query(database: &str, schema: &str, table: &str) -> String {
    let db = &ident(database);
    format!(
        "SELECT c.name, {}, b.name AS base, c.is_nullable, c.is_identity, c.is_computed, \
         CASE WHEN c.default_object_id = 0 THEN 0 ELSE 1 END AS has_default, c.collation_name, \
         CASE WHEN x.column_id IS NULL THEN 0 ELSE 1 END AS in_primary_key\n\
         FROM {db}.sys.columns AS c\n\
         {}\n\
         LEFT JOIN {db}.sys.types AS b ON b.user_type_id = c.system_type_id\n\
         LEFT JOIN {db}.sys.indexes AS i ON i.object_id = c.object_id AND i.is_primary_key = 1\n\
         LEFT JOIN {db}.sys.index_columns AS x ON x.object_id = i.object_id \
         AND x.index_id = i.index_id AND x.key_ordinal > 0 AND x.column_id = c.column_id\n\
         {} AND o.type = 'U'\n\
         ORDER BY c.column_id",
        type_columns("c").join(", "),
        type_joins(db, "c"),
        owner(db, "c.object_id", schema, table)
    )
}

impl Existing {
    /// From the rows of [`columns_query`]; `None` when there is no such table
    /// or this login can't see it.
    pub fn parse(rows: &ResultSet) -> Option<Self> {
        let columns = rows.rows.iter().map(|row| {
            let base = cell(row, 7).unwrap_or_default();
            let declared = [
                None,
                Some(base),
                Some("0"),
                cell(row, 4),
                cell(row, 5),
                cell(row, 6),
            ];
            let declared = declared.map(|value| value.map(str::to_owned));
            Some(TableColumn {
                column: schema::Column {
                    name: cell(row, 0)?.to_owned(),
                    kind: data_type(row, 1).unwrap_or_default(),
                    nullable: flag(row, 8),
                    key: flag(row, 13),
                },
                identity: flag(row, 9),
                computed: flag(row, 10) || base == "timestamp",
                default: flag(row, 11),
                base: data_type(&declared, 0).unwrap_or_default(),
                collation: cell(row, 12).unwrap_or_default().to_owned(),
            })
        });
        let columns = columns.collect::<Option<Vec<_>>>()?;
        (!columns.is_empty()).then_some(Self { columns })
    }
}

/// A column of the destination, as the script needs it.
pub(super) struct Target<'a> {
    pub name: &'a str,
    pub kind: Kind,
    /// Empty for one that isn't known.
    pub declared: String,
    pub nullable: bool,
    /// Its text may have a code page.
    pub collation: &'a str,
    pub fill: Option<Fill>,
}

impl Import {
    /// A new table with the file's columns as they are proposed, numbered by
    /// nothing and without a key.
    pub fn new_table(
        database: &str,
        schema: &str,
        name: &str,
        table: &Table,
        proposals: &[Proposal],
    ) -> Self {
        let columns = table.headers.iter().zip(proposals);
        let columns = columns.map(|(name, proposal)| NewColumn {
            name: name.clone(),
            kind: proposal.kind,
            nullable: proposal.nullable,
        });
        let fills = proposals.iter().enumerate().map(|(column, proposal)| {
            Some(Fill {
                column,
                reading: proposal.reading,
                blank: Blank::Null,
            })
        });
        Self {
            database: database.to_owned(),
            schema: schema.to_owned(),
            table: name.to_owned(),
            to: Destination::New(NewTable {
                columns: columns.collect(),
                id: None,
                primary: PrimaryKey::None,
            }),
            fills: fills.collect(),
        }
    }

    /// Into a table that is there. Each of its columns takes the file's one
    /// with its name, whatever the case, accents, spaces and underscores; not
    /// the ones the server fills by itself, though someone can fill an
    /// identity afterwards.
    pub fn existing(
        database: &str,
        schema: &str,
        name: &str,
        to: Existing,
        table: &Table,
        proposals: &[Proposal],
    ) -> Self {
        let mut used = HashSet::new();
        let headers: Vec<_> = table.headers.iter().map(|name| alike(name)).collect();
        let fills = to.columns.iter().map(|target| {
            if target.identity || target.computed {
                return None;
            }
            let name = &target.column.name;
            let same = table.headers.iter().position(|header| header == name);
            let wanted = alike(name);
            let column = same.or_else(|| headers.iter().position(|header| *header == wanted))?;
            used.insert(column).then(|| Fill {
                column,
                reading: proposals.get(column).map(|p| p.reading).unwrap_or_default(),
                blank: Blank::Null,
            })
        });
        Self {
            database: database.to_owned(),
            schema: schema.to_owned(),
            table: name.to_owned(),
            fills: fills.collect(),
            to: Destination::Existing(to),
        }
    }

    /// The file's columns that don't go in.
    pub fn left_out(&self, table: &Table) -> Vec<usize> {
        let used: HashSet<_> = self
            .fills
            .iter()
            .flatten()
            .map(|fill| fill.column)
            .collect();
        (0..table.headers.len())
            .filter(|at| !used.contains(at))
            .collect()
    }

    pub(super) fn targets(&self) -> Vec<Target<'_>> {
        let fill = |at: usize| self.fills.get(at).copied().flatten();
        match &self.to {
            Destination::New(new) => {
                let columns = new.columns.iter().enumerate();
                let in_key =
                    |at| matches!(&new.primary, PrimaryKey::Columns(key) if key.contains(&at));
                columns
                    .map(|(at, column)| {
                        let declared = column.kind.to_string();
                        Target {
                            name: &column.name,
                            kind: Kind::parse(&declared),
                            declared,
                            nullable: column.nullable && !in_key(at),
                            collation: "",
                            fill: fill(at),
                        }
                    })
                    .collect()
            }
            Destination::Existing(table) => {
                let columns = table.columns.iter().enumerate();
                columns
                    .map(|(at, target)| Target {
                        name: &target.column.name,
                        kind: Kind::parse(&target.base),
                        declared: target.base.clone(),
                        nullable: target.column.nullable,
                        collation: &target.collation,
                        fill: fill(at),
                    })
                    .collect()
            }
        }
    }

    pub(super) fn fills_identity(&self) -> bool {
        let Destination::Existing(table) = &self.to else {
            return false;
        };
        let mut columns = table.columns.iter().zip(&self.fills);
        columns.any(|(column, fill)| column.identity && fill.is_some())
    }

    fn blockers(&self, table: &Table) -> Vec<Blocker> {
        let mut found = Vec::new();
        if table.partial {
            found.push(Blocker::Partial);
        }
        if table.rows.is_empty() {
            found.push(Blocker::NoRows);
        }
        if self.fills.iter().flatten().next().is_none() {
            found.push(Blocker::NoColumns);
        }
        if [&self.database, &self.schema, &self.table]
            .iter()
            .any(|name| !is_name(name))
        {
            found.push(Blocker::TableName);
        }
        let targets = self.targets();
        let mut names = HashSet::new();
        for (at, target) in targets.iter().enumerate() {
            let filled = target.fill.is_some();
            if target
                .fill
                .is_some_and(|fill| fill.column >= table.headers.len())
            {
                found.push(Blocker::NoColumns);
            }
            match &self.to {
                Destination::New(new) => {
                    if !is_name(target.name) {
                        found.push(Blocker::ColumnName(at));
                    } else if !names.insert(target.name.to_lowercase()) {
                        found.push(Blocker::RepeatedName(at));
                    }
                    if !new.columns[at].kind.is_valid() {
                        found.push(Blocker::Type(at));
                    }
                    if !filled && !target.nullable {
                        found.push(Blocker::Required(at));
                    }
                }
                Destination::Existing(existing) => {
                    let column = &existing.columns[at];
                    let fixed = column.computed;
                    let unknown = matches!(target.kind, Kind::Binary | Kind::Other);
                    if filled && fixed {
                        found.push(Blocker::Computed(at));
                    } else if filled && unknown {
                        found.push(Blocker::Type(at));
                    }
                    let own = column.identity || fixed || column.default || column.column.nullable;
                    if !filled && !own {
                        found.push(Blocker::Required(at));
                    }
                }
            }
        }
        if let Destination::New(new) = &self.to {
            if let Some(id) = &new.id
                && (!is_name(id) || names.contains(&id.to_lowercase()))
            {
                found.push(Blocker::IdName);
            }
            let whole = match &new.primary {
                PrimaryKey::None => true,
                PrimaryKey::Id => new.id.is_some(),
                PrimaryKey::Columns(key) => {
                    let mut seen = HashSet::new();
                    let fits = |at: &usize| {
                        let kind = new.columns.get(*at).map(|column| column.kind);
                        kind.is_some_and(|kind| kind != Type::Text(None)) && seen.insert(*at)
                    };
                    !key.is_empty() && key.iter().all(fits)
                }
            };
            if !whole {
                found.push(Blocker::Key);
            }
        }
        found
    }
}

fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && name.encode_utf16().count() <= 128 && !name.contains('\0')
}

/// A name without what people write in different ways.
fn alike(name: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    };
    // An accent can also go apart, after its letter.
    let skipped = |c: &char| c.is_whitespace() || *c == '_' || ('\u{300}'..='\u{36f}').contains(c);
    let lower = name.to_lowercase();
    lower.chars().filter(|c| !skipped(c)).map(plain).collect()
}

/// What keeps the import from having a script, besides its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocker {
    /// The table is a preview: the rest of the file would be missing.
    Partial,
    NoRows,
    /// Nothing is filled, or with a column the file doesn't have.
    NoColumns,
    /// The table's name, its schema's or its database's.
    TableName,
    /// These have the place of the destination's column.
    ColumnName(usize),
    RepeatedName(usize),
    /// Nothing can be written in that type, or its numbers are out of range.
    Type(usize),
    /// It can't be empty and nothing fills it.
    Required(usize),
    Computed(usize),
    /// The numbering column's name.
    IdName,
    /// Without columns, or with one that can't be in a key.
    Key,
}

/// A value that doesn't fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Its row in the sheet or line in the file.
    pub line: usize,
    /// In the file.
    pub column: usize,
    /// In the destination.
    pub target: usize,
    /// Shortened, on one line.
    pub value: String,
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Misfit(Misfit),
    /// Its number format hasn't been chosen.
    NumberFormat,
    /// Its date's order hasn't been chosen.
    DateOrder,
    /// A `date` would lose its time.
    TimeLost,
}

/// How many issues are listed; the rest are counted.
pub const LISTED: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    pub blockers: Vec<Blocker>,
    /// The first [`LISTED`], by row.
    pub issues: Vec<Issue>,
    /// All of them, by kind.
    pub counts: Vec<(Why, usize)>,
}

impl Check {
    /// Whether everything goes in.
    pub fn is_ok(&self) -> bool {
        self.blockers.is_empty() && self.counts.is_empty()
    }
}

/// Every value against its column.
pub fn check(table: &Table, import: &Import) -> Check {
    check_rows(table, &table.rows, import)
}

/// Only these rows of the table.
pub(super) fn check_rows(table: &Table, rows: &[Row], import: &Import) -> Check {
    let mut check = Check {
        blockers: import.blockers(table),
        ..Check::default()
    };
    let targets = import.targets();
    for row in rows {
        for (at, target) in targets.iter().enumerate() {
            let Some(fill) = target.fill else { continue };
            if matches!(target.kind, Kind::Binary | Kind::Other) {
                continue;
            }
            let value = row.cell(fill.column);
            let Err(why) = target.write(value, fill) else {
                continue;
            };
            if check.issues.len() < LISTED {
                check.issues.push(Issue {
                    line: row.line,
                    column: fill.column,
                    target: at,
                    value: short(&value.text()),
                    why,
                });
            }
            match check.counts.iter_mut().find(|(other, _)| *other == why) {
                Some((_, count)) => *count += 1,
                None => check.counts.push((why, 1)),
            }
        }
    }
    check
}

impl Target<'_> {
    pub(super) fn is_text(&self) -> bool {
        matches!(self.kind, Kind::Text { .. })
    }

    /// The value as this column's literal, `None` for `NULL`.
    pub(super) fn write(&self, value: &Cell, fill: Fill) -> Result<Option<String>, Why> {
        let text = value.text();
        let blank = if self.is_text() {
            text.is_empty() && fill.blank == Blank::Null
        } else {
            text.trim().is_empty()
        };
        if blank {
            return if self.nullable {
                Ok(None)
            } else {
                Err(Why::Misfit(Misfit::Null))
            };
        }
        let read = match self.kind {
            Kind::Integer { .. }
            | Kind::Decimal(..)
            | Kind::Money(_)
            | Kind::Float
            | Kind::Real => self.as_number(value, text, fill.reading)?,
            Kind::Bit => match boolean(text.trim()) {
                Some(value) => Cow::Borrowed(if value { "1" } else { "0" }),
                None => text,
            },
            Kind::Date
            | Kind::Time(_)
            | Kind::DateTime2(_)
            | Kind::DateTimeOffset(_)
            | Kind::DateTime
            | Kind::SmallDateTime => self.as_moment(text, fill.reading)?,
            Kind::Guid | Kind::Text { .. } | Kind::Binary | Kind::Other => text,
        };
        let written = self.kind.write(&read).map_err(Why::Misfit)?;
        // It keeps thirds of a hundredth of a second, and would round the rest.
        let rounded = |literal: &str| {
            let last = literal.trim_end_matches('\'').chars().last();
            !matches!(last, Some('0' | '3' | '7'))
        };
        if self.kind == Kind::DateTime && rounded(&written) {
            return Err(Why::Misfit(Misfit::Decimals));
        }
        Ok(Some(written))
    }

    fn as_number<'a>(
        &self,
        value: &Cell,
        text: Cow<'a, str>,
        reading: Reading,
    ) -> Result<Cow<'a, str>, Why> {
        let format = Why::Misfit(Misfit::Format);
        let read = if matches!(value, Cell::Text(_)) && text.contains(['.', ',']) {
            let trimmed = text.trim();
            match reading.numbers {
                Some(written) => Cow::Owned(number(trimmed, written).ok_or(format)?),
                // Only when a number is what it is.
                None if is_plain(trimmed) => return Err(format),
                None => return Err(Why::NumberFormat),
            }
        } else {
            text
        };
        // It takes any number and keeps the digits it has room for.
        if matches!(self.kind, Kind::Float | Kind::Real) {
            let kept = self.kind.write(&read).map_err(Why::Misfit)?;
            if significant(&kept) != significant(&read) {
                return Err(Why::Misfit(Misfit::Decimals));
            }
        }
        Ok(read)
    }

    fn as_moment<'a>(&self, text: Cow<'a, str>, reading: Reading) -> Result<Cow<'a, str>, Why> {
        // What isn't read here, an offset among others, the type may know.
        let Some(written) = Written::parse(text.trim()) else {
            return Ok(text);
        };
        let day = written.day.map(|day| day.read(reading.dates)).transpose()?;
        Ok(Cow::Owned(match (day, written.ticks) {
            (Some(_), Some(1..)) if self.kind == Kind::Date => return Err(Why::TimeLost),
            (Some(day), Some(0) | None) => day_text(day),
            (Some(day), Some(ticks)) => moment_text(day, ticks),
            (None, ticks) => clock_text(ticks.unwrap_or_default()),
        }))
    }
}

/// A number's digits, without its sign, its point, its exponent and the zeros
/// at both ends.
fn significant(number: &str) -> String {
    let mantissa = number.split(['e', 'E']).next().unwrap_or_default();
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    digits.trim_matches('0').to_owned()
}
