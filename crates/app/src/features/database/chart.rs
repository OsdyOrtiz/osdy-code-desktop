//! The shown result as a chart, in the place of its grid: the rows the grid
//! shows, filtered and with the changes not written yet, as in what it copies
//! and exports. Its order doesn't count: neither sorting nor moving a column
//! changes what is drawn.
//!
//! `gentle_core::sql::chart` picks what to draw and adds it up, off the
//! window's thread; `plot` lays it out and paints it, `view` has the controls.

use std::rc::Rc;
use std::sync::Arc;

use gentle_core::sql::chart::{Aggregate, Amount, Chart, Choice, Kind, Missing, Y, short};
use gentle_core::sql::results::ResultSet;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use self::plot::{FOOT, Look, Plot, Shape, Side, TEXT, cut, measured};
use super::export::Part;
use super::results::{Results, Tab, preview};
use super::view::DatabaseView;
use crate::shared::i18n::{Message, language, t};
use crate::shared::ui;

mod plot;
#[cfg(test)]
mod tests;
mod view;

/// The tallest picture, in px: as tall as some programs open.
const TALLEST: f32 = 16_000.;
/// Of a picture, for each one of the window at 100 %.
const SHARP: f32 = 2.;

/// How a result is charted, kept while another shows.
pub(super) struct Charting {
    /// In the place of the grid.
    pub(super) shown: bool,
    /// What the person chose; `None` draws what the app picks.
    chosen: Option<Choice>,
    worked: Option<Worked>,
    /// Dropping it ignores the answer.
    working: Option<(Asked, Task<()>)>,
    plot: Option<Rc<Plot>>,
    /// Of the plot, as last drawn.
    size: Size<Pixels>,
    hot: Option<Hot>,
    /// The list of Y's is open, with the keyboard at this one.
    listing: Option<usize>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    list_focus: FocusHandle,
}

/// The point being read.
#[derive(Clone, Copy, PartialEq)]
struct Hot {
    point: usize,
    /// With the arrows, so only while the plot has the keyboard.
    by_key: bool,
}

/// What a chart is worked out from.
#[derive(Clone)]
struct Asked {
    part: Part,
    chosen: Option<Choice>,
}

impl PartialEq for Asked {
    /// The rows are told by where they are: nobody writes over them.
    fn eq(&self, other: &Self) -> bool {
        let rows = match (&self.part.rows, &other.part.rows) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        rows && Arc::ptr_eq(&self.part.set, &other.part.set)
            && self.part.changes == other.part.changes
            && self.chosen == other.chosen
    }
}

struct Worked {
    asked: Asked,
    /// What the app would draw of the whole result, so that looking for rows
    /// doesn't turn bars into a line.
    automatic: Result<Choice, Missing>,
    drawn: Option<Drawn>,
}

/// A chart and what it is of.
#[derive(Clone)]
struct Drawn {
    choice: Choice,
    chart: Arc<Chart>,
}

/// Not on the window's thread: it reads every row.
fn work(asked: Asked) -> Worked {
    let automatic = Choice::automatic(&asked.part.set);
    let choice = asked.chosen.clone().or_else(|| automatic.clone().ok());
    let seen = asked.part.taken();
    let drawn = choice
        .filter(|_| !seen.rows.is_empty())
        .map(|choice| Drawn {
            chart: Arc::new(Chart::new(&seen, &choice)),
            choice,
        });
    drop(seen);
    Worked {
        asked,
        automatic,
        drawn,
    }
}

/// What a run leaves to the next one's result in the same place, if it has the
/// same columns.
pub(super) struct Kept {
    columns: Vec<String>,
    numbers: Vec<bool>,
    shown: bool,
    chosen: Option<Choice>,
}

impl Charting {
    pub(super) fn new(kept: Option<Kept>, set: &ResultSet, cx: &mut App) -> Self {
        let kept =
            kept.filter(|kept| (&kept.columns, &kept.numbers) == (&set.columns, &set.numbers));
        let (shown, chosen) = kept.map_or((false, None), |kept| (kept.shown, kept.chosen));
        Self {
            shown,
            chosen,
            worked: None,
            working: None,
            plot: None,
            size: Size::default(),
            hot: None,
            listing: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle(),
        }
    }

    pub(super) fn keep(&self, set: &ResultSet) -> Kept {
        Kept {
            columns: set.columns.clone(),
            numbers: set.numbers.clone(),
            shown: self.shown,
            chosen: self.chosen.clone(),
        }
    }

    /// What is drawn, or will be once it is worked out.
    fn choice(&self) -> Option<&Choice> {
        let automatic = || self.worked.as_ref()?.automatic.as_ref().ok();
        self.chosen.as_ref().or_else(automatic)
    }

    /// The point read now, with the plot focused or not.
    fn hot(&self, focused: bool) -> Option<usize> {
        let hot = self.hot.filter(|hot| !hot.by_key || focused)?;
        Some(hot.point)
    }
}

/// A Y as it is written: its column's name on a line.
fn name(set: &ResultSet, y: Y) -> String {
    match y {
        Y::Rows => t("Row count").into(),
        Y::Column(at) => preview(&set.columns[at]),
    }
}

fn aggregate_name(aggregate: Aggregate) -> &'static str {
    t(match aggregate {
        Aggregate::Sum => "Sum",
        Aggregate::Average => "Average",
        Aggregate::Min => "Minimum",
        Aggregate::Max => "Maximum",
        Aggregate::Count => "Number of values",
    })
}

/// "1,000", as the chart's other numbers.
fn count(count: usize) -> String {
    let units = count as i128;
    Amount::Exact { units, scale: 0 }.full(language())
}

/// Something to know about what is drawn, which goes in the picture too.
#[derive(Debug, Clone, PartialEq)]
struct Note {
    warning: bool,
    text: String,
}

impl Worked {
    fn title(&self, drawn: &Drawn) -> String {
        let set = &self.asked.part.set;
        let Choice { x, y, .. } = &drawn.choice;
        let mut names: Vec<_> = y.iter().map(|y| name(set, *y)).collect();
        let last = names.pop().unwrap_or_default();
        let mut columns = match names.is_empty() {
            true => last,
            false => Message::with(
                "{list} and {last}",
                [("{list}", names.join(", ")), ("{last}", last)],
            )
            .render(),
        };
        let x = preview(&set.columns[*x]);
        if drawn.chart.repeats && y.iter().any(|y| *y != Y::Rows) {
            let aggregate = aggregate_name(drawn.choice.aggregate).to_owned();
            return Message::with(
                "{aggregate} of {columns} by {x}",
                [
                    ("{aggregate}", aggregate),
                    ("{columns}", columns),
                    ("{x}", x),
                ],
            )
            .render();
        }
        if let Some(first) = columns.chars().next() {
            let upper: String = first.to_uppercase().collect();
            columns.replace_range(..first.len_utf8(), &upper);
        }
        Message::with("{columns} by {x}", [("{columns}", columns), ("{x}", x)]).render()
    }

    /// The names that are left out, or how many there are when none is.
    fn capped(&self, drawn: &Drawn) -> Option<String> {
        let Drawn { choice, chart } = drawn;
        if !chart.capped {
            return None;
        }
        if choice.all {
            let x = preview(&self.asked.part.set.columns[choice.x]);
            let all = [("{count}", count(chart.categories)), ("{x}", x)];
            return Some(Message::with("{count} values of {x}", all).render());
        }
        let most = [
            ("{shown}", count(chart.points.len())),
            ("{count}", count(chart.categories)),
        ];
        let most = Message::with("The {shown} largest of {count}", most).render();
        let rest = match (&choice.y[..], &chart.rest[..]) {
            ([y], [Some(rest)]) => {
                let value = short(language(), rest.number());
                let text = match (y, choice.aggregate) {
                    (Y::Rows, _) | (_, Aggregate::Sum | Aggregate::Count) => {
                        "the others add up to {value}"
                    }
                    (_, Aggregate::Average) => "the others average {value}",
                    (_, Aggregate::Min) => "the least of the others is {value}",
                    (_, Aggregate::Max) => "the most of the others is {value}",
                };
                Some(Message::with(text, [("{value}", value)]).render())
            }
            _ => None,
        };
        Some(match rest {
            Some(rest) => format!("{most}; {rest}"),
            None => most,
        })
    }

    /// What the chart isn't of, or can't be seen in it.
    fn notes(&self, drawn: &Drawn) -> Vec<Note> {
        let Part {
            set,
            rows,
            filtered,
            changes,
            ..
        } = &self.asked.part;
        let Drawn { choice, chart } = drawn;
        let mut notes = Vec::new();
        let mut note = |warning, text| notes.push(Note { warning, text });
        if set.truncated() {
            let adds = choice.y.contains(&Y::Rows)
                || matches!(choice.aggregate, Aggregate::Sum | Aggregate::Count);
            let amounts = chart.points.iter().flat_map(|point| &point.y).flatten();
            // With numbers under zero a total can go down too.
            let grows = adds && amounts.clone().all(|amount| amount.number() >= 0.);
            let text = match grows {
                true => "Only with the first {shown} of {total} rows: the totals can be larger",
                false => "Only with the first {shown} of {total} rows: the values can change",
            };
            let of = [
                ("{shown}", count(set.rows.len())),
                ("{total}", count(set.total)),
            ];
            note(true, Message::with(text, of).render());
        }
        if let Some(rows) = rows.as_ref().filter(|_| *filtered) {
            let of = [
                ("{shown}", count(rows.len())),
                ("{count}", count(set.rows.len())),
            ];
            let text = "With the filter: {shown} of {count} rows";
            note(false, Message::with(text, of).render());
        }
        if changes.is_some() {
            note(
                true,
                t("With the changes to the rows that aren't written yet").into(),
            );
        }
        if let Some(small) = chart.too_small() {
            let y = [("{y}", name(set, choice.y[small]))];
            let text = "{y} can hardly be seen at this scale: chart it alone";
            note(true, Message::with(text, y).render());
        }
        if chart.without_x > 0 {
            let of = [
                ("{count}", count(chart.without_x)),
                ("{x}", preview(&set.columns[choice.x])),
            ];
            let text = match chart.without_x {
                1 => "{count} row without {x} isn't drawn",
                _ => "{count} rows without {x} aren't drawn",
            };
            note(false, Message::with(text, of).render());
        }
        notes
    }

    /// "ene 2026", and each of its values with every digit.
    fn read(&self, drawn: &Drawn, point: usize) -> (String, Vec<(String, String)>) {
        let set = &self.asked.part.set;
        let values = drawn.choice.y.iter().zip(&drawn.chart.points[point].y);
        let values = values.map(|(y, amount)| {
            let value = amount.map_or_else(|| t("no value").into(), |a| a.full(language()));
            (name(set, *y), value)
        });
        let label = preview(&drawn.chart.label(point, language()));
        (label, values.collect())
    }
}

impl Results {
    /// The shown result's chart, while it is seen in the place of the grid.
    pub(super) fn charting(&self) -> Option<&Charting> {
        let drawn = self.drawn_now()?;
        (self.tab == Tab::Results && drawn.chart.shown).then_some(&drawn.chart)
    }
}

/// A picture to copy or save: its SVG, and how large it is.
#[derive(Clone)]
struct Picture {
    svg: String,
    size: (f32, f32),
    scale: f32,
}

impl Picture {
    /// Not on the window's thread.
    fn png(&self) -> Result<Vec<u8>, String> {
        let pixels = |side: f32| (side * self.scale).ceil() as u32;
        let size = (pixels(self.size.0), pixels(self.size.1));
        let drawn = crate::shared::backdrop::preview::rasterize_at(&self.svg, size, self.scale)?;
        drawn.encode_png().map_err(|error| error.to_string())
    }
}

impl DatabaseView {
    fn charting_mut(&mut self) -> Option<&mut Charting> {
        Some(&mut self.drawn()?.chart)
    }

    /// Show the result as a chart, or as its grid.
    pub(super) fn show_chart(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        // What is being typed in a cell is a change, as leaving it says.
        self.leave_cell(true, window, cx);
        let Some(drawn) = self.drawn() else {
            return;
        };
        drawn.chart.shown = shown;
        drawn.chart.hot = None;
        let to = match shown {
            true => drawn.chart.focus.clone(),
            false => drawn.grid.focus_handle(cx),
        };
        to.focus(window, cx);
        cx.notify();
    }

    /// Before drawing: work the chart out again if what it is of isn't the
    /// same, and lay it out for the size it has.
    pub(super) fn prepare_chart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query();
        if self.picking || self.shown_page.is_some() || query.results_hidden {
            return;
        }
        if query.results.charting().is_none() {
            return;
        }
        let (id, at) = (query.id, query.results.shown);
        let Some(drawn) = self.drawn() else {
            return;
        };
        let charting = &mut drawn.chart;
        let asked = Asked {
            part: drawn.grid.read(cx).delegate().charted(),
            chosen: charting.chosen.clone(),
        };
        if (charting.worked.as_ref()).is_some_and(|worked| worked.asked == asked) {
            charting.working = None;
        } else if (charting.working.as_ref()).is_none_or(|(working, _)| *working != asked) {
            let worked = cx.background_spawn({
                let asked = asked.clone();
                async move { work(asked) }
            });
            let answer = cx.spawn(async move |this, cx| {
                let worked = worked.await;
                let _ = this.update(cx, |this, cx| {
                    let query = this.query_by_id(id);
                    if let Some(drawn) = query.and_then(|query| query.results.drawn(at)) {
                        drawn.chart.arrived(worked);
                        cx.notify();
                    }
                });
            });
            charting.working = Some((asked, answer));
        }
        charting.lay_out(window);
    }

    /// Draw something else of the shown result.
    fn choose(&mut self, cx: &mut Context<Self>, with: impl FnOnce(&mut Choice)) {
        let Some(charting) = self.charting_mut() else {
            return;
        };
        let Some(mut choice) = charting.choice().cloned() else {
            return;
        };
        with(&mut choice);
        charting.chosen = Some(choice);
        cx.notify();
    }

    /// Arrows, Home and End read the points one by one.
    fn chart_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let Some(charting) = self.charting_mut() else {
            return;
        };
        let Some(plot) = charting.plot.clone() else {
            return;
        };
        let Some(last) = plot.chart.points.len().checked_sub(1) else {
            return;
        };
        let now = charting.hot.map(|hot| hot.point);
        let point = match event.keystroke.key.as_str() {
            "right" | "down" => now.map_or(0, |now| (now + 1).min(last)),
            "left" | "up" => now.map_or(0, |now| now.saturating_sub(1)),
            "home" => 0,
            "end" => last,
            "escape" if now.is_some() => {
                charting.hot = None;
                cx.stop_propagation();
                return cx.notify();
            }
            _ => return,
        };
        charting.hot = Some(Hot {
            point,
            by_key: true,
        });
        if plot.is_horizontal() {
            // Its row, in sight.
            let (row, offset) = (plot.row(point), charting.scroll.offset());
            let tall = plot.size.1 - FOOT * plot.s;
            let seen = -f32::from(offset.y);
            let to = seen.min(row.start).max(row.end - tall);
            charting
                .scroll
                .set_offset(gpui_kit::point(offset.x, px(-to)));
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn picture(&self, window: &Window) -> Option<Picture> {
        let charting = self.query().results.charting()?;
        let worked = charting.worked.as_ref()?;
        Some(worked.picture(worked.drawn.as_ref()?, charting.plot.as_ref()?, window))
    }

    fn copy_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picture) = self.picture(window) else {
            return;
        };
        let png = cx.background_spawn(async move { picture.png() });
        cx.spawn_in(window, async move |this, cx| {
            let png = png.await;
            let _ = this.update_in(cx, |_, window, cx| {
                let note = match png {
                    Ok(png) => {
                        let image = Image::from_bytes(ImageFormat::Png, png);
                        cx.write_to_clipboard(ClipboardItem::new_image(&image));
                        Notification::success(t("Image copied"))
                    }
                    Err(error) => Notification::warning(
                        Message::with_error("The image couldn't be made: {error}", error).render(),
                    ),
                };
                window.push_notification(note, cx);
            });
        })
        .detach();
    }

    fn save_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picture) = self.picture(window) {
            self.save_as("png", move || Ok((picture.png()?, Vec::new())), window, cx);
        }
    }
}

impl Charting {
    fn arrived(&mut self, worked: Worked) {
        let choice = |worked: &Worked| Some(worked.drawn.as_ref()?.choice.clone());
        if self.worked.as_ref().and_then(choice) != choice(&worked) {
            self.scroll.set_offset(Point::default());
        }
        self.worked = Some(worked);
        (self.working, self.plot, self.hot) = (None, None, None);
    }

    fn lay_out(&mut self, window: &Window) {
        let Some(worked) = &self.worked else {
            return;
        };
        let size = (f32::from(self.size.width), f32::from(self.size.height));
        let s = f32::from(window.rem_size()) / 16.;
        let now = (size, s, language());
        let laid = |plot: &Rc<Plot>| (plot.size, plot.s, plot.language) == now;
        if size.0 <= 0. || self.plot.as_ref().is_some_and(laid) {
            return;
        }
        self.plot = worked.drawn.as_ref().map(|drawn| {
            let set = &worked.asked.part.set;
            let names = drawn.choice.y.iter().map(|y| name(set, *y)).collect();
            let measure = |text: &str, bold| measured(text, bold, TEXT * s, window);
            Rc::new(Plot::new(
                drawn.chart.clone(),
                drawn.choice.kind,
                names,
                size,
                s,
                now.2,
                &measure,
            ))
        });
    }
}

impl Worked {
    /// What is seen, with its title, its legend and its notes: alone, it still
    /// says what it is of.
    fn picture(&self, drawn: &Drawn, plot: &Plot, window: &Window) -> Picture {
        let s = plot.s;
        let (look, edge) = (Look::now(), 16. * s);
        let measure = |text: &str, bold| measured(text, bold, TEXT * s, window);
        let wide = plot.size.0 + edge * 2.;
        let text = |x, y, text, size, bold, color| Shape::Text {
            x,
            y,
            side: Side::Start,
            text,
            size: size * s,
            bold,
            color,
        };
        let large = 14. / TEXT;
        let title = cut(&self.title(drawn), plot.size.0 / large, true, &measure);
        let mut head = vec![text(edge, 20. * s, title, 14., true, look.text)];
        let mut y = 40. * s;
        let set = &self.asked.part.set;
        if drawn.choice.y.len() > 1 {
            let mut x = edge;
            for (series, of) in drawn.choice.y.iter().enumerate() {
                let name = cut(&name(set, *of), plot.size.0 / 4. - 30. * s, false, &measure);
                let width = measure(&name, false);
                head.push(Shape::Mark {
                    series: if drawn.choice.kind == Kind::Line {
                        series
                    } else {
                        1
                    },
                    x: x + 4.5 * s,
                    y,
                    r: 4. * s,
                    color: look.tones[series % look.tones.len()],
                });
                head.push(text(x + 14. * s, y, name, TEXT, false, look.text));
                x += width + 30. * s;
            }
            y += 18. * s;
        }
        let scale = SHARP / s.max(1.);
        // As many rows as a picture can have, with room for the rest.
        let (mut seen, mut tall) = (0.0..plot.height(), plot.height());
        let most = TALLEST / scale - 200. * s;
        let whole = tall <= most;
        if !whole && let Some(last) = plot.hit(0., most).and_then(|row| row.checked_sub(1)) {
            (seen, tall) = (0.0..plot.row(last).start, plot.row(last).end);
        }
        let lines = self.capped(drawn).into_iter();
        let mut lines: Vec<_> = (lines.map(|text| (false, text)))
            .chain((self.notes(drawn).into_iter()).map(|note| (note.warning, note.text)))
            .collect();
        if !whole {
            lines.push((true, t("The image has only the first ones").into()));
        }
        for (warning, line) in lines {
            let color = if warning { ui::warning() } else { look.muted };
            let line = cut(&line, plot.size.0, false, &measure);
            head.push(text(edge, y, line, TEXT, false, color));
            y += 16. * s;
        }
        let mut parts = vec![
            ((0., 0.), head),
            ((edge, y), plot.shapes(seen, None, &look, &measure)),
        ];
        y += tall;
        if plot.is_horizontal() {
            parts.push(((edge, y), plot.foot(&look)));
            y += FOOT * s;
        }
        let size = (wide, y + 8. * s);
        Picture {
            svg: plot::svg(size, Look::ground(), &parts),
            size,
            scale,
        }
    }
}
