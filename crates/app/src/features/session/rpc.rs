//! Requests a tab makes of its backend: the request/response plumbing, the
//! state it reads back, and the commands the UI and window run.

use crate::shared::i18n::t;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use std::{fs, io};

use anyhow::{Context as _, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use pi_rpc::PiProcess;
use pi_rpc::desktop_rpc::{ConfigStore, ConfigWrite, DesktopMethod, ReviewScope};
use serde_json::{Value, json};

use super::state::desktop::config::Applied as ConfigApplied;
use super::state::desktop::design::Applied as DesignApplied;
use super::state::desktop::output::Applied as OutputApplied;
use super::state::desktop::permission::Applied as PermissionApplied;
use super::state::desktop::review::Applied as ReviewApplied;
use super::state::desktop::subscription::Applied as SubscriptionApplied;
use super::state::desktop::supervision::Applied as SupervisionApplied;
use super::state::desktop::{self, Applied as DesktopApplied, Send as DesktopSend};
use super::state::{BackendStatus, HeldAttachments, ModelInfo, Preload};
use super::{SessionEvent, SessionView, attachments, builtins};
use crate::features::browser::CanvasNotice;
use crate::features::profiles::{
    ConfigChange, ConfigFailure, ConfigOutcome, ConfigSupport, ConfigTicket, ProfileApply,
};
use gentle_core::codex_accounts::{self, USAGE_COMMAND, lists_extension_command};
use gentle_core::held_queue::HeldMessage;
use gentle_core::transcript::{Item, NoticeLevel};
use gentle_core::transcript_markdown;

/// How long a Desktop request may stay unanswered before the tab drops it.
/// The extension answers from the same session, so this only fires when
/// something is genuinely wrong.
const DESKTOP_TIMEOUT: Duration = Duration::from_secs(10);

/// The reads that may legitimately take longer: a listing or stats scan
/// reads every session file in scope, a switch replaces the session, an
/// update refresh is bounded by the server's own 15-second deadline, and a
/// status read audits every managed asset file.
const DESKTOP_SLOW_TIMEOUT: Duration = Duration::from_secs(30);

fn desktop_timeout(method: DesktopMethod) -> Duration {
    match method {
        DesktopMethod::ListSessions
        | DesktopMethod::SwitchSession
        | DesktopMethod::GetUsageStats
        | DesktopMethod::GetUpdateStatus
        | DesktopMethod::GetStatus => DESKTOP_SLOW_TIMEOUT,
        _ => DESKTOP_TIMEOUT,
    }
}

/// Whether Pi's `get_commands` answer lists the Gentle Desktop extension. A
/// failed request lists nothing, so its prompt is never sent.
fn discovers_desktop(result: &Result<Value>) -> bool {
    result
        .as_ref()
        .is_ok_and(|data| desktop::registers_desktop(&parse_commands(data)))
}

/// Pi's `get_commands` data as `(name, description)`, skipping anything that is
/// not a named command.
fn parse_commands(data: &Value) -> Vec<(String, String)> {
    data["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|command| {
            Some((
                command["name"].as_str()?.to_string(),
                command["description"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            ))
        })
        .collect()
}

impl SessionView {
    pub(crate) fn codex_account_feed(&self) -> Option<codex_accounts::Feed> {
        let [line] = self
            .extension
            .widgets
            .get(codex_accounts::WIDGET_KEY)?
            .as_slice()
        else {
            return None;
        };
        codex_accounts::parse(line)
    }

    pub(crate) fn mcp_status_feed(&self) -> Option<gentle_core::mcp_status::Feed> {
        use gentle_core::mcp_status;
        if !matches!(self.backend.status, BackendStatus::Ready(_)) {
            return None;
        }
        let [line] = self
            .extension
            .widgets
            .get(mcp_status::WIDGET_KEY)?
            .as_slice()
        else {
            return None;
        };
        mcp_status::parse(line)
    }

    pub(crate) fn has_codex_usage(&self) -> bool {
        self.extension.codex_usage_registered && self.process().is_some()
    }

    pub(crate) fn remote_ready(&self) -> bool {
        self.process()
            .is_some_and(|process| process.transport_ready())
    }

    pub(super) fn process(&self) -> Option<Arc<PiProcess>> {
        match &self.backend.status {
            BackendStatus::Ready(process) => Some(process.clone()),
            _ => None,
        }
    }

    /// Send `command`; `then` runs on the UI thread with the response data.
    /// A response from a backend since replaced (restart, folder change) or
    /// gone is dropped: it belongs to a conversation no longer shown, and its
    /// "exited before answering" is the shutdown the app asked for.
    pub(super) fn request(
        &self,
        command: Value,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<Value>, &mut Context<Self>) + 'static,
    ) {
        let Some(process) = self.process() else {
            return;
        };
        let response = process.request(command);
        self.await_request(&process, response, cx, then);
    }

    // The task holds the response and a weak handle, not the process:
    // closing the tab still stops the backend with a quiet request in flight.
    fn await_request(
        &self,
        process: &Arc<PiProcess>,
        response: impl Future<Output = Result<pi_rpc::Response>> + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<Value>, &mut Context<Self>) + 'static,
    ) {
        let sent_to = Arc::downgrade(process);
        cx.spawn(async move |this, cx| {
            let result = response.await.map(|r| r.data);
            let _ = this.update(cx, |this, cx| {
                let current = matches!(&this.backend.status,
                    BackendStatus::Ready(p) if Weak::as_ptr(&sent_to) == Arc::as_ptr(p));
                if !current {
                    return;
                }
                then(this, result, cx);
                this.sync_view(cx);
                this.sync_chrome(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The response data, or `None` with the error shown in the conversation.
    pub(super) fn report(&mut self, result: Result<Value>) -> Option<Value> {
        match result {
            Ok(data) => Some(data),
            Err(error) => {
                self.transcript
                    .notice(NoticeLevel::Error, format!("{error:#}"));
                None
            }
        }
    }

    /// Act on a Desktop decision: say what failed through the tab's report
    /// path, then send whatever the channel asked for.
    pub(super) fn apply_desktop(&mut self, applied: DesktopApplied, cx: &mut Context<Self>) {
        if let Some(report) = applied.report {
            self.localized_notice(NoticeLevel::Warning, move || report.message());
            cx.notify();
        }
        self.send_desktop(applied.sends, cx);
    }

    /// Act on a supervision decision: say what failed through the tab's report
    /// path, then send whatever the subagent/job channel asked for.
    pub(super) fn apply_supervision(
        &mut self,
        applied: SupervisionApplied,
        cx: &mut Context<Self>,
    ) {
        if let Some(report) = applied.report {
            self.localized_notice(NoticeLevel::Warning, move || report.message());
            cx.notify();
        }
        self.send_desktop(applied.sends, cx);
    }

    /// Act on a subscription decision: say what failed through the tab's report
    /// path (legacy signals are the Usage screen's concern, not a session
    /// error), then send whatever the usage slice asked for.
    pub(super) fn apply_subscription(
        &mut self,
        applied: SubscriptionApplied,
        cx: &mut Context<Self>,
    ) {
        if let Some(report) = applied.report
            && !report.is_legacy()
        {
            self.localized_notice(NoticeLevel::Warning, move || report.message());
            cx.notify();
        }
        self.send_desktop(applied.sends, cx);
    }

    /// Act on a design decision: say what failed (old Shells without the
    /// method stay silent, their legacy canvas path still works), send what
    /// the slice asked for, and hand the canvas notice to the browser flow.
    /// The report never carries the canvas URL; only the notice does.
    pub(super) fn apply_design(&mut self, applied: DesignApplied, cx: &mut Context<Self>) {
        if let Some(report) = applied.report
            && !report.is_legacy()
        {
            self.localized_notice(NoticeLevel::Warning, move || report.message());
            cx.notify();
        }
        self.send_desktop(applied.sends, cx);
        // A gap seen while the design request was in flight is due now that it
        // settled or rolled back: one snapshot, and the canvas re-seeds behind.
        let resync = self.desktop.flush_resync();
        self.send_desktop(resync, cx);
        if let Some(canvas) = applied.notice {
            self.remember_design_preview(&canvas);
            cx.emit(SessionEvent::DesignCanvas(canvas));
        }
    }

    pub(super) fn remember_design_preview(&mut self, canvas: &CanvasNotice) {
        if let CanvasNotice::Open { url, .. } | CanvasNotice::Reopen { url } = canvas {
            self.previews.remember(url);
        }
    }

    /// Act on a config decision: say what failed (old Shells without the
    /// methods stay silent, the Profiles screen keeps its direct-file path),
    /// send what the slice asked for, and wake the screen, which takes its
    /// outcomes and changes from the session. A profile Gentle Shell applied
    /// may have switched this session's orchestrator, so its model is re-read.
    pub(super) fn apply_config(&mut self, applied: ConfigApplied, cx: &mut Context<Self>) {
        if let Some(report) = applied.report
            && !report.is_legacy()
        {
            self.localized_notice(NoticeLevel::Warning, move || report.message());
        }
        if applied.profile_applied {
            self.refresh_model(cx);
        }
        self.send_desktop(applied.sends, cx);
        // A gap seen while the config request was in flight is due now that it
        // settled or rolled back.
        let resync = self.desktop.flush_resync();
        self.send_desktop(resync, cx);
        self.take_profile_outcomes(cx);
        cx.notify();
    }

    /// Send the next queued config request once the channel is free, then
    /// collect the default model and pump the reads queue. Both queues share one slot.
    pub(super) fn sync_config(&mut self, cx: &mut Context<Self>) {
        let applied = self.desktop.config_pump();
        if !applied.sends.is_empty() || applied.report.is_some() {
            self.apply_config(applied, cx);
        }
        if let Some(default) = self.desktop.sync_model_default() {
            self.set_model_default(default, cx);
        }
        self.sync_reads(cx);
    }

    /// Send what an output read decided. Its failures show where the output
    /// or thread would be, never in the conversation.
    pub(super) fn apply_output(&mut self, applied: OutputApplied, cx: &mut Context<Self>) {
        self.send_desktop(applied.sends, cx);
        // A gap seen while the read was in flight is due now that it settled.
        let resync = self.desktop.flush_resync();
        self.send_desktop(resync, cx);
        cx.notify();
    }

    /// Act on a review-mode decision: say what failed, send what the slice
    /// asked for, and redraw the chip and its confirmation.
    pub(super) fn apply_review(&mut self, applied: ReviewApplied, cx: &mut Context<Self>) {
        let failure = applied.report.as_ref().map(|report| report.message());
        if let Some(report) = applied.report {
            self.localized_notice(NoticeLevel::Warning, move || report.message());
        }
        self.send_desktop(applied.sends, cx);
        // A gap seen while the review request was in flight is due now that
        // it settled or rolled back.
        let resync = self.desktop.flush_resync();
        self.send_desktop(resync, cx);
        self.settle_remote_review(failure);
        cx.notify();
    }

    pub(crate) fn remote_job_output(
        &mut self,
        id: String,
        reply: std::sync::mpsc::Sender<crate::features::remote::InventoryReply>,
        cx: &mut Context<Self>,
    ) {
        use crate::features::remote::InventoryReply;
        use gentle_core::remote::protocol::ErrorCode;

        let read = if self.remote_ready() {
            self.desktop.remote_job_output(id, reply.clone())
        } else {
            Err(ErrorCode::NotReady)
        };
        match read {
            Ok(applied) => self.apply_output(applied, cx),
            Err(code) => {
                let message = if code == ErrorCode::Unsupported {
                    "This agent does not offer job output"
                } else {
                    "Job output is not ready"
                };
                let _ = reply.send(InventoryReply::Error(code, message.into()));
            }
        }
    }

    /// One redacted read of a helper this session's remote activity lists;
    /// any other id is not this session's to read.
    pub(crate) fn remote_subagent_activity(
        &mut self,
        id: String,
        reply: std::sync::mpsc::Sender<crate::features::remote::InventoryReply>,
        cx: &mut Context<Self>,
    ) {
        use crate::features::remote::InventoryReply;
        use gentle_core::remote::protocol::ErrorCode;

        if !self.remote_activity().lists_subagent(&id) {
            let _ = reply.send(InventoryReply::Error(
                ErrorCode::NotFound,
                format!("No subagent {id}"),
            ));
            return;
        }
        let read = if self.remote_ready() {
            self.desktop.remote_subagent_activity(id, reply.clone())
        } else {
            Err(ErrorCode::NotReady)
        };
        match read {
            Ok(applied) => self.apply_output(applied, cx),
            Err(code) => {
                let message = if code == ErrorCode::Unsupported {
                    "This agent does not offer subagent activity"
                } else {
                    "Subagent activity is not ready"
                };
                let _ = reply.send(InventoryReply::Error(code, message.into()));
            }
        }
    }

    /// Send an owed job output or thread read once the channel is free.
    pub(super) fn sync_output(&mut self, cx: &mut Context<Self>) {
        let applied = self.desktop.output_pump();
        if !applied.sends.is_empty() {
            self.apply_output(applied, cx);
        }
    }

    /// Bring what the session feed's sections drive up to date: the todo
    /// island (the feed's list wins over tool results while it reports one)
    /// and the context meter. The phase, a pending question and Pi's
    /// built-in commands are read from the sections where they are drawn.
    #[cfg(test)]
    pub(super) fn sync_sections(&mut self, cx: &mut Context<Self>) {
        self.sync_sections_if_context(true, cx);
    }

    pub(super) fn sync_sections_if_context(
        &mut self,
        context_changed: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.desktop.take_sections_changed() {
            return;
        }
        let sections = self.desktop.sections();
        let todo = sections.todo();
        let context = sections.context().map(|context| {
            context.map(|context| (context.percent, context.tokens, context.window))
        });
        let question = sections.question_pending();
        if let Some(tasks) = todo {
            self.todo.apply(tasks);
        }
        if context_changed && let Some(context) = context {
            let (percent, tokens, window) = context.unwrap_or((None, None, None));
            self.usage.context_window = window;
            if self.usage.context_estimated && percent.is_none() && tokens.is_none() {
                let estimated_percent = self
                    .usage
                    .context_tokens
                    .zip(window.filter(|w| *w > 0))
                    .map(|(tokens, window)| tokens as f64 * 100.0 / window as f64);
                self.set_context_percent(estimated_percent, cx);
            } else {
                self.usage.context_revision = self.usage.context_revision.wrapping_add(1);
                self.usage.context_estimated = false;
                self.usage.context_tokens = tokens;
                self.set_context_percent(percent, cx);
            }
        }
        if question {
            // Mention the question once its grace ran out, unless the app
            // shows it as a dialog by then.
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(desktop::sections::QUESTION_GRACE)
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        cx.notify();
    }

    /// Send what the review slice owes once the channel is free.
    pub(super) fn sync_review(&mut self, cx: &mut Context<Self>) {
        let applied = self.desktop.review_pump();
        if !applied.sends.is_empty() || applied.report.is_some() {
            self.apply_review(applied, cx);
        }
    }

    /// Ask Gentle Shell to turn reviews on or off for `scope`. Nothing is
    /// written yet: it answers the confirmation the human sees first.
    pub(super) fn request_review_mode(
        &mut self,
        enabled: bool,
        scope: ReviewScope,
        cx: &mut Context<Self>,
    ) {
        if self.desktop.review_request(enabled, scope) {
            self.sync_review(cx);
        }
        cx.notify();
    }

    /// The human approved the confirmation: resend with its token.
    pub(super) fn confirm_review_mode(&mut self, cx: &mut Context<Self>) {
        if self.desktop.review_confirm() {
            self.sync_review(cx);
        }
        cx.notify();
    }

    /// The human declined the confirmation: nothing is resent.
    pub(super) fn dismiss_review_mode(&mut self, cx: &mut Context<Self>) {
        self.desktop.review_dismiss();
        cx.notify();
    }

    /// Read the switch again: a change made in the TUI emits no event.
    pub(super) fn refresh_review_mode(&mut self, cx: &mut Context<Self>) {
        self.desktop.review_refresh();
        self.sync_review(cx);
    }
    /// Whether the Profiles screen edits this tab's config over Desktop RPC,
    /// waits for the probe, or keeps its direct-file path. No backend to ask
    /// (it failed or exited) is the direct-file path too: there is no writer
    /// to race.
    pub(crate) fn config_support(&self) -> ConfigSupport {
        match self.backend.status {
            BackendStatus::Failed(_) | BackendStatus::FolderMissing | BackendStatus::Exited(_) => {
                ConfigSupport::Legacy
            }
            BackendStatus::Starting | BackendStatus::Ready(_) => self.desktop.config_support(),
        }
    }

    /// Read one config store over the channel; the answer arrives as an
    /// outcome for the returned ticket.
    pub(crate) fn config_get(
        &mut self,
        store: ConfigStore,
        cx: &mut Context<Self>,
    ) -> Result<ConfigTicket, ConfigFailure> {
        let ticket = self.desktop.config_get(store)?;
        self.sync_config(cx);
        Ok(ticket)
    }

    /// Replace one config store (or pin layer) guarded by the `writeRevision`
    /// last read; the answer arrives as an outcome for the returned ticket.
    pub(crate) fn config_set(
        &mut self,
        write: ConfigWrite,
        expected_revision: String,
        cx: &mut Context<Self>,
    ) -> Result<ConfigTicket, ConfigFailure> {
        let ticket = self.desktop.config_set(write, expected_revision)?;
        self.sync_config(cx);
        Ok(ticket)
    }

    /// Whether this tab's Gentle Shell applies saved profiles itself
    /// (`apply_profile`); otherwise the Profiles screen applies them on its
    /// own, as before.
    pub(crate) fn profile_apply_supported(&self) -> bool {
        matches!(self.backend.status, BackendStatus::Ready(_))
            && self.desktop.profile_apply_supported()
    }

    /// Ask Gentle Shell to apply a saved profile; the answer arrives as an
    /// outcome for the returned ticket.
    pub(crate) fn config_apply_profile(
        &mut self,
        request: ProfileApply,
        cx: &mut Context<Self>,
    ) -> Result<ConfigTicket, ConfigFailure> {
        let ticket = self.desktop.config_apply_profile(request)?;
        self.sync_config(cx);
        Ok(ticket)
    }

    /// The profile this session is bound to: Gentle Shell's own
    /// `get_profile_binding` answer (an explicit binding) where it offers
    /// that read; otherwise what its `apply_profile` reported, or what the
    /// Profiles screen applied on an older Shell. Forgotten with the session
    /// (new, resumed, or a replaced backend).
    pub(crate) fn session_profile(&self) -> Option<&str> {
        self.desktop.session_profile()
    }

    /// Record a session binding made or cleared outside `apply_profile`.
    pub(crate) fn set_session_profile(&mut self, profile: Option<String>, cx: &mut Context<Self>) {
        self.desktop.set_session_profile(profile);
        cx.notify();
    }

    /// Use a saved profile in this session without `apply_profile` (an
    /// older Shell): bind it here and switch the orchestrator to its model;
    /// helpers keep the routing the session started with.
    pub(crate) fn use_profile_on_orchestrator(
        &mut self,
        profile: String,
        model: Option<(String, String)>,
        thinking: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let note = t("Profile “{profile}” applied to this session's orchestrator; helpers keep the routing this session started with.").replace("{profile}", &profile);
        self.note(note, cx);
        self.set_session_profile(Some(profile), cx);
        if let Some((provider, id)) = model {
            self.send_command(
                json!({"type": "set_model", "provider": provider, "modelId": id}),
                cx,
            );
        }
        if let Some(level) = thinking {
            self.send_command(json!({"type": "set_thinking_level", "level": level}), cx);
        }
    }

    /// Whether this tab's Gentle Shell clears the session binding itself
    /// (`clear_profile_binding`); otherwise the Profiles screen sends
    /// `/gentle:profiles clear` as before.
    pub(crate) fn binding_clear_supported(&self) -> bool {
        matches!(self.backend.status, BackendStatus::Ready(_))
            && self.desktop.binding_clear_supported()
    }

    /// Ask Gentle Shell to clear this session's binding; the answer arrives
    /// as a [`ConfigOutcome::Cleared`] for the returned ticket.
    pub(crate) fn clear_profile_binding(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<ConfigTicket, ConfigFailure> {
        let ticket = self.desktop.config_clear_binding()?;
        self.sync_config(cx);
        Ok(ticket)
    }

    /// The answers to config tickets since the last call (the Profiles
    /// screen's to take).
    pub(crate) fn take_config_outcomes(&mut self) -> Vec<(ConfigTicket, ConfigOutcome)> {
        self.desktop.take_config_outcomes()
    }

    /// The stores that changed (or may have) since the last call.
    pub(crate) fn take_config_changes(&mut self) -> Vec<ConfigChange> {
        self.desktop.take_config_changes()
    }

    /// The Usage screen's snapshot of this session's subscription usage. Pure
    /// read: the screen decides how to render, never this session.
    pub(crate) fn subscription_snapshot(&self) -> super::state::desktop::subscription::Snapshot {
        self.desktop.subscription_snapshot()
    }

    /// Ask the server for the whole-account subscription usage once (the Usage
    /// screen opened). Idempotent: a later call is a no-op.
    pub(crate) fn subscription_seed(&mut self, cx: &mut Context<Self>) {
        let applied = self.desktop.subscription_seed();
        self.send_desktop(applied.sends, cx);
    }

    /// Refresh the whole-account subscription usage (the Usage screen's
    /// refresh button).
    pub(crate) fn subscription_refresh(&mut self, cx: &mut Context<Self>) {
        let applied = self.desktop.subscription_refresh();
        self.send_desktop(applied.sends, cx);
    }

    /// Reset the Gentle Desktop channel when the conversation or the backend
    /// changes. It forgets the old session's pending request and event
    /// baseline (without rewinding request ids) and returns the channel to
    /// Idle, so the `refresh_state` that follows re-probes capabilities and
    /// the supervision lists re-seed exactly once behind it. The permission
    /// slice keeps its confirmed mode; its capabilities are refreshed by the
    /// same re-probe. The subscription and design slices are reset with the
    /// channel; the design canvas re-seeds once behind the new probe. The
    /// profile picker takes its own `Dropped` tickets; the Profiles screen
    /// keeps the rest.
    pub(super) fn reset_desktop_channel(&mut self, cx: &mut Context<Self>) {
        self.remote_mode_reply = None;
        self.remote_review.wait = None;
        self.desktop.reset();
        self.take_profile_outcomes(cx);
    }

    /// Cancel one running background job over `cancel_job`. There is no job
    /// start method and no restart: only the running job the user picked is
    /// affected, and the server's answer is the truth.
    pub(super) fn cancel_running_job(&mut self, id: String, cx: &mut Context<Self>) {
        let applied = self.desktop.cancel_job(id);
        self.apply_supervision(applied, cx);
    }

    /// The phone's `cancel_job`: the job row's cancel button. The job's end
    /// reaches the phone in its activity, as it reaches the desktop's list.
    pub(crate) fn remote_cancel_job(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
    ) -> crate::features::remote::InventoryReply {
        use crate::features::remote::InventoryReply;
        use gentle_core::remote::protocol::ErrorCode;
        if !self.remote_ready() {
            return InventoryReply::Error(ErrorCode::NotReady, "The agent isn't ready".into());
        }
        if !self.desktop.cancel_job_supported() {
            return InventoryReply::Error(
                ErrorCode::Unsupported,
                "This agent can't stop background jobs".into(),
            );
        }
        self.cancel_running_job(id, cx);
        InventoryReply::Done
    }

    pub(super) fn remote_mode_rejected(
        report: Option<&desktop::permission::Report>,
    ) -> crate::features::remote::InventoryReply {
        use gentle_core::remote::protocol::ErrorCode;
        if matches!(report, Some(desktop::permission::Report::UnsupportedMethod)) {
            crate::features::remote::InventoryReply::Error(
                ErrorCode::Unsupported,
                "The agent rejected the permission change".into(),
            )
        } else {
            crate::features::remote::InventoryReply::Error(
                ErrorCode::NotReady,
                "The agent didn't complete the permission change".into(),
            )
        }
    }

    /// Act on a permission decision: say what failed or warn about a default
    /// that could not be saved, then send whatever the permission slice asked
    /// for and reflect the server-confirmed mode into the picker.
    pub(super) fn apply_permission(&mut self, applied: PermissionApplied, cx: &mut Context<Self>) {
        if let Some(report) = applied.report {
            self.localized_notice(NoticeLevel::Warning, move || report.message());
            cx.notify();
        }
        self.send_desktop(applied.sends, cx);
        // A gap seen while this request was in flight is due now that it
        // settled or rolled back: ask the channel for a fresh snapshot once.
        let resync = self.desktop.flush_resync();
        self.send_desktop(resync, cx);
        self.sync_permission_ui(cx);
    }

    /// The server's confirmed permission state is truth: move the picker's
    /// live and default modes only from it, never optimistically from the
    /// request the user just picked.
    fn sync_permission_ui(&mut self, cx: &mut Context<Self>) {
        let confirmed = self.permission.confirmed();
        let mut changed = false;
        if let Some(mode) = confirmed.mode.map(super::from_desktop_mode)
            && self.mode != Some(mode)
        {
            self.mode = Some(mode);
            changed = true;
        }
        if let Some(default_mode) = confirmed.default_mode.map(super::from_desktop_mode)
            && self.default_mode != Some(default_mode)
        {
            self.default_mode = Some(default_mode);
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// Hand Gentle Desktop requests to the backend. Each one is a `prompt` the
    /// transport answers with a disposition, and the domain answer arrives
    /// later as the Desktop widget; a guarded timer drops one that never comes.
    pub(super) fn send_desktop(&mut self, sends: Vec<DesktopSend>, cx: &mut Context<Self>) {
        for send in sends {
            self.send_one_desktop(send, cx);
        }
    }

    fn send_one_desktop(&mut self, send: DesktopSend, cx: &mut Context<Self>) {
        let generation = send.generation;
        let method = send.request.method();
        if self.process().is_none() {
            // No backend to answer: drop it like a timeout, silently, in the
            // slice that owns the request.
            self.expire_desktop(generation, method, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(desktop_timeout(method))
                .await;
            let _ = this.update(cx, |this, cx| {
                // Only its own request: a newer one has another generation.
                this.expire_desktop(generation, method, cx);
            });
        })
        .detach();
        self.request(
            send.request.prompt_command(),
            cx,
            move |this, result, cx| {
                // `handled` only means the prompt was accepted; nothing but that
                // keeps the request waiting for its widget record.
                let handled = result.is_ok_and(|data| data["disposition"] == "handled");
                this.outer_desktop(generation, method, handled, cx);
            },
        );
    }

    /// A pending timeout fired: hand it to the slice that issued the request,
    /// so a probe timer never abandons a permission request and vice versa.
    fn expire_desktop(&mut self, generation: u64, method: DesktopMethod, cx: &mut Context<Self>) {
        match method {
            // The core channel, and `get_changes`/`get_change_diff`, which
            // the app no longer sends: a timer for either is the channel's.
            DesktopMethod::Capabilities
            | DesktopMethod::GetSnapshot
            | DesktopMethod::GetChanges
            | DesktopMethod::GetChangeDiff => {
                let sends = self.desktop.expire(generation);
                self.send_desktop(sends, cx);
            }
            DesktopMethod::GetPermissionMode | DesktopMethod::SetPermissionMode => {
                let applied = self.permission.expire(self.desktop.session(), generation);
                let timed_out =
                    method == DesktopMethod::SetPermissionMode && applied.report.is_some();
                self.apply_permission(applied, cx);
                if timed_out {
                    // Dropping the sender yields the bridge's not_ready reply.
                    self.remote_mode_reply = None;
                }
            }
            DesktopMethod::ListSubagents
            | DesktopMethod::ListJobs
            | DesktopMethod::CancelSubagent
            | DesktopMethod::CancelJob => {
                let applied = self.desktop.supervision_expire(generation);
                self.apply_supervision(applied, cx);
            }
            DesktopMethod::GetSubscriptionUsage | DesktopMethod::RefreshSubscriptionUsage => {
                let applied = self.desktop.subscription_expire(generation);
                self.apply_subscription(applied, cx);
            }
            DesktopMethod::GetDesignCanvas => {
                let applied = self.desktop.design_expire(generation);
                self.apply_design(applied, cx);
            }
            DesktopMethod::GetConfig
            | DesktopMethod::SetConfig
            | DesktopMethod::ApplyProfile
            | DesktopMethod::GetProfileBinding
            | DesktopMethod::ClearProfileBinding => {
                let applied = self.desktop.config_expire(generation);
                self.apply_config(applied, cx);
            }
            DesktopMethod::GetReviewMode | DesktopMethod::SetReviewMode => {
                let applied = self.desktop.review_expire(generation);
                self.apply_review(applied, cx);
            }
            DesktopMethod::GetJobOutput | DesktopMethod::GetSubagentThread => {
                let applied = self.desktop.output_expire(generation);
                self.apply_output(applied, cx);
            }
            DesktopMethod::ListSessions
            | DesktopMethod::SwitchSession
            | DesktopMethod::GetUsageStats
            | DesktopMethod::GetUpdateStatus
            | DesktopMethod::ListAgentDefinitions
            | DesktopMethod::GetStatus
            | DesktopMethod::GetBackgroundSubagents
            | DesktopMethod::SetBackgroundSubagents
            | DesktopMethod::GetAuthStatus
            | DesktopMethod::ReloadCredentials => {
                let applied = self.desktop.reads_expire(generation);
                self.apply_reads(applied, cx);
            }
        }
        // Whichever request was dropped, the shared slot may be free for the
        // next queued config request or screen read, review change or owed
        // output read.
        self.sync_config(cx);
        self.sync_review(cx);
        self.sync_output(cx);
    }

    /// Pi answered the outer prompt: hand the disposition to the slice that
    /// issued the request.
    fn outer_desktop(
        &mut self,
        generation: u64,
        method: DesktopMethod,
        handled: bool,
        cx: &mut Context<Self>,
    ) {
        match method {
            // As in `expire_desktop`: never sent, so the channel's.
            DesktopMethod::Capabilities
            | DesktopMethod::GetSnapshot
            | DesktopMethod::GetChanges
            | DesktopMethod::GetChangeDiff => {
                let applied = self.desktop.outer(generation, handled);
                self.apply_desktop(applied, cx);
            }
            DesktopMethod::GetPermissionMode | DesktopMethod::SetPermissionMode => {
                let applied = self
                    .permission
                    .outer(self.desktop.session(), generation, handled);
                let rejected =
                    method == DesktopMethod::SetPermissionMode && applied.report.is_some();
                self.apply_permission(applied, cx);
                if rejected && let Some(reply) = self.remote_mode_reply.take() {
                    let _ = reply.send(Self::remote_mode_rejected(None));
                }
            }
            DesktopMethod::ListSubagents
            | DesktopMethod::ListJobs
            | DesktopMethod::CancelSubagent
            | DesktopMethod::CancelJob => {
                let applied = self.desktop.supervision_outer(generation, handled);
                self.apply_supervision(applied, cx);
            }
            DesktopMethod::GetSubscriptionUsage | DesktopMethod::RefreshSubscriptionUsage => {
                let applied = self.desktop.subscription_outer(generation, handled);
                self.apply_subscription(applied, cx);
            }
            DesktopMethod::GetDesignCanvas => {
                let applied = self.desktop.design_outer(generation, handled);
                self.apply_design(applied, cx);
            }
            DesktopMethod::GetConfig
            | DesktopMethod::SetConfig
            | DesktopMethod::ApplyProfile
            | DesktopMethod::GetProfileBinding
            | DesktopMethod::ClearProfileBinding => {
                let applied = self.desktop.config_outer(generation, handled);
                self.apply_config(applied, cx);
            }
            DesktopMethod::GetReviewMode | DesktopMethod::SetReviewMode => {
                let applied = self.desktop.review_outer(generation, handled);
                self.apply_review(applied, cx);
            }
            DesktopMethod::GetJobOutput | DesktopMethod::GetSubagentThread => {
                let applied = self.desktop.output_outer(generation, handled);
                self.apply_output(applied, cx);
            }
            DesktopMethod::ListSessions
            | DesktopMethod::SwitchSession
            | DesktopMethod::GetUsageStats
            | DesktopMethod::GetUpdateStatus
            | DesktopMethod::ListAgentDefinitions
            | DesktopMethod::GetStatus
            | DesktopMethod::GetBackgroundSubagents
            | DesktopMethod::SetBackgroundSubagents
            | DesktopMethod::GetAuthStatus
            | DesktopMethod::ReloadCredentials => {
                let applied = self.desktop.reads_outer(generation, handled);
                self.apply_reads(applied, cx);
            }
        }
        self.sync_config(cx);
        self.sync_review(cx);
        self.sync_output(cx);
    }

    /// Pi's command list: what the `/` menu offers, and the discovery that
    /// decides whether Gentle Desktop's extension is there at all. The prompt
    /// carrying a Desktop record must never be sent on a guess, because a Shell
    /// without the command would run that JSON as a conversation prompt.
    fn refresh_commands(&mut self, cx: &mut Context<Self>) {
        self.request(json!({"type": "get_commands"}), cx, |this, result, cx| {
            // Read before the result is consumed: a failed listing leaves the
            // channel closed, and `report` puts that error in the conversation.
            let registered = discovers_desktop(&result);
            this.extension.codex_usage_registered = result
                .as_ref()
                .is_ok_and(|data| lists_extension_command(data, USAGE_COMMAND));
            cx.notify();
            if let Some(data) = this.report(result) {
                this.commands = parse_commands(&data);
                // Where each skill lives: `SKILL.md`, or its folder.
                this.skill_dirs = data["commands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["source"] == "skill")
                    .filter_map(|c| {
                        let name = c["name"].as_str()?.strip_prefix("skill:")?;
                        let path = PathBuf::from(c["sourceInfo"]["path"].as_str()?);
                        let dir = if path.ends_with("SKILL.md") {
                            path.parent()?.to_path_buf()
                        } else {
                            path
                        };
                        Some((name.to_string(), dir))
                    })
                    .collect();
                // The window shows which skills an agent has (Architecture docs).
                this.sync_chrome(cx);
                let mut applied = this.desktop.ready(registered);
                if matches!(applied.report, Some(desktop::Report::MissingExtension)) {
                    // A Shell without Desktop RPC: the picker keeps the
                    // `permission-mode.json` default and the legacy switch.
                    this.permission.without_desktop();
                    if this.isolated.is_some() {
                        // It doesn't load it, whatever the Shell's version.
                        applied.report = None;
                    }
                }
                this.apply_desktop(applied, cx);
            }
        });
    }

    /// Pi's models with usable credentials (`get_available_models`).
    pub(super) fn refresh_models(&mut self, cx: &mut Context<Self>) {
        self.request(
            json!({"type": "get_available_models"}),
            cx,
            |this, result, cx| {
                this.models.loaded = true;
                this.models.rev += 1;
                if let Some(data) = this.report(result) {
                    this.models.available = data["models"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(ModelInfo::parse)
                        .collect();
                    // An isolated session's list lacks the extensions' models.
                    if let Some(backend) = &this.runs_on
                        && this.isolated.is_none()
                    {
                        super::known_models::remember(backend, &this.models.available, cx);
                    }
                }
            },
        );
    }

    /// The ↑ history of a resumed conversation: what was typed in it, in
    /// order, without the `Attached files:` block a prompt carried. A resumed
    /// skill expansion is recalled as it was sent: nothing in a resumed
    /// message says it came from a `/skill:` command. A prompt that was only
    /// files is not recalled: recalling it and sending again would name files
    /// already sent.
    pub(super) fn seed_prompt_history(&mut self) {
        let bodies = self.transcript.items.iter().filter_map(|item| match item {
            gentle_core::transcript::Item::User { text, .. } => {
                Some(gentle_core::attachments::typed(text)).filter(|body| !body.trim().is_empty())
            }
            _ => None,
        });
        self.prompt_history.seed(bodies);
    }

    pub(super) fn refresh_state(&mut self, cx: &mut Context<Self>) {
        self.set_model_default(None, cx);
        let turn = self.office_turn();
        self.request(json!({"type": "get_state"}), cx, move |this, result, cx| {
            // Sent before a change that has happened since, it tells nothing
            // about the new conversation.
            if turn == this.office_turn() {
                this.replacements.state_turn = turn;
            }
            if let Some(state) = this.report(result) {
                let first_record = this.process().and_then(|p| p.first_record());
                this.backend.startup.state_answered(first_record);
                this.models.current = ModelInfo::parse(&state["model"]);
                this.models.thinking = state["thinkingLevel"].as_str().unwrap_or("off").to_string();
                this.session_name = state["sessionName"].as_str().map(str::to_string);
                this.session_file = state["sessionFile"].as_str().map(PathBuf::from);
                this.usage.auto_compaction = state["autoCompactionEnabled"].as_bool();
                let messages = state["messageCount"].as_u64().unwrap_or(0);
                this.state_seen = Some((this.title_key(), messages));
                this.name_chat_when_ready(cx);
            }
        });
        self.refresh_models(cx);
        self.refresh_thinking_levels(cx);
        self.refresh_commands(cx);
        self.request(json!({"type": "get_messages"}), cx, |this, result, _| {
            // The backend's answer is the conversation: a read of the session
            // file still on its way stays out.
            let shown = std::mem::replace(&mut this.backend.preload, Preload::Off);
            if let Some(data) = this.report(result) {
                if let Some(messages) = data["messages"].as_array() {
                    this.conversation_answered(shown, messages);
                }
                this.backend.startup.messages_answered();
            }
        });
        self.refresh_stats(cx);
        self.refresh_model_default(cx);
    }

    /// The backend answered `get_messages` with `messages`, while `shown`
    /// held the session file's conversation, if it did. The same one stays
    /// as it is (reloading it would clear the list and its Markdown for a
    /// frame). Another one, or none, replaces it, and the prompt history and
    /// task list go back to what they were before the file seeded them.
    pub(super) fn conversation_answered(&mut self, shown: Preload, messages: &[Value]) {
        match shown {
            Preload::Shown(file) if file.messages == messages => {}
            Preload::Shown(file) => {
                self.prompt_history = file.history;
                self.todo.apply(file.todo);
                if messages.is_empty() {
                    self.transcript.load_messages(&[]);
                }
                self.apply_messages(messages);
            }
            Preload::Off | Preload::Reading | Preload::Retained => self.apply_messages(messages),
        }
    }

    /// Replace the transcript with Pi's `messages` (none: leave it). The
    /// reload marks the transcript reset, which drops the skill confirmations
    /// in `sync_view`; an outstanding reply stays, as before skills collapsed.
    pub(super) fn apply_messages(&mut self, messages: &[Value]) {
        if messages.is_empty() {
            return;
        }
        self.localized_notices.clear();
        self.transcript.load_messages(messages);
        self.seed_prompt_history();
        self.markdown.clear();
        self.sync_todo_from_history();
    }

    /// Re-read the model, thinking level and default after a profile apply
    /// or a model or thinking-level command.
    fn refresh_model(&mut self, cx: &mut Context<Self>) {
        self.request(json!({"type": "get_state"}), cx, |this, result, _| {
            if let Some(state) = this.report(result) {
                this.models.current = ModelInfo::parse(&state["model"]);
                this.models.thinking = state["thinkingLevel"].as_str().unwrap_or("off").to_string();
            }
        });
        self.refresh_thinking_levels(cx);
        self.refresh_stats(cx);
        self.refresh_model_default(cx);
    }

    fn refresh_model_default(&mut self, cx: &mut Context<Self>) {
        self.desktop.request_model_default();
        self.sync_config(cx);
    }

    pub(super) fn set_model_default(&mut self, default: Option<String>, cx: &mut Context<Self>) {
        if self.models.default != default {
            self.models.default = default;
            self.models.rev += 1;
            self.sync_chrome(cx);
            cx.notify();
        }
    }

    /// Pi's `get_session_stats`: the cost (its authority, also with the
    /// session feed) and the context use, which the feed's `context` section
    /// (the same `getContextUsage()` read) keeps current between reads.
    pub(super) fn refresh_stats(&mut self, cx: &mut Context<Self>) {
        self.usage.context_revision = self.usage.context_revision.wrapping_add(1);
        let revision = self.usage.context_revision;
        self.request(
            json!({"type": "get_session_stats"}),
            cx,
            move |this, result, cx| {
                this.apply_stats_at(revision, result, cx);
            },
        );
    }

    #[cfg(test)]
    pub(super) fn apply_stats(&mut self, result: Result<Value>, cx: &mut Context<Self>) {
        self.apply_stats_at(self.usage.context_revision, result, cx);
    }

    pub(super) fn apply_stats_at(
        &mut self,
        revision: u64,
        result: Result<Value>,
        cx: &mut Context<Self>,
    ) {
        self.usage.context_stats_received = true;
        if let Ok(stats) = result {
            self.usage.cost = stats["cost"].as_f64().unwrap_or(0.0);
            let percent = stats["contextUsage"]["percent"].as_f64();
            if revision == self.usage.context_revision
                && (!self.usage.context_estimated || percent.is_some())
            {
                if self.usage.context_estimated {
                    self.usage.context_tokens = None;
                    self.usage.context_estimated = false;
                }
                self.set_context_percent(percent, cx);
            }
        }
    }

    /// The context meter's number, and the alert when it crosses the
    /// threshold.
    fn set_context_percent(&mut self, percent: Option<f64>, cx: &mut Context<Self>) {
        self.usage.retarget(percent, Instant::now());
        let threshold = crate::features::alerts::context_threshold(cx);
        if self.usage.context_latch.observe(percent, threshold) {
            let active = self.window_active(cx);
            crate::features::alerts::fire(
                gentle_core::notifications::Alert::ContextHigh,
                active,
                cx,
            );
            cx.emit(SessionEvent::Alert(
                gentle_core::notifications::Alert::ContextHigh,
            ));
        }
    }

    /// The levels the current model accepts; until they arrive (or if the
    /// backend can't say) the slider keeps the last list.
    fn refresh_thinking_levels(&mut self, cx: &mut Context<Self>) {
        self.request(
            json!({"type": "get_available_thinking_levels"}),
            cx,
            |this, result, _| {
                if let Ok(data) = result {
                    let levels: Vec<String> = data["levels"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|l| l.as_str().map(str::to_string))
                        .collect();
                    if !levels.is_empty() {
                        this.models.thinking_levels = levels;
                    }
                }
            },
        );
    }

    /// The task list as the conversation's last `todo` call left it, unless
    /// the session feed reports the list itself.
    fn sync_todo_from_history(&mut self) {
        if self.desktop.sections().todo().is_some() {
            return;
        }
        for item in self.transcript.items.iter().rev() {
            if let gentle_core::transcript::Item::Tool { name, details, .. } = item
                && name == "todo"
                && let Some(tasks) = gentle_core::tools::todo_tasks(details)
            {
                self.todo.apply(tasks);
                return;
            }
        }
    }

    /// Switch to `model`. `remote` hears the model once the agent switched,
    /// or `not_ready` if it refused.
    pub(super) fn set_model(
        &mut self,
        model: ModelInfo,
        remote: Option<std::sync::mpsc::Sender<crate::features::remote::InventoryReply>>,
        cx: &mut Context<Self>,
    ) {
        use crate::features::remote::InventoryReply;
        let command = json!({"type": "set_model", "provider": model.provider, "modelId": model.id});
        self.request(command, cx, move |this, result, cx| {
            if let (Some(reply), Err(error)) = (&remote, &result) {
                let _ = reply.send(InventoryReply::Error(
                    gentle_core::remote::protocol::ErrorCode::NotReady,
                    format!("{error:#}"),
                ));
            }
            if this.report(result).is_some() {
                if let Some(reply) = remote {
                    let _ = reply.send(InventoryReply::ModelSet(
                        gentle_core::remote::protocol::ModelSet {
                            model: model.wire(),
                        },
                    ));
                }
                this.models.current = Some(model);
                this.refresh_stats(cx);
                this.refresh_thinking_levels(cx);
                this.request(json!({"type": "get_state"}), cx, |this, result, _| {
                    if let Ok(state) = result {
                        this.models.thinking =
                            state["thinkingLevel"].as_str().unwrap_or("off").to_string();
                    }
                });
            }
        });
    }

    /// `set_model` from the phone: only a model the picker offers; `provider`
    /// picks among several providers offering `id`.
    pub(crate) fn remote_set_model(
        &mut self,
        id: &str,
        provider: Option<&str>,
        reply: std::sync::mpsc::Sender<crate::features::remote::InventoryReply>,
        cx: &mut Context<Self>,
    ) {
        use crate::features::remote::InventoryReply;
        use gentle_core::remote::protocol::{ErrorCode, ModelSet};
        if !self.remote_ready() {
            let _ = reply.send(InventoryReply::Error(
                ErrorCode::NotReady,
                "The agent isn't ready".into(),
            ));
            return;
        }
        let matches: Vec<&ModelInfo> = self
            .models
            .available
            .iter()
            .filter(|m| m.id == id && provider.is_none_or(|p| m.provider == p))
            .collect();
        let model = match matches.as_slice() {
            [model] => (*model).clone(),
            [] => {
                let _ = reply.send(InventoryReply::Error(
                    ErrorCode::BadRequest,
                    format!("Unknown model \"{id}\""),
                ));
                return;
            }
            _ => {
                let _ = reply.send(InventoryReply::Error(
                    ErrorCode::BadRequest,
                    format!("Several providers offer \"{id}\": pass provider"),
                ));
                return;
            }
        };
        if self.models.current.as_ref() == Some(&model) {
            let _ = reply.send(InventoryReply::ModelSet(ModelSet {
                model: model.wire(),
            }));
            return;
        }
        self.set_model(model, Some(reply), cx);
    }

    /// `compact` from the phone, like the context ring's button: answered
    /// once requested; the compaction's progress flows in the composer state.
    pub(crate) fn remote_compact(
        &mut self,
        cx: &mut Context<Self>,
    ) -> crate::features::remote::InventoryReply {
        use crate::features::remote::InventoryReply;
        use gentle_core::remote::protocol::ErrorCode;
        if !self.remote_ready() {
            return InventoryReply::Error(ErrorCode::NotReady, "The agent isn't ready".into());
        }
        if self.usage.compacting {
            return InventoryReply::Error(
                ErrorCode::NotReady,
                "A compaction is already running".into(),
            );
        }
        self.compact(None, cx);
        InventoryReply::Done
    }

    /// Stop what is running: a `!command` with `abort_bash` (its `bash`
    /// response then settles the card), the turn with `abort` (the activity
    /// line reads "stopping…" until it ends).
    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        if self.transcript.shells_running() {
            self.request(json!({"type": "abort_bash"}), cx, |this, result, _| {
                this.report(result);
            });
        }
        if self.busy() {
            // Stop still clears Pi's own queue. Desktop drafts stay visible
            // but cannot run as a side effect of the abort settling.
            self.held.pause();
            self.live.stopping = self.turn_since();
            cx.notify();
            // Pi's Esc: drop queued messages first so abort does not resume them.
            self.request(json!({"type": "clear_queue"}), cx, |_, _, _| {});
            self.request(json!({"type": "abort"}), cx, |this, result, _| {
                this.report(result);
            });
        }
    }

    /// RPC `new_session`: a fresh conversation on the same backend. A fresh
    /// session also re-reads defaults such as the permission mode.
    /// Asks first while work runs in the tab.
    pub fn new_session(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.replace_session_asking(json!({"type": "new_session"}), cx);
    }

    /// `replace_session`, asking first while work runs in the tab.
    pub(super) fn replace_session_asking(&mut self, command: Value, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let retry = command.clone();
        if !self.ask_before_session_change(cx, move |_, cx| {
            let _ = this.update(cx, |this, cx| this.replace_session(retry.clone(), cx));
        }) {
            self.replace_session(command, cx);
        }
    }

    /// `new_session` or `clone` (`/new`, `/clone` from the session feed's
    /// command list): Pi replaces the session on the same backend, so the
    /// conversation and the channel start over on the one it reports.
    pub(super) fn replace_session(&mut self, command: Value, cx: &mut Context<Self>) {
        // Counted when asked, not on the answer: what the backend says while
        // it switches (the new session's startup notices) is the new one's.
        let before = self.conversation;
        self.conversation += 1;
        let asked = self.replacements.asked.clone();
        self.request(command, cx, move |this, result, cx| {
            drop(asked);
            if let Some(data) = this.report(result)
                && data["cancelled"] != true
            {
                this.replacements.done += 1;
                this.reset_conversation();
                this.reset_desktop_channel(cx);
                this.refresh_state(cx);
                this.refresh_git(cx);
            } else {
                this.conversation = before;
            }
        });
    }

    /// RPC `switch_session` to a saved conversation.
    pub fn open_session(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // Another conversation, counted when asked (see `replace_session`);
        // resuming the one shown (at launch, on a restart) is not.
        let before = self.conversation;
        let another = self.session_file().as_ref() != Some(&path);
        if another {
            self.conversation += 1;
        }
        let asked = another.then(|| self.replacements.asked.clone());
        let command = json!({"type": "switch_session", "sessionPath": path});
        self.request(command, cx, move |this, result, cx| {
            drop(asked);
            let switched = this
                .report(result)
                .is_some_and(|data| data["cancelled"] != true);
            if this.backend.pending_session.as_ref() == Some(&path) {
                this.backend.pending_session = None;
            }
            if switched {
                this.replacements.done += u64::from(another);
                this.reset_conversation();
                this.session_file = Some(path);
                this.reset_desktop_channel(cx);
                this.refresh_state(cx);
            } else {
                this.conversation = before;
            }
        });
    }

    /// Send a model or thinking-level command for a window-level screen;
    /// failures surface in the transcript. Only the model state is re-read:
    /// these commands leave the conversation as it was.
    pub fn send_command(&mut self, command: Value, cx: &mut Context<Self>) {
        self.request(command, cx, |this, result, cx| {
            this.report(result);
            this.refresh_model(cx);
        });
    }

    /// A name set by hand (`/name`, the tab's field): RPC `set_session_name`;
    /// the tab title follows.
    pub fn rename(&mut self, name: String, cx: &mut Context<Self>) {
        if !name.trim().is_empty() {
            self.named_by_hand = Some(self.title_key());
        }
        self.send_session_name(name, cx);
    }

    /// RPC `set_session_name`.
    pub(super) fn send_session_name(&mut self, name: String, cx: &mut Context<Self>) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let command = json!({"type": "set_session_name", "name": name});
        self.request(command, cx, move |this, result, _| {
            if this.report(result).is_some() {
                // `sync_chrome` (after this) tells the window.
                this.session_name = Some(name);
            }
        });
    }

    /// `/compact [instructions]`: RPC `compact`. Pi reports progress and the
    /// result (or failure) as compaction events, shown in the conversation.
    pub(super) fn compact(&mut self, instructions: Option<String>, cx: &mut Context<Self>) {
        if self.usage.compacting || self.process().is_none() {
            return;
        }
        self.usage.compacting = true;
        self.usage.context_details_open = false;
        self.usage.context_ring_hovered = false;
        cx.notify();
        let mut command = json!({"type": "compact"});
        if let Some(instructions) = instructions {
            command["customInstructions"] = instructions.into();
        }
        self.request(command, cx, |this, _, cx| {
            // Success and failure both arrive as `compaction_end`.
            this.usage.compacting = false;
            this.refresh_stats(cx);
        });
    }

    pub(super) fn set_auto_compaction(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let command = json!({"type": "set_auto_compaction", "enabled": enabled});
        self.request(command, cx, move |this, result, _| {
            if this.report(result).is_some() {
                this.usage.auto_compaction = Some(enabled);
            }
        });
    }

    /// `/copy`: RPC `get_last_assistant_text` to the clipboard.
    pub(super) fn copy_last_answer(&mut self, cx: &mut Context<Self>) {
        self.request(
            json!({"type": "get_last_assistant_text"}),
            cx,
            |this, result, cx| {
                let Some(data) = this.report(result) else {
                    return;
                };
                match data["text"].as_str().filter(|t| !t.trim().is_empty()) {
                    Some(text) => this.copy_text(text.to_string(), cx),
                    None => this.toast(
                        Notification::warning(t("There is no answer to copy yet.")),
                        cx,
                    ),
                }
            },
        );
    }

    /// `/export [path]`: choose Markdown or HTML by the destination's extension.
    /// Without a path, the save dialog still suggests `<session>.html`.
    pub(super) fn export(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if let Some(path) = path {
            self.export_to(expand_home(&path), cx);
            return;
        }
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| self.cwd.clone());
        let name = format!("{}.html", export_file_stem(&self.title()));
        let chosen = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.export_to(path, cx));
        })
        .detach();
    }

    fn export_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if path.extension().is_some_and(|extension| extension == "md") {
            let path = self.cwd.join(path);
            let items = self.transcript.items.clone();
            let write = cx.background_executor().spawn(async move {
                let result = write_markdown(&path, &items);
                (path, result)
            });
            cx.spawn(async move |this, cx| {
                let (path, result) = write.await;
                let _ = this.update(cx, |this, cx| {
                    match result {
                        Ok(()) => this.export_written(path, cx),
                        Err(error) => this.localized_notice(NoticeLevel::Error, move || {
                            t("Couldn't export the conversation to {path}: {error}")
                                .replace("{path}", &path.display().to_string())
                                .replace("{error}", &format!("{error:#}"))
                        }),
                    }
                    this.sync_view(cx);
                    cx.notify();
                });
            })
            .detach();
            return;
        }

        let command = json!({"type": "export_html", "outputPath": path});
        self.request(command, cx, move |this, result, cx| {
            if let Some(data) = this.report(result) {
                let written = data["path"].as_str().map_or(path, PathBuf::from);
                this.export_written(written, cx);
            }
        });
    }

    fn export_written(&mut self, written: PathBuf, cx: &mut Context<Self>) {
        // GPUI's headless platform does not implement revealing files.
        #[cfg(not(test))]
        cx.reveal_path(&written);
        self.localized_note(
            move || {
                t("Exported the conversation to {path}")
                    .replace("{path}", &written.display().to_string())
            },
            cx,
        );
    }

    pub(crate) fn send_prompt(&mut self, text: String, cx: &mut Context<Self>) {
        self.send_prompt_with(text, Vec::new(), cx);
    }

    /// A phone's prompt, with the images and files it uploaded, sent as the
    /// composer sends its own ([`SessionView::submit`]): images refused by a
    /// model without image input, files named in the message. A phone's
    /// success means the command was written, not that the agent has
    /// replied. Track the turn only after the write succeeds.
    pub(crate) fn remote_prompt(
        &mut self,
        text: String,
        images: Vec<attachments::Attachment>,
        files: &[attachments::AttachedFile],
        cx: &mut Context<Self>,
    ) -> Result<(), (gentle_core::remote::protocol::ErrorCode, String)> {
        use gentle_core::remote::protocol::ErrorCode;

        if !images.is_empty()
            && let Some(model) = self.no_image_model()
        {
            return Err((ErrorCode::BadRequest, super::submit::image_warning(model)));
        }
        let not_ready = || (ErrorCode::NotReady, "The agent isn't ready".to_owned());
        let process = self.process().ok_or_else(not_ready)?;
        let steer = self.transcript.running;
        let message = self.prompt_message(&text, files);
        let command = attachments::prompt_command(&message, &images, steer);
        let response = process.try_request(command).map_err(|_| not_ready())?;
        let capture = self.track_prompt(&message, &images, steer, cx);
        self.await_request(&process, response, cx, move |this, result, cx| {
            this.prompt_replied(capture, result, cx);
        });
        Ok(())
    }

    /// Write one held prompt as an idle send. A refusal keeps it and its
    /// attachments at the front of the queue without automatically retrying.
    pub(super) fn dispatch_held(
        &mut self,
        entry: HeldMessage<HeldAttachments>,
        cx: &mut Context<Self>,
    ) {
        let Some(process) = self.process() else {
            self.held.restore_front(entry);
            return;
        };
        let images = &entry.attachments.images;
        if !images.is_empty()
            && let Some(model) = self.no_image_model()
        {
            let warning = super::submit::image_warning(model);
            self.held.restore_front(entry);
            self.toast(Notification::warning(warning), cx);
            return;
        }
        let message = self.prompt_message(&entry.text, &entry.attachments.files);
        let command = attachments::prompt_command(&message, images, false);
        match process.try_request(command) {
            Ok(response) => {
                let capture = self.track_prompt(&message, images, false, cx);
                self.await_request(&process, response, cx, move |this, result, cx| {
                    if result.is_err() {
                        this.held.restore_front(entry);
                    }
                    this.prompt_replied(capture, result, cx);
                });
            }
            Err(error) => {
                self.held.restore_front(entry);
                self.report(Err(error));
            }
        }
    }

    /// RPC `prompt`, or `steer` mid-turn, with `images`.
    pub(super) fn send_prompt_with(
        &mut self,
        text: String,
        images: Vec<attachments::Attachment>,
        cx: &mut Context<Self>,
    ) {
        let steer = self.transcript.running;
        let command = attachments::prompt_command(&text, &images, steer);
        let capture = self.track_prompt(&text, &images, steer, cx);
        self.request(command, cx, move |this, result, cx| {
            this.prompt_replied(capture, result, cx);
        });
    }

    fn track_prompt(
        &mut self,
        text: &str,
        images: &[attachments::Attachment],
        steer: bool,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if !steer {
            self.name_chat_from(text, cx);
        }
        for image in images {
            self.image_cache.insert(image);
        }
        // A steered prompt is no reply to wait for. Whether anything else was
        // in flight (`busy`) only decides if its echo may be confirmed as a
        // skill invocation: with another prompt pending, its position is not
        // known.
        if !steer {
            let shown = images.iter().map(|a| a.image.clone()).collect();
            let idle = !self.busy();
            self.live
                .expect_reply(text, shown, self.transcript.items.len(), idle);
        }
        // An extension command may answer with notices: gather them.
        text.trim_start().starts_with('/').then(|| {
            if let Some(open) = self.capture.as_ref().map(|c| c.id) {
                self.finish_capture(open);
            }
            self.capture_seq += 1;
            self.capture = Some(builtins::Capture::new(self.capture_seq, text));
            self.capture_seq
        })
    }

    fn prompt_replied(
        &mut self,
        capture: Option<u64>,
        result: Result<Value>,
        cx: &mut Context<Self>,
    ) {
        let reply = self.report(result);
        if reply.is_some() {
            self.live.reply_acknowledged();
        } else {
            self.live.reply_failed();
        }
        if let Some(id) = capture {
            let handled = reply.is_some_and(|data| data["disposition"] == "handled");
            self.command_replied(id, handled, cx);
        }
    }

    /// Pi answered extension command `id`: a handled command's output is
    /// final [`builtins::OUTPUT_GRACE`] later; anything else started a turn
    /// (a prompt template or skill) and shows as one.
    fn command_replied(&mut self, id: u64, handled: bool, cx: &mut Context<Self>) {
        let Some(capture) = self.capture.as_mut().filter(|c| c.id == id) else {
            return;
        };
        if !handled {
            self.capture = None;
            return;
        }
        capture.replied(Instant::now());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(builtins::OUTPUT_GRACE).await;
            let _ = this.update(cx, |this, cx| {
                if this.finish_capture(id) {
                    this.sync_view(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Close capture `id`, adding its output to the conversation; whether
    /// anything was added.
    fn finish_capture(&mut self, id: u64) -> bool {
        let Some(capture) = self.capture.take_if(|c| c.id == id) else {
            return false;
        };
        if capture.notices.is_empty() {
            return false;
        }
        self.transcript
            .command_output(capture.command, capture.notices);
        true
    }

    /// Run a Gentle Shell extension command (`/gentle:…`) over RPC without
    /// adding a turn: Pi runs extension commands at once, even mid-stream.
    /// `done` gets `Ok` only when Pi reports the command as `handled`, so a
    /// missing or renamed command surfaces instead of being sent as a prompt.
    pub fn run_extension_command(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
        done: impl FnOnce(Result<(), String>, &mut App) + 'static,
    ) {
        if self.isolated.is_some() {
            // Its extension isn't there: the text would reach the model.
            return done(Err("This session has no commands.".into()), cx);
        }
        if self.process().is_none() {
            done(
                // Invariant: the error also reaches an agent-authored page's
                // JSON-RPC reply and the log, so it isn't translated.
                Err("Gentle Shell is still starting in this tab; try again in a moment.".into()),
                cx,
            );
            return;
        }
        let command = json!({"type": "prompt", "message": text});
        self.request(command, cx, move |_, result, cx| {
            let outcome = match result {
                Ok(data) if data["disposition"] == "handled" => Ok(()),
                Ok(data) => Err(format!(
                    "Gentle Shell did not run {text} (disposition {}). Is gentle-pi up to date?",
                    data["disposition"]
                )),
                Err(error) => Err(format!("{error:#}")),
            };
            done(outcome, cx);
        });
    }

    pub(crate) fn codex_account_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.hide_codex_usage_loading(cx);
        self.toast(Notification::error(message.clone()), cx);
        cx.emit(SessionEvent::Notice {
            level: NoticeLevel::Error,
            message,
        });
    }

    pub(crate) fn run_codex_account_command(&mut self, text: String, cx: &mut Context<Self>) {
        self.run_gated_codex_command(text, None, None, false, cx);
    }

    pub(super) fn run_codex_all_usage_command(
        &mut self,
        run: String,
        remote: Option<RemoteReply>,
        cx: &mut Context<Self>,
    ) {
        let text = format!("/{USAGE_COMMAND} --all --run {run}");
        self.run_gated_codex_command(text, Some(run), remote, false, cx);
    }

    /// `remote` hears `Done` once Pi ran the command, or why it didn't; a
    /// phone's failure is the phone's to show, not a desktop toast. With
    /// `on_send`, `remote` hears `Done` once the command is written instead:
    /// a command waiting on its own dialog then doesn't hold the phone.
    pub(super) fn run_gated_codex_command(
        &mut self,
        text: String,
        run: Option<String>,
        remote: Option<RemoteReply>,
        on_send: bool,
        cx: &mut Context<Self>,
    ) {
        use gentle_core::remote::protocol::ErrorCode;
        let answer = |remote: &Option<RemoteReply>, outcome: Result<(), (ErrorCode, String)>| {
            if let Some(reply) = remote {
                let _ = reply.send(match outcome {
                    Ok(()) => crate::features::remote::InventoryReply::Done,
                    Err((code, message)) => {
                        crate::features::remote::InventoryReply::Error(code, message)
                    }
                });
            }
        };
        let is_current = move |this: &Self| {
            run.as_deref()
                .is_none_or(|id| this.extension.codex_all_usage.run_id() == Some(id))
        };
        let error_is_current = is_current.clone();
        let error = move |this: &mut Self, cx: &mut Context<Self>| {
            if !error_is_current(this) {
                return;
            }
            this.codex_account_error(
                t("Could not run the Codex account command in this tab.").into(),
                cx,
            );
        };
        let Some(name) = text
            .strip_prefix('/')
            .and_then(|text| text.split_whitespace().next())
        else {
            error(self, cx);
            return;
        };
        if self.process().is_none() {
            error(self, cx);
            return;
        }
        let name = name.to_owned();
        // An absent command could turn a prompt into a chat message. Check
        // the live registry in the same backend before using the prompt RPC.
        self.request(
            json!({"type": "get_commands"}),
            cx,
            move |this, result, cx| {
                if !is_current(this) {
                    // The batch already ended; its results are in the feed.
                    answer(&remote, Ok(()));
                    return;
                }
                if !result.is_ok_and(|data| lists_extension_command(&data, &name)) {
                    if remote.is_some() {
                        answer(
                            &remote,
                            Err((ErrorCode::NotReady, super::remote::EXTENSION_MISSING.into())),
                        );
                    } else {
                        error(this, cx);
                    }
                    return;
                }
                if on_send {
                    let written = this.send_extension_command(text, cx);
                    answer(
                        &remote,
                        written.map_err(|message| (ErrorCode::NotReady, message)),
                    );
                    return;
                }
                let owner = cx.entity().downgrade();
                let desktop = remote.is_none();
                this.run_extension_command(text, cx, move |result, cx| {
                    answer(
                        &remote,
                        result
                            .clone()
                            .map_err(|message| (ErrorCode::NotReady, message)),
                    );
                    if desktop && result.is_err() {
                        cx.defer(move |cx| {
                            let _ = owner.update(cx, error);
                        });
                    }
                });
            },
        );
    }

    /// [`Self::run_extension_command`] that answers once the command is
    /// written; how it ends is only logged, so nothing answers twice.
    fn send_extension_command(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let not_ready = || "The agent isn't ready".to_owned();
        let process = self.process().ok_or_else(not_ready)?;
        let response = process
            .try_request(json!({"type": "prompt", "message": text}))
            .map_err(|_| not_ready())?;
        self.await_request(&process, response, cx, move |_, result, _| {
            if !result.is_ok_and(|data| data["disposition"] == "handled") {
                eprintln!("gentle-shell-gpui: Gentle Shell did not run {text}");
            }
        });
        Ok(())
    }

    /// Give the backend the app's Agent UI mode when it differs from the
    /// one it has. A tab still starting gets it once ready; one not started
    /// yet starts in it.
    pub(super) fn sync_genui_mode(&mut self, cx: &mut Context<Self>) {
        let mode = crate::features::genui::mode::mode(cx);
        if mode == self.genui_mode || self.process().is_none() || self.isolated.is_some() {
            return;
        }
        self.genui_mode = mode;
        self.run_extension_command(mode.command(), cx, |result, _| {
            if let Err(error) = result {
                eprintln!("gentle-shell-gpui: could not apply Agent UI: {error}");
            }
        });
    }
}

/// Where a phone's request hears its answer.
pub(super) type RemoteReply = std::sync::mpsc::Sender<crate::features::remote::InventoryReply>;

/// A phone's `genui_event` waiting for the extension's outcome line.
pub(super) struct GenUiWait {
    seq: u64,
    event: gentle_core::remote::genui::Event,
    reply: RemoteReply,
}

/// The phone's generative UI edits on their way, oldest first: the
/// extension answers each `/gentle-ui:event` in order.
#[derive(Default)]
pub(super) struct RemoteGenUi {
    waits: Vec<GenUiWait>,
    next: u64,
}

impl RemoteGenUi {
    fn take(&mut self, seq: u64) -> Option<GenUiWait> {
        let ix = self.waits.iter().position(|wait| wait.seq == seq)?;
        Some(self.waits.remove(ix))
    }

    /// The oldest wait `outcome` answers: same surface, same base version.
    fn answered(&mut self, outcome: &gentle_core::genui::Outcome) -> Option<GenUiWait> {
        let ix = self.waits.iter().position(|wait| {
            wait.event.id == outcome.id && wait.event.version == outcome.version
        })?;
        Some(self.waits.remove(ix))
    }
}

impl SessionView {
    /// `genui_event`: the user's edits from the phone, sent as the
    /// desktop's surfaces send theirs (`/gentle-ui:event` through
    /// [`Self::run_extension_command`], never a prompt), answered with the
    /// extension's outcome or `not_ready` after
    /// [`gentle_core::remote::genui::EVENT_WAIT`].
    pub(crate) fn remote_genui_event(
        &mut self,
        event: gentle_core::remote::genui::Event,
        reply: RemoteReply,
        cx: &mut Context<Self>,
    ) {
        use crate::features::remote::InventoryReply;
        use gentle_core::remote::protocol::ErrorCode;
        let not_ready = |reply: &RemoteReply, message: &str| {
            let _ = reply.send(InventoryReply::Error(
                ErrorCode::NotReady,
                message.to_owned(),
            ));
        };
        if !self.remote_ready() {
            return not_ready(&reply, "The agent isn't ready");
        }
        // A missing command would turn the edits into a chat message.
        self.request(
            json!({"type": "get_commands"}),
            cx,
            move |this, result, cx| {
                match result {
                    Ok(data) if gentle_core::remote::genui::lists_event_command(&data) => {}
                    Ok(_) => {
                        let _ = reply.send(InventoryReply::Error(
                            ErrorCode::Unsupported,
                            "The gentle-ui extension is not available".into(),
                        ));
                        return;
                    }
                    Err(_) => return not_ready(&reply, "The agent isn't ready"),
                }
                let seq = this.remote_genui.next;
                this.remote_genui.next += 1;
                let command = event.command();
                this.remote_genui
                    .waits
                    .push(GenUiWait { seq, event, reply });
                let owner = cx.entity().downgrade();
                this.run_extension_command(command, cx, move |result, cx| {
                    if let Err(message) = result {
                        let _ = owner.update(cx, |this, _| {
                            if let Some(wait) = this.remote_genui.take(seq) {
                                not_ready(&wait.reply, &message);
                            }
                        });
                    }
                });
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(gentle_core::remote::genui::EVENT_WAIT)
                        .await;
                    let _ = this.update(cx, |this, _| {
                        if let Some(wait) = this.remote_genui.take(seq) {
                            not_ready(&wait.reply, "The extension did not answer in time");
                        }
                    });
                })
                .detach();
            },
        );
    }

    /// The extension's outcome line for a `/gentle-ui:event`: the oldest
    /// phone edit of that surface and version hears it, with the surface
    /// the accepted edits left.
    pub(super) fn remote_genui_outcome(&mut self, line: &str) {
        let Some(outcome) = gentle_core::genui::outcome(line) else {
            return;
        };
        let Some(wait) = self.remote_genui.answered(&outcome) else {
            return;
        };
        let result = outcome.result.map(|current| {
            gentle_core::remote::genui::adopted(&self.transcript.items, &wait.event, current)
        });
        let _ = wait
            .reply
            .send(crate::features::remote::InventoryReply::GenuiOutcome(
                result,
            ));
    }
}

fn write_markdown(path: &Path, items: &[Item]) -> Result<()> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let export = transcript_markdown::format(items, &stem);
    // Decode before creating staging or touching an existing export.
    let images = export
        .images
        .iter()
        .map(|(image, name)| {
            let bytes = STANDARD
                .decode(image.data.as_bytes())
                .with_context(|| format!("invalid base64 for {name}"))?;
            Ok((name, bytes))
        })
        .collect::<Result<Vec<_>>>()?;

    let parent = path
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let token =
        crate::features::browser::manual::new_grant().context("Could not name staging folder")?;
    let staging = parent.join(format!(".transcript-export-{token}.tmp"));
    fs::create_dir(&staging)?;
    let document = staging.join("chat.md");
    let staged_images = staging.join("images");
    let backup = staging.join("previous-images");
    let destination_images = path.with_file_name(&export.image_directory);
    let mut backed_up = false;
    let mut installed = false;
    let publish = (|| -> io::Result<()> {
        fs::write(&document, export.markdown)?;
        if !images.is_empty() {
            fs::create_dir(&staged_images)?;
            for (name, bytes) in images {
                fs::write(staged_images.join(name), bytes)?;
            }
            match fs::symlink_metadata(&destination_images) {
                Ok(meta) if meta.is_dir() => {
                    fs::rename(&destination_images, &backup)?;
                    backed_up = true;
                }
                Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
            fs::rename(&staged_images, &destination_images)?;
            installed = true;
        }
        fs::rename(&document, path)
    })();

    if let Err(error) = publish {
        let rollback = (|| -> io::Result<()> {
            if installed {
                fs::rename(&destination_images, &staged_images)?;
            }
            if backed_up {
                fs::rename(&backup, &destination_images)?;
            }
            Ok(())
        })();
        if let Err(restore_error) = rollback {
            // Don't discard the backup if the filesystem also refuses rollback.
            return Err(error).with_context(|| {
                format!(
                    "could not restore the previous export: {restore_error}; staging kept at {}",
                    staging.display(),
                )
            });
        }
        if let Err(cleanup_error) = fs::remove_dir_all(&staging) {
            return Err(error).with_context(|| {
                format!(
                    "could not clean staging at {}: {cleanup_error}",
                    staging.display(),
                )
            });
        }
        return Err(error.into());
    }
    // The export is already published. Removing the old image backup is
    // best-effort and must not turn a successful save into an export error.
    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

/// `~/x` → under the home folder; other paths as given.
fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

/// A session title as a file name: path separators and other characters
/// file systems reject become `-`.
fn export_file_stem(title: &str) -> String {
    let stem: String = title
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let stem = stem.trim_matches(['.', ' ']);
    if stem.is_empty() {
        "session".into()
    } else {
        stem.to_string()
    }
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;
    use serde_json::{Value, json};

    use super::{GenUiWait, RemoteGenUi, discovers_desktop, export_file_stem, parse_commands};

    #[test]
    fn an_outcome_answers_the_oldest_phone_edit_of_its_surface_and_version() {
        let mut remote = RemoteGenUi::default();
        let mut replies = Vec::new();
        for (seq, (id, version)) in [("a", 1), ("b", 1), ("a", 1), ("a", 2)]
            .into_iter()
            .enumerate()
        {
            let (reply, heard) = std::sync::mpsc::channel();
            replies.push(heard);
            remote.waits.push(GenUiWait {
                seq: seq as u64,
                event: gentle_core::remote::genui::Event {
                    id: id.into(),
                    version,
                    changes: vec![],
                    summary: vec![],
                    spec: json!({}),
                    note: None,
                },
                reply,
            });
        }
        let outcome = |line: &str| gentle_core::genui::outcome(line).unwrap();
        let first = outcome(r#"{"id":"a","version":1,"ok":true,"current":2}"#);
        assert_eq!(remote.answered(&first).map(|w| w.seq), Some(0));
        assert_eq!(remote.answered(&first).map(|w| w.seq), Some(2));
        assert!(remote.answered(&first).is_none());
        // Another surface or version answers nobody else.
        assert!(
            remote
                .answered(&outcome(r#"{"id":"c","version":1,"ok":false}"#))
                .is_none()
        );
        assert_eq!(remote.take(3).map(|w| w.seq), Some(3));
        assert_eq!(remote.waits.len(), 1);
        drop(replies);
    }

    #[test]
    fn only_a_listed_desktop_command_opens_the_channel() {
        let listed = Ok(json!({"commands": [
            {"name": "gentle:mode", "description": "Permissions"},
            {"name": "gentle:desktop", "description": "Desktop records"},
        ]}));
        assert!(discovers_desktop(&listed));

        // Another Gentle Shell command is not the extension.
        let other = Ok(json!({"commands": [{"name": "gentle:mode"}]}));
        assert!(!discovers_desktop(&other));

        // A failed listing, or data without commands, opens nothing: its prompt
        // would reach Pi as raw JSON.
        let failed: anyhow::Result<Value> = Err(anyhow!("get_commands failed"));
        assert!(!discovers_desktop(&failed));
        assert!(!discovers_desktop(&Ok(json!({"commands": "nope"}))));
    }

    #[test]
    fn command_lists_keep_their_names_and_descriptions() {
        let commands = parse_commands(&json!({"commands": [
            {"name": "a", "description": "d"},
            {"description": "no name"},
            "junk",
        ]}));
        assert_eq!(commands, vec![("a".to_string(), "d".to_string())]);
        assert!(parse_commands(&json!({})).is_empty());
    }

    #[test]
    fn export_names_are_safe_file_names() {
        assert_eq!(export_file_stem("Fix the API"), "Fix the API");
        assert_eq!(export_file_stem("a/b: c?"), "a-b- c-");
        assert_eq!(export_file_stem("  ..  "), "session");
        assert_eq!(export_file_stem(".hidden"), "hidden");
    }
}
