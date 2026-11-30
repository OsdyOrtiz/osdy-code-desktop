use super::{Mark, Rectangle};

type Point = [f64; 2];

pub const FULL_IMAGE: Rectangle = Rectangle {
    x: 0.,
    y: 0.,
    width: 1.,
    height: 1.,
};

/// Visible segments of a mark, in preview pixels relative to its top-left corner.
pub fn mark_segments(mark: Mark, crop: Rectangle, size: Point) -> Vec<[Point; 2]> {
    let map = |[x, y]: Point| {
        [
            (x - crop.x) / crop.width * size[0],
            (y - crop.y) / crop.height * size[1],
        ]
    };
    let segments = match mark {
        Mark::Rect(rect) => {
            let (x, y) = (rect.x, rect.y);
            let (right, bottom) = (x + rect.width, y + rect.height);
            let [a, b, c, d] = [[x, y], [right, y], [right, bottom], [x, bottom]].map(map);
            [Some([a, b]), Some([b, c]), Some([c, d]), Some([d, a])]
        }
        Mark::Arrow { from, to } => {
            let (from, to) = (map(from), map(to));
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let length = dx.hypot(dy);
            if length == 0. || !length.is_finite() {
                return Vec::new();
            }
            // Keep the head proportional on short arrows and at most 8 px long.
            let head = 8_f64.min(length * 0.5);
            let (x, y) = (dx / length * head, dy / length * head);
            let base = [to[0] - x, to[1] - y];
            let left = [base[0] - y * 0.5, base[1] + x * 0.5];
            let right = [base[0] + y * 0.5, base[1] - x * 0.5];
            [Some([from, to]), Some([left, to]), Some([right, to]), None]
        }
    };
    segments
        .into_iter()
        .flatten()
        .filter_map(|[from, to]| clip(from, to, size))
        .collect()
}

fn clip(from: Point, to: Point, size: Point) -> Option<[Point; 2]> {
    let mut start: f64 = 0.;
    let mut end: f64 = 1.;
    let axis = |i: usize| to[i] - from[i];
    // Intersect the line's parameter range with the visible interval on each axis.
    for i in 0..2 {
        let delta = axis(i);
        if !delta.is_finite() {
            return None;
        }
        if delta == 0. {
            if !(0. ..=size[i]).contains(&from[i]) {
                return None;
            }
            continue;
        }
        let (a, b) = (-from[i] / delta, (size[i] - from[i]) / delta);
        start = start.max(a.min(b));
        end = end.min(a.max(b));
    }
    (start < end)
        .then(|| [start, end].map(|t| [0, 1].map(|i| (from[i] + t * axis(i)).clamp(0., size[i]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: Rectangle = FULL_IMAGE;
    const CROP: Rectangle = rect(0.25, 0.25, 0.5, 0.5);
    const SIZE: Point = [128., 64.];

    const fn rect(x: f64, y: f64, width: f64, height: f64) -> Rectangle {
        Rectangle {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn manual_preview_maps_marks_without_crop() {
        assert_eq!(
            mark_segments(Mark::Rect(CROP), FULL, SIZE),
            [
                [[32., 16.], [96., 16.]],
                [[96., 16.], [96., 48.]],
                [[96., 48.], [32., 48.]],
                [[32., 48.], [32., 16.]],
            ]
        );
    }

    #[test]
    fn manual_preview_maps_marks_relative_to_crop() {
        let mark = Mark::Rect(rect(0.375, 0.375, 0.25, 0.25));
        assert_eq!(
            mark_segments(mark, CROP, SIZE),
            mark_segments(Mark::Rect(CROP), FULL, SIZE)
        );
        assert_eq!(
            mark_segments(mark, CROP, SIZE).first(),
            Some(&[[32., 16.], [96., 16.]])
        );
    }

    #[test]
    fn manual_preview_clips_partial_marks_without_adding_an_outline_at_the_edge() {
        let mark = Mark::Rect(rect(0.125, 0.375, 0.375, 0.5));
        assert_eq!(
            mark_segments(mark, CROP, SIZE),
            [[[0., 16.], [64., 16.]], [[64., 16.], [64., 64.]],]
        );
        let arrow = Mark::Arrow {
            from: [0., 0.5],
            to: [1., 0.5],
        };
        assert_eq!(mark_segments(arrow, CROP, SIZE), [[[0., 32.], [128., 32.]]]);
    }

    #[test]
    fn manual_preview_omits_marks_fully_outside_the_crop() {
        let outside = Mark::Rect(rect(0., 0., 0.125, 0.125));
        assert!(mark_segments(outside, CROP, SIZE).is_empty());
        let enclosing = Mark::Rect(FULL);
        assert!(mark_segments(enclosing, CROP, SIZE).is_empty());
        let arrow = Mark::Arrow {
            from: [0., 0.125],
            to: [1., 0.125],
        };
        assert!(mark_segments(arrow, CROP, SIZE).is_empty());
    }

    #[test]
    fn manual_preview_arrow_head_uses_display_pixels_and_points_to_original_tip() {
        let mark = Mark::Arrow {
            from: [0.5, 0.75],
            to: [0.5, 0.25],
        };
        assert_eq!(
            mark_segments(mark, FULL, SIZE),
            [
                [[64., 48.], [64., 16.]],
                [[68., 24.], [64., 16.]],
                [[60., 24.], [64., 16.]],
            ]
        );
        let mark = Mark::Arrow {
            from: [0.25, 0.5],
            to: [0.75, 0.5],
        };
        assert_eq!(
            mark_segments(mark, FULL, SIZE),
            [
                [[32., 32.], [96., 32.]],
                [[88., 36.], [96., 32.]],
                [[88., 28.], [96., 32.]],
            ]
        );
    }
}
