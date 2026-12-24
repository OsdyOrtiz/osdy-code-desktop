use std::sync::Arc;

use gentle_core::web_browsers::is_web_url;
use gentle_core::whats_new::ReleaseNotes;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use crate::features::app_update::RELEASES_URL;
use crate::shared::{i18n::t, ui};

use super::{Close, Status, WhatsNewView, network::Error};

impl Render for WhatsNewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(kind) = self.holiday {
            return self.render_holiday(kind, window, cx).into_any_element();
        }
        let body = v_flex().p_4().gap_5().text_color(ui::fg());
        let body = match &self.status {
            Status::Loading => body.child(message(t("Loading release notes…"))),
            Status::Loaded(releases) if releases.is_empty() => {
                body.child(message(t("No release notes were provided.")))
            }
            Status::Loaded(releases) => body.children(releases.iter().map(section)),
            Status::Failed(error) => body
                .child(message(t(match error {
                    Error::Unreachable => {
                        "Couldn't reach GitHub. Check your connection and try again."
                    }
                    Error::RateLimited => "GitHub's rate limit was hit; try again in a while.",
                    Error::Missing => "No GitHub release was found for this version.",
                    Error::InvalidResponse => "Couldn't load the release notes from GitHub.",
                })))
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            div().debug_selector(|| "whats-new-retry".into()).child(
                                Button::new("whats-new-retry")
                                    .small()
                                    .ghost()
                                    .label(t("Retry"))
                                    .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                            ),
                        )
                        .child(
                            Button::new("whats-new-releases")
                                .small()
                                .ghost()
                                .label(t("Open releases page"))
                                .on_click(|_, _, cx| cx.open_url(RELEASES_URL)),
                        ),
                ),
        };
        let (veil, panel) = ui::screen(Some(760.));
        veil.occlude()
            .child(ui::pop_in(
                "whats-new-screen",
                panel
                    .w_full()
                    .max_w(rems(760. / 16.))
                    .h(rems(600. / 16.))
                    .track_focus(&self.focus)
                    .debug_selector(|| "whats-new-screen".into())
                    .child(
                        ui::screen_header()
                            .flex_none()
                            .child(
                                Icon::new(IconName::Sparkles)
                                    .small()
                                    .text_color(ui::muted()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t("What's new")),
                            )
                            .children(self.replay.map(|kind| {
                                div().debug_selector(|| "holiday-replay".into()).child(
                                    Button::new("holiday-replay")
                                        .xsmall()
                                        .ghost()
                                        .label(t("Replay greeting"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.holiday = Some(kind);
                                            this.opened = false;
                                            cx.notify();
                                        })),
                                )
                            }))
                            .child(
                                Button::new("whats-new-close")
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(IconName::X))
                                    .tooltip(t("Close"))
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Close))),
                            ),
                    )
                    .child(
                        div()
                            .id("whats-new-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(body),
                    ),
            ))
            .into_any_element()
    }
}

fn section(release: &ReleaseNotes) -> Div {
    let version = release.version.clone();
    let date = release
        .published_at
        .as_deref()
        .and_then(|date| date.split_once('T').map(|(day, _)| day));
    let body = if release.body.trim().is_empty() {
        message(t("No release notes were provided.")).into_any_element()
    } else {
        TextView::markdown(
            SharedString::from(format!("release-notes-{version}")),
            release.body.clone(),
        )
        .selectable(true)
        .style(ui::prose_style())
        .list_style(ui::prose_list_style())
        // Do not let untrusted notes fetch tracking pixels or read files.
        .image_source(|_| {
            ImageSource::Custom(Arc::new(|_, _| {
                Some(Err(ImageCacheError::Asset(
                    "Release note images are disabled".into(),
                )))
            }))
        })
        .on_link_click(|url, _, _, cx| {
            if is_web_url(url) {
                cx.open_url(url);
            }
        })
        .into_any_element()
    };
    v_flex()
        .gap_2()
        .debug_selector(move || format!("whats-new-{version}"))
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .child(t("Osdy Code {version}").replace("{version}", &release.version)),
        )
        .children(date.map(|day| {
            div()
                .text_xs()
                .text_color(ui::muted())
                .child(day.to_owned())
        }))
        .child(body)
}

fn message(text: &'static str) -> Div {
    div().text_sm().text_color(ui::muted()).child(text)
}
