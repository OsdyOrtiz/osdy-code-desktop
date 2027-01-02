use gentle_core::sql::colors::{Set, SqlColors, swatches};
use gentle_core::sql::highlight::Part;
// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

use super::SqlColorsSection;
use crate::shared::{sql_colors, themes, ui};

fn open(cx: &mut TestAppContext) -> (Entity<SqlColorsSection>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        sql_colors::read_from(None, cx);
        cx.set_reduce_motion(true);
    });
    let mut section = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| SqlColorsSection::new(window, cx));
        section = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(1000.), px(900.)));
    draw(cx);
    (section.unwrap(), cx)
}

/// Twice: what opens over a button finds its place in the second.
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    for _ in 0..2 {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} isn't there"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    draw(cx);
}

fn chosen(cx: &mut VisualTestContext) -> SqlColors {
    cx.update(|_, cx| sql_colors::chosen(cx))
}

fn theme(name: &str) -> themes::Theme {
    let catalog = themes::load_catalog(Vec::new(), Vec::new());
    catalog.into_iter().find(|t| t.name == name).unwrap()
}

#[gpui::test]
fn a_set_is_chosen_with_a_click(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    for (selector, set) in [
        ("sql-set-1", Set::ManagementStudio),
        ("sql-set-2", Set::HighContrast),
        ("sql-set-3", Set::Custom),
        ("sql-set-0", Set::Theme),
    ] {
        click(cx, selector);
        assert_eq!(chosen(cx).set(), set);
    }
}

#[gpui::test]
fn a_swatch_or_a_code_gives_a_part_its_color_for_this_kind_of_theme(cx: &mut TestAppContext) {
    for (name, light) in [("Mapache Neon Tokyo", false), ("GitHub Light", true)] {
        themes::with_test_theme(&theme(name), || {
            let (_, cx) = open(cx);
            click(cx, "sql-set-1");
            click(cx, "sql-color-1");
            // Opening it chooses nothing.
            assert_eq!(chosen(cx).set(), Set::ManagementStudio);
            click(cx, "sql-swatch-3");
            let green = swatches(light, 0)[3].color;
            let colors = chosen(cx);
            assert_eq!(colors.set(), Set::Custom);
            assert_eq!(colors.color(Part::Text, light), Some(green));
            assert!(!colors.is_own(Part::Text, !light));

            // The code, whole again since the field has it selected.
            click(cx, "sql-color-4");
            cx.simulate_input("#12");
            draw(cx);
            assert!(cx.debug_bounds("sql-color-wrong").is_some());
            assert!(!chosen(cx).is_own(Part::Function, light));
            cx.simulate_input("34Ab");
            draw(cx);
            assert!(cx.debug_bounds("sql-color-wrong").is_none());
            assert_eq!(chosen(cx).color(Part::Function, light), Some(0x1234ab));
            cx.simulate_keystrokes("enter");
            draw(cx);
            assert!(cx.debug_bounds("sql-picker").is_none());
            assert_eq!(chosen(cx).color(Part::Text, light), Some(green));
        });
    }
}

#[gpui::test]
fn a_part_or_everything_goes_back(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let light = themes::palette(|p| p.light);
    click(cx, "sql-set-2");
    assert!(cx.debug_bounds("sql-reset-0").is_none());
    for (button, swatch) in [
        ("sql-color-0", "sql-swatch-4"),
        ("sql-color-2", "sql-swatch-5"),
    ] {
        click(cx, button);
        click(cx, swatch);
        click(cx, "sql-picker-done");
    }
    click(cx, "sql-reset-0");
    let colors = chosen(cx);
    assert!(!colors.is_own(Part::Keyword, light));
    assert!(colors.is_own(Part::Number, light));
    assert_eq!(
        colors.color(Part::Keyword, light),
        colors.of(Set::HighContrast, Part::Keyword, light)
    );
    // The picker's own, which shows the color it went back to.
    click(cx, "sql-color-2");
    click(cx, "sql-picker-reset");
    assert!(!chosen(cx).is_own(Part::Number, light));
    assert!(cx.debug_bounds("sql-picker").is_some());
    click(cx, "sql-swatch-1");
    click(cx, "sql-picker-done");
    click(cx, "sql-reset-all");
    assert!(chosen(cx).is_default());
}

#[gpui::test]
fn a_color_hard_to_read_is_told_and_still_chosen(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let ground = ui::popover_bg().to_rgb();
    let byte = |channel: f32| (channel * 255.).round() as u32;
    let ground = byte(ground.r) << 16 | byte(ground.g) << 8 | byte(ground.b);
    click(cx, "sql-set-2");
    assert!(cx.debug_bounds("sql-warning-0").is_none());
    click(cx, "sql-color-0");
    cx.simulate_input(&gentle_core::sql::colors::hex(ground));
    draw(cx);
    assert!(cx.debug_bounds("sql-warning-0").is_some());
    assert!(cx.debug_bounds("sql-picker-warning").is_some());
    let light = themes::palette(|p| p.light);
    assert_eq!(chosen(cx).color(Part::Keyword, light), Some(ground));
}

#[gpui::test]
fn escape_a_press_outside_and_its_own_button_close_the_picker(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let is_open = |cx: &mut VisualTestContext| cx.debug_bounds("sql-picker").is_some();
    click(cx, "sql-color-1");
    assert!(is_open(cx));
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!is_open(cx));
    click(cx, "sql-color-1");
    click(cx, "sql-color-1");
    assert!(!is_open(cx));
    click(cx, "sql-color-1");
    click(cx, "sql-set-1");
    assert!(!is_open(cx));
    assert_eq!(chosen(cx).set(), Set::ManagementStudio);
}

/// Nor leaves the window, in one column or two.
#[gpui::test]
fn the_picker_never_covers_the_start_of_the_query(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    for width in [1000., 740.] {
        cx.simulate_resize(size(px(width), px(900.)));
        draw(cx);
        for button in [
            "sql-color-0",
            "sql-color-1",
            "sql-color-2",
            "sql-color-5",
            "sql-color-6",
        ] {
            click(cx, button);
            let query = cx.debug_bounds("sql-example").unwrap();
            let picker = cx.debug_bounds("sql-picker").unwrap();
            let clear = picker.top() >= query.bottom() || picker.left() > query.left() + px(330.);
            assert!(clear, "{button} at {width}: {picker:?} over {query:?}");
            assert!(picker.left() >= px(0.) && picker.right() <= px(width));
            cx.simulate_keystrokes("escape");
            draw(cx);
        }
    }
}
