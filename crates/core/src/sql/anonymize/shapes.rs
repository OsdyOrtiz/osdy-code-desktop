//! What a single value looks like. Nothing here keeps or returns it, but for
//! its digits.

use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::LazyLock;

use super::names::plain;
use super::words::{GIVEN, KNOWN_GIVEN, KNOWN_SURNAMES, SURNAMES};
use super::{DataType, Kind};

/// The smallest number with the digits of a phone.
pub(super) const SHORTEST_PHONE: u64 = 10_000_000;

static KNOWN_FIRST: LazyLock<HashSet<String>> = LazyLock::new(|| {
    GIVEN
        .iter()
        .chain(&KNOWN_GIVEN)
        .map(|word| plain(word))
        .collect()
});
static KNOWN_LAST: LazyLock<HashSet<String>> = LazyLock::new(|| {
    SURNAMES
        .iter()
        .chain(&KNOWN_SURNAMES)
        .map(|word| plain(word))
        .collect()
});

/// A value as its column's type writes it, without what the type adds.
pub(super) fn written(data: DataType, value: &str) -> String {
    if matches!(data, DataType::Text(_) | DataType::Date) {
        return value.into();
    }
    if let Some(number) = value
        .parse::<f64>()
        .ok()
        .filter(|_| value.contains(['e', 'E']))
    {
        return format!("{number:.0}");
    }
    match value.split_once('.') {
        Some((whole, rest)) if rest.chars().all(|c| c == '0') => whole.into(),
        // An amount.
        Some(_) => String::new(),
        None => value.into(),
    }
}

/// The digits of a text that only has digits and their separators.
fn digits(text: &str) -> Option<String> {
    let only = text
        .chars()
        .all(|c| c.is_ascii_digit() || " -.()+".contains(c));
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    (only && !digits.is_empty()).then_some(digits)
}

/// The number the whole text is, or the ones among its words.
fn numbers(text: &str) -> Vec<(&str, String)> {
    if let Some(whole) = digits(text) {
        return vec![(text, whole)];
    }
    let cuts = |c: char| c.is_whitespace() || ",;:/<>\"'=[]".contains(c);
    let words = text.split(cuts);
    words
        .filter_map(|word| Some((word, digits(word)?)))
        .collect()
}

fn part(digits: &str, from: usize, to: usize) -> u32 {
    digits
        .get(from..to)
        .and_then(|part| part.parse().ok())
        .unwrap_or(0)
}

/// An identity number or RTN of Honduras: department, town, year of birth or,
/// for a company, a 9, and the rest. A number loses its first zero.
fn is_honduran(digits: &str) -> bool {
    let is = |digits: &str| {
        let company = digits.len() == 14 && digits.as_bytes()[4] == b'9';
        matches!(digits.len(), 13 | 14)
            && (1..=18).contains(&part(digits, 0, 2))
            && (1..=28).contains(&part(digits, 2, 4))
            && (company || (1900..=2035).contains(&part(digits, 4, 8)))
    };
    is(digits) || is(&format!("0{digits}"))
}

fn is_card(digits: &str) -> bool {
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(at, digit)| {
            let digit = u32::from(digit - b'0') << (at % 2);
            if digit > 9 { digit - 9 } else { digit }
        })
        .sum();
    matches!(digits.len(), 15 | 16)
        && matches!(digits.as_bytes()[0], b'3'..=b'6')
        && sum.is_multiple_of(10)
}

fn is_iban(text: &str) -> bool {
    let text: Vec<u8> = text.bytes().filter(|c| *c != b' ').collect();
    if !(15..=34).contains(&text.len())
        || !text.iter().all(u8::is_ascii_alphanumeric)
        || !text[..2].iter().all(u8::is_ascii_alphabetic)
        || !text[2..4].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let rest = text[4..].iter().chain(&text[..4]).fold(0, |rest, c| {
        let value = char::from(*c).to_digit(36).unwrap_or(0);
        (rest * if value > 9 { 100 } else { 10 } + value) % 97
    });
    rest == 1
}

fn has_email(text: &str) -> bool {
    text.match_indices('@').any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let host: String = text[at + 1..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || ".-".contains(*c))
            .collect();
        let end = host.trim_end_matches('.').rsplit_once('.');
        before.is_some_and(|c| c.is_alphanumeric() || "._-+".contains(c))
            && end.is_some_and(|(name, end)| {
                !name.is_empty() && end.chars().filter(|c| c.is_alphabetic()).count() >= 2
            })
    })
}

/// What can hardly be anything else. `inside`: also among other words.
pub(super) fn is_strong(kind: Kind, text: &str, inside: bool) -> bool {
    let number = |is: fn(&str) -> bool| {
        if inside {
            numbers(text).iter().any(|(_, digits)| is(digits))
        } else {
            digits(text).is_some_and(|digits| is(&digits))
        }
    };
    match kind {
        Kind::Email => has_email(text),
        Kind::Ip => text.parse::<IpAddr>().is_ok(),
        Kind::Identity => number(is_honduran),
        Kind::Account => number(is_card) || is_iban(text),
        _ => false,
    }
}

/// `19850314`, `14-03-1985`.
fn is_date(text: &str, digits: &str) -> bool {
    let day = |year, month, day| {
        (1900..=2100).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day)
    };
    digits.len() == 8
        && (day(part(digits, 0, 4), part(digits, 4, 6), part(digits, 6, 8))
            || text.as_bytes().get(2).is_some_and(|c| !c.is_ascii_digit())
                && day(part(digits, 4, 8), part(digits, 2, 4), part(digits, 0, 2)))
}

/// What could also be something else.
pub(super) fn is_weak(kind: Kind, text: &str) -> bool {
    match kind {
        Kind::Phone => numbers(text).iter().any(|(text, digits)| {
            let local = digits.len() == 8 && matches!(digits.as_bytes()[0], b'2'..=b'9');
            let marked = text.starts_with(['+', '(']) && (8..=15).contains(&digits.len());
            (local || marked) && !is_date(text, digits)
        }),
        Kind::Person => {
            let words = name_words(text);
            let last = words.iter().filter(|word| is_known(word)).count();
            last >= 2
                || words.first().is_some_and(|word| KNOWN_FIRST.contains(word))
                || names_someone(text)
        }
        Kind::Address => {
            let plain = plain(text);
            let words: Vec<_> = plain.split(|c: char| !c.is_alphanumeric()).collect();
            let has = |list: &[&str]| words.iter().any(|word| list.contains(word));
            let opens = [
                "col",
                "colonia",
                "bo",
                "barrio",
                "res",
                "residencial",
                "calle",
                "avenida",
                "ave",
                "av",
                "blvd",
                "boulevard",
                "bulevar",
                "aldea",
                "km",
                "urb",
                "lotificacion",
            ];
            let street = [
                "street", "st", "road", "rd", "avenue", "ave", "calle", "avenida", "av",
            ];
            words.len() > 1
                && (opens.contains(&words[0])
                    || text.contains(|c: char| c.is_ascii_digit()) && has(&street))
        }
        Kind::Identity => digits(text).is_some_and(|digits| (9..=14).contains(&digits.len())),
        _ => false,
    }
}

/// A given name and another name after it, anywhere in a text.
fn names_someone(text: &str) -> bool {
    let plain = plain(text);
    let words = plain.split(|c: char| !c.is_alphabetic());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let pairs = words.windows(2);
    pairs
        .into_iter()
        .any(|pair| KNOWN_FIRST.contains(pair[0]) && is_known(pair[1]))
}

/// Letters that aren't Latin: no name in them is in the lists.
pub(super) fn is_other_script(text: &str) -> bool {
    let latin = |c: char| {
        matches!(c, '\0'..='\u{2ff}' | '\u{1e00}'..='\u{1eff}' | '\u{2c60}'..='\u{2c7f}'
            | '\u{a720}'..='\u{a7ff}' | '\u{fb00}'..='\u{fb06}' | '\u{ff21}'..='\u{ff5a}')
            || "µμªºⁿΩÅ".contains(c)
    };
    text.chars().any(|c| c.is_alphabetic() && !latin(c))
}

/// How many of the dates could be of a person's birth, when most of them are
/// old and of several years; 0 when they don't look like it.
pub(super) fn births(dates: &[&str], year: u32) -> usize {
    let years = dates.iter().filter_map(|date| date.get(..4)?.parse().ok());
    let aged = |of: &u32| (15..=110).contains(&year.saturating_sub(*of)) && *of != 1900;
    let years: Vec<u32> = years.filter(aged).collect();
    let different: HashSet<_> = years.iter().collect();
    if different.len() >= 3 && years.len() * 10 >= dates.len() * 8 {
        years.len()
    } else {
        0
    }
}

fn is_known(word: &str) -> bool {
    KNOWN_FIRST.contains(word) || KNOWN_LAST.contains(word)
}

/// The words of something that could be a name; none when it can't.
fn name_words(text: &str) -> Vec<String> {
    let is = |c: char| c.is_alphabetic() || c.is_whitespace() || ".,'-’".contains(c);
    let text = if text.chars().all(is) {
        plain(text)
    } else {
        String::new()
    };
    let words = text.split(|c: char| !c.is_alphabetic());
    let words: Vec<_> = words
        .filter(|word| !word.is_empty())
        .map(Into::into)
        .collect();
    if words.len() > 8 { Vec::new() } else { words }
}

/// Whether some word is a given name or a surname of the region.
pub(super) fn has_known_name(text: &str) -> bool {
    name_words(text).iter().any(|word| is_known(word))
}

/// Whether the value could be what its column's name says.
pub(super) fn agrees(kind: Kind, text: &str) -> bool {
    let count = |is: fn(char) -> bool| text.chars().filter(|c| is(*c)).count();
    let (letters, numbers) = (count(char::is_alphabetic), count(|c| c.is_ascii_digit()));
    match kind {
        Kind::Person | Kind::Given | Kind::Surname => !name_words(text).is_empty(),
        Kind::Company => letters >= 4 && letters > numbers,
        Kind::Email | Kind::Ip => is_strong(kind, text, false),
        Kind::Phone => (7..=15).contains(&numbers) && letters <= 3,
        Kind::Identity => numbers + letters >= 6 && numbers >= letters,
        Kind::Account => numbers >= 6 && numbers >= letters || is_iban(text),
        Kind::Plate => numbers > 0 && numbers + letters >= 4 && word_count(text) <= 3,
        Kind::Address => letters >= 4 && word_count(text) >= 2,
        // As the driver writes it; the day that means none doesn't count.
        Kind::Birth => {
            let year = text.get(..4).and_then(|year| year.parse().ok());
            year.is_some_and(|year: u32| (1900..=2100).contains(&year))
                && !text.starts_with("1900-01-01")
        }
        _ => false,
    }
}

pub(super) fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}
