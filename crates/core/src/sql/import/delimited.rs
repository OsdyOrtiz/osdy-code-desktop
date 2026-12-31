//! CSV and its relatives: which encoding and which delimiter, and the rows.

use std::io::Read as _;

use encoding_rs::{UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};

use super::{Cell, Limit, MAX_TEXT, Oddity, Refused, Rows};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16,
    /// What isn't valid UTF-8 is taken as this one.
    Windows1252,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delimiter {
    Comma,
    Semicolon,
    Tab,
    Pipe,
}

impl Delimiter {
    /// When several cut the rows alike, the first one wins: a comma is also
    /// the decimal mark of files that are cut by another.
    pub const ALL: [Self; 4] = [Self::Tab, Self::Semicolon, Self::Pipe, Self::Comma];

    pub fn char(self) -> char {
        match self {
            Self::Comma => ',',
            Self::Semicolon => ';',
            Self::Tab => '\t',
            Self::Pipe => '|',
        }
    }

    fn reader<R: std::io::Read>(self, text: R) -> csv::Reader<R> {
        csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(self.char() as u8)
            .from_reader(text)
    }
}

pub(super) struct Text {
    text: String,
    pub encoding: Encoding,
    pub delimiter: Delimiter,
}

/// Written after the file's end: if it isn't the last record, some quotes
/// were left open. No text file has it: a `NUL` isn't text.
const END: &str = "\0end";

impl Text {
    /// In the `encoding` that is said, or in the one it seems to be.
    pub fn open(bytes: Vec<u8>, encoding: Option<Encoding>) -> Result<Self, Refused> {
        let (text, encoding) = match encoding {
            Some(encoding) => (decode_as(&bytes, encoding)?, encoding),
            None => decode(bytes)?,
        };
        if text.trim().is_empty() {
            return Err(Refused::Empty);
        }
        let delimiter = detect(&text);
        Ok(Self {
            text,
            encoding,
            delimiter,
        })
    }

    pub fn read(&self, rows: &mut Rows) -> Result<(), Refused> {
        let text = self.text.as_bytes();
        let end = format!("\n{END}\n");
        let mut reader = self.delimiter.reader(text.chain(end.as_bytes()));
        let mut record = csv::StringRecord::new();
        // How far lines were counted, and how many there were.
        let (mut counted, mut line) = (0, 1);
        let mut width = None;
        // The first of the blank lines since the last row.
        let mut blank = None;
        loop {
            let mut start = reader.position().byte() as usize;
            let read = reader.read_record(&mut record);
            // Reading memory that already is text can't fail.
            if !read.map_err(|error| Refused::Damaged(error.to_string()))? {
                break;
            }
            // The end of the line before: `\r\n` is a single one.
            if start > 0 && text.get(start - 1..=start) == Some(b"\r\n") {
                start += 1;
            }
            line += breaks(text, counted, start);
            counted = start;
            let is_break = |at: &usize| matches!(text.get(*at), Some(b'\r' | b'\n'));
            while is_break(&counted) {
                let long = text[counted..].starts_with(b"\r\n");
                counted += if long { 2 } else { 1 };
                blank.get_or_insert(line);
                line += 1;
            }
            if record.len() == 1 && &record[0] == END {
                break;
            }

            let used = (0..record.len()).rev().find(|at| !record[*at].is_empty());
            // `""` alone is a row with an empty text; `;` has nothing.
            let read = reader.position().byte() as usize;
            let quoted = || text[counted..read.min(text.len())].contains(&b'"');
            let Some(last) = used.or_else(|| quoted().then(|| record.len() - 1)) else {
                blank.get_or_insert(line);
                continue;
            };
            // Blank rows count only between others.
            let first = blank.take().unwrap_or(line);
            if !rows.rows.is_empty() {
                for line in first..line {
                    rows.warn(Oddity::BlankRow, line, None);
                }
            }
            if *width.get_or_insert(record.len()) != record.len() {
                rows.warn(Oddity::UnevenRow, line, None);
            }
            for (column, value) in record.iter().enumerate().take(last + 1) {
                let mut value = value;
                if column == last && value.ends_with(&end) {
                    value = &value[..value.len() - end.len()];
                    rows.warn(Oddity::OpenQuotes, line, Some(column));
                }
                if value.is_empty() && column < last {
                    continue;
                }
                if rows.put(line, column, Cell::Text(value.into()))?.is_break() {
                    return Ok(());
                }
            }
        }
        let damaged = match self.encoding {
            Encoding::Windows1252 => 0,
            _ => self.text.matches('\u{fffd}').count(),
        };
        if damaged > 0 {
            rows.warnings.push(super::Warning {
                kind: Oddity::DamagedText,
                count: damaged,
                first: Vec::new(),
            });
        }
        Ok(())
    }
}

/// The line breaks that start between two places: `\n`, `\r` or both.
fn breaks(text: &[u8], from: usize, to: usize) -> usize {
    let to = to.min(text.len());
    let from = from.min(to);
    let ends = |at: &usize| match text[*at] {
        b'\n' => true,
        b'\r' => text.get(at + 1) != Some(&b'\n'),
        _ => false,
    };
    (from..to).filter(ends).count()
}

fn decode(bytes: Vec<u8>) -> Result<(String, Encoding), Refused> {
    let too_long = Refused::TooLarge(Limit::Text);
    let wide = match bytes.as_slice() {
        [0xff, 0xfe, ..] => Some(UTF_16LE),
        [0xfe, 0xff, ..] => Some(UTF_16BE),
        _ => without_mark(&bytes),
    };
    if let Some(wide) = wide {
        let (text, _) = wide.decode_with_bom_removal(&bytes);
        if text.contains('\0') {
            return Err(Refused::Unknown);
        }
        return if text.len() > MAX_TEXT {
            Err(too_long)
        } else {
            Ok((text.into_owned(), Encoding::Utf16))
        };
    }
    if bytes.contains(&0) {
        return Err(Refused::Unknown);
    }
    // The mark at its start, if it has one, is `csv`'s to skip.
    match String::from_utf8(bytes) {
        Ok(text) => Ok((text, Encoding::Utf8)),
        Err(error) => {
            let bytes = error.into_bytes();
            let (text, _) = WINDOWS_1252.decode_without_bom_handling(&bytes);
            Ok((text.into_owned(), Encoding::Windows1252))
        }
    }
}

/// What isn't valid in it is `U+FFFD`, which its reading counts.
fn decode_as(bytes: &[u8], encoding: Encoding) -> Result<String, Refused> {
    let (text, _) = match encoding {
        // Its mark, if it has one, is `csv`'s to skip.
        Encoding::Utf8 => UTF_8.decode_without_bom_handling(bytes),
        Encoding::Windows1252 => WINDOWS_1252.decode_without_bom_handling(bytes),
        Encoding::Utf16 => {
            let wide = if bytes.starts_with(&[0xfe, 0xff]) {
                UTF_16BE
            } else {
                without_mark(bytes).unwrap_or(UTF_16LE)
            };
            wide.decode_with_bom_removal(bytes)
        }
    };
    if text.contains('\0') {
        Err(Refused::Unknown)
    } else if text.len() > MAX_TEXT {
        Err(Refused::TooLarge(Limit::Text))
    } else {
        Ok(text.into_owned())
    }
}

/// UTF-16 that doesn't say so: every ASCII character has a zero on one side,
/// and always the same.
fn without_mark(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let sample = &bytes[..bytes.len().min(4096)];
    let zeros = |side: usize| {
        sample
            .iter()
            .skip(side)
            .step_by(2)
            .filter(|b| **b == 0)
            .count()
    };
    let many = sample.len() / 4;
    match (zeros(0), zeros(1)) {
        (0, low) if low > many => Some(UTF_16LE),
        (high, 0) if high > many => Some(UTF_16BE),
        _ => None,
    }
}

/// The one that cuts most of the first rows in the same number of values.
fn detect(text: &str) -> Delimiter {
    const BYTES: usize = 64 * 1024;
    const RECORDS: usize = 100;
    let mut cut = text.len().min(BYTES);
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let sample = &text[..cut];
    let alike = |delimiter: Delimiter| {
        let records = delimiter.reader(sample.as_bytes()).into_records();
        let mut widths: Vec<_> = records
            .filter_map(|record| Some(record.ok()?.len()))
            .take(RECORDS)
            .collect();
        // Half a record.
        if cut < text.len() && widths.len() > 1 && widths.len() < RECORDS {
            widths.pop();
        }
        let same = |width: usize| widths.iter().filter(|other| **other == width).count();
        let usual = widths
            .iter()
            .copied()
            .max_by_key(|width| (same(*width), *width));
        usual.filter(|width| *width > 1).map_or(0, same)
    };
    let mut best = (0, None);
    for delimiter in Delimiter::ALL {
        let score = alike(delimiter);
        if score > best.0 {
            best = (score, Some(delimiter));
        }
    }
    // One column: any that doesn't cut it.
    let absent = |delimiter: &Delimiter| !sample.contains(delimiter.char());
    best.1
        .or_else(|| Delimiter::ALL.into_iter().rev().find(absent))
        .unwrap_or(Delimiter::Comma)
}
