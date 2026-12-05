//! Agent behavior, permissions, background helpers and generative UI.

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use super::super::{SettingsView, layout::section, snapshot::Snapshot};
use crate::shared::agent_chat::{self, Preference};
use crate::shared::{i18n::t, ui};

pub(super) fn render(
    view: &SettingsView,
    snapshot: &Snapshot,
    cx: &mut Context<SettingsView>,
) -> Div {
    v_flex()
        .gap_3()
        .child(view.gentle_ai_section(snapshot, cx))
        .child(view.agent_ui_section(cx))
        .child(
            section(IconName::MessageSquare, t("Agent chat"))
                .child(chat_switch(
                    Preference::KeepScreenAwake,
                    "keep-screen-awake",
                    t("Keep the screen awake while agents work"),
                    t("Prevents idle sleep and locking while an agent, subagent, or background job is running, where supported."),
                    cx,
                ))
                .child(chat_switch(
                    Preference::ShowGitBranch,
                    "show-chat-git-branch",
                    t("Show the Git branch and worktree in the agent chat"),
                    t("Shows the current branch, and the worktree when the chat runs in a linked one, in the top-left corner of the chat."),
                    cx,
                ))
                .child(chat_switch(
                    Preference::AutoChatTitle,
                    "auto-chat-title",
                    t("Name new chats with the session's model"),
                    t("After the first message, asks the session's model for a short title in a separate request and uses it as the tab's name. A name you set yourself is never replaced."),
                    cx,
                )),
        )
}

fn chat_switch(
    pref: Preference,
    id: &'static str,
    label: &'static str,
    help: &'static str,
    cx: &mut Context<SettingsView>,
) -> Div {
    let on = agent_chat::get(pref, cx);
    v_flex()
        .pt_2()
        .gap_0p5()
        .child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(div().text_sm().text_color(ui::fg()).child(label))
                .child(ui::segmented(
                    id,
                    &[t("Off"), t("On")],
                    Some(usize::from(on)),
                    cx.listener(move |_, index: &usize, _, cx| {
                        agent_chat::set(pref, *index == 1, cx);
                        cx.notify();
                    }),
                )),
        )
        .child(div().text_xs().text_color(ui::faint()).child(help))
}
