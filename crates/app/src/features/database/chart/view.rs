//! The chart as it is drawn: its controls, what it says over the plot, the plot
//! with the point being read, and why there is none.

use gentle_core::sql::chart::{CAP, MAX_Y, measures};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;

use super::super::results::hint;
use super::*;

const KINDS: [(Kind, IconName, &str); 3] = [
    (Kind::Bars, IconName::ChartColumn, "Bars"),
    (Kind::Horizontal, IconName::ChartGantt, "Horizontal bars"),
    (Kind::Line, IconName::Activity, "Lines"),
];
const AGGREGATES: [Aggregate; 5] = [
    Aggregate::Sum,
    Aggregate::Average,
    Aggregate::Min,
    Aggregate::Max,
    Aggregate::Count,
];
/// The plot is never lower, in px at 100 %: the pane scrolls instead.
const LEAST: f32 = 120.;

/// The mark of a series, as the plot draws it.
fn mark(series: usize, kind: Kind) -> impl IntoElement {
    let color = Look::now().tones[series % 4];
    let series = if kind == Kind::Line { series } else { 1 };
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let side = f32::from(bounds.size.width);
            let shape = Shape::Mark {
                series,
                x: side / 2.,
                y: side / 2.,
                r: side * 0.4,
                color,
            };
            plot::paint(&[shape], bounds.origin, window, cx);
        },
    )
    .flex_none()
    .size(rems(11. / 16.))
}

fn picker(id: &'static str) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .outline()
        .xsmall()
        .dropdown_caret(true)
}

/// What a control is of, before it.
fn labelled(label: String, control: impl IntoElement) -> Div {
    h_flex()
        .min_w_0()
        .gap_1p5()
        .child(
            div()
                .max_w(rems(180. / 16.))
                .truncate()
                .text_xs()
                .text_color(ui::muted())
                .child(label),
        )
        .child(control)
}

fn short_name(text: String) -> Div {
    div().max_w(rems(160. / 16.)).truncate().child(text)
}

impl DatabaseView {
    /// The choice between the grid and the chart, in the results' header.
    pub(in super::super) fn render_view_switch(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.query().results.grid()?;
        let view = cx.weak_entity();
        let charting = self.query().results.charting().is_some();
        Some(ui::icon_segmented(
            "database-results-view",
            &[
                (IconName::Table, t("Grid")),
                (IconName::ChartColumn, t("Chart")),
            ],
            Some(usize::from(charting)),
            self.is_toolbar_tight(),
            move |at, window, cx| {
                let _ = view.update(cx, |this, cx| this.show_chart(*at == 1, window, cx));
            },
        ))
    }

    /// The buttons at the end of the results' header, in place of the grid's.
    pub(in super::super) fn render_picture_buttons(&self, cx: &mut Context<Self>) -> Option<Div> {
        let charting = self.query().results.charting()?;
        charting.worked.as_ref()?.drawn.as_ref()?;
        let button = |id: &'static str, icon, label: &'static str| {
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .map(|button| match self.is_results_tight() {
                    true => button.tooltip(t(label)),
                    false => button.label(t(label)),
                })
        };
        Some(
            h_flex()
                .flex_none()
                .gap_1()
                .child(
                    button("database-chart-copy", IconName::Copy, "Copy image")
                        .on_click(cx.listener(|this, _, window, cx| this.copy_picture(window, cx))),
                )
                .child(
                    button("database-chart-save", IconName::Image, "Save image…")
                        .on_click(cx.listener(|this, _, window, cx| this.save_picture(window, cx))),
                ),
        )
    }

    pub(in super::super) fn render_chart(
        &self,
        charting: &Charting,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(worked) = &charting.worked else {
            return hint(t("Working out the chart…")).into_any_element();
        };
        let set = &worked.asked.part.set;
        if let (None, Err(Missing::Numbers(counting))) = (&charting.chosen, &worked.automatic) {
            return self.render_nothing_to_chart(set, counting, cx);
        }
        let (Some(drawn), Some(choice)) = (&worked.drawn, charting.choice()) else {
            return hint(t("There are no rows to chart."))
                .debug_selector(|| "database-chart-empty".into())
                .into_any_element();
        };
        v_flex()
            .id("database-chart")
            .debug_selector(|| "database-chart".into())
            .size_full()
            .overflow_y_scroll()
            .px_3()
            .pt_2()
            .pb_1p5()
            .child(self.render_chart_controls(charting, worked, choice, cx))
            .child(self.render_caption(worked, drawn, cx))
            .child(self.render_plot(charting, worked, drawn, window, cx))
            .into_any_element()
    }

    /// Without a number to draw, what can be.
    fn render_nothing_to_chart(
        &self,
        set: &ResultSet,
        counting: &Choice,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (counting, x) = (counting.clone(), preview(&set.columns[counting.x]));
        let why = "A chart needs one for the Y axis. You can also count how many rows there are of each value.";
        let count = Button::new("database-chart-count")
            .debug_selector(|| "database-chart-count".into())
            .small()
            .label(Message::with("Count rows by {x}", [("{x}", x)]).render())
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(charting) = this.charting_mut() {
                    charting.chosen = Some(counting.clone());
                    charting.focus.focus(window, cx);
                    cx.notify();
                }
            }));
        let back = Button::new("database-chart-grid")
            .debug_selector(|| "database-chart-grid".into())
            .small()
            .icon(Icon::new(IconName::Table))
            .label(t("Back to the grid"))
            .on_click(cx.listener(|this, _, window, cx| this.show_chart(false, window, cx)));
        let about = v_flex()
            .flex_none()
            .m_auto()
            .max_w(rems(420. / 16.))
            .items_center()
            .text_center()
            .gap_1p5()
            .child(
                Icon::new(IconName::ChartColumn)
                    .size(rems(22. / 16.))
                    .text_color(ui::muted()),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("This result has no numeric columns")),
            )
            .child(div().text_sm().text_color(ui::muted()).child(t(why)))
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_center()
                    .mt_2()
                    .gap_2()
                    .child(count)
                    .child(back),
            );
        v_flex()
            .id("database-chart-nothing")
            .debug_selector(|| "database-chart-nothing".into())
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .child(about)
            .into_any_element()
    }

    fn render_chart_controls(
        &self,
        charting: &Charting,
        worked: &Worked,
        choice: &Choice,
        cx: &mut Context<Self>,
    ) -> Div {
        let set = &worked.asked.part.set;
        let kinds = KINDS.map(|(_, icon, label)| (icon, t(label)));
        let view = cx.weak_entity();
        let kinds = ui::icon_segmented(
            "database-chart-kind",
            &kinds,
            KINDS.iter().position(|(kind, ..)| *kind == choice.kind),
            self.is_toolbar_tight(),
            move |at, _, cx| {
                let kind = KINDS[*at].0;
                let _ = view.update(cx, |this, cx| {
                    this.choose(cx, |choice| (choice.kind, choice.all) = (kind, false));
                });
            },
        );

        let columns: Vec<_> = set.columns.iter().map(|name| preview(name)).collect();
        let (x, view) = (choice.x, cx.weak_entity());
        let x_name = columns[x].clone();
        let across = picker("database-chart-x")
            .child(short_name(x_name.clone()))
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(320.));
                columns.iter().enumerate().fold(menu, |menu, (at, name)| {
                    let view = view.clone();
                    menu.item(PopupMenuItem::new(name.clone()).checked(at == x).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.choose(cx, |choice| (choice.x, choice.all) = (at, false));
                            });
                        },
                    ))
                })
            });

        let repeats = (worked.drawn.as_ref()).is_some_and(|drawn| drawn.chart.repeats);
        let adds = repeats && choice.y.iter().any(|y| *y != Y::Rows);
        let aggregate = adds.then(|| {
            let (now, view) = (choice.aggregate, cx.weak_entity());
            let how = picker("database-chart-aggregate")
                .label(aggregate_name(now))
                .dropdown_menu(move |menu, _, _| {
                    AGGREGATES.into_iter().fold(menu, |menu, aggregate| {
                        let view = view.clone();
                        menu.item(
                            PopupMenuItem::new(aggregate_name(aggregate))
                                .checked(aggregate == now)
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.choose(cx, |choice| choice.aggregate = aggregate);
                                    });
                                }),
                        )
                    })
                });
            let label = Message::with("{x} repeats:", [("{x}", x_name)]).render();
            labelled(label, how)
        });

        // Seeing every name isn't another chart.
        let same = Choice {
            all: false,
            ..choice.clone()
        };
        let automatic = worked.automatic.as_ref().is_ok_and(|app| *app != same);
        let automatic = automatic.then(|| {
            Button::new("database-chart-automatic")
                .debug_selector(|| "database-chart-automatic".into())
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::RefreshCw))
                .label(t("Automatic"))
                .tooltip(t("Go back to what the app picks by itself"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(charting) = this.charting_mut() {
                        charting.chosen = None;
                        cx.notify();
                    }
                }))
        });
        h_flex()
            .flex_none()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1p5()
            .child(kinds)
            .child(labelled(t("X axis").into(), across))
            .child(labelled(
                t("Y axis").into(),
                self.render_y_picker(charting, set, choice, cx),
            ))
            .children(aggregate)
            .children(automatic)
    }

    /// One Y or more, in a list that stays open.
    fn render_y_picker(
        &self,
        charting: &Charting,
        set: &ResultSet,
        choice: &Choice,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let shown = choice.y.iter().enumerate().map(|(series, y)| {
            h_flex()
                .gap_1()
                .child(mark(series, choice.kind))
                .child(short_name(name(set, *y)))
        });
        let trigger = picker("database-chart-y").child(h_flex().gap_2().children(shown));
        let (view, weak) = (cx.entity(), cx.weak_entity());
        Popover::new("database-chart-y-list")
            .trigger(trigger)
            .open(charting.listing.is_some())
            .track_focus(&charting.list_focus)
            .on_open_change(move |open, window, cx| {
                let _ = weak.update(cx, |this, cx| this.list_measures(*open, window, cx));
            })
            .appearance(false)
            .content(move |_, _, cx| view.update(cx, |this, cx| this.render_measures(cx)))
    }

    fn list_measures(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(charting) = self.charting_mut() {
            charting.listing = open.then_some(0);
            let to = match open {
                true => &charting.list_focus,
                false => &charting.focus,
            };
            to.focus(window, cx);
            cx.notify();
        }
    }

    fn toggle_measure(&mut self, y: Y, cx: &mut Context<Self>) {
        self.choose(cx, |choice| {
            choice.toggle(y);
        });
    }

    fn render_measures(&self, cx: &mut Context<Self>) -> Div {
        let charting = self.query().results.charting();
        let Some((charting, worked, choice)) = charting.and_then(|charting| {
            let worked = charting.worked.as_ref()?;
            Some((charting, worked, charting.choice()?))
        }) else {
            return div();
        };
        let set = worked.asked.part.set.clone();
        let list = measures(&set);
        let at = charting.listing.unwrap_or_default();
        let (count, now) = (list.len(), list.get(at).copied());
        let rows = list.into_iter().enumerate().map(|(row, y)| {
            let chosen = choice.y.contains(&y);
            // One always stays, and no more than what can be told apart.
            let fixed = match chosen {
                true => choice.y.len() == 1,
                false => choice.y.len() == MAX_Y,
            };
            let text = div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(fixed, |text| text.text_color(ui::muted()))
                .child(name(&set, y));
            ui::picker_row(
                ("database-chart-measure", row),
                row == at,
                chosen,
                None,
                text,
            )
            .debug_selector(move || format!("database-chart-measure-{row}"))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(charting) = this.charting_mut() {
                    charting.listing = Some(row);
                }
                this.toggle_measure(y, cx);
            }))
        });
        let keys = cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            let key = event.keystroke.key.as_str();
            match key {
                "down" | "up" => {
                    let step = if key == "down" { 1 } else { count - 1 };
                    if let Some(charting) = this.charting_mut() {
                        charting.listing = Some((at + step) % count);
                        cx.notify();
                    }
                }
                "enter" | "space" => {
                    if let Some(y) = now {
                        this.toggle_measure(y, cx);
                    }
                }
                "escape" => this.list_measures(false, window, cx),
                _ => return,
            }
            cx.stop_propagation();
        });
        ui::island(cx)
            .track_focus(&charting.list_focus)
            .w(rems(240. / 16.))
            .p_1p5()
            .text_sm()
            .on_key_down(keys)
            .child(
                v_flex()
                    .id("database-chart-measures")
                    .max_h(rems(300. / 16.))
                    .overflow_y_scroll()
                    .children(rows),
            )
    }

    fn render_caption(&self, worked: &Worked, drawn: &Drawn, cx: &mut Context<Self>) -> Div {
        let see = |label: &'static str, all: bool| {
            Button::new("database-chart-all")
                .debug_selector(|| "database-chart-all".into())
                .link()
                .xsmall()
                .label(t(label).replace("{count}", &CAP.to_string()))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.choose(cx, |choice| choice.all = all)),
                )
        };
        let capped = worked.capped(drawn).map(|text| {
            let selector = format!("database-chart-capped: {text}");
            h_flex()
                .debug_selector(move || selector)
                .gap_1()
                .child(text)
                .when(drawn.choice.kind == Kind::Horizontal, |line| {
                    line.child(match drawn.choice.all {
                        true => see("See the {count} largest", false),
                        false => see("See them all", true),
                    })
                })
        });
        let title = worked.title(drawn);
        let selector = format!("database-chart-title: {title}");
        let notes = worked.notes(drawn).into_iter().map(|note| {
            let selector = format!("database-chart-note: {}", note.text);
            h_flex()
                .debug_selector(move || selector)
                .min_w_0()
                .gap_1()
                .when(note.warning, |line| {
                    line.text_color(ui::warning())
                        .child(Icon::new(IconName::TriangleAlert).xsmall())
                })
                .child(div().min_w_0().child(note.text))
        });
        h_flex()
            .flex_none()
            .flex_wrap()
            .pt_2()
            .pb_0p5()
            .gap_x_2()
            .gap_y_0p5()
            .text_xs()
            .text_color(ui::muted())
            .child(
                div()
                    .debug_selector(move || selector)
                    .min_w_0()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui::fg())
                    .child(title),
            )
            .children(capped)
            .children(notes)
    }

    fn render_plot(
        &self,
        charting: &Charting,
        worked: &Worked,
        drawn: &Drawn,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hot = charting.hot(charting.focus.is_focused(window));
        let (before, view) = (charting.size, cx.weak_entity());
        let measure = canvas(
            move |bounds, window, cx| {
                let now = bounds.size;
                let moved = |a: Pixels, b: Pixels| (a - b).abs() > px(0.5);
                if moved(now.width, before.width) || moved(now.height, before.height) {
                    window.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if let Some(charting) = this.charting_mut() {
                                charting.size = now;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, (), _, _| {},
        );
        let said = hot.map(|hot| worked.read(drawn, hot));
        let about = Message::with(
            "{title}. {count} values. The arrows read them one by one.",
            [
                ("{title}", worked.title(drawn)),
                ("{count}", count(drawn.chart.points.len())),
            ],
        );
        let reading = said.as_ref().map(|(label, values)| {
            let values = values.iter().map(|(name, value)| format!("{name} {value}"));
            format!("{label}: {}", values.collect::<Vec<_>>().join(", "))
        });
        let selector = reading
            .as_ref()
            .map(|said| format!("database-chart-tip: {said}"));
        let selector = selector.unwrap_or_default();
        let tip = said.zip(hot).zip(charting.plot.as_ref());
        let offset = f32::from(charting.scroll.offset().y);
        let tip = tip.map(|((said, hot), plot)| tip_of(plot, hot, offset, said, cx));
        div()
            .id("database-chart-plot")
            .debug_selector(|| "database-chart-plot".into())
            .track_focus(&charting.focus)
            .role(Role::Image)
            .aria_label(about.render())
            .when_some(reading, |plot, reading| plot.aria_description(reading))
            .relative()
            .flex_1()
            .min_h(rems(LEAST / 16.))
            .w_full()
            .on_key_down(cx.listener(Self::chart_key))
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(charting) = this.charting_mut() {
                    charting.focus.focus(window, cx);
                }
            }))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over && let Some(charting) = this.charting_mut() {
                    charting.hot = None;
                    cx.notify();
                }
            }))
            .child(measure.absolute().inset_0())
            .children(
                (charting.plot.clone()).map(|plot| self.render_shapes(plot, hot, charting, cx)),
            )
            .children(tip.map(|tip| tip.debug_selector(move || selector)))
    }

    /// The plot; horizontal bars scroll over their axis, which is right under
    /// them when they are few.
    fn render_shapes(
        &self,
        plot: Rc<Plot>,
        hot: Option<usize>,
        charting: &Charting,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = Look::now();
        let (s, lying, height) = (plot.s, plot.is_horizontal(), plot.height());
        let foot = lying.then(|| {
            let plot = plot.clone();
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    plot::paint(&plot.foot(&look), bounds.origin, window, cx);
                },
            )
            .size_full()
        });
        let foot = foot.map(|foot| {
            div()
                .debug_selector(|| "database-chart-axis".into())
                .flex_none()
                .w_full()
                .h(px(FOOT * s))
                .child(foot)
        });
        let shapes = canvas(|_, _, _| {}, {
            let plot = plot.clone();
            move |bounds, (), window, cx| {
                let mask = window.content_mask().bounds;
                let top = f32::from(mask.top() - bounds.top()).max(0.);
                let seen = top..f32::from(mask.bottom() - bounds.top()).max(top);
                let measure = |text: &str, bold| measured(text, bold, TEXT * s, window);
                let shapes = plot.shapes(seen, hot, &look, &measure);
                plot::paint(&shapes, bounds.origin, window, cx);
            }
        });
        let over = cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
            let Some(charting) = this.charting_mut() else {
                return;
            };
            let bounds = charting.scroll.bounds();
            let at = event.position - bounds.origin - charting.scroll.offset();
            let point = plot
                .hit(f32::from(at.x), f32::from(at.y))
                .filter(|_| bounds.contains(&event.position));
            let hot = point.map(|point| Hot {
                point,
                by_key: false,
            });
            if charting.hot != hot {
                charting.hot = hot;
                cx.notify();
            }
        });
        let rows = div()
            .id("database-chart-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&charting.scroll)
            .child(shapes.w_full().h(px(height)));
        v_flex()
            .size_full()
            .on_mouse_move(over)
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .map(|rows| match lying {
                        true => rows.h(px(height)),
                        false => rows.flex_1(),
                    })
                    .child(rows)
                    .when(lying, |rows| rows.vertical_scrollbar(&charting.scroll)),
            )
            .children(foot)
    }
}

/// What a point says, beside it and inside the plot.
fn tip_of(
    plot: &Plot,
    hot: usize,
    offset: f32,
    (label, values): (String, Vec<(String, String)>),
    cx: &App,
) -> Div {
    let s = plot.s;
    let (width, height) = plot.size;
    let (x, y) = plot.end(hot);
    let tall = (values.len() as f32 * 18. + 36.) * s;
    let top = (y + offset - tall / 2.).min(height - tall - 4. * s).max(0.);
    let rows = values.into_iter().enumerate();
    let rows = rows.map(|(series, (name, value))| {
        h_flex()
            .gap_1p5()
            .child(mark(series, plot.kind()))
            .child(div().min_w_0().truncate().child(name))
            .child(div().flex_1().min_w_2())
            .child(div().flex_none().child(value))
    });
    ui::island(cx)
        .absolute()
        .top(px(top))
        .map(|tip| match x > width / 2. {
            true => tip.right(px((width - x + 14. * s).max(8. * s))),
            false => tip.left(px(x + 14. * s)),
        })
        .max_w(px(width * 0.6))
        .px_2p5()
        .py_2()
        .rounded_lg()
        .flex()
        .flex_col()
        .gap_0p5()
        .text_xs()
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
        .children(rows)
}
