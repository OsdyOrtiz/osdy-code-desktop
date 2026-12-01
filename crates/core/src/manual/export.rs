//! Markdown and its rendered screenshot assets, independent of the PNG codec.

use std::fmt::Write as _;

use super::{
    Capture, Draft, Process, Step,
    preview::{FULL_IMAGE, HIGHLIGHT, LABEL_FONT, Label, mark_segments, mark_stroke},
    validate_annotation,
};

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
    // Project onto the exact pixels copied above, not a second independently rounded crop.
    let crop = super::Rectangle {
        x: f64::from(left) / f64::from(w),
        y: f64::from(top) / f64::from(h),
        width: size[0] / f64::from(w),
        height: size[1] / f64::from(h),
    };
    let stroke = mark_stroke(size[0]).round() as i64;
    let mut raster = swash::scale::ScaleContext::new();
    let mut shaping = swash::shape::ShapeContext::new();
    for mark in &capture.marks {
        if let Some(label) = Label::for_mark(mark, crop, size) {
            paint_label(
                &mut output,
                [width, height],
                label,
                &mut raster,
                &mut shaping,
            );
        }
        for [from, to] in mark_segments(mark, crop, size) {
            // Sweep a square brush along the visible segment. Each row is written once.
            let half = (stroke - 1) as f64 / 2.;
            let [a, b] = if from[1] <= to[1] {
                [from, to]
            } else {
                [to, from]
            };
            let dy = b[1] - a[1];
            let first = (a[1] - half).floor() as i64;
            let last = (b[1] - half).floor() as i64 + stroke - 1;
            for y in first.max(0)..=last.min(i64::from(height) - 1) {
                let x_at = |y: f64| a[0] + (b[0] - a[0]) * ((y - a[1]) / dy).clamp(0., 1.);
                let [x1, x2] = if dy > 0. {
                    [
                        x_at((y - stroke + 1) as f64 + half),
                        x_at(y as f64 + half + 1.),
                    ]
                } else {
                    [a[0], b[0]]
                };
                let left = ((x1.min(x2) - half).floor() as i64).max(0);
                let right =
                    ((x1.max(x2) - half).floor() as i64 + stroke - 1).min(i64::from(width) - 1);
                for x in left..=right {
                    let index = (y as usize * width as usize + x as usize) * 4;
                    output[index..index + 4].copy_from_slice(&HIGHLIGHT);
                }
            }
        }
    }
    Some(([width, height], output))
}

fn paint_label(
    output: &mut [u8],
    [width, height]: [u32; 2],
    label: Label<'_>,
    raster: &mut swash::scale::ScaleContext,
    shaping: &mut swash::shape::ShapeContext,
) {
    use swash::{
        scale::{Render, Source},
        zeno::Format,
    };

    let [x, y] = label.origin;
    let [w, h] = label.size;
    let r = h / 2.;
    let pixel = |px: i32, py: i32| {
        if px >= 0 && py >= 0 && (px as u32) < width && (py as u32) < height {
            let i = (py as usize * width as usize + px as usize) * 4;
            Some(i)
        } else {
            None
        }
    };
    for py in y.floor() as i32..(y + h).ceil() as i32 {
        for px in x.floor() as i32..(x + w).ceil() as i32 {
            let mid = (f64::from(px) + 0.5).clamp(x + r, (x + w - r).max(x + r));
            if (mid - f64::from(px) - 0.5).hypot(y + r - f64::from(py) - 0.5) <= r
                && let Some(i) = pixel(px, py)
            {
                output[i..i + 4].copy_from_slice(&HIGHLIGHT);
            }
        }
    }

    let Some(font) = swash::FontRef::from_index(LABEL_FONT, 0) else {
        return;
    };
    let font_size = label.font_size as f32;
    let mut scaler = raster.builder(font).size(font_size).hint(true).build();
    let mut shaper = shaping.builder(font).size(font_size).build();
    shaper.add_str(&label.text);
    let mut advance = 0.;
    let mut glyphs = Vec::new();
    shaper.shape_with(|cluster| {
        for glyph in cluster.glyphs {
            glyphs.push((glyph.id, advance + glyph.x, glyph.y));
            advance += glyph.advance;
        }
    });
    let metrics = font.metrics(&[]).scale(font_size);
    let baseline = y + (h + f64::from(metrics.ascent - metrics.descent)) / 2.;
    let start = x + (w - f64::from(advance)) / 2.;
    for (id, gx, gy) in glyphs {
        let Some(glyph) = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .render(&mut scaler, id)
        else {
            continue;
        };
        let left = (start + f64::from(gx)).round() as i32 + glyph.placement.left;
        let top = (baseline - f64::from(gy)).round() as i32 - glyph.placement.top;
        for (row, samples) in glyph
            .data
            .chunks(glyph.placement.width.max(1) as usize)
            .enumerate()
        {
            for (col, &alpha) in samples.iter().enumerate() {
                if alpha > 0
                    && let Some(i) = pixel(left + col as i32, top + row as i32)
                {
                    for channel in &mut output[i..i + 3] {
                        *channel = (u16::from(*channel)
                            + (u16::from(255 - *channel) * u16::from(alpha)) / 255)
                            as u8;
                    }
                    output[i + 3] = 255;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manual::{LabelText, Mark, Rectangle};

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
    fn manual_export_label_and_badge_bake_red_and_white_inside_the_crop() {
        let marks = vec![
            Mark::Text {
                at: [0.4, 0.5],
                text: LabelText::new("Aquí").unwrap(),
            },
            Mark::Number {
                at: [0.65, 0.5],
                number: 12,
            },
        ];
        let capture = Capture {
            png: vec![],
            dimensions: [800, 400],
            crop: Some(Rectangle {
                x: 0.25,
                y: 0.25,
                width: 0.5,
                height: 0.5,
            }),
            marks,
        };
        let background = [12, 18, 24, 255];
        let ([w, h], pixels) = compose_rgba(&capture, &background.repeat(800 * 400)).unwrap();
        assert_eq!([w, h], [400, 200]);
        let regions = |left: usize, right: usize| {
            let mut red = 0;
            let mut white = 0;
            for row in pixels.chunks_exact(w as usize * 4) {
                for &color in row[left * 4..right * 4].as_chunks::<4>().0 {
                    red += usize::from(color == HIGHLIGHT);
                    white += usize::from(color == [255, 255, 255, 255]);
                }
            }
            (red, white)
        };
        for (left, right) in [(60, 180), (260, 380)] {
            let (red, white) = regions(left, right);
            assert!(
                red > 100 && white > 5,
                "region {left}–{right}: {red} red, {white} white"
            );
        }
        assert_eq!(regions(180, 260), (0, 0));
        assert_eq!(&pixels[..4], background);
    }

    #[test]
    fn manual_export_stroke_scales_with_rendered_width() {
        for (width, stroke) in [
            (128., 2.),
            (400., 2.),
            (600., 3.),
            (1440., 7.2),
            (2880., 14.4),
        ] {
            assert_eq!(mark_stroke(width), stroke);
        }
    }

    #[test]
    fn manual_export_projects_an_interior_rectangle_into_the_actual_rounded_crop() {
        let capture = Capture {
            png: vec![],
            dimensions: [100, 100],
            crop: Some(Rectangle {
                x: 0.251,
                y: 0.251,
                width: 0.251,
                height: 0.251,
            }),
            marks: vec![Mark::Rect(Rectangle {
                x: 0.4048,
                y: 0.31,
                width: 0.07,
                height: 0.16,
            })],
        };
        let background = [82, 90, 95, 255];
        let (dimensions, pixels) = compose_rgba(&capture, &background.repeat(100 * 100)).unwrap();
        assert_eq!(dimensions, [26, 26]);
        let at = |x: usize, y: usize| &pixels[(y * 26 + x) * 4..][..4];
        assert_eq!(at(14, 13), HIGHLIGHT); // Left edge is centered at 15.48 in the copied raster.
        assert_eq!(at(13, 13), background);
        assert_eq!(at(18, 13), background);
    }

    #[test]
    fn manual_export_dpr2_mark_survives_document_scaling() {
        let capture = Capture {
            png: vec![],
            dimensions: [2880, 1800],
            crop: None,
            marks: vec![Mark::Rect(Rectangle {
                x: 0.25,
                y: 0.25,
                width: 0.5,
                height: 0.5,
            })],
        };
        let (_, pixels) = compose_rgba(&capture, &vec![0; 2880 * 1800 * 4]).unwrap();
        let thickness = pixels
            .as_chunks::<{ 2880 * 4 }>()
            .0
            .iter()
            .filter(|row| row[1440 * 4..1441 * 4] == HIGHLIGHT)
            .count()
            / 2;
        assert!(thickness >= 12, "source stroke was {thickness} px");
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
