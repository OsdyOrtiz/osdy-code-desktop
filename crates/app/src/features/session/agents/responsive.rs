//! Shared responsive table and detail placement for the two Agents screens.

use super::*;

/// Measure the panel itself (inside the screen margins and width cap), not the
/// window or workspace. Only a breakpoint change needs a second layout pass.
pub(crate) fn measure_agents_layout(
    current: Layout,
    update: impl FnOnce(Layout, &mut App) + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let width = bounds.size.width.as_f32() * 16. / window.rem_size().as_f32();
            let next = Layout::for_width(width);
            if next != current {
                window.defer(cx, move |_, cx| update(next, cx));
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

pub(crate) fn render_agents_body(
    layout: Layout,
    tabs: Div,
    contents: AnyElement,
    detail: Option<(Option<AgentRow<'_>>, bool, u64)>,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let left = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .p_3()
        .gap_3()
        .debug_selector(|| "agents-list".into())
        .child(tabs)
        .child(
            div()
                .id("agents-left")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .overflow_y_scroll()
                .child(contents),
        );
    // `h_flex` centers its children: clip the body so a tall detail can't
    // draw over the footer, and stretch the side detail to scroll inside it.
    let body = h_flex()
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(left);
    let Some((selected, open, now)) = detail else {
        return body;
    };
    let side = !layout.detail_overlays_list();
    let compact = layout == Layout::Compact;
    if !side && (!open || selected.is_none()) {
        return body;
    }
    let detail = if side {
        v_flex()
            .w(rems(300. / 16.))
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .flex_shrink_0()
            .bg(ui::panel())
            .debug_selector(|| "agents-detail-side".into())
    } else {
        let layer = if compact {
            div().left_0().bg(ui::screen_bg())
        } else {
            ui::island(cx).w_full().max_w(rems(340. / 16.))
        };
        layer
            .flex()
            .flex_col()
            .absolute()
            .right_0()
            .top_0()
            .bottom_0()
            .debug_selector(move || {
                if compact {
                    "agents-detail-compact"
                } else {
                    "agents-detail-drawer"
                }
                .into()
            })
            .occlude()
            .child(
                div()
                    .self_end()
                    .pt_2()
                    .pr_3()
                    .debug_selector(|| "agents-detail-close".into())
                    .child(
                        Button::new("agents-detail-close")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if compact {
                                IconName::ArrowLeft
                            } else {
                                IconName::X
                            }))
                            .tooltip(t("Back to agents"))
                            .on_click(on_close),
                    ),
            )
    };
    body.child(
        detail.child(
            v_flex()
                .id("agents-detail")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .p_4()
                .overflow_y_scroll()
                .children(selected.map(|row| render_agent_detail(row, now))),
        ),
    )
}

pub(crate) fn render_agents_table(
    helpers: &[AgentRow<'_>],
    layout: Layout,
    now: u64,
    mut decorate: impl FnMut(usize, &AgentRow<'_>, Stateful<Div>) -> AnyElement,
) -> AnyElement {
    let wide = layout == Layout::Wide;
    let compact = layout == Layout::Compact;
    let line = || h_flex().w_full().min_w_0().overflow_hidden().px_3().gap_2();
    let cell = |width: f32| {
        div()
            .w(rems(width / 16.))
            .min_w_0()
            .flex_shrink_0()
            .truncate()
    };
    let number = |width| cell(width).text_right();
    let value = |width, text| {
        number(width)
            .text_size(ui::code_rems(12.))
            .font_family(ui::mono())
            .text_color(ui::muted())
            .child(text)
    };
    let model_cell = || cell(150.);
    let status_cell = || cell(84.);
    let head = line()
        .pb_1()
        .text_xs()
        .text_color(ui::faint())
        .debug_selector(|| "agents-table-header".into())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .debug_selector(|| "agents-header-name".into())
                .child(t("Agent")),
        )
        .when(wide, |d| {
            d.child(
                model_cell()
                    .debug_selector(|| "agents-header-model".into())
                    .child(t("Model")),
            )
        })
        .when(!compact, |d| {
            d.child(
                status_cell()
                    .debug_selector(|| "agents-header-status".into())
                    .child(t("Status")),
            )
        })
        .child(
            number(64.)
                .debug_selector(|| "agents-header-time".into())
                .child(t("Time")),
        )
        .when(!compact, |d| {
            d.child(
                number(52.)
                    .debug_selector(|| "agents-header-turns".into())
                    .child(t("Turns")),
            )
            .child(
                number(56.)
                    .debug_selector(|| "agents-header-tools".into())
                    .id("agents-tools-heading")
                    .tooltip(|window, cx| ui::tooltip(t("Tools")).build(window, cx))
                    .child(t("Tools.")),
            )
        });
    let rows = helpers.iter().enumerate().map(|(ix, entry)| {
        let helper = &entry.helper;
        let status = helper.status();
        let color = status_color(status);
        let status_text = match status {
            "running" => t("Running"),
            "waiting" => t("Waiting"),
            "queued" => t("Queued"),
            "done" | "finished" | "completed" | "succeeded" => t("Finished"),
            "failed" => t("Failed"),
            "error" => t("Error"),
            "aborted" => t("Aborted"),
            "cancelled" => t("Cancelled"),
            "stopped" => t("Stopped"),
            other => other,
        };
        let name = helper
            .label()
            .filter(|label| !label.is_empty())
            .unwrap_or(helper.agent());
        let full_model = helper.model().map(str::to_owned);
        let short_model = full_model
            .as_deref()
            .map(|model| model.split_once('/').map_or(model, |(_, short)| short))
            .unwrap_or("–");
        let row_id = SharedString::from(match entry.session {
            Some((pane, _)) => format!("workspace-agent-row-{pane}-{}", helper.id()),
            None => format!("agent-row-{}", helper.id()),
        });
        let marker = || {
            let dot = div()
                .flex_shrink_0()
                .size(rems(7. / 16.))
                .rounded_full()
                .bg(color);
            if status == "running" {
                ui::pulse(dot).into_any_element()
            } else {
                dot.into_any_element()
            }
        };
        let session = entry.session.map(|(_, label)| label);
        let mut hint = vec![name.to_owned()];
        if name != helper.agent() {
            hint.push(helper.agent().to_owned());
        }
        if let Some(workspace) = entry.workspace {
            hint.push(t("Workspace: {name}").replace("{name}", workspace));
        }
        if let Some(session) = session {
            hint.push(session.to_owned());
        }
        if let Some(model) = full_model.as_ref() {
            hint.push(model.clone());
        }
        if compact {
            hint.push(status_text.to_owned());
        }
        if let Some(step) = helper.last_step() {
            hint.push(step);
        }
        let hint = hint.join(" · ");
        let meta = if compact {
            t("{model} · {turns} turns · {tools} tools")
                .replace("{model}", short_model)
                .replace("{turns}", &count(helper.turns()))
                .replace("{tools}", &count(helper.tool_calls()))
        } else {
            match (wide, full_model.as_ref(), session) {
                (false, Some(_), Some(session)) => format!("{short_model} · {session}"),
                (false, Some(_), None) => short_model.to_owned(),
                (_, _, Some(session)) => session.to_owned(),
                _ => String::new(),
            }
        };
        let name_cell = v_flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .when(ix == 0, |d| d.debug_selector(|| "agents-first-name".into()))
            .id("agent-name")
            .tooltip(move |window, cx| ui::tooltip(hint.clone()).build(window, cx))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .when(compact, |d| d.child(marker()))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(ix == 0, |d| {
                                d.debug_selector(|| "agents-first-name-text".into())
                            })
                            .child(name.to_owned()),
                    ),
            )
            .when(entry.workspace.is_some() || !meta.is_empty(), |d| {
                let id = helper.id().to_owned();
                d.child(
                    h_flex()
                        .min_w_0()
                        .overflow_hidden()
                        .gap_1()
                        .text_xs()
                        .text_color(ui::muted())
                        .debug_selector(|| "agents-row-metadata".into())
                        .when_some(entry.workspace, |d, name| {
                            let selector = format!("agents-row-workspace-{name}");
                            d.child(
                                div()
                                    .min_w_0()
                                    .flex_shrink_0()
                                    .truncate()
                                    .when(!meta.is_empty(), |d| d.max_w(relative(0.5)))
                                    .debug_selector(move || selector)
                                    .child(name.to_owned()),
                            )
                        })
                        .when(!meta.is_empty(), |d| {
                            let meta = if entry.workspace.is_some() {
                                format!("· {meta}")
                            } else {
                                meta
                            };
                            d.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .debug_selector(|| "agents-row-summary".into())
                                    .when_some(entry.session, |d, (pane, _)| {
                                        // Keep the existing session-ownership selector on this line.
                                        d.child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .debug_selector(move || {
                                                    format!("workspace-agent-session-{pane}-{id}")
                                                })
                                                .child(meta.clone()),
                                        )
                                    })
                                    .when(entry.session.is_none(), |d| d.child(meta)),
                            )
                        }),
                )
            });
        let mut model = model_cell()
            .text_xs()
            .font_family(ui::mono())
            .text_color(ui::info())
            .when(ix == 0, |d| {
                d.debug_selector(|| "agents-first-model".into())
            })
            .child(short_model.to_owned())
            .id("agent-model");
        if let Some(full_model) = full_model {
            model =
                model.tooltip(move |window, cx| ui::tooltip(full_model.clone()).build(window, cx));
        }
        let row = line()
            .id(row_id)
            .py_2()
            .rounded_lg()
            .child(name_cell)
            .when(wide, |d| d.child(model))
            .when(!compact, |d| {
                d.child(
                    status_cell()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(color)
                        .when(ix == 0, |d| {
                            d.debug_selector(|| "agents-first-status".into())
                        })
                        .child(marker())
                        .child(div().min_w_0().truncate().child(status_text.to_owned())),
                )
            })
            .child(
                value(64., duration(helper.elapsed_ms(now)))
                    .when(ix == 0, |d| d.debug_selector(|| "agents-first-time".into())),
            )
            .when(!compact, |d| {
                d.child(value(52., count(helper.turns())).when(ix == 0, |d| {
                    d.debug_selector(|| "agents-first-turns".into())
                }))
                .child(
                    value(56., count(helper.tool_calls())).when(ix == 0, |d| {
                        d.debug_selector(|| "agents-first-tools".into())
                    }),
                )
            });
        decorate(ix, entry, row)
    });
    v_flex()
        .gap_0p5()
        .min_w_0()
        .child(head)
        .children(rows)
        .into_any_element()
}
