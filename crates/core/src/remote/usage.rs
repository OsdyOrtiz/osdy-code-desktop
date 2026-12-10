//! `usage_stats`' result: the desktop's Usage & stats screen as the phone
//! sees it (docs/remote-protocol.md, Usage), bounded. The app reads the
//! screen's own sources and renders its display text; this module only
//! shapes, caps and cuts what it is given.

use serde::Serialize;

use super::activity::FIELD_LIMIT;
use super::wire::head_slice;
use crate::usage::stats::{StatsRange, StatsSummary, UNKNOWN};
use crate::usage::subscription;
use crate::usage::time::civil_from_days;

const PROVIDER_LIMIT: usize = 16;
const LIMIT_LIMIT: usize = 16;
const WINDOW_LIMIT: usize = 16;
const ROW_LIMIT: usize = 50;
const NOTE_LIMIT: usize = 16;

/// The `range` param: `None` for anything but the three wire values.
pub fn parse_range(range: &str) -> Option<StatsRange> {
    match range {
        "all" => Some(StatsRange::All),
        "30d" => Some(StatsRange::Month),
        "7d" => Some(StatsRange::Week),
        _ => None,
    }
}

fn range_id(range: StatsRange) -> &'static str {
    match range {
        StatsRange::All => "all",
        StatsRange::Month => "30d",
        StatsRange::Week => "7d",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageReport {
    pub subscription: Subscription,
    pub stats: Stats,
}

// ── Subscription ────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Subscription {
    providers: Vec<Provider>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    others: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    loading: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

/// What the Subscription tab shows, as the screen holds it.
pub enum SubscriptionState {
    Loading,
    Failed(String),
    Loaded {
        providers: Vec<Provider>,
        others: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStatus {
    Ok,
    Loading,
    Pending,
    Stale,
    SignedOut,
    Failed,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refresh {
    Unsupported,
    OutOfScope,
}

/// One provider card.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: String,
    pub title: String,
    pub status: ProviderStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh: Option<Refresh>,
    pub limits: Vec<Limit>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub limit_reached: bool,
    pub windows: Vec<Window>,
}

/// One meter.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub label: String,
    pub percent: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<f64>,
}

impl Window {
    /// A window as the meter shows it, under the screen's `label`.
    pub fn new(window: &subscription::UsageWindow, label: String) -> Self {
        Self {
            label,
            // The meter's own rounding: never below zero, possibly above 100.
            percent: window.used_percent.max(0.0).round() as i64,
            resets_at: window.reset_at,
            used: window.used.filter(|v| v.is_finite()),
            budget: window.budget.filter(|v| v.is_finite()),
        }
    }
}

/// Cuts `text` to [`FIELD_LIMIT`] bytes keeping its start; `true` if cut.
fn cut(text: &mut String) -> bool {
    let len = head_slice(text, FIELD_LIMIT).len();
    let cut = len < text.len();
    text.truncate(len);
    cut
}

/// The first `limit` of `items`, and whether any were left out.
fn capped<T>(items: Vec<T>, limit: usize) -> (Vec<T>, bool) {
    let more = items.len() > limit;
    (items.into_iter().take(limit).collect(), more)
}

impl Subscription {
    pub fn bounded(state: SubscriptionState) -> Self {
        let mut truncated = false;
        let (providers, others, loading, error) = match state {
            SubscriptionState::Loading => (Vec::new(), Vec::new(), true, None),
            SubscriptionState::Failed(mut error) => {
                truncated |= cut(&mut error);
                (Vec::new(), Vec::new(), false, Some(error))
            }
            SubscriptionState::Loaded { providers, others } => {
                let (providers, more) = capped(providers, PROVIDER_LIMIT);
                truncated |= more;
                let (mut others, more) = capped(others, NOTE_LIMIT);
                truncated |= more;
                for other in &mut others {
                    truncated |= cut(other);
                }
                let providers = providers
                    .into_iter()
                    .map(|provider| provider.bounded(&mut truncated))
                    .collect();
                (providers, others, false, None)
            }
        };
        Self {
            providers,
            others,
            loading,
            error,
            truncated,
        }
    }
}

impl Provider {
    fn bounded(mut self, truncated: &mut bool) -> Self {
        for text in [&mut self.id, &mut self.title]
            .into_iter()
            .chain(self.plan.as_mut())
            .chain(self.message.as_mut())
        {
            *truncated |= cut(text);
        }
        let (limits, more) = capped(self.limits, LIMIT_LIMIT);
        *truncated |= more;
        self.limits = limits
            .into_iter()
            .map(|mut limit| {
                *truncated |= cut(&mut limit.name);
                let (windows, more) = capped(limit.windows, WINDOW_LIMIT);
                *truncated |= more;
                limit.windows = windows
                    .into_iter()
                    .map(|mut window| {
                        *truncated |= cut(&mut window.label);
                        window
                    })
                    .collect();
                limit
            })
            .collect();
        self
    }
}

// ── Stats ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stats {
    range: &'static str,
    totals: Totals,
    daily: Vec<Day>,
    models: Vec<ModelRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    providers: Option<Vec<ProviderRow>>,
    projects: Vec<ProjectRow>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notes: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Totals {
    tokens: u64,
    cost: f64,
    sessions: usize,
    messages: usize,
    active_days: usize,
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Day {
    date: String,
    tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    cost: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ModelRow {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    messages: usize,
    tokens: u64,
    cost: f64,
    share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ProviderRow {
    name: String,
    messages: usize,
    tokens: u64,
    cost: f64,
    share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ProjectRow {
    name: String,
    sessions: usize,
    messages: usize,
    tokens: u64,
    cost: f64,
}

fn day_key(day: i64) -> String {
    let (year, month, day) = civil_from_days(day);
    format!("{year:04}-{month:02}-{day:02}")
}

impl Stats {
    /// The Local stats tab for `range`. `day_cost`: whether the source's
    /// days carry their cost (the chart then can show it). `notes` are the
    /// tab's warnings, already in the desktop's language.
    pub fn bounded(
        summary: &StatsSummary,
        range: StatsRange,
        day_cost: bool,
        notes: Vec<String>,
    ) -> Self {
        let mut truncated = false;
        let mut text = |mut value: String| {
            truncated |= cut(&mut value);
            value
        };
        let more = summary.models.len() > ROW_LIMIT
            || summary.projects.len() > ROW_LIMIT
            || summary
                .providers
                .as_ref()
                .is_some_and(|providers| providers.len() > ROW_LIMIT)
            || notes.len() > NOTE_LIMIT;
        let totals = &summary.totals;
        let models = summary
            .models
            .iter()
            .take(ROW_LIMIT)
            .map(|model| ModelRow {
                name: text(model.model.clone()),
                provider: (!model.provider.is_empty() && model.provider != UNKNOWN)
                    .then(|| text(model.provider.clone())),
                messages: model.messages,
                tokens: model.tokens,
                cost: model.cost,
                share: model.share,
            })
            .collect();
        let providers = summary.providers.as_ref().map(|providers| {
            providers
                .iter()
                .take(ROW_LIMIT)
                .map(|provider| ProviderRow {
                    name: text(provider.provider.clone()),
                    messages: provider.messages,
                    tokens: provider.tokens,
                    cost: provider.cost,
                    share: provider.share,
                })
                .collect()
        });
        let projects = summary
            .projects
            .iter()
            .take(ROW_LIMIT)
            .map(|project| ProjectRow {
                name: text(project.project.clone()),
                sessions: project.sessions,
                messages: project.messages,
                tokens: project.tokens,
                cost: project.cost,
            })
            .collect();
        let notes = notes.into_iter().take(NOTE_LIMIT).map(&mut text).collect();
        Self {
            range: range_id(range),
            totals: Totals {
                tokens: totals.total,
                cost: totals.cost,
                sessions: summary.sessions,
                messages: summary.messages,
                active_days: summary.active_days,
                input: totals.input,
                output: totals.output,
                cache_read: totals.cache_read,
                cache_write: totals.cache_write,
            },
            daily: summary
                .daily
                .iter()
                .map(|day| Day {
                    date: day_key(day.day),
                    tokens: day.tokens,
                    cost: day_cost.then_some(day.cost),
                })
                .collect(),
            models,
            providers,
            projects,
            notes,
            truncated: truncated || more,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::*;
    use crate::usage::stats::{
        DayStats, ModelStats, ProjectStats, ProviderStats, SessionRecord, TokenTotals, UsageRecord,
        aggregate_stats,
    };
    use crate::usage::time::{DAY, days_from_civil};

    fn summary() -> StatsSummary {
        StatsSummary {
            totals: TokenTotals {
                input: 1310,
                output: 155,
                cache_read: 1000,
                cache_write: 200,
                total: 2665,
                cost: 1.76,
            },
            messages: 4,
            sessions: 3,
            active_days: 2,
            models: vec![ModelStats {
                model: "gpt-5.5".into(),
                provider: "openai-codex".into(),
                tokens: 2665,
                cost: 1.76,
                messages: 4,
                share: 1.0,
            }],
            projects: vec![ProjectStats {
                project: "/Users/osdy/project".into(),
                sessions: 3,
                messages: 4,
                tokens: 2665,
                cost: 1.76,
            }],
            providers: None,
            daily: vec![
                DayStats {
                    day: days_from_civil(2026, 10, 8),
                    tokens: 300,
                    cost: 0.25,
                },
                DayStats {
                    day: days_from_civil(2026, 10, 9),
                    tokens: 2365,
                    cost: 1.51,
                },
            ],
        }
    }

    #[test]
    fn ranges_parse_only_the_three_wire_values() {
        assert_eq!(parse_range("all"), Some(StatsRange::All));
        assert_eq!(parse_range("30d"), Some(StatsRange::Month));
        assert_eq!(parse_range("7d"), Some(StatsRange::Week));
        for bad in ["", "ALL", "90d", "week", "30"] {
            assert_eq!(parse_range(bad), None, "{bad}");
        }
    }

    #[test]
    fn stats_name_their_fields_as_the_contract_does() {
        let stats = Stats::bounded(&summary(), StatsRange::Week, true, vec![]);
        assert_eq!(
            to_value(stats).unwrap(),
            json!({
                "range": "7d",
                "totals": {"tokens": 2665, "cost": 1.76, "sessions": 3, "messages": 4, "activeDays": 2,
                    "input": 1310, "output": 155, "cacheRead": 1000, "cacheWrite": 200},
                "daily": [{"date": "2026-10-08", "tokens": 300, "cost": 0.25},
                          {"date": "2026-10-09", "tokens": 2365, "cost": 1.51}],
                "models": [{"name": "gpt-5.5", "provider": "openai-codex", "messages": 4, "tokens": 2665, "cost": 1.76, "share": 1.0}],
                "projects": [{"name": "/Users/osdy/project", "sessions": 3, "messages": 4, "tokens": 2665, "cost": 1.76}],
            })
        );
    }

    #[test]
    fn unknown_stats_fields_are_omitted() {
        let mut summary = summary();
        summary.models[0].provider = String::new();
        summary.models.push(ModelStats {
            model: UNKNOWN.into(),
            provider: UNKNOWN.into(),
            tokens: 0,
            cost: 0.0,
            messages: 1,
            share: 0.0,
        });
        // A Shell older than 5.0.0: no cost per day, no providers.
        let value = to_value(Stats::bounded(&summary, StatsRange::All, false, vec![])).unwrap();
        assert_eq!(
            value["daily"][0],
            json!({"date": "2026-10-08", "tokens": 300})
        );
        assert!(value["models"][0].get("provider").is_none());
        assert_eq!(
            value["models"][1],
            json!({"name": "unknown", "messages": 1, "tokens": 0, "cost": 0.0, "share": 0.0})
        );
        assert!(value.get("providers").is_none());
        assert!(value.get("notes").is_none() && value.get("truncated").is_none());

        // Gentle Shell 5.0.0 lists providers, even none.
        summary.providers = Some(vec![]);
        let value = to_value(Stats::bounded(&summary, StatsRange::All, true, vec![])).unwrap();
        assert_eq!(value["providers"], json!([]));
    }

    #[test]
    fn the_range_filters_what_the_totals_count() {
        let now = (days_from_civil(2026, 10, 9) * DAY + 12 * 3600) * 1000;
        let at = |days_ago: i64| now - days_ago * DAY * 1000;
        let message = |timestamp, total| UsageRecord {
            timestamp,
            provider: "anthropic".into(),
            model: "claude".into(),
            input: total,
            output: 0,
            cache_read: 0,
            cache_write: 0,
            total,
            cost: 0.0,
        };
        let sessions = [SessionRecord {
            id: "s1".into(),
            cwd: "/p".into(),
            dir: "p".into(),
            started_at: None,
            messages: vec![
                message(at(0), 10),
                message(at(10), 20),
                message(at(100), 40),
            ],
        }];
        let tokens = |range| {
            let summary = aggregate_stats(&sessions, range, now, 0);
            to_value(Stats::bounded(&summary, range, true, vec![])).unwrap()["totals"]["tokens"]
                .clone()
        };
        assert_eq!(tokens(StatsRange::Week), json!(10));
        assert_eq!(tokens(StatsRange::Month), json!(30));
        assert_eq!(tokens(StatsRange::All), json!(70));
    }

    #[test]
    fn stats_rows_notes_and_texts_are_capped() {
        let mut summary = summary();
        let model = summary.models[0].clone();
        summary.models = vec![model; ROW_LIMIT + 1];
        let project = summary.projects[0].clone();
        summary.projects = vec![project; ROW_LIMIT];
        summary.projects[0].project = "é".repeat(FIELD_LIMIT);
        summary.providers = Some(vec![
            ProviderStats {
                provider: "anthropic".into(),
                messages: 1,
                tokens: 1,
                cost: 0.0,
                share: 1.0,
            };
            ROW_LIMIT
        ]);
        let notes = vec!["note".to_owned(); NOTE_LIMIT + 1];
        let value = to_value(Stats::bounded(&summary, StatsRange::All, true, notes)).unwrap();
        assert_eq!(value["models"].as_array().unwrap().len(), ROW_LIMIT);
        assert_eq!(value["projects"].as_array().unwrap().len(), ROW_LIMIT);
        assert_eq!(value["providers"].as_array().unwrap().len(), ROW_LIMIT);
        assert_eq!(value["notes"].as_array().unwrap().len(), NOTE_LIMIT);
        // A two-byte character never splits: 256 of them fill 512 bytes.
        assert_eq!(
            value["projects"][0]["name"],
            json!("é".repeat(FIELD_LIMIT / 2))
        );
        assert_eq!(value["truncated"], json!(true));
    }

    fn window(label: &str, percent: f64) -> Window {
        Window::new(
            &subscription::UsageWindow {
                label: label.into(),
                used_percent: percent,
                window_seconds: 18_000.0,
                reset_at: None,
                used: None,
                budget: None,
            },
            label.into(),
        )
    }

    fn provider(limits: Vec<Limit>) -> Provider {
        Provider {
            id: "openai-codex".into(),
            title: "ChatGPT · Codex".into(),
            status: ProviderStatus::Ok,
            plan: Some("plus".into()),
            message: None,
            fetched_at: Some(1_730_000_000_000),
            refresh: None,
            limits,
        }
    }

    #[test]
    fn a_subscription_names_its_fields_as_the_contract_does() {
        let week = window("week", 9.4);
        let five = Window::new(
            &subscription::UsageWindow {
                label: "5h".into(),
                used_percent: 41.6,
                window_seconds: 18_000.0,
                reset_at: Some(1_730_003_600_000),
                used: Some(12.0),
                budget: Some(f64::NAN),
            },
            "5h".into(),
        );
        // A non-finite amount is unknown, so it is left out.
        assert_eq!(five.budget, None);
        let subscription = Subscription::bounded(SubscriptionState::Loaded {
            providers: vec![
                provider(vec![Limit {
                    name: "codex".into(),
                    limit_reached: false,
                    windows: vec![five, week],
                }]),
                Provider {
                    id: "anthropic".into(),
                    title: "Anthropic · Claude".into(),
                    status: ProviderStatus::SignedOut,
                    plan: None,
                    message: Some("No access token stored — sign in again.".into()),
                    fetched_at: None,
                    refresh: Some(Refresh::OutOfScope),
                    limits: vec![],
                },
            ],
            others: vec![],
        });
        assert_eq!(
            to_value(subscription).unwrap(),
            json!({"providers": [
                {"id": "openai-codex", "title": "ChatGPT · Codex", "status": "ok", "plan": "plus",
                 "fetchedAt": 1_730_000_000_000i64, "limits": [{"name": "codex", "windows": [
                    {"label": "5h", "percent": 42, "resetsAt": 1_730_003_600_000i64, "used": 12.0},
                    {"label": "week", "percent": 9},
                 ]}]},
                {"id": "anthropic", "title": "Anthropic · Claude", "status": "signed_out",
                 "message": "No access token stored — sign in again.", "refresh": "out_of_scope", "limits": []},
            ]})
        );
    }

    #[test]
    fn meters_round_like_the_screen() {
        assert_eq!(window("5h", -3.0).percent, 0);
        assert_eq!(window("5h", 99.5).percent, 100);
        assert_eq!(window("5h", 120.2).percent, 120);
    }

    #[test]
    fn loading_and_failure_carry_no_providers() {
        assert_eq!(
            to_value(Subscription::bounded(SubscriptionState::Loading)).unwrap(),
            json!({"providers": [], "loading": true})
        );
        assert_eq!(
            to_value(Subscription::bounded(SubscriptionState::Failed(
                "boom".into()
            )))
            .unwrap(),
            json!({"providers": [], "error": "boom"})
        );
        assert_eq!(
            to_value(Subscription::bounded(SubscriptionState::Loaded {
                providers: vec![],
                others: vec!["deepseek".into()],
            }))
            .unwrap(),
            json!({"providers": [], "others": ["deepseek"]})
        );
    }

    #[test]
    fn subscription_lists_and_texts_are_capped() {
        let limit = Limit {
            name: "x".repeat(FIELD_LIMIT + 1),
            limit_reached: true,
            windows: vec![window("5h", 1.0); WINDOW_LIMIT + 1],
        };
        let full = provider(vec![limit; LIMIT_LIMIT + 1]);
        let value = to_value(Subscription::bounded(SubscriptionState::Loaded {
            providers: vec![full; PROVIDER_LIMIT + 1],
            others: vec!["o".into(); NOTE_LIMIT + 1],
        }))
        .unwrap();
        let providers = value["providers"].as_array().unwrap();
        assert_eq!(providers.len(), PROVIDER_LIMIT);
        let limits = providers[0]["limits"].as_array().unwrap();
        assert_eq!(limits.len(), LIMIT_LIMIT);
        assert_eq!(limits[0]["windows"].as_array().unwrap().len(), WINDOW_LIMIT);
        assert_eq!(limits[0]["name"].as_str().unwrap().len(), FIELD_LIMIT);
        assert_eq!(limits[0]["limitReached"], json!(true));
        assert_eq!(value["others"].as_array().unwrap().len(), NOTE_LIMIT);
        assert_eq!(value["truncated"], json!(true));
    }
}
