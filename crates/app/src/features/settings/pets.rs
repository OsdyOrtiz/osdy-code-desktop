//! The Pet section: visibility, selection, import, and creation with Codex.

use std::path::PathBuf;

use gentle_core::pet_hatch::{MAX_DESCRIPTION, MAX_NAME, Request, RequestError};
#[cfg(any(target_os = "macos", windows))]
use gentle_core::pets::Place;
use gentle_core::pets::{PetSize, PetSource, Settings};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::SettingsView;
use super::layout::{control, section};
use crate::features::pets::{self, hatch};
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) struct HatchForm {
    description: Entity<TextareaState>,
    name: Entity<InputState>,
    reference: Option<PathBuf>,
    picker_error: Option<String>,
    _description: Subscription,
}

impl HatchForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let description = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 3));
        Self {
            _description: cx.subscribe(&description, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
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

impl SettingsView {
    pub(super) fn pets_section(&self, cx: &mut Context<Self>) -> Div {
        let settings = pets::settings(cx).clone();
        let set = |change: fn(Settings, usize) -> Settings| {
            move |_: &mut Self, index: &usize, _: &mut Window, cx: &mut Context<Self>| {
                pets::set(change(pets::settings(cx).clone(), *index), cx);
                cx.notify();
            }
        };
        let packages = pets::packages(cx);
        let chosen = settings.pick(packages).map(|p| p.manifest.id.clone());
        let choices = h_flex()
            .flex_wrap()
            .gap_1()
            .children(packages.iter().map(|package| {
                let id = package.manifest.id.clone();
                let label = match package.source {
                    PetSource::Codex => format!("{} · Codex", package.manifest.display_name),
                    PetSource::Imported => package.manifest.display_name.clone(),
                };
                Button::new(SharedString::from(format!("pet-choice-{id}")))
                    .ghost()
                    .small()
                    .selected(chosen.as_deref() == Some(id.as_str()))
                    .label(label)
                    .tooltip(package.manifest.description.clone())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let mut settings = pets::settings(cx).clone();
                        settings.pet = Some(id.clone());
                        pets::set(settings, cx);
                        cx.notify();
                    }))
            }));
        let empty = packages.is_empty();
        let pet_section = section(IconName::Cat, t("Pet")).child(control(
            t("Pet"),
            false,
            ui::segmented(
                "pets-enabled",
                &[t("Off"), t("On")],
                Some(usize::from(settings.enabled)),
                cx.listener(set(|s, index| Settings {
                    enabled: index == 1,
                    ..s
                })),
            ),
        ));
        #[cfg(any(target_os = "macos", windows))]
        let pet_section = pet_section.child(control(
            t("Where"),
            !settings.enabled,
            ui::segmented(
                "pets-place",
                &[t("In the window"), t("On the desktop")],
                Some(usize::from(settings.place == Place::Desktop)),
                cx.listener(set(|s, index| Settings {
                    place: if index == 1 {
                        Place::Desktop
                    } else {
                        Place::Window
                    },
                    ..s
                })),
            ),
        ));
        pet_section
            .child(control(
                t("Size"),
                !settings.enabled,
                ui::segmented(
                    "pets-size",
                    &[t("Small"), t("Medium"), t("Large")],
                    PetSize::ALL.iter().position(|size| *size == settings.size),
                    cx.listener(set(|s, index| Settings {
                        size: PetSize::ALL[index],
                        ..s
                    })),
                ),
            ))
            .child(control(
                t("Choose"),
                !settings.enabled,
                if empty {
                    div()
                        .text_xs()
                        .text_color(ui::faint())
                        .child(t("No pets found yet."))
                } else {
                    choices
                },
            ))
            .child(
                v_flex()
                    .pt_2()
                    .gap_2()
                    .child(div().text_xs().text_color(ui::faint()).child(t(
                        "A Codex-format pet (pet.json and spritesheet.webp). It follows the visible tab's agent: working, waiting for you, failed or reviewing. Pets come from ~/.codex/pets and from the ones you import.",
                    )))
                    .when_some(pets::import_error(cx), |this, error| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(ui::danger())
                                .child(format!("{}: {error}", t("Could not import the pet"))),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("pets-import")
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(IconName::FolderOpen))
                                    .label(t("Import pet folder…"))
                                    .on_click(cx.listener(|_, _, window, cx| {
                                        import_pet(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("pets-rescan")
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(IconName::RefreshCw))
                                    .label(t("Look again"))
                                    .on_click(|_, _, cx| pets::rescan(cx)),
                            ),
                    ),
            )
            .child(self.hatch_form(cx))
    }

    fn hatch_form(&self, cx: &mut Context<Self>) -> Div {
        let form = &self.pet_hatch;
        let state = hatch::state(cx);
        let running = matches!(state, hatch::State::Running { .. });
        let empty = form.description.read(cx).value().trim().is_empty();
        let reference = form
            .reference
            .as_deref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned());
        let error = form.picker_error.clone();
        let status = match state {
            hatch::State::Running { status, started } => {
                let label = match status {
                    hatch::Progress::Starting => t("Starting Codex…"),
                    hatch::Progress::Working => t("Codex is creating your pet…"),
                    hatch::Progress::Status(text) => text,
                    hatch::Progress::Cancelling => t("Cancelling pet creation…"),
                    hatch::Progress::Importing => t("Importing the generated pet…"),
                };
                let seconds = started.elapsed().as_secs();
                Some((
                    format!("{label} · {}:{:02}", seconds / 60, seconds % 60),
                    false,
                ))
            }
            hatch::State::Done { name } => Some((
                t("{pet} was added and selected.").replace("{pet}", name),
                false,
            )),
            hatch::State::Failed { message } => Some((message.clone(), true)),
            hatch::State::Cancelled => Some((t("Pet creation cancelled.").to_owned(), false)),
            hatch::State::Idle => None,
        };
        let can_cancel = matches!(
            state,
            hatch::State::Running {
                status: hatch::Progress::Starting
                    | hatch::Progress::Working
                    | hatch::Progress::Status(_),
                ..
            }
        );
        v_flex()
            .pt_3()
            .gap_2()
            .child(div().text_sm().child(t("Create a pet")))
            .child(div().text_xs().text_color(ui::faint()).child(t(
                "Uses the Codex CLI and the hatch-pet skill. It can take about 30 minutes and uses your Codex plan. Your description and any reference image are sent to Codex.",
            )))
            .child(div().text_xs().child(t("Pet description (required)")))
            .child(ui::field().h_auto().py_1p5().child(Textarea::new(&form.description).appearance(false)))
            .child(div().text_xs().child(t("Pet name (optional)")))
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
                            this.pet_hatch.reference = None;
                            this.pet_hatch.picker_error = None;
                            cx.notify();
                        }))))
            )
            .child(h_flex().gap_1()
                .child(Button::new("pet-hatch-start").primary().small()
                    .label(t("Create pet")).disabled(running || empty)
                    .on_click(cx.listener(|this, _, _, cx| {
                        match this.pet_hatch.request(cx) {
                            Ok(request) => {
                                this.pet_hatch.picker_error = None;
                                hatch::start(request, cx);
                            }
                            Err(error) => this.pet_hatch.picker_error = Some(request_error(error)),
                        }
                        cx.notify();
                    })))
                .when(running, |row| row.child(Button::new("pet-hatch-cancel").ghost().small()
                    .label(t("Cancel")).disabled(!can_cancel)
                    .on_click(|_, _, cx| hatch::cancel(cx))))
            )
            .when_some(status, |form, (status, failed)| form.child(
                div().text_xs().text_color(if failed { ui::danger() } else { ui::faint() }).child(status)
            ))
            .when_some(error, |form, error| form.child(div().text_xs().text_color(ui::danger()).child(error)))
    }
}

fn request_error(error: RequestError) -> String {
    match error {
        RequestError::MissingDescription => t("Enter a pet description.").to_owned(),
        RequestError::LongDescription => t("Use at most {max} characters for the pet description.")
            .replace("{max}", &MAX_DESCRIPTION.to_string()),
        RequestError::LongName => t("Use at most {max} characters for the pet name.")
            .replace("{max}", &MAX_NAME.to_string()),
        RequestError::UnsupportedImage => {
            t("Choose a PNG, JPG or WebP reference image.").to_owned()
        }
    }
}

fn pick_reference(window: &mut Window, cx: &mut Context<SettingsView>) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t("Reference image…").into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let result = paths.await;
        let _ = this.update(cx, |this, cx| {
            let form = &mut this.pet_hatch;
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

/// Ask for a pet's folder and import it.
fn import_pet(window: &mut Window, cx: &mut Context<SettingsView>) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(t("Import pet folder…").into()),
    });
    cx.spawn_in(window, async move |_, cx| {
        let Ok(Ok(Some(mut paths))) = paths.await else {
            return;
        };
        let Some(path) = paths.pop() else { return };
        let _ = cx.update(|_, cx| pets::import(path, cx));
    })
    .detach();
}
