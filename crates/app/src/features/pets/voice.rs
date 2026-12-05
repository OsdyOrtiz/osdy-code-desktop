//! Localized presentation and the shared playback gate for pet voice.

use std::time::Instant;

use gentle_core::pet_voice::{Bubble, MessageLevel, SoundCue, SoundLimiter, ToolKind};
use gentle_core::pets::PetState;
use gpui_kit::{App, Div, Global, Styled};

use crate::{
    features::alerts,
    shared::{i18n::t, ui},
};

pub(super) fn text(bubble: &Bubble) -> String {
    let fill = |template, value: &str| t(template).replace("{detail}", value);
    match bubble {
        Bubble::Tool { kind, target } => {
            let (template, generic) = match kind {
                ToolKind::Edit => ("Editing {detail}", "Editing a file"),
                ToolKind::Write => ("Writing {detail}", "Writing a file"),
                ToolKind::Read => ("Reading {detail}", "Reading a file"),
                ToolKind::Bash => ("Running {detail}", "Running a command"),
                ToolKind::Search => ("Searching \"{detail}\"", "Searching…"),
                ToolKind::Web => ("Looking up {detail}", "Looking something up"),
                ToolKind::Subagent => ("Asking {detail}", "Asking a helper"),
                ToolKind::Other => ("Using a tool", "Using a tool"),
            };
            target
                .as_deref()
                .map_or_else(|| t(generic).into(), |detail| fill(template, detail))
        }
        Bubble::Failed(Some(detail)) => fill("Something failed: {detail}", detail),
        Bubble::Failed(None) => t("Something failed").into(),
        Bubble::Question(Some(title)) => fill("Waiting for you: {detail}", title),
        Bubble::Question(None) => t("Waiting for you").into(),
        Bubble::WaitingElsewhere(Some(place)) => fill("Waiting for you in {detail}", place),
        Bubble::WaitingElsewhere(None) => t("An agent is waiting for you").into(),
        Bubble::Phase(Some(label)) | Bubble::Task(label) | Bubble::Thinking(label) => label.clone(),
        Bubble::Phase(None) => t("Working…").into(),
    }
}

pub(super) fn card(text: String) -> Div {
    use gpui_kit::{InteractiveElement as _, ParentElement as _};

    ui::card()
        .border_0()
        .bg(ui::popover_bg())
        .rounded_lg()
        .px_2()
        .py_1()
        .justify_center()
        .overflow_hidden()
        .text_color(ui::fg())
        .text_xs()
        .child(
            gpui_kit::div()
                .line_clamp(2)
                .debug_selector({
                    let text = text.clone();
                    move || format!("pet-bubble:{text}")
                })
                .child(text),
        )
}

pub(super) fn sample(pose: PetState, level: MessageLevel) -> Option<String> {
    if level == MessageLevel::None {
        return None;
    }
    Some(match pose {
        PetState::Running if level == MessageLevel::All => text(&Bubble::Tool {
            kind: ToolKind::Edit,
            target: Some("overlay.rs".into()),
        }),
        PetState::Running => text(&Bubble::Phase(None)),
        PetState::Waiting => text(&Bubble::Question(None)),
        PetState::Failed => text(&Bubble::Failed(None)),
        PetState::Review => t("Reviewing…").into(),
        _ => return None,
    })
}

struct SoundGate {
    start: Instant,
    limiter: SoundLimiter,
}

impl Global for SoundGate {}

pub(super) fn play(cue: SoundCue, enabled: bool, looking_at_tab: bool, cx: &mut App) {
    let tone = match cue {
        SoundCue::Done => "builtin:success",
        SoundCue::Waiting => "builtin:attention",
        SoundCue::Error => "builtin:error",
        SoundCue::DragTick => return,
    };
    if cx.try_global::<SoundGate>().is_none() {
        cx.set_global(SoundGate {
            start: Instant::now(),
            limiter: SoundLimiter::default(),
        });
    }
    let gate = cx.global_mut::<SoundGate>();
    if gate.limiter.allow(
        cue,
        gate.start.elapsed().as_millis() as u64,
        enabled,
        looking_at_tab,
    ) {
        alerts::play_pet_tone(tone, cx);
    }
}
