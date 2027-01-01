//! Charts of results the test makes up, in the pane and as a picture.

use std::sync::Arc;

use gentle_core::i18n::Language;
use gentle_core::sql::chart::{Aggregate, Chart, Choice, Kind, Y};
use gentle_core::sql::results::ResultSet;
use gpui_kit::component::WindowExt as _;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{
    ClipboardEntry, Entity, Modifiers, TestAppContext, VisualTestContext, hsla, point, px,
};

use super::plot::{Look, Plot, Shape, Side, cut, svg};
use super::{Charting, Picture};
use crate::features::database::driver::Event;
use crate::features::database::edits::tests::{SELECT, editing, ran, type_over};
use crate::features::database::query::tests::{drag_header, start};
use crate::features::database::tests::{Server, Temp, click, finished, run, write};
use crate::features::database::view::DatabaseView;

/// The columns with a `#` are numbers; `NULL` is one.
fn table(columns: &[&str], rows: &[&[&str]]) -> ResultSet {
    let names = columns.iter().map(|name| name.trim_start_matches('#'));
    let mut set = ResultSet::new(names.map(str::to_owned).collect());
    set.numbers = columns.iter().map(|name| name.starts_with('#')).collect();
    for row in rows {
        let cell = |cell: &&str| (*cell != "NULL").then(|| (*cell).to_owned());
        set.push(row.iter().map(cell).collect());
    }
    set
}

fn months() -> ResultSet {
    table(
        &["mes", "sucursal", "#facturado", "#cobrado", "#facturas"],
        &[
            &["2025-12-01", "Centro", "100.00", "80.00", "4"],
            &["2025-12-01", "Norte", "50.50", "40.00", "2"],
            &["2026-01-01", "Centro", "200.00", "90.00", "6"],
            &["2026-02-01", "Sur", "120.00", "NULL", "3"],
        ],
    )
}

/// `c0` owes 1, `c1` 2...
fn clients(count: usize) -> ResultSet {
    let mut set = table(&["cliente", "#saldo"], &[]);
    for at in 0..count {
        set.push(vec![Some(format!("c{at}")), Some((at + 1).to_string())]);
    }
    set
}

/// Run a script that answers `set`.
fn answer(
    view: &Entity<DatabaseView>,
    cx: &mut VisualTestContext,
    server: &Server,
    set: ResultSet,
) {
    write(view, cx, "SELECT 1");
    run(view, cx);
    server.answer(cx, [Event::Result(set), finished(false)]);
}

fn read<R>(
    view: &Entity<DatabaseView>,
    cx: &VisualTestContext,
    with: impl FnOnce(&Charting) -> R,
) -> R {
    view.read_with(cx, |view, _| {
        with(&view.query().results.drawn_now().unwrap().chart)
    })
}

fn choice(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Choice {
    read(view, cx, |chart| chart.choice().unwrap().clone())
}

/// The X of each point, and its first value.
fn points(view: &Entity<DatabaseView>, cx: &VisualTestContext) -> Vec<(String, f64)> {
    read(view, cx, |chart| {
        let drawn = chart.worked.as_ref().unwrap().drawn.as_ref().unwrap();
        let points = drawn.chart.points.iter();
        points
            .map(|point| {
                let value = point.y[0].map_or(f64::NAN, |amount| amount.number());
                (point.x.clone().unwrap_or_default(), value)
            })
            .collect()
    })
}

fn shown(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

const GRID: &str = "database-results-view-0";
const CHART: &str = "database-results-view-1";

#[gpui_kit::test]
fn a_result_is_seen_as_a_chart_and_read_point_by_point(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    assert!(!shown(cx, CHART), "there is nothing to chart");
    answer(&view, cx, &server, months());
    assert!(shown(cx, "database-cell-0-1") && shown(cx, "database-copy"));

    click(cx, CHART);
    assert!(!shown(cx, "database-cell-0-1") && !shown(cx, "database-copy"));
    assert!(shown(
        cx,
        "database-chart-title: Sum of facturado and cobrado by mes"
    ));
    assert_eq!(choice(&view, cx).kind, Kind::Bars);

    // It has the keyboard at once.
    press(cx, "right");
    let first = "database-chart-tip: Dec 2025: facturado 150.50, cobrado 120.00";
    assert!(shown(cx, first));
    press(cx, "left");
    assert!(shown(cx, first), "there is none before");
    press(cx, "end");
    let last = "database-chart-tip: Feb 2026: facturado 120.00, cobrado no value";
    assert!(shown(cx, last));
    press(cx, "escape");
    assert!(!shown(cx, last));

    // And with the pointer.
    let plot = cx.debug_bounds("database-chart-plot").unwrap();
    let over = point(plot.right() - px(40.), plot.center().y);
    cx.simulate_mouse_move(over, None, Modifiers::none());
    cx.run_until_parked();
    assert!(shown(cx, last));
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::none());
    cx.run_until_parked();
    assert!(!shown(cx, last));

    click(cx, GRID);
    assert!(shown(cx, "database-cell-0-1") && !shown(cx, "database-chart"));
}

#[gpui_kit::test]
fn what_is_drawn_can_be_chosen_and_left_to_the_app_again(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    answer(&view, cx, &server, months());
    click(cx, CHART);
    let picked = choice(&view, cx);
    assert!(!shown(cx, "database-chart-automatic"));

    click(cx, "database-chart-kind-2");
    assert_eq!(choice(&view, cx).kind, Kind::Line);
    // By branch, once each: three rows, but Centro twice.
    click(cx, "database-chart-x");
    press(cx, "down down enter");
    assert_eq!(choice(&view, cx).x, 1);
    assert_eq!(points(&view, cx)[0], ("Centro".into(), 300.));

    click(cx, "database-chart-aggregate");
    press(cx, "down down enter");
    assert_eq!(choice(&view, cx).aggregate, Aggregate::Average);
    assert_eq!(points(&view, cx)[0], ("Centro".into(), 150.));
    assert!(shown(
        cx,
        "database-chart-title: Average of facturado and cobrado by sucursal"
    ));

    // The list of Y stays open; the last one can't be taken out.
    click(cx, "database-chart-y");
    click(cx, "database-chart-measure-0");
    click(cx, "database-chart-measure-1");
    assert_eq!(choice(&view, cx).y, [Y::Column(3)]);
    press(cx, "down down space");
    assert_eq!(choice(&view, cx).y, [Y::Column(3), Y::Rows]);
    press(cx, "escape");
    assert!(!shown(cx, "database-chart-measure-0"));

    click(cx, "database-chart-automatic");
    assert_eq!(choice(&view, cx), picked);
    assert!(!shown(cx, "database-chart-automatic"));
}

#[gpui_kit::test]
fn the_chart_is_of_what_the_grid_shows_whatever_its_order(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    answer(&view, cx, &server, months());
    drag_header(cx, "database-header-3", "database-header-1");
    click(cx, "database-header-1");
    click(cx, CHART);
    let before = choice(&view, cx);
    assert_eq!(
        (before.x, &before.y[..]),
        (0, &[Y::Column(2), Y::Column(3)][..])
    );
    assert_eq!(points(&view, cx).len(), 3);

    click(cx, "database-filter");
    cx.simulate_input("centro");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    let left = [("2025-12-01".into(), 100.), ("2026-01-01".into(), 200.)];
    assert_eq!(points(&view, cx), left);
    assert_eq!(choice(&view, cx), before);
    assert!(shown(
        cx,
        "database-chart-note: With the filter: 2 of 4 rows"
    ));
    cx.simulate_input("zzz");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    assert!(shown(cx, "database-chart-empty"));
}

#[gpui_kit::test]
fn the_changes_not_written_are_drawn_and_told(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, mut server, dialed) = start(cx, &temp);
    ran(&view, cx, &mut server, SELECT);
    editing(&view, cx, &dialed);
    type_over(cx, "database-cell-0-1", "9");
    type_over(cx, "database-cell-0-2", "Luis");
    click(cx, CHART);
    // None of its columns came as a number.
    click(cx, "database-chart-count");
    click(cx, "database-chart-x");
    press(cx, "down down enter");
    let now = [("Luis".into(), 2.), (String::new(), 1.)];
    assert_eq!(points(&view, cx), now);
    let note = "database-chart-note: With the changes to the rows that aren't written yet";
    assert!(shown(cx, note));
}

#[gpui_kit::test]
fn many_names_are_cut_until_all_are_asked_for(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    let mut set = clients(5_000);
    set.skip();
    answer(&view, cx, &server, set);
    click(cx, CHART);
    assert_eq!(points(&view, cx).len(), 12);
    let most = "database-chart-capped: The 12 largest of 5000; the others add up to 12.44M";
    assert!(shown(cx, most));
    let part = "database-chart-note: Only with the first 5000 of 5001 rows: \
                the totals can be larger";
    assert!(shown(cx, part));

    click(cx, "database-chart-all");
    assert_eq!(points(&view, cx).len(), 5_000);
    assert!(shown(cx, "database-chart-capped: 5000 values of cliente"));
    // The last one, scrolled to.
    press(cx, "end");
    assert!(shown(cx, "database-chart-tip: c0: saldo 1"));
    let (from, tall) = read(&view, cx, |chart| {
        let plot = chart.plot.as_ref().unwrap();
        (-f32::from(chart.scroll.offset().y), plot.height())
    });
    assert!(from > tall - 800. && from < tall, "{from} of {tall}");
    click(cx, "database-chart-all");
    assert_eq!(points(&view, cx).len(), 12);
}

#[gpui_kit::test]
fn without_numbers_the_rows_can_be_counted(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    let rows: [&[&str]; 3] = [&["Ana", "Ceiba"], &["Luis", "Ceiba"], &["Eva", "Choluteca"]];
    let people = || table(&["nombre", "ciudad"], &rows);
    answer(&view, cx, &server, people());
    click(cx, CHART);
    assert!(shown(cx, "database-chart-nothing") && !shown(cx, "database-chart-copy"));
    click(cx, "database-chart-grid");
    assert!(shown(cx, "database-cell-0-1"));
    click(cx, CHART);
    click(cx, "database-chart-count");
    assert!(shown(cx, "database-chart-title: Row count by ciudad"));
    assert_eq!(
        points(&view, cx),
        [("Ceiba".into(), 2.), ("Choluteca".into(), 1.)]
    );
}

#[gpui_kit::test]
fn each_result_keeps_its_chart_until_its_columns_change(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    let twice = |cx: &mut VisualTestContext, first: ResultSet| {
        write(&view, cx, "SELECT 1");
        run(&view, cx);
        let second = Event::Result(clients(3));
        server.answer(cx, [Event::Result(first), second, finished(false)]);
    };
    let show = |cx: &mut VisualTestContext, at| {
        view.update_in(cx, |view, window, cx| {
            view.show_result(view.query().id, at, window, cx);
        });
        cx.run_until_parked();
    };
    twice(cx, months());
    click(cx, CHART);
    click(cx, "database-chart-kind-1");
    show(cx, 1);
    assert!(shown(cx, "database-cell-0-1"), "the other one is as it was");
    show(cx, 0);
    assert_eq!(choice(&view, cx).kind, Kind::Horizontal);

    // A run that answers nothing between them changes nothing.
    write(&view, cx, "SELECT x");
    run(&view, cx);
    server.answer(cx, [finished(true)]);
    twice(cx, months());
    assert!(shown(cx, "database-chart"));
    assert_eq!(choice(&view, cx).kind, Kind::Horizontal);

    twice(cx, clients(2));
    assert!(shown(cx, "database-cell-0-1") && !shown(cx, "database-chart"));
    click(cx, CHART);
    assert!(!shown(cx, "database-chart-automatic"), "the app picks");
}

#[gpui_kit::test]
fn the_chart_is_copied_and_saved_as_an_image(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    answer(&view, cx, &server, months());
    click(cx, CHART);
    click(cx, "database-chart-copy");
    let item = cx.read_from_clipboard().unwrap();
    let [ClipboardEntry::Image(copied)] = item.entries() else {
        panic!("it isn't an image");
    };
    let size = |png: &[u8]| {
        let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).unwrap();
        (image.width(), image.height())
    };
    let plot = cx.debug_bounds("database-chart-plot").unwrap().size;
    let (width, height) = size(copied.bytes());
    assert_eq!(width, (f32::from(plot.width) * 2.) as u32 + 64);
    assert!(height > (f32::from(plot.height) * 2.) as u32);

    click(cx, "database-chart-save");
    let to = temp.connections().with_file_name("g.png");
    cx.simulate_new_path_selection(|_| Some(to.clone()));
    cx.run_until_parked();
    assert_eq!(size(&std::fs::read(&to).unwrap()), (width, height));
    assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 2);
}

/// As wide as six px a letter.
fn measure(text: &str, _: bool) -> f32 {
    text.chars().count() as f32 * 6.
}

fn plot(set: &ResultSet, kind: Kind, y: &[usize], all: bool) -> Plot {
    let choice = Choice {
        kind,
        x: 0,
        y: y.iter().copied().map(Y::Column).collect(),
        aggregate: Aggregate::Sum,
        all,
    };
    let names = y.iter().map(|at| set.columns[*at].clone()).collect();
    let chart = Arc::new(Chart::new(set, &choice));
    let size = (800., 300.);
    Plot::new(chart, kind, names, size, 1., Language::English, &measure)
}

fn shapes(plot: &Plot, seen: std::ops::Range<f32>) -> Vec<Shape> {
    plot.shapes(seen, None, &Look::now(), &measure)
}

/// The bars: their color isn't the lines'.
fn bars(shapes: &[Shape]) -> Vec<(f32, f32, f32, f32)> {
    let tones = Look::now().tones;
    let bars = shapes.iter().filter_map(|shape| match shape {
        Shape::Box {
            x, y, w, h, color, ..
        } if tones.contains(color) => Some((*x, *y, *w, *h)),
        _ => None,
    });
    bars.collect()
}

fn strokes(shapes: &[Shape]) -> Vec<usize> {
    let strokes = shapes.iter().filter_map(|shape| match shape {
        Shape::Stroke { points, .. } => Some(points.len()),
        _ => None,
    });
    strokes.collect()
}

#[test]
fn bars_go_both_ways_from_zero() {
    let set = table(&["x", "#y"], &[&["a", "50"], &["b", "-25"], &["c", "NULL"]]);
    let lying = bars(&shapes(
        &plot(&set, Kind::Horizontal, &[1], false),
        0.0..300.,
    ));
    let [up, down] = lying[..] else {
        panic!("{lying:?}");
    };
    // They meet at zero, and are as long as what they are worth.
    assert!((down.0 + down.2 - up.0).abs() < 0.01);
    assert!((up.2 - down.2 * 2.).abs() < 0.01);

    let standing = bars(&shapes(&plot(&set, Kind::Bars, &[1], false), 0.0..300.));
    let [up, down] = standing[..] else {
        panic!("{standing:?}");
    };
    assert!((up.1 + up.3 - down.1).abs() < 0.01);
    assert!((up.3 - down.3 * 2.).abs() < 0.01);
}

#[test]
fn a_bar_says_its_value_whole_while_it_fits() {
    let rows: &[&[&str]] = &[
        &["a", "1234567890.25"],
        &["b", "1250000"],
        &["c", "300.75"],
        &["d", "45.25"],
    ];
    let set = table(&["x", "#y"], rows);
    let drawn = shapes(&plot(&set, Kind::Horizontal, &[1], false), 0.0..300.);
    let said = drawn.iter().filter_map(|shape| match shape {
        Shape::Text { side, text, .. } if *side == Side::Start => Some(text.as_str()),
        _ => None,
    });
    let said: Vec<_> = said.collect();
    assert_eq!(said, ["1.23B", "1250000", "300.75", "45.25"]);
}

/// Of few bars, the axis is right under the last one; of many, at the bottom.
#[gpui_kit::test]
fn the_axis_goes_under_the_last_bar(cx: &mut TestAppContext) {
    let temp = Temp::new();
    let (view, cx, server, _) = start(cx, &temp);
    let axis = |cx: &mut VisualTestContext| {
        let plot = cx.debug_bounds("database-chart-plot").unwrap();
        let axis = cx.debug_bounds("database-chart-axis").unwrap();
        (
            f32::from(axis.top() - plot.top()),
            f32::from(plot.bottom() - axis.bottom()),
        )
    };
    answer(&view, cx, &server, clients(3));
    click(cx, CHART);
    let (over, under) = axis(cx);
    assert!((over - 94.).abs() < 1., "{over}");
    assert!(under > 20., "{under}");
    // So does the image, which is no taller than what it has.
    click(cx, "database-chart-copy");
    let item = cx.read_from_clipboard().unwrap();
    let [ClipboardEntry::Image(copied)] = item.entries() else {
        panic!("it isn't an image");
    };
    let png = image::ImageFormat::Png;
    let image = image::load_from_memory_with_format(copied.bytes(), png).unwrap();
    assert!(image.height() < 2 * (94 + 20 + 80), "{}", image.height());

    // Over nothing, no bar is read.
    let plot = cx.debug_bounds("database-chart-plot").unwrap();
    let bar = plot.origin + gpui_kit::point(px(200.), px(20.));
    cx.simulate_mouse_move(bar, None, Modifiers::none());
    let hot = |cx: &VisualTestContext| read(&view, cx, |charting| charting.hot.is_some());
    assert!(hot(cx));
    let below = gpui_kit::point(bar.x, plot.bottom() - px(4.));
    cx.simulate_mouse_move(below, None, Modifiers::none());
    assert!(!hot(cx));

    answer(&view, cx, &server, clients(40));
    let (over, under) = axis(cx);
    assert!(over > 94. && under.abs() < 1., "{over} {under}");
}

#[test]
fn a_null_is_a_gap_in_the_line_and_a_lone_point_is_still_seen() {
    let rows: Vec<[String; 2]> = (0..200)
        .map(|at| {
            let value = match at {
                50 | 52 => "NULL".into(),
                at => (at + 1).to_string(),
            };
            [at.to_string(), value]
        })
        .collect();
    let rows: Vec<Vec<&str>> = (rows.iter())
        .map(|row| row.iter().map(String::as_str).collect())
        .collect();
    let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    let set = table(&["#anio", "#y"], &rows);
    let drawn = shapes(&plot(&set, Kind::Line, &[1], false), 0.0..300.);
    assert_eq!(strokes(&drawn), [50, 147]);
    let marks = drawn.iter().filter(|s| matches!(s, Shape::Mark { .. }));
    assert_eq!(marks.count(), 1, "the one between two gaps");
}

#[test]
fn only_what_is_seen_is_drawn_of_many() {
    let set = clients(50_000);
    let all = plot(&set, Kind::Horizontal, &[1], true);
    assert!(all.height() > 800_000.);
    let from = all.row(40_000).start;
    let drawn = bars(&shapes(&all, from..from + 280.));
    assert!((15..25).contains(&drawn.len()), "{}", drawn.len());
    assert_eq!(all.hit(100., from + 1.), Some(40_000));

    // Standing, no more than two for each px of its width.
    let dates = table(&["#anio", "#y"], &[]);
    let mut dates = dates;
    for at in 0..50_000 {
        dates.push(vec![Some(at.to_string()), Some((at % 977).to_string())]);
    }
    let thin = plot(&dates, Kind::Bars, &[1], false);
    assert!(bars(&shapes(&thin, 0.0..300.)).len() <= 1_600);
}

#[test]
fn a_point_is_found_where_it_is_drawn() {
    let plot = plot(&months(), Kind::Bars, &[2, 3], false);
    for at in 0..3 {
        let (x, y) = plot.end(at);
        assert_eq!(plot.hit(x, y), Some(at));
    }
    assert_eq!(plot.hit(1., 100.), None);
    assert_eq!(plot.hit(799., 100.), None);
}

#[test]
fn a_long_name_is_cut_to_its_room() {
    assert_eq!(cut("Ana", 60., false, &measure), "Ana");
    let long = cut(
        "Distribuidora Las Palmas de Occidente",
        60.,
        false,
        &measure,
    );
    assert_eq!(long, "Distribui…");
    assert_eq!(cut("a\nb", 60., false, &measure), "a b");
}

#[test]
fn any_text_makes_a_picture() {
    let set = table(&["x", "#y"], &[&["<b>&\u{1}\n\"ñ\"", "1"]]);
    let drawn = shapes(&plot(&set, Kind::Horizontal, &[1], false), 0.0..300.);
    let size = (800., 300.);
    let picture = Picture {
        svg: svg(size, hsla(0., 0., 1., 1.), &[((0., 0.), drawn)]),
        size,
        scale: 2.,
    };
    let png = picture.png().unwrap();
    let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();
    assert_eq!((image.width(), image.height()), (1600, 600));
}
