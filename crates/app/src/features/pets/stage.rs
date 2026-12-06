//! An independent, live pose preview; it never writes the companion's turn.

use std::time::{Duration, Instant};

use gentle_core::pets::{PetSize, PetState, frame_at};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{PetOverlay, overlay::sprite_size, voice};
use crate::shared::{i18n::t, ui};

const POSES: [(PetState, &str); 6] = [
    (PetState::Idle, "idle"),
    (PetState::Running, "running"),
    (PetState::Jumping, "background"),
    (PetState::Waiting, "waiting"),
    (PetState::Failed, "failed"),
    (PetState::Review, "review"),
];

fn pose_label(pose: PetState) -> &'static str {
    match pose {
        PetState::Idle => t("At rest"),
        PetState::Running | PetState::RunningRight | PetState::RunningLeft => t("Working"),
        PetState::Jumping => t("Working in the background"),
        PetState::Waiting => t("Waiting for you"),
        PetState::Failed => t("With an error"),
        PetState::Review => t("Reviewing"),
    }
}

pub(super) struct Stage {
    companion: Entity<PetOverlay>,
    preview: Option<PetState>,
    shown: Option<PetState>,
    max_well_height: Option<Pixels>,
    since: Instant,
    _tick: Task<()>,
    _changes: Vec<Subscription>,
}

impl Stage {
    pub(super) fn new(companion: Entity<PetOverlay>, cx: &mut Context<Self>) -> Self {
        let _changes = vec![
            cx.observe_global::<super::Pets>(|_, cx| cx.notify()),
            cx.observe(&companion, |this, companion, cx| {
                if this.preview.is_none()
                    && this
                        .shown
                        .is_some_and(|shown| shown != companion.read(cx).agent_state(cx))
                {
                    cx.notify();
                }
            }),
        ];
        Self {
            companion,
            preview: None,
            shown: None,
            max_well_height: None,
            since: Instant::now(),
            _tick: Task::ready(()),
            _changes,
        }
    }

    pub(super) fn clear_height_limit(&mut self, cx: &mut Context<Self>) {
        if self.max_well_height.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn measure_pane(stage: Entity<Self>) -> impl IntoElement {
        canvas(
            move |bounds, window, cx| {
                // Budget only the artwork well; headings and pose controls
                // keep their natural height above the scrolling inspector.
                let limit = Some(bounds.size.height * 0.25);
                if stage.read(cx).max_well_height != limit {
                    window.defer(cx, move |_, cx| {
                        stage.update(cx, |stage, cx| {
                            stage.max_well_height = limit;
                            cx.notify();
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

impl Render for Stage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = super::settings(cx);
        let messages = settings.messages;
        let has_pet = settings.pick(super::packages(cx)).is_some();
        // Fit the largest pose to the preview first so every slider step can
        // still change the artwork size in a shorter or narrower window.
        let viewport = window.viewport_size();
        let rem = window.rem_size();
        let bubble_height = rems(3.).to_pixels(rem);
        let padding = rems(1.).to_pixels(rem);
        let max_size = PetSize::from_percent(PetSize::MAX_PERCENT.into());
        let fraction = super::size(cx).scale() / max_size.scale();
        let largest = sprite_size(max_size.scale() * 1.65 * f32::from(rem) / 16.);
        let ratio = largest.width / largest.height;
        let well_height = self.max_well_height.unwrap_or(viewport.height * 0.4);
        let artwork_height = (well_height - bubble_height - padding).max(px(1.));
        let artwork_width = largest.width.min(artwork_height * ratio) * fraction;
        let reduce_motion = cx.reduce_motion();
        let pose = self
            .preview
            .unwrap_or_else(|| self.companion.read(cx).agent_state(cx));
        if self.shown != Some(pose) {
            self.since = Instant::now();
        }
        self.shown = has_pet.then_some(pose);
        let (cell, delay) = frame_at(pose, self.since.elapsed().as_millis() as u64, reduce_motion);
        let image = super::preview_sheet(cx).and_then(|sheet| sheet.cell(cell));
        self._tick = match (delay, image.is_some()) {
            (Some(ms), true) => cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms.max(1)))
                    .await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }),
            _ => Task::ready(()),
        };
        let pose_button = |id: &'static str, label, preview| {
            Button::new(SharedString::from(format!("pets-pose-{id}")))
                .debug_selector(move || format!("pets-pose-{id}"))
                .small()
                .ghost()
                .selected(self.preview == preview)
                .label(label)
                .disabled(!has_pet)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.preview = preview;
                    this.since = Instant::now();
                    cx.notify();
                }))
        };
        v_flex()
            .gap_2()
            .child(
                ui::well_box()
                    .debug_selector(|| "pets-stage-well".into())
                    .border_0()
                    .relative()
                    .min_h(rems(18.).to_pixels(rem).min(well_height))
                    .py_2()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .absolute()
                            .top_3()
                            .left_3()
                            .child(stage_note(t("Preview"))),
                    )
                    .map(|stage| match image {
                        Some(image) => stage
                            .child(
                                div()
                                    .w_full()
                                    .h(bubble_height)
                                    .px_3()
                                    .flex()
                                    .justify_center()
                                    .children(
                                        voice::sample(pose, messages)
                                            .map(|text| voice::card(text).max_w_full()),
                                    ),
                            )
                            .child(
                                div()
                                    .relative()
                                    .w(artwork_width)
                                    .max_w(relative(fraction))
                                    .aspect_ratio(ratio)
                                    .child(
                                        img(ImageSource::Render(image))
                                            .debug_selector(|| "pets-stage-artwork".into())
                                            .absolute()
                                            .inset_0()
                                            .size_full()
                                            .object_fit(ObjectFit::Contain),
                                    ),
                            ),
                        None => {
                            let status = if has_pet {
                                t("Loading preview…")
                            } else {
                                t("Choose a companion to preview its poses.")
                            };
                            stage.child(stage_note(status).debug_selector(move || status.into()))
                        }
                    }),
            )
            .when(has_pet, |stage| {
                let id = POSES
                    .iter()
                    .find(|(state, _)| *state == pose)
                    .map_or("running", |(_, id)| *id);
                let mode = if self.preview.is_some() {
                    t("Pose preview")
                } else {
                    t("Follow the agent")
                };
                let status = if reduce_motion {
                    format!("{mode} · {}", t("Still resting pose"))
                } else {
                    format!("{mode} · {}", pose_label(pose))
                };
                stage.child(
                    stage_note(status).debug_selector(move || format!("pets-stage-pose-{id}")),
                )
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(pose_button("auto", t("Follow the agent"), None))
                    .children(
                        POSES.map(|(pose, id)| pose_button(id, pose_label(pose), Some(pose))),
                    ),
            )
            .child(stage_note(t("Trying a pose only changes this preview.")))
    }
}

fn stage_note(label: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(ui::muted()).child(label.into())
}
