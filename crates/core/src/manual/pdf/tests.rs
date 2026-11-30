use super::*;
use crate::manual::{Capture, Mark, Rectangle};
use image::{ExtendedColorType, ImageEncoder};
use typst::layout::{Frame, FrameItem};

fn draft() -> Draft {
    let mut draft = Draft::default();
    draft.edit_manual_text("Synthetic guide".into(), "Introduction text.".into());
    draft
}

fn visit(frame: &Frame, f: &mut impl FnMut(&FrameItem)) {
    for (_, item) in frame.items() {
        if let FrameItem::Group(group) = item {
            visit(&group.frame, f);
        } else {
            f(item);
        }
    }
}

fn text_runs(frame: &Frame) -> Vec<String> {
    let mut out = Vec::new();
    visit(frame, &mut |item| {
        if let FrameItem::Text(text) = item {
            out.push(text.text.to_string());
        }
    });
    out
}

fn text(frame: &Frame) -> String {
    text_runs(frame).concat()
}

fn images(frame: &Frame) -> usize {
    let mut count = 0;
    visit(frame, &mut |item| {
        count += usize::from(matches!(item, FrameItem::Image(..)));
    });
    count
}

#[test]
fn empty_draft_exports_a_letter_cover_contents_and_intro() {
    let draft = draft();
    let bytes = pdf(&draft, 2035).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    assert!(String::from_utf8_lossy(&bytes).contains("/MediaBox [0 0 612 792]"));
    let doc = layout(&draft, 2035).unwrap();
    assert_eq!(doc.pages.len(), 3);
    for page in &doc.pages {
        assert!((page.frame.width().to_pt() - 612.).abs() < 0.0001);
        assert!((page.frame.height().to_pt() - 792.).abs() < 0.0001);
    }
    assert_eq!(
        doc.pages
            .iter()
            .map(|p| images(&p.frame))
            .collect::<Vec<_>>(),
        [1, 2, 2]
    );
    assert!(text(&doc.pages[0].frame).contains("Manual de Usuario"));
    assert!(!text(&doc.pages[0].frame).contains("2035"));
    assert!(text(&doc.pages[1].frame).contains("MANUAL DE USUARIO 2035 Synthetic guide"));
    assert!(text(&doc.pages[2].frame).contains("Introduction text."));
}

#[test]
fn contents_page_numbers_follow_paginated_step_headings() {
    let mut draft = draft();
    let baseline = layout(&draft, 2035).unwrap().pages.len();
    for i in 1..=16 {
        let title = format!("Step anchor {i:02}");
        let id = draft.append_pending_step(&format!("g{i}"), title.clone(), None);
        assert!(draft.edit_step_text(
            &id,
            title,
            "Extra detail for paginating this step. ".repeat(20)
        ));
    }
    let doc = layout(&draft, 2035).unwrap();
    assert!(doc.pages.len() > baseline);
    let pages: Vec<_> = doc.pages.iter().map(|p| text(&p.frame)).collect();
    let contents = text_runs(&doc.pages[1].frame);
    for i in 1..=16 {
        let title = format!("Step anchor {i:02}");
        let page = pages
            .iter()
            .enumerate()
            .skip(2)
            .find(|(_, text)| text.contains(&title))
            .unwrap()
            .0
            + 1;
        let row = contents
            .iter()
            .position(|run| run.contains(&title))
            .unwrap();
        let entry: Vec<_> = contents[row + 1..]
            .iter()
            .take_while(|run| !run.contains("Step anchor") && !run.contains("MANUAL DE USUARIO"))
            .map(|run| run.trim_matches(['.', ' ', '\u{2060}']))
            .filter(|run| !run.is_empty())
            .collect();
        assert_eq!(
            entry.first().copied(),
            Some(page.to_string().as_str()),
            "TOC entry {title:?}: {contents:?}"
        );
    }
}

#[test]
fn renders_literal_text_and_only_captured_steps_add_images() {
    let mut draft = draft();
    let literal = r#"# $ * _ @ < \ ] \" " #panic("untrusted")"#;
    let id = draft.append_pending_step("g1", literal.into(), None);
    assert!(draft.edit_step_text(&id, literal.into(), "Notes after the step heading.".into()));
    let doc = layout(&draft, 2035).unwrap();
    let capture_count = |doc: &PagedDocument| {
        doc.pages.iter().map(|p| images(&p.frame)).sum::<usize>() - doc.pages.len()
    };
    assert_eq!(capture_count(&doc), 2); // Two banners in addition to the backgrounds.
    assert!(text(&doc.pages[1].frame).contains(literal));
    let page = text(&doc.pages[2].frame);
    assert!(page.contains(literal));
    assert!(page.contains("Notes after the step heading."));

    let mut png = Vec::new();
    let screenshot = image::RgbaImage::from_fn(160, 96, |x, y| {
        image::Rgba(if (75..106).contains(&x) && (46..63).contains(&y) {
            [22, 94, 172, 255]
        } else {
            [235, 242, 248, 255]
        })
    });
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(screenshot.as_raw(), 160, 96, ExtendedColorType::Rgba8)
        .unwrap();
    draft.append_step(
        "g2",
        "Captured step".into(),
        Capture {
            png: png.clone(),
            dimensions: [160, 96],
            crop: Some(Rectangle {
                x: 0.25,
                y: 0.25,
                width: 0.5,
                height: 0.5,
            }),
            marks: vec![Mark::Arrow {
                from: [0.34, 0.37],
                to: [0.55, 0.54],
            }],
        },
    );
    let doc = layout(&draft, 2035).unwrap();
    assert_eq!(capture_count(&doc), 3);
    assert!(pdf(&draft, 2035).unwrap().starts_with(b"%PDF"));
    assert_eq!(draft.steps()[1].capture.as_ref().unwrap().png, png);
}
