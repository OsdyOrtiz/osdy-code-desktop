//! Expanded navigator: workspace groups contain the same workspace rows
//! and tab accordions as the ungrouped section. Both levels fold independently.

use super::parts::{INDENT, ROW};
use super::*;
use gentle_core::workspaces::{show_workspace_group_member, workspace_group_rows};

impl Workspace {
    pub(in super::super) fn render_accordion_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.tab_search.read(cx).value().trim().to_lowercase();
        let searching = !query.is_empty();
        let spaces = self.sidebar_spaces();
        let (ungrouped, grouped) = workspace_group_rows(
            self.groups.iter().map(|group| group.id),
            self.spaces.iter().map(|space| space.group),
        );
        let mut matches = 0;
        let mut row = |index, cx: &mut Context<Self>| {
            let space: &SpaceEntry = &spaces[index];
            let tabs = self.visible_tabs(index, cx);
            if searching && tabs.is_empty() && !space.name.to_lowercase().contains(&query) {
                return None;
            }
            matches += 1;
            Some(self.accordion_space(space, &tabs, searching, cx))
        };
        let mut list = v_flex()
            .id("accordion-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pb_2()
            .gap_px()
            .child(self.workspace_section(cx))
            .children(ungrouped.into_iter().filter_map(|index| row(index, cx)));
        for (position, (group, members)) in self.groups.iter().zip(grouped).enumerate() {
            let count = members.len();
            let rows: Vec<_> = members
                .iter()
                .copied()
                .filter(|&index| {
                    show_workspace_group_member(group.collapsed, spaces[index].current, searching)
                })
                .filter_map(|index| row(index, cx))
                .collect();
            if searching && rows.is_empty() && !self.renaming_group(group.id) {
                continue;
            }
            // A fold or a search only hides rows; it doesn't change the group's activity.
            let light = Light::most_urgent(members.into_iter().map(|i| spaces[i].activity.light()));
            let hue = Mark::new(&group.name, group.badge).hue();
            list = list.child(
                v_flex()
                    .flex_none()
                    .mt_1()
                    .child(self.workspace_group_header(position, group, count, light, cx))
                    .when(!rows.is_empty(), |d| {
                        // Members hang from the group's own color, like tabs
                        // from their workspace.
                        d.child(
                            v_flex()
                                .ml(rems(12. / 16.))
                                .pl(rems(4. / 16.))
                                .border_l_1()
                                .border_color(hue.opacity(0.45))
                                .gap_px()
                                .children(rows),
                        )
                    }),
            );
        }
        if searching && matches == 0 {
            list = list.child(Self::quiet_row(t("No matching workspaces or sessions"), 0.));
        }
        v_flex()
            .size_full()
            .pt_2()
            .child(self.sidebar_search(cx))
            .child(list)
            .children(self.ungroup_drop_zone(cx))
            .child(self.global_activity_row())
            .child(self.new_tab_tiles(("sidebar-add-agent", "sidebar-add-terminal"), cx))
            .into_any_element()
    }

    fn accordion_space(
        &self,
        space: &SpaceEntry,
        tabs: &[TabEntry],
        searching: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = searching || self.sidebar_space_open(space.index);
        // The shown workspace keeps its surface card and its tab indent guide.
        let workspace = v_flex()
            .flex_none()
            .gap_px()
            .rounded_lg()
            .when(space.current, |d| d.my_0p5().pb_1().bg(ui::surface()))
            .child(self.space_row(space, Some(open), "accordion-space", cx));
        if !open {
            return workspace;
        }
        let mut guide = v_flex()
            .flex_none()
            .ml(rems(10. / 16.))
            .pl(rems(4. / 16.))
            .border_l_1()
            .border_color(if space.current {
                ui::petal().opacity(0.55)
            } else {
                ui::border().opacity(0.6)
            })
            .gap_px();
        if tabs.is_empty() {
            guide = guide.child(Self::quiet_row(t("No sessions yet"), INDENT - 14.));
        }
        for tab in tabs {
            guide = guide.child(self.tab_row(tab, INDENT - 14., cx));
            if tab.panes > 1 {
                guide = guide.children(self.split_sidebar_rows(tab, cx));
            }
        }
        workspace.child(guide)
    }

    /// While a grouped workspace drags, the zone under the list that takes
    /// it out of its group.
    fn ungroup_drop_zone(&self, cx: &mut Context<Self>) -> Option<Div> {
        let dragged = self.dragging_workspace(cx)?;
        self.spaces.get(dragged)?.group?;
        Some(
            h_flex()
                .debug_selector(|| "workspace-ungroup-drop".into())
                .flex_none()
                .mx_2()
                .mb_1()
                .h(rems(ROW / 16.))
                .px_2()
                .gap_1p5()
                .rounded_md()
                .bg(ui::well())
                .text_xs()
                .text_color(ui::muted())
                .drag_over::<WorkspaceDrag>(|style, _, _, _| {
                    style.bg(ui::petal().opacity(0.18)).text_color(ui::fg())
                })
                .on_drop(cx.listener(|this, drag: &WorkspaceDrag, _, cx| {
                    this.set_workspace_group(drag.index, None, cx);
                }))
                .child(Icon::new(IconName::Ungroup).xsmall())
                .child(t("Drop here to remove from group")),
        )
    }

    /// A group's header reads as a container, not a workspace: a bare
    /// group icon in the group's color instead of a workspace's badge tile,
    /// a semibold name and its member count, with a dot when its members are active.
    fn workspace_group_header(
        &self,
        position: usize,
        group: &WorkspaceGroup,
        count: usize,
        light: Option<Light>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = group.id;
        let renaming = self.renaming_group(id);
        let mark = Mark::new(&group.name, group.badge);
        let hue = mark.hue();
        h_flex()
            .id(ElementId::NamedInteger("workspace-group".into(), id))
            .px_1()
            .gap_1()
            .rounded_md()
            .bg(ui::surface())
            .hover(|d| d.bg(ui::surface_hover()))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_workspace_group_menu(id, event.position, window, cx);
                }),
            )
            .drag_over::<WorkspaceDrag>(|style, _, _, _| style.bg(ui::petal().opacity(0.18)))
            .on_drop(cx.listener(move |this, drag: &WorkspaceDrag, _, cx| {
                this.set_workspace_group(drag.index, Some(id), cx);
            }))
            .on_drag(
                GroupDrag {
                    index: position,
                    name: group.name.clone().into(),
                },
                |drag, _, _, cx| cx.new(|_| DragChip(drag.name.clone())),
            )
            // The insertion line shows where the dragged group lands: above
            // this one when it comes from below, below it when from above.
            .drag_over::<GroupDrag>(move |style, drag, _, _| {
                if drag.index > position {
                    style.border_t_2().border_color(ui::petal())
                } else if drag.index < position {
                    style.border_b_2().border_color(ui::petal())
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |this, drag: &GroupDrag, _, cx| {
                this.move_workspace_group(drag.index, position, cx);
            }))
            .child(
                h_flex()
                    .id("workspace-group-toggle")
                    .debug_selector(move || format!("workspace-group-{id}"))
                    .h(rems(28. / 16.))
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .when(!renaming, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_workspace_group(id, cx);
                            }))
                    })
                    .child(
                        Icon::new(if group.collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .xsmall()
                        .text_color(ui::faint()),
                    )
                    .child(
                        Icon::new(
                            group
                                .badge
                                .icon
                                .map_or(IconName::Layers, |icon| icon.icon()),
                        )
                        .small()
                        .text_color(hue),
                    )
                    .map(|d| {
                        if renaming {
                            d.child(self.workspace_rename_input(cx))
                        } else {
                            d.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(rems(ui::SIDEBAR_TEXT_SIZE / 16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui::fg())
                                    .child(group.name.clone()),
                            )
                        }
                    })
                    .children(light.map(workspace_activity_dot))
                    .when(!renaming, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(ui::SIDEBAR_METADATA_SIZE))
                                .text_color(ui::faint())
                                .child(count.to_string()),
                        )
                    }),
            )
            .child(
                h_flex()
                    .id("workspace-group-actions")
                    .flex_none()
                    .size(rems(22. / 16.))
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|d| d.bg(ui::raised()))
                    .when(!self.popups_open(), |d| {
                        d.tooltip(|window, cx| Tooltip::new(t("Group actions")).build(window, cx))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_workspace_group_menu(id, event.position, window, cx);
                        }),
                    )
                    .child(
                        Icon::new(IconName::Ellipsis)
                            .xsmall()
                            .text_color(ui::muted()),
                    ),
            )
    }
}
