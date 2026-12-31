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
use super::state::Preload;
use crate::shared::agent_chat::{self, Preference};

impl SessionView {
    /// Asks for a title when `text`, about to be sent, is the first message of
    /// a new conversation that has no name yet. Before the backend has said
    /// which model it runs (a prompt given at launch), the request waits for
    /// `get_state` (see [`Self::name_chat_when_ready`]).
    pub(super) fn name_chat_from(&mut self, text: &str, cx: &mut Context<Self>) {
        // The title is asked in an ordinary session, which an isolated one's
        // text must not reach.
        if self.isolated.is_some() || !agent_chat::get(Preference::AutoChatTitle, cx) {
            return;
        }
        let key = self.title_key();
        let first = !self
            .transcript
            .items
            .iter()
            .any(|item| matches!(item, Item::User { .. }));
        // A resumed conversation (its history still loading, or kept over a
        // relaunch) is not a new one; one with no message of its own is.
        let resuming =
            self.backend.pending_session.is_some() || !matches!(self.backend.preload, Preload::Off);
        if self.titled == Some(key)
            || self.named_by_hand == Some(key)
            || self.session_name.is_some()
            || resuming
            || !first
            || !chat_title::wants_title(text)
        {
            return;
        }
        self.titled = Some(key);
        self.title_pending = Some((key, text.to_string()));
        self.name_chat_when_ready(cx);
    }

    /// Starts the title request waiting for the session's model and state,
    /// once both are known for this conversation; whether it started. A
    /// saved conversation switched to is only known to be empty once its
    /// `get_state` (`messageCount`) answered: until then the request waits,
    /// and one with any message never asks.
    pub(super) fn name_chat_when_ready(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(key) = self.title_pending.as_ref().map(|(key, _)| *key) else {
            return false;
        };
        if key != self.title_key() || self.named_by_hand == Some(key) || self.session_name.is_some()
        {
            self.title_pending = None;
            return false;
        }
        let messages = match self.state_seen {
            Some((seen, messages)) if seen == key => messages,
            // This conversation's state has not answered yet: wait for it.
            _ => return false,
        };
        let Some(model) = self.models.current.clone() else {
            return false;
        };
        let Some((_, text)) = self.title_pending.take() else {
            return false;
        };
        // `get_state` goes out before the prompt that asks (at launch, after
        // a switch), so any message it counts is history.
        if messages > 0 {
            return false;
        }
        // Unit tests drive fake backends: never start a real model run there.
        if cfg!(test) {
            return true;
        }
        // Which conversation asked: another one (a new folder, a switch) by
        // the time the model answers keeps its own name.
        let file = self.session_file();
        let runs_on = self
            .runs_on
            .clone()
            .unwrap_or_else(|| crate::features::backend::for_tab(&self.cwd));
        let cwd = self.cwd.clone();
        let prompt = chat_title::prompt(&text);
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
            let _ = this.update(cx, |this, cx| this.apply_chat_title(key, file, title, cx));
        })
        .detach();
        true
    }

    /// Which conversation a title is for: replaced (`conversation`) or
    /// started over in another folder (`title_epoch`), it is another one.
    pub(super) fn title_key(&self) -> (u64, u64) {
        (self.conversation, self.title_epoch)
    }

    /// Names the chat `title` when the conversation that asked (`key`, its
    /// session `file`) is still shown and nobody named it meanwhile; whether
    /// it did.
    pub(super) fn apply_chat_title(
        &mut self,
        key: (u64, u64),
        file: Option<std::path::PathBuf>,
        title: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let same = key == self.title_key() && self.session_file() == file;
        if !same || self.named_by_hand == Some(key) || self.session_name.is_some() {
            return false;
        }
        self.send_session_name(title, cx);
        true
    }
}
