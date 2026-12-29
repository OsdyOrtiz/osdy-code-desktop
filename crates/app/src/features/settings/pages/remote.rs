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
use gpui_kit::component::input::{Input, InputEvent, InputState};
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

/// The internet route's relay link and its Save. The link holds the relay's
/// key, so a saved one is never shown again: only its host.
pub(in crate::features::settings) struct RelayField {
    input: Entity<InputState>,
    /// The last Save had something that isn't a relay link.
    invalid: bool,
    _input: Subscription,
}

impl RelayField {
    pub(in crate::features::settings) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://relay.example.com/#…"));
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.save(window, cx);
                }
            });
        Self {
            input,
            invalid: false,
            _input: subscription,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let link = self.input.read(cx).value();
        self.invalid = !remote::set_relay_link(&link, cx);
        if !self.invalid {
            self.input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }
}

impl Render for RelayField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let saved = remote::relay_host(cx);
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_none()
                            .text_sm()
                            .text_color(ui::fg())
                            .child(t("Relay link")),
                    )
                    .child(
                        ui::field()
                            .flex_1()
                            .min_w_0()
                            .h(rems(30. / 16.))
                            .child(Input::new(&self.input).appearance(false).small()),
                    )
                    .child(
                        div().debug_selector(|| "remote-relay-save".into()).child(
                            Button::new("remote-relay-save")
                                .small()
                                .primary()
                                .label(t("Save"))
                                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                        ),
                    ),
            )
            .when(self.invalid, |field| {
                field.child(
                    div()
                        .debug_selector(|| "remote-relay-error".into())
                        .text_xs()
                        .text_color(ui::danger())
                        .child(t(
                            "That isn't a relay link. Paste it whole, exactly as you got it.",
                        )),
                )
            })
            .when_some(saved, |field, host| {
                field.child(
                    div().text_xs().text_color(ui::faint()).child(
                        t("Saved link: {host}. To change it, paste another one.")
                            .replace("{host}", &host),
                    ),
                )
            })
    }
}

pub(super) fn render(
    apk_qr: Option<Arc<RenderImage>>,
    relay: &Entity<RelayField>,
    cx: &mut Context<SettingsView>,
) -> Div {
    let enabled = remote::enabled(cx);
    let status = remote::status(cx);
    let route = remote::route(cx);
    v_flex()
        .gap_3()
        .child(hero(enabled, route, &status, relay, cx))
        .child(pairing(&status, route, apk_qr, cx))
        .child(paired_phones(cx))
}

/// The bridge at a glance: what it is, whether it listens, and its switch.
fn hero(
    enabled: bool,
    route: Route,
    status: &Status,
    relay: &Entity<RelayField>,
    cx: &mut Context<SettingsView>,
) -> Div {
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
        .child(route_choice(route, relay))
}

/// The route phones take, and who can reach the bridge through it.
fn route_choice(route: Route, relay: &Entity<RelayField>) -> Div {
    let routes = [Route::Tailscale, Route::Lan, Route::Relay];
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
                        &[t("Tailscale"), t("Local network"), t("Internet")],
                        routes.iter().position(|choice| *choice == route),
                        move |index, _, cx| remote::set_route(routes[*index], cx),
                    )
                    .debug_selector(|| "remote-access-route".into()),
                ),
        )
        .child(match route {
            Route::Tailscale => safe_note(t(
                "Osdy Code Go connects through Tailscale: this computer listens only on its Tailscale address, never on your network or the internet.",
            )),
            Route::Lan => warning_note(t(
                "The connection isn't encrypted: anyone on this network could capture a phone's key and control this computer. Use it only on a network you trust.",
            ))
            .debug_selector(|| "remote-lan-warning".into()),
            Route::Relay => v_flex()
                .gap_3()
                .child(relay.clone())
                .child(safe_note(t(
                    "Everything you send is encrypted between your phone and this computer. The relay and whoever runs it can't read it; they only see IP addresses, times and sizes. Each computer keeps one phone.",
                )))
                .child(
                    warning_note(t(
                        "A paired phone can run commands on this computer from anywhere. If you lose it, revoke it below.",
                    ))
                    .debug_selector(|| "remote-relay-warning".into()),
                ),
        })
}

/// A quiet box with a shield and its text.
fn safe_note(text: &'static str) -> Div {
    h_flex()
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
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(ui::muted())
                .child(text),
        )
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
        Route::Relay => t(
            "Install a version of Osdy Code Go that supports the internet route. It needs no VPN and no shared network.",
        ),
    }
}

/// Whether a phone can pair now.
fn can_pair(status: &Status) -> bool {
    matches!(
        status,
        Status::Listening(_) | Status::Relay(RelayStatus::Waiting)
    )
}

/// What to do first when no phone can pair.
fn pair_hint(status: &Status) -> Option<&'static str> {
    match status {
        _ if can_pair(status) => None,
        Status::Relay(RelayStatus::Connected) => Some(t(
            "Your phone is connected now. To pair another one, close Osdy Code Go on it or revoke it below.",
        )),
        // The status above already says what is missing.
        Status::Relay(_) => None,
        _ => Some(t("Turn on Osdy Code Go first.")),
    }
}

fn pairing(
    status: &Status,
    route: Route,
    apk_qr: Option<Arc<RenderImage>>,
    cx: &mut Context<SettingsView>,
) -> Div {
    let section = section(IconName::Scan, t("Pair a phone"));
    let Some(url) = remote::pairing_url(cx).map(str::to_owned) else {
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
                            .disabled(!can_pair(status))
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
                    .when_some(pair_hint(status), |row, hint| {
                        row.child(
                            div()
                                .min_w_0()
                                .text_xs()
                                .text_color(ui::faint())
                                .child(hint),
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
            RelayStatus::NoLink => t("Paste your relay link below to connect over the internet."),
            RelayStatus::Connecting => t("Connecting to the relay…"),
            RelayStatus::Waiting => t("Ready: waiting for your phone."),
            RelayStatus::Connected => t("Your phone is connected over the internet."),
            RelayStatus::Refused => t(
                "The relay didn't accept this link's key. Ask whoever runs the relay for the current link and paste it below.",
            ),
            RelayStatus::Unreachable => {
                t("Can't reach the relay. Check your internet connection; it keeps trying.")
            }
            RelayStatus::Unavailable(error) => {
                return t(
                    "Couldn't use this computer's password store ({error}). Turn Osdy Code Go off and on to try again.",
                )
                .replace("{error}", error);
            }
        }
        .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::sync::{Arc, Mutex};

    use gpui::{
        DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, NoopTextSystem,
        PlatformTextSystem, RenderGlyphParams, TestDispatcher, TextRenderingMode,
    };
    use gpui_kit::{
        AppContext as _, Bounds, Context, Entity, IntoElement, Modifiers, ParentElement as _,
        Pixels, Render, Size, Styled as _, TestAppContext, VisualTestContext, Window, div, point,
        px,
    };
    use serde_json::json;

    use super::{
        Missing, RelayField, RelayStatus, Route, Status, first_step, pair_hint, remote,
        route_choice, status_text,
    };

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwd-_8";

    struct ChoiceHost {
        relay: Entity<RelayField>,
    }

    impl Render for ChoiceHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(900.))
                .child(route_choice(remote::route(cx), &self.relay))
        }
    }

    fn choice(cx: &mut TestAppContext) -> (Entity<RelayField>, &mut VisualTestContext) {
        let mut relay = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let field = cx.new(|cx| RelayField::new(window, cx));
            relay = Some(field.clone());
            let host = cx.new(|_| ChoiceHost { relay: field });
            gpui_kit::base::Root::new(host, window, cx)
        });
        (relay.unwrap(), cx)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }

    fn settings(dir: &std::path::Path) -> serde_json::Value {
        let saved = std::fs::read_to_string(dir.join("settings.json")).unwrap();
        serde_json::from_str(&saved).unwrap()
    }

    #[gpui::test]
    fn each_route_is_saved_with_only_its_own_note(cx: &mut TestAppContext) {
        let dir = cx.update(|cx| {
            gpui_kit::init(cx);
            remote::install_test_bridge(json!({}), cx)
        });
        let (_, cx) = choice(cx);
        let shown = |cx: &mut VisualTestContext| {
            draw(cx);
            [
                "remote-lan-warning",
                "remote-relay-warning",
                "remote-relay-save",
            ]
            .map(|selector| cx.debug_bounds(selector).is_some())
        };
        assert_eq!(shown(cx), [false; 3], "Tailscale must not warn");

        for (route, saved, expected) in [
            (Route::Lan, "lan", [true, false, false]),
            (Route::Relay, "relay", [false, true, true]),
            (Route::Tailscale, "tailscale", [false; 3]),
        ] {
            let choice = cx.debug_bounds("remote-access-route").expect("the choice");
            let x = match route {
                Route::Tailscale => choice.left() + px(12.),
                Route::Lan => choice.center().x,
                Route::Relay => choice.right() - px(12.),
            };
            cx.simulate_click(point(x, choice.center().y), Modifiers::none());
            assert_eq!(cx.read(remote::route), route);
            assert_eq!(settings(&dir), json!({"remoteAccessRoute": saved}));
            assert_eq!(shown(cx), expected, "{route:?}");
        }
    }

    /// Records every line of text the windows of a test lay out.
    struct Recorder(NoopTextSystem, Mutex<Vec<String>>);

    impl PlatformTextSystem for Recorder {
        fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
            self.1.lock().unwrap().push(text.to_owned());
            self.0.layout_line(text, size, runs)
        }

        fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> {
            self.0.add_fonts(fonts)
        }

        fn all_font_names(&self) -> Vec<String> {
            self.0.all_font_names()
        }

        fn font_id(&self, font: &Font) -> anyhow::Result<FontId> {
            self.0.font_id(font)
        }

        fn font_metrics(&self, font: FontId) -> FontMetrics {
            self.0.font_metrics(font)
        }

        fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> anyhow::Result<Bounds<f32>> {
            self.0.typographic_bounds(font, glyph)
        }

        fn advance(&self, font: FontId, glyph: GlyphId) -> anyhow::Result<Size<f32>> {
            self.0.advance(font, glyph)
        }

        fn glyph_for_char(&self, font: FontId, ch: char) -> Option<GlyphId> {
            self.0.glyph_for_char(font, ch)
        }

        fn glyph_raster_bounds(
            &self,
            glyph: &RenderGlyphParams,
        ) -> anyhow::Result<Bounds<DevicePixels>> {
            self.0.glyph_raster_bounds(glyph)
        }

        fn rasterize_glyph(
            &self,
            glyph: &RenderGlyphParams,
            bounds: Bounds<DevicePixels>,
        ) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
            self.0.rasterize_glyph(glyph, bounds)
        }

        fn recommended_rendering_mode(&self, font: FontId, size: Pixels) -> TextRenderingMode {
            self.0.recommended_rendering_mode(font, size)
        }
    }

    #[test]
    fn saving_a_relay_link_shows_only_its_host_and_a_wrong_one_changes_nothing() {
        let recorder = Arc::new(Recorder(NoopTextSystem::new(), Mutex::default()));
        let mut cx =
            TestAppContext::build_with_text_system(TestDispatcher::new(0), None, recorder.clone());
        let before = json!({
            "remoteAccessRoute": "relay",
            "remoteAccessRelay": format!("https://old.example.com/#{KEY}"),
        });
        let dir = cx.update(|cx| {
            gpui_kit::init(cx);
            remote::install_test_bridge(before.clone(), cx)
        });
        let (field, cx) = choice(&mut cx);
        let input = field.read_with(cx, |field, _| field.input.clone());
        let value =
            |cx: &mut VisualTestContext| input.read_with(cx, |input, _| input.value().to_string());
        // Everything the page draws, in a new window so none of it is cached.
        let drawn = |cx: &mut VisualTestContext| {
            recorder.1.lock().unwrap().clear();
            draw(choice(cx).1);
            recorder.1.lock().unwrap().join("\n")
        };
        let page = drawn(cx);
        assert!(page.contains("old.example.com"), "{page}");
        assert!(!page.contains(&KEY[..12]), "{page}");
        assert_eq!(value(cx), "");

        // Whether Save left an error on the page.
        let save = |text: &str, enter: bool, cx: &mut VisualTestContext| {
            input.update_in(cx, |input, window, cx| {
                input.set_value(text.to_owned(), window, cx);
                input.focus(window, cx);
            });
            draw(cx);
            if enter {
                cx.simulate_keystrokes("enter");
            } else {
                let button = cx.debug_bounds("remote-relay-save").expect("Save");
                cx.simulate_click(button.center(), Modifiers::none());
            }
            draw(cx);
            cx.debug_bounds("remote-relay-error").is_some()
        };
        for wrong in ["https://new.example.com", ""] {
            assert!(save(wrong, false, cx), "{wrong:?} must show its error");
            assert_eq!(settings(&dir), before);
        }
        for (host, enter) in [("new.example.com:8443", false), ("last.example.com", true)] {
            let link = format!("https://{host}/#{KEY}");
            assert!(!save(&format!(" {link} "), enter, cx), "a valid link");
            assert_eq!(
                settings(&dir),
                json!({"remoteAccessRoute": "relay", "remoteAccessRelay": link})
            );
            assert_eq!(value(cx), "", "the saved link stays in the field");
            let page = drawn(cx);
            assert!(page.contains(host), "{page}");
            assert!(!page.contains(&KEY[..12]), "{page}");
        }
        cx.simulate_keystrokes("cmd-z ctrl-z");
        assert_eq!(value(cx), "", "undo brings the link back");
    }

    #[test]
    fn a_connected_phone_explains_why_another_cannot_pair() {
        let relay = |status| pair_hint(&Status::Relay(status));
        let hint = relay(RelayStatus::Connected).expect("a hint while connected");
        assert!(hint.contains("close Osdy Code Go"), "{hint}");
        // The status itself says what is missing, or nothing is.
        for status in [
            RelayStatus::NoLink,
            RelayStatus::Connecting,
            RelayStatus::Waiting,
            RelayStatus::Refused,
            RelayStatus::Unreachable,
            RelayStatus::Unavailable("locked".into()),
        ] {
            assert_eq!(relay(status.clone()), None, "{status:?}");
        }
        assert_eq!(pair_hint(&Status::Off), Some("Turn on Osdy Code Go first."));
        let listening = Status::Listening("192.168.1.20:47615".parse().unwrap());
        assert_eq!(pair_hint(&listening), None);
    }

    #[test]
    fn the_texts_name_only_the_active_route() {
        let missing = |route| match route {
            Route::Tailscale => Status::Waiting(Missing::NotInstalled),
            Route::Lan => Status::Waiting(Missing::NoLocalAddress),
            Route::Relay => Status::Relay(RelayStatus::NoLink),
        };
        let texts = |route| {
            [
                first_step(route).to_owned(),
                status_text(&Status::Starting, route),
                status_text(&missing(route), route),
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
