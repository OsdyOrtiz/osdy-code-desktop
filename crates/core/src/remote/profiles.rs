//! Model profiles (the desktop's `/gentle:profiles` screen) as the phone
//! sees and drives them: `get_profiles`' snapshot and `profile_action`'s
//! operations. The app runs each operation through the screen's own code;
//! this module only parses the request and shapes what the screen shows.

use serde::{Deserialize, Serialize};

use super::activity::valid_id;
use super::review::Confirm;
use crate::i18n::Language;
use crate::profiles::{
    ModelChoice, OrchestratorMode, PinRead, PinStatus, ProfilesFile, RouteEntry, THINKING_LEVELS,
    evaluate_pin, is_thinking_level,
};

/// The row an edit names to reach every agent at once (the screen's "every
/// agent" row).
pub const ALL_AGENTS: &str = "all";

/// At most this many edits in one `save`.
pub const MAX_EDITS: usize = 512;

/// One `profile_action` operation, as the screen's buttons run it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Create {
        name: String,
    },
    /// `None` takes the screen's default, `<profile>-copy`.
    Duplicate {
        profile: String,
        name: Option<String>,
    },
    Rename {
        profile: String,
        name: String,
    },
    Delete {
        profile: String,
    },
    /// The edits, in order, on the saved profile, then Save.
    Save {
        profile: String,
        edits: Vec<Edit>,
    },
    UseInSession {
        profile: String,
    },
    MakeDefault {
        profile: String,
    },
    /// Toggles the clone pin, as the screen's button does.
    UseInRepository {
        profile: String,
    },
    /// Toggles the repository declaration, as the screen's button does.
    Publish {
        profile: String,
    },
    /// Clears the session's profile binding.
    Unlink,
    Export {
        profile: String,
    },
    Import {
        text: String,
    },
    Confirm {
        token: String,
    },
}

impl Action {
    /// The saved profile the operation acts on, when it names one.
    pub fn profile(&self) -> Option<&str> {
        match self {
            Self::Duplicate { profile, .. }
            | Self::Rename { profile, .. }
            | Self::Delete { profile }
            | Self::Save { profile, .. }
            | Self::UseInSession { profile }
            | Self::MakeDefault { profile }
            | Self::UseInRepository { profile }
            | Self::Publish { profile }
            | Self::Export { profile } => Some(profile),
            Self::Create { .. } | Self::Unlink | Self::Import { .. } | Self::Confirm { .. } => None,
        }
    }
}

/// One draft edit, as the screen's table makes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// `None` inherits (the orchestrator: left untouched).
    Model {
        row: String,
        model: Option<String>,
    },
    /// `None` inherits the effort.
    Thinking {
        row: String,
        level: Option<String>,
    },
    /// Fast (`true`) or Standard service tier.
    Tier {
        row: String,
        fast: bool,
    },
    /// "Every compatible route in Fast mode".
    AllFast,
    Mode(OrchestratorMode),
    ControlledEngineering(bool),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActionParams {
    agent_id: String,
    #[serde(flatten)]
    op: Op,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Op {
    Create {
        name: String,
    },
    Duplicate {
        profile: String,
        #[serde(default)]
        name: Option<String>,
    },
    Rename {
        profile: String,
        name: String,
    },
    Delete {
        profile: String,
    },
    Save {
        profile: String,
        edits: Vec<EditParams>,
    },
    UseInSession {
        profile: String,
    },
    MakeDefault {
        profile: String,
    },
    UseInRepository {
        profile: String,
    },
    Publish {
        profile: String,
    },
    Unlink {},
    Export {
        profile: String,
    },
    Import {
        text: String,
    },
    Confirm {
        token: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum EditParams {
    Model {
        row: String,
        #[serde(default)]
        model: Option<String>,
    },
    Thinking {
        row: String,
        #[serde(default)]
        level: Option<String>,
    },
    Tier {
        row: String,
        tier: String,
    },
    AllFast {},
    Mode {
        mode: String,
    },
    ControlledEngineering {
        enabled: bool,
    },
}

fn checked(value: String, field: &str) -> Result<String, String> {
    if valid_id(&value) {
        Ok(value)
    } else {
        Err(format!("{field} must be non-empty and at most 512 bytes"))
    }
}

impl EditParams {
    fn checked(self) -> Result<Edit, String> {
        Ok(match self {
            Self::Model { row, model } => Edit::Model {
                row: checked(row, "row")?,
                model: model.map(|model| checked(model, "model")).transpose()?,
            },
            Self::Thinking { row, level } => {
                if let Some(level) = &level
                    && !is_thinking_level(level)
                {
                    return Err(format!(
                        "level must be one of {}",
                        THINKING_LEVELS.join(", ")
                    ));
                }
                Edit::Thinking {
                    row: checked(row, "row")?,
                    level,
                }
            }
            Self::Tier { row, tier } => Edit::Tier {
                row: checked(row, "row")?,
                fast: match tier.as_str() {
                    "fast" => true,
                    "standard" => false,
                    _ => return Err("tier must be \"fast\" or \"standard\"".into()),
                },
            },
            Self::AllFast {} => Edit::AllFast,
            Self::Mode { mode } => Edit::Mode(
                OrchestratorMode::parse(&mode)
                    .ok_or("mode must be \"organic\" or \"full-delegation\"")?,
            ),
            Self::ControlledEngineering { enabled } => Edit::ControlledEngineering(enabled),
        })
    }
}

/// `profile_action`'s params: the agent and its operation. The message
/// is the `bad_request` text.
pub fn parse_action(params: serde_json::Value) -> Result<(String, Action), String> {
    if !params.is_object() {
        return Err("params must be an object".into());
    }
    let ActionParams { agent_id, op } =
        serde_json::from_value(params).map_err(|e| format!("Bad params: {e}"))?;
    let action = match op {
        Op::Create { name } => Action::Create {
            name: checked(name, "name")?,
        },
        Op::Duplicate { profile, name } => Action::Duplicate {
            profile: checked(profile, "profile")?,
            name: name.map(|name| checked(name, "name")).transpose()?,
        },
        Op::Rename { profile, name } => Action::Rename {
            profile: checked(profile, "profile")?,
            name: checked(name, "name")?,
        },
        Op::Delete { profile } => Action::Delete {
            profile: checked(profile, "profile")?,
        },
        Op::Save { profile, edits } => {
            if edits.len() > MAX_EDITS {
                return Err(format!("edits must be at most {MAX_EDITS}"));
            }
            Action::Save {
                profile: checked(profile, "profile")?,
                edits: edits
                    .into_iter()
                    .map(EditParams::checked)
                    .collect::<Result<_, _>>()?,
            }
        }
        Op::UseInSession { profile } => Action::UseInSession {
            profile: checked(profile, "profile")?,
        },
        Op::MakeDefault { profile } => Action::MakeDefault {
            profile: checked(profile, "profile")?,
        },
        Op::UseInRepository { profile } => Action::UseInRepository {
            profile: checked(profile, "profile")?,
        },
        Op::Publish { profile } => Action::Publish {
            profile: checked(profile, "profile")?,
        },
        Op::Unlink {} => Action::Unlink,
        Op::Export { profile } => Action::Export {
            profile: checked(profile, "profile")?,
        },
        Op::Import { text } => Action::Import { text },
        Op::Confirm { token } => Action::Confirm {
            token: checked(token, "token")?,
        },
    };
    Ok((agent_id, action))
}

// ── Results ─────────────────────────────────────────────────────────────

/// `get_profiles`' result: what the Profiles screen shows for the agent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profiles {
    pub profiles: Vec<Profile>,
    /// The agent rows, in the screen's order (the orchestrator is not one).
    pub agents: Vec<String>,
    pub models: Vec<ProfileModel>,
    pub thinking_levels: Vec<String>,
    /// The global default (the store's active profile).
    pub default: Option<String>,
    /// The profile this agent's session is bound to.
    pub session: Option<String>,
    /// `None` outside a Git worktree, where nothing can be pinned.
    pub pin: Option<Pin>,
    /// The profile the screen opens on.
    pub shown: Option<String>,
    /// Pi's default orchestrator now, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pi_default: Option<Route>,
    pub notices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    /// Routed agents (the orchestrator is not counted), as the list says.
    pub roles: usize,
    pub default: bool,
    pub session: bool,
    /// The repository's pin resolves to it.
    pub pinned: bool,
    /// The committed declaration names it.
    pub declared: bool,
    pub mode: &'static str,
    pub controlled_engineering: bool,
    /// The orchestrator first when routed, then agents in the store's order.
    pub routes: Vec<RouteRow>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Route {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
}

impl From<&RouteEntry> for Route {
    fn from(entry: &RouteEntry) -> Self {
        Self {
            model: entry.model.clone(),
            thinking: entry.thinking.clone(),
            tier: entry.tier.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteRow {
    pub row: String,
    #[serde(flatten)]
    pub route: Route,
}

/// A model the screen's picker offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileModel {
    /// `provider/id`, as routes name it.
    pub id: String,
    pub name: String,
    /// `false` offers only the `off` effort.
    pub reasoning: bool,
    /// Offers the Fast service tier.
    pub fast: bool,
}

/// The repository's pin layers, by profile name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pin {
    /// The clone pin ("Use in this repo").
    pub local: Option<String>,
    /// The committed declaration ("Publish to repo").
    pub declaration: Option<String>,
    /// The one that applies here.
    pub winner: Option<String>,
}

/// What the app reads from the screen to build [`Profiles`].
pub struct ScreenState<'a> {
    pub file: &'a ProfilesFile,
    pub agents: &'a [String],
    pub models: &'a [ModelChoice],
    pub session: Option<&'a str>,
    pub pin: Option<&'a PinStatus>,
    pub shown: Option<&'a str>,
    pub pi_default: Option<&'a RouteEntry>,
    /// The screen's own notices, already in `language`.
    pub notices: Vec<String>,
    pub language: Language,
}

impl Profiles {
    pub fn snapshot(screen: ScreenState) -> Self {
        let file = screen.file;
        let eval = evaluate_pin(screen.pin, file);
        let winner = eval.winner.as_ref().map(|w| w.1.clone());
        let valid = |read: &PinRead| match read {
            PinRead::Valid(name) => Some(name.clone()),
            _ => None,
        };
        let pin = screen.pin.map(|status| Pin {
            local: valid(&status.local),
            declaration: valid(&status.repo),
            winner: winner.clone(),
        });
        let declared = pin.as_ref().and_then(|pin| pin.declaration.clone());
        let profiles = file
            .profiles
            .iter()
            .map(|(name, config)| {
                let orchestrator = config.orchestrator().map(|entry| RouteRow {
                    row: crate::profiles::ORCHESTRATOR.into(),
                    route: entry.into(),
                });
                Profile {
                    name: name.clone(),
                    roles: config.roles().count(),
                    default: file.active.as_deref() == Some(name),
                    session: screen.session == Some(name),
                    pinned: winner.as_deref() == Some(name),
                    declared: declared.as_deref() == Some(name),
                    mode: file.orchestrator_mode(name).as_str(),
                    controlled_engineering: file.controlled_engineering(name),
                    routes: orchestrator
                        .into_iter()
                        .chain(config.roles().map(|(row, entry)| RouteRow {
                            row: row.clone(),
                            route: entry.into(),
                        }))
                        .collect(),
                    notes: config.unmatched_notes_in(screen.agents, screen.language),
                }
            })
            .collect();
        let mut notices = screen.notices;
        notices.extend(eval.notes_in(screen.language));
        Self {
            profiles,
            agents: screen.agents.to_vec(),
            models: screen
                .models
                .iter()
                .map(|model| ProfileModel {
                    id: model.route_id(),
                    name: model.name.clone(),
                    reasoning: model.reasoning,
                    fast: model.supports_fast(),
                })
                .collect(),
            thinking_levels: THINKING_LEVELS.iter().map(|l| l.to_string()).collect(),
            default: file.active.clone(),
            session: screen.session.map(str::to_owned),
            pin,
            shown: screen.shown.map(str::to_owned),
            pi_default: screen.pi_default.map(Route::from),
            notices,
        }
    }
}

/// A profile as exported, for the phone to save as a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    /// The name Gentle Shell's own export uses.
    pub file_name: String,
    pub text: String,
}

/// `profile_action`'s result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActionDone {
    /// The screen after the operation.
    pub state: Profiles,
    /// The screen's status line, in the desktop's language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The screen asks first: nothing was done yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm: Option<Confirm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export: Option<Export>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::{Routing, set_active};
    use serde_json::json;

    fn action(params: serde_json::Value) -> Result<Action, String> {
        parse_action(params).map(|(agent, action)| {
            assert_eq!(agent, "a3");
            action
        })
    }

    #[test]
    fn every_operation_parses_with_its_params() {
        let cases = [
            (
                json!({"op": "create", "name": "fast"}),
                Action::Create {
                    name: "fast".into(),
                },
            ),
            (
                json!({"op": "duplicate", "profile": "fast"}),
                Action::Duplicate {
                    profile: "fast".into(),
                    name: None,
                },
            ),
            (
                json!({"op": "duplicate", "profile": "fast", "name": "fast-2"}),
                Action::Duplicate {
                    profile: "fast".into(),
                    name: Some("fast-2".into()),
                },
            ),
            (
                json!({"op": "rename", "profile": "fast", "name": "quick"}),
                Action::Rename {
                    profile: "fast".into(),
                    name: "quick".into(),
                },
            ),
            (
                json!({"op": "delete", "profile": "fast"}),
                Action::Delete {
                    profile: "fast".into(),
                },
            ),
            (
                json!({"op": "use_in_session", "profile": "fast"}),
                Action::UseInSession {
                    profile: "fast".into(),
                },
            ),
            (
                json!({"op": "make_default", "profile": "fast"}),
                Action::MakeDefault {
                    profile: "fast".into(),
                },
            ),
            (
                json!({"op": "use_in_repository", "profile": "fast"}),
                Action::UseInRepository {
                    profile: "fast".into(),
                },
            ),
            (
                json!({"op": "publish", "profile": "fast"}),
                Action::Publish {
                    profile: "fast".into(),
                },
            ),
            (json!({"op": "unlink"}), Action::Unlink),
            (
                json!({"op": "export", "profile": "fast"}),
                Action::Export {
                    profile: "fast".into(),
                },
            ),
            (
                json!({"op": "import", "text": "{}"}),
                Action::Import { text: "{}".into() },
            ),
            (
                json!({"op": "confirm", "token": "p1"}),
                Action::Confirm { token: "p1".into() },
            ),
            (
                json!({"op": "save", "profile": "fast", "edits": [
                    {"kind": "model", "row": "orchestrator", "model": "openai/gpt-6-sol"},
                    {"kind": "model", "row": "all", "model": null},
                    {"kind": "thinking", "row": "gentle-ai-worker", "level": "high"},
                    {"kind": "thinking", "row": "gentle-ai-worker"},
                    {"kind": "tier", "row": "orchestrator", "tier": "fast"},
                    {"kind": "tier", "row": "orchestrator", "tier": "standard"},
                    {"kind": "allFast"},
                    {"kind": "mode", "mode": "full-delegation"},
                    {"kind": "controlledEngineering", "enabled": true},
                ]}),
                Action::Save {
                    profile: "fast".into(),
                    edits: vec![
                        Edit::Model {
                            row: "orchestrator".into(),
                            model: Some("openai/gpt-6-sol".into()),
                        },
                        Edit::Model {
                            row: ALL_AGENTS.into(),
                            model: None,
                        },
                        Edit::Thinking {
                            row: "gentle-ai-worker".into(),
                            level: Some("high".into()),
                        },
                        Edit::Thinking {
                            row: "gentle-ai-worker".into(),
                            level: None,
                        },
                        Edit::Tier {
                            row: "orchestrator".into(),
                            fast: true,
                        },
                        Edit::Tier {
                            row: "orchestrator".into(),
                            fast: false,
                        },
                        Edit::AllFast,
                        Edit::Mode(OrchestratorMode::FullDelegation),
                        Edit::ControlledEngineering(true),
                    ],
                },
            ),
        ];
        for (mut params, expected) in cases {
            params["agentId"] = json!("a3");
            assert_eq!(action(params.clone()), Ok(expected), "{params}");
        }
    }

    #[test]
    fn malformed_operations_are_rejected() {
        for params in [
            json!(["a3", "unlink"]),
            json!(null),
            json!({"op": "unlink"}),
            json!({"agentId": "a3"}),
            json!({"agentId": "a3", "op": "fly"}),
            json!({"agentId": "a3", "op": "create"}),
            json!({"agentId": "a3", "op": "create", "name": ""}),
            json!({"agentId": "a3", "op": "delete", "profile": "x".repeat(513)}),
            json!({"agentId": "a3", "op": "confirm", "token": ""}),
            json!({"agentId": "a3", "op": "import"}),
            json!({"agentId": "a3", "op": "save", "profile": "p"}),
            json!({"agentId": "a3", "op": "save", "profile": "p", "edits": [{"kind": "paint"}]}),
            json!({"agentId": "a3", "op": "save", "profile": "p", "edits": [{"kind": "thinking", "row": "x", "level": "huge"}]}),
            json!({"agentId": "a3", "op": "save", "profile": "p", "edits": [{"kind": "tier", "row": "x", "tier": "turbo"}]}),
            json!({"agentId": "a3", "op": "save", "profile": "p", "edits": [{"kind": "mode", "mode": "solo"}]}),
            json!({"agentId": "a3", "op": "save", "profile": "p", "edits": [{"kind": "model", "row": "", "model": "a/b"}]}),
            json!({"agentId": "a3", "op": "save", "profile": "p", "edits": vec![json!({"kind": "allFast"}); MAX_EDITS + 1]}),
        ] {
            assert!(parse_action(params.clone()).is_err(), "{params}");
        }
        assert_eq!(
            parse_action(
                json!({"agentId": "a3", "op": "save", "profile": "p", "edits": [{"kind": "thinking", "row": "x", "level": "huge"}]})
            ),
            Err("level must be one of off, minimal, low, medium, high, xhigh, max".into())
        );
    }

    #[test]
    fn the_snapshot_names_its_fields_as_the_contract_does() {
        let mut config = Routing::default();
        config.set(
            "orchestrator",
            RouteEntry {
                model: Some("openai/gpt-6-sol".into()),
                thinking: Some("high".into()),
                tier: Some("fast".into()),
            },
        );
        config.set(
            "gentle-ai-worker",
            RouteEntry {
                model: Some("anthropic/haiku".into()),
                thinking: None,
                tier: None,
            },
        );
        config.set("ghost", RouteEntry::default());
        let file = crate::profiles::create_profile(&ProfilesFile::default(), "fast", config)
            .and_then(|file| crate::profiles::create_profile(&file, "slow", Routing::default()))
            .and_then(|file| set_active(&file, "slow"))
            .and_then(|file| {
                crate::profiles::set_orchestrator_mode(
                    &file,
                    "fast",
                    OrchestratorMode::FullDelegation,
                )
            })
            .unwrap();
        let pin = PinStatus {
            local_path: "/r/.git/pin.json".into(),
            repo_path: "/r/.pi/gentle-ai/profile.json".into(),
            local: PinRead::Missing,
            repo: PinRead::Valid("fast".into()),
        };
        let agents = ["gentle-ai-worker".to_string()];
        let models = [ModelChoice {
            provider: "openai".into(),
            id: "gpt-6-sol".into(),
            name: "GPT-6 Sol".into(),
            reasoning: true,
        }];
        let snapshot = Profiles::snapshot(ScreenState {
            file: &file,
            agents: &agents,
            models: &models,
            session: Some("fast"),
            pin: Some(&pin),
            shown: Some("fast"),
            pi_default: None,
            notices: vec!["Seeded.".into()],
            language: Language::English,
        });
        let value = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(
            value["profiles"][0],
            json!({"name":"fast","roles":2,"default":false,"session":true,"pinned":true,"declared":true,
                "mode":"full-delegation","controlledEngineering":false,
                "routes":[{"row":"orchestrator","model":"openai/gpt-6-sol","thinking":"high","tier":"fast"},
                    {"row":"gentle-ai-worker","model":"anthropic/haiku"},{"row":"ghost"}],
                "notes":["Profile key \"ghost\" matches no agent configured in gentle-shell, so it is ignored at launch."]})
        );
        assert_eq!(
            value["profiles"][1],
            json!({"name":"slow","roles":0,"default":true,"session":false,"pinned":false,"declared":false,
                "mode":"organic","controlledEngineering":false,"routes":[],"notes":[]})
        );
        assert_eq!(value["agents"], json!(["gentle-ai-worker"]));
        assert_eq!(
            value["models"],
            json!([{"id":"openai/gpt-6-sol","name":"GPT-6 Sol","reasoning":true,"fast":true}])
        );
        assert_eq!(
            value["thinkingLevels"],
            json!(["off", "minimal", "low", "medium", "high", "xhigh", "max"])
        );
        assert_eq!(value["default"], "slow");
        assert_eq!(value["session"], "fast");
        assert_eq!(
            value["pin"],
            json!({"local":null,"declaration":"fast","winner":"fast"})
        );
        assert_eq!(value["shown"], "fast");
        assert!(value.get("piDefault").is_none());
        assert_eq!(value["notices"][0], "Seeded.");
        assert_eq!(value["notices"].as_array().unwrap().len(), 2);
    }
}
