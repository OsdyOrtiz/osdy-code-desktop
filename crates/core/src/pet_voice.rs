//! Zero-token pet bubbles and sound cues derived from existing app events.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use crate::{
    pets::{PetState, last_turn_failed},
    transcript::{Block, Item, ToolStatus},
};

const MAX_DETAIL_CHARS: usize = 60;
const MAX_DETAIL_INPUT: usize = 2_048;
const MIN_BUBBLE_MS: u64 = 1_200;
const HOLD_BUBBLE_MS: u64 = 3_500;
const SOUND_INTERVAL_MS: u64 = 4_000;
const DRAG_INTERVAL_MS: u64 = 12_000;
const DEFAULT_VOLUME: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Edit,
    Write,
    Read,
    Bash,
    Search,
    Web,
    Subagent,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bubble {
    Tool {
        kind: ToolKind,
        target: Option<String>,
    },
    Failed(Option<String>),
    Phase(Option<String>),
    Task(String),
    Question(Option<String>),
    /// An agent the person isn't looking at waits for them; the detail is
    /// where (its folder).
    WaitingElsewhere(Option<String>),
    Thinking(String),
}

impl Bubble {
    fn priority(&self) -> u8 {
        match self {
            Self::Question(_) | Self::WaitingElsewhere(_) | Self::Failed(_) => 4,
            Self::Task(_) | Self::Phase(_) => 3,
            Self::Tool { .. } => 2,
            Self::Thinking(_) => 1,
        }
    }
}

/// Pass the updated transcript item or an app-owned label. A started tool is
/// already an `Item::Tool` with `ToolStatus::Running` after an RPC event.
pub enum BubbleEvent<'a> {
    Transcript(&'a Item),
    Phase(&'a str),
    Task(&'a str),
    Question(&'a str),
    /// The place of an agent that isn't on screen and waits for the person.
    WaitingElsewhere(&'a str),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessageLevel {
    All,
    #[default]
    StatesOnly,
    None,
}

impl MessageLevel {
    /// Reads the value of the `messages` field; missing or unknown values use
    /// `StatesOnly` so the default does not show private details on screen.
    pub fn from_json(value: &Value) -> Self {
        match value.as_str() {
            Some("all") => Self::All,
            Some("none") => Self::None,
            _ => Self::StatesOnly,
        }
    }

    /// JSON value for the `messages` field.
    pub fn to_json(self) -> Value {
        Value::from(match self {
            Self::All => "all",
            Self::StatesOnly => "states",
            Self::None => "none",
        })
    }

    /// `StatesOnly` displays only unlabelled failure, phase and question cues.
    /// It never copies event text (including todo titles). Use `None` to
    /// suppress every bubble, or `All` to show details after privacy filtering.
    pub fn select(self, event: BubbleEvent<'_>) -> Option<Bubble> {
        if self == Self::None {
            return None;
        }
        let all = self == Self::All;
        let detail = |text| all.then(|| excerpt(text, false)).flatten();
        match event {
            BubbleEvent::Phase(label) => Some(Bubble::Phase(detail(label))),
            BubbleEvent::Question(title) => Some(Bubble::Question(detail(title))),
            BubbleEvent::WaitingElsewhere(place) => Some(Bubble::WaitingElsewhere(detail(place))),
            BubbleEvent::Task(title) => detail(title).map(Bubble::Task),
            BubbleEvent::Transcript(item) => match item {
                Item::Tool {
                    status: ToolStatus::Failed,
                    output,
                    ..
                } => Some(Bubble::Failed(detail(output))),
                Item::Tool {
                    name,
                    args,
                    status: ToolStatus::Running,
                    ..
                } if all => Some(tool_bubble(name, args)),
                Item::Assistant {
                    error: Some(error), ..
                } if last_turn_failed(std::slice::from_ref(item)) => {
                    Some(Bubble::Failed(detail(error)))
                }
                Item::Assistant {
                    blocks,
                    streaming: true,
                    error: None,
                } if all => blocks
                    .iter()
                    .rev()
                    .find_map(|block| match block {
                        Block::Thinking(text) if !text.is_empty() => Some(text),
                        _ => None,
                    })
                    .and_then(|text| excerpt(text, true))
                    .map(Bubble::Thinking),
                _ => None,
            },
        }
    }
}

fn tool_bubble(name: &str, args: &Value) -> Bubble {
    use ToolKind::*;

    let arg = |key: &str| {
        args[key]
            .as_str()
            .filter(|s| s.len() <= MAX_DETAIL_INPUT)
            .unwrap_or_default()
    };
    let file = || {
        let path = arg("path");
        if private_detail(path) {
            return "";
        }
        path.trim()
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
    };
    let (kind, target) = match name {
        "edit" => (Edit, file()),
        "write" => (Write, file()),
        "read" => (Read, file()),
        "bash" | "bash_background" => (
            Bash,
            arg("command")
                .trim_start_matches([' ', '\t'])
                .lines()
                .next()
                .unwrap_or_default(),
        ),
        "grep" | "find" | "glob" => (Search, arg("pattern")),
        "ls" => (Search, file()),
        "web_search" => (Web, arg("query")),
        "fetch_content" | "web_fetch" => (Web, web_host(arg("url"))),
        "subagent_run" => (Subagent, arg("agent")),
        // No arbitrary args for helper, memory, UI or unknown tools.
        _ => (Other, ""),
    };
    Bubble::Tool {
        kind,
        target: excerpt(target, false),
    }
}

/// Host only: don't show web paths, query strings or user credentials.
fn web_host(url: &str) -> &str {
    let Some(("http" | "https", rest)) = url.trim().split_once("://") else {
        return "";
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
    {
        host
    } else {
        ""
    }
}

/// Conservative detection, not a promise that arbitrary prose is safe to show.
/// Suppress the whole detail before truncation, not just the matching fragment.
fn private_detail(text: &str) -> bool {
    static SECRET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?ix)
            \b(?:bearer\s+\S|authorization\s*:|begin\s+(?:[\w]+\s+)*private\s+key)
            | \b[\w-]*(?:password|passwd|passphrase|secret|token|api[-_\s]?key|access[-_\s]?key|credential)[\w-]*["']?\s*[=:]
            | --[\w-]*(?:password|passwd|passphrase|secret|token|api[-_]?key|access[-_]?key|credential)[\w-]*(?:\s|=)
            | (?:^|[\s/\\"'])(?:\.env(?:\.[\w.-]+)?|\.ssh|\.npmrc|\.netrc|\.aws|id_(?:rsa|dsa|ecdsa|ed25519))(?:$|[\s/\\"'])
            | \b(?:sk[-_]|gh[pousr]_|github_pat_|xox[baprs]-|eyJ)[a-z0-9_-]{8,}
            | \b(?:AKIA|ASIA)[A-Z0-9]{16}\b
            | ://[^/\s@]+@
            | \b[a-z0-9_+-]{32,}\b
        "#).expect("valid secret marker pattern")
    });
    SECRET.is_match(text) || text.chars().any(|ch| {
        (ch.is_control() && !ch.is_whitespace())
            || matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    })
}

fn excerpt(text: &str, thinking: bool) -> Option<String> {
    let text = if text.len() <= MAX_DETAIL_INPUT {
        text
    } else if thinking {
        // On a long stream process only the tail, starting after a sentence
        // boundary so a partial word (possibly a credential) cannot leak.
        let start = text.ceil_char_boundary(text.len() - MAX_DETAIL_INPUT);
        let tail = &text[start..];
        let boundary = sentence_ends(tail).next()?;
        &tail[boundary..]
    } else {
        // Keep privacy checks on the whole field rather than a truncated prefix.
        return None;
    };
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() || private_detail(&normalized) {
        return None;
    }
    let (text, tail) = if thinking {
        let mut ends = sentence_ends(&normalized).rev();
        match ends.next() {
            Some(end) => (normalized[ends.next().unwrap_or(0)..end].trim(), false),
            None => (normalized.as_str(), true),
        }
    } else {
        (normalized.as_str(), false)
    };
    Some(if tail {
        match text.char_indices().rev().nth(MAX_DETAIL_CHARS - 1) {
            Some((start, ch)) if start != 0 => {
                format!("…{}", text[start + ch.len_utf8()..].trim_start())
            }
            _ => text.to_owned(),
        }
    } else {
        match text.char_indices().nth(MAX_DETAIL_CHARS) {
            Some(_) => format!(
                "{}…",
                text[..text.char_indices().nth(MAX_DETAIL_CHARS - 1).unwrap().0].trim_end()
            ),
            None => text.to_owned(),
        }
    })
}

fn sentence_ends(text: &str) -> impl DoubleEndedIterator<Item = usize> + '_ {
    text.char_indices().filter_map(|(at, ch)| {
        let end = at + ch.len_utf8();
        (matches!(ch, '。' | '！' | '？')
            || (matches!(ch, '.' | '!' | '?' | '…')
                && text[end..].chars().next().is_none_or(char::is_whitespace)))
        .then_some(end)
    })
}

/// Paces one displayed bubble. Times are monotonic milliseconds supplied by the caller.
#[derive(Debug, Default)]
pub struct BubblePacer {
    current: Option<(Bubble, u64)>,
}

impl BubblePacer {
    /// Returns true only when the new bubble becomes visible. A duplicate never
    /// extends the hold, and a discarded candidate is not queued.
    pub fn offer(&mut self, bubble: Bubble, now_ms: u64) -> bool {
        if let Some((current, since)) = &self.current {
            let age = now_ms.saturating_sub(*since);
            if age < HOLD_BUBBLE_MS
                && (*current == bubble
                    || (age < MIN_BUBBLE_MS && bubble.priority() <= current.priority()))
            {
                return false;
            }
        }
        self.current = Some((bubble, now_ms));
        true
    }

    pub fn visible(&self, now_ms: u64) -> Option<&Bubble> {
        let (bubble, since) = self.current.as_ref()?;
        (now_ms.saturating_sub(*since) < HOLD_BUBBLE_MS).then_some(bubble)
    }

    /// Delay until the visible bubble expires, even when animation is disabled.
    pub fn remaining_ms(&self, now_ms: u64) -> Option<u64> {
        let (_, since) = self.current.as_ref()?;
        let remaining = HOLD_BUBBLE_MS.saturating_sub(now_ms.saturating_sub(*since));
        (remaining > 0).then_some(remaining)
    }

    /// Discard the current bubble when switching tabs or changing privacy level.
    pub fn clear(&mut self) {
        self.current = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundCue {
    Done,
    Waiting,
    Error,
    DragTick,
}

impl SoundCue {
    /// Use agent states, not temporary drag or preview poses. `DragTick` is
    /// requested by the caller on a drag gesture, not on agent transitions.
    pub fn for_transition(previous: PetState, next: PetState) -> Option<Self> {
        match (previous, next) {
            (prev, next) if prev == next => None,
            (PetState::Running, PetState::Idle) => Some(Self::Done),
            (_, PetState::Waiting) => Some(Self::Waiting),
            (_, PetState::Failed) => Some(Self::Error),
            _ => None,
        }
    }
}

/// Global cooldown for all pet cues, with a separate longer cooldown for drag ticks.
#[derive(Debug, Default)]
pub struct SoundLimiter {
    last_cue_ms: Option<u64>,
    last_drag_ms: Option<u64>,
}

impl SoundLimiter {
    /// Pass monotonic milliseconds. Muted/suppressed cues do not start a cooldown.
    pub fn allow(
        &mut self,
        cue: SoundCue,
        now_ms: u64,
        enabled: bool,
        looking_at_tab: bool,
    ) -> bool {
        let too_soon = |last: Option<u64>, interval| {
            last.is_some_and(|since| now_ms.saturating_sub(since) < interval)
        };
        let drag = cue == SoundCue::DragTick;
        if !enabled
            || looking_at_tab
            || too_soon(self.last_cue_ms, SOUND_INTERVAL_MS)
            || (drag && too_soon(self.last_drag_ms, DRAG_INTERVAL_MS))
        {
            return false;
        }
        self.last_cue_ms = Some(now_ms);
        if drag {
            self.last_drag_ms = Some(now_ms);
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundSettings {
    pub enabled: bool,
    pub volume: f32,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            volume: DEFAULT_VOLUME,
        }
    }
}

impl SoundSettings {
    /// Reads the `sound` field. Sound is opt-in, at half volume if unspecified.
    pub fn from_json(value: &Value) -> Self {
        Self {
            enabled: value["enabled"].as_bool().unwrap_or(false),
            volume: value["volume"]
                .as_f64()
                .map(|v| v.clamp(0.0, 1.0) as f32)
                .unwrap_or(DEFAULT_VOLUME),
        }
    }

    /// JSON value for the `sound` field. In-memory values are clamped as well.
    pub fn to_json(self) -> Value {
        let volume = if self.volume.is_nan() {
            DEFAULT_VOLUME
        } else {
            self.volume.clamp(0.0, 1.0)
        };
        json!({"enabled": self.enabled, "volume": volume})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::Transcript;
    use serde_json::json;

    fn tool(name: &str, args: Value) -> Transcript {
        let mut transcript = Transcript::default();
        transcript.apply(&json!({"type": "tool_execution_start", "toolCallId": "a", "toolName": name, "args": args}));
        transcript
    }

    fn select(transcript: &Transcript) -> Option<Bubble> {
        MessageLevel::All.select(BubbleEvent::Transcript(&transcript.items[0]))
    }

    #[test]
    fn selects_and_sanitizes_existing_events() {
        for (name, args, kind, target) in [
            (
                "edit",
                json!({"path": "crates/app/overlay.rs", "oldText": "not displayed"}),
                ToolKind::Edit,
                Some("overlay.rs"),
            ),
            (
                "write",
                json!({"path": r"C:\project\pets.rs"}),
                ToolKind::Write,
                Some("pets.rs"),
            ),
            (
                "read",
                json!({"path": " ./src/voice.rs "}),
                ToolKind::Read,
                Some("voice.rs"),
            ),
            (
                "bash",
                json!({"command": "  cargo\t test  \n echo ignored"}),
                ToolKind::Bash,
                Some("cargo test"),
            ),
            (
                "grep",
                json!({"pattern": "  drag\t left "}),
                ToolKind::Search,
                Some("drag left"),
            ),
            (
                "find",
                json!({"pattern": "*.rs"}),
                ToolKind::Search,
                Some("*.rs"),
            ),
            (
                "ls",
                json!({"path": "crates/app/"}),
                ToolKind::Search,
                Some("app"),
            ),
            (
                "web_search",
                json!({"query": "GPUI"}),
                ToolKind::Web,
                Some("GPUI"),
            ),
            (
                "fetch_content",
                json!({"url": "https://example.com/articles"}),
                ToolKind::Web,
                Some("example.com"),
            ),
            (
                "subagent_run",
                json!({"agent": "writer", "prompt": "not displayed"}),
                ToolKind::Subagent,
                Some("writer"),
            ),
            (
                "gentle_ui",
                json!({"prompt": "not displayed"}),
                ToolKind::Other,
                None,
            ),
            (
                "codemode",
                json!({"code": "not displayed"}),
                ToolKind::Other,
                None,
            ),
            (
                "mem_save",
                json!({"content": "not displayed"}),
                ToolKind::Other,
                None,
            ),
            (
                "read",
                json!({"path": "/project/.ssh/id_rsa"}),
                ToolKind::Read,
                None,
            ),
            (
                "bash",
                json!({"command": "curl -H 'Authorization: Bearer example'"}),
                ToolKind::Bash,
                None,
            ),
            (
                "bash",
                json!({"command": "service --api-key example"}),
                ToolKind::Bash,
                None,
            ),
            (
                "fetch_content",
                json!({"url": "https://user:example@example.com/private"}),
                ToolKind::Web,
                None,
            ),
        ] {
            assert_eq!(
                select(&tool(name, args)),
                Some(Bubble::Tool {
                    kind,
                    target: target.map(str::to_owned)
                }),
                "{name}"
            );
        }

        let mut failed = tool("bash", json!({"command": "cargo test"}));
        failed.apply(&json!({"type":"tool_execution_end", "toolCallId":"a", "isError":true, "result":{"content":[{"type":"text", "text":" build\n failed "}]}}));
        assert_eq!(
            select(&failed),
            Some(Bubble::Failed(Some("build failed".into())))
        );

        let mut assistant = Transcript::default();
        assistant
            .apply(&json!({"type":"message_start", "message":{"role":"assistant", "content":[]}}));
        assistant.apply(&json!({"type":"message_end", "message":{"role":"assistant", "content":[], "stopReason":"error", "errorMessage":"  Provider\t failed  "}}));
        assert_eq!(
            select(&assistant),
            Some(Bubble::Failed(Some("Provider failed".into())))
        );

        let all = MessageLevel::All;
        assert_eq!(
            all.select(BubbleEvent::Phase(" Verification ")),
            Some(Bubble::Phase(Some("Verification".into())))
        );
        assert_eq!(
            all.select(BubbleEvent::Task("Run\ntests")),
            Some(Bubble::Task("Run tests".into()))
        );
        assert_eq!(
            all.select(BubbleEvent::Question("Which one?")),
            Some(Bubble::Question(Some("Which one?".into())))
        );
        assert_eq!(
            all.select(BubbleEvent::Question("Send password = example?")),
            Some(Bubble::Question(None))
        );
        assert_eq!(
            all.select(BubbleEvent::Task(&format!(
                "{} API_KEY=example",
                "é".repeat(75)
            ))),
            None
        );
        assert_eq!(
            all.select(BubbleEvent::Task(&"é".repeat(75))),
            Some(Bubble::Task(format!("{}…", "é".repeat(59))))
        );

        let thinking = |text: &str| {
            let mut transcript = Transcript::default();
            transcript.apply(
                &json!({"type":"message_start", "message":{"role":"assistant", "content":[]}}),
            );
            transcript.apply(&json!({"type":"message_update", "assistantMessageEvent":{"type":"thinking_delta", "contentIndex":0, "delta":text}}));
            select(&transcript)
        };
        assert_eq!(
            thinking("First step. Review src/lib.rs now! Still writing"),
            Some(Bubble::Thinking("Review src/lib.rs now!".into()))
        );
        assert_eq!(
            thinking(&format!("{} tail", "ñ".repeat(75))),
            Some(Bubble::Thinking(format!("…{} tail", "ñ".repeat(54))))
        );
        assert_eq!(thinking("Check API_KEY=example."), None);
    }

    #[test]
    fn private_levels_strip_detail_and_round_trip() {
        for (key, level) in [
            ("all", MessageLevel::All),
            ("states", MessageLevel::StatesOnly),
            ("none", MessageLevel::None),
        ] {
            assert_eq!(MessageLevel::from_json(&json!(key)), level);
            assert_eq!(level.to_json(), json!(key));
        }
        for value in [Value::Null, json!("unknown"), json!(true)] {
            assert_eq!(MessageLevel::from_json(&value), MessageLevel::StatesOnly);
        }
        let failed = Item::Assistant {
            blocks: vec![],
            streaming: false,
            error: Some("Private file".into()),
        };
        let thinking = Item::Assistant {
            blocks: vec![crate::transcript::Block::Thinking(
                "Private thought.".into(),
            )],
            streaming: true,
            error: None,
        };
        let running = tool("bash", json!({"command": "cargo test"}));
        for (event, expected) in [
            (BubbleEvent::Transcript(&failed), Some(Bubble::Failed(None))),
            (
                BubbleEvent::Phase("Private phase"),
                Some(Bubble::Phase(None)),
            ),
            (
                BubbleEvent::Question("Private question"),
                Some(Bubble::Question(None)),
            ),
            (BubbleEvent::Task("Private task"), None),
            (BubbleEvent::Transcript(&running.items[0]), None),
            (BubbleEvent::Transcript(&thinking), None),
        ] {
            assert_eq!(MessageLevel::StatesOnly.select(event), expected);
        }
        assert_eq!(
            MessageLevel::None.select(BubbleEvent::Transcript(&failed)),
            None
        );
        assert_eq!(
            MessageLevel::None.select(BubbleEvent::Question("Which one?")),
            None
        );
    }

    #[test]
    fn waiting_elsewhere_names_the_place_only_at_the_full_level() {
        assert_eq!(
            MessageLevel::All.select(BubbleEvent::WaitingElsewhere("osdy-code")),
            Some(Bubble::WaitingElsewhere(Some("osdy-code".into())))
        );
        assert_eq!(
            MessageLevel::StatesOnly.select(BubbleEvent::WaitingElsewhere("osdy-code")),
            Some(Bubble::WaitingElsewhere(None))
        );
        assert_eq!(
            MessageLevel::None.select(BubbleEvent::WaitingElsewhere("osdy-code")),
            None
        );
        assert_eq!(
            MessageLevel::All.select(BubbleEvent::WaitingElsewhere("")),
            Some(Bubble::WaitingElsewhere(None))
        );
    }

    #[test]
    fn paces_by_age_priority_and_renderable_identity() {
        let mut p = BubblePacer::default();
        let thinking = Bubble::Thinking("A thought.".into());
        let tool = Bubble::Tool {
            kind: ToolKind::Read,
            target: Some("a.rs".into()),
        };
        let phase = Bubble::Phase(None);
        let question = Bubble::Question(None);
        let failed = Bubble::Failed(None);
        assert!(p.offer(thinking.clone(), 100));
        assert!(p.offer(tool, 200));
        assert!(p.offer(phase.clone(), 300));
        assert!(!p.offer(Bubble::Task("Another task".into()), 301));
        assert!(p.offer(question.clone(), 400));
        assert!(!p.offer(failed.clone(), 1599));
        assert_eq!(p.visible(1599), Some(&question));
        assert!(p.offer(thinking.clone(), 1600));
        assert!(p.offer(failed.clone(), 1601));
        assert!(!p.offer(failed.clone(), 5100));
        assert_eq!(p.visible(5100), Some(&failed));
        assert_eq!(p.visible(5101), None);
        assert!(p.offer(failed, 5101));
        p.clear();
        assert_eq!(p.visible(5101), None);
    }

    #[test]
    fn sounds_follow_transitions_and_respect_rate_and_attention() {
        use PetState::*;
        use SoundCue::*;
        for (previous, next, cue) in [
            (Running, Idle, Some(Done)),
            (Running, PetState::Waiting, Some(SoundCue::Waiting)),
            (Idle, Failed, Some(Error)),
            (PetState::Waiting, PetState::Waiting, None),
            (Failed, Idle, None),
            (Idle, Running, None),
            (RunningLeft, Idle, None),
        ] {
            assert_eq!(SoundCue::for_transition(previous, next), cue);
        }
        let mut limiter = SoundLimiter::default();
        assert!(!limiter.allow(Error, 0, false, false));
        assert!(!limiter.allow(SoundCue::Waiting, 1, true, true));
        assert!(limiter.allow(Done, 2, true, false));
        assert!(!limiter.allow(Error, 4001, true, false));
        assert!(limiter.allow(DragTick, 4002, true, false));
        assert!(!limiter.allow(Error, 8001, true, false));
        assert!(limiter.allow(Error, 8002, true, false));
        assert!(!limiter.allow(DragTick, 16001, true, false));
        assert!(limiter.allow(DragTick, 16002, true, false));

        let defaults = SoundSettings::from_json(&Value::Null);
        assert_eq!(
            defaults,
            SoundSettings {
                enabled: false,
                volume: 0.5
            }
        );
        assert_eq!(defaults.to_json(), json!({"enabled": false, "volume": 0.5}));
        for (input, volume) in [(-0.5, 0.0), (0.25, 0.25), (1.5, 1.0)] {
            let settings = SoundSettings::from_json(&json!({"enabled": true, "volume": input}));
            assert_eq!(
                settings,
                SoundSettings {
                    enabled: true,
                    volume
                }
            );
            assert_eq!(
                settings.to_json(),
                json!({"enabled": true, "volume": volume})
            );
        }
        assert_eq!(
            SoundSettings {
                enabled: true,
                volume: 2.0
            }
            .to_json(),
            json!({"enabled": true, "volume": 1.0})
        );
        assert_eq!(
            SoundSettings {
                enabled: false,
                volume: f32::NAN
            }
            .to_json(),
            defaults.to_json()
        );
    }
}
