//! The Osdy Pal studio embedded in Configuration.

#[cfg(any(target_os = "macos", windows))]
use gentle_core::pets::Place;
use std::{collections::HashMap, sync::Arc};

use gentle_core::pets::{DeleteIdentity, PetPackage, PetSize, PetSource, Settings};
use gentle_core::{pet_archive, pet_voice::MessageLevel};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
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
    body_scroll: ScrollHandle,
    library_scroll: ScrollHandle,
    thumbnail_catalog: Option<(u64, Vec<PetPackage>)>,
    thumbnails: HashMap<String, Option<Arc<RenderImage>>>,
    thumbnail_task: Task<()>,
    _changes: [Subscription; 3],
}

impl Studio {
    pub fn new(
        companion: Entity<PetOverlay>,
        body_scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
            body_scroll,
            library_scroll: ScrollHandle::new(),
            thumbnail_catalog: None,
            thumbnails: HashMap::new(),
            thumbnail_task: Task::ready(()),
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

    fn collection_button(&self, cx: &App) -> Button {
        let busy = super::collection::downloading(cx);
        Button::new("pets-collection-open")
            .debug_selector(|| "pets-collection-open".into())
            .secondary()
            .small()
            .flex_shrink_0()
            .label(if busy {
                t("Downloading {collection}…").replace("{collection}", super::collection::NAME)
            } else {
                super::collection::NAME.to_owned()
            })
            .loading(busy)
            .disabled(busy)
            .on_click(|_, window, cx| show_collection_dialog(window, cx))
    }

    fn load_thumbnails(&mut self, cx: &mut Context<Self>) {
        let Some(pets) = cx.try_global::<Pets>() else {
            return;
        };
        if self
            .thumbnail_catalog
            .as_ref()
            .is_some_and(|(scan, packages)| *scan == pets.scan && *packages == pets.packages)
        {
            return;
        }
        if let Some((scan, previous)) = &self.thumbnail_catalog
            && *scan == pets.scan
        {
            self.thumbnails.retain(|id, _| {
                pets.packages
                    .iter()
                    .any(|package| &package.manifest.id == id && previous.contains(package))
            });
        } else {
            // A rescan can replace artwork without changing any manifest field.
            self.thumbnails.clear();
        }
        self.thumbnail_catalog = Some((pets.scan, pets.packages.clone()));
        let pending: Vec<_> = pets
            .packages
            .iter()
            .filter(|package| !self.thumbnails.contains_key(&package.manifest.id))
            .cloned()
            .collect();
        self.thumbnail_task = cx.spawn(async move |this, cx| {
            // Work one sheet at a time, so a long library does not decode
            // many full atlases concurrently. Only an idle frame survives.
            for package in pending {
                let (id, image) = cx
                    .background_executor()
                    .spawn(async move {
                        let image = super::thumbnail(&package);
                        (package.manifest.id, image)
                    })
                    .await;
                if this
                    .update(cx, |this, cx| {
                        this.thumbnails.insert(id, image);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    fn create_button(&self, id: &'static str, cx: &Context<Self>) -> Button {
        let form = self.form.clone();
        Button::new(id)
            .debug_selector(move || id.to_owned())
            .primary()
            .small()
            .icon(Icon::new(IconName::Plus))
            .label(t("Create companion"))
            .disabled(matches!(hatch::state(cx), hatch::State::Running { .. }))
            .on_click(move |_, window, cx| creation::open(form.clone(), window, cx))
    }

    fn preview(&self, picked: Option<&PetPackage>, stacked: bool, cx: &Context<Self>) -> Div {
        let export = picked.cloned();
        let builtin = picked.filter(|pet| pet.source() == PetSource::Builtin);
        let codex = picked
            .filter(|pet| pet.source() == PetSource::Codex)
            .and_then(PetPackage::dir)
            .and_then(std::path::Path::parent);
        studio_card()
            .min_w_0()
            .flex_1()
            .when(stacked, |preview| preview.px_0().bg(ui::screen_bg()))
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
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
                    .children(picked.map(|pet| source_chip(pet.source()))),
            )
            .child(self.stage.clone())
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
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
        studio_card()
            .min_w_0()
            .child(
                h_flex()
                    .debug_selector(|| "pets-library-header".into())
                    .gap_2()
                    .justify_between()
                    .child(v_flex().min_w_0().child(heading(t("Library"))).child(note(
                        t("Companions: {count}").replace("{count}", &packages.len().to_string()),
                    )))
                    .child(
                        Button::new("pets-rescan")
                            .debug_selector(|| "pets-rescan".into())
                            .ghost()
                            .small()
                            .flex_shrink_0()
                            .icon(Icon::new(IconName::RefreshCw))
                            .tooltip(t("Look again"))
                            .accessibility_label(t("Look again"))
                            .on_click(|_, _, cx| super::rescan(cx)),
                    ),
            )
            .when(!packages.is_empty(), |library| {
                library.child(
                    div()
                        .relative()
                        .when(!stacked, |viewport| {
                            // The roster consumes the wheel even at its ends.
                            // Outside it, the page can still scroll when needed.
                            viewport.on_scroll(|_, _, cx| cx.stop_propagation())
                        })
                        .child(
                            v_flex()
                                .id("pets-library-rows")
                                .debug_selector(|| "pets-library-scroll".into())
                                .rounded_lg()
                                .bg(ui::well())
                                .p_1()
                                .when(!stacked, |rows| {
                                    rows.max_h(rems(17.25))
                                        .overflow_y_scroll()
                                        .track_scroll(&self.library_scroll)
                                        .pr_3()
                                })
                                .gap_1()
                                .children(packages.iter().map(|package| {
                                    let selected = picked == Some(package);
                                    let id = package.manifest.id.clone();
                                    let row_id = SharedString::from(format!("pets-library-{id}"));
                                    let selector = row_id.clone();
                                    let name = package.manifest.display_name.clone();
                                    let source = source_chip(package.source());
                                    let check = format!("pets-library-selected-{id}");
                                    let thumbnail = self.thumbnails.get(&id).and_then(Clone::clone);
                                    let thumb_id = id.clone();
                                    Button::new(row_id)
                                        .debug_selector(move || selector.to_string())
                                        .ghost()
                                        .small()
                                        .h_8()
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
                                                    h_flex()
                                                        .size_6()
                                                        .flex_shrink_0()
                                                        .justify_center()
                                                        .map(|slot| match thumbnail {
                                                            Some(image) => slot.child(
                                                                img(ImageSource::Render(image))
                                                                    .debug_selector(move || format!("pets-thumb-{thumb_id}"))
                                                                    .size_full()
                                                                    .object_fit(ObjectFit::Contain),
                                                            ),
                                                            None => slot
                                                                .debug_selector(move || format!("pets-thumb-fallback-{thumb_id}"))
                                                                .child(Icon::new(IconName::PawPrint).xsmall().text_color(ui::muted())),
                                                        }),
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
                        .when(!stacked, |viewport| {
                            viewport.vertical_scrollbar(&self.library_scroll)
                        }),
                )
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
            .child(note(t("Drop a companion folder onto the studio.")))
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
        let appearance = studio_card()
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
        let appearance = appearance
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
        let behavior = studio_card()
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
            }));
        v_flex()
            .min_w_0()
            .gap_2()
            .child(heading(t("Live companion settings")))
            .child(appearance)
            .child(behavior)
            .children(hidden_builtins(cx).map(|hidden| studio_card().child(hidden)))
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
        self.load_thumbnails(cx);
        let picked = super::settings(cx).pick(super::packages(cx));
        // Allow for the Settings rail, gutters, and the previous preview's
        // full width before putting a roster and live settings beside it.
        let stacked = window.viewport_size().width < rems(80.).to_pixels(window.rem_size());
        let library = self
            .library(picked, stacked, cx)
            .when(!stacked, |library| library.w(rems(14.5)).flex_shrink_0());
        let preview = self.preview(picked, stacked, cx);
        let inspector = self
            .inspector(cx)
            .when(!stacked, |inspector| inspector.w(rems(18.)).flex_shrink_0());

        v_flex()
            .id("pets-drop-target")
            .debug_selector(|| "settings-page-osdy-pal".into())
            .w_full()
            .flex_1()
            .min_h_0()
            .gap_3()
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
                    .debug_selector(|| "pets-toolbar".into())
                    .flex_shrink_0()
                    .gap_2()
                    .flex_wrap()
                    .child(self.import_button("pets-import", cx).flex_shrink_0())
                    .child(self.collection_button(cx))
                    .child(self.create_button("pets-create", cx).flex_shrink_0()),
            )
            .child(
                div()
                    .id("pets-settings-body")
                    .debug_selector(|| "pets-settings-body".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.body_scroll)
                    .child(
                        v_flex()
                            .gap_4()
                            .children(self.import_feedback(cx))
                            .when_some(
                                cx.try_global::<Pets>()
                                    .and_then(|pets| match &pets.deletion {
                                        Some(Deletion::Failed(error)) => Some(error),
                                        _ => None,
                                    }),
                                |body, error| {
                                    body.child(
                                        note(format!(
                                            "{}: {error}",
                                            t("Could not delete the companion")
                                        ))
                                        .text_color(ui::danger())
                                        .debug_selector(|| "pets-delete-error".into()),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .items_start()
                                    .when(stacked, |row| row.flex_col().items_stretch())
                                    .child(library)
                                    .child(preview)
                                    .child(inspector),
                            )
                            .children(creation::job(cx))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .child(
                                        note(t("Sources: Imported, Included, and Codex")).flex_1(),
                                    )
                                    .when_some(self.export_notice.as_ref(), |footer, notice| {
                                        footer.child(match notice {
                                            Ok(message) => {
                                                note(message.clone()).text_color(ui::champagne())
                                            }
                                            Err(error) => note(format!(
                                                "{}: {error}",
                                                t("Could not export the companion")
                                            ))
                                            .text_color(ui::danger()),
                                        })
                                    }),
                            ),
                    ),
            )
    }
}

fn show_collection_dialog(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) || super::collection::downloading(cx) {
        return;
    }
    window.open_dialog(cx, |dialog, _, _| {
        let count = super::collection::IDS.len().to_string();
        dialog
            .title(super::collection::NAME)
            .child(
                v_flex()
                    .gap_3()
                    .child(note(
                        t("{count} companions to add to your library together.")
                            .replace("{count}", &count),
                    ))
                    .child(note(
                        t("Source: GitHub release ({release}).")
                            .replace("{release}", super::collection::TAG),
                    ))
                    .child(note(t("About {size} MB to download.").replace(
                        "{size}",
                        &super::collection::DOWNLOAD_MB.to_string(),
                    )))
                    .child(
                        h_flex()
                            .debug_selector(|| "pets-collection-member-list".into())
                            .flex_wrap()
                            .gap_2()
                            .children(super::collection::IDS.map(|id| {
                                // The release ZIP IDs begin with the member's name.
                                let name = id.split_once('-').map_or(id, |(name, _)| name);
                                let name =
                                    format!("{}{}", name[..1].to_ascii_uppercase(), &name[1..]);
                                ui::chip(name.clone(), ui::muted())
                                    .debug_selector(move || name.clone())
                            })),
                    ),
            )
            .footer(
                h_flex()
                    .w_full()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("pets-collection-cancel")
                            .debug_selector(|| "pets-collection-cancel".into())
                            .secondary()
                            .small()
                            .label(t("Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("pets-download-collection")
                            .debug_selector(|| "pets-download-collection".into())
                            .primary()
                            .small()
                            .label(t("Download & install"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                super::collection::download(cx);
                            }),
                    ),
            )
    });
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

fn source_chip(source: PetSource) -> Div {
    match source {
        PetSource::Imported => ui::chip(t("Imported"), ui::muted()),
        PetSource::Builtin => ui::chip(t("Included"), ui::champagne()),
        PetSource::Codex => ui::chip("Codex", ui::champagne()),
    }
    .border_0()
    .flex_shrink_0()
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
    ui::segmented(id, labels, selected, set)
        .debug_selector(move || id.into())
        .flex_wrap()
        .border_0()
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
