//! Node, Go, Git, Engram, the provider and the Claude Code sign-in.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use super::gentle::bridge_version;
use super::probe::{
    Answer, FIRST_RUN, ask, go_version, os_release_value, output_of, parse_version, run_logged,
    show_version,
};
use super::{Detail, Fix, Log, MIN_ENGRAM, MIN_GO, MIN_NODE, Status, fetch, refresh_paths};
use crate::shared::i18n::t;

// ── Node.js ────────────────────────────────────────────────────────────────

/// Node.js and the npm beside it, each given `deadline` to answer.
pub fn check_node(deadline: Duration) -> (Status, Fix) {
    let fix =
        if fetch::node_asset("v22.0.0", std::env::consts::OS, std::env::consts::ARCH).is_some() {
            Fix::Auto
        } else {
            Fix::None
        };
    let Some(node) = pi_rpc::find_program("node") else {
        return (Status::Missing("Node.js isn't installed".into()), fix);
    };
    match node_status(&node, pi_rpc::find_program("npm").as_deref(), deadline) {
        Ok(found) => (Status::Ok(found.into()), Fix::None),
        Err(status) => (status, fix),
    }
}

/// What `node` and `npm` (`None`: not on the PATH) answer: one that is
/// there but too slow says so, rather than passing for missing.
fn node_status(node: &Path, npm: Option<&Path>, deadline: Duration) -> Result<String, Status> {
    let text = match ask(node, &["--version"], deadline) {
        Answer::Exited(true, text) => text,
        Answer::Late => {
            return Err(Status::Failed(Detail::template(
                "{path} didn't answer within {deadline}",
                [
                    ("{path}", node.to_string_lossy().into_owned()),
                    ("{deadline}", format!("{deadline:?}")),
                ],
            )));
        }
        Answer::Exited(false, _) | Answer::NotStarted => {
            return Err(Status::Failed(Detail::template(
                "{path} doesn't run",
                [("{path}", node.to_string_lossy().into_owned())],
            )));
        }
    };
    let text = text.trim();
    let Some(version) = parse_version(text) else {
        return Err(Status::Failed(Detail::template(
            "Unexpected `node --version`: {output}",
            [("{output}", text.to_string())],
        )));
    };
    if version < MIN_NODE {
        return Err(Status::Outdated(Detail::template(
            "Node {version} — needs {minimum} or newer",
            [
                ("{version}", show_version(version)),
                ("{minimum}", show_version(MIN_NODE)),
            ],
        )));
    }
    let version = show_version(version);
    let Some(npm) = npm else {
        return Err(Status::Missing(Detail::template(
            "Node {version} found, but not npm",
            [("{version}", version)],
        )));
    };
    match ask(npm, &["--version"], deadline) {
        Answer::Exited(true, text) => Ok(format!("Node {version} · npm {}", text.trim())),
        Answer::Late => Err(Status::Failed(Detail::template(
            "Node {version} found, but npm didn't answer within {deadline}",
            [
                ("{version}", version),
                ("{deadline}", format!("{deadline:?}")),
            ],
        ))),
        Answer::Exited(false, _) | Answer::NotStarted => Err(Status::Failed(Detail::template(
            "Node {version} found, but {path} doesn't run",
            [
                ("{version}", version),
                ("{path}", npm.to_string_lossy().into_owned()),
            ],
        ))),
    }
}

/// After installing Node.js: node and npm answer. Their first run gets
/// `FIRST_RUN`, so a slow one doesn't fail the install, and the look that
/// follows finds them warm.
pub fn verify_node(log: &Log) -> Result<(), String> {
    refresh_paths();
    log(t("Checking that node and npm answer (a first run can take a while)…").into());
    match check_node(FIRST_RUN) {
        (Status::Ok(found), _) => {
            log(format!("{found}."));
            Ok(())
        }
        (Status::Missing(why) | Status::Outdated(why) | Status::Failed(why), _) => {
            Err(t("Node.js was installed, but its check still says: {why}")
                .replace("{why}", &why.to_string()))
        }
    }
}

// ── winget (Windows) ───────────────────────────────────────────────────────

fn winget() -> Option<PathBuf> {
    pi_rpc::find_program("winget")
}

/// A per-machine package via winget; Windows may show its own UAC prompt.
fn winget_install(id: &str, what: &str, log: &Log) -> Result<(), String> {
    let winget = winget().ok_or_else(|| t("winget isn't available on this system."))?;
    let mut command = pi_rpc::command(winget);
    command.args([
        "install",
        "--id",
        id,
        "-e",
        "--silent",
        "--accept-source-agreements",
        "--accept-package-agreements",
    ]);
    log(format!(
        "Installing {what} with winget (Windows may ask for permission)…"
    ));
    run_logged(command, "winget install", log)
}

/// Install folders of tools a winget install puts on the machine PATH, which
/// this already-running app doesn't see: `(program, dir)`.
#[cfg(windows)]
pub fn windows_fallback_dirs() -> Vec<(&'static str, PathBuf)> {
    let env = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let program_files = env("ProgramFiles").unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let mut dirs = vec![
        ("go", program_files.join("Go").join("bin")),
        ("git", program_files.join("Git").join("cmd")),
        ("node", program_files.join("nodejs")),
    ];
    if let Some(local) = env("LOCALAPPDATA") {
        dirs.push(("git", local.join("Programs").join("Git").join("cmd")));
    }
    if let Some(roaming) = env("APPDATA") {
        dirs.push(("gentle-shell", roaming.join("npm")));
    }
    dirs
}

// ── Go (Windows) ───────────────────────────────────────────────────────────

fn go_fix() -> Fix {
    if winget().is_some() {
        Fix::Auto
    } else {
        Fix::Terminal("start https://go.dev/dl/".into())
    }
}

pub fn check_go() -> (Status, Fix) {
    let Some(go) = pi_rpc::find_program("go") else {
        return (Status::Missing("Go isn't installed".into()), go_fix());
    };
    match output_of(&go, &["version"]).as_deref().and_then(go_version) {
        Some(v) if v >= MIN_GO => (
            Status::Ok(format!("Go {}", show_version(v)).into()),
            Fix::None,
        ),
        Some(v) => (
            Status::Outdated(Detail::template(
                "Go {version} — needs {minimum} or newer",
                [
                    ("{version}", show_version(v)),
                    ("{minimum}", show_version(MIN_GO)),
                ],
            )),
            go_fix(),
        ),
        None => (
            Status::Failed(Detail::template(
                "{path} doesn't run",
                [("{path}", go.to_string_lossy().into_owned())],
            )),
            go_fix(),
        ),
    }
}

pub fn install_go(log: &Log) -> Result<(), String> {
    let result = winget_install("GoLang.Go", "Go", log);
    refresh_paths();
    // winget exits non-zero when it's already installed; the probe decides.
    match check_go() {
        (Status::Ok(_), _) => Ok(()),
        _ => result.and(Err(
            t("Go was installed, but this app can't find it yet.").into()
        )),
    }
}

// ── Git ────────────────────────────────────────────────────────────────────

/// The distro's package manager command for `package`.
pub fn linux_install_command(
    package: &str,
    os_release: &str,
    has: impl Fn(&str) -> bool,
) -> String {
    let ids: Vec<String> = ["ID", "ID_LIKE"]
        .iter()
        .filter_map(|key| os_release_value(os_release, key))
        .flat_map(|v| v.split_whitespace().map(str::to_string).collect::<Vec<_>>())
        .collect();
    let is = |names: &[&str]| ids.iter().any(|id| names.contains(&id.as_str()));
    let manager = if is(&["debian", "ubuntu"]) {
        "apt"
    } else if is(&["fedora", "rhel", "centos"]) {
        "dnf"
    } else if is(&["arch"]) {
        "pacman"
    } else if is(&["suse", "opensuse"]) {
        "zypper"
    } else if is(&["alpine"]) {
        "apk"
    } else {
        ["apt", "dnf", "pacman", "zypper", "apk"]
            .into_iter()
            .find(|m| has(m))
            .unwrap_or("apt")
    };
    match manager {
        "pacman" => format!("sudo pacman -S {package}"),
        "apk" => format!("sudo apk add {package}"),
        other => format!("sudo {other} install {package}"),
    }
}

fn git_fix() -> Fix {
    match std::env::consts::OS {
        "windows" if winget().is_some() => Fix::Auto,
        "windows" => Fix::Terminal("start https://git-scm.com/download/win".into()),
        "macos" => Fix::Terminal("xcode-select --install".into()),
        _ => {
            let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
            Fix::Terminal(linux_install_command("git", &release, |m| {
                pi_rpc::find_program(m).is_some()
            }))
        }
    }
}

pub fn check_git() -> (Status, Fix) {
    let mut git = pi_rpc::find_program("git");
    // macOS's /usr/bin/git is a stub that pops the Command Line Tools
    // installer until they are installed.
    if cfg!(target_os = "macos")
        && git.as_deref() == Some(Path::new("/usr/bin/git"))
        && output_of(Path::new("/usr/bin/xcode-select"), &["-p"]).is_none()
    {
        git = None;
    }
    match git.and_then(|git| output_of(&git, &["--version"])) {
        Some(text) => (
            Status::Ok(format!("Git {}", text.trim_start_matches("git version ").trim()).into()),
            Fix::None,
        ),
        None => (Status::Missing("Git isn't installed".into()), git_fix()),
    }
}

pub fn install_git(log: &Log) -> Result<(), String> {
    if !cfg!(windows) {
        return match git_fix() {
            Fix::Terminal(command) => {
                Err(t("Git needs your password to install: run `{command}`.")
                    .replace("{command}", &command))
            }
            _ => Err(t("Install Git from your system's package manager.").into()),
        };
    }
    let result = winget_install("Git.Git", "Git", log);
    refresh_paths();
    match check_git() {
        (Status::Ok(_), _) => Ok(()),
        _ => result.and(Err(
            t("Git was installed, but this app can't find it yet.").into()
        )),
    }
}

// ── Engram ─────────────────────────────────────────────────────────────────

fn engram_bin() -> Option<PathBuf> {
    std::env::var_os("ENGRAM_BIN")
        .filter(|b| !b.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn engram() -> Option<PathBuf> {
    engram_bin().or_else(|| pi_rpc::find_program("engram"))
}

/// Why an `ENGRAM_BIN` override can't run: nothing it names can be executed.
/// Resolved the way the override is run, not as a path on disk, so a bare name
/// on the PATH and a Windows path without `.exe` still pass. Installing doesn't
/// help (the override still wins), and Gentle Shell reads it too, so it's
/// reported rather than skipped.
fn stale_engram_bin(bin: &Path) -> Option<Detail> {
    pi_rpc::find_program(&bin.to_string_lossy())
        .is_none()
        .then(|| {
            Detail::template(
                "ENGRAM_BIN points to {path}, which can't be run. Fix or remove it.",
                [("{path}", bin.to_string_lossy().into_owned())],
            )
        })
}

/// `stale_engram_bin` for the current environment. Only for Engram on this
/// computer: the path is read here, so it is checked here. When agents run
/// in a backend, `remote` looks for Engram there and never gets this far.
fn engram_bin_problem() -> Option<Detail> {
    engram_bin().and_then(|bin| stale_engram_bin(&bin))
}

pub fn check_engram() -> (Status, Fix) {
    if let Some(why) = engram_bin_problem() {
        return (Status::Failed(why), Fix::None);
    }
    match engram().and_then(|e| output_of(&e, &["version"])) {
        Some(text) => engram_status(&text),
        None => (Status::Missing("Not installed".into()), Fix::Auto),
    }
}

/// From `engram version` (`engram 1.18.0`, then an update notice). A version
/// it can't read stays OK, as before.
pub(super) fn engram_status(text: &str) -> (Status, Fix) {
    let line = text.lines().next().unwrap_or("installed").trim();
    match line.split_whitespace().last().and_then(parse_version) {
        Some(version) if version < MIN_ENGRAM => (
            Status::Outdated(Detail::template(
                "Engram {version} — needs {minimum} or newer",
                [
                    ("{version}", show_version(version)),
                    ("{minimum}", show_version(MIN_ENGRAM)),
                ],
            )),
            Fix::Auto,
        ),
        _ => (Status::Ok(line.to_string().into()), Fix::None),
    }
}

fn brew() -> Option<PathBuf> {
    pi_rpc::find_program("brew").or_else(|| {
        [
            "/opt/homebrew/bin/brew",
            "/usr/local/bin/brew",
            "/home/linuxbrew/.linuxbrew/bin/brew",
        ]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
    })
}

/// Homebrew's tap when Homebrew is there, else the GitHub release binary;
/// in the backend agents run in, when there is one.
pub fn install_engram(log: &Log) -> Result<(), String> {
    if let Some(choice) = super::remote::backend() {
        return super::remote::install_engram(&choice, log).map(drop);
    }
    if let Some(why) = engram_bin_problem() {
        return Err(why.to_string());
    }
    if !cfg!(windows)
        && let Some(brew) = brew()
    {
        // Newer Homebrew wants third-party taps trusted; older ones lack the command.
        let _ = output_of(&brew, &["trust", "gentleman-programming/tap"]);
        let mut command = pi_rpc::command(&brew);
        command.args(["install", "gentleman-programming/tap/engram"]);
        log("Installing Engram with Homebrew…".into());
        match run_logged(command, "brew install", log) {
            Ok(()) => return Ok(()),
            Err(e) => log(format!("{e} Downloading the release instead.")),
        }
    }
    fetch::install_engram_release(log)?;
    refresh_paths();
    match check_engram() {
        (Status::Ok(_), _) => Ok(()),
        // An `ENGRAM_BIN` or an older install earlier on the PATH still wins.
        (Status::Outdated(why), _) => {
            Err(t("Engram was installed, but another one runs: {reason}")
                .replace("{reason}", &why.to_string()))
        }
        _ => Err(t("Engram was installed, but it doesn't run.").into()),
    }
}

/// The version `engram version` reports, as `X.Y.Z` (where agents run).
pub fn engram_version() -> Option<String> {
    let text = match super::remote::backend() {
        Some(choice) => super::remote::engram_version_text(&choice)?,
        None => engram().and_then(|e| output_of(&e, &["version"]))?,
    };
    engram_version_of(&text)
}

pub(super) fn engram_version_of(text: &str) -> Option<String> {
    let word = text.lines().next()?.split_whitespace().last()?;
    let version = word.strip_prefix('v').unwrap_or(word);
    gentle_core::version::stable_parts(version).map(|_| version.to_string())
}

/// Update Engram the way it was installed: `brew upgrade` for Homebrew's,
/// else the latest release binary into the app's toolchain (which comes
/// first on the app's PATH). The version it runs afterwards.
pub fn upgrade_engram(log: &Log) -> Result<String, String> {
    if let Some(choice) = super::remote::backend() {
        return super::remote::install_engram(&choice, log);
    }
    if let Some(why) = engram_bin_problem() {
        return Err(why.to_string());
    }
    let installed = engram().ok_or_else(|| t("Engram isn't installed."))?;
    let real = dunce::canonicalize(&installed).unwrap_or(installed);
    let from_brew = real.components().any(|c| c.as_os_str() == "Cellar");
    match brew().filter(|_| from_brew && !cfg!(windows)) {
        Some(brew) => {
            let _ = output_of(&brew, &["trust", "gentleman-programming/tap"]);
            let mut command = pi_rpc::command(&brew);
            command.args(["upgrade", "gentleman-programming/tap/engram"]);
            log("Updating Engram with Homebrew…".into());
            run_logged(command, "brew upgrade", log)?;
        }
        None => fetch::install_engram_release(log)?,
    }
    refresh_paths();
    engram_version().ok_or_else(|| t("Engram was updated, but it doesn't run.").into())
}

// ── Provider and Claude Code ───────────────────────────────────────────────

fn json_keys(path: &Path, field: Option<&str>) -> Vec<String> {
    let Some(value) = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return Vec::new();
    };
    let value = field.map_or(&value, |f| &value[f]);
    value
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

const ENV_KEYS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "OPENROUTER_API_KEY",
    "GROQ_API_KEY",
    "XAI_API_KEY",
    "MISTRAL_API_KEY",
];

/// `claude_login`: Claude Code's sign-in, when the bridge can use it.
pub fn check_provider(agent: &Path, claude_login: Option<bool>) -> (Status, Fix) {
    let mut found = json_keys(&agent.join("auth.json"), None);
    found.extend(json_keys(&agent.join("models.json"), Some("providers")));
    if !found.is_empty() {
        return (
            Status::Ok(Detail::template(
                "Signed in: {providers}",
                [("{providers}", found.join(", "))],
            )),
            Fix::None,
        );
    }
    if let Some(key) = ENV_KEYS
        .iter()
        .find(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
    {
        return (
            Status::Ok(Detail::template(
                "{key} is set",
                [("{key}", (*key).to_string())],
            )),
            Fix::None,
        );
    }
    if bridge_version(agent).is_some_and(|v| v.is_some()) && claude_login == Some(true) {
        return (
            Status::Ok("Claude through your Claude Code sign-in".into()),
            Fix::None,
        );
    }
    (Status::Missing("No provider signed in".into()), Fix::SignIn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_git_command_per_distro() {
        let none = |_: &str| false;
        assert_eq!(
            linux_install_command("git", "ID=ubuntu\nID_LIKE=debian\n", none),
            "sudo apt install git"
        );
        assert_eq!(
            linux_install_command(
                "git",
                "ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n",
                none
            ),
            "sudo dnf install git"
        );
        assert_eq!(
            linux_install_command("git", "ID=arch\n", none),
            "sudo pacman -S git"
        );
        assert_eq!(
            linux_install_command(
                "git",
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
                none
            ),
            "sudo zypper install git"
        );
        assert_eq!(
            linux_install_command("git", "ID=unknown\n", |m| m == "pacman"),
            "sudo pacman -S git"
        );
        assert_eq!(
            linux_install_command("git", "", none),
            "sudo apt install git"
        );
    }

    #[test]
    fn engram_older_than_three_is_outdated() {
        let status = |text: &str| engram_status(text).0;
        assert_eq!(
            status("engram 1.18.0\nUpdate available: 1.18.0 -> 3.7.0\n"),
            Status::Outdated("Engram 1.18.0 — needs 3.0.0 or newer".into())
        );
        assert!(matches!(status("engram 2.9.9"), Status::Outdated(_)));
        assert_eq!(status("engram 3.0.0"), Status::Ok("engram 3.0.0".into()));
        assert_eq!(status("engram v3.7.0"), Status::Ok("engram v3.7.0".into()));
        assert_eq!(status("engram dev"), Status::Ok("engram dev".into()));
    }

    #[test]
    fn engram_version_reads_the_first_line() {
        let version = |text: &str| engram_version_of(text);
        assert_eq!(version("engram 3.6.2").as_deref(), Some("3.6.2"));
        assert_eq!(
            version("engram v3.6.2\nUpdate available: 3.6.2 -> 3.7.2").as_deref(),
            Some("3.6.2")
        );
        // A development build has no version to compare.
        assert_eq!(version("engram dev"), None);
    }

    #[test]
    fn engram_bin_is_judged_the_way_it_is_run() {
        // An absolute path to a program that runs: this test's own binary.
        let real = std::env::current_exe().expect("the test binary has a path");
        assert_eq!(stale_engram_bin(&real), None);

        // A bare name is resolved on the PATH, the way the override is run.
        let on_path = Path::new(if cfg!(windows) { "cmd" } else { "sh" });
        assert_eq!(stale_engram_bin(on_path), None);

        // A path that names nothing is reported, with the path in the message.
        let missing = std::env::temp_dir().join(format!("gs-no-engram-{}", std::process::id()));
        let why = stale_engram_bin(&missing)
            .expect("a missing ENGRAM_BIN is reported")
            .text(gentle_core::i18n::Language::English);
        assert!(why.contains("ENGRAM_BIN"), "{why}");
        assert!(why.contains(&missing.display().to_string()), "{why}");

        // So is a name that is on no PATH, and a folder is not a program.
        assert!(stale_engram_bin(Path::new("gs-no-such-engram-anywhere")).is_some());
        assert!(stale_engram_bin(&std::env::temp_dir()).is_some());
    }

    /// A folder with a `node` and an `npm` running the given shell bodies.
    #[cfg(unix)]
    struct FakeNode(PathBuf);

    #[cfg(unix)]
    impl FakeNode {
        fn new(name: &str, node: &str, npm: &str) -> Self {
            use std::os::unix::fs::PermissionsExt as _;

            let dir = std::env::temp_dir().join(format!("gs-node-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (file, body) in [("node", node), ("npm", npm)] {
                let path = dir.join(file);
                std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            Self(dir)
        }

        fn node(&self) -> PathBuf {
            self.0.join("node")
        }

        fn npm(&self) -> PathBuf {
            self.0.join("npm")
        }
    }

    #[cfg(unix)]
    impl Drop for FakeNode {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// npm's first run after an install can be slow (the system scanning
    /// its new files): past the deadline it is late, not missing; given the
    /// first run's time it answers, and the look after it finds it warm.
    #[cfg(unix)]
    #[test]
    fn a_slow_first_npm_run_is_late_not_missing() {
        use super::super::probe::DEADLINE;

        let cold = "[ -f \"$0.warm\" ] || { sleep 3; : > \"$0.warm\"; }\necho 10.9.9";
        let fake = FakeNode::new("cold-npm", "echo v22.23.5", cold);
        let (node, npm) = (fake.node(), fake.npm());
        assert_eq!(
            node_status(&node, Some(&npm), Duration::from_secs(1)),
            Err(Status::Failed(
                "Node 22.23.5 found, but npm didn't answer within 1s".into()
            ))
        );
        let found = Ok("Node 22.23.5 · npm 10.9.9".to_string());
        assert_eq!(node_status(&node, Some(&npm), FIRST_RUN), found);
        assert_eq!(node_status(&node, Some(&npm), DEADLINE), found);
    }

    /// npm not on the PATH, npm failing and node not answering in time each
    /// say what happened.
    #[cfg(unix)]
    #[test]
    fn node_and_npm_problems_are_told_apart() {
        use super::super::probe::DEADLINE;

        let broken = FakeNode::new("broken-npm", "echo v22.23.5", "exit 1");
        assert_eq!(
            node_status(&broken.node(), None, DEADLINE),
            Err(Status::Missing("Node 22.23.5 found, but not npm".into()))
        );
        assert_eq!(
            node_status(&broken.node(), Some(&broken.npm()), DEADLINE),
            Err(Status::Failed(
                format!(
                    "Node 22.23.5 found, but {} doesn't run",
                    broken.npm().display()
                )
                .into()
            ))
        );
        let slow = FakeNode::new("slow-node", "exec sleep 5", "echo 10.9.9");
        assert_eq!(
            node_status(&slow.node(), Some(&slow.npm()), Duration::from_secs(1)),
            Err(Status::Failed(
                format!("{} didn't answer within 1s", slow.node().display()).into()
            ))
        );
    }
}
