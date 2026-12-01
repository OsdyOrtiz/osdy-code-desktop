use gentle_core::manual::{Capture, Mark, Rectangle};

use super::*;

pub(super) struct ImageEdit {
    pub(super) step: String,
    gesture: Option<(Tool, Option<[f64; 2]>)>,
    error: Option<&'static str>,
}

#[derive(Clone)]
enum Tool {
    Crop,
    Rectangle,
    Arrow,
    Redraw(usize, Rc<[Mark]>),
}

impl Tool {
    fn is_arrow(&self) -> bool {
        matches!(self, Self::Arrow)
            || matches!(self, Self::Redraw(index, marks) if matches!(marks[*index], Mark::Arrow { .. }))
    }

    fn prompt(&self, has_first: bool) -> &'static str {
        match (self.is_arrow(), has_first) {
            (true, false) => "Click the arrow tail.",
            (true, true) => "Click the arrow tip.",
            (false, false) => "Click the first corner.",
            (false, true) => "Click the opposite corner.",
        }
    }
}

#[derive(Clone)]
enum Action {
    Open,
    Start(Tool),
    Point([f64; 2]),
    Clear,
    Remove(usize, Rc<[Mark]>),
    Cancel,
    Done,
}

const MARKS_CHANGED: &str = "The marks changed. Select a mark again.";
const INVALID_SHAPE: &str = "Choose two distinct points that make a non-empty shape.";

impl ManualEditor {
    fn image_action(
        &mut self,
        step: &str,
        generation: u64,
        action: Action,
        cx: &mut Context<Self>,
    ) {
        let Some(browser) = self.browser.upgrade() else {
            return;
        };
        if self.drafts.is_some() || generation != browser.read(cx).manual_generation() {
            return;
        }
        if matches!(action, Action::Open) {
            self.image_edit = Some(ImageEdit {
                step: step.into(),
                gesture: None,
                error: None,
            });
            cx.notify();
            return;
        }
        let Some(edit) = self.image_edit.as_mut().filter(|edit| edit.step == step) else {
            return;
        };
        edit.error = None;
        match action {
            Action::Open => unreachable!(),
            Action::Done => self.image_edit = None,
            Action::Start(tool) => edit.gesture = Some((tool, None)),
            Action::Cancel => edit.gesture = None,
            action => {
                let draft = browser.read(cx).manual_draft();
                let Some(capture) = draft
                    .steps()
                    .iter()
                    .find(|entry| entry.id == step)
                    .and_then(|entry| entry.capture.as_ref())
                else {
                    return;
                };
                let (mut crop, mut marks) = (capture.crop, capture.marks.clone());
                match action {
                    Action::Clear => crop = None,
                    Action::Remove(index, expected) => {
                        if marks != expected.as_ref() {
                            edit.error = Some(MARKS_CHANGED);
                            edit.gesture = None;
                            cx.notify();
                            return;
                        }
                        marks.remove(index);
                    }
                    Action::Point(to) => {
                        let Some((tool, first)) = &mut edit.gesture else {
                            return;
                        };
                        let Some(from) = *first else {
                            *first = Some(to);
                            cx.notify();
                            return;
                        };
                        let rect = Rectangle {
                            x: from[0].min(to[0]),
                            y: from[1].min(to[1]),
                            width: (from[0] - to[0]).abs(),
                            height: (from[1] - to[1]).abs(),
                        };
                        let arrow = tool.is_arrow();
                        if if arrow { from == to } else { !rect.in_bounds() } {
                            edit.error = Some(INVALID_SHAPE);
                            cx.notify();
                            return;
                        }
                        let mark = if arrow {
                            Mark::Arrow { from, to }
                        } else {
                            Mark::Rect(rect)
                        };
                        match tool {
                            Tool::Crop => crop = Some(rect),
                            Tool::Redraw(index, expected) if marks == expected.as_ref() => {
                                marks[*index] = mark
                            }
                            Tool::Redraw(..) => {
                                edit.error = Some(MARKS_CHANGED);
                                edit.gesture = None;
                                cx.notify();
                                return;
                            }
                            _ => marks.push(mark),
                        }
                    }
                    _ => unreachable!(),
                }
                edit.gesture = None;
                if (capture.crop, &capture.marks) != (crop, &marks) {
                    edit.error = browser.update(cx, |browser, cx| {
                        match browser.manual_draft_mut().annotate_step(step, crop, marks) {
                            Ok(true) => {
                                cx.notify();
                                None
                            }
                            Ok(false) => None,
                            Err(_) => Some("Could not apply the image edit."),
                        }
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
        cx: &Context<Self>,
    ) -> Div {
        let generation = self.generation;
        let button = |key: &str, label, action: Action| {
            let id = format!("manual-image-{key}");
            let step = step.to_owned();
            Button::new(SharedString::from(id.clone()))
                .debug_selector(|| id)
                .ghost()
                .xsmall()
                .label(t(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.image_action(&step, generation, action.clone(), cx)
                }))
        };
        let Some(edit) = self.image_edit.as_ref().filter(|edit| edit.step == step) else {
            return div().child(button(&format!("edit-{step}"), "Edit image", Action::Open));
        };
        let (prompt, first) = edit
            .gesture
            .as_ref()
            .map_or(("Choose a crop or mark to edit.", None), |(tool, first)| {
                (tool.prompt(first.is_some()), *first)
            });
        let marks: Rc<[Mark]> = capture.marks.clone().into();
        let step_id = step.to_owned();
        let has_crop = capture.crop.is_some();
        let crop_label = if has_crop { "Redo crop" } else { "Set crop" };
        let tools = [
            (
                "add-rectangle",
                "Add rectangle",
                Action::Start(Tool::Rectangle),
            ),
            ("add-arrow", "Add arrow", Action::Start(Tool::Arrow)),
            ("done", "Done", Action::Done),
        ];
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(button("crop", crop_label, Action::Start(Tool::Crop)))
                    .when(has_crop, |row| {
                        row.child(button("clear", "Clear crop", Action::Clear))
                    })
                    .children(
                        tools
                            .into_iter()
                            .map(|(key, label, action)| button(key, label, action)),
                    ),
            )
            .children(marks.iter().enumerate().map(|(index, mark)| {
                let kind = t(match mark {
                    Mark::Rect(_) => "Rectangle",
                    Mark::Arrow { .. } => "Arrow",
                });
                let redraw = Action::Start(Tool::Redraw(index, marks.clone()));
                let remove = Action::Remove(index, marks.clone());
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .text_xs()
                    .child(format!("{} · {kind}", index + 1))
                    .child(button(&format!("redraw-{index}"), "Redraw", redraw))
                    .child(button(&format!("remove-{index}"), "Remove", remove))
            }))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(div().debug_selector(|| t(prompt).into()).child(t(prompt)))
                    .when(edit.gesture.is_some(), |row| {
                        row.child(button("cancel", "Cancel", Action::Cancel))
                    }),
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
            .child(preview::original(
                capture,
                image,
                first,
                cx.listener(move |this, point, _, cx| {
                    this.image_action(&step_id, generation, Action::Point(*point), cx);
                }),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(t("Result preview")),
            )
    }
}
