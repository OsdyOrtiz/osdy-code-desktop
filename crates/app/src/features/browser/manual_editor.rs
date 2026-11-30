//! Entry screen for the manual draft owned by a browser tab.

mod export;
mod image_edit;
mod preview;
mod store;

#[cfg(test)]
pub(in crate::features) use store::tests::TestDraftData;

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use gentle_core::manual::{Draft, Pairing, Process, Step};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::BrowserView;
use crate::shared::{i18n::t, ui};

fn draft_data(cx: &App) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(data) = cx.try_global::<TestDraftData>() {
        return Some(data.0.clone());
    }
    let _ = cx;
    crate::shared::data_dir::app()
}

const SAVE_ERROR: &str = "Could not save manual draft.";
const EXPORT_ERROR: &str = "Could not export manual.";
const EXPORT_NOT_EMPTY: &str = "Manual export requires an empty folder.";
#[derive(Clone, Copy, PartialEq, Eq)]
enum FileExport {
    Pdf,
    Word,
}

impl FileExport {
    fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Word => "docx",
        }
    }

    fn exists_error(self) -> &'static str {
        match self {
            Self::Pdf => "Choose a new file name to export the PDF.",
            Self::Word => "Choose a new file name to export the Word document.",
        }
    }
}
pub(in crate::features) const UNSAVED_MESSAGE: &str = "The manual draft has unsaved changes.";

fn save_draft(browser: &WeakEntity<BrowserView>, cx: &mut App) -> bool {
    let Some(data) = draft_data(cx) else {
        return false;
    };
    browser
        .update(cx, |browser, cx| {
            let saved = store::save(&data, browser.manual_draft_mut()).is_ok();
            cx.notify();
            saved
        })
        .unwrap_or(false)
}

pub(in crate::features) fn confirm_unsaved(
    browser: WeakEntity<BrowserView>,
    discard: &'static str,
    window: &mut Window,
    cx: &mut App,
    then: impl Fn(&mut Window, &mut App) + 'static,
) {
    let then = Rc::new(then);
    let failed = Rc::new(Cell::new(false));
    window.open_dialog(cx, move |dialog, _, _| {
        let (save, discard_draft) = (then.clone(), then.clone());
        let (browser, failed) = (browser.clone(), failed.clone());
        dialog
            .title(t("Unsaved changes"))
            .child(t(UNSAVED_MESSAGE))
            .when(failed.get(), |dialog| {
                dialog.child(
                    div()
                        .debug_selector(|| "manual-unsaved-save-error".into())
                        .text_color(ui::danger())
                        .child(t(SAVE_ERROR)),
                )
            })
            .footer(
                h_flex()
                    .w_full()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("manual-unsaved-cancel")
                            .debug_selector(|| "manual-unsaved-cancel".into())
                            .ghost()
                            .small()
                            .label(t("Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("manual-unsaved-discard")
                            .debug_selector(|| "manual-unsaved-discard".into())
                            .danger()
                            .small()
                            .label(t(discard))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                discard_draft(window, cx);
                            }),
                    )
                    .child(
                        Button::new("manual-unsaved-save")
                            .debug_selector(|| "manual-unsaved-save".into())
                            .primary()
                            .small()
                            .label(t("Save"))
                            .on_click(move |_, window, cx| {
                                if save_draft(&browser, cx) {
                                    window.close_dialog(cx);
                                    save(window, cx);
                                } else {
                                    failed.set(true);
                                    window.refresh();
                                }
                            }),
                    ),
            )
    });
}

pub(in crate::features) enum ManualEditorEvent {
    Close,
}

pub(in crate::features) struct ManualEditor {
    browser: WeakEntity<BrowserView>,
    focus: FocusHandle,
    title: Entity<InputState>,
    processes: HashMap<u64, ProcessInputs>,
    steps: HashMap<String, StepInputs>,
    generation: u64,
    image_edit: Option<image_edit::ImageEdit>,
    error: Option<&'static str>,
    exporting_file: Option<FileExport>,
    drafts: Option<(PathBuf, Vec<store::SavedDraft>)>,
    _subscriptions: [Subscription; 3],
}

struct ProcessInputs {
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    _subscriptions: [Subscription; 2],
}

struct StepInputs {
    instruction: Entity<TextareaState>,
    notes: Entity<TextareaState>,
    image: Option<Arc<RenderImage>>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ManualEditorEvent> for ManualEditor {}

impl ManualEditor {
    pub(in crate::features) fn new(
        browser: &Entity<BrowserView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = browser.read(cx).manual_draft().title().to_owned();
        let title = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let subscriptions = [
            cx.observe(browser, |_, _, cx| cx.notify()),
            cx.subscribe(&title, |this, input, event, cx| {
                if let InputEvent::Change = event {
                    let title = input.read(cx).value().to_string();
                    this.edit_draft(cx, |draft| draft.edit_title(title));
                }
            }),
            cx.on_release_in(window, |this, window, _| this.drop_previews(window)),
        ];
        Self {
            browser: browser.downgrade(),
            focus: cx.focus_handle(),
            title,
            processes: HashMap::new(),
            steps: HashMap::new(),
            generation: browser.read(cx).manual_generation(),
            image_edit: None,
            error: None,
            exporting_file: None,
            drafts: None,
            _subscriptions: subscriptions,
        }
    }

    fn process_inputs(
        Process {
            id,
            title,
            description,
        }: Process,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ProcessInputs {
        let title = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 4)
                .default_value(description)
        });
        let subscriptions = [
            cx.subscribe(&title, move |this, _, event, cx| {
                this.edit_process(id, event, cx)
            }),
            cx.subscribe(&description, move |this, _, event, cx| {
                this.edit_process(id, event, cx)
            }),
        ];
        ProcessInputs {
            title,
            description,
            _subscriptions: subscriptions,
        }
    }

    fn edit_process(&self, id: u64, event: &InputEvent, cx: &mut Context<Self>) {
        if let InputEvent::Change = event {
            let inputs = &self.processes[&id];
            let title = inputs.title.read(cx).value().to_string();
            let description = inputs.description.read(cx).value().to_string();
            self.edit_draft(cx, |draft| {
                draft.edit_process(id, title, description);
            });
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
        image: Option<Arc<RenderImage>>,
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
            image,
            _subscriptions: subscriptions,
        }
    }

    fn drop_previews(&mut self, window: &mut Window) {
        for image in self.steps.values_mut().filter_map(|step| step.image.take()) {
            let _ = window.drop_image(image);
        }
    }

    pub(in crate::features) fn edits(&self, browser: &WeakEntity<BrowserView>) -> bool {
        &self.browser == browser
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.error = (!save_draft(&self.browser, cx)).then_some(SAVE_ERROR);
        cx.notify();
    }

    fn export_markdown(&self, cx: &mut Context<Self>) {
        let directory = dirs::home_dir().unwrap_or_default();
        let picked = cx.prompt_for_new_path(&directory, Some("manual"));
        cx.spawn(async move |editor, cx| {
            let selection = match picked.await {
                Ok(Ok(Some(path))) => Ok(path),
                Ok(Err(_)) => Err(EXPORT_ERROR),
                _ => return, // Cancelled.
            };
            let _ = editor.update(cx, |editor, cx| {
                editor.error = (|| {
                    let dest = selection?;
                    let browser = editor.browser.upgrade().ok_or(EXPORT_ERROR)?;
                    export::write(&dest, browser.read(cx).manual_draft()).map_err(|err| {
                        match err.kind() {
                            std::io::ErrorKind::AlreadyExists
                            | std::io::ErrorKind::DirectoryNotEmpty => EXPORT_NOT_EMPTY,
                            _ => EXPORT_ERROR,
                        }
                    })
                })()
                .err();
                cx.notify();
            });
        })
        .detach();
    }

    fn export_file(&mut self, format: FileExport, cx: &mut Context<Self>) {
        if self.exporting_file.is_some() {
            return;
        }
        let Some(browser) = self.browser.upgrade() else {
            return;
        };
        let draft = gentle_core::manual::export::snapshot(browser.read(cx).manual_draft());
        let directory = dirs::home_dir().unwrap_or_default();
        let name = export::file_name(draft.title(), format.extension());
        let picked = cx.prompt_for_new_path(&directory, Some(&name));
        #[cfg(test)]
        let render = cx
            .try_global::<export::PdfRenderer>()
            .map_or(export::render_pdf as _, |renderer| renderer.0);
        #[cfg(not(test))]
        let render = export::render_pdf;

        self.exporting_file = Some(format);
        self.error = None;
        cx.notify();
        cx.spawn(async move |editor, cx| {
            let error = match picked.await {
                Ok(Ok(Some(dest))) => {
                    // These native save dialogs confirm replacement; the Linux
                    // portal gives GPUI no portable confirmation guarantee.
                    let confirms = !cfg!(test) && cfg!(any(target_os = "macos", windows));
                    cx.background_executor()
                        .spawn(async move {
                            match format {
                                FileExport::Pdf => {
                                    export::write_pdf(&dest, &draft, confirms, render)
                                }
                                FileExport::Word => export::write_docx(&dest, &draft, confirms),
                            }
                        })
                        .await
                        .err()
                        .map(|err| match err.kind() {
                            std::io::ErrorKind::AlreadyExists => format.exists_error(),
                            _ => EXPORT_ERROR,
                        })
                }
                Ok(Err(_)) => Some(EXPORT_ERROR),
                _ => None,
            };
            let _ = editor.update(cx, |editor, cx| {
                editor.exporting_file = None;
                if let Some(error) = error {
                    editor.error = Some(error);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn list_drafts(&mut self, data: Option<PathBuf>, cx: &mut Context<Self>) {
        self.image_edit = None;
        self.drafts = data.and_then(|data| Some((data.clone(), store::list(&data).ok()?)));
        self.error = self
            .drafts
            .is_none()
            .then_some("Could not list manual drafts.");
        cx.notify();
    }

    fn choose_draft(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(browser), Some((data, _))) = (self.browser.upgrade(), self.drafts.as_ref())
        else {
            return;
        };
        let data = data.clone();
        if browser.read(cx).manual_draft().is_dirty() {
            let editor = cx.entity().downgrade();
            let id = id.to_owned();
            confirm_unsaved(
                self.browser.clone(),
                "Open without saving",
                window,
                cx,
                move |window, cx| {
                    let _ =
                        editor.update(cx, |editor, cx| editor.open_draft(&data, &id, window, cx));
                },
            );
        } else {
            self.open_draft(&data, id, window, cx);
        }
    }

    fn open_draft(&mut self, data: &Path, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = self.browser.upgrade() else {
            return;
        };
        let Ok(loaded) = store::load(data, id) else {
            self.error = Some("Could not open manual draft.");
            cx.notify();
            return;
        };
        browser.update(cx, |browser, cx| {
            browser.replace_manual_draft(loaded);
            cx.notify();
        });
        self.drop_previews(window);
        let mut editor = Self::new(&browser, window, cx);
        editor.focus = self.focus.clone();
        editor.exporting_file = self.exporting_file;
        *self = editor;
        cx.notify();
    }

    fn process_section(
        &self,
        draft: &Draft,
        process: &Process,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = process.id;
        let inputs = &self.processes[&id];
        v_flex()
            .gap_3()
            .p_3()
            .rounded_xl()
            .bg(ui::surface())
            .child(field(
                "Process title",
                ui::field()
                    .debug_selector(|| format!("manual-process-title-{id}"))
                    .child(Input::new(&inputs.title).appearance(false)),
            ))
            .child(field(
                "Process description",
                div()
                    .debug_selector(|| format!("manual-process-description-{id}"))
                    .child(Textarea::new(&inputs.description)),
            ))
            .children(
                draft
                    .steps_in_process(id)
                    .map(|step| self.step_row(step, cx)),
            )
    }

    fn step_row(&self, step: &Step, cx: &Context<Self>) -> impl IntoElement {
        let inputs = &self.steps[&step.id];
        let (label, tone) = match step.pairing {
            Pairing::Pending => (t("Pending verification"), ui::warning()),
            Pairing::Confirmed => (t("Verified automatically"), ui::success()),
            Pairing::UserConfirmed => (t("Verified by you"), ui::success()),
        };
        let action = match step.pairing {
            Pairing::Pending if step.capture.is_some() => Some((
                "manual-confirm-capture",
                t("Confirm this capture"),
                Draft::confirm_capture as fn(&mut Draft, &str) -> bool,
            )),
            Pairing::UserConfirmed => Some((
                "manual-remove-confirmation",
                t("Remove confirmation"),
                Draft::remove_capture_confirmation as fn(&mut Draft, &str) -> bool,
            )),
            _ => None,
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
                    .debug_selector(|| format!("manual-editor-notes-{}", step.id))
                    .child(Textarea::new(&inputs.notes)),
            ))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .debug_selector(|| t("Capture verification").into())
                            .text_xs()
                            .text_color(ui::muted())
                            .child(t("Capture verification")),
                    )
                    .child(ui::chip(label, tone).debug_selector(|| label.into()))
                    .when_some(action, |row, (key, label, change)| {
                        let step_id = step.id.clone();
                        let id = format!("{key}-{step_id}");
                        row.child(
                            Button::new(SharedString::from(id.clone()))
                                .debug_selector(|| id)
                                .ghost()
                                .xsmall()
                                .label(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.edit_draft(cx, |draft| {
                                        change(draft, &step_id);
                                    });
                                })),
                        )
                    }),
            )
            .children(
                step.capture
                    .as_ref()
                    .zip(inputs.image.as_ref())
                    .map(|(capture, image)| self.image_controls(&step.id, capture, image, cx)),
            )
            .child(preview::step(
                &step.id,
                step.capture.as_ref(),
                inputs.image.as_ref(),
            ))
    }

    fn draft_list(&self, drafts: &[store::SavedDraft], cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("manual-draft-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_4()
            .when(drafts.is_empty(), |body| {
                body.text_color(ui::muted())
                    .child(t("No saved manual drafts."))
            })
            .children(drafts.iter().enumerate().map(|(index, draft)| {
                let day = draft.saved_at.duration_since(UNIX_EPOCH).map_or_else(
                    |err| -((err.duration().as_secs() / 86400) as i64) - 1,
                    |age| (age.as_secs() / 86400) as i64,
                );
                let date = gentle_core::genui::timeline::date_of(day);
                let title = if draft.title.trim().is_empty() {
                    t("Untitled draft")
                } else {
                    &draft.title
                };
                let id = draft.id.clone();
                Button::new(SharedString::from(id.clone()))
                    .debug_selector(|| format!("manual-draft-row-{index}"))
                    .ghost()
                    .small()
                    .w_full()
                    .label(format!("{title} · {date}"))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.choose_draft(&id, window, cx)),
                    )
            }))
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
            // Keep inputs and decoded originals when steps append or annotations change.
            // Opening a saved draft rebuilds the editor, even if IDs match.
            let draft = browser.read(cx).manual_draft();
            let missing_processes: Vec<_> = draft
                .processes()
                .iter()
                .filter(|process| !self.processes.contains_key(&process.id))
                .cloned()
                .collect();
            let missing_steps: Vec<_> = draft
                .steps()
                .iter()
                .filter(|step| !self.steps.contains_key(&step.id))
                .map(|step| {
                    (
                        step.id.clone(),
                        step.instruction.clone(),
                        step.notes.clone(),
                        step.capture
                            .as_ref()
                            .and_then(|capture| preview::decode(&capture.png)),
                    )
                })
                .collect();
            for process in missing_processes {
                self.processes
                    .insert(process.id, Self::process_inputs(process, window, cx));
            }
            for (id, instruction, notes, image) in missing_steps {
                let inputs = Self::step_inputs(id.clone(), instruction, notes, image, window, cx);
                self.steps.insert(id, inputs);
            }
        }
        let draft = browser.as_ref().map(|view| view.read(cx).manual_draft());
        let dirty = draft.is_some_and(Draft::is_dirty);
        let status = if let Some(error) = self.error {
            Some((t(error), ui::danger()))
        } else if dirty {
            Some((t("Unsaved changes"), ui::muted()))
        } else if draft.is_some_and(|draft| draft.saved_id().is_some()) {
            Some((t("Saved"), ui::muted()))
        } else {
            None
        };
        let steps_view = div()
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
                    .when_some(draft, |body, draft| {
                        body.children(
                            draft
                                .processes()
                                .iter()
                                .map(|process| self.process_section(draft, process, cx)),
                        )
                    })
                    .when(draft.is_none_or(|draft| draft.steps().is_empty()), |body| {
                        let label = t("No recorded steps yet.");
                        body.child(
                            div()
                                .debug_selector(|| label.into())
                                .text_color(ui::muted())
                                .child(label),
                        )
                    }),
            );
        let body = if let Some((_, drafts)) = &self.drafts {
            self.draft_list(drafts, cx).into_any_element()
        } else {
            steps_view.into_any_element()
        };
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
                                    .child(t(if self.drafts.is_some() {
                                        "Open draft"
                                    } else {
                                        "Edit manual"
                                    })),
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
                            .when(self.drafts.is_none(), |footer| {
                                footer
                                    .child(
                                        Button::new("manual-editor-export")
                                            .debug_selector(|| "manual-editor-export".into())
                                            .ghost()
                                            .small()
                                            .label(t("Export Markdown"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.export_markdown(cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("manual-editor-export-pdf")
                                            .debug_selector(|| "manual-editor-export-pdf".into())
                                            .ghost()
                                            .small()
                                            .label(t("Export PDF"))
                                            .loading(self.exporting_file == Some(FileExport::Pdf))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.export_file(FileExport::Pdf, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("manual-editor-export-word")
                                            .debug_selector(|| "manual-editor-export-word".into())
                                            .ghost()
                                            .small()
                                            .label(t("Export Word"))
                                            .loading(self.exporting_file == Some(FileExport::Word))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.export_file(FileExport::Word, cx)
                                            })),
                                    )
                            })
                            .child(div().flex_1().min_w_0().when_some(
                                status,
                                |d, (label, color)| {
                                    d.debug_selector(move || label.into())
                                        .text_xs()
                                        .truncate()
                                        .text_color(color)
                                        .child(label)
                                },
                            ))
                            .child(
                                Button::new("manual-editor-open")
                                    .debug_selector(|| "manual-editor-open".into())
                                    .ghost()
                                    .small()
                                    .label(t(if self.drafts.is_some() {
                                        "Back"
                                    } else {
                                        "Open draft"
                                    }))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.drafts.take().is_some() {
                                            this.error = None;
                                            cx.notify();
                                        } else {
                                            this.list_drafts(draft_data(cx), cx);
                                        }
                                    })),
                            )
                            .when(self.drafts.is_none(), |footer| {
                                footer.child(
                                    Button::new("manual-editor-save")
                                        .debug_selector(|| "manual-editor-save".into())
                                        .primary()
                                        .small()
                                        .label(t("Save"))
                                        .disabled(!dirty)
                                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                                )
                            }),
                    ),
            ))
    }
}
