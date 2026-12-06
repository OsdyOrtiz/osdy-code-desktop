//! Hosts the companion studio in Configuration without a second overlay.

use gpui_kit::*;

use super::SettingsView;
use crate::features::pets::Studio;

pub(super) fn render(
    settings: &mut SettingsView,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Div {
    let studio = settings.osdy_pal.get_or_insert_with(|| {
        cx.new(|cx| {
            Studio::new(
                settings.companion.clone(),
                settings.body_scroll.clone(),
                window,
                cx,
            )
        })
    });
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(studio.clone())
}
