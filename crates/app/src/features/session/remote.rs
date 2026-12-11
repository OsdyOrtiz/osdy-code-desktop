//! What the phone sees and asks of a tab besides its conversation: the
//! Codex accounts the osdy-gentle extension publishes (switched and
//! refreshed through the extension's own commands, as the account picker
//! does), and the review mode (changed through the review chip's own
//! confirm-then-apply round).

use gentle_core::codex_accounts::UsageRequest;
use gentle_core::remote::accounts::Accounts;
use gentle_core::remote::protocol::{ErrorCode, ReviewConfirm, ReviewSet};
use gentle_core::remote::review;
use gpui_kit::*;
use pi_rpc::desktop_rpc::{ReviewEffective, ReviewScope, ReviewSource};

use super::SessionView;
use super::rpc::RemoteReply;
use super::state::desktop::review::{Confirmation, Report};
use crate::features::remote::InventoryReply;

pub(super) const EXTENSION_MISSING: &str = "The Osdy Gentle extension is not available";
const NOT_READY: &str = "The agent isn't ready";
const STALE: &str = "Unknown or stale confirmation token; ask again with set_review_mode";

/// A phone's review-mode change on its way, and the confirmation it was
/// handed a token for.
#[derive(Default)]
pub(super) struct RemoteReview {
    /// Answered once the review slice settles the change.
    pub(super) wait: Option<Wait>,
    /// The phone's token and the confirmation it stands for; valid only
    /// while that confirmation is still the one the desktop shows.
    shown: Option<(String, Confirmation)>,
    /// Tokens are never reused, even across backends.
    minted: u64,
}

pub(super) enum Wait {
    Request(RemoteReply),
    Confirm(RemoteReply),
}

fn error(reply: &RemoteReply, code: ErrorCode, message: &str) {
    let _ = reply.send(InventoryReply::Error(code, message.to_owned()));
}

fn state(effective: ReviewEffective) -> review::State {
    match effective {
        ReviewEffective::Enabled => review::State::Enabled,
        ReviewEffective::Disabled => review::State::Disabled,
        ReviewEffective::Unknown => review::State::Unknown,
    }
}

impl SessionView {
    pub(crate) fn remote_accounts(&self) -> Option<Accounts> {
        self.codex_account_feed().as_ref().map(Accounts::from_feed)
    }

    /// The review chip's state; `None` while the chip is hidden.
    pub(crate) fn remote_review(&self) -> Option<review::Review> {
        let review = self.desktop.review();
        let mode = review.mode()?;
        Some(review::Review {
            state: state(mode.effective),
            scope: match mode.source {
                ReviewSource::Default => Some(review::Source::Default),
                ReviewSource::Global => Some(review::Source::Global),
                ReviewSource::Clone => Some(review::Source::Repository),
                ReviewSource::Unknown => None,
            },
            changing: review.changing(),
        })
    }

    /// `switch_account`, as the account picker's row (Codex or Claude): the active account
    /// needs nothing; another runs `/osdy-profile <name>`.
    pub(crate) fn remote_switch_account(
        &mut self,
        name: &str,
        reply: RemoteReply,
        cx: &mut Context<Self>,
    ) {
        if !self.remote_ready() {
            return error(&reply, ErrorCode::NotReady, NOT_READY);
        }
        let Some(feed) = self.codex_account_feed() else {
            return error(&reply, ErrorCode::NotReady, EXTENSION_MISSING);
        };
        let Some(account) = feed
            .accounts
            .iter()
            .chain(&feed.claude_accounts)
            .find(|account| account.name == name)
        else {
            return error(
                &reply,
                ErrorCode::BadRequest,
                &format!("Unknown account \"{name}\""),
            );
        };
        if account.active {
            let _ = reply.send(InventoryReply::Done);
            return;
        }
        let Some(name) = account.command_name() else {
            return error(
                &reply,
                ErrorCode::BadRequest,
                "This account name cannot be selected here",
            );
        };
        let command = format!("/osdy-profile {name}");
        // `{}` once sent: the extension's confirmation reaches the phone
        // as a dialog, so the phone mustn't wait for the answer to it.
        self.run_gated_codex_command(command, None, Some(reply), true, cx);
    }

    /// `account_usage`: one account's `/osdy-usage <name>`, as the picker's
    /// usage button, or every account's, as the plan-limits Refresh button.
    pub(crate) fn remote_account_usage(
        &mut self,
        name: Option<&str>,
        reply: RemoteReply,
        cx: &mut Context<Self>,
    ) {
        if !self.remote_ready() {
            return error(&reply, ErrorCode::NotReady, NOT_READY);
        }
        let feed = self.codex_account_feed().filter(|_| self.has_codex_usage());
        let Some(feed) = feed else {
            return error(&reply, ErrorCode::NotReady, EXTENSION_MISSING);
        };
        let Some(name) = name else {
            self.refresh_codex_usage(true, Some(reply), cx);
            return;
        };
        let Some(account) = feed
            .accounts
            .iter()
            .chain(&feed.claude_accounts)
            .find(|account| account.name == name)
        else {
            return error(
                &reply,
                ErrorCode::BadRequest,
                &format!("Unknown account \"{name}\""),
            );
        };
        let Some(request) = UsageRequest::new(account) else {
            return error(
                &reply,
                ErrorCode::BadRequest,
                "This account name cannot be selected here",
            );
        };
        self.run_gated_codex_command(request.command(), None, Some(reply), false, cx);
    }

    /// `set_review_mode`, as a row of the review chip: Gentle Shell answers
    /// the confirmation to show (or, if it asks none, applies it).
    pub(crate) fn remote_set_review_mode(
        &mut self,
        enabled: bool,
        scope: review::Scope,
        reply: RemoteReply,
        cx: &mut Context<Self>,
    ) {
        if !self.remote_ready() {
            return error(&reply, ErrorCode::NotReady, NOT_READY);
        }
        if self.desktop.review().mode().is_none() {
            return error(
                &reply,
                ErrorCode::NotReady,
                "Review mode is not available for this agent",
            );
        }
        if self.remote_review.wait.is_some() || self.desktop.review().changing() {
            return error(&reply, ErrorCode::NotReady, &Report::Busy.message());
        }
        let scope = match scope {
            review::Scope::Repository => ReviewScope::Clone,
            review::Scope::Global => ReviewScope::Global,
        };
        self.remote_review.wait = Some(Wait::Request(reply));
        self.request_review_mode(enabled, scope, cx);
    }

    /// `confirm_review_mode`: approve the confirmation `token` stands for,
    /// as the card's button does, while the desktop still shows it.
    pub(crate) fn remote_confirm_review_mode(
        &mut self,
        token: &str,
        reply: RemoteReply,
        cx: &mut Context<Self>,
    ) {
        if !self.remote_ready() {
            return error(&reply, ErrorCode::NotReady, NOT_READY);
        }
        let shown = self.desktop.review().confirmation();
        let current = self
            .remote_review
            .shown
            .as_ref()
            .is_some_and(|(minted, confirmation)| minted == token && shown == Some(confirmation));
        if !current {
            return error(&reply, ErrorCode::BadRequest, STALE);
        }
        if self.remote_review.wait.is_some() {
            return error(&reply, ErrorCode::NotReady, &Report::Busy.message());
        }
        self.remote_review.shown = None;
        self.remote_review.wait = Some(Wait::Confirm(reply));
        self.confirm_review_mode(cx);
    }

    /// The review slice applied something: once the phone's change has
    /// settled, answer it with its failure, the confirmation, or the state.
    pub(super) fn settle_remote_review(&mut self, failure: Option<String>) {
        if self.desktop.review().changing() {
            return;
        }
        let Some(wait) = self.remote_review.wait.take() else {
            return;
        };
        let (reply, confirming) = match wait {
            Wait::Request(reply) => (reply, false),
            Wait::Confirm(reply) => (reply, true),
        };
        if let Some(message) = failure {
            return error(&reply, ErrorCode::NotReady, &message);
        }
        let review = self.desktop.review();
        let answer = match (review.confirmation(), review.mode()) {
            // The switch moved since the phone's confirmation: Gentle Shell
            // asked again and wrote nothing.
            (Some(_), _) if confirming => {
                InventoryReply::Error(ErrorCode::BadRequest, STALE.into())
            }
            (Some(confirmation), _) => {
                self.remote_review.minted += 1;
                let token = format!("r{}", self.remote_review.minted);
                let confirm =
                    review::Confirm::new(&confirmation.title, &confirmation.message, token.clone());
                self.remote_review.shown = Some((token, confirmation.clone()));
                InventoryReply::ReviewConfirm(ReviewConfirm { confirm })
            }
            (None, Some(mode)) => InventoryReply::ReviewSet(ReviewSet {
                state: state(mode.effective),
            }),
            (None, None) => InventoryReply::Error(
                ErrorCode::NotReady,
                "Review mode is not available for this agent".into(),
            ),
        };
        let _ = reply.send(answer);
    }
}
