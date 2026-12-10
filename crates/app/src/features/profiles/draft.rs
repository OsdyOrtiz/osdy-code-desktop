//! Draft edits to the shown profile's routes (`RoutingTablePanel`
//! `setModel` / `setThinking` / `toggleTier`): nothing is written until Save.

use gentle_core::profiles::{ORCHESTRATOR, RouteEntry, normalize_model_id};
use gpui_kit::*;

use super::{ProfileText, ProfilesView, Tone, profile_msg};

impl ProfilesView {
    pub(super) fn set_model(&mut self, key: &str, model: Option<String>, cx: &mut Context<Self>) {
        for target in self.target_keys(key) {
            if target == ORCHESTRATOR && model.is_none() {
                self.draft.remove(&target);
                continue;
            }
            let mut entry = self.draft.get(&target).cloned().unwrap_or_default();
            if entry.model != model {
                entry.tier = None;
            }
            entry.model = model.clone();
            self.draft.set(
                &target,
                if entry.is_clear() {
                    RouteEntry::default()
                } else {
                    entry
                },
            );
        }
        let label = model.map_or_else(
            || ProfileText::from(self.inherit_label(key)),
            ProfileText::from,
        );
        let selected = self.selected.clone().unwrap_or_default();
        self.say(
            profile_msg!(
                "{row}: model {label}. Save keeps it in {selected}.",
                row = Self::row_label(key),
                label = label,
                selected = selected
            ),
            Tone::Info,
        );
        cx.notify();
    }

    pub(super) fn set_thinking(
        &mut self,
        key: &str,
        thinking: Option<String>,
        cx: &mut Context<Self>,
    ) {
        for target in self.target_keys(key) {
            if target == ORCHESTRATOR
                && self
                    .draft
                    .get(&target)
                    .and_then(|e| e.model.as_ref())
                    .is_none()
            {
                continue;
            }
            let mut entry = self.draft.get(&target).cloned().unwrap_or_default();
            entry.thinking = thinking.clone();
            self.draft.set(
                &target,
                if entry.is_clear() {
                    RouteEntry::default()
                } else {
                    entry
                },
            );
        }
        let selected = self.selected.clone().unwrap_or_default();
        let level = thinking.map_or_else(|| ProfileText::from("inherit"), ProfileText::from);
        self.say(
            profile_msg!(
                "{row}: effort {level}. Save keeps it in {selected}.",
                row = Self::row_label(key),
                level = level,
                selected = selected
            ),
            Tone::Info,
        );
        cx.notify();
    }

    pub(super) fn toggle_tier(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(mut entry) = self.draft.get(key).cloned() else {
            return;
        };
        if !self.fast_capable(entry.model.as_deref()) {
            self.say(
                "Standard/Fast is available only for compatible OpenAI models.",
                Tone::Bad,
            );
            cx.notify();
            return;
        }
        let fast = entry.tier.as_deref() != Some("fast");
        entry.tier = Some(if fast { "fast" } else { "standard" }.into());
        self.draft.set(key, entry);
        let selected = self.selected.clone().unwrap_or_default();
        self.say(
            profile_msg!("{row}: {tier}. Save keeps it in {selected}.{note}",
                row = Self::row_label(key), tier = if fast { "Fast" } else { "Standard" }, selected = selected,
                note = if fast { " Fast depends on plan/model; subscription usage 2.5x or purchased credits 2x. API pricing differs." } else { "" }),
            Tone::Info,
        );
        cx.notify();
    }

    pub(super) fn all_fast(&mut self, cx: &mut Context<Self>) {
        let mut count = 0;
        for key in self.row_keys() {
            let Some(mut entry) = self.draft.get(&key).cloned() else {
                continue;
            };
            if !self.fast_capable(entry.model.as_deref()) {
                continue;
            }
            entry.tier = Some("fast".into());
            self.draft.set(&key, entry);
            count += 1;
        }
        if count == 0 {
            self.say("No compatible OpenAI routes in this profile.", Tone::Info);
        } else {
            self.say(
                profile_msg!(if count == 1 {
                    "All Fast: {count} compatible route. Save to keep. Subscription 2.5x; purchased credits 2x. API pricing differs."
                } else {
                    "All Fast: {count} compatible routes. Save to keep. Subscription 2.5x; purchased credits 2x. API pricing differs."
                }, count = count.to_string()),
                Tone::Info,
            );
        }
        cx.notify();
    }

    pub(super) fn open_custom(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.custom_target = Some(key.to_string());
        let current = self
            .draft
            .get(key)
            .and_then(|e| e.model.clone())
            .unwrap_or_default();
        self.custom_input.update(cx, |s, cx| {
            s.set_value(current, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn submit_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.custom_target.take() else {
            return;
        };
        let answer = self.custom_input.read(cx).value().trim().to_string();
        self.custom_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        if answer.is_empty() {
            self.say("No custom model set.", Tone::Info);
        } else {
            match custom_model(&answer) {
                Ok(model) => self.set_model(&key, Some(model), cx),
                Err(error) => self.say(error, Tone::Bad),
            }
        }
        cx.notify();
    }
}

/// A custom model id as the screen takes it, or why it does not.
pub(super) fn custom_model(answer: &str) -> Result<String, ProfileText> {
    normalize_model_id(answer).ok_or_else(|| {
        "Custom model id must be one provider/model line using letters, numbers, '.', '-', '_', '~', ':', '@', '/', '+', '%' only.".into()
    })
}
