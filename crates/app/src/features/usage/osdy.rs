//! Osdy Usage: the app's own subscription usage, read straight from the
//! stored sign-ins (`auth.json`) for every provider with a usage endpoint
//! (Codex, OpenAI, Claude, NaN), independent of the model the agent tab runs.
//! It refreshes on its own every [`REFRESH_EVERY`], after turns (throttled by
//! [`MIN_GAP`]) and on demand. Gentle Shell's subscription RPC only fills in
//! providers Osdy Usage has no data for.

use std::time::{Duration, Instant};

use gpui_kit::*;

use gentle_core::usage::subscription::{ProviderUsage, provider_alias};
use pi_rpc::desktop_rpc::{
    ProviderUsage as RpcProviderUsage, UsageLimit as RpcUsageLimit, UsageResetAt, UsageStatus,
    UsageWindow as RpcUsageWindow,
};

use super::credentials::{CardState, ProviderCard, discover, read_auth};
use super::fetch::run_fetch;
use super::{UsageEmpty, UsageState, now_ms};

/// How often Osdy Usage reads every provider on its own.
const REFRESH_EVERY: Duration = Duration::from_secs(5 * 60);
/// The shortest gap between two automatic reads (a manual one skips it).
const MIN_GAP: Duration = Duration::from_secs(60);

pub struct OsdyUsage {
    usage: UsageState,
    /// When the last read started; `None` before the first.
    last_read: Option<Instant>,
    reading: bool,
    _read: Task<()>,
    _timer: Task<()>,
}

impl Global for OsdyUsage {}

/// Read once now and then every [`REFRESH_EVERY`] for as long as the app runs.
pub fn init(cx: &mut App) {
    let timer = cx.spawn(async move |cx| {
        loop {
            cx.update(|cx| refresh(false, cx));
            cx.background_executor().timer(REFRESH_EVERY).await;
        }
    });
    cx.set_global(OsdyUsage {
        usage: UsageState::Loading,
        last_read: None,
        reading: false,
        _read: Task::ready(()),
        _timer: timer,
    });
}

/// What Osdy Usage holds now (cards keep their last good windows while a
/// read runs or after one fails).
pub(super) fn usage(cx: &App) -> Option<&UsageState> {
    cx.try_global::<OsdyUsage>().map(|osdy| &osdy.usage)
}

/// Read every provider again. `force` (the refresh button, the chip) skips
/// the [`MIN_GAP`] throttle; a read already running is never doubled.
pub(crate) fn refresh(force: bool, cx: &mut App) {
    let Some(osdy) = cx.try_global::<OsdyUsage>() else {
        return;
    };
    let now = Instant::now();
    if osdy.reading
        || (!force
            && osdy
                .last_read
                .is_some_and(|last| now.duration_since(last) < MIN_GAP))
    {
        return;
    }
    let auth_path = pi_rpc::resolve_homes().agent.join("auth.json");
    let read = cx.spawn(async move |cx| {
        let now = now_ms();
        let discovery = cx
            .background_executor()
            .spawn(async move { read_auth(&auth_path).map(|auth| discover(&auth, now)) })
            .await;
        let discovery = match discovery {
            Ok(discovery) => discovery,
            Err(error) => {
                cx.update(|cx| {
                    cx.update_global::<OsdyUsage, _>(|osdy, _| {
                        osdy.reading = false;
                        if !matches!(osdy.usage, UsageState::Loaded { .. }) {
                            osdy.usage = UsageState::Failed(error);
                        }
                    })
                });
                return;
            }
        };
        let mut pending = Vec::new();
        let mut cards = Vec::new();
        for (card, fetch) in discovery.cards {
            if let Some(fetch) = fetch {
                let id = card.id.clone();
                pending.push((
                    id,
                    cx.background_executor()
                        .spawn(async move { run_fetch(fetch, now) }),
                ));
            }
            cards.push(card);
        }
        cx.update(|cx| {
            cx.update_global::<OsdyUsage, _>(|osdy, _| {
                let previous = std::mem::replace(&mut osdy.usage, UsageState::Loading);
                osdy.usage = UsageState::Loaded {
                    cards: cards
                        .into_iter()
                        .map(|card| starting(previous_state(&previous, &card.id), card))
                        .collect(),
                    others: discovery.others,
                    empty: UsageEmpty::SignedIn,
                };
            })
        });
        for (id, task) in pending {
            let state = task.await;
            cx.update(|cx| {
                cx.update_global::<OsdyUsage, _>(|osdy, _| {
                    if let UsageState::Loaded { cards, .. } = &mut osdy.usage
                        && let Some(card) = cards.iter_mut().find(|c| c.id == id)
                    {
                        card.state = settled(&card.state, state);
                    }
                })
            });
        }
        cx.update(|cx| cx.update_global::<OsdyUsage, _>(|osdy, _| osdy.reading = false));
    });
    cx.update_global::<OsdyUsage, _>(|osdy, _| {
        osdy.reading = true;
        osdy.last_read = Some(now);
        osdy._read = read;
    });
}

fn previous_state<'a>(usage: &'a UsageState, id: &str) -> Option<&'a CardState> {
    match usage {
        UsageState::Loaded { cards, .. } => cards.iter().find(|c| c.id == id).map(|c| &c.state),
        _ => None,
    }
}

/// The windows a card last showed, when it showed any.
fn last_good(state: &CardState) -> Option<&ProviderUsage> {
    match state {
        CardState::Ready(usage)
        | CardState::Pending(Some(usage))
        | CardState::Stale(Some(usage)) => Some(usage),
        _ => None,
    }
}

/// A card about to be read: it keeps its last good windows, marked as updating.
fn starting(previous: Option<&CardState>, mut card: ProviderCard) -> ProviderCard {
    if matches!(card.state, CardState::Loading)
        && let Some(usage) = previous.and_then(last_good)
    {
        card.state = CardState::Pending(Some(usage.clone()));
    }
    card
}

/// A finished read: a failure keeps the last good windows, marked stale.
fn settled(current: &CardState, next: CardState) -> CardState {
    match (last_good(current), next) {
        (Some(usage), CardState::Failed(_)) => CardState::Stale(Some(usage.clone())),
        (_, next) => next,
    }
}

/// Two providers that bill the same subscription share a key.
fn subscription_key(id: &str) -> String {
    provider_alias(id).map_or_else(|| id.to_string(), str::to_string)
}

/// The Subscription tab's cards: Osdy Usage's own, except where a provider
/// has no windows here and Gentle Shell reports it; providers only Gentle
/// Shell knows follow.
pub(super) fn merge_cards(osdy: Vec<ProviderCard>, rpc: Vec<ProviderCard>) -> Vec<ProviderCard> {
    let mut rpc: Vec<Option<ProviderCard>> = rpc.into_iter().map(Some).collect();
    let mut cards: Vec<ProviderCard> = osdy
        .into_iter()
        .map(|card| {
            let key = subscription_key(&card.id);
            let shell = rpc
                .iter_mut()
                .find(|c| c.as_ref().is_some_and(|c| subscription_key(&c.id) == key));
            match shell {
                Some(shell) if last_good(&card.state).is_none() => shell.take().unwrap_or(card),
                Some(shell) => {
                    shell.take();
                    card
                }
                None => card,
            }
        })
        .collect();
    cards.extend(rpc.into_iter().flatten());
    cards
}

/// What the Subscription tab shows: Osdy Usage merged with Gentle Shell's
/// report (`None` when the window has no agent tab or its Shell lacks it).
pub(super) fn combined(osdy: Option<&UsageState>, rpc: Option<UsageState>) -> UsageState {
    let osdy = osdy.cloned().unwrap_or(UsageState::Loading);
    match (osdy, rpc) {
        (osdy, None) => osdy,
        (
            UsageState::Loaded {
                cards,
                others,
                empty,
            },
            Some(UsageState::Loaded { cards: shell, .. }),
        ) => UsageState::Loaded {
            cards: merge_cards(cards, shell),
            others,
            empty,
        },
        (
            UsageState::Loaded {
                cards,
                others,
                empty,
            },
            Some(_),
        ) => UsageState::Loaded {
            cards,
            others,
            empty,
        },
        (
            _,
            Some(UsageState::Loaded {
                cards,
                others,
                empty,
            }),
        ) if !cards.is_empty() => UsageState::Loaded {
            cards,
            others,
            empty,
        },
        (osdy, Some(_)) => osdy,
    }
}

fn rpc_window(window: &gentle_core::usage::subscription::UsageWindow) -> RpcUsageWindow {
    RpcUsageWindow {
        label: window.label.clone(),
        used_percent: window.used_percent,
        window_seconds: window.window_seconds,
        reset_at: window
            .reset_at
            .map_or(UsageResetAt::Null, |ms| UsageResetAt::At(ms as f64)),
        used: window.used,
        budget: window.budget,
    }
}

/// A card with windows in the wire shape the plan-limits chip reads.
fn card_provider(card: &ProviderCard) -> Option<RpcProviderUsage> {
    let (usage, status) = match &card.state {
        CardState::Ready(usage) => (usage, UsageStatus::Ok),
        CardState::Pending(Some(usage)) => (usage, UsageStatus::Pending),
        CardState::Stale(Some(usage)) => (usage, UsageStatus::Stale),
        _ => return None,
    };
    Some(RpcProviderUsage {
        provider: card.id.clone(),
        status,
        fetched_at: Some(usage.fetched_at as f64),
        plan: usage.plan.clone(),
        refresh: None,
        limits: usage
            .limits
            .iter()
            .map(|limit| RpcUsageLimit {
                name: limit.name.clone(),
                limit_reached: limit.limit_reached,
                scope: None,
                windows: limit.windows.iter().map(rpc_window).collect(),
            })
            .collect(),
    })
}

/// What the plan-limits chip reads: Osdy Usage's providers with windows
/// first, then Gentle Shell's for any subscription Osdy Usage has none for.
pub(crate) fn chip_providers(rpc: &[RpcProviderUsage], cx: &App) -> Vec<RpcProviderUsage> {
    merge_providers(usage(cx), rpc)
}

fn merge_providers(osdy: Option<&UsageState>, rpc: &[RpcProviderUsage]) -> Vec<RpcProviderUsage> {
    let mut providers: Vec<RpcProviderUsage> = match osdy {
        Some(UsageState::Loaded { cards, .. }) => cards.iter().filter_map(card_provider).collect(),
        _ => Vec::new(),
    };
    let covered: Vec<String> = providers
        .iter()
        .map(|p| subscription_key(&p.provider))
        .collect();
    providers.extend(
        rpc.iter()
            .filter(|p| !covered.contains(&subscription_key(&p.provider)))
            .cloned(),
    );
    providers
}

#[cfg(test)]
mod tests {
    use super::{
        CardState, ProviderCard, UsageEmpty, UsageState, combined, merge_cards, merge_providers,
        settled, starting,
    };
    use gentle_core::usage::subscription::{ProviderUsage, UsageLimit, UsageWindow};
    use pi_rpc::desktop_rpc::{ProviderUsage as RpcProviderUsage, UsageResetAt, UsageStatus};

    const NOW: i64 = 1_762_400_000_000;

    fn usage(provider: &str, percent: f64) -> ProviderUsage {
        ProviderUsage {
            provider: provider.into(),
            plan: None,
            limits: vec![UsageLimit {
                name: "claude".into(),
                windows: vec![UsageWindow {
                    label: "5h".into(),
                    used_percent: percent,
                    window_seconds: 18_000.0,
                    reset_at: Some(NOW + 1_000),
                    used: None,
                    budget: None,
                }],
                limit_reached: false,
            }],
            fetched_at: NOW,
        }
    }

    fn card(id: &str, state: CardState) -> ProviderCard {
        ProviderCard {
            id: id.into(),
            title: id.to_string().into(),
            state,
            refresh: None,
        }
    }

    fn rpc(provider: &str, percent: f64) -> RpcProviderUsage {
        super::card_provider(&card(provider, CardState::Ready(usage(provider, percent))))
            .expect("a ready card has windows")
    }

    #[test]
    fn a_read_keeps_the_last_good_windows_while_running_and_after_failing() {
        let good = CardState::Ready(usage("anthropic", 40.0));
        let running = starting(Some(&good), card("anthropic", CardState::Loading));
        assert_eq!(
            running.state,
            CardState::Pending(Some(usage("anthropic", 40.0)))
        );

        let failed = settled(&running.state, CardState::Failed("Network error".into()));
        assert_eq!(failed, CardState::Stale(Some(usage("anthropic", 40.0))));

        // Fresh data replaces it; a token problem is shown as such.
        let fresh = settled(&running.state, CardState::Ready(usage("anthropic", 55.0)));
        assert_eq!(fresh, CardState::Ready(usage("anthropic", 55.0)));
        let sign_in = settled(&running.state, CardState::SignIn("expired".into()));
        assert!(matches!(sign_in, CardState::SignIn(_)));

        // A first read has nothing to keep.
        let first = starting(None, card("anthropic", CardState::Loading));
        assert_eq!(first.state, CardState::Loading);
        assert!(matches!(
            settled(&first.state, CardState::Failed("x".into())),
            CardState::Failed(_)
        ));
    }

    #[test]
    fn osdy_cards_win_and_shell_fills_the_rest() {
        let osdy = vec![
            card("anthropic", CardState::Ready(usage("anthropic", 40.0))),
            card("openai-codex", CardState::SignIn("expired".into())),
        ];
        let shell = vec![
            card("claude", CardState::Ready(usage("claude", 90.0))),
            card("codex", CardState::Ready(usage("codex", 10.0))),
            card("copilot", CardState::Unavailable),
        ];
        let merged = merge_cards(osdy, shell);
        let ids: Vec<&str> = merged.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["anthropic", "codex", "copilot"]);
        assert_eq!(merged[0].state, CardState::Ready(usage("anthropic", 40.0)));
    }

    #[test]
    fn the_subscription_tab_combines_both_sources() {
        let osdy = UsageState::Loaded {
            cards: vec![card(
                "anthropic",
                CardState::Ready(usage("anthropic", 40.0)),
            )],
            others: vec!["openrouter".into()],
            empty: UsageEmpty::SignedIn,
        };
        // No Shell report: Osdy Usage alone.
        assert_eq!(combined(Some(&osdy), None), osdy);
        // Shell still loading: Osdy Usage alone.
        assert_eq!(combined(Some(&osdy), Some(UsageState::Loading)), osdy);
        // Osdy Usage still loading, Shell has cards: show them.
        let shell = UsageState::Loaded {
            cards: vec![card("copilot", CardState::Unavailable)],
            others: Vec::new(),
            empty: UsageEmpty::Reported,
        };
        assert_eq!(combined(None, Some(shell.clone())), shell);
        assert_eq!(combined(None, None), UsageState::Loading);
    }

    #[test]
    fn the_chip_reads_osdy_usage_before_the_shell() {
        let osdy = UsageState::Loaded {
            cards: vec![
                card(
                    "anthropic",
                    CardState::Stale(Some(usage("anthropic", 40.0))),
                ),
                card("nan", CardState::Failed("x".into())),
            ],
            others: Vec::new(),
            empty: UsageEmpty::SignedIn,
        };
        let providers = merge_providers(Some(&osdy), &[rpc("claude", 90.0), rpc("nan", 12.0)]);
        assert_eq!(providers.len(), 2);
        assert_eq!(providers[0].provider, "anthropic");
        assert_eq!(providers[0].status, UsageStatus::Stale);
        assert_eq!(providers[0].limits[0].windows[0].used_percent, 40.0);
        assert_eq!(
            providers[0].limits[0].windows[0].reset_at,
            UsageResetAt::At((NOW + 1_000) as f64)
        );
        assert_eq!(
            providers[1].provider, "nan",
            "the Shell fills a provider with no windows"
        );
        assert_eq!(
            merge_providers(None, &[rpc("claude", 90.0)])[0].provider,
            "claude"
        );
    }
}
