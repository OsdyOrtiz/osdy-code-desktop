//! `usage_stats` for the phone (docs/remote-protocol.md, Usage): the two
//! tabs of this screen, read from the same sources and decided the same
//! way, without a view. Credentials stay where the screen keeps them: only
//! the display data reaches [`UsageReport`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use gentle_core::remote::usage::{
    Limit, Provider, ProviderStatus, Refresh, Stats, Subscription, SubscriptionState, UsageReport,
    Window,
};
use gentle_core::usage::stats::{StatsRange, aggregate_stats};
use gpui_kit::{AsyncApp, Entity};
use pi_rpc::desktop_rpc::{DesktopMethod, StatsScope, UsageRefresh};

use super::credentials::{CardState, ProviderCard, discover, read_auth};
use super::fetch::run_fetch;
use super::stats::{MAX_SESSION_BYTES, forget_sessions, load_sessions};
use super::view::subscription::{card_title, limit_name, window_label};
use super::{
    StatsSource, UsageEmpty, UsageMode, UsageState, UsageText, local_offset_secs, now_ms,
    rpc_usage_state, shell_stats,
};
use crate::features::session::{
    READ_DECIDE_WAIT, ReadOutcome, ReadRequest, ReadSupport, SessionView,
};

/// How long the phone's request waits for a Shell still reading.
const WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(100);

/// The screen's data for `range`. `session` is the agent the screen would
/// read through ([`crate::features::workspace::Workspace::remote_usage_session`]).
pub(crate) async fn report(
    session: Option<Entity<SessionView>>,
    range: StatsRange,
    refresh: bool,
    cx: &mut AsyncApp,
) -> UsageReport {
    let stats = {
        let session = session.clone();
        cx.spawn(async move |cx| stats(session, range, cx).await)
    };
    let subscription = subscription(session, refresh, cx).await;
    UsageReport {
        subscription,
        stats: stats.await,
    }
}

/// The Subscription tab: the session's RPC slice unless it is on the
/// legacy path (or there is no session), as [`super::UsageView::usage_mode`].
async fn subscription(
    session: Option<Entity<SessionView>>,
    refresh: bool,
    cx: &mut AsyncApp,
) -> Subscription {
    let rpc = session.filter(|session| {
        !session.read_with(cx, |session, _| session.subscription_snapshot().legacy)
    });
    let Some(session) = rpc else {
        return legacy(cx).await;
    };
    // The refresh asked for, until the Shell's channel takes it.
    let mut owed = refresh.then(Instant::now);
    let deadline = Instant::now() + WAIT;
    loop {
        // Seeding is idempotent; capabilities may arrive while waiting.
        session.update(cx, |session, cx| session.subscription_seed(cx));
        if owed.is_some() {
            // Sends nothing while capabilities are pending or the channel busy.
            session.update(cx, |session, cx| session.subscription_refresh(cx));
        }
        let snapshot = session.read_with(cx, |session, _| session.subscription_snapshot());
        if snapshot.legacy {
            return legacy(cx).await;
        }
        if let Some(asked) = owed
            && refresh_issued(
                snapshot.last_refresh,
                snapshot.refreshable,
                snapshot.not_ready,
                asked,
            )
        {
            owed = None;
        }
        let state = rpc_usage_state(
            snapshot.not_ready,
            snapshot.pending,
            &snapshot.providers,
            snapshot.error.clone(),
            now_ms(),
        );
        let in_flight = refresh && snapshot.pending;
        let expired = Instant::now() >= deadline;
        if let Some(state) = settled(state, owed.is_some(), in_flight, expired) {
            return wire_subscription(state, UsageMode::Rpc);
        }
        cx.background_executor().timer(POLL).await;
    }
}

/// Whether the refresh the phone `asked` for at that moment went out, or
/// the Shell, its capabilities known, can't take one.
fn refresh_issued(
    last_refresh: Option<Instant>,
    refreshable: bool,
    not_ready: bool,
    asked: Instant,
) -> bool {
    last_refresh.is_some_and(|at| at >= asked) || (!not_ready && !refreshable)
}

/// What the phone gets now, or `None` to look again: an `owed` refresh and
/// one `in_flight` are waited for, as is a Shell still reading, until the
/// wait `expired`. A refresh never sent answers `loading`, so the phone asks
/// again instead of taking the cached cards as fresh.
fn settled(state: UsageState, owed: bool, in_flight: bool, expired: bool) -> Option<UsageState> {
    if owed {
        return expired.then_some(UsageState::Loading);
    }
    let waiting = state == UsageState::Loading || in_flight;
    (!waiting || expired).then_some(state)
}

/// The legacy `auth.json` + provider API path, every card fetched.
async fn legacy(cx: &mut AsyncApp) -> Subscription {
    let auth_path = pi_rpc::resolve_homes().agent.join("auth.json");
    let now = now_ms();
    let discovery = cx
        .background_executor()
        .spawn(async move { read_auth(&auth_path).map(|auth| discover(&auth, now)) })
        .await;
    let discovery = match discovery {
        Ok(discovery) => discovery,
        Err(error) => return wire_subscription(UsageState::Failed(error), UsageMode::Legacy),
    };
    let mut cards = Vec::new();
    let mut fetches = Vec::new();
    for (card, fetch) in discovery.cards {
        if let Some(fetch) = fetch {
            fetches.push((
                cards.len(),
                cx.background_executor()
                    .spawn(async move { run_fetch(fetch, now) }),
            ));
        }
        cards.push(card);
    }
    for (index, fetch) in fetches {
        cards[index].state = fetch.await;
    }
    let state = UsageState::Loaded {
        cards,
        others: discovery.others,
        empty: UsageEmpty::SignedIn,
    };
    wire_subscription(state, UsageMode::Legacy)
}

/// A screen message the phone may see: the app's own text (an HTTP status
/// included), `fallback` for a diagnostic the app only passes through (the
/// Shell's error, a network or file error), which stays on the desktop.
fn wire_text(text: &UsageText, fallback: &'static str) -> String {
    match text {
        UsageText::Key(_) | UsageText::HttpStatus(..) => text.render(),
        UsageText::Detail(..) | UsageText::PathError(..) | UsageText::External(_) => {
            crate::shared::i18n::t(fallback).to_string()
        }
    }
}

fn wire_subscription(state: UsageState, mode: UsageMode) -> Subscription {
    Subscription::bounded(match state {
        UsageState::Loading => SubscriptionState::Loading,
        UsageState::Failed(error) => {
            SubscriptionState::Failed(wire_text(&error, "Could not read subscription usage"))
        }
        UsageState::Loaded { cards, others, .. } => SubscriptionState::Loaded {
            providers: cards.iter().map(|card| wire_card(card, mode)).collect(),
            others,
        },
    })
}

/// One card as the screen renders it: its status chip, its note and the
/// meters it shows.
fn wire_card(card: &ProviderCard, mode: UsageMode) -> Provider {
    let note = |text| {
        Some(wire_text(
            text,
            "Usage could not be read for this provider.",
        ))
    };
    let (status, usage, message) = match &card.state {
        CardState::Loading => (ProviderStatus::Loading, None, None),
        CardState::Ready(usage) => (ProviderStatus::Ok, Some(usage), None),
        CardState::Note(text) => (ProviderStatus::Ok, None, note(text)),
        CardState::SignIn(text) => (ProviderStatus::SignedOut, None, note(text)),
        CardState::Failed(error) => (ProviderStatus::Failed, None, note(error)),
        CardState::Pending(usage) => (ProviderStatus::Pending, usage.as_ref(), None),
        CardState::Stale(usage) => (ProviderStatus::Stale, usage.as_ref(), None),
        CardState::Unavailable => (ProviderStatus::Unavailable, None, None),
    };
    Provider {
        id: card.id.clone(),
        title: card_title(card, mode).to_string(),
        status,
        plan: usage.and_then(|usage| usage.plan.clone()),
        message,
        // The screen says "updated …" only for a ready card.
        fetched_at: match &card.state {
            CardState::Ready(usage) => Some(usage.fetched_at),
            _ => None,
        },
        refresh: card.refresh.map(|refresh| match refresh {
            UsageRefresh::Unsupported => Refresh::Unsupported,
            UsageRefresh::OutOfScope => Refresh::OutOfScope,
        }),
        limits: usage
            .map(|usage| {
                usage
                    .limits
                    .iter()
                    .map(|limit| Limit {
                        name: limit_name(limit, mode),
                        limit_reached: limit.limit_reached,
                        windows: limit
                            .windows
                            .iter()
                            .map(|window| Window::new(window, window_label(window)))
                            .collect(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// The Local stats tab: Gentle Shell's aggregation when the session's Shell
/// offers it (an undecided one is waited for, as the screen does), the
/// session files otherwise or when the Shell fails or doesn't answer.
async fn stats(
    session: Option<Entity<SessionView>>,
    range: StatsRange,
    cx: &mut AsyncApp,
) -> Stats {
    if let Some(session) = session {
        let decide_by = Instant::now() + READ_DECIDE_WAIT;
        loop {
            match session.read_with(cx, |session, _| {
                session.read_support(DesktopMethod::GetUsageStats)
            }) {
                ReadSupport::Rpc => {
                    if let Some(stats) = shell(&session, range, cx).await {
                        return stats;
                    }
                    break;
                }
                ReadSupport::NotReady if Instant::now() < decide_by => {
                    cx.background_executor().timer(POLL).await;
                }
                ReadSupport::NotReady | ReadSupport::Legacy => break,
            }
        }
    }
    files(range, cx).await
}

async fn shell(
    session: &Entity<SessionView>,
    range: StatsRange,
    cx: &mut AsyncApp,
) -> Option<Stats> {
    let request = ReadRequest::UsageStats {
        range: shell_stats::rpc_range(range),
        scope: StatsScope::All,
    };
    let ticket = session
        .update(cx, |session, cx| session.read(request, cx))
        .ok()?;
    let deadline = Instant::now() + WAIT;
    let stats = loop {
        if let Some(outcome) = session.update(cx, |session, _| session.take_read(ticket)) {
            let ReadOutcome::UsageStats(stats) = outcome else {
                return None;
            };
            break stats;
        }
        if Instant::now() >= deadline {
            return None;
        }
        cx.background_executor().timer(POLL).await;
    };
    let source = StatsSource::Shell {
        notes: shell_stats::shell_notes(&stats),
        day_cost: shell_stats::has_day_cost(&stats),
    };
    let summary = cx
        .background_executor()
        .spawn(
            async move { shell_stats::shell_summary(&stats, range, now_ms(), local_offset_secs()) },
        )
        .await;
    Some(Stats::bounded(
        &summary,
        range,
        source.day_cost(),
        source.notes(),
    ))
}

async fn files(range: StatsRange, cx: &mut AsyncApp) -> Stats {
    let root = pi_rpc::resolve_homes().agent.join("sessions");
    let (data, offset, summary) = cx
        .background_executor()
        .spawn(async move {
            let offset = local_offset_secs();
            let data = load_sessions(&root, MAX_SESSION_BYTES);
            // The parsed sessions are only worth keeping while the screen
            // is open; the phone's read doesn't keep it open.
            forget_sessions();
            let summary = aggregate_stats(&data.sessions, range, now_ms(), offset);
            (data, offset, summary)
        })
        .await;
    let source = StatsSource::Files {
        data: Arc::new(data),
        offset,
    };
    Stats::bounded(&summary, range, source.day_cost(), source.notes())
}

#[cfg(test)]
mod tests {
    use gentle_core::i18n::Language;
    use gentle_core::usage::subscription::{ProviderUsage, UsageLimit, UsageWindow};
    use serde_json::{json, to_value};

    use super::*;
    use crate::shared::i18n::with_test_language;

    fn card(id: &str, state: CardState) -> ProviderCard {
        ProviderCard {
            id: id.into(),
            title: "ChatGPT · Codex".into(),
            state,
            refresh: None,
        }
    }

    fn usage() -> ProviderUsage {
        ProviderUsage {
            provider: "openai-codex".into(),
            plan: Some("plus".into()),
            limits: vec![UsageLimit {
                name: "limit".into(),
                limit_reached: true,
                windows: vec![UsageWindow {
                    label: String::new(),
                    used_percent: 41.6,
                    window_seconds: 18_000.0,
                    reset_at: Some(1_730_003_600_000),
                    used: None,
                    budget: None,
                }],
            }],
            fetched_at: 1_730_000_000_000,
        }
    }

    #[test]
    fn a_refresh_is_owed_until_the_shell_issues_it() {
        let asked = Instant::now();
        // Capabilities pending, or the channel busy: no refresh went out.
        assert!(!refresh_issued(None, false, true, asked));
        assert!(!refresh_issued(None, true, false, asked));
        // An earlier refresh doesn't stand for this one.
        let before = asked - Duration::from_secs(1);
        assert!(!refresh_issued(Some(before), true, false, asked));
        assert!(refresh_issued(Some(asked), true, false, asked));
        // A Shell that can't refresh owes nothing.
        assert!(refresh_issued(None, false, false, asked));

        let cached = || UsageState::Loaded {
            cards: vec![card("openai-codex", CardState::Ready(usage()))],
            others: vec![],
            empty: UsageEmpty::Reported,
        };
        // The cached cards wait for the owed refresh, then for its answer.
        assert_eq!(settled(cached(), true, false, false), None);
        assert_eq!(settled(cached(), false, true, false), None);
        assert_eq!(settled(cached(), false, false, false), Some(cached()));
        // Never sent within the wait: the phone asks again, not stale success.
        assert_eq!(
            settled(cached(), true, false, true),
            Some(UsageState::Loading)
        );
        assert_eq!(settled(cached(), false, true, true), Some(cached()));
        assert_eq!(settled(UsageState::Loading, false, false, false), None);
        assert_eq!(
            settled(UsageState::Loading, false, false, true),
            Some(UsageState::Loading)
        );
    }

    #[test]
    fn shell_diagnostics_do_not_reach_the_phone() {
        const PRIVATE: &str = "fake-token fake@example.invalid fake-account-id";
        with_test_language(Language::English, || {
            let failed = rpc_usage_state(false, false, &[], Some(PRIVATE.into()), 0);
            let wire = to_value(wire_subscription(failed, UsageMode::Rpc)).unwrap();
            assert!(!wire.to_string().contains("fake"), "{wire}");
            assert_eq!(
                wire,
                json!({"providers": [], "error": "Could not read subscription usage"})
            );
            let unreadable = UsageState::Failed(UsageText::PathError(
                "/Users/fake/auth.json".into(),
                PRIVATE.into(),
            ));
            let wire = to_value(wire_subscription(unreadable, UsageMode::Legacy)).unwrap();
            assert_eq!(wire["error"], "Could not read subscription usage");
            for (state, message) in [
                (
                    CardState::Failed(UsageText::Detail("Network error: {detail}", PRIVATE.into())),
                    "Usage could not be read for this provider.",
                ),
                (
                    CardState::Failed(UsageText::External(PRIVATE.into())),
                    "Usage could not be read for this provider.",
                ),
                // Only a status the app read is one; digits or nothing in a
                // passed-through detail are not.
                (
                    CardState::Failed(UsageText::Detail("Network error: {detail}", String::new())),
                    "Usage could not be read for this provider.",
                ),
                (
                    CardState::Failed(UsageText::Detail("Network error: {detail}", "503".into())),
                    "Usage could not be read for this provider.",
                ),
                // App-owned notes, a status code included, still say why.
                (
                    CardState::Failed(UsageText::HttpStatus(
                        "Usage request failed (HTTP {detail}).",
                        503,
                    )),
                    "Usage request failed (HTTP 503).",
                ),
                (
                    CardState::SignIn("No access token stored — sign in again.".into()),
                    "No access token stored — sign in again.",
                ),
            ] {
                let provider = wire_card(&card("openai-codex", state), UsageMode::Legacy);
                assert_eq!(provider.message.as_deref(), Some(message));
            }
        });
    }

    #[test]
    fn cards_carry_what_the_screen_shows_and_omit_the_rest() {
        with_test_language(Language::English, || {
            let ready = wire_card(
                &card("openai-codex", CardState::Ready(usage())),
                UsageMode::Legacy,
            );
            assert_eq!(
                to_value(ready).unwrap(),
                json!({"id": "openai-codex", "title": "ChatGPT · Codex", "status": "ok", "plan": "plus",
                    "fetchedAt": 1_730_000_000_000i64, "limits": [{"name": "limit", "limitReached": true,
                    "windows": [{"label": "period", "percent": 42, "resetsAt": 1_730_003_600_000i64}]}]})
            );
            // Last good data stays on a pending card, but not its age.
            let pending = wire_card(
                &card("openai-codex", CardState::Pending(Some(usage()))),
                UsageMode::Rpc,
            );
            let pending = to_value(pending).unwrap();
            assert_eq!(pending["status"], "pending");
            assert!(pending.get("fetchedAt").is_none());
            assert_eq!(pending["limits"][0]["windows"][0]["percent"], 42);
            let signed_out = wire_card(
                &card(
                    "anthropic",
                    CardState::SignIn("No access token stored — sign in again.".into()),
                ),
                UsageMode::Legacy,
            );
            assert_eq!(
                to_value(signed_out).unwrap(),
                json!({"id": "anthropic", "title": "ChatGPT · Codex", "status": "signed_out",
                    "message": "No access token stored — sign in again.", "limits": []})
            );
            let bridge = wire_card(
                &card("claude-bridge", CardState::Unavailable),
                UsageMode::Rpc,
            );
            assert_eq!(bridge.title, "Claude Code · bridge");
        });
    }
}
