//! Codex creation form and real job feedback for the Pets studio.

use std::path::PathBuf;

use gentle_core::pet_hatch::{MAX_DESCRIPTION, MAX_NAME, Request, RequestError};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::hatch::{self, Progress, State};
use crate::shared::{i18n::t, ui};

pub(super) struct Form {
    description: Entity<TextareaState>,
    name: Entity<InputState>,
    reference: Option<PathBuf>,
    picker_error: Option<String>,
    _description: Subscription,
    _job: Subscription,
}

impl Form {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let description = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 3));
        Self {
            _description: cx.subscribe(&description, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            _job: cx.observe_global::<hatch::Hatch>(|_, cx| cx.notify()),
            description,
            name: cx.new(|cx| InputState::new(window, cx)),
            reference: None,
            picker_error: None,
        }
    }

    fn request(&self, cx: &App) -> Result<Request, RequestError> {
        Request::new(
            &self.name.read(cx).value(),
            &self.description.read(cx).value(),
            self.reference.clone(),
        )
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = &*self;
        let running = matches!(hatch::state(cx), State::Running { .. });
        let empty = form.description.read(cx).value().trim().is_empty();
        let reference = form
            .reference
            .as_deref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned());
        let error = form.picker_error.clone();
        v_flex()
            .gap_2()
            .child(div().text_xs().text_color(ui::faint()).child(t(
                "Uses the Codex CLI and the hatch-pet skill. It can take about 30 minutes and uses your Codex plan. Your description and any reference image are sent to Codex.",
            )))
            .child(div().text_xs().child(t("Companion description (required)")))
            .child(ui::field().h_auto().py_1p5().child(Textarea::new(&form.description).appearance(false)))
            .child(div().text_xs().child(t("Companion name (optional)")))
            .child(ui::field().child(Input::new(&form.name).appearance(false).small()))
            .child(h_flex().gap_1().flex_wrap()
                .child(Button::new("pet-hatch-reference").ghost().small()
                    .label(t("Reference image…"))
                    .disabled(running)
                    .on_click(cx.listener(|_, _, window, cx| pick_reference(window, cx))))
                .when_some(reference, |row, name| row
                    .child(div().text_xs().text_color(ui::faint()).child(name))
                    .child(Button::new("pet-hatch-remove-reference").ghost().small()
                        .label(t("Remove reference image"))
                        .disabled(running)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reference = None;
                            this.picker_error = None;
                            cx.notify();
                        }))))
            )
            .child(h_flex().gap_1()
                .child(Button::new("pet-hatch-start").primary().small()
                    .label(t("Create with Codex")).disabled(running || empty)
                    .on_click(cx.listener(|this, _, window, cx| {
                        match this.request(cx) {
                            Ok(request) => {
                                this.picker_error = None;
                                hatch::start(request, cx);
                                window.close_dialog(cx);
                            }
                            Err(error) => this.picker_error = Some(request_error(error)),
                        }
                        cx.notify();
                    })))
            )
            .child(div().text_xs().text_color(ui::muted()).child(t("The new companion will be saved, selected and turned on.")))
            .when_some(error, |form, error| form.child(div().text_xs().text_color(ui::danger()).child(error)))
    }
}

fn request_error(error: RequestError) -> String {
    match error {
        RequestError::MissingDescription => t("Enter a companion description.").to_owned(),
        RequestError::LongDescription => {
            t("Use at most {max} characters for the companion description.")
                .replace("{max}", &MAX_DESCRIPTION.to_string())
        }
        RequestError::LongName => t("Use at most {max} characters for the companion name.")
            .replace("{max}", &MAX_NAME.to_string()),
        RequestError::UnsupportedImage => {
            t("Choose a PNG, JPG or WebP reference image.").to_owned()
        }
    }
}

fn pick_reference(window: &mut Window, cx: &mut Context<Form>) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t("Reference image…").into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let result = paths.await;
        let _ = this.update(cx, |this, cx| {
            let form = this;
            match result {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    if let Err(error) = Request::new("", "pet", Some(path.clone())) {
                        form.picker_error = Some(request_error(error));
                    } else {
                        form.reference = Some(path);
                        form.picker_error = None;
                    }
                }
                Ok(Ok(None)) => return,
                Ok(Err(error)) => {
                    form.picker_error = Some(format!(
                        "{}: {error}",
                        t("Could not open the reference image picker")
                    ))
                }
                Err(_) => return,
            }
            cx.notify();
        });
    })
    .detach();
}

pub(super) fn open(form: Entity<Form>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(t("Create companion")).child(form.clone())
    });
}

pub(super) fn job(cx: &App) -> Option<Div> {
    let (title, detail, color, progress) = match hatch::state(cx) {
        State::Idle => return None,
        State::Running { status, started } => {
            let (detail, active) = match status {
                Progress::PreparingTools => (t("Preparing tools…"), 0..1),
                Progress::Starting => (t("Starting Codex…"), 1..2),
                Progress::Working => (t("Codex is creating your companion…"), 2..4),
                Progress::Status(text) => (text.as_str(), 2..4),
                Progress::Cancelling => (t("Cancelling companion creation…"), 0..0),
                Progress::Importing => (t("Importing the generated companion…"), 4..5),
            };
            let secs = started.elapsed().as_secs();
            (
                t("Creating a companion"),
                format!("{detail} · {}:{:02}", secs / 60, secs % 60),
                ui::champagne(),
                Some(active),
            )
        }
        State::Done { name } => (
            t("Companion ready"),
            t("{companion} was added and selected.").replace("{companion}", name),
            ui::champagne(),
            None,
        ),
        State::Failed { message, .. } => (
            t("Could not create the companion"),
            message.clone(),
            ui::danger(),
            None,
        ),
        State::Cancelled => (
            t("Companion creation cancelled."),
            t("No companion was added.").to_owned(),
            ui::muted(),
            None,
        ),
    };
    let failure_folder = match hatch::state(cx) {
        State::Failed { run_dir, .. } => run_dir.clone(),
        _ => None,
    };
    let can_cancel = matches!(
        hatch::state(cx),
        State::Running {
            status: Progress::PreparingTools
                | Progress::Starting
                | Progress::Working
                | Progress::Status(_),
            ..
        }
    );
    Some(
        ui::card()
            .border_0()
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color)
                            .child(title),
                    )
                    .when(can_cancel, |row| {
                        row.child(
                            Button::new("pet-hatch-cancel")
                                .ghost()
                                .small()
                                .label(t("Cancel creation"))
                                .on_click(|_, window, cx| confirm_cancel(window, cx)),
                        )
                    }),
            )
            .when_some(progress, |card, active| {
                card.child(
                    h_flex().gap_2().flex_wrap().children(
                        [
                            t("Preparing tools…"),
                            t("Preparing"),
                            t("Imagining the look"),
                            t("Drawing poses"),
                            t("Saving the companion"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, label)| {
                            let color = if active.contains(&i) {
                                ui::champagne()
                            } else {
                                ui::muted()
                            };
                            // Codex's updates are free text; highlight both generation steps
                            // until Codex finishes, rather than guessing its exact progress.
                            ui::chip(format!("{} · {label}", i + 1), color).border_0()
                        }),
                    ),
                )
            })
            .child(div().text_xs().text_color(ui::fg()).child(detail))
            .when_some(failure_folder, |card, path| {
                card.child(div().text_xs().text_color(ui::muted()).child(format!(
                    "{}: {}",
                    t("Run folder"),
                    path.display()
                )))
                .child(
                    h_flex().child(
                        Button::new("pet-hatch-open-run-folder")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::FolderOpen))
                            .label(t("Open folder"))
                            .on_click(move |_, _, cx| cx.open_with_system(&path)),
                    ),
                )
            }),
    )
}

fn confirm_cancel(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, _| {
        dialog
            .title(t("Cancel companion creation?"))
            .child(t(
                "Codex will stop. You can edit the description and try again.",
            ))
            .footer(
                h_flex()
                    .w_full()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("pet-keep-creating")
                            .secondary()
                            .small()
                            .label(t("Keep creating"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("pet-confirm-cancel")
                            .danger()
                            .small()
                            .icon(Icon::new(IconName::X))
                            .label(t("Cancel creation"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                hatch::cancel(cx);
                            }),
                    ),
            )
    });
}
