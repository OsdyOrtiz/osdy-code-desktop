//! The opening over the saved connections: one of three, in turns. It is only
//! painted: the list under it takes every click and key from the first frame.

use std::path::Path;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::store;
use super::view::DatabaseView;
use crate::shared::banner::intro::Intro;
use crate::shared::ui;

/// The order they take turns in, by the name each is saved under.
const TURNS: [(&str, Intro); 3] = [
    ("query", Intro::Query),
    ("cylinder", Intro::Cylinder),
    ("join", Intro::Join),
];

/// Under this width of the panel, in px at 100 %, it takes less room.
const NARROW: f32 = 736.;

/// The one after `last`; the first after none or one that isn't known.
fn after(last: Option<&str>) -> (&'static str, Intro) {
    let last = TURNS.iter().position(|(name, _)| Some(*name) == last);
    TURNS[last.map_or(0, |at| (at + 1) % TURNS.len())]
}

/// The turn of the list while it stays on screen.
struct Opening {
    name: &'static str,
    intro: Intro,
    started: Instant,
}

/// The opening on screen, dead once there is none: connecting to or editing a
/// connection may go on with the list in another server's view.
struct Shown(Weak<Opening>);

impl Global for Shown {}

impl Opening {
    fn shown_or_next(file: Option<&Path>, cx: &mut App) -> Rc<Self> {
        let shown = cx.try_global::<Shown>().and_then(|shown| shown.0.upgrade());
        shown.unwrap_or_else(|| {
            let last = file.and_then(store::last_intro);
            let (name, intro) = after(last.as_deref());
            // One that can't be saved is only shown again.
            if let Some(file) = file {
                let _ = store::keep_intro(file, name);
            }
            let started = Instant::now();
            let next = Rc::new(Self {
                name,
                intro,
                started,
            });
            cx.set_global(Shown(Rc::downgrade(&next)));
            next
        })
    }
}

impl DatabaseView {
    /// To be called on every draw of the list, whatever else it shows: GPUI
    /// keeps the opening from one draw to the next, and lets go of it once a
    /// frame goes by without the list. The next time there is another.
    pub(super) fn render_intro(&self, window: &mut Window, cx: &mut App) -> Option<Div> {
        let config = self.banner;
        if !config.show_rose && !config.show_text_logo {
            return None;
        }
        // Not measured before the first layout: the room it takes then is a
        // wide panel's.
        let measured = self.width < f32::MAX;
        let scale = window.rem_size() / px(16.);
        let width = if measured { self.width * scale } else { 2000. };
        let opening = window.use_keyed_state("database-intro", cx, |_, cx| {
            Opening::shown_or_next(self.connections.file.as_deref().ok(), cx)
        });
        // The form takes the room.
        if self.connections.form.is_some() {
            return None;
        }
        let &Opening {
            name,
            intro,
            started,
        } = &**opening.read(cx);
        let (w, h) = intro.size(config, width);
        let elapsed = started.elapsed();
        let narrow = self.width < NARROW;
        Some(
            div()
                .debug_selector(move || format!("database-intro-{name}"))
                .relative()
                .w_full()
                .flex()
                .justify_center()
                .pt(rems(if narrow { 2. } else { 3.5 }))
                .pb(rems(if narrow { 1.5 } else { 2.5 }))
                .child(div().flex_none().w(px(w)).h(px(h)).when(measured, |slot| {
                    slot.child(intro.render(config, width, elapsed.as_secs_f32()))
                }))
                .child(frames(elapsed)),
        )
    }
}

/// Asks for the next frame: each one while the opening plays, then the slower
/// ones of every live indicator. None with reduced motion, or scrolled away.
fn frames(elapsed: Duration) -> impl IntoElement {
    /// The opening has settled into its idle by then.
    const SETTLED: Duration = Duration::from_secs(4);
    canvas(
        move |bounds, window, cx| {
            if !bounds.intersects(&window.content_mask().bounds) {
                return;
            }
            if elapsed >= SETTLED {
                ui::request_slow_frame(window, cx);
            } else if !cx.reduce_motion() {
                ui::request_animation_frame(window);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::{TURNS, after};

    #[test]
    fn they_take_turns_and_start_over_from_an_unknown_one() {
        for (last, next) in [
            (None, "query"),
            (Some("query"), "cylinder"),
            (Some("cylinder"), "join"),
            (Some("join"), "query"),
            (Some("orbit"), "query"),
        ] {
            assert_eq!(after(last).0, next, "{last:?}");
        }
        assert_eq!(after(None).1, TURNS[0].1);
    }
}
