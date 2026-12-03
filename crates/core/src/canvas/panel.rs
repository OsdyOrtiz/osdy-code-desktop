//! Positioning for a floating canvas panel, in screen pixels.

use super::P;

/// Keep the entire panel inside the page when it fits. On an axis where it
/// doesn't fit, keep its top-left handle reachable instead.
pub fn clamp_origin(desired: P, panel: P, handle: P, page: P) -> P {
    let axis = |i: usize| {
        let extent = if panel[i] <= page[i] {
            panel[i]
        } else {
            handle[i]
        };
        desired[i].clamp(0., (page[i] - extent).max(0.))
    };
    [axis(0), axis(1)]
}

/// A pointer can wobble a little during a click without moving the panel.
pub fn crossed_drag_threshold([dx, dy]: P) -> bool {
    dx * dx + dy * dy >= 4. * 4.
}
