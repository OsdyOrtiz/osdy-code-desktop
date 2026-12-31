//! A result as an Excel workbook: one sheet, its header fixed and in bold.
//! Texts are never formulas, whatever they start with.

use std::io::{Cursor, Write as _};

use zip::{CompressionMethod, ZipWriter, result::ZipResult, write::SimpleFileOptions};

use super::results::ResultSet;

pub struct Workbook {
    pub bytes: Vec<u8>,
    /// Texts cut at what a cell holds.
    pub cut: usize,
}

/// What a cell holds, in UTF-16 units: with more, Excel calls the file
/// damaged.
const CELL: usize = 32_767;

const PARTS: [(&str, &str); 5] = [
    (
        "[Content_Types].xml",
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#,
    ),
    (
        "_rels/.rels",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
    ),
    (
        "xl/workbook.xml",
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="SQL" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
    ),
    (
        "xl/_rels/workbook.xml.rels",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
    ),
    (
        "xl/styles.xml",
        r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="2"><xf fontId="0"/><xf fontId="1" applyFont="1"/></cellXfs></styleSheet>"#,
    ),
];
const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

pub fn workbook(set: &ResultSet) -> ZipResult<Workbook> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, part) in PARTS {
        zip.start_file(name, options)?;
        write!(zip, "{XML}{part}")?;
    }
    zip.start_file("xl/worksheets/sheet1.xml", options)?;
    write!(
        zip,
        r#"{XML}<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><sheetData><row>"#
    )?;
    let mut cut = 0;
    let mut line = String::new();
    for name in &set.columns {
        text(&mut line, name, r#" s="1""#, &mut cut);
    }
    for row in &set.rows {
        line.push_str("</row><row>");
        for (at, value) in row.iter().enumerate() {
            match value.as_deref() {
                None => line.push_str("<c/>"),
                Some(value) if set.is_number(at) && is_exact(value) => {
                    line.push_str("<c><v>");
                    line.push_str(value);
                    line.push_str("</v></c>");
                }
                Some(value) => text(&mut line, value, "", &mut cut),
            }
        }
        zip.write_all(line.as_bytes())?;
        line.clear();
    }
    zip.write_all(line.as_bytes())?;
    write!(zip, "</row></sheetData></worksheet>")?;
    Ok(Workbook {
        bytes: zip.finish()?.into_inner(),
        cut,
    })
}

/// Whether Excel keeps and shows this number whole: it has 15 digits, and
/// longer ones, identifiers mostly, would lose the last ones.
fn is_exact(value: &str) -> bool {
    // A float's own way to write very large and very small ones.
    if let Some((digits, exponent)) = value.split_once('E') {
        // Excel's documented limits: past them it has no number, or a zero.
        let held = |n: f64| (2.2251e-308..=9.99999999999999e307).contains(&n.abs());
        return is_exact(digits)
            && exponent.parse::<i32>().is_ok()
            && value.parse().is_ok_and(held);
    }
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    let sign = if whole.starts_with('-') { "-" } else { "" };
    let whole = &whole[sign.len()..];
    if whole.is_empty() || whole.len() > 15 || !digits(whole) || !digits(fraction) {
        return false;
    }
    let short = match fraction.trim_end_matches('0') {
        "" => format!("{sign}{whole}"),
        fraction => format!("{sign}{whole}.{fraction}"),
    };
    value.parse::<f64>().is_ok_and(|n| n.to_string() == short)
}

/// Whether `text` starts like the escape of a character, `_x0041_`. Its last
/// `_` isn't asked for: an escape written after it would bring one.
fn is_escape(text: &str) -> bool {
    matches!(text.as_bytes(), [b'_', b'x', code @ ..]
        if code.len() >= 4 && code[..4].iter().all(u8::is_ascii_hexdigit))
}

fn text(line: &mut String, value: &str, style: &str, cut: &mut usize) {
    line.push_str("<c t=\"inlineStr\"");
    line.push_str(style);
    line.push_str("><is><t xml:space=\"preserve\">");
    let mut units = 0;
    for (at, c) in value.char_indices() {
        units += c.len_utf16();
        if units > CELL {
            *cut += 1;
            break;
        }
        match c {
            // A text that looks like an escape isn't one.
            '_' if is_escape(&value[at..]) => line.push_str("_x005F_"),
            '&' => line.push_str("&amp;"),
            '<' => line.push_str("&lt;"),
            '>' => line.push_str("&gt;"),
            '\t' | '\n' => line.push(c),
            '\r' => line.push_str("&#13;"),
            // XML can't hold them; a spreadsheet reads them so.
            c if c < ' ' || matches!(c, '\u{FFFE}' | '\u{FFFF}') => {
                line.push_str(&format!("_x{:04X}_", u32::from(c)));
            }
            c => line.push(c),
        }
    }
    line.push_str("</t></is></c>");
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    fn sheet(book: &Workbook) -> String {
        let mut zip = zip::ZipArchive::new(Cursor::new(&book.bytes)).unwrap();
        let mut all = Vec::new();
        for at in 0..zip.len() {
            let mut xml = String::new();
            zip.by_index(at).unwrap().read_to_string(&mut xml).unwrap();
            roxmltree::Document::parse(&xml).unwrap();
            all.push(xml);
        }
        assert_eq!(all.len(), 6);
        all.pop().unwrap()
    }

    /// Each cell as its kind (`n`umber, `t`ext, empty) and its content.
    fn cells(set: &ResultSet) -> Vec<Vec<(char, String)>> {
        let xml = sheet(&workbook(set).unwrap());
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        doc.descendants()
            .filter(|node| node.has_tag_name((ns, "row")))
            .map(|row| {
                row.children()
                    .map(|cell| {
                        let text: String = (cell.descendants().filter(|n| n.is_text()))
                            .filter_map(|n| n.text())
                            .collect();
                        match (cell.attribute("t"), cell.has_children()) {
                            (Some("inlineStr"), _) => ('t', text),
                            (None, true) => ('n', text),
                            _ => (' ', text),
                        }
                    })
                    .collect()
            })
            .collect()
    }

    fn row(values: &[Option<&str>]) -> Vec<Option<String>> {
        values.iter().map(|v| v.map(str::to_owned)).collect()
    }

    #[test]
    fn numbers_add_up_texts_stay_texts_and_null_is_empty() {
        let mut set = ResultSet::new(vec!["id".into(), "a<b&\"c\"".into()]);
        set.numbers = vec![true, false];
        set.push(row(&[Some("-12.50"), Some("007")]));
        set.push(row(&[None, Some("=1+1")]));
        set.push(row(&[Some("0"), Some(" <a>\r\nñ😀 ")]));
        let cell = |kind, text: &str| (kind, text.to_owned());
        assert_eq!(
            cells(&set),
            [
                [cell('t', "id"), cell('t', "a<b&\"c\"")],
                [cell('n', "-12.50"), cell('t', "007")],
                [cell(' ', ""), cell('t', "=1+1")],
                [cell('n', "0"), cell('t', " <a>\r\nñ😀 ")],
            ]
        );
    }

    #[test]
    fn a_number_excel_would_round_is_a_text() {
        for (value, exact) in [
            ("1", true),
            ("-0.5000", true),
            ("123456789012345", true),
            ("0.30000000000000004", true),
            ("1234567890123456", false),
            ("12345678901234567890.12", false),
            ("0.12345678901234567890123", false),
            ("NaN", false),
            ("1.5E-9", true),
            ("-1E+300", true),
            // Past what Excel holds, or so small that it makes it zero.
            ("9.99E+307", true),
            ("-5E-308", true),
            ("1E+308", false),
            ("2E-308", false),
            ("4.9E-324", false),
            ("1.5E", false),
            ("E5", false),
            ("1E5.0", false),
            ("1e5", false),
            ("", false),
            ("-", false),
        ] {
            assert_eq!(is_exact(value), exact, "{value}");
        }
    }

    #[test]
    fn a_text_longer_than_a_cell_is_cut_and_counted() {
        let mut set = ResultSet::new(vec!["a".into()]);
        set.push(row(&[Some(&"😀".repeat(20_000))]));
        set.push(row(&[Some(&"a".repeat(CELL))]));
        let book = workbook(&set).unwrap();
        assert_eq!(book.cut, 1);
        assert!(sheet(&book).contains(&"a".repeat(CELL)));
        assert_eq!(sheet(&book).matches('😀').count(), CELL / 2);
    }

    #[test]
    fn a_result_without_rows_is_still_a_workbook() {
        assert_eq!(cells(&ResultSet::new(vec!["a".into()])).len(), 1);
    }

    /// What a spreadsheet makes of a text: `_x0041_` is an `A`.
    fn read(text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("_x") {
            out.push_str(&rest[..at]);
            let code = rest
                .get(at + 2..at + 6)
                .filter(|_| rest[at..].get(6..7) == Some("_"));
            match code.and_then(|code| u32::from_str_radix(code, 16).ok()) {
                Some(code) => {
                    out.push(char::from_u32(code).unwrap());
                    rest = &rest[at + 7..];
                }
                None => {
                    out.push_str("_x");
                    rest = &rest[at + 2..];
                }
            }
        }
        out + rest
    }

    #[test]
    fn every_character_of_a_text_comes_back() {
        let mut set = ResultSet::new(vec!["_x0041_".into()]);
        let texts = [
            "a_x000D_b",
            "_x0041\u{1}",
            "_x0041b",
            "_x005F_x0041_",
            "_x_x0041_",
            "_x00ñ1_ _x12",
            "\u{1}\u{1f}\u{fffe}",
            "\r\n",
        ];
        for text in texts {
            set.push(row(&[Some(text)]));
        }
        let cells = cells(&set);
        assert_eq!(read(&cells[0][0].1), "_x0041_");
        for (text, cells) in texts.iter().zip(&cells[1..]) {
            assert_eq!(read(&cells[0].1), *text);
        }
    }
}
