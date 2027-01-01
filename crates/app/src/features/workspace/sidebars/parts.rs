//! The sidebar's pieces, measured like the Files sidebar: a 40 px header,
//! the compact search field, 26 px rows (workspace rows 10 % taller),
//! section labels, and the Agent / Terminal tiles at the bottom.

use super::super::badge::workspace_avatar;
use super::super::menu::WorkspaceMenuSource;
use super::*;
use gentle_core::workspaces::WorkspaceDropZone;

/// A row, as tall as a Files tree row.
pub(super) const ROW: f32 = 26.;
/// How much larger a workspace's own row is than a tab row: its height,
/// badge and text.
const SPACE_SCALE: f32 = 1.1;
/// A tab row's indent under its workspace row: the chevron and its gap, so
/// the tab's icon lines up with the workspace's badge.
pub(super) const INDENT: f32 = 22.;
/// The share of a workspace row's height, at its top and at its bottom,
/// where a dropped workspace reorders instead of grouping.
const EDGE: f32 = 0.3;

impl Workspace {
    /// Toggle the navigator between its expanded panel and compact rail.
    pub(super) fn sidebar_compact_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (icon, tip) = if self.sidebar_compact {
            (IconName::PanelLeftOpen, t("Expand workspace sidebar"))
        } else {
            (IconName::PanelLeftClose, t("Compact workspace sidebar"))
        };
        super::super::sidebar_compact_button("workspace-sidebar-compact-toggle", icon, tip)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar_compact(cx)))
    }

    /// The search field; it filters the tabs of every workspace.
    pub(super) fn sidebar_search(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .flex_none()
            .px_2()
            .pb_1p5()
            .gap_1()
            .child(self.sidebar_compact_button(cx))
            .child(
                ui::field()
                    .debug_selector(|| "workspace-sidebar-search".into())
                    .flex_1()
                    .min_w_0()
                    .h(rems(30. / 16.))
                    // The field's own Cut/Copy/Paste menu is the only one.
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(Icon::new(IconName::Search).small().text_color(ui::faint()))
                    .child(Input::new(&self.tab_search).appearance(false).small()),
            )
    }

    /// Workspace `index`'s tabs that match the search.
    pub(super) fn visible_tabs(&self, index: usize, cx: &App) -> Vec<TabEntry> {
        let query = self.tab_search.read(cx).value().trim().to_lowercase();
        let mut tabs = self.sidebar_tabs(index);
        if !query.is_empty() {
            let workspace_matches = self.spaces[index].name.to_lowercase().contains(&query);
            tabs.retain(|tab| {
                workspace_matches
                    || tab.title.to_lowercase().contains(&query)
                    || self.spaces[index].tabs[tab.index]
                        .leaves()
                        .iter()
                        .any(|id| {
                            self.panes.get(id).is_some_and(|pane| {
                                // Only the built Canvas title is translated.
                                pane.title.to_lowercase().contains(&query)
                                    || (pane.item.kind == PaneKind::Canvas
                                        && CanvasView::TITLE.to_lowercase().contains(&query))
                            })
                        })
                    || self.spaces[index].tabs[tab.index]
                        .state
                        .unbuilt()
                        .is_some_and(|saved| {
                            saved.layout.leaves().iter().any(|pane| {
                                saved_title(pane).to_lowercase().contains(&query)
                                    || saved_title_in(pane, gentle_core::i18n::Language::English)
                                        .to_lowercase()
                                        .contains(&query)
                            })
                        })
            });
        }
        tabs
    }

    /// Creation actions next to the workspace list they affect.
    pub(super) fn workspace_section(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .px_2()
            .pt_2()
            .pb_1()
            .justify_between()
            .child(ui::section_label(t("Workspaces")))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div().debug_selector(|| "sidebar-new-group".into()).child(
                            Button::new("sidebar-new-group")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Group))
                                .tooltip(t("New group"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.create_workspace_group(window, cx)
                                })),
                        ),
                    )
                    .child(
                        Button::new("sidebar-new-workspace")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::FolderPlus))
                            .tooltip(t("New workspace"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_workspace_folder(None, window, cx);
                            })),
                    ),
            )
    }

    pub(super) fn global_activity_row(&self) -> Div {
        let mut total = Activity::default();
        for space in &self.spaces {
            total.add(self.space_activity(space));
        }
        let background = |light: Light| {
            let count = total.count(light);
            (count > 0).then(|| {
                div()
                    .text_color(ui::light_color(light))
                    .child(light.badge_in(crate::shared::i18n::language(), count))
            })
        };
        h_flex()
            .px_3()
            .py_1()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .text_color(ui::accent())
                    .child(t("{count} running").replace("{count}", &total.working.to_string())),
            )
            .child(
                div()
                    .text_color(ui::warning())
                    .child(t("{count} waiting").replace("{count}", &total.needs_you.to_string())),
            )
            .children(background(Light::Subagents))
            .children(background(Light::Jobs))
    }

    /// The row a search with no match leaves, at `indent`.
    pub(super) fn quiet_row(text: &'static str, indent: f32) -> Div {
        div()
            .flex_none()
            .h(rems(ROW / 16.))
            .flex()
            .items_center()
            .pl(rems((6. + indent) / 16.))
            .text_xs()
            .text_color(ui::faint())
            .child(text)
    }

    /// A tab as a 26 px row: kind icon in its state's tone, title, pin,
    /// activity indicator and pane count; the shown tab raised, with the accent
    /// marker on its left. Selected tabs, the shown one included, are raised
    /// and ringed in petal.
    pub(super) fn tab_row(
        &self,
        tab: &TabEntry,
        indent: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tip = tab.tooltip();
        let selected = self.is_tab_selected(tab.space, tab.id);
        let id = tab.id;
        let close_tip: SharedString = crate::shared::i18n::t("Close tab \"{title}\"")
            .replace("{title}", &tab.title)
            .into();
        let row = h_flex()
            .id(SharedString::from(format!(
                "sidebar-tab-{}-{}",
                tab.space, tab.index
            )))
            .debug_selector({
                let (space, index) = (tab.space, tab.index);
                move || format!("sidebar-tab-{space}-{index}")
            })
            .group("sidebar-tab")
            .relative()
            .flex_none()
            .w_full()
            .h(rems(ROW / 16.))
            .pl(rems((6. + indent) / 16.))
            .pr_2()
            .gap_1p5()
            .rounded_md()
            // Every row keeps the ring's width so none shifts when selected.
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .when(tab.shown || selected, |d| d.bg(ui::selected()))
            .when(selected, |d| d.border_color(ui::petal().opacity(0.45)))
            .when(!tab.shown && !selected, |d| {
                d.hover(|s| s.bg(ui::surface_hover()))
            })
            .when(!self.popups_open(), |d| {
                d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .when(tab.shown, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(rems(6. / 16.))
                        .bottom(rems(6. / 16.))
                        .w(px(2.))
                        .rounded_full()
                        .bg(ui::petal()),
                )
            })
            .child(Self::tab_icon(tab))
            .child(self.tab_title(
                tab,
                ui::SIDEBAR_TEXT_SIZE,
                if tab.shown { ui::fg() } else { ui::muted() },
                cx,
            ))
            .children(tab.branch.clone().map(Self::worktree_branch_label))
            .when(tab.pinned, |d| {
                d.child(Icon::new(IconName::Pin).xsmall().text_color(ui::faint()))
            })
            .children(tab_completion_status(
                tab.light(),
                tab.unseen_completion,
                false,
                cx.reduce_motion(),
                6.,
            ))
            .children(ui::background_marks(tab.background))
            .when(tab.panes > 1, |d| {
                d.child(
                    div()
                        .flex_none()
                        .font_family(ui::mono())
                        .text_size(ui::code_rems(ui::SIDEBAR_METADATA_SIZE))
                        .text_color(ui::faint())
                        .child(tab.panes.to_string()),
                )
            })
            .child(
                div()
                    .id(("sidebar-close-tab", id))
                    .flex_none()
                    .size(rems(18. / 16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .text_color(ui::faint())
                    // Reserve the same space in every row, even before hover.
                    .when(!tab.shown, |d| {
                        d.invisible().group_hover("sidebar-tab", |s| s.visible())
                    })
                    // No `.occlude()`: it would stop the row from counting as
                    // hovered, hiding this button the moment the pointer
                    // reaches it. Mouse-down (either button) and click stop propagation.
                    .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
                    .tooltip(move |window, cx| Tooltip::new(close_tip.clone()).build(window, cx))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_tab_by_id(id, window, cx);
                    }))
                    .child(Icon::new(IconName::X).xsmall()),
            );
        self.tab_row_behavior(row, tab, cx)
    }

    /// Individual panes under a split tab, including restored placeholders.
    pub(super) fn split_sidebar_rows(
        &self,
        entry: &TabEntry,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tab = &self.spaces[entry.space].tabs[entry.index];
        let space = entry.space;
        let tab_id = entry.id;
        let items: Vec<_> = match &tab.state {
            TabState::Built { tree, .. } => tree
                .leaves()
                .into_iter()
                .filter_map(|id| {
                    let pane = self.panes.get(&id)?;
                    Some((
                        Some(id),
                        pane.title.clone(),
                        pane.item.kind,
                        Light::of(pane.needs_you, pane.running, pane.background),
                    ))
                })
                .collect(),
            TabState::Unbuilt(saved) => saved
                .layout
                .leaves()
                .iter()
                .map(|pane| (None, saved_title(pane), pane.kind, None))
                .collect(),
        };
        items
            .into_iter()
            .enumerate()
            .map(|(index, (pane, title, kind, light))| {
                let selected = entry.shown && pane.is_some() && pane == entry.pane;
                let color = light.map_or(ui::muted(), ui::light_color);
                h_flex()
                    .id(SharedString::from(format!(
                        "sidebar-split-{tab_id}-{index}"
                    )))
                    .group(SharedString::from(format!(
                        "sidebar-split-{tab_id}-{index}"
                    )))
                    .h(rems(ROW / 16.))
                    .pl(rems(30. / 16.))
                    .pr_2()
                    .gap_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(ui::selected()))
                    .hover(|d| d.bg(ui::surface_hover()))
                    .child(Icon::new(kind.icon()).small().text_color(color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::fg())
                            .child(title),
                    )
                    .children(tab_status(light, false, cx.reduce_motion(), 6.))
                    // Only live panes close here; a restored placeholder has
                    // no pane yet (its tab's × still closes the whole tab).
                    .children(pane.map(|pane| {
                        div()
                            .id(("sidebar-close-pane", pane))
                            .debug_selector(move || format!("sidebar-close-pane-{pane}"))
                            .flex_none()
                            .size(rems(18. / 16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_md()
                            .text_color(ui::faint())
                            .when(!selected, |d| {
                                d.invisible().group_hover(
                                    SharedString::from(format!("sidebar-split-{tab_id}-{index}")),
                                    |s| s.visible(),
                                )
                            })
                            .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
                            .tooltip(|window, cx| Tooltip::new(t("Close pane")).build(window, cx))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_pane(pane, window, cx);
                            }))
                            .child(Icon::new(IconName::X).xsmall())
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(pane) = pane {
                            this.reveal_pane(pane, window, cx);
                        } else if let Some(tab_index) = this
                            .spaces
                            .get(space)
                            .and_then(|s| s.tabs.iter().position(|t| t.id == tab_id))
                        {
                            if let TabState::Unbuilt(saved) =
                                &mut this.spaces[space].tabs[tab_index].state
                            {
                                saved.focused = index;
                            }
                            this.spaces[space].active = tab_index;
                            this.switch_workspace(space, window, cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect()
    }

    /// A workspace as a row 10 % larger than a tab's: `chevron` (open or closed) when it
    /// folds, its badge, name, activity dot and tab count. A right-click
    /// opens its menu. The chevron only toggles the group; the name toggles
    /// the current group or switches to another workspace and opens it.
    /// Dragging a row onto another reorders (edges) or groups (center).
    pub(super) fn space_row(
        &self,
        space: &SpaceEntry,
        chevron: Option<bool>,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let tip = space.tooltip();
        let index = space.index;
        let name = space.name.clone();
        h_flex()
            .id((id, space.index))
            .relative()
            .flex_none()
            .w_full()
            .h(rems(ROW * SPACE_SCALE / 16.))
            .pl(rems(4. / 16.))
            .pr_2()
            .gap_1p5()
            .rounded_md()
            .cursor_pointer()
            .when(space.current, |d| d.bg(ui::raised()))
            .hover(|d| d.bg(ui::surface_hover()))
            .when(!self.popups_open(), |d| {
                d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_workspace_menu(
                        index,
                        WorkspaceMenuSource::SidebarRow,
                        event.position,
                        window,
                        cx,
                    );
                }),
            )
            .when_some(chevron, |d, open| {
                d.child(
                    h_flex()
                        .id(("workspace-chevron", index))
                        .debug_selector(move || format!("workspace-chevron-{index}"))
                        .flex_none()
                        .h(rems(ROW * SPACE_SCALE / 16.))
                        .px_1()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_sidebar_space(index, cx);
                        }))
                        .child(
                            Icon::new(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall()
                            .text_color(ui::faint()),
                        ),
                )
            })
            .child(
                h_flex()
                    .id(("workspace-select", index))
                    .debug_selector(move || format!("workspace-select-{index}"))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap_1p5()
                    .when(
                        !self.renaming_workspace(index, WorkspaceMenuSource::SidebarRow),
                        |d| {
                            d.on_click(cx.listener(move |this, _, window, cx| {
                                let switching = this.current != index;
                                if chevron.is_some()
                                    && (!switching || !this.sidebar_space_open(index))
                                {
                                    this.toggle_sidebar_space(index, cx);
                                }
                                if switching {
                                    this.switch_workspace(index, window, cx);
                                }
                            }))
                        },
                    )
                    .child(workspace_avatar(&space.mark, SPACE_SCALE))
                    .map(|d| {
                        if self.renaming_workspace(index, WorkspaceMenuSource::SidebarRow) {
                            d.child(self.workspace_rename_input(cx))
                        } else {
                            d.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(rems(ui::SIDEBAR_TEXT_SIZE * SPACE_SCALE / 16.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if space.current { ui::fg() } else { ui::muted() })
                                    .child(space.name.clone()),
                            )
                        }
                    })
                    .children(space.dot())
                    .children(ui::background_marks(space.activity.background))
                    .child(
                        div()
                            .flex_none()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(ui::SIDEBAR_METADATA_SIZE * SPACE_SCALE))
                            .text_color(ui::faint())
                            .child(space.tabs.to_string()),
                    ),
            )
            .child(
                h_flex()
                    .id(("workspace-new-session", index))
                    .flex_none()
                    .size(rems(22. / 16.))
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|d| d.bg(ui::surface_hover()))
                    .when(!self.popups_open(), |d| {
                        d.tooltip(|window, cx| {
                            Tooltip::new(t("New agent or terminal in this workspace"))
                                .build(window, cx)
                        })
                    })
                    // Open the workspace-owned menu directly. Do not combine
                    // a stopped mouse-down with Button's dropdown trigger.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_workspace_add_menu(index, event.position, window, cx);
                        }),
                    )
                    .child(Icon::new(IconName::Plus).xsmall().text_color(ui::muted())),
            )
            .when(self.dragging_workspace(cx).is_some(), |d| {
                d.children(Self::workspace_drop_zones(index, cx))
            })
            .on_drag(
                WorkspaceDrag {
                    index,
                    name: name.clone(),
                },
                {
                    let workspace = cx.entity().downgrade();
                    move |drag, _, _, cx| {
                        let chip = cx.new(|_| DragChip(drag.name.clone()));
                        let _ = workspace.update(cx, |this, cx| {
                            this.dragged_workspace = Some((drag.index, chip.downgrade()));
                            cx.notify();
                        });
                        chip
                    }
                },
            )
            .drag_over::<TabDrag>(|style, _, _, _| style.bg(ui::petal().opacity(0.18)))
            .on_drop(cx.listener(move |this, drag: &TabDrag, window, cx| {
                this.move_tab_to_workspace(drag.tab, index, window, cx);
            }))
    }

    /// While a workspace drags, its targets over workspace row `index`: the
    /// top and bottom edges show an insertion line and reorder, the center
    /// tints the row and groups. The edges sit above the center and block it.
    fn workspace_drop_zones(index: usize, cx: &mut Context<Self>) -> [Div; 3] {
        let zone = |zone: WorkspaceDropZone, name: &'static str| {
            div()
                .debug_selector(move || format!("workspace-drop-{name}-{index}"))
                .absolute()
                .left_0()
                .right_0()
                .on_drop(cx.listener(move |this, drag: &WorkspaceDrag, window, cx| {
                    this.drop_workspace(drag.index, index, zone, window, cx);
                }))
        };
        [
            zone(WorkspaceDropZone::Into, "into")
                .top_0()
                .bottom_0()
                .rounded_md()
                .drag_over::<WorkspaceDrag>(|style, _, _, _| style.bg(ui::petal().opacity(0.18))),
            zone(WorkspaceDropZone::Before, "before")
                .top_0()
                .h(relative(EDGE))
                .occlude()
                .drag_over::<WorkspaceDrag>(|style, _, _, _| {
                    style.border_t_2().border_color(ui::petal())
                }),
            zone(WorkspaceDropZone::After, "after")
                .bottom_0()
                .h(relative(EDGE))
                .occlude()
                .drag_over::<WorkspaceDrag>(|style, _, _, _| {
                    style.border_b_2().border_color(ui::petal())
                }),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::PaneKind;
    use crate::features::canvas::CanvasView;
    use crate::features::workspace::stages::tests::with_workspace;
    use crate::shared::i18n::with_test_language;
    use gentle_core::i18n::Language;
    use gpui_kit::TestAppContext;

    #[gpui::test]
    fn t14_tab_search_finds_a_built_canvas_in_both_languages(cx: &mut TestAppContext) {
        let board =
            std::env::temp_dir().join(format!("ocd-tab-search-{}.json", std::process::id()));
        with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            with_test_language(Language::Spanish, || {
                workspace.update(cx, |w, cx| {
                    w.open_tab(PaneKind::Canvas, board, None, None, window, cx);
                    let pane = w.focused_pane().expect("the canvas pane was built");
                    assert!(
                        w.panes[&pane]
                            .item
                            .view
                            .clone()
                            .downcast::<CanvasView>()
                            .is_ok()
                    );
                    for query in ["lienzo", "canvas"] {
                        w.tab_search
                            .update(cx, |state, cx| state.set_value(query, window, cx));
                        let tabs = w.visible_tabs(0, cx);
                        assert_eq!(tabs.len(), 1, "{query}");
                        assert_eq!(tabs[0].pane, Some(pane));
                        assert_eq!(tabs[0].title.as_ref(), "Lienzo");
                    }
                });
            });
        });
    }
}
