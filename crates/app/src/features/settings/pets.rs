//! The Pet section: on or off, which pet, how big, and importing one.

use gentle_core::pets::{PetSize, PetSource, Settings};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::SettingsView;
use super::layout::{control, section};
use crate::features::pets;
use crate::shared::i18n::t;
use crate::shared::ui;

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
        section(IconName::Cat, t("Pet"))
            .child(control(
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
            ))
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
                        "A Codex-format pet (pet.json and spritesheet.webp) in the window's corner. It follows the visible tab's agent: working, waiting for you, failed or reviewing. Pets come from ~/.codex/pets and from the ones you import.",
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
    }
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
