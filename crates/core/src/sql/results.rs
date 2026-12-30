//! A query's rows as the grid shows them, and as text to copy or export.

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

    /// Only these rows, as a result of its own.
    pub fn only(&self, rows: &[usize]) -> Self {
        Self {
            columns: self.columns.clone(),
            numbers: self.numbers.clone(),
            rows: rows.iter().map(|row| self.rows[*row].clone()).collect(),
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
        let only = set.only(&[1]);
        assert_eq!(only.tsv(0..1, true), "id\tno,te\n\ta \"b\" c");
        assert!(only.is_number(0) && !only.truncated());
    }
}
