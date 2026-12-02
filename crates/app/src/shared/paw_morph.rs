//! Theme-colored action sprites on the agent's existing live overlay.

use std::time::Instant;

use gentle_core::paw::{self, ActionKind, Pixel};
use gpui_kit::*;

use crate::shared::{kisses, ui};

fn sprite_color(kind: ActionKind) -> Hsla {
    match kind {
        ActionKind::Thinking => ui::petal(),
        ActionKind::Read => ui::info(),
        ActionKind::Edit => ui::warning(),
        ActionKind::Command => ui::success(),
        ActionKind::Search => ui::purple(),
        ActionKind::Web => ui::teal(),
        ActionKind::Subagent => ui::danger(),
        ActionKind::Other => ui::muted(),
    }
}

fn animation_phase(kind: ActionKind, elapsed: f32) -> f32 {
    // A short tool may have only one frame. Show its shape first, then
    // cycle back through the paw. Thinking still starts from the paw.
    let start = if kind == ActionKind::Thinking {
        0.
    } else {
        0.4
    };
    (start + elapsed) % 2.6
}

fn morph_color(paw: Hsla, sprite: Hsla, progress: f32) -> Hsla {
    if progress <= 0. {
        return paw;
    }
    if progress >= 1. || paw == sprite {
        return sprite;
    }
    let t = progress * progress * (3. - 2. * progress);
    let (a, b) = (Rgba::from(paw), Rgba::from(sprite));
    let lerp = |x, y| x + (y - x) * t;
    Rgba {
        r: lerp(a.r, b.r),
        g: lerp(a.g, b.g),
        b: lerp(a.b, b.b),
        a: lerp(a.a, b.a),
    }
    .into()
}

/// A still action sprite: no frame requests from the status line or slot placeholder.
pub(crate) fn still(side: Rems, kind: ActionKind) -> Div {
    let color = sprite_color(kind);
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
/// kind (or turn) starts a fresh cycle rather than inheriting the old phase.
pub(crate) fn live(side: Rems, kind: ActionKind, owner: EntityId, turn: Option<Instant>) -> Div {
    let color = sprite_color(kind);
    let paw_color = sprite_color(ActionKind::Other);
    div()
        .size(side)
        .flex_none()
        .debug_selector(move || format!("live-action-sprite:{kind:?}"))
        .child(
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
                    Some(animation_phase(kind, elapsed))
                },
                move |bounds, phase, window, _| {
                    let dot = f32::from(bounds.size.width) / kind.sprite()[0].len() as f32;
                    let Some(phase) = phase else {
                        kisses::paint_sprite(
                            window,
                            kind.sprite(),
                            bounds.center(),
                            dot,
                            color,
                            color,
                        );
                        return;
                    };
                    // 400 ms to rearrange, then a full beat for the action's own
                    // motion, 400 ms back and a short rest as the original paw.
                    let progress = (phase / 0.4).min((2.2 - phase) / 0.4);
                    let color = morph_color(paw_color, color, progress);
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
        ActionKind::Thinking | ActionKind::Other => pixel.y -= 0.3 * beat,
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
            pixel.x += 0.35 * wave;
        }
        ActionKind::Subagent => {
            // One print after the other, like two small footsteps.
            let weight = if x < 4. { wave } else { -wave };
            pixel.y -= 0.4 * weight.max(0.);
        }
        _ => {}
    }
    pixel
}

#[cfg(test)]
mod tests {
    use super::{ActionKind, action_motion, animation_phase, morph_color, paw, sprite_color, ui};

    #[test]
    fn every_action_sprite_uses_its_theme_color() {
        use ActionKind::*;
        for (kind, expected) in [
            (Thinking, ui::petal()),
            (Read, ui::info()),
            (Edit, ui::warning()),
            (Command, ui::success()),
            (Search, ui::purple()),
            (Web, ui::teal()),
            (Subagent, ui::danger()),
            (Other, ui::muted()),
        ] {
            assert_eq!(sprite_color(kind), expected, "{kind:?}");
        }
    }

    #[test]
    fn even_the_first_tool_frame_is_in_the_action_hold() {
        for kind in [
            ActionKind::Read,
            ActionKind::Edit,
            ActionKind::Command,
            ActionKind::Search,
            ActionKind::Web,
            ActionKind::Subagent,
        ] {
            let phase = animation_phase(kind, 0.);
            assert!((0.4..=1.8).contains(&phase), "{kind:?}: {phase}");
            assert!((2.2..2.6).contains(&animation_phase(kind, 2.)), "{kind:?}");
        }
        assert_eq!(animation_phase(ActionKind::Thinking, 0.), 0.);
    }

    #[test]
    fn the_morph_blends_between_neutral_paw_and_action_ink() {
        let neutral = sprite_color(ActionKind::Other);
        let brain = sprite_color(ActionKind::Thinking);
        assert_eq!(morph_color(neutral, brain, -0.5), neutral);
        assert_eq!(morph_color(neutral, brain, 1.5), brain);
        let halfway = morph_color(neutral, brain, 0.5);
        assert_ne!(halfway, neutral);
        assert_ne!(halfway, brain);
        assert_eq!(halfway.a, brain.a);
        assert_eq!(morph_color(neutral, neutral, 0.5), neutral);
    }

    #[test]
    fn the_brain_animates_without_dimming() {
        let pixel = paw::pixels(ActionKind::Thinking.sprite()).next().unwrap();
        for hold in [0., 0.25, 0.5, 0.75, 1.] {
            assert_eq!(action_motion(ActionKind::Thinking, pixel, hold).alpha, 1.);
        }
        assert_ne!(action_motion(ActionKind::Thinking, pixel, 0.5), pixel);
    }
}
