//! The phone's profile operations end to end on the files, in a scratch
//! directory: each runs the screen's own button with its checks, and a
//! refused one leaves `profiles.json` as it was.

use std::fs;

use gentle_core::i18n::Language;
use gentle_core::profiles::{ModelChoice, OrchestratorMode, parse_profiles};
use gentle_core::remote::profiles::{Action, ActionDone, Edit};
use gentle_core::remote::protocol::ErrorCode;
use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::{AppContext as _, Entity};
use serde_json::json;

use super::super::ProfilesView;
use super::super::tests::Scratch;
use super::Failure;
use crate::shared::i18n::with_test_language;

const STORE: &str = r#"{"kind":"gentle-pi.agent_model_profiles","version":1,"active":"fast","profiles":{"fast":{"orchestrator":{"model":"openai/gpt-6-sol","thinking":"high"}},"slow":{}}}"#;

fn models() -> Vec<ModelChoice> {
    vec![
        ModelChoice {
            provider: "openai".into(),
            id: "gpt-6-sol".into(),
            name: "GPT-6 Sol".into(),
            reasoning: true,
        },
        ModelChoice {
            provider: "anthropic".into(),
            id: "haiku".into(),
            name: "Haiku".into(),
            reasoning: false,
        },
    ]
}

fn scratch(tag: &str) -> Scratch {
    let scratch = Scratch::new(tag);
    scratch.write("config/profiles.json", STORE);
    scratch.write(
        "agent/agents/gentle-ai-worker.md",
        "---\nname: gentle-ai-worker\n---\n",
    );
    fs::create_dir_all(scratch.0.join("project")).unwrap();
    scratch
}

fn open<'a>(
    scratch: &Scratch,
    cx: &'a mut TestAppContext,
) -> (Entity<ProfilesView>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let cx = cx.add_empty_window();
    let env = scratch.env();
    let view =
        cx.update(|window, cx| cx.new(|cx| ProfilesView::with_env(env, models(), window, cx)));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.remote_idle()));
    (view, cx)
}

/// One `profile_action`, as [`super::run`] runs it once the screen loaded.
fn act(
    view: &Entity<ProfilesView>,
    action: Action,
    cx: &mut VisualTestContext,
) -> Result<ActionDone, Failure> {
    let session = view.entity_id();
    let export = view.update(cx, |view, cx| view.remote_start(action, session, cx))?;
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.remote_idle()));
    view.update(cx, |view, cx| view.remote_finish(export, session, cx))
}

fn store(scratch: &Scratch) -> String {
    fs::read_to_string(scratch.env().profiles_path()).unwrap()
}

fn names(scratch: &Scratch) -> Vec<String> {
    let (file, _) = parse_profiles(&store(scratch)).unwrap();
    file.names().map(str::to_string).collect()
}

fn refused(result: Result<ActionDone, Failure>, message: &str) {
    match result {
        Err((code, text)) => {
            assert_eq!(code, ErrorCode::BadRequest);
            assert_eq!(text, message);
        }
        Ok(done) => panic!("not refused: {:?}", done.message),
    }
}

#[gpui::test]
fn the_state_is_what_the_screen_shows(cx: &mut TestAppContext) {
    with_test_language(Language::English, || {
        let scratch = scratch("remote-state");
        let (view, cx) = open(&scratch, cx);
        let state =
            serde_json::to_value(view.read_with(cx, |view, _| view.remote_state())).unwrap();
        assert_eq!(state["default"], "fast");
        assert_eq!(state["shown"], "fast");
        assert_eq!(state["pin"], json!(null));
        assert_eq!(
            state["profiles"][0],
            json!({"name":"fast","roles":0,"default":true,"session":false,"pinned":false,"declared":false,
                "mode":"organic","controlledEngineering":false,
                "routes":[{"row":"orchestrator","model":"openai/gpt-6-sol","thinking":"high"}],"notes":[]})
        );
        assert!(
            state["agents"]
                .as_array()
                .unwrap()
                .contains(&json!("gentle-ai-worker"))
        );
        assert_eq!(state["models"][1]["id"], "anthropic/haiku");
        assert_eq!(state["models"][1]["reasoning"], false);
    });
}

#[gpui::test]
fn names_follow_the_screen_rules(cx: &mut TestAppContext) {
    with_test_language(Language::English, || {
        let scratch = scratch("remote-names");
        let (view, cx) = open(&scratch, cx);
        let before = store(&scratch);
        refused(
            act(
                &view,
                Action::Create {
                    name: "no spaces".into(),
                },
                cx,
            ),
            "Invalid profile name: \"no spaces\". Use 1-64 characters (letters, numbers, '.', '_', '-') starting with a letter or number.",
        );
        refused(
            act(
                &view,
                Action::Create {
                    name: "slow".into(),
                },
                cx,
            ),
            "Profile already exists: slow.",
        );
        assert_eq!(store(&scratch), before, "a refused name writes nothing");

        let done = act(
            &view,
            Action::Create {
                name: " quick ".into(),
            },
            cx,
        )
        .unwrap();
        assert_eq!(done.message.as_deref(), Some("Profile \"quick\" created."));
        assert_eq!(done.state.shown.as_deref(), Some("quick"));
        let done = act(
            &view,
            Action::Duplicate {
                profile: "fast".into(),
                name: None,
            },
            cx,
        )
        .unwrap();
        assert_eq!(
            done.message.as_deref(),
            Some("Profile \"fast-copy\" duplicated from \"fast\".")
        );
        act(
            &view,
            Action::Rename {
                profile: "quick".into(),
                name: "brisk".into(),
            },
            cx,
        )
        .unwrap();
        assert_eq!(names(&scratch), ["fast", "slow", "brisk", "fast-copy"]);
        assert_eq!(
            act(
                &view,
                Action::Rename {
                    profile: "ghost".into(),
                    name: "x".into(),
                },
                cx,
            )
            .err(),
            Some((ErrorCode::NotFound, "No profile ghost".into()))
        );
    });
}

#[gpui::test]
fn the_default_and_pinned_profiles_cannot_be_deleted(cx: &mut TestAppContext) {
    with_test_language(Language::English, || {
        let scratch = scratch("remote-delete");
        let git = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(scratch.0.join("project"))
            .status()
            .unwrap();
        assert!(git.success());
        let (view, cx) = open(&scratch, cx);
        let before = store(&scratch);
        refused(
            act(
                &view,
                Action::Delete {
                    profile: "fast".into(),
                },
                cx,
            ),
            "Profile fast is active. Apply another profile before deleting it.",
        );

        let pinned = act(
            &view,
            Action::UseInRepository {
                profile: "slow".into(),
            },
            cx,
        )
        .unwrap();
        assert_eq!(
            pinned.state.pin.as_ref().unwrap().local.as_deref(),
            Some("slow")
        );
        assert!(pinned.state.profiles[1].pinned);
        let result = act(
            &view,
            Action::Delete {
                profile: "slow".into(),
            },
            cx,
        );
        let Err((ErrorCode::BadRequest, message)) = result else {
            panic!("a pinned profile was deleted");
        };
        assert!(
            message.starts_with("Profile \"slow\" is pinned for this repository (local pin at ")
        );
        assert_eq!(store(&scratch), before, "a refused delete writes nothing");

        let unpinned = act(
            &view,
            Action::UseInRepository {
                profile: "slow".into(),
            },
            cx,
        )
        .unwrap();
        assert_eq!(unpinned.state.pin.as_ref().unwrap().local, None);
        let done = act(
            &view,
            Action::Delete {
                profile: "slow".into(),
            },
            cx,
        )
        .unwrap();
        assert_eq!(done.message.as_deref(), Some("Deleted \"slow\"."));
        assert_eq!(names(&scratch), ["fast"]);
    });
}

#[gpui::test]
fn edits_are_checked_as_the_table_offers_them(cx: &mut TestAppContext) {
    with_test_language(Language::English, || {
        let scratch = scratch("remote-save");
        let (view, cx) = open(&scratch, cx);
        let before = store(&scratch);
        let save = |edits| Action::Save {
            profile: "fast".into(),
            edits,
        };
        let model = |row: &str, model: &str| Edit::Model {
            row: row.into(),
            model: Some(model.into()),
        };
        refused(
            act(
                &view,
                save(vec![
                    model("orchestrator", "anthropic/haiku"),
                    Edit::Thinking {
                        row: "orchestrator".into(),
                        level: Some("high".into()),
                    },
                ]),
                cx,
            ),
            "orchestrator does not offer the effort high",
        );
        refused(
            act(&view, save(vec![model("gentle-ai-worker", "bad id!")]), cx),
            "Custom model id must be one provider/model line using letters, numbers, '.', '-', '_', '~', ':', '@', '/', '+', '%' only.",
        );
        refused(
            act(&view, save(vec![model("nobody", "openai/gpt-6-sol")]), cx),
            "Unknown row nobody",
        );
        refused(
            act(
                &view,
                save(vec![
                    model("gentle-ai-worker", "anthropic/haiku"),
                    Edit::Tier {
                        row: "gentle-ai-worker".into(),
                        fast: true,
                    },
                ]),
                cx,
            ),
            "Standard/Fast is available only for compatible OpenAI models.",
        );
        assert_eq!(store(&scratch), before, "a refused edit saves nothing");

        let done = act(
            &view,
            save(vec![
                model("all", "my-proxy/custom-1"),
                Edit::Tier {
                    row: "orchestrator".into(),
                    fast: false,
                },
                Edit::Mode(OrchestratorMode::FullDelegation),
                Edit::ControlledEngineering(true),
            ]),
            cx,
        )
        .unwrap();
        assert_eq!(done.message.as_deref(), Some("Saved \"fast\"."));
        let (file, _) = parse_profiles(&store(&scratch)).unwrap();
        let fast = file.get("fast").unwrap();
        assert_eq!(
            fast.orchestrator().unwrap().tier.as_deref(),
            Some("standard")
        );
        assert_eq!(
            fast.get("gentle-ai-worker").unwrap().model.as_deref(),
            Some("my-proxy/custom-1")
        );
        assert_eq!(
            file.orchestrator_mode("fast"),
            OrchestratorMode::FullDelegation
        );
        assert!(file.controlled_engineering("fast"));
        let profile = &done.state.profiles[0];
        assert_eq!(profile.mode, "full-delegation");
        assert!(profile.controlled_engineering);
    });
}

#[gpui::test]
fn import_export_and_confirmations(cx: &mut TestAppContext) {
    with_test_language(Language::English, || {
        let scratch = scratch("remote-import");
        let (view, cx) = open(&scratch, cx);
        let export = act(
            &view,
            Action::Export {
                profile: "fast".into(),
            },
            cx,
        )
        .unwrap()
        .export
        .unwrap();
        assert_eq!(export.file_name, "profiles.export.json");
        let value: serde_json::Value = serde_json::from_str(&export.text).unwrap();
        assert_eq!(value["name"], "fast");
        assert_eq!(value["kind"], "gentle-pi.agent_model_profile");

        let before = store(&scratch);
        refused(
            act(&view, Action::Import { text: "{}".into() }, cx),
            "The text is not a profile export (gentle-pi.agent_model_profile)",
        );
        let replaced = export.text.replace("openai/gpt-6-sol", "anthropic/haiku");
        let asked = act(
            &view,
            Action::Import {
                text: replaced.clone(),
            },
            cx,
        )
        .unwrap();
        let confirm = serde_json::to_value(asked.confirm.unwrap()).unwrap();
        assert_eq!(
            confirm["text"],
            "Replace profile?\n\nProfile \"fast\" already exists. Replace its routing with the import?"
        );
        assert_eq!(store(&scratch), before, "asking writes nothing");
        refused(
            act(&view, Action::Confirm { token: "p0".into() }, cx),
            "Unknown or stale confirmation token; start the action again",
        );
        let token = confirm["token"].as_str().unwrap().to_string();
        let done = act(
            &view,
            Action::Confirm {
                token: token.clone(),
            },
            cx,
        )
        .unwrap();
        assert_eq!(
            done.message.as_deref(),
            Some("Imported \"fast\" (1 route).")
        );
        let (file, _) = parse_profiles(&store(&scratch)).unwrap();
        assert_eq!(
            file.get("fast")
                .unwrap()
                .orchestrator()
                .unwrap()
                .model
                .as_deref(),
            Some("anthropic/haiku")
        );
        refused(
            act(&view, Action::Confirm { token }, cx),
            "Unknown or stale confirmation token; start the action again",
        );

        let renamed = export.text.replace("\"fast\"", "\"imported\"");
        let done = act(&view, Action::Import { text: renamed }, cx).unwrap();
        assert!(done.confirm.is_none());
        assert_eq!(names(&scratch), ["fast", "slow", "imported"]);
    });
}

/// A Profiles screen open on the desktop for the same tab, or another
/// phone request still running there, holds an action back instead of
/// racing it for the session's config answers.
#[gpui::test]
fn an_action_waits_for_the_desktop_screen_and_other_requests(cx: &mut TestAppContext) {
    use crate::features::session::SessionView;

    cx.update(gpui_kit::init);
    let (session, cx) = cx.add_window_view(|window, cx| {
        let mut view = SessionView::new(std::env::temp_dir(), None, window, cx, false);
        view.suppress_backend_start();
        view
    });
    let overlay = cx.update(|window, cx| {
        let session = session.clone();
        cx.new(|cx| ProfilesView::new(std::env::temp_dir(), Vec::new(), Some(session), window, cx))
    });
    let ask = |overlay: Option<Entity<ProfilesView>>, cx: &mut VisualTestContext| {
        let session = session.clone();
        let task = cx.update(|window, cx| {
            super::remote_request(session, overlay, Some(Action::Unlink), window, cx)
        });
        match smol::block_on(task) {
            Err(failure) => failure,
            Ok(_) => panic!("the action ran"),
        }
    };
    assert_eq!(
        ask(Some(overlay), cx),
        (
            ErrorCode::NotReady,
            "Profiles is open on the desktop for this agent's tab; use it there or close it first"
                .into()
        )
    );
    let id = session.entity_id();
    cx.update(|_, cx| {
        cx.default_global::<super::RemoteProfiles>()
            .running
            .insert(id);
    });
    assert_eq!(
        ask(None, cx),
        (
            ErrorCode::NotReady,
            "Another profiles request is running for this agent".into()
        )
    );
}

#[gpui::test]
fn make_default_asks_then_applies(cx: &mut TestAppContext) {
    with_test_language(Language::English, || {
        let scratch = scratch("remote-default");
        let (view, cx) = open(&scratch, cx);
        let before = store(&scratch);
        let asked = act(
            &view,
            Action::MakeDefault {
                profile: "slow".into(),
            },
            cx,
        )
        .unwrap();
        let token = serde_json::to_value(asked.confirm.unwrap()).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(store(&scratch), before, "asking writes nothing");
        let done = act(&view, Action::Confirm { token }, cx).unwrap();
        assert!(done.message.is_some());
        assert_eq!(done.state.default.as_deref(), Some("slow"));
        let (file, _) = parse_profiles(&store(&scratch)).unwrap();
        assert_eq!(file.active.as_deref(), Some("slow"));
    });
}
