//! Spreadsheets, read with `calamine`: xlsx, xlsb, xls and ods.
//!
//! What a hostile file can do. A zip's parts are first inflated to nowhere,
//! up to [`MAX_UNZIPPED`], whatever sizes it declares. An xlsx's or xlsb's
//! cells come one at a time, so [`MAX_CELLS`] and [`MAX_TEXT`] stop them as
//! they are read. `calamine` reads an xls whole when it opens it, with a limit
//! of its own that takes ours; and an ods, with one that is too high and comes
//! after spreading each row's repeated cells, so [`spread`] counts them
//! before. A panic inside is a damaged file. What isn't stopped: `calamine`
//! copies an xls's shared texts to each cell before anyone can count them, so
//! one made on purpose, with a long text in millions of cells, can still take
//! the memory of the process.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};

use calamine::{
    Data, DataRef, Ods, OdsError, Reader as _, Sheet as Tab, SheetType, SheetVisible, Sheets, Xls,
    XlsError, XlsOptions, Xlsb, XlsbError, Xlsx, XlsxError,
};
use zip::ZipArchive;
use zip::result::ZipError;

use super::columns::moment;
use super::{Cell, Limit, MAX_CELLS, MAX_TEXT, MAX_UNZIPPED, Oddity, Refused, Rows, Sheet};
use crate::usage::time::days_from_civil;

type Bytes = Cursor<Vec<u8>>;
pub(super) type Book = Sheets<Bytes>;

/// Excel's own limit, which only a damaged file passes.
const COLUMNS: u32 = 16_384;
const DAY: i64 = 86_400_000;

/// A zip or a compound file: nothing else is a spreadsheet, nor is it text.
pub(super) fn is_book(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(&COMPOUND)
}

const COMPOUND: [u8; 8] = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];

pub(super) fn open(bytes: Vec<u8>) -> Result<(Book, Vec<Sheet>), Refused> {
    let book = contained(|| {
        if bytes.starts_with(&COMPOUND) {
            open_old(bytes)
        } else {
            open_zip(bytes)
        }
    })?;
    let is_table = |tab: &&Tab| tab.typ == SheetType::WorkSheet;
    let sheets = book.sheets_metadata().iter().filter(is_table);
    let sheets: Vec<_> = sheets
        .map(|tab| Sheet {
            name: tab.name.clone(),
            hidden: tab.visible != SheetVisible::Visible,
        })
        .collect();
    if sheets.is_empty() {
        return Err(Refused::Empty);
    }
    Ok((book, sheets))
}

/// A panic is the reader's way to say that it didn't expect something.
pub(super) fn contained<T>(work: impl FnOnce() -> Result<T, Refused>) -> Result<T, Refused> {
    catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(Refused::Damaged("The reader stopped unexpectedly.".into())))
}

fn open_old(bytes: Vec<u8>) -> Result<Book, Refused> {
    // An xlsx with a password is inside one of these, and only its own reader
    // says so.
    if let Err(XlsxError::Password) = Xlsx::new(Cursor::new(bytes.as_slice())) {
        return Err(Refused::Password);
    }
    let mut options = XlsOptions::default();
    options.max_cells = MAX_CELLS;
    let book = Xls::new_with_options(Cursor::new(bytes), options).map_err(xls)?;
    Ok(Sheets::Xls(book))
}

/// Reads every part of the zip to nowhere, up to `most` bytes in all.
pub(super) fn inflate(zip: &mut ZipArchive<Cursor<&[u8]>>, most: u64) -> Result<(), Refused> {
    let mut left = most;
    for at in 0..zip.len() {
        let part = match zip.by_index(at) {
            Err(ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED)) => {
                return Err(Refused::Password);
            }
            part => part.map_err(|error| Refused::Damaged(error.to_string()))?,
        };
        let read = std::io::copy(&mut part.take(left + 1), &mut std::io::sink());
        let read = read.map_err(|error| Refused::Damaged(error.to_string()))?;
        left = left
            .checked_sub(read)
            .ok_or(Refused::TooLarge(Limit::Unzipped))?;
    }
    Ok(())
}

fn open_zip(bytes: Vec<u8>) -> Result<Book, Refused> {
    let damaged = |error: ZipError| Refused::Damaged(error.to_string());
    let mut zip = ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(damaged)?;
    inflate(&mut zip, MAX_UNZIPPED)?;
    let names: Vec<_> = zip
        .file_names()
        .flatten()
        .map(|name| name.to_lowercase())
        .collect();
    let has = |ending: &str| names.iter().any(|name| name.ends_with(ending));
    let (binary, open_document) = (has("workbook.bin"), has("content.xml"));
    let excel = has("workbook.xml");
    if binary {
        Ok(Sheets::Xlsb(Xlsb::new(Cursor::new(bytes)).map_err(xlsb)?))
    } else if open_document {
        let mut content = String::new();
        let mut part = zip.by_name("content.xml").map_err(damaged)?;
        let read = part.read_to_string(&mut content);
        // In another encoding it couldn't be counted.
        if read.is_err() || content.contains('\0') {
            return Err(Refused::Damaged("content.xml isn't UTF-8.".into()));
        }
        drop(part);
        if let Some(limit) = spread(&content) {
            return Err(Refused::TooLarge(limit));
        }
        drop(content);
        Ok(Sheets::Ods(Ods::new(Cursor::new(bytes)).map_err(ods)?))
    } else if excel {
        Ok(Sheets::Xlsx(Xlsx::new(Cursor::new(bytes)).map_err(xlsx)?))
    } else {
        Err(Refused::Unknown)
    }
}

fn xlsx(error: XlsxError) -> Refused {
    match error {
        XlsxError::Password => Refused::Password,
        error => Refused::Damaged(error.to_string()),
    }
}

fn xlsb(error: XlsbError) -> Refused {
    match error {
        XlsbError::Password => Refused::Password,
        error => Refused::Damaged(error.to_string()),
    }
}

fn xls(error: XlsError) -> Refused {
    match error {
        XlsError::Password => Refused::Password,
        XlsError::CellLimitExceeded { .. } => Refused::TooLarge(Limit::Cells),
        error => Refused::Damaged(error.to_string()),
    }
}

fn ods(error: OdsError) -> Refused {
    match error {
        OdsError::Password => Refused::Password,
        OdsError::CellLimitExceeded { .. } => Refused::TooLarge(Limit::Cells),
        error => Refused::Damaged(error.to_string()),
    }
}

/// What an ods makes, at most, once what it says is repeated is spread: cells,
/// as each row takes them and as a sheet with every row as wide as the widest,
/// and bytes of text.
fn spread(content: &str) -> Option<Limit> {
    // The largest, if it is written twice; what doesn't read is not trusted.
    let repeated = |tag: &str, name: &str| -> usize {
        let values = tag.split(name).skip(1).map(|after| {
            let after = after.trim_start_matches(|c: char| c.is_whitespace() || "=\"'".contains(c));
            let value = after.split(['"', '\'']).next();
            value.and_then(|value| value.parse().ok())
        });
        values
            .map(|value| value.unwrap_or(usize::MAX))
            .max()
            .unwrap_or(1)
    };
    let (mut own, mut dense, mut text) = (0_usize, 0_usize, 0_usize);
    // Of the sheet, up to its last row and cell with something.
    let (mut rows, mut full_rows, mut widest, mut row_repeats) = (0_usize, 0, 0, 1);
    let (mut cells, mut full_cells) = (0_usize, 0);
    // Where the cell being read starts, and how many times it is there.
    let mut open: Option<(usize, usize)> = None;
    let mut at = 0;
    for tag in content.split('<') {
        let start = at;
        at += tag.len() + 1;
        let is_cell =
            tag.starts_with("table:table-cell") || tag.starts_with("table:covered-table-cell");
        if (is_cell || tag.starts_with("/table:table-row"))
            && let Some((from, times)) = open.take()
        {
            text = text.saturating_add((start - from).saturating_mul(times));
        }
        if is_cell {
            let more = repeated(tag, "number-columns-repeated").min(COLUMNS as usize);
            cells = (cells + more).min(COLUMNS as usize);
            if tag.contains("value-type") || tag.contains("formula") || !tag.contains("/>") {
                own = own.saturating_add(cells - full_cells);
                (full_cells, full_rows) = (cells, rows);
                widest = widest.max(cells);
                open = Some((start, more.saturating_mul(row_repeats)));
            }
        } else if tag.starts_with("table:table-row") {
            (cells, full_cells) = (0, 0);
            row_repeats = repeated(tag, "number-rows-repeated").min(1_048_576);
            rows = rows.saturating_add(row_repeats);
        } else if tag.starts_with("/table:table>") {
            dense = dense.saturating_add(full_rows.saturating_mul(widest));
            (rows, full_rows, widest) = (0, 0, 0);
        }
    }
    if own.max(dense) > MAX_CELLS {
        Some(Limit::Cells)
    } else {
        (text > MAX_TEXT).then_some(Limit::Text)
    }
}

pub(super) fn read(book: &mut Book, name: &str, rows: &mut Rows) -> Result<(), Refused> {
    contained(|| match book {
        Sheets::Xlsx(book) => {
            let is_1904 = book.has_1904_epoch();
            let mut cells = book.worksheet_cells_reader(name).map_err(xlsx)?;
            let mut first_days = HashMap::new();
            while let Some(cell) = cells.next_cell_with_formula_metadata().map_err(xlsx)? {
                let value = Data::from(cell.value);
                let first_day = in_first_day(&value).filter(|_| is_1904);
                if put(rows, cell.pos, value, cell.formula.is_some(), is_1904)? {
                    break;
                }
                if let Some(first_day) = first_day {
                    first_days.insert(cell.pos, first_day);
                }
            }
            drop(cells);
            if !first_days.is_empty() {
                let mut cells = book.worksheet_cells_reader(name).map_err(xlsx)?;
                while let Some((row, column, style)) = cells.next_style_id().map_err(xlsx)? {
                    let Some((days, duration)) = first_days.remove(&(row, column)) else {
                        continue;
                    };
                    let format = (cells.styles().get(style))
                        .and_then(|style| style.number_format.as_ref())
                        .map(|format| shown_by(&format.format_code, days));
                    let shows = match format {
                        Some(shows) => shows,
                        None if duration => Shows::Time,
                        None => Shows::Either,
                    };
                    let line = row as usize + 1;
                    // In the sheet's order, which is by line.
                    let own = rows.rows.binary_search_by_key(&line, |row| row.line);
                    let own = own.ok().and_then(|at| rows.rows.get_mut(at));
                    if let Some(cell) = own.and_then(|row| row.cells.get_mut(column as usize)) {
                        *cell = serial(days, shows, true);
                    }
                    if shows == Shows::Either {
                        rows.warn(Oddity::DayOrTime, line, Some(column as usize));
                    }
                    if first_days.is_empty() {
                        break;
                    }
                }
            }
            // A second reading, which a preview is spared.
            let merged = match rows.most {
                None => book.merge_cells_by_sheet_name(name).map_err(xlsx)?,
                Some(_) => Vec::new(),
            };
            warn_merged(rows, merged);
            Ok(())
        }
        Sheets::Xlsb(book) => {
            let is_1904 = book.has_1904_epoch();
            let mut cells = book.worksheet_cells_reader(name).map_err(xlsb)?;
            while let Some(cell) = cells.next_cell().map_err(xlsb)? {
                let value: &DataRef = cell.get_value();
                if put_without_format(rows, cell.get_position(), value.clone().into(), is_1904)? {
                    return Ok(());
                }
            }
            drop(cells);
            let merged = match rows.most {
                None => book.merge_cells_by_sheet_name(name).map_err(xlsb)?,
                Some(_) => Vec::new(),
            };
            warn_merged(rows, merged);
            Ok(())
        }
        Sheets::Xls(book) => {
            let is_1904 = book.has_1904_epoch();
            let range = book.worksheet_range(name).map_err(xls)?;
            let start = range.start().unwrap_or_default();
            for (row, column, value) in range.used_cells() {
                let at = (start.0 + row as u32, start.1 + column as u32);
                if put_without_format(rows, at, value.clone(), is_1904)? {
                    return Ok(());
                }
            }
            warn_merged(rows, book.merge_cells_by_sheet_name(name).map_err(xls)?);
            Ok(())
        }
        Sheets::Ods(book) => {
            let range = book.worksheet_range(name).map_err(ods)?;
            let formulas = book.worksheet_formula(name).map_err(ods)?;
            let start = range.start().unwrap_or_default();
            for (row, column, value) in range.cells() {
                let at = (start.0 + row as u32, start.1 + column as u32);
                let empty = *value == Data::Empty;
                let formula = empty && formulas.get_value(at).is_some_and(|text| !text.is_empty());
                if put(rows, at, value.clone(), formula, false)? {
                    return Ok(());
                }
            }
            Ok(())
        }
    })
}

/// The day or part of one, and whether it is a duration, of a date's cell that
/// in a workbook that counts from 1904 is of its first day, or only a time.
fn in_first_day(value: &Data) -> Option<(f64, bool)> {
    match value {
        Data::DateTime(moment) if (0. ..1.).contains(&moment.as_f64()) => {
            Some((moment.as_f64(), moment.is_duration()))
        }
        _ => None,
    }
}

/// As [`put`], for a file whose reader doesn't give the formats.
fn put_without_format(
    rows: &mut Rows,
    (row, column): (u32, u32),
    value: Data,
    is_1904: bool,
) -> Result<bool, Refused> {
    let unknown = is_1904 && matches!(in_first_day(&value), Some((_, false)));
    let enough = put(rows, (row, column), value, false, is_1904)?;
    if unknown && !enough {
        rows.warn(Oddity::DayOrTime, row as usize + 1, Some(column as usize));
    }
    Ok(enough)
}

/// Whether there are already rows enough.
fn put(
    rows: &mut Rows,
    (row, column): (u32, u32),
    value: Data,
    formula: bool,
    is_1904: bool,
) -> Result<bool, Refused> {
    let (line, at) = (row as usize + 1, column as usize);
    if column >= COLUMNS {
        return Err(Refused::Damaged(format!("Column {column} doesn't exist.")));
    }
    let last = rows.rows.last().map(|row| row.line);
    let odd = match &value {
        Data::Empty if !formula => return Ok(false),
        // What a formula gives to look empty.
        Data::String(text) if text.is_empty() => return Ok(false),
        Data::Empty => Some(Oddity::NoResult),
        Data::Error(_) => Some(Oddity::ErrorValue),
        _ => None,
    };
    let is_date = matches!(value, Data::DateTime(_));
    // A row with nothing but errors is still a row.
    let cell = if odd.is_some() {
        Cell::Empty
    } else {
        cell(value, is_1904)
    };
    let false_day = is_date && matches!(&cell, Cell::Text(text) if text.starts_with(FALSE_DAY));
    let long = matches!(cell, Cell::Number(n) if n.fract() == 0. && n.abs() >= 1e15);
    if rows.put(line, at, cell)?.is_break() {
        return Ok(true);
    }
    if let Some(last) = last.filter(|last| last + 1 < line) {
        for blank in last + 1..line {
            rows.warn(Oddity::BlankRow, blank, None);
        }
    }
    if let Some(odd) = odd {
        rows.warn(odd, line, Some(at));
    }
    if false_day {
        rows.warn(Oddity::FalseLeapDay, line, Some(at));
    }
    if long {
        rows.warn(Oddity::LongNumber, line, Some(at));
    }
    Ok(false)
}

fn warn_merged(rows: &mut Rows, merged: Vec<calamine::Dimensions>) {
    // Past the values there is nothing to miss.
    let last = rows.rows.last().map_or(0, |row| row.line);
    for area in merged {
        let line = area.start.0 as usize + 1;
        if line <= last && area.start != area.end {
            rows.warn(Oddity::Merged, line, Some(area.start.1 as usize));
        }
    }
}

const FALSE_DAY: &str = "1900-02-29";

fn cell(value: Data, is_1904: bool) -> Cell {
    match value {
        Data::Int(number) => Cell::Number(number as f64),
        Data::Float(number) => Cell::Number(number),
        Data::String(text) => Cell::Text(text.into()),
        Data::Bool(value) => Cell::Bool(value),
        Data::DateTime(moment) => {
            let shows = match moment.is_duration() {
                true => Shows::Time,
                false => Shows::Either,
            };
            serial(moment.as_f64(), shows, is_1904)
        }
        // An offset, or decimals past what is kept: as it is written.
        Data::DateTimeIso(text) => moment(&text).unwrap_or(Cell::Text(text.into())),
        Data::DurationIso(text) => match period(&text) {
            Some(milliseconds) => time(milliseconds),
            None => Cell::Text(text.into()),
        },
        Data::Error(_) | Data::Empty => Cell::Empty,
    }
}

/// What a cell's format shows of its number.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shows {
    Time,
    /// With its time or without it.
    Date,
    /// A date's format, but not which.
    Either,
}

/// What a format shows of `days`, less than one: it can have a section for what
/// is over zero, another for what is under and another for zero. One without
/// anything of a date, as a `"-"`, says nothing: it is as the ones over zero.
fn shown_by(format: &str, days: f64) -> Shows {
    let mut sections = vec![String::new()];
    let mut all = format.chars();
    while let Some(c) = all.next() {
        let own = match c.to_ascii_lowercase() {
            '"' => {
                _ = all.find(|c| *c == '"');
                continue;
            }
            '\\' | '_' | '*' => {
                _ = all.next();
                continue;
            }
            '[' => {
                let inside: String = all.by_ref().take_while(|c| *c != ']').collect();
                // `[<0.5]`: the sections are for what it says.
                if inside.starts_with(['<', '>', '=']) {
                    return Shows::Either;
                }
                // A duration's `[h]`; not `[Red]` or `[$-409]`.
                let duration = !inside.is_empty() && inside.chars().all(|c| "hHmMsS".contains(c));
                match duration {
                    true => 'h',
                    false => continue,
                }
            }
            ';' => {
                sections.push(String::new());
                continue;
            }
            c => c,
        };
        if let Some(section) = sections.last_mut() {
            section.push(own);
        }
    }
    let shows = |section: &str| {
        let section = section.replace("general", "").replace("am/pm", "");
        if section.contains(['d', 'y', 'b', 'e', 'g']) || section.contains("aaa") {
            Some(Shows::Date)
        } else if section.contains(['h', 's']) {
            Some(Shows::Time)
        } else {
            section.contains('m').then_some(Shows::Date)
        }
    };
    let zero = sections.get(2).filter(|_| days == 0.);
    let own = zero.and_then(|section| shows(section));
    own.or_else(|| shows(&sections[0])).unwrap_or(Shows::Either)
}

/// A date and time as a spreadsheet counts it, in days, to the millisecond:
/// its own precision. Less than a day is a time unless its format shows the
/// day, which in a workbook that counts from 1904 is its first one; there, when
/// the format isn't known, it stays as the number it is.
fn serial(days: f64, shows: Shows, is_1904: bool) -> Cell {
    // Up to 9999-12-31.
    let most = if is_1904 { 2_957_003. } else { 2_958_465. };
    let milliseconds = (days * DAY as f64).round();
    if !(0. ..(most + 1.) * DAY as f64).contains(&milliseconds) {
        return Cell::Number(days);
    }
    let milliseconds = milliseconds as i64;
    let (day, rest) = (milliseconds / DAY, milliseconds % DAY);
    if day == 0 && is_1904 && shows == Shows::Either {
        return Cell::Number(days);
    }
    if shows == Shows::Time || day == 0 && !is_1904 {
        return time(milliseconds);
    }
    let first = match (is_1904, day) {
        (true, _) => days_from_civil(1904, 1, 1),
        // Excel's 1900 has a 29 February that never was.
        (false, ..60) => days_from_civil(1899, 12, 31),
        (false, 60) => {
            let clock = Cell::Time(rest * 10_000).text().into_owned();
            let text = if rest == 0 {
                FALSE_DAY.to_owned()
            } else {
                format!("{FALSE_DAY} {clock}")
            };
            return Cell::Text(text.into());
        }
        (false, _) => days_from_civil(1899, 12, 30),
    };
    let day = (first + day) as i32;
    if rest == 0 {
        Cell::Date(day)
    } else {
        Cell::DateTime(day, rest * 10_000)
    }
}

/// A time of the day, or, from 24 hours on, what the sheet shows: `25:30:00`.
fn time(milliseconds: i64) -> Cell {
    let hours = milliseconds / 3_600_000;
    if hours < 24 {
        return Cell::Time(milliseconds * 10_000);
    }
    let within = Cell::Time(milliseconds % 3_600_000 * 10_000);
    // `00:30:00` without its hour.
    let text = format!("{hours}{}", &within.text()[2..]);
    Cell::Text(text.into())
}

/// `PT12H30M05.5S` in milliseconds, when it is exact.
fn period(text: &str) -> Option<i64> {
    let mut rest = text.strip_prefix("PT")?;
    let mut total = 0_i64;
    for (unit, size) in [('H', 3_600_000), ('M', 60_000), ('S', 1000)] {
        let Some((number, after)) = rest.split_once(unit) else {
            continue;
        };
        rest = after;
        let (whole, decimals) = number.split_once('.').unwrap_or((number, ""));
        let decimals = decimals.trim_end_matches('0');
        if decimals.len() > 3 || (unit != 'S' && !decimals.is_empty()) {
            return None;
        }
        let whole: u32 = whole.parse().ok()?;
        let decimals: u32 = format!("{decimals:0<3}").parse().ok()?;
        total += i64::from(whole) * size + i64::from(decimals);
    }
    rest.is_empty().then_some(total)
}
