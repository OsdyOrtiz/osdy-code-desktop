//! Supervise the cached helpers and background jobs of the shown workspace.

use std::cmp::Reverse;
use std::collections::HashSet;

use super::*;
use crate::features::session::agents::{
    AgentRow, AgentsFilter, AgentsStats, Helper, JobRow, agents_filter_button, empty_state,
    measure_agents_layout, now_ms, render_agents_body, render_agents_header, render_agents_table,
    render_agents_tabs, render_thread, toggle_thread_tool,
};
use gentle_core::agents_layout::Layout;
use gpui_kit::component::{Disableable as _, Selectable as _};

type Target = (PaneId, String);

pub(super) struct WorkspaceAgentsView {
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    tab: AgentsTab,
    filter: AgentsFilter,
    selected: Option<Target>,
    layout: Layout,
    detail_open: bool,
    expanded_tools: HashSet<(String, usize)>,
    _ticker: Task<()>,
}

enum AgentsEvent {
    Close,
    OpenTranscript(Target),
}
impl EventEmitter<AgentsEvent> for WorkspaceAgentsView {}

struct WorkspaceSession {
    pane: PaneId,
    label: String,
    workspace: String,
    session: Entity<SessionView>,
}

#[derive(Clone, Copy)]
struct WorkspaceHelper<'a> {
    owner: &'a WorkspaceSession,
    helper: Helper<'a>,
}

impl<'a> WorkspaceHelper<'a> {
    fn row(self) -> AgentRow<'a> {
        AgentRow {
            helper: self.helper,
            session: Some((self.owner.pane, &self.owner.label)),
            workspace: Some(&self.owner.workspace),
        }
    }

    fn target(self) -> Target {
        (self.owner.pane, self.helper.id().to_string())
    }

    fn matches(self, (pane, helper): &Target) -> bool {
        self.owner.pane == *pane && self.helper.id() == helper
    }
}

impl Workspace {
    pub(super) fn render_usage_and_workspace_agents(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let usage = matches!(self.overlay, Some((Overlay::Usage(_), _)));
        let agents = matches!(self.overlay, Some((Overlay::WorkspaceAgents(_), _)));
        h_flex()
            .gap_1()
            .child(
                div().debug_selector(|| "title-usage".into()).child(
                    view::title_button("title-usage", IconName::ChartPie)
                        .selected(usage)
                        .tooltip(t("Usage & stats"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if matches!(this.overlay, Some((Overlay::Usage(_), _))) {
                                this.close_overlay(window, cx);
                            } else {
                                this.open_usage(window, cx);
                            }
                        })),
                ),
            )
            .when(self.current_space().is_some(), |row| {
                row.child(
                    div()
                        .debug_selector(|| "title-workspace-subagents".into())
                        .child(
                            view::title_button("title-workspace-subagents", IconName::Users)
                                .selected(agents)
                                .tooltip(t("Workspace subagents"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if matches!(
                                        this.overlay,
                                        Some((Overlay::WorkspaceAgents(_), _))
                                    ) {
                                        this.close_overlay(window, cx);
                                    } else {
                                        this.open_workspace_agents(window, cx);
                                    }
                                })),
                        ),
                )
            })
    }

    fn open_workspace_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_space().is_none() {
            return;
        }
        let focus = cx.focus_handle();
        let workspace = cx.entity().downgrade();
        let view = cx.new(|cx| WorkspaceAgentsView {
            focus: focus.clone(),
            workspace,
            tab: AgentsTab::default(),
            filter: AgentsFilter::default(),
            selected: None,
            layout: Layout::default(),
            detail_open: false,
            expanded_tools: HashSet::new(),
            // The child can be the only view drawing an inactive session.
            // Refresh its cached projection and elapsed times while open.
            _ticker: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }),
        });
        let subscription =
            cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                AgentsEvent::Close => this.close_overlay(window, cx),
                AgentsEvent::OpenTranscript(target) => {
                    this.open_workspace_transcript(target, window, cx)
                }
            });
        self.prepare_overlay_replacement(window, cx);
        self.overlay = Some((Overlay::WorkspaceAgents(view), subscription));
        focus.focus(window, cx);
        cx.notify();
    }

    fn workspace_agent_sessions(&self, cx: &App) -> Vec<WorkspaceSession> {
        let Some(space) = self.current_space() else {
            return Vec::new();
        };
        let mut sessions = Vec::new();
        // Tabs and their leaves give visible order. The pane map also
        // contains other workspaces; an unbuilt tab has no live session.
        for (index, tab) in space.tabs.iter().enumerate() {
            let tab_title = tab
                .focused()
                .map(|pane| self.pane_title(pane))
                .unwrap_or_default();
            let tab_label = t("Tab {number}: {title}")
                .replace("{number}", &(index + 1).to_string())
                .replace("{title}", &tab_title);
            let tab_sessions: Vec<_> = tab
                .leaves()
                .into_iter()
                .filter_map(|pane| self.closing_agent(pane, cx).map(|session| (pane, session)))
                .collect();
            let split = tab_sessions.len() > 1;
            for (index, (pane, session)) in tab_sessions.into_iter().enumerate() {
                let label = if split {
                    let session = t("Session {number}: {title}")
                        .replace("{number}", &(index + 1).to_string())
                        .replace("{title}", &session.read(cx).title());
                    format!("{tab_label} / {session}")
                } else {
                    tab_label.clone()
                };
                sessions.push(WorkspaceSession {
                    pane,
                    label,
                    workspace: space.name.clone(),
                    session,
                });
            }
        }
        sessions
    }

    fn open_workspace_transcript(
        &mut self,
        (pane, helper): &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = *pane;
        if !self
            .pane_location(pane)
            .is_some_and(|(space, _)| space == self.current)
        {
            return;
        }
        let Some(session) = self.closing_agent(pane, cx) else {
            return;
        };
        self.close_overlay(window, cx);
        self.reveal_pane(pane, window, cx);
        if let Some(canvas) = self.canvas_view(pane) {
            canvas.update(cx, |view, cx| view.reveal_existing_agent(window, cx));
        } else if let Some(browser) = self.browser_view(pane) {
            browser.update(cx, |view, cx| view.reveal_existing_agent(window, cx));
        }
        session.update(cx, |view, cx| {
            view.open_agent_transcript(helper.clone(), cx)
        });
    }
}

impl WorkspaceAgentsView {
    fn dismiss_detail(&mut self, cx: &mut Context<Self>) {
        self.detail_open = false;
        cx.notify();
    }

    fn render_agents(
        &self,
        helpers: &[WorkspaceHelper<'_>],
        selected: Option<WorkspaceHelper<'_>>,
        now: u64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let rows: Vec<_> = helpers.iter().copied().map(WorkspaceHelper::row).collect();
        render_agents_table(&rows, self.layout, now, |index, _, row| {
            let entry = helpers[index];
            let target = entry.target();
            let is_selected = selected.is_some_and(|selected| selected.matches(&target));
            let id = format!("workspace-agent-row-{}-{}", target.0, target.1);
            row.debug_selector(move || id)
                .cursor_pointer()
                .when(is_selected, |d| d.bg(ui::selected()))
                .when(!is_selected, |d| d.hover(|d| d.bg(ui::surface_hover())))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    this.selected = Some(target.clone());
                    this.detail_open =
                        this.layout.detail_overlays_list() && event.click_count() < 2;
                    if event.click_count() >= 2 {
                        this.tab = AgentsTab::Activity;
                    }
                    cx.notify();
                }))
                .into_any_element()
        })
    }

    fn render_activity(
        &self,
        mut entries: Vec<WorkspaceHelper<'_>>,
        selected: Option<WorkspaceHelper<'_>>,
        cx: &Context<Self>,
    ) -> AnyElement {
        entries.sort_by_key(|entry| Reverse(entry.helper.activity_at()));
        v_flex()
            .gap_3()
            .children(entries.into_iter().map(|entry| {
                let target = entry.target();
                let (pane, id) = (target.0, &target.1);
                let selector = format!("workspace-agent-activity-{pane}-{id}");
                let selected = selected.is_some_and(|current| current.matches(&target));
                let activity = entry.owner.session.read(cx).render_helper_activity(
                    entry.helper,
                    Some(t("Open its session to load activity.")),
                    |id, thread, truncated| {
                        render_thread(
                            &format!("{pane}-{id}"),
                            thread,
                            truncated,
                            &self.expanded_tools,
                            |key| {
                                cx.listener(move |this, _, _, cx| {
                                    toggle_thread_tool(&mut this.expanded_tools, &key);
                                    cx.notify();
                                })
                            },
                        )
                    },
                );
                v_flex()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .gap_1()
                    .child(
                        h_flex()
                            .id("select-thread")
                            .px_3()
                            .py_1()
                            .gap_2()
                            .rounded_md()
                            .cursor_pointer()
                            .when(selected, |row| row.bg(ui::selected()))
                            .hover(|row| row.bg(ui::surface_hover()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected = Some(target.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .child(entry.helper.agent().to_string()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(ui::muted())
                                    .child(entry.owner.label.clone()),
                            ),
                    )
                    .child(activity)
            }))
            .into_any_element()
    }

    fn render_jobs(mut jobs: Vec<(&WorkspaceSession, JobRow)>, cx: &App) -> AnyElement {
        jobs.sort_by_key(|(_, job)| Reverse(job.started_at));
        v_flex()
            .gap_1()
            .children(jobs.into_iter().map(|(owner, job)| {
                v_flex()
                    .id(SharedString::from(format!(
                        "workspace-agent-job-{}-{}",
                        owner.pane,
                        job.id()
                    )))
                    .gap_0p5()
                    .child(
                        div()
                            .px_3()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(owner.label.clone()),
                    )
                    .child(
                        owner
                            .session
                            .read(cx)
                            .render_agents_job(&job, &owner.session.downgrade()),
                    )
            }))
            .into_any_element()
    }
}

impl Render for WorkspaceAgentsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sessions = self.workspace.upgrade().map_or_else(Vec::new, |workspace| {
            workspace.read(cx).workspace_agent_sessions(cx)
        });
        let mut helpers = Vec::new();
        let mut states = Vec::new();
        for owner in &sessions {
            let view = owner.session.read(cx);
            match view.workspace_helpers() {
                Ok(entries) => {
                    helpers.extend(
                        entries
                            .into_iter()
                            .map(|helper| WorkspaceHelper { owner, helper }),
                    );
                }
                Err(message) => states.push((owner, message)),
            }
        }
        let on_jobs = self.tab == AgentsTab::Jobs;
        let jobs = if on_jobs {
            sessions
                .iter()
                .flat_map(|owner| {
                    owner
                        .session
                        .read(cx)
                        .job_rows()
                        .into_iter()
                        .map(move |job| (owner, job))
                })
                .collect()
        } else {
            Vec::new()
        };
        let stats = if on_jobs {
            AgentsStats::jobs(jobs.iter().map(|(_, job)| job))
        } else {
            AgentsStats::helpers(
                helpers.iter().map(|entry| entry.helper),
                helpers.is_empty() || helpers.iter().any(|entry| entry.helper.has_progress()),
            )
        };
        let visible: Vec<_> = helpers
            .into_iter()
            .filter(|entry| self.filter.keeps(&entry.helper))
            .collect();
        let selected = self
            .selected
            .as_ref()
            .and_then(|target| visible.iter().copied().find(|entry| entry.matches(target)))
            .or_else(|| visible.first().copied());

        let now = now_ms();
        let layout = self.layout;
        let detail_open = layout.detail_overlays_list()
            && self.tab == AgentsTab::Agents
            && self.detail_open
            && selected.is_some();
        let tabs = render_agents_tabs("workspace-agent-", self.tab, |tab| {
            cx.listener(move |this, _, _, cx| {
                this.tab = tab;
                this.detail_open = false;
                cx.notify();
            })
        });
        let contents = if sessions.is_empty() {
            div()
                .debug_selector(|| "workspace-subagents-empty".into())
                .child(empty_state(
                    IconName::Users,
                    t("No active sessions in this workspace."),
                ))
                .into_any_element()
        } else if on_jobs {
            if jobs.is_empty() {
                empty_state(
                    IconName::Activity,
                    t(
                        "No background jobs yet. Commands the agent runs in the background show up here.",
                    ),
                )
            } else {
                Self::render_jobs(jobs, cx)
            }
        } else {
            let rows = match self.tab {
                AgentsTab::Agents => self.render_agents(&visible, selected, now, cx),
                AgentsTab::Activity => self.render_activity(visible, selected, cx),
                AgentsTab::Jobs => unreachable!(),
            };
            v_flex()
                .gap_2()
                .child(rows)
                .children(states.into_iter().map(|(owner, message)| {
                    let pane = owner.pane;
                    v_flex()
                        .id(("workspace-subagents-session", pane))
                        .debug_selector(move || format!("workspace-subagents-session-{pane}"))
                        .px_3()
                        .py_2()
                        .gap_1()
                        .rounded_lg()
                        .bg(ui::surface())
                        .child(div().truncate().text_sm().child(owner.label.clone()))
                        .child(div().text_xs().text_color(ui::muted()).child(message))
                }))
                .into_any_element()
        };

        let close = cx.listener(|_, _, _, cx| cx.emit(AgentsEvent::Close));
        let header = render_agents_header(
            t("Workspace subagents"),
            layout,
            stats,
            Button::new("workspace-subagents-close")
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::X))
                .tooltip(t("Close"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(AgentsEvent::Close))),
        );
        let footer = h_flex()
            .px_4()
            .py_3()
            .gap_2()
            .border_t_1()
            .border_color(ui::border())
            .when(!on_jobs, |footer| {
                footer.child(
                    agents_filter_button(self.filter, layout).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.filter = this.filter.next();
                            this.detail_open = false;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(div().flex_1())
            .child(
                Button::new("workspace-agent-footer-close")
                    .ghost()
                    .small()
                    .when(layout == Layout::Compact, |d| {
                        d.icon(Icon::new(IconName::X)).tooltip(t("Close"))
                    })
                    .when(layout != Layout::Compact, |d| d.label(t("Close")))
                    .on_click(close),
            )
            .when(!on_jobs, |footer| {
                let target = selected.map(WorkspaceHelper::target);
                footer.child(
                    div()
                        .debug_selector(|| "workspace-agent-transcript".into())
                        .child(
                            Button::new("workspace-agent-transcript")
                                .primary()
                                .small()
                                .icon(Icon::new(IconName::MessageSquare))
                                .when(layout != Layout::Compact, |d| d.label(t("Open transcript")))
                                .tooltip(t("Open transcript"))
                                .disabled(target.is_none())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    if let Some(target) = &target {
                                        cx.emit(AgentsEvent::OpenTranscript(target.clone()));
                                    }
                                })),
                        ),
                )
            });

        let body = render_agents_body(
            layout,
            tabs,
            contents,
            (!on_jobs).then_some((selected.map(WorkspaceHelper::row), detail_open, now)),
            cx.listener(|this, _, _, cx| this.dismiss_detail(cx)),
            cx,
        );
        let (backdrop, panel) = ui::screen(None);
        let entity = cx.weak_entity();
        backdrop
            .occlude()
            .track_focus(&self.focus)
            .on_action(cx.listener(move |this, _: &CloseOverlay, _, cx| {
                if detail_open {
                    this.dismiss_detail(cx);
                } else {
                    cx.propagate();
                }
            }))
            .child(ui::pop_in(
                "workspace-subagents-screen",
                panel
                    .child(measure_agents_layout(layout, move |next, cx| {
                        let _ = entity.update(cx, |this, cx| {
                            this.layout = next;
                            cx.notify();
                        });
                    }))
                    .child(header)
                    .child(body)
                    .child(footer),
            ))
    }
}
