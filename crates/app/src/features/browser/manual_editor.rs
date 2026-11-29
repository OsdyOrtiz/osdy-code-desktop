//! Entry screen for the manual draft owned by a browser tab.

mod store;

use gentle_core::manual::{Draft, Pairing};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::BrowserView;
use crate::shared::{i18n::t, ui};

pub(in crate::features) enum ManualEditorEvent {
    Close,
}

pub(in crate::features) struct ManualEditor {
    browser: WeakEntity<BrowserView>,
    focus: FocusHandle,
    title: Entity<InputState>,
    intro: Entity<TextareaState>,
    steps: Vec<StepInputs>,
    save_failed: bool,
    _subscriptions: [Subscription; 3],
}

struct StepInputs {
    instruction: Entity<TextareaState>,
    notes: Entity<TextareaState>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ManualEditorEvent> for ManualEditor {}

impl ManualEditor {
    pub(in crate::features) fn new(
        browser: &Entity<BrowserView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = browser.read(cx).manual_draft();
        let (title, intro) = (draft.title().to_owned(), draft.intro().to_owned());
        let title = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let intro = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 4)
                .default_value(intro)
        });
        let subscriptions = [
            cx.observe(browser, |_, _, cx| cx.notify()),
            cx.subscribe(&title, |this, _, event, cx| this.edit_header(event, cx)),
            cx.subscribe(&intro, |this, _, event, cx| this.edit_header(event, cx)),
        ];
        Self {
            browser: browser.downgrade(),
            focus: cx.focus_handle(),
            title,
            intro,
            steps: Vec::new(),
            save_failed: false,
            _subscriptions: subscriptions,
        }
    }

    fn edit_header(&self, event: &InputEvent, cx: &mut Context<Self>) {
        if let InputEvent::Change = event {
            let title = self.title.read(cx).value().to_string();
            let intro = self.intro.read(cx).value().to_string();
            self.edit_draft(cx, |draft| draft.edit_manual_text(title, intro));
        }
    }

    fn edit_draft(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Draft)) {
        let _ = self.browser.update(cx, |browser, cx| {
            edit(browser.manual_draft_mut());
            cx.notify();
        });
    }

    fn step_inputs(
        id: String,
        instruction: String,
        notes: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> StepInputs {
        let instruction = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 4)
                .default_value(instruction)
        });
        let notes = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 4)
                .default_value(notes)
        });
        let subscriptions = [&instruction, &notes].map(|input| {
            let (id, instruction, notes) = (id.clone(), instruction.clone(), notes.clone());
            cx.subscribe(input, move |this, _, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    let instruction = instruction.read(cx).value().to_string();
                    let notes = notes.read(cx).value().to_string();
                    this.edit_draft(cx, |draft| {
                        draft.edit_step_text(&id, instruction, notes);
                    });
                }
            })
        });
        StepInputs {
            instruction,
            notes,
            _subscriptions: subscriptions,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let mut saved = false;
        if let Some(data) = crate::shared::data_dir::app() {
            self.edit_draft(cx, |draft| saved = store::save(&data, draft).is_ok());
        }
        self.save_failed = !saved;
        cx.notify();
    }
}

fn field(label: &'static str, input: impl IntoElement) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(div().text_xs().text_color(ui::muted()).child(t(label)))
        .child(input)
}

impl Focusable for ManualEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ManualEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let browser = self.browser.upgrade();
        if let Some(browser) = &browser {
            // Keep existing input entities and their focus when steps append.
            let missing: Vec<_> = browser
                .read(cx)
                .manual_draft()
                .steps()
                .iter()
                .skip(self.steps.len())
                .map(|step| {
                    (
                        step.id.clone(),
                        step.instruction.clone(),
                        step.notes.clone(),
                    )
                })
                .collect();
            for (id, instruction, notes) in missing {
                self.steps
                    .push(Self::step_inputs(id, instruction, notes, window, cx));
            }
        }
        let draft = browser.as_ref().map(|view| view.read(cx).manual_draft());
        let steps = draft.map_or(&[][..], Draft::steps);
        let dirty = draft.is_some_and(Draft::is_dirty);
        let status = if self.save_failed {
            Some((t("Could not save manual draft."), ui::danger()))
        } else if dirty {
            Some((t("Unsaved changes"), ui::muted()))
        } else if draft.is_some_and(|draft| draft.saved_id().is_some()) {
            Some((t("Saved"), ui::muted()))
        } else {
            None
        };
        let body = div()
            .id("manual-editor-steps")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_4()
            .child(
                v_flex()
                    .gap_3()
                    .child(field(
                        "Title",
                        ui::field()
                            .debug_selector(|| "manual-editor-title".into())
                            .child(Input::new(&self.title).appearance(false)),
                    ))
                    .child(field(
                        "Introduction",
                        div()
                            .debug_selector(|| "manual-editor-intro".into())
                            .child(Textarea::new(&self.intro)),
                    ))
                    .when(steps.is_empty(), |body| {
                        let label = t("No recorded steps yet.");
                        body.child(
                            div()
                                .debug_selector(|| label.into())
                                .text_color(ui::muted())
                                .child(label),
                        )
                    })
                    .children(steps.iter().zip(&self.steps).map(|(step, inputs)| {
                        let (label, tone) = match step.pairing {
                            Pairing::Pending => (t("Pending pairing"), ui::warning()),
                            Pairing::Confirmed => (t("Confirmed pairing"), ui::success()),
                        };
                        v_flex()
                            .gap_1()
                            .child(field(
                                "Instruction",
                                div()
                                    .debug_selector(|| step.instruction.clone())
                                    .child(Textarea::new(&inputs.instruction)),
                            ))
                            .child(field(
                                "Notes",
                                div()
                                    .debug_selector(|| "manual-editor-notes".into())
                                    .child(Textarea::new(&inputs.notes)),
                            ))
                            .child(
                                div().child(ui::chip(label, tone).debug_selector(|| label.into())),
                            )
                    })),
            );
        let (backdrop, panel) = ui::screen(Some(760.));
        backdrop
            .occlude()
            .track_focus(&self.focus)
            .child(ui::pop_in(
                "manual-editor",
                panel
                    .w_full()
                    .max_w(rems(760. / 16.))
                    .child(
                        ui::screen_header()
                            .child(Icon::new(IconName::Pencil).small().text_color(ui::muted()))
                            .child(
                                div()
                                    .flex_1()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui::fg())
                                    .child(t("Edit manual")),
                            )
                            .child(
                                Button::new("manual-editor-close")
                                    .debug_selector(|| "manual-editor-close".into())
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::X))
                                    .tooltip(t("Close"))
                                    .on_click(
                                        cx.listener(|_, _, _, cx| {
                                            cx.emit(ManualEditorEvent::Close)
                                        }),
                                    ),
                            ),
                    )
                    .child(body)
                    .child(
                        h_flex()
                            .border_t_1()
                            .border_color(ui::border())
                            .px_4()
                            .py_3()
                            .gap_2()
                            .child(div().flex_1().when_some(status, |d, (label, color)| {
                                d.text_xs().text_color(color).child(label)
                            }))
                            .child(
                                Button::new("manual-editor-save")
                                    .debug_selector(|| "manual-editor-save".into())
                                    .primary()
                                    .small()
                                    .label(t("Save"))
                                    .disabled(!dirty)
                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                            ),
                    ),
            ))
    }
}
