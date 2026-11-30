//! Offline Word export: editable WordprocessingML and inline composed captures.

use std::{
    fmt::Write as _,
    io::{self, Cursor, Write as _},
};

use zip::{ZipWriter, write::SimpleFileOptions};

use super::{Draft, export, pdf::render_capture};

const WORD_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const RELS_START: &str =
    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#;
const CONTENT_TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="png" ContentType="image/png"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
</Types>"#;

const FIELD_START: &str = concat!(
    r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
    r#"<w:r><w:instrText xml:space="preserve"> TOC \o "1-1" \h </w:instrText></w:r>"#,
    r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
);
const FIELD_END: &str = r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#;

/// Generate a self-contained DOCX from the current draft, without touching the draft or disk.
pub fn docx(draft: &Draft) -> io::Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut part = |name: &str, bytes: &[u8]| -> io::Result<()> {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(bytes)
    };
    part("[Content_Types].xml", CONTENT_TYPES.as_bytes())?;
    let mut root_rels = String::from(RELS_START);
    relation(
        &mut root_rels,
        "rIdDocument",
        "officeDocument",
        "word/document.xml",
    );
    root_rels.push_str("</Relationships>");
    part("_rels/.rels", root_rels.as_bytes())?;
    part("word/styles.xml", styles().as_bytes())?;

    let mut rels = String::from(RELS_START);
    relation(&mut rels, "rIdStyles", "styles", "styles.xml");
    let mut doc = format!(
        r#"<w:document xmlns:w="{WORD_NS}" xmlns:r="{REL_NS}"
        xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
        xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
        xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>"#
    );
    paragraph(&mut doc, "Title", draft.title());

    let titles: Vec<_> = draft
        .processes()
        .iter()
        .enumerate()
        .map(|(i, process)| format!("{}. {}", i + 1, process.title))
        .collect();
    contents(&mut doc, &titles);
    for (index, ((process, steps), title)) in export::grouped_steps(draft).zip(&titles).enumerate()
    {
        let number = index + 1;
        doc.push_str(r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/>"#);
        if index == 0 {
            doc.push_str("<w:pageBreakBefore/>");
        }
        let _ = write!(
            doc,
            r#"</w:pPr><w:bookmarkStart w:id="{number}" w:name="Process_{number}"/>"#
        );
        run(&mut doc, title);
        let _ = write!(doc, r#"<w:bookmarkEnd w:id="{number}"/></w:p>"#);
        if !process.description.is_empty() {
            paragraph(&mut doc, "Normal", &process.description);
        }
        for (index, (step_number, step)) in steps.into_iter().enumerate() {
            paragraph(
                &mut doc,
                "Step",
                &format!("{number}.{}. {}", index + 1, step.instruction),
            );
            if !step.notes.is_empty() {
                paragraph(&mut doc, "Note", &step.notes);
            }
            if let Some(capture) = &step.capture {
                let (png, aspect) = render_capture(capture).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("Could not render the capture for step {step_number}"),
                    )
                })?;
                let path = format!("media/step-{step_number}.png");
                part(&format!("word/{path}"), &png)?;
                relation(&mut rels, &format!("rIdImage{step_number}"), "image", &path);
                picture(&mut doc, step_number, aspect);
            }
        }
    }
    doc.push_str(concat!(r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>"#,
        r#"<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>"#,
        "</w:sectPr></w:body></w:document>"));
    rels.push_str("</Relationships>");
    part("word/document.xml", doc.as_bytes())?;
    part("word/_rels/document.xml.rels", rels.as_bytes())?;
    Ok(zip.finish()?.into_inner())
}

fn styles() -> String {
    format!(
        r#"<w:styles xmlns:w="{WORD_NS}">
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/>
<w:pPr><w:spacing w:after="120"/></w:pPr><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri"/><w:sz w:val="22"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/>
<w:pPr><w:spacing w:before="3900"/><w:jc w:val="center"/></w:pPr><w:rPr><w:b/><w:color w:val="D7282F"/><w:sz w:val="68"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="ContentsTitle"><w:name w:val="Contents title"/><w:basedOn w:val="Normal"/>
<w:pPr><w:keepNext/><w:pageBreakBefore/><w:spacing w:after="320"/></w:pPr><w:rPr><w:b/><w:color w:val="D7282F"/><w:sz w:val="48"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="TOC1"><w:name w:val="toc 1"/><w:basedOn w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/>
<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="360" w:after="160"/><w:outlineLvl w:val="0"/></w:pPr>
<w:rPr><w:b/><w:color w:val="D7282F"/><w:sz w:val="36"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Step"><w:name w:val="Step"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/>
<w:pPr><w:keepLines/><w:spacing w:before="180" w:after="80"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Note"><w:name w:val="Note"/><w:basedOn w:val="Normal"/>
<w:pPr><w:ind w:left="240"/></w:pPr></w:style>
</w:styles>"#
    )
}

fn relation(out: &mut String, id: &str, kind: &str, target: &str) {
    // All identifiers and targets come from fixed literals or step numbers, never the draft text.
    let _ = write!(
        out,
        r#"<Relationship Id="{id}" Type="{REL_NS}/{kind}" Target="{target}"/>"#
    );
}

fn contents(out: &mut String, titles: &[String]) {
    paragraph(out, "ContentsTitle", "Contents");
    // The cached result lives between the separator and end, even when it spans
    // paragraphs. Word supplies page numbers when it updates this field.
    for index in 0..titles.len().max(1) {
        out.push_str(r#"<w:p><w:pPr><w:pStyle w:val="TOC1"/></w:pPr>"#);
        if index == 0 {
            out.push_str(FIELD_START);
        }
        if let Some(title) = titles.get(index) {
            let number = index + 1;
            let _ = write!(
                out,
                r#"<w:hyperlink w:anchor="Process_{number}" w:history="1">"#
            );
            run(out, title);
            out.push_str("</w:hyperlink>");
        }
        if index + 1 == titles.len().max(1) {
            out.push_str(FIELD_END);
        }
        out.push_str("</w:p>");
    }
}

fn paragraph(out: &mut String, style: &str, text: &str) {
    let _ = write!(out, r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr>"#);
    run(out, text);
    out.push_str("</w:p>");
}

fn run(out: &mut String, text: &str) {
    const START: &str = r#"<w:t xml:space="preserve">"#;
    out.push_str("<w:r>");
    out.push_str(START);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' | '\n' | '\t' => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str(if ch == '\t' {
                    "</w:t><w:tab/>"
                } else {
                    "</w:t><w:br/>"
                });
                out.push_str(START);
            }
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}' => {
                out.push(ch)
            }
            _ => out.push('\u{fffd}'), // Not an XML 1.0 character.
        }
    }
    out.push_str("</w:t></w:r>");
}

fn picture(out: &mut String, step: usize, aspect: f64) {
    // EMUs: fit into the 6.5-inch text column and cap the height at six inches.
    let height = (5_943_600.0 / aspect).min(5_486_400.0).round() as u64;
    let width = (height as f64 * aspect).round() as u64;
    let id = step * 2;
    let picture_id = id + 1;
    let _ = write!(
        out,
        r#"<w:p><w:r><w:drawing><wp:inline>
<wp:extent cx="{width}" cy="{height}"/><wp:docPr id="{id}" name="Step {step}"/>
<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr>
<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>
<pic:nvPicPr><pic:cNvPr id="{picture_id}" name="Step {step}"/><pic:cNvPicPr/></pic:nvPicPr>
<pic:blipFill><a:blip r:embed="rIdImage{step}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{width}" cy="{height}"/></a:xfrm>
<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>
</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    );
}

#[cfg(test)]
mod tests;
