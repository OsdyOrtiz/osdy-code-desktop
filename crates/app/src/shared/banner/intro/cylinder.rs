//! The raccoon throws the name out of a database: `design/database-intro/02-el-cilindro.html`.
//! Only its end for now.

use super::*;

/// Seconds until the name rests.
pub(super) const DURATION: f32 = 3.4;

/// The layout box in px for a pane `width` px wide.
pub(super) fn size(config: BannerConfig, width: f32) -> (f32, f32) {
    let lockup = Lockup::new(config, width);
    (lockup.width, lockup.height)
}

pub(super) fn paint(pen: &mut Pen, config: BannerConfig, width: f32, now: Moment) {
    name::rest(pen, config, width, now);
}
