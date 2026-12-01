//! Versioned metadata; the original PNGs are stored separately.

use std::{
    borrow::Cow,
    collections::HashSet,
    io::{self, Write},
};

use serde::{Deserialize, Serialize};

use super::{
    ANNOTATION_DOCUMENT_TOO_LARGE, Capture, Draft, MAX_MARKS, MAX_PROCESSES, Mark, Pairing,
    Process, Rectangle, Step, validate_annotation,
};

const MAX_V1_DOCUMENT: usize = 1024 * 1024;
pub(super) const MAX_STEPS: usize = 1024;
// A v1 title can occupy all the space not taken by the minimal v1 document.
const MAX_V1_TITLE: usize =
    MAX_V1_DOCUMENT - br#"{"version":1,"title":"","intro":"","steps":[]}"#.len();
const U64_JSON_DIGITS: usize = 20;
const PROCESS_ENVELOPE: usize = br#"{"id":,"title":"","description":""},"#.len() + U64_JSON_DIGITS;
const STEP_MEMBERSHIP: usize = br#""process_id":,"#.len() + U64_JSON_DIGITS;
// A v1 step may omit capture, or spell each of the four coordinates in a
// crop or mark with as little as one byte. Compact binary64 JSON uses up to
// 25 bytes per coordinate. This also covers the shorter null capture field.
const STEP_NORMALIZATION: usize = (1 + MAX_MARKS) * 4 * (25 - 1);
pub const MAX_DOCUMENT: usize = MAX_V1_DOCUMENT
    + MAX_V1_TITLE
    + br#","processes":[]"#.len()
    + MAX_PROCESSES * PROCESS_ENVELOPE
    + MAX_STEPS * (STEP_MEMBERSHIP + STEP_NORMALIZATION);
pub const MAX_CAPTURE_DIMENSION: u32 = 8192;
pub const MAX_PNG: usize = 32 * 1024 * 1024;
pub(super) const MAX_CAPTURES: usize = 256 * 1024 * 1024;
// Stored capture names have a fixed width and need no JSON escaping.
const SIZE_CHECK_NAME: &str =
    "capture-0000000000000000000000000000000000000000000000000000000000000000.png";

#[derive(Deserialize)]
struct Version {
    version: u8,
}

#[derive(Deserialize)]
struct LegacyDocument<'a> {
    title: Cow<'a, str>,
    intro: Cow<'a, str>,
    steps: Vec<StepDocument<'a>>,
}

#[derive(Deserialize, Serialize)]
struct Document<'a> {
    version: u8,
    title: Cow<'a, str>,
    processes: Cow<'a, [Process]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_step_number: Option<u64>,
    steps: Vec<GroupedStep<'a>>,
}

#[derive(Deserialize, Serialize)]
struct GroupedStep<'a> {
    process_id: u64,
    #[serde(flatten)]
    step: StepDocument<'a>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    crop: Option<Rectangle>,
    #[serde(deserialize_with = "read_marks")]
    marks: Cow<'a, [Mark]>,
}

fn read_marks<'de, 'a, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Cow<'a, [Mark]>, D::Error> {
    #[derive(Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum LabelMark {
        Number {
            at: [f64; 2],
            number: u16,
        },
        Text {
            at: [f64; 2],
            text: super::LabelText,
        },
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StoredMark {
        Browser(Mark),
        Label(LabelMark),
    }

    let marks = Vec::<StoredMark>::deserialize(deserializer)?;
    Ok(Cow::Owned(
        marks
            .into_iter()
            .map(|mark| match mark {
                StoredMark::Browser(mark) => mark,
                StoredMark::Label(LabelMark::Number { at, number }) => Mark::Number { at, number },
                StoredMark::Label(LabelMark::Text { at, text }) => Mark::Text { at, text },
            })
            .collect(),
    ))
}

// Check the metadata and bytes the current writer actually writes. Loading can check without buffering them.
fn write_document(doc: &Document<'_>, output: impl Write) -> io::Result<()> {
    if doc
        .steps
        .iter()
        .any(|row| row.step.pairing == Pairing::UserConfirmed && row.step.capture.is_none())
    {
        return Err(io::ErrorKind::InvalidData.into());
    }

    struct Bounded<W> {
        output: W,
        remaining: usize,
    }

    impl<W: Write> Write for Bounded<W> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.remaining = self
                .remaining
                .checked_sub(bytes.len())
                .ok_or(io::ErrorKind::FileTooLarge)?;
            self.output.write_all(bytes)?;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.output.flush()
        }
    }

    serde_json::to_writer(
        Bounded {
            output,
            remaining: MAX_DOCUMENT,
        },
        doc,
    )
    .map_err(io::Error::from)
}

pub(super) fn capture_name(name: &str) -> bool {
    name.strip_prefix("capture-")
        .and_then(|name| name.strip_suffix(".png"))
        .is_some_and(|hash| {
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
}

pub(super) fn valid_capture(capture: &Capture) -> bool {
    let [w, h] = capture.dimensions.map(u32::to_be_bytes);
    let png = &capture.png;
    png.len() <= MAX_PNG
        && png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        && png.get(16..20) == Some(&w)
        && png.get(20..24) == Some(&h)
        && capture
            .dimensions
            .iter()
            .all(|n| (1..=MAX_CAPTURE_DIMENSION).contains(n))
        && validate_annotation(capture.crop, &capture.marks).is_ok()
}

pub(super) fn can_add_capture(draft: &Draft, capture: &Capture) -> bool {
    draft.steps().len() < MAX_STEPS && capture_fits(draft, None, capture)
}

fn capture_fits(draft: &Draft, replaced: Option<usize>, capture: &Capture) -> bool {
    valid_capture(capture)
        && draft
            .steps()
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != replaced)
            .filter_map(|(_, step)| step.capture.as_ref())
            .try_fold(MAX_CAPTURES - capture.png.len(), |remaining, image| {
                remaining.checked_sub(image.png.len())
            })
            .is_some()
}

pub(super) fn can_replace_capture(draft: &Draft, index: usize, capture: &Capture) -> bool {
    if !capture_fits(draft, Some(index), capture) {
        return false;
    }
    let Some(mut doc) = draft.document(|_| Some(SIZE_CHECK_NAME.to_owned()), None) else {
        return false;
    };
    let step = &mut doc.steps[index].step;
    step.pairing = Pairing::UserConfirmed;
    step.capture = Some(Image {
        file: SIZE_CHECK_NAME.to_owned(),
        dimensions: capture.dimensions,
        crop: None,
        marks: Cow::Borrowed(&[]),
    });
    write_document(&doc, io::sink()).is_ok()
}

// Validate the metadata on both sides of the storage boundary before handling PNGs.
fn validate_steps<'a>(
    processes: &[Process],
    steps: impl ExactSizeIterator<Item = (&'a str, u64)>,
) -> Option<u64> {
    if steps.len() > MAX_STEPS || processes.len() > MAX_PROCESSES {
        return None;
    }
    let mut process_ids = HashSet::new();
    if !processes
        .iter()
        .all(|p| p.id != 0 && process_ids.insert(p.id))
    {
        return None;
    }
    let mut step_ids = HashSet::new();
    let mut last = 0;
    for (id, process_id) in steps {
        let digits = id.strip_prefix("step-g")?;
        let number = digits.parse::<u64>().ok()?;
        if !(1..=i64::MAX as u64).contains(&number)
            || digits != number.to_string()
            || !step_ids.insert(number)
            || !process_ids.contains(&process_id)
        {
            return None;
        }
        last = last.max(number);
    }
    Some(last)
}

impl Draft {
    /// Restore a complete v1, v2 or v3 draft. The reader verifies each original
    /// against its content-addressed name and decodes it at the given size.
    pub fn decode_document(
        id: String,
        bytes: &[u8],
        read_png: impl FnMut(&str, [u32; 2], usize) -> Option<Vec<u8>>,
    ) -> Option<Self> {
        let mut draft = Self::decode_unsaved_document(bytes, read_png)?;
        draft.mark_saved(id);
        Some(draft)
    }

    /// Validate a portable document without attaching it to a stored draft ID.
    pub fn decode_unsaved_document(
        bytes: &[u8],
        mut read_png: impl FnMut(&str, [u32; 2], usize) -> Option<Vec<u8>>,
    ) -> Option<Self> {
        if bytes.len() > MAX_DOCUMENT {
            return None;
        }
        let version: Version = serde_json::from_slice(bytes).ok()?;
        let doc: Document<'_> = match version.version {
            1 if bytes.len() <= MAX_V1_DOCUMENT => {
                let old: LegacyDocument<'_> = serde_json::from_slice(bytes).ok()?;
                if old
                    .steps
                    .iter()
                    .any(|step| step.pairing == Pairing::UserConfirmed)
                {
                    return None;
                }
                Document {
                    version: 1,
                    processes: vec![Process {
                        id: 1,
                        title: old.title.to_string(),
                        description: old.intro.into_owned(),
                    }]
                    .into(),
                    title: old.title,
                    last_step_number: None,
                    steps: old
                        .steps
                        .into_iter()
                        .map(|step| GroupedStep {
                            process_id: 1,
                            step,
                        })
                        .collect(),
                }
            }
            2 | 3 => serde_json::from_slice(bytes).ok()?,
            _ => return None,
        };
        let highest_row = validate_steps(
            &doc.processes,
            doc.steps
                .iter()
                .map(|step| (step.step.id.as_ref(), step.process_id)),
        )?;
        let last_step_number = doc.last_step_number.unwrap_or(highest_row);
        if !(highest_row..=i64::MAX as u64).contains(&last_step_number) {
            return None;
        }
        if version.version < 3
            && doc.steps.iter().any(|row| {
                row.step
                    .capture
                    .as_ref()
                    .is_some_and(|image| image.marks.iter().any(Mark::needs_v3))
            })
        {
            return None;
        }
        if version.version >= 2 {
            write_document(&doc, io::sink()).ok()?;
        }
        let mut draft = Self {
            title: doc.title.into_owned(),
            processes: doc.processes.into_owned(),
            last_step_number,
            ..Self::default()
        };
        let mut remaining = MAX_CAPTURES;
        for GroupedStep { process_id, step } in doc.steps {
            let capture = if let Some(image) = step.capture {
                if !capture_name(&image.file)
                    || !image
                        .dimensions
                        .iter()
                        .all(|n| (1..=MAX_CAPTURE_DIMENSION).contains(n))
                {
                    return None;
                }
                let png = read_png(&image.file, image.dimensions, remaining.min(MAX_PNG))?;
                remaining = remaining.checked_sub(png.len())?;
                let capture = Capture {
                    png,
                    dimensions: image.dimensions,
                    crop: image.crop,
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
                process_id,
                instruction: step.instruction.into_owned(),
                notes: step.notes.into_owned(),
                capture,
                pairing: step.pairing,
            });
        }
        Some(draft)
    }

    pub(super) fn document_fits(&self) -> bool {
        self.document(|_| Some(SIZE_CHECK_NAME.to_owned()), None)
            .is_some_and(|doc| write_document(&doc, io::sink()).is_ok())
    }

    pub(super) fn check_annotation_size(
        &self,
        step_id: &str,
        crop: Option<Rectangle>,
        marks: &[Mark],
    ) -> Result<(), &'static str> {
        const INVALID: &str = "annotate_step needs valid draft metadata";
        let doc = self
            .document(
                |_| Some(SIZE_CHECK_NAME.to_owned()),
                Some((step_id, crop, marks)),
            )
            .ok_or(INVALID)?;
        write_document(&doc, io::sink()).map_err(|err| match err.kind() {
            io::ErrorKind::FileTooLarge => ANNOTATION_DOCUMENT_TOO_LARGE,
            _ => INVALID,
        })
    }

    /// Serialize v2 unless a number or text mark requires v3. `file_name` assigns generated PNG names;
    /// the caller publishes their unchanged bytes before publishing this JSON.
    pub fn encode_document<'a>(
        &'a self,
        mut file_name: impl FnMut(&'a Capture) -> String,
    ) -> Option<Vec<u8>> {
        let mut png_bytes = 0usize;
        let doc = self.document(
            |capture| {
                png_bytes = png_bytes.saturating_add(capture.png.len());
                if png_bytes > MAX_CAPTURES || !valid_capture(capture) {
                    return None;
                }
                let file = file_name(capture);
                capture_name(&file).then_some(file)
            },
            None,
        )?;
        let mut json = Vec::new();
        write_document(&doc, &mut json).ok()?;
        Some(json)
    }

    fn document<'a>(
        &'a self,
        mut file_name: impl FnMut(&'a Capture) -> Option<String>,
        annotation: Option<(&str, Option<Rectangle>, &'a [Mark])>,
    ) -> Option<Document<'a>> {
        let highest_row = validate_steps(
            self.processes(),
            self.steps()
                .iter()
                .map(|step| (step.id.as_str(), step.process_id)),
        )?;
        let mut steps = Vec::with_capacity(self.steps().len());
        let mut version = 2;
        for step in self.steps() {
            let capture = if let Some(capture) = &step.capture {
                let (crop, marks) = match annotation {
                    Some((id, crop, marks)) if step.id == id => (crop, marks),
                    _ => (capture.crop, capture.marks.as_slice()),
                };
                if marks.iter().any(Mark::needs_v3) {
                    version = 3;
                }
                Some(Image {
                    file: file_name(capture)?,
                    dimensions: capture.dimensions,
                    crop,
                    marks: marks.into(),
                })
            } else {
                None
            };
            steps.push(GroupedStep {
                process_id: step.process_id,
                step: StepDocument {
                    id: step.id.as_str().into(),
                    instruction: step.instruction.as_str().into(),
                    notes: step.notes.as_str().into(),
                    pairing: step.pairing,
                    capture,
                },
            });
        }
        Some(Document {
            version,
            title: self.title().into(),
            processes: self.processes().into(),
            // Omit the high-water mark unless deleting a step made it
            // impossible to recover the allocator floor from the rows.
            last_step_number: (self.last_step_number() > highest_row)
                .then(|| self.last_step_number()),
            steps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_document_rejects_an_annotation_that_exceeds_the_writer_limit() {
        let file = format!("capture-{}.png", "a".repeat(64));
        let mut png = io::Cursor::new(Vec::new());
        image::GrayImage::new(1, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let original = png.into_inner();
        let mut draft = Draft::default();
        let original_mark = Mark::Rect(Rectangle {
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        });
        let step = draft.append_step(
            "g1",
            "Click".into(),
            Capture {
                png: original.clone(),
                dimensions: [1, 1],
                crop: None,
                marks: vec![original_mark],
            },
        );
        let empty = draft.encode_document(|_| file.clone()).unwrap();
        draft.edit_title("x".repeat(MAX_DOCUMENT - empty.len() - 4));
        let before = draft.encode_document(|_| file.clone()).unwrap();
        assert_eq!(before.len(), MAX_DOCUMENT - 4);
        assert_eq!(
            serde_json::from_slice::<Version>(&before).unwrap().version,
            2
        );
        let decode = |bytes: &[u8]| {
            Draft::decode_document("saved".into(), bytes, |_, _, _| Some(original.clone())).unwrap()
        };
        let mut draft = decode(&before);
        let label = |text: &str| Mark::Text {
            at: [0.5, 0.5],
            text: super::super::LabelText::new(text).unwrap(),
        };
        assert_eq!(
            draft.annotate_step(&step, None, vec![label(&"x".repeat(40))]),
            Err("This edit would exceed the manual draft size limit.")
        );
        assert!(!draft.is_dirty());
        assert_eq!(draft.last_step_number(), 1);
        assert_eq!(draft.saved_id(), Some("saved"));
        let capture = draft.steps()[0].capture.as_ref().unwrap();
        assert_eq!(capture.crop, None);
        assert_eq!(capture.marks, [original_mark]);
        assert!(draft.encode_document(|_| file.clone()).unwrap() == before);

        let small = label("OK");
        assert_eq!(draft.annotate_step(&step, None, vec![small]), Ok(true));
        assert!(draft.is_dirty());
        let saved = draft.encode_document(|_| file.clone()).unwrap();
        assert_eq!(
            serde_json::from_slice::<Version>(&saved).unwrap().version,
            3
        );
        let reopened = decode(&saved);
        let capture = reopened.steps()[0].capture.as_ref().unwrap();
        assert_eq!(capture.marks, [small]);
        assert_eq!(capture.png, original);
    }

    #[test]
    fn manual_document_preserves_v2_and_round_trips_new_marks_as_v3() {
        let file = format!("capture-{}.png", "a".repeat(64));
        let original = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01".to_vec();
        let mut doc = serde_json::json!({
            "version": 2, "title": "Manual", "last_step_number": 7,
            "processes": [{"id": 1, "title": "Process", "description": ""}],
            "steps": [{"id":"step-g1","process_id":1,"instruction":"Click","notes":"","pairing":"confirmed",
                "capture":{"file":file,"dimensions":[1,1],"marks":[{"kind":"rect","x":0.25,"y":0.25,"w":0.5,"h":0.5}]}}]
        });
        let decode = |doc: &serde_json::Value| {
            Draft::decode_document(
                "saved".into(),
                &serde_json::to_vec(doc).unwrap(),
                |_, _, _| Some(original.clone()),
            )
        };
        let mut draft = decode(&doc).expect("existing v2 capture");
        assert_eq!(draft.steps()[0].capture.as_ref().unwrap().marks.len(), 1);
        let text = "á".repeat(super::super::MAX_MARK_TEXT);
        let marks = vec![
            Mark::Number {
                at: [0.25, 0.25],
                number: 1,
            },
            Mark::Text {
                at: [0.5, 0.5],
                text: super::super::LabelText::new(&text).unwrap(),
            },
        ];
        for invalid in [
            vec![Mark::Number {
                at: [0.5, 0.5],
                number: 0,
            }],
            vec![Mark::Number {
                at: [1.01, 0.5],
                number: 1,
            }],
        ] {
            assert_eq!(
                draft.annotate_step("step-g1", None, invalid),
                Err("annotate_step needs in-bounds, non-empty marks")
            );
        }
        assert_eq!(
            draft.annotate_step("step-g1", None, vec![marks[0]; MAX_MARKS + 1]),
            Err("annotate_step accepts at most 16 marks")
        );
        assert!(!draft.is_dirty());
        assert_eq!(draft.last_step_number(), 7);
        assert_eq!(draft.steps()[0].capture.as_ref().unwrap().marks.len(), 1);
        assert_eq!(
            draft.annotate_step("step-g1", None, marks.clone()),
            Ok(true)
        );
        let encoded = draft.encode_document(|_| file.clone()).unwrap();
        let mut encoded: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(encoded["version"], 3); // The old decoder's version switch rejects this before opening PNGs.
        let reopened = decode(&encoded).unwrap();
        let capture = reopened.steps()[0].capture.as_ref().unwrap();
        assert_eq!(capture.marks, marks);
        assert_eq!(capture.png, original);
        for kind in encoded["steps"][0]["capture"]["marks"].as_array().unwrap() {
            let op = serde_json::json!({
                "op":"annotate_step","tab":"t","step_id":"step-g1","marks":[kind]
            });
            let Err(error) = serde_json::from_value::<crate::browser::Op>(op) else {
                panic!("editor-only mark accepted by browser command");
            };
            assert_eq!(
                error.to_string(),
                format!(
                    "unknown variant `{}`, expected `rect` or `arrow`",
                    kind["kind"].as_str().unwrap()
                )
            );
        }
        assert_eq!(reopened.last_step_number(), 7);
        encoded["version"] = 2.into();
        assert!(decode(&encoded).is_none());
        encoded["version"] = 3.into();
        for invalid in [
            text + "a",
            "  ".into(),
            "line\nbreak".into(),
            "line\u{2028}break".into(),
            "line\u{2029}break".into(),
            "\tlabel".into(),
            "label\r".into(),
        ] {
            encoded["steps"][0]["capture"]["marks"][1]["text"] = invalid.clone().into();
            assert!(decode(&encoded).is_none(), "decoded {invalid:?}");
        }
        doc["version"] = 4.into();
        assert!(decode(&doc).is_none());
    }

    #[test]
    fn manual_document_round_trips_v2_capture_verification_states() {
        let mut doc = serde_json::json!({
            "version": 2,
            "title": "Manual",
            "processes": [{"id": 1, "title": "Process", "description": ""}],
            "steps": [
                {"id":"step-g1","process_id":1,"instruction":"First","notes":"","pairing":"pending"},
                {"id":"step-g2","process_id":1,"instruction":"Second","notes":"","pairing":"confirmed"}
            ]
        });
        let decode = |doc: &serde_json::Value| {
            Draft::decode_document(
                "saved".into(),
                &serde_json::to_vec(doc).unwrap(),
                |_, _, _| Some(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01".to_vec()),
            )
        };
        let old = decode(&doc).expect("existing v2 document");
        assert_eq!(old.steps()[0].pairing, Pairing::Pending);
        assert_eq!(old.steps()[1].pairing, Pairing::Confirmed);
        assert!(!old.is_dirty());

        let file = format!("capture-{}.png", "a".repeat(64));
        doc["steps"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id":"step-g3", "process_id":1, "instruction":"Third", "notes":"",
                "pairing":"by_user",
                "capture":{"file":file,"dimensions":[1,1],"marks":[]}
            }));
        let draft = decode(&doc).expect("v2 document with user confirmation");
        let bytes = draft.encode_document(|_| file.clone()).unwrap();
        let encoded: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(encoded["version"], 2);
        for (actual, expected) in encoded["steps"]
            .as_array()
            .unwrap()
            .iter()
            .zip(doc["steps"].as_array().unwrap())
        {
            assert_eq!(actual["pairing"], expected["pairing"]);
        }
        let reopened = decode(&encoded).unwrap();
        assert_eq!(reopened.steps().len(), 3);
        assert_eq!(reopened.steps()[2].pairing, draft.steps()[2].pairing);
        assert_ne!(reopened.steps()[2].pairing, Pairing::Pending);
        assert_ne!(reopened.steps()[2].pairing, Pairing::Confirmed);
        assert!(!reopened.is_dirty());

        let legacy = serde_json::json!({
            "version": 1, "title": "Manual", "intro": "", "steps": [doc["steps"][2].clone()]
        });
        assert!(decode(&legacy).is_none());

        for invalid in ["unknown", "user_confirmed"] {
            doc["steps"][2]["pairing"] = invalid.into();
            assert!(decode(&doc).is_none());
        }
    }
}
