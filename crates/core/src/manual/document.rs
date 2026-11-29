//! Versioned metadata; the original PNGs are stored separately.

use serde::Serialize;

use super::{Capture, Draft, Pairing, Rectangle};

const MAX_DOCUMENT: usize = 1024 * 1024;
const MAX_PNG: usize = 32 * 1024 * 1024;
const MAX_CAPTURES: usize = 256 * 1024 * 1024;

#[derive(Serialize)]
struct Document<'a> {
    version: u8,
    title: &'a str,
    intro: &'a str,
    steps: Vec<Step<'a>>,
}

#[derive(Serialize)]
struct Step<'a> {
    id: &'a str,
    instruction: &'a str,
    notes: &'a str,
    pairing: Pairing,
    capture: Option<Image<'a>>,
}

#[derive(Serialize)]
struct Image<'a> {
    file: String,
    dimensions: [u32; 2],
    marks: &'a [Rectangle],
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
                    marks: &capture.marks,
                })
            } else {
                None
            };
            steps.push(Step {
                id: &step.id,
                instruction: &step.instruction,
                notes: &step.notes,
                pairing: step.pairing,
                capture,
            });
        }
        let json = serde_json::to_vec(&Document {
            version: 1,
            title: self.title(),
            intro: self.intro(),
            steps,
        })
        .ok()?;
        (json.len() <= MAX_DOCUMENT).then_some(json)
    }
}
