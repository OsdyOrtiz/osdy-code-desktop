//! Manual draft owned by one browser tab.

mod document;
pub mod docx;
pub mod export;
pub mod pdf;
pub mod preview;
pub use document::MAX_DOCUMENT;

const MAX_PROCESSES: usize = 1024;
const MAX_MARKS: usize = 16;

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
        let Some(capture) = self
            .steps
            .iter_mut()
            .find(|step| step.id == id)
            .and_then(|step| step.capture.as_mut())
        else {
            return Ok(false);
        };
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
    Arrow { from: [f64; 2], to: [f64; 2] },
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
    if !marks.iter().all(|mark| match *mark {
        Mark::Rect(rect) => rect.in_bounds(),
        Mark::Arrow { from, to } => from != to && from.into_iter().chain(to).all(unit),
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
