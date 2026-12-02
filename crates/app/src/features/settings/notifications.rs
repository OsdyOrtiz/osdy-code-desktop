//! The Notifications section: Gentle Shell's `notifications.json`, shared
//! with the terminal.

use std::path::Path;

use gentle_core::notifications::{self, Alert, BuiltinSound, Change};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::desktop_rpc::ConfigStore;

use super::SettingsView;
use super::layout::{control, row, section};
use crate::shared::i18n::t;
use crate::{features::alerts, shared::ui};

/// Copy for each alert's switch.
fn alert_hint(alert: Alert) -> &'static str {
    t(match alert {
        Alert::TurnEnded => "When a turn finishes (agent.completed).",
        Alert::NeedsYou => "When el Gentleman asks you something (agent.attention).",
        Alert::ContextHigh => "When the context reaches the threshold (context.high).",
    })
}

fn sound_switch(
    id: &'static str,
    on: bool,
    change: impl Fn(bool) -> Change + 'static,
    cx: &mut Context<SettingsView>,
) -> Div {
    ui::segmented(
        id,
        &[t("Off"), t("On")],
        Some(usize::from(on)),
        cx.listener(move |this, index: &usize, _, cx| {
            this.set_notification(change(*index == 1), cx)
        }),
    )
}

fn sound_hint(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(ui::faint()).child(text.into())
}

enum SoundChoice<'a> {
    Builtin(BuiltinSound),
    Custom { value: &'a str, path: &'a str },
}

fn sound_row(
    alert: Alert,
    choice: SoundChoice<'_>,
    selected: Option<&str>,
    writing: bool,
    cx: &mut Context<SettingsView>,
) -> Div {
    let (value, label, icon, path, builtin) = match choice {
        SoundChoice::Builtin(tone) => (
            tone.value(),
            t(match tone {
                BuiltinSound::Success => "Success",
                BuiltinSound::Error => "Error",
                BuiltinSound::Attention => "Attention",
            })
            .into(),
            IconName::Volume2,
            None,
            Some(tone),
        ),
        SoundChoice::Custom { value, path } => (
            value,
            ui::split_path(Path::new(path)).1,
            IconName::Music,
            Some(SharedString::from(path.to_owned())),
            None,
        ),
    };
    let chosen = selected == Some(value);
    let custom = path.is_some();
    let id = builtin.map_or("custom-sound", BuiltinSound::value);
    let value = value.to_owned();
    let row = ui::picker_row(
        id,
        chosen,
        chosen,
        Some(icon),
        div().flex_1().min_w_0().truncate().text_xs().child(label),
    )
    .flex_1()
    .min_w_0()
    .when_some(path, |row, path| {
        row.tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
    })
    .when_some(builtin.filter(|_| !writing && !chosen), |row, tone| {
        row.on_click(cx.listener(move |this, _, _, cx| {
            this.set_notification(Change::BuiltinSound(alert, tone), cx);
        }))
    });

    // Keep preview and remove outside the selection target so neither can save
    // the row's sound by bubbling a click through it.
    h_flex()
        .gap_1()
        .child(row)
        .child(
            Button::new(SharedString::from(format!("preview-{id}")))
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::Play))
                .tooltip(t("Preview sound"))
                .on_click(move |_, _, _| alerts::preview_sound(&value)),
        )
        .when(custom, |row| {
            row.child(
                Button::new("remove-custom-sound")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(t("Remove custom sound"))
                    .disabled(writing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_notification(Change::RestoreSound(alert), cx);
                    })),
            )
        })
}

fn alert_card(
    alert: Alert,
    on: bool,
    selected: Option<&str>,
    writing: bool,
    cx: &mut Context<SettingsView>,
) -> Stateful<Div> {
    ui::card()
        .id(alert.event())
        .gap_2()
        .p_4()
        .child(
            h_flex()
                .justify_between()
                .gap_2()
                .child(ui::section_label(t(alert.label())))
                .child(sound_switch(
                    "alert-enabled",
                    on,
                    move |on| Change::Event(alert, on),
                    cx,
                )),
        )
        .child(sound_hint(alert_hint(alert)))
        .child(
            ui::well_box()
                .font_family(cx.theme().font_family.clone())
                .p_1()
                .gap_0p5()
                .children(BuiltinSound::ALL.map(|tone| {
                    sound_row(alert, SoundChoice::Builtin(tone), selected, writing, cx)
                }))
                .when_some(
                    selected.and_then(|s| s.strip_prefix("file:").map(|p| (s, p))),
                    |list, (value, path)| {
                        list.child(sound_row(
                            alert,
                            SoundChoice::Custom { value, path },
                            selected,
                            writing,
                            cx,
                        ))
                    },
                )
                .child(
                    ui::picker_row(
                        "choose-custom-sound",
                        false,
                        false,
                        Some(IconName::Plus),
                        div().text_xs().child(t("Choose file…")),
                    )
                    .when(!writing, |row| {
                        row.on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_notification_sound(alert, cx);
                        }))
                    }),
                ),
        )
}

/// Feedback for failed notification preference writes.
#[derive(Default)]
pub(super) struct NotificationUiState {
    pub(super) note: Option<String>,
}

impl SettingsView {
    fn choose_notification_sound(&mut self, alert: Alert, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("Choose file…").into()),
        });
        cx.spawn(async move |this, cx| {
            let result = match paths.await {
                Ok(Ok(Some(paths))) => paths
                    .first()
                    .filter(|path| path.is_file())
                    .and_then(|path| notifications::FileSound::new(path))
                    .ok_or_else(|| t("Choose a local audio file with a supported path.")),
                Ok(Ok(None)) => return,
                _ => Err(t("Could not open the sound file picker.")),
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(sound) => this.set_notification(Change::FileSound(alert, sound), cx),
                Err(note) => {
                    this.notifications.note = Some(note.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Gentle Shell's notification policy, shared with the terminal.
    pub(super) fn notifications_section(&self, cx: &mut Context<Self>) -> Div {
        let policy = self.notification_policy();
        let writing = self.shell_config.writing(ConfigStore::Notifications);
        // A store snapshot is authoritative for switches, but its file marker
        // cannot supply a filename or a preview. Resolve only matching local
        // file sounds; never substitute a stale local builtin for the marker.
        let local = Alert::ALL
            .iter()
            .any(|&alert| policy.sound(alert) == Some(notifications::FILE_MARKER))
            .then(alerts::policy);
        let settings = section(IconName::Bell, t("Notifications"))
            .child(row(
                t("Context threshold"),
                t("{percent} % (fixed by Gentle Shell)")
                    .replace("{percent}", &format!("{:.0}", alerts::context_threshold(cx))),
            ))
            .child(control(
                t("Sounds"),
                false,
                sound_switch("alerts-enabled", policy.enabled(), Change::Enabled, cx),
            ))
            .child(sound_hint(t("Master switch, off by default. Off also stops the Dock bounce / taskbar flash while the app is in the background.")));
        let warning = match policy.state {
            notifications::FileState::Invalid => Some(t(
                "notifications.json isn't valid for Gentle Shell, so sounds are off. A change here replaces it with the default preset.",
            )),
            notifications::FileState::Unreadable => Some(t(
                "notifications.json can't be read, so sounds are off. Changing a switch can rewrite it with the default preset.",
            )),
            notifications::FileState::Missing | notifications::FileState::Valid => None,
        };
        v_flex()
            .gap_3()
            .child(settings)
            .children(Alert::ALL.map(|alert| {
                let sound = policy.sound(alert);
                let selected = match sound {
                    Some(notifications::FILE_MARKER) => local
                        .as_ref()
                        .and_then(|local| local.sound(alert))
                        .filter(|sound| sound.starts_with("file:")),
                    selected => selected,
                };
                alert_card(alert, sound.is_some(), selected, writing, cx)
            }))
            .child(
                v_flex()
                    .gap_1()
                    .child(sound_hint(t("Use a .wav file for playback across platforms.")))
                    .child(sound_hint(t(
                        "Same file as /gentle:customize in the terminal. Gentle Shell plays nothing for app tabs (RPC), so the app plays the same tones itself; other events (failures, subagents) keep their terminal settings.",
                    )))
                    .when_some(warning, |d, text| {
                        d.child(div().text_xs().text_color(ui::warning()).child(text))
                    })
                    .when_some(self.notifications.note.clone(), |d, text| {
                        d.child(div().text_xs().text_color(ui::danger()).child(text))
                    })
                    .child(sound_hint(policy.file.display().to_string())),
            )
    }
}
