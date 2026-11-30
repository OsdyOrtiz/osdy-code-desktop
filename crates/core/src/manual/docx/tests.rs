use std::io::{Cursor, Read};

use image::{ImageFormat, Rgba, RgbaImage};
use roxmltree::{Document, Node};
use zip::ZipArchive;

use super::*;
use crate::manual::{Capture, Mark, Pairing, Rectangle};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";

struct Package(ZipArchive<Cursor<Vec<u8>>>);

impl Package {
    fn from(draft: &Draft) -> Self {
        Self(
            ZipArchive::new(Cursor::new(
                docx(draft).expect("export the synthetic draft"),
            ))
            .unwrap(),
        )
    }

    fn read(&mut self, path: &str) -> Vec<u8> {
        let mut result = Vec::new();
        self.0
            .by_name(path)
            .unwrap()
            .read_to_end(&mut result)
            .unwrap();
        result
    }

    fn xml(&mut self, path: &str) -> String {
        String::from_utf8(self.read(path)).unwrap()
    }
}

fn text(paragraph: Node<'_, '_>) -> String {
    paragraph
        .descendants()
        .filter_map(|n| match n.tag_name().name() {
            "t" => {
                assert!(n.has_tag_name((W, "t")));
                assert!(n.parent().unwrap().has_tag_name((W, "r")));
                assert_eq!(
                    n.attribute(("http://www.w3.org/XML/1998/namespace", "space")),
                    Some("preserve")
                );
                n.text()
            }
            "tab" => Some("\t"),
            "br" => Some("\n"),
            _ => None,
        })
        .collect()
}

#[test]
fn manual_word_contents_and_editable_text_follow_grouped_order() {
    for count in 0..=2 {
        let mut draft = Draft::default();
        draft.edit_title("  Guía <&> **  ".into());
        let ids: Vec<_> = (0..count)
            .map(|i| {
                draft
                    .create_process(
                        format!("Process {i} <&"),
                        "  A\tB\r\nC\rD\nE\0\u{000b}\u{fffe} ".into(),
                    )
                    .unwrap()
            })
            .collect();
        for &id in ids.iter().rev() {
            let step = draft
                .append_step_to(
                    id,
                    &format!("g{id}"),
                    "[Step](literal)".into(),
                    None,
                    Pairing::Pending,
                )
                .unwrap();
            assert!(draft.edit_step_text(&step, "[Step](literal)".into(), "Note & <w:t>".into()));
        }
        let mut package = Package::from(&draft);
        assert!(
            !package
                .0
                .file_names()
                .any(|path| path.unwrap().contains("media/"))
        );
        let styles = package.xml("word/styles.xml");
        let styles = Document::parse(&styles).unwrap();
        let outline: Vec<_> = styles
            .descendants()
            .filter(|n| n.has_tag_name((W, "outlineLvl")))
            .collect();
        assert_eq!(outline.len(), 1);
        assert_eq!(outline[0].attribute((W, "val")), Some("0"));
        let heading = outline[0]
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .attribute((W, "styleId"))
            .unwrap();
        let xml = package.xml("word/document.xml");
        let doc = Document::parse(&xml).unwrap();
        let body = doc.root_element().first_element_child().unwrap();
        assert!(body.has_tag_name((W, "body")));
        let paragraphs: Vec<_> = body
            .children()
            .filter(|n| n.has_tag_name((W, "p")))
            .collect();
        let headings: Vec<_> = paragraphs
            .iter()
            .copied()
            .filter(|p| {
                p.descendants().any(|n| {
                    n.has_tag_name((W, "pStyle")) && n.attribute((W, "val")) == Some(heading)
                })
            })
            .collect();
        let field: Vec<_> = body
            .descendants()
            .filter_map(|n| {
                if n.has_tag_name((W, "fldChar")) {
                    n.attribute((W, "fldCharType"))
                } else if n.has_tag_name((W, "instrText")) {
                    n.text()
                } else if n.has_tag_name((W, "hyperlink")) {
                    Some("cached entry")
                } else {
                    None
                }
            })
            .collect();
        let mut expected_field = vec!["begin", r#" TOC \o "1-1" \h "#, "separate"];
        expected_field.extend(std::iter::repeat_n("cached entry", count));
        expected_field.push("end");
        assert_eq!(field, expected_field);
        let contents: Vec<_> = body
            .descendants()
            .filter(|n| n.has_tag_name((W, "hyperlink")))
            .collect();
        assert_eq!(headings.len(), count);
        assert_eq!(contents.len(), count);
        let mut expected = vec!["  Guía <&> **  ".into(), "Contents".into()];
        for i in 0..count {
            let title = format!("{}. Process {i} <&", i + 1);
            let start = headings[i]
                .children()
                .find(|n| n.has_tag_name((W, "bookmarkStart")))
                .unwrap();
            let end = headings[i]
                .children()
                .find(|n| n.has_tag_name((W, "bookmarkEnd")))
                .unwrap();
            let name = format!("Process_{}", i + 1);
            let id = (i + 1).to_string();
            assert_eq!(contents[i].attribute((W, "anchor")), Some(name.as_str()));
            assert_eq!(start.attribute((W, "name")), Some(name.as_str()));
            assert_eq!(start.attribute((W, "id")), Some(id.as_str()));
            assert_eq!(start.attribute((W, "id")), end.attribute((W, "id")));
            assert_eq!(text(contents[i]), title);
            assert_eq!(text(headings[i]), title);
            expected.push(title);
        }
        for i in 0..count {
            expected.extend([
                format!("{}. Process {i} <&", i + 1),
                "  A\tB\nC\nD\nE��� ".into(),
                format!("{}.1. [Step](literal)", i + 1),
                "Note & <w:t>".into(),
            ]);
        }
        assert_eq!(
            paragraphs
                .iter()
                .copied()
                .map(text)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn manual_word_packages_inline_images_at_composed_dimensions() {
    let mut draft = Draft::default();
    let image = RgbaImage::from_fn(64, 32, |x, y| Rgba([x as u8, y as u8, 4, 255]));
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).unwrap();
    let capture = || Capture {
        png: png.get_ref().clone(),
        dimensions: [64, 32],
        crop: Some(Rectangle {
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        }),
        marks: vec![Mark::Arrow {
            from: [0.375, 0.5],
            to: [0.625, 0.5],
        }],
    };
    draft.append_pending_step("g1", "No image".into(), None);
    for i in 2..=3 {
        draft.append_step(&format!("g{i}"), "Picture".into(), capture());
    }
    let mut package = Package::from(&draft);
    let content_types = package.xml("[Content_Types].xml");
    let types = Document::parse(&content_types).unwrap();
    let types = types.root_element();
    for (part, mime) in [
        ("/word/document.xml", "document.main"),
        ("/word/styles.xml", "styles"),
    ] {
        assert!(types.children().any(|n| n.attribute("PartName") == Some(part) && n.attribute("ContentType") == Some(format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{mime}+xml").as_str())));
    }
    assert!(
        types
            .children()
            .any(|n| n.attribute("Extension") == Some("png")
                && n.attribute("ContentType") == Some("image/png"))
    );
    for (rel_file, kind, target) in [
        ("_rels/.rels", "officeDocument", "word/document.xml"),
        ("word/_rels/document.xml.rels", "styles", "styles.xml"),
    ] {
        let xml = package.xml(rel_file);
        assert!(
            Document::parse(&xml)
                .unwrap()
                .root_element()
                .children()
                .any(
                    |n| n.attribute("Type") == Some(format!("{R}/{kind}").as_str())
                        && n.attribute("Target") == Some(target)
                        && n.attribute("TargetMode").is_none()
                )
        );
    }
    let rels = package.xml("word/_rels/document.xml.rels");
    let rels = Document::parse(&rels).unwrap();
    let xml = package.xml("word/document.xml");
    let doc = Document::parse(&xml).unwrap();
    assert_eq!(
        doc.descendants()
            .filter(|n| n.has_tag_name((WP, "inline")))
            .count(),
        2
    );
    let mut ids = std::collections::HashSet::new();
    for (inline, number) in doc
        .descendants()
        .filter(|n| n.has_tag_name((WP, "inline")))
        .zip(2..=3)
    {
        let embed = inline
            .descendants()
            .find_map(|n| n.attribute((R, "embed")))
            .unwrap();
        assert!(ids.insert(embed));
        let rel = rels
            .root_element()
            .children()
            .find(|n| n.attribute("Id") == Some(embed))
            .unwrap();
        assert_eq!(rel.attribute("Type"), Some(format!("{R}/image").as_str()));
        assert!(rel.attribute("TargetMode").is_none());
        let target = format!("media/step-{number}.png");
        assert_eq!(rel.attribute("Target"), Some(target.as_str()));
        let png = image::load_from_memory(&package.read(&format!("word/{target}")))
            .unwrap()
            .into_rgba8();
        assert_eq!(png.dimensions(), (32, 16));
        assert_eq!(png.get_pixel(0, 0).0, [16, 8, 4, 255]);
        assert_eq!(png.get_pixel(16, 7).0, [215, 40, 47, 255]);
        let extent = inline
            .children()
            .find(|n| n.has_tag_name((WP, "extent")))
            .unwrap();
        let dimension = |axis| extent.attribute(axis).unwrap().parse::<u64>().unwrap();
        assert_eq!(dimension("cx"), 2 * dimension("cy"));
        for id in inline
            .descendants()
            .filter(|n| matches!(n.tag_name().name(), "docPr" | "cNvPr"))
            .map(|n| n.attribute("id").unwrap())
        {
            assert!(ids.insert(id));
        }
    }
}
