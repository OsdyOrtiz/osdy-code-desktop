//! Entry screen for the manual draft owned by a browser tab.

mod export;
mod image_edit;
mod package;
mod preview;
mod store;

#[cfg(test)]
pub(in crate::features) use store::tests::TestDraftData;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read as _};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use gentle_core::manual::{Capture, Draft, MAX_CAPTURE_DIMENSION, MAX_PNG, Process, Step};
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
const IMPORT_DRAFT_ERROR: &str = "Could not import manual draft.";
const INVALID_PACKAGE: &str = "Choose a valid manual draft ZIP within the size limits.";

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
    Image,
    Draft,
}

impl FileExport {
    fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Word => "docx",
            Self::Image => "png",
            Self::Draft => "zip",
        }
    }

    fn exists_error(self) -> &'static str {
        match self {
            Self::Pdf => "Choose a new file name to export the PDF.",
            Self::Word => "Choose a new file name to export the Word document.",
            Self::Image => "Choose a new file name to download the image.",
            Self::Draft => "Choose a new file name to export the draft.",
        }
    }

    fn error(self) -> &'static str {
        match self {
            Self::Pdf | Self::Word => EXPORT_ERROR,
            Self::Image => "Could not download image.",
            Self::Draft => "Could not export manual draft.",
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
    unsaved_dialog(
        discard,
        window,
        cx,
        move |cx| save_draft(&browser, cx).then_some(()).ok_or(SAVE_ERROR),
        move |_, window, cx| then(window, cx),
    );
}

fn unsaved_dialog(
    discard: &'static str,
    window: &mut Window,
    cx: &mut App,
    save_current: impl Fn(&mut App) -> Result<(), &'static str> + 'static,
    then: impl Fn(bool, &mut Window, &mut App) + 'static,
) {
    let then = Rc::new(then);
    let save_current = Rc::new(save_current);
    let failed = Rc::new(Cell::new(None));
    window.open_dialog(cx, move |dialog, _, _| {
        let (save, discard_draft) = (then.clone(), then.clone());
        let (save_current, failed) = (save_current.clone(), failed.clone());
        dialog
            .title(t("Unsaved changes"))
            .child(t(UNSAVED_MESSAGE))
            .when_some(failed.get(), |dialog, error| {
                dialog.child(
                    div()
                        .debug_selector(|| "manual-unsaved-save-error".into())
                        .text_color(ui::danger())
                        .child(t(error)),
                )
            })
            .footer(
                h_flex()
                    .w_full()
                    .gap_2()
                    .justify_end()
                    .child(ui::click_through(
                        Button::new("manual-unsaved-cancel")
                            .debug_selector(|| "manual-unsaved-cancel".into())
                            .secondary()
                            .small()
                            .label(t("Cancel")),
                        true,
                        |_, window, cx| window.close_dialog(cx),
                    ))
                    .child(ui::click_through(
                        Button::new("manual-unsaved-discard")
                            .debug_selector(|| "manual-unsaved-discard".into())
                            .danger()
                            .small()
                            .icon(Icon::new(IconName::Trash))
                            .label(t(discard)),
                        true,
                        move |_, window, cx| {
                            window.close_dialog(cx);
                            discard_draft(false, window, cx);
                        },
                    ))
                    .child(ui::click_through(
                        Button::new("manual-unsaved-save")
                            .debug_selector(|| "manual-unsaved-save".into())
                            .primary()
                            .small()
                            .icon(Icon::new(IconName::Save))
                            .label(t("Save")),
                        true,
                        move |_, window, cx| match save_current(cx) {
                            Ok(()) => {
                                window.close_dialog(cx);
                                save(true, window, cx);
                            }
                            Err(error) => {
                                failed.set(Some(error));
                                window.refresh();
                            }
                        },
                    )),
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
    editing_step: Option<String>,
    storyboard: Option<WeakEntity<Self>>,
    storyboard_scroll: ScrollHandle,
    reveal_selected: bool,
    dragged_step: Weak<StepDrag>,
    insertion: Option<(Point<Pixels>, DropSite)>,
    drag_layout: Option<(DropLayout, Bounds<Pixels>)>,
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

#[derive(Clone)]
struct StepDrag {
    editor: EntityId,
    generation: u64,
    step: String,
    size: Rc<Cell<Size<Pixels>>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DropSite {
    process: u64,
    gap: usize,
}

struct DropRegion {
    bounds: Bounds<Pixels>,
    site: DropSite,
    card: bool,
}

#[derive(Clone, Default)]
struct DropLayout(Rc<RefCell<Vec<DropRegion>>>);

impl DropLayout {
    fn measure(&self, site: DropSite, card: Option<Rc<Cell<Size<Pixels>>>>) -> impl IntoElement {
        let layout = self.clone();
        canvas(
            move |bounds, _, _| {
                if let Some(size) = &card {
                    size.set(bounds.size);
                }
                layout.0.borrow_mut().push(DropRegion {
                    bounds,
                    site,
                    card: card.is_some(),
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn at(&self, point: Point<Pixels>) -> Option<DropSite> {
        // Card halves and narrow gaps take precedence over free process space.
        self.0.borrow().iter().rev().find_map(|region| {
            region.bounds.contains(&point).then(|| DropSite {
                gap: region.site.gap
                    + usize::from(region.card && point.x >= region.bounds.center().x),
                ..region.site
            })
        })
    }
}

struct DraggedStep {
    drag: Rc<StepDrag>,
    browser: WeakEntity<BrowserView>,
    image: Option<Arc<RenderImage>>,
    title: SharedString,
    position: usize,
}

impl Render for DraggedStep {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let browser = self.browser.upgrade();
        let capture = browser.as_ref().and_then(|browser| {
            let browser = browser.read(cx);
            (browser.manual_generation() == self.drag.generation)
                .then(|| {
                    browser
                        .manual_draft()
                        .steps()
                        .iter()
                        .find(|step| step.id == self.drag.step)
                })
                .flatten()
                .and_then(|step| step.capture.as_ref())
        });
        ui::island(cx)
            .debug_selector(|| "manual-step-drag-preview".into())
            .rounded_lg()
            .border_0()
            .w(rems(8.))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .child(preview::thumbnail(
                &self.drag.step,
                capture,
                self.image.as_ref(),
            ))
            .child(
                h_flex()
                    .gap_1()
                    .text_xs()
                    .child(
                        div()
                            .font_family(ui::mono())
                            .text_color(ui::muted())
                            .child(format!("{:02}", self.position)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title.clone()),
                    ),
            )
    }
}

fn storyboard_steps(draft: &Draft) -> impl Iterator<Item = (usize, &Step)> {
    draft
        .processes()
        .iter()
        .flat_map(|process| draft.steps_in_process(process.id).enumerate())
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
            editing_step: None,
            storyboard: None,
            storyboard_scroll: ScrollHandle::new(),
            reveal_selected: false,
            dragged_step: Weak::new(),
            insertion: None,
            drag_layout: None,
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
                        .child(ui::click_through(
                            Button::new("manual-delete-step-cancel")
                                .debug_selector(|| "manual-delete-step-cancel".into())
                                .secondary()
                                .small()
                                .label(t("Cancel")),
                            true,
                            |_, window, cx| window.close_dialog(cx),
                        ))
                        .child(ui::click_through(
                            Button::new("manual-delete-step-confirm")
                                .debug_selector(|| "manual-delete-step-confirm".into())
                                .danger()
                                .small()
                                .icon(Icon::new(IconName::Trash))
                                .label(t("Delete step")),
                            true,
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = editor.update(cx, |editor, cx| {
                                    let deleted = editor
                                        .browser
                                        .update(cx, |browser, cx| {
                                            let deleted = browser.manual_generation() == generation
                                                && browser.delete_manual_step(&step);
                                            if deleted {
                                                cx.notify();
                                            }
                                            deleted
                                        })
                                        .unwrap_or(false);
                                    if deleted {
                                        editor.back_to_storyboard(window, cx);
                                    }
                                });
                            },
                        )),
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
                let replace = match &action {
                    CaptureImport::Replace(step) => Some(step.clone()),
                    CaptureImport::Add(_) => None,
                };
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
                                    editor.replace_preview(&step, image.clone(), window);
                                    if let Some(storyboard) = &editor.storyboard {
                                        let _ = storyboard.update(cx, |storyboard, cx| {
                                            storyboard.replace_preview(&step, image, window);
                                            cx.notify();
                                        });
                                    }
                                }
                            }
                            cx.notify();
                            Ok(())
                        })
                    })
                    .err();
                if editor.error.is_none()
                    && let Some(step) =
                        replace.filter(|step| editor.editing_step.as_ref() == Some(step))
                {
                    // Undo/redo for the previous original must not apply to its replacement.
                    editor.start_image_edit(&step, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn replace_preview(&mut self, step: &str, image: Arc<RenderImage>, window: &mut Window) {
        if let Some(inputs) = self.steps.get_mut(step)
            && let Some(old) = inputs.image.replace(image)
        {
            let _ = window.drop_image(old);
        }
    }

    fn step_inputs(
        &self,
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

    fn save_button(id: &'static str, dirty: bool, cx: &Context<Self>) -> Button {
        ui::click_through(
            Button::new(id)
                .debug_selector(|| id.into())
                .primary()
                .small()
                .icon(Icon::new(IconName::Save))
                .label(t("Save"))
                .disabled(!dirty),
            dirty,
            cx.listener(|this, _, _, cx| this.save(cx)),
        )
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
        let name = export::file_name(draft.title(), format.extension());
        #[cfg(test)]
        let render = cx
            .try_global::<export::PdfRenderer>()
            .map_or(export::render_pdf as _, |renderer| renderer.0);
        #[cfg(not(test))]
        let render = export::render_pdf;

        self.pick_export(format, &name, cx, move |dest, confirms| match format {
            FileExport::Pdf => export::write_pdf(dest, &draft, confirms, render),
            FileExport::Word => export::write_docx(dest, &draft, confirms),
            FileExport::Image => unreachable!("image exports use a single capture"),
            FileExport::Draft => {
                export::write_with_extension(dest, format.extension(), confirms, || {
                    package::encode(&draft)
                })
            }
        });
    }

    fn download_step(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.exporting_file.is_some() {
            return;
        }
        let Some(browser) = self.browser.upgrade() else {
            return;
        };
        let Some((index, step)) =
            storyboard_steps(browser.read(cx).manual_draft()).find(|(_, step)| step.id == id)
        else {
            return;
        };
        let Some(capture) = step.capture.clone() else {
            return;
        };
        let format = FileExport::Image;
        let name = export::file_name(
            &format!("{} {} {}", t("Step"), index + 1, step.instruction),
            format.extension(),
        );
        self.pick_export(format, &name, cx, move |dest, confirms| {
            export::write_png(dest, &capture, confirms)
        });
    }

    fn pick_export(
        &mut self,
        format: FileExport,
        name: &str,
        cx: &mut Context<Self>,
        write: impl FnOnce(&Path, bool) -> std::io::Result<()> + Send + 'static,
    ) {
        let directory = dirs::home_dir().unwrap_or_default();
        let picked = cx.prompt_for_new_path(&directory, Some(name));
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
                        .spawn(async move { write(&dest, confirms) })
                        .await
                        .err()
                        .map(|err| match err.kind() {
                            std::io::ErrorKind::AlreadyExists => format.exists_error(),
                            _ => format.error(),
                        })
                }
                Ok(Err(_)) => Some(format.error()),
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

    fn import_draft(&self, window: &mut Window, cx: &mut Context<Self>) {
        let generation = self.generation;
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("Import draft").into()),
        });
        cx.spawn_in(window, async move |editor, cx| {
            let draft = match picked.await {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    cx.background_executor()
                        .spawn(async move { package::read(&path) })
                        .await
                        .map_err(|_| INVALID_PACKAGE)
                }
                Ok(Err(_)) => Err(IMPORT_DRAFT_ERROR),
                _ => return,
            };
            let _ = editor.update_in(cx, |editor, window, cx| {
                let Some(browser) = editor.browser.upgrade() else {
                    return;
                };
                if browser.read(cx).manual_generation() != generation {
                    return;
                }
                let (data, mut draft) = match draft
                    .and_then(|draft| Ok((draft_data(cx).ok_or(IMPORT_DRAFT_ERROR)?, draft)))
                {
                    Ok(import) => import,
                    Err(error) => {
                        editor.error = Some(error);
                        cx.notify();
                        return;
                    }
                };
                if browser.read(cx).manual_draft().is_dirty() {
                    let draft = Rc::new(RefCell::new(draft));
                    let editor = cx.weak_entity();
                    let (save_editor, save_data, save_draft) =
                        (editor.clone(), data.clone(), draft.clone());
                    unsaved_dialog(
                        "Import without saving",
                        window,
                        cx,
                        move |cx| {
                            save_editor
                                .update(cx, |editor, cx| {
                                    editor.finish_import(
                                        &save_data,
                                        &mut save_draft.borrow_mut(),
                                        generation,
                                        true,
                                        cx,
                                    )
                                })
                                .unwrap_or(Err(IMPORT_DRAFT_ERROR))
                        },
                        move |saved, _, cx| {
                            if !saved {
                                let _ = editor.update(cx, |editor, cx| {
                                    let _ = editor.finish_import(
                                        &data,
                                        &mut draft.borrow_mut(),
                                        generation,
                                        false,
                                        cx,
                                    );
                                });
                            }
                        },
                    );
                } else {
                    let _ = editor.finish_import(&data, &mut draft, generation, false, cx);
                }
            });
        })
        .detach();
    }

    fn finish_import(
        &mut self,
        data: &Path,
        draft: &mut Draft,
        generation: u64,
        save: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        let browser = self.browser.upgrade().ok_or(IMPORT_DRAFT_ERROR)?;
        let result = browser.update(cx, |browser, cx| {
            if browser.manual_generation() != generation {
                return Err(IMPORT_DRAFT_ERROR);
            }
            store::import(data, draft, save.then(|| browser.manual_draft_mut()))
                .map_err(|_| IMPORT_DRAFT_ERROR)?;
            browser.replace_manual_draft(std::mem::take(draft));
            cx.notify();
            Ok(())
        });
        self.error = result.err();
        if result.is_ok() {
            self.drafts = None;
        }
        cx.notify();
        result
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
        layout: &DropLayout,
        reveal_selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = process.id;
        let inputs = &self.processes[&id];
        let steps: Vec<_> = draft.steps_in_process(id).collect();
        let end = DropSite {
            process: id,
            gap: steps.len(),
        };
        let drag = self.dragged_step.upgrade().filter(|_| cx.has_active_drag());
        let preview = drag
            .as_ref()
            .zip(self.insertion)
            .filter(|(drag, (_, site))| {
                // The two gaps adjacent to the source both mean "leave it here".
                !draft
                    .steps_in_process(site.process)
                    .enumerate()
                    .any(|(index, step)| {
                        step.id == drag.step && (index == site.gap || index + 1 == site.gap)
                    })
            });
        let placeholder = |drag: &StepDrag| {
            let size = drag.size.get();
            h_flex().max_w_full().child(div().w_3().flex_none()).child(
                div()
                    .relative()
                    .w(size.width)
                    .h(size.height)
                    .min_w_0()
                    .rounded_lg()
                    .bg(ui::raised())
                    .border_1()
                    .border_color(ui::accent())
                    .debug_selector(|| "manual-drop-preview".into()),
            )
        };
        let mut cards = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            let site = DropSite {
                process: id,
                gap: index,
            };
            if let Some((drag, (_, insertion))) = preview {
                if insertion == site {
                    cards.push(placeholder(drag).into_any_element());
                }
                if step.id == drag.step {
                    continue;
                }
            }
            cards.push(
                h_flex()
                    .items_stretch()
                    .max_w_full()
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w_3()
                            .self_stretch()
                            .debug_selector(|| format!("manual-drop-before-{}", step.id))
                            .child(layout.measure(site, None)),
                    )
                    .child(self.step_card(step, site, layout, reveal_selected, cx))
                    .into_any_element(),
            );
        }
        if let Some((drag, (_, site))) = preview
            && site == end
        {
            cards.push(placeholder(drag).into_any_element());
        }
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
                v_flex()
                    .relative()
                    .gap_2()
                    .child(layout.measure(end, None))
                    .child(h_flex().flex_wrap().items_start().gap_y_2().children(cards))
                    .when(steps.is_empty(), |body| {
                        body.child(
                            div()
                                .text_xs()
                                .text_color(ui::muted())
                                .child(t("No recorded steps yet.")),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .h_3()
                            .rounded_md()
                            .debug_selector(|| format!("manual-drop-end-{id}"))
                            .when(steps.is_empty(), |gap| gap.h_8().bg(ui::well())),
                    ),
            )
            .child(ui::click_through(
                Button::new(SharedString::from(format!("manual-add-card-{id}")))
                    .debug_selector(|| format!("manual-add-card-{id}"))
                    .secondary()
                    .small()
                    .icon(Icon::new(IconName::Plus))
                    .label(t("Add card")),
                true,
                cx.listener(move |this, _, window, cx| this.add_card(id, window, cx)),
            ))
    }

    fn add_card(&mut self, process: u64, window: &mut Window, cx: &mut Context<Self>) {
        let mut added = None;
        self.edit_draft(cx, |draft| {
            let key = super::automation::next_id_after(draft.last_step_number());
            added = draft.add_empty_step(process, &key);
        });
        self.error = if let Some(id) = added {
            self.open_step(&id, window, cx);
            None
        } else {
            Some("Could not add card.")
        };
        cx.notify();
    }

    fn open_step(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_step = Some(id.into());
        if self.embedded {
            let _ = self.browser.update(cx, |_, cx| {
                cx.emit(super::BrowserTabChanged::EditManualStep(id.into()));
            });
        } else {
            self.begin_step(id, window, cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn begin_step(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(step) = self.editing_step.take() {
            self.finish_image_edit(&step, window, cx);
        }
        self.selected_step = Some(id.into());
        self.editing_step = Some(id.into());
        self.start_image_edit(id, window, cx);
        if self.image_edit.is_none() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn returning_to(mut self, storyboard: WeakEntity<Self>) -> Self {
        self.storyboard = Some(storyboard);
        self
    }

    fn back_to_storyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.editing_step.take() else {
            return;
        };
        self.finish_image_edit(&step, window, cx);
        if let Some(storyboard) = &self.storyboard {
            let _ = storyboard.update(cx, |storyboard, cx| {
                storyboard.reveal_step(&step, window, cx);
            });
            cx.emit(ManualEditorEvent::Close);
        } else {
            self.reveal_step(&step, window, cx);
        }
    }

    fn reveal_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_step = Some(step.into());
        self.reveal_selected = true;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn drag_site(&self, position: Point<Pixels>) -> Option<DropSite> {
        let (layout, origin) = self.drag_layout.as_ref()?;
        let viewport = self.storyboard_scroll.bounds();
        if !viewport.contains(&position) {
            return None;
        }
        // Target the original card halves. The layout changes made by the
        // preview must not move the hit targets out from under the pointer.
        let shift = viewport.origin + self.storyboard_scroll.offset() - origin.origin;
        layout.at(position - shift)
    }

    fn follow_step_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let site = self.drag_site(position);
        let changed = self.insertion.map(|(_, site)| site) != site;
        self.insertion = site.map(|site| (position, site));
        if changed {
            cx.notify();
        }
    }

    fn step_card(
        &self,
        step: &Step,
        site: DropSite,
        layout: &DropLayout,
        reveal_selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = step.id.clone();
        let edit_id = id.clone();
        let add_id = id.clone();
        let delete_id = id.clone();
        let position = site.gap + 1;
        let active = self.dragged_step.upgrade().filter(|_| cx.has_active_drag());
        let dimmed = active.as_ref().is_some_and(|drag| drag.step == id);
        let selected = self.selected_step.as_ref() == Some(&id);
        let instruction = step.instruction.trim();
        let title = if instruction.is_empty() {
            t("Untitled step")
        } else {
            instruction
        };
        let drag = StepDrag {
            editor: cx.entity_id(),
            generation: self.generation,
            step: id.clone(),
            size: Rc::new(Cell::new(Size::default())),
        };
        let drag_title = SharedString::from(title.lines().next().unwrap_or(title).to_owned());
        let title = SharedString::from(title.to_owned());
        let line_height = rems(15. / 16.);
        let preview_height = rems(30. / 16.);
        let inputs = &self.steps[&step.id];
        let editor = cx.weak_entity();
        let browser = self.browser.clone();
        let image = inputs.image.clone();
        let drag_layout = layout.clone();
        let measure = layout.measure(site, Some(drag.size.clone()));
        v_flex()
            .id(SharedString::from(format!("step-card-{id}")))
            .debug_selector(|| format!("manual-step-card-{id}"))
            .relative()
            .when(selected && reveal_selected, |card| {
                card.child(reveal_card(self.storyboard_scroll.clone()))
            })
            .w(rems(10.))
            .max_w_full()
            .min_w_0()
            .gap_2()
            .p_2()
            .rounded_lg()
            .cursor_pointer()
            .bg(if selected { ui::raised() } else { ui::well() })
            .hover(|card| card.bg(ui::surface_hover()))
            .when(dimmed, |card| card.opacity(0.45))
            .on_drag(drag, move |drag, _, window, cx| {
                // The preview owns the drag lifetime, including release outside a drop gap.
                let drag = Rc::new(drag.clone());
                let _ = editor.update(cx, |this, cx| {
                    window.focus(&this.focus, cx);
                    this.dragged_step = Rc::downgrade(&drag);
                    let mut viewport = this.storyboard_scroll.bounds();
                    viewport.origin += this.storyboard_scroll.offset();
                    this.drag_layout = Some((drag_layout.clone(), viewport));
                    this.insertion = None;
                    this.follow_step_drag(window.mouse_position(), cx);
                    cx.notify();
                });
                cx.new(|_| DraggedStep {
                    drag,
                    browser: browser.clone(),
                    image: image.clone(),
                    title: drag_title.clone(),
                    position,
                })
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() >= 2 {
                    this.open_step(&id, window, cx);
                } else {
                    this.selected_step = Some(id.clone());
                    cx.notify();
                }
            }))
            .child(
                div()
                    .when(dimmed, |tile| {
                        tile.debug_selector(|| format!("manual-dimmed-card-{}", step.id))
                    })
                    .child(preview::thumbnail(
                        &step.id,
                        step.capture.as_ref(),
                        inputs.image.as_ref(),
                    )),
            )
            .child(
                h_flex()
                    .when(selected, |body| {
                        body.debug_selector(|| format!("manual-selected-card-{}", step.id))
                    })
                    .min_w_0()
                    .h(preview_height)
                    .items_start()
                    .gap_1()
                    .child(
                        Icon::new(IconName::GripVertical)
                            .xsmall()
                            .text_color(ui::muted()),
                    )
                    .child(
                        div()
                            .font_family(ui::mono())
                            .text_xs()
                            .line_height(line_height)
                            .text_color(ui::muted())
                            .child(format!("{position:02}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_h(preview_height)
                            .overflow_hidden()
                            .line_clamp(2)
                            .text_xs()
                            .line_height(line_height)
                            .font_weight(FontWeight::SEMIBOLD)
                            .debug_selector(|| title.to_string())
                            .child(title),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(ui::click_through(
                        Button::new(SharedString::from(format!("edit-step-{}", step.id)))
                            .debug_selector(|| format!("manual-image-edit-{}", step.id))
                            .secondary()
                            .xsmall()
                            .icon(Icon::new(IconName::Pencil))
                            .label(t("Edit")),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_step(&edit_id, window, cx);
                        }),
                    ))
                    .child(ui::click_through(
                        Button::new(SharedString::from(format!("add-after-{}", step.id)))
                            .debug_selector(|| format!("manual-add-capture-{}", step.id))
                            .secondary()
                            .xsmall()
                            .icon(Icon::new(IconName::Plus))
                            .tooltip(t("Add capture below")),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.import_capture(
                                CaptureImport::Add(Some(add_id.clone())),
                                window,
                                cx,
                            );
                        }),
                    ))
                    .children(self.step_actions(step, false, cx))
                    .child(ui::click_through(
                        Button::new(SharedString::from(format!("manual-card-trash-{}", step.id)))
                            .debug_selector(|| format!("manual-card-trash-{}", step.id))
                            .danger()
                            .outline()
                            .xsmall()
                            .icon(Icon::new(IconName::Trash))
                            .tooltip(t("Delete step")),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.confirm_delete_step(delete_id.clone(), window, cx);
                        }),
                    )),
            )
            .child(measure)
    }

    fn step_actions(&self, step: &Step, detail: bool, cx: &Context<Self>) -> [impl IntoElement; 2] {
        let prefix = if detail { "manual-step" } else { "manual-card" };
        [
            ("download", "Download image", IconName::Download),
            ("duplicate", "Duplicate card", IconName::CopyPlus),
        ]
        .map(|(action, label, icon)| {
            let download = action == "download";
            let enabled = !download || (step.capture.is_some() && self.exporting_file.is_none());
            let id = step.id.clone();
            let selector = format!("{prefix}-{action}-{id}");
            let button = Button::new(SharedString::from(selector.clone()))
                .debug_selector(|| selector)
                .secondary()
                .icon(Icon::new(icon))
                .disabled(!enabled);
            let button = if detail {
                button.small().label(t(label))
            } else {
                button.xsmall().tooltip(t(label))
            };
            ui::click_through(
                button,
                enabled,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if download {
                        this.download_step(&id, cx);
                    } else {
                        this.duplicate_step(&id, cx);
                    }
                }),
            )
        })
    }

    fn duplicate_step(&mut self, step: &str, cx: &mut Context<Self>) {
        let mut duplicated = false;
        self.edit_draft(cx, |draft| {
            let key = super::automation::next_id_after(draft.last_step_number());
            duplicated = draft.duplicate_step(step, &key).is_some();
        });
        self.error = (!duplicated).then_some("Could not duplicate card.");
        cx.notify();
    }

    fn step_navigation(&self, draft: &Draft, step: &Step, cx: &Context<Self>) -> impl IntoElement {
        let mut steps = storyboard_steps(draft).map(|(_, step)| step);
        let mut previous = None;
        for candidate in steps.by_ref() {
            if candidate.id == step.id {
                break;
            }
            previous = Some(candidate.id.as_str());
        }
        let next = steps.next().map(|step| step.id.as_str());
        h_flex().gap_2().children(
            [
                (
                    "manual-step-previous",
                    "Previous",
                    IconName::ChevronLeft,
                    previous,
                ),
                ("manual-step-next", "Next", IconName::ChevronRight, next),
            ]
            .map(|(selector, label, icon, target)| {
                let target = target.map(str::to_owned);
                let enabled = target.is_some();
                ui::click_through(
                    Button::new(selector)
                        .debug_selector(|| selector.into())
                        .secondary()
                        .small()
                        .icon(Icon::new(icon))
                        .label(t(label))
                        .disabled(!enabled),
                    enabled,
                    cx.listener(move |this, _, window, cx| {
                        if let Some(target) = &target {
                            this.begin_step(target, window, cx);
                        }
                    }),
                )
            }),
        )
    }

    fn step_detail(&self, step: &Step, cx: &Context<Self>) -> impl IntoElement {
        let inputs = &self.steps[&step.id];
        let replace_id = step.id.clone();
        let delete_id = step.id.clone();
        let fields = ui::card()
            .border_0()
            .p_3()
            .gap_2()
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
                    .flex_wrap()
                    .child(ui::click_through(
                        Button::new("manual-replace-capture")
                            .debug_selector(|| format!("manual-replace-capture-{}", step.id))
                            .secondary()
                            .small()
                            .icon(Icon::new(IconName::Image))
                            .label(t("Replace capture")),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.import_capture(
                                CaptureImport::Replace(replace_id.clone()),
                                window,
                                cx,
                            );
                        }),
                    ))
                    .children(self.step_actions(step, true, cx))
                    .child(ui::click_through(
                        Button::new("manual-delete-step")
                            .debug_selector(|| format!("manual-delete-step-{}", step.id))
                            .danger()
                            .outline()
                            .small()
                            .icon(Icon::new(IconName::Trash))
                            .label(t("Delete step")),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.confirm_delete_step(delete_id.clone(), window, cx);
                        }),
                    )),
            );
        let result = ui::card()
            .border_0()
            .p_3()
            .gap_2()
            .child(ui::section_label(t("Result preview")))
            .child(preview::step(
                &step.id,
                step.capture.as_ref(),
                inputs.image.as_ref(),
            ));
        if let Some((capture, image)) = step.capture.as_ref().zip(inputs.image.as_ref()) {
            self.image_controls(&step.id, capture, image, fields, result, cx)
        } else {
            v_flex().gap_3().child(fields).child(result)
        }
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
                let date = gentle_core::usage::time::date_in(crate::shared::i18n::language(), day);
                let title = if draft.title.trim().is_empty() {
                    t("Untitled draft")
                } else {
                    &draft.title
                };
                let id = draft.id.clone();
                ui::click_through(
                    Button::new(SharedString::from(id.clone()))
                        .debug_selector(|| format!("manual-draft-row-{index}"))
                        .secondary()
                        .small()
                        .w_full()
                        .label(format!("{title} · {date}")),
                    true,
                    cx.listener(move |this, _, window, cx| this.choose_draft(&id, window, cx)),
                )
            }))
    }
}

// Measure after the storyboard remounts: the last step may not have been laid out yet.
fn reveal_card(scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        move |card, window, cx| {
            let viewport = scroll.bounds();
            let shift = if card.top() < viewport.top() || card.size.height > viewport.size.height {
                viewport.top() - card.top()
            } else {
                (viewport.bottom() - card.bottom()).min(px(0.))
            };
            if shift != px(0.) {
                let scroll = scroll.clone();
                window.defer(cx, move |window, _| {
                    let offset = scroll.offset();
                    let y = (offset.y + shift).clamp(-scroll.max_offset().y, px(0.));
                    scroll.set_offset(point(offset.x, y));
                    window.refresh();
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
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
                if self.storyboard.is_some() {
                    self.editing_step = None;
                    cx.emit(ManualEditorEvent::Close);
                    return div().into_any_element();
                }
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
                .is_some_and(|edit| !live_steps.contains(edit.step.as_str()))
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
                .filter(|step| {
                    !self.steps.contains_key(&step.id)
                        && (self.storyboard.is_none()
                            || self.editing_step.as_ref() == Some(&step.id))
                })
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
                let inputs = self.step_inputs(id.clone(), instruction, notes, image, window, cx);
                self.steps.insert(id, inputs);
            }
        }
        let draft = browser.as_ref().map(|view| view.read(cx).manual_draft());
        let selected = draft.and_then(|draft| {
            let mut storyboard = storyboard_steps(draft).peekable();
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
        if let Some((draft, (index, step))) =
            draft.zip(selected.filter(|(_, step)| self.editing_step.as_ref() == Some(&step.id)))
        {
            let (backdrop, panel) = ui::screen(None);
            return backdrop
                .occlude()
                .track_focus(&self.focus)
                .child(ui::pop_in(
                    "manual-step-screen",
                    panel
                        .child(
                            ui::screen_header()
                                .flex_wrap()
                                .child(ui::click_through(
                                    Button::new("manual-image-done")
                                        .debug_selector(|| "manual-image-done".into())
                                        .secondary()
                                        .small()
                                        .icon(Icon::new(IconName::ArrowLeft))
                                        .label(t("Back")),
                                    true,
                                    cx.listener(|this, _, window, cx| {
                                        this.back_to_storyboard(window, cx)
                                    }),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_base()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!(
                                            "{} · {} {:02}",
                                            t("Edit step"),
                                            t("Step"),
                                            index + 1
                                        )),
                                )
                                .child(self.step_navigation(draft, step, cx))
                                .child(Self::save_button("manual-step-save", dirty, cx)),
                        )
                        .child(
                            div()
                                .id("manual-step-screen-body")
                                .debug_selector(|| "manual-step-screen-body".into())
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .p_4()
                                .child(self.step_detail(step, cx))
                                .when_some(self.error, |body, error| {
                                    body.child(div().text_color(ui::danger()).child(t(error)))
                                }),
                        ),
                ))
                .on_action(cx.listener(
                    |this, _: &crate::features::workspace::CloseOverlay, window, cx| {
                        if window.has_active_dialog(cx) || this.cancel_image_gesture(window, cx) {
                            if window.has_active_dialog(cx) {
                                cx.propagate();
                            }
                            return;
                        }
                        this.back_to_storyboard(window, cx);
                    },
                ))
                .into_any_element();
        }
        let reveal_selected = std::mem::take(&mut self.reveal_selected);
        let layout = DropLayout::default();
        let drag_height = self
            .dragged_step
            .upgrade()
            .filter(|_| cx.has_active_drag())
            .and(self.drag_layout.as_ref())
            .map(|(_, bounds)| bounds.size.height);
        let steps_view = div()
            .id("manual-editor-steps")
            .debug_selector(|| "manual-editor-steps".into())
            .flex_1()
            .when_some(drag_height, |storyboard, height| {
                storyboard.flex_none().h(height)
            })
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.storyboard_scroll)
            .on_drag_move::<StepDrag>(cx.listener(
                |this, event: &DragMoveEvent<StepDrag>, _, cx| {
                    let drag = event.drag(cx);
                    if drag.editor == cx.entity_id() && drag.generation == this.generation {
                        this.follow_step_drag(event.event.position, cx);
                    }
                },
            ))
            .on_drop(cx.listener(move |this, drag: &StepDrag, window, cx| {
                if drag.editor == cx.entity_id() && drag.generation == this.generation {
                    let position = window.mouse_position();
                    let viewport = this.storyboard_scroll.bounds();
                    // A stationary release must not hit-test the layout that the preview just moved.
                    let site = this
                        .insertion
                        .take()
                        .filter(|(last, _)| *last == position && viewport.contains(&position))
                        .map(|(_, site)| site)
                        .or_else(|| this.drag_site(position));
                    this.drag_layout = None;
                    if let Some(site) = site {
                        this.edit_draft(cx, |draft| {
                            draft.move_step_to(&drag.step, site.process, site.gap);
                        });
                    }
                    cx.notify();
                }
            }))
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
                    .child(ui::section_label(t("Capture sequence")))
                    .when(selected.is_some(), |body| {
                        body.child(div().text_xs().text_color(ui::muted()).child(t(
                            "Drag cards to reorder steps or move them between processes.",
                        )))
                    })
                    .when_some(draft, |body, draft| {
                        body.child(
                            h_flex().flex_wrap().items_start().gap_3().children(
                                draft
                                    .processes()
                                    .iter()
                                    .enumerate()
                                    .map(|(index, process)| {
                                        self.process_section(
                                            draft,
                                            index,
                                            process,
                                            &layout,
                                            reveal_selected,
                                            cx,
                                        )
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
                    .child(ui::click_through(
                        Button::new("manual-editor-close")
                            .debug_selector(|| "manual-editor-close".into())
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::X))
                            .tooltip(t("Close")),
                        true,
                        cx.listener(|_, _, _, cx| cx.emit(ManualEditorEvent::Close)),
                    )),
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
                        .child(ui::click_through(
                            Button::new("manual-editor-export")
                                .debug_selector(|| "manual-editor-export".into())
                                .secondary()
                                .small()
                                .icon(Icon::new(IconName::Download))
                                .label(t("Export Markdown")),
                            true,
                            cx.listener(|this, _, _, cx| this.export_markdown(cx)),
                        ))
                        .child(ui::click_through(
                            Button::new("manual-editor-export-pdf")
                                .debug_selector(|| "manual-editor-export-pdf".into())
                                .secondary()
                                .small()
                                .icon(Icon::new(IconName::Download))
                                .label(t("Export PDF"))
                                .loading(self.exporting_file == Some(FileExport::Pdf)),
                            self.exporting_file.is_none(),
                            cx.listener(|this, _, _, cx| this.export_file(FileExport::Pdf, cx)),
                        ))
                        .child(ui::click_through(
                            Button::new("manual-editor-export-word")
                                .debug_selector(|| "manual-editor-export-word".into())
                                .secondary()
                                .small()
                                .icon(Icon::new(IconName::Download))
                                .label(t("Export Word"))
                                .loading(self.exporting_file == Some(FileExport::Word)),
                            self.exporting_file.is_none(),
                            cx.listener(|this, _, _, cx| this.export_file(FileExport::Word, cx)),
                        ))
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
                .child(ui::click_through(
                    Button::new("manual-editor-open")
                        .debug_selector(|| "manual-editor-open".into())
                        .secondary()
                        .small()
                        .icon(Icon::new(IconName::FolderOpen))
                        .label(t(if self.drafts.is_some() {
                            "Back"
                        } else {
                            "Open draft"
                        })),
                    true,
                    cx.listener(|this, _, _, cx| {
                        if this.drafts.take().is_some() {
                            this.error = None;
                            cx.notify();
                        } else {
                            this.list_drafts(draft_data(cx), cx);
                        }
                    }),
                ))
                .when(self.drafts.is_none(), |footer| {
                    footer
                        .child(ui::click_through(
                            Button::new("manual-editor-export-draft")
                                .debug_selector(|| "manual-editor-export-draft".into())
                                .secondary()
                                .small()
                                .icon(Icon::new(IconName::Download))
                                .label(t("Export draft"))
                                .loading(self.exporting_file == Some(FileExport::Draft)),
                            self.exporting_file.is_none(),
                            cx.listener(|this, _, _, cx| this.export_file(FileExport::Draft, cx)),
                        ))
                        .child(ui::click_through(
                            Button::new("manual-editor-import-draft")
                                .debug_selector(|| "manual-editor-import-draft".into())
                                .secondary()
                                .small()
                                .icon(Icon::new(IconName::FolderOpen))
                                .label(t("Import draft")),
                            true,
                            cx.listener(|this, _, window, cx| this.import_draft(window, cx)),
                        ))
                        .child(Self::save_button("manual-editor-save", dirty, cx))
                }),
        );
        let cancel_drag = cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape"
                && this.dragged_step.upgrade().is_some()
                && cx.stop_active_drag(window)
            {
                this.insertion = None;
                this.drag_layout = None;
                cx.stop_propagation();
                cx.notify();
            }
        });
        if self.embedded {
            panel
                .track_focus(&self.focus)
                .capture_key_down(cancel_drag)
                .into_any_element()
        } else {
            backdrop
                .occlude()
                .track_focus(&self.focus)
                .capture_key_down(cancel_drag)
                .child(ui::pop_in("manual-editor", panel))
                .into_any_element()
        }
    }
}
