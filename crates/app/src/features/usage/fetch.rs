//! Subscription usage requests: one HTTP GET per provider card.

use std::time::Duration;

use gentle_core::usage::subscription::{
    group_usage_limits, parse_claude_usage, parse_codex_usage, parse_nan_quota,
};
use serde_json::Value;

use super::UsageText;
use super::credentials::{CardState, Fetch, resolve_config_value};

const CODEX_USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
const CLAUDE_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const NAN_QUOTA_URL: &str = "https://cloud-api.nan.builders/api/usage/quota";
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        // Never follow a redirect: the bearer token must not reach another origin.
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(HTTP_TIMEOUT))
        .user_agent("gentle-pi")
        .build()
        .into()
}

fn get_json(
    agent: &ureq::Agent,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<(u16, Option<Value>), UsageText> {
    let mut request = agent.get(url);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let mut response = request
        .call()
        .map_err(|error| UsageText::Detail("Network error: {detail}", error.to_string()))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Ok((status, None));
    }
    let body = response.body_mut().read_to_string().map_err(|error| {
        UsageText::Detail("Could not read the response: {detail}", error.to_string())
    })?;
    let json =
        serde_json::from_str(&body).map_err(|_| UsageText::Key("The response was not JSON."))?;
    Ok((status, Some(json)))
}

pub(super) fn run_fetch(fetch: Fetch, now: i64) -> CardState {
    let agent = http_agent();
    match fetch {
        Fetch::Codex { token, account_id } => {
            let bearer = format!("Bearer {token}");
            let headers = [
                ("Authorization", bearer.as_str()),
                ("chatgpt-account-id", account_id.as_str()),
                ("originator", "pi"),
            ];
            match get_json(&agent, CODEX_USAGE_URL, &headers) {
                Ok((_, Some(json))) => {
                    let usage = parse_codex_usage(&json, now);
                    if usage.limits.is_empty() {
                        CardState::Note(
                            "ChatGPT reported no rate-limit windows for this plan.".into(),
                        )
                    } else {
                        CardState::Ready(usage)
                    }
                }
                Ok((401 | 403, None)) => {
                    CardState::SignIn("ChatGPT rejected the stored token — sign in again.".into())
                }
                Ok((status, None)) => CardState::Failed(UsageText::HttpStatus(
                    "Usage request failed (HTTP {detail}).",
                    status,
                )),
                Err(error) => CardState::Failed(error),
            }
        }
        Fetch::Claude { token } => {
            let bearer = format!("Bearer {token}");
            let headers = [
                ("Authorization", bearer.as_str()),
                ("anthropic-beta", "oauth-2025-04-20"),
                ("Accept", "application/json"),
            ];
            match get_json(&agent, CLAUDE_USAGE_URL, &headers) {
                Ok((_, Some(json))) => {
                    let usage = parse_claude_usage(&json, now);
                    if usage.limits.is_empty() {
                        CardState::Note(
                            "Claude reported no rate-limit windows for this plan.".into(),
                        )
                    } else {
                        CardState::Ready(usage)
                    }
                }
                Ok((401 | 403, None)) => {
                    CardState::SignIn("Claude rejected the stored token — sign in again.".into())
                }
                Ok((status, None)) => CardState::Failed(UsageText::HttpStatus(
                    "Usage request failed (HTTP {detail}).",
                    status,
                )),
                Err(error) => CardState::Failed(error),
            }
        }
        Fetch::Nan { key, env } => {
            let Some(key) = resolve_config_value(&key, &env) else {
                return CardState::Failed(
                    "The NaN API key could not be resolved (an environment variable it references is unset, or its command failed).".into(),
                );
            };
            let bearer = format!("Bearer {key}");
            let headers = [
                ("Authorization", bearer.as_str()),
                ("Accept", "application/json"),
                ("Cache-Control", "no-store"),
            ];
            match get_json(&agent, NAN_QUOTA_URL, &headers) {
                Ok((_, Some(json))) => {
                    let mut usage = parse_nan_quota(&json, now);
                    if usage.limits.is_empty() {
                        CardState::Failed("The quota response carried no metered models.".into())
                    } else {
                        usage.limits = group_usage_limits(&usage.limits);
                        CardState::Ready(usage)
                    }
                }
                Ok((401 | 403, None)) => CardState::SignIn(
                    "NaN rejected the API key — set it again in Providers.".into(),
                ),
                Ok((status @ 300..=399, None)) => CardState::Failed(UsageText::HttpStatus(
                    "Refused a redirect from the quota endpoint (HTTP {detail}).",
                    status,
                )),
                Ok((status, None)) => CardState::Failed(UsageText::HttpStatus(
                    "Quota request failed (HTTP {detail}).",
                    status,
                )),
                Err(error) => CardState::Failed(error),
            }
        }
    }
}
