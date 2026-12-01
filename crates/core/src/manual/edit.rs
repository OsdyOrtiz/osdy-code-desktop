//! Image editor geometry and annotation history, in original-image coordinates.

use super::{
    Capture, MAX_MARKS, Mark, Rectangle,
    preview::{FULL_IMAGE, Point, mark_segments},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Annotation {
    pub crop: Option<Rectangle>,
    pub marks: Vec<Mark>,
}

impl From<&Capture> for Annotation {
    fn from(capture: &Capture) -> Self {
        Self {
            crop: capture.crop,
            marks: capture.marks.clone(),
        }
    }
}

impl Annotation {
    pub fn next_number(&self) -> Option<u16> {
        self.marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Number { number, .. } => Some(*number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            .checked_add(1)
    }
}

#[derive(Default)]
pub struct History {
    undo: Vec<Annotation>,
    redo: Vec<Annotation>,
}

impl History {
    pub fn record(&mut self, before: Annotation) {
        self.undo.push(before);
        self.redo.clear();
    }

    pub fn undo_target(&self) -> Option<&Annotation> {
        self.undo.last()
    }

    pub fn redo_target(&self) -> Option<&Annotation> {
        self.redo.last()
    }

    pub fn undo(&mut self, current: Annotation) -> Option<Annotation> {
        let previous = self.undo.pop()?;
        self.redo.push(current);
        Some(previous)
    }

    pub fn redo(&mut self, current: Annotation) -> Option<Annotation> {
        let next = self.redo.pop()?;
        self.undo.push(current);
        Some(next)
    }
}

pub const HANDLE_RADIUS: f64 = 6.;
const MIN_SIZE: f64 = 4.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    Edge([i8; 2]),
    End(usize),
}

fn edges(rect: Rectangle) -> [[f64; 2]; 2] {
    [
        [rect.x, rect.y],
        [rect.x + rect.width, rect.y + rect.height],
    ]
}

pub fn rect_handles(rect: Rectangle) -> [(Handle, Point); 8] {
    let [start, end] = edges(rect);
    [
        [-1, -1],
        [1, -1],
        [1, 1],
        [-1, 1],
        [0, -1],
        [1, 0],
        [0, 1],
        [-1, 0],
    ]
    .map(|edge| {
        (
            Handle::Edge(edge),
            [0, 1].map(|i| match edge[i] {
                -1 => start[i],
                1 => end[i],
                _ => (start[i] + end[i]) * 0.5,
            }),
        )
    })
}

pub fn mark_handles(mark: &Mark) -> Vec<(Handle, Point)> {
    match mark {
        Mark::Rect(rect) => rect_handles(*rect).into(),
        Mark::Arrow { from, to } => vec![(Handle::End(0), *from), (Handle::End(1), *to)],
        _ => vec![],
    }
}

pub fn hit_handle(handles: &[(Handle, Point)], at: Point, size: Point) -> Option<Handle> {
    handles
        .iter()
        .find(|(_, p)| (0..2).all(|i| ((p[i] - at[i]) * size[i]).abs() <= HANDLE_RADIUS))
        .map(|(handle, _)| *handle)
}

fn px(p: Point, size: Point) -> Point {
    [p[0] * size[0], p[1] * size[1]]
}

fn distance(at: Point, [a, b]: [Point; 2]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let v = [at[0] - a[0], at[1] - a[1]];
    let length2 = d[0] * d[0] + d[1] * d[1];
    let t = if length2 > 0. {
        ((d[0] * v[0] + d[1] * v[1]) / length2).clamp(0., 1.)
    } else {
        0.
    };
    (v[0] - d[0] * t).hypot(v[1] - d[1] * t)
}

pub fn hit_mark(marks: &[Mark], at: Point, size: Point) -> Option<usize> {
    marks.iter().rposition(|mark| {
        let at_px = px(at, size);
        if let Some(label) = super::preview::Label::for_mark(mark, FULL_IMAGE, size) {
            return (0..2)
                .all(|i| (label.origin[i]..=label.origin[i] + label.size[i]).contains(&at_px[i]));
        }
        if let Mark::Rect(rect) = mark {
            let [a, b] = edges(*rect);
            if (0..2).all(|i| (a[i]..=b[i]).contains(&at[i])) {
                return true;
            }
        }
        mark_segments(mark, FULL_IMAGE, size)
            .into_iter()
            .any(|line| distance(at_px, line) <= HANDLE_RADIUS)
    })
}

#[derive(Clone, Copy, Debug)]
pub enum Drag {
    Rectangle,
    Arrow,
    Crop,
    Move(usize),
    Resize(usize, Handle),
    ResizeCrop(Handle),
}

impl Drag {
    /// Preview and commit use the same calculation against the gesture's starting snapshot.
    pub fn apply(self, base: &Annotation, from: Point, to: Point, size: Point) -> Annotation {
        let mut next = base.clone();
        let to = to.map(|v| v.clamp(0., 1.));
        let delta = [to[0] - from[0], to[1] - from[1]];
        match self {
            Self::Rectangle | Self::Crop => {
                if (0..2).all(|i| delta[i].abs() * size[i] >= MIN_SIZE) {
                    let rect = bounds(
                        [0, 1].map(|i| from[i].min(to[i])),
                        [0, 1].map(|i| from[i].max(to[i])),
                    );
                    if matches!(self, Self::Crop) {
                        next.crop = Some(rect);
                    } else if next.marks.len() < MAX_MARKS {
                        next.marks.push(Mark::Rect(rect));
                    }
                }
            }
            Self::Arrow if next.marks.len() < MAX_MARKS && long_enough(from, to, size) => {
                next.marks.push(Mark::Arrow { from, to });
            }
            Self::Arrow => {}
            Self::Move(index) => {
                if delta != [0., 0.]
                    && let Some(mark) = next.marks.get_mut(index)
                {
                    move_mark(mark, delta);
                }
            }
            Self::Resize(index, handle) => match (next.marks.get_mut(index), handle) {
                (Some(Mark::Rect(rect)), Handle::Edge(edge)) => {
                    *rect = resize(*rect, edge, delta, size)
                }
                (Some(Mark::Arrow { from, to }), Handle::End(end)) => {
                    let [tip, other] = if end == 0 { [from, to] } else { [to, from] };
                    let moved = [0, 1].map(|i| (tip[i] + delta[i]).clamp(0., 1.));
                    if long_enough(moved, *other, size) {
                        *tip = moved;
                    }
                }
                _ => {}
            },
            Self::ResizeCrop(Handle::Edge(edge)) => {
                next.crop = next.crop.map(|rect| resize(rect, edge, delta, size));
            }
            Self::ResizeCrop(Handle::End(_)) => {}
        }
        next
    }
}

fn long_enough(from: Point, to: Point, size: Point) -> bool {
    ((from[0] - to[0]) * size[0]).hypot((from[1] - to[1]) * size[1]) >= MIN_SIZE
}

fn bounds(start: Point, end: Point) -> Rectangle {
    Rectangle {
        x: start[0],
        y: start[1],
        width: end[0] - start[0],
        height: end[1] - start[1],
    }
}

fn resize(rect: Rectangle, edge: [i8; 2], delta: Point, size: Point) -> Rectangle {
    if delta == [0., 0.] {
        return rect;
    }
    let [mut a, mut b] = edges(rect);
    for i in 0..2 {
        // Existing tiny marks remain editable without jumping to a larger size.
        let min = (MIN_SIZE / size[i]).min(b[i] - a[i]);
        match edge[i] {
            -1 => a[i] = (a[i] + delta[i]).clamp(0., b[i] - min),
            1 => b[i] = (b[i] + delta[i]).clamp(a[i] + min, 1.),
            _ => {}
        }
    }
    bounds(a, b)
}

fn move_mark(mark: &mut Mark, delta: Point) {
    let limited =
        |a: Point, b: Point| [0, 1].map(|i| delta[i].clamp(-a[i].min(b[i]), 1. - a[i].max(b[i])));
    let offset = |p: Point, delta: Point| [0, 1].map(|i| (p[i] + delta[i]).clamp(0., 1.));
    match mark {
        Mark::Rect(rect) => {
            rect.x = (rect.x + delta[0]).clamp(0., 1. - rect.width);
            rect.y = (rect.y + delta[1]).clamp(0., 1. - rect.height);
        }
        Mark::Arrow { from, to } => {
            let delta = limited(*from, *to);
            *from = offset(*from, delta);
            *to = offset(*to, delta);
        }
        Mark::Text { at, .. } | Mark::Number { at, .. } => *at = offset(*at, delta),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_edits_hit_topmost_clamp_and_keep_the_opposite_edge() {
        let size = [256., 128.];
        let base = Annotation::default();
        assert_eq!(
            Drag::Rectangle.apply(&base, [0.25; 2], [0.251; 2], size),
            base
        );
        let rect = Drag::Rectangle.apply(&base, [0.25; 2], [0.75; 2], size);
        let arrow = Drag::Arrow.apply(&rect, [0.25, 0.5], [0.75, 0.5], size);
        assert_eq!(hit_mark(&arrow.marks, [0.5, 0.5], size), Some(1));
        assert_eq!(hit_mark(&arrow.marks, [0.125; 2], size), None);
        let resized =
            Drag::Resize(0, Handle::Edge([1, 0])).apply(&arrow, [0.75, 0.5], [0., 0.5], size);
        assert_eq!(
            resized.marks[0],
            Mark::Rect(bounds([0.25; 2], [0.25 + MIN_SIZE / 256., 0.75]))
        );
        let moved = Drag::Move(1).apply(&arrow, [0.5; 2], [2., -1.], size);
        assert_eq!(
            moved.marks[1],
            Mark::Arrow {
                from: [0.5, 0.],
                to: [1., 0.]
            }
        );
        let same = Drag::Resize(1, Handle::End(1)).apply(&arrow, [0.75, 0.5], [0.25, 0.5], size);
        assert_eq!(same, arrow);
    }

    #[test]
    fn history_undo_redo_and_branch_keep_crop_and_marks_together() {
        let empty = Annotation::default();
        let marked = Drag::Arrow.apply(&empty, [0.25; 2], [0.5; 2], [128.; 2]);
        let cropped = Drag::Crop.apply(&marked, [0.25; 2], [0.75; 2], [128.; 2]);
        let mut history = History::default();
        history.record(empty.clone());
        history.record(marked.clone());
        assert_eq!(history.undo(cropped.clone()), Some(marked.clone()));
        assert_eq!(history.undo(marked.clone()), Some(empty.clone()));
        assert_eq!(history.redo(empty.clone()), Some(marked));
        history.record(empty);
        assert_eq!(history.redo(cropped), None);
    }
}
