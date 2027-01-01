//! A query's rows as the grid shows them, and as text to copy or export.

use std::cmp::Reverse;

use crate::usage::time::days_from_civil;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResultSet {
    pub columns: Vec<String>,
    /// Which columns the server sent as numbers; none when empty.
    pub numbers: Vec<bool>,
    /// `None` is `NULL`.
    pub rows: Vec<Vec<Option<String>>>,
    /// Rows the server sent, kept or not.
    pub total: usize,
    bytes: usize,
}

/// What one result keeps. The rest is still read (stopping would cancel the
/// statements after it) and counted.
pub const MAX_ROWS: usize = 100_000;
pub const MAX_BYTES: usize = 256 * 1024 * 1024;

impl ResultSet {
    pub fn new(columns: Vec<String>) -> Self {
        Self {
            columns,
            ..Self::default()
        }
    }

    pub fn is_number(&self, column: usize) -> bool {
        self.numbers.get(column).copied().unwrap_or_default()
    }

    /// Whether the next row may be kept: the caller needn't build its text
    /// otherwise.
    pub fn has_room(&self) -> bool {
        self.rows.len() < MAX_ROWS && self.bytes < MAX_BYTES && self.rows.len() == self.total
    }

    /// Kept if it fits, counted anyway.
    pub fn push(&mut self, row: Vec<Option<String>>) {
        let bytes = self.bytes + row.iter().flatten().map(String::len).sum::<usize>();
        if self.has_room() && bytes <= MAX_BYTES {
            self.bytes = bytes;
            self.rows.push(row);
        }
        self.total += 1;
    }

    pub fn skip(&mut self) {
        self.total += 1;
    }

    pub fn truncated(&self) -> bool {
        self.rows.len() < self.total
    }

    /// The rows with `text` in some value, whatever its case, as the grid shows
    /// them: `NULL` is found too. All of them when it is blank.
    pub fn matching(&self, text: &str) -> Vec<usize> {
        let text = text.trim().to_lowercase();
        let holds = |value: &Option<String>| match value {
            Some(value) => value.to_lowercase().contains(&text),
            None => "null".contains(&text),
        };
        (0..self.rows.len())
            .filter(|row| text.is_empty() || self.rows[*row].iter().any(holds))
            .collect()
    }

    /// The places of its rows once sorted by a column: numbers by their value,
    /// dates by when they were, the rest as text in Spanish order. `NULL` is
    /// the least, as in SQL Server, and equal values keep the result's order.
    pub fn sorted(&self, column: usize, descending: bool) -> Vec<usize> {
        let value = |row: usize| self.rows[row][column].as_deref();
        let mut rows: Vec<_> = (0..self.rows.len()).collect();
        let number = self.is_number(column);
        // The driver's other dates and times sort well as text.
        let offsets = !number
            && (rows.iter()).all(|row| value(*row).is_none_or(|text| instant(text).is_some()));
        let key = |row: &usize| {
            let Some(text) = value(*row) else {
                return Key::Null;
            };
            let key = match (number, offsets) {
                (true, _) => number_key(text),
                (_, true) => instant(text),
                _ => None,
            };
            key.unwrap_or_else(|| Key::Text(folded(text), text))
        };
        if descending {
            rows.sort_by_cached_key(|row| Reverse(key(row)));
        } else {
            rows.sort_by_cached_key(key);
        }
        rows
    }

    /// Only these rows and columns, in this order, as a result of its own.
    pub fn only(&self, rows: &[usize], columns: &[usize]) -> Self {
        let cells = |row: &usize| {
            let row = &self.rows[*row];
            columns.iter().map(|at| row[*at].clone()).collect()
        };
        Self {
            columns: columns.iter().map(|at| self.columns[*at].clone()).collect(),
            numbers: columns.iter().map(|at| self.is_number(*at)).collect(),
            rows: rows.iter().map(cells).collect(),
            total: rows.len(),
            bytes: 0,
        }
    }

    /// RFC 4180, `NULL` as an empty field and an empty text as `""`.
    pub fn csv(&self) -> String {
        let mut text = String::new();
        let header = self.columns.iter().map(|name| Some(name.as_str()));
        csv_line(&mut text, header);
        for row in &self.rows {
            csv_line(&mut text, row.iter().map(Option::as_deref));
        }
        text
    }

    /// Tab-separated, to paste into a spreadsheet: tabs and line breaks inside
    /// a value become spaces.
    pub fn tsv(&self, rows: std::ops::Range<usize>, headers: bool) -> String {
        let clean = |text: &str| text.replace("\r\n", " ").replace(['\t', '\n', '\r'], " ");
        let line = |row: Vec<String>| row.join("\t");
        let mut lines = Vec::new();
        if headers {
            lines.push(line(self.columns.iter().map(|name| clean(name)).collect()));
        }
        for row in self.rows.get(rows).unwrap_or_default() {
            lines.push(line(
                row.iter()
                    .map(|value| value.as_deref().map_or("NULL".into(), clean))
                    .collect(),
            ));
        }
        lines.join("\n")
    }
}

/// What a value is sorted by, the least first.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    Null,
    Negative(Reverse<Size>),
    Zero,
    Positive(Size),
    /// Seconds since 1970 in UTC, and the digits of their fraction.
    Instant(i64, &'a str),
    /// Its letters, and itself to tell it from others with the same ones.
    Text(String, &'a str),
}

/// `0.digits` times ten to the first, the digits with no zeros at their ends:
/// exact, as a `bigint` or a `decimal` doesn't fit in a float.
type Size = (i32, String);

/// `text` in lower case and without accents, to sort it: `ñ` is a letter of its
/// own, after every `n`.
fn folded(text: &str) -> String {
    const ENYE: &str = "n\u{10FFFF}";
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut folded = String::with_capacity(text.len());
    for letter in text.chars().flat_map(char::to_lowercase) {
        folded.push_str(match letter {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => "a",
            'é' | 'è' | 'ê' | 'ë' => "e",
            'í' | 'ì' | 'î' | 'ï' => "i",
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => "o",
            'ú' | 'ù' | 'û' | 'ü' => "u",
            'ý' | 'ÿ' => "y",
            'ç' => "c",
            'ñ' => ENYE,
            // Accents that come apart from their letter.
            '\u{303}' if folded.ends_with('n') => &ENYE[1..],
            '\u{300}'..='\u{36F}' => "",
            letter => {
                folded.push(letter);
                continue;
            }
        });
    }
    folded
}

/// Of a number as the driver writes it: `-12.50`, `1E+300`.
fn number_key(text: &str) -> Option<Key<'_>> {
    let (sign, size) = match text.strip_prefix('-') {
        Some(size) => (-1, size),
        None => (1, text),
    };
    let (size, power) = size.split_once('E').unwrap_or((size, "0"));
    let (whole, fraction) = size.split_once('.').unwrap_or((size, ""));
    let digits = [whole, fraction].concat();
    if whole.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let significant = digits.trim_start_matches('0');
    let zeros = digits.len() - significant.len();
    let power = power.parse::<i32>().ok()? + whole.len() as i32 - zeros as i32;
    let size = (power, significant.trim_end_matches('0').to_owned());
    Some(match sign {
        _ if size.1.is_empty() => Key::Zero,
        -1 => Key::Negative(Reverse(size)),
        _ => Key::Positive(size),
    })
}

/// Of a `datetimeoffset` as the driver writes it:
/// `2024-01-31 10:20:00.000 +02:00`.
fn instant(text: &str) -> Option<Key<'_>> {
    fn digits(text: &str, count: usize) -> Option<i64> {
        let whole = text.len() == count && text.bytes().all(|b| b.is_ascii_digit());
        text.parse().ok().filter(|_| whole)
    }
    let mut parts = text.split(' ');
    let (date, time, offset) = (parts.next()?, parts.next()?, parts.next()?);
    let mut date = date.split('-');
    let days = days_from_civil(
        digits(date.next()?, 4)?,
        digits(date.next()?, 2)?,
        digits(date.next()?, 2)?,
    );
    let (time, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut time = time.split(':');
    let mut seconds = 0;
    for _ in 0..3 {
        seconds = seconds * 60 + digits(time.next()?, 2)?;
    }
    let sign = match offset.get(..1)? {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let (hours, minutes) = offset[1..].split_once(':')?;
    let offset = sign * (digits(hours, 2)? * 60 + digits(minutes, 2)?) * 60;
    let ended = parts.next().is_none() && date.next().is_none() && time.next().is_none();
    ended.then_some(Key::Instant(days * 86_400 + seconds - offset, fraction))
}

fn csv_line<'a>(text: &mut String, values: impl Iterator<Item = Option<&'a str>>) {
    for (at, value) in values.enumerate() {
        if at > 0 {
            text.push(',');
        }
        let Some(value) = value else { continue };
        if value.is_empty() || value.contains(['"', ',', '\n', '\r']) {
            text.push('"');
            text.push_str(&value.replace('"', "\"\""));
            text.push('"');
        } else {
            text.push_str(value);
        }
    }
    text.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> ResultSet {
        let mut set = ResultSet::new(vec!["id".into(), "no,te".into()]);
        set.push(vec![Some("1".into()), None]);
        set.push(vec![Some(String::new()), Some("a\t\"b\"\r\nc".into())]);
        set
    }

    #[test]
    fn csv_tells_null_from_empty_and_quotes_what_needs_it() {
        assert_eq!(
            set().csv(),
            "id,\"no,te\"\r\n1,\r\n\"\",\"a\t\"\"b\"\"\r\nc\"\r\n"
        );
    }

    #[test]
    fn copied_rows_keep_their_shape() {
        assert_eq!(set().tsv(0..2, true), "id\tno,te\n1\tNULL\n\ta \"b\" c");
        assert_eq!(set().tsv(1..2, false), "\ta \"b\" c");
        assert_eq!(set().tsv(5..9, false), "");
    }

    #[test]
    fn a_row_that_would_pass_the_byte_limit_is_counted_not_kept() {
        let mut set = ResultSet::new(vec!["a".into()]);
        let row = |text: &str| vec![Some(text.to_owned())];
        set.bytes = MAX_BYTES - 3;
        set.push(row("abc"));
        assert_eq!((set.rows.len(), set.total, set.bytes), (1, 1, MAX_BYTES));

        set.bytes = MAX_BYTES - 3;
        assert!(set.has_room());
        set.push(row("abcd"));
        assert_eq!((set.rows.len(), set.total), (1, 2));
        assert_eq!(set.bytes, MAX_BYTES - 3);
        // One that would fit doesn't take its place.
        assert!(!set.has_room());
        set.push(row("a"));
        assert_eq!((set.rows.len(), set.total), (1, 3));
    }

    #[test]
    fn rows_past_the_limit_are_counted_and_none_after_them_is_kept() {
        let mut set = set();
        assert!(set.has_room() && !set.truncated());
        set.skip();
        assert_eq!((set.rows.len(), set.total), (2, 3));
        assert!(set.truncated() && !set.has_room());
    }

    #[test]
    fn a_filter_keeps_the_rows_that_show_its_text() {
        let set = set();
        assert_eq!(set.matching(" "), [0, 1]);
        assert_eq!(set.matching("B\"\r"), [1]);
        assert_eq!(set.matching("Null"), [0]);
        assert!(set.matching("zz").is_empty());
        // The columns' names aren't values.
        assert!(set.matching("no,te").is_empty());
        let mut accents = ResultSet::new(vec!["a".into()]);
        accents.push(vec![Some("CAÑÓN".into())]);
        assert_eq!(accents.matching("cañón"), [0]);
    }

    #[test]
    fn what_is_left_is_exported_like_any_result() {
        let mut set = set();
        set.numbers = vec![true, false];
        set.skip();
        let only = set.only(&[1], &[0, 1]);
        assert_eq!(only.tsv(0..1, true), "id\tno,te\n\ta \"b\" c");
        assert!(only.is_number(0) && !only.truncated());
        // In the order asked, each name and type with its values.
        let only = set.only(&[1, 0], &[1, 0]);
        assert_eq!(only.tsv(0..2, true), "no,te\tid\na \"b\" c\t\nNULL\t1");
        assert!(only.is_number(1) && !only.is_number(0));
    }

    /// The values of a column once sorted, ascending and descending.
    fn sorted<'a>(values: &[&'a str], number: bool) -> [Vec<&'a str>; 2] {
        let mut set = ResultSet::new(vec!["a".into()]);
        set.numbers = vec![number];
        for value in values {
            set.push(vec![(*value != "NULL").then(|| (*value).to_owned())]);
        }
        [false, true].map(|descending| {
            let rows = set.sorted(0, descending);
            rows.into_iter().map(|row| values[row]).collect()
        })
    }

    /// `values` are already in order, whatever order they come in.
    fn check(values: &[&str], number: bool) {
        let turned: Vec<_> = values.iter().rev().copied().collect();
        assert_eq!(sorted(&turned, number), [values.to_vec(), turned.clone()]);
        assert_eq!(sorted(values, number), [values.to_vec(), turned]);
    }

    #[test]
    fn numbers_are_sorted_by_their_exact_value() {
        let huge = [
            "NULL",
            "-1E+300",
            "-9999999999999999999999999999999999.9999",
            "-9223372036854775808",
            "-9223372036854775807",
            "-10",
            "-9.5",
            "-0.0001",
            "0.0000",
            "1.5E-9",
            "0.005",
            "0.05",
            "9",
            "10",
            "10.0001",
            "922337203685477.5806",
            "922337203685477.5807",
            "9223372036854775806",
            "9223372036854775807",
            "3.4E+38",
        ];
        check(&huge, true);
        // The same value in two ways keeps the result's order.
        assert_eq!(
            sorted(&["2", "1.50", "-0", "1.5", "0.0"], true),
            [
                ["-0", "0.0", "1.50", "1.5", "2"],
                ["2", "1.50", "1.5", "-0", "0.0"]
            ]
        );
    }

    #[test]
    fn dates_are_sorted_by_when_they_were() {
        check(&["NULL", "0001-01-01", "1999-12-31", "2024-01-31"], false);
        check(&["01:02:03.0000000", "01:02:03.0040000"], false);
        check(
            &["2024-01-31 10:20:30.000", "2024-01-31 10:20:30.003"],
            false,
        );
        // By the instant, and not by the clock of each offset.
        check(
            &[
                "NULL",
                "2024-02-01 01:30:00.000 +02:00",
                "2024-01-31 19:30:00.000 -05:30",
                "2024-02-01 01:00:00.001 +00:00",
            ],
            false,
        );
        let same = ["2024-01-31 10:00:00 +02:00", "2024-01-31 08:00:00 +00:00"];
        assert_eq!(sorted(&same, false), [same, same]);
    }

    #[test]
    fn texts_are_sorted_whatever_their_case() {
        check(&["NULL", "", "Ana", "ana maría", "Eva", "ÑU"], false);
        // A text that looks like a number is a text.
        check(&["10", "9"], false);
        check(&["0", "1"], false);
        check(&["0x00AB", "0x01"], false);
        let values = ["b", "NULL", "a", "B", "A", "NULL"];
        assert_eq!(
            sorted(&values, false),
            [
                ["NULL", "NULL", "A", "a", "B", "b"],
                ["b", "B", "a", "A", "NULL", "NULL"]
            ]
        );
    }

    #[test]
    fn texts_are_sorted_as_in_spanish() {
        check(
            &[
                "NULL", "", "alba", "Álvaro", "Ana", "nube", "Núñez", "ñandú", "oso", "Zoe",
            ],
            false,
        );
        check(&["cantar", "canzonetista", "caña", "cañón", "cao"], false);
        // Accents and case only tell apart what is the same without them.
        check(
            &["JOSE", "JOSÉ", "Jose", "José", "jose", "josé", "José A"],
            false,
        );
        // An accent can come as a character of its own.
        check(
            &["alba", "A\u{301}lvaro", "ana", "nz", "n\u{303}a", "o"],
            false,
        );
    }
}
