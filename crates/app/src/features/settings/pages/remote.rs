//! Configuration › Devices: the bridge Osdy Code Go connects to, pairing a
//! phone (its confirmation is a modal) and the phones already paired.

use std::sync::Arc;

use gentle_core::remote::protocol::Platform;
use gentle_core::remote::route::Route;
use gentle_core::remote::tailscale::Unavailable;
use gentle_core::usage::time::{DAY, civil_from_days};
use gpui_kit::assets::IconName;
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::SettingsView;
use super::super::layout::section;
use crate::features::remote::{self, Missing, RelayStatus, Status};
use crate::shared::i18n::t;
use crate::shared::ui;

/// The latest Osdy Code Go release; its APK is attached there.
const OSDY_CODE_GO_APK: &str = "https://github.com/OsdyOrtiz/osdy-code-go/releases/latest";

pub(super) fn render(apk_qr: Option<Arc<RenderImage>>, cx: &mut Context<SettingsView>) -> Div {
    let enabled = remote::enabled(cx);
    let status = remote::status(cx);
    let route = remote::route(cx);
    let ready = matches!(
        status,
        Status::Listening(_) | Status::Relay(RelayStatus::Waiting)
    );
    v_flex()
        .gap_3()
        .child(hero(enabled, route, &status, cx))
        .child(pairing(ready, route, apk_qr, cx))
        .child(paired_phones(cx))
}

/// The bridge at a glance: what it is, whether it listens, and its switch.
fn hero(enabled: bool, route: Route, status: &Status, cx: &mut Context<SettingsView>) -> Div {
    let (label, color) = status_badge(status);
    let dot = div()
        .size(rems(8. / 16.))
        .flex_none()
        .rounded_full()
        .bg(color);
    ui::card()
        .p_4()
        .gap_3()
        .child(
            h_flex()
                .gap_3()
                .child(icon_tile(
                    Icon::empty().path(crate::shared::assets::DEVICES_ICON),
                    ui::petal(),
                    44.,
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ui::fg())
                                        .child("Osdy Code Go"),
                                )
                                .child(ui::chip(label, color)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(ui::muted())
                                .child(t("Follow your agents from your phone.")),
                        ),
                )
                .child(ui::segmented(
                    "remote-access-enabled",
                    &[t("Off"), t("On")],
                    Some(usize::from(enabled)),
                    cx.listener(
                        |_: &mut SettingsView,
                         index: &usize,
                         _: &mut Window,
                         cx: &mut Context<SettingsView>| {
                            remote::set_enabled(*index == 1, cx);
                            cx.notify();
                        },
                    ),
                )),
        )
        .child(
            h_flex()
                .gap_2()
                .text_sm()
                .text_color(ui::fg())
                .child(
                    if matches!(
                        status,
                        Status::Listening(_)
                            | Status::Relay(RelayStatus::Waiting | RelayStatus::Connected)
                    ) {
                        ui::pulse(dot)
                    } else {
                        dot
                    },
                )
                .child(div().min_w_0().child(status_text(status, route))),
        )
        .child(route_choice(route))
}

/// The route phones take, and who can reach the bridge through it.
fn route_choice(route: Route) -> Div {
    let routes = [Route::Tailscale, Route::Lan];
    v_flex()
        .gap_3()
        .child(
            h_flex()
                .gap_3()
                .justify_between()
                .child(
                    div()
                        .text_sm()
                        .text_color(ui::fg())
                        .child(t("Connect through")),
                )
                .child(
                    ui::segmented(
                        "remote-access-route",
                        &[t("Tailscale"), t("Local network")],
                        routes.iter().position(|choice| *choice == route),
                        move |index, _, cx| remote::set_route(routes[*index], cx),
                    )
                    .debug_selector(|| "remote-access-route".into()),
                ),
        )
        .child(match route {
            Route::Tailscale => h_flex()
                .items_start()
                .gap_2()
                .p_3()
                .rounded_lg()
                .bg(ui::well())
                .child(
                    Icon::new(IconName::ShieldCheck)
                        .small()
                        .text_color(ui::success()),
                )
                .child(div().flex_1().min_w_0().text_xs().text_color(ui::muted()).child(t(
                    "Osdy Code Go connects through Tailscale: this computer listens only on its Tailscale address, never on your network or the internet.",
                ))),
            Route::Lan => warning_note(t(
                "The connection isn't encrypted: anyone on this network could capture a phone's key and control this computer. Use it only on a network you trust.",
            ))
            .debug_selector(|| "remote-lan-warning".into()),
            Route::Relay => div(),
        })
}

/// A tinted box with a warning sign and its text.
fn warning_note(text: &'static str) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(ui::warning().opacity(0.08))
        .border_1()
        .border_color(ui::warning().opacity(0.24))
        .child(
            Icon::new(IconName::TriangleAlert)
                .small()
                .text_color(ui::warning()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(ui::muted())
                .child(text),
        )
}

/// What the phone needs before pairing.
fn first_step(route: Route) -> &'static str {
    match route {
        Route::Tailscale => t("Install Osdy Code Go and join the same Tailscale network."),
        Route::Lan => {
            t("Install Osdy Code Go and join the same Wi-Fi or network as this computer.")
        }
        Route::Relay => t("Install Osdy Code Go. Any internet connection works."),
    }
}

fn pairing(
    ready: bool,
    route: Route,
    apk_qr: Option<Arc<RenderImage>>,
    cx: &mut Context<SettingsView>,
) -> Div {
    let section = section(IconName::Scan, t("Pair a phone"));
    let Some(url) = remote::pairing_url(cx).map(str::to_owned) else {
        let relay_on = remote::enabled(cx) && route == Route::Relay;
        let steps = [
            first_step(route),
            t("Press Pair a phone to show a one-time code."),
            t("Scan it from your phone and allow it on this computer."),
        ];
        return section
            .gap_2()
            .children(
                steps
                    .into_iter()
                    .enumerate()
                    .map(|(index, text)| step(index + 1, text)),
            )
            .child(
                h_flex()
                    .pt_2()
                    .gap_3()
                    .child(
                        Button::new("remote-pair-phone")
                            .small()
                            .primary()
                            .icon(Icon::new(IconName::Scan))
                            .label(t("Pair a phone"))
                            .disabled(!ready)
                            .on_click(cx.listener(|_, _, _, cx| remote::open_pairing(cx))),
                    )
                    .child(
                        Button::new("remote-download-apk")
                            .small()
                            .ghost()
                            .icon(Icon::new(IconName::Download))
                            .label(if apk_qr.is_some() {
                                t("Hide the APK code")
                            } else {
                                t("Get the APK on your phone")
                            })
                            .tooltip(t("Osdy Code Go for Android, latest release"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.apk_qr = match this.apk_qr {
                                    Some(_) => None,
                                    None => remote::qr_image(OSDY_CODE_GO_APK),
                                };
                                cx.notify();
                            })),
                    )
                    // On the internet route the status says what is missing.
                    .when(!ready && !relay_on, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(ui::faint())
                                .child(t("Turn on Osdy Code Go first.")),
                        )
                    }),
            )
            .children(apk_qr.map(apk_qr_panel));
    };
    let waiting = remote::pending_ask(cx).is_some();
    let (color, note) = if waiting {
        (ui::warning(), t("Waiting for your answer…"))
    } else {
        (ui::info(), t("Waiting for the phone…"))
    };
    section.child(
        h_flex()
            .items_start()
            .gap_4()
            .pt_1()
            .children(remote::pairing_image(cx).map(|image| {
                div()
                    .flex_none()
                    .p_2()
                    .rounded_xl()
                    .bg(white())
                    .border_1()
                    .border_color(ui::border())
                    .child(img(ImageSource::Render(image)).size(rems(176. / 16.)))
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui::fg())
                            .child(t("Scan with Osdy Code Go")),
                    )
                    .child(div().text_xs().text_color(ui::muted()).child(t(
                        "Scan it with Osdy Code Go. The code works once and expires in 2 minutes.",
                    )))
                    .child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .text_color(color)
                            .child(ui::pulse(
                                div().size(rems(7. / 16.)).rounded_full().bg(color),
                            ))
                            .child(note),
                    )
                    .child(
                        h_flex().pt_1().child(
                            Button::new("remote-pair-cancel")
                                .small()
                                .ghost()
                                .label(t("Cancel"))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    if remote::pairing_url(cx) == Some(url.as_str()) {
                                        remote::close_pairing(cx);
                                    }
                                })),
                        ),
                    ),
            ),
    )
}

/// The QR to the latest Osdy Code Go release, to download the APK from the phone.
fn apk_qr_panel(image: Arc<RenderImage>) -> Div {
    h_flex()
        .items_start()
        .gap_4()
        .pt_2()
        .child(
            div()
                .flex_none()
                .p_2()
                .rounded_xl()
                .bg(white())
                .border_1()
                .border_color(ui::border())
                .child(img(ImageSource::Render(image)).size(rems(176. / 16.))),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui::fg())
                        .child(t("Scan with your phone's camera")),
                )
                .child(div().text_xs().text_color(ui::muted()).child(t(
                    "It opens the latest Osdy Code Go release on GitHub: download the APK there.",
                )))
                .child(
                    div()
                        .text_xs()
                        .text_color(ui::faint())
                        .child(OSDY_CODE_GO_APK),
                ),
        )
}

fn step(number: usize, text: &'static str) -> Div {
    h_flex()
        .gap_2()
        .child(
            div()
                .size(rems(20. / 16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(ui::petal().opacity(0.14))
                .text_size(rems(11. / 16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ui::petal())
                .child(number.to_string()),
        )
        .child(div().text_sm().text_color(ui::muted()).child(text))
}

fn paired_phones(cx: &mut Context<SettingsView>) -> Div {
    let phones = remote::paired_devices(cx);
    let count = phones.len();
    let section = section(IconName::Smartphone, t("Paired phones")).gap_2();
    if phones.is_empty() {
        return section.child(
            div()
                .py_2()
                .text_sm()
                .text_color(ui::faint())
                .child(t("No paired phones yet.")),
        );
    }
    section
        .child(
            div()
                .text_xs()
                .text_color(ui::faint())
                .child(t("{count} paired").replace("{count}", &count.to_string())),
        )
        .children(phones.into_iter().map(|phone| {
            let (year, month, day) = civil_from_days((phone.paired_at_ms / 1000) as i64 / DAY);
            let id = phone.id;
            h_flex()
                .gap_3()
                .p_2()
                .rounded_lg()
                .bg(ui::well())
                .child(icon_tile(IconName::Smartphone, ui::info(), 32.))
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(ui::fg())
                                        .truncate()
                                        .child(phone.name),
                                )
                                .child(ui::chip(platform_name(phone.platform), ui::info())),
                        )
                        .child(
                            div().text_xs().text_color(ui::faint()).child(
                                t("Paired on {date}")
                                    .replace("{date}", &format!("{year:04}-{month:02}-{day:02}")),
                            ),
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

/// A rounded, tinted square holding an icon: the page's visual anchors.
fn icon_tile(icon: impl Into<Icon>, color: Hsla, size: f32) -> Div {
    div()
        .size(rems(size / 16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_xl()
        .bg(color.opacity(0.14))
        .border_1()
        .border_color(color.opacity(0.28))
        .child(icon.into().size(rems(size * 0.45 / 16.)).text_color(color))
}

/// The pairing confirmation: a modal layer over Configuration while a phone
/// waits for an answer. It is drawn by Configuration itself, so it leaves with
/// the ask (the code expired, pairing was cancelled) and with Configuration
/// (closing it cancels pairing), and never touches other dialogs. Clicks
/// outside it do nothing: the phone waits for Allow or Deny.
pub(in crate::features::settings) fn pair_modal(
    focus: &FocusHandle,
    deny_focus: &FocusHandle,
    cx: &mut Context<SettingsView>,
) -> Option<impl IntoElement + use<>> {
    let phone = remote::pending_ask(cx)?;
    let url = remote::pairing_url(cx)?.to_owned();
    let answer = |allow: bool| {
        let url = url.clone();
        cx.listener(
            move |_: &mut SettingsView, _: &ClickEvent, _: &mut Window, cx| {
                if remote::pairing_url(cx) == Some(url.as_str()) {
                    remote::answer_ask(allow, cx);
                }
            },
        )
    };
    let (deny, allow) = (answer(false), answer(true));
    let platform = platform_name(phone.platform);
    // Over the internet a computer keeps one phone.
    let replaces = remote::route(cx) == Route::Relay
        && remote::paired_devices(cx)
            .iter()
            .any(|device| device.relay.is_some());
    Some(
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p_8()
            .bg(ui::backdrop())
            .occlude()
            .child(ui::pop_in(
                "remote-pair-modal",
                v_flex()
                    .w(rems(420. / 16.))
                    .max_w_full()
                    .rounded_2xl()
                    .border_1()
                    .border_color(ui::border_strong())
                    .bg(ui::popover_bg())
                    .shadow_2xl()
                    .p_5()
                    .gap_4()
                    .child(
                        v_flex()
                            .items_center()
                            .gap_3()
                            .child(icon_tile(IconName::Smartphone, ui::petal(), 56.))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui::fg())
                                    .child(t("Pair this phone?")),
                            )
                            .child(
                                v_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ui::fg())
                                            .child(phone.name.clone()),
                                    )
                                    .child(ui::chip(platform, ui::info())),
                            )
                            .child(
                                div().text_sm().text_color(ui::muted()).text_center().child(
                                    t("{name} ({platform}) wants to pair with this computer.")
                                        .replace("{platform}", platform)
                                        .replace("{name}", &phone.name),
                                ),
                            ),
                    )
                    .child(warning_note(t(
                        "Allow it only if it's your phone. You can revoke it later in Paired phones.",
                    )))
                    .when(replaces, |modal| {
                        modal.child(warning_note(t(
                            "Over the internet this computer keeps one phone: if you allow this one, the one you paired before is revoked.",
                        )))
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .justify_end()
                            .child(
                                Button::new("remote-pair-deny")
                                    .track_focus(deny_focus)
                                    .secondary()
                                    .small()
                                    .label(t("Deny"))
                                    .on_click(deny),
                            )
                            .child(
                                Button::new("remote-pair-allow")
                                    .primary()
                                    .small()
                                    .icon(Icon::new(IconName::Check))
                                    .label(t("Allow"))
                                    .on_click(allow),
                            ),
                    ),
            ))
            .tab_stop(false)
            .focus_trap("remote-pair-trap", focus),
    )
}

/// The bridge's state as a short badge and its color.
fn status_badge(status: &Status) -> (&'static str, Hsla) {
    match status {
        Status::Off => (t("Off"), ui::faint()),
        Status::Starting => (t("Starting"), ui::info()),
        Status::Waiting(_) => (t("Waiting"), ui::warning()),
        Status::Listening(_) => (t("Online"), ui::success()),
        Status::Failed { .. } => (t("Error"), ui::danger()),
        Status::Relay(relay) => match relay {
            RelayStatus::Connecting => (t("Starting"), ui::info()),
            RelayStatus::Waiting | RelayStatus::Connected => (t("Online"), ui::success()),
            RelayStatus::NoLink | RelayStatus::Unreachable => (t("Waiting"), ui::warning()),
            RelayStatus::Refused | RelayStatus::Unavailable(_) => (t("Error"), ui::danger()),
        },
    }
}

fn platform_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Android => t("Android"),
        Platform::Ios => t("iOS"),
    }
}

fn status_text(status: &Status, route: Route) -> String {
    match status {
        Status::Off => t("Nothing is listening.").to_owned(),
        Status::Starting => match route {
            Route::Tailscale => t("Looking for Tailscale…"),
            Route::Lan => t("Looking for this computer's local address…"),
            Route::Relay => t("Connecting to the relay…"),
        }
        .to_owned(),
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
                Missing::NoLocalAddress => {
                    t("Couldn't find this computer's local network address.").to_owned()
                }
            };
            format!("{why} {}", t("Looking again every 30 seconds."))
        }
        Status::Relay(relay) => match relay {
            RelayStatus::NoLink => t("Save the relay link to connect over the internet."),
            RelayStatus::Connecting => t("Connecting to the relay…"),
            RelayStatus::Waiting => t("Connected to the relay, waiting for a phone."),
            RelayStatus::Connected => t("A phone is connected over the internet."),
            RelayStatus::Refused => {
                t("The relay refused this link's key. Ask for the current link and save it.")
            }
            RelayStatus::Unreachable => t("Couldn't connect to the relay. Trying again."),
            RelayStatus::Unavailable(error) => {
                return format!(
                    "{}: {error}",
                    t("Couldn't use this system's credential store")
                );
            }
        }
        .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        Context, IntoElement, Modifiers, ParentElement as _, Render, Styled as _, TestAppContext,
        VisualTestContext, Window, div, point, px,
    };
    use serde_json::json;

    use super::{Missing, Route, Status, first_step, remote, route_choice, status_text};

    struct ChoiceHost;

    impl Render for ChoiceHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().w(px(700.)).child(route_choice(remote::route(cx)))
        }
    }

    #[gpui::test]
    fn choosing_the_local_network_saves_it_and_warns(cx: &mut TestAppContext) {
        let dir = cx.update(|cx| {
            gpui_kit::init(cx);
            remote::install_test_bridge(json!({}), cx)
        });
        let (_, cx) = cx.add_window_view(|_, _| ChoiceHost);
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
            (
                cx.debug_bounds("remote-access-route").expect("the choice"),
                cx.debug_bounds("remote-lan-warning").is_some(),
            )
        };
        let (choice, warned) = draw(cx);
        assert!(!warned, "Tailscale must not warn");

        let at = point(choice.right() - px(12.), choice.center().y);
        cx.simulate_click(at, Modifiers::none());
        assert_eq!(cx.read(remote::route), Route::Lan);
        let saved = std::fs::read_to_string(dir.join("settings.json")).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(saved, json!({"remoteAccessRoute": "lan"}));
        let (choice, warned) = draw(cx);
        assert!(warned, "the local network must warn");

        let at = point(choice.left() + px(12.), choice.center().y);
        cx.simulate_click(at, Modifiers::none());
        assert_eq!(cx.read(remote::route), Route::Tailscale);
        assert!(!draw(cx).1, "back on Tailscale");
    }

    #[test]
    fn the_texts_name_only_the_active_route() {
        let missing = |route| match route {
            Route::Tailscale => Missing::NotInstalled,
            Route::Lan | Route::Relay => Missing::NoLocalAddress,
        };
        let texts = |route| {
            [
                first_step(route).to_owned(),
                status_text(&Status::Starting, route),
                status_text(&Status::Waiting(missing(route)), route),
            ]
        };
        assert!(
            texts(Route::Tailscale)
                .iter()
                .all(|text| text.contains("Tailscale"))
        );
        for route in [Route::Lan, Route::Relay] {
            assert!(!texts(route).iter().any(|text| text.contains("Tailscale")));
        }
    }
}
