//! What an isolated session refuses, and that it starts on its own tools or
//! not at all.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gentle_core::backend::Backend;
use gentle_core::transcript::Item;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use pi_rpc::{Incoming, LaunchSpec, PiProcess, UiMethod, UiRequest};

use super::{Isolated, READY, SessionView, is_command};
use crate::features::session::state::BackendStatus;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let name = format!("osdy-isolated-{:x}", getrandom::u64().unwrap());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("only.ts"), "").unwrap();
        Self(dir)
    }

    fn isolated(&self) -> Isolated {
        Isolated {
            tools: &["one", "two"],
            extension: self.0.join("only.ts"),
            mailbox_env: "TEST_MAILBOX",
            mailbox: self.0.clone(),
            sessions: self.0.join("sessions"),
            hint: "Ask away",
            greeting: "Hello",
            examples: &["First example", "Second example"],
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Never started: drawing it doesn't start it either.
fn open<'a>(
    temp: &Temp,
    cx: &'a mut TestAppContext,
) -> (Entity<SessionView>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (cwd, isolated) = (temp.0.clone(), temp.isolated());
    let mut session = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut view = SessionView::new(cwd, None, window, cx, false);
            view.set_isolated(isolated);
            view.backend.started = true;
            view
        });
        session = Some(view.clone());
        // It shows the warnings.
        gpui_kit::base::Root::new(view, window, cx)
    });
    (session.unwrap(), cx)
}

/// A process that runs `script` with the mailbox as `$1`.
fn process(temp: &Temp, script: &str) -> (Arc<PiProcess>, async_channel::Receiver<Incoming>) {
    PiProcess::spawn(&LaunchSpec {
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            script.into(),
            "sh".into(),
            temp.0.to_string_lossy().into_owned(),
        ],
        cwd: temp.0.clone(),
        env: Vec::new(),
        launcher: "/bin/sh".into(),
        bundled: None,
    })
    .unwrap()
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

#[test]
fn a_command_is_told_from_a_comment() {
    for text in [
        "/reload",
        " /gentle:mode yolo",
        "/skill:x y",
        "/_example",
        "/.hidden",
        "/-x",
        "/\u{1f600}",
        "//",
    ] {
        assert!(is_command(text), "{text}");
    }
    for text in ["/* why? */ SELECT 1", "a /b", "/", "/ a", ""] {
        assert!(!is_command(text), "{text}");
    }
}

#[gpui_kit::test]
fn commands_and_the_shell_are_refused_and_what_was_typed_stays(cx: &mut TestAppContext) {
    // A real process: its end wakes the session from its own thread.
    cx.executor().allow_parking();
    let temp = Temp::new();
    let (view, cx) = open(&temp, cx);
    // It writes down everything it is sent.
    let (process, _incoming) = process(&temp, "exec cat > \"$1/log\"");
    view.update(cx, |view, _| {
        view.backend.status = BackendStatus::Ready(process.clone());
        view.commands = vec![("gentle:mode".into(), "Permissions".into())];
    });
    assert!(view.read_with(cx, |view, _| view.commands().is_empty()));

    let send = |cx: &mut VisualTestContext, text: &str| {
        view.update_in(cx, |view, window, cx| {
            view.composer
                .update(cx, |composer, cx| composer.set_value(text, window, cx));
            view.submit(window, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |view, cx| view.composer.read(cx).value().to_string())
    };
    for text in ["!ls", "!!ls", "/reload", "/gentle:mode yolo"] {
        assert_eq!(send(cx, text), text, "it stays to be corrected");
    }
    // Whoever else asks for one, and what the app sends by itself.
    view.update(cx, |view, cx| {
        view.run_text("!ls".into(), cx);
        view.run_text("/gentle:mode yolo".into(), cx);
        let refused = Rc::new(std::cell::Cell::new(false));
        let seen = refused.clone();
        view.run_extension_command("/gentle-ui:mode".into(), cx, move |result, _| {
            seen.set(result.is_err());
        });
        assert!(refused.get());
        let shells = view.transcript.items.iter();
        let shells = shells.filter(|item| matches!(item, Item::Shell { .. }));
        assert_eq!(shells.count(), 0);
    });
    let asked = "which tables hold the orders of a customer? @id";
    assert_eq!(send(cx, asked), "");
    // Its title would be asked in an ordinary session.
    assert!(view.read_with(cx, |view, _| view.titled.is_none()));
    // Stopped earlier it could end before writing it down.
    let log = temp.0.join("log");
    let mut sent = String::new();
    for _ in 0..500 {
        sent = std::fs::read_to_string(&log).unwrap_or_default();
        if sent.contains(asked) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    view.update(cx, |view, _| view.shutdown_backend());
    drop(process);
    assert!(sent.contains(asked), "{sent}");
    for never in ["\"bash\"", "gentle:mode", "gentle-ui"] {
        assert!(!sent.contains(never), "{never} was sent: {sent}");
    }
}

#[gpui_kit::test]
fn what_does_not_apply_is_not_drawn(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(&temp, cx);
    view.update(cx, |view, cx| {
        view.git.snapshot = None;
        view.refresh_git(cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(drawn(cx, "isolated-example-1"));
    for hidden in ["session-hero-intro", "agent-chat-git-labels"] {
        assert!(!drawn(cx, hidden), "{hidden}");
    }
    let at = cx.debug_bounds("isolated-example-1").unwrap().center();
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    cx.run_until_parked();
    let typed = view.read_with(cx, |view, cx| view.composer.read(cx).value().to_string());
    assert_eq!(typed, "Second example", "to be read, not sent");
}

#[gpui_kit::test]
fn a_question_of_it_never_reaches_a_phone(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(&temp, cx);
    view.update_in(cx, |view, window, cx| {
        let ask = Incoming::Ui(UiRequest {
            id: "ask".into(),
            timeout: None,
            method: UiMethod::Confirm {
                title: "Rows".into(),
                message: "Ana".into(),
            },
        });
        view.receive_for_test(vec![ask], window, cx);
        assert_eq!(view.extension.dialogs.len(), 1);
        assert!(view.extension.dialogs[0].wire.is_none());
    });
}

#[gpui_kit::test]
fn on_another_backend_it_does_not_start(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx) = open(&temp, cx);
    // Ran, it would leave a file.
    let (program, left) = (temp.0.join("backend"), temp.0.join("backend.ran"));
    std::fs::write(&program, "#!/bin/sh\n: > \"$0.ran\"\n").unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&program, mode).unwrap();
    view.update_in(cx, |view, window, cx| {
        view.runs_on = Some(Backend::Command {
            prefix: vec![program.to_string_lossy().into_owned()],
        });
        view.restart_backend(window, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        let BackendStatus::Failed(why) = &view.backend.status else {
            panic!("it started");
        };
        assert!(why.contains("only works with Gentle Shell on this computer"));
    });
    assert!(!left.exists());
}

/// What its start waits for, against `script`.
fn confirmed(cx: &mut TestAppContext, script: &str) -> Result<(), String> {
    cx.executor().allow_parking();
    let temp = Temp::new();
    let isolated = temp.isolated();
    let (_process, incoming) = process(&temp, script);
    let executor = cx.executor();
    let asking = cx.executor().spawn(async move {
        let answer = isolated.confirm(&incoming, &executor).await;
        answer.map_err(|error| error.to_string())
    });
    for _ in 0..2_000 {
        if asking.is_ready() {
            break;
        }
        // The process runs on its own time: the clock only moves a little.
        std::thread::sleep(std::time::Duration::from_millis(5));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    cx.foreground_executor().block_test(asking)
}

#[gpui_kit::test]
fn it_starts_with_its_own_tools_and_no_other(cx: &mut TestAppContext) {
    let says = |tools: &str| ready(tools, "");
    assert_eq!(confirmed(cx, &says(r#"["two","one"]"#)), Ok(()));
    for tools in [r#"["one","two","bash"]"#, r#"["one"]"#, "[]"] {
        let why = confirmed(cx, &says(tools)).unwrap_err();
        assert!(why.contains("exactly its own tools"), "{tools}: {why}");
    }
}

/// A script that says it has `tools`, all from its own extension, and `more`.
fn ready(tools: &str, more: &str) -> String {
    let own = r#""'"$1"'/only.ts""#;
    says(&format!(
        r#"{{"tools":{tools},"sources":[{own}{more}],"offline":true}}"#
    ))
}

/// A script that leaves `ready` and waits.
fn says(ready: &str) -> String {
    format!(
        "printf '%s' '{ready}' > \"$1/tmp\"; \
         mv \"$1/tmp\" \"$1/{READY}\"; exec cat > /dev/null"
    )
}

#[gpui_kit::test]
fn anything_else_loaded_stops_it(cx: &mut TestAppContext) {
    let own = r#"["one","two"]"#;
    for other in ["/other/extension.ts", "builtin:mcp"] {
        let why = confirmed(cx, &ready(own, &format!(",\"{other}\""))).unwrap_err();
        assert!(
            why.contains("something else is loaded") && why.contains(other),
            "{why}"
        );
    }
    // Its own tools come from somewhere, and Pi installs no packages.
    let file = r#""'"$1"'/only.ts""#;
    for (sources, offline, why) in [
        ("", true, "something else is loaded"),
        (file, false, "could install packages"),
    ] {
        let ready = format!(r#"{{"tools":{own},"sources":[{sources}],"offline":{offline}}}"#);
        let told = confirmed(cx, &says(&ready)).unwrap_err();
        assert!(told.contains(why), "{told}");
    }
    // What it says of an earlier version of the file is no answer.
    assert!(confirmed(cx, &ready("0", "")).is_err());

    let temp = Temp::new();
    let (process, incoming) = process(&temp, &ready(own, ",\"/other.ts\""));
    let (isolated, executor) = (temp.isolated(), cx.executor());
    let asking = cx.executor().spawn(async move {
        // As its start does: the process goes with the failure.
        let _process = process;
        let answer = isolated.confirm(&incoming, &executor).await;
        drop(_process);
        (answer.is_err(), incoming)
    });
    while !asking.is_ready() {
        std::thread::sleep(std::time::Duration::from_millis(5));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    let (refused, incoming) = cx.foreground_executor().block_test(asking);
    assert!(refused);
    let ended = std::iter::from_fn(|| incoming.recv_blocking().ok());
    assert!(
        ended
            .into_iter()
            .any(|said| matches!(said, Incoming::Exited(_)))
    );
}

/// Gentle Shell's extension isn't there: nobody has to update anything.
#[gpui_kit::test]
fn it_does_not_miss_gentle_shells_own_extension(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let temp = Temp::new();
    let (view, cx) = open(&temp, cx);
    let answers = r#"while read -r line; do
        id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
        printf '{"type":"response","id":"%s","success":true,"data":{"commands":[]}}\n' "$id"
        done"#;
    let warned = |view: &SessionView| {
        let mut items = view.transcript.items.iter();
        items.any(
            |item| matches!(item, Item::Notice { text, .. } if text.contains("Gentle Desktop")),
        )
    };
    let asked = |cx: &mut VisualTestContext, isolated: Option<Isolated>| {
        let (process, _incoming) = process(&temp, answers);
        view.update(cx, |view, cx| {
            view.isolated = isolated;
            view.desktop.reset();
            view.transcript.items.clear();
            view.skill_dirs = [("old".to_owned(), PathBuf::new())].into();
            view.backend.status = BackendStatus::Ready(process.clone());
            view.refresh_state(cx);
        });
        for _ in 0..500 {
            cx.run_until_parked();
            if view.read_with(cx, |view, _| view.skill_dirs.is_empty()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        view.update(cx, |view, _| {
            assert!(view.skill_dirs.is_empty(), "its commands were never read");
            view.shutdown_backend();
            warned(view)
        })
    };
    assert!(asked(cx, None), "an ordinary tab says it");
    assert!(!asked(cx, Some(temp.isolated())));
}

#[gpui_kit::test]
fn one_that_ends_before_says_why(cx: &mut TestAppContext) {
    let why = confirmed(cx, "echo 'Failed to load extension' >&2; exit 1").unwrap_err();
    assert!(why.contains("ended before it was ready\n") || why.contains("Failed to load"));
    assert!(why.contains("Failed to load extension"), "{why}");
}
