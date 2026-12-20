//! Credentials (`auth.json`) → what each provider card can show, and Pi's
//! config-value resolution for a stored API key.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use gpui_kit::SharedString;

use gentle_core::usage::subscription::{
    ANTHROPIC_PROVIDER, CODEX_PROVIDER, NAN_PROVIDER, OPENAI_PROVIDER, ProviderUsage,
    account_id_from_token,
};
use pi_rpc::desktop_rpc::UsageRefresh;
use serde_json::{Map, Value};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub(super) enum CardState {
    Loading,
    Ready(ProviderUsage),
    /// Informational, nothing to fetch.
    Note(super::UsageText),
    /// The stored credential cannot be used until the user signs in again.
    SignIn(super::UsageText),
    Failed(super::UsageText),
    /// RPC: the server is still fetching; the last good data stays when present.
    Pending(Option<ProviderUsage>),
    /// RPC: the data is stale but still shown, marked stale.
    Stale(Option<ProviderUsage>),
    /// RPC: no usable data for this provider.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ProviderCard {
    pub(super) id: String,
    pub(super) title: SharedString,
    pub(super) state: CardState,
    /// RPC only: whether the server can refresh this provider's usage on
    /// request. `None` on the legacy path (which always fetches directly).
    pub(super) refresh: Option<UsageRefresh>,
}

/// A pending request. Holds a secret, so it deliberately has no `Debug`.
pub(super) enum Fetch {
    Codex {
        token: String,
        account_id: String,
    },
    Claude {
        token: String,
    },
    Nan {
        key: String,
        env: HashMap<String, String>,
    },
}

pub(super) struct Discovery {
    pub(super) cards: Vec<(ProviderCard, Option<Fetch>)>,
    /// Signed-in providers that expose no usage endpoint.
    pub(super) others: Vec<String>,
}

fn provider_title(id: &str) -> SharedString {
    match id {
        CODEX_PROVIDER => "ChatGPT · Codex".into(),
        OPENAI_PROVIDER => "OpenAI · ChatGPT".into(),
        ANTHROPIC_PROVIDER => "Anthropic · Claude".into(),
        NAN_PROVIDER => "NaN Cloud".into(),
        _ => id.to_string().into(),
    }
}

pub(super) fn discover(auth: &Map<String, Value>, now: i64) -> Discovery {
    let mut cards = Vec::new();
    let mut card = |id: &str, state: CardState, fetch: Option<Fetch>| {
        cards.push((
            ProviderCard {
                id: id.to_string(),
                title: provider_title(id),
                state,
                refresh: None,
            },
            fetch,
        ));
    };
    for id in [CODEX_PROVIDER, OPENAI_PROVIDER] {
        let Some(cred) = auth.get(id).and_then(Value::as_object) else {
            continue;
        };
        if cred.get("type").and_then(Value::as_str) != Some("oauth") {
            if id == CODEX_PROVIDER {
                card(
                    id,
                    CardState::Note(
                        "API key credential — subscription usage needs a ChatGPT sign-in.".into(),
                    ),
                    None,
                );
            }
            continue;
        }
        let expires = cred.get("expires").and_then(Value::as_f64);
        let Some(token) = cred
            .get("access")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        else {
            card(
                id,
                CardState::SignIn("No access token stored — sign in again.".into()),
                None,
            );
            continue;
        };
        if expires.is_some_and(|at| (at as i64) < now) {
            card(
                id,
                CardState::SignIn("The ChatGPT token expired — sign in again (a chat turn with this provider also refreshes it).".into()),
                None,
            );
            continue;
        }
        let account_id = cred
            .get("accountId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| account_id_from_token(token));
        match account_id {
            Some(account_id) => card(
                id,
                CardState::Loading,
                Some(Fetch::Codex {
                    token: token.to_string(),
                    account_id,
                }),
            ),
            None => card(
                id,
                CardState::SignIn(
                    "The token carries no ChatGPT account id — sign in again.".into(),
                ),
                None,
            ),
        }
    }
    if let Some(cred) = auth.get(ANTHROPIC_PROVIDER).and_then(Value::as_object) {
        let token = cred
            .get("access")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty());
        let expires = cred.get("expires").and_then(Value::as_f64);
        match (cred.get("type").and_then(Value::as_str), token) {
            (Some("oauth"), None) => card(
                ANTHROPIC_PROVIDER,
                CardState::SignIn("No access token stored — sign in again.".into()),
                None,
            ),
            // The app never refreshes the token: `auth.json` belongs to Gentle Shell.
            (Some("oauth"), Some(_)) if expires.is_some_and(|at| (at as i64) <= now) => card(
                ANTHROPIC_PROVIDER,
                CardState::SignIn(
                    "The Claude token expired — a chat turn or subagent run with Claude refreshes it."
                        .into(),
                ),
                None,
            ),
            (Some("oauth"), Some(token)) => card(
                ANTHROPIC_PROVIDER,
                CardState::Loading,
                Some(Fetch::Claude {
                    token: token.to_string(),
                }),
            ),
            _ => card(
                ANTHROPIC_PROVIDER,
                CardState::Note(
                    "API key credential — subscription usage needs a Claude sign-in.".into(),
                ),
                None,
            ),
        }
    }
    if let Some(cred) = auth.get(NAN_PROVIDER).and_then(Value::as_object) {
        let key = cred
            .get("key")
            .and_then(Value::as_str)
            .filter(|k| !k.is_empty());
        match (cred.get("type").and_then(Value::as_str), key) {
            (Some("api_key"), Some(key)) => {
                let env = cred
                    .get("env")
                    .and_then(Value::as_object)
                    .map(|env| {
                        env.iter()
                            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                            .collect()
                    })
                    .unwrap_or_default();
                card(
                    NAN_PROVIDER,
                    CardState::Loading,
                    Some(Fetch::Nan {
                        key: key.to_string(),
                        env,
                    }),
                );
            }
            _ => card(
                NAN_PROVIDER,
                CardState::Failed("No NaN API key stored.".into()),
                None,
            ),
        }
    }
    let mut others: Vec<String> = auth
        .keys()
        .filter(|id| {
            ![
                CODEX_PROVIDER,
                OPENAI_PROVIDER,
                ANTHROPIC_PROVIDER,
                NAN_PROVIDER,
            ]
            .contains(&id.as_str())
        })
        .cloned()
        .collect();
    if let Some(cred) = auth.get(OPENAI_PROVIDER)
        && cred.get("type").and_then(Value::as_str) != Some("oauth")
    {
        others.push(OPENAI_PROVIDER.into());
    }
    others.sort();
    Discovery { cards, others }
}

fn is_env_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_env_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && is_env_name_start(bytes[0])
        && bytes
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// Pi's config-value template: `$VAR`/`${VAR}` interpolate (stored env map
/// first, then the process env), `$$` and `$!` escape. `None` when a
/// referenced variable is missing.
fn resolve_template(config: &str, env: &HashMap<String, String>) -> Option<String> {
    let lookup = |name: &str| {
        env.get(name)
            .filter(|v| !v.is_empty())
            .cloned()
            .or_else(|| std::env::var(name).ok().filter(|v| !v.is_empty()))
    };
    let mut out = String::new();
    let mut index = 0;
    while let Some(offset) = config[index..].find('$') {
        let dollar = index + offset;
        out.push_str(&config[index..dollar]);
        let rest = &config[dollar + 1..];
        match rest.as_bytes().first() {
            Some(c @ (b'$' | b'!')) => {
                out.push(*c as char);
                index = dollar + 2;
            }
            Some(b'{') => match rest.find('}') {
                None => {
                    out.push('$');
                    index = dollar + 1;
                }
                Some(end) => {
                    let name = &rest[1..end];
                    if is_env_name(name) {
                        out.push_str(&lookup(name)?);
                    } else {
                        out.push_str(&config[dollar..=dollar + 1 + end]);
                    }
                    index = dollar + 2 + end;
                }
            },
            Some(c) if is_env_name_start(*c) => {
                let len = rest
                    .bytes()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                    .count();
                out.push_str(&lookup(&rest[..len])?);
                index = dollar + 1 + len;
            }
            _ => {
                out.push('$');
                index = dollar + 1;
            }
        }
    }
    out.push_str(&config[index..]);
    Some(out)
}

/// `!command` runs through the shell (stdout, trimmed); anything else is a template.
pub(super) fn resolve_config_value(config: &str, env: &HashMap<String, String>) -> Option<String> {
    match config.strip_prefix('!') {
        Some(command) => run_key_command(command, COMMAND_TIMEOUT),
        None => resolve_template(config, env).filter(|v| !v.is_empty()),
    }
}

/// Run a `!command` key and read its stdout, giving up after `timeout` in
/// total — also when the command exits but something it started in the
/// background keeps its stdout open. On macOS and Linux the command runs in
/// its own process group, ended on timeout, and its output is read without
/// a thread ([`read_until`]).
fn run_key_command(command: &str, timeout: Duration) -> Option<String> {
    use std::process::Stdio;
    #[cfg(windows)]
    let mut cmd = pi_rpc::command("cmd");
    #[cfg(windows)]
    cmd.args(["/C", command]);
    #[cfg(not(windows))]
    let mut cmd = pi_rpc::command("sh");
    #[cfg(not(windows))]
    cmd.args(["-c", command]);
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let started = std::time::Instant::now();
    // Read to the end first and reap the command only after: until it is
    // reaped its id stays reserved, so ending its group never reaches
    // another process.
    let give_up = |child: &mut std::process::Child| {
        end_group(child);
        let _ = child.kill();
        let _ = child.wait();
    };
    let Some(text) = read_until(stdout, started + timeout) else {
        give_up(&mut child);
        return None;
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(25))
            }
            _ => {
                give_up(&mut child);
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&text).trim().to_string()).filter(|v| !v.is_empty())
}

/// Read a key command's stdout to the end, or `None` once `deadline`
/// passes. On macOS and Linux the pipe is read without blocking, so giving up
/// closes it and leaves nothing behind, whoever still holds its other end.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn read_until(
    mut stdout: std::process::ChildStdout,
    deadline: std::time::Instant,
) -> Option<Vec<u8>> {
    use std::io::Read as _;
    use std::os::fd::AsRawFd as _;
    let fd = stdout.as_raw_fd();
    // SAFETY: `fd` is the open pipe `stdout` owns for this whole function.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return None;
        }
    }
    let mut text = Vec::new();
    let mut chunk = [0u8; 4096];
    // The deadline bounds the whole read, also a helper that never stops
    // writing.
    while std::time::Instant::now() < deadline {
        match stdout.read(&mut chunk) {
            Ok(0) => return Some(text),
            Ok(read) => text.extend_from_slice(&chunk[..read]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25))
            }
            Err(_) => return None,
        }
    }
    None
}

/// Elsewhere a reader thread waits for the pipe; the caller stops waiting at
/// `deadline`, though the thread lasts while something holds the pipe open.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn read_until(
    mut stdout: std::process::ChildStdout,
    deadline: std::time::Instant,
) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let (sender, output) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stdout.read_to_end(&mut text);
        let _ = sender.send(text);
    });
    output
        .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        .ok()
}

/// End the key command's process group (see [`run_key_command`]).
fn end_group(child: &std::process::Child) {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    // SAFETY: the group was created for this command by `process_group(0)`
    // and its leader is not reaped yet, so the id is still this group's.
    unsafe {
        libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = child;
}

pub(super) fn read_auth(path: &Path) -> Result<Map<String, Value>, super::UsageText> {
    use super::UsageText;
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(Map::new()),
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(map)) => Ok(map),
            _ => Err(UsageText::Detail(
                "{detail} is not a JSON object.",
                path.display().to_string(),
            )),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(UsageText::PathError(
            path.display().to_string(),
            error.to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{CardState, Fetch, discover, resolve_config_value};
    use gentle_core::usage::subscription::account_id_from_token;
    use serde_json::json;
    use std::collections::HashMap;

    const NOW: i64 = 1_762_400_000_000;

    #[test]
    fn account_id_and_discovery_never_fetch_expired_tokens() {
        let payload = r#"{"https://api.openai.com/auth":{"chatgpt_account_id":"acct_123"}}"#;
        let encoded: String = {
            const ALPHABET: &[u8] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
            let bytes = payload.as_bytes();
            let mut out = String::new();
            for chunk in bytes.chunks(3) {
                let n = chunk
                    .iter()
                    .enumerate()
                    .fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
                for i in 0..=chunk.len() {
                    out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
                }
            }
            out
        };
        let token = format!("e30.{encoded}.sig");
        assert_eq!(account_id_from_token(&token).as_deref(), Some("acct_123"));
        assert_eq!(account_id_from_token("not-a-jwt"), None);

        let auth = json!({
            "openai-codex": { "type": "oauth", "access": token, "refresh": "r", "expires": NOW + 1000 },
            "openai": { "type": "oauth", "access": "x.y.z", "refresh": "r", "expires": NOW - 1, "accountId": "a" },
            "anthropic": { "type": "oauth", "access": "a", "refresh": "r", "expires": NOW + 1 },
            "nan": { "type": "api_key", "key": "$NAN_KEY", "env": { "NAN_KEY": "k" } },
            "openrouter": { "type": "api_key", "key": "k" }
        });
        let discovery = discover(auth.as_object().unwrap(), NOW);
        let states: Vec<(&str, bool, &CardState)> = discovery
            .cards
            .iter()
            .map(|(card, fetch)| (card.id.as_str(), fetch.is_some(), &card.state))
            .collect();
        assert_eq!(states[0].0, "openai-codex");
        assert!(states[0].1);
        assert!(
            matches!(&discovery.cards[0].1, Some(Fetch::Codex { account_id, .. }) if account_id == "acct_123")
        );
        assert_eq!(states[1].0, "openai");
        assert!(
            !states[1].1 && matches!(states[1].2, CardState::SignIn(_)),
            "expired tokens are not fetched"
        );
        assert!(matches!(states[2], ("anthropic", true, CardState::Loading)));
        assert!(matches!(&discovery.cards[2].1, Some(Fetch::Claude { token }) if token == "a"));
        assert!(matches!(states[3], ("nan", true, CardState::Loading)));
        assert_eq!(discovery.others, vec!["openrouter".to_string()]);

        // Claude: an expired sign-in or an API key is never fetched.
        let claude = |cred: serde_json::Value| {
            let auth = json!({ "anthropic": cred });
            let mut cards = discover(auth.as_object().unwrap(), NOW).cards;
            let (card, fetch) = cards.remove(0);
            (card.state, fetch.is_some())
        };
        assert!(matches!(
            claude(json!({ "type": "oauth", "access": "a", "expires": NOW })),
            (CardState::SignIn(_), false)
        ));
        assert!(matches!(
            claude(json!({ "type": "oauth", "access": "" })),
            (CardState::SignIn(_), false)
        ));
        assert!(matches!(
            claude(json!({ "type": "api_key", "key": "k" })),
            (CardState::Note(_), false)
        ));

        let env = HashMap::from([("NAN_KEY".to_string(), "secret".to_string())]);
        assert_eq!(
            resolve_config_value("$NAN_KEY", &env).as_deref(),
            Some("secret")
        );
        assert_eq!(
            resolve_config_value("pre-${NAN_KEY}-$$x", &env).as_deref(),
            Some("pre-secret-$x")
        );
        assert_eq!(
            resolve_config_value("$GENTLE_USAGE_TEST_UNSET_VAR", &env),
            None
        );
        assert_eq!(
            resolve_config_value("plain", &env).as_deref(),
            Some("plain")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_key_command_never_waits_past_its_timeout() {
        use super::run_key_command;
        use std::time::{Duration, Instant};
        assert_eq!(
            run_key_command("echo key", Duration::from_secs(5)).as_deref(),
            Some("key")
        );
        // The command exits, but a background child keeps its stdout open.
        let started = Instant::now();
        assert_eq!(
            run_key_command("sleep 30 & echo key", Duration::from_secs(1)),
            None
        );
        assert!(started.elapsed() < Duration::from_secs(5));

        // The timeout ends what the command left running.
        let marker = std::env::temp_dir().join(format!("osdy-key-group-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let command = format!("(sleep 2; touch '{}') & echo key", marker.display());
        assert_eq!(run_key_command(&command, Duration::from_secs(1)), None);
        std::thread::sleep(Duration::from_secs(3));
        assert!(!marker.exists(), "the background child was ended");

        // A helper in its own session outlives the group; giving up still
        // closes the pipe, so its late write fails.
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            let late =
                std::env::temp_dir().join(format!("osdy-key-session-{}", std::process::id()));
            let _ = std::fs::remove_file(&late);
            let command = format!(
                "perl -e 'use POSIX; if (fork() == 0) {{ POSIX::setsid(); $| = 1; sleep 2; open(F, \">{}\") if print \"x\"; exit }}'; echo key",
                late.display()
            );
            assert_eq!(run_key_command(&command, Duration::from_secs(1)), None);
            std::thread::sleep(Duration::from_secs(3));
            assert!(!late.exists(), "the pipe was closed on timeout");

            // A helper that never stops writing is cut off at the deadline.
            let started = Instant::now();
            assert_eq!(run_key_command("yes", Duration::from_secs(1)), None);
            assert!(started.elapsed() < Duration::from_secs(3));
        }
        assert_eq!(run_key_command("exit 1", Duration::from_secs(5)), None);
    }
}
