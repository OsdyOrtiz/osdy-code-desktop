//! The read-only subagents screen for all sessions in the shown workspace.

use super::*;
use crate::shared::i18n::t;
use gpui_kit::component::Selectable as _;

pub(super) struct WorkspaceAgentsView {
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
}

struct Close;
impl EventEmitter<Close> for WorkspaceAgentsView {}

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
        let view = cx.new(|_| WorkspaceAgentsView {
            focus: focus.clone(),
            workspace,
        });
        let subscription = cx.subscribe_in(&view, window, |this, _, _: &Close, window, cx| {
            this.close_overlay(window, cx);
        });
        self.overlay = Some((Overlay::WorkspaceAgents(view), subscription));
        focus.focus(window, cx);
        cx.notify();
    }

    fn render_subagent_groups(&self, cx: &App) -> Vec<Div> {
        self.current_space()
            .into_iter()
            .flat_map(|space| &space.tabs)
            .enumerate()
            .filter_map(|(tab_index, tab)| {
                // A workspace's tabs and their leaves give the visible order;
                // the pane map also contains sessions from other workspaces.
                let sessions: Vec<_> = tab
                    .leaves()
                    .into_iter()
                    .filter_map(|id| {
                        let pane = self.panes.get(&id)?;
                        let session = pane.session.clone().or_else(|| {
                            self.canvas_view(id)
                                .and_then(|view| view.read(cx).agent_session())
                                .or_else(|| {
                                    self.browser_view(id)
                                        .and_then(|view| view.read(cx).agent_session())
                                })
                        })?;
                        Some((id, session))
                    })
                    .collect();
                if sessions.is_empty() {
                    return None;
                }
                let title = tab
                    .focused()
                    .map(|id| self.pane_title(id))
                    .unwrap_or_default();
                let heading = t("Tab {number}: {title}")
                    .replace("{number}", &(tab_index + 1).to_string())
                    .replace("{title}", &title);
                Some(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(heading),
                        )
                        .children(sessions.into_iter().enumerate().map(
                            |(index, (id, session))| {
                                let session = session.read(cx);
                                let heading = t("Session {number}: {title}")
                                    .replace("{number}", &(index + 1).to_string())
                                    .replace("{title}", &session.title());
                                v_flex()
                                    .id(("workspace-subagents-session", id))
                                    .debug_selector(move || {
                                        format!("workspace-subagents-session-{id}")
                                    })
                                    .p_2()
                                    .rounded_lg()
                                    .bg(ui::surface())
                                    .child(
                                        div()
                                            .px_3()
                                            .py_1()
                                            .text_sm()
                                            .text_color(ui::muted())
                                            .truncate()
                                            .child(heading),
                                    )
                                    .child(session.workspace_subagents())
                            },
                        )),
                )
            })
            .collect()
    }
}

impl Render for WorkspaceAgentsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let groups = self.workspace.upgrade().map_or_else(Vec::new, |workspace| {
            workspace.read(cx).render_subagent_groups(cx)
        });
        let (backdrop, panel) = ui::screen(None);
        backdrop
            .occlude()
            .track_focus(&self.focus)
            .child(ui::pop_in(
                "workspace-subagents-screen",
                panel
                    .child(
                        ui::screen_header()
                            .child(Icon::new(IconName::Users).small().text_color(ui::muted()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t("Workspace subagents")),
                            )
                            .child(
                                Button::new("workspace-subagents-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::X))
                                    .tooltip(t("Close"))
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Close))),
                            ),
                    )
                    .child(
                        v_flex()
                            .id("workspace-subagents-body")
                            .flex_1()
                            .min_h_0()
                            .gap_4()
                            .p_4()
                            .overflow_y_scroll()
                            .when(groups.is_empty(), |body| {
                                body.child(
                                    div()
                                        .debug_selector(|| "workspace-subagents-empty".into())
                                        .text_sm()
                                        .text_color(ui::muted())
                                        .child(t("No active sessions in this workspace.")),
                                )
                            })
                            .children(groups),
                    ),
            ))
    }
}
