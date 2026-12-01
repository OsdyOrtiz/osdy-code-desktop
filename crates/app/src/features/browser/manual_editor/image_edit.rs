use gentle_core::manual::{
    ANNOTATION_DOCUMENT_TOO_LARGE, Capture, LabelText, MAX_MARKS, Mark,
    edit::{self, Annotation, Drag, History},
    preview::Point as UnitPoint,
};

use gpui_kit::component::Selectable as _;

use super::*;

pub(super) struct ImageEdit {
    pub(super) step: String,
    focus: FocusHandle,
    tool: Tool,
    selected: Option<usize>,
    annotation: Annotation,
    history: History,
    gesture: Option<Gesture>,
    label: Option<TextEdit>,
    error: Option<&'static str>,
}

struct Gesture {
    drag: Drag,
    from: UnitPoint,
    to: UnitPoint,
    size: UnitPoint,
}

struct TextEdit {
    at: UnitPoint,
    index: Option<usize>,
    input: Entity<InputState>,
    _subscription: Subscription,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Select,
    Rectangle,
    Arrow,
    Number,
    Text,
    Crop,
}

#[derive(Clone, Copy)]
enum Action {
    Open,
    Tool(Tool),
    Press(UnitPoint, UnitPoint, usize),
    Release(UnitPoint),
    Delete,
    Undo,
    Redo,
    Clear,
    CommitText,
    Cancel,
}

const MARKS_CHANGED: &str = "The marks changed. Select a mark again.";
const INVALID_EDIT: &str = "Could not apply the image edit.";
const MAXIMUM_MARKS: &str = "A capture can have at most 16 marks.";
const INVALID_LABEL: &str = "Use up to 40 characters on one line.";

impl ManualEditor {
    pub(super) fn start_image_edit(
        &mut self,
        step: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.image_action(step, self.generation, Action::Open, window, cx);
    }

    pub(super) fn finish_image_edit(
        &mut self,
        step: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.image_action(step, self.generation, Action::CommitText, window, cx);
        self.image_edit = None;
    }

    pub(super) fn cancel_image_gesture(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = &self.image_edit else {
            return false;
        };
        if edit.gesture.is_none() && edit.label.is_none() {
            return false;
        }
        let step = edit.step.clone();
        self.image_action(&step, self.generation, Action::Cancel, window, cx);
        true
    }

    fn image_action(
        &mut self,
        step: &str,
        generation: u64,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(browser) = self.browser.upgrade() else {
            return;
        };
        if self.drafts.is_some() || generation != browser.read(cx).manual_generation() {
            return;
        }
        let Some(capture) = browser
            .read(cx)
            .manual_draft()
            .steps()
            .iter()
            .find(|entry| entry.id == step)
            .and_then(|entry| entry.capture.as_ref())
        else {
            return;
        };
        let current = Annotation::from(capture);
        if matches!(action, Action::Open) {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            self.image_edit = Some(ImageEdit {
                step: step.into(),
                focus,
                tool: Tool::Select,
                selected: None,
                annotation: current,
                history: History::default(),
                gesture: None,
                label: None,
                error: None,
            });
            cx.notify();
            return;
        }
        let Some(edit) = self.image_edit.as_mut().filter(|edit| edit.step == step) else {
            return;
        };
        if edit.annotation != current {
            edit.annotation = current.clone();
            edit.selected = None;
            edit.history = History::default();
            let gesturing = edit.gesture.take().is_some();
            let typing = edit.label.take().is_some();
            if gesturing || typing || matches!(action, Action::Undo | Action::Redo | Action::Delete)
            {
                edit.error = Some(MARKS_CHANGED);
                cx.notify();
                return;
            }
        }
        edit.error = None;
        let mut next = current.clone();
        match action {
            Action::Open => unreachable!(),
            Action::Tool(tool) => {
                edit.tool = tool;
                edit.gesture = None;
                window.focus(&edit.focus, cx);
            }
            Action::Cancel => {
                edit.gesture = None;
                edit.label = None;
                window.focus(&edit.focus, cx);
            }
            Action::Clear => {
                edit.gesture = None;
                next.crop = None;
                window.focus(&edit.focus, cx);
            }
            Action::Delete => {
                edit.gesture = None;
                window.focus(&edit.focus, cx);
                if let Some(index) = edit.selected.take() {
                    next.marks.remove(index);
                }
            }
            Action::Undo | Action::Redo => {
                edit.gesture = None;
                window.focus(&edit.focus, cx);
                let snapshot = if matches!(action, Action::Undo) {
                    edit.history.undo_target()
                } else {
                    edit.history.redo_target()
                };
                let Some(snapshot) = snapshot else { return };
                next = snapshot.clone();
                edit.selected = None;
            }
            Action::Press(at, size, clicks) => {
                if edit.label.is_some() {
                    window.focus(&edit.focus, cx); // Blur commits the label before another gesture.
                    return;
                }
                edit.gesture = None;
                window.focus(&edit.focus, cx);
                let drag = match edit.tool {
                    Tool::Select => {
                        let handle = edit.selected.and_then(|index| {
                            edit::hit_handle(&edit::mark_handles(&current.marks[index]), at, size)
                                .map(|handle| Drag::Resize(index, handle))
                        });
                        if let Some(handle) = handle {
                            Some(handle)
                        } else {
                            edit.selected = edit::hit_mark(&current.marks, at, size);
                            if clicks >= 2
                                && let Some(index) = edit.selected
                                && let Mark::Text { at, text } = &current.marks[index]
                            {
                                edit.start_label(
                                    *at,
                                    Some(index),
                                    text.as_str().to_owned(),
                                    generation,
                                    window,
                                    cx,
                                );
                                None
                            } else {
                                edit.selected.map(Drag::Move)
                            }
                        }
                    }
                    Tool::Crop => {
                        edit.selected = None;
                        Some(
                            current
                                .crop
                                .and_then(|rect| {
                                    edit::hit_handle(&edit::rect_handles(rect), at, size)
                                })
                                .map_or(Drag::Crop, Drag::ResizeCrop),
                        )
                    }
                    _ if current.marks.len() == MAX_MARKS => {
                        edit.error = Some(MAXIMUM_MARKS);
                        None
                    }
                    Tool::Rectangle => Some(Drag::Rectangle),
                    Tool::Arrow => Some(Drag::Arrow),
                    Tool::Number => {
                        if let Some(number) = current.next_number() {
                            edit.selected = Some(next.marks.len());
                            next.marks.push(Mark::Number { at, number });
                        } else {
                            edit.error = Some(INVALID_EDIT);
                        }
                        None
                    }
                    Tool::Text => {
                        edit.selected = None;
                        edit.start_label(at, None, String::new(), generation, window, cx);
                        None
                    }
                };
                edit.gesture = drag.map(|drag| Gesture {
                    drag,
                    from: at,
                    to: at,
                    size,
                });
            }
            Action::Release(to) => {
                let Some(gesture) = edit.gesture.take() else {
                    return;
                };
                next = gesture.drag.apply(&current, gesture.from, to, gesture.size);
                if next.marks.len() > current.marks.len() {
                    edit.selected = Some(next.marks.len() - 1);
                }
            }
            Action::CommitText => {
                let Some(label) = edit.label.take() else {
                    return;
                };
                if label.input.focus_handle(cx).is_focused(window) {
                    window.focus(&edit.focus, cx);
                }
                let raw = label.input.read(cx).value();
                let text = match LabelText::new(&raw) {
                    Some(valid) => LabelText::new(valid.as_str().trim()),
                    None if LabelText::is_single_line(&raw) && raw.trim().is_empty() => None,
                    None => {
                        edit.error = Some(INVALID_LABEL);
                        cx.notify();
                        return;
                    }
                };
                if let Some(text) = text {
                    let mark = Mark::Text { at: label.at, text };
                    if let Some(index) = label.index {
                        next.marks[index] = mark;
                    } else {
                        edit.selected = Some(next.marks.len());
                        next.marks.push(mark);
                    }
                }
            }
        }
        if next != current {
            match browser.update(cx, |browser, cx| {
                let applied =
                    browser
                        .manual_draft_mut()
                        .annotate_step(step, next.crop, next.marks.clone());
                if applied == Ok(true) {
                    cx.notify();
                }
                applied
            }) {
                Ok(true) => {
                    match action {
                        Action::Undo => {
                            edit.history.undo(current);
                        }
                        Action::Redo => {
                            edit.history.redo(current);
                        }
                        _ => edit.history.record(current),
                    }
                    edit.annotation = next;
                }
                result => {
                    edit.selected = None;
                    edit.error = Some(if result == Err(ANNOTATION_DOCUMENT_TOO_LARGE) {
                        ANNOTATION_DOCUMENT_TOO_LARGE
                    } else {
                        INVALID_EDIT
                    });
                }
            }
        }
        cx.notify();
    }

    pub(super) fn image_controls(
        &self,
        step: &str,
        capture: &Capture,
        image: &Arc<RenderImage>,
        details: Div,
        result: Div,
        cx: &Context<Self>,
    ) -> Div {
        let generation = self.generation;
        let button = |key: &str, label, icon, action: Action, selected, hint, disabled| {
            let id = format!("manual-image-{key}");
            let step = step.to_owned();
            ui::click_through(
                Button::new(SharedString::from(id.clone()))
                    .debug_selector(|| id)
                    .secondary()
                    .xsmall()
                    .icon(Icon::new(icon))
                    .when(selected, |button| {
                        button.outline().selected(true).text_color(ui::accent())
                    })
                    .label(t(label))
                    .disabled(disabled)
                    .when_some(hint, |button, hint| button.tooltip(t(hint))),
                !disabled,
                cx.listener(move |this, _, window, cx| {
                    this.image_action(&step, generation, Action::CommitText, window, cx);
                    this.image_action(&step, generation, action, window, cx);
                }),
            )
        };
        let Some(edit) = self.image_edit.as_ref().filter(|edit| edit.step == step) else {
            return div().child(details).child(result);
        };
        let current = Annotation::from(capture);
        let fresh = current == edit.annotation;
        let visible = edit.gesture.as_ref().filter(|_| fresh).map_or_else(
            || current.clone(),
            |g| g.drag.apply(&current, g.from, g.to, g.size),
        );
        let selected = edit.selected.filter(|_| fresh);
        let tools = [
            (
                "select",
                "Select",
                IconName::MousePointer2,
                Tool::Select,
                "Drag a mark to move it, or drag a handle to adjust it. Double-click a text mark to edit it.",
            ),
            (
                "rectangle",
                "Rectangle",
                IconName::Square,
                Tool::Rectangle,
                "Drag from one corner to the opposite corner to frame an area.",
            ),
            (
                "arrow",
                "Arrow",
                IconName::ArrowUpRight,
                Tool::Arrow,
                "Drag from the tail to the point the arrow should indicate.",
            ),
            (
                "number",
                "Number",
                IconName::Hash,
                Tool::Number,
                "Click the image to place the next number.",
            ),
            (
                "text",
                "Text",
                IconName::Type,
                Tool::Text,
                "Click the image, type a label (up to 40 characters), and press Enter.",
            ),
            (
                "crop",
                "Crop",
                IconName::SquareDashed,
                Tool::Crop,
                "Drag around the area to keep, or adjust the handles. Cropping keeps the original image intact.",
            ),
        ];
        let (active, active_label, _, _, hint) = tools
            .iter()
            .find(|(_, _, _, tool, _)| *tool == edit.tool)
            .copied()
            .expect("each tool has a hint");
        let focus = edit.focus.clone();
        let canvas_step = step.to_owned();
        let key_step = step.to_owned();
        let entity = cx.entity();
        let label = edit
            .label
            .as_ref()
            .map(|label| (label.at, label.input.clone()));
        let canvas = preview::original(
            capture.dimensions,
            image,
            preview::EditSurface {
                annotation: visible,
                overlay: preview::Overlay {
                    selected,
                    cropping: edit.tool == Tool::Crop,
                },
                gesturing: edit.gesture.is_some(),
                drawing: edit.tool != Tool::Select,
                label,
            },
            move |event, position, dimensions, window, cx| {
                entity.update(cx, |this, cx| match event {
                    preview::Pointer::Press(clicks) => this.image_action(
                        &canvas_step,
                        generation,
                        Action::Press(position, dimensions, clicks),
                        window,
                        cx,
                    ),
                    preview::Pointer::Release => this.image_action(
                        &canvas_step,
                        generation,
                        Action::Release(position),
                        window,
                        cx,
                    ),
                    preview::Pointer::Move => {
                        if let Some(gesture) = this
                            .image_edit
                            .as_mut()
                            .filter(|e| e.step == canvas_step && this.generation == generation)
                            .and_then(|e| e.gesture.as_mut())
                        {
                            gesture.to = position;
                            cx.notify();
                        }
                    }
                });
            },
        );
        div().child(
            v_flex()
                .id("manual-image-editor")
                .gap_1()
                .track_focus(&focus)
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    let Some(edit) = &this.image_edit else { return };
                    let ks = &event.keystroke;
                    let action =
                        if ks.key == "escape" && (edit.gesture.is_some() || edit.label.is_some()) {
                            Action::Cancel
                        } else if edit.label.is_some() || !edit.focus.is_focused(window) {
                            return;
                        } else if ks.key == "z"
                            && if cfg!(target_os = "macos") {
                                ks.modifiers.platform
                            } else {
                                ks.modifiers.control
                            }
                        {
                            if ks.modifiers.shift {
                                Action::Redo
                            } else {
                                Action::Undo
                            }
                        } else if !ks.modifiers.platform
                            && !ks.modifiers.control
                            && !ks.modifiers.alt
                            && matches!(ks.key.as_str(), "delete" | "backspace")
                        {
                            Action::Delete
                        } else {
                            return;
                        };
                    cx.stop_propagation();
                    window.prevent_default();
                    this.image_action(&key_step, generation, action, window, cx);
                }))
                .child(
                    h_flex()
                        .items_start()
                        .flex_wrap()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_basis(rems(18.))
                                .min_w_0()
                                .gap_3()
                                .child(
                                    ui::card()
                                        .border_0()
                                        .p_3()
                                        .gap_2()
                                        .child(ui::section_label(t("Tools")))
                                        .child(h_flex().flex_wrap().gap_2().children(tools.map(
                                            |(key, label, icon, tool, hint)| {
                                                button(
                                                    key,
                                                    label,
                                                    icon,
                                                    Action::Tool(tool),
                                                    edit.tool == tool,
                                                    Some(hint),
                                                    false,
                                                )
                                            },
                                        )))
                                        .child(
                                            v_flex()
                                                .gap_1()
                                                .debug_selector(|| {
                                                    format!("manual-image-hint-{active}")
                                                })
                                                .child(ui::section_label(format!(
                                                    "{} · {}",
                                                    t("Active tool"),
                                                    t(active_label)
                                                )))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(ui::muted())
                                                        .child(t(hint)),
                                                ),
                                        ),
                                )
                                .child(
                                    ui::card()
                                        .border_0()
                                        .p_3()
                                        .gap_2()
                                        .child(ui::section_label(t("Actions")))
                                        .child(
                                            h_flex()
                                                .flex_wrap()
                                                .gap_2()
                                                .child(button(
                                                    "undo",
                                                    "Undo",
                                                    IconName::Undo2,
                                                    Action::Undo,
                                                    false,
                                                    None,
                                                    !fresh || edit.history.undo_target().is_none(),
                                                ))
                                                .child(button(
                                                    "redo",
                                                    "Redo",
                                                    IconName::Redo2,
                                                    Action::Redo,
                                                    false,
                                                    None,
                                                    !fresh || edit.history.redo_target().is_none(),
                                                ))
                                                .child(button(
                                                    "delete-mark",
                                                    "Delete mark",
                                                    IconName::Trash,
                                                    Action::Delete,
                                                    false,
                                                    None,
                                                    selected.is_none(),
                                                ))
                                                .when(
                                                    edit.tool == Tool::Crop
                                                        || capture.crop.is_some(),
                                                    |row| {
                                                        row.child(button(
                                                            "clear",
                                                            "Clear crop",
                                                            IconName::X,
                                                            Action::Clear,
                                                            false,
                                                            None,
                                                            capture.crop.is_none(),
                                                        ))
                                                    },
                                                ),
                                        ),
                                )
                                .when_some(edit.error, |body, error| {
                                    body.child(
                                        div()
                                            .debug_selector(|| t(error).into())
                                            .text_xs()
                                            .text_color(ui::danger())
                                            .child(t(error)),
                                    )
                                })
                                .child(details),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .flex_basis(rems(23.))
                                .min_w_0()
                                .gap_3()
                                .child(
                                    ui::card()
                                        .border_0()
                                        .p_3()
                                        .gap_2()
                                        .child(ui::section_label(t("Original image")))
                                        .child(
                                            div()
                                                .rounded_lg()
                                                .bg(ui::well())
                                                .overflow_hidden()
                                                .child(canvas),
                                        ),
                                )
                                .child(result),
                        ),
                ),
        )
    }
}

impl ImageEdit {
    fn start_label(
        &mut self,
        at: UnitPoint,
        index: Option<usize>,
        text: String,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<ManualEditor>,
    ) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("Label text"))
                .default_value(text)
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        window.prevent_default();
        let step = self.step.clone();
        let subscription = cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.image_action(&step, generation, Action::CommitText, window, cx);
            }
        });
        self.label = Some(TextEdit {
            at,
            index,
            input,
            _subscription: subscription,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, BrowserView, Capture, INVALID_LABEL, LabelText, ManualEditor, Mark};
    use gentle_core::manual::MAX_DOCUMENT;
    use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};

    #[gpui::test]
    fn manual_editor_rejects_invalid_labels_without_changing_annotation_or_history(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let mut browser = None;
        let (editor, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| BrowserView::new(std::env::temp_dir(), window, cx));
            let editor = ManualEditor::new(&view, window, cx).embedded();
            browser = Some(view);
            editor
        });
        let browser = browser.unwrap();
        let at = [0.5, 0.5];
        let mark = |text| Mark::Text {
            at,
            text: LabelText::new(text).unwrap(),
        };
        let step = browser.update(cx, |view, cx| {
            let mut png = std::io::Cursor::new(Vec::new());
            image::GrayImage::new(1, 1)
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            let draft = view.manual_draft_mut();
            let step = draft.append_step(
                "g1",
                "Click".into(),
                Capture {
                    png: png.into_inner(),
                    dimensions: [1, 1],
                    crop: None,
                    marks: vec![mark("a")],
                },
            );
            let empty = draft
                .encode_document(|_| format!("capture-{}.png", "a".repeat(64)))
                .unwrap();
            draft.edit_title("x".repeat(MAX_DOCUMENT - empty.len() - 4));
            cx.notify();
            step
        });
        // Let the editor cache the new step before opening its image tools.
        cx.run_until_parked();
        let act = |cx: &mut VisualTestContext, action| {
            editor.update_in(cx, |editor, window, cx| {
                editor.image_action(&step, 0, action, window, cx);
            });
        };
        let label = |cx: &mut VisualTestContext, raw: &str| {
            editor.update_in(cx, |editor, window, cx| {
                editor.image_edit.as_mut().unwrap().start_label(
                    at,
                    Some(0),
                    raw.into(),
                    0,
                    window,
                    cx,
                );
                let input = &editor
                    .image_edit
                    .as_ref()
                    .unwrap()
                    .label
                    .as_ref()
                    .unwrap()
                    .input;
                assert_eq!(input.read(cx).value().as_str(), raw);
                editor.image_action(&step, 0, Action::CommitText, window, cx);
            });
        };
        let check = |cx: &VisualTestContext, text, dirty, error| {
            editor.read_with(cx, |editor, _| {
                assert_eq!(editor.image_edit.as_ref().unwrap().error, error);
            });
            browser.read_with(cx, |view, _| {
                let draft = view.manual_draft();
                assert_eq!(draft.is_dirty(), dirty);
                assert_eq!(
                    draft.steps()[0].capture.as_ref().unwrap().marks,
                    [mark(text)]
                );
            });
        };
        act(cx, Action::Open);
        label(cx, "b");
        label(cx, "c");
        act(cx, Action::Undo);
        browser.update(cx, |view, _| {
            view.manual_draft_mut().mark_saved("saved".into())
        });
        check(cx, "b", false, None);
        label(cx, &"x".repeat(40));
        check(
            cx,
            "b",
            false,
            Some("This edit would exceed the manual draft size limit."),
        );
        // Use tabs for edge controls: InputState drops CR before exposing its value.
        for invalid in ["\tlabel", "label\t", "l\u{2028}b", "l\u{2029}b"] {
            label(cx, invalid);
            check(cx, "b", false, Some(INVALID_LABEL));
        }
        act(cx, Action::Redo);
        check(cx, "c", true, None);
        act(cx, Action::Undo);
        act(cx, Action::Undo);
        check(cx, "a", true, None);
        label(cx, " ok ");
        check(cx, "ok", true, None);
    }
}
