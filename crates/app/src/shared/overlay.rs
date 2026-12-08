//! A live overlay: indicators that move for a whole agent turn (pulses,
//! shimmers, spinners, the composer's orbit) drawn on a layer of their own
//! instead of inside the view they belong to.
//!
//! Every frame an indicator asks for redraws the view it is drawn in and
//! that view's ancestors, and a cached view that redraws rebuilds every
//! view inside it. Drawn in place, a pulsing dot in the conversation would
//! rebuild the whole agent pane thirty times a second. Instead the view
//! lays out a still, invisible copy that holds the indicator's place
//! ([`LiveSlots::slot`]) and records where it landed; the [`LiveLayer`],
//! a small view drawn right after the owner (outside it, over its bounds),
//! draws the moving indicator there. The layer's frames redraw the layer
//! and the views above it, and the owner is reused from its cache.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::*;

use crate::shared::ui;

/// Builds an indicator: still in its placeholder, moving on the layer.
type Build = Rc<dyn Fn() -> AnyElement>;

/// Where an indicator sits and how to draw it.
struct Slot {
    bounds: Bounds<Pixels>,
    /// The content mask its placeholder was drawn under (a scrolled list's
    /// edge, say): the indicator is clipped to it too.
    clip: Bounds<Pixels>,
    /// Clipped short of the covers over it rather than left out.
    trim: bool,
    build: Build,
}

#[derive(Default)]
struct Registry {
    /// By the view that placed them and their key.
    slots: HashMap<(EntityId, ElementId), Slot>,
    /// What floats over the owner's content (an island): indicators under
    /// it aren't drawn, as their placeholders are covered.
    covers: Vec<(EntityId, Bounds<Pixels>)>,
}

/// The indicators placed this frame. Each view clears its own as it
/// renders and places them again; a view reused from its cache keeps
/// them, since its layout didn't change.
#[derive(Clone, Default)]
pub(crate) struct LiveSlots(Rc<RefCell<Registry>>);

impl LiveSlots {
    /// Forget the indicators and covers `owner` placed: it renders again.
    pub(crate) fn clear(&self, owner: EntityId) {
        let mut registry = self.0.borrow_mut();
        registry.slots.retain(|(view, _), _| *view != owner);
        registry.covers.retain(|(view, _)| *view != owner);
    }

    /// A placeholder for the indicator `build` makes, keyed by `key` among
    /// the view's indicators: a still, invisible copy laid out in its
    /// place, while the [`LiveLayer`] draws the moving one over it. Style
    /// the placeholder as the indicator would be placed (absolute insets,
    /// say); `build` sets its own text style, since the layer doesn't
    /// inherit the place's.
    pub(crate) fn slot(
        &self,
        key: impl Into<ElementId>,
        build: impl Fn() -> AnyElement + 'static,
    ) -> Div {
        let held = ui::still(&build);
        self.place(key, held, build, false)
    }

    /// [`Self::slot`] for an indicator as big as the content (a sweep over
    /// the whole conversation): a cover clips it short instead of leaving
    /// it out.
    pub(crate) fn slot_trimmed(
        &self,
        key: impl Into<ElementId>,
        build: impl Fn() -> AnyElement + 'static,
    ) -> Div {
        let held = ui::still(&build);
        self.place(key, held, build, true)
    }

    /// Use an explicitly non-animated placeholder for elements that cannot
    /// opt into `ui::still`, such as GPUI's own animations and animated images.
    pub(crate) fn slot_with_placeholder(
        &self,
        key: impl Into<ElementId>,
        placeholder: impl IntoElement,
        build: impl Fn() -> AnyElement + 'static,
    ) -> Div {
        self.place(key, placeholder, build, false)
    }

    fn place(
        &self,
        key: impl Into<ElementId>,
        placeholder: impl IntoElement,
        build: impl Fn() -> AnyElement + 'static,
        trim: bool,
    ) -> Div {
        let key = key.into();
        let build: Build = Rc::new(build);
        let slots = self.clone();
        div().relative().invisible().child(placeholder).child(
            canvas(
                move |bounds, window, _| {
                    let slot = Slot {
                        bounds,
                        clip: window.content_mask().bounds,
                        trim,
                        build,
                    };
                    let owner = window.current_view();
                    slots.0.borrow_mut().slots.insert((owner, key), slot);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }

    /// Put in something that floats over the view's content (an island,
    /// absolute): indicators it covers aren't drawn.
    pub(crate) fn cover(&self) -> impl IntoElement {
        let slots = self.clone();
        canvas(
            move |bounds, window, _| {
                let owner = window.current_view();
                slots.0.borrow_mut().covers.push((owner, bounds));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

/// `clip` cut short of each cover over it: above a cover in its lower half,
/// below one in its upper half. `None` once nothing is left. The cut lands
/// half a device pixel (`scale` per point) past the furthest row the cover
/// can reach: GPUI rounds a mask outward and a quad to a nearest pixel
/// (ties toward zero), so a cut on the edge itself, on a tie, or on a whole
/// pixel that drifts back in `f32` would paint one row over the cover.
fn trim_clip(
    clip: Bounds<Pixels>,
    covers: impl IntoIterator<Item = Bounds<Pixels>>,
    scale: f32,
) -> Option<Bounds<Pixels>> {
    let (mut top, mut bottom) = (clip.top(), clip.bottom());
    let middle = clip.center().y;
    for cover in covers {
        if cover.center().y > middle {
            bottom = bottom.min(px(((f32::from(cover.top()) * scale).floor() - 0.5) / scale));
        } else {
            top = top.max(px(
                ((f32::from(cover.bottom()) * scale).ceil() + 0.5) / scale
            ));
        }
    }
    (bottom > top).then(|| {
        Bounds::new(
            point(clip.origin.x, top),
            size(clip.size.width, bottom - top),
        )
    })
}

/// Draws the indicators in [`LiveSlots`] where their placeholders are. The
/// view that places them hands it out; whoever draws that view draws the
/// layer right after it, over its bounds. Not cached, and it takes no
/// mouse.
pub(crate) struct LiveLayer {
    slots: LiveSlots,
}

impl LiveLayer {
    pub(crate) fn new(slots: LiveSlots) -> Self {
        Self { slots }
    }
}

impl Render for LiveLayer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("LiveLayer");
        div()
            .absolute()
            .inset_0()
            .child(Indicators(self.slots.clone()))
    }
}

/// The layer's element: the slots are read in prepaint, once the
/// placeholders drawn before it have recorded where they landed.
struct Indicators(LiveSlots);

impl IntoElement for Indicators {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Indicators {
    type RequestLayoutState = ();
    type PrepaintState = Vec<(AnyElement, Bounds<Pixels>)>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let shown: Vec<_> = {
            let registry = (self.0).0.borrow();
            registry
                .slots
                .values()
                .filter_map(|slot| {
                    let mut covers = registry
                        .covers
                        .iter()
                        .map(|(_, cover)| *cover)
                        .filter(|cover| cover.intersects(&slot.bounds));
                    let clip = if slot.trim {
                        trim_clip(slot.clip, covers, window.scale_factor())?
                    } else if covers.next().is_some() {
                        return None;
                    } else {
                        slot.clip
                    };
                    Some((slot.bounds, clip, slot.build.clone()))
                })
                .collect()
        };
        shown
            .into_iter()
            .map(|(bounds, clip, build)| {
                let mut element = build();
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    element.layout_as_root(bounds.size.into(), window, cx);
                    element.prepaint_at(bounds.origin, window, cx);
                });
                (element, clip)
            })
            .collect()
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        indicators: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (element, clip) in indicators {
            window.with_content_mask(Some(ContentMask { bounds: *clip }), |window| {
                element.paint(window, cx)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::trim_clip;
    use gpui_kit::{Bounds, Pixels, point, px, size};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn a_trimmed_slot_stops_short_of_the_covers_over_it() {
        let clip = rect(0., 0., 400., 600.);
        assert_eq!(trim_clip(clip, [], 2.), Some(clip));
        // An island near the bottom, another at the top.
        let covers = [rect(100., 500., 200., 80.), rect(0., 0., 400., 40.)];
        // Half a device pixel (at 2x) clear of each.
        assert_eq!(
            trim_clip(clip, covers, 2.),
            Some(rect(0., 40.25, 400., 459.5))
        );
        // Something over all of it leaves nothing.
        assert_eq!(trim_clip(clip, [clip], 2.), None);
    }

    #[test]
    fn a_trim_on_a_fractional_edge_lands_clear_of_the_cover() {
        let clip = rect(0., 0., 400., 1000.);
        for scale in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
            for step in 0..400 {
                let edge = 1. + step as f32 * 0.37;
                let covers = [rect(0., 0., 400., edge), rect(0., 600. + edge, 400., 40.)];
                let trimmed = trim_clip(clip, covers, scale).unwrap();
                // The mask rounds outward; a cover reaches at most its
                // edge's outer whole pixel, whichever way GPUI breaks a tie.
                let mask_top = (f32::from(trimmed.top()) * scale).floor();
                let mask_bottom = (f32::from(trimmed.bottom()) * scale).ceil();
                assert!(mask_top >= (edge * scale).ceil(), "{scale} {edge}");
                assert!(
                    mask_bottom <= ((600. + edge) * scale).floor(),
                    "{scale} {edge}"
                );
            }
        }
    }

    #[test]
    fn trim_does_not_round_back_into_an_upper_cover_at_175_percent() {
        let clip = rect(0., 0., 400., 600.);
        let cover = rect(0., 0., 400., 17.5625);
        let scale = 1.75;
        let mask = trim_clip(clip, [cover], scale).unwrap().intersect(&clip);
        // GPUI floors the mask's top; the cover quad ends at device row 31.
        assert!((f32::from(mask.top()) * scale).floor() >= 31.);
    }

    #[test]
    fn trim_does_not_round_back_into_a_lower_cover_at_175_percent() {
        let clip = rect(0., 0., 400., 600.);
        let cover = rect(0., 513.25, 400., 40.);
        let scale = 1.75;
        let mask = trim_clip(clip, [cover], scale).unwrap().intersect(&clip);
        // GPUI ceils the mask's bottom; the cover quad starts at device row 898.
        assert!((f32::from(mask.bottom()) * scale).ceil() <= 898.);
    }

    #[test]
    fn trim_stays_clear_of_a_cover_on_a_half_pixel_tie() {
        let clip = rect(0., 0., 400., 600.);
        // 513.25 at 2x is device 1026.5; GPUI rounds the tie toward zero,
        // so the cover starts at row 1026.
        let lower = trim_clip(clip, [rect(0., 513.25, 400., 40.)], 2.).unwrap();
        assert!((f32::from(lower.bottom()) * 2.).ceil() <= 1026.);
        // 8.25 at 2x is 16.5; the cover may end at row 17 either way.
        let upper = trim_clip(clip, [rect(0., 0., 400., 8.25)], 2.).unwrap();
        assert!((f32::from(upper.top()) * 2.).floor() >= 17.);
    }
}
