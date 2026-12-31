use std::io::{Cursor, Write as _};

use zip::{ZipWriter, write::SimpleFileOptions};

use super::*;
use crate::sql::batches::{Batch, split};
use crate::sql::guard::findings;
use crate::sql::results::ResultSet;
use crate::sql::rows::{Misfit, WRITTEN};
use crate::sql::tokens::{Kind as TokenKind, tokens};
use crate::usage::time::days_from_civil;

// Files.

fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, part) in parts {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(part.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Its cells' styles: 1 a date, 2 a date and time, 3 a time, 4 `[h]:mm:ss`,
/// 5 a percentage, 6 a custom date, and from 7 on, several sections: one for
/// what is over 0, another for what is under and another for 0.
const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="7"><numFmt numFmtId="164" formatCode="dd\-mm\-yyyy"/><numFmt numFmtId="165" formatCode="h:mm;h:mm;yyyy\-mm\-dd"/><numFmt numFmtId="166" formatCode="yyyy;yyyy;h:mm"/><numFmt numFmtId="167" formatCode="h:mm;h:mm;&quot;day -&quot;"/><numFmt numFmtId="168" formatCode="[&lt;0.5]h:mm;yyyy"/><numFmt numFmtId="169" formatCode="h:mm;h:mm;General;@"/><numFmt numFmtId="170" formatCode="[h]:mm;[h]:mm;yyyy"/></numFmts><cellXfs count="13"><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="22"/><xf numFmtId="21"/><xf numFmtId="46"/><xf numFmtId="10"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="166"/><xf numFmtId="167"/><xf numFmtId="168"/><xf numFmtId="169"/><xf numFmtId="170"/></cellXfs></styleSheet>"#;

/// A workbook with sheets by name, state and what is inside `<worksheet>`.
fn xlsx(strings: &[&str], is_1904: bool, sheets: &[(&str, &str, &str)]) -> Vec<u8> {
    let (mut list, mut links) = (String::new(), String::new());
    let mut parts = Vec::new();
    for (at, (name, state, inside)) in sheets.iter().enumerate() {
        let id = at + 1;
        list += &format!(r#"<sheet name="{name}" sheetId="{id}" state="{state}" r:id="r{id}"/>"#);
        links += &format!(
            r#"<Relationship Id="r{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{id}.xml"/>"#
        );
        parts.push((
            format!("xl/worksheets/sheet{id}.xml"),
            format!(
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{inside}</worksheet>"#
            ),
        ));
    }
    let strings: String = strings
        .iter()
        .map(|text| format!(r#"<si><t xml:space="preserve">{text}</t></si>"#))
        .collect();
    let date = if is_1904 { "1" } else { "0" };
    for (name, part) in [
        (
            "_rels/.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_owned(),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><workbookPr date1904="{date}"/><sheets>{list}</sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{links}<Relationship Id="s" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="t" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#
            ),
        ),
        ("xl/styles.xml", STYLES.to_owned()),
        (
            "xl/sharedStrings.xml",
            format!(
                r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{strings}</sst>"#
            ),
        ),
    ] {
        parts.push((name.to_owned(), part));
    }
    let parts: Vec<_> = parts.iter().map(|(a, b)| (&**a, &**b)).collect();
    zipped(&parts)
}

/// One sheet's rows, without headers.
fn sheet_of(is_1904: bool, inside: &str) -> Table {
    let bytes = xlsx(&["shared", "007"], is_1904, &[("a", "visible", inside)]);
    let mut table = Source::open("a.xlsx", bytes)
        .unwrap()
        .read(0, None)
        .unwrap();
    table.set_headers(false);
    table
}

fn read(bytes: &[u8]) -> Table {
    let mut source = Source::open("a.csv", bytes.to_vec()).unwrap();
    source.read(0, None).unwrap()
}

fn csv(text: &str) -> Table {
    read(text.as_bytes())
}

/// A column with these values, under a header.
fn column(values: &[&str]) -> Table {
    let mut text = String::from("h;x\n");
    for value in values {
        text += &format!("\"{}\";-\n", value.replace('"', "\"\""));
    }
    csv(&text)
}

fn text(value: &str) -> Cell {
    Cell::Text(value.into())
}

fn cells(table: &Table) -> Vec<Vec<String>> {
    let rows = table.rows.iter();
    rows.map(|row| {
        row.cells
            .iter()
            .map(|cell| cell.text().into_owned())
            .collect()
    })
    .collect()
}

type Places = Vec<(usize, Option<usize>)>;

fn kinds(table: &Table) -> Vec<(Oddity, usize, Places)> {
    let places = |warning: &Warning| warning.first.iter().map(|p| (p.line, p.column)).collect();
    let warnings = table.warnings.iter();
    warnings.map(|w| (w.kind, w.count, places(w))).collect()
}

fn days(year: i64, month: i64, day: i64) -> i32 {
    days_from_civil(year, month, day) as i32
}

const SECOND: i64 = 10_000_000;

// Delimited files.

#[test]
fn a_csv_gives_its_headers_and_rows_with_their_lines() {
    let file = b"id,name\r\n1,\"a\r\n\"\"b\"\"\"\r\n\r\n2,\r\n\r\n".to_vec();
    let mut source = Source::open("C:\\x\\People.of 1.csv", file).unwrap();
    assert_eq!(
        source.sheets(),
        [Sheet {
            name: "People.of 1".into(),
            hidden: false
        }]
    );
    let mut table = source.read(0, None).unwrap();
    assert_eq!(table.headers, ["id", "name"]);
    assert!(table.has_headers() && !table.partial);
    assert_eq!(
        table.rows,
        [
            Row {
                line: 2,
                cells: vec![text("1"), text("a\r\n\"b\"")]
            },
            Row {
                line: 5,
                cells: vec![text("2")]
            },
        ]
    );
    assert_eq!(kinds(&table), [(Oddity::BlankRow, 1, vec![(4, None)])]);
    assert_eq!(*table.rows[1].cell(9), Cell::Empty);

    table.set_headers(false);
    assert_eq!(table.headers, ["Column1", "Column2"]);
    assert_eq!((table.rows.len(), table.rows[0].line), (3, 1));
    table.set_headers(true);
    table.set_headers(true);
    assert_eq!((table.headers.len(), table.rows.len()), (2, 2));
    assert_eq!(source.read(1, None), Err(Refused::NoSheet));
}

#[test]
fn every_text_in_a_cell_comes_back() {
    let pieces = [
        "a", "\"", "\"\"", ",", ";", "\t", "|", "\n", "\r", "\r\n", "'", " ", "ñ", "😀",
        "\u{feff}", "GO", "\\", "--", "=1",
    ];
    let mut values = Vec::new();
    for (at, a) in pieces.iter().enumerate() {
        for (other, b) in pieces.iter().enumerate() {
            let c = pieces[(at * 7 + other * 3) % pieces.len()];
            values.push(format!("{a}{b}{c}"));
        }
    }
    for delimiter in Delimiter::ALL {
        let mark = delimiter.char();
        let mut file = String::new();
        let mut lines = Vec::new();
        for pair in values.chunks(2) {
            lines.push(1 + file.replace("\r\n", "\n").matches(['\r', '\n']).count());
            let quoted = pair
                .iter()
                .map(|value| format!("\"{}\"", value.replace('"', "\"\"")));
            let quoted: Vec<_> = quoted.collect();
            file += &format!("{}\r\n", quoted.join(&mark.to_string()));
        }
        let mut source = Source::open("a.csv", file.into_bytes()).unwrap();
        source.set_delimiter(delimiter);
        let mut table = source.read(0, None).unwrap();
        table.set_headers(false);
        let back: Vec<_> = cells(&table).into_iter().flatten().collect();
        assert_eq!(back, values);
        let found: Vec<_> = table.rows.iter().map(|row| row.line).collect();
        assert_eq!(found, lines);
        // An odd number of them: the last row has one.
        let last = [(Oddity::UnevenRow, 1, vec![(*lines.last().unwrap(), None)])];
        assert_eq!(kinds(&table), last);
    }
}

#[test]
fn the_encoding_is_found_and_said() {
    let wide = |little: bool, mark: bool| {
        let mark = if mark { "\u{feff}" } else { "" };
        let units = format!("{mark}año;x\nñ;1\n")
            .encode_utf16()
            .collect::<Vec<_>>();
        let bytes = |unit: u16| {
            if little {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            }
        };
        units.into_iter().flat_map(bytes).collect::<Vec<u8>>()
    };
    for (bytes, encoding) in [
        ("año;x\nñ;1".as_bytes().to_vec(), Encoding::Utf8),
        ("\u{feff}año;x\nñ;1".as_bytes().to_vec(), Encoding::Utf8),
        (b"a\xf1o;x\n\xf1;1".to_vec(), Encoding::Windows1252),
        (wide(true, true), Encoding::Utf16),
        (wide(false, true), Encoding::Utf16),
        (wide(true, false), Encoding::Utf16),
        (wide(false, false), Encoding::Utf16),
    ] {
        let mut source = Source::open("a.txt", bytes).unwrap();
        let delimiter = Delimiter::Semicolon;
        assert_eq!(
            source.delimited(),
            Some(Delimited {
                encoding,
                delimiter
            })
        );
        let table = source.read(0, None).unwrap();
        assert_eq!(table.headers, ["año", "x"], "{encoding:?}");
        assert_eq!(cells(&table), [["ñ", "1"]]);
        assert_eq!(table.warnings, []);
    }
    // Half a pair of a wide character.
    let mut broken = wide(true, true);
    broken.extend([0x00, 0xd8, b'\n', 0]);
    assert_eq!(
        kinds(&read(&broken)),
        [
            (Oddity::UnevenRow, 1, vec![(3, None)]),
            (Oddity::DamagedText, 1, vec![]),
        ]
    );
}

#[test]
fn the_delimiter_is_the_one_that_cuts_every_line_alike() {
    for (file, delimiter) in [
        ("a,b\n1,2\n", Delimiter::Comma),
        ("a;b\n1,5;2,5\n3,5;4,5\n", Delimiter::Semicolon),
        ("a\tb\n1,5\t2\n", Delimiter::Tab),
        ("a|b|c\n1|2|3\n", Delimiter::Pipe),
        ("a,b\n\"x;y;z\",2\n\"x;y;z\",3\n", Delimiter::Comma),
        ("title\na;b;c\n1;2;3\n4;5;6\n", Delimiter::Semicolon),
        // A single column: one that leaves it whole.
        ("name\nPérez, Ana\nSolo\n", Delimiter::Pipe),
        ("only\none\n", Delimiter::Comma),
    ] {
        let source = Source::open("a.csv", file.into()).unwrap();
        assert_eq!(source.delimited().unwrap().delimiter, delimiter, "{file}");
    }
    let mut source = Source::open("a.csv", "a;b\n1;2\n".into()).unwrap();
    source.set_delimiter(Delimiter::Comma);
    assert_eq!(source.read(0, None).unwrap().headers, ["a;b"]);
}

#[test]
fn uneven_rows_and_open_quotes_are_reported() {
    let table = csv("a,b\n1,2,3\n4\n5,\"6\n7,8\n");
    assert_eq!(
        cells(&table),
        [vec!["1", "2", "3"], vec!["4"], vec!["5", "6\n7,8\n"]]
    );
    assert_eq!(table.headers, ["a", "b", "Column3"]);
    assert_eq!(
        kinds(&table),
        [
            (Oddity::UnevenRow, 2, vec![(2, None), (3, None)]),
            (Oddity::OpenQuotes, 1, vec![(4, Some(1))]),
        ]
    );
}

#[test]
fn what_is_not_a_table_is_refused() {
    let open = |name: &str, bytes: &[u8]| Source::open(name, bytes.to_vec()).err();
    assert_eq!(open("a.csv", b""), Some(Refused::Empty));
    assert_eq!(open("a.csv", b" \r\n"), Some(Refused::Empty));
    assert_eq!(
        open("a.png", b"\x89PNG\0\0\0\x0d1234"),
        Some(Refused::Unknown)
    );
    assert_eq!(open("a.xls", b"<html><table>"), Some(Refused::Unknown));
    assert_eq!(
        open("a.docx", &zipped(&[("word/document.xml", "")])),
        Some(Refused::Unknown)
    );
    let large = Source::open("a.csv", vec![b'a'; MAX_FILE + 1]).err();
    assert_eq!(large, Some(Refused::TooLarge(Limit::File)));
}

#[test]
fn a_preview_reads_only_the_first_rows() {
    let file = "h\n".to_owned() + &"x\n".repeat(50);
    let mut source = Source::open("a.csv", file.into()).unwrap();
    for (most, rows, partial) in [(3, 3, true), (49, 49, true), (50, 50, false)] {
        let table = source.read(0, Some(most)).unwrap();
        assert_eq!((table.rows.len(), table.partial), (rows, partial), "{most}");
        assert_eq!(table.headers, ["h"]);
    }
    let whole = source.read(0, None).unwrap();
    assert_eq!((whole.rows.len(), whole.partial), (50, false));
    // Without headers there is one more row than those asked for.
    let mut source = Source::open("a.csv", b"1\n2\n3\n4\n".to_vec()).unwrap();
    let table = source.read(0, Some(3)).unwrap();
    assert_eq!((table.rows.len(), table.partial), (3, true));
}

#[test]
fn headers_are_usable_names_and_only_texts_are_headers() {
    let table = csv("Name,, name ,NAME_2,\"a\nb\",Name\n1,2,3,4,5,6\n");
    assert_eq!(
        table.headers,
        ["Name", "Column2", "name_3", "NAME_2", "a b", "Name_4"]
    );
    for (file, headers) in [
        ("a,b\nc,d\n", true),
        ("a,\n1,2\n", true),
        ("a,1\nb,2\n", false),
        ("a,03/04/2024\nb,2\n", false),
        ("a,true\nb,2\n", false),
        // A lone row is data.
        ("a,b\n", false),
    ] {
        assert_eq!(csv(file).has_headers(), headers, "{file}");
    }
    let long = csv(&format!("{}\n1\n", "😀".repeat(100)));
    assert_eq!(long.headers[0].chars().count(), 60);
    // A sheet's row can have nothing but errors, which read as empty.
    let mut rows = Rows::new(None);
    let _ = rows.put(1, 0, Cell::Empty).unwrap();
    let _ = rows.put(2, 0, text("a")).unwrap();
    assert!(!rows.finish(None).has_headers());
}

#[test]
fn too_many_cells_or_too_much_text_are_refused() {
    let mut rows = Rows::new(None);
    rows.cells = MAX_CELLS - 1;
    assert!(rows.put(1, 0, text("a")).is_ok());
    assert_eq!(
        rows.put(1, 1, text("a")),
        Err(Refused::TooLarge(Limit::Cells))
    );
    let mut rows = Rows::new(None);
    rows.text = MAX_TEXT - 1;
    assert!(rows.put(1, 0, text("a")).is_ok());
    assert_eq!(
        rows.put(2, 0, text("a")),
        Err(Refused::TooLarge(Limit::Text))
    );
}

// Spreadsheets.

#[test]
fn a_workbook_gives_what_its_cells_hold() {
    let table = sheet_of(
        false,
        r#"<sheetData>
<row r="2"><c r="B2" t="s"><v>0</v></c><c r="C2" t="s"><v>1</v></c><c r="D2"><v>0.1</v></c><c r="E2" t="b"><v>1</v></c></row>
<row r="4"><c r="B4" t="inlineStr"><is><t>in &amp; line</t></is></c><c r="D4" s="5"><v>0.25</v></c><c r="E4"><v>123456789012345</v></c></row>
<row r="5"><c r="B5" t="str"><f>A1</f><v>saved</v></c><c r="D5"><f>1/3</f><v>0.33333333333333331</v></c><c r="E5" t="str"><f>""</f><v></v></c></row>
<row r="9"><c r="B9" s="1"/></row>
</sheetData>"#,
    );
    assert_eq!(table.headers.len(), 5);
    let row = |line, cells| Row { line, cells };
    use Cell::*;
    assert_eq!(
        table.rows,
        [
            row(
                2,
                vec![Empty, text("shared"), text("007"), Number(0.1), Bool(true)]
            ),
            row(
                4,
                vec![
                    Empty,
                    text("in & line"),
                    Empty,
                    Number(0.25),
                    Number(123456789012345.)
                ]
            ),
            row(5, vec![Empty, text("saved"), Empty, Number(1. / 3.)]),
        ]
    );
    assert_eq!(kinds(&table), [(Oddity::BlankRow, 1, vec![(3, None)])]);
}

#[test]
fn what_a_workbook_lost_is_warned_with_its_place() {
    let table = sheet_of(
        false,
        r#"<sheetData>
<row r="1"><c r="A1" t="e"><v>#N/A</v></c><c r="B1" t="e"><f>1/0</f><v>#DIV/0!</v></c><c r="C1"><f>NOW()</f></c></row>
<row r="2"><c r="A2"><v>1234567890123456</v></c><c r="B2"><v>1E+20</v></c><c r="C2"><v>123456789012345</v></c></row>
<row r="3"><c r="A3" t="s"><v>0</v></c></row>
</sheetData><mergeCells count="2"><mergeCell ref="A3:B4"/><mergeCell ref="A90:B91"/></mergeCells>"#,
    );
    assert_eq!(table.rows[0].cells, [Cell::Empty, Cell::Empty, Cell::Empty]);
    assert_eq!(table.rows[1].cell(0).text(), "1234567890123456");
    assert_eq!(
        kinds(&table),
        [
            (Oddity::ErrorValue, 2, vec![(1, Some(0)), (1, Some(1))]),
            (Oddity::NoResult, 1, vec![(1, Some(2))]),
            (Oddity::LongNumber, 2, vec![(2, Some(0)), (2, Some(1))]),
            (Oddity::Merged, 1, vec![(3, Some(0))]),
        ]
    );
}

/// The cell of a number with a style.
fn styled(is_1904: bool, style: u8, value: &str) -> (Cell, Table) {
    let table = sheet_of(
        is_1904,
        &format!(
            r#"<sheetData><row r="1"><c r="A1" s="{style}"><v>{value}</v></c></row></sheetData>"#
        ),
    );
    (table.rows[0].cells[0].clone(), table)
}

#[test]
fn a_number_is_a_date_or_a_time_by_its_format() {
    let hour = 3600 * SECOND;
    for (is_1904, style, value, cell) in [
        (false, 0, "45385", Cell::Number(45385.)),
        (false, 1, "45385", Cell::Date(days(2024, 4, 3))),
        (false, 6, "45385", Cell::Date(days(2024, 4, 3))),
        (true, 1, "43923", Cell::Date(days(2024, 4, 3))),
        (false, 1, "1", Cell::Date(days(1900, 1, 1))),
        (false, 1, "59", Cell::Date(days(1900, 2, 28))),
        (false, 1, "61", Cell::Date(days(1900, 3, 1))),
        (true, 1, "1", Cell::Date(days(1904, 1, 2))),
        (false, 1, "2958465", Cell::Date(days(9999, 12, 31))),
        (false, 1, "2958466", Cell::Number(2958466.)),
        (false, 1, "-1", Cell::Number(-1.)),
        (
            false,
            2,
            "45385.5",
            Cell::DateTime(days(2024, 4, 3), 12 * hour),
        ),
        // 10:10:10, which has no exact fraction; and almost midnight.
        (
            false,
            2,
            "45385.423726851855",
            Cell::DateTime(days(2024, 4, 3), 366_100_000_000),
        ),
        (false, 2, "45385.99999999999", Cell::Date(days(2024, 4, 4))),
        (false, 3, "0.75", Cell::Time(18 * hour)),
        // In a workbook that counts from 1904, 0 is its first day.
        (true, 1, "0", Cell::Date(days(1904, 1, 1))),
        (true, 6, "0", Cell::Date(days(1904, 1, 1))),
        (true, 2, "0.5", Cell::DateTime(days(1904, 1, 1), 12 * hour)),
        (true, 3, "0", Cell::Time(0)),
        (true, 3, "0.75", Cell::Time(18 * hour)),
        (true, 4, "0", Cell::Time(0)),
        (false, 3, "0", Cell::Time(0)),
        (false, 4, "0.0625", Cell::Time(hour * 3 / 2)),
        (false, 4, "1.0625", text("25:30:00")),
    ] {
        assert_eq!(styled(is_1904, style, value).0, cell, "{value} {style}");
    }
}

#[test]
fn a_zero_has_a_section_of_the_format_for_itself() {
    let first = days(1904, 1, 1);
    for (style, value, cell) in [
        (7, "0", Cell::Date(first)),
        (7, "0.75", Cell::Time(18 * 3600 * SECOND)),
        (8, "0", Cell::Time(0)),
        (8, "0.5", Cell::DateTime(first, 12 * 3600 * SECOND)),
        // Nothing of a date in it: as the ones over it.
        (9, "0", Cell::Time(0)),
        (11, "0", Cell::Time(0)),
        (12, "0", Cell::Date(first)),
        (12, "0.75", Cell::Time(18 * 3600 * SECOND)),
    ] {
        let (found, table) = styled(true, style, value);
        assert_eq!(found, cell, "{value} {style}");
        assert_eq!(kinds(&table), [], "{value} {style}");
    }
    // By a condition: which one it is isn't known, so it stays a number.
    for value in ["0", "0.75"] {
        let (found, table) = styled(true, 10, value);
        assert_eq!(found, Cell::Number(value.parse().unwrap()));
        assert_eq!(kinds(&table), [(Oddity::DayOrTime, 1, vec![(1, Some(0))])]);
    }
    // One that counts from 1900 has no day there.
    assert_eq!(styled(false, 10, "0.75").0, Cell::Time(18 * 3600 * SECOND));
}

#[test]
fn texts_cut_anywhere_are_read_without_a_panic() {
    for text in [
        "a;b\n\"é\"\"ñ\";1.234,56\r\n10:30 PM;03/04/2024 23:59:59.1234567\n😀;-1,5E3",
        "h\n6F9619FF-8B86-D011-B42D-00C04FC964FF\n+1.\n1:0é PM\nverdadero\n2024-01-31T10:20Zé",
    ] {
        for end in (1..=text.len()).filter(|at| text.is_char_boundary(*at)) {
            for part in [&text[..end], &text[end..]] {
                if let Ok(mut source) = Source::open("é.csv", part.as_bytes().to_vec()) {
                    let table = source.read(0, None).unwrap();
                    let proposals = propose(&table);
                    let import = Import::new_table("d", "s", "t", &table, &proposals);
                    check(&table, &import);
                }
            }
        }
    }
}

#[test]
fn a_record_of_an_empty_text_is_a_row_and_a_blank_line_is_not() {
    let table = csv("nota\r\n\"\"\r\n\r\nb\r\n\"\"");
    let lines: Vec<_> = table.rows.iter().map(|row| row.line).collect();
    assert_eq!(lines, [2, 4, 5]);
    assert_eq!(cells(&table), [[""], ["b"], [""]]);
    assert_eq!(kinds(&table), [(Oddity::BlankRow, 1, vec![(3, None)])]);
    // An empty text names no column.
    let table = csv("\"\"\nb\nc");
    assert_eq!((table.has_headers(), table.rows.len()), (false, 3));
    // With several columns, only delimiters are still nothing.
    let table = csv("a;b\n\"\";\"\"\n;\n1;2\n");
    let lines: Vec<_> = table.rows.iter().map(|row| row.line).collect();
    assert_eq!(lines, [2, 4]);
}

#[test]
fn the_day_that_only_excel_believes_in_is_warned() {
    for (style, value, shown) in [(1, "60", "1900-02-29"), (2, "60.5", "1900-02-29 12:00:00")] {
        let (cell, table) = styled(false, style, value);
        assert_eq!(cell, text(shown));
        assert_eq!(
            kinds(&table),
            [(Oddity::FalseLeapDay, 1, vec![(1, Some(0))])]
        );
        assert_eq!(propose(&table)[0].kind, Type::Text(Some(50)));
    }
    assert_eq!(styled(true, 1, "60").0, Cell::Date(days(1904, 3, 1)));
}

#[test]
fn hidden_sheets_are_listed_as_such_and_each_reads_apart() {
    let row = |value: &str| {
        format!(r#"<sheetData><row r="1"><c r="A1"><v>{value}</v></c></row></sheetData>"#)
    };
    let (one, two) = (row("1"), row("2"));
    let sheets = [
        ("One &amp; 1", "visible", &*one),
        ("b", "hidden", &*two),
        ("c", "veryHidden", "<sheetData/>"),
    ];
    let mut source = Source::open("a", xlsx(&[], false, &sheets)).unwrap();
    let names: Vec<_> = source
        .sheets()
        .iter()
        .map(|s| (&*s.name, s.hidden))
        .collect();
    assert_eq!(names, [("One & 1", false), ("b", true), ("c", true)]);
    assert_eq!(source.delimited(), None);
    assert_eq!(
        source.read(1, None).unwrap().rows[0].cells,
        [Cell::Number(2.)]
    );
    assert_eq!(
        source.read(0, Some(1)).unwrap().rows[0].cells,
        [Cell::Number(1.)]
    );
    let empty = source.read(2, None).unwrap();
    assert!(empty.rows.is_empty() && empty.headers.is_empty());
}

#[test]
fn damaged_and_locked_workbooks_are_explained() {
    let error = |bytes: Vec<u8>| Source::open("a.xlsx", bytes).err();
    let whole = xlsx(&[], false, &[("a", "visible", "<sheetData/>")]);
    for cut in (4..whole.len()).step_by(97) {
        assert!(
            matches!(error(whole[..cut].to_vec()), Some(Refused::Damaged(_))),
            "{cut}"
        );
    }
    let inside = r#"<sheetData><row r="1"><c r="A1" t="s"><v>9</v></c></row></sheetData>"#;
    let missing = xlsx(&[], false, &[("a", "visible", inside)]);
    let read = Source::open("a.xlsx", missing).unwrap().read(0, None);
    assert!(matches!(read, Err(Refused::Damaged(_))));

    // The first bytes of a compound file, and nothing of what they announce.
    let mut old = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec();
    old.extend([0xff; 600]);
    assert!(matches!(error(old), Some(Refused::Damaged(_))));

    // Its entries marked as encrypted, here and in the zip's directory.
    let mut locked = whole.clone();
    for at in 0..locked.len() - 10 {
        match &locked[at..at + 4] {
            b"PK\x03\x04" => locked[at + 6] |= 1,
            b"PK\x01\x02" => locked[at + 8] |= 1,
            _ => {}
        }
    }
    assert_eq!(error(locked), Some(Refused::Password));
}

#[test]
fn a_zip_that_holds_too_much_is_refused_whatever_it_says() {
    let mut bytes = zipped(&[("a", &"x".repeat(5000)), ("b", &"x".repeat(5000))]);
    let inflate = |bytes: &[u8], most| {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        sheet::inflate(&mut zip, most)
    };
    let too_much = Err(Refused::TooLarge(Limit::Unzipped));
    assert_eq!(inflate(&bytes, 9_999), too_much);
    assert_eq!(inflate(&bytes, 10_000), Ok(()));
    // The sizes it declares, in its directory and before each part, are lies.
    for at in 0..bytes.len() - 30 {
        match &bytes[at..at + 4] {
            b"PK\x03\x04" => bytes[at + 22..at + 26].fill(0),
            b"PK\x01\x02" => bytes[at + 24..at + 28].fill(0),
            _ => {}
        }
    }
    assert!(matches!(inflate(&bytes, 10_000), Err(Refused::Damaged(_))));
}

#[test]
fn a_panic_of_the_reader_is_a_damaged_file() {
    let found = sheet::contained(|| -> Result<(), Refused> { panic!("not a real failure") });
    assert!(matches!(found, Err(Refused::Damaged(_))));
}

fn ods(rows: &str) -> Vec<u8> {
    let content = format!(
        r#"<office:document-content xmlns:office="o" xmlns:table="t" xmlns:text="x"><office:body><office:spreadsheet><table:table table:name="Hoja">{rows}</table:table></office:spreadsheet></office:body></office:document-content>"#
    );
    zipped(&[
        ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
        ("META-INF/manifest.xml", "<manifest:manifest/>"),
        ("content.xml", &content),
    ])
}

#[test]
fn an_open_document_reads_alike_and_cannot_spread_without_end() {
    let bytes = ods(
        r#"<table:table-row><table:table-cell office:value-type="string"><text:p>a</text:p></table:table-cell><table:table-cell office:value-type="date" office:date-value="2024-04-03"/><table:table-cell office:value-type="time" office:time-value="PT12H30M05S"/><table:table-cell office:value-type="float" office:value="1.5"/></table:table-row><table:table-row table:number-rows-repeated="1048575"><table:table-cell table:number-columns-repeated="16384"/></table:table-row>"#,
    );
    let mut source = Source::open("a.ods", bytes).unwrap();
    let mut table = source.read(0, None).unwrap();
    table.set_headers(false);
    let clock = (12 * 3600 + 30 * 60 + 5) * SECOND;
    let row = [
        text("a"),
        Cell::Date(days(2024, 4, 3)),
        Cell::Time(clock),
        Cell::Number(1.5),
    ];
    assert_eq!(table.rows[0].cells, row);
    assert_eq!(table.rows.len(), 1);

    let cell = |repeats: &str| {
        format!(r#"<table:table-cell{repeats} office:value-type="float" office:value="1"/>"#)
    };
    let wide = cell(r#" table:number-columns-repeated="16384""#);
    let one = cell("");
    for rows in [
        format!(
            r#"<table:table-row table:number-rows-repeated="1000000">{wide}</table:table-row>"#
        ),
        format!("<table:table-row>{wide}</table:table-row>").repeat(1300),
        // Two rows with a gap as wide as the first.
        format!(
            r#"<table:table-row>{wide}</table:table-row><table:table-row table:number-rows-repeated="9999"/><table:table-row>{one}</table:table-row>"#
        ),
    ] {
        let error = Source::open("a.ods", ods(&rows)).err();
        assert_eq!(error, Some(Refused::TooLarge(Limit::Cells)));
    }
    let long = "x".repeat(100_000);
    let rows = format!(
        r#"<table:table-row><table:table-cell table:number-columns-repeated="9000" office:value-type="string"><text:p>{long}</text:p></table:table-cell></table:table-row>"#
    );
    let error = Source::open("a.ods", ods(&rows)).err();
    assert_eq!(error, Some(Refused::TooLarge(Limit::Text)));
}

// Types.

fn proposed(values: &[&str]) -> Proposal {
    propose(&column(values)).swap_remove(0)
}

#[test]
fn a_type_is_proposed_from_every_value() {
    use Reason::*;
    let text = |length| Type::Text(Some(length));
    let comma = Some(NumberFormat::Comma);
    let point = Some(NumberFormat::Point);
    for (values, kind, reason, numbers) in [
        (&["1", "-20"][..], Type::Int, Integers, None),
        (&["1", "2147483648"], Type::BigInt, Integers, None),
        (&["1.50", "-20.125"], Type::Decimal(5, 3), Decimals, point),
        (&["1,5", "1.234,25"], Type::Decimal(6, 2), Decimals, comma),
        (&["1,234.5"], Type::Decimal(5, 1), Decimals, point),
        (&["0,125"], Type::Decimal(3, 3), Decimals, comma),
        // One value that tells is enough for the others.
        (&["1.234", "1,5"], Type::Decimal(5, 1), Decimals, comma),
        (&["1.234.567", "2"], Type::Int, Integers, comma),
        (&["1.234", "20"], text(50), WhichNumbers, None),
        (&["1,234"], text(50), WhichNumbers, None),
        (&["1.234,5", "1,234.5"], text(50), Mixed, None),
        (&["true", "FALSE"], Type::Bit, Booleans, None),
        (&["1", "00123"], text(50), Codes, None),
        (&["+34"], text(50), Codes, None),
        (&["600123456", "915550000"], text(50), Codes, None),
        (&["600123456", "12"], Type::Int, Integers, None),
        (&["4111111111111111", "1"], text(50), Codes, None),
        (&["600 123 456"], text(50), Text, None),
        (&["1E5"], text(50), Text, None),
        (&["1", "x"], text(50), Mixed, None),
        (
            &["6F9619FF-8B86-D011-B42D-00C04FC964FF"],
            Type::Guid,
            Guids,
            None,
        ),
        (&["10:30", "1:05:00 PM"], Type::Time(0), Times, None),
        (&["10:30:00.5"], Type::Time(3), Times, None),
    ] {
        let found = proposed(values);
        assert_eq!((found.kind, found.reason), (kind, reason), "{values:?}");
        assert_eq!(found.reading.numbers, numbers, "{values:?}");
        assert!(!found.nullable);
    }
    // The last of many counts as much as the first.
    let mut many = vec!["1"; 5000];
    many.push("x");
    assert_eq!(proposed(&many).reason, Mixed);
}

#[test]
fn a_date_that_reads_in_two_ways_is_asked() {
    use DateOrder::*;
    for (values, kind, reason, order) in [
        (
            &["2024-04-03", "2024/4/3"][..],
            Type::Date,
            Reason::Dates,
            None,
        ),
        (
            &["03/04/2024", "31/12/2024"],
            Type::Date,
            Reason::Dates,
            Some(DayMonth),
        ),
        (
            &["03-04-2024", "12-31-2024"],
            Type::Date,
            Reason::Dates,
            Some(MonthDay),
        ),
        (
            &["03/04/2024"],
            Type::Text(Some(50)),
            Reason::WhichDates,
            None,
        ),
        (
            &["31/12/2024", "12/31/2024"],
            Type::Text(Some(50)),
            Reason::Mixed,
            None,
        ),
        (
            &["31.12.2024 10:30"],
            Type::DateTime2(0),
            Reason::DateTimes,
            Some(DayMonth),
        ),
        (
            &["2024-04-03T10:30:00.123", "2024-04-03"],
            Type::DateTime2(3),
            Reason::DateTimes,
            None,
        ),
        // The same day in both orders.
        (&["04/04/2024"], Type::Date, Reason::Dates, Some(DayMonth)),
        (&["30/02/2024"], Type::Text(Some(50)), Reason::Text, None),
        (&["03/04/24"], Type::Text(Some(50)), Reason::Text, None),
    ] {
        let found = proposed(values);
        assert_eq!((found.kind, found.reason), (kind, reason), "{values:?}");
        assert_eq!(found.reading.dates, order, "{values:?}");
    }
}

#[test]
fn empty_cells_long_texts_and_examples() {
    let found = proposed(&["", "5", " ", "7", "5", "8", "9"]);
    assert_eq!((found.kind, found.nullable), (Type::Int, true));
    assert_eq!(found.examples, ["5", "7", "8"]);
    let found = proposed(&["a\nb", "12", "34", "2024-01-01"]);
    assert_eq!(found.examples, ["a b", "12", "2024-01-01"]);
    let found = proposed(&["", ""]);
    assert_eq!((found.reason, found.nullable), (Reason::Empty, true));
    for (length, kind) in [
        (50, Some(50)),
        (51, Some(100)),
        (4000, Some(4000)),
        (4001, None),
    ] {
        // In UTF-16 units; spaces count too.
        let long = "😀".repeat(length / 2) + &" ".repeat(length % 2);
        let found = proposed(&[&long]);
        assert_eq!(found.kind, Type::Text(kind), "{length}");
        assert!(found.examples[0].chars().count() <= 61);
    }
    let blanks = " ".repeat(80);
    assert_eq!(proposed(&["a", &blanks]).kind, Type::Text(Some(100)));
}

#[test]
fn a_workbooks_numbers_and_dates_keep_their_type() {
    let of = |cells: Vec<Cell>| {
        let mut rows = Rows::new(None);
        for (at, cell) in cells.into_iter().enumerate() {
            let _ = rows.put(at + 1, 0, cell).unwrap();
        }
        let found = propose(&rows.finish(None)).swap_remove(0);
        (found.kind, found.reason)
    };
    use Cell::*;
    let day = days(2024, 4, 3);
    for (cells, kind, reason) in [
        (vec![Number(1.), Number(-2.)], Type::Int, Reason::Integers),
        (vec![Number(600123456789.)], Type::BigInt, Reason::Integers),
        (vec![Number(1e19)], Type::Float, Reason::LongDecimals),
        (
            vec![Number(0.5), Number(12.)],
            Type::Decimal(3, 1),
            Reason::Decimals,
        ),
        (vec![Number(0.1 + 0.2)], Type::Float, Reason::LongDecimals),
        (vec![Number(1e-300)], Type::Float, Reason::LongDecimals),
        (vec![Bool(true)], Type::Bit, Reason::Booleans),
        (vec![Date(day)], Type::Date, Reason::Dates),
        (
            vec![Date(day), DateTime(day, 5_000_000)],
            Type::DateTime2(3),
            Reason::DateTimes,
        ),
        (vec![Time(0)], Type::Time(0), Reason::Times),
        (
            vec![Date(day), Number(3.)],
            Type::Text(Some(50)),
            Reason::Mixed,
        ),
    ] {
        assert_eq!(of(cells), (kind, reason));
    }
}

// Where it goes.

/// A row of `columns_query`: type, bytes, precision and scale; then nullable,
/// identity, computed and default.
fn target(name: &str, kind: (&str, i32, u8, u8), flags: [bool; 4]) -> Vec<Option<String>> {
    let [nullable, identity, computed, default] = flags.map(|on| if on { "1" } else { "0" });
    let (kind, length, precision, scale) = kind;
    let text = kind.contains("char");
    let row = [
        Some(name),
        Some("sys"),
        Some(kind),
        Some("0"),
        Some(&*length.to_string()),
        Some(&*precision.to_string()),
        Some(&*scale.to_string()),
        Some(kind),
        Some(nullable),
        Some(identity),
        Some(computed),
        Some(default),
        text.then_some("Modern_Spanish_CI_AS"),
        Some("0"),
    ]
    .map(|value| value.map(str::to_owned));
    row.to_vec()
}

const NULLABLE: [bool; 4] = [true, false, false, false];
const REQUIRED: [bool; 4] = [false; 4];

fn existing(rows: Vec<Vec<Option<String>>>) -> Existing {
    let mut set = ResultSet::default();
    rows.into_iter().for_each(|row| set.push(row));
    Existing::parse(&set).unwrap()
}

/// The only column of a table, filled with the first of the file's.
fn into(kind: (&str, i32, u8, u8), table: &Table) -> Import {
    let to = existing(vec![target("h", kind, REQUIRED)]);
    Import::existing("d", "s", "t", to, table, &propose(table))
}

#[test]
fn the_query_reads_what_each_column_takes() {
    assert_eq!(
        columns_query("d]b", "s'x", "t"),
        "\
SELECT c.name, ts.name, ty.name, CONVERT(int, ty.is_user_defined), c.max_length, c.precision, \
c.scale, b.name AS base, c.is_nullable, c.is_identity, c.is_computed, \
CASE WHEN c.default_object_id = 0 THEN 0 ELSE 1 END AS has_default, c.collation_name, \
CASE WHEN x.column_id IS NULL THEN 0 ELSE 1 END AS in_primary_key
FROM [d]]b].sys.columns AS c
LEFT JOIN [d]]b].sys.types AS ty ON ty.user_type_id = c.user_type_id
LEFT JOIN [d]]b].sys.schemas AS ts ON ts.schema_id = ty.schema_id
LEFT JOIN [d]]b].sys.types AS b ON b.user_type_id = c.system_type_id
LEFT JOIN [d]]b].sys.indexes AS i ON i.object_id = c.object_id AND i.is_primary_key = 1
LEFT JOIN [d]]b].sys.index_columns AS x ON x.object_id = i.object_id \
AND x.index_id = i.index_id AND x.key_ordinal > 0 AND x.column_id = c.column_id
JOIN [d]]b].sys.objects AS o ON o.object_id = c.object_id
JOIN [d]]b].sys.schemas AS s ON s.schema_id = o.schema_id
WHERE s.name = N's''x' AND o.name = N't' AND o.type = 'U'
ORDER BY c.column_id"
    );
    assert_eq!(Existing::parse(&ResultSet::default()), None);
}

#[test]
fn columns_go_by_name_and_the_servers_own_are_left_alone() {
    let table = csv("ID,Año Alta,no va,total\n1,2,x,3\n");
    let int = ("int", 4, 10, 0);
    let mut alias = target("ano_alta", int, REQUIRED);
    // An alias type, over `int`.
    (alias[1], alias[2], alias[3]) = (Some("dbo".into()), Some("Year".into()), Some("1".into()));
    let to = existing(vec![
        target("Id", int, [false, true, false, false]),
        alias,
        target("Total", int, [true, false, true, false]),
        target("Mark", ("timestamp", 8, 0, 0), REQUIRED),
        target("Stamp", int, [false, false, false, true]),
        target("Note", int, REQUIRED),
    ]);
    assert_eq!(to.columns[1].column.kind, "[dbo].[Year]");
    let mut import = Import::existing("d", "s", "t", to, &table, &propose(&table));
    let places: Vec<_> = import
        .fills
        .iter()
        .map(|fill| fill.map(|fill| fill.column))
        .collect();
    assert_eq!(places, [None, Some(1), None, None, None, None]);
    assert_eq!(import.left_out(&table), [0, 2, 3]);
    assert_eq!(check(&table, &import).blockers, [Blocker::Required(5)]);
    // Someone asks for them.
    let fill = |column| {
        Some(Fill {
            column,
            reading: Reading::default(),
            blank: Blank::Null,
        })
    };
    import.fills[0] = fill(0);
    import.fills[2] = fill(3);
    import.fills[5] = fill(3);
    assert_eq!(check(&table, &import).blockers, [Blocker::Computed(2)]);
    import.fills[2] = None;
    let sql: Vec<_> = batches(&table, &import)
        .unwrap()
        .map(|batch| batch.sql)
        .collect();
    let insert = "SET IDENTITY_INSERT [d].[s].[t] ON;
INSERT INTO [d].[s].[t] ([Id], [ano_alta], [Note])
VALUES
    (1, 2, 3);
";
    assert!(sql[1].contains(insert), "{}", sql[1]);
    assert!(sql[1].ends_with("@@ROWCOUNT;\nSET IDENTITY_INSERT [d].[s].[t] OFF;"));
    assert!(!sql[0].contains("CREATE TABLE [d]"));
}

#[test]
fn a_new_table_is_checked_before_it_is_written() {
    use Blocker::*;
    let table = csv("a,b\n1,2\n");
    let good = Import::new_table("d", "s", "t", &table, &propose(&table));
    let blocked = |change: &dyn Fn(&mut Import, &mut NewTable)| {
        let mut import = good.clone();
        let Destination::New(mut new) = import.to.clone() else {
            unreachable!()
        };
        change(&mut import, &mut new);
        import.to = Destination::New(new);
        check(&table, &import).blockers
    };
    assert_eq!(blocked(&|_, _| {}), []);
    assert_eq!(blocked(&|import, _| import.table = " ".into()), [TableName]);
    assert_eq!(
        blocked(&|_, new| new.columns[1].name = "A".into()),
        [RepeatedName(1)]
    );
    assert_eq!(
        blocked(&|_, new| new.columns[0].name = "x".repeat(129)),
        [ColumnName(0)]
    );
    assert_eq!(
        blocked(&|_, new| new.columns[0].kind = super::Type::Decimal(39, 2)),
        [Type(0)]
    );
    assert_eq!(blocked(&|_, new| new.id = Some("B".into())), [IdName]);
    assert_eq!(blocked(&|_, new| new.primary = PrimaryKey::Id), [Key]);
    let twice = blocked(&|_, new| new.primary = PrimaryKey::Columns(vec![0, 0]));
    assert_eq!(twice, [Key]);
    let nothing = blocked(&|import, _| import.fills = vec![None; 2]);
    assert_eq!(nothing, [NoColumns, Required(0), Required(1)]);
    let absent = blocked(&|import, _| import.fills[0].as_mut().unwrap().column = 9);
    assert_eq!(absent, [NoColumns]);

    let mut source = Source::open("a.csv", "a,b\n1,2\n3,4\n".into()).unwrap();
    let part = source.read(0, Some(1)).unwrap();
    assert_eq!(check(&part, &good).blockers, [Partial]);
    assert!(batches(&part, &good).is_err());
    let none = Table {
        rows: Vec::new(),
        ..table.clone()
    };
    assert_eq!(check(&none, &good).blockers, [NoRows]);
}

// What fits.

const FORMAT: Why = Why::Misfit(Misfit::Format);
const RANGE: Why = Why::Misfit(Misfit::Range);
const DECIMALS: Why = Why::Misfit(Misfit::Decimals);

/// A value as the literal of a type, read in a way.
fn written(kind: (&str, i32, u8, u8), value: Cell, reading: Reading) -> Result<String, Why> {
    let mut table = csv("h\nx\n");
    table.rows[0].cells[0] = value;
    let mut import = into(kind, &table);
    import.fills[0].as_mut().unwrap().reading = reading;
    let found = check(&table, &import);
    if let Some(issue) = found.issues.first() {
        assert_eq!(batches(&table, &import).err(), Some(found.clone()));
        return Err(issue.why);
    }
    let sql = batches(&table, &import).unwrap().nth(1).unwrap().sql;
    let (_, after) = sql.split_once("VALUES\n    (").unwrap();
    Ok(after
        .split_once(");\nUPDATE #osdy_import")
        .unwrap()
        .0
        .to_owned())
}

#[test]
fn a_value_goes_in_whole_or_does_not_go_in() {
    let int = ("int", 4, 10, 0);
    let decimal = ("decimal", 5, 9, 2);
    let float = ("float", 8, 53, 0);
    let real = ("real", 4, 24, 0);
    let bit = ("bit", 1, 1, 0);
    let date = ("date", 3, 10, 0);
    let time = ("time", 5, 16, 0);
    let datetime = ("datetime", 8, 23, 3);
    let datetime2 = ("datetime2", 8, 27, 7);
    let offset = ("datetimeoffset", 10, 34, 0);
    let four = ("nvarchar", 8, 0, 0);
    let twenty = ("nvarchar", 40, 0, 0);
    let none = Reading::default();
    let point = Reading {
        numbers: Some(NumberFormat::Point),
        ..none
    };
    let comma = Reading {
        numbers: Some(NumberFormat::Comma),
        ..none
    };
    let day_month = Reading {
        dates: Some(DateOrder::DayMonth),
        ..none
    };
    let month_day = Reading {
        dates: Some(DateOrder::MonthDay),
        ..none
    };
    let day = days(2024, 4, 3);
    for (kind, value, reading, expected) in [
        (int, text(" 12 "), none, Ok("12")),
        (int, text("1.234"), comma, Ok("1234")),
        (int, text("1.234"), point, Err(FORMAT)),
        (int, text("1.234"), none, Err(Why::NumberFormat)),
        (int, text("12a"), none, Err(FORMAT)),
        (int, text("a.b"), none, Err(FORMAT)),
        (int, text("3000000000"), none, Err(RANGE)),
        (int, Cell::Number(3.), none, Ok("3")),
        (int, Cell::Number(3.5), none, Err(FORMAT)),
        (int, Cell::Bool(true), none, Err(FORMAT)),
        (decimal, text("1.234,50"), comma, Ok("1234.50")),
        (decimal, text("1,234.50"), point, Ok("1234.50")),
        (decimal, text("1,234.50"), comma, Err(FORMAT)),
        (decimal, text("1.505"), point, Err(DECIMALS)),
        (decimal, Cell::Number(0.1), none, Ok("0.1")),
        (decimal, Cell::Number(0.125), none, Err(DECIMALS)),
        (
            float,
            Cell::Number(0.1 + 0.2),
            none,
            Ok("3.0000000000000004E-1"),
        ),
        (float, text("12345678901234567890"), none, Err(DECIMALS)),
        (real, Cell::Number(0.1), none, Ok("1E-1")),
        (real, Cell::Number(0.123456789), none, Err(DECIMALS)),
        (bit, text("VERDADERO"), none, Ok("1")),
        (bit, Cell::Bool(false), none, Ok("0")),
        (bit, Cell::Number(2.), none, Err(FORMAT)),
        (date, Cell::Date(day), none, Ok("N'20240403'")),
        (date, text("03/04/2024"), none, Err(Why::DateOrder)),
        (date, text("03/04/2024"), day_month, Ok("N'20240403'")),
        (date, text("03/04/2024"), month_day, Ok("N'20240304'")),
        (date, text("31/04/2024"), day_month, Err(FORMAT)),
        (date, text("31/12/2024"), month_day, Err(RANGE)),
        (date, text("2024-04-03 00:00"), none, Ok("N'20240403'")),
        (date, Cell::DateTime(day, SECOND), none, Err(Why::TimeLost)),
        (
            datetime2,
            Cell::DateTime(day, 1_230_000),
            none,
            Ok("N'2024-04-03T00:00:00.1230000'"),
        ),
        (
            datetime2,
            text("2024-04-03 1:05 pm"),
            none,
            Ok("N'2024-04-03T13:05:00.0000000'"),
        ),
        (
            datetime2,
            Cell::Date(day),
            none,
            Ok("N'2024-04-03T00:00:00.0000000'"),
        ),
        (
            datetime,
            Cell::DateTime(day, 1_230_000),
            none,
            Ok("N'2024-04-03T00:00:00.123'"),
        ),
        // It would be stored as .127.
        (
            datetime,
            Cell::DateTime(day, 1_260_000),
            none,
            Err(DECIMALS),
        ),
        (datetime, text("1752-12-31"), none, Err(RANGE)),
        (time, Cell::Time(SECOND), none, Ok("N'00:00:01'")),
        (time, Cell::Time(1), none, Err(DECIMALS)),
        (
            offset,
            text("2024-04-03 10:00:00 +02:00"),
            none,
            Ok("N'2024-04-03T10:00:00+02:00'"),
        ),
        (four, text("it's"), none, Ok("N'it''s'")),
        (
            four,
            text("it's5"),
            none,
            Err(Why::Misfit(Misfit::TooLong(4))),
        ),
        (twenty, Cell::Number(1e15), none, Ok("N'1000000000000000'")),
        (twenty, Cell::Date(day), none, Ok("N'2024-04-03'")),
        (("money", 8, 19, 4), text("1,5"), comma, Ok("1.5")),
    ] {
        let found = written(kind, value.clone(), reading);
        assert_eq!(
            found.as_deref(),
            expected.as_ref().copied(),
            "{kind:?} {value:?}"
        );
    }
}

/// The server takes a column's type from all of an `INSERT`'s values, and
/// Microsoft doesn't say which it is when they are all NULL.
#[test]
fn a_null_of_the_first_row_says_the_type_the_others_may_not() {
    let table = csv("d,g,n\n,,1\n,,2\n");
    let to = existing(vec![
        target("d", ("datetime2", 8, 23, 3), NULLABLE),
        target("g", ("uniqueidentifier", 16, 0, 0), NULLABLE),
        target("n", ("int", 4, 10, 0), NULLABLE),
    ]);
    let import = Import::existing("d", "s", "t", to, &table, &propose(&table));
    let sql: String = (batches(&table, &import).unwrap()).map(|b| b.sql).collect();
    let values = "VALUES
    (CAST(NULL AS datetime2(3)), CAST(NULL AS uniqueidentifier), 1),
    (NULL, NULL, 2);";
    assert!(sql.contains(values), "{sql}");
}

#[test]
fn an_empty_cell_is_null_unless_a_text_is_asked_for() {
    let table = csv("a,b,x\n,,1\n \t,\"\",1\n");
    let to = existing(vec![
        target("a", ("int", 4, 10, 0), NULLABLE),
        target("b", ("nvarchar", 20, 0, 0), REQUIRED),
    ]);
    let mut import = Import::existing("d", "s", "t", to, &table, &propose(&table));
    let found = check(&table, &import);
    let why = Why::Misfit(Misfit::Null);
    assert_eq!(found.counts, [(why, 2)]);
    let issue = Issue {
        line: 3,
        column: 1,
        target: 1,
        value: String::new(),
        why,
    };
    assert_eq!(found.issues[1], issue);
    import.fills[1].as_mut().unwrap().blank = Blank::Text;
    let sql = batches(&table, &import).unwrap().nth(1).unwrap().sql;
    assert!(
        sql.contains("VALUES\n    (NULL, N''),\n    (NULL, N'');"),
        "{sql}"
    );
}

#[test]
fn issues_have_their_row_and_are_counted_past_the_first_hundred() {
    let mut values = vec!["x\n1"; 150];
    values.extend(["99999999999", "1"]);
    let table = column(&values);
    let mut import = into(("int", 4, 10, 0), &table);
    let found = check(&table, &import);
    assert_eq!(found.issues.len(), LISTED);
    assert_eq!(found.counts, [(FORMAT, 150), (RANGE, 1)]);
    let second = &found.issues[1];
    assert_eq!((second.line, second.column, &*second.value), (4, 0, "x 1"));
    assert!(!found.is_ok());
    import.fills[0] = None;
    assert_eq!(check(&table, &import).counts, []);
}

// The script.

#[test]
fn the_whole_script() {
    let table = csv("Id;It's\n1;a\n2;\n");
    let mut import = Import::new_table("d]b", "dbo", "New", &table, &propose(&table));
    let Destination::New(new) = &mut import.to else {
        unreachable!()
    };
    new.id = Some("Row".into());
    new.primary = PrimaryKey::Columns(vec![0]);
    let sql: Vec<_> = batches(&table, &import)
        .unwrap()
        .map(|batch| batch.sql)
        .collect();
    let turn = |condition: &str| {
        format!(
            "IF OBJECT_ID(N'tempdb..#osdy_import') IS NULL
BEGIN
    RAISERROR(N'Nothing was written: the import had already stopped.', 16, 1);
    RETURN;
END;
IF @@TRANCOUNT <> 1 OR NOT EXISTS (SELECT 1 FROM #osdy_import WHERE {condition})
    THROW 50000, N'A part of the import is missing. Nothing was written.', 1;
"
        )
    };
    let first = "\
IF @@TRANCOUNT > 0 OR (@@OPTIONS & 2) <> 0
BEGIN
    -- Stopping halfway would undo that transaction too.
    RAISERROR(N'Nothing was written: this session has a transaction open, or IMPLICIT_TRANSACTIONS on.', 16, 1);
    RETURN;
END;
SET XACT_ABORT, NOCOUNT, ANSI_WARNINGS ON;
BEGIN TRANSACTION;
-- What is written so far. It goes away with the transaction.
CREATE TABLE #osdy_import (batch int NOT NULL, written bigint NOT NULL);
INSERT INTO #osdy_import (batch, written) VALUES (0, 0);

CREATE TABLE [d]]b].[dbo].[New] (
    [Row] int IDENTITY(1,1) NOT NULL,
    [Id] int NOT NULL,
    [It's] nvarchar(50) NULL,
    PRIMARY KEY ([Id])
);";
    let insert = format!(
        "-- Lines 2 to 3 of the file.
{}INSERT INTO [d]]b].[dbo].[New] ([Id], [It's])
VALUES
    (1, N'a'),
    (2, NULL);
UPDATE #osdy_import SET batch = 1, written = written + @@ROWCOUNT;",
        turn("batch = 0")
    );
    let last = format!(
        "{}DROP TABLE #osdy_import;
COMMIT TRANSACTION;
PRINT N'{WRITTEN}';",
        turn("batch = 1 AND written = 2")
    );
    assert_eq!(sql, [first.to_owned(), insert, last]);
    for sql in &sql {
        assert_eq!(findings(sql), []);
        assert_eq!(split(sql).len(), 1);
    }
    let Destination::New(new) = &mut import.to else {
        unreachable!()
    };
    new.primary = PrimaryKey::Id;
    let first = batches(&table, &import).unwrap().next().unwrap().sql;
    assert!(
        first.ends_with("NULL,\n    PRIMARY KEY ([Row])\n);"),
        "{first}"
    );
    assert_eq!(
        UNDO,
        "IF @@TRANCOUNT > 0 AND OBJECT_ID(N'tempdb..#osdy_import') IS NOT NULL
    ROLLBACK TRANSACTION;"
    );
}

#[test]
fn batches_hold_a_thousand_rows_and_a_bounded_size() {
    let count = |batch: &Batch| batch.sql.matches("\n    (").count();
    let table = csv(&("h\n".to_owned() + &"x\n".repeat(2001)));
    let import = Import::new_table("d", "s", "t", &table, &propose(&table));
    let all: Vec<Batch> = batches(&table, &import).unwrap().collect();
    let sizes: Vec<_> = all.iter().map(count).collect();
    assert_eq!(sizes, [0, 1000, 1000, 1, 0]);
    assert!(
        all[2]
            .sql
            .starts_with("-- Lines 1002 to 2001 of the file.\n")
    );
    assert!(all[2].sql.contains("WHERE batch = 1)") && all[2].sql.contains("SET batch = 2,"));
    assert!(all[4].sql.contains("WHERE batch = 3 AND written = 2001)"));

    let long = "x".repeat(MAX_BATCH / 3);
    let table = csv(&format!(
        "h\n{}{}\n1\n",
        format!("{long}\n").repeat(5),
        long.repeat(9)
    ));
    let import = Import::new_table("d", "s", "t", &table, &propose(&table));
    let sizes: Vec<_> = batches(&table, &import)
        .unwrap()
        .map(|batch| count(&batch))
        .collect();
    assert_eq!(sizes, [0, 2, 2, 1, 1, 1, 0]);
}

#[test]
fn no_value_ends_its_literal_its_batch_or_its_line() {
    let hostile = [
        "'",
        "''",
        "'); DROP TABLE x;--",
        "\nGO\n",
        "\r\nGO 5\r\n",
        "\\\n",
        "\\\r\nGO\r\n",
        "--",
        "/*",
        "*/",
        "]",
        "%",
        "\u{2019}",
        "\u{ff07}",
        "\u{2028}GO\u{2028}",
        "$(x)",
        "\\",
        "'\nGO\n'",
    ];
    let mut table = csv("h\n1\n");
    table.rows.clear();
    for a in hostile {
        for b in hostile {
            let line = table.rows.len() + 2;
            table.rows.push(Row {
                line,
                cells: vec![text(&format!("{a}{b}"))],
            });
        }
    }
    table.headers = vec!["n]'\nGO\n--".into()];
    let import = Import::new_table("d]\nGO\n", "s'", "t--", &table, &propose(&table));
    for batch in batches(&table, &import).unwrap() {
        assert_eq!(split(&batch.sql), std::slice::from_ref(&batch));
        assert_eq!(findings(&batch.sql), []);
    }
    // Reading its literals as the server does gives every value back.
    let insert = batches(&table, &import).unwrap().nth(1).unwrap().sql;
    let values = &insert[insert.find("\nVALUES").unwrap()..];
    let values = &values[..values.find(";\nUPDATE #osdy_import").unwrap()];
    let mut found: Vec<String> = Vec::new();
    let mut depth = 0;
    for token in tokens(values) {
        depth += i32::from(token.symbol("(")) - i32::from(token.symbol(")"));
        if token.symbol("(") && depth == 1 {
            found.push(String::new());
        }
        if token.kind == TokenKind::Text {
            let inner = &token.text[1..token.text.len() - 1];
            // It joins a line that ends with a backslash to the next one.
            assert!(
                !inner.contains("\\\n") && !inner.contains("\\\r"),
                "{inner}"
            );
            found
                .last_mut()
                .unwrap()
                .push_str(&inner.replace("''", "'"));
        }
    }
    let wanted: Vec<_> = table
        .rows
        .iter()
        .map(|row| row.cell(0).text().into_owned())
        .collect();
    assert_eq!(found, wanted);
    assert_eq!(depth, 0);
}

#[test]
fn a_varchar_is_asked_whether_it_has_the_characters() {
    let table = column(&["plain", "ñandú", "%ñ'"]);
    let import = into(("varchar", 20, 0, 0), &table);
    let sql = batches(&table, &import).unwrap().nth(1).unwrap().sql;
    let check = "IF CONVERT(varbinary(max), CONVERT(nvarchar(max), CONVERT(varchar(max), N'ñú' COLLATE Modern_Spanish_CI_AS)))
    <> CONVERT(varbinary(max), CONVERT(nvarchar(max), N'ñú'))
    THROW 50000, N'[h] is varchar(20), which can''t hold some characters of these rows. Nothing was written.', 1;
INSERT INTO";
    assert!(sql.contains(check), "{sql}");
    let plain = column(&["plain"]);
    let sql = batches(&plain, &import).unwrap().nth(1).unwrap().sql;
    assert!(!sql.contains("COLLATE"));
    let wide = into(("nvarchar", 20, 0, 0), &table);
    let sql = batches(&table, &wide).unwrap().nth(1).unwrap().sql;
    assert!(!sql.contains("varbinary"));
}

#[test]
fn the_preview_is_short_says_so_and_cannot_write_a_part() {
    let table = csv(&("h\n".to_owned() + &"x\n".repeat(24_315)));
    let import = Import::new_table("d", "s", "t", &table, &propose(&table));
    let shown = preview(&table, &import).unwrap();
    assert!(shown.starts_with("-- Shortened, to read it: 5 of 24,315 rows."));
    assert!(shown.contains("\n-- … 24,310 more rows\nGO\n"));
    assert_eq!(shown.matches("(N'x')").count(), 5);
    // The commit asks for all of them.
    assert_eq!(split(&shown).len(), 3);
    assert!(shown.contains("WHERE batch = 1 AND written = 24315)"));

    let table = csv("h\nx\ny\n");
    let shown = preview(&table, &import).unwrap();
    assert!(!shown.contains("Shortened") && !shown.contains("more rows"));
    let whole: Vec<_> = batches(&table, &import)
        .unwrap()
        .map(|batch| batch.sql)
        .collect();
    let cut: Vec<_> = split(&shown)
        .into_iter()
        .map(|b| b.sql.trim().to_owned())
        .collect();
    assert_eq!(cut, whole);

    let table = csv(&format!("h\n{}\n1\n", "x".repeat(100_000)));
    let import = Import::new_table("d", "s", "t", &table, &propose(&table));
    let shown = preview(&table, &import).unwrap();
    assert!(shown.len() < 4000 && shown.contains("-- … 2 more rows"));
    let wrong = into(("int", 4, 10, 0), &table);
    assert_eq!(preview(&table, &wrong).unwrap_err().counts, [(FORMAT, 1)]);
}

/// `cargo test --release -p gentle-core import::tests::speed -- --ignored --nocapture`
#[test]
#[ignore = "a measure, not a rule"]
fn speed() {
    use std::time::Instant;
    let mut file = String::from("h0");
    (1..20).for_each(|at| file += &format!(";h{at}"));
    let mut xml = String::from("<sheetData>");
    for row in 0..100_000 {
        file += "\n";
        xml += "<row>";
        for at in 0..20 {
            let value = match at % 5 {
                0 => (row * 7 + at).to_string(),
                1 => format!("{row},{at:02}"),
                2 => format!("name {row} ñ"),
                3 => format!("{:02}/12/2024", row % 28 + 1),
                _ => String::new(),
            };
            file += &format!("{}{value}", if at > 0 { ";" } else { "" });
            xml += &match at % 5 {
                0 => format!("<c><v>{value}</v></c>"),
                1 => format!("<c><v>{row}.25</v></c>"),
                2 => format!(r#"<c t="inlineStr"><is><t>{value}</t></is></c>"#),
                3 => format!(r#"<c s="1"><v>{}</v></c>"#, 45000 + row % 999),
                _ => "<c/>".into(),
            };
        }
        xml += "</row>";
    }
    xml += "</sheetData>";
    let book = xlsx(&[], false, &[("a", "visible", &xml)]);
    for (name, bytes) in [("csv", file.into_bytes()), ("xlsx", book)] {
        let size = bytes.len();
        let start = Instant::now();
        let mut source = Source::open(name, bytes).unwrap();
        source.read(0, Some(100)).unwrap();
        let shown = start.elapsed();
        let table = source.read(0, None).unwrap();
        let read = start.elapsed();
        let proposals = propose(&table);
        let typed = start.elapsed();
        let import = Import::new_table("d", "s", "t", &table, &proposals);
        assert!(check(&table, &import).is_ok());
        let checked = start.elapsed();
        let (mut count, mut written) = (0, 0);
        for batch in batches(&table, &import).unwrap() {
            count += 1;
            written += batch.sql.len();
        }
        let all = start.elapsed();
        println!(
            "{name} {size} bytes: preview {shown:?}, read {read:?}, typed {typed:?}, \
             checked {checked:?}, {count} batches of {written} bytes {all:?} (since the start)"
        );
    }
}

// What a person says of the file.

#[test]
fn a_column_gets_its_type_once_someone_says_how_it_reads() {
    use Reason::*;
    let numbers = |format| Reading {
        numbers: Some(format),
        dates: None,
    };
    let dates = |order| Reading {
        numbers: None,
        dates: Some(order),
    };
    let (point, comma) = (numbers(NumberFormat::Point), numbers(NumberFormat::Comma));
    let (day, month) = (dates(DateOrder::DayMonth), dates(DateOrder::MonthDay));
    let as_said = |values: &[&str], reading| {
        let table = column(values);
        let found = propose_as(&table, 0, reading);
        assert_eq!(found.reading, reading, "{values:?}");
        let mut import = Import::new_table("d", "s", "t", &table, &propose(&table));
        import.fills[0].as_mut().unwrap().reading = found.reading;
        if let Destination::New(new) = &mut import.to {
            new.columns[0].kind = found.kind;
        }
        (found.kind, found.reason, check(&table, &import).counts)
    };
    let range = vec![(Why::Misfit(Misfit::Range), 1)];
    let format = vec![(Why::Misfit(Misfit::Format), 1)];
    for (values, reading, kind, reason, misfits) in [
        (
            &["1.234", "20"][..],
            point,
            Type::Decimal(5, 3),
            Decimals,
            vec![],
        ),
        (&["1.234", "20"], comma, Type::Int, Integers, vec![]),
        (&["03/04/2024"], day, Type::Date, Dates, vec![]),
        (
            &["03/04/2024 10:30"],
            month,
            Type::DateTime2(0),
            DateTimes,
            vec![],
        ),
        // What doesn't fit it is told, and the rest keeps its type.
        (
            &["1.234", "1,5"],
            point,
            Type::Decimal(4, 3),
            Decimals,
            format.clone(),
        ),
        (
            &["1.234,5", "1,234.5"],
            comma,
            Type::Decimal(5, 1),
            Decimals,
            format,
        ),
        (
            &["03/04/2024", "31/12/2024"],
            month,
            Type::Date,
            Dates,
            range,
        ),
        // As careful as before with what isn't an amount.
        (
            &["1.234", "00123"],
            point,
            Type::Text(Some(50)),
            Codes,
            vec![],
        ),
        (&["1.234", "x"], comma, Type::Text(Some(50)), Mixed, vec![]),
        (
            &["03/04/2024", "x"],
            day,
            Type::Text(Some(50)),
            Mixed,
            vec![],
        ),
    ] {
        assert_eq!(
            as_said(values, reading),
            (kind, reason, misfits),
            "{values:?}"
        );
    }
    // Without a word, it is what was proposed.
    let table = csv("a,b\n1.234,x\n");
    assert_eq!(
        propose_as(&table, 0, Reading::default()),
        propose(&table)[0]
    );
}

#[test]
fn a_file_is_read_in_the_encoding_that_is_said() {
    let headers = |bytes: &[u8], encoding| {
        let mut source = Source::open_as("a.csv", bytes.to_vec(), encoding).unwrap();
        assert_eq!(source.delimited().unwrap().encoding, encoding);
        let table = source.read(0, None).unwrap();
        (table.headers.clone(), kinds(&table))
    };
    let damaged = |count| vec![(Oddity::DamagedText, count, vec![])];
    let utf8 = "año;x\n1;2\n".as_bytes();
    let names = |first: &str| vec![first.to_owned(), "x".to_owned()];
    assert_eq!(headers(utf8, Encoding::Utf8), (names("año"), vec![]));
    assert_eq!(
        headers(utf8, Encoding::Windows1252),
        (names("aÃ±o"), vec![])
    );
    let old = b"a\xf1o;x\n1;2\n";
    assert_eq!(headers(old, Encoding::Windows1252), (names("año"), vec![]));
    assert_eq!(
        headers(old, Encoding::Utf8),
        (names("a\u{fffd}o"), damaged(1))
    );
    for units in ["año;x\n1;2\n", "\u{feff}año;x\n1;2\n"] {
        let wide: Vec<u8> = units.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(headers(&wide, Encoding::Utf16), (names("año"), vec![]));
        let read = Source::open_as("a.csv", wide, Encoding::Utf8).err();
        assert_eq!(read, Some(Refused::Unknown));
    }
    let nothing = Source::open_as("a.csv", b" \n".to_vec(), Encoding::Utf8).err();
    assert_eq!(nothing, Some(Refused::Empty));
    // A spreadsheet says its own.
    let book = xlsx(&[], false, &[("Hoja", "visible", "<sheetData/>")]);
    let book = Source::open_as("a.xlsx", book, Encoding::Windows1252).unwrap();
    assert_eq!(book.delimited(), None);
}

#[test]
fn the_batches_say_how_many_rows_they_have_given() {
    let table = csv(&("h\n".to_owned() + &"x\n".repeat(1500)));
    let import = Import::new_table("d", "s", "t", &table, &propose(&table));
    let mut batches = batches(&table, &import).unwrap();
    let mut given = vec![batches.given()];
    while batches.next().is_some() {
        given.push(batches.given());
    }
    assert_eq!(given, [0, 0, 1000, 1500, 1500]);
}
