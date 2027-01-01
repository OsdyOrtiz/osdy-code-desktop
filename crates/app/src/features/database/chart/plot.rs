//! A chart laid out for a size, as shapes that go to the window or to a
//! picture: both show the same.
//!
//! Not `genui`'s painter: that one goes with its panels, which grow in, always
//! have a value and never lie down. What both need, the axis, is
//! `gentle_core`'s.

use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use gentle_core::genui::chart::Axis;
use gentle_core::i18n::Language;
use gentle_core::sql::chart::{Amount, Chart, Kind, short};
use gpui_kit::*;

use super::super::results::preview;
use crate::shared::ui;

/// In px at 100 %, as everything here before `s`: the text, and the height of
/// what is under the plot.
pub(super) const TEXT: f32 = 11.;
pub(super) const FOOT: f32 = 20.;
/// The most a name takes beside its bar, and a series' at the end of its line.
const NAME: f32 = 190.;
const END: f32 = 140.;
/// The least room between two marks for them to be drawn on a line.
const MARKED: f32 = 18.;

/// The theme's colors for it.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub(super) text: Hsla,
    pub(super) muted: Hsla,
    line: Hsla,
    zero: Hsla,
    hot: Hsla,
    pub(super) tones: [Hsla; 4],
}

impl Look {
    pub(super) fn now() -> Self {
        let on = Self::ground();
        Self {
            text: ui::fg(),
            muted: ui::muted(),
            line: ui::border(),
            zero: ui::input(),
            hot: ui::surface_hover(),
            // The accent and the blue are close in many themes: far apart.
            tones: [ui::accent(), ui::teal(), ui::warning(), ui::info()]
                .map(|tone| ui::ink_on(tone, on)),
        }
    }

    /// What it is over, without what a theme shows through.
    pub(super) fn ground() -> Hsla {
        ui::popover_bg().blend(ui::well())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Side {
    Start,
    Middle,
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Shape {
    Box {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        round: f32,
        color: Hsla,
    },
    Stroke {
        points: Vec<(f32, f32)>,
        width: f32,
        color: Hsla,
    },
    /// Each series has a form of its own: the color isn't all that tells them.
    Mark {
        series: usize,
        x: f32,
        y: f32,
        r: f32,
        color: Hsla,
    },
    Text {
        /// Where `side` is, and its middle.
        x: f32,
        y: f32,
        side: Side,
        text: String,
        size: f32,
        bold: bool,
        color: Hsla,
    },
}

/// How wide a text is, in bold or not, at [`TEXT`].
pub(super) type Measure<'a> = &'a dyn Fn(&str, bool) -> f32;

/// `text` up to `width`.
pub(super) fn cut(text: &str, width: f32, bold: bool, measure: Measure) -> String {
    let mut text = preview(text);
    let mut now = measure(&text, bold);
    while now > width && text.chars().count() > 1 {
        let all = text.chars().count();
        let keep = (all as f32 * width / now) as usize;
        text = text.chars().take(keep.clamp(1, all - 1) - 1).collect();
        text = format!("{}…", text.trim_end_matches('…').trim_end());
        if text.chars().count() == 1 {
            break;
        }
        now = measure(&text, bold);
    }
    text
}

pub(super) struct Plot {
    pub(super) chart: Arc<Chart>,
    kind: Kind,
    /// The Y's, as they are written.
    names: Vec<String>,
    pub(super) language: Language,
    /// What it was laid out for, and its px for each one at 100 %.
    pub(super) size: (f32, f32),
    pub(super) s: f32,
    axis: Axis,
    /// Around where the values are.
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    /// What each point takes: of the height of horizontal bars, or of the width.
    step: f32,
    /// Of each Y, the points that are drawn.
    outlines: Vec<Vec<usize>>,
    /// Points from one written in the axis to the next.
    every: usize,
}

impl Plot {
    pub(super) fn new(
        chart: Arc<Chart>,
        kind: Kind,
        names: Vec<String>,
        size: (f32, f32),
        s: f32,
        language: Language,
        measure: Measure,
    ) -> Self {
        let count = chart.points.len().max(1);
        let series = names.len();
        let (width, height) = size;
        let (top, left, right, bottom, step, axis);
        let mut every = 1;
        if kind == Kind::Horizontal {
            axis = chart.axis((width / s / 130.).clamp(2., 6.) as usize);
            (top, bottom) = (4. * s, FOOT * s);
            let least = series as f32 * 9. + 8.;
            let fits = (height - top - bottom) / count as f32;
            step = fits.min(30. * s).max(least * s);
            // The longest, near enough, without measuring them all.
            let mut labels: Vec<_> = (0..chart.points.len())
                .map(|at| chart.label(at, language))
                .collect();
            labels.sort_by_key(|label| std::cmp::Reverse(label.chars().count()));
            let widths = labels.iter().take(12).map(|l| measure(&preview(l), false));
            let most = (NAME * s).min(width / 3.);
            left = (widths.fold(0., f32::max) + 14. * s).min(most);
            // The value is written after a lone bar.
            right = if series == 1 { 64. } else { 24. } * s;
        } else {
            axis = chart.axis((height / s / 52.).clamp(2., 5.) as usize);
            let ticks = axis.ticks.iter();
            let ticks = ticks.map(|tick| measure(&short(language, *tick), false));
            left = ticks.fold(0., f32::max) + 12. * s;
            let ends = names.iter().map(|name| measure(name, true));
            right = match kind == Kind::Line && series > 1 {
                true => ends.fold(0., f32::max).min(END * s) + 14. * s,
                false => 8. * s,
            };
            let dates = !chart.points.is_empty() && chart.year(0).is_some();
            top = 10. * s;
            bottom = if dates { 34. } else { 22. } * s;
            step = ((width - left - right) / count as f32).max(f32::MIN_POSITIVE);
            // Names are cut to what there is; a date or a number, never.
            let written = |at| measure(&chart.tick(at, language), false) + 14. * s;
            let ends = match chart.points.is_empty() {
                true => 0.,
                false => written(0).max(written(count - 1)).max(44. * s),
            };
            let number = |at| chart.tick(at, language).parse::<f64>().is_ok();
            let room = match dates || ends > 0. && number(count - 1) {
                true => ends,
                false => 78. * s,
            };
            every = (room / step).ceil().max(1.) as usize;
        }
        let most = ((width - left - right) / s).max(2.) as usize;
        let outlines = (0..series)
            .map(|y| match kind {
                Kind::Horizontal => Vec::new(),
                _ => chart.outline(y, most),
            })
            .collect();
        Self {
            chart,
            kind,
            names,
            language,
            size,
            s,
            axis,
            left,
            right,
            top,
            bottom,
            step,
            outlines,
            every,
        }
    }

    pub(super) fn kind(&self) -> Kind {
        self.kind
    }

    pub(super) fn is_horizontal(&self) -> bool {
        self.kind == Kind::Horizontal
    }

    /// The height of every horizontal bar, which the axis goes under; else, the plot's.
    pub(super) fn height(&self) -> f32 {
        match self.is_horizontal() {
            true => self.top + self.step * self.chart.points.len() as f32,
            false => self.size.1,
        }
    }

    fn x(&self, value: f64) -> f32 {
        let width = (self.size.0 - self.left - self.right).max(0.);
        self.left + width * self.axis.fraction(value)
    }

    fn y(&self, value: f64) -> f32 {
        let height = (self.size.1 - self.top - self.bottom).max(0.);
        self.top + height * (1. - self.axis.fraction(value))
    }

    /// The middle of a point's place.
    fn middle(&self, point: usize) -> f32 {
        let start = match self.is_horizontal() {
            true => self.top,
            false => self.left,
        };
        start + self.step * (point as f32 + 0.5)
    }

    /// Where a horizontal bar's row is, from the first's.
    pub(super) fn row(&self, point: usize) -> Range<f32> {
        let y = self.top + self.step * point as f32;
        y..y + self.step
    }

    /// The point at a place of the plot.
    pub(super) fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let along = match self.is_horizontal() {
            true => y - self.top,
            false if x <= self.size.0 - self.right => x - self.left,
            false => return None,
        };
        let at = (along / self.step) as usize;
        (along >= 0. && at < self.chart.points.len()).then_some(at)
    }

    fn numbers(&self, point: usize) -> impl Iterator<Item = f64> {
        let amounts = self.chart.points[point].y.iter().flatten();
        amounts.copied().map(Amount::number)
    }

    /// Where a point's largest value ends: what it says goes beside.
    pub(super) fn end(&self, point: usize) -> (f32, f32) {
        let most = self.numbers(point).reduce(f64::max).unwrap_or(0.);
        match self.is_horizontal() {
            true => (self.x(most), self.middle(point)),
            false => (self.middle(point), self.y(most)),
        }
    }

    fn text(&self, x: f32, y: f32, side: Side, text: String, color: Hsla) -> Shape {
        Shape::Text {
            x,
            y,
            side,
            text,
            size: TEXT * self.s,
            bold: false,
            color,
        }
    }

    /// What is drawn, of horizontal bars those between two heights.
    pub(super) fn shapes(
        &self,
        seen: Range<f32>,
        hot: Option<usize>,
        look: &Look,
        measure: Measure,
    ) -> Vec<Shape> {
        if self.chart.points.is_empty() {
            return Vec::new();
        }
        match self.is_horizontal() {
            true => self.lying(seen, hot, look, measure),
            false => self.standing(hot, look, measure),
        }
    }

    fn rule(&self, tick: f64, look: &Look) -> Hsla {
        if tick == 0. { look.zero } else { look.line }
    }

    /// Under the horizontal bars, where it stays while they scroll.
    pub(super) fn foot(&self, look: &Look) -> Vec<Shape> {
        let ticks = self.axis.ticks.iter();
        let text = |tick: &f64| {
            let text = short(self.language, *tick);
            let y = FOOT * self.s / 2.;
            self.text(self.x(*tick), y, Side::Middle, text, look.muted)
        };
        ticks.map(text).collect()
    }

    fn lying(
        &self,
        seen: Range<f32>,
        hot: Option<usize>,
        look: &Look,
        measure: Measure,
    ) -> Vec<Shape> {
        let s = self.s;
        let all = self.chart.points.len();
        let place = |y: f32| ((y - self.top) / self.step).max(0.) as usize;
        let rows = place(seen.start).min(all)..(place(seen.end) + 1).min(all);
        let (mut under, mut over) = (Vec::new(), Vec::new());
        // What each row writes after its bar, for the lines to go around.
        let mut written = Vec::new();
        for at in rows.clone() {
            let middle = self.middle(at);
            if hot == Some(at) {
                under.push(Shape::Box {
                    x: 0.,
                    y: middle - self.step / 2.,
                    w: self.size.0,
                    h: self.step,
                    round: 6. * s,
                    color: look.hot,
                });
            }
            let label = self.chart.label(at, self.language);
            let label = cut(&label, self.left - 12. * s, false, measure);
            over.push(self.text(self.left - 10. * s, middle, Side::End, label, look.text));
            let point = &self.chart.points[at].y;
            let thick = (16. * s).min((self.step - 7. * s) / point.len() as f32);
            let mut y = middle - thick * point.len() as f32 / 2.;
            let gap = if point.len() > 1 { s } else { 0. };
            for (series, amount) in point.iter().enumerate() {
                if let Some(amount) = *amount {
                    let value = amount.number();
                    let (from, to) = (self.x(value.min(0.)), self.x(value.max(0.)));
                    over.push(Shape::Box {
                        x: from,
                        y,
                        w: (to - from).max(s),
                        h: thick - gap,
                        round: 2. * s,
                        color: look.tones[series % look.tones.len()],
                    });
                    if point.len() == 1 {
                        // After the longest bar there is no more than this.
                        let room = self.right - 7. * s;
                        let text = Some(amount.full(self.language))
                            .filter(|whole| measure(whole, false) <= room)
                            .unwrap_or_else(|| short(self.language, value));
                        let x = to + 7. * s;
                        written.push((x..x + measure(&text, false), middle));
                        over.push(self.text(x, middle, Side::Start, text, look.muted));
                    }
                }
                y += thick;
            }
        }
        let (from, to) = (
            self.top + self.step * rows.start as f32,
            self.top + self.step * rows.end as f32,
        );
        for tick in &self.axis.ticks {
            let (x, color) = (self.x(*tick), self.rule(*tick, look));
            let mut line = |from: f32, to: f32| {
                under.push(Shape::Box {
                    x,
                    y: from,
                    w: 1.,
                    h: (to - from).max(0.),
                    round: 0.,
                    color,
                });
            };
            let mut start = from;
            for (across, middle) in &written {
                if across.contains(&x) {
                    line(start, middle - 8. * s);
                    start = middle + 8. * s;
                }
            }
            line(start, to);
        }
        under.extend(over);
        under
    }

    fn standing(&self, hot: Option<usize>, look: &Look, measure: Measure) -> Vec<Shape> {
        let s = self.s;
        let (width, height) = self.size;
        let floor = height - self.bottom;
        // The names of the lines go where theirs end, not over the rules.
        let ruled = match self.kind == Kind::Line && self.names.len() > 1 {
            true => self.middle(self.chart.points.len() - 1) + 6. * s,
            false => width - self.right,
        };
        let mut shapes = Vec::new();
        if let Some(hot) = hot {
            let wide = self.step.max(s);
            shapes.push(Shape::Box {
                x: self.middle(hot) - wide / 2.,
                y: self.top,
                w: wide,
                h: (floor - self.top).max(0.),
                round: (6. * s).min(wide / 2.),
                color: look.hot,
            });
        }
        for tick in &self.axis.ticks {
            let y = self.y(*tick);
            shapes.push(Shape::Box {
                x: self.left,
                y,
                w: (ruled - self.left).max(0.),
                h: 1.,
                round: 0.,
                color: self.rule(*tick, look),
            });
            let text = short(self.language, *tick);
            shapes.push(self.text(self.left - 8. * s, y, Side::End, text, look.muted));
        }
        let room = self.step * self.every as f32 - 6. * s;
        let mut year = None;
        for at in (0..self.chart.points.len()).step_by(self.every) {
            let (x, tick) = (self.middle(at), self.chart.tick(at, self.language));
            let (now, color) = (
                self.chart.year(at),
                if hot == Some(at) {
                    look.text
                } else {
                    look.muted
                },
            );
            let tick = match now {
                Some(_) => tick,
                None => cut(&tick, room, false, measure),
            };
            shapes.push(self.text(x, floor + 11. * s, Side::Middle, tick, color));
            if let Some(now) = now.filter(|now| year != Some(*now)) {
                let text = now.to_string();
                shapes.push(self.text(x, floor + 25. * s, Side::Middle, text, look.muted));
                year = Some(now);
            }
        }
        match self.kind {
            Kind::Line => self.lines(hot, look, measure, &mut shapes),
            _ => self.bars(look, &mut shapes),
        }
        shapes
    }

    fn bars(&self, look: &Look, shapes: &mut Vec<Shape>) {
        let s = self.s;
        let series = self.names.len() as f32;
        let wide = (self.step - (14. * s).min(self.step * 0.3)) / series;
        let wide = wide.min(34. * s);
        let gap = if series > 1. && wide > 4. * s {
            2. * s
        } else {
            0.
        };
        for (at, points) in self.outlines.iter().enumerate() {
            for point in points {
                let Some(value) = self.chart.points[*point].y[at] else {
                    continue;
                };
                let value = value.number();
                let (high, low) = (self.y(value.max(0.)), self.y(value.min(0.)));
                let w = (wide - gap).max(s);
                shapes.push(Shape::Box {
                    x: self.middle(*point) - wide * series / 2. + wide * at as f32,
                    y: high,
                    w,
                    h: (low - high).max(s),
                    round: (2. * s).min(w / 2.),
                    color: look.tones[at % look.tones.len()],
                });
            }
        }
    }

    fn lines(&self, hot: Option<usize>, look: &Look, measure: Measure, shapes: &mut Vec<Shape>) {
        let s = self.s;
        let mut marks = Vec::new();
        for (series, outline) in self.outlines.iter().enumerate() {
            let color = look.tones[series % look.tones.len()];
            let value = |point: usize| self.chart.points[point].y[series].map(Amount::number);
            let place = |point: usize| Some((self.middle(point), self.y(value(point)?)));
            let mut mark = |(x, y), r| {
                marks.push(Shape::Mark {
                    series,
                    x,
                    y,
                    r: r * s,
                    color,
                });
            };
            // Each stretch without a gap is a line; alone, a point.
            for stretch in outline.split(|point| value(*point).is_none()) {
                let points: Vec<_> = stretch.iter().filter_map(|point| place(*point)).collect();
                if self.step >= MARKED * s || points.len() == 1 {
                    points.iter().for_each(|point| mark(*point, 3.));
                }
                if points.len() > 1 {
                    shapes.push(Shape::Stroke {
                        points,
                        width: 2. * s,
                        color,
                    });
                }
            }
            if let Some(point) = hot.and_then(place) {
                mark(point, 5.);
            }
        }
        shapes.extend(marks);
        if self.names.len() > 1 {
            self.ends(look, measure, shapes);
        }
    }

    /// The name of each line beside its last value, none over another.
    fn ends(&self, look: &Look, measure: Measure, shapes: &mut Vec<Shape>) {
        let s = self.s;
        let last = |series: usize| {
            let mut points = self.chart.points.iter().rev();
            points.find_map(|point| point.y[series])
        };
        let mut ends: Vec<_> = (0..self.names.len())
            .filter_map(|series| Some((self.y(last(series)?.number()), series)))
            .collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        for at in 1..ends.len() {
            ends[at].0 = ends[at].0.max(ends[at - 1].0 + 14. * s);
        }
        // Back up, when the last ones went under the plot.
        let mut floor = self.size.1 - self.bottom + 4. * s;
        for end in ends.iter_mut().rev() {
            end.0 = end.0.min(floor);
            floor = end.0 - 14. * s;
        }
        let x = self.middle(self.chart.points.len() - 1) + 12. * s;
        for (y, series) in ends {
            let room = self.size.0 - x - 2. * s;
            shapes.push(Shape::Text {
                x,
                y,
                side: Side::Start,
                text: cut(&self.names[series], room, true, measure),
                size: TEXT * s,
                bold: true,
                color: look.text,
            });
        }
    }
}

/// The corners of a mark that isn't a circle.
fn corners(series: usize, x: f32, y: f32, r: f32) -> Option<Vec<(f32, f32)>> {
    let tall = r * 1.3;
    Some(match series % 4 {
        0 => return None,
        1 => vec![
            (x - r, y - r),
            (x + r, y - r),
            (x + r, y + r),
            (x - r, y + r),
        ],
        2 => vec![(x, y - tall), (x + tall, y + r), (x - tall, y + r)],
        _ => vec![(x, y - tall), (x + tall, y), (x, y + tall), (x - tall, y)],
    })
}

fn run(text: &str, bold: bool, color: Hsla, window: &Window) -> TextRun {
    let mut font = window.text_style().font();
    font.weight = match bold {
        true => FontWeight::SEMIBOLD,
        false => FontWeight::NORMAL,
    };
    TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// How wide a text is in `window` at a size.
pub(super) fn measured(text: &str, bold: bool, size: f32, window: &Window) -> f32 {
    let text = preview(text);
    let run = run(&text, bold, Hsla::default(), window);
    let line = (window.text_system()).shape_line(text.into(), px(size), &[run], None);
    f32::from(line.width)
}

/// Paint `shapes` from `origin`.
pub(super) fn paint(shapes: &[Shape], origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let at = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));
    for shape in shapes {
        match shape {
            Shape::Box {
                x,
                y,
                w,
                h,
                round,
                color,
            } => {
                let bounds = Bounds::new(at(*x, *y), size(px(*w), px(*h)));
                window.paint_quad(fill(bounds, *color).corner_radii(px(*round)));
            }
            Shape::Stroke {
                points,
                width,
                color,
            } => {
                let mut line = PathBuilder::stroke(px(*width));
                for (n, (x, y)) in points.iter().enumerate() {
                    match n {
                        0 => line.move_to(at(*x, *y)),
                        _ => line.line_to(at(*x, *y)),
                    }
                }
                if let Ok(line) = line.build() {
                    window.paint_path(line, *color);
                }
            }
            Shape::Mark {
                series,
                x,
                y,
                r,
                color,
            } => match corners(*series, *x, *y, *r) {
                None => {
                    let bounds = Bounds::new(at(x - r, y - r), size(px(r * 2.), px(r * 2.)));
                    window.paint_quad(fill(bounds, *color).corner_radii(px(*r)));
                }
                Some(corners) => {
                    let corners: Vec<_> = corners.iter().map(|(x, y)| at(*x, *y)).collect();
                    let mut mark = PathBuilder::fill();
                    mark.add_polygon(&corners, true);
                    if let Ok(mark) = mark.build() {
                        window.paint_path(mark, *color);
                    }
                }
            },
            Shape::Text {
                x,
                y,
                side,
                text,
                size,
                bold,
                color,
            } => {
                let run = run(text, *bold, *color, window);
                let text = SharedString::from(text.clone());
                let line = (window.text_system()).shape_line(text, px(*size), &[run], None);
                let x = match side {
                    Side::Start => *x,
                    Side::Middle => x - f32::from(line.width) / 2.,
                    Side::End => x - f32::from(line.width),
                };
                let tall = size * 1.4;
                let place = at(x, y - tall / 2.);
                let _ = line.paint(place, px(tall), TextAlign::Left, None, window, cx);
            }
        }
    }
}

/// `fill="…"` or `stroke="…"`, with its opacity.
fn paint_of(what: &str, color: Hsla) -> String {
    let color = Rgba::from(color);
    let byte = |part: f32| (part.clamp(0., 1.) * 255.).round() as u8;
    let (r, g, b) = (byte(color.r), byte(color.g), byte(color.b));
    format!(
        "{what}=\"#{r:02x}{g:02x}{b:02x}\" {what}-opacity=\"{}\"",
        color.a
    )
}

fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            // XML has no way to write these.
            '\0'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => escaped.push(' '),
            letter => escaped.push(letter),
        }
    }
    escaped
}

/// `shapes`, each from its place, as a picture on `ground`.
pub(super) fn svg(
    (width, height): (f32, f32),
    ground: Hsla,
    parts: &[((f32, f32), Vec<Shape>)],
) -> String {
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         font-family=\"sans-serif\"><rect width=\"{width}\" height=\"{height}\" {}/>",
        paint_of("fill", ground)
    );
    for ((left, top), shapes) in parts {
        let _ = write!(svg, "<g transform=\"translate({left} {top})\">");
        for shape in shapes {
            write_svg(&mut svg, shape);
        }
        svg.push_str("</g>");
    }
    svg.push_str("</svg>");
    svg
}

fn write_svg(svg: &mut String, shape: &Shape) {
    let listed = |points: &[(f32, f32)]| {
        let points = points.iter().map(|(x, y)| format!("{x},{y}"));
        points.collect::<Vec<_>>().join(" ")
    };
    // Writing to a text can't fail.
    let _ = match shape {
        Shape::Box {
            x,
            y,
            w,
            h,
            round,
            color,
        } => write!(
            svg,
            "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"{round}\" {}/>",
            paint_of("fill", *color)
        ),
        Shape::Stroke {
            points,
            width,
            color,
        } => write!(
            svg,
            "<polyline points=\"{}\" fill=\"none\" stroke-width=\"{width}\" \
             stroke-linejoin=\"round\" {}/>",
            listed(points),
            paint_of("stroke", *color)
        ),
        Shape::Mark {
            series,
            x,
            y,
            r,
            color,
        } => {
            let fill = paint_of("fill", *color);
            match corners(*series, *x, *y, *r) {
                None => write!(svg, "<circle cx=\"{x}\" cy=\"{y}\" r=\"{r}\" {fill}/>"),
                Some(corners) => {
                    write!(svg, "<polygon points=\"{}\" {fill}/>", listed(&corners))
                }
            }
        }
        Shape::Text {
            x,
            y,
            side,
            text,
            size,
            bold,
            color,
        } => {
            let anchor = match side {
                Side::Start => "start",
                Side::Middle => "middle",
                Side::End => "end",
            };
            let weight = if *bold { 600 } else { 400 };
            write!(
                svg,
                "<text x=\"{x}\" y=\"{}\" text-anchor=\"{anchor}\" font-size=\"{size}\" \
                 font-weight=\"{weight}\" {}>{}</text>",
                y + size * 0.36,
                paint_of("fill", *color),
                escaped(text)
            )
        }
    };
}
