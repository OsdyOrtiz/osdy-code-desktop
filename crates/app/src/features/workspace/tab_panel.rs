//! Tab placement and the tab operations the vertical sidebar shares with the
//! horizontal strip. It shares the window's existing tabs, panes and
//! persisted workspaces; no second tab model is created. The sidebar itself
//! is drawn in `sidebars/`.

use super::*;

fn platform_select_modifier(event: &ClickEvent, cx: &App) -> bool {
    event.modifiers().secondary(cx)
}

impl Workspace {
    /// The main navigator stays on the left; this button only switches
    /// between the expanded panel and the narrow icon rail. Tabs stay visible.
    pub(super) fn toggle_sidebar_compact(&mut self, cx: &mut Context<Self>) {
        self.set_sidebar_compact(!self.sidebar_compact, cx);
    }

    pub(super) fn set_sidebar_compact(&mut self, compact: bool, cx: &mut Context<Self>) {
        if self.sidebar_compact == compact {
            return;
        }
        self.cancel_workspace_rename_state(cx);
        self.sidebar_compact = compact;
        self.tabs_sidebar_motion.revision += 1;
        self.schedule_save(cx);
        cx.notify();
    }

    /// Whether the left navigator's vertical panel is showing (expanded or
    /// rail). The title-bar strip is its alternative, never an extra list.
    pub(super) fn tabs_sidebar_visible(&self) -> bool {
        self.current_space().is_some() && self.tab_layout == TabLayout::Vertical
    }

    /// Live state for the Configuration screen, which observes the workspace
    /// rather than keeping a stale copy.
    pub fn tab_layout(&self) -> TabLayout {
        self.tab_layout
    }

    pub fn sidebar_compact(&self) -> bool {
        self.sidebar_compact
    }

    /// Resize only the expanded navigator, keeping its width while compact.
    pub(super) fn resize_tab_sidebar(&mut self, width: f32, cx: &mut Context<Self>) {
        if !self.tabs_sidebar_visible() || self.sidebar_compact || !width.is_finite() {
            return;
        }
        let width = gentle_core::workspaces::saved_sidebar_width(width);
        if self.tabs_sidebar_width != width {
            self.tabs_sidebar_width = width;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// All presentation controls share one idempotent, persisted state change.
    pub(super) fn set_tab_layout(&mut self, layout: TabLayout, cx: &mut Context<Self>) {
        if self.tab_layout == layout {
            return;
        }
        self.cancel_workspace_rename_state(cx);
        // Invalidate any drag from the previous presentation and replace
        // the tab list in one frame rather than sliding the navigator.
        self.tabs_sidebar_motion.revision += 1;
        self.tab_layout = layout;
        // File browsing is a separate right sidebar; switching tab placement
        // must neither open nor hide that independent panel.
        self.schedule_save(cx);
        cx.notify();
    }

    /// The horizontal strip and the sidebar use the same placement menu.
    /// With vertical tabs it also switches the navigator to the icon rail.
    pub(super) fn tab_placement_menu(
        menu: PopupMenu,
        layout: TabLayout,
        compact: bool,
        workspace: WeakEntity<Self>,
    ) -> PopupMenu {
        let horizontal = workspace.clone();
        let vertical = workspace.clone();
        menu.item(
            PopupMenuItem::new(crate::shared::i18n::t("Horizontal tabs"))
                .checked(layout == TabLayout::Horizontal)
                .on_click(move |_, _, cx| {
                    let _ = horizontal.update(cx, |this, cx| {
                        this.set_tab_layout(TabLayout::Horizontal, cx)
                    });
                }),
        )
        .item(
            PopupMenuItem::new(crate::shared::i18n::t("Vertical tabs"))
                .checked(layout == TabLayout::Vertical)
                .on_click(move |_, _, cx| {
                    let _ = vertical
                        .update(cx, |this, cx| this.set_tab_layout(TabLayout::Vertical, cx));
                }),
        )
        .when(layout == TabLayout::Vertical, |menu| {
            menu.separator().item(
                PopupMenuItem::new(crate::shared::i18n::t("Compact sidebar"))
                    .checked(compact)
                    .on_click(move |_, _, cx| {
                        let _ = workspace.update(cx, |this, cx| this.toggle_sidebar_compact(cx));
                    }),
            )
        })
    }

    /// Move the existing tab, including all its live pane entities, without
    /// closing it or changing the agents' working directories.
    pub(super) fn move_tab_to_workspace(
        &mut self,
        id: usize,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = self
            .spaces
            .iter()
            .position(|s| s.tabs.iter().any(|t| t.id == id))
        else {
            return;
        };
        if from == to || to >= self.spaces.len() {
            return;
        }
        self.finish_tab_rename(true, window, cx);
        let Some(index) = transfer_tab(&mut self.spaces, from, to, id) else {
            return;
        };
        self.clear_tab_selection(cx);
        self.spaces[to].sidebar_expanded = true;
        self.spaces[to].active = index;
        self.switch_workspace(to, window, cx);
    }

    /// Keep the selected tab stable when rows move, and pins ahead of other
    /// tabs. Works on any workspace's tabs, built or not.
    fn with_reordered_tabs(
        &mut self,
        space: usize,
        change: impl FnOnce(&mut Vec<Tab>),
        cx: &mut Context<Self>,
    ) {
        let Some(space) = self.spaces.get_mut(space) else {
            return;
        };
        reorder_keeping_active(space, change);
        self.schedule_save(cx);
        cx.notify();
    }

    fn toggle_tab_pin(&mut self, space: usize, id: usize, cx: &mut Context<Self>) {
        self.with_reordered_tabs(space, |tabs| toggle_pin(tabs, id), cx);
    }

    fn move_tab_by(&mut self, space: usize, id: usize, direction: isize, cx: &mut Context<Self>) {
        self.with_reordered_tabs(space, |tabs| move_by(tabs, id, direction), cx);
    }

    /// One of the sidebar footer's two new-tab tiles: a `surface` button the
    /// height of a field with its icon and label, lifting to `fg` on hover;
    /// the tooltip names the tab and its shortcut.
    pub(super) fn new_tab_tile(
        id: &'static str,
        icon: IconName,
        label: &'static str,
        keys: &'static str,
        tooltip: &'static str,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let tooltip = SharedString::from(format!("{tooltip} ({keys})"));
        h_flex()
            .id(id)
            .flex_1()
            .min_w_0()
            .h(rems(34. / 16.))
            .px_2()
            .gap_2()
            .justify_center()
            .rounded_lg()
            .bg(ui::surface())
            .cursor_pointer()
            .text_size(rems(12.5 / 16.))
            .text_color(ui::muted())
            .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(on_click)
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(Icon::new(icon).small())
            .child(div().min_w_0().truncate().child(label))
    }

    /// Pin, rename, move and close one tab of the shown workspace. Sidebar
    /// rows keep Move up / Move down; horizontal tabs use `compact` to omit
    /// them.
    pub(super) fn tab_actions_menu(
        menu: PopupMenu,
        weak: WeakEntity<Self>,
        tab: TabMenu,
    ) -> PopupMenu {
        let TabMenu {
            space,
            id,
            can_rename,
            pinned,
            can_up,
            can_down,
            compact,
        } = tab;
        let (pin, rename, up, down, close) =
            (weak.clone(), weak.clone(), weak.clone(), weak.clone(), weak);
        let mut menu = menu
            .item(
                PopupMenuItem::new(crate::shared::i18n::t(if pinned {
                    "Unpin tab"
                } else {
                    "Pin tab"
                }))
                .icon(Icon::new(if pinned {
                    IconName::PinOff
                } else {
                    IconName::Pin
                }))
                .on_click(move |_, _, cx| {
                    let _ = pin.update(cx, |this, cx| this.toggle_tab_pin(space, id, cx));
                }),
            )
            .item(
                PopupMenuItem::new(crate::shared::i18n::t("Rename"))
                    .icon(Icon::new(IconName::Pencil))
                    // Renaming needs a live session, which an unbuilt tab
                    // doesn't have (and building it just to rename isn't worth it).
                    .disabled(!can_rename)
                    .on_click(move |_, window, cx| {
                        let _ = rename.update(cx, |this, cx| {
                            if let Some(i) = this.space().tabs.iter().position(|t| t.id == id) {
                                this.start_tab_rename(i, window, cx);
                            }
                        });
                    }),
            );
        if !compact {
            menu = menu
                .separator()
                .item(
                    PopupMenuItem::new(crate::shared::i18n::t("Move up"))
                        .icon(Icon::new(IconName::ArrowUp))
                        .disabled(!can_up)
                        .on_click(move |_, _, cx| {
                            let _ = up.update(cx, |this, cx| this.move_tab_by(space, id, -1, cx));
                        }),
                )
                .item(
                    PopupMenuItem::new(crate::shared::i18n::t("Move down"))
                        .icon(Icon::new(IconName::ArrowDown))
                        .disabled(!can_down)
                        .on_click(move |_, _, cx| {
                            let _ = down.update(cx, |this, cx| this.move_tab_by(space, id, 1, cx));
                        }),
                );
        }
        menu.separator().item(
            PopupMenuItem::new(crate::shared::i18n::t("Close tab"))
                .icon(Icon::new(IconName::X))
                .on_click(move |_, window, cx| {
                    let _ = close.update(cx, |this, cx| {
                        this.close_tab_by_id(id, window, cx);
                    });
                }),
        )
    }

    /// Right-click on empty space of the tab area: create a workspace or
    /// switch between horizontal and vertical tabs.
    pub(super) fn empty_area_menu(
        menu: PopupMenu,
        weak: WeakEntity<Self>,
        layout: TabLayout,
        compact: bool,
    ) -> PopupMenu {
        let new_space = weak.clone();
        let menu = menu
            .item(
                PopupMenuItem::new(crate::shared::i18n::t("New workspace"))
                    .icon(Icon::new(IconName::FolderPlus))
                    .on_click(move |_, window, cx| {
                        let _ = new_space
                            .update(cx, |this, cx| this.pick_workspace_folder(None, window, cx));
                    }),
            )
            .separator();
        Self::tab_placement_menu(menu, layout, compact, weak)
    }

    // ── Tab multi-selection ───────────────────────────────────────────────

    pub(super) fn is_tab_selected(&self, space: usize, id: usize) -> bool {
        self.tab_selection
            .as_ref()
            .filter(|s| s.space == space)
            .is_some_and(|s| s.selected.contains(&id))
    }

    pub(super) fn selected_tab_ids(&self, space: usize) -> Vec<usize> {
        self.tab_selection
            .as_ref()
            .filter(|s| s.space == space)
            .map(|s| s.selected.iter().copied().collect())
            .unwrap_or_default()
    }

    pub(super) fn clear_tab_selection(&mut self, cx: &mut Context<Self>) {
        if self.tab_selection.take().is_some() {
            cx.notify();
        }
    }

    /// Drop selected ids that no longer exist in their workspace; a closed
    /// anchor falls back to the shown tab. Call after anything that may have
    /// removed tabs.
    pub(super) fn prune_tab_selection(&mut self, cx: &mut Context<Self>) {
        let Some(sel) = self.tab_selection.as_ref() else {
            return;
        };
        let pruned = self.spaces.get(sel.space).and_then(|space| {
            let existing: Vec<usize> = space.tabs.iter().map(|t| t.id).collect();
            let active = space.tabs.get(space.active).map(|t| t.id);
            pruned_selection(sel, &existing, active)
        });
        self.tab_selection = pruned;
        cx.notify();
    }

    /// A left click on a tab of the shown workspace. Modifiers decide before
    /// the click count, so a Cmd/Ctrl/Shift double-click never renames.
    /// `visible` are the tab ids shown (the sidebar's search filter), for
    /// range selection; `None` means every tab of the workspace.
    pub(super) fn on_tab_click(
        &mut self,
        index: usize,
        event: &ClickEvent,
        visible: Option<Vec<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gentle_core::workspaces::TabClick;
        let platform = platform_select_modifier(event, cx);
        let shift = event.modifiers().shift;
        match gentle_core::workspaces::tab_click_action(event.click_count(), platform, shift) {
            TabClick::Rename => self.start_tab_rename(index, window, cx),
            TabClick::Ignore => {}
            TabClick::Select | TabClick::Activate => {
                self.apply_tab_click(index, platform, shift, visible.as_deref(), window, cx)
            }
        }
    }

    /// Apply a click on tab `index` of the shown workspace to the selection
    /// (and show the tab on an ordinary click).
    pub(super) fn apply_tab_click(
        &mut self,
        index: usize,
        platform: bool,
        shift: bool,
        visible: Option<&[usize]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let space = self.current;
        let Some(tab_id) = self.space().tabs.get(index).map(|t| t.id) else {
            return;
        };
        let tabs: Vec<usize> = match visible {
            Some(visible) => visible.to_vec(),
            None => self.space().tabs.iter().map(|t| t.id).collect(),
        };
        let (selected, anchor) = self
            .tab_selection
            .as_ref()
            .filter(|s| s.space == space)
            .map(|s| {
                (
                    s.selected.iter().copied().collect::<Vec<_>>(),
                    Some(s.anchor),
                )
            })
            .unwrap_or_default();
        let update =
            gentle_core::workspaces::select_tab(&tabs, &selected, anchor, tab_id, platform, shift);
        // An ordinary click empties the selection but keeps the clicked tab as
        // the anchor, so a later Shift-click selects a range from it.
        self.tab_selection = Some(TabSelection {
            space,
            anchor: update.anchor.unwrap_or(tab_id),
            selected: update.selected.iter().copied().collect(),
        });
        if update.activate {
            self.activate(index, window, cx);
        }
        cx.notify();
    }

    /// Pin or unpin every selected tab of `space`. The decision is
    /// deterministic: if any selected tab is unpinned, pin all of them;
    /// otherwise unpin all of them.
    pub(super) fn toggle_selected_tab_pins(
        &mut self,
        space: usize,
        ids: Vec<usize>,
        cx: &mut Context<Self>,
    ) {
        self.with_reordered_tabs(space, |tabs| pin_tabs(tabs, &ids), cx);
    }

    /// Close every selected tab of `space`. Built tabs follow the existing
    /// confirmation rules; unbuilt tabs close without confirmation and are
    /// never built.
    pub(super) fn close_selected_tabs(
        &mut self,
        space: usize,
        ids: Vec<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(space_ref) = self.spaces.get(space) else {
            return;
        };
        let mut built_leaves: Vec<PaneId> = Vec::new();
        let mut to_close: Vec<usize> = Vec::new();
        for tab in &space_ref.tabs {
            if ids.contains(&tab.id) {
                to_close.push(tab.id);
                if tab.is_built() {
                    built_leaves.extend(tab.leaves());
                }
            }
        }
        if to_close.is_empty() {
            return;
        }

        let unsaved = self.unsaved_titles(built_leaves.clone(), cx);
        let busy = self.busy_titles(built_leaves, cx);

        if unsaved.is_empty() && busy.is_empty() {
            self.close_tab_ids_now(space, &to_close, window, cx);
        } else {
            self.confirm_close(unsaved, busy, window, cx, move |this, window, cx| {
                // Recompute which selected tabs still exist; the dialog may
                // have stayed open across other changes.
                let mut remaining: Vec<usize> = Vec::new();
                if let Some(s) = this.spaces.get(space) {
                    for tab in &s.tabs {
                        if ids.contains(&tab.id) {
                            remaining.push(tab.id);
                        }
                    }
                }
                this.close_tab_ids_now(space, &remaining, window, cx);
            });
        }
    }

    /// Remember every close of a batch (`(index, built)` per tab) so reopen
    /// can undo it, lowest index last pushed so it reopens first.
    pub(super) fn remember_closes(&mut self, space: usize, removals: &[(usize, bool)], cx: &App) {
        let order = gentle_core::workspaces::close_stack_order(
            &removals.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        );
        for idx in &order {
            let Some(is_built) = removals.iter().find(|(i, _)| i == idx).map(|(_, b)| *b) else {
                continue;
            };
            let Some(tab) = self.spaces.get(space).and_then(|s| s.tabs.get(*idx)) else {
                continue;
            };
            if is_built {
                let leaves = tab.leaves();
                self.remember_close(space, *idx, &leaves, cx);
            } else if let Some(saved) = tab.state.unbuilt().cloned() {
                let title = saved
                    .layout
                    .leaves()
                    .get(
                        saved
                            .focused
                            .min(saved.layout.leaves().len().saturating_sub(1)),
                    )
                    .map(super::sidebars::saved_title)
                    .unwrap_or_default();
                if let Some(closed) =
                    closed::Closed::unbuilt(space, tab.id, *idx, tab.pinned, saved, title)
                {
                    if self.closed.len() == closed::KEEP {
                        self.closed.remove(0);
                    }
                    self.closed.push(closed);
                }
            }
        }
    }

    /// Close a set of tabs by id, built or unbuilt, in one batch.
    fn close_tab_ids_now(
        &mut self,
        space: usize,
        ids: &[usize],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(space_ref) = self.spaces.get(space) else {
            return;
        };
        let mut removals: Vec<(usize, bool)> = Vec::new();
        for (i, tab) in space_ref.tabs.iter().enumerate() {
            if ids.contains(&tab.id) {
                removals.push((i, tab.is_built()));
            }
        }
        if removals.is_empty() {
            return;
        }

        let original_len = space_ref.tabs.len();
        let original_active = space_ref.active;

        self.remember_closes(space, &removals, cx);

        // Remove from highest index to lowest so indices stay valid.
        let indices: Vec<usize> = removals.iter().map(|(i, _)| *i).collect();
        for idx in gentle_core::workspaces::close_stack_order(&indices) {
            let tab = self.spaces[space].tabs.remove(idx);
            if tab.is_built() {
                for pane in tab.leaves() {
                    self.panes.remove(&pane);
                }
            }
        }

        self.finish_multi_tab_close(space, original_len, original_active, &removals, window, cx);
    }

    fn finish_multi_tab_close(
        &mut self,
        space: usize,
        original_len: usize,
        original_active: usize,
        removals: &[(usize, bool)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removed: Vec<usize> = removals.iter().map(|(i, _)| *i).collect();
        self.spaces[space].active =
            gentle_core::workspaces::active_after_removals(original_len, original_active, &removed);
        self.prune_tab_selection(cx);
        self.announce_close(window, cx);
        if self.spaces[space].tabs.is_empty() {
            // Kept, the shown workspace gets a fresh agent tab.
            self.after_last_tab(space, window, cx, |this, space, window, cx| {
                if space == this.current && this.space().tabs.is_empty() {
                    let root = this.space().root.clone();
                    this.open_tab(PaneKind::Agent, root, None, None, window, cx);
                    this.save_now(cx);
                }
            });
            self.schedule_save(cx);
            cx.notify();
        } else if space == self.current {
            self.select_tab(self.space().active, window, cx);
        } else {
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// Build the multi-tab context menu for a selection of 2+ tabs.
    pub(super) fn multi_tab_actions_menu(
        menu: PopupMenu,
        weak: WeakEntity<Self>,
        selection: MultiTabMenu,
    ) -> PopupMenu {
        let MultiTabMenu {
            space,
            ids,
            any_unpinned,
            count,
        } = selection;
        let pin_ids = ids.clone();
        let close_ids = ids;
        let pin = weak.clone();
        let close = weak;
        let pin_label = if any_unpinned {
            "Pin {count} tabs"
        } else {
            "Unpin {count} tabs"
        };
        let pin_label = crate::shared::i18n::t(pin_label).replace("{count}", &count.to_string());
        menu.item(
            PopupMenuItem::new(pin_label.clone())
                .icon(Icon::new(if any_unpinned {
                    IconName::Pin
                } else {
                    IconName::PinOff
                }))
                .on_click(move |_, _, cx| {
                    let _ = pin.update(cx, |this, cx| {
                        this.toggle_selected_tab_pins(space, pin_ids.clone(), cx)
                    });
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new(
                crate::shared::i18n::t("Close {count} tabs").replace("{count}", &count.to_string()),
            )
            .icon(Icon::new(IconName::X))
            .on_click(move |_, window, cx| {
                let _ = close.update(cx, |this, cx| {
                    this.close_selected_tabs(space, close_ids.clone(), window, cx)
                });
            }),
        )
    }
}

/// A multi-selection of tabs shown in the context menu.
pub(super) struct MultiTabMenu {
    pub space: usize,
    pub ids: Vec<usize>,
    pub any_unpinned: bool,
    pub count: usize,
}

/// The tab a [`Workspace::tab_actions_menu`] acts on, and which moves it allows.
#[derive(Clone, Copy)]
pub(super) struct TabMenu {
    /// The workspace the tab belongs to (not always the shown one).
    pub space: usize,
    pub id: usize,
    /// Rename needs a live agent session: the tab is built, an agent, and in
    /// the shown workspace.
    pub can_rename: bool,
    pub pinned: bool,
    pub can_up: bool,
    pub can_down: bool,
    /// Horizontal tabs omit Move up / Move down.
    pub compact: bool,
}

/// Apply `change` to the space's tabs; the active tab stays the same tab.
fn reorder_keeping_active(space: &mut Space, change: impl FnOnce(&mut Vec<Tab>)) {
    let active = space.tabs.get(space.active).map(|tab| tab.id);
    change(&mut space.tabs);
    if let Some(active) = active {
        space.active = space
            .tabs
            .iter()
            .position(|tab| tab.id == active)
            .unwrap_or(0);
    }
}

/// Flip tab `id`'s pin; it goes to the end of the pinned group, or, when
/// unpinned, to the start of the rest.
fn toggle_pin(tabs: &mut Vec<Tab>, id: usize) {
    let Some(index) = tabs.iter().position(|tab| tab.id == id) else {
        return;
    };
    let mut tab = tabs.remove(index);
    tab.pinned = !tab.pinned;
    let boundary = tabs.iter().take_while(|t| t.pinned).count();
    tabs.insert(boundary, tab);
}

/// Swap tab `id` with its neighbour in `direction`, never across the pinned
/// boundary.
fn move_by(tabs: &mut [Tab], id: usize, direction: isize) {
    let Some(index) = tabs.iter().position(|tab| tab.id == id) else {
        return;
    };
    let Some(target) = index.checked_add_signed(direction) else {
        return;
    };
    if target < tabs.len() && tabs[index].pinned == tabs[target].pinned {
        tabs.swap(index, target);
    }
}

/// Pin or unpin `ids` together: if any is unpinned they all get pinned,
/// otherwise they all get unpinned. Pinned tabs stay ahead, each group in
/// its previous order.
fn pin_tabs(tabs: &mut Vec<Tab>, ids: &[usize]) {
    let Some(pinned) = gentle_core::workspaces::pin_state_for_selection(
        |id| tabs.iter().any(|t| t.id == id && t.pinned),
        ids,
    ) else {
        return;
    };
    for tab in tabs.iter_mut().filter(|t| ids.contains(&t.id)) {
        tab.pinned = pinned;
    }
    let (mut ahead, rest): (Vec<Tab>, Vec<Tab>) = tabs.drain(..).partition(|t| t.pinned);
    ahead.extend(rest);
    *tabs = ahead;
}

/// The selection with its workspace index changed to `space`; none when the
/// workspace is gone.
pub(super) fn remap_selection_space(
    selection: Option<TabSelection>,
    space: Option<usize>,
) -> Option<TabSelection> {
    let mut selection = selection?;
    selection.space = space?;
    Some(selection)
}

/// The selection restricted to the tabs that still exist (`existing`, in
/// order). A closed anchor falls back to the shown tab (`active`).
fn pruned_selection(
    selection: &TabSelection,
    existing: &[usize],
    active: Option<usize>,
) -> Option<TabSelection> {
    let anchor = if existing.contains(&selection.anchor) {
        selection.anchor
    } else {
        active?
    };
    Some(TabSelection {
        space: selection.space,
        anchor,
        selected: selection
            .selected
            .iter()
            .copied()
            .filter(|id| existing.contains(id))
            .collect(),
    })
}

/// Transfer ownership of a tab, preserving its identity and pinned order.
fn transfer_tab(spaces: &mut [Space], from: usize, to: usize, id: usize) -> Option<usize> {
    if from == to || from >= spaces.len() || to >= spaces.len() {
        return None;
    }
    let index = spaces[from].tabs.iter().position(|tab| tab.id == id)?;
    let tab = spaces[from].tabs.remove(index);
    after_removal(&mut spaces[from], index);
    let target = &mut spaces[to];
    let insert = if tab.pinned {
        target.tabs.iter().take_while(|tab| tab.pinned).count()
    } else {
        target.tabs.len()
    };
    reorder_keeping_active(target, |tabs| tabs.insert(insert, tab));
    Some(insert)
}

/// Remember the shown tab before `index` replaces it.
pub(super) fn record_previous(space: &mut Space, index: usize) {
    if index != space.active
        && let Some(shown) = space.tabs.get(space.active)
    {
        space.previous = Some(shown.id);
    }
}

/// Keep the selected tab after removal. If the selected tab closed, go back
/// to the one shown before it, or else to its neighbour.
pub(super) fn after_removal(space: &mut Space, index: usize) {
    if index == space.active
        && let Some(previous) = space
            .previous
            .and_then(|id| space.tabs.iter().position(|t| t.id == id))
    {
        space.active = previous;
        return;
    }
    let active = space.active - usize::from(index < space.active);
    space.active = active.min(space.tabs.len().saturating_sub(1));
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::PathBuf;

    use super::{
        Space, Tab, TabState, after_removal, move_by, pin_tabs, pruned_selection, record_previous,
        remap_selection_space, reorder_keeping_active, toggle_pin,
    };
    use crate::features::workspaces::{SavedPane, SavedTab};
    use crate::shared::pane::{PaneKind, PaneTree};

    fn unbuilt(id: usize, pinned: bool) -> Tab {
        Tab {
            id,
            pinned,
            state: TabState::Unbuilt(SavedTab {
                layout: PaneTree::Leaf(SavedPane {
                    browser: None,
                    kind: PaneKind::Terminal,
                    cwd: PathBuf::from("/x"),
                    path: None,
                    session: None,
                }),
                pinned,
                focused: 0,
            }),
        }
    }

    fn ids(tabs: &[Tab]) -> Vec<usize> {
        tabs.iter().map(|t| t.id).collect()
    }

    #[test]
    fn transfer_preserves_identity_pin_and_source_selection() {
        let mut spaces = [
            Space::new("a".into(), PathBuf::from("/a")),
            Space::new("b".into(), PathBuf::from("/b")),
        ];
        spaces[0].tabs = vec![unbuilt(1, true), unbuilt(2, false)];
        spaces[0].active = 1;
        spaces[1].tabs = vec![unbuilt(3, true), unbuilt(4, false)];
        spaces[1].active = 1;
        assert_eq!(super::transfer_tab(&mut spaces, 0, 1, 1), Some(1));
        assert_eq!(ids(&spaces[0].tabs), [2]);
        assert_eq!(spaces[0].active, 0);
        assert_eq!(ids(&spaces[1].tabs), [3, 1, 4]);
        assert_eq!(spaces[1].tabs[spaces[1].active].id, 4);
        assert!(spaces[1].tabs[1].pinned);
        assert_eq!(super::transfer_tab(&mut spaces, 0, 1, 2), Some(3));
        assert!(spaces[0].tabs.is_empty());
        assert_eq!(spaces[0].active, 0);
    }

    #[test]
    fn closing_above_the_active_tab_keeps_it_selected() {
        let mut space = Space::new("w".into(), PathBuf::from("/w"));
        space.tabs = vec![unbuilt(1, false), unbuilt(2, false), unbuilt(3, false)];
        space.active = 1;
        space.tabs.remove(0);
        after_removal(&mut space, 0);
        assert_eq!(ids(&space.tabs), [2, 3]);
        assert_eq!(space.tabs[space.active].id, 2);
    }

    #[test]
    fn closing_the_last_active_tab_clamps_active() {
        let mut space = Space::new("w".into(), PathBuf::from("/w"));
        space.tabs = vec![unbuilt(1, false), unbuilt(2, false)];
        space.active = 1;
        space.tabs.remove(1);
        after_removal(&mut space, 1);
        assert_eq!(ids(&space.tabs), [1]);
        assert_eq!(space.active, 0);
    }

    /// Pinning and unpinning work on tabs that were never built, keeping
    /// pins ahead of the rest.
    #[test]
    fn pin_moves_an_unbuilt_tab_across_the_pinned_group() {
        let mut tabs = vec![unbuilt(1, true), unbuilt(2, false), unbuilt(3, false)];
        toggle_pin(&mut tabs, 3);
        assert_eq!(ids(&tabs), [1, 3, 2]);
        assert!(tabs[1].pinned);
        toggle_pin(&mut tabs, 1);
        assert_eq!(ids(&tabs), [3, 1, 2]);
        assert!(!tabs[1].pinned);
        toggle_pin(&mut tabs, 99);
        assert_eq!(ids(&tabs), [3, 1, 2]);
    }

    /// Moving swaps neighbours of the same group only, and stops at the ends.
    #[test]
    fn move_swaps_within_a_group_and_stops_at_edges() {
        let mut tabs = vec![unbuilt(1, true), unbuilt(2, false), unbuilt(3, false)];
        move_by(&mut tabs, 2, -1);
        assert_eq!(ids(&tabs), [1, 2, 3], "no crossing the pinned boundary");
        move_by(&mut tabs, 2, 1);
        assert_eq!(ids(&tabs), [1, 3, 2]);
        move_by(&mut tabs, 2, 1);
        assert_eq!(ids(&tabs), [1, 3, 2], "no move past the end");
        move_by(&mut tabs, 1, -1);
        assert_eq!(ids(&tabs), [1, 3, 2], "no move before the start");
    }

    /// Reordering a workspace's tabs never changes which tab is the active one.
    #[test]
    fn reordering_keeps_the_active_tab() {
        let mut space = Space::new("w".into(), PathBuf::from("/w"));
        space.tabs = vec![unbuilt(1, false), unbuilt(2, false), unbuilt(3, false)];
        space.active = 2;
        reorder_keeping_active(&mut space, |tabs| move_by(tabs, 3, -1));
        assert_eq!(ids(&space.tabs), [1, 3, 2]);
        assert_eq!(space.tabs[space.active].id, 3);
        reorder_keeping_active(&mut space, |tabs| toggle_pin(tabs, 2));
        assert_eq!(space.tabs[space.active].id, 3);
    }

    #[test]
    fn pin_tabs_pins_all_when_any_is_unpinned_and_keeps_groups_ordered() {
        let mut tabs = vec![
            unbuilt(1, false),
            unbuilt(2, true),
            unbuilt(3, false),
            unbuilt(4, true),
        ];
        pin_tabs(&mut tabs, &[2, 3]);
        assert_eq!(ids(&tabs), [2, 3, 4, 1]);
        assert!(tabs.iter().take(3).all(|t| t.pinned));
        assert!(!tabs[3].pinned);
        // All selected are pinned now: the same selection unpins together.
        pin_tabs(&mut tabs, &[2, 3]);
        assert_eq!(ids(&tabs), [4, 2, 3, 1]);
        assert!(tabs[0].pinned);
        assert!(tabs.iter().skip(1).all(|t| !t.pinned));
        // Unknown or empty selections change nothing.
        pin_tabs(&mut tabs, &[]);
        assert_eq!(ids(&tabs), [4, 2, 3, 1]);
    }

    #[test]
    fn pin_tabs_through_the_reorder_path_keeps_the_shown_tab() {
        let mut space = Space::new("w".into(), PathBuf::from("/w"));
        space.tabs = vec![unbuilt(1, false), unbuilt(2, false), unbuilt(3, false)];
        space.active = 2;
        reorder_keeping_active(&mut space, |tabs| pin_tabs(tabs, &[2, 3]));
        assert_eq!(ids(&space.tabs), [2, 3, 1]);
        assert_eq!(space.tabs[space.active].id, 3);
    }

    fn selection(space: usize, anchor: usize, selected: &[usize]) -> TabSelection {
        TabSelection {
            space,
            anchor,
            selected: selected.iter().copied().collect(),
        }
    }

    #[test]
    fn selection_follows_its_workspace_or_goes_with_it() {
        let moved = remap_selection_space(Some(selection(2, 7, &[7, 8])), Some(0)).unwrap();
        assert_eq!(moved.space, 0);
        assert_eq!(moved.selected.len(), 2);
        assert!(remap_selection_space(Some(selection(2, 7, &[7])), None).is_none());
        assert!(remap_selection_space(None, Some(1)).is_none());
    }

    #[test]
    fn pruning_keeps_what_exists_and_falls_back_to_the_shown_tab() {
        let sel = selection(0, 1, &[1, 2, 3]);
        let kept = pruned_selection(&sel, &[1, 3, 4], Some(4)).unwrap();
        assert_eq!(kept.anchor, 1);
        assert_eq!(kept.selected, [1, 3].into_iter().collect());
        // The anchor closed: the shown tab takes over; the selection stays.
        let moved = pruned_selection(&sel, &[2, 3, 4], Some(4)).unwrap();
        assert_eq!(moved.anchor, 4);
        assert_eq!(moved.selected, [2, 3].into_iter().collect());
        // Nothing left to anchor on.
        assert!(pruned_selection(&sel, &[], None).is_none());
    }

    // ── Headless: the real workspace operations ───────────────────────────

    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use gentle_core::workspaces::LastTabClose;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::component::input::InputState;
    use gpui_kit::{
        AppContext as _, Context, InteractiveElement as _, ParentElement as _, Styled as _, Task,
        TestAppContext, Window, WindowOptions,
    };

    use super::super::{
        DevicePanel, Invisible, Music, Notices, Pane, PaneFactories, PaneItem, TabLayout,
        TabSelection, Workspace,
    };

    use crate::features::workspace::Overlay;

    /// Showing another tab remembers the one shown before; showing the same
    /// tab again changes nothing.
    #[test]
    fn showing_another_tab_remembers_the_previous_one() {
        let mut space = space_with("a", &[1, 2, 3]);
        record_previous(&mut space, 2);
        assert_eq!(space.previous, Some(1));
        space.active = 2;
        record_previous(&mut space, 2);
        assert_eq!(space.previous, Some(1));
    }

    /// Closing the shown tab goes back to the tab shown before it, wherever
    /// it sits (tab 1 → new tab 3 → close it → tab 1, not tab 2).
    #[test]
    fn closing_the_shown_tab_returns_to_the_previous_one() {
        let mut space = space_with("a", &[1, 2, 3]);
        space.active = 2;
        space.previous = Some(1);
        space.tabs.remove(2);
        after_removal(&mut space, 2);
        assert_eq!(space.active, 0);
    }

    /// With no previous tab, or one already closed, its neighbour is shown
    /// as before.
    #[test]
    fn closing_the_shown_tab_without_a_previous_one_shows_its_neighbour() {
        let mut space = space_with("a", &[1, 2, 3]);
        space.active = 1;
        space.tabs.remove(1);
        after_removal(&mut space, 1);
        assert_eq!(space.active, 1);

        let mut space = space_with("a", &[1, 2, 3]);
        space.active = 2;
        space.previous = Some(9);
        space.tabs.remove(2);
        after_removal(&mut space, 2);
        assert_eq!(space.active, 1);
    }

    /// Closing a tab that isn't shown keeps the shown one.
    #[test]
    fn closing_another_tab_keeps_the_shown_one() {
        let mut space = space_with("a", &[1, 2, 3]);
        space.active = 2;
        space.previous = Some(1);
        space.tabs.remove(0);
        after_removal(&mut space, 0);
        assert_eq!(space.active, 1);
    }

    pub(in crate::features::workspace) fn space_with(name: &str, ids: &[usize]) -> Space {
        let mut space = Space::new(name.into(), std::env::temp_dir());
        space.tabs = ids.iter().map(|id| unbuilt(*id, false)).collect();
        space
    }

    /// A workspace without startup, saving or a real PTY (terminals are inert views).
    /// The window has the app's root, so notifications show (and can be counted).
    pub(in crate::features::workspace) fn test_workspace(
        cx: &mut TestAppContext,
        spaces: Vec<Space>,
        current: usize,
    ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<Workspace>) {
        cx.update(gpui_kit::init);
        let built = Rc::new(RefCell::new(0usize));
        let counter = built.clone();
        let terminal = move |_cwd, _window: &mut Window, cx: &mut gpui_kit::App| {
            *counter.borrow_mut() += 1;
            PaneItem {
                kind: PaneKind::Terminal,
                view: cx.new(|_| Invisible).into(),
                focus: cx.focus_handle(),
                title: Rc::new(|_| "Terminal".into()),
                unsaved: None,
            }
        };
        let (handle, _) = cx
            .update(|cx| {
                cx.set_global(PaneFactories {
                    terminal: Some(Rc::new(terminal)),
                    ..Default::default()
                });
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    let view = cx.new(|_| Invisible);
                    cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
                })
            })
            .unwrap();
        let workspace = cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| {
                    cx.new(|cx| Workspace {
                        choosing_workspace: false,
                        spaces,
                        groups: Vec::new(),
                        current,
                        panes: HashMap::new(),
                        agent_worktrees: HashMap::new(),
                        next_id: 100,
                        overlay: None,
                        database: Default::default(),
                        web_shown: Default::default(),
                        sidebar: None,
                        sidebar_visible: false,
                        tab_layout: TabLayout::Horizontal,
                        tabs_sidebar_motion: Default::default(),
                        files_sidebar_motion: Default::default(),
                        tabs_sidebar_width: gentle_core::workspaces::SIDEBAR_DEFAULT_WIDTH,
                        files_sidebar_width: gentle_core::workspaces::SIDEBAR_DEFAULT_WIDTH,
                        sidebar_compact: false,
                        files_sidebar_compact: false,
                        badge_picker: None,
                        open_menu: None,
                        workspace_rename: None,
                        dragged_workspace: None,
                        tab_selection: None,
                        tab_search: cx.new(|cx| InputState::new(window, cx)),
                        tab_search_language: crate::shared::i18n::language(),
                        save_task: Some(Task::ready(())),
                        _title_poll: Task::ready(()),
                        _lifecycle: Vec::new(),
                        notices: cx.new(|_| Notices::default()),
                        announced_update: None,
                        startup_settled: false,
                        renaming: None,
                        surge: None,
                        surge_runs: 0,
                        pet: cx.new(crate::features::pets::PetOverlay::new),
                        _surge_end: None,
                        stages: Vec::new(),
                        next_stage: 1,
                        opened_outside: Default::default(),
                        canvas_outside: Default::default(),
                        browser_dock_drag: None,
                        resume_welcome: None,
                        drop_hint: None,
                        closed: Vec::new(),
                        music: cx.new(|cx| Music::new(window, cx)),
                        devices: cx.new(DevicePanel::new),
                        focus: cx.focus_handle(),
                    })
                })
                .unwrap()
        });
        (handle, workspace)
    }

    pub(in crate::features::workspace) fn with_workspace(
        cx: &mut TestAppContext,
        spaces: Vec<Space>,
        current: usize,
        body: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) {
        let (handle, workspace) = test_workspace(cx, spaces, current);
        cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |ws, cx| body(ws, window, cx))
                })
                .unwrap();
        });
    }

    struct WhatsNewScratch(PathBuf);

    impl WhatsNewScratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "osdy-whats-new-{}-{:?}-{}",
                std::process::id(),
                std::thread::current().id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn settings(&self) -> PathBuf {
            self.0.join("settings.json")
        }
    }

    impl Drop for WhatsNewScratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[gpui::test]
    fn whats_new_action_fetches_notes_retries_and_saves_on_close(cx: &mut TestAppContext) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use gentle_core::whats_new::ReleaseNotes;
        use gpui_kit::{Modifiers, VisualTestContext};

        use super::super::{CloseOverlay, OpenWhatsNew};
        use crate::features::whats_new;

        let scratch = WhatsNewScratch::new();
        let settings = scratch.settings();
        let before = serde_json::json!({"unrelated": true, "whatsNew": {"seen": "2.2.0"}});
        std::fs::write(&settings, before.to_string()).unwrap();
        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[])], 0);
        let requests = std::sync::Arc::new(AtomicUsize::new(0));
        let attempts = requests.clone();
        cx.update(|cx| {
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
            whats_new::inject(
                settings.clone(),
                "2.4.0",
                Some("2.2.0"),
                move || {
                    if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                        return Err(());
                    }
                    Ok([("2.4.0", "## Highlights\n\n- A change"), ("2.3.0", "")]
                        .into_iter()
                        .map(|(version, body)| ReleaseNotes {
                            version: version.into(),
                            title: String::new(),
                            body: body.into(),
                            html_url: String::new(),
                            published_at: Some("2026-02-01T01:00:00Z".into()),
                        })
                        .collect())
                },
                cx,
            );
        });
        // The inert workspace starts in a hidden root; mount the actual render
        // tree so the same action listener as the Help menu handles dispatch.
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| gpui_kit::base::Root::new(workspace.clone(), window, cx))
            })
            .unwrap()
        });
        let mut cx = VisualTestContext::from_window(handle, cx);
        workspace.update_in(&mut cx, |ws, window, cx| ws.focus_active(window, cx));
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            window.dispatch_action(Box::new(OpenWhatsNew), cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("whats-new-screen").is_some());
        let retry = cx
            .debug_bounds("whats-new-retry")
            .expect("failure offers Retry");
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(&settings).unwrap())
                .unwrap(),
            before
        );
        cx.simulate_click(retry.center(), Modifiers::none());
        cx.run_until_parked();
        let recent = cx.debug_bounds("whats-new-2.4.0").expect("installed notes");
        let prior = cx
            .debug_bounds("whats-new-2.3.0")
            .expect("intermediate notes");
        assert!(recent.top() < prior.top());
        assert!(cx.debug_bounds("whats-new-retry").is_none());
        assert_eq!(requests.load(Ordering::SeqCst), 2);
        cx.update(|window, cx| window.dispatch_action(Box::new(CloseOverlay), cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("whats-new-screen").is_none());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(&settings).unwrap())
                .unwrap(),
            serde_json::json!({"unrelated": true, "whatsNew": {"seen": "2.4.0"}})
        );
    }

    #[gpui::test]
    fn whats_new_waits_for_welcome_and_onboarding(cx: &mut TestAppContext) {
        let scratch = WhatsNewScratch::new();
        let settings = scratch.settings();
        with_workspace(cx, vec![space_with("A", &[])], 0, move |ws, window, cx| {
            crate::features::whats_new::inject(
                settings.clone(),
                "2.4.0",
                Some("2.3.0"),
                || Ok(Vec::new()),
                cx,
            );
            ws.open_welcome(None, window, cx);
            ws.maybe_open_whats_new(window, cx);
            assert!(matches!(ws.overlay, Some((Overlay::Welcome(_), _))));
            ws.open_onboarding(None, window, cx);
            ws.maybe_open_whats_new(window, cx);
            assert!(matches!(ws.overlay, Some((Overlay::Onboarding(_), _))));
            assert!(!settings.exists());
            ws.close_overlay(window, cx);
            ws.maybe_open_whats_new(window, cx);
            assert!(matches!(ws.overlay, Some((Overlay::WhatsNew(_), _))));
            ws.close_overlay(window, cx);
            ws.maybe_open_whats_new(window, cx);
            assert!(ws.overlay.is_none());
        });
    }

    #[gpui::test]
    fn files_sidebar_follows_active_worktree(cx: &mut TestAppContext) {
        use crate::app::integration::attach_sidebar;
        use crate::features::{files::FileTreeView, git};

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(std::env::temp_dir().join(format!(
            "gentle-sidebar-worktree-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        let main = scratch.0.join("main");
        std::fs::create_dir_all(&main).unwrap();
        let run = |args: &[&str]| {
            let output = pi_rpc::command("git")
                .current_dir(&main)
                .args(["-c", "core.hooksPath=.", "-c", "core.fsmonitor=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run(&["init", "-q", "-b", "main"]);
        run(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "Initial",
            "--allow-empty",
        ]);
        run(&["worktree", "add", "-qb", "linked", "../linked"]);
        let main = git::toplevel(&main).unwrap();
        let root = main.join("workspace");
        let linked = main.with_file_name("linked");
        let sub = linked.join("sub");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&sub).unwrap();

        let (handle, workspace) = test_workspace(
            cx,
            vec![
                Space::new("A".into(), root.clone()),
                Space::new("B".into(), root.clone()),
            ],
            0,
        );
        let mut cx = gpui_kit::VisualTestContext::from_window(handle, cx);
        cx.update(|window, cx| {
            FileTreeView::init_for_test(cx);
            attach_sidebar(&workspace, window, cx);
        });
        let check = |cx: &mut gpui_kit::VisualTestContext, expected: &std::path::Path| {
            cx.run_until_parked();
            cx.update(|_, cx| {
                let tree = workspace
                    .read(cx)
                    .sidebar
                    .clone()
                    .unwrap()
                    .downcast::<FileTreeView>()
                    .unwrap();
                assert_eq!(tree.read(cx).root(), expected);
                tree.entity_id()
            })
        };
        let open_agent = |cx: &mut gpui_kit::VisualTestContext, cwd: &std::path::Path| {
            workspace.update_in(cx, |ws, window, cx| {
                // Use the production tab activation without launching a real agent.
                let pane = ws.new_agent_pane(cwd.to_path_buf(), None, None, false, window, cx);
                ws.panes[&pane]
                    .session
                    .as_ref()
                    .unwrap()
                    .update(cx, |agent, _| agent.suppress_backend_start());
                ws.push_pane_tab(pane, window, cx);
            });
        };

        let initial = check(&mut cx, &root);
        open_agent(&mut cx, &root);
        assert_eq!(
            check(&mut cx, &root),
            initial,
            "the workspace folder stays exact"
        );
        open_agent(&mut cx, &sub);
        let worktree_sidebar = check(&mut cx, &linked);
        assert_ne!(worktree_sidebar, initial);
        // Both strip and sidebar use the resolved label for the focused agent.
        cx.update(|_, cx| {
            let ws = workspace.read(cx);
            assert_eq!(ws.worktree_tab_branch(&ws.space().tabs[0]), None);
            assert_eq!(
                ws.worktree_tab_branch(ws.tab().unwrap()).as_deref(),
                Some("linked")
            );
            let sidebar = ws.sidebar_tabs(ws.current);
            assert_eq!(sidebar[0].branch, None);
            assert_eq!(sidebar[1].branch.as_deref(), Some("linked"));
        });
        open_agent(&mut cx, &linked);
        assert_eq!(
            check(&mut cx, &linked),
            worktree_sidebar,
            "same worktree keeps the view"
        );
        workspace.update_in(&mut cx, |ws, window, cx| ws.activate(0, window, cx));
        check(&mut cx, &root);
        workspace.update_in(&mut cx, |ws, window, cx| ws.activate(2, window, cx));
        check(&mut cx, &linked);
        // Closing the shown tab goes back to the one shown before it (the
        // workspace folder's), and the sidebar follows.
        workspace.update_in(&mut cx, |ws, window, cx| ws.close_tab_now(2, window, cx));
        check(&mut cx, &root);
        workspace.update_in(&mut cx, |ws, window, cx| ws.close_tab_now(1, window, cx));
        check(&mut cx, &root);

        open_agent(&mut cx, &linked);
        workspace.update_in(&mut cx, |ws, window, cx| {
            ws.open_tab(PaneKind::Terminal, linked.clone(), None, None, window, cx);
        });
        let non_agent = check(&mut cx, &root);
        workspace.update_in(&mut cx, |ws, window, cx| ws.switch_workspace(1, window, cx));
        assert_ne!(
            check(&mut cx, &root),
            non_agent,
            "changing workspaces still remounts"
        );
        open_agent(&mut cx, &linked);
        check(&mut cx, &linked);
        workspace.update_in(&mut cx, |ws, window, cx| ws.close_tab_now(0, window, cx));
        check(&mut cx, &root);

        workspace.update_in(&mut cx, |ws, window, cx| ws.switch_workspace(0, window, cx));
        workspace.update_in(&mut cx, |ws, window, cx| ws.activate(1, window, cx));
        check(&mut cx, &linked);
        // A direct root change still takes effect without switching tabs.
        workspace.update_in(&mut cx, |ws, _, cx| ws.set_root(main.clone(), cx));
        check(&mut cx, &main);
        drop(workspace);
        cx.run_until_parked();
    }

    #[gpui::test]
    fn worktree_focus_reuses_an_agent_tab_or_leaves_opening_to_the_caller(cx: &mut TestAppContext) {
        with_workspace(cx, vec![space_with("A", &[])], 0, |ws, window, cx| {
            let cwd = std::env::temp_dir();
            let pane = ws.new_agent_pane(cwd.clone(), None, None, false, window, cx);
            ws.panes[&pane]
                .session
                .as_ref()
                .unwrap()
                .update(cx, |agent, _| agent.suppress_backend_start());
            ws.push_pane_tab(pane, window, cx);
            let tab = ws.tab().unwrap().id;
            ws.open_tab(PaneKind::Terminal, cwd.clone(), None, None, window, cx);
            assert!(ws.focus_worktree_agent(&(tab, cwd.clone()), window, cx));
            assert_eq!(ws.focused_pane(), Some(pane));
            assert_eq!(ws.space().tabs.len(), 2);
            assert!(!ws.focus_worktree_agent(&(usize::MAX, cwd), window, cx));
            assert_eq!(ws.focused_pane(), Some(pane));
            assert_eq!(ws.space().tabs.len(), 2);
        });
    }

    #[gpui::test]
    fn worktree_new_agent_uses_the_startup_prompt(cx: &mut TestAppContext) {
        use crate::features::worktrees::WorktreeEvent;

        crate::features::git::tests::with_linked_repo(|main, _| {
            let folder = main.with_file_name("agent");
            let (handle, workspace) = test_workspace(cx, vec![space_with("A", &[])], 0);
            let view = cx.update(|cx| {
                handle
                    .update(cx, |_, window, cx| {
                        workspace.update(cx, |ws, cx| {
                            ws.open_create_worktree(main.into(), None, window, cx);
                            let Some((Overlay::Worktree(view), _)) = &ws.overlay else {
                                panic!("missing worktree overlay");
                            };
                            view.clone()
                        })
                    })
                    .unwrap()
            });
            cx.run_until_parked();
            cx.update(|cx| {
                view.update(cx, |_, cx| {
                    cx.emit(WorktreeEvent::Create {
                        root: main.into(),
                        branch: "agent".into(),
                        new: true,
                        base: None,
                        folder: folder.clone(),
                        prompt: Some("First turn".into()),
                    })
                });
            });
            while cx.update(|cx| workspace.read(cx).active_session().is_none()) {
                assert!(cx.executor().tick(), "creation did not complete");
            }
            cx.update(|cx| {
                handle
                    .update(cx, |_, window, cx| {
                        workspace.update(cx, |ws, cx| {
                            assert!(folder.is_dir());
                            let agent = ws.active_session().unwrap();
                            assert_eq!(agent.read(cx).cwd(), &folder);
                            assert_eq!(agent.read(cx).startup_prompt(), Some("First turn"));
                            ws.close_tab_now(0, window, cx);
                        });
                    })
                    .unwrap();
            });
        });
    }

    #[gpui::test]
    fn worktree_removal_closes_reviewed_tabs_before_removing_the_folder(cx: &mut TestAppContext) {
        check_worktree_removal(cx, false);
    }

    #[gpui::test]
    fn worktree_removal_confirms_before_closing_a_busy_tab(cx: &mut TestAppContext) {
        check_worktree_removal(cx, true);
    }

    fn check_worktree_removal(cx: &mut TestAppContext, busy: bool) {
        use gpui_kit::component::WindowExt as _;

        crate::features::git::tests::with_linked_repo(|main, linked| {
            let linked = linked.canonicalize().unwrap();
            let (handle, workspace) = test_workspace(cx, vec![space_with("A", &[])], 0);
            let (view, pane) = cx.update(|cx| {
                handle
                    .update(cx, |_, window, cx| {
                        workspace.update(cx, |ws, cx| {
                            let pane =
                                ws.new_agent_pane(linked.clone(), None, None, false, window, cx);
                            ws.panes[&pane]
                                .session
                                .as_ref()
                                .unwrap()
                                .update(cx, |agent, _| {
                                    agent.suppress_backend_start();
                                    if busy {
                                        agent.expect_reply_for_test();
                                    }
                                });
                            ws.push_pane_tab(pane, window, cx);
                            ws.open_remove_worktree(main.into(), linked.clone(), window, cx);
                            let Some((Overlay::Worktree(view), _)) = &ws.overlay else {
                                panic!("missing worktree overlay")
                            };
                            (view.clone(), pane)
                        })
                    })
                    .unwrap()
            });
            cx.run_until_parked();
            cx.update(|cx| {
                view.update(cx, |view, cx| {
                    let (preview, tabs) = view.removal().unwrap();
                    assert!(preview.changes.is_empty());
                    assert_eq!(tabs.len(), 1);
                    view.submit(cx);
                });
            });
            if busy {
                let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
                visual.run_until_parked();
                assert!(visual.update(|window, cx| window.has_active_dialog(cx)));
                visual.simulate_keystrokes("escape");
                visual.run_until_parked();
                assert!(!visual.update(|window, cx| window.has_active_dialog(cx)));
                assert!(linked.is_dir());
                workspace.read_with(&visual, |ws, _| assert!(ws.panes.contains_key(&pane)));
                view.update(&mut visual, |view, cx| view.submit(cx));
                visual.run_until_parked();
                assert!(visual.update(|window, cx| window.has_active_dialog(cx)));
                visual.simulate_keystrokes("enter");
            }
            let tab_open = |cx: &mut TestAppContext| {
                cx.update(|cx| workspace.read(cx).panes.contains_key(&pane))
            };
            if !busy {
                // Direct submission lets us tick one task at a time. Simulating
                // the modal's Enter key drives both the close and the removal.
                while linked.exists() && tab_open(cx) {
                    assert!(cx.executor().tick(), "confirmation did not progress");
                }
                assert!(!tab_open(cx));
                assert!(
                    linked.exists(),
                    "the folder went away before the agent closed"
                );
            }
            cx.run_until_parked();
            assert!(!tab_open(cx));
            assert!(!linked.exists());
            cx.update(|cx| {
                let ws = workspace.read(cx);
                assert!(ws.space().tabs.is_empty());
                assert!(ws.overlay.is_none());
            });
        });
    }

    #[gpui::test]
    fn startup_without_a_folder_or_saved_workspaces_waits_for_selection(cx: &mut TestAppContext) {
        let (_, workspace) = test_workspace(cx, Vec::new(), 0);
        let cx = &mut workspace_visual(cx, &workspace);
        workspace.update_in(cx, |ws, window, cx| {
            ws.save_task = None;
            ws.open_startup(None, None, Some("!must-not-run".into()), None, window, cx);
        });
        cx.update(|window, cx| crate::app::integration::attach_sidebar(&workspace, window, cx));
        draw_workspace_row(cx, 1000.);
        assert!(cx.debug_bounds("workspace-chooser").is_some());
        assert!(cx.debug_bounds("workspace-open-folder").is_some());
        workspace.update_in(cx, |ws, window, cx| {
            assert!(ws.root().is_none());
            assert!(ws.snapshot(cx).workspaces.is_empty());
            assert!(ws.sessions().is_empty());
            assert!(ws.sidebar.is_none());
            assert!(
                ws.save_task.is_none(),
                "no workspace write should be scheduled"
            );
            assert_eq!(window.notifications(cx).len(), 1);
            ws.open_request(
                crate::platform::instance::OpenRequest {
                    prompt: Some("!must-not-run".into()),
                    url: Some("https://example.invalid".into()),
                    ..Default::default()
                },
                window,
                cx,
            );
            assert!(ws.sessions().is_empty());
            assert!(ws.stages.is_empty());
        });
        cx.update(|window, cx| assert_eq!(window.notifications(cx).len(), 2));
    }

    #[gpui::test]
    fn startup_with_a_missing_saved_root_does_not_restore_it(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir();
        let missing = Space::new(
            "Missing".into(),
            dir.join(format!("gone-workspace-{}", std::process::id())),
        );
        let valid = Space::new("Valid".into(), dir);
        let (_, workspace) = test_workspace(cx, vec![missing, valid], 0);
        let cx = &mut workspace_visual(cx, &workspace);
        workspace.update_in(cx, |ws, window, cx| {
            ws.open_startup(None, None, None, None, window, cx);
            assert!(ws.root().is_none(), "missing root should show the chooser");
            assert!(ws.sessions().is_empty());
        });
        cx.update(|window, cx| {
            crate::features::files::FileTreeView::init_for_test(cx);
            crate::app::integration::attach_sidebar(&workspace, window, cx);
        });
        draw_workspace_row(cx, 1000.);
        assert!(cx.debug_bounds("workspace-choice-0").is_none());
        let valid = cx
            .debug_bounds("workspace-choice-1")
            .expect("existing saved root");
        cx.simulate_click(valid.center(), gpui_kit::Modifiers::none());
        workspace.read_with(cx, |ws, _| {
            assert_eq!(ws.root(), Some(std::env::temp_dir().as_path()));
            assert_eq!(ws.spaces.len(), 2);
            assert!(
                ws.sessions().is_empty(),
                "restored empty workspaces stay empty"
            );
            assert!(ws.sidebar.is_some(), "Files mounts only after selection");
        });
        assert!(cx.debug_bounds("workspace-chooser").is_none());
    }

    #[gpui::test]
    fn choosing_a_folder_uses_the_picker_and_respects_the_new_agent_setting(
        cx: &mut TestAppContext,
    ) {
        // Keep session creation real, but don't let an RPC worker wake GPUI's
        // deterministic test scheduler from another thread.
        let _setup = cx.update(crate::features::onboarding::hold_setup);
        let (_, with_agent) = test_workspace(cx, Vec::new(), 0);
        let (_, without_agent) = test_workspace(cx, Vec::new(), 0);
        for (workspace, enabled) in [(with_agent, true), (without_agent, false)] {
            let cx = &mut workspace_visual(cx, &workspace);
            workspace.update_in(cx, |ws, window, cx| {
                cx.set_global(super::super::new_agent::Choice(enabled));
                ws.open_startup(None, None, None, None, window, cx);
            });
            draw_workspace_row(cx, 1000.);
            let button = cx.debug_bounds("workspace-open-folder").unwrap();
            cx.simulate_click(button.center(), gpui_kit::Modifiers::none());
            assert!(cx.did_prompt_for_paths());
            let chosen = crate::features::workspaces::root_key(std::env::temp_dir());
            cx.simulate_path_prompt_response(|options| {
                assert!(options.directories && !options.files && !options.multiple);
                Some(vec![chosen.clone()])
            });
            cx.run_until_parked();
            workspace.read_with(cx, |ws, cx| {
                assert_eq!(ws.root(), Some(chosen.as_path()));
                assert_eq!(ws.spaces.len(), 1);
                assert_eq!(ws.space().tabs.len(), usize::from(enabled));
                let sessions = ws.sessions();
                assert_eq!(sessions.len(), usize::from(enabled));
                if let Some(session) = sessions.first() {
                    assert_eq!(session.read(cx).cwd(), &chosen);
                }
            });
            assert!(cx.debug_bounds("workspace-chooser").is_none());
        }
    }

    #[gpui::test]
    fn startup_keeps_explicit_folders_and_valid_restores(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir();
        let saved = Space::new("Saved".into(), dir.clone());
        let explicit = dir.parent().unwrap().to_path_buf();
        with_workspace(cx, Vec::new(), 0, {
            let dir = dir.clone();
            move |ws, window, cx| {
                cx.set_global(super::super::new_agent::Choice(false));
                ws.open_startup(None, Some(dir.clone()), None, None, window, cx);
                assert_eq!(ws.root(), Some(dir.as_path()));
                assert_eq!(ws.spaces.len(), 1);
            }
        });
        with_workspace(cx, vec![saved], 0, move |ws, window, cx| {
            cx.set_global(super::super::new_agent::Choice(false));
            ws.open_startup(None, Some(explicit.clone()), None, None, window, cx);
            assert_eq!(ws.root(), Some(dir.as_path()));
            assert_eq!(ws.spaces.len(), 1);
            ws.open_startup(Some(explicit.clone()), None, None, None, window, cx);
            assert_eq!(ws.root(), Some(explicit.as_path()));
            assert_eq!(ws.spaces.len(), 2);
        });
    }

    #[gpui::test]
    fn empty_workspace_can_open_and_close_first_tab(cx: &mut TestAppContext) {
        with_workspace(
            cx,
            vec![space_with("A", &[]), space_with("B", &[])],
            0,
            |ws, window, cx| {
                ws.switch_workspace(1, window, cx);
                assert!(ws.space().tabs.is_empty());
                ws.open_workspace_tab(1, PaneKind::Terminal, window, cx);
                assert_eq!(ws.space().tabs.len(), 1);
                let pane = ws.focused_pane().unwrap();
                assert!(ws.panes.contains_key(&pane));
                ws.switch_workspace(0, window, cx);
                assert!(ws.space().tabs.is_empty());
                assert!(ws.panes.contains_key(&pane));
                ws.switch_workspace(1, window, cx);
                assert_eq!(ws.focused_pane(), Some(pane));
                ws.close_tab_now(0, window, cx);
                assert!(ws.space().tabs.is_empty());
                assert!(!ws.panes.contains_key(&pane));
            },
        );
    }

    #[gpui::test]
    fn a_new_workspace_opens_an_agent_unless_turned_off(cx: &mut TestAppContext) {
        with_workspace(cx, vec![space_with("A", &[])], 0, |ws, window, cx| {
            let root = std::env::temp_dir().join("gentle-new-workspace-agent");
            ws.create_workspace(Some("B".into()), root.clone(), window, cx);
            assert_eq!(ws.current, 1);
            assert_eq!(ws.space().tabs.len(), 1);
            let pane = ws.focused_pane().unwrap();
            assert_eq!(ws.panes[&pane].item.kind, PaneKind::Agent);

            cx.set_global(super::super::new_agent::Choice(false));
            ws.create_workspace(Some("C".into()), root.clone(), window, cx);
            assert_eq!(ws.current, 2);
            assert!(ws.space().tabs.is_empty());

            // Showing a folder that already has a workspace selects it as is.
            cx.set_global(super::super::new_agent::Choice(true));
            assert!(!ws.show_folder(std::env::temp_dir(), window, cx));
            assert_eq!(ws.current, 0);
            assert!(ws.space().tabs.is_empty());
        });
    }

    #[gpui::test]
    fn close_tab_by_id_leaves_other_workspaces_and_tabs_untouched(cx: &mut TestAppContext) {
        with_workspace(
            cx,
            vec![space_with("A", &[1, 2]), space_with("B", &[3, 4, 5])],
            0,
            |ws, window, cx| {
                ws.close_tab_by_id(4, window, cx);
                assert_eq!(ws.current, 0);
                assert_eq!(ids(&ws.spaces[0].tabs), [1, 2]);
                assert_eq!(ids(&ws.spaces[1].tabs), [3, 5]);
                assert!(ws.spaces[1].tabs.iter().all(|tab| !tab.is_built()));
                assert_eq!(ws.closed.last().unwrap().tab, 4);

                // A stale click must not close the tab that filled its row.
                ws.close_tab_by_id(4, window, cx);
                assert_eq!(ids(&ws.spaces[1].tabs), [3, 5]);
            },
        );
    }

    fn deferred_agent(
        ws: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> (
        super::PaneId,
        gpui_kit::Entity<crate::features::session::SessionView>,
    ) {
        let pane = ws.new_agent_pane(ws.space().root.clone(), None, None, false, window, cx);
        let session = ws.panes[&pane].session.as_ref().unwrap().clone();
        session.update(cx, |session, _| session.suppress_backend_start());
        (pane, session)
    }

    #[gpui::test]
    fn busy_close_tab_cancel_then_confirm(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;

        let (handle, ws) = test_workspace(cx, vec![space_with("A", &[])], 0);
        let mut cx = gpui_kit::VisualTestContext::from_window(handle, cx);
        let (tab, session) = ws.update_in(&mut cx, |ws, window, cx| {
            let (pane, session) = deferred_agent(ws, window, cx);
            ws.push_pane_tab(pane, window, cx);
            // A submitted prompt is already busy before the backend sends agent_start.
            session.update(cx, |session, _| session.expect_reply_for_test());
            (ws.tab().unwrap().id, session.downgrade())
        });
        let request = |cx: &mut gpui_kit::VisualTestContext| {
            ws.update_in(cx, |ws, window, cx| {
                ws.close_tab_by_id(tab, window, cx);
                assert!(
                    window.has_active_dialog(cx),
                    "pending reply must be protected"
                );
                assert_eq!(ids(&ws.space().tabs), [tab]);
            });
            cx.run_until_parked();
        };

        request(&mut cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        ws.update_in(&mut cx, |ws, window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert_eq!(ids(&ws.space().tabs), [tab]);
            assert!(ws.closed.is_empty());
            let live = session.upgrade().unwrap();
            assert!(live.read(cx).busy());
            live.update(cx, |session, cx| {
                session.receive_for_test(
                    vec![pi_rpc::Incoming::Event(
                        serde_json::json!({"type": "agent_start"}),
                    )],
                    window,
                    cx,
                );
            });
            assert!(live.read(cx).is_running());
        });

        request(&mut cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        ws.update_in(&mut cx, |ws, window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert!(ws.space().tabs.is_empty());
            assert_eq!(ws.closed.last().unwrap().tab, tab);
            assert!(session.upgrade().is_none());
        });
    }

    #[gpui::test]
    fn busy_close_idle_agent_tab_does_not_ask(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;

        with_workspace(cx, vec![space_with("A", &[])], 0, |ws, window, cx| {
            let (pane, _) = deferred_agent(ws, window, cx);
            ws.push_pane_tab(pane, window, cx);
            ws.close_tab_by_id(ws.tab().unwrap().id, window, cx);
            assert!(!window.has_active_dialog(cx));
            assert!(ws.space().tabs.is_empty());
            assert!(!ws.panes.contains_key(&pane));
        });
    }

    #[gpui::test]
    fn busy_close_batch_asks_once_for_running_and_idle_tabs(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;

        let (handle, ws) = test_workspace(cx, vec![space_with("A", &[1])], 0);
        let mut cx = gpui_kit::VisualTestContext::from_window(handle, cx);
        ws.update_in(&mut cx, |ws, window, cx| {
            let (idle, _) = deferred_agent(ws, window, cx);
            ws.push_pane_tab(idle, window, cx);
            let (busy, session) = deferred_agent(ws, window, cx);
            ws.push_pane_tab(busy, window, cx);
            session.update(cx, |session, _| session.expect_reply_for_test());
            let before = ids(&ws.space().tabs);
            ws.close_selected_tabs(0, before[1..].to_vec(), window, cx);
            assert!(window.has_active_dialog(cx));
            assert_eq!(ids(&ws.space().tabs), before);
            assert!(ws.closed.is_empty());
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        ws.update_in(&mut cx, |ws, window, cx| {
            assert!(!window.has_active_dialog(cx), "no second prompt");
            assert_eq!(ids(&ws.space().tabs), [1]);
            assert_eq!(ws.closed.len(), 2);
        });
    }

    #[gpui::test]
    fn busy_close_focused_split_asks_without_closing_its_sibling(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;

        let (handle, ws) = test_workspace(cx, vec![space_with("A", &[])], 0);
        let mut cx = gpui_kit::VisualTestContext::from_window(handle, cx);
        let (idle, busy) = ws.update_in(&mut cx, |ws, window, cx| {
            let (idle, _) = deferred_agent(ws, window, cx);
            let (busy, session) = deferred_agent(ws, window, cx);
            ws.push_pane_tab(idle, window, cx);
            ws.tab_mut().unwrap().state.set_built(
                PaneTree::Split {
                    axis: super::super::SplitAxis::Horizontal,
                    ratio: 0.5,
                    first: Box::new(PaneTree::Leaf(idle)),
                    second: Box::new(PaneTree::Leaf(busy)),
                },
                busy,
            );
            session.update(cx, |session, _| session.expect_reply_for_test());
            ws.on_close_pane(&super::super::ClosePane, window, cx);
            assert!(window.has_active_dialog(cx));
            assert_eq!(ws.tab().unwrap().leaves(), [idle, busy]);
            (idle, busy)
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        ws.update_in(&mut cx, |ws, window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert_eq!(ws.tab().unwrap().leaves(), [idle]);
            assert!(!ws.panes.contains_key(&busy));
        });
    }

    #[gpui::test]
    fn busy_close_workspace_asks_once_and_reports_the_count(cx: &mut TestAppContext) {
        use gpui_kit::component::WindowExt as _;

        let (handle, ws) = test_workspace(cx, vec![space_with("A", &[]), space_with("B", &[])], 0);
        let mut cx = gpui_kit::VisualTestContext::from_window(handle, cx);
        ws.update_in(&mut cx, |ws, window, cx| {
            for _ in 0..2 {
                let (pane, session) = deferred_agent(ws, window, cx);
                ws.push_pane_tab(pane, window, cx);
                session.update(cx, |session, _| session.expect_reply_for_test());
            }
            ws.confirm_delete_workspace(0, window, cx);
            assert!(window.has_active_dialog(cx));
            assert_eq!(ws.space().tabs.len(), 2);
        });
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("2 agents are working and will stop.")
                .is_some()
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        ws.update_in(&mut cx, |ws, window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert_eq!(ws.spaces.len(), 2);
            assert_eq!(ws.panes.len(), 2);
            ws.confirm_delete_workspace(0, window, cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        ws.update_in(&mut cx, |ws, window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert_eq!(ws.spaces.len(), 1);
            assert_eq!(ws.space().name, "B");
            assert!(ws.panes.is_empty());
        });
    }

    fn choose_last_tab_close(choice: LastTabClose, cx: &mut gpui_kit::App) {
        cx.set_global(super::super::last_tab::Choice(choice));
    }

    #[gpui::test]
    fn closing_the_last_tab_closes_the_workspace_and_shows_the_previous_one(
        cx: &mut TestAppContext,
    ) {
        let mut spaces = vec![
            space_with("A", &[1]),
            space_with("B", &[2]),
            space_with("C", &[3]),
        ];
        spaces[1].last_active = 1;
        spaces[2].last_active = 2;
        with_workspace(cx, spaces, 0, |ws, window, cx| {
            choose_last_tab_close(LastTabClose::CloseWorkspace, cx);
            ws.close_tab_by_id(1, window, cx);
            let names: Vec<_> = ws.spaces.iter().map(|s| s.name.as_str()).collect();
            assert_eq!(names, ["B", "C"]);
            assert_eq!(
                ws.space().name,
                "C",
                "the one shown last, not the neighbour"
            );
            assert!(!window.has_active_dialog(cx));

            // A workspace that isn't shown closes too; the shown one stays shown.
            ws.close_tab_by_id(2, window, cx);
            let names: Vec<_> = ws.spaces.iter().map(|s| s.name.as_str()).collect();
            assert_eq!(names, ["C"]);
            assert_eq!(ws.space().name, "C");

            // The only workspace always stays.
            ws.close_tab_by_id(3, window, cx);
            assert_eq!(ws.spaces.len(), 1);
            assert!(ws.space().tabs.is_empty());
            assert!(!window.has_active_dialog(cx));
        });
    }

    #[gpui::test]
    fn closing_the_last_tab_keeps_or_asks_as_chosen(cx: &mut TestAppContext) {
        with_workspace(
            cx,
            vec![space_with("A", &[1, 2]), space_with("B", &[3])],
            0,
            |ws, window, cx| {
                choose_last_tab_close(LastTabClose::KeepOpen, cx);
                ws.close_tab_by_id(3, window, cx);
                assert_eq!(ws.spaces.len(), 2);
                assert!(ws.spaces[1].tabs.is_empty());
                assert!(!window.has_active_dialog(cx));

                choose_last_tab_close(LastTabClose::Ask, cx);
                // Not the last tab: nothing to ask.
                ws.close_tab_by_id(1, window, cx);
                assert!(!window.has_active_dialog(cx));
                ws.close_tab_by_id(2, window, cx);
                assert!(window.has_active_dialog(cx));
                assert_eq!(ws.spaces.len(), 2, "nothing closes before the answer");
            },
        );
    }

    /// Quitting closes at once with nothing to lose, and asks otherwise.
    #[gpui::test]
    fn quitting_asks_only_when_something_would_be_lost(cx: &mut TestAppContext) {
        with_workspace(cx, vec![space_with("A", &[])], 0, |ws, window, cx| {
            assert!(ws.may_close(window, cx));
            assert!(!window.has_active_dialog(cx));
            let item = PaneItem {
                kind: PaneKind::File,
                view: cx.new(|_| Invisible).into(),
                focus: cx.focus_handle(),
                title: Rc::new(|_| "notes.md".into()),
                unsaved: Some(Rc::new(|_| true)),
            };
            ws.panes.insert(
                1,
                Pane {
                    item,
                    session: None,
                    cwd: std::env::temp_dir(),
                    path: None,
                    session_file: None,
                    conversation: 0,
                    unseen_completion: None,
                    title: "notes.md".into(),
                    running: false,
                    needs_you: false,
                    background: gentle_core::background::Background::default(),
                    _subscriptions: Vec::new(),
                },
            );
            assert!(!ws.may_close(window, cx));
            assert!(window.has_active_dialog(cx));
        });
    }

    #[gpui::test]
    fn sidebar_width_survives_compact_toggle_and_respects_limits(cx: &mut TestAppContext) {
        with_workspace(cx, vec![space_with("A", &[])], 0, |ws, _, cx| {
            let width = |ws: &Workspace, cx: &gpui_kit::App| {
                ws.sidebar_layout(1600., 1., 0., cx).tabs.width
            };
            // Compact is an explicit state change: it never moves the tabs
            // between the strip and the sidebar.
            ws.tab_layout = TabLayout::Vertical;
            ws.resize_tab_sidebar(345., cx);
            assert_eq!(width(ws, cx), 345.);
            ws.set_sidebar_compact(true, cx);
            assert_eq!(width(ws, cx), 48.);
            // Resizing while compact leaves the saved expanded width alone.
            ws.resize_tab_sidebar(420., cx);
            assert_eq!(ws.tabs_sidebar_width, 345.);
            ws.set_sidebar_compact(false, cx);
            assert_eq!(width(ws, cx), 345.);
            ws.resize_tab_sidebar(10., cx);
            assert_eq!(width(ws, cx), 200.);
            ws.resize_tab_sidebar(900., cx);
            assert_eq!(width(ws, cx), 480.);
        });
    }

    /// A rendered workspace whose only tab splits two idle agents, the second focused.
    fn rendered_split(
        cx: &mut TestAppContext,
    ) -> (
        gpui_kit::Entity<Workspace>,
        &mut gpui_kit::VisualTestContext,
        super::PaneId,
        super::PaneId,
    ) {
        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[])], 0);
        cx.update(|cx| {
            crate::shared::themes::init(cx);
            crate::shared::backdrop::init(cx);
            crate::features::browser::init(cx);
            crate::features::app_update::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
        });
        let (_, cx) = cx
            .add_window_view(|window, cx| gpui_kit::base::Root::new(workspace.clone(), window, cx));
        let (first, second) = workspace.update_in(cx, |ws, window, cx| {
            let (first, _) = deferred_agent(ws, window, cx);
            let (second, _) = deferred_agent(ws, window, cx);
            ws.push_pane_tab(first, window, cx);
            ws.tab_mut().unwrap().state.set_built(
                PaneTree::Split {
                    axis: super::super::SplitAxis::Horizontal,
                    ratio: 0.5,
                    first: Box::new(PaneTree::Leaf(first)),
                    second: Box::new(PaneTree::Leaf(second)),
                },
                second,
            );
            ws.focus_pane(second, window, cx);
            (first, second)
        });
        cx.run_until_parked();
        (workspace, cx, first, second)
    }

    #[gpui::test]
    fn the_panels_and_their_grips_stand_off_a_colored_title_bar(cx: &mut TestAppContext) {
        let (workspace, cx, _, second) = rendered_split(cx);
        let gap = gpui_kit::px(super::super::render::bar_gap());
        for layout in [TabLayout::Horizontal, TabLayout::Vertical] {
            workspace.update(cx, |ws, cx| ws.set_tab_layout(layout, cx));
            cx.run_until_parked();
            let bar = cx.debug_bounds("title-bar").unwrap();
            let body = cx.debug_bounds("sidebar-adjacent-body").unwrap();
            assert_eq!(body.top() - bar.bottom(), gap);
            let close = Box::leak(format!("pane-close-{second}").into_boxed_str());
            let close = cx.debug_bounds(close).unwrap();
            assert!(gap == gpui_kit::px(0.) || close.top() >= bar.bottom());
        }
    }

    #[gpui::test]
    fn pane_close_button_closes_only_its_pane(cx: &mut TestAppContext) {
        let (workspace, cx, first, second) = rendered_split(cx);
        let button = cx
            .debug_bounds(Box::leak(format!("pane-close-{second}").into_boxed_str()))
            .expect("the focused split pane shows a close button");
        cx.simulate_click(button.center(), gpui_kit::Modifiers::none());
        cx.run_until_parked();
        workspace.read_with(cx, |ws, _| {
            assert_eq!(ws.tab().unwrap().leaves(), [first]);
            assert!(!ws.panes.contains_key(&second));
            assert_eq!(ws.space().tabs.len(), 1, "the tab stays open");
        });
    }

    #[gpui::test]
    fn sidebar_pane_close_button_closes_only_its_pane(cx: &mut TestAppContext) {
        let (workspace, cx, first, second) = rendered_split(cx);
        workspace.update(cx, |ws, cx| {
            ws.tab_layout = TabLayout::Vertical;
            cx.notify();
        });
        cx.run_until_parked();
        let button = cx
            .debug_bounds(Box::leak(
                format!("sidebar-close-pane-{second}").into_boxed_str(),
            ))
            .expect("the selected split row shows a close button");
        cx.simulate_click(button.center(), gpui_kit::Modifiers::none());
        cx.run_until_parked();
        workspace.read_with(cx, |ws, _| {
            assert_eq!(ws.tab().unwrap().leaves(), [first]);
            assert!(!ws.panes.contains_key(&second));
            assert_eq!(ws.space().tabs.len(), 1, "the tab stays open");
        });
    }

    #[gpui::test]
    fn workspace_completion_is_only_cleared_by_viewing_its_own_agent(cx: &mut TestAppContext) {
        use gpui_kit::{Modifiers, point};
        use pi_rpc::{Incoming, UiMethod, UiRequest};
        use serde_json::json;

        let (_, workspace) =
            test_workspace(cx, vec![space_with("A", &[]), space_with("B", &[])], 0);
        cx.update(|cx| {
            crate::shared::themes::init(cx);
            crate::shared::backdrop::init(cx);
            crate::features::browser::init(cx);
            crate::features::app_update::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
        });
        let (_, cx) = cx
            .add_window_view(|window, cx| gpui_kit::base::Root::new(workspace.clone(), window, cx));
        let (agent, other, session) = workspace.update_in(cx, |ws, window, cx| {
            window.activate_window();
            let mut new_agent = || {
                let id = ws.new_agent_pane(ws.space().root.clone(), None, None, false, window, cx);
                let session = ws.panes[&id].session.as_ref().unwrap().clone();
                session.update(cx, |session, _| session.suppress_backend_start());
                (id, session)
            };
            let (agent, session) = new_agent();
            let (other, _) = new_agent();
            ws.push_pane_tab(agent, window, cx);
            ws.tab_mut().unwrap().state.set_built(
                PaneTree::Split {
                    axis: super::super::SplitAxis::Horizontal,
                    ratio: 0.5,
                    first: Box::new(PaneTree::Leaf(agent)),
                    second: Box::new(PaneTree::Leaf(other)),
                },
                other,
            );
            ws.focus_pane(other, window, cx);
            (agent, other, session)
        });
        cx.run_until_parked();
        assert!(cx.update(|window, _| window.is_window_active()));
        let check = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.debug_bounds("tab-unseen-completion").is_some()
        };
        let receive = |batch, cx: &mut gpui_kit::VisualTestContext| {
            session.update_in(cx, |session, window, cx| {
                session.receive_for_test(batch, window, cx);
            });
        };
        let finish = |aborted, cx: &mut gpui_kit::VisualTestContext| {
            receive(
                vec![
                    Incoming::Event(json!({"type": "agent_start"})),
                    Incoming::Event(json!({"type": "agent_settled", "aborted": aborted})),
                ],
                cx,
            );
        };
        let focus = |pane, cx: &mut gpui_kit::VisualTestContext| {
            workspace.update_in(cx, |ws, window, cx| ws.focus_pane(pane, window, cx));
        };
        finish(true, cx);
        assert!(!check(cx), "a stopped turn doesn't show a check");
        finish(false, cx);
        assert!(check(cx), "a sibling agent's finished turn shows a check");
        focus(other, cx);
        assert!(check(cx), "viewing the other split leaves the check alone");

        workspace.update(cx, |ws, cx| {
            ws.tab_layout = TabLayout::Vertical;
            cx.notify();
        });
        assert!(check(cx), "the expanded sidebar shows the same check");
        workspace.update(cx, |ws, cx| ws.set_sidebar_compact(true, cx));
        assert!(
            check(cx),
            "the compact sidebar shows the check for the split"
        );
        let check_center = cx.debug_bounds("tab-unseen-completion").unwrap().center();
        // The test workspace starts at ID 100 and allocates two panes, then their tab.
        let agent_tile = cx.debug_bounds("compact-pane-103-0").unwrap();
        let sibling_tile = cx.debug_bounds("compact-pane-103-1").unwrap();
        assert!(agent_tile.contains(&check_center));
        assert!(!sibling_tile.contains(&check_center));
        workspace.update_in(cx, |ws, window, cx| ws.switch_workspace(1, window, cx));
        assert!(check(cx), "switching workspaces leaves the check alone");
        workspace.update_in(cx, |ws, window, cx| ws.reveal_pane(agent, window, cx));
        assert!(!check(cx), "viewing the finished agent clears the check");
        finish(false, cx);
        assert!(!check(cx), "an agent already in view doesn't show a check");

        focus(other, cx);
        finish(false, cx);
        assert!(check(cx), "the next turn can show another check");
        let body = cx.debug_bounds("sidebar-adjacent-body").unwrap();
        cx.simulate_click(
            point(body.left() + body.size.width / 4., body.center().y),
            Modifiers::none(),
        );
        assert!(
            !check(cx),
            "clicking the finished split's body clears its check"
        );

        focus(other, cx);
        finish(false, cx);
        assert!(check(cx));
        receive(
            vec![Incoming::Ui(UiRequest {
                id: "test-confirm".into(),
                timeout: None,
                method: UiMethod::Confirm {
                    title: "Confirm".into(),
                    message: "Continue?".into(),
                },
            })],
            cx,
        );
        assert!(!check(cx), "a request for intervention takes priority");
        assert!(session.read_with(cx, |session, _| session.needs_you()));
    }

    struct TestNavigator(gpui_kit::Entity<Workspace>);

    impl gpui_kit::Render for TestNavigator {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            self.0.update(cx, |ws, cx| {
                let layout = ws.sidebar_layout(1600., 1., 0., cx);
                gpui_kit::div()
                    .debug_selector(|| "test-navigator".into())
                    .w(gpui_kit::rems(layout.tabs.width / 16.))
                    .h(gpui_kit::px(400.))
                    .child(ws.render_tab_sidebar(layout.tabs_compact, cx))
                    .children(ws.render_context_menu(cx))
                    .children(ws.render_badge_picker(window, cx))
            })
        }
    }

    fn test_navigator(
        cx: &mut TestAppContext,
        spaces: Vec<Space>,
        compact: bool,
    ) -> (gpui_kit::Entity<Workspace>, gpui_kit::VisualTestContext) {
        let (_, workspace) = test_workspace(cx, spaces, 0);
        workspace.update(cx, |ws, _| {
            ws.tab_layout = TabLayout::Vertical;
            ws.sidebar_compact = compact;
        });
        let (handle, _) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    let navigator = cx.new(|cx| {
                        cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
                        TestNavigator(workspace.clone())
                    });
                    cx.new(|cx| gpui_kit::base::Root::new(navigator, window, cx))
                })
            })
            .unwrap();
        let visual = gpui_kit::VisualTestContext::from_window(handle, cx);
        visual.run_until_parked();
        (workspace, visual)
    }

    #[gpui::test]
    fn sidebar_search_button_compacts_and_the_rail_button_expands(cx: &mut TestAppContext) {
        let (workspace, mut visual) = test_navigator(cx, vec![space_with("A", &[1])], false);
        let cx = &mut visual;
        let bounds = |cx: &mut gpui_kit::VisualTestContext, id| {
            cx.debug_bounds(id)
                .unwrap_or_else(|| panic!("missing navigator element {id}"))
        };
        let toggle = "workspace-sidebar-compact-toggle";
        let search = "workspace-sidebar-search";
        let expanded = bounds(cx, "test-navigator");
        let button = bounds(cx, toggle);
        let field = bounds(cx, search);
        assert!(button.right() <= field.left());
        assert_eq!(button.center().y, field.center().y);

        cx.simulate_click(button.center(), gpui_kit::Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds(search).is_none());
        assert!(bounds(cx, "test-navigator").size.width < expanded.size.width);
        assert!(workspace.read_with(cx, |ws, _| ws.sidebar_compact()));
        assert_eq!(
            workspace.read_with(cx, |ws, _| ws.tab_layout),
            TabLayout::Vertical
        );
        assert!(workspace.read_with(cx, |ws, _| ws.tabs_sidebar_visible()));

        let expand = bounds(cx, toggle);
        cx.simulate_click(expand.center(), gpui_kit::Modifiers::none());
        cx.run_until_parked();
        assert!(!workspace.read_with(cx, |ws, _| ws.sidebar_compact()));
        assert_eq!(bounds(cx, "test-navigator").size.width, expanded.size.width);
        assert_eq!(bounds(cx, search), field);
    }

    fn click_navigator_element(cx: &mut gpui_kit::VisualTestContext, id: &'static str) {
        let bounds = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing navigator element {id}"));
        cx.simulate_click(bounds.center(), gpui_kit::Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn workspace_groups_fold_all_rows_without_closing_the_current_workspace(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::{Modifiers, MouseButton};

        let (workspace, mut visual) = test_navigator(
            cx,
            vec![
                space_with("A", &[1]),
                space_with("B", &[2]),
                space_with("C", &[3]),
            ],
            false,
        );
        let cx = &mut visual;
        let before = workspace.read_with(cx, |ws, cx| ws.snapshot(cx));
        click_navigator_element(cx, "sidebar-new-group");
        cx.simulate_input("Client work");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let group = "workspace-group-1";
        for row in ["workspace-select-0", "workspace-select-1"] {
            let from = cx.debug_bounds(row).unwrap().center();
            let to = cx.debug_bounds(group).unwrap().center();
            let modifiers = Modifiers::none();
            cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
            cx.simulate_mouse_move(to, Some(MouseButton::Left), modifiers);
            cx.run_until_parked();
            cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
            cx.run_until_parked();
        }
        click_navigator_element(cx, group);
        assert!(cx.debug_bounds("workspace-select-0").is_none());
        assert!(cx.debug_bounds("sidebar-tab-0-0").is_none());
        assert!(cx.debug_bounds("workspace-select-1").is_none());
        assert!(cx.debug_bounds("sidebar-tab-1-0").is_none());
        assert!(cx.debug_bounds("sidebar-tab-2-0").is_some());
        let after = workspace.read_with(cx, |ws, cx| ws.snapshot(cx));
        let saved = serde_json::to_value(&after).unwrap();
        let remote_id = after.groups[0]
            .remote_id
            .expect("a created group has a wire identity");
        assert_eq!(
            saved["groups"],
            serde_json::json!([{"id":1,"name":"Client work","collapsed":true,"remote_id":remote_id}])
        );
        assert_eq!(saved["workspaces"][0]["group"], 1);
        assert_eq!(saved["workspaces"][1]["group"], 1);
        assert!(saved["workspaces"][2].get("group").is_none());
        assert_eq!(after.current, before.current);
        for (before, after) in before.workspaces.iter().zip(&after.workspaces) {
            assert_eq!(after.root, before.root);
            assert_eq!(after.tabs, before.tabs);
            assert_eq!(after.active_tab, before.active_tab);
        }

        click_navigator_element(cx, "workspace-sidebar-compact-toggle");
        assert!(cx.debug_bounds("compact-workspace-1").is_some());
        assert!(cx.debug_bounds("compact-tab-2").is_some());
        click_navigator_element(cx, "workspace-sidebar-compact-toggle");
        assert!(cx.debug_bounds("workspace-select-1").is_none());
        click_navigator_element(cx, group);
        assert!(cx.debug_bounds("workspace-select-0").is_some());
        assert!(cx.debug_bounds("sidebar-tab-0-0").is_some());
        assert!(cx.debug_bounds("sidebar-tab-1-0").is_some());
    }

    fn select_navigator_menu_item(
        cx: &mut gpui_kit::VisualTestContext,
        row: &'static str,
        keys: &str,
    ) {
        let at = cx.debug_bounds(row).unwrap().center();
        let modifiers = gpui_kit::Modifiers::none();
        cx.simulate_mouse_down(at, gpui_kit::MouseButton::Right, modifiers);
        cx.simulate_mouse_up(at, gpui_kit::MouseButton::Right, modifiers);
        cx.run_until_parked();
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
    }

    #[gpui::test]
    fn workspace_groups_menus_move_rename_customize_and_ungroup_without_closing(
        cx: &mut TestAppContext,
    ) {
        use crate::features::workspaces::{Badge, BadgeColor, BadgeIcon};

        let (workspace, mut visual) = test_navigator(
            cx,
            vec![space_with("A", &[1]), space_with("B", &[2])],
            false,
        );
        let cx = &mut visual;
        let snapshot = |cx: &mut gpui_kit::VisualTestContext| {
            workspace.read_with(cx, |ws, cx| ws.snapshot(cx))
        };
        let before = snapshot(cx);
        click_navigator_element(cx, "sidebar-new-group");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        let group = "workspace-group-1";
        select_navigator_menu_item(cx, group, "down enter"); // Rename
        cx.simulate_input("Projects");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(snapshot(cx).groups[0].name, "Projects");
        select_navigator_menu_item(cx, group, "down down enter"); // Badge
        click_navigator_element(cx, "badge-icon-Rocket");
        click_navigator_element(cx, "badge-color-Teal");
        assert_eq!(
            snapshot(cx).groups[0].badge,
            Badge {
                icon: Some(BadgeIcon::Rocket),
                color: Some(BadgeColor::Teal)
            }
        );
        click_navigator_element(cx, "workspace-sidebar-search"); // dismiss picker

        for row in ["workspace-select-0", "workspace-select-1"] {
            select_navigator_menu_item(cx, row, "down down down enter"); // Move to group…
            cx.simulate_keystrokes("down down enter"); // Projects
            cx.run_until_parked();
        }
        let member_ids = snapshot(cx)
            .workspaces
            .iter()
            .map(|w| w.group)
            .collect::<Vec<_>>();
        assert_eq!(member_ids, [Some(1), Some(1)]);

        select_navigator_menu_item(cx, "workspace-select-1", "down down down enter");
        cx.simulate_keystrokes("down enter"); // Ungrouped
        cx.run_until_parked();
        let member_ids = snapshot(cx)
            .workspaces
            .iter()
            .map(|w| w.group)
            .collect::<Vec<_>>();
        assert_eq!(member_ids, [Some(1), None]);

        // A group with just the active workspace must visibly fold on chevron clicks.
        let arrow = cx.debug_bounds(group).unwrap();
        let at = gpui_kit::point(arrow.left() + gpui_kit::px(6.), arrow.center().y);
        for visible in [false, true, false] {
            cx.simulate_click(at, gpui_kit::Modifiers::none());
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("workspace-select-0").is_some(), visible);
            assert_eq!(cx.debug_bounds("sidebar-tab-0-0").is_some(), visible);
            assert_eq!(snapshot(cx).current, before.current);
        }
        select_navigator_menu_item(cx, group, "down down down enter"); // Delete group
        assert!(cx.debug_bounds(group).is_none());
        assert!(cx.debug_bounds("sidebar-tab-0-0").is_some());
        assert!(cx.debug_bounds("sidebar-tab-1-0").is_some());
        assert_eq!(snapshot(cx), before);
    }

    /// Press on `from`, start the drag, then release on the element `to`
    /// names (looked up once the drag is under way, since some drop zones
    /// only appear while a workspace drags).
    fn drag_navigator_element(
        cx: &mut gpui_kit::VisualTestContext,
        from: &'static str,
        to: &'static str,
    ) {
        use gpui_kit::{Modifiers, MouseButton, point, px};
        let start = cx.debug_bounds(from).unwrap().center();
        let modifiers = Modifiers::none();
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(
            point(start.x + px(6.), start.y),
            Some(MouseButton::Left),
            modifiers,
        );
        cx.run_until_parked();
        let end = cx
            .debug_bounds(to)
            .unwrap_or_else(|| panic!("missing drop target {to}"))
            .center();
        cx.simulate_mouse_move(end, Some(MouseButton::Left), modifiers);
        cx.run_until_parked();
        cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
        cx.run_until_parked();
    }

    #[gpui::test]
    fn workspace_drag_center_groups_edges_reorder_and_the_outside_zone_ungroups(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::{Modifiers, MouseButton, point, px};

        let (workspace, mut visual) = test_navigator(
            cx,
            vec![
                space_with("A", &[1]),
                space_with("B", &[2]),
                space_with("C", &[3]),
            ],
            false,
        );
        let cx = &mut visual;
        let snapshot = |cx: &mut gpui_kit::VisualTestContext| {
            workspace.read_with(cx, |ws, cx| ws.snapshot(cx))
        };
        let layout = |cx: &mut gpui_kit::VisualTestContext| {
            snapshot(cx)
                .workspaces
                .iter()
                .map(|w| (w.name.clone(), w.group))
                .collect::<Vec<_>>()
        };
        let named = |pairs: &[(&str, Option<u64>)]| {
            pairs
                .iter()
                .map(|(name, group)| (name.to_string(), *group))
                .collect::<Vec<_>>()
        };
        let before = snapshot(cx);
        let zone = "workspace-ungroup-drop";
        assert!(cx.debug_bounds(zone).is_none());

        // Center: C gathers with A into a new group, named inline.
        drag_navigator_element(cx, "workspace-select-2", "workspace-drop-into-0");
        cx.simulate_input("Pair");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(snapshot(cx).groups[0].name, "Pair");
        assert_eq!(
            layout(cx),
            named(&[("A", Some(1)), ("B", None), ("C", Some(1))])
        );
        assert!(cx.debug_bounds("workspace-group-1").is_some());

        // Center on a grouped row: B joins its group; on itself: nothing.
        drag_navigator_element(cx, "workspace-select-1", "workspace-drop-into-2");
        assert_eq!(
            layout(cx),
            named(&[("A", Some(1)), ("B", Some(1)), ("C", Some(1))])
        );
        drag_navigator_element(cx, "workspace-select-1", "workspace-drop-into-1");
        assert_eq!(
            layout(cx),
            named(&[("A", Some(1)), ("B", Some(1)), ("C", Some(1))])
        );

        // The outside zone appears only while a grouped workspace drags,
        // and dropping there takes it out of its group.
        drag_navigator_element(cx, "workspace-select-0", zone);
        assert_eq!(
            layout(cx),
            named(&[("A", None), ("B", Some(1)), ("C", Some(1))])
        );
        assert!(cx.debug_bounds(zone).is_none());
        let start = cx.debug_bounds("workspace-select-0").unwrap().center();
        let modifiers = Modifiers::none();
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        let nudge = point(start.x + px(6.), start.y);
        cx.simulate_mouse_move(nudge, Some(MouseButton::Left), modifiers);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds(zone).is_none(),
            "an ungrouped workspace has no group to leave"
        );
        cx.simulate_mouse_up(nudge, MouseButton::Left, modifiers);
        cx.run_until_parked();

        // Edges: C moves above A and, being dropped among the ungrouped
        // rows, leaves its group; then C moves below B and into B's group.
        drag_navigator_element(cx, "workspace-select-2", "workspace-drop-before-0");
        assert_eq!(
            layout(cx),
            named(&[("C", None), ("A", None), ("B", Some(1))])
        );
        drag_navigator_element(cx, "workspace-select-0", "workspace-drop-after-2");
        assert_eq!(
            layout(cx),
            named(&[("A", None), ("B", Some(1)), ("C", Some(1))])
        );

        // Grouping and reordering never close or move tabs.
        let after = snapshot(cx);
        for (before, after) in before.workspaces.iter().zip(&after.workspaces) {
            assert_eq!(after.name, before.name);
            assert_eq!(after.root, before.root);
            assert_eq!(after.tabs, before.tabs);
        }
        assert_eq!(after.current, before.current);
    }

    #[gpui::test]
    fn workspace_rows_still_take_dropped_tabs(cx: &mut TestAppContext) {
        let (workspace, mut visual) = test_navigator(
            cx,
            vec![space_with("A", &[1]), space_with("B", &[2])],
            false,
        );
        let cx = &mut visual;
        drag_navigator_element(cx, "sidebar-tab-1-0", "workspace-select-0");
        let tabs = workspace.read_with(cx, |ws, _| {
            ws.spaces
                .iter()
                .map(|space| space.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        });
        assert_eq!(tabs, [vec![1, 2], vec![]]);
    }

    /// A workspace drag released where the expanded list no longer is (the
    /// navigator compacted mid-drag) leaves no drop zones for a later tab drag.
    #[gpui::test]
    fn a_workspace_drag_ended_in_the_compact_rail_leaves_no_drop_zones(cx: &mut TestAppContext) {
        use gpui_kit::{Modifiers, MouseButton, point, px};

        let (workspace, mut visual) = test_navigator(
            cx,
            vec![space_with("A", &[1]), space_with("B", &[2])],
            false,
        );
        let cx = &mut visual;
        let modifiers = Modifiers::none();
        let start = cx.debug_bounds("workspace-select-0").unwrap().center();
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(
            point(start.x + px(6.), start.y),
            Some(MouseButton::Left),
            modifiers,
        );
        cx.run_until_parked();
        assert!(cx.debug_bounds("workspace-drop-into-1").is_some());
        workspace.update(cx, |ws, cx| ws.set_sidebar_compact(true, cx));
        cx.run_until_parked();
        let rail = cx.debug_bounds("compact-workspace-0").unwrap().center();
        cx.simulate_mouse_move(rail, Some(MouseButton::Left), modifiers);
        cx.simulate_mouse_up(rail, MouseButton::Left, modifiers);
        cx.run_until_parked();
        workspace.update(cx, |ws, cx| ws.set_sidebar_compact(false, cx));
        cx.run_until_parked();

        let tab = cx.debug_bounds("sidebar-tab-1-0").unwrap().center();
        cx.simulate_mouse_down(tab, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(
            point(tab.x + px(6.), tab.y),
            Some(MouseButton::Left),
            modifiers,
        );
        cx.run_until_parked();
        for id in [
            "workspace-drop-into-0",
            "workspace-drop-before-0",
            "workspace-drop-after-0",
            "workspace-drop-into-1",
            "workspace-drop-before-1",
            "workspace-drop-after-1",
            "workspace-ungroup-drop",
        ] {
            assert!(
                cx.debug_bounds(id).is_none(),
                "stale workspace drop zone {id} while a tab drags"
            );
        }
        let row = cx.debug_bounds("workspace-select-0").unwrap();
        let end = point(row.center().x, row.top() + px(3.));
        cx.simulate_mouse_move(end, Some(MouseButton::Left), modifiers);
        cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
        cx.run_until_parked();

        let (tabs, groups) = workspace.read_with(cx, |ws, _| {
            let tabs = ws
                .spaces
                .iter()
                .map(|space| space.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>())
                .collect::<Vec<_>>();
            (tabs, ws.groups.len())
        });
        assert_eq!(tabs, [vec![1, 2], vec![]]);
        assert_eq!(groups, 0);
    }

    #[gpui::test]
    fn workspace_sidebar_rename_and_badge_keep_targeting_the_workspace(cx: &mut TestAppContext) {
        use crate::features::workspaces::BadgeIcon;

        let (workspace, mut visual) = test_navigator(cx, vec![space_with("A", &[1])], false);
        let cx = &mut visual;
        select_navigator_menu_item(cx, "workspace-select-0", "down enter");
        cx.simulate_input("Main");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        select_navigator_menu_item(cx, "workspace-select-0", "down down enter");
        click_navigator_element(cx, "badge-icon-Rocket");
        let saved = workspace.read_with(cx, |ws, cx| ws.snapshot(cx));
        assert_eq!(saved.workspaces[0].name, "Main");
        assert_eq!(saved.workspaces[0].badge.icon, Some(BadgeIcon::Rocket));
        assert!(saved.groups.is_empty());
    }

    #[gpui::test]
    fn workspace_sidebar_name_switches_to_a_closed_workspace_and_opens_it(cx: &mut TestAppContext) {
        let mut second = space_with("B", &[2]);
        second.sidebar_expanded = false;
        let (workspace, mut visual) =
            test_navigator(cx, vec![space_with("A", &[1]), second], false);
        let cx = &mut visual;
        assert!(cx.debug_bounds("sidebar-tab-1-0").is_none());
        assert!(!workspace.read_with(cx, |ws, cx| ws.snapshot(cx).workspaces[1].sidebar_expanded));

        click_navigator_element(cx, "workspace-select-1");
        assert_eq!(
            workspace.read_with(cx, |ws, _| ws.space().name.clone()),
            "B"
        );
        assert!(cx.debug_bounds("sidebar-tab-1-0").is_some());
        assert!(workspace.read_with(cx, |ws, cx| ws.snapshot(cx).workspaces[1].sidebar_expanded));

        click_navigator_element(cx, "workspace-select-0");
        assert_eq!(
            workspace.read_with(cx, |ws, _| ws.space().name.clone()),
            "A"
        );
        assert!(cx.debug_bounds("sidebar-tab-0-0").is_some());
    }

    #[gpui::test]
    fn workspace_sidebar_name_toggles_the_active_workspace(cx: &mut TestAppContext) {
        let (workspace, mut visual) = test_navigator(cx, vec![space_with("A", &[1])], false);
        let cx = &mut visual;
        assert!(cx.debug_bounds("sidebar-tab-0-0").is_some());

        for open in [false, true] {
            click_navigator_element(cx, "workspace-select-0");
            assert_eq!(cx.debug_bounds("sidebar-tab-0-0").is_some(), open);
            let saved = workspace.read_with(cx, |ws, cx| ws.snapshot(cx));
            assert_eq!(saved.current, 0);
            assert_eq!(saved.workspaces[0].sidebar_expanded, open);
        }
    }

    #[gpui::test]
    fn workspace_sidebar_chevron_toggles_without_switching_workspaces(cx: &mut TestAppContext) {
        let (workspace, mut visual) = test_navigator(
            cx,
            vec![space_with("A", &[1]), space_with("B", &[2])],
            false,
        );
        let cx = &mut visual;
        assert!(cx.debug_bounds("sidebar-tab-1-0").is_some());

        for open in [false, true] {
            click_navigator_element(cx, "workspace-chevron-1");
            assert_eq!(cx.debug_bounds("sidebar-tab-1-0").is_some(), open);
            let saved = workspace.read_with(cx, |ws, cx| ws.snapshot(cx));
            assert_eq!(saved.current, 0);
            assert_eq!(saved.workspaces[1].sidebar_expanded, open);
        }
    }

    #[gpui::test]
    fn compact_sidebar_indents_single_sessions_split_panes_and_add_buttons(
        cx: &mut TestAppContext,
    ) {
        let mut first = space_with("A", &[1, 2]);
        let TabState::Unbuilt(split) = &mut first.tabs[1].state else {
            unreachable!()
        };
        split.layout = PaneTree::Split {
            axis: super::super::SplitAxis::Horizontal,
            ratio: 0.5,
            first: Box::new(split.layout.clone()),
            second: Box::new(split.layout.clone()),
        };
        let (_, mut visual) = test_navigator(cx, vec![first, space_with("B", &[3])], true);
        let cx = &mut visual;
        let mut bounds = |id| {
            cx.debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"))
        };
        let rail = bounds("compact-workspaces");
        let first = bounds("compact-workspace-0");
        let second = bounds("compact-workspace-1");
        let session = bounds("compact-tab-1");
        let add = bounds("compact-add-session-0");
        assert_eq!(first.left(), second.left());
        assert_eq!(session.left() - first.left(), gpui_kit::px(8.));
        for tile in ["compact-pane-2-0", "compact-pane-2-1", "compact-tab-3"] {
            let tile = bounds(tile);
            assert_eq!(tile.left(), session.left());
            assert!(tile.right() <= rail.right());
        }
        assert_eq!(add.center().x, session.center().x);
        assert_eq!(bounds("compact-add-session-1").center().x, add.center().x);
        assert!(second.top() - add.bottom() > session.top() - first.bottom());
    }

    #[gpui::test]
    fn dragging_below_the_minimum_clamps_instead_of_collapsing(cx: &mut TestAppContext) {
        with_workspace(cx, vec![space_with("A", &[])], 0, |ws, _, cx| {
            ws.tab_layout = TabLayout::Vertical;
            ws.sidebar_compact = false;
            ws.resize_tab_sidebar(50., cx);
            // Dragging never collapses or reorients: it clamps at the minimum.
            assert_eq!(ws.tab_layout, TabLayout::Vertical);
            assert!(!ws.sidebar_compact);
            assert_eq!(
                ws.tabs_sidebar_width,
                gentle_core::workspaces::SIDEBAR_MIN_WIDTH
            );
        });
    }

    #[gpui::test]
    fn orientation_round_trip_preserves_width_active_tab_and_files(cx: &mut TestAppContext) {
        with_workspace(cx, vec![space_with("A", &[1, 2, 3])], 0, |ws, _, cx| {
            ws.set_tab_layout(TabLayout::Vertical, cx);
            ws.resize_tab_sidebar(345., cx);
            ws.space_mut().active = 2;
            ws.sidebar_visible = true;

            for layout in [TabLayout::Horizontal, TabLayout::Vertical] {
                ws.set_tab_layout(layout, cx);
                assert_eq!(ws.tabs_sidebar_visible(), layout == TabLayout::Vertical);
                assert_eq!(ws.space().active, 2);
                assert_eq!(ws.tabs_sidebar_width, 345.);
                assert!(ws.sidebar_visible);
            }
        });
    }

    #[gpui::test]
    fn horizontal_placement_retains_the_compact_vertical_preference(cx: &mut TestAppContext) {
        with_workspace(cx, vec![space_with("A", &[1])], 0, |ws, _, cx| {
            ws.set_tab_layout(TabLayout::Vertical, cx);
            ws.toggle_sidebar_compact(cx);
            assert!(ws.sidebar_compact);
            assert!(ws.tabs_sidebar_visible());

            ws.set_tab_layout(TabLayout::Horizontal, cx);
            assert!(ws.sidebar_compact);
            assert!(!ws.tabs_sidebar_visible());
            ws.set_tab_layout(TabLayout::Vertical, cx);
            assert!(ws.sidebar_compact);
            assert!(ws.tabs_sidebar_visible());
        });
    }

    #[gpui::test]
    fn settings_syncs_live_panel_state_from_the_workspace(cx: &mut TestAppContext) {
        use crate::features::settings::SettingsEvent;
        let captured = Rc::new(RefCell::new(None));
        let out = captured.clone();
        with_workspace(cx, vec![space_with("A", &[1])], 0, move |ws, window, cx| {
            ws.set_tab_layout(TabLayout::Vertical, cx);
            ws.sidebar_compact = true;
            ws.sidebar_visible = true;
            crate::shared::themes::init(cx);
            ws.open_settings(window, cx);
            let Some((Overlay::Settings(view), _)) = &ws.overlay else {
                panic!("Configuration must open from the workspace");
            };
            *out.borrow_mut() = Some((cx.entity(), view.clone()));
        });
        let (workspace, view) = captured.borrow_mut().take().unwrap();
        let panels = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                (
                    view.read(cx).files_sidebar(),
                    view.read(cx).sidebar_compact(),
                )
            })
        };
        assert_eq!(panels(cx), (true, true));

        // A visibility change while Configuration is open updates its cached
        // flags without affecting the tabs.
        workspace.update(cx, |ws, cx| ws.toggle_sidebar(cx));
        assert_eq!(panels(cx), (false, true));
        assert!(workspace.read_with(cx, |ws, _| ws.tabs_sidebar_visible()));

        view.update(cx, |_, cx| {
            cx.emit(SettingsEvent::SidebarCompactChanged(false))
        });
        assert_eq!(panels(cx), (false, false));
        assert!(workspace.read_with(cx, |ws, _| ws.tabs_sidebar_visible()));

        // A Files style change chosen elsewhere is reflected here too.
        workspace.update(cx, |ws, cx| ws.set_files_sidebar_style(true, true, cx));
        assert!(view.read_with(cx, |view, _| view.files_sidebar_compact()));
        workspace.update(cx, |ws, cx| ws.set_files_sidebar_style(true, false, cx));
        assert!(!view.read_with(cx, |view, _| view.files_sidebar_compact()));

        for layout in [TabLayout::Horizontal, TabLayout::Vertical] {
            view.update(cx, |_, cx| cx.emit(SettingsEvent::TabLayoutChanged(layout)));
            workspace.read_with(cx, |ws, cx| {
                assert_eq!(ws.tab_layout, layout);
                assert_eq!(
                    ws.sidebar_layout(1600., 1., 0., cx).tabs.width,
                    if layout == TabLayout::Vertical {
                        ws.tabs_sidebar_width
                    } else {
                        0.
                    }
                );
            });
        }
    }

    #[gpui::test]
    fn settings_layout_preview_follows_panel_controls(cx: &mut TestAppContext) {
        use crate::features::settings::{FilesSidebarStyle, SettingsEvent, SettingsView};
        use gpui_kit::{Modifiers, point, px};

        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[])], 0);
        cx.update(crate::shared::themes::init);
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = events.clone();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = workspace.update(cx, |initial, cx| {
                cx.new(|cx| SettingsView::for_layout_test(workspace.clone(), initial, window, cx))
            });
            cx.subscribe(&view, move |_, _, event: &SettingsEvent, _| {
                let event = match event {
                    SettingsEvent::TabLayoutChanged(TabLayout::Vertical) => "vertical",
                    SettingsEvent::TabLayoutChanged(TabLayout::Horizontal) => "horizontal",
                    SettingsEvent::SidebarCompactChanged(true) => "compact",
                    SettingsEvent::SidebarCompactChanged(false) => "expanded",
                    SettingsEvent::FilesSidebarStyleChanged(FilesSidebarStyle::Expanded) => {
                        "expand files"
                    }
                    SettingsEvent::FilesSidebarStyleChanged(FilesSidebarStyle::IconRail) => {
                        "files rail"
                    }
                    SettingsEvent::FilesSidebarStyleChanged(FilesSidebarStyle::Hidden) => {
                        "hide files"
                    }
                    _ => return,
                };
                seen.borrow_mut().push(event);
            })
            .detach();
            gpui_kit::base::Root::new(view, window, cx)
        });

        let mut states = Vec::new();
        let mut record = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
            states.push(
                [
                    "layout-preview-horizontal",
                    "layout-preview-expanded",
                    "layout-preview-compact",
                    "layout-preview-files",
                    "layout-preview-files-rail",
                ]
                .map(|selector| cx.debug_bounds(selector).is_some()),
            );
        };
        record(cx);
        let section = cx.debug_bounds("settings-panels-and-tabs").unwrap();
        let preview = cx.debug_bounds("settings-layout-preview");
        // Click the first (0), middle (1) or last (2) option of a control.
        for (options, position) in [
            ("settings-tab-placement-options", 2),
            ("settings-navigator-style-options", 2),
            ("settings-files-options", 1),
            // Re-selecting the persisted style leaves the preview unchanged.
            ("settings-files-options", 1),
            ("settings-files-options", 0),
            ("settings-tab-placement-options", 0),
            ("settings-files-options", 2),
            ("settings-tab-placement-options", 2),
            ("settings-navigator-style-options", 0),
        ] {
            let bounds = cx.debug_bounds(options).expect(options);
            let x = match position {
                0 => bounds.left() + px(12.),
                1 => bounds.center().x,
                _ => bounds.right() - px(12.),
            };
            cx.simulate_click(point(x, bounds.center().y), Modifiers::none());
            record(cx);
        }
        assert_eq!(
            *events.borrow(),
            [
                "vertical",
                "compact",
                "files rail",
                "expand files",
                "horizontal",
                "hide files",
                "vertical",
                "expanded"
            ],
            "the controls emit only actual layout changes",
        );
        assert_eq!(
            (
                preview.is_some_and(|preview| {
                    preview.size.height > px(0.)
                        && preview.top() >= section.top()
                        && preview.bottom() <= section.bottom()
                        && preview.left() >= section.left()
                        && preview.right() <= section.right()
                }),
                states,
            ),
            (
                true,
                vec![
                    [true, false, false, false, false],
                    [false, true, false, false, false],
                    [false, false, true, false, false],
                    [false, false, true, false, true],
                    [false, false, true, false, true],
                    [false, false, true, true, false],
                    [true, false, false, true, false],
                    [true, false, false, false, false],
                    [false, false, true, false, false],
                    [false, true, false, false, false],
                ],
            ),
            "the miniature is inside Panels & tabs and follows every control on the next draw",
        );
    }

    #[gpui::test]
    fn orientation_switch_allocates_exactly_one_tab_list_immediately(cx: &mut TestAppContext) {
        with_workspace(cx, vec![space_with("A", &[1])], 0, |ws, _, cx| {
            for layout in [
                TabLayout::Vertical,
                TabLayout::Horizontal,
                TabLayout::Vertical,
            ] {
                ws.set_tab_layout(layout, cx);
                let now = std::time::Instant::now();
                assert!(
                    !ws.tabs_sidebar_motion.advance(now, false),
                    "placement does not slide"
                );
                assert_eq!(
                    ws.sidebar_layout(1600., 1., 0., cx).tabs.width,
                    if layout == TabLayout::Vertical {
                        ws.tabs_sidebar_width
                    } else {
                        0.
                    }
                );
            }
        });
    }

    pub(in crate::features::workspace) fn test_workspace_row(
        cx: &mut TestAppContext,
    ) -> (gpui_kit::Entity<Workspace>, gpui_kit::VisualTestContext) {
        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[1])], 0);
        workspace.update(cx, |ws, cx| {
            ws.tab_layout = TabLayout::Vertical;
            ws.tabs_sidebar_width = 480.;
            ws.files_sidebar_width = 480.;
            ws.sidebar_visible = true;
            let sidebar = cx.new(|_| Invisible);
            ws.set_sidebar(sidebar.into(), cx);
        });
        let visual = workspace_visual(cx, &workspace);
        (workspace, visual)
    }

    fn workspace_visual(
        cx: &mut TestAppContext,
        workspace: &gpui_kit::Entity<Workspace>,
    ) -> gpui_kit::VisualTestContext {
        let (handle, _) = cx
            .update(|cx| {
                crate::shared::themes::init(cx);
                crate::features::browser::init(cx);
                crate::features::app_update::init(cx);
                crate::features::hydration::init(cx);
                crate::features::active_break::init(cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| gpui_kit::base::Root::new(workspace.clone(), window, cx))
                })
            })
            .unwrap();
        gpui_kit::VisualTestContext::from_window(handle, cx)
    }

    pub(in crate::features::workspace) fn draw_workspace_row(
        cx: &mut gpui_kit::VisualTestContext,
        width: f32,
    ) {
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(width), gpui_kit::px(700.)));
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }

    #[gpui::test]
    fn workspace_row_shares_width_and_restores_preferences_after_resize(cx: &mut TestAppContext) {
        let (workspace, mut visual) = test_workspace_row(cx);
        let cx = &mut visual;
        let assert_widths = |cx: &mut gpui_kit::VisualTestContext, tabs, chat, files| {
            for (selector, width) in [
                ("tabs-slide-row", Some(tabs)),
                ("sidebar-adjacent-body", Some(chat)),
                ("files-slide-surface", files),
            ] {
                assert_eq!(
                    cx.debug_bounds(selector).map(|b| f32::from(b.size.width)),
                    width,
                    "{selector}"
                );
            }
        };
        draw_workspace_row(cx, 1600.);
        assert_widths(cx, 480., 616., Some(480.));
        draw_workspace_row(cx, 1450.);
        assert_widths(cx, 480., 500., Some(446.));
        draw_workspace_row(cx, 750.);
        assert_widths(cx, 48., 684., None);
        assert!(cx.debug_bounds("compact-tab-1").is_some());
        assert!(cx.debug_bounds("horizontal-tab-strip").is_none());
        assert!(cx.debug_bounds("workspace-sidebar-search").is_none());
        assert_eq!(
            workspace.read_with(cx, |ws, _| (
                ws.tabs_sidebar_width,
                ws.files_sidebar_width,
                ws.sidebar_compact()
            )),
            (480., 480., false)
        );
        draw_workspace_row(cx, 1600.);
        assert_widths(cx, 480., 616., Some(480.));
        assert!(cx.debug_bounds("workspace-sidebar-search").is_some());
    }

    #[gpui::test]
    fn files_style_switches_between_expanded_rail_and_hidden(cx: &mut TestAppContext) {
        use crate::features::{files::FileTreeView, git};
        use gpui_kit::Modifiers;

        let repo = git::branched_repo("files-icon-rail").expect("Git fixture");
        let mut space = space_with("A", &[]);
        space.root = repo.0.clone();
        let (_, workspace) = test_workspace(cx, vec![space], 0);
        let mut visual = workspace_visual(cx, &workspace);
        let cx = &mut visual;
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            FileTreeView::init_for_test(cx);
            crate::features::history::init_for_dock_test(
                repo.0.join(".git/test-settings.json"),
                cx,
            );
            crate::app::integration::attach_sidebar(&workspace, window, cx);
            workspace.update(cx, |ws, cx| {
                ws.set_tab_layout(TabLayout::Vertical, cx);
                ws.tabs_sidebar_width = 480.;
                ws.files_sidebar_width = 480.;
                ws.set_files_sidebar_style(true, false, cx);
            });
        });
        let files_width = |cx: &mut gpui_kit::VisualTestContext| {
            draw_workspace_row(cx, 1600.);
            cx.debug_bounds("files-slide-surface")
                .map(|b| f32::from(b.size.width))
        };
        let state = |cx: &mut gpui_kit::VisualTestContext| {
            workspace.read_with(cx, |ws, _| {
                (
                    ws.files_sidebar_visible(),
                    ws.files_sidebar_compact(),
                    ws.files_sidebar_width,
                )
            })
        };
        assert_eq!(files_width(cx), Some(480.));

        // The rail is a fixed 48 px column; the saved expanded width is kept.
        workspace.update(cx, |ws, cx| ws.set_files_sidebar_style(true, true, cx));
        assert_eq!(files_width(cx), Some(48.));
        assert_eq!(
            cx.debug_bounds("sidebar-adjacent-body")
                .map(|b| f32::from(b.size.width)),
            Some(1048.)
        );
        assert_eq!(state(cx), (true, true, 480.));

        let settings = workspace.update_in(cx, |ws, window, cx| {
            let workspace = cx.entity();
            cx.new(|cx| {
                crate::features::settings::SettingsView::for_layout_test(workspace, ws, window, cx)
            })
        });
        let click = |cx: &mut gpui_kit::VisualTestContext, selector| {
            let button = cx.debug_bounds(selector).expect(selector);
            cx.simulate_click(button.center(), Modifiers::none());
        };
        let assert_style = |cx: &mut gpui_kit::VisualTestContext, width, shown, compact| {
            assert_eq!(files_width(cx), width);
            assert_eq!(state(cx), (shown, compact, 480.));
            assert_eq!(
                workspace.read_with(cx, |ws, cx| ws.snapshot(cx).files_sidebar_compact),
                compact
            );
            assert_eq!(
                settings.read_with(cx, |view, _| (
                    view.files_sidebar(),
                    view.files_sidebar_compact()
                )),
                (shown, compact)
            );
        };
        let shortcut = |cx: &mut gpui_kit::VisualTestContext| {
            workspace.update_in(cx, |ws, window, cx| ws.focus.focus(window, cx));
            cx.update(|window, cx| window.dispatch_action(Box::new(super::ToggleSidebar), cx));
        };

        assert!(cx.debug_bounds("toggle-sidebar").is_none());

        // Configuration still hides the dock without losing the last style.
        workspace.update(cx, |ws, cx| ws.set_files_sidebar_style(false, false, cx));
        assert_style(cx, None, false, true);
        shortcut(cx);
        assert_style(cx, Some(48.), true, true);

        click(cx, "file-tree-rail-history");
        assert_style(cx, Some(480.), true, false);
        workspace.read_with(cx, |ws, cx| {
            let tree = ws
                .sidebar
                .clone()
                .unwrap()
                .downcast::<FileTreeView>()
                .unwrap();
            assert!(tree.read(cx).history_selected());
        });

        // The shortcut still hides and shows an expanded dock.
        shortcut(cx);
        assert_style(cx, None, false, false);
        shortcut(cx);
        assert_style(cx, Some(480.), true, false);

        click(cx, "file-tree-collapse-dock");
        assert_style(cx, Some(48.), true, true);
        click(cx, "file-tree-expand-dock");
        assert_style(cx, Some(480.), true, false);
    }

    #[gpui::test]
    fn responsive_layout_cancels_history_while_the_dock_is_absent(cx: &mut TestAppContext) {
        use crate::features::{files::FileTreeView, git, history};
        use gpui_kit::Modifiers;

        let repo = git::branched_repo("history-responsive-dock").expect("Git fixture");
        let (workspace, mut visual) = test_workspace_row(cx);
        let cx = &mut visual;
        let started = workspace.update_in(cx, |ws, window, cx| {
            FileTreeView::init_for_test(cx);
            history::init_for_dock_test(repo.0.join(".git/test-settings.json"), cx);
            let tree = cx.new(|cx| FileTreeView::new(repo.0.clone(), window, cx));
            ws.set_sidebar(tree.into(), cx);
            history::hold_next_dock_walk(cx)
        });
        draw_workspace_row(cx, 1600.);
        let tab = cx.debug_bounds("file-tree-history").expect("History tab");
        cx.simulate_click(tab.center(), Modifiers::none());
        cx.run_until_parked();
        let stop = started.try_recv().expect("a History load is in flight");
        assert!(!stop.is_closed());

        workspace.update(cx, |ws, cx| {
            ws.files_sidebar_motion.requested_at = Some(std::time::Instant::now());
            cx.notify();
        });
        draw_workspace_row(cx, 680.);
        assert!(cx.debug_bounds("responsive-dock-overlay").is_some());
        assert!(cx.debug_bounds("file-tree-history").is_some());
        assert!(!stop.is_closed(), "the Files overlay still shows History");
        workspace.update(cx, |ws, cx| {
            ws.files_sidebar_motion.requested_at = None;
            cx.notify();
        });
        draw_workspace_row(cx, 750.);
        assert!(cx.debug_bounds("file-tree-history").is_none());
        assert!(workspace.read_with(cx, |ws, _| ws.files_sidebar_visible()));
        assert!(
            stop.is_closed(),
            "losing the responsive dock must cancel its walk"
        );
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| history::test_walks_started(cx)), 1);

        draw_workspace_row(cx, 1600.);
        cx.run_until_parked();
        assert!(cx.debug_bounds("history-subject-m6").is_some());
        assert_eq!(cx.update(|_, cx| history::test_walks_started(cx)), 2);
    }

    pub(in crate::features::workspace) fn configure_responsive_docks(cx: &mut gpui_kit::App) {
        crate::features::devices::hub(cx).update(cx, |hub, cx| {
            let mut prefs = hub.prefs();
            prefs.enabled = false;
            hub.set_prefs(prefs, cx);
        });
        crate::features::browser::set_card_layout(
            gentle_core::browser::CardLayout {
                docked: true,
                ..Default::default()
            },
            false,
            cx,
        );
    }

    struct ClickableChat {
        focus: gpui_kit::FocusHandle,
        clicks: usize,
    }

    impl gpui_kit::Render for ClickableChat {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui_kit::IntoElement {
            use gpui_kit::MouseButton;

            gpui_kit::div()
                .size_full()
                .track_focus(&self.focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.clicks += 1;
                        window.focus(&this.focus, cx);
                    }),
                )
        }
    }

    #[gpui::test]
    fn responsive_overlay_isolates_the_other_docks_and_only_captures_its_card(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::{Modifiers, point, px};

        let (workspace, mut visual) = test_workspace_row(cx);
        let cx = &mut visual;
        let chat = workspace.update_in(cx, |ws, window, cx| {
            configure_responsive_docks(cx);
            ws.activate(0, window, cx);
            let chat = cx.new(|cx| ClickableChat {
                focus: cx.focus_handle(),
                clicks: 0,
            });
            let pane_id = ws.focused_pane().unwrap();
            let pane = ws.panes.get_mut(&pane_id).expect("tab pane");
            pane.item.view = chat.clone().into();
            pane.item.focus = chat.read(cx).focus.clone();
            ws.open_blank_card(window, cx);
            ws.devices.update(cx, |panel, cx| panel.show(cx));
            ws.focus_active(window, cx);
            chat
        });
        draw_workspace_row(cx, 1900.);
        assert!(cx.debug_bounds("browser-dock-toggle").is_some());
        let pages = |cx: &mut gpui_kit::VisualTestContext| {
            let (reply, answer) = std::sync::mpsc::channel();
            workspace.update_in(cx, |ws, window, cx| {
                ws.browser_request(serde_json::json!({"op": "tabs"}), reply, window, cx);
            });
            answer.try_recv().unwrap()
        };
        let card = pages(cx);
        assert_eq!(card["ok"]["tabs"][0]["shown"], true);

        // Devices wins, but its dock minimum doesn't fit. Browser's does fit
        // on its own; it must not be painted underneath the Devices overlay.
        draw_workspace_row(cx, 900.);
        assert!(cx.debug_bounds("browser-dock-toggle").is_none());
        assert!(cx.debug_bounds("files-slide-surface").is_none());
        let overlay = cx
            .debug_bounds("responsive-dock-overlay")
            .expect("Devices overlay");
        let row = cx.debug_bounds("sidebar-adjacent-body").unwrap();
        let tabs = cx.debug_bounds("tabs-slide-row").unwrap();
        assert!(overlay.left() >= tabs.right());
        assert!(overlay.size.width < row.size.width);
        let focused = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, app| chat.read(app).focus.is_focused(window))
        };
        assert!(focused(cx), "layout changes must not take keyboard focus");
        cx.simulate_click(
            point(row.left() + px(10.), overlay.center().y),
            Modifiers::none(),
        );
        assert_eq!(chat.read_with(cx, |chat, _| chat.clicks), 1);
        cx.simulate_click(overlay.center(), Modifiers::none());
        assert_eq!(chat.read_with(cx, |chat, _| chat.clicks), 1);
        assert!(focused(cx));

        draw_workspace_row(cx, 1900.);
        assert!(cx.debug_bounds("responsive-dock-overlay").is_none());
        assert!(cx.debug_bounds("browser-dock-toggle").is_some());
        assert!(cx.debug_bounds("files-slide-surface").is_some());
        assert_eq!(pages(cx), card);
    }

    #[gpui::test]
    fn explicit_device_float_survives_competing_overlay_and_resizes(cx: &mut TestAppContext) {
        use crate::shared::floating::Mode;

        let (workspace, mut visual) = test_workspace_row(cx);
        let cx = &mut visual;
        workspace.update_in(cx, |ws, window, cx| {
            configure_responsive_docks(cx);
            ws.open_blank_card(window, cx);
            ws.devices.update(cx, |panel, cx| {
                panel.show(cx);
                panel.set_mode(Mode::Floating, cx);
            });
        });
        draw_workspace_row(cx, 1900.);
        assert!(cx.debug_bounds("devices-floating-card").is_some());

        draw_workspace_row(cx, 780.);
        assert!(cx.debug_bounds("responsive-dock-overlay").is_none());
        assert!(cx.debug_bounds("devices-floating-card").is_some());

        // A newer dock request may temporarily cover the manual float.
        workspace.update_in(cx, |ws, window, cx| ws.open_blank_card(window, cx));
        draw_workspace_row(cx, 780.);
        assert!(cx.debug_bounds("responsive-dock-overlay").is_some());
        assert!(cx.debug_bounds("devices-floating-card").is_none());

        draw_workspace_row(cx, 1900.);
        assert!(cx.debug_bounds("responsive-dock-overlay").is_none());
        assert!(cx.debug_bounds("devices-floating-card").is_some());
        assert_eq!(
            workspace.read_with(cx, |ws, cx| ws.devices.read(cx).mode()),
            Mode::Floating
        );
    }

    #[gpui::test]
    fn workspace_row_drag_respects_the_shared_edge_and_saves_the_clamped_width(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::{Modifiers, MouseButton, point, px};

        let (workspace, mut visual) = test_workspace_row(cx);
        let cx = &mut visual;
        draw_workspace_row(cx, 1450.);
        let files = cx.debug_bounds("files-slide-surface").unwrap();
        let at = |width| point(files.right() - px(width), files.center().y);
        let start = point(files.left() - px(3.), files.center().y);
        let modifiers = Modifiers::none();
        let saved = |cx: &mut gpui_kit::VisualTestContext| {
            workspace.read_with(cx, |ws, _| ws.files_sidebar_width)
        };
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(at(465.), Some(MouseButton::Left), modifiers);
        cx.simulate_mouse_move(at(460.), Some(MouseButton::Left), modifiers);
        assert_eq!(
            saved(cx),
            480.,
            "dragging outward at a shared cap keeps the saved width"
        );
        cx.simulate_mouse_move(at(180.), Some(MouseButton::Left), modifiers);
        cx.simulate_mouse_up(at(180.), MouseButton::Left, modifiers);
        assert_eq!(saved(cx), 200.);
        draw_workspace_row(cx, 1600.);
        assert_eq!(
            cx.debug_bounds("files-slide-surface").unwrap().size.width,
            px(200.)
        );
    }

    #[gpui::test]
    fn navigator_compacts_without_hiding_and_placement_swaps_rendered_lists(
        cx: &mut TestAppContext,
    ) {
        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[1])], 0);
        let cx = &mut workspace_visual(cx, &workspace);
        let assert_drawn = |cx: &mut gpui_kit::VisualTestContext, vertical: bool| {
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
            assert!(cx.debug_bounds("workspace-chip").is_some());
            assert_eq!(cx.debug_bounds("horizontal-tab-strip").is_some(), !vertical);
            assert_eq!(cx.debug_bounds("tabs-slide-row").is_some(), vertical);
        };
        assert_drawn(cx, false);
        workspace.update(cx, |ws, cx| ws.set_tab_layout(TabLayout::Vertical, cx));
        assert_drawn(cx, true);

        for compact in [true, false] {
            let button = cx
                .debug_bounds("workspace-sidebar-compact-toggle")
                .expect("navigator's own compact button");
            assert!(cx.debug_bounds("toggle-tab-sidebar").is_none());
            cx.simulate_click(button.center(), gpui_kit::Modifiers::none());
            assert_drawn(cx, true);
            assert_eq!(
                workspace.read_with(cx, |ws, _| ws.sidebar_compact()),
                compact
            );
            assert_eq!(cx.debug_bounds("compact-tab-1").is_some(), compact);
        }

        workspace.update(cx, |ws, cx| ws.set_tab_layout(TabLayout::Horizontal, cx));
        assert_drawn(cx, false);
        assert!(cx.debug_bounds("toggle-tab-sidebar").is_none());
    }

    #[gpui::test]
    fn title_bar_press_does_not_start_text_selection(cx: &mut TestAppContext) {
        use gpui_kit::{Modifiers, MouseButton, base::GlobalState, point, px};

        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[])], 0);
        let cx = &mut workspace_visual(cx, &workspace);
        draw_workspace_row(cx, 1200.);
        let bar = cx.debug_bounds("title-bar").unwrap();
        let suppressed_after_press = |cx: &mut gpui_kit::VisualTestContext, at| {
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            let suppressed = cx.update(|_, cx| GlobalState::is_text_selection_suppressed(cx));
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
            suppressed
        };
        // Windows hands the app the press that starts a title-bar window
        // move; it must not also start selecting the transcript below.
        let title_bar = point(bar.left() + px(2.), bar.center().y);
        assert!(suppressed_after_press(cx, title_bar));
        // A press in the content still selects text.
        let content = point(px(600.), px(400.));
        assert!(!suppressed_after_press(cx, content));
    }

    #[gpui::test]
    fn title_bar_exposes_usage_and_toggles_workspace_subagents(cx: &mut TestAppContext) {
        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[])], 0);
        let cx = &mut workspace_visual(cx, &workspace);
        draw_workspace_row(cx, 1200.);
        assert!(cx.debug_bounds("title-usage").is_some());
        assert!(cx.debug_bounds("workspace-subagents-empty").is_none());
        let click = |cx: &mut gpui_kit::VisualTestContext| {
            let button = cx.debug_bounds("title-workspace-subagents").unwrap();
            cx.simulate_click(button.center(), gpui_kit::Modifiers::none());
        };
        click(cx);
        assert!(cx.debug_bounds("workspace-subagents-empty").is_some());
        click(cx);
        assert!(cx.debug_bounds("workspace-subagents-empty").is_none());
    }

    #[gpui::test]
    fn title_bar_memory_opens_the_same_target_from_agent_and_terminal_panes(
        cx: &mut TestAppContext,
    ) {
        use crate::features::memory::SkipMemoryLoad;
        use gpui_kit::Modifiers;
        use pi_rpc::{Incoming, UiMethod, UiRequest};

        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[])], 0);
        cx.update(|cx| {
            cx.set_global(SkipMemoryLoad);
        });
        let cx = &mut workspace_visual(cx, &workspace);
        let open_memory = |cx: &mut gpui_kit::VisualTestContext| {
            draw_workspace_row(cx, 1200.);
            let memory = cx
                .debug_bounds("title-memory")
                .expect("title-bar brain button");
            let bell = cx.debug_bounds("title-notices").expect("title-bar bell");
            assert!(memory.right() <= bell.left());
            assert_eq!(memory.center().y, bell.center().y);
            assert!(cx.debug_bounds("engram-memory").is_none());
            cx.simulate_click(memory.center(), Modifiers::none());
            assert!(cx.debug_bounds("memory-screen").is_some());
        };
        let assert_scope = |cx: &mut gpui_kit::VisualTestContext, project, observation| {
            workspace.read_with(cx, |ws, cx| {
                let Some((Overlay::Memory(view), _)) = &ws.overlay else {
                    panic!("Memory overlay was not opened");
                };
                assert_eq!(
                    view.read(cx).opening_scope_for_test(),
                    (ws.root().unwrap(), project, observation)
                );
            });
        };
        let close_memory = |cx: &mut gpui_kit::VisualTestContext| {
            let brain = cx.debug_bounds("title-memory").unwrap();
            cx.simulate_click(brain.center(), Modifiers::none());
            assert!(cx.debug_bounds("memory-screen").is_none());
        };

        // The workspace remains usable before any agent starts.
        open_memory(cx);
        assert_scope(cx, None, None);
        close_memory(cx);

        let (agent, terminal, session) = workspace.update_in(cx, |ws, window, cx| {
            let cwd = ws.space().root.clone();
            let agent = ws.new_agent_pane(cwd.clone(), None, None, false, window, cx);
            let session = ws.panes[&agent].session.as_ref().unwrap().clone();
            session.update(cx, |session, _| session.suppress_backend_start());
            let terminal = ws
                .new_factory_pane(PaneKind::Terminal, cwd.join("terminal"), window, cx)
                .unwrap();
            ws.push_pane_tab(agent, window, cx);
            ws.tab_mut().unwrap().state.set_built(
                PaneTree::Split {
                    axis: super::super::SplitAxis::Horizontal,
                    ratio: 0.5,
                    first: Box::new(PaneTree::Leaf(agent)),
                    second: Box::new(PaneTree::Leaf(terminal)),
                },
                agent,
            );
            (agent, terminal, session)
        });
        let set_status = |text: &str, cx: &mut gpui_kit::VisualTestContext| {
            session.update_in(cx, |session, window, cx| {
                session.receive_for_test(
                    vec![Incoming::Ui(UiRequest {
                        id: "engram-status".into(),
                        timeout: None,
                        method: UiMethod::SetStatus {
                            key: "engram".into(),
                            text: Some(text.into()),
                        },
                    })],
                    window,
                    cx,
                );
            });
        };
        set_status("🧠 test-project · ✓ saved #42", cx);
        for pane in [agent, terminal] {
            workspace.update_in(cx, |ws, window, cx| ws.focus_pane(pane, window, cx));
            open_memory(cx);
            assert_scope(cx, Some("test-project"), Some(42));
            close_memory(cx);
        }
        assert!(cx.debug_bounds("status-overflow").is_none());
        set_status("🧠 memory disabled", cx);
        draw_workspace_row(cx, 1200.);
        assert!(cx.debug_bounds("status-overflow").is_some());
        open_memory(cx);
        assert_scope(cx, None, None);
        close_memory(cx);
    }

    #[gpui::test]
    fn workspace_subagents_include_inactive_tabs_and_splits_but_not_other_workspaces(
        cx: &mut TestAppContext,
    ) {
        // Leave the displayed tab inert so these SessionViews remain cached
        // fixtures; opening the screen should not start their processes.
        let (handle, workspace) = test_workspace(
            cx,
            vec![space_with("A", &[1, 2, 3]), space_with("B", &[4])],
            0,
        );
        let (left, right, another_tab, elsewhere) = cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |ws, cx| {
                        let mut agent = || {
                            ws.new_agent_pane(std::env::temp_dir(), None, None, false, window, cx)
                        };
                        let (left, right, another_tab, elsewhere) =
                            (agent(), agent(), agent(), agent());
                        ws.spaces[0].tabs[1].state.set_built(
                            PaneTree::Split {
                                axis: super::super::SplitAxis::Horizontal,
                                ratio: 0.5,
                                first: Box::new(PaneTree::Leaf(left)),
                                second: Box::new(PaneTree::Leaf(right)),
                            },
                            left,
                        );
                        ws.spaces[0].tabs[2]
                            .state
                            .set_built(PaneTree::Leaf(another_tab), another_tab);
                        ws.spaces[1].tabs[0]
                            .state
                            .set_built(PaneTree::Leaf(elsewhere), elsewhere);
                        (left, right, another_tab, elsewhere)
                    })
                })
                .unwrap()
        });
        let cx = &mut workspace_visual(cx, &workspace);
        draw_workspace_row(cx, 1200.);
        let button = cx.debug_bounds("title-workspace-subagents").unwrap();
        cx.simulate_click(button.center(), gpui_kit::Modifiers::none());

        assert!(cx.debug_bounds("workspace-subagents-empty").is_none());
        // The visual-test API requires static selectors; allocate one per fixture pane.
        let [left, right, another_tab, elsewhere] =
            [left, right, another_tab, elsewhere].map(|id| {
                let selector: &'static str =
                    Box::leak(format!("workspace-subagents-session-{id}").into_boxed_str());
                cx.debug_bounds(selector)
            });
        assert!(left.unwrap().top() < right.unwrap().top());
        assert!(right.unwrap().top() < another_tab.unwrap().top());
        assert!(elsewhere.is_none());
        workspace.read_with(cx, |ws, cx| {
            assert!(ws.sessions().iter().all(|session| {
                let session = session.read(cx);
                !session.backend_booting() && !session.backend_settled()
            }));
        });
    }

    #[gpui::test]
    fn workspace_subagents_aggregate_and_open_the_owning_session(cx: &mut TestAppContext) {
        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[1, 2, 3])], 0);
        let cx = &mut workspace_visual(cx, &workspace);
        let [first, second] = workspace.update_in(cx, |ws, window, cx| {
            [("running", 2, 3, 10), ("waiting", 4, 5, 20)].map(|(status, turns, tools, at)| {
                let pane = ws.new_agent_pane(std::env::temp_dir(), None, None, false, window, cx);
                let index = if status == "running" { 1 } else { 2 };
                ws.spaces[0].tabs[index]
                    .state
                    .set_built(PaneTree::Leaf(pane), pane);
                ws.panes[&pane]
                    .session
                    .as_ref()
                    .unwrap()
                    .update(cx, |session, cx| {
                        session.suppress_backend_start();
                        session.receive_for_test(
                            vec![pi_rpc::Incoming::Ui(pi_rpc::UiRequest {
                                id: "activity".into(),
                                timeout: None,
                                method: pi_rpc::UiMethod::SetWidget {
                                    key: "gentle-agents".into(),
                                    lines: Some(vec![serde_json::json!({
                                "schema": gentle_core::activity::SCHEMA,
                                "tasks": [{
                                    "summary": {"id": "shared", "agent": "worker", "status": status,
                                        "turns": turns, "toolCalls": tools, "lastActivityAt": at},
                                    "thread": {"items": [{"kind": "note", "text": status}]}
                                }]
                            }).to_string()]),
                                    placement: None,
                                },
                            })],
                            window,
                            cx,
                        );
                    });
                pane
            })
        });
        draw_workspace_row(cx, 1200.);
        let click = |cx: &mut gpui_kit::VisualTestContext, selector| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"));
            cx.simulate_click(bounds.center(), gpui_kit::Modifiers::none());
        };
        let selector = |kind, pane| -> &'static str {
            Box::leak(format!("workspace-agent-{kind}-{pane}-shared").into_boxed_str())
        };
        click(cx, "title-workspace-subagents");
        assert!(cx.debug_bounds("agents-totals-1-1-0-0-6-8").is_some());
        for pane in [first, second] {
            assert!(cx.debug_bounds(selector("session", pane)).is_some());
        }
        click(cx, "workspace-agent-activity-tab");
        let first_thread = cx.debug_bounds(selector("activity", first)).unwrap();
        let second_thread = cx.debug_bounds(selector("activity", second)).unwrap();
        assert!(second_thread.top() < first_thread.top());
        click(cx, "workspace-agent-agents-tab");
        click(cx, selector("row", second));
        click(cx, "workspace-agent-transcript");
        workspace.read_with(cx, |ws, _| {
            assert!(ws.overlay.is_none());
            assert_eq!(ws.space().active, 2);
            assert_eq!(ws.focused_pane(), Some(second));
        });
        assert!(cx.debug_bounds("agent-thread").is_some());
        assert!(cx.debug_bounds("agents-totals-0-1-0-0-4-5").is_some());

        // The action behind Cmd+Shift+A still toggles the original session
        // view, not the workspace dashboard or either other session.
        let toggle_local = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, cx| {
                window.dispatch_action(Box::new(crate::features::session::ToggleAgents), cx);
            });
        };
        toggle_local(cx);
        assert!(cx.debug_bounds("agent-thread").is_none());
        toggle_local(cx);
        assert!(cx.debug_bounds("agents-totals-0-1-0-0-4-5").is_some());
        click(cx, "agents-tab");
        assert!(cx.debug_bounds("agent-thread").is_none());
        assert!(cx.debug_bounds(selector("session", second)).is_none());
    }

    #[gpui::test]
    fn workspace_subagents_keep_cells_separate_and_move_detail_into_drawer(
        cx: &mut TestAppContext,
    ) {
        use crate::features::session::{Abort, CONTEXT, ToggleAgents};
        use gpui_kit::{KeyBinding, VisualTestContext};

        const WORKSPACE: &str = "Leasing Teams — Workspace With An Especially Long Name";
        let shortcut = if cfg!(target_os = "macos") {
            "cmd-shift-a"
        } else {
            "ctrl-shift-a"
        };
        let (_, workspace) = test_workspace(cx, vec![space_with(WORKSPACE, &[1, 2])], 0);
        let cx = &mut workspace_visual(cx, &workspace);
        cx.update(|_, cx| {
            cx.bind_keys([
                KeyBinding::new(
                    "escape",
                    crate::features::workspace::CloseOverlay,
                    Some("GentleWorkspace"),
                ),
                KeyBinding::new("escape", Abort, Some(CONTEXT)),
                KeyBinding::new(shortcut, ToggleAgents, Some(CONTEXT)),
            ]);
        });
        let pane = workspace.update_in(cx, |ws, window, cx| {
            let pane = ws.new_agent_pane(std::env::temp_dir(), None, None, false, window, cx);
            ws.spaces[0].tabs[1].state.set_built(PaneTree::Leaf(pane), pane);
            ws.panes[&pane].session.as_ref().unwrap().update(cx, |session, _| {
                session.suppress_backend_start();
                session.seed_agent_for_layout_test(serde_json::json!({
                    "id": "responsive",
                    "agent": "a-very-long-worker-name-that-must-not-overlap-its-neighbors",
                    "status": "finished",
                    "model": format!("provider/{}", "model-with-a-long-id-".repeat(6)),
                    "lastStep": "writing",
                    "turns": 500,
                    "toolCalls": 2000,
                    "thinking": "medium",
                    "usage": {"total": 97900, "cost": 0.0421, "input": 91000, "output": 6000, "cache": 1000, "reasoning": 900},
                }));
            });
            pane
        });
        let row = Box::leak(format!("workspace-agent-row-{pane}-responsive").into_boxed_str());
        let click = |cx: &mut VisualTestContext, selector| {
            let at = cx.debug_bounds(selector).expect(selector).center();
            cx.simulate_click(at, gpui_kit::Modifiers::none());
        };
        let bounds =
            |cx: &mut VisualTestContext, selector| cx.debug_bounds(selector).expect(selector);
        let workspace_label =
            Box::leak(format!("agents-row-workspace-{WORKSPACE}").into_boxed_str()) as &'static str;
        let detail_workspace =
            Box::leak(format!("agents-detail-workspace-{WORKSPACE}").into_boxed_str())
                as &'static str;
        let assert_separate = |cx: &mut VisualTestContext, parent, parts: &[&'static str]| {
            let parent_bounds = bounds(cx, parent);
            let mut seen: Vec<(&str, gpui_kit::Bounds<gpui_kit::Pixels>)> = Vec::new();
            for &part in parts {
                let b = bounds(cx, part);
                assert!(
                    parent_bounds.left() <= b.left()
                        && b.right() <= parent_bounds.right()
                        && parent_bounds.top() <= b.top()
                        && b.bottom() <= parent_bounds.bottom(),
                    "{part} {b:?} outside {parent}: {parent_bounds:?}",
                );
                for (other, a) in &seen {
                    assert!(
                        a.right() <= b.left()
                            || b.right() <= a.left()
                            || a.bottom() <= b.top()
                            || b.bottom() <= a.top(),
                        "{part} {b:?} overlaps {other} {a:?}",
                    );
                }
                seen.push((part, b));
            }
        };
        let assert_list =
            |cx: &mut VisualTestContext, row, global: bool, wide: bool, compact: bool| {
                let mut headers = vec!["agents-header-name", "agents-header-time"];
                let mut cells = vec!["agents-first-name", "agents-first-time"];
                if wide {
                    headers.push("agents-header-model");
                    cells.push("agents-first-model");
                }
                if !compact {
                    headers.extend([
                        "agents-header-status",
                        "agents-header-turns",
                        "agents-header-tools",
                    ]);
                    cells.extend([
                        "agents-first-status",
                        "agents-first-turns",
                        "agents-first-tools",
                    ]);
                }
                assert_separate(cx, "agents-table-header", &headers);
                assert_separate(cx, row, &cells);
                if global || !wide {
                    assert_separate(
                        cx,
                        "agents-first-name",
                        &["agents-first-name-text", "agents-row-metadata"],
                    );
                    let mut parts = vec!["agents-row-summary"];
                    if global {
                        assert!(bounds(cx, workspace_label).size.width > gpui_kit::px(0.));
                        parts.push(workspace_label);
                    }
                    assert_separate(cx, "agents-row-metadata", &parts);
                }
            };
        let assert_detail = |cx: &mut VisualTestContext, global| {
            let mut headings = vec!["agents-detail-name", "agents-detail-status"];
            if global {
                assert!(bounds(cx, detail_workspace).size.width > gpui_kit::px(0.));
                headings.push(detail_workspace);
            } else {
                assert!(cx.debug_bounds(detail_workspace).is_none());
            }
            assert_separate(cx, "agents-detail-heading", &headings);
            let selector = |s: String| &*Box::leak(s.into_boxed_str());
            let cards = ["Model", "Cost", "Time", "Turns", "Tools"]
                .map(|metric| selector(format!("agents-metric-card-{metric}")));
            assert_separate(cx, "agents-detail-content", &cards);
            assert!(
                bounds(cx, "agents-metric-value-Model").size.height
                    > bounds(cx, "agents-metric-label-Model").size.height * 2.
            );
            for metric in ["Model", "Cost", "Time", "Turns", "Tools"] {
                assert_separate(
                    cx,
                    selector(format!("agents-metric-card-{metric}")),
                    &[
                        selector(format!("agents-metric-label-{metric}")),
                        selector(format!("agents-metric-value-{metric}")),
                    ],
                );
            }
            let usage = ["Tokens", "Input", "Output", "Cache read", "Reasoning"];
            let usage_rows = usage.map(|field| {
                selector(format!(
                    "agents-detail-field-{}",
                    crate::shared::i18n::t(field)
                ))
            });
            assert_separate(
                cx,
                "agents-detail-usage",
                &[
                    "agents-detail-usage-heading",
                    usage_rows[0],
                    usage_rows[1],
                    usage_rows[2],
                    usage_rows[3],
                    usage_rows[4],
                ],
            );
            for field in usage.into_iter().chain(["Last step", "Id"]) {
                let field = crate::shared::i18n::t(field);
                assert_separate(
                    cx,
                    selector(format!("agents-detail-field-{field}")),
                    &[
                        selector(format!("agents-detail-label-{field}")),
                        selector(format!("agents-detail-value-{field}")),
                    ],
                );
            }
        };

        draw_workspace_row(cx, 1240.);
        click(cx, "title-workspace-subagents");
        for (width, wide, detail) in [
            (1240., true, "agents-detail-side"),
            (1030., false, "agents-detail-side"),
            (780., false, "agents-detail-drawer"),
            (420., false, "agents-detail-compact"),
        ] {
            draw_workspace_row(cx, width);
            let compact = width == 420.;
            assert_list(cx, row, true, wide, compact);
            if detail == "agents-detail-side" {
                assert!(bounds(cx, row).right() <= bounds(cx, detail).left());
            } else {
                assert!(cx.debug_bounds(detail).is_none());
                click(cx, row);
                let panel = bounds(cx, detail);
                if compact {
                    let list = bounds(cx, "agents-list");
                    assert_eq!((panel.left(), panel.right()), (list.left(), list.right()));
                } else {
                    let row_bounds = bounds(cx, row);
                    assert!(row_bounds.left() < panel.left() && panel.left() < row_bounds.right());
                }
            }
            assert_detail(cx, true);
            // A long detail scrolls inside the body; it never runs into the footer.
            assert!(bounds(cx, detail).bottom() <= bounds(cx, "agents-list").bottom());
            if detail != "agents-detail-side" {
                if compact {
                    cx.simulate_keystrokes("escape");
                } else {
                    click(cx, "agents-detail-close");
                }
                assert!(cx.debug_bounds(detail).is_none());
                assert!(cx.debug_bounds(row).is_some());
            }
        }

        // The workspace action still opens the owning session. Then open
        // the session modal itself with its shortcut, rather than its footer.
        click(cx, "workspace-agent-transcript");
        cx.simulate_keystrokes("escape");
        cx.simulate_keystrokes(shortcut);
        click(cx, "agents-tab");
        let row = "agent-row-responsive";
        for (width, wide, detail) in [
            (1240., true, "agents-detail-side"),
            (1030., false, "agents-detail-side"),
            (780., false, "agents-detail-drawer"),
            (420., false, "agents-detail-compact"),
        ] {
            draw_workspace_row(cx, width);
            assert_eq!(cx.debug_bounds("agents-first-model").is_some(), wide);
            assert_list(cx, row, false, wide, width == 420.);
            if detail != "agents-detail-side" {
                assert!(cx.debug_bounds(detail).is_none());
                click(cx, row);
            }
            assert!(cx.debug_bounds(detail).is_some());
            assert_detail(cx, false);
            assert!(bounds(cx, detail).bottom() <= bounds(cx, "agents-list").bottom());
            assert!(cx.debug_bounds(workspace_label).is_none());
            if detail != "agents-detail-side" {
                cx.simulate_keystrokes("escape");
                assert!(cx.debug_bounds(detail).is_none());
                assert!(cx.debug_bounds(row).is_some());
            }
        }
    }

    /// Choosing a placement from the title bar's primary menu must keep the
    /// shown workspace and its active tab untouched.
    #[gpui::test]
    fn primary_menu_placement_keeps_the_workspace_selection(cx: &mut TestAppContext) {
        with_workspace(
            cx,
            vec![space_with("A", &[1, 2]), space_with("B", &[3])],
            1,
            |ws, _, cx| {
                ws.tab_layout = TabLayout::Horizontal;
                ws.space_mut().active = 1;
                let focused = ws.focused_pane();
                assert_eq!(ws.current, 1);
                assert_eq!(ws.space().active, 1);

                ws.set_tab_layout(TabLayout::Vertical, cx);

                assert_eq!(ws.tab_layout, TabLayout::Vertical);
                assert_eq!(ws.current, 1, "placement keeps the shown workspace");
                assert_eq!(ws.space().active, 1, "placement keeps the active tab");
                assert_eq!(
                    ws.focused_pane(),
                    focused,
                    "placement keeps the focused pane"
                );
            },
        );
    }

    fn sorted(ids: Vec<usize>) -> Vec<usize> {
        let mut ids = ids;
        ids.sort_unstable();
        ids
    }

    /// Deleting a workspace below the shown one, then dragging a workspace,
    /// leaves the selection and the shown workspace pointing at the same
    /// workspaces (it used to index out of range).
    #[gpui::test]
    fn deleting_then_moving_workspaces_keeps_the_selection_consistent(cx: &mut TestAppContext) {
        let spaces = vec![
            space_with("A", &[1, 2]),
            space_with("B", &[3, 4]),
            space_with("C", &[5, 6, 7]),
        ];
        with_workspace(cx, spaces, 2, |ws, window, cx| {
            ws.tab_selection = Some(selection(2, 5, &[5, 6]));
            ws.delete_workspace(0, window, cx);
            assert_eq!(ws.current, 1);
            assert_eq!(ws.space().name, "C");
            let sel = ws.tab_selection.as_ref().expect("selection kept");
            assert_eq!(sel.space, 1);
            assert_eq!(sorted(ws.selected_tab_ids(1)), [5, 6]);

            ws.move_workspace(0, 1, window, cx);
            assert_eq!(ws.spaces[0].name, "C");
            assert_eq!(ws.current, 0);
            assert_eq!(ws.tab_selection.as_ref().unwrap().space, 0);
            assert_eq!(sorted(ws.selected_tab_ids(0)), [5, 6]);
        });
    }

    /// An ordinary click keeps the clicked tab as the anchor, so a later
    /// Shift-click selects the range from it.
    #[gpui::test]
    fn shift_click_after_an_ordinary_click_selects_the_range(cx: &mut TestAppContext) {
        with_workspace(
            cx,
            vec![space_with("A", &[1, 2, 3, 4])],
            0,
            |ws, window, cx| {
                ws.apply_tab_click(1, false, false, None, window, cx);
                assert_eq!(ws.space().active, 1);
                assert!(ws.selected_tab_ids(0).is_empty());
                ws.apply_tab_click(3, false, true, None, window, cx);
                assert_eq!(sorted(ws.selected_tab_ids(0)), [2, 3, 4]);
                // The range follows only the tabs shown by a filter.
                ws.apply_tab_click(0, false, false, None, window, cx);
                ws.apply_tab_click(3, false, true, Some(&[1, 4]), window, cx);
                assert_eq!(sorted(ws.selected_tab_ids(0)), [1, 4]);
            },
        );
    }

    /// A batch close is remembered so reopening restores the lowest index
    /// first.
    #[gpui::test]
    fn a_multi_close_reopens_the_lowest_index_first(cx: &mut TestAppContext) {
        with_workspace(
            cx,
            vec![space_with("A", &[1, 2, 3, 4])],
            0,
            |ws, _window, cx| {
                ws.remember_closes(0, &[(0, false), (2, false)], cx);
                let indices: Vec<usize> = ws.closed.iter().map(|c| c.index).collect();
                // The last one pushed is the first one reopened.
                assert_eq!(indices, [2, 0]);
            },
        );
    }

    #[gpui::test]
    fn clicking_the_plan_limits_chip_opens_usage_directly(cx: &mut TestAppContext) {
        use pi_rpc::{Incoming, UiMethod, UiRequest};

        let (_, workspace) = test_workspace(cx, vec![space_with("A", &[])], 0);
        let cx = &mut workspace_visual(cx, &workspace);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        workspace.update_in(cx, |ws, window, cx| {
            let (pane, session) = deferred_agent(ws, window, cx);
            ws.push_pane_tab(pane, window, cx);
            session.update(cx, |session, cx| {
                session.receive_for_test(
                    vec![Incoming::Ui(UiRequest {
                        id: "plan-limits-test".into(),
                        timeout: None,
                        method: UiMethod::Notify {
                            message: "Claude rate limit warning: 85% used (five_hour)".into(),
                            notify_type: Some("warning".into()),
                        },
                    })],
                    window,
                    cx,
                );
            });
        });

        // A narrow composer hides the legacy limit chips, so the gauge shows.
        draw_workspace_row(cx, 320.);
        cx.run_until_parked();
        // A second draw once the pane's width is measured.
        draw_workspace_row(cx, 320.);
        let gauge = cx
            .debug_bounds("plan-limits-chip")
            .expect("the narrow composer shows the gauge");
        cx.simulate_click(gauge.center(), gpui_kit::Modifiers::none());
        cx.run_until_parked();

        // The click opens Usage & stats, with no plan-limits card in between.
        assert!(workspace.read_with(cx, |ws, _| {
            matches!(ws.overlay.as_ref(), Some((Overlay::Usage(_), _)))
        }));
        assert!(cx.debug_bounds("plan-see-all").is_none());
    }
}
