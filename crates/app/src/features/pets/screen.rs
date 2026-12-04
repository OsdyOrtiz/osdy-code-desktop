//! The workspace's Pets studio: a live stage, library, and companion controls.

#[cfg(any(target_os = "macos", windows))]
use gentle_core::pets::Place;
use gentle_core::pets::{PetPackage, PetSize, PetSource, Settings};
use gentle_core::{pet_archive, pet_voice::MessageLevel};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{ImportNotice, PetOverlay, Pets, creation, hatch, is_zip, stage::Stage};
use crate::shared::{i18n::t, ui};

pub struct PetsView {
    focus: FocusHandle,
    stage: Entity<Stage>,
    form: Entity<creation::Form>,
    export_notice: Option<Result<String, String>>,
    exporting: bool,
    picker_error: Option<String>,
    _changes: [Subscription; 2],
}

pub struct PetsEvent;
impl EventEmitter<PetsEvent> for PetsView {}

impl PetsView {
    pub fn new(companion: Entity<PetOverlay>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            focus,
            stage: cx.new(|cx| Stage::new(companion, cx)),
            form: cx.new(|cx| creation::Form::new(window, cx)),
            export_notice: None,
            exporting: false,
            picker_error: None,
            _changes: [
                cx.observe_global::<Pets>(|_, cx| cx.notify()),
                cx.observe_global::<hatch::Hatch>(|_, cx| cx.notify()),
            ],
        }
    }

    fn import_button(&self, id: &'static str, cx: &Context<Self>) -> Button {
        Button::new(id)
            .debug_selector(move || id.to_owned())
            .secondary()
            .small()
            .icon(Icon::new(IconName::FolderOpen))
            .label(t("Import…"))
            .on_click(cx.listener(|_, _, window, cx| show_import_picker(window, cx)))
    }

    fn create_button(&self, id: &'static str, cx: &Context<Self>) -> Button {
        let form = self.form.clone();
        Button::new(id)
            .primary()
            .small()
            .icon(Icon::new(IconName::Plus))
            .label(t("Create pet"))
            .disabled(matches!(hatch::state(cx), hatch::State::Running { .. }))
            .on_click(move |_, window, cx| creation::open(form.clone(), window, cx))
    }

    fn preview(&self, picked: Option<&PetPackage>, cx: &Context<Self>) -> Div {
        let export = picked.cloned();
        v_flex()
            .gap_2()
            .min_w_0()
            .flex_1()
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_1()
                            .child(ui::section_label(t("Current pet")))
                            .child(
                                div().truncate().font_weight(FontWeight::SEMIBOLD).child(
                                    picked
                                        .map_or(t("No pet selected"), |pet| {
                                            pet.manifest.display_name.as_str()
                                        })
                                        .to_owned(),
                                ),
                            ),
                    )
                    .child(
                        Button::new("pets-export")
                            .debug_selector(|| "pets-export".into())
                            .secondary()
                            .small()
                            .flex_shrink_0()
                            .icon(Icon::new(IconName::Upload))
                            .label(t("Export…"))
                            .disabled(picked.is_none() || self.exporting)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(package) = export.clone() {
                                    this.export_pet(package, window, cx);
                                }
                            })),
                    ),
            )
            .child(self.stage.clone())
    }

    fn library(&self, picked: Option<&PetPackage>, cx: &Context<Self>) -> Div {
        let packages = super::packages(cx);
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(heading(t("Library")))
                    .child(
                        Button::new("pets-rescan")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::RefreshCw))
                            .label(t("Look again"))
                            .on_click(|_, _, cx| super::rescan(cx)),
                    ),
            )
            .when(!packages.is_empty(), |library| {
                library
                    .child(note(t("Imported into Osdy Code and found in Codex.")))
                    .child(
                        v_flex()
                            .id("pets-library-rows")
                            .max_h(rems(15.))
                            .overflow_y_scroll()
                            .gap_1()
                            .children(packages.iter().map(|package| {
                                let selected = picked == Some(package);
                                let id = package.manifest.id.clone();
                                let row_id = SharedString::from(format!("pets-library-{id}"));
                                let selector = row_id.clone();
                                let name = package.manifest.display_name.clone();
                                let source = match package.source {
                                    PetSource::Imported => ui::chip(t("Imported"), ui::muted()),
                                    PetSource::Codex => ui::chip("Codex", ui::champagne()),
                                }
                                .border_0()
                                .flex_shrink_0();
                                let check = format!("pets-library-selected-{id}");
                                Button::new(row_id)
                                    .debug_selector(move || selector.to_string())
                                    .ghost()
                                    .small()
                                    .w_full()
                                    .bg(if selected {
                                        ui::raised()
                                    } else {
                                        ui::surface()
                                    })
                                    .tooltip(package.manifest.description.clone())
                                    .accessibility_label(name.clone())
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .w_full()
                                            .child(
                                                Icon::new(IconName::Cat)
                                                    .xsmall()
                                                    .text_color(ui::muted()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_left()
                                                    .child(name),
                                            )
                                            .child(source)
                                            .when(selected, |row| {
                                                row.child(
                                                    div()
                                                        .debug_selector(move || check.clone())
                                                        .child(
                                                            Icon::new(IconName::Check)
                                                                .xsmall()
                                                                .text_color(ui::champagne()),
                                                        ),
                                                )
                                            }),
                                    )
                                    .on_click(move |_, _, cx| {
                                        change_settings(cx, |settings| {
                                            settings.pet = Some(id.clone())
                                        })
                                    })
                            })),
                    )
            })
            .when(packages.is_empty(), |library| {
                library.child(
                    studio_card()
                        .child(heading(t("No pets found yet.")))
                        .child(note(t(
                            "Import a folder or .zip, or make a pet with Codex.",
                        )))
                        .child(
                            h_flex()
                                .gap_2()
                                .flex_wrap()
                                .child(self.import_button("pets-import-empty", cx))
                                .child(self.create_button("pets-create-empty", cx)),
                        ),
                )
            })
            .child(note(t(
                "Drop a .zip or pet folder anywhere in this screen.",
            )))
    }

    fn inspector(&self, cx: &mut Context<Self>) -> Div {
        let settings = super::settings(cx);
        let enabled = settings.enabled;
        let size = settings.size;
        let levels = [
            MessageLevel::All,
            MessageLevel::StatesOnly,
            MessageLevel::None,
        ];
        let messages = settings.messages;
        let sound = settings.sound.enabled;
        #[cfg(any(target_os = "macos", windows))]
        let on_desktop = settings.place == Place::Desktop;
        let inspector = studio_card()
            .child(heading(t("Settings")))
            .child(ui::section_label(t("Show pet")))
            .child(segmented(
                "pets-enabled",
                &[t("Off"), t("On")],
                Some(usize::from(enabled)),
                |i, _, cx| change_settings(cx, |settings| settings.enabled = *i == 1),
            ))
            .child(ui::section_label(t("Size")))
            .child(segmented(
                "pets-size",
                &[t("Small"), t("Medium"), t("Large")],
                PetSize::ALL.iter().position(|option| *option == size),
                |i, _, cx| change_settings(cx, |settings| settings.size = PetSize::ALL[*i]),
            ));
        #[cfg(any(target_os = "macos", windows))]
        let inspector = inspector
            .child(ui::section_label(t("Where")))
            .child(segmented(
                "pets-place",
                &[t("In the window"), t("On the desktop")],
                Some(usize::from(on_desktop)),
                |i, _, cx| {
                    change_settings(cx, |settings| {
                        settings.place = if *i == 1 {
                            Place::Desktop
                        } else {
                            Place::Window
                        }
                    })
                },
            ))
            .child(note(t(
                "Desktop placement is available on macOS and Windows.",
            )));
        inspector
            .child(ui::section_label(t("Messages")))
            .child(segmented(
                "pets-messages",
                &[t("All"), t("States only"), t("None")],
                levels.iter().position(|level| *level == messages),
                move |i, _, cx| change_settings(cx, |settings| settings.messages = levels[*i]),
            ))
            .child(note(t(
                "Use States only or None to hide details when sharing your screen.",
            )))
            .child(ui::section_label(t("Sound")))
            .child(segmented(
                "pets-sound",
                &[t("Off"), t("On")],
                Some(usize::from(sound)),
                |i, _, cx| change_settings(cx, |settings| settings.sound.enabled = *i == 1),
            ))
            .child(note(if cx.reduce_motion() {
                t("Reduced motion is on: the pet holds its resting pose.")
            } else {
                t("Reduced motion follows the app setting.")
            }))
    }

    fn import_feedback(&self, cx: &Context<Self>) -> Option<Div> {
        let state = cx
            .try_global::<Pets>()
            .and_then(|pets| pets.import_notice.clone());
        let (message, failed) = match (self.picker_error.as_ref(), state) {
            (Some(error), _) => (error.clone(), true),
            (_, Some(ImportNotice::Error(error))) => (error, true),
            (_, Some(ImportNotice::Imported(name))) => (
                t("{pet} was added and selected.").replace("{pet}", &name),
                false,
            ),
            _ => return None,
        };
        Some(
            studio_card()
                .debug_selector(move || {
                    if failed {
                        "pets-import-error".into()
                    } else {
                        "pets-import-success".into()
                    }
                })
                .when(failed, |card| {
                    card.child(heading(t("Could not import the pet")).text_color(ui::danger()))
                })
                .child(note(message.clone()).debug_selector(move || message.clone()))
                .child(
                    h_flex()
                        .gap_1()
                        .when(failed, |row| {
                            row.child(self.import_button("pets-import-retry", cx))
                        })
                        .child(
                            Button::new("pets-import-dismiss")
                                .ghost()
                                .small()
                                .label(t("Dismiss"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.picker_error = None;
                                    if cx.has_global::<Pets>() {
                                        cx.update_global::<Pets, _>(|pets, _| {
                                            pets.import_notice = None
                                        });
                                    }
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    fn export_pet(&mut self, package: PetPackage, window: &mut Window, cx: &mut Context<Self>) {
        self.exporting = true;
        self.export_notice = None;
        cx.notify();
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let picked =
            cx.prompt_for_new_path(&directory, Some(&format!("{}.zip", package.manifest.id)));
        cx.spawn_in(window, async move |this, cx| {
            let notice = match picked.await {
                Ok(Ok(Some(path))) if is_zip(&path) => {
                    let task = cx.background_executor().spawn(async move {
                        super::with_store(|| pet_archive::export_package(&package, &path))
                            .map(|()| t("Pet exported as .zip.").to_owned())
                            .map_err(|err| err.to_string())
                    });
                    Some(task.await)
                }
                Ok(Ok(Some(_))) => Some(Err(t("Choose a name ending in .zip.").to_owned())),
                Ok(Err(error)) => Some(Err(error.to_string())),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.exporting = false;
                this.export_notice = notice;
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for PetsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let picked = super::settings(cx).pick(super::packages(cx));
        let stacked = window.viewport_size().width < rems(54.).to_pixels(window.rem_size());
        let sidebar = v_flex()
            .min_w_0()
            .gap_4()
            .when(!stacked, |sidebar| sidebar.w(rems(20.)).flex_shrink_0())
            .child(self.library(picked, cx));
        let preview = self.preview(picked, cx);
        let inspector = self.inspector(cx);
        let (veil, panel) = ui::screen(None);
        let inner = v_flex()
            .id("pets-drop-target")
            .size_full()
            .debug_selector(|| "pets-screen".into())
            .track_focus(&self.focus)
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(ui::surface_hover()))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                match paths.paths() {
                    [path] => {
                        this.picker_error = None;
                        super::import(path.clone(), cx);
                    }
                    [] => return,
                    _ => {
                        this.picker_error =
                            Some(t("Drop one .zip or pet folder at a time.").to_owned())
                    }
                }
                cx.notify();
            }))
            .child(
                ui::screen_header()
                    .flex_wrap()
                    .child(Icon::new(IconName::Cat).small().text_color(ui::muted()))
                    .child(heading(t("Pets")).text_base())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(t("A companion for the visible tab's agent.")),
                    )
                    .child(
                        ui::header_actions()
                            .child(self.import_button("pets-import", cx))
                            .child(self.create_button("pets-create", cx))
                            .child(
                                Button::new("pets-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::X))
                                    .accessibility_label(t("Close"))
                                    .tooltip(t("Close"))
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PetsEvent))),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("pets-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .gap_4()
                    .children(self.import_feedback(cx))
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .items_start()
                            .when(stacked, |row| row.flex_col().items_stretch())
                            .child(preview)
                            .child(sidebar.child(inspector)),
                    )
                    .children(creation::job(cx)),
            )
            .child(
                h_flex()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(ui::border())
                    .child(note(t("Sources: Osdy Code and Codex")).flex_1())
                    .when_some(self.export_notice.as_ref(), |footer, notice| {
                        footer.child(match notice {
                            Ok(message) => note(message.clone()).text_color(ui::champagne()),
                            Err(error) => {
                                note(format!("{}: {error}", t("Could not export the pet")))
                                    .text_color(ui::danger())
                            }
                        })
                    }),
            );
        veil.occlude()
            .child(ui::pop_in("pets-studio", panel.child(inner)))
    }
}

fn change_settings(cx: &mut App, update: impl FnOnce(&mut Settings)) {
    if cx.has_global::<Pets>() {
        let mut settings = super::settings(cx).clone();
        update(&mut settings);
        if &settings != super::settings(cx) {
            super::set(settings, cx);
        }
    }
}

fn studio_card() -> Div {
    ui::card().border_0().p_3().gap_2()
}

fn heading(label: &'static str) -> Div {
    div()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ui::fg())
        .child(label)
}

fn note(label: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(ui::muted()).child(label.into())
}

fn segmented(
    id: &'static str,
    labels: &[&'static str],
    selected: Option<usize>,
    set: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Div {
    div().child(ui::segmented(id, labels, selected, set).border_0())
}

// Several native pickers cannot select both files and directories in one
// dialog. One Import entry offers the two native choice types explicitly.
fn show_import_picker(window: &mut Window, cx: &mut Context<PetsView>) {
    let view = cx.weak_entity();
    window.open_dialog(cx, move |dialog, _, _| {
        let option = |directory, id: &'static str, label: &'static str| {
            let view = view.clone();
            Button::new(id)
                .debug_selector(move || id.to_owned())
                .secondary()
                .small()
                .label(label)
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let _ = view.update(cx, |_, cx| pick_import_path(directory, label, window, cx));
                })
        };
        dialog
            .title(t("Import a pet"))
            .child(note(t(
                "Choose a .zip or a folder with pet.json and its spritesheet.",
            )))
            .footer(
                h_flex()
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .justify_end()
                    .child(option(false, "pets-import-zip", t("Import pet .zip…")))
                    .child(option(true, "pets-import-folder", t("Import pet folder…"))),
            )
    });
}

fn pick_import_path(
    directory: bool,
    label: &'static str,
    window: &mut Window,
    cx: &mut Context<PetsView>,
) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: !directory,
        directories: directory,
        multiple: false,
        prompt: Some(label.into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let result = picked.await;
        let _ = this.update(cx, |this, cx| {
            this.picker_error = match result {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    if directory || is_zip(&path) {
                        super::import(path, cx);
                        None
                    } else {
                        Some(t("Choose a .zip file.").to_owned())
                    }
                }
                Ok(Err(error)) => Some(error.to_string()),
                _ => return,
            };
            cx.notify();
        });
    })
    .detach();
}
