use gentle_core::manual::{
    Capture, LabelText, MAX_MARKS, Mark,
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
    Done,
}

const MARKS_CHANGED: &str = "The marks changed. Select a mark again.";
const INVALID_EDIT: &str = "Could not apply the image edit.";
const MAXIMUM_MARKS: &str = "A capture can have at most 16 marks.";
const INVALID_LABEL: &str = "Use up to 40 characters on one line.";

impl ManualEditor {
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
        if matches!(action, Action::Done) {
            self.image_edit = None;
            cx.notify();
            return;
        }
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
            Action::Open | Action::Done => unreachable!(),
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
                if let Some(index) = edit.selected.take() {
                    next.marks.remove(index);
                }
            }
            Action::Undo | Action::Redo => {
                edit.gesture = None;
                let snapshot = if matches!(action, Action::Undo) {
                    edit.history.undo(current.clone())
                } else {
                    edit.history.redo(current.clone())
                };
                let Some(snapshot) = snapshot else { return };
                next = snapshot;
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
                let text = label.input.read(cx).value().trim().to_owned();
                if !text.is_empty() {
                    let Some(text) = LabelText::new(&text) else {
                        edit.error = Some(INVALID_LABEL);
                        cx.notify();
                        return;
                    };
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
                    if !matches!(action, Action::Undo | Action::Redo) {
                        edit.history.record(current);
                    }
                    edit.annotation = next;
                }
                _ => {
                    edit.selected = None;
                    edit.error = Some(INVALID_EDIT);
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
        cx: &Context<Self>,
    ) -> Div {
        let generation = self.generation;
        let button = |key: &str, label, action: Action, selected| {
            let id = format!("manual-image-{key}");
            let step = step.to_owned();
            Button::new(SharedString::from(id.clone()))
                .debug_selector(|| id)
                .ghost()
                .xsmall()
                .selected(selected)
                .label(t(label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.image_action(&step, generation, Action::CommitText, window, cx);
                    this.image_action(&step, generation, action, window, cx);
                }))
        };
        let Some(edit) = self.image_edit.as_ref().filter(|edit| edit.step == step) else {
            return div().child(button(
                &format!("edit-{step}"),
                "Edit image",
                Action::Open,
                false,
            ));
        };
        let current = Annotation::from(capture);
        let fresh = current == edit.annotation;
        let visible = edit.gesture.as_ref().filter(|_| fresh).map_or_else(
            || current.clone(),
            |g| g.drag.apply(&current, g.from, g.to, g.size),
        );
        let selected = edit.selected.filter(|_| fresh);
        let tools = [
            ("select", "Select", Tool::Select),
            ("rectangle", "Rectangle", Tool::Rectangle),
            ("arrow", "Arrow", Tool::Arrow),
            ("number", "Number", Tool::Number),
            ("text", "Text", Tool::Text),
            ("crop", "Crop", Tool::Crop),
        ];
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
                        .flex_wrap()
                        .gap_1()
                        .children(tools.map(|(key, label, tool)| {
                            button(key, label, Action::Tool(tool), edit.tool == tool)
                        }))
                        .when(capture.crop.is_some(), |row| {
                            row.child(button("clear", "Clear crop", Action::Clear, false))
                        })
                        .child(button("done", "Done", Action::Done, false)),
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
                .child(canvas)
                .child(
                    div()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(t("Result preview")),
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
