//! Painting helpers in scene px, over GPUI's window.

use super::*;

/// Position of the eyes among the badge's layers above the disc.
pub(super) const EYES: usize = BADGE_LAYERS.len() - 2;

/// Paints in px from `origin`. GPUI orders overlapping primitives by kind
/// inside a layer, so whatever must sit above goes in a later [`Pen::layer`].
pub(super) struct Pen<'a> {
    pub window: &'a mut Window,
    pub cx: &'a mut App,
    pub origin: Point<Pixels>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lids {
    Open,
    /// The left eye only.
    Wink,
    Shut,
}

/// A translation, to be followed by turns and scales in canvas order.
pub(super) fn moved(by: [f32; 2]) -> TransformationMatrix {
    TransformationMatrix {
        translation: by,
        ..TransformationMatrix::unit()
    }
}

/// `m` applied to a point.
pub(super) fn place(m: TransformationMatrix, x: f32, y: f32) -> [f32; 2] {
    let at = m.apply(point(px(x), px(y)));
    [f32::from(at.x), f32::from(at.y)]
}

impl Pen<'_> {
    fn at(&self, [x, y]: [f32; 2]) -> Point<Pixels> {
        self.origin + point(px(x), px(y))
    }

    pub fn layer(&mut self, paint: impl FnOnce(&mut Pen)) {
        let origin = self.origin;
        let bounds = self.window.content_mask().bounds;
        let cx = &mut *self.cx;
        self.window
            .paint_layer(bounds, |window| paint(&mut Pen { window, cx, origin }));
    }

    fn masked(&mut self, bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Pen)) {
        let origin = self.origin;
        let cx = &mut *self.cx;
        self.window
            .with_content_mask(Some(ContentMask { bounds }), |window| {
                paint(&mut Pen { window, cx, origin })
            });
    }

    /// Only what lies above `y` shows.
    pub fn above(&mut self, y: f32, paint: impl FnOnce(&mut Pen)) {
        let all = self.window.content_mask().bounds;
        let corner = point(all.right(), self.at([0., y]).y);
        self.masked(Bounds::from_corners(all.origin, corner), paint);
    }

    pub fn rect(&mut self, [x, y, w, h]: [f32; 4], radii: impl Into<Corners<Pixels>>, color: Hsla) {
        let bounds = Bounds::new(self.at([x, y]), size(px(w), px(h)));
        self.window
            .paint_quad(fill(bounds, color).corner_radii(radii));
    }

    pub fn disc(&mut self, [x, y]: [f32; 2], radius: f32, color: Hsla) {
        let side = radius * 2.;
        self.rect([x - radius, y - radius, side, side], px(radius), color);
    }

    /// A soft glow that fades out `radius` px away.
    pub fn halo(&mut self, center: [f32; 2], radius: f32, color: Hsla, alpha: f32) {
        if alpha <= 0.003 || radius <= 0. {
            return;
        }
        // A blurred disc: GPUI has no radial gradient. Its middle only
        // reaches this much of the color.
        const PEAK: f32 = 0.72;
        let core = px(radius * 0.35);
        let shadow = BoxShadow::new(px(0.), px(0.), color.opacity(alpha / PEAK))
            .blur_radius(px(radius * 0.22));
        let bounds = Bounds::centered_at(self.at(center), size(core * 2., core * 2.));
        self.window
            .paint_drop_shadows(bounds, Corners::all(core), &[shadow]);
    }

    /// A straight stroke with flat ends.
    pub fn segment(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Hsla) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        if length < 1e-4 {
            return;
        }
        let (nx, ny) = (-dy / length * width / 2., dx / length * width / 2.);
        self.polygon(
            &[
                [a[0] + nx, a[1] + ny],
                [b[0] + nx, b[1] + ny],
                [b[0] - nx, b[1] - ny],
                [a[0] - nx, a[1] - ny],
            ],
            color,
        );
    }

    /// A straight stroke with round ends.
    pub fn capsule(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Hsla) {
        const STEPS: usize = 8;
        let along = (b[1] - a[1]).atan2(b[0] - a[0]);
        let end = |center: [f32; 2], from: f32| {
            (0..=STEPS).map(move |i| {
                let (sin, cos) = (from + PI * i as f32 / STEPS as f32).sin_cos();
                [center[0] + cos * width / 2., center[1] + sin * width / 2.]
            })
        };
        let points: Vec<_> = end(b, along - PI / 2.)
            .chain(end(a, along + PI / 2.))
            .collect();
        self.polygon(&points, color);
    }

    /// A filled convex polygon.
    pub fn polygon(&mut self, points: &[[f32; 2]], color: Hsla) {
        let mut path = Path::new(self.at(points[0]));
        for p in &points[1..] {
            path.line_to(self.at(*p));
        }
        self.window.paint_path(path, color);
    }

    /// A filled outline of any shape.
    pub fn outline(&mut self, points: &[Point<Pixels>], color: Hsla) {
        let points: Vec<_> = points.iter().map(|p| self.origin + *p).collect();
        let mut path = PathBuilder::fill();
        path.add_polygon(&points, true);
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    pub fn polyline(&mut self, points: &[[f32; 2]], width: f32, color: Hsla) {
        let points: Vec<_> = points.iter().map(|p| self.at(*p)).collect();
        let mut path = PathBuilder::stroke(px(width));
        path.add_polygon(&points, false);
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    /// A one-color SVG whose `canvas` units `m` takes to scene px. It is
    /// rasterized once, `rest` px wide, and only its transform moves: a new
    /// size per frame would fill GPUI's atlas.
    pub fn sprite(
        &mut self,
        path: &'static str,
        canvas: [f32; 2],
        rest: f32,
        m: TransformationMatrix,
        color: Hsla,
    ) {
        let dpr = self.window.scale_factor();
        // The sprite's own box in device px, near where it lands so that
        // GPUI, which clips by this box, doesn't leave it out.
        let w = (rest * dpr).round().max(1.);
        let h = (w * canvas[1] / canvas[0]).ceil();
        let middle = self.at(place(m, canvas[0] / 2., canvas[1] / 2.));
        let left = (f32::from(middle.x) * dpr - w / 2.).round();
        let top = (f32::from(middle.y) * dpr - h / 2.).round();
        let bounds = Bounds::new(
            point(px(left / dpr), px(top / dpr)),
            size(px(w / dpr), px(h / dpr)),
        );
        let origin = [
            f32::from(self.origin.x) * dpr,
            f32::from(self.origin.y) * dpr,
        ];
        let transform = moved(origin)
            .scale(size(dpr, dpr))
            .compose(m)
            .scale(size(canvas[0] / w, canvas[1] / h))
            .compose(moved([-left, -top]));
        self.layer(|pen| {
            let _ = pen
                .window
                .paint_svg(bounds, path.into(), None, transform, color, pen.cx);
        });
    }

    /// One letter of the wordmark; `m` takes wordmark-canvas units to px.
    pub fn glyph(
        &mut self,
        header: &Header,
        path: &'static str,
        m: TransformationMatrix,
        color: Hsla,
    ) {
        let canvas = [WORDMARK_CANVAS_WIDTH, WORDMARK_CANVAS_HEIGHT];
        self.sprite(path, canvas, WORDMARK * header.scale, m, color);
    }

    /// The raccoon without its disc, on a head of its own night with a contour
    /// that goes wherever the fur does. `placed` gives each layer's transform
    /// from badge-canvas units and its opacity, or `None` while it's away;
    /// `flash` whitens the eyes.
    pub fn face(
        &mut self,
        rest: f32,
        lids: Lids,
        flash: f32,
        placed: impl Fn(usize) -> Option<(TransformationMatrix, f32)>,
    ) {
        let canvas = [BADGE_CANVAS; 2];
        if let Some((m, alpha)) = placed(0) {
            let color = night().opacity(alpha);
            self.sprite("brand/badge/head.svg", canvas, rest, m, color);
        }
        for (i, (path, color)) in BADGE_LAYERS.into_iter().skip(1).enumerate() {
            let Some((m, alpha)) = placed(i) else {
                continue;
            };
            let color = Hsla::from(rgb(color)).opacity(alpha);
            if i != EYES || lids == Lids::Open {
                self.sprite(path, canvas, rest, m, color);
                if i == EYES && flash > 0. {
                    self.sprite(path, canvas, rest, m, white().opacity(flash));
                }
                continue;
            }
            let k = rest / BADGE_CANVAS;
            let mut lid = |x: f32, y: f32, width: f32| {
                let (a, b) = (place(m, x, y), place(m, x + 20., y));
                self.layer(|pen| pen.capsule(a, b, width * k, color));
            };
            if lids == Lids::Shut {
                lid(135., 213., 7.);
                lid(228., 213., 7.);
                continue;
            }
            lid(135., 219., 10.);
            // The right eye stays open: the same layer, right of the nose.
            let all = self.window.content_mask().bounds;
            let nose = self.at(place(m, BADGE_CANVAS / 2., 213.));
            let half = Bounds::from_corners(point(nose.x, all.top()), all.bottom_right());
            self.masked(half, |pen| pen.sprite(path, canvas, rest, m, color));
        }
    }
}
