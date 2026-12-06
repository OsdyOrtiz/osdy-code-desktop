//! The Osdy Pal studio embedded in Configuration.

#[cfg(any(target_os = "macos", windows))]
use gentle_core::pets::Place;
use gentle_core::pets::{DeleteIdentity, PetPackage, PetSize, PetSource, Settings};
use gentle_core::{pet_archive, pet_voice::MessageLevel};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{
    Disableable as _, Icon, Selectable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Deletion, ImportNotice, PetOverlay, Pets, creation, hatch, is_zip, stage::Stage};
use crate::shared::{
    i18n::{language, t},
    ui,
};

pub(crate) struct Studio {
    stage: Entity<Stage>,
    form: Entity<creation::Form>,
    export_notice: Option<Result<String, String>>,
    exporting: bool,
    picker_error: Option<String>,
    size_slider: Entity<SliderState>,
    _changes: [Subscription; 3],
}

impl Studio {
    pub fn new(companion: Entity<PetOverlay>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let percent = super::size(cx).percent();
        let size_slider = cx.new(|_| {
            SliderState::new()
                .min(PetSize::MIN_PERCENT.into())
                .max(PetSize::MAX_PERCENT.into())
                .step(1.)
                .default_value(f32::from(percent))
        });
        let size_changes = cx.subscribe(&size_slider, |_, _, event: &SliderEvent, cx| {
            let (value, persist) = match event {
                SliderEvent::Change(value) => (value.start(), false),
                SliderEvent::Release(value) => (value.start(), true),
            };
            super::set_size(PetSize::from_percent(value.into()), persist, cx);
        });
        Self {
            stage: cx.new(|cx| Stage::new(companion, cx)),
            form: cx.new(|cx| creation::Form::new(window, cx)),
            export_notice: None,
            exporting: false,
            picker_error: None,
            size_slider,
            _changes: [
                size_changes,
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
            .label(t("Import companion…"))
            .on_click(cx.listener(|_, _, window, cx| show_import_picker(window, cx)))
    }

    fn collection_button(&self, cx: &Context<Self>) -> Button {
        let busy = super::collection::downloading(cx);
        Button::new("pets-download-collection")
            .debug_selector(|| "pets-download-collection".into())
            .secondary()
            .small()
            .flex_shrink_0()
            .icon(Icon::new(IconName::ArrowDown))
            .label(
                t(if busy {
                    "Downloading {collection}…"
                } else {
                    "Download {collection}"
                })
                .replace("{collection}", super::collection::NAME),
            )
            .loading(busy)
            .disabled(busy)
            .on_click(|_, _, cx| super::collection::download(cx))
    }

    fn create_button(&self, id: &'static str, cx: &Context<Self>) -> Button {
        let form = self.form.clone();
        Button::new(id)
            .primary()
            .small()
            .icon(Icon::new(IconName::Plus))
            .label(t("Create companion"))
            .disabled(matches!(hatch::state(cx), hatch::State::Running { .. }))
            .on_click(move |_, window, cx| creation::open(form.clone(), window, cx))
    }

    fn preview(&self, picked: Option<&PetPackage>, cx: &Context<Self>) -> Div {
        let export = picked.cloned();
        let builtin = picked.filter(|pet| pet.source() == PetSource::Builtin);
        let codex = picked
            .filter(|pet| pet.source() == PetSource::Codex)
            .and_then(PetPackage::dir)
            .and_then(std::path::Path::parent);
        v_flex()
            .gap_2()
            .min_w_0()
            .flex_shrink_0()
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(ui::section_label(t("Current companion")))
                            .child(
                                div().truncate().font_weight(FontWeight::SEMIBOLD).child(
                                    picked
                                        .map_or(t("No companion selected"), |pet| {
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
                            .label(t("Export companion…"))
                            .disabled(picked.is_none() || self.exporting)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(package) = export.clone() {
                                    this.export_pet(package, window, cx);
                                }
                            })),
                    )
                    .map(|actions| {
                        if let Some(pet) = builtin {
                            let id = pet.manifest.id.clone();
                            actions.child(
                                Button::new("pets-hide-included")
                                    .debug_selector(|| "pets-hide-included".into())
                                    .secondary()
                                    .small()
                                    .label(t("Hide included companion"))
                                    .on_click(move |_, _, cx| {
                                        change_settings(cx, |settings| {
                                            settings.hidden_builtins.insert(id.clone());
                                        });
                                    }),
                            )
                        } else {
                            actions.child(self.delete_button(picked, cx))
                        }
                    }),
            )
            .when_some(codex, |preview, root| {
                preview.child(
                    note(codex_hint(root)).debug_selector(|| "pets-delete-codex-hint".into()),
                )
            })
            .child(self.stage.clone())
    }

    fn delete_button(&self, picked: Option<&PetPackage>, cx: &App) -> Button {
        let enabled = picked.is_some_and(|pet| pet.source() == PetSource::Imported)
            && !cx.global::<Pets>().deleting();
        let package = picked.cloned();
        ui::click_through(
            Button::new("pets-delete")
                .debug_selector(|| "pets-delete".into())
                .danger()
                .outline()
                .small()
                .flex_shrink_0()
                .icon(Icon::new(IconName::Trash))
                .label(t("Delete companion…"))
                .disabled(!enabled),
            enabled,
            move |_, window, cx| {
                if let Some(package) = package.clone() {
                    super::prepare_delete(package, window, cx);
                }
            },
        )
    }

    fn library(&self, picked: Option<&PetPackage>, stacked: bool, cx: &Context<Self>) -> Div {
        let packages = super::packages(cx);
        let contents = v_flex()
            .gap_2()
            .children(hidden_builtins(cx))
            .when(!packages.is_empty(), |library| {
                library.child(v_flex().gap_1().children(packages.iter().map(|package| {
                    let selected = picked == Some(package);
                    let id = package.manifest.id.clone();
                    let row_id = SharedString::from(format!("pets-library-{id}"));
                    let selector = row_id.clone();
                    let name = package.manifest.display_name.clone();
                    let source = match package.source() {
                        PetSource::Imported => ui::chip(t("Imported"), ui::muted()),
                        PetSource::Builtin => ui::chip(t("Included"), ui::champagne()),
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
                                    Icon::new(IconName::PawPrint)
                                        .xsmall()
                                        .text_color(ui::muted()),
                                )
                                .child(div().flex_1().min_w_0().truncate().text_left().child(name))
                                .child(source)
                                .when(selected, |row| {
                                    row.child(
                                        div().debug_selector(move || check.clone()).child(
                                            Icon::new(IconName::Check)
                                                .xsmall()
                                                .text_color(ui::champagne()),
                                        ),
                                    )
                                }),
                        )
                        .on_click(move |_, _, cx| {
                            change_settings(cx, |settings| settings.pet = Some(id.clone()))
                        })
                })))
            })
            .when(packages.is_empty(), |library| {
                library.child(
                    studio_card()
                        .child(heading(t("No companions found yet.")))
                        .child(note(t("Import a folder, or make a companion with Codex.")))
                        .child(
                            h_flex()
                                .gap_2()
                                .flex_wrap()
                                .child(self.import_button("pets-import-empty", cx))
                                .child(self.create_button("pets-create-empty", cx)),
                        ),
                )
            })
            .child(note(t("Drop a companion folder onto the studio.")));
        v_flex()
            .min_w_0()
            .gap_2()
            .when(!stacked, |library| library.w(rems(20.)).flex_shrink_0())
            .child(
                h_flex()
                    .gap_2()
                    .flex_shrink_0()
                    .flex_wrap()
                    .child(heading(t("Library")))
                    .child(self.collection_button(cx))
                    .child(
                        Button::new("pets-rescan")
                            .ghost()
                            .small()
                            .ml_auto()
                            .icon(Icon::new(IconName::RefreshCw))
                            .label(t("Look again"))
                            .on_click(|_, _, cx| super::rescan(cx)),
                    ),
            )
            .when(!stacked, |library| {
                library.children(self.import_feedback(cx))
            })
            .child(
                div()
                    .id("pets-library-scroll")
                    .debug_selector(|| "pets-library-scroll".into())
                    .when(!stacked, |list| list.flex_1().min_h_0().overflow_y_scroll())
                    .child(contents),
            )
    }

    fn inspector(&self, cx: &mut Context<Self>) -> Div {
        let settings = super::settings(cx);
        let enabled = settings.enabled;
        let size = super::size(cx);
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
            .child(ui::section_label(t("Show companion")))
            .child(segmented(
                "pets-enabled",
                &[t("Off"), t("On")],
                Some(usize::from(enabled)),
                |i, _, cx| change_settings(cx, |settings| settings.enabled = *i == 1),
            ))
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(ui::section_label(t("Size")))
                    .child({
                        let label = format!("{}%", size.percent());
                        note(label.clone()).debug_selector(move || label.clone())
                    }),
            )
            .child(
                div().debug_selector(|| "pets-size-slider".into()).child(
                    Slider::new(&self.size_slider)
                        .horizontal()
                        .accessibility_label(t("Size")),
                ),
            )
            .child(
                h_flex().flex_wrap().gap_1().children(
                    [
                        ("pets-size-small", t("Small")),
                        ("pets-size-medium", t("Medium")),
                        ("pets-size-large", t("Large")),
                    ]
                    .into_iter()
                    .zip(PetSize::ALL)
                    .map(|((id, label), preset)| {
                        Button::new(id)
                            .debug_selector(move || id.into())
                            .small()
                            .secondary()
                            .selected(size == preset)
                            .label(label)
                            .on_click(move |_, _, cx| super::set_size(preset, true, cx))
                    }),
                ),
            );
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
                t("Reduced motion is on: the companion holds its resting pose.")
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
            (_, Some(ImportNotice::Error(error))) => {
                (gentle_core::i18n::tr(language(), &error).to_owned(), true)
            }
            (_, Some(ImportNotice::Imported(name))) => (
                t("{companion} was added and selected.").replace("{companion}", &name),
                false,
            ),
            (_, Some(ImportNotice::Collection(count))) => (
                t("The {collection} collection was added: {count} companions.")
                    .replace("{collection}", super::collection::NAME)
                    .replace("{count}", &count.to_string()),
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
                    card.child(
                        heading(t("Could not import the companion")).text_color(ui::danger()),
                    )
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
                            .map(|()| t("Companion exported as .zip.").to_owned())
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

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let percent = f32::from(super::size(cx).percent());
        if self.size_slider.read(cx).value().start() != percent {
            self.size_slider
                .update(cx, |slider, cx| slider.set_value(percent, window, cx));
        }
        let picked = super::settings(cx).pick(super::packages(cx));
        // Leave room for the navigation rail and for an inspector viewport below
        // the fixed preview. In a compact viewport, scroll the whole studio.
        let viewport = window.viewport_size();
        let rem = window.rem_size();
        let stacked =
            viewport.width < rems(58.).to_pixels(rem) || viewport.height < rems(38.).to_pixels(rem);
        let library = self.library(picked, stacked, cx);
        let preview = self.preview(picked, cx);
        let inspector = v_flex()
            .gap_4()
            .child(self.inspector(cx))
            .children(creation::job(cx));
        let columns = if stacked {
            self.stage.update(cx, Stage::clear_height_limit);
            v_flex()
                .gap_4()
                .child(preview)
                .child(library)
                .child(inspector)
        } else {
            h_flex()
                .flex_1()
                .min_h_0()
                .gap_4()
                .items_stretch()
                .child(library)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .relative()
                        .gap_4()
                        .child(Stage::measure_pane(self.stage.clone()))
                        .child(preview)
                        .child(
                            div()
                                .id("pets-inspector-scroll")
                                .debug_selector(|| "pets-inspector-scroll".into())
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(inspector),
                        ),
                )
        };

        let studio = v_flex()
            .id("pets-drop-target")
            .debug_selector(|| "settings-page-osdy-pal".into())
            .w_full()
            .when(!stacked, |studio| studio.flex_1().min_h_0())
            .gap_4()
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
                            Some(t("Drop one companion folder at a time.").to_owned())
                    }
                }
                cx.notify();
            }))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(self.import_button("pets-import", cx))
                    .child(self.create_button("pets-create", cx)),
            )
            .when(stacked, |studio| studio.children(self.import_feedback(cx)))
            .when_some(
                cx.try_global::<Pets>()
                    .and_then(|pets| match &pets.deletion {
                        Some(Deletion::Failed(error)) => Some(error),
                        _ => None,
                    }),
                |body, error| {
                    body.child(
                        note(format!("{}: {error}", t("Could not delete the companion")))
                            .text_color(ui::danger())
                            .debug_selector(|| "pets-delete-error".into()),
                    )
                },
            )
            .child(columns)
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(note(t("Sources: Imported, Included, and Codex")).flex_1())
                    .when_some(self.export_notice.as_ref(), |footer, notice| {
                        footer.child(match notice {
                            Ok(message) => note(message.clone()).text_color(ui::champagne()),
                            Err(error) => {
                                note(format!("{}: {error}", t("Could not export the companion")))
                                    .text_color(ui::danger())
                            }
                        })
                    }),
            );
        div()
            .id("pets-studio-body")
            .flex_1()
            .min_h_0()
            .when(stacked, |body| body.overflow_y_scroll())
            .when(!stacked, |body| body.flex().flex_col())
            .child(studio)
    }
}

fn hidden_builtins(cx: &App) -> Option<Div> {
    let hidden = &super::settings(cx).hidden_builtins;
    if hidden.is_empty() {
        return None;
    }
    let mut packages = super::builtin::packages()
        .iter()
        .filter(|pet| hidden.contains(&pet.manifest.id))
        .peekable();
    packages.peek()?;
    Some(
        v_flex()
            .gap_1()
            .child(note(t("Hidden included companions")))
            .children(packages.map(|pet| {
                let id = pet.manifest.id.clone();
                let control = format!("pets-show-{id}");
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(pet.manifest.display_name.clone()),
                    )
                    .child(
                        Button::new(SharedString::from(control.clone()))
                            .debug_selector(move || control.clone())
                            .secondary()
                            .small()
                            .label(t("Show again"))
                            .on_click(move |_, _, cx| {
                                change_settings(cx, |settings| {
                                    settings.hidden_builtins.remove(&id);
                                });
                            }),
                    )
            })),
    )
}

fn codex_hint(root: &std::path::Path) -> String {
    t("Lives in {path}; Osdy Code doesn't change it.").replace("{path}", &root.to_string_lossy())
}

pub(super) fn confirm_delete(
    package: PetPackage,
    identity: DeleteIdentity,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    window.open_dialog(cx, move |dialog, _, _| {
        let package = package.clone();
        let identity = identity.clone();
        let prompt = t("Delete companion «{name}»? This removes it from Osdy Code.")
            .replace("{name}", &package.manifest.display_name);
        dialog.title(t("Delete companion")).child(prompt).footer(
            h_flex()
                .w_full()
                .gap_2()
                .justify_end()
                .child(ui::click_through(
                    Button::new("pets-delete-cancel")
                        .debug_selector(|| "pets-delete-cancel".into())
                        .secondary()
                        .small()
                        .label(t("Cancel")),
                    true,
                    |_, window, cx| window.close_dialog(cx),
                ))
                .child(ui::click_through(
                    Button::new("pets-delete-confirm")
                        .debug_selector(|| "pets-delete-confirm".into())
                        .danger()
                        .small()
                        .icon(Icon::new(IconName::Trash))
                        .label(t("Delete companion")),
                    true,
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        super::delete(package.clone(), identity.clone(), cx);
                    },
                )),
        )
    });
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

actions!(osdy_pal_import, [OpenPicker]);

struct ImportKeys;
impl Global for ImportKeys {}

fn show_import_picker(window: &mut Window, cx: &mut Context<Studio>) {
    const KEYS: &str = "OsdyPalImport";
    if !cx.has_global::<ImportKeys>() {
        cx.bind_keys([
            KeyBinding::new("enter", OpenPicker, Some(KEYS)),
            KeyBinding::new("space", OpenPicker, Some(KEYS)),
        ]);
        cx.set_global(ImportKeys);
    }
    let view = cx.weak_entity();
    let focus = cx.focus_handle();
    let needs_focus = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        // Let the dialog mount and claim its focus before focusing Folder.
        if needs_focus.replace(false) {
            let initial_focus = focus.clone();
            window.defer(cx, move |window, cx| {
                if window.has_active_dialog(cx) {
                    window.focus(&initial_focus, cx);
                }
            });
        }
        let view = view.clone();
        let choose = move |window: &mut Window, cx: &mut App| {
            window.close_dialog(cx);
            let _ = view.update(cx, |_, cx| pick_import_folder(window, cx));
        };
        let click = choose.clone();
        let label = t("Folder");
        let hint = t("Contains pet.json and its spritesheet.");
        dialog.title(t("Import a companion")).child(
            div()
                .id(&focus)
                .track_focus(&focus)
                .key_context(KEYS)
                .on_action(move |_: &OpenPicker, window, cx| choose(window, cx))
                .rounded_lg()
                .border_1()
                .border_color(if focus.is_focused(window) {
                    ui::accent()
                } else {
                    ui::accent().opacity(0.)
                })
                .child(
                    Button::new("pets-import-folder")
                        .debug_selector(|| "pets-import-folder".into())
                        .secondary()
                        .w_full()
                        .h_auto()
                        .p_3()
                        .accessibility_label(format!("{label}. {hint}"))
                        .child(
                            h_flex()
                                .w_full()
                                .gap_3()
                                .child(
                                    Icon::new(IconName::FolderOpen)
                                        .small()
                                        .text_color(ui::muted()),
                                )
                                .child(
                                    v_flex()
                                        .min_w_0()
                                        .flex_1()
                                        .text_left()
                                        .child(heading(label).debug_selector(move || label.into()))
                                        .child(note(hint).debug_selector(move || hint.into())),
                                ),
                        )
                        .on_click(move |_, window, cx| click(window, cx)),
                ),
        )
    });
}

fn pick_import_folder(window: &mut Window, cx: &mut Context<Studio>) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(t("Folder").into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let result = picked.await;
        let _ = this.update(cx, |this, cx| {
            this.picker_error = match result {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    super::import(path, cx);
                    None
                }
                Ok(Err(error)) => Some(error.to_string()),
                _ => return,
            };
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::codex_hint;
    use crate::shared::i18n::with_test_language;
    use gentle_core::i18n::Language;
    use gentle_core::pets::codex_pets_dir;

    #[test]
    fn codex_hint_displays_the_actual_store_in_both_languages() {
        let root = codex_pets_dir(Some("custom-codex-home"), None).unwrap();
        let path = root.display();
        with_test_language(Language::English, || {
            assert_eq!(
                codex_hint(&root),
                format!("Lives in {path}; Osdy Code doesn't change it.")
            );
        });
        with_test_language(Language::Spanish, || {
            assert_eq!(
                codex_hint(&root),
                format!("Vive en {path}; Osdy Code no lo modifica.")
            );
        });
    }
}
