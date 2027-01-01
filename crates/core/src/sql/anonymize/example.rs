//! How a value would look changed, to be shown beside it. It is no rule's own
//! draw: those are made by the server, and only when they are needed.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use super::rules::{
    ADDRESS_ROOM, COMPANY_ROOM, NAME_ROOM, SHORT_ADDRESS_ROOM, SHORT_COMPANY_ROOM, SHORT_NAME_ROOM,
};
use super::script::Decision;
use super::words::{GIVEN, OPENINGS, PLACES, SURNAMES, TRADES};
use super::{Column, DataType, MAX_TEXT, Rule};
use crate::usage::time::{civil_from_days, days_from_civil};

/// What a value would be. It may be the real one: it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub enum Example {
    Same,
    Null,
    Text(String),
}

/// The choices of a value, one after another.
struct Dice(u64);

impl Dice {
    /// From 0 to `sides - 1`.
    fn roll(&mut self, sides: usize) -> usize {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % sides as u64) as usize
    }

    fn of<'a>(&mut self, words: &[&'a str]) -> &'a str {
        words[self.roll(words.len())]
    }
}

/// `value`, a real one of `column`, as `decision` would leave it. The same
/// value gives the same, while `salt` is the same.
pub fn example(decision: &Decision, column: &Column, value: &str, salt: u64) -> Example {
    let text = value.trim();
    let rule = match decision {
        _ if text.is_empty() => return Example::Same,
        Decision::Fixed(fixed) => return Example::Text(fixed.clone()),
        Decision::Rule(rule) => *rule,
    };
    let mut hasher = DefaultHasher::new();
    (salt, text.to_lowercase()).hash(&mut hasher);
    let mut dice = Dice(hasher.finish());
    let room = match column.data {
        DataType::Text(length) => length.unwrap_or(MAX_TEXT),
        _ => MAX_TEXT,
    };
    Example::Text(match rule {
        Rule::Keep => return Example::Same,
        Rule::Empty if column.nullable => return Example::Null,
        Rule::Empty => String::new(),
        // Without its text there is nothing to show.
        Rule::Fixed => return Example::Same,
        Rule::Name => {
            let mut name = dice.of(&GIVEN).to_owned();
            let surnames = match room {
                NAME_ROOM.. => 2,
                SHORT_NAME_ROOM.. => 1,
                _ => 0,
            };
            for _ in 0..surnames {
                name = format!("{name} {}", dice.of(&SURNAMES));
            }
            name
        }
        Rule::Given => dice.of(&GIVEN).into(),
        Rule::Surname => dice.of(&SURNAMES).into(),
        Rule::Company => {
            let (opening, trade) = (dice.of(&OPENINGS), dice.of(&TRADES));
            match room {
                COMPANY_ROOM.. => format!("{opening} {trade} y {}", dice.of(&TRADES)),
                SHORT_COMPANY_ROOM.. => format!("{opening} {trade}"),
                _ => trade.into(),
            }
        }
        Rule::Address => {
            let (place, house) = (dice.of(&PLACES), 1 + dice.roll(9999));
            let street = format!(
                ", {}.ª calle, {} avenida",
                1 + dice.roll(30),
                1 + dice.roll(25)
            );
            let street = if room >= ADDRESS_ROOM { &street } else { "" };
            debug_assert!(room >= SHORT_ADDRESS_ROOM);
            format!("{place}{street}, casa {house}")
        }
        Rule::Email => {
            let word: String = dice.of(&GIVEN).chars().filter_map(unaccented).collect();
            format!("{word}.{}@correo.invalid", 1000 + dice.roll(9000))
        }
        Rule::Phone => number(text, true, &mut dice),
        Rule::Number => number(text, false, &mut dice),
        Rule::Date => match shifted(text, &mut dice) {
            Some(date) => date,
            None => return Example::Same,
        },
    })
}

fn unaccented(letter: char) -> Option<char> {
    Some(match letter.to_ascii_lowercase() {
        'á' | 'Á' => 'a',
        'é' | 'É' => 'e',
        'í' | 'Í' => 'i',
        'ó' | 'Ó' => 'o',
        'ú' | 'Ú' => 'u',
        letter if letter.is_ascii_lowercase() => letter,
        _ => return None,
    })
}

/// Other digits and letters in the places of the ones there are.
fn number(text: &str, phone: bool, dice: &mut Dice) -> String {
    // The country's code stays.
    let (code, rest) = match text.split_once(' ') {
        Some((code, rest)) if phone && code.starts_with('+') => (code, rest),
        _ => ("", text),
    };
    let digits = rest.chars().filter(char::is_ascii_digit).count();
    let mut first = true;
    let rest = rest.chars().map(|old| {
        if old.is_ascii_digit() {
            // The zeros before it stay, and so does one that is only zeros.
            let leading = first;
            first &= old == '0';
            return match leading {
                true if phone && digits >= 7 => {
                    first = false;
                    '0'
                }
                true if old == '0' => '0',
                true => char::from(b'1' + dice.roll(9) as u8),
                false => char::from(b'0' + dice.roll(10) as u8),
            };
        }
        if old.is_alphabetic() {
            first = false;
            let letter = char::from(b'A' + dice.roll(26) as u8);
            return match old.is_lowercase() {
                true => letter.to_ascii_lowercase(),
                false => letter,
            };
        }
        old
    });
    let rest: String = rest.collect();
    match code {
        "" => rest,
        code => format!("{code} {rest}"),
    }
}

/// Up to 180 days away, with its time.
fn shifted(text: &str, dice: &mut Dice) -> Option<String> {
    let (date, time) = text.split_at_checked(10)?;
    let mut parts = date.split('-').map(str::parse::<i64>);
    let mut next = || parts.next()?.ok();
    let (year, month, day) = (next()?, next()?, next()?);
    let days = 1 + dice.roll(180) as i64;
    let days = if dice.roll(2) == 0 { days } else { -days };
    let (year, month, day) = civil_from_days(days_from_civil(year, month, day) + days);
    Some(format!("{year:04}-{month:02}-{day:02}{time}"))
}
