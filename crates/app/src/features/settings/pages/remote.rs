//! Configuration › Remote access: the bridge Osdy Code Go connects to.

use gentle_core::remote::tailscale::Unavailable;
use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::*;

use super::super::SettingsView;
use super::super::layout::{control, section};
use crate::features::remote::{self, Missing, Status};
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) fn render(cx: &mut Context<SettingsView>) -> Div {
    let enabled = remote::enabled(cx);
    v_flex().gap_3().child(
        section(IconName::Globe, t("Remote access"))
            .child(control(
                t("Listen for Osdy Code Go"),
                false,
                ui::segmented(
                    "remote-access-enabled",
                    &[t("Off"), t("On")],
                    Some(usize::from(enabled)),
                    cx.listener(|_: &mut SettingsView,
                                 index: &usize,
                                 _: &mut Window,
                                 cx: &mut Context<SettingsView>| {
                        remote::set_enabled(*index == 1, cx);
                        cx.notify();
                    }),
                ),
            ))
            .child(
                v_flex()
                    .pt_2()
                    .gap_1()
                    .child(div().text_sm().child(status_text(&remote::status(cx))))
                    .child(div().text_xs().text_color(ui::faint()).child(t(
                        "Osdy Code Go connects through Tailscale: this computer listens only on its Tailscale address, never on your network or the internet.",
                    ))),
            ),
    )
}

fn status_text(status: &Status) -> String {
    match status {
        Status::Off => t("Nothing is listening.").to_owned(),
        Status::Starting => t("Looking for Tailscale…").to_owned(),
        Status::Listening(address) => format!("{} {address}", t("Listening on")),
        Status::Failed { address, error } => {
            format!("{} {address}: {error}", t("Couldn't listen on"))
        }
        Status::Waiting(missing) => {
            let why = match missing {
                Missing::NotInstalled => {
                    t("Tailscale isn't installed on this computer. Install it and sign in.")
                        .to_owned()
                }
                Missing::Failed(error) => format!("{}: {error}", t("Couldn't ask Tailscale")),
                Missing::Unavailable(Unavailable::NotConnected(state)) => {
                    format!("{} ({state}).", t("Tailscale isn't connected"))
                }
                Missing::Unavailable(Unavailable::NoAddress) => {
                    t("Tailscale has no IPv4 address for this computer.").to_owned()
                }
                Missing::Unavailable(Unavailable::Unreadable) => {
                    t("Tailscale answered something unexpected.").to_owned()
                }
            };
            format!("{why} {}", t("Looking again every 30 seconds."))
        }
    }
}
