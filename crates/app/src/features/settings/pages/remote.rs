//! Configuration › Remote access: the bridge Osdy Code Go connects to.

use gentle_core::remote::protocol::Platform;
use gentle_core::remote::tailscale::Unavailable;
use gentle_core::usage::time::{DAY, civil_from_days};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::super::SettingsView;
use super::super::layout::{control, section};
use crate::features::remote::{self, Missing, Status};
use crate::shared::i18n::t;
use crate::shared::ui;

pub(super) fn render(cx: &mut Context<SettingsView>) -> Div {
    let enabled = remote::enabled(cx);
    let status = remote::status(cx);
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
                    .child(div().text_sm().child(status_text(&status)))
                    .child(div().text_xs().text_color(ui::faint()).child(t(
                        "Osdy Code Go connects through Tailscale: this computer listens only on its Tailscale address, never on your network or the internet.",
                    ))),
            )
            .child(pairing(matches!(status, Status::Listening(_)), cx)),
    )
    .child(paired_phones(cx))
}

fn pairing(listening: bool, cx: &mut Context<SettingsView>) -> Div {
    let Some(url) = remote::pairing_url(cx).map(str::to_owned) else {
        return h_flex().pt_2().child(
            Button::new("remote-pair-phone")
                .small()
                .primary()
                .label(t("Pair a phone"))
                .disabled(!listening)
                .on_click(cx.listener(|_, _, _, cx| remote::open_pairing(cx))),
        );
    };
    let mut actions = h_flex().gap_2().child({
        let url = url.clone();
        Button::new("remote-pair-cancel")
            .small()
            .ghost()
            .label(t("Cancel"))
            .on_click(cx.listener(move |_, _, _, cx| {
                if remote::pairing_url(cx) == Some(url.as_str()) {
                    remote::close_pairing(cx);
                }
            }))
    });
    let mut section = v_flex()
        .items_start()
        .pt_2()
        .gap_2()
        .children(
            remote::pairing_image(cx).map(|image| img(ImageSource::Render(image)).max_w_full()),
        )
        .child(div().text_xs().text_color(ui::faint()).child(t(
            "Scan it with Osdy Code Go. The code works once and expires in 2 minutes.",
        )));
    if let Some(phone) = remote::pending_ask(cx) {
        section = section.child(
            div().text_sm().child(
                t("{name} ({platform}) wants to pair with this computer.")
                    .replace("{platform}", platform_name(phone.platform))
                    .replace("{name}", &phone.name),
            ),
        );
        for (allow, id, label) in [
            (true, "remote-pair-allow", t("Allow")),
            (false, "remote-pair-deny", t("Deny")),
        ] {
            let url = url.clone();
            let button = Button::new(id).small().label(label);
            actions = actions.child(
                (if allow {
                    button.primary()
                } else {
                    button.ghost()
                })
                .on_click(cx.listener(move |_, _, _, cx| {
                    if remote::pairing_url(cx) == Some(url.as_str()) {
                        remote::answer_ask(allow, cx);
                    }
                })),
            );
        }
    }
    section.child(actions)
}

fn paired_phones(cx: &mut Context<SettingsView>) -> Div {
    let phones = remote::paired_devices(cx);
    let section = section(IconName::Smartphone, t("Paired phones")).gap_2();
    section.children(phones.into_iter().map(|phone| {
        let (year, month, day) = civil_from_days((phone.paired_at_ms / 1000) as i64 / DAY);
        let platform = platform_name(phone.platform);
        let id = phone.id;
        h_flex()
            .justify_between()
            .gap_3()
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(div().text_sm().truncate().child(phone.name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(ui::faint())
                            .child(format!("{platform} · {year:04}-{month:02}-{day:02}")),
                    ),
            )
            .child(
                Button::new(ElementId::Name(format!("remote-revoke-{id}").into()))
                    .small()
                    .danger()
                    .label(t("Revoke"))
                    .on_click(cx.listener(move |_, _, _, cx| remote::revoke(&id, cx))),
            )
    }))
}

fn platform_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Android => t("Android"),
        Platform::Ios => t("iOS"),
    }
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
