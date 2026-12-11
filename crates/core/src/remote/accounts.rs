//! A subscribed agent's Codex accounts as the phone sees them: the
//! osdy-gentle extension's display-only feed, as the desktop's account
//! picker shows it. The feed's parser already bounds it (50 rows, texts of
//! 64 characters), so nothing is cut again here.

use serde::Serialize;

use crate::codex_accounts::Feed;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Accounts {
    /// `None` when no account is active.
    active: Option<String>,
    accounts: Vec<Account>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Account {
    name: String,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    binding: Option<String>,
    /// The extension's own usage text, never parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<String>,
}

impl Accounts {
    pub fn from_feed(feed: &Feed) -> Self {
        Self {
            active: feed.active.clone(),
            accounts: feed
                .accounts
                .iter()
                .map(|account| Account {
                    name: account.name.clone(),
                    active: account.active,
                    binding: account.binding.clone(),
                    usage: account.quota.clone(),
                })
                .collect(),
            truncated: feed.truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex_accounts::parse;
    use serde_json::json;

    fn wire(feed: serde_json::Value) -> serde_json::Value {
        let feed = parse(&feed.to_string()).unwrap();
        serde_json::to_value(Accounts::from_feed(&feed)).unwrap()
    }

    #[test]
    fn rows_keep_the_feed_order_and_omit_what_the_feed_lacks() {
        assert_eq!(
            wire(
                json!({"v":1,"active":"Work account","usageRun":"r1","accounts":[
                    {"name":"Work account","active":true,"binding":"Daily","quota":"5h 68% left"},
                    {"name":"Personal","active":false,"binding":null,"quota":null},
                ]})
            ),
            json!({"active":"Work account","accounts":[
                {"name":"Work account","active":true,"binding":"Daily","usage":"5h 68% left"},
                {"name":"Personal","active":false},
            ]})
        );
        assert_eq!(
            wire(json!({"v":1,"active":null,"accounts":[]})),
            json!({"active":null,"accounts":[]})
        );
    }

    #[test]
    fn claude_rows_never_reach_the_phone_as_codex_accounts() {
        assert_eq!(
            wire(json!({"v":1,"active":"Work","accounts":[
                {"name":"Personal","provider":"anthropic","active":true,"binding":null,"quota":null},
                {"name":"Work","provider":"openai-codex","active":true,"binding":null,"quota":null},
            ]})),
            json!({"active":"Work","accounts":[{"name":"Work","active":true}]})
        );
    }

    #[test]
    fn a_bounded_feed_says_it_was_cut() {
        let long = "n".repeat(65);
        let rows: Vec<_> = (0..51)
            .map(|i| json!({"name":i.to_string(),"active":false,"binding":null,"quota":null}))
            .collect();
        let sent = wire(json!({"v":1,"active":long,"accounts":rows}));
        assert_eq!(sent["truncated"], true);
        assert_eq!(sent["active"], "n".repeat(64));
        assert_eq!(sent["accounts"].as_array().unwrap().len(), 50);
    }
}
