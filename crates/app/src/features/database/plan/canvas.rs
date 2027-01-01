//! Where a plan's diagram is seen: its steps' places, panning and zooming it,
//! and the arrows painted under the steps. Its units are px at 100 %.

use std::cell::Cell;
use std::rc::Rc;

use gentle_core::sql::plan::{Operator, Statement};
use gpui_kit::*;

use crate::shared::ui;

pub(super) const WIDTH: f32 = 138.;
/// The result's, which says less.
const RESULT_WIDTH: f32 = 92.;
pub(super) const HEIGHT: f32 = 136.;
const GAP_X: f32 = 34.;
const GAP_Y: f32 = 18.;
/// Over the first row, for what the costliest step is called.
const TOP: f32 = 24.;
/// Around the diagram.
const SIDE: f32 = 14.;
const ABOVE: f32 = 4.;
const BELOW: f32 = 6.;
/// Under this it isn't read: a larger plan is panned.
pub(super) const LEAST_FIT: f32 = 0.84;
const LEAST: f32 = 0.4;
const MOST: f32 = 1.6;
/// A press that moves less than this, in px, is a click.
const SLOP: f32 = 5.;
/// Between the arrows that reach a step one under another.
const SLOT: f32 = 34.;
const CORNER: f32 = 7.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Rect {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

impl Rect {
    fn touches(&self, other: &Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

pub(super) fn place(step: &Operator) -> Rect {
    let (x, w) = match step.column {
        0 => (0., RESULT_WIDTH),
        column => (
            RESULT_WIDTH + GAP_X + (column - 1) as f32 * (WIDTH + GAP_X),
            WIDTH,
        ),
    };
    Rect {
        x,
        y: TOP + step.row as f32 * (HEIGHT + GAP_Y),
        w,
        h: HEIGHT,
    }
}

fn size_of(statement: &Statement) -> (f32, f32) {
    let places = statement.operators.iter().map(place);
    places.fold((0., 0.), |(w, h), place| {
        (
            f32::max(w, place.x + place.w),
            f32::max(h, place.y + HEIGHT),
        )
    })
}

/// From a step to the one its rows go to, at its left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Arrow {
    from: (f32, f32),
    to: (f32, f32),
    width: f32,
    hot: bool,
}

impl Arrow {
    fn new(statement: &Statement, step: &Operator) -> Option<Self> {
        let parent = &statement.operators[step.parent?];
        let (from, to) = (place(step), place(parent));
        let gaps = parent.children.len().saturating_sub(1).max(1) as f32;
        let slot = SLOT.min((HEIGHT / 2. - SIDE) / gaps);
        Some(Self {
            from: (from.x, from.y + HEIGHT / 2.),
            to: (to.x + to.w, to.y + HEIGHT / 2. + step.slot as f32 * slot),
            width: 1.5 + f32::from(step.thickness),
            hot: step.hot,
        })
    }

    fn bounds(&self) -> Rect {
        let (left, right) = (self.to.0, self.from.0);
        let (top, bottom) = (self.from.1.min(self.to.1), self.from.1.max(self.to.1));
        let edge = self.width + 8.;
        Rect {
            x: left,
            y: top - edge,
            w: right - left,
            h: bottom - top + edge * 2.,
        }
    }

    fn paint(&self, at: impl Fn(f32, f32) -> Point<Pixels>, scale: f32, window: &mut Window) {
        let color = match self.hot {
            true => ui::danger(),
            false => ui::screen_bg().blend(ui::fg().opacity(0.42)),
        };
        let ((x1, y1), (x2, y2)) = (self.from, self.to);
        let half = self.width / 2. + 4.;
        let neck = x2 + half * 1.4;
        let middle = neck + CORNER;
        let mut line = PathBuilder::stroke(px(self.width * scale));
        line.move_to(at(x1, y1));
        let down = y1 - y2;
        if down.abs() < 1. {
            line.line_to(at(neck, y2));
        } else {
            let corner = CORNER.min(down.abs() / 2.).copysign(down);
            line.line_to(at((middle + CORNER).min(x1), y1));
            line.curve_to(at(middle, y1 - corner), at(middle, y1));
            line.line_to(at(middle, y2 + corner));
            line.curve_to(at(neck, y2), at(middle, y2));
        }
        if let Ok(line) = line.build() {
            window.paint_path(line, color);
        }
        let mut head = PathBuilder::fill();
        head.move_to(at(x2 + 1., y2));
        head.line_to(at(x2 + half * 1.5 + 1., y2 - half));
        head.line_to(at(x2 + half * 1.5 + 1., y2 + half));
        head.close();
        if let Ok(head) = head.build() {
            window.paint_path(head, color);
        }
    }
}

struct Drag {
    from: Point<Pixels>,
    pan: Point<f32>,
}

pub(super) struct Canvas {
    /// In px, from its top-left.
    pan: Point<f32>,
    pub(super) zoom: f32,
    /// The last thing it was asked for: a change of size fits it again.
    fitted: bool,
    drag: Option<Drag>,
    /// The last press moved it: its end is no click.
    pub(super) dragged: bool,
    /// As last drawn, and as it was prepared for.
    pub(super) bounds: Rc<Cell<Bounds<Pixels>>>,
    seen: Size<Pixels>,
    /// What the details cover at its right, in px at 100 %.
    covered: f32,
    /// The size of the window's letters, as it was prepared.
    pub(super) rem: Pixels,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            pan: Point::default(),
            zoom: 1.,
            fitted: true,
            drag: None,
            dragged: false,
            bounds: Rc::default(),
            seen: Size::default(),
            covered: 0.,
            rem: px(16.),
        }
    }
}

impl Canvas {
    fn scale(&self, rem: Pixels) -> f32 {
        self.zoom * f32::from(rem) / 16.
    }

    /// Of the canvas that is seen, in px.
    fn view(&self, rem: Pixels) -> (f32, f32) {
        let unit = f32::from(rem) / 16.;
        let width = f32::from(self.seen.width) - self.covered * unit;
        (width.max(1.), f32::from(self.seen.height).max(1.))
    }

    /// Before drawing: fit it again when its size isn't the one it had.
    pub(super) fn prepare(
        &mut self,
        statement: &Statement,
        selected: usize,
        covered: f32,
        rem: Pixels,
    ) {
        let size = self.bounds.get().size;
        if (size, covered, rem) == (self.seen, self.covered, self.rem) {
            return;
        }
        (self.seen, self.covered, self.rem) = (size, covered, rem);
        if self.fitted {
            self.fit(statement, selected, rem);
        } else {
            self.reveal(statement, selected, rem);
        }
    }

    /// All of it, as long as it can be read, and the step selected in sight.
    pub(super) fn fit(&mut self, statement: &Statement, selected: usize, rem: Pixels) {
        let (width, height) = size_of(statement);
        let unit = f32::from(rem) / 16.;
        let (w, h) = self.view(rem);
        let fits = ((w / unit - SIDE * 2.) / width).min((h / unit - ABOVE - BELOW) / height);
        self.zoom = fits.clamp(LEAST_FIT, 1.);
        self.fitted = true;
        self.pan = Point::default();
        self.reveal(statement, selected, rem);
    }

    /// Move the least that shows the step whole.
    pub(super) fn reveal(&mut self, statement: &Statement, step: usize, rem: Pixels) {
        let Some(step) = statement.operators.get(step) else {
            return;
        };
        let (at, s, (w, h)) = (place(step), self.scale(rem), self.view(rem));
        let axis = |pan: f32, start: f32, end: f32, before: f32, after: f32, view: f32| {
            let pan = pan.min(view - after - end * s);
            pan.max(before - start * s)
        };
        self.pan.x = axis(self.pan.x, at.x, at.x + at.w, 24., SIDE, w);
        self.pan.y = axis(self.pan.y, at.y, at.y + at.h, 28., 8., h);
        self.keep_in(statement, rem);
    }

    /// Never past the diagram's edges; one that fits stays in the middle.
    fn keep_in(&mut self, statement: &Statement, rem: Pixels) {
        let ((width, height), s, (w, h)) = (size_of(statement), self.scale(rem), self.view(rem));
        let (width, height) = (width * s, height * s);
        self.pan.x = match width + SIDE * 2. <= w {
            true => (w - width) / 2.,
            false => self.pan.x.clamp(w - SIDE - width, SIDE),
        };
        self.pan.y = match height + ABOVE + BELOW <= h {
            true => ABOVE,
            false => self.pan.y.clamp(h - BELOW - height, ABOVE),
        };
    }

    /// Zoom with the point under `position`, or the middle, still.
    pub(super) fn zoom_to(
        &mut self,
        zoom: f32,
        position: Option<Point<Pixels>>,
        statement: &Statement,
        rem: Pixels,
    ) {
        let (w, h) = self.view(rem);
        let anchor = match position.map(|position| position - self.bounds.get().origin) {
            Some(local) => point(f32::from(local.x), f32::from(local.y)),
            None => point(w / 2., h / 2.),
        };
        let before = self.scale(rem);
        let world = point(
            (anchor.x - self.pan.x) / before,
            (anchor.y - self.pan.y) / before,
        );
        self.zoom = zoom.clamp(LEAST, MOST);
        self.fitted = false;
        let s = self.scale(rem);
        self.pan = point(anchor.x - world.x * s, anchor.y - world.y * s);
        self.keep_in(statement, rem);
    }

    pub(super) fn pan_by(&mut self, delta: Point<Pixels>, statement: &Statement, rem: Pixels) {
        self.pan.x += f32::from(delta.x);
        self.pan.y += f32::from(delta.y);
        self.keep_in(statement, rem);
    }

    pub(super) fn press(&mut self, position: Point<Pixels>) {
        self.dragged = false;
        self.drag = Some(Drag {
            from: position,
            pan: self.pan,
        });
    }

    /// Whether it moved.
    pub(super) fn drag(
        &mut self,
        position: Point<Pixels>,
        statement: &Statement,
        rem: Pixels,
    ) -> bool {
        let Some(drag) = &self.drag else {
            return false;
        };
        let d = position - drag.from;
        self.dragged |= f32::from(d.x).hypot(f32::from(d.y)) > SLOP;
        if self.dragged {
            self.pan = drag.pan;
            self.pan_by(d, statement, rem);
        }
        self.dragged
    }

    pub(super) fn release(&mut self) {
        self.drag = None;
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.drag.is_some() && self.dragged
    }

    /// Where a step is drawn, in px from the canvas.
    pub(super) fn at(&self, place: Rect, rem: Pixels) -> (Pixels, Pixels) {
        let s = self.scale(rem);
        (px(place.x * s + self.pan.x), px(place.y * s + self.pan.y))
    }

    fn visible(&self, rem: Pixels) -> Rect {
        let s = self.scale(rem);
        Rect {
            x: -self.pan.x / s,
            y: -self.pan.y / s,
            w: f32::from(self.seen.width) / s,
            h: f32::from(self.seen.height) / s,
        }
    }

    /// The steps in sight, by their place among the statement's.
    pub(super) fn steps(&self, statement: &Statement, rem: Pixels) -> Vec<usize> {
        let visible = self.visible(rem);
        let steps = statement.operators.iter().enumerate();
        steps
            .filter(|(_, step)| {
                let place = place(step);
                // With the name over the costliest.
                let whole = Rect {
                    y: place.y - TOP,
                    h: place.h + TOP,
                    ..place
                };
                whole.touches(&visible)
            })
            .map(|(at, _)| at)
            .collect()
    }

    /// The arrows in sight, those of the costliest path over the rest.
    pub(super) fn arrows(&self, statement: &Statement, rem: Pixels) -> Vec<Arrow> {
        let visible = self.visible(rem);
        let arrows = statement.operators.iter();
        let arrows = arrows.filter_map(|step| Arrow::new(statement, step));
        let mut arrows: Vec<_> = arrows
            .filter(|arrow| arrow.bounds().touches(&visible))
            .collect();
        arrows.sort_by_key(|arrow| arrow.hot);
        arrows
    }

    /// Paints what is under the steps, and hears how large it is.
    pub(super) fn painter(&self, statement: &Statement, rem: Pixels) -> impl IntoElement + use<> {
        let (arrows, pan, scale) = (self.arrows(statement, rem), self.pan, self.scale(rem));
        let (cell, seen) = (self.bounds.clone(), self.seen);
        canvas(
            move |bounds, window, _| {
                cell.set(bounds);
                // It was prepared for another size.
                if bounds.size != seen {
                    ui::request_animation_frame(window);
                }
            },
            move |bounds, (), window, _| {
                let at = |x: f32, y: f32| {
                    bounds.origin + point(px(x * scale + pan.x), px(y * scale + pan.y))
                };
                for arrow in &arrows {
                    arrow.paint(at, scale, window);
                }
            },
        )
        .absolute()
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use gentle_core::sql::plan::Statement;
    // Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
    use gpui_kit::{Bounds, Pixels, Point, point, px, size};

    use super::{Arrow, Canvas, HEIGHT, LEAST, LEAST_FIT, SIDE, place};
    use crate::features::database::plan::tests::{deep, overdue};

    const REM: Pixels = px(16.);

    fn seen(width: f32, height: f32) -> Canvas {
        let canvas = Canvas::default();
        canvas.bounds.set(Bounds {
            origin: Point::default(),
            size: size(px(width), px(height)),
        });
        canvas
    }

    /// Whether a step is whole in sight.
    fn shows(canvas: &Canvas, statement: &Statement, step: usize) -> bool {
        let place = place(&statement.operators[step]);
        let (visible, s) = (canvas.visible(REM), canvas.scale(REM));
        let covered = canvas.covered / s;
        place.x >= visible.x
            && place.y >= visible.y
            && place.x + place.w <= visible.x + visible.w - covered
            && place.y + place.h <= visible.y + visible.h
    }

    #[test]
    fn it_fits_while_it_can_be_read_and_then_shows_what_is_selected() {
        let plan = overdue();
        let statement = &plan.statements[0];
        let mut canvas = seen(2000., 900.);
        canvas.prepare(statement, statement.top, 0., REM);
        assert_eq!(canvas.zoom, 1.);
        assert_eq!(
            canvas.steps(statement, REM).len(),
            statement.operators.len()
        );

        let mut canvas = seen(400., 300.);
        canvas.prepare(statement, statement.top, 0., REM);
        assert_eq!(canvas.zoom, LEAST_FIT);
        assert!(shows(&canvas, statement, statement.top));
        assert!(!shows(&canvas, statement, 0));
        // The details over it leave it in sight.
        canvas.prepare(statement, statement.top, 200., REM);
        assert!(shows(&canvas, statement, statement.top));
        canvas.reveal(statement, 0, REM);
        assert!(shows(&canvas, statement, 0));

        // Once it was zoomed, another size leaves it as it is.
        canvas.zoom_to(1.2, None, statement, REM);
        canvas.bounds.set(Bounds {
            origin: Point::default(),
            size: size(px(900.), px(500.)),
        });
        canvas.prepare(statement, 0, 0., REM);
        assert_eq!(canvas.zoom, 1.2);
        canvas.zoom_to(0., None, statement, REM);
        assert_eq!(canvas.zoom, LEAST);
    }

    #[test]
    fn a_large_plan_draws_only_what_is_in_sight() {
        let plan = deep(500);
        let statement = &plan.statements[0];
        assert!(statement.operators.len() > 500);
        let mut canvas = seen(900., 400.);
        for step in [statement.top, 250, 0] {
            canvas.prepare(statement, step, 0., REM);
            canvas.reveal(statement, step, REM);
            let (steps, arrows) = (canvas.steps(statement, REM), canvas.arrows(statement, REM));
            assert!(steps.contains(&step) && steps.len() < 20, "{}", steps.len());
            assert!(!arrows.is_empty() && arrows.len() < 20);
        }
    }

    #[test]
    fn a_press_that_moves_pans_and_stops_at_the_edges() {
        let plan = deep(50);
        let statement = &plan.statements[0];
        let mut canvas = seen(600., 300.);
        canvas.prepare(statement, 25, 0., REM);
        let before = canvas.pan;
        canvas.press(point(px(100.), px(100.)));
        assert!(!canvas.drag(point(px(103.), px(100.)), statement, REM));
        assert!(canvas.drag(point(px(140.), px(100.)), statement, REM));
        assert_eq!(canvas.pan.x, before.x + 40.);
        canvas.drag(point(px(1e6), px(100.)), statement, REM);
        assert_eq!(canvas.pan.x, SIDE);
        canvas.release();
        assert!(canvas.dragged && !canvas.is_dragging());
        canvas.press(point(px(0.), px(0.)));
        assert!(!canvas.dragged);
    }

    #[test]
    fn the_arrows_that_reach_a_step_keep_apart_inside_it() {
        let plan = overdue();
        let statement = &plan.statements[0];
        for step in &statement.operators[1..] {
            let arrow = Arrow::new(statement, step).unwrap();
            let parent = place(&statement.operators[step.parent.unwrap()]);
            assert!(arrow.to.1 > parent.y && arrow.to.1 < parent.y + HEIGHT);
            assert!(arrow.to.0 < arrow.from.0);
        }
        assert!(Arrow::new(statement, &statement.operators[0]).is_none());
    }
}
