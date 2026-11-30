//! Versioned metadata; the original PNGs are stored separately.

use std::{borrow::Cow, collections::HashSet};

use serde::{Deserialize, Serialize};

use super::{Capture, Draft, Pairing, Rectangle, Step};

pub const MAX_DOCUMENT: usize = 1024 * 1024;
const MAX_PNG: usize = 32 * 1024 * 1024;
const MAX_CAPTURES: usize = 256 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
struct Document<'a> {
    version: u8,
    title: Cow<'a, str>,
    intro: Cow<'a, str>,
    steps: Vec<StepDocument<'a>>,
}

#[derive(Deserialize, Serialize)]
struct StepDocument<'a> {
    id: Cow<'a, str>,
    instruction: Cow<'a, str>,
    notes: Cow<'a, str>,
    pairing: Pairing,
    capture: Option<Image<'a>>,
}

#[derive(Deserialize, Serialize)]
struct Image<'a> {
    file: String,
    dimensions: [u32; 2],
    marks: Cow<'a, [Rectangle]>,
}

fn capture_name(name: &str) -> bool {
    name.strip_prefix("capture-")
        .and_then(|name| name.strip_suffix(".png"))
        .is_some_and(|hash| {
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
}

fn valid_capture(capture: &Capture) -> bool {
    let [w, h] = capture.dimensions.map(u32::to_be_bytes);
    let png = &capture.png;
    png.len() <= MAX_PNG
        && png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        && png.get(16..20) == Some(&w)
        && png.get(20..24) == Some(&h)
        && capture.dimensions.iter().all(|n| (1..=8192).contains(n))
        && capture.marks.len() <= 64
        && capture.marks.iter().all(|mark| {
            [mark.x, mark.y, mark.width, mark.height]
                .iter()
                .all(|n| (0.0..=1.0).contains(n))
                && mark.width > 0.0
                && mark.height > 0.0
                && mark.x + mark.width <= 1.0 + f64::EPSILON
                && mark.y + mark.height <= 1.0 + f64::EPSILON
        })
}

impl Draft {
    /// Restore a complete version-1 draft. The reader verifies each original
    /// against its content-addressed name and decodes it at the given size.
    pub fn decode_document(
        id: String,
        bytes: &[u8],
        mut read_png: impl FnMut(&str, [u32; 2], usize) -> Option<Vec<u8>>,
    ) -> Option<Self> {
        if bytes.len() > MAX_DOCUMENT {
            return None;
        }
        let doc: Document<'_> = serde_json::from_slice(bytes).ok()?;
        if doc.version != 1 || doc.steps.len() > 1024 {
            return None;
        }
        let mut draft = Self::default();
        let mut ids = HashSet::new();
        let mut remaining = MAX_CAPTURES;
        for step in &doc.steps {
            let number = step.id.strip_prefix("step-")?;
            let digits = number.strip_prefix('g').unwrap_or(number);
            let number = digits.parse::<u64>().ok()?;
            if !(1..=i64::MAX as u64).contains(&number)
                || digits != number.to_string()
                || !ids.insert(&step.id)
            {
                return None;
            }
            draft.last_step_number = draft.last_step_number.max(number);
        }
        draft.last_step_number = draft.last_step_number.max(doc.steps.len() as u64);
        for step in doc.steps {
            let capture = if let Some(image) = step.capture {
                if !capture_name(&image.file)
                    || !image.dimensions.iter().all(|n| (1..=8192).contains(n))
                {
                    return None;
                }
                let png = read_png(&image.file, image.dimensions, remaining.min(MAX_PNG))?;
                remaining = remaining.checked_sub(png.len())?;
                let capture = Capture {
                    png,
                    dimensions: image.dimensions,
                    marks: image.marks.into_owned(),
                };
                if !valid_capture(&capture) {
                    return None;
                }
                Some(capture)
            } else {
                None
            };
            draft.steps.push(Step {
                id: step.id.into_owned(),
                instruction: step.instruction.into_owned(),
                notes: step.notes.into_owned(),
                capture,
                pairing: step.pairing,
            });
        }
        draft.edit_manual_text(doc.title.into_owned(), doc.intro.into_owned());
        draft.mark_saved(id);
        Some(draft)
    }

    /// Serialize version 1. `file_name` assigns generated PNG names to captures;
    /// the caller publishes their unchanged bytes before publishing this JSON.
    pub fn encode_document<'a>(
        &'a self,
        mut file_name: impl FnMut(&'a Capture) -> String,
    ) -> Option<Vec<u8>> {
        let mut text_bytes = self.title().len().saturating_add(self.intro().len());
        let mut png_bytes = 0usize;
        if self.steps().len() > 1024 || text_bytes > MAX_DOCUMENT {
            return None;
        }
        let mut steps = Vec::with_capacity(self.steps().len());
        for step in self.steps() {
            text_bytes = text_bytes
                .saturating_add(step.instruction.len())
                .saturating_add(step.notes.len());
            if text_bytes > MAX_DOCUMENT {
                return None;
            }
            let capture = if let Some(capture) = &step.capture {
                png_bytes = png_bytes.saturating_add(capture.png.len());
                if png_bytes > MAX_CAPTURES || !valid_capture(capture) {
                    return None;
                }
                let file = file_name(capture);
                if !capture_name(&file) {
                    return None;
                }
                Some(Image {
                    file,
                    dimensions: capture.dimensions,
                    marks: (&capture.marks[..]).into(),
                })
            } else {
                None
            };
            steps.push(StepDocument {
                id: step.id.as_str().into(),
                instruction: step.instruction.as_str().into(),
                notes: step.notes.as_str().into(),
                pairing: step.pairing,
                capture,
            });
        }
        let json = serde_json::to_vec(&Document {
            version: 1,
            title: self.title().into(),
            intro: self.intro().into(),
            steps,
        })
        .ok()?;
        (json.len() <= MAX_DOCUMENT).then_some(json)
    }
}
