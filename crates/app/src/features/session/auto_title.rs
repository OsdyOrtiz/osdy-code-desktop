//! Chat titles written by the session's model: the first message of a new
//! conversation asks the same provider and model, in a separate one-shot run
//! (`--print --no-session --no-tools`), for a short title, which becomes the
//! session's name (`set_session_name`) unless the conversation already has
//! one or was replaced meanwhile.

use std::process::Stdio;

use gentle_core::chat_title;
use gentle_core::transcript::Item;
use gpui_kit::*;

use super::SessionView;
use crate::shared::agent_chat::{self, Preference};

impl SessionView {
    /// Asks for a title when `text`, about to be sent, is the first message of
    /// a conversation that has no name yet.
    pub(super) fn name_chat_from(&mut self, text: &str, cx: &mut Context<Self>) {
        // Unit tests drive fake backends: never start a real model run there.
        if cfg!(test) || !agent_chat::get(Preference::AutoChatTitle, cx) {
            return;
        }
        let conversation = self.conversation;
        let first = !self
            .transcript
            .items
            .iter()
            .any(|item| matches!(item, Item::User { .. }));
        if self.titled == Some(conversation)
            || self.session_name.is_some()
            || !first
            || !chat_title::wants_title(text)
        {
            return;
        }
        let Some(model) = self.models.current.clone() else {
            return;
        };
        self.titled = Some(conversation);
        let runs_on = self
            .runs_on
            .clone()
            .unwrap_or_else(|| crate::features::backend::for_tab(&self.cwd));
        let cwd = self.cwd.clone();
        let prompt = chat_title::prompt(text);
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move {
                    let spec = crate::features::backend::launch_spec(&runs_on, &cwd, &[], &[])
                        .map_err(|e| format!("{e:#}"))?;
                    let mut command = spec.print_command([
                        "--print",
                        "--no-session",
                        "--no-tools",
                        "--provider",
                        &model.provider,
                        "--model",
                        &model.id,
                    ]);
                    command.arg(prompt).stdin(Stdio::null());
                    let out = command.output().map_err(|e| e.to_string())?;
                    if !out.status.success() {
                        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                    }
                    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
                })
                .await;
            let title = match reply {
                Ok(reply) => chat_title::parse(&reply),
                Err(err) => {
                    eprintln!("gentle-shell-gpui: could not name the chat: {err}");
                    None
                }
            };
            let Some(title) = title else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                // Another conversation, or a name set while the model wrote:
                // theirs stands.
                if this.conversation == conversation && this.session_name.is_none() {
                    this.rename(title, cx);
                }
            });
        })
        .detach();
    }
}
