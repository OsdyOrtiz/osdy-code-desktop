//! Local stats tab: range toggle, totals, 30-day chart, model, provider and
//! project tables.

use std::path::Path;

use gentle_core::transcript::format_tokens;
use gentle_core::usage::stats::{
    DayStats, ProviderStats, StatsRange, StatsSummary, UNKNOWN, format_cost,
};
use gentle_core::usage::time::day_label_in;
use gentle_core::usage_sort::{Direction, Sort, cmp_text, ordered_rows};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{segmented, status_line};
use crate::features::usage::{Metric, StatsColumn, StatsSource, StatsState, StatsTable, UsageView};
use crate::shared::{
    i18n::{language, t},
    ui,
};

fn stats_name(name: &str) -> &str {
    if name == UNKNOWN { t("unknown") } else { name }
}

type ColumnSpec = (StatsColumn, &'static str, f32);

impl StatsTable {
    fn title(self) -> &'static str {
        match self {
            Self::Models => "Models",
            Self::Providers => "Providers",
            Self::Projects => "Projects",
        }
    }
}

impl StatsSource {
    /// What the tab says about rows left out or files skipped.
    pub(in crate::features::usage) fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        match self {
            StatsSource::Files { data, .. } => {
                if !data.skipped_large.is_empty() {
                    let count = data.skipped_large.len();
                    notes.push(
                        t(if count == 1 {
                            "Skipped {count} session file larger than 64 MiB."
                        } else {
                            "Skipped {count} session files larger than 64 MiB."
                        })
                        .replace("{count}", &count.to_string()),
                    );
                }
                if data.unreadable > 0 {
                    notes.push(
                        t("{count} session file(s) could not be read.")
                            .replace("{count}", &data.unreadable.to_string()),
                    );
                }
            }
            StatsSource::Shell { notes: shell, .. } => {
                notes.extend(shell.iter().map(|note| t(note).to_string()))
            }
        }
        notes
    }

    /// Whether the chart's days carry their cost.
    pub(in crate::features::usage) fn day_cost(&self) -> bool {
        match self {
            StatsSource::Files { .. } => true,
            StatsSource::Shell { day_cost, .. } => *day_cost,
        }
    }
}

impl UsageView {
    pub(super) fn render_stats(&self, cx: &mut Context<Self>) -> AnyElement {
        let (source, summary) = match &self.stats {
            StatsState::Idle | StatsState::Loading => {
                return h_flex()
                    .gap_2()
                    .text_sm()
                    .text_color(ui::muted())
                    .child(Spinner::new().small().color(ui::muted()))
                    .child(t("Reading session history…"))
                    .into_any_element();
            }
            StatsState::Loaded { source, summary } => (source, summary),
        };
        let range_button = |id: &'static str, label: &'static str, range: StatsRange| {
            Button::new(id)
                .xsmall()
                .ghost()
                .selected(self.range == range)
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_range(range, cx)))
        };
        let notes = source.notes();
        let day_cost = source.day_cost();
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .gap_2()
                    .child(ui::section_label(t("Range")))
                    .child(div().flex_1())
                    .child(
                        segmented()
                            .child(range_button(
                                "usage-range-all",
                                t("All time"),
                                StatsRange::All,
                            ))
                            .child(range_button(
                                "usage-range-30d",
                                t("30 days"),
                                StatsRange::Month,
                            ))
                            .child(range_button(
                                "usage-range-7d",
                                t("7 days"),
                                StatsRange::Week,
                            )),
                    ),
            )
            .child(Self::render_totals(summary))
            .child(self.render_chart(summary, day_cost, cx))
            .child(self.render_models(summary, cx))
            .children(
                summary
                    .providers
                    .as_deref()
                    .map(|providers| self.render_providers(providers, cx)),
            )
            .child(self.render_projects(summary, cx))
            .children(
                notes
                    .into_iter()
                    .map(|note| status_line(ui::warning(), Some(IconName::CircleAlert), note)),
            )
            .into_any_element()
    }

    fn render_totals(summary: &StatsSummary) -> AnyElement {
        let tile = |i: usize, label: &'static str, value: String, color: Hsla| {
            ui::appear(
                ("usage-tile", i),
                ui::card()
                    .flex_1()
                    .min_w(rems(104. / 16.))
                    .gap_1()
                    .px_3()
                    .py_2p5()
                    .child(ui::section_label(t(label)))
                    .child(
                        div()
                            .truncate()
                            .text_size(ui::code_rems(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_family(ui::mono())
                            .text_color(color)
                            .child(value),
                    ),
            )
        };
        let totals = &summary.totals;
        let detail = |label: &'static str, value: u64| {
            h_flex()
                .gap_1p5()
                .text_xs()
                .child(div().text_color(ui::faint()).child(t(label)))
                .child(
                    div()
                        .text_color(ui::muted())
                        .font_family(ui::mono())
                        .text_size(ui::code_rems(12.))
                        .child(format_tokens(value)),
                )
        };
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(tile(0, "Tokens", format_tokens(totals.total), ui::fg()))
                    .child(tile(
                        1,
                        "Cost",
                        format_cost(language(), totals.cost),
                        ui::champagne(),
                    ))
                    .child(tile(2, "Sessions", summary.sessions.to_string(), ui::fg()))
                    .child(tile(3, "Messages", summary.messages.to_string(), ui::fg()))
                    .child(tile(
                        4,
                        "Active days",
                        summary.active_days.to_string(),
                        ui::fg(),
                    )),
            )
            .child(
                h_flex()
                    .gap_4()
                    .flex_wrap()
                    .px_1()
                    .child(detail("input", totals.input))
                    .child(detail("output", totals.output))
                    .child(detail("cache read", totals.cache_read))
                    .child(detail("cache write", totals.cache_write)),
            )
            .into_any_element()
    }

    /// The daily chart. `day_cost` is false when the days carry no cost
    /// (Gentle Shell's answer): then only tokens are offered.
    fn render_chart(
        &self,
        summary: &StatsSummary,
        day_cost: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let metric = self.metric;
        let value = |day: &DayStats| match metric {
            Metric::Tokens => day.tokens as f64,
            Metric::Cost => day.cost,
        };
        let max = summary.daily.iter().map(value).fold(0.0, f64::max);
        let metric_button = |id: &'static str, label: &'static str, m: Metric| {
            Button::new(id)
                .xsmall()
                .ghost()
                .selected(metric == m)
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.metric = m;
                    cx.notify();
                }))
        };
        let language = language();
        let first = summary
            .daily
            .first()
            .map(|d| day_label_in(language, d.day))
            .unwrap_or_default();
        let last = summary
            .daily
            .last()
            .map(|d| day_label_in(language, d.day))
            .unwrap_or_default();
        let bar_color = match metric {
            Metric::Tokens => ui::accent(),
            Metric::Cost => ui::champagne(),
        };
        ui::card()
            .gap_3()
            .p_4()
            .child(
                h_flex()
                    .gap_2()
                    .child(ui::section_label(
                        t("Last {count} days").replace("{count}", &summary.daily.len().to_string()),
                    ))
                    .child(div().flex_1())
                    .when(day_cost, |d| {
                        d.child(
                            segmented()
                                .child(metric_button(
                                    "usage-metric-tokens",
                                    t("Tokens"),
                                    Metric::Tokens,
                                ))
                                .child(metric_button("usage-metric-cost", t("Cost"), Metric::Cost)),
                        )
                    }),
            )
            .child(
                h_flex()
                    .h(px(110.))
                    .items_end()
                    .gap(px(3.))
                    .p_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(ui::border())
                    .bg(ui::well())
                    .children(summary.daily.iter().map(|day| {
                        let v = value(day);
                        let fraction = if max > 0.0 { (v / max) as f32 } else { 0.0 };
                        let mut tip = t("{day} · {count} tokens")
                            .replace("{day}", &day_label_in(language, day.day))
                            .replace("{count}", &format_tokens(day.tokens));
                        if day_cost {
                            tip.push_str(&format!(" · {}", format_cost(language, day.cost)));
                        }
                        div()
                            .id(SharedString::from(format!("usage-day-{}", day.day)))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .justify_end()
                            .rounded_sm()
                            .hover(|s| s.bg(ui::surface_hover()))
                            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                            .child(
                                div()
                                    .w_full()
                                    .h(relative(fraction))
                                    .when(v > 0.0, |d| d.min_h(px(2.)))
                                    .rounded_sm()
                                    .bg(bar_color),
                            )
                    })),
            )
            .child(
                h_flex()
                    .text_xs()
                    .text_color(ui::faint())
                    .child(first)
                    .child(div().flex_1())
                    .child(
                        div()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(12.))
                            .child(t("peak {value}").replace(
                                "{value}",
                                &match metric {
                                    Metric::Tokens => format_tokens(max as u64),
                                    Metric::Cost => format_cost(language, max),
                                },
                            )),
                    )
                    .child(div().flex_1())
                    .child(last),
            )
            .into_any_element()
    }

    fn table_header(
        &self,
        table: StatsTable,
        columns: &[ColumnSpec],
        cx: &mut Context<Self>,
    ) -> Div {
        h_flex()
            .px_2()
            .pb_1p5()
            .gap_2()
            .border_b_1()
            .border_color(ui::border())
            .text_xs()
            .text_color(ui::faint())
            .children(columns.iter().map(|&(column, label, width)| {
                let name = column == StatsColumn::Name;
                let direction = self.stats_sort[table as usize]
                    .filter(|sort| sort.column == column)
                    .map(|sort| sort.direction);
                let chevron = direction.map(|direction| {
                    Icon::new(match direction {
                        Direction::Ascending => IconName::ChevronUp,
                        Direction::Descending => IconName::ChevronDown,
                    })
                    .size(rems(10. / 16.))
                    .flex_shrink_0()
                    .text_color(ui::accent())
                });
                let (before, after) = if name {
                    (None, chevron)
                } else {
                    (chevron, None)
                };
                let tip = t("Sort by {column}").replace("{column}", t(label));
                h_flex()
                    .id((label, table as usize))
                    .debug_selector(move || format!("usage-{}-{label}", table.title()))
                    .gap_0p5()
                    .when(name, |d| d.flex_1().min_w_0())
                    .when(!name, |d| {
                        d.w(rems(width / 16.)).flex_shrink_0().justify_end()
                    })
                    .cursor_pointer()
                    .hover(|s| s.text_color(ui::fg()))
                    .children(before)
                    .child(div().min_w_0().truncate().child(t(label)))
                    .children(after)
                    .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let sort = &mut this.stats_sort[table as usize];
                        let initial = if name {
                            Direction::Ascending
                        } else {
                            Direction::Descending
                        };
                        *sort = Some(Sort::select(*sort, column, initial));
                        cx.notify();
                    }))
            }))
    }

    fn numeric(width: f32, text: String) -> Div {
        div()
            .w(rems(width / 16.))
            .flex_shrink_0()
            .text_right()
            .text_size(ui::code_rems(12.))
            .font_family(ui::mono())
            .text_color(ui::muted())
            .child(text)
    }

    /// A table card: section heading, column header, rows.
    fn table(
        &self,
        table: StatsTable,
        columns: &[ColumnSpec],
        empty: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        ui::card()
            .gap_2()
            .p_3()
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .child(ui::section_label(t(table.title()))),
            )
            .child(self.table_header(table, columns, cx))
            .when(empty, |d| {
                d.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(t("No usage in this range.")),
                )
            })
    }

    fn table_row() -> Div {
        h_flex()
            .px_2()
            .py_1p5()
            .gap_2()
            .min_w_0()
            .rounded_lg()
            .text_sm()
            .hover(|s| s.bg(ui::surface_hover()))
    }

    fn render_models(&self, summary: &StatsSummary, cx: &mut Context<Self>) -> AnyElement {
        use StatsColumn::*;
        let table = StatsTable::Models;
        let rows = ordered_rows(
            &summary.models,
            self.stats_sort[table as usize],
            |column, a, b| match column {
                Name => cmp_text(stats_name(&a.model), stats_name(&b.model)),
                Messages => a.messages.cmp(&b.messages),
                Tokens => a.tokens.cmp(&b.tokens),
                Cost => a.cost.total_cmp(&b.cost),
                Share => a.share.total_cmp(&b.share),
                Sessions => unreachable!("Models has no Sessions column"),
            },
        );
        self.table(
            table,
            &[
                (Name, "Model", 0.),
                (Messages, "Messages", 64.),
                (Tokens, "Tokens", 64.),
                (Cost, "Cost", 72.),
                (Share, "Share", 44.),
            ],
            rows.is_empty(),
            cx,
        )
        .child(
            v_flex()
                .gap_0p5()
                .children(rows.into_iter().map(|(i, model)| {
                    ui::appear(
                        ("usage-model", i),
                        Self::table_row()
                            .debug_selector(move || format!("usage-model-row-{i}"))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_color(ui::fg())
                                            .truncate()
                                            .child(stats_name(&model.model).to_string()),
                                    )
                                    // Gentle Shell's answer names no provider.
                                    .when(!model.provider.is_empty(), |d| {
                                        d.child(
                                            ui::chip(
                                                stats_name(&model.provider).to_string(),
                                                ui::info(),
                                            )
                                            .flex_shrink_0(),
                                        )
                                    }),
                            )
                            .child(Self::numeric(64., model.messages.to_string()))
                            .child(Self::numeric(64., format_tokens(model.tokens)))
                            .child(Self::numeric(72., format_cost(language(), model.cost)))
                            .child(Self::numeric(
                                44.,
                                format!("{}%", (model.share * 100.0).round() as i64),
                            )),
                    )
                })),
        )
        .into_any_element()
    }

    /// Per provider; only Gentle Shell 5.0.0 on reports it (the file scan
    /// and older Shells show the provider beside each model, or nothing).
    fn render_providers(&self, providers: &[ProviderStats], cx: &mut Context<Self>) -> AnyElement {
        use StatsColumn::*;
        let table = StatsTable::Providers;
        let rows = ordered_rows(
            providers,
            self.stats_sort[table as usize],
            |column, a, b| match column {
                Name => cmp_text(stats_name(&a.provider), stats_name(&b.provider)),
                Messages => a.messages.cmp(&b.messages),
                Tokens => a.tokens.cmp(&b.tokens),
                Cost => a.cost.total_cmp(&b.cost),
                Share => a.share.total_cmp(&b.share),
                Sessions => unreachable!("Providers has no Sessions column"),
            },
        );
        self.table(
            table,
            &[
                (Name, "Provider", 0.),
                (Messages, "Messages", 64.),
                (Tokens, "Tokens", 64.),
                (Cost, "Cost", 72.),
                (Share, "Share", 44.),
            ],
            rows.is_empty(),
            cx,
        )
        .child(
            v_flex()
                .gap_0p5()
                .children(rows.into_iter().map(|(i, provider)| {
                    ui::appear(
                        ("usage-provider", i),
                        Self::table_row()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(ui::fg())
                                    .truncate()
                                    .child(stats_name(&provider.provider).to_string()),
                            )
                            .child(Self::numeric(64., provider.messages.to_string()))
                            .child(Self::numeric(64., format_tokens(provider.tokens)))
                            .child(Self::numeric(72., format_cost(language(), provider.cost)))
                            .child(Self::numeric(
                                44.,
                                format!("{}%", (provider.share * 100.0).round() as i64),
                            )),
                    )
                })),
        )
        .into_any_element()
    }

    fn render_projects(&self, summary: &StatsSummary, cx: &mut Context<Self>) -> AnyElement {
        use StatsColumn::*;
        let table = StatsTable::Projects;
        let rows = ordered_rows(
            &summary.projects,
            self.stats_sort[table as usize],
            |column, a, b| match column {
                Name => cmp_text(&a.project, &b.project),
                Sessions => a.sessions.cmp(&b.sessions),
                Messages => a.messages.cmp(&b.messages),
                Tokens => a.tokens.cmp(&b.tokens),
                Cost => a.cost.total_cmp(&b.cost),
                Share => unreachable!("Projects has no Share column"),
            },
        );
        self.table(
            table,
            &[
                (Name, "Project", 0.),
                (Sessions, "Sessions", 60.),
                (Messages, "Messages", 64.),
                (Tokens, "Tokens", 64.),
                (Cost, "Cost", 72.),
            ],
            rows.is_empty(),
            cx,
        )
        .child(
            v_flex()
                .gap_0p5()
                .children(rows.into_iter().map(|(i, project)| {
                    let path = Path::new(&project.project);
                    let (prefix, leaf) = if path.is_absolute() {
                        ui::split_path(path)
                    } else {
                        (String::new(), project.project.clone())
                    };
                    ui::appear(
                        ("usage-project", i),
                        Self::table_row()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(ui::faint())
                                            .child(prefix),
                                    )
                                    .child(
                                        div().min_w_0().truncate().text_color(ui::fg()).child(leaf),
                                    ),
                            )
                            .child(Self::numeric(60., project.sessions.to_string()))
                            .child(Self::numeric(64., project.messages.to_string()))
                            .child(Self::numeric(64., format_tokens(project.tokens)))
                            .child(Self::numeric(72., format_cost(language(), project.cost))),
                    )
                })),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gentle_core::usage::stats::{ModelStats, StatsSummary};
    use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

    use crate::features::usage::{StatsSource, StatsState, Tab, UsageView};

    #[gpui::test]
    fn clicking_the_models_token_header_reorders_the_rendered_rows(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let model = |name: &str, tokens| ModelStats {
            model: name.into(),
            provider: String::new(),
            tokens,
            cost: 0.,
            messages: 1,
            share: 0.,
        };
        let (_, cx) = cx.add_window_view(|_, _| {
            let mut view = UsageView::initial(None);
            view.tab = Tab::Stats;
            view.stats = StatsState::Loaded {
                source: StatsSource::Shell {
                    notes: vec![],
                    day_cost: false,
                },
                summary: StatsSummary {
                    totals: Default::default(),
                    messages: 2,
                    sessions: 1,
                    active_days: 1,
                    models: vec![model("small", 2), model("large", 10)],
                    projects: vec![],
                    providers: None,
                    daily: vec![],
                },
            };
            view
        });
        cx.run_until_parked();

        let small_first = |cx: &mut VisualTestContext| {
            cx.debug_bounds("usage-model-row-0").unwrap().origin.y
                < cx.debug_bounds("usage-model-row-1").unwrap().origin.y
        };
        assert!(small_first(cx), "no sort preserves the summary's order");

        let click_tokens = |cx: &mut VisualTestContext| {
            let header = cx.debug_bounds("usage-Models-Tokens").unwrap().center();
            cx.simulate_click(header, Modifiers::none());
            cx.run_until_parked();
        };
        click_tokens(cx);
        assert!(!small_first(cx), "first click puts the largest model first");
        click_tokens(cx);
        assert!(
            small_first(cx),
            "second click puts the smallest model first"
        );
    }
}
