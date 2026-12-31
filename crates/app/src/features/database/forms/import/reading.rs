//! Reading the file away from the window, always from the start: a question
//! is a file and how to read it, and its answer has everything that follows.

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

use gentle_core::sql::import::{
    Delimited, Delimiter, Encoding, Limit, MAX_CELLS, MAX_FILE, MAX_TEXT, MAX_UNZIPPED, Oddity,
    Place, Proposal, Refused, Sheet, Source, Table, Warning, propose,
};

use super::super::dump::parts::size;
use crate::features::database::design::grouped;
use crate::shared::i18n::t;

/// How to read it; what is `None` is found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Choices {
    pub(super) sheet: usize,
    pub(super) encoding: Option<Encoding>,
    pub(super) delimiter: Option<Delimiter>,
    pub(super) headers: Option<bool>,
}

/// The file as it was read.
pub(super) struct Read {
    pub(super) sheets: Vec<Sheet>,
    /// `None` for a spreadsheet.
    pub(super) delimited: Option<Delimited>,
    pub(super) table: Arc<Table>,
    pub(super) proposals: Vec<Proposal>,
}

pub(super) fn read(path: &Path, choices: Choices) -> Result<Read, String> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    // One more than it takes tells that it is too large.
    let read = file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes);
    read.map_err(|error| error.to_string())?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    understand(&name, bytes, choices).map_err(|refused| explain(&refused))
}

fn understand(name: &str, bytes: Vec<u8>, choices: Choices) -> Result<Read, Refused> {
    let mut source = match choices.encoding {
        Some(encoding) => Source::open_as(name, bytes, encoding)?,
        None => Source::open(name, bytes)?,
    };
    if let Some(delimiter) = choices.delimiter {
        source.set_delimiter(delimiter);
    }
    let mut table = source.read(choices.sheet, None)?;
    if let Some(headers) = choices.headers {
        table.set_headers(headers);
    }
    Ok(Read {
        proposals: propose(&table),
        sheets: source.sheets().to_vec(),
        delimited: source.delimited(),
        table: Arc::new(table),
    })
}

/// Why a file isn't read, in words.
fn explain(refused: &Refused) -> String {
    let limit = |text: &'static str, limit: String| t(text).replace("{limit}", &limit);
    match refused {
        Refused::Empty => t("It has nothing inside.").into(),
        Refused::TooLarge(Limit::File) => {
            limit("It is too large: at most {limit}.", size(MAX_FILE as u64))
        }
        Refused::TooLarge(Limit::Unzipped) => limit(
            "What it has compressed inside is too large: at most {limit}.",
            size(MAX_UNZIPPED),
        ),
        Refused::TooLarge(Limit::Cells) => limit(
            "It has too many cells: at most {limit}.",
            grouped(MAX_CELLS as u64),
        ),
        Refused::TooLarge(Limit::Text) => limit(
            "Its text is too long: at most {limit}.",
            size(MAX_TEXT as u64),
        ),
        Refused::Password => {
            t("It is protected with a password. Save a copy without it and import that one.").into()
        }
        Refused::Damaged(why) => {
            t("It is damaged or can't be read: {error}").replace("{error}", why)
        }
        Refused::Unknown => t("It isn't a spreadsheet nor a text file.").into(),
        Refused::NoSheet => t("It doesn't have that sheet.").into(),
    }
}

/// What the file has of odd, with where it starts.
pub(super) fn odd(warning: &Warning, table: &Table) -> String {
    let text = t(match warning.kind {
        Oddity::ErrorValue => "Cells with an error, as #N/A, read as empty: {count}",
        Oddity::NoResult => {
            "Formulas without their result in the file, read as empty: {count}. Open it in Excel and save it again to have them"
        }
        Oddity::LongNumber => {
            "Whole numbers of 16 digits or more, whose last digits the spreadsheet already lost: {count}"
        }
        Oddity::FalseLeapDay => "Dates of 29 February 1900, a day that didn't exist, read as text: {count}",
        Oddity::DayOrTime => "Times, or dates of 1 January 1904, that the file doesn't tell apart, read as numbers: {count}",
        Oddity::Merged => "Merged cells, of which only the first has the value: {count}",
        Oddity::BlankRow => "Blank rows between others, left out: {count}",
        Oddity::UnevenRow => "Rows with more or fewer values than the first: {count}",
        Oddity::OpenQuotes => "Quotes that never close, so the rest of the file is one value: {count}",
        Oddity::DamagedText => {
            "Characters that aren't valid in this encoding, shown as �: {count}. Try another encoding"
        }
    })
    .replace("{count}", &grouped(warning.count as u64));
    if warning.first.is_empty() {
        return text;
    }
    let places: Vec<_> = warning.first.iter().map(|at| place(at, table)).collect();
    let more = if warning.count > places.len() {
        "…"
    } else {
        ""
    };
    format!("{text} ({}{more})", places.join("; "))
}

fn place(at: &Place, table: &Table) -> String {
    let line = t("line {line}").replace("{line}", &at.line.to_string());
    match at.column.and_then(|column| table.headers.get(column)) {
        Some(header) => format!("{line}, {header}"),
        None => line,
    }
}
