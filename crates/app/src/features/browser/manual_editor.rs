//! Entry screen for the manual draft owned by a browser tab.

mod export;
mod image_edit;
mod preview;
mod store;

#[cfg(test)]
pub(in crate::features) use store::tests::TestDraftData;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use gentle_core::manual::{
    Capture, Draft, MAX_CAPTURE_DIMENSION, MAX_PNG, Pairing, Process, Step, StepDirection,
};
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
const CAPTURE_READ_ERROR: &str = "Choose a valid PNG, JPEG, or WebP within the size limit.";
const CAPTURE_ADD_ERROR: &str = "Could not add capture.";
const CAPTURE_REPLACE_ERROR: &str = "Could not replace capture.";

#[derive(Clone)]
enum CaptureImport {
    Add(Option<String>),
    Replace(String),
}

fn read_capture(path: &Path) -> Option<Capture> {
    use image::{ImageFormat, ImageReader, Limits};

    let metadata = path.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_PNG as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_PNG as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_PNG {
        return None;
    }
    let format = image::guess_format(&bytes).ok()?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP
    ) {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_CAPTURE_DIMENSION);
    limits.max_image_height = Some(MAX_CAPTURE_DIMENSION);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).ok()?;
    let png = png.into_inner();
    (png.len() <= MAX_PNG).then_some(Capture {
        png,
        dimensions: [image.width(), image.height()],
        crop: None,
        marks: vec![],
    })
}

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
    embedded: bool,
    selected_step: Option<String>,
    storyboard_scroll: ScrollHandle,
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
            embedded: false,
            selected_step: None,
            storyboard_scroll: ScrollHandle::new(),
            image_edit: None,
            error: None,
            exporting_file: None,
            drafts: None,
            _subscriptions: subscriptions,
        }
    }

    pub(in crate::features) fn embedded(mut self) -> Self {
        self.embedded = true;
        self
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

    fn confirm_delete_step(&self, step: String, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.weak_entity();
        let generation = self.generation;
        window.open_dialog(cx, move |dialog, _, _| {
            let (editor, step) = (editor.clone(), step.clone());
            dialog
                .title(t("Delete step?"))
                .child(t(
                    "This deletes the step and its capture. This cannot be undone.",
                ))
                .footer(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .justify_end()
                        .child(
                            Button::new("manual-delete-step-cancel")
                                .debug_selector(|| "manual-delete-step-cancel".into())
                                .ghost()
                                .small()
                                .label(t("Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("manual-delete-step-confirm")
                                .debug_selector(|| "manual-delete-step-confirm".into())
                                .danger()
                                .small()
                                .label(t("Delete step"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let _ = editor.update(cx, |editor, cx| {
                                        let _ = editor.browser.update(cx, |browser, cx| {
                                            if browser.manual_generation() == generation
                                                && browser.delete_manual_step(&step)
                                            {
                                                cx.notify();
                                            }
                                        });
                                    });
                                }),
                        ),
                )
        });
    }

    fn import_capture(&self, action: CaptureImport, window: &mut Window, cx: &mut Context<Self>) {
        let generation = self.generation;
        let (prompt, import_error) = match action {
            CaptureImport::Add(_) => ("Add capture", CAPTURE_ADD_ERROR),
            CaptureImport::Replace(_) => ("Replace capture", CAPTURE_REPLACE_ERROR),
        };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(prompt).into()),
        });
        cx.spawn_in(window, async move |editor, cx| {
            let capture = match picked.await {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    cx.background_executor()
                        .spawn(async move { read_capture(&path) })
                        .await
                        .ok_or(CAPTURE_READ_ERROR)
                }
                Ok(Err(_)) => Err(import_error),
                _ => return,
            };
            let _ = editor.update_in(cx, |editor, window, cx| {
                let Some(browser) = editor.browser.upgrade() else {
                    return;
                };
                if browser.read(cx).manual_generation() != generation {
                    return;
                }
                editor.error = capture
                    .and_then(|capture| {
                        browser.update(cx, |browser, cx| {
                            match action {
                                CaptureImport::Add(after) => {
                                    let draft = browser.manual_draft_mut();
                                    let key =
                                        super::automation::next_id_after(draft.last_step_number());
                                    draft
                                        .add_capture(after.as_deref(), &key, capture)
                                        .ok_or(import_error)?;
                                }
                                CaptureImport::Replace(step) => {
                                    let image =
                                        preview::decode(&capture.png).ok_or(import_error)?;
                                    if !browser.replace_manual_capture(&step, capture) {
                                        return Err(import_error);
                                    }
                                    if let Some(inputs) = editor.steps.get_mut(&step)
                                        && let Some(old) = inputs.image.replace(image)
                                    {
                                        let _ = window.drop_image(old);
                                    }
                                    // The old image's editing session (including undo/redo) cannot apply here.
                                    if editor
                                        .image_edit
                                        .as_ref()
                                        .is_some_and(|edit| edit.step == step)
                                    {
                                        editor.image_edit = None;
                                    }
                                }
                            }
                            cx.notify();
                            Ok(())
                        })
                    })
                    .err();
                cx.notify();
            });
        })
        .detach();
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
                move |_, cx| {
                    let _ = editor.update(cx, |editor, cx| editor.open_draft(&data, &id, cx));
                },
            );
        } else {
            self.open_draft(&data, id, cx);
        }
    }

    fn open_draft(&mut self, data: &Path, id: &str, cx: &mut Context<Self>) {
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
        self.drafts = None;
        self.error = None;
        cx.notify();
    }

    fn process_section(
        &self,
        draft: &Draft,
        index: usize,
        process: &Process,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = process.id;
        let inputs = &self.processes[&id];
        let mut steps = draft.steps_in_process(id).peekable();
        let empty = steps.peek().is_none();
        v_flex()
            .flex_grow(1.)
            .flex_basis(rems(19.))
            .min_w_0()
            .gap_2()
            .p_3()
            .rounded_xl()
            .bg(ui::surface())
            .child(ui::section_label(format!(
                "{} {:02}",
                t("Process"),
                index + 1
            )))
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
            .child(
                h_flex().flex_wrap().items_start().gap_2().children(
                    steps
                        .enumerate()
                        .map(|(index, step)| self.step_card(step, index + 1, cx)),
                ),
            )
            .when(empty, |section| {
                section.child(
                    div()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(t("No recorded steps yet.")),
                )
            })
    }

    fn verification(step: &Step) -> (&'static str, Hsla) {
        match step.pairing {
            Pairing::Pending => (t("Pending verification"), ui::warning()),
            Pairing::Confirmed => (t("Verified automatically"), ui::success()),
            Pairing::UserConfirmed => (t("Verified by you"), ui::success()),
        }
    }

    fn step_card(&self, step: &Step, position: usize, cx: &Context<Self>) -> impl IntoElement {
        let id = step.id.clone();
        let selected = self.selected_step.as_ref() == Some(&id);
        let (badge, tone) = Self::verification(step);
        v_flex()
            .id(SharedString::from(format!("step-card-{id}")))
            .debug_selector(|| format!("manual-step-card-{id}"))
            .w(rems(9.5))
            .max_w_full()
            .min_w_0()
            .gap_1()
            .p_2()
            .rounded_lg()
            .cursor_pointer()
            .bg(if selected { ui::raised() } else { ui::well() })
            .hover(|card| card.bg(ui::surface_hover()))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.selected_step.as_ref() != Some(&id) {
                    this.selected_step = Some(id.clone());
                    this.image_edit = None;
                    cx.notify();
                }
            }))
            .child(preview::thumbnail(
                &step.id,
                step.capture.as_ref(),
                self.steps[&step.id].image.as_ref(),
            ))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .font_family(ui::mono())
                            .text_xs()
                            .text_color(ui::muted())
                            .child(format!("{position:02}")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                step.instruction
                                    .lines()
                                    .next()
                                    .filter(|line| !line.trim().is_empty())
                                    .unwrap_or_else(|| t("Untitled step"))
                                    .to_owned(),
                            ),
                    ),
            )
            .child(ui::chip(badge, tone).debug_selector(|| badge.into()))
    }

    fn step_detail(&self, step: &Step, position: usize, cx: &Context<Self>) -> impl IntoElement {
        let inputs = &self.steps[&step.id];
        let (label, tone) = Self::verification(step);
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
        let step_id = &step.id;
        let controls = h_flex()
            .gap_2()
            .flex_wrap()
            .children(
                [
                    ("manual-move-up", "Move up", StepDirection::Up),
                    ("manual-move-down", "Move down", StepDirection::Down),
                ]
                .map(|(key, label, direction)| {
                    let id = format!("{key}-{step_id}");
                    let step_id = step_id.clone();
                    Button::new(SharedString::from(id.clone()))
                        .debug_selector(|| id)
                        .ghost()
                        .xsmall()
                        .label(t(label))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_draft(cx, |draft| {
                                draft.move_step(&step_id, direction);
                            });
                        }))
                }),
            )
            .children(
                [
                    (
                        "manual-add-capture",
                        "Add capture below",
                        CaptureImport::Add(Some(step_id.clone())),
                    ),
                    (
                        "manual-replace-capture",
                        "Replace capture",
                        CaptureImport::Replace(step_id.clone()),
                    ),
                ]
                .map(|(key, label, action)| {
                    let id = format!("{key}-{step_id}");
                    Button::new(SharedString::from(id.clone()))
                        .debug_selector(|| id)
                        .ghost()
                        .xsmall()
                        .label(t(label))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.import_capture(action.clone(), window, cx)
                        }))
                }),
            )
            .child({
                let step_id = step_id.clone();
                let id = format!("manual-delete-step-{step_id}");
                Button::new(SharedString::from(id.clone()))
                    .debug_selector(|| id)
                    .ghost()
                    .xsmall()
                    .label(t("Delete step"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.confirm_delete_step(step_id.clone(), window, cx)
                    }))
            });
        let image = step.capture.as_ref().zip(inputs.image.as_ref());
        let editing = self
            .image_edit
            .as_ref()
            .is_some_and(|edit| edit.step == step.id);
        let preview = v_flex()
            .flex_grow(1.)
            .flex_basis(rems(if editing { 23. } else { 17. }))
            .min_w_0()
            .gap_2()
            .children(
                image.map(|(capture, image)| self.image_controls(&step.id, capture, image, cx)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(ui::section_label(t("Result preview")))
                    .child(preview::step(
                        &step.id,
                        step.capture.as_ref(),
                        inputs.image.as_ref(),
                    )),
            );
        let fields = v_flex()
            .flex_grow(1.)
            .flex_basis(rems(14.))
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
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
            ));
        v_flex()
            .gap_3()
            .p_3()
            .rounded_xl()
            .bg(ui::surface())
            .child(ui::section_label(format!(
                "{} · {} {position:02}",
                t("Selected step"),
                t("Step")
            )))
            .child(controls)
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_3()
                    .child(preview)
                    .child(fields),
            )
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
            if self.generation != browser.read(cx).manual_generation() {
                self.drop_previews(window);
                let mut editor = Self::new(browser, window, cx);
                if self.embedded {
                    editor = editor.embedded();
                }
                editor.focus = self.focus.clone();
                editor.exporting_file = self.exporting_file;
                *self = editor;
            }
            // Keep inputs and decoded originals for steps that survive an edit.
            let draft = browser.read(cx).manual_draft();
            let live_steps: HashSet<_> =
                draft.steps().iter().map(|step| step.id.as_str()).collect();
            self.steps.retain(|id, inputs| {
                let present = live_steps.contains(id.as_str());
                if !present && let Some(image) = inputs.image.take() {
                    let _ = window.drop_image(image);
                }
                present
            });
            if self
                .image_edit
                .as_ref()
                .is_some_and(|edit| !self.steps.contains_key(&edit.step))
            {
                self.image_edit = None;
            }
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
        let selected = draft.and_then(|draft| {
            let mut storyboard = draft
                .processes()
                .iter()
                .flat_map(|process| draft.steps_in_process(process.id).enumerate())
                .peekable();
            let first = storyboard.peek().copied();
            storyboard
                .find(|(_, step)| Some(&step.id) == self.selected_step.as_ref())
                .or(first)
        });
        let selected_id = selected.map(|(_, step)| &step.id);
        if self.selected_step.as_ref() != selected_id {
            self.selected_step = selected_id.cloned();
        }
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
        let mode = selected_id
            .filter(|id| {
                self.steps
                    .get(*id)
                    .is_some_and(|inputs| inputs.image.is_some())
            })
            .map(|step| {
                let step = step.clone();
                let generation = self.generation;
                let editor = cx.entity();
                ui::segmented(
                    "manual-editor-mode",
                    &[t("Whole manual"), t("Edit capture")],
                    Some(usize::from(self.image_edit.is_some())),
                    move |mode, window, cx| {
                        editor.update(cx, |this, cx| {
                            this.set_capture_mode(&step, generation, *mode == 1, window, cx)
                        });
                    },
                )
            });
        let steps_view = div()
            .id("manual-editor-steps")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.storyboard_scroll)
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
                    .child(
                        h_flex()
                            .flex_wrap()
                            .justify_between()
                            .gap_2()
                            .children(mode)
                            .child(
                                Button::new("manual-editor-add-capture")
                                    .debug_selector(|| "manual-editor-add-capture".into())
                                    .ghost()
                                    .small()
                                    .label(t("Add capture"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.import_capture(CaptureImport::Add(None), window, cx)
                                    })),
                            ),
                    )
                    .child(ui::section_label(t("Capture sequence")))
                    .when_some(draft, |body, draft| {
                        body.child(
                            h_flex().flex_wrap().items_start().gap_3().children(
                                draft
                                    .processes()
                                    .iter()
                                    .enumerate()
                                    .map(|(index, process)| {
                                        self.process_section(draft, index, process, cx)
                                    }),
                            ),
                        )
                    })
                    .when(selected.is_none(), |body| {
                        let label = t("No recorded steps yet.");
                        body.child(
                            div()
                                .debug_selector(|| label.into())
                                .text_color(ui::muted())
                                .child(label),
                        )
                    }),
            )
            .children(
                selected
                    .map(|(index, step)| div().pt_3().child(self.step_detail(step, index + 1, cx))),
            );
        let body = if let Some((_, drafts)) = &self.drafts {
            self.draft_list(drafts, cx).into_any_element()
        } else {
            steps_view.into_any_element()
        };
        let (backdrop, panel) = ui::screen(Some(760.));
        let panel = if self.embedded {
            v_flex().size_full().overflow_hidden().bg(ui::panel())
        } else {
            panel.w_full().max_w(rems(760. / 16.)).child(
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
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ManualEditorEvent::Close))),
                    ),
            )
        };
        let panel = panel.child(body).child(
            h_flex()
                .flex_wrap()
                .flex_shrink_0()
                .when(!self.embedded, |footer| {
                    footer.border_t_1().border_color(ui::border())
                })
                .bg(ui::well())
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
                                .on_click(cx.listener(|this, _, _, cx| this.export_markdown(cx))),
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when_some(status, |d, (label, color)| {
                            d.debug_selector(move || label.into())
                                .text_xs()
                                .truncate()
                                .text_color(color)
                                .child(label)
                        }),
                )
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
        );
        if self.embedded {
            panel.track_focus(&self.focus)
        } else {
            backdrop
                .occlude()
                .track_focus(&self.focus)
                .child(ui::pop_in("manual-editor", panel))
        }
    }
}
