//! The Workspaces section: what closing a workspace's last tab does
//! (`workspace::last_tab`).

use gentle_core::workspaces::LastTabClose;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use super::SettingsView;
use super::layout::{control, section};
use crate::{features::workspace::last_tab, shared::ui};

fn hint(choice: LastTabClose) -> &'static str {
    match choice {
        LastTabClose::Ask => {
            "Closing the last tab of a workspace asks whether to close the workspace too. The only workspace always stays open."
        }
        LastTabClose::CloseWorkspace => {
            "Closing the last tab of a workspace closes the workspace too and shows the previous one. The only workspace always stays open."
        }
        LastTabClose::KeepOpen => "Closing the last tab of a workspace leaves it open and empty.",
    }
}

impl SettingsView {
    pub(super) fn workspaces_section(&self, cx: &mut Context<Self>) -> Div {
        let choice = last_tab::choice(cx);
        section(IconName::LayoutDashboard, "Workspaces")
            .child(control(
                "Last tab closes",
                false,
                ui::segmented(
                    "workspaces-last-tab",
                    &LastTabClose::ALL.map(LastTabClose::label),
                    LastTabClose::ALL.iter().position(|c| *c == choice),
                    cx.listener(|_, index: &usize, _, cx| {
                        last_tab::set_choice(LastTabClose::ALL[*index], cx);
                        cx.notify();
                    }),
                ),
            ))
            .child(
                div()
                    .pt_2()
                    .text_xs()
                    .text_color(ui::faint())
                    .child(hint(choice)),
            )
    }
}
