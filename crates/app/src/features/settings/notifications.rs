//! The Notifications section: Gentle Shell's `notifications.json`, shared
//! with the terminal.

use gentle_core::notifications;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::desktop_rpc::ConfigStore;

use super::SettingsView;
use super::layout::{row, section};
use crate::shared::i18n::t;
use crate::{features::alerts, shared::ui};

/// Copy for each alert's switch.
fn alert_hint(alert: notifications::Alert) -> &'static str {
    t(match alert {
        notifications::Alert::TurnEnded => "When a turn finishes (agent.completed).",
        notifications::Alert::NeedsYou => "When el Gentleman asks you something (agent.attention).",
        notifications::Alert::ContextHigh => {
            "When the context reaches the threshold (context.high)."
        }
    })
}

/// One Off/On row of the Notifications section.
fn alert_switch(
    id: &'static str,
    label: &'static str,
    on: bool,
    hint: &'static str,
    dim: bool,
    change: impl Fn(bool) -> notifications::Change + 'static,
    cx: &mut Context<SettingsView>,
) -> Div {
    v_flex()
        .pt_2()
        .gap_0p5()
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .w(rems(120. / 16.))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(if dim { ui::faint() } else { ui::muted() })
                        .child(label),
                )
                .child(ui::segmented(
                    id,
                    &[t("Off"), t("On")],
                    Some(usize::from(on)),
                    cx.listener(move |this, index: &usize, _, cx| {
                        this.set_notification(change(*index == 1), cx)
                    }),
                )),
        )
        .child(div().text_xs().text_color(ui::faint()).child(hint))
}

/// Feedback for failed notification preference writes.
#[derive(Default)]
pub(super) struct NotificationUiState {
    pub(super) note: Option<String>,
}

impl SettingsView {
    fn choose_notification_sound(&mut self, alert: notifications::Alert, cx: &mut Context<Self>) {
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
                Ok(sound) => {
                    this.set_notification(notifications::Change::FileSound(alert, sound), cx)
                }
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
        let enabled = policy.enabled();
        let mut card = section(IconName::Bell, t("Notifications"))
            .child(row(t("File"), policy.file.display().to_string()))
            .child(row(
                t("Context threshold"),
                t("{percent} % (fixed by Gentle Shell)")
                    .replace("{percent}", &format!("{:.0}", alerts::context_threshold(cx))),
            ))
            .child(alert_switch(
                "alerts-enabled",
                t("Sounds"),
                enabled,
                t("Master switch, off by default. Off also stops the Dock bounce / taskbar flash while the app is in the background."),
                false,
                notifications::Change::Enabled,
                cx,
            ));
        let writing = self.shell_config.writing(ConfigStore::Notifications);
        for (index, alert) in notifications::Alert::ALL.into_iter().enumerate() {
            let id = match alert {
                notifications::Alert::TurnEnded => "alert-turn-ended",
                notifications::Alert::NeedsYou => "alert-needs-you",
                notifications::Alert::ContextHigh => "alert-context-high",
            };
            let has_sound = policy.sound(alert).is_some();
            card = card.child(
                alert_switch(
                    id,
                    t(alert.label()),
                    has_sound,
                    alert_hint(alert),
                    !enabled,
                    move |on| notifications::Change::Event(alert, on),
                    cx,
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            Button::new(("alert-choose-file", index))
                                .ghost()
                                .small()
                                .label(t("Choose file…"))
                                .disabled(writing)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.choose_notification_sound(alert, cx);
                                })),
                        )
                        .child(
                            Button::new(("alert-test-sound", index))
                                .ghost()
                                .small()
                                .label(t("Test"))
                                .disabled(!has_sound)
                                .on_click(move |_, _, _| alerts::preview(alert)),
                        )
                        .child(
                            Button::new(("alert-restore-sound", index))
                                .ghost()
                                .small()
                                .label(t("Restore default"))
                                .disabled(writing)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_notification(
                                        notifications::Change::RestoreSound(alert),
                                        cx,
                                    );
                                })),
                        ),
                ),
            );
        }
        let warning = match policy.state {
            notifications::FileState::Invalid => Some(t(
                "notifications.json isn't valid for Gentle Shell, so sounds are off. A change here replaces it with the default preset.",
            )),
            notifications::FileState::Unreadable => Some(t(
                "notifications.json can't be read, so sounds are off. Changing a switch can rewrite it with the default preset.",
            )),
            notifications::FileState::Missing | notifications::FileState::Valid => None,
        };
        card.child(
            div().pt_2().text_xs().text_color(ui::faint()).child(t(
                "Use a .wav file for playback across platforms.",
            )),
        )
        .child(
            div().pt_2().text_xs().text_color(ui::faint()).child(t(
                "Same file as /gentle:customize in the terminal. Gentle Shell plays nothing for app tabs (RPC), so the app plays the same tones itself; other events (failures, subagents) keep their terminal settings.",
            )),
        )
        .when_some(warning, |d, text| {
            d.child(div().text_xs().text_color(ui::warning()).child(text))
        })
        .when_some(self.notifications.note.clone(), |d, text| {
            d.child(div().text_xs().text_color(ui::danger()).child(text))
        })
    }
}
