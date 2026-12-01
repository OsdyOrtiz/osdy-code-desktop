//! Manual draft owned by one browser tab.

mod document;
pub mod docx;
pub mod edit;
pub mod export;
pub mod package;
pub mod pdf;
pub mod preview;
pub use document::{MAX_CAPTURE_DIMENSION, MAX_DOCUMENT, MAX_PNG};

const MAX_PROCESSES: usize = 1024;
pub const MAX_MARKS: usize = 16;
pub const ANNOTATION_DOCUMENT_TOO_LARGE: &str =
    "This edit would exceed the manual draft size limit.";

#[derive(Default)]
pub struct Draft {
    title: String,
    processes: Vec<Process>,
    steps: Vec<Step>,
    last_step_number: u64,
    saved_id: Option<String>,
    dirty: bool,
}

impl Draft {
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn edit_title(&mut self, title: String) {
        self.dirty |= self.title != title;
        self.title = title;
    }

    pub fn processes(&self) -> &[Process] {
        &self.processes
    }

    pub fn process(&self, id: u64) -> Option<&Process> {
        self.processes.iter().find(|process| process.id == id)
    }

    pub fn create_process(&mut self, title: String, description: String) -> Option<u64> {
        if self.processes.len() >= MAX_PROCESSES {
            return None;
        }
        // No process is removed or renumbered. A loaded list need not have
        // contiguous IDs, so even the next position may already be in use.
        let id = (self.processes.len() as u64 + 1..)
            .find(|&id| self.process(id).is_none())
            .expect("finite process list");
        self.processes.push(Process {
            id,
            title,
            description,
        });
        self.dirty = true;
        Some(id)
    }

    pub fn edit_process(&mut self, id: u64, title: String, description: String) -> bool {
        let Some(process) = self.processes.iter_mut().find(|process| process.id == id) else {
            return false;
        };
        self.dirty |= process.title != title || process.description != description;
        process.title = title;
        process.description = description;
        true
    }

    pub fn steps_in_process(&self, id: u64) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(move |step| step.process_id == id)
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn saved_id(&self) -> Option<&str> {
        self.saved_id.as_deref()
    }

    /// Call only after the complete document has been published.
    pub fn mark_saved(&mut self, id: String) {
        self.saved_id = Some(id);
        self.dirty = false;
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn last_step_number(&self) -> u64 {
        self.last_step_number
    }

    /// Legacy single-process append. Grouped callers must supply a process ID.
    pub fn append_step(&mut self, key: &str, instruction: String, capture: Capture) -> String {
        let id = self.sole_or_default_process();
        self.append_step_to(id, key, instruction, Some(capture), Pairing::Confirmed)
            .expect("existing process")
    }

    /// Legacy single-process append. Grouped callers must supply a process ID.
    pub fn append_pending_step(
        &mut self,
        key: &str,
        instruction: String,
        capture: Option<Capture>,
    ) -> String {
        let id = self.sole_or_default_process();
        self.append_step_to(id, key, instruction, capture, Pairing::Pending)
            .expect("existing process")
    }

    fn sole_or_default_process(&mut self) -> u64 {
        match self.processes.as_slice() {
            [] => self
                .create_process(self.title.clone(), String::new())
                .expect("empty process list"),
            [process] => process.id,
            _ => panic!("An explicit process ID is required for a grouped manual"),
        }
    }

    pub fn append_step_to(
        &mut self,
        process_id: u64,
        key: &str,
        instruction: String,
        capture: Option<Capture>,
        pairing: Pairing,
    ) -> Option<String> {
        self.process(process_id)?;
        let number = key.strip_prefix('g').and_then(|digits| digits.parse().ok());
        self.last_step_number = self
            .last_step_number
            .max(number.expect("allocated manual step key"));
        let id = format!("step-{key}");
        self.dirty = true;
        self.steps.push(Step {
            id: id.clone(),
            process_id,
            instruction,
            notes: String::new(),
            capture,
            pairing,
        });
        Some(id)
    }

    pub fn move_step(&mut self, id: &str, direction: StepDirection) -> bool {
        let Some(index) = self.steps.iter().position(|step| step.id == id) else {
            return false;
        };
        let process_id = self.steps[index].process_id;
        let neighbor = match direction {
            StepDirection::Up => self.steps[..index]
                .iter()
                .rposition(|step| step.process_id == process_id),
            StepDirection::Down => self.steps[index + 1..]
                .iter()
                .position(|step| step.process_id == process_id)
                .map(|offset| index + 1 + offset),
        };
        if let Some(neighbor) = neighbor {
            self.steps.swap(index, neighbor);
        } else {
            let process = self
                .processes
                .iter()
                .position(|p| p.id == process_id)
                .expect("step belongs to an existing process");
            let preceding_or_following = match direction {
                StepDirection::Up => &self.processes[..process],
                StepDirection::Down => &self.processes[process + 1..],
            };
            if !preceding_or_following
                .iter()
                .any(|p| self.steps_in_process(p.id).next().is_some())
            {
                return false;
            }
            let mut step = self.steps.remove(index);
            step.process_id = match direction {
                StepDirection::Up => self.processes[process - 1].id,
                StepDirection::Down => self.processes[process + 1].id,
            };
            let insertion = match direction {
                StepDirection::Up => self
                    .steps
                    .iter()
                    .rposition(|other| other.process_id == step.process_id)
                    .map_or(index, |last| last + 1),
                StepDirection::Down => self
                    .steps
                    .iter()
                    .position(|other| other.process_id == step.process_id)
                    .unwrap_or(index),
            };
            self.steps.insert(insertion, step);
        }
        self.dirty = true;
        true
    }

    /// Move a step into a gap in the destination process, indexed before removal.
    pub fn move_step_to(&mut self, id: &str, process: u64, gap: usize) -> bool {
        if self.process(process).is_none() {
            return false;
        }
        let Some(source) = self.steps.iter().position(|step| step.id == id) else {
            return false;
        };
        let mut destination = self
            .steps
            .iter()
            .enumerate()
            .filter_map(|(index, step)| (step.process_id == process).then_some(index));
        let mut previous = None;
        for _ in 0..gap {
            let Some(index) = destination.next() else {
                return false;
            };
            previous = Some(index);
        }
        let next = destination.next();
        if previous == Some(source) || next == Some(source) {
            return false;
        }
        let insertion = next
            .or_else(|| previous.map(|last| last + 1))
            .unwrap_or(source);
        let mut step = self.steps.remove(source);
        step.process_id = process;
        self.steps
            .insert(insertion - usize::from(insertion > source), step);
        self.dirty = true;
        true
    }

    pub fn delete_step(&mut self, id: &str) -> bool {
        let Some(index) = self.steps.iter().position(|step| step.id == id) else {
            return false;
        };
        self.steps.remove(index);
        self.dirty = true;
        true
    }

    fn is_fresh_step_key(&self, key: &str) -> bool {
        key.strip_prefix('g').is_some_and(|digits| {
            digits.parse::<u64>().is_ok_and(|number| {
                number > self.last_step_number
                    && number <= i64::MAX as u64
                    && digits == number.to_string()
            })
        })
    }

    fn append_fitting_step(
        &mut self,
        append: impl FnOnce(&mut Self) -> Option<String>,
    ) -> Option<String> {
        let (last_number, dirty) = (self.last_step_number, self.dirty);
        let id = append(self)?;
        if !self.document_fits() {
            self.steps.pop();
            self.last_step_number = last_number;
            self.dirty = dirty;
            return None;
        }
        Some(id)
    }

    /// Append an empty card to an existing process using a freshly allocated step key.
    pub fn add_empty_step(&mut self, process: u64, key: &str) -> Option<String> {
        if !self.is_fresh_step_key(key) {
            return None;
        }
        self.append_fitting_step(|draft| {
            draft.append_step_to(process, key, String::new(), None, Pairing::Pending)
        })
    }

    /// Insert a user-created copy immediately after the original, in the same process.
    pub fn duplicate_step(&mut self, id: &str, key: &str) -> Option<String> {
        if !self.is_fresh_step_key(key) {
            return None;
        }
        let index = self.steps.iter().position(|step| step.id == id)?;
        let original = &self.steps[index];
        if let Some(capture) = &original.capture
            && !document::can_add_capture(self, capture)
        {
            return None;
        }
        let process = original.process_id;
        let instruction = original.instruction.clone();
        let notes = original.notes.clone();
        let capture = original.capture.clone();
        // A human copy does not inherit evidence of an agent action.
        let pairing = if capture.is_some() {
            Pairing::UserConfirmed
        } else {
            Pairing::Pending
        };
        let id = self.append_fitting_step(|draft| {
            let id = draft.append_step_to(process, key, instruction, capture, pairing)?;
            draft.steps.last_mut().expect("appended step").notes = notes;
            Some(id)
        })?;
        self.steps[index + 1..].rotate_right(1);
        Some(id)
    }

    /// Add a verified capture after a step, or at the end of the last process.
    pub fn add_capture(
        &mut self,
        after: Option<&str>,
        key: &str,
        capture: Capture,
    ) -> Option<String> {
        if !self.is_fresh_step_key(key) || !document::can_add_capture(self, &capture) {
            return None;
        }
        let (process, insertion) = if let Some(after) = after {
            let index = self.steps.iter().position(|step| step.id == after)?;
            (self.steps[index].process_id, Some(index + 1))
        } else {
            let process = match self.processes.last() {
                Some(process) => process.id,
                None => self.create_process(String::new(), String::new())?,
            };
            (process, None)
        };
        let id = self.append_step_to(
            process,
            key,
            String::new(),
            Some(capture),
            Pairing::UserConfirmed,
        )?;
        if let Some(index) = insertion {
            self.steps[index..].rotate_right(1);
        }
        Some(id)
    }

    /// Replace a step's image (or supply its first one) without changing its text or order.
    pub fn replace_capture(&mut self, id: &str, mut capture: Capture) -> bool {
        let Some(index) = self.steps.iter().position(|step| step.id == id) else {
            return false;
        };
        capture.crop = None;
        capture.marks.clear();
        if !document::can_replace_capture(self, index, &capture) {
            return false;
        }
        self.steps[index].capture = Some(capture);
        self.steps[index].pairing = Pairing::UserConfirmed;
        self.dirty = true;
        true
    }

    pub fn confirm_step(&mut self, id: &str) {
        if let Some(step) = self
            .steps
            .iter_mut()
            .find(|step| step.id == id && step.capture.is_some())
        {
            self.dirty |= step.pairing != Pairing::Confirmed;
            step.pairing = Pairing::Confirmed;
        }
    }

    /// Verify a pending capture without consuming its pending action pairing.
    pub fn confirm_capture(&mut self, id: &str) -> bool {
        let Some(step) = self.steps.iter_mut().find(|step| {
            step.id == id && step.pairing == Pairing::Pending && step.capture.is_some()
        }) else {
            return false;
        };
        step.pairing = Pairing::UserConfirmed;
        self.dirty = true;
        true
    }

    /// Undo only an editor confirmation, never an automatic one.
    pub fn remove_capture_confirmation(&mut self, id: &str) -> bool {
        let Some(step) = self
            .steps
            .iter_mut()
            .find(|step| step.id == id && step.pairing == Pairing::UserConfirmed)
        else {
            return false;
        };
        step.pairing = Pairing::Pending;
        self.dirty = true;
        true
    }

    /// Replace only the annotation on a captured step of this draft.
    pub fn annotate_step(
        &mut self,
        id: &str,
        crop: Option<Rectangle>,
        marks: Vec<Mark>,
    ) -> Result<bool, &'static str> {
        validate_annotation(crop, &marks)?;
        let Some(index) = self
            .steps
            .iter()
            .position(|step| step.id == id && step.capture.is_some())
        else {
            return Ok(false);
        };
        self.check_annotation_size(id, crop, &marks)?;
        let capture = self.steps[index].capture.as_mut().expect("captured step");
        capture.crop = crop;
        capture.marks = marks;
        self.dirty = true;
        Ok(true)
    }

    pub fn edit_step_text(&mut self, id: &str, instruction: String, notes: String) -> bool {
        let Some(step) = self.steps.iter_mut().find(|step| step.id == id) else {
            return false;
        };
        self.dirty |= step.instruction != instruction || step.notes != notes;
        step.instruction = instruction;
        step.notes = notes;
        true
    }
}

#[derive(Clone, Copy)]
pub enum StepDirection {
    Up,
    Down,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct Process {
    pub id: u64,
    pub title: String,
    pub description: String,
}

pub struct Step {
    pub id: String,
    process_id: u64,
    pub instruction: String,
    pub notes: String,
    pub capture: Option<Capture>,
    pub pairing: Pairing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pairing {
    Pending,
    Confirmed,
    // Same serialized length as "pending" so confirm/undo still fit at the cap.
    #[serde(rename = "by_user")]
    UserConfirmed,
}

#[derive(Clone)]
pub struct Capture {
    pub png: Vec<u8>,
    pub dimensions: [u32; 2],
    /// Crop and marks use the original PNG's coordinates and never alter it.
    pub crop: Option<Rectangle>,
    pub marks: Vec<Mark>,
}

/// Coordinates and extents as fractions of the image width or height.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Rectangle {
    pub x: f64,
    pub y: f64,
    #[serde(rename = "w")]
    pub width: f64,
    #[serde(rename = "h")]
    pub height: f64,
}

impl Rectangle {
    pub fn in_bounds(self) -> bool {
        [self.x, self.y, self.width, self.height]
            .into_iter()
            .all(unit)
            && self.x < 1.0
            && self.y < 1.0
            && self.width > 0.0
            && self.height > 0.0
            && self.x + self.width <= 1.0
            && self.y + self.height <= 1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Mark {
    Rect(Rectangle),
    Arrow {
        from: [f64; 2],
        to: [f64; 2],
    },
    // The browser command still accepts only rect/arrow; draft decoding opts in below.
    #[serde(skip_deserializing)]
    Number {
        at: [f64; 2],
        number: u16,
    },
    #[serde(skip_deserializing)]
    Text {
        at: [f64; 2],
        text: LabelText,
    },
}

const MAX_MARK_TEXT: usize = 40;

/// A short UTF-8 label, stored inline so capture marks remain Copy.
#[derive(Clone, Copy, PartialEq)]
pub struct LabelText {
    bytes: [u8; MAX_MARK_TEXT * 4],
    len: u8,
}

impl LabelText {
    pub fn is_single_line(text: &str) -> bool {
        !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    }

    pub fn new(text: &str) -> Option<Self> {
        if !Self::is_single_line(text)
            || text.chars().count() > MAX_MARK_TEXT
            || text.trim().is_empty()
        {
            return None;
        }
        let mut bytes = [0; MAX_MARK_TEXT * 4];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        Some(Self {
            bytes,
            len: text.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).expect("validated label text")
    }
}

impl std::fmt::Debug for LabelText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_str().fmt(f)
    }
}

impl serde::Serialize for LabelText {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for LabelText {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = <String as serde::Deserialize>::deserialize(deserializer)?;
        Self::new(&text).ok_or_else(|| {
            serde::de::Error::custom("label text must have 1–40 characters on one line")
        })
    }
}

impl Mark {
    fn needs_v3(&self) -> bool {
        matches!(self, Self::Number { .. } | Self::Text { .. })
    }
}

pub(crate) fn validate_annotation(
    crop: Option<Rectangle>,
    marks: &[Mark],
) -> Result<(), &'static str> {
    if crop.is_some_and(|rect| !rect.in_bounds()) {
        return Err("annotate_step needs an in-bounds, non-empty crop");
    }
    if marks.len() > MAX_MARKS {
        return Err("annotate_step accepts at most 16 marks");
    }
    if !marks.iter().all(|mark| match mark {
        Mark::Rect(rect) => rect.in_bounds(),
        Mark::Arrow { from, to } => from != to && from.iter().chain(to).copied().all(unit),
        Mark::Number { at, number } => *number != 0 && at.iter().copied().all(unit),
        Mark::Text { at, .. } => at.iter().copied().all(unit),
    }) {
        return Err("annotate_step needs in-bounds, non-empty marks");
    }
    Ok(())
}

fn unit(value: f64) -> bool {
    (0.0..=1.0).contains(&value)
}

#[cfg(test)]
mod tests {
    use super::{Capture, Draft, Mark, Pairing, Rectangle};

    fn capture() -> Capture {
        let mut png = std::io::Cursor::new(Vec::new());
        image::GrayImage::new(1, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        Capture {
            png: png.into_inner(),
            dimensions: [1, 1],
            crop: None,
            marks: vec![],
        }
    }

    #[test]
    fn duplicate_step_preserves_content_and_process_and_never_reuses_an_id() {
        let mut draft = Draft::default();
        let first = draft.create_process("First".into(), String::new()).unwrap();
        let second = draft
            .create_process("Second".into(), String::new())
            .unwrap();
        let source = draft
            .append_step_to(
                second,
                "g1",
                "Open settings".into(),
                Some(capture()),
                Pairing::Confirmed,
            )
            .unwrap();
        draft
            .append_step_to(first, "g2", "Other process".into(), None, Pairing::Pending)
            .unwrap();
        let empty = draft
            .append_step_to(second, "g3", "No capture".into(), None, Pairing::Pending)
            .unwrap();
        let crop = Some(Rectangle {
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        });
        let mark = Mark::Arrow {
            from: [0.25, 0.5],
            to: [0.75, 0.5],
        };
        assert_eq!(draft.annotate_step(&source, crop, vec![mark]), Ok(true));
        draft.edit_step_text(&source, "Open settings".into(), "Keep these notes".into());
        draft.mark_saved("saved".into());
        let encode = |draft: &Draft| {
            draft
                .encode_document(|_| format!("capture-{:064x}.png", 0))
                .unwrap()
        };
        let before = encode(&draft);
        assert_eq!(draft.duplicate_step("missing", "g4"), None);
        assert_eq!(draft.duplicate_step(&source, "g3"), None);
        assert_eq!(draft.duplicate_step(&source, "g04"), None);
        assert_eq!(draft.last_step_number(), 3);
        assert!(!draft.is_dirty());
        assert_eq!(encode(&draft), before);

        let copy = draft.duplicate_step(&source, "g4").unwrap();
        assert_eq!(copy, "step-g4");
        assert!(draft.is_dirty());
        assert_eq!(instructions(&draft, first), ["Other process"]);
        let group = draft.steps_in_process(second).collect::<Vec<_>>();
        assert_eq!(
            group
                .iter()
                .map(|step| step.id.as_str())
                .collect::<Vec<_>>(),
            [&source, &copy, &empty]
        );
        assert_eq!(group[1].instruction, "Open settings");
        assert_eq!(group[1].notes, "Keep these notes");
        let duplicated = group[1].capture.as_ref().unwrap();
        assert_eq!(duplicated.crop, crop);
        assert_eq!(duplicated.marks, [mark]);
        assert_eq!(duplicated.png, group[0].capture.as_ref().unwrap().png);

        assert!(draft.delete_step(&copy));
        assert_eq!(draft.duplicate_step(&empty, "g4"), None);
        assert_eq!(
            draft.duplicate_step(&empty, "g5").as_deref(),
            Some("step-g5")
        );
        let copy = draft.steps_in_process(second).last().unwrap();
        assert_eq!(copy.instruction, "No capture");
        assert!(copy.capture.is_none());
        assert_eq!(draft.last_step_number(), 5);
    }

    #[test]
    fn arbitrary_step_moves_preserve_identity_and_use_process_local_gaps() {
        let mut draft = Draft::default();
        let first = draft.create_process("First".into(), String::new()).unwrap();
        let second = draft
            .create_process("Second".into(), String::new())
            .unwrap();
        let empty = draft.create_process("Empty".into(), String::new()).unwrap();
        let a = draft
            .append_step_to(first, "g1", "A".into(), Some(capture()), Pairing::Confirmed)
            .unwrap();
        let c = draft
            .append_step_to(second, "g2", "C".into(), None, Pairing::Pending)
            .unwrap();
        let b = draft
            .append_step_to(first, "g3", "B".into(), None, Pairing::Pending)
            .unwrap();
        draft.edit_step_text(&a, "A".into(), "Keep notes".into());
        draft.mark_saved("saved".into());

        for (id, process, gap) in [
            ("unknown", first, 0),
            (&a, 0, 0),
            (&a, first, 0),
            (&a, first, 1),
            (&a, second, 2),
        ] {
            assert!(!draft.move_step_to(id, process, gap));
        }
        assert_eq!(instructions(&draft, first), ["A", "B"]);
        assert_eq!(instructions(&draft, second), ["C"]);
        assert!(!draft.is_dirty());
        assert_eq!(draft.last_step_number(), 3);

        assert!(draft.move_step_to(&a, first, 2));
        assert_eq!(instructions(&draft, first), ["B", "A"]);
        assert!(draft.move_step_to(&a, second, 0));
        assert!(draft.move_step_to(&b, second, 1));
        assert_eq!(instructions(&draft, second), ["A", "B", "C"]);
        assert!(draft.move_step_to(&c, empty, 0));
        assert_eq!(instructions(&draft, empty), ["C"]);
        let kept = draft.steps_in_process(second).next().unwrap();
        assert_eq!(
            (&kept.id, kept.pairing, kept.notes.as_str()),
            (&a, Pairing::Confirmed, "Keep notes")
        );
        assert!(kept.capture.is_some());
        assert_eq!(draft.last_step_number(), 3);
        assert!(draft.is_dirty());
    }

    fn instructions(draft: &Draft, process: u64) -> Vec<&str> {
        draft
            .steps_in_process(process)
            .map(|step| step.instruction.as_str())
            .collect()
    }

    #[test]
    fn moving_steps_respects_display_order_and_process_boundaries() {
        let mut draft = Draft::default();
        let first = draft.create_process("First".into(), String::new()).unwrap();
        let second = draft
            .create_process("Second".into(), String::new())
            .unwrap();
        let mut append = |process, key, text: &str| {
            draft
                .append_step_to(
                    process,
                    key,
                    text.into(),
                    Some(capture()),
                    Pairing::Confirmed,
                )
                .unwrap()
        };
        // Agent writes may arrive interleaved across processes.
        let a = append(first, "g1", "A");
        let c = append(second, "g2", "C");
        let b = append(first, "g3", "B");
        let d = append(second, "g4", "D");
        draft.mark_saved("saved".into());
        assert!(!draft.move_step(&a, super::StepDirection::Up));
        assert!(!draft.move_step(&d, super::StepDirection::Down));
        assert!(!draft.is_dirty());
        assert_eq!(instructions(&draft, first), ["A", "B"]);
        assert_eq!(instructions(&draft, second), ["C", "D"]);

        assert!(draft.move_step(&b, super::StepDirection::Up));
        assert_eq!(instructions(&draft, first), ["B", "A"]);
        assert!(draft.move_step(&a, super::StepDirection::Down));
        assert_eq!(instructions(&draft, first), ["B"]);
        assert_eq!(instructions(&draft, second), ["A", "C", "D"]);
        assert!(draft.move_step(&a, super::StepDirection::Up));
        assert_eq!(instructions(&draft, first), ["B", "A"]);
        assert_eq!(instructions(&draft, second), ["C", "D"]);
        assert!(draft.move_step(&c, super::StepDirection::Down));
        assert_eq!(instructions(&draft, second), ["D", "C"]);
        assert_eq!(draft.steps_in_process(first).last().unwrap().id, a);
        assert!(
            draft
                .steps_in_process(first)
                .last()
                .unwrap()
                .capture
                .is_some()
        );
        assert_eq!(draft.last_step_number(), 4);
        assert!(draft.is_dirty());
    }

    #[test]
    fn deleting_a_pending_step_does_not_restore_it_or_reuse_its_id_after_reload() {
        let mut draft = Draft::default();
        let first = draft.create_process("First".into(), String::new()).unwrap();
        let second = draft
            .create_process("Second".into(), String::new())
            .unwrap();
        draft
            .append_step_to(first, "g10", "Keep".into(), None, Pairing::Pending)
            .unwrap();
        let deleted = draft
            .append_step_to(
                second,
                "g11",
                "Delete".into(),
                Some(capture()),
                Pairing::Pending,
            )
            .unwrap();
        draft.mark_saved("saved".into());
        assert!(draft.delete_step(&deleted));
        assert!(draft.is_dirty());
        assert!(draft.process(second).is_some());
        assert_eq!(instructions(&draft, first), ["Keep"]);
        assert!(instructions(&draft, second).is_empty());
        assert_eq!(draft.last_step_number(), 11);
        let bytes = draft
            .encode_document(|_| panic!("deleted capture must not be saved"))
            .unwrap();
        let mut draft = Draft::decode_document("saved".into(), &bytes, |_, _, _| {
            panic!("deleted capture must not be loaded")
        })
        .unwrap();
        draft.confirm_step(&deleted);
        assert!(!draft.delete_step(&deleted));
        assert_eq!(draft.steps().len(), 1);
        assert!(!draft.is_dirty());
        assert_eq!(draft.last_step_number(), 11);
        assert!(
            draft
                .add_capture(Some("step-g10"), "g11", capture())
                .is_none()
        );
        assert_eq!(draft.steps().len(), 1);
        assert!(!draft.is_dirty());
        assert_eq!(
            draft
                .add_capture(Some("step-g10"), "g12", capture())
                .as_deref(),
            Some("step-g12")
        );
    }

    #[test]
    fn empty_cards_append_with_fresh_ids_and_can_receive_their_first_capture() {
        let mut draft = Draft::default();
        let first = draft.create_process("First".into(), String::new()).unwrap();
        let second = draft
            .create_process("Second".into(), String::new())
            .unwrap();
        assert_eq!(
            draft.add_empty_step(first, "g1").as_deref(),
            Some("step-g1")
        );
        assert_eq!(
            draft.add_empty_step(second, "g2").as_deref(),
            Some("step-g2")
        );
        assert_eq!(
            draft.add_empty_step(first, "g3").as_deref(),
            Some("step-g3")
        );
        assert!(draft.delete_step("step-g3"));
        let bytes = draft.encode_document(|_| unreachable!()).unwrap();
        let mut draft =
            Draft::decode_document("draft".into(), &bytes, |_, _, _| unreachable!()).unwrap();
        assert_eq!(draft.last_step_number(), 3);
        assert_eq!(draft.add_empty_step(first, "g3"), None);
        assert_eq!(draft.add_empty_step(first, "g04"), None);
        assert_eq!(draft.add_empty_step(second + 1, "g4"), None);
        assert_eq!(draft.encode_document(|_| unreachable!()).unwrap(), bytes);
        assert!(!draft.is_dirty());
        let id = draft.add_empty_step(first, "g4").unwrap();
        assert_eq!(id, "step-g4");
        let mut steps = draft.steps_in_process(first);
        assert_eq!(steps.next().unwrap().id, "step-g1");
        let added = steps.next().unwrap();
        assert_eq!(added.id, id);
        assert!(added.instruction.is_empty() && added.notes.is_empty() && added.capture.is_none());
        assert!(steps.next().is_none());
        drop(steps);
        assert_eq!(draft.steps_in_process(second).next().unwrap().id, "step-g2");
        assert!(draft.replace_capture(&id, capture()));
        assert!(
            draft
                .steps_in_process(first)
                .last()
                .unwrap()
                .capture
                .is_some()
        );
        assert_eq!(draft.last_step_number(), 4);
        assert!(draft.is_dirty());
    }

    #[test]
    fn adding_a_capture_creates_a_user_verified_editable_step_at_the_requested_position() {
        let mut draft = Draft::default();
        let first = draft.add_capture(None, "g1", capture()).unwrap();
        let [process] = draft.processes() else {
            panic!("expected one process")
        };
        assert_eq!(process.title, "");
        assert_eq!(process.description, "");
        let first_process = process.id;
        assert!(draft.edit_process(first_process, "First".into(), String::new()));
        let last = draft.create_process("Last".into(), String::new()).unwrap();
        draft
            .append_step_to(first_process, "g2", "Next".into(), None, Pairing::Pending)
            .unwrap();
        let placed = draft.add_capture(Some(&first), "g3", capture()).unwrap();
        let end = draft.add_capture(None, "g4", capture()).unwrap();
        assert_eq!(
            draft
                .steps_in_process(first_process)
                .map(|step| step.id.as_str())
                .collect::<Vec<_>>(),
            [first.as_str(), placed.as_str(), "step-g2"]
        );
        assert_eq!(draft.steps_in_process(last).next().unwrap().id, end);
        let step = draft.steps_in_process(first_process).nth(1).unwrap();
        assert_eq!(step.pairing, Pairing::UserConfirmed);
        assert_eq!((&*step.instruction, &*step.notes), ("", ""));
        assert_eq!(step.capture.as_ref().unwrap().png, capture().png);
        assert!(draft.edit_step_text(&placed, "Do this".into(), "Note".into()));
        assert_eq!(instructions(&draft, first_process), ["", "Do this", "Next"]);
        assert!(draft.is_dirty());

        draft.mark_saved("saved".into());
        assert!(
            draft
                .add_capture(Some("missing"), "g5", capture())
                .is_none()
        );
        let mut invalid = capture();
        invalid.png.clear();
        assert!(draft.add_capture(None, "g5", invalid).is_none());
        assert_eq!(draft.steps().len(), 4);
        assert_eq!(draft.last_step_number(), 4);
        assert!(!draft.is_dirty());
    }

    #[test]
    fn replacing_a_capture_changes_only_the_target_image_and_verification() {
        for already_captured in [true, false] {
            let mut draft = Draft::default();
            let mut old = capture();
            let crop = Rectangle {
                x: 0.25,
                y: 0.25,
                width: 0.5,
                height: 0.5,
            };
            old.crop = Some(crop);
            old.marks.push(Mark::Rect(crop));
            let untouched = old.png.clone();
            draft.append_step("g1", "Keep".into(), old);
            let id =
                draft.append_pending_step("g2", "Update".into(), already_captured.then(capture));
            if already_captured {
                assert!(
                    draft
                        .annotate_step(&id, Some(crop), vec![Mark::Rect(crop)])
                        .unwrap()
                );
                draft.confirm_step(&id);
            }
            draft.edit_step_text(&id, "Update".into(), "My note".into());
            draft.mark_saved("saved".into());
            let process = draft.steps()[1].process_id;
            let file = format!("capture-{}.png", "a".repeat(64));
            let before = draft.encode_document(|_| file.clone()).unwrap();
            let mut replacement = std::io::Cursor::new(Vec::new());
            image::GrayImage::new(3, 2)
                .write_to(&mut replacement, image::ImageFormat::Png)
                .unwrap();
            let png = replacement.into_inner();
            let image = || Capture {
                png: png.clone(),
                dimensions: [3, 2],
                crop: None,
                marks: vec![],
            };
            assert!(!draft.replace_capture("missing", image()));
            assert!(!draft.replace_capture(
                &id,
                Capture {
                    dimensions: [2, 3],
                    ..image()
                }
            ));
            assert_eq!(draft.encode_document(|_| file.clone()).unwrap(), before);
            assert!(!draft.is_dirty());
            assert_eq!(draft.last_step_number(), 2);

            assert!(draft.replace_capture(&id, image()));
            let [keep, step] = draft.steps() else {
                panic!("expected two steps")
            };
            assert_eq!(keep.capture.as_ref().unwrap().png, untouched);
            assert_eq!(keep.capture.as_ref().unwrap().crop, Some(crop));
            assert_eq!(keep.capture.as_ref().unwrap().marks, vec![Mark::Rect(crop)]);
            assert_eq!(keep.pairing, Pairing::Confirmed);
            assert_eq!(step.id, id);
            assert_eq!(step.process_id, process);
            assert_eq!((&*step.instruction, &*step.notes), ("Update", "My note"));
            assert_eq!(step.pairing, Pairing::UserConfirmed);
            let image = step.capture.as_ref().unwrap();
            assert_eq!(image.png, png);
            assert_eq!(image.dimensions, [3, 2]);
            assert!(image.crop.is_none());
            assert!(image.marks.is_empty());
            assert!(draft.is_dirty());
            assert_eq!(draft.last_step_number(), 2);
            assert_eq!(draft.saved_id(), Some("saved"));
        }
    }

    #[test]
    fn manual_capture_verification_only_changes_eligible_steps_and_dirty_state() {
        let crop = Rectangle {
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        };
        let marks = vec![Mark::Rect(crop)];
        let capture = || Capture {
            png: vec![1, 2, 3],
            dimensions: [4, 8],
            crop: Some(crop),
            marks: marks.clone(),
        };
        let mut draft = Draft::default();
        let pending = draft.append_pending_step("g1", "Inspect".into(), Some(capture()));
        let missing_image = draft.append_pending_step("g2", "No image".into(), None);
        let automatic = draft.append_step("g3", "Already verified".into(), capture());
        let check = |draft: &Draft, state, dirty| {
            assert_eq!(draft.is_dirty(), dirty);
            assert_eq!(draft.saved_id(), Some("saved"));
            assert_eq!(draft.last_step_number(), 3);
            let [step, without_image, matched] = draft.steps() else {
                panic!("expected three steps");
            };
            assert_eq!(step.id, pending);
            assert_eq!(step.instruction, "Inspect");
            assert_eq!(step.pairing, state);
            let image = step.capture.as_ref().unwrap();
            assert_eq!(image.png, [1, 2, 3]);
            assert_eq!(image.dimensions, [4, 8]);
            assert_eq!(image.crop, Some(crop));
            assert_eq!(image.marks, marks);
            assert_eq!(without_image.pairing, Pairing::Pending);
            assert!(without_image.capture.is_none());
            assert_eq!(matched.pairing, Pairing::Confirmed);
        };
        draft.mark_saved("saved".into());
        for id in ["missing", &missing_image, &automatic] {
            assert!(!draft.confirm_capture(id));
            assert!(!draft.remove_capture_confirmation(id));
        }
        assert!(!draft.remove_capture_confirmation(&pending));
        check(&draft, Pairing::Pending, false);

        assert!(draft.confirm_capture(&pending));
        check(&draft, Pairing::UserConfirmed, true);
        draft.mark_saved("saved".into());
        assert!(!draft.confirm_capture(&pending));
        check(&draft, Pairing::UserConfirmed, false);
        assert!(draft.remove_capture_confirmation(&pending));
        check(&draft, Pairing::Pending, true);

        // A later paired action still records automatic confirmation.
        assert!(draft.confirm_capture(&pending));
        draft.mark_saved("saved".into());
        draft.confirm_step(&pending);
        assert!(!draft.remove_capture_confirmation(&pending));
        check(&draft, Pairing::Confirmed, true);
    }

    #[test]
    fn process_creation_at_the_limit_leaves_the_draft_unchanged() {
        let mut draft = Draft::default();
        for index in 1..=1024 {
            assert_eq!(
                draft.create_process(index.to_string(), String::new()),
                Some(index)
            );
        }
        draft.mark_saved("saved".into());
        assert_eq!(
            draft.create_process("Overflow".into(), "Must not be added".into()),
            None
        );
        assert_eq!(draft.processes().len(), 1024);
        assert_eq!(draft.process(1024).unwrap().title, "1024");
        assert_eq!(draft.saved_id(), Some("saved"));
        assert_eq!(draft.last_step_number(), 0);
        assert!(!draft.is_dirty());
    }

    #[test]
    fn loaded_manual_numbers_continue_after_the_maximum_not_the_last_row() {
        let row = |id| {
            serde_json::json!({
                "id":id, "instruction":"", "notes":"", "pairing":"pending"
            })
        };
        let decode = |steps| {
            let doc = serde_json::json!({"version":1,"title":"","intro":"","steps":steps});
            Draft::decode_document(
                "saved".into(),
                &serde_json::to_vec(&doc).unwrap(),
                |_, _, _| panic!("unexpected capture"),
            )
        };
        let mut draft = decode([row("step-g100"), row("step-g3")]).unwrap();
        assert_eq!(draft.last_step_number(), 100);
        assert_eq!(
            draft.append_step(
                "g101",
                "Next".into(),
                Capture {
                    png: vec![],
                    dimensions: [1, 1],
                    crop: None,
                    marks: vec![]
                }
            ),
            "step-g101"
        );
        assert_eq!(draft.last_step_number(), 101);
        assert!(decode([row("step-g1"), row("step-g1")]).is_none());
        assert!(decode([row("step-g18446744073709551615"), row("step-g2")]).is_none());
    }

    #[test]
    fn editing_manual_text_keeps_the_capture_and_ordered_step_ids() {
        // Synthetic 1×1 grayscale/alpha PNG; the model carries the encoded bytes.
        let png = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 255, 31,
            0, 3, 3, 2, 0, 239, 162, 167, 91, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let rectangle = Rectangle {
            x: 0.125,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        };
        let capture = || Capture {
            png: png.to_vec(),
            dimensions: [1, 1],
            crop: None,
            marks: vec![Mark::Rect(rectangle)],
        };

        let mut draft = Draft::default();
        assert!(!draft.is_dirty());
        let first = draft.append_step("g1", "Choose Next.".into(), capture());
        assert!(draft.is_dirty());
        draft.mark_saved("saved".into());
        assert!(!draft.is_dirty());
        assert!(!draft.edit_step_text("missing", "Ignored".into(), String::new()));
        assert!(draft.edit_step_text(&first, "Choose Next.".into(), String::new()));
        draft.confirm_step(&first);
        assert!(!draft.is_dirty());
        draft.edit_title("Account setup".into());
        let process = draft.processes()[0].id;
        assert!(draft.edit_process(
            process,
            "Welcome".into(),
            "Start on the welcome page.".into()
        ));
        assert!(draft.is_dirty());
        draft.mark_saved("saved".into());
        assert!(draft.edit_step_text(
            &first,
            "Select Next.".into(),
            "No changes are saved yet.".into()
        ));
        assert!(draft.is_dirty());
        let second = draft.append_step("g2", "Review the summary.".into(), capture());

        assert_eq!(draft.title(), "Account setup");
        assert_eq!(
            draft.process(process).unwrap().description,
            "Start on the welcome page."
        );
        assert_eq!(first, "step-g1");
        assert_eq!(second, "step-g2");
        let [step, next] = draft.steps() else {
            panic!("expected two ordered steps");
        };
        assert_eq!(step.id, first);
        assert_eq!(step.instruction, "Select Next.");
        assert_eq!(step.notes, "No changes are saved yet.");
        assert_eq!(step.pairing, super::Pairing::Confirmed);
        let capture = step.capture.as_ref().unwrap();
        assert_eq!(capture.png, png);
        assert_eq!(capture.dimensions, [1, 1]);
        assert_eq!(capture.marks, [Mark::Rect(rectangle)]);
        assert_eq!(next.id, second);
        assert_eq!(next.instruction, "Review the summary.");
        assert!(next.notes.is_empty());
    }
}
