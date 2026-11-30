//! The Files visibility transition never interpolates the persisted resize width.

use super::*;
use gentle_core::workspaces::{
    SidebarSlide,
    layout::{
        AuxiliaryDocks, DockOverlay, DockPriority, LayoutRequest, TabsNavigator, WidthAllocation,
        allocate,
    },
};
use std::time::Instant;

pub(super) const ROW_GAP: f32 = 6.;

#[derive(Default)]
pub(super) struct SidebarMotion {
    slide: Option<(Instant, SidebarSlide)>,
    pub(super) revision: u64,
    pub(super) requested_at: Option<Instant>,
    pub(super) suspended: bool,
    pub(super) active_drag: std::rc::Weak<std::cell::Cell<u64>>,
}

impl SidebarMotion {
    pub(super) fn retarget(&mut self, was_open: bool, reduce_motion: bool) {
        self.revision += 1;
        let now = Instant::now();
        let from = self.fraction(was_open, now);
        self.slide = (!reduce_motion).then(|| (now, SidebarSlide::new(from, !was_open)));
    }

    fn fraction(&self, open: bool, now: Instant) -> f32 {
        self.slide
            .map_or(if open { 1. } else { 0. }, |(at, slide)| {
                slide.fraction(now.duration_since(at).as_secs_f32())
            })
    }

    pub(super) fn advance(&mut self, now: Instant, reduce_motion: bool) -> bool {
        if reduce_motion
            || self.slide.is_some_and(|(at, _)| {
                now.duration_since(at).as_secs_f32() >= SidebarSlide::SECONDS
            })
        {
            self.slide = None;
        }
        self.slide.is_some()
    }
}

impl Workspace {
    /// One budget for every dock. Slides affect paint, not admission or saved widths.
    pub(super) fn sidebar_layout(
        &self,
        window: f32,
        scale: f32,
        files_fraction: f32,
        cx: &App,
    ) -> WidthAllocation {
        let browser = self.browser_dock_requested_at(cx);
        let devices = self.devices.read(cx);
        let devices_docked =
            devices.visible() && devices.mode() == crate::shared::floating::Mode::Docked;
        let browser_minimum = crate::shared::floating::MIN_W / scale;
        let files_request = self.files_sidebar_motion.requested_at;
        allocate(&LayoutRequest {
            window_width: window,
            tabs: self.tabs_sidebar_visible().then_some(TabsNavigator {
                saved_width: self.tabs_sidebar_width,
                compact: self.sidebar_compact,
            }),
            right_dock: (self.sidebar.is_some() && (self.sidebar_visible || files_fraction > 0.))
                .then_some(self.files_sidebar_width),
            right_dock_compact: self.files_sidebar_compact,
            outer_gaps: 2. * ROW_GAP,
            panel_gap: ROW_GAP,
            auxiliary: AuxiliaryDocks {
                browser: browser.map(|_| {
                    crate::shared::floating::dock_width(
                        crate::features::browser::card_layout(cx).dock_width,
                        0.,
                    ) / scale
                }),
                devices: devices_docked.then_some(crate::features::devices::DOCK_WIDTH / scale),
            },
            dock_priority: (browser.is_some() || devices_docked || files_request.is_some()).then(
                || DockPriority {
                    right: files_request,
                    browser,
                    devices: if devices_docked {
                        devices.requested_at()
                    } else {
                        None
                    },
                    manual_float: self.latest_manual_float(cx),
                    browser_minimum,
                },
            ),
        })
    }

    pub(super) fn files_dock_placement(&mut self, layout: WidthAllocation) {
        let motion = &mut self.files_sidebar_motion;
        let absent = layout.right_dock.width == 0.;
        motion.suspended = self.sidebar.is_some()
            && self.sidebar_visible
            && absent
            && layout.overlay != Some(DockOverlay::Files)
            && (motion.requested_at.is_some()
                || layout.overlay.is_some()
                || layout.browser.width > 0.
                || layout.devices.width > 0.);
        if !self.sidebar_visible && absent {
            motion.slide = None;
        }
    }

    pub(super) fn files_sidebar_fraction(&self, now: Instant) -> f32 {
        self.files_sidebar_motion
            .fraction(self.sidebar_visible, now)
    }

    pub(super) fn sidebar_motion_mut(&mut self, side: Side) -> &mut SidebarMotion {
        match side {
            Side::Tabs => &mut self.tabs_sidebar_motion,
            Side::Files => &mut self.files_sidebar_motion,
        }
    }

    pub(super) fn sidebar_drag_active(&self, side: Side, cx: &App) -> bool {
        let motion = match side {
            Side::Tabs => &self.tabs_sidebar_motion,
            Side::Files => &self.files_sidebar_motion,
        };
        cx.has_active_drag()
            && motion
                .active_drag
                .upgrade()
                .is_some_and(|revision| revision.get() == motion.revision)
    }
}
