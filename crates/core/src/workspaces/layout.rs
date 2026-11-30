//! Pure geometry for the workspace row, in pixels at 100% interface scale.

use std::time::Instant;

use super::{SIDEBAR_MIN_WIDTH, shown_sidebar_width};

/// Preferred minimum width of the conversation area.
pub const CHAT_MIN_WIDTH: f32 = 500.;
/// Content width of the compact vertical tabs navigator.
pub const COMPACT_TABS_WIDTH: f32 = 48.;

/// The saved preferences of a present tabs navigator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabsNavigator {
    pub saved_width: f32,
    pub compact: bool,
}

/// Desired content widths of the Browser and Devices when docked; `None`
/// for an absent or floating panel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AuxiliaryDocks {
    pub browser: Option<f32>,
    pub devices: Option<f32>,
}

/// Last explicit requests for the three docks. A dock without a timestamp
/// (such as Files restored at startup) has the lowest priority.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DockPriority {
    pub right: Option<Instant>,
    pub browser: Option<Instant>,
    pub devices: Option<Instant>,
    pub manual_float: Option<Instant>,
    pub browser_minimum: f32,
}

/// The only dock painted above the workspace when its minimum cannot fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockOverlay {
    Files,
    Browser,
    Devices,
}

/// Window geometry and preferences, not animated or already clipped widths.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutRequest {
    pub window_width: f32,
    pub tabs: Option<TabsNavigator>,
    /// Saved width of the Files/Changes/Branches dock, or `None` if absent.
    pub right_dock: Option<f32>,
    /// The right dock is shown as its fixed-width icon rail instead.
    pub right_dock_compact: bool,
    pub auxiliary: AuxiliaryDocks,
    pub dock_priority: Option<DockPriority>,
    /// Combined horizontal space outside the row's contents.
    pub outer_gaps: f32,
    /// Inner gap next to each present panel.
    pub panel_gap: f32,
}

/// Paint widths for one panel. A zero width also has a zero gap.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanelWidth {
    pub width: f32,
    pub gap: f32,
}

impl PanelWidth {
    fn new(width: f32, gap: f32) -> Self {
        if width > 0. {
            Self { width, gap }
        } else {
            Self::default()
        }
    }

    fn total(self) -> f32 {
        self.width + self.gap
    }
}

/// Effective geometry to paint, not preferences to save.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidthAllocation {
    pub tabs: PanelWidth,
    pub tabs_compact: bool,
    pub right_dock: PanelWidth,
    pub browser: PanelWidth,
    pub devices: PanelWidth,
    pub overlay: Option<DockOverlay>,
    pub outer_gaps: f32,
    pub chat_width: f32,
}

/// Allocate one row without changing any saved width or preference.
///
/// After the outer gaps, protect compact navigation (when present) and reserve
/// up to 500 px for chat. With explicit dock priority, admit dock minima in
/// request order before growing the Browser column. A dock that cannot fit
/// has zero width but remains requested. If the newest explicit request
/// cannot fit, isolate its overlay unless a newer manual float takes priority.
/// Without priority, auxiliary columns
/// share the available space proportionally.
/// Apply the existing per-sidebar caps, then shrink the right dock to its minimum
/// before shrinking expanded tabs to theirs. If both minima cannot fit, compact
/// the tabs, then collapse the dock if it still does not fit. Any freed width goes
/// to chat rather than growing the dock again. In very narrow windows chat loses
/// width before compact navigation; once chat reaches zero, clip the compact
/// gap and then the compact tabs themselves.
pub fn allocate(request: &LayoutRequest) -> WidthAllocation {
    let window = request.window_width.max(0.);
    let outer_gaps = request.outer_gaps.max(0.).min(window);
    let room = window - outer_gaps;
    let gap = request.panel_gap.max(0.).min(room);

    let compact_width = COMPACT_TABS_WIDTH.min(room);
    let compact = if request.tabs.is_some() {
        PanelWidth::new(compact_width, gap.min(room - compact_width))
    } else {
        PanelWidth::default()
    };
    let surplus = (room - compact.total() - CHAT_MIN_WIDTH).max(0.);

    let browser_width = request.auxiliary.browser.unwrap_or(0.);
    let devices_width = request.auxiliary.devices.unwrap_or(0.);
    let browser = PanelWidth::new(browser_width, gap);
    let devices = PanelWidth::new(devices_width, gap);
    let right_min = if request.right_dock_compact {
        COMPACT_TABS_WIDTH
    } else {
        SIDEBAR_MIN_WIDTH
    };
    let right_dock = request.right_dock.map_or(PanelWidth::default(), |width| {
        let width = if request.right_dock_compact {
            right_min
        } else {
            shown_sidebar_width(width, window)
        };
        PanelWidth::new(width, gap)
    });
    let (browser, devices, mut right_dock, overlay) = if let Some(priority) = request.dock_priority
    {
        prioritize_docks(surplus, browser, devices, right_dock, right_min, priority)
    } else {
        let aux_requested = browser.total() + devices.total();
        let fraction = if aux_requested > surplus {
            surplus / aux_requested
        } else {
            1.
        };
        (
            PanelWidth::new(browser.width * fraction, browser.gap * fraction),
            PanelWidth::new(devices.width * fraction, devices.gap * fraction),
            right_dock,
            None,
        )
    };
    let aux_used = browser.total() + devices.total();
    let sidebar_budget = compact.total() + (surplus - aux_used).max(0.);

    let mut tabs_compact = request.tabs.is_some_and(|tabs| tabs.compact);
    let mut tabs = request.tabs.map_or(PanelWidth::default(), |tabs| {
        if tabs.compact {
            compact
        } else {
            PanelWidth::new(shown_sidebar_width(tabs.saved_width, window), gap)
        }
    });
    let excess = (tabs.total() + right_dock.total() - sidebar_budget).max(0.);
    let right_shrink = excess.min((right_dock.width - right_min).max(0.));
    right_dock.width -= right_shrink;
    let tabs_shrink = if tabs_compact {
        0.
    } else {
        (excess - right_shrink).min((tabs.width - SIDEBAR_MIN_WIDTH).max(0.))
    };
    tabs.width -= tabs_shrink;

    if excess - right_shrink - tabs_shrink > 0. {
        if tabs.width > 0. && !tabs_compact {
            tabs = compact;
            tabs_compact = true;
        }
        if tabs.total() + right_dock.total() > sidebar_budget {
            right_dock = PanelWidth::default();
        }
    }

    WidthAllocation {
        tabs,
        tabs_compact: tabs_compact && tabs.width > 0.,
        right_dock,
        browser,
        devices,
        overlay,
        outer_gaps,
        chat_width: (room - tabs.total() - right_dock.total() - aux_used).max(0.),
    }
}

fn prioritize_docks(
    mut available: f32,
    mut browser: PanelWidth,
    mut devices: PanelWidth,
    mut right: PanelWidth,
    right_min: f32,
    priority: DockPriority,
) -> (PanelWidth, PanelWidth, PanelWidth, Option<DockOverlay>) {
    let browser_min = browser.width.min(priority.browser_minimum);
    let mut docks = [
        (
            priority.right,
            right.width.min(right_min),
            &mut right,
            DockOverlay::Files,
        ),
        (
            priority.browser,
            browser_min,
            &mut browser,
            DockOverlay::Browser,
        ),
        (
            priority.devices,
            devices.width,
            &mut devices,
            DockOverlay::Devices,
        ),
    ];
    docks.sort_by_key(|&(at, _, _, _)| std::cmp::Reverse(at));
    let mut first = true;
    for (at, minimum, dock, kind) in docks {
        if dock.width == 0. {
            continue;
        }
        let needed = minimum + dock.gap;
        if needed <= available {
            available -= needed;
        } else if first && at.is_some() && priority.manual_float <= at {
            let absent = PanelWidth::default();
            return (absent, absent, absent, Some(kind));
        } else {
            *dock = PanelWidth::default();
        }
        first = false;
    }
    browser.width = browser.width.min(browser_min + available);
    (browser, devices, right, None)
}

/// A rectangle in a common coordinate space, represented by its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrowserFrame {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// A native view takes one rectangle. Within the workspace body, a
/// bottom-right overlay leaves at most a left strip and a top strip. Keep the
/// larger one (left on a tie), or no frame if the page is fully covered.
pub fn exposed_browser_frame(
    page: BrowserFrame,
    overlay: Option<BrowserFrame>,
) -> Option<BrowserFrame> {
    let Some(overlay) = overlay else {
        return Some(page);
    };
    if page.right <= overlay.left
        || page.bottom <= overlay.top
        || page.left >= overlay.right
        || page.top >= overlay.bottom
    {
        return Some(page);
    }

    let left = (overlay.left - page.left).max(0.);
    let above = (overlay.top - page.top).max(0.);
    if left > 0. && left * (page.bottom - page.top) >= above * (page.right - page.left) {
        Some(BrowserFrame {
            right: overlay.left,
            ..page
        })
    } else if above > 0. {
        Some(BrowserFrame {
            bottom: overlay.top,
            ..page
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::{SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MAX_WIDTH};

    fn browser_frame(left: f32, top: f32, right: f32, bottom: f32) -> BrowserFrame {
        BrowserFrame {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn devices_overlay_leaves_a_browser_frame_in_a_900_px_window() {
        let page = browser_frame(60., 80., 885., 690.);
        let devices = browser_frame(490., 36., 890., 694.);
        assert_eq!(
            exposed_browser_frame(page, Some(devices)),
            Some(browser_frame(60., 80., 490., 690.))
        );
    }

    #[test]
    fn covered_browser_has_no_frame_until_the_overlay_leaves() {
        let page = browser_frame(550., 380., 885., 690.);
        let overlay = browser_frame(490., 360., 890., 694.);
        assert_eq!(exposed_browser_frame(page, Some(overlay)), None);
        assert_eq!(exposed_browser_frame(page, None), Some(page));
    }

    #[test]
    fn browser_uses_the_larger_exposed_rectangle_above_a_short_overlay() {
        let page = browser_frame(60., 80., 885., 690.);
        let overlay = browser_frame(490., 435., 890., 694.);
        assert_eq!(
            exposed_browser_frame(page, Some(overlay)),
            Some(browser_frame(60., 80., 885., 435.))
        );
        assert_eq!(exposed_browser_frame(page, None), Some(page));
    }

    #[test]
    fn an_overlay_touching_a_split_browser_edge_leaves_its_full_frame() {
        let page = browser_frame(60., 80., 490., 690.);
        let overlay = browser_frame(490., 36., 890., 694.);
        assert_eq!(exposed_browser_frame(page, Some(overlay)), Some(page));
    }

    fn request(window_width: f32) -> LayoutRequest {
        LayoutRequest {
            window_width,
            tabs: Some(TabsNavigator {
                saved_width: SIDEBAR_MAX_WIDTH,
                compact: false,
            }),
            right_dock: Some(SIDEBAR_MAX_WIDTH),
            outer_gaps: 12.,
            panel_gap: 6.,
            ..LayoutRequest::default()
        }
    }

    #[test]
    fn all_widths_and_gaps_share_one_budget() {
        for window in [40., 480., 750., 900., 1180., 1450., 1600.] {
            let a = allocate(&request(window));
            let total = a.outer_gaps
                + a.tabs.total()
                + a.right_dock.total()
                + a.browser.total()
                + a.devices.total()
                + a.chat_width;
            assert_eq!(total, window);
        }
    }

    #[test]
    fn right_dock_reaches_its_minimum_before_tabs_shrink() {
        let a = allocate(&request(1450.));
        assert_eq!(
            a.tabs,
            PanelWidth {
                width: SIDEBAR_MAX_WIDTH,
                gap: 6.
            }
        );
        assert_eq!(
            a.right_dock,
            PanelWidth {
                width: 446.,
                gap: 6.
            }
        );
        assert!(!a.tabs_compact);

        let tighter = allocate(&request(1180.));
        assert_eq!(
            tighter.tabs,
            PanelWidth {
                width: 456.,
                gap: 6.
            }
        );
        assert_eq!(
            tighter.right_dock,
            PanelWidth {
                width: SIDEBAR_MIN_WIDTH,
                gap: 6.
            }
        );
        assert!(!tighter.tabs_compact);
    }

    #[test]
    fn reserves_500_for_chat_even_with_only_the_right_dock() {
        let mut input = request(750.);
        input.tabs = None;
        let a = allocate(&input);
        assert_eq!(a.chat_width, 500.);
        assert_eq!(a.tabs, PanelWidth::default());
        assert!(!a.tabs_compact);
        assert_eq!(
            a.right_dock,
            PanelWidth {
                width: 232.,
                gap: 6.
            }
        );
    }

    #[test]
    fn tabs_compact_before_the_right_dock_is_collapsed() {
        let a = allocate(&request(900.));
        assert!(a.tabs_compact);
        assert_eq!(
            a.tabs,
            PanelWidth {
                width: COMPACT_TABS_WIDTH,
                gap: 6.
            }
        );
        assert_eq!(
            a.right_dock,
            PanelWidth {
                width: SIDEBAR_MIN_WIDTH,
                gap: 6.
            }
        );
        assert_eq!(a.chat_width, 628.);

        let narrower = allocate(&request(750.));
        assert!(narrower.tabs_compact);
        assert_eq!(narrower.tabs, a.tabs);
        assert_eq!(narrower.right_dock, PanelWidth::default());
        assert_eq!(narrower.chat_width, 684.);
    }

    #[test]
    fn below_500_the_chat_yields_to_compact_tabs_and_tiny_windows_clip_them() {
        let a = allocate(&request(480.));
        assert_eq!(a.chat_width, 414.);
        assert!(a.tabs_compact);
        assert_eq!(
            a.tabs,
            PanelWidth {
                width: COMPACT_TABS_WIDTH,
                gap: 6.
            }
        );
        assert_eq!(a.right_dock, PanelWidth::default());

        let tiny = allocate(&request(40.));
        assert_eq!(tiny.chat_width, 0.);
        assert!(tiny.tabs_compact);
        assert_eq!(
            tiny.tabs,
            PanelWidth {
                width: 28.,
                gap: 0.
            }
        );
        assert_eq!(tiny.right_dock, PanelWidth::default());
    }

    #[test]
    fn a_compact_right_dock_is_a_fixed_rail_that_keeps_its_saved_width() {
        let mut input = request(1600.);
        input.right_dock_compact = true;
        let a = allocate(&input);
        assert_eq!(
            a.right_dock,
            PanelWidth {
                width: COMPACT_TABS_WIDTH,
                gap: 6.
            }
        );
        assert_eq!(a.tabs.width, SIDEBAR_MAX_WIDTH);
        assert_eq!(input.right_dock, Some(SIDEBAR_MAX_WIDTH));

        input.tabs = None;
        input.window_width = 566.;
        let fits = allocate(&input);
        assert_eq!(fits.right_dock.width, COMPACT_TABS_WIDTH);
        assert_eq!(fits.chat_width, 500.);
        input.window_width = 565.;
        assert_eq!(allocate(&input).right_dock, PanelWidth::default());

        input.window_width = 1600.;
        input.right_dock_compact = false;
        assert_eq!(allocate(&input).right_dock.width, SIDEBAR_MAX_WIDTH);
    }

    #[test]
    fn a_resize_does_not_overwrite_saved_widths_or_the_compact_preference() {
        let mut input = request(750.);
        input.right_dock = Some(SIDEBAR_DEFAULT_WIDTH);
        let original = input;
        let narrow = allocate(&input);
        assert_eq!(input, original);
        assert!(narrow.tabs_compact);
        assert_eq!(narrow.right_dock, PanelWidth::default());

        input.window_width = 1600.;
        let wide = allocate(&input);
        assert!(!wide.tabs_compact);
        assert_eq!(
            wide.tabs,
            PanelWidth {
                width: SIDEBAR_MAX_WIDTH,
                gap: 6.
            }
        );
        assert_eq!(
            wide.right_dock,
            PanelWidth {
                width: SIDEBAR_DEFAULT_WIDTH,
                gap: 6.
            }
        );

        input.tabs.as_mut().unwrap().compact = true;
        let manual = allocate(&input);
        assert!(manual.tabs_compact);
        assert_eq!(
            manual.tabs,
            PanelWidth {
                width: COMPACT_TABS_WIDTH,
                gap: 6.
            }
        );
    }

    fn competing(window_width: f32) -> LayoutRequest {
        let mut input = request(window_width);
        let earlier = Instant::now();
        let later = earlier + std::time::Duration::from_secs(1);
        input.auxiliary = AuxiliaryDocks {
            browser: Some(420.),
            devices: Some(400.),
        };
        input.dock_priority = Some(DockPriority {
            right: None,
            browser: Some(earlier),
            devices: Some(later),
            browser_minimum: 320.,
            ..DockPriority::default()
        });
        input
    }

    #[test]
    fn narrow_window_with_browser_still_reserves_chat() {
        let mut input = competing(950.);
        input.auxiliary.devices = None;
        let a = allocate(&input);
        assert_eq!(a.chat_width, 500.);
        assert_eq!(a.browser, PanelWidth::new(378., 6.));
        assert_eq!(a.right_dock, PanelWidth::default());
        assert!(a.tabs_compact);

        input.window_width = 1800.;
        let a = allocate(&input);
        assert_eq!(a.chat_width, 500.);
        assert_eq!(a.browser, PanelWidth::new(420., 6.));
        assert_eq!(a.tabs.width, SIDEBAR_MAX_WIDTH);
        assert_eq!(a.right_dock.width, 370.);
    }

    #[test]
    fn latest_requested_dock_displaces_older_docks() {
        let mut input = competing(1000.);
        let latest = allocate(&input);
        assert_eq!(latest.devices, PanelWidth::new(400., 6.));
        assert_eq!(latest.browser, PanelWidth::default());
        assert_eq!(latest.right_dock, PanelWidth::default());

        let priority = input.dock_priority.as_mut().unwrap();
        std::mem::swap(&mut priority.browser, &mut priority.devices);
        let latest = allocate(&input);
        assert_eq!(latest.browser, PanelWidth::new(420., 6.));
        assert_eq!(latest.devices, PanelWidth::default());
        assert_eq!(latest.right_dock, PanelWidth::default());

        let priority = input.dock_priority.as_mut().unwrap();
        priority.right = priority
            .browser
            .map(|at| at + std::time::Duration::from_secs(1));
        let latest = allocate(&input);
        assert_eq!(latest.browser, PanelWidth::default());
        assert_eq!(latest.devices, PanelWidth::default());
        assert!(latest.right_dock.width >= SIDEBAR_MIN_WIDTH);
    }

    #[test]
    fn newest_unfittable_dock_never_leaves_an_older_dock_underneath() {
        let mut input = competing(950.);
        let saved = input;
        let narrow = allocate(&input);
        assert_eq!(narrow.overlay, Some(DockOverlay::Devices));
        assert_eq!(narrow.browser, PanelWidth::default());
        assert_eq!(narrow.right_dock, PanelWidth::default());
        assert_eq!(narrow.devices, PanelWidth::default());
        assert!(narrow.chat_width >= CHAT_MIN_WIDTH);
        assert_eq!(input, saved);

        input.window_width = 2700.;
        let wide = allocate(&input);
        assert_eq!(wide.browser, PanelWidth::new(420., 6.));
        assert_eq!(wide.devices, PanelWidth::new(400., 6.));
        assert_eq!(wide.right_dock, PanelWidth::new(SIDEBAR_MAX_WIDTH, 6.));
    }

    #[test]
    fn widening_restores_suspended_docks_at_saved_widths() {
        let mut input = competing(1000.);
        let saved = input;
        let tight = allocate(&input);
        assert_eq!(tight.browser, PanelWidth::default());
        assert_eq!(tight.right_dock, PanelWidth::default());
        assert_eq!(input, saved);

        input.window_width = 2700.;
        let wide = allocate(&input);
        assert_eq!(wide.browser, PanelWidth::new(420., 6.));
        assert_eq!(wide.devices, PanelWidth::new(400., 6.));
        assert_eq!(wide.right_dock, PanelWidth::new(SIDEBAR_MAX_WIDTH, 6.));
        assert_eq!(
            wide.tabs,
            saved
                .tabs
                .map(|tabs| PanelWidth::new(tabs.saved_width, 6.))
                .unwrap()
        );
    }

    #[test]
    fn closed_dock_is_not_restored_even_if_its_priority_is_retained() {
        let mut input = competing(1000.);
        assert_eq!(allocate(&input).browser, PanelWidth::default());
        input.auxiliary.browser = None;
        input.window_width = 2700.;
        let wide = allocate(&input);
        assert_eq!(wide.browser, PanelWidth::default());
        assert_eq!(wide.devices, PanelWidth::new(400., 6.));
        assert_eq!(wide.right_dock, PanelWidth::new(SIDEBAR_MAX_WIDTH, 6.));
    }

    #[test]
    fn browser_and_devices_reserve_width_and_a_gap_each() {
        let mut input = request(1600.);
        let main_only = allocate(&input);
        input.auxiliary = AuxiliaryDocks {
            browser: Some(180.),
            devices: Some(150.),
        };
        let a = allocate(&input);
        assert_eq!(
            a.browser,
            PanelWidth {
                width: 180.,
                gap: 6.
            }
        );
        assert_eq!(
            a.devices,
            PanelWidth {
                width: 150.,
                gap: 6.
            }
        );
        assert_eq!(
            a.right_dock,
            PanelWidth {
                width: 254.,
                gap: 6.
            }
        );
        assert_eq!(a.tabs, main_only.tabs);
        assert_eq!(a.chat_width, 500.);
        assert_eq!(
            a.outer_gaps
                + a.tabs.total()
                + a.right_dock.total()
                + a.browser.total()
                + a.devices.total()
                + a.chat_width,
            input.window_width
        );

        // Oversubscribed auxiliary space is shared without choosing a winner.
        input.window_width = 737.;
        let tight = allocate(&input);
        assert_eq!(
            tight.browser,
            PanelWidth {
                width: 90.,
                gap: 3.
            }
        );
        assert_eq!(
            tight.devices,
            PanelWidth {
                width: 75.,
                gap: 3.
            }
        );
        assert_eq!(tight.right_dock, PanelWidth::default());
        assert_eq!(
            tight.tabs,
            PanelWidth {
                width: COMPACT_TABS_WIDTH,
                gap: 6.
            }
        );
        assert_eq!(tight.chat_width, 500.);
    }
}
