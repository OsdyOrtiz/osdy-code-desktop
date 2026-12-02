//! Petal-colored action sprites on the agent's existing live overlay.

use std::time::Instant;

use gentle_core::paw::{self, ActionKind, Pixel};
use gpui_kit::*;

use crate::shared::{kisses, ui};

/// A still action sprite: no frame requests from the status line or slot placeholder.
pub(crate) fn still(side: Rems, kind: ActionKind) -> Div {
    let color = ui::petal();
    div().size(side).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let dot = f32::from(bounds.size.width) / kind.sprite()[0].len() as f32;
                kisses::paint_sprite(window, kind.sprite(), bounds.center(), dot, color, color);
            },
        )
        .size_full(),
    )
}

/// The same session keeps its cycle across transcript row changes. A new
/// kind (or turn) starts at the paw rather than inheriting the old phase.
pub(crate) fn live(side: Rems, kind: ActionKind, owner: EntityId, turn: Option<Instant>) -> Div {
    let color = ui::petal();
    div().size(side).flex_none().child(
        canvas(
            move |_, window, cx| {
                if cx.reduce_motion() {
                    return None;
                }
                let now = ui::live_clock();
                let key = ElementId::Name(format!("action-paw-{owner:?}").into());
                let state = window.use_keyed_state(key, cx, |_, _| (kind, turn, now));
                let elapsed = state.update(cx, |(last, last_turn, since), _| {
                    if *last != kind || *last_turn != turn {
                        (*last, *last_turn, *since) = (kind, turn, now);
                    }
                    now - *since
                });
                ui::request_slow_frame(window, cx);
                Some(elapsed % 2.6)
            },
            move |bounds, phase, window, _| {
                let dot = f32::from(bounds.size.width) / kind.sprite()[0].len() as f32;
                let Some(phase) = phase else {
                    kisses::paint_sprite(window, kind.sprite(), bounds.center(), dot, color, color);
                    return;
                };
                // 400 ms to rearrange, then a full beat for the action's own
                // motion, 400 ms back and a short rest as the original paw.
                let progress = (phase / 0.4).min((2.2 - phase) / 0.4);
                let hold = ((phase - 0.4) / 1.4).clamp(0., 1.);
                let center = bounds.center();
                let origin = center - point(px(dot * 4.5), px(dot * 4.));
                let side = size(px(dot * 0.9), px(dot * 0.9));
                for pixel in paw::morph(kind.sprite(), progress) {
                    let pixel = action_motion(kind, pixel, hold);
                    let at = origin + point(px(dot * pixel.x), px(dot * pixel.y));
                    window.paint_quad(fill(Bounds::new(at, side), color.opacity(pixel.alpha)));
                }
            },
        )
        .size_full(),
    )
}

fn action_motion(kind: ActionKind, mut pixel: Pixel, hold: f32) -> Pixel {
    if hold == 0. || hold == 1. {
        return pixel;
    }
    let wave = (hold * std::f32::consts::TAU).sin();
    let beat = (hold * std::f32::consts::PI).sin().powi(2);
    let Pixel { x, y, .. } = pixel;
    match kind {
        ActionKind::Thinking => pixel.alpha *= 1. - 0.4 * beat,
        ActionKind::Read if (3. ..=4.).contains(&y) && (3. ..=5.).contains(&x) => {
            pixel.x += 0.7 * wave;
        }
        ActionKind::Edit => pixel.x += 0.5 * wave * (7. - y) / 7.,
        ActionKind::Command
            if y == 5. && (4. ..=6.).contains(&x) && (0.35..0.65).contains(&hold) =>
        {
            pixel.alpha = 0.;
        }
        ActionKind::Search => pixel.x += 0.75 * wave,
        ActionKind::Web if (2. ..=6.).contains(&x) && (1. ..=6.).contains(&y) => {
            pixel.alpha *= 1. - 0.55 * (1. - (x - hold * 9.).abs() / 2.).max(0.);
        }
        ActionKind::Subagent => {
            // One print after the other, like two small footsteps.
            let weight = if x < 4. { wave } else { -wave };
            pixel.alpha *= 1. - 0.65 * weight.max(0.);
        }
        ActionKind::Other => pixel.alpha *= 1. - 0.25 * beat,
        _ => {}
    }
    pixel
}
