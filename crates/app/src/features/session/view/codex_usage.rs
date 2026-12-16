//! The owning tab's Codex account usage refreshes (`/osdy-usage`).

use std::time::Instant;

use gentle_core::codex_accounts::{ALL_USAGE_BATCH_TIMEOUT, ALL_USAGE_DISPLAY_TIMEOUT};
use gpui_kit::*;

use crate::features::session::SessionView;

impl SessionView {
    /// `remote`, a phone's `account_usage`, hears `Done` once the batch's
    /// command ran, or at once when a batch is already running or fresh.
    pub(in crate::features::session) fn refresh_codex_usage(
        &mut self,
        force: bool,
        remote: Option<crate::features::session::rpc::RemoteReply>,
        cx: &mut Context<Self>,
    ) {
        if !self.has_codex_usage() {
            return;
        }
        let Some(feed) = self.codex_account_feed() else {
            return;
        };
        let Some(run) = self
            .extension
            .codex_all_usage
            .start(&feed, force, Instant::now())
        else {
            if let Some(reply) = remote {
                let _ = reply.send(crate::features::remote::InventoryReply::Done);
            }
            return;
        };
        for (timeout, display_only) in [
            (ALL_USAGE_DISPLAY_TIMEOUT, true),
            (ALL_USAGE_BATCH_TIMEOUT, false),
        ] {
            let run = run.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(timeout).await;
                let _ = this.update(cx, |this, cx| {
                    if this.extension.codex_all_usage.run_id() == Some(run.as_str()) {
                        if display_only {
                            this.hide_codex_usage_loading(cx);
                        } else {
                            this.observe_codex_all_usage(cx);
                        }
                    }
                });
            })
            .detach();
        }
        self.run_codex_all_usage_command(run, remote, cx);
        cx.notify();
    }

    pub(in crate::features::session) fn hide_codex_usage_loading(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.extension.codex_all_usage.hide_loading() {
            cx.notify();
        }
    }

    pub(in crate::features::session) fn observe_codex_all_usage(&mut self, cx: &mut Context<Self>) {
        if !self.extension.codex_all_usage.live() {
            return;
        }
        let feed = self.codex_account_feed();
        if self
            .extension
            .codex_all_usage
            .observe(feed.as_ref(), Instant::now())
        {
            cx.notify();
        }
    }
}
