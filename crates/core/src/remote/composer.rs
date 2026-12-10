//! A subscribed agent's composer bar as the phone sees it: the model and
//! the ones it can switch to, the thinking level, the context use, the
//! compaction and the plan limits, bounded.

use serde::Serialize;

use super::activity::{FIELD_LIMIT, valid_id};
use super::wire::head_slice;

const MODEL_LIMIT: usize = 200;
const LEVEL_LIMIT: usize = 16;
const WINDOW_LIMIT: usize = 16;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Composer {
    models: Vec<Model>,
    /// `None` until the agent reports its model.
    model: Option<Model>,
    /// Present only for a model that thinks, like the effort control.
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking_levels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<Context>,
    compacting: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    plan: Option<Plan>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

/// A model as the picker lists it. `provider` is empty when the agent
/// reports none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider: String,
}

/// What the context ring shows; unknown numbers are omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Context {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub estimated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    windows: Vec<PlanWindow>,
}

/// One row of the plan-limits card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanWindow {
    pub label: String,
    /// 0–100, as the card shows it.
    pub percent: i64,
    /// Unix milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
}

/// The composer's inputs, as the desktop holds them.
pub struct Parts<M, W> {
    pub models: M,
    pub model: Option<Model>,
    /// The levels the model accepts, low to high, and the selected one;
    /// `None` for a model that doesn't think.
    pub thinking: Option<(Vec<String>, String)>,
    pub context: Option<Context>,
    pub compacting: bool,
    /// The plan's name and its windows, shortest first.
    pub plan: Option<(Option<String>, W)>,
}

impl Composer {
    pub fn bounded<M, W>(parts: Parts<M, W>) -> Self
    where
        M: IntoIterator<Item = Model>,
        W: IntoIterator<Item = PlanWindow>,
    {
        let mut truncated = false;
        let mut cut = |text: &mut String| {
            let len = head_slice(text, FIELD_LIMIT).len();
            truncated |= len < text.len();
            text.truncate(len);
        };
        let mut skipped = false;
        let mut model = |mut model: Model| {
            // Ids go back in `set_model`: never cut them.
            if !valid_id(&model.id) || model.provider.len() > FIELD_LIMIT {
                skipped = true;
                return None;
            }
            cut(&mut model.name);
            Some(model)
        };
        let mut models = parts.models.into_iter();
        let listed = models
            .by_ref()
            .take(MODEL_LIMIT)
            .filter_map(&mut model)
            .collect();
        let more_models = models.next().is_some();
        let current = parts.model.and_then(&mut model);
        let (thinking_levels, thinking_level) = match parts.thinking {
            Some((levels, level)) => {
                let more = levels.len() > LEVEL_LIMIT;
                let levels: Vec<String> = levels.into_iter().take(LEVEL_LIMIT).collect();
                let kept: Vec<String> = levels.iter().filter(|l| valid_id(l)).cloned().collect();
                skipped |= more || kept.len() < levels.len();
                let level = valid_id(&level).then_some(level);
                skipped |= level.is_none();
                (Some(kept), level)
            }
            None => (None, None),
        };
        let plan = parts.plan.map(|(mut name, windows)| {
            if let Some(name) = &mut name {
                cut(name);
            }
            let mut windows = windows.into_iter();
            let kept = windows
                .by_ref()
                .take(WINDOW_LIMIT)
                .map(|mut window| {
                    cut(&mut window.label);
                    window.percent = window.percent.clamp(0, 100);
                    window
                })
                .collect();
            skipped |= windows.next().is_some();
            Plan {
                name,
                windows: kept,
            }
        });
        Self {
            models: listed,
            model: current,
            thinking_levels,
            thinking_level,
            context: parts.context,
            compacting: parts.compacting,
            plan,
            truncated: truncated || skipped || more_models,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::*;

    fn model(id: &str, name: &str, provider: &str) -> Model {
        Model {
            id: id.into(),
            name: name.into(),
            provider: provider.into(),
        }
    }

    fn levels(levels: &[&str]) -> Vec<String> {
        levels.iter().map(|l| (*l).to_owned()).collect()
    }

    type NoWindows = Vec<PlanWindow>;

    fn bare() -> Parts<Vec<Model>, NoWindows> {
        Parts {
            models: vec![],
            model: None,
            thinking: None,
            context: None,
            compacting: false,
            plan: None,
        }
    }

    #[test]
    fn a_full_composer_names_its_fields_as_the_contract_does() {
        let sonnet = model("claude-sonnet-4-5", "Claude Sonnet 4.5", "anthropic");
        let composer = Composer::bounded(Parts {
            models: vec![sonnet.clone(), model("local", "Local", "")],
            model: Some(sonnet),
            thinking: Some((
                levels(&["off", "minimal", "low", "medium", "high", "xhigh"]),
                "medium".into(),
            )),
            context: Some(Context {
                tokens: Some(51_234),
                window: Some(200_000),
                percent: Some(26),
                estimated: true,
            }),
            compacting: true,
            plan: Some((
                Some("plus".into()),
                vec![
                    PlanWindow {
                        label: "5-hour limit".into(),
                        percent: 42,
                        resets_at: Some(1_730_003_600_000),
                    },
                    PlanWindow {
                        label: "Weekly · all models".into(),
                        percent: 9,
                        resets_at: None,
                    },
                ],
            )),
        });
        assert_eq!(
            to_value(composer).unwrap(),
            json!({
                "models": [
                    {"id": "claude-sonnet-4-5", "name": "Claude Sonnet 4.5", "provider": "anthropic"},
                    {"id": "local", "name": "Local"},
                ],
                "model": {"id": "claude-sonnet-4-5", "name": "Claude Sonnet 4.5", "provider": "anthropic"},
                "thinkingLevels": ["off", "minimal", "low", "medium", "high", "xhigh"],
                "thinkingLevel": "medium",
                "context": {"tokens": 51234, "window": 200000, "percent": 26, "estimated": true},
                "compacting": true,
                "plan": {"name": "plus", "windows": [
                    {"label": "5-hour limit", "percent": 42, "resetsAt": 1730003600000u64},
                    {"label": "Weekly · all models", "percent": 9},
                ]},
            })
        );
    }

    #[test]
    fn unknowns_are_omitted() {
        assert_eq!(
            to_value(Composer::bounded(bare())).unwrap(),
            json!({"models": [], "model": null, "compacting": false})
        );
        let composer = Composer::bounded(Parts {
            context: Some(Context {
                tokens: None,
                window: Some(128_000),
                percent: None,
                estimated: false,
            }),
            plan: Some((None, vec![])),
            ..bare()
        });
        assert_eq!(
            to_value(composer).unwrap(),
            json!({"models": [], "model": null, "context": {"window": 128000},
                   "compacting": false, "plan": {"windows": []}})
        );
    }

    #[test]
    fn lists_are_bounded_and_ids_are_never_cut() {
        let composer = to_value(Composer::bounded(Parts {
            models: (0..201).map(|i| model(&format!("m{i}"), "M", "p")),
            model: None,
            thinking: None,
            context: None,
            compacting: false,
            plan: None::<(Option<String>, NoWindows)>,
        }))
        .unwrap();
        assert_eq!(composer["truncated"], true);
        let models = composer["models"].as_array().unwrap();
        assert_eq!(models.len(), 200);
        assert_eq!(models[199]["id"], "m199");

        let exact = model(&"i".repeat(512), &"n".repeat(512), &"p".repeat(512));
        let exact_composer = Composer::bounded(Parts {
            models: vec![exact.clone()],
            model: Some(exact),
            ..bare()
        });
        assert_eq!(
            to_value(exact_composer).unwrap(),
            json!({
                "models": [{"id": "i".repeat(512), "name": "n".repeat(512), "provider": "p".repeat(512)}],
                "model": {"id": "i".repeat(512), "name": "n".repeat(512), "provider": "p".repeat(512)},
                "compacting": false,
            })
        );

        let long_id = model(&"i".repeat(513), "Long", "p");
        let long_provider = model("x", "X", &"p".repeat(513));
        let long_name = model("kept", &("n".repeat(511) + "é"), "p");
        let composer = Composer::bounded(Parts {
            models: vec![long_id.clone(), long_provider, long_name],
            model: Some(long_id),
            ..bare()
        });
        assert_eq!(
            to_value(composer).unwrap(),
            json!({"models": [{"id": "kept", "name": "n".repeat(511), "provider": "p"}],
                   "model": null, "compacting": false, "truncated": true})
        );
    }

    #[test]
    fn thinking_levels_and_plan_windows_are_bounded() {
        let seventeen: Vec<String> = (0..17).map(|i| format!("l{i}")).collect();
        let composer = to_value(Composer::bounded(Parts {
            thinking: Some((seventeen, "l0".into())),
            plan: Some((
                Some("p".repeat(513)),
                (0..17).map(|i| PlanWindow {
                    label: format!("w{i}"),
                    percent: if i == 0 { 140 } else { -3 },
                    resets_at: None,
                }),
            )),
            models: vec![],
            model: None,
            context: None,
            compacting: false,
        }))
        .unwrap();
        assert_eq!(composer["truncated"], true);
        assert_eq!(composer["thinkingLevels"].as_array().unwrap().len(), 16);
        assert_eq!(composer["thinkingLevel"], "l0");
        assert_eq!(composer["plan"]["name"], "p".repeat(512));
        let windows = composer["plan"]["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 16);
        assert_eq!(windows[0]["percent"], 100);
        assert_eq!(windows[1]["percent"], 0);

        let within = Composer::bounded(Parts {
            thinking: Some((levels(&["off", "high"]), "high".into())),
            ..bare()
        });
        assert_eq!(
            to_value(within).unwrap(),
            json!({"models": [], "model": null, "thinkingLevels": ["off", "high"],
                   "thinkingLevel": "high", "compacting": false})
        );
    }
}
