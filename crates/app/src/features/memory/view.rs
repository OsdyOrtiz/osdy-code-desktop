//! The memory screen: observation list, detail pane, search and scope.

use gentle_core::engram::{SectionKind, parse_sections};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{MemoryEvent, MemoryView};
use crate::shared::{
    i18n::{sync_placeholder, t},
    ui,
};

fn kind_color(kind: &str) -> Hsla {
    match kind.trim().to_ascii_lowercase().as_str() {
        "bugfix" | "bug" => ui::danger(),
        "decision" => ui::purple(),
        "architecture" => ui::info(),
        "discovery" | "learning" => ui::teal(),
        "pattern" => ui::success(),
        "config" | "preference" => ui::warning(),
        "session_summary" | "summary" => ui::champagne(),
        _ => ui::petal(),
    }
}

fn section_color(kind: SectionKind) -> Hsla {
    match kind {
        SectionKind::What => ui::info(),
        SectionKind::Why => ui::purple(),
        SectionKind::Where => ui::teal(),
        SectionKind::Learned => ui::success(),
    }
}

/// One line of the sync strip: a check or alert icon and the text.
fn sync_line(ok: bool, text: String) -> Div {
    h_flex()
        .gap_2()
        .child(
            Icon::new(if ok {
                IconName::CircleCheck
            } else {
                IconName::CircleAlert
            })
            .small()
            .text_color(if ok { ui::success() } else { ui::danger() }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(ui::fg())
                .child(text),
        )
}

impl Render for MemoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        sync_placeholder(
            &self.query,
            "Search memory (Enter)",
            &mut self.query_language,
            window,
            cx,
        );
        let selected = self
            .selected
            .and_then(|id| self.items.iter().find(|o| o.id == id))
            .cloned();
        // The rows are the scroll area's own children, so `list_scroll` can
        // bring the memory the screen opened on into view.
        let rows: Vec<AnyElement> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let id = o.id;
                let active = self.selected == Some(id);
                let row = v_flex()
                    .id(("memory", id as u64))
                    .px_3()
                    .py_2()
                    .gap_1()
                    .rounded_lg()
                    .cursor_pointer()
                    .border_1()
                    .border_color(transparent_black())
                    .when(active, |d| {
                        d.bg(ui::raised()).border_color(ui::border_strong())
                    })
                    .when(!active, |d| d.hover(|d| d.bg(ui::surface_hover())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(id);
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .min_w_0()
                            .child(ui::chip(o.kind.clone(), kind_color(&o.kind)).flex_shrink_0())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .text_color(ui::fg())
                                    .child(o.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(ui::faint())
                            .child(format!(
                                "{}{}",
                                o.updated_at
                                    .get(..16)
                                    .unwrap_or(&o.updated_at)
                                    .replace('T', " "),
                                o.project
                                    .as_ref()
                                    .filter(|_| self.all_projects)
                                    .map(|p| format!(" · {p}"))
                                    .unwrap_or_default()
                            )),
                    );
                ui::appear(("memory-row", i), div().child(row)).into_any_element()
            })
            .collect();

        let body: AnyElement = if let Some(error) = &self.error {
            div()
                .p_4()
                .child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(ui::danger().opacity(0.08))
                        .border_1()
                        .border_color(ui::danger().opacity(0.22))
                        .child(
                            Icon::new(IconName::CircleAlert)
                                .small()
                                .text_color(ui::danger())
                                .mt_0p5(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .text_color(ui::danger())
                                .child(error.render()),
                        ),
                )
                .into_any_element()
        } else if self.items.is_empty() && !self.loading {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .p_8()
                .child(Icon::new(IconName::Brain).text_color(ui::faint()))
                .child(
                    div()
                        .max_w(rems(420. / 16.))
                        .text_center()
                        .text_sm()
                        .text_color(ui::muted())
                        .child(t(if self.listed.is_empty() {
                            "Nothing remembered for this project yet. el Gentleman saves decisions, bugs and discoveries here as you work."
                        } else {
                            "No memories match."
                        })),
                )
                .into_any_element()
        } else {
            h_flex()
                .size_full()
                .items_start()
                .child(
                    div()
                        .id("memory-list")
                        .w(relative(0.4))
                        .min_w(rems(220. / 16.))
                        .max_w(rems(340. / 16.))
                        .h_full()
                        .flex_shrink_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.list_scroll)
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .p_2()
                        .children(rows)
                        .when(self.more, |d| {
                            d.child(
                                h_flex().pt_1().child(
                                    Button::new("memory-more")
                                        .small()
                                        .ghost()
                                        .icon(Icon::new(IconName::ChevronDown))
                                        .label(t("Load older memories"))
                                        .loading(self.loading)
                                        .on_click(cx.listener(|this, _, _, cx| this.load_more(cx))),
                                ),
                            )
                        }),
                )
                .child(
                    v_flex()
                        .id("memory-detail")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .p_5()
                        .gap_3()
                        .border_l_1()
                        .border_color(ui::border())
                        .when_some(selected, |d, o| {
                            d.child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui::fg())
                                    .child(o.title.clone()),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_1()
                                    .child(ui::chip(format!("#{}", o.id), ui::faint()))
                                    .child(ui::chip(o.kind.clone(), kind_color(&o.kind)))
                                    .when(!o.scope.is_empty(), |d| {
                                        d.child(ui::chip(o.scope.clone(), ui::petal()))
                                    })
                                    .when_some(o.topic_key.clone(), |d, k| {
                                        d.child(ui::chip(k, ui::champagne()))
                                    })
                                    .when(o.revision_count > 0, |d| {
                                        d.child(ui::chip(
                                            if o.revision_count == 1
                                                && crate::shared::i18n::language()
                                                    == gentle_core::i18n::Language::Spanish
                                            {
                                                t("{count} revision")
                                            } else {
                                                t("{count} revisions")
                                            }
                                            .replace("{count}", &o.revision_count.to_string()),
                                            ui::muted(),
                                        ))
                                    }),
                            )
                            .child(
                                if let Some(sections) = parse_sections(&o.content) {
                                    ui::card()
                                        .p_4()
                                        .gap_4()
                                        .children(sections.into_iter().enumerate().map(
                                            |(idx, section)| {
                                                let color = section_color(section.kind);
                                                v_flex()
                                                    .gap_1p5()
                                                    .child(h_flex().child(ui::chip(
                                                        t(section.kind.label()),
                                                        color,
                                                    )))
                                                    .child(
                                                        div().text_sm().text_color(ui::fg()).child(
                                                            TextView::markdown(
                                                                SharedString::from(format!(
                                                                    "memory-sec-{}-{}",
                                                                    o.id, idx
                                                                )),
                                                                section.body,
                                                            )
                                                            .selectable(true)
                                                            .style(ui::prose_style())
                                                            .list_style(ui::prose_list_style()),
                                                        ),
                                                    )
                                            },
                                        ))
                                        .into_any_element()
                                } else {
                                    ui::card()
                                        .p_4()
                                        .child(
                                            div().text_sm().text_color(ui::fg()).child(
                                                TextView::markdown(
                                                    SharedString::from(format!(
                                                        "memory-body-{}",
                                                        o.id
                                                    )),
                                                    o.content.clone(),
                                                )
                                                .selectable(true)
                                                .style(ui::prose_style())
                                                .list_style(ui::prose_list_style()),
                                            ),
                                        )
                                        .into_any_element()
                                },
                            )
                        }),
                )
                .into_any_element()
        };

        let all = self.all_projects;
        let (backdrop, panel) = ui::screen(None);
        backdrop.occlude().child(ui::pop_in(
            "memory-screen",
            panel
                .debug_selector(|| "memory-screen".into())
                .max_w(rems(1100. / 16.))
                .child(
                    ui::screen_header()
                        .child(Icon::new(IconName::Brain).small().text_color(ui::muted()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui::fg())
                                .child(t("Memory")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(ui::muted())
                                .child(match (&self.project, all) {
                                    (_, true) => t("Engram · all projects").to_string(),
                                    (Some(p), false) => format!("Engram · {p}"),
                                    (None, false) => "Engram".to_string(),
                                }),
                        )
                        .when(self.loading, |d| {
                            d.child(Spinner::new().small().color(ui::accent()))
                        })
                        .child(
                            Button::new("memory-sync")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::RefreshCw))
                                .label(t("Sync"))
                                .loading(self.syncing)
                                .tooltip(t(
                                    "Run engram sync here: export this project's new memories to .engram/",
                                ))
                                .on_click(cx.listener(|this, _, _, cx| this.sync(cx))),
                        )
                        .child(
                            Button::new("memory-close")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::X))
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(MemoryEvent::Close))),
                        ),
                )
                .child(
                    h_flex()
                        .px_4()
                        .py_3()
                        .gap_2()
                        .border_b_1()
                        .border_color(ui::border())
                        .child(
                            ui::field()
                                .flex_1()
                                .min_w_0()
                                .child(Icon::new(IconName::Search).small().text_color(ui::faint()))
                                .child(Input::new(&self.query).appearance(false).small()),
                        )
                        .child(ui::segmented(
                            "memory-scope",
                            &[t("This project"), t("All projects")],
                            Some(usize::from(all)),
                            cx.listener(|this, index: &usize, _, cx| {
                                let all = *index == 1;
                                if this.all_projects != all {
                                    this.all_projects = all;
                                    this.reload(cx);
                                }
                            }),
                        ))
                        .child(
                            Button::new("memory-refresh")
                                .ghost()
                                .small()
                                .icon(Icon::new(IconName::RefreshCw))
                                .tooltip(t("Reload"))
                                .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                        ),
                )
                .when_some(self.sync_result.clone(), |d, result| {
                    let (ok, text, ignored) = match result {
                        Ok(report) => (true, report.summary, report.ignored),
                        Err(error) => (false, error.render().to_string(), None),
                    };
                    let unignored = self.unignore_result.clone().map(|r| match r {
                        Ok(text) => (true, text),
                        Err(error) => (false, error.render().to_string()),
                    });
                    d.child(
                        v_flex()
                            .px_4()
                            .py_2()
                            .gap_1p5()
                            .bg(if ok { ui::success() } else { ui::danger() }.opacity(0.08))
                            .child(
                                sync_line(ok, text).child(
                                    Button::new("memory-sync-dismiss")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(IconName::X))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.sync_result = None;
                                            this.unignore_result = None;
                                            cx.notify();
                                        })),
                                ),
                            )
                            .when_some(ignored, |d, rule| {
                                d.child(
                                    h_flex()
                                        .gap_2()
                                        .child(
                                            Icon::new(IconName::TriangleAlert)
                                                .small()
                                                .text_color(ui::warning()),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_xs()
                                                .text_color(ui::fg())
                                                .child(
                                                    t("git ignores .engram/ ({rule}), so this sync won't be shared through the repository.")
                                                        .replace("{rule}", &rule.describe()),
                                                ),
                                        )
                                        .child(
                                            Button::new("memory-unignore")
                                                .ghost()
                                                .xsmall()
                                                .label(t("Stop ignoring"))
                                                .tooltip(t("Append !.engram/ to the repository's .gitignore"))
                                                .loading(self.unignoring)
                                                .on_click(
                                                    cx.listener(|this, _, _, cx| this.unignore(cx)),
                                                ),
                                        ),
                                )
                            })
                            .when_some(unignored, |d, (ok, text)| d.child(sync_line(ok, text))),
                    )
                })
                .child(div().flex_1().min_h_0().child(body)),
        ))
    }
}
