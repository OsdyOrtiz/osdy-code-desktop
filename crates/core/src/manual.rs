//! Manual draft owned by one browser tab.

mod document;
pub use document::MAX_DOCUMENT;

#[derive(Default)]
pub struct Draft {
    title: String,
    intro: String,
    steps: Vec<Step>,
    last_step_number: u64,
    saved_id: Option<String>,
    dirty: bool,
}

impl Draft {
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn intro(&self) -> &str {
        &self.intro
    }

    pub fn edit_manual_text(&mut self, title: String, intro: String) {
        self.dirty |= self.title != title || self.intro != intro;
        self.title = title;
        self.intro = intro;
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

    pub fn append_step(&mut self, instruction: String, capture: Capture) -> String {
        let id = format!("step-{}", self.last_step_number + 1);
        self.append(id, instruction, Some(capture), Pairing::Confirmed)
    }

    pub fn append_pending_step(
        &mut self,
        key: &str,
        instruction: String,
        capture: Option<Capture>,
    ) -> String {
        self.append(
            format!("step-{key}"),
            instruction,
            capture,
            Pairing::Pending,
        )
    }

    fn append(
        &mut self,
        id: String,
        instruction: String,
        capture: Option<Capture>,
        pairing: Pairing,
    ) -> String {
        self.last_step_number += 1;
        self.dirty = true;
        self.steps.push(Step {
            id: id.clone(),
            instruction,
            notes: String::new(),
            capture,
            pairing,
        });
        id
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

pub struct Step {
    pub id: String,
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
}

pub struct Capture {
    pub png: Vec<u8>,
    pub dimensions: [u32; 2],
    /// Marks are stored separately; the PNG itself is not annotated.
    pub marks: Vec<Rectangle>,
}

/// Coordinates and extents as fractions of the image width or height.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Rectangle {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[cfg(test)]
mod tests {
    use super::{Capture, Draft, Rectangle};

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
        let mut draft = decode([row("step-g100"), row("step-3")]).unwrap();
        assert_eq!(draft.last_step_number(), 100);
        assert_eq!(
            draft.append_step(
                "Next".into(),
                Capture {
                    png: vec![],
                    dimensions: [1, 1],
                    marks: vec![]
                }
            ),
            "step-101"
        );
        assert!(decode([row("step-1"), row("step-1")]).is_none());
        assert!(decode([row("step-18446744073709551615"), row("step-2")]).is_none());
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
            marks: vec![rectangle],
        };

        let mut draft = Draft::default();
        assert!(!draft.is_dirty());
        let first = draft.append_step("Choose Next.".into(), capture());
        assert!(draft.is_dirty());
        draft.mark_saved("saved".into());
        assert!(!draft.is_dirty());
        assert!(!draft.edit_step_text("missing", "Ignored".into(), String::new()));
        assert!(draft.edit_step_text(&first, "Choose Next.".into(), String::new()));
        draft.confirm_step(&first);
        assert!(!draft.is_dirty());
        draft.edit_manual_text("Account setup".into(), "Start on the welcome page.".into());
        assert!(draft.is_dirty());
        draft.mark_saved("saved".into());
        assert!(draft.edit_step_text(
            &first,
            "Select Next.".into(),
            "No changes are saved yet.".into()
        ));
        assert!(draft.is_dirty());
        let second = draft.append_step("Review the summary.".into(), capture());

        assert_eq!(draft.title(), "Account setup");
        assert_eq!(draft.intro(), "Start on the welcome page.");
        assert_eq!(first, "step-1");
        assert_eq!(second, "step-2");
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
        assert_eq!(capture.marks, [rectangle]);
        assert_eq!(next.id, second);
        assert_eq!(next.instruction, "Review the summary.");
        assert!(next.notes.is_empty());
    }
}
