//! Markdown and its rendered screenshot assets, independent of the PNG codec.

use std::fmt::Write as _;

use super::{
    Capture, Draft, Process, Step,
    preview::{FULL_IMAGE, mark_segments},
    validate_annotation,
};

// Corporate template red (#D7282F), shared by the Markdown and PDF exports.
const HIGHLIGHT: [u8; 4] = [0xd7, 0x28, 0x2f, 0xff];

/// Copy the content needed by an export worker without sharing the live editor draft.
pub fn snapshot(draft: &Draft) -> Draft {
    Draft {
        title: draft.title.clone(),
        processes: draft.processes.clone(),
        steps: draft
            .steps
            .iter()
            .map(|step| Step {
                id: step.id.clone(),
                process_id: step.process_id,
                instruction: step.instruction.clone(),
                notes: step.notes.clone(),
                pairing: step.pairing,
                capture: step.capture.as_ref().map(|capture| Capture {
                    png: capture.png.clone(),
                    dimensions: capture.dimensions,
                    crop: capture.crop,
                    marks: capture.marks.clone(),
                }),
            })
            .collect(),
        last_step_number: draft.last_step_number,
        saved_id: draft.saved_id.clone(),
        dirty: draft.dirty,
    }
}

/// Process order, then each process's step order, with a manual-wide number
/// for each step (including those without a capture).
pub fn grouped_steps(draft: &Draft) -> impl Iterator<Item = (&Process, Vec<(usize, &Step)>)> {
    draft.processes().iter().scan(0, |number, process| {
        let steps = draft
            .steps_in_process(process.id)
            .map(|step| {
                *number += 1;
                (*number, step)
            })
            .collect();
        Some((process, steps))
    })
}

pub fn markdown(draft: &Draft) -> String {
    let mut out = String::from("# ");
    literal(&mut out, draft.title());
    out.push_str("\n\n");
    for (process_index, (process, steps)) in grouped_steps(draft).enumerate() {
        let process_number = process_index + 1;
        let _ = write!(out, "## {process_number}. ");
        literal(&mut out, &process.title);
        out.push_str("\n\n");
        paragraph(&mut out, &process.description);
        for (step_index, (number, step)) in steps.into_iter().enumerate() {
            let step_number = step_index + 1;
            let _ = write!(out, "### {process_number}.{step_number}. ");
            literal(&mut out, &step.instruction);
            out.push_str("\n\n");
            paragraph(&mut out, &step.notes);
            if step.capture.is_some() {
                let _ = write!(out, "![Step {number}]({})\n\n", step_image_path(number));
            }
        }
    }
    out
}

pub fn step_image_path(number: usize) -> String {
    format!("images/step-{number}.png")
}

fn paragraph(out: &mut String, text: &str) {
    if !text.trim().is_empty() {
        literal(out, text);
        out.push_str("\n\n");
    }
}

fn literal(out: &mut String, text: &str) {
    // Never let whitespace start a new block, or punctuation start Markdown,
    // HTML, an entity, or a GFM autolink.
    for (index, word) in text.split_whitespace().enumerate() {
        if index != 0 {
            out.push(' ');
        }
        for ch in word.chars() {
            if ch.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(ch);
        }
    }
}

/// Copy the crop out of the decoded original and rasterize the preview's mark
/// segments at export resolution. Both buffers use tightly packed RGBA8.
pub fn compose_rgba(capture: &Capture, rgba: &[u8]) -> Option<([u32; 2], Vec<u8>)> {
    validate_annotation(capture.crop, &capture.marks).ok()?;
    let [w, h] = capture.dimensions;
    let stride = (w as usize).checked_mul(4)?;
    if w == 0 || h == 0 || rgba.len() != stride.checked_mul(h as usize)? {
        return None;
    }
    let crop = capture.crop.unwrap_or(FULL_IMAGE);
    let axis = |start: f64, span: f64, length: u32| {
        let start_px = (start * f64::from(length)).floor() as u32;
        let end_px = ((start + span) * f64::from(length)).ceil() as u32;
        let start_px = start_px.min(length - 1);
        (start_px, end_px.clamp(start_px + 1, length))
    };
    let (left, right) = axis(crop.x, crop.width, w);
    let (top, bottom) = axis(crop.y, crop.height, h);
    let [width, height] = [right - left, bottom - top];
    let mut output = Vec::with_capacity(width as usize * height as usize * 4);
    for row in top as usize..bottom as usize {
        output.extend_from_slice(
            &rgba[row * stride + left as usize * 4..row * stride + right as usize * 4],
        );
    }
    let size = [f64::from(width), f64::from(height)];
    for &mark in &capture.marks {
        for [from, to] in mark_segments(mark, crop, size) {
            // Walk the clipped line at <= 1 px per axis; use a 2 px brush
            // centered on the path as in the preview.
            let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
            let samples = dx.abs().max(dy.abs()).ceil() as u32;
            for i in 0..=samples {
                let t = f64::from(i) / f64::from(samples.max(1));
                let [x, y] = [from[0] + dx * t, from[1] + dy * t].map(|v| (v - 0.5).floor() as i64);
                for py in y..=y + 1 {
                    for px in x..=x + 1 {
                        if (0..i64::from(width)).contains(&px)
                            && (0..i64::from(height)).contains(&py)
                        {
                            let index = (py as usize * width as usize + px as usize) * 4;
                            output[index..index + 4].copy_from_slice(&HIGHLIGHT);
                        }
                    }
                }
            }
        }
    }
    Some(([width, height], output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manual::{Mark, Rectangle};

    #[test]
    fn manual_export_markdown_keeps_order_and_user_text_literal() {
        let mut draft = Draft::default();
        draft.edit_title("Pay #1\n# fake".into());
        draft
            .create_process("*Setup*".into(), "<script> &copy;".into())
            .unwrap();
        let first = draft.append_pending_step("g19", "[click](javascript:bad)".into(), None);
        draft.edit_step_text(
            &first,
            "[click](javascript:bad)".into(),
            "\n\n> *note*\nhttps://bad.example".into(),
        );
        draft.append_step(
            "g4",
            "Done".into(),
            Capture {
                png: vec![],
                dimensions: [1, 1],
                crop: None,
                marks: vec![],
            },
        );

        let output = markdown(&draft);
        assert_eq!(
            output,
            concat!(
                "# Pay \\#1 \\# fake\n\n",
                "## 1. \\*Setup\\*\n\n",
                "\\<script\\> \\&copy\\;\n\n",
                "### 1.1. \\[click\\]\\(javascript\\:bad\\)\n\n",
                "\\> \\*note\\* https\\:\\/\\/bad\\.example\n\n",
                "### 1.2. Done\n\n",
                "![Step 2](images/step-2.png)\n\n",
            )
        );
        let html = ::markdown::to_html_with_options(&output, &::markdown::Options::gfm()).unwrap();
        assert!(!html.contains("<a "));
        assert!(!html.contains("<script>"));
        assert_eq!(html.matches("<h1>").count(), 1);
        assert_eq!(html.matches("<h2>").count(), 1);
        assert_eq!(html.matches("<h3>").count(), 2);
        assert!(html.contains("src=\"images/step-2.png\""));
    }

    #[test]
    fn manual_export_composes_the_original_crop_rectangle_and_arrow() {
        let capture = Capture {
            png: vec![],
            dimensions: [64, 64],
            crop: Some(Rectangle {
                x: 0.25,
                y: 0.25,
                width: 0.5,
                height: 0.5,
            }),
            marks: vec![
                Mark::Rect(Rectangle {
                    x: 0.375,
                    y: 0.375,
                    width: 0.125,
                    height: 0.125,
                }),
                Mark::Arrow {
                    from: [0.375, 0.625],
                    to: [0.6875, 0.625],
                },
            ],
        };
        let pixels: Vec<_> = (0..64)
            .flat_map(|y| (0..64).flat_map(move |x| [x, y, 0, 255]))
            .collect();
        let (dimensions, cropped) = compose_rgba(&capture, &pixels).unwrap();
        assert_eq!(dimensions, [32, 32]);
        let at = |x: usize, y: usize| &cropped[(y * 32 + x) * 4..][..4];
        for (x, y) in [(8, 10), (12, 8), (18, 24), (20, 20), (20, 28)] {
            assert_eq!(at(x, y), [0xd7, 0x28, 0x2f, 0xff], "({x}, {y})");
        }
        assert_eq!(at(0, 0), [16, 16, 0, 255]);
        assert_eq!(at(31, 31), [47, 47, 0, 255]);
        assert_eq!(at(12, 12), [28, 28, 0, 255]); // Rectangle is not filled.
        assert!(compose_rgba(&capture, &pixels[..32]).is_none());
    }
}
