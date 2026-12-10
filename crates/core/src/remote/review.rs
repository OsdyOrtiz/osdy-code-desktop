//! A subscribed agent's review mode (receipt-driven development) as the
//! phone sees it, and the shapes `set_review_mode` and `confirm_review_mode`
//! carry. The app maps Gentle Shell's answer onto these.

use serde::{Deserialize, Serialize};

use super::wire::{TEXT_LIMIT, head_slice};

/// Whether reviews run; `Unknown` is a read Gentle Shell could not make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Enabled,
    Disabled,
    Unknown,
}

/// The setting that decided the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Default,
    Global,
    Repository,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Review {
    pub state: State,
    /// `None` when Gentle Shell could not say what decided it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<Source>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub changing: bool,
}

/// The setting a `set_review_mode` changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Repository,
    Global,
}

/// Gentle Shell's confirmation, for the phone to show before it confirms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Confirm {
    text: String,
    token: String,
}

impl Confirm {
    /// `text` is the title, then a blank line and the message when there is
    /// one, keeping its first [`TEXT_LIMIT`] bytes.
    pub fn new(title: &str, message: &str, token: String) -> Self {
        let text = if message.is_empty() {
            title.to_owned()
        } else {
            format!("{title}\n\n{message}")
        };
        Self {
            text: head_slice(&text, TEXT_LIMIT).to_owned(),
            token,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_review_names_its_fields_as_the_contract_does() {
        let review = |state, scope, changing| {
            serde_json::to_value(Review {
                state,
                scope,
                changing,
            })
            .unwrap()
        };
        assert_eq!(
            review(State::Enabled, Some(Source::Default), false),
            json!({"state":"enabled","scope":"default"})
        );
        assert_eq!(
            review(State::Disabled, Some(Source::Repository), true),
            json!({"state":"disabled","scope":"repository","changing":true})
        );
        assert_eq!(
            review(State::Unknown, None, false),
            json!({"state":"unknown"})
        );
        assert_eq!(
            review(State::Disabled, Some(Source::Global), false)["scope"],
            "global"
        );
    }

    #[test]
    fn the_confirmation_text_is_the_title_then_the_message_bounded() {
        let confirm = |title: &str, message: &str| {
            serde_json::to_value(Confirm::new(title, message, "r1".into())).unwrap()
        };
        assert_eq!(
            confirm("Turn review mode off?", "Reviews stop here."),
            json!({"text":"Turn review mode off?\n\nReviews stop here.","token":"r1"})
        );
        assert_eq!(
            confirm("Turn review mode off?", ""),
            json!({"text":"Turn review mode off?","token":"r1"})
        );
        let long = confirm(&"é".repeat(TEXT_LIMIT), "more");
        let text = long["text"].as_str().unwrap();
        assert_eq!(text.len(), TEXT_LIMIT);
        assert!(text.chars().all(|c| c == 'é'));
    }
}
