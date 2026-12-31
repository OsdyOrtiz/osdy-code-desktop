//! A spreadsheet or a delimited file into a table: what the file holds, how
//! each column is read, where it goes, what doesn't fit, and the batches that
//! write it.
//!
//! The way through it: [`Source::open`] and [`Source::read`] a sheet,
//! [`propose`] a type for each column, build an [`Import`], [`check`] it and
//! send what [`batches`] gives. Nothing is guessed in silence: what can be
//! read in two ways is asked, and what the file lost comes as a [`Warning`].

use std::ops::ControlFlow;

mod columns;
mod delimited;
mod script;
mod sheet;
#[cfg(test)]
mod tests;

pub use columns::{
    Blank, Blocker, Check, DateOrder, Destination, Existing, Fill, Import, Issue, LISTED,
    NewColumn, NewTable, NumberFormat, PrimaryKey, Proposal, Reading, Reason, TableColumn, Type,
    Why, check, columns_query, propose, propose_as,
};
pub use delimited::{Delimiter, Encoding};
pub use script::{Batches, MAX_BATCH, MAX_ROWS, UNDO, batches, preview};

/// The largest file read.
pub const MAX_FILE: usize = 256 * 1024 * 1024;
/// What a compressed one may hold.
pub const MAX_UNZIPPED: u64 = 512 * 1024 * 1024;
/// Cells of a sheet up to the last one with a value in each row. A workbook in
/// an old or an open format counts all of its sheets, and their whole width.
pub const MAX_CELLS: usize = 20_000_000;
/// Of the values themselves: many cells can share one long text.
pub const MAX_TEXT: usize = 512 * 1024 * 1024;

/// Why a file isn't read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// It has nothing inside.
    Empty,
    TooLarge(Limit),
    Password,
    /// A spreadsheet that can't be read, with the reader's own words.
    Damaged(String),
    /// Neither a spreadsheet nor text.
    Unknown,
    /// There is no such sheet.
    NoSheet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// [`MAX_FILE`].
    File,
    /// [`MAX_UNZIPPED`].
    Unzipped,
    /// [`MAX_CELLS`].
    Cells,
    /// [`MAX_TEXT`].
    Text,
}

/// An open file.
pub struct Source {
    kind: Kind,
    sheets: Vec<Sheet>,
}

enum Kind {
    Book(Box<sheet::Book>),
    Text(delimited::Text),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    /// A delimited file's only one has the file's name, without its extension.
    pub name: String,
    pub hidden: bool,
}

/// How a delimited file was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delimited {
    pub encoding: Encoding,
    pub delimiter: Delimiter,
}

/// A value as the file holds it, not as a spreadsheet shows it.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Empty,
    Text(Box<str>),
    Number(f64),
    Bool(bool),
    /// Days since 1970-01-01.
    Date(i32),
    /// Tenths of a microsecond since midnight, as `datetime2` counts.
    Time(i64),
    DateTime(i32, i64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Its line in the sheet or the file, from 1. Blank rows aren't kept, and
    /// a text can take several lines: they don't always follow each other.
    pub line: usize,
    /// Up to the last one with a value: ask with [`Row::cell`].
    pub cells: Vec<Cell>,
}

/// A sheet's rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// As many as columns, all usable and different from each other.
    pub headers: Vec<String>,
    /// Without the headers' one.
    pub rows: Vec<Row>,
    pub warnings: Vec<Warning>,
    /// Only the first rows were read. It can't be imported.
    pub partial: bool,
    /// The row that gives the headers, when one does.
    header_row: Option<Row>,
}

/// Something in the file that someone should know before importing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub kind: Oddity,
    pub count: usize,
    /// The first [`PLACES`].
    pub first: Vec<Place>,
}

pub const PLACES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub line: usize,
    /// From 0; `None` when it is about the whole row.
    pub column: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Oddity {
    /// A cell with an error, as `#N/A`: read as empty.
    ErrorValue,
    /// A formula whose result isn't saved in the file: read as empty.
    NoResult,
    /// A whole number of 16 digits or more. A spreadsheet keeps 15: the others
    /// were lost when the file was written.
    LongNumber,
    /// 1900-02-29, which Excel believes in: read as that text.
    FalseLeapDay,
    /// In a workbook that counts from 1904, a date's cell under a day whose
    /// format isn't known: it is a time, or its first day. Read as a number.
    DayOrTime,
    /// Merged cells: only the first of them has the value.
    Merged,
    /// A row between others without any value: left out.
    BlankRow,
    /// A row with more or fewer values than the first one.
    UnevenRow,
    /// Quotes that never close: from there on, everything is one value.
    OpenQuotes,
    /// Characters that aren't valid in the file's encoding: `U+FFFD` instead.
    /// Only their count.
    DamagedText,
}

impl Source {
    /// `name` is the file's: it names the only table of a delimited one, and
    /// tells a spreadsheet's name on something that isn't one.
    pub fn open(name: &str, bytes: Vec<u8>) -> Result<Self, Refused> {
        Self::open_in(name, bytes, None)
    }

    /// The same, with a delimited file's encoding instead of the one found. A
    /// spreadsheet says its own.
    pub fn open_as(name: &str, bytes: Vec<u8>, encoding: Encoding) -> Result<Self, Refused> {
        Self::open_in(name, bytes, Some(encoding))
    }

    fn open_in(name: &str, bytes: Vec<u8>, encoding: Option<Encoding>) -> Result<Self, Refused> {
        if bytes.is_empty() {
            return Err(Refused::Empty);
        }
        if bytes.len() > MAX_FILE {
            return Err(Refused::TooLarge(Limit::File));
        }
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let (stem, extension) = file.rsplit_once('.').unwrap_or((file, ""));
        if sheet::is_book(&bytes) {
            let (book, sheets) = sheet::open(bytes)?;
            return Ok(Self {
                kind: Kind::Book(Box::new(book)),
                sheets,
            });
        }
        // Many web pages are downloaded as `.xls`.
        let markup = bytes.trim_ascii_start().starts_with(b"<");
        if markup && extension.to_ascii_lowercase().starts_with("xls") {
            return Err(Refused::Unknown);
        }
        Ok(Self {
            kind: Kind::Text(delimited::Text::open(bytes, encoding)?),
            sheets: vec![Sheet {
                name: stem.to_owned(),
                hidden: false,
            }],
        })
    }

    pub fn sheets(&self) -> &[Sheet] {
        &self.sheets
    }

    /// `None` for a spreadsheet.
    pub fn delimited(&self) -> Option<Delimited> {
        match &self.kind {
            Kind::Book(_) => None,
            Kind::Text(text) => Some(Delimited {
                encoding: text.encoding,
                delimiter: text.delimiter,
            }),
        }
    }

    /// Instead of the one found. Read again after it.
    pub fn set_delimiter(&mut self, delimiter: Delimiter) {
        if let Kind::Text(text) = &mut self.kind {
            text.delimiter = delimiter;
        }
    }

    /// The rows of a sheet: all of them, or the first `most` for a preview,
    /// whose warnings are only about what it read. Its first row is taken as headers
    /// when it looks like them: see [`Table::set_headers`].
    pub fn read(&mut self, sheet: usize, most: Option<usize>) -> Result<Table, Refused> {
        let name = &self.sheets.get(sheet).ok_or(Refused::NoSheet)?.name;
        // One more, which may be the headers.
        let mut rows = Rows::new(most.map(|most| most.saturating_add(1)));
        match &mut self.kind {
            Kind::Book(book) => sheet::read(book, name, &mut rows)?,
            Kind::Text(text) => text.read(&mut rows)?,
        }
        Ok(rows.finish(most))
    }
}

impl Row {
    pub fn cell(&self, column: usize) -> &Cell {
        self.cells.get(column).unwrap_or(&Cell::Empty)
    }
}

impl Table {
    pub fn has_headers(&self) -> bool {
        self.header_row.is_some()
    }

    /// Whether the first row names the columns or is one more.
    pub fn set_headers(&mut self, first_row: bool) {
        match self.header_row.take() {
            Some(row) if !first_row => self.rows.insert(0, row),
            None if first_row && !self.rows.is_empty() => {
                self.header_row = Some(self.rows.remove(0));
            }
            as_it_was => self.header_row = as_it_was,
        }
        self.headers = headers(self.header_row.as_ref(), self.headers.len());
    }
}

/// Names for `width` columns. A blank one is `Column3`, and one that repeats
/// another in any case gets a number: `Name_2`.
fn headers(row: Option<&Row>, width: usize) -> Vec<String> {
    /// What a name has room for, in UTF-16 units, minus a number's.
    const MOST: usize = 120;
    let mut taken = std::collections::HashSet::new();
    let name = |at: usize| {
        let text = row.map(|row| row.cell(at).text()).unwrap_or_default();
        let text = text.replace(char::is_control, " ");
        let mut units = 0;
        let kept = text.trim().chars().take_while(|c| {
            units += c.len_utf16();
            units <= MOST
        });
        let kept: String = kept.collect();
        if kept.is_empty() {
            format!("Column{}", at + 1)
        } else {
            kept.trim_end().to_owned()
        }
    };
    let mut names: Vec<_> = (0..width).map(name).collect();
    // The ones that are free keep theirs, wherever they are.
    let all: std::collections::HashSet<_> = names.iter().map(|name| name.to_lowercase()).collect();
    for name in &mut names {
        if !taken.insert(name.to_lowercase()) {
            let mut numbers = 2..;
            let free = numbers.find_map(|number| {
                let other = format!("{name}_{number}");
                let lower = other.to_lowercase();
                (!all.contains(&lower) && taken.insert(lower)).then_some(other)
            });
            *name = free.unwrap_or_default();
        }
    }
    names
}

/// A table while it is read.
struct Rows {
    rows: Vec<Row>,
    most: Option<usize>,
    warnings: Vec<Warning>,
    cells: usize,
    text: usize,
}

impl Rows {
    fn new(most: Option<usize>) -> Self {
        Self {
            rows: Vec::new(),
            most,
            warnings: Vec::new(),
            cells: 0,
            text: 0,
        }
    }

    fn warn(&mut self, kind: Oddity, line: usize, column: Option<usize>) {
        let at = self
            .warnings
            .iter()
            .position(|warning| warning.kind == kind);
        let at = at.unwrap_or_else(|| {
            self.warnings.push(Warning {
                kind,
                count: 0,
                first: Vec::new(),
            });
            self.warnings.len() - 1
        });
        let warning = &mut self.warnings[at];
        warning.count += 1;
        if warning.first.len() < PLACES {
            warning.first.push(Place { line, column });
        }
    }

    /// The value of a cell that has one. Breaks at a row past the ones wanted.
    /// Rows come in order; a file with them mixed is a damaged one.
    fn put(&mut self, line: usize, column: usize, cell: Cell) -> Result<ControlFlow<()>, Refused> {
        if self.rows.last().is_none_or(|row| row.line < line) {
            // One more than wanted tells that there are more.
            if self.most.is_some_and(|most| self.rows.len() > most) {
                return Ok(ControlFlow::Break(()));
            }
            self.rows.push(Row {
                line,
                cells: Vec::new(),
            });
        }
        let row = match self.rows.last_mut() {
            Some(row) if row.line == line => row,
            _ => return Err(Refused::Damaged("The rows are out of order.".into())),
        };
        if let Cell::Text(text) = &cell {
            self.text += text.len();
        }
        if column >= row.cells.len() {
            self.cells += column + 1 - row.cells.len();
            if self.cells > MAX_CELLS {
                return Err(Refused::TooLarge(Limit::Cells));
            }
            row.cells.resize(column + 1, Cell::Empty);
        }
        if self.text > MAX_TEXT {
            return Err(Refused::TooLarge(Limit::Text));
        }
        row.cells[column] = cell;
        Ok(ControlFlow::Continue(()))
    }

    fn finish(mut self, most: Option<usize>) -> Table {
        let width = self.rows.iter().map(|row| row.cells.len()).max();
        let mut table = Table {
            headers: vec![String::new(); width.unwrap_or_default()],
            header_row: None,
            partial: false,
            rows: std::mem::take(&mut self.rows),
            warnings: self.warnings,
        };
        table.set_headers(looks_like_headers(&table.rows));
        if let Some(most) = most {
            table.partial = table.rows.len() > most;
            table.rows.truncate(most);
        }
        table
    }
}

/// Texts, none of which reads as a number or a date, over at least one row.
fn looks_like_headers(rows: &[Row]) -> bool {
    let [first, _, ..] = rows else {
        return false;
    };
    let mut cells = first.cells.iter();
    let some = cells.clone().any(|cell| !cell.text().is_empty());
    some && cells.all(|cell| match cell {
        Cell::Empty => true,
        Cell::Text(text) => columns::is_plain(text),
        _ => false,
    })
}
