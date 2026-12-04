//! One popup per app, following the visible agent of the most recently active workspace.

use std::time::Duration;

use gentle_core::pets::{PetSize, PetState, desktop_origin, desktop_size_update, drag_state};
use gpui_kit::*;

use super::{
    PetOverlay,
    overlay::{BUBBLE_GAP, BUBBLE_HEIGHT, BUBBLE_WIDTH, sprite_size},
};
use crate::{features::session::SessionView, platform::pet_window};

#[derive(Default)]
struct Desktop {
    window: Option<WindowHandle<PetOverlay>>,
    // Most recently active workspace last, retaining no sessions on their behalf.
    sources: Vec<Source>,
}

struct Source {
    window: WindowId,
    session: Option<WeakEntity<SessionView>>,
    active: bool,
}

impl Source {
    fn session_id(&self) -> Option<EntityId> {
        self.session
            .as_ref()
            .map(|session| AnyWeakEntity::entity_id(session))
    }
}

/// None while the popup has not yet caught up to the visible agent.
pub(super) fn source_active(session: Option<EntityId>, cx: &App) -> Option<bool> {
    let source = cx.try_global::<Desktop>()?.sources.last()?;
    (session.is_some() && source.session_id() == session).then_some(source.active)
}

impl Global for Desktop {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Desktop::default());
    cx.observe_global::<super::Pets>(|cx| cx.defer(sync))
        .detach();
}

pub fn follow(session: Option<&Entity<SessionView>>, window: &Window, cx: &mut App) {
    let Some(desktop) = cx.try_global::<Desktop>() else {
        return;
    };
    let id = window.window_handle().window_id();
    let active = window.is_window_active();
    let session_id = session.map(Entity::entity_id);
    let index = desktop
        .sources
        .iter()
        .position(|source| source.window == id);
    if let Some(index) = index {
        let source = &desktop.sources[index];
        if source.session_id() == session_id
            && source.active == active
            && (!active || index + 1 == desktop.sources.len())
        {
            return;
        }
    }
    cx.update_global::<Desktop, _>(|desktop, _| {
        if active {
            for other in &mut desktop.sources {
                other.active = false;
            }
        }
        let source = Source {
            window: id,
            session: session.map(Entity::downgrade),
            active,
        };
        match index {
            Some(index) if active => {
                desktop.sources.remove(index);
                desktop.sources.push(source);
            }
            Some(index) => desktop.sources[index] = source,
            None if active => desktop.sources.push(source),
            None => desktop.sources.insert(0, source),
        }
    });
    cx.defer(sync);
}

pub fn window_closed(id: WindowId, cx: &mut App) {
    let Some(desktop) = cx.try_global::<Desktop>() else {
        return;
    };
    if desktop.sources.iter().any(|source| source.window == id) {
        cx.update_global::<Desktop, _>(|desktop, _| {
            desktop.sources.retain(|source| source.window != id)
        });
        cx.defer(sync);
    }
}

pub fn is_window(window: AnyWindowHandle, cx: &App) -> bool {
    cx.try_global::<Desktop>()
        .and_then(|desktop| desktop.window)
        .is_some_and(|pet| AnyWindowHandle::from(pet) == window)
}

pub fn close(cx: &mut App) {
    if let Some(handle) = cx.update_global::<Desktop, _>(|desktop, _| desktop.window.take()) {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

fn sync(cx: &mut App) {
    let desktop = cx.global::<Desktop>();
    let source = desktop.sources.last();
    if source.is_none() || !super::desktop_placement(cx) || super::sheet(cx).is_none() {
        close(cx);
        return;
    }
    let session = source.and_then(|source| source.session.as_ref()?.upgrade());
    let active = source.is_some_and(|source| source.active);
    if let Some(handle) = desktop.window {
        if handle
            .update(cx, |pet, _, cx| pet.follow(session.clone(), active, cx))
            .is_ok()
        {
            return;
        }
        cx.update_global::<Desktop, _>(|desktop, _| desktop.window = None);
    }
    let size = dimensions(super::size(cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(size, cx)),
        kind: WindowKind::PopUp,
        titlebar: None,
        focus: false,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..WindowOptions::default()
    };
    match cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let mut pet = PetOverlay::desktop(window, cx);
            pet.follow(session, active, cx);
            pet
        })
    }) {
        Ok(handle) => cx.update_global::<Desktop, _>(|desktop, _| desktop.window = Some(handle)),
        Err(err) => eprintln!("gentle-shell-gpui: could not open the desktop pet: {err}"),
    }
}

fn dimensions(pet: PetSize) -> Size<Pixels> {
    let sprite = sprite_size(pet.scale());
    // Round the outer extent up, not the artwork or its hitbox.
    size(
        sprite.width.max(BUBBLE_WIDTH).ceil(),
        (sprite.height + BUBBLE_HEIGHT + BUBBLE_GAP).ceil(),
    )
}

fn fit(window: &Window, cx: &App, position: Option<Point<Pixels>>, size: PetSize) {
    let size = dimensions(size);
    if let Some((x, y)) = desktop_origin(
        position.map(|point| (point.x.into(), point.y.into())),
        (size.width.into(), size.height.into()),
        &pet_window::areas(cx),
    ) {
        pet_window::move_to(window, point(px(x), px(y)));
    }
}

fn sync_size(window: &Window, sample: &pet_window::Sample, pet: PetSize, cx: &App) -> bool {
    let logical = dimensions(pet);
    if let Some((width, height)) = desktop_size_update(
        (
            sample.frame.size.width.into(),
            sample.frame.size.height.into(),
        ),
        (logical.width.into(), logical.height.into()),
        sample.screen_scale,
    ) {
        pet_window::resize(window, size(px(width), px(height)), cx);
        true
    } else {
        false
    }
}

pub(super) struct Sprite {
    _poll: Task<()>,
    size: PetSize,
    drag: Option<Drag>,
    bubble: Option<Bounds<Pixels>>,
    #[cfg(target_os = "macos")]
    backing_scale: Option<f32>,
}

struct Drag {
    grab: Point<Pixels>,
    cursor: Point<Pixels>,
    state: PetState,
}

impl Sprite {
    pub(super) fn new(window: &Window, cx: &mut Context<PetOverlay>) -> Self {
        let settings = super::settings(cx);
        let size = super::size(cx);
        if !pet_window::initialize(window) {
            // The headless GPUI test backend has no native handle.
            return Self {
                _poll: Task::ready(()),
                size,
                drag: None,
                bubble: None,
                #[cfg(target_os = "macos")]
                backing_scale: None,
            };
        }
        fit(
            window,
            cx,
            settings.desktop_position.map(|(x, y)| point(px(x), px(y))),
            size,
        );
        if let Some(sample) = pet_window::sample(window) {
            sync_size(window, &sample, size, cx);
        }
        let poll = cx.spawn_in(window, async move |pet, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if !matches!(
                    cx.update(|window, cx| {
                        pet.update(cx, |pet, cx| pet.poll_desktop(window, cx))
                    }),
                    Ok(Ok(()))
                ) {
                    break;
                }
            }
        });
        Self {
            _poll: poll,
            size,
            drag: None,
            bubble: None,
            #[cfg(target_os = "macos")]
            backing_scale: None,
        }
    }

    pub(super) fn viewport(&self) -> Size<Pixels> {
        dimensions(self.size)
    }

    pub(super) fn bounds(&self) -> Bounds<Pixels> {
        let viewport = self.viewport();
        let sprite = sprite_size(self.size.scale());
        Bounds::new(
            point(
                (viewport.width - sprite.width) / 2.,
                BUBBLE_HEIGHT + BUBBLE_GAP,
            ),
            sprite,
        )
    }

    pub(super) fn set_bubble(&mut self, bubble: Option<Bounds<Pixels>>) {
        self.bubble = bubble;
    }

    pub(super) fn drag_state(&self) -> Option<PetState> {
        self.drag.as_ref().map(|drag| drag.state)
    }

    pub(super) fn pick_up(&mut self, window: &Window) -> bool {
        let Some(sample) = pet_window::sample(window) else {
            return false;
        };
        self.drag = Some(Drag {
            grab: sample.cursor - sample.frame.origin,
            cursor: sample.cursor,
            state: PetState::Idle,
        });
        true
    }

    /// Update input and return the pointer in local logical coordinates and
    /// whether the layout or drag needs a repaint.
    pub(super) fn poll(
        &mut self,
        window: &mut Window,
        cx: &mut App,
    ) -> (Option<Point<Pixels>>, bool) {
        let input = self.poll_input(window, cx);
        #[cfg(target_os = "macos")]
        pet_window::sync_backing(window, cx, &mut self.backing_scale);
        input
    }

    fn poll_input(&mut self, window: &Window, cx: &mut App) -> (Option<Point<Pixels>>, bool) {
        let Some(mut sample) = pet_window::sample(window) else {
            return (None, false);
        };
        let size = super::size(cx);
        let mut changed = size != self.size;
        self.size = size;
        // Correct the native extent even when settings did not change (e.g. DPI).
        // Clamp after the resize so a native change in the frame origin cannot
        // leave a newly enlarged popup past the display edge.
        let resized = sync_size(window, &sample, size, cx);
        changed |= resized;
        if changed {
            if self.drag.is_none() {
                fit(window, cx, Some(sample.frame.origin), size);
            }
            if let Some(current) = pet_window::sample(window) {
                sample = current;
            }
        }
        if let Some(drag) = self.drag.as_mut() {
            let origin = sample.cursor - drag.grab;
            if sample.left_down {
                if drag.cursor != sample.cursor {
                    drag.state = drag_state((sample.cursor.x - drag.cursor.x).into(), drag.state);
                    drag.cursor = sample.cursor;
                    pet_window::move_to(window, origin);
                    // The move itself is size-free. If GPUI didn't preserve the
                    // logical size, correct it using the DPI of the HWND now.
                    if let Some(current) = pet_window::sample(window) {
                        sync_size(window, &current, size, cx);
                    }
                    changed = true;
                }
                return (None, changed);
            }
            self.drag = None;
            fit(window, cx, Some(origin), size);
            if let Some(current) = pet_window::sample(window) {
                sample = current;
                if sync_size(window, &sample, size, cx)
                    && let Some(resized) = pet_window::sample(window)
                {
                    sample = resized;
                }
                let position = Some((sample.frame.origin.x.into(), sample.frame.origin.y.into()));
                let mut settings = super::settings(cx).clone();
                if settings.desktop_position != position {
                    settings.desktop_position = position;
                    super::set(settings, cx);
                }
            }
            changed = true;
        }
        let relative = sample.relative_cursor();
        let interactive = self.bounds().contains(&relative)
            || self.bubble.is_some_and(|bounds| bounds.contains(&relative));
        pet_window::set_click_through(window, !interactive);
        (Some(relative), changed)
    }
}

#[cfg(test)]
mod tests {
    use super::{BUBBLE_GAP, BUBBLE_HEIGHT, BUBBLE_WIDTH, PetSize, Sprite};
    use gentle_core::pets::{DesktopArea, desktop_origin, desktop_size_update};
    use gpui_kit::{Task, point, px};

    #[test]
    fn pets_max_size_desktop_geometry_contains_the_artwork_bubble_and_hitbox() {
        for (percent, width, height) in [
            (25., 48., 52.),
            (55., 105.6, 114.4),
            (100., 192., 208.),
            (150., 288., 312.),
        ] {
            let sprite = Sprite {
                _poll: Task::ready(()),
                size: PetSize::from_percent(percent),
                drag: None,
                bubble: None,
                #[cfg(target_os = "macos")]
                backing_scale: None,
            };
            let extent = sprite.viewport();
            let bounds = sprite.bounds();
            assert!((f32::from(bounds.size.width) - width).abs() < 0.001);
            assert!((f32::from(bounds.size.height) - height).abs() < 0.001);
            assert!(bounds.left() >= px(0.) && bounds.right() <= extent.width);
            assert!(
                bounds.top() >= BUBBLE_HEIGHT + BUBBLE_GAP,
                "{percent}%: {bounds:?}"
            );
            assert!(bounds.bottom() <= extent.height);
            assert!(extent.width >= BUBBLE_WIDTH);
            assert!(bounds.contains(&bounds.center()));
            assert!(!bounds.contains(&point(bounds.center().x, bounds.top() - px(1.))));
            assert!(!bounds.contains(&point(bounds.right() + px(1.), bounds.center().y)));
            let logical = (extent.width.into(), extent.height.into());
            for scale in [1., 1.5, 2.] {
                let area = DesktopArea {
                    origin: (-1600., 0.),
                    size: (1600., 900.),
                    scale,
                };
                let native = desktop_size_update((244., 208.), logical, scale).unwrap();
                assert_eq!(native, (logical.0 * scale, logical.1 * scale));
                assert_eq!(desktop_size_update(native, logical, scale), None);
                let origin = desktop_origin(Some((-1., 899.)), logical, &[area]).unwrap();
                assert_eq!((origin.0 + native.0, origin.1 + native.1), (0., 900.));
            }
        }
    }
}
