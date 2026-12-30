//! Pane creation, preview placement, focus, splits, closing and swapping.

use std::collections::HashSet;

use gentle_core::i18n::fill;

use super::*;
use crate::features::sessions::discovery::same_file;
use crate::shared::i18n::t;

/// What closing some panes loses or stops, as their titles.
#[derive(Default)]
pub(super) struct Closing {
    /// Files and scripts with edits not yet saved.
    pub(super) unsaved: Vec<SharedString>,
    /// Agents working or waiting for an answer.
    pub(super) busy: Vec<SharedString>,
    /// Database panes with a script running.
    pub(super) queries: Vec<SharedString>,
    /// Database panes with a transaction open.
    pub(super) transactions: Vec<SharedString>,
}

impl Closing {
    pub(super) fn is_empty(&self) -> bool {
        self.unsaved.is_empty()
            && self.busy.is_empty()
            && self.queries.is_empty()
            && self.transactions.is_empty()
    }
}

impl Workspace {
    /// The browser and Office occupy whole tabs, whether already there or incoming.
    fn allows_tiling(kinds: impl IntoIterator<Item = PaneKind>) -> bool {
        !kinds
            .into_iter()
            .any(|kind| matches!(kind, PaneKind::Browser | PaneKind::Office))
    }

    pub(super) fn can_tile_current(&self, incoming: Option<PaneKind>) -> bool {
        let leaves = self.tab().into_iter().flat_map(Tab::leaves);
        Self::allows_tiling(leaves.filter_map(|id| self.pane_kind(id)).chain(incoming))
    }

    pub(super) fn pane_kind(&self, id: PaneId) -> Option<PaneKind> {
        self.panes.get(&id).map(|pane| pane.item.kind)
    }

    pub(super) fn can_drop_pane(&self, moving: PaneId, target: PaneId) -> bool {
        moving != target
            && Self::allows_tiling(self.pane_kind(target))
            && self.can_tile_current(self.pane_kind(moving))
    }

    /// Repair a mixed saved layout without losing any panes. Keep the focused
    /// group in the original tab; put other groups next to it, with the same pin.
    pub(super) fn normalize_browser_tab(&mut self, space: usize, index: usize) {
        let tab = &self.spaces[space].tabs[index];
        let Some(tree) = tab.built_tree() else { return };
        let tiled = |id| Self::allows_tiling(self.pane_kind(id));
        let leaves = tree.leaves();
        if leaves.len() == 1
            || Self::allows_tiling(leaves.iter().filter_map(|id| self.pane_kind(*id)))
        {
            return;
        }
        let mut groups: Vec<_> = leaves
            .into_iter()
            .filter(|id| !tiled(*id))
            .map(PaneTree::Leaf)
            .collect();
        groups.extend(tree.filter_map(&mut |id| tiled(*id).then_some(*id)));
        let focused = tab.focused().unwrap_or_default();
        let group = groups
            .iter()
            .position(|tree| tree.contains(&focused))
            .unwrap_or(0);
        let original = groups.remove(group);
        let focused = if original.contains(&focused) {
            focused
        } else {
            original.leaves()[0]
        };
        let pinned = tab.pinned;
        let extra: Vec<_> = groups
            .into_iter()
            .map(|tree| Tab {
                id: self.alloc_id(),
                pinned,
                state: TabState::Built {
                    focused: tree.leaves()[0],
                    tree,
                },
            })
            .collect();
        let space = &mut self.spaces[space];
        space.tabs[index].state.set_built(original, focused);
        if space.active > index {
            space.active += extra.len();
        }
        space.tabs.splice(index + 1..index + 1, extra);
    }

    /// Puts a freshly built file, diff or history pane in the current tab: it
    /// replaces the tab's existing pane of the same kind, else splits the
    /// largest pane along its long side, else (no room for two panes) gets
    /// its own tab.
    pub(super) fn place_preview(
        &mut self,
        new: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab().filter(|t| t.is_built()) else {
            self.push_pane_tab(new, window, cx);
            return;
        };
        let kind = self.pane_kind(new);
        if !self.can_tile_current(kind) {
            self.push_pane_tab(new, window, cx);
            return;
        }
        let tree = tab.built_tree().unwrap();
        let preview = tree.leaves().into_iter().find(|id| {
            *id != new
                && self
                    .panes
                    .get(id)
                    .is_some_and(|p| Some(p.item.kind) == kind)
        });
        if let Some(old) = preview
            && let Some(pane) = self.panes.remove(&new)
        {
            self.panes.insert(old, pane);
            self.focus_pane(old, window, cx);
            self.schedule_save(cx);
            return;
        }
        let largest = self
            .pane_sizes(window, cx)
            .into_iter()
            .max_by(|a, b| (a.1 * a.2).total_cmp(&(b.1 * b.2)));
        let Some((target, w, h)) = largest else {
            self.push_pane_tab(new, window, cx);
            return;
        };
        let axis = if w >= h * 1.2 {
            SplitAxis::Horizontal
        } else {
            SplitAxis::Vertical
        };
        if !fits_split(axis, w, h) {
            self.push_pane_tab(new, window, cx);
            return;
        }
        if let Some(tree) = self.tab_mut().and_then(|t| t.built_tree_mut()) {
            tree.split(&target, new, axis);
        }
        self.focus_pane(new, window, cx);
        self.schedule_save(cx);
    }

    pub fn focus_worktree_agent(
        &mut self,
        (id, cwd): &(usize, PathBuf),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(space) = self.current_space() else {
            return false;
        };
        let Some(index) = space.tabs.iter().position(|tab| tab.id == *id) else {
            return false;
        };
        let tab = &self.space().tabs[index];
        if let Some(saved) = tab.state.unbuilt() {
            let Some(leaf) = saved.layout.leaves().iter().position(|pane| {
                pane.kind == PaneKind::Agent && self.normalized_agent_cwd(&pane.cwd) == cwd
            }) else {
                return false;
            };
            if let TabState::Unbuilt(saved) = &mut self.space_mut().tabs[index].state {
                saved.focused = leaf;
            }
            self.activate(index, window, cx);
            return true;
        }
        let Some(pane) = tab.leaves().into_iter().find(|id| {
            self.panes.get(id).is_some_and(|pane| {
                pane.session.is_some() && self.normalized_agent_cwd(&pane.cwd) == cwd
            })
        }) else {
            return false;
        };
        self.reveal_pane(pane, window, cx);
        true
    }

    /// Opens an already built pane as a new tab.
    pub(super) fn push_pane_tab(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.append_pane_tab(self.current, pane);
        self.activate(index, window, cx);
    }

    pub(super) fn append_pane_tab(&mut self, space: usize, pane: PaneId) -> usize {
        let id = self.alloc_id();
        let tabs = &mut self.spaces[space].tabs;
        tabs.push(Tab {
            id,
            pinned: false,
            state: TabState::Built {
                tree: PaneTree::Leaf(pane),
                focused: pane,
            },
        });
        tabs.len() - 1
    }

    /// Approximate on-screen size of each pane in the current tab.
    pub(super) fn pane_sizes(&self, window: &Window, cx: &App) -> Vec<(PaneId, f32, f32)> {
        let viewport = window.viewport_size();
        let rem = |n: f32| f32::from(rems(n / 16.).to_pixels(window.rem_size()));
        // Match the painted workspace row, including the two dock slides.
        let scale = f32::from(window.rem_size()) / 16.;
        let window_px = f32::from(viewport.width) / scale;
        let fraction = self.files_sidebar_fraction(std::time::Instant::now());
        let layout = self.sidebar_layout(window_px, scale, fraction, cx);
        let devices_fraction = self.devices.read(cx).slide_progress();
        let w = rem(layout.chat_width
            + (layout.right_dock.width + layout.right_dock.gap) * (1. - fraction)
            + layout.devices.width * (1. - devices_fraction));
        let h = f32::from(viewport.height) - rem(super::render::TITLE_BAR_HEIGHT + 6.);
        let mut out = Vec::new();
        if let Some(tree) = self.tab().and_then(|t| t.built_tree()) {
            leaf_sizes(tree, w, h, &mut out);
        }
        out
    }

    // ── Workspaces ──────────────────────────────────────────────────────────

    pub(super) fn pane_cwd(&self, pane: &Pane, cx: &App) -> PathBuf {
        match &pane.session {
            Some(session) => session.read(cx).cwd().clone(),
            None => pane.cwd.clone(),
        }
    }

    /// An agent pane; its backend starts now with `start_now` (the pane is in
    /// the tab being shown), else the first time its tab is shown.
    pub(super) fn new_agent_pane(
        &mut self,
        cwd: PathBuf,
        prompt: Option<String>,
        resume: Option<PathBuf>,
        start_now: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneId {
        self.resolve_agent_worktree(&cwd, cx);
        let session = cx.new(|cx| SessionView::new(cwd.clone(), prompt, window, cx, start_now));
        if let Some(path) = resume.clone() {
            session.update(cx, |s, cx| s.resume_when_ready(path, cx));
        }
        self.insert_agent_pane(session, cwd, resume, window, cx)
    }

    fn mirror_agent_pane(
        &mut self,
        session: Entity<SessionView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneId {
        let view = session.read(cx);
        let (cwd, file) = (view.cwd().clone(), view.session_file());
        self.insert_agent_pane(session, cwd, file, window, cx)
    }

    fn insert_agent_pane(
        &mut self,
        session: Entity<SessionView>,
        cwd: PathBuf,
        session_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneId {
        let id = self.alloc_id();
        let view = session.read(cx);
        let conversation = view.conversation();
        let focus = view.composer().read(cx).focus_handle(cx);
        let title = {
            let session = session.clone();
            Rc::new(move |cx: &App| SharedString::from(session.read(cx).title()))
        };
        let subscriptions = vec![cx.subscribe_in(
            &session,
            window,
            move |this, session, event: &SessionEvent, window, cx| {
                this.on_session_event(id, session, event, window, cx)
            },
        )];
        let mut pane = Pane {
            item: PaneItem {
                kind: PaneKind::Agent,
                view: session.clone().into(),
                focus,
                title,
                unsaved: None,
            },
            session: Some(session),
            cwd,
            path: None,
            session_file,
            conversation,
            unseen_completion: None,
            title: SharedString::default(),
            running: false,
            needs_you: false,
            background: Background::default(),
            _subscriptions: subscriptions,
        };
        pane.sync_chrome(cx);
        self.panes.insert(id, pane);
        id
    }

    fn subscribe_floating_agent(
        &mut self,
        id: PaneId,
        session: &Entity<SessionView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subscription =
            cx.subscribe_in(session, window, move |this, session, event, window, cx| {
                // A screen can hold a conversation after End. Its events must
                // not affect the browser pane's next conversation.
                if let Some(browser) = this.browser_view(id)
                    && browser.read(cx).agent_session().as_ref() != Some(session)
                {
                    return;
                }
                this.on_session_event(id, session, event, window, cx);
            });
        if let Some(pane) = self.panes.get_mut(&id) {
            pane._subscriptions.push(subscription);
        }
    }

    pub(super) fn session_peers(
        &self,
        session: &Entity<SessionView>,
    ) -> impl Iterator<Item = PaneId> {
        self.panes
            .iter()
            .filter_map(move |(&id, pane)| (pane.session.as_ref() == Some(session)).then_some(id))
    }

    /// What an agent asks of the window: pane `id` shows it (its own pane, or
    /// the canvas or browser it floats in).
    pub(super) fn on_session_event(
        &mut self,
        id: PaneId,
        session: &Entity<SessionView>,
        event: &SessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.panes.get(&id) else {
            return;
        };
        let own_session = pane.session.as_ref() == Some(session);
        let peers = if own_session {
            let peers: Vec<_> = self.session_peers(session).collect();
            // Every pane subscribes; the oldest surviving one handles the event.
            if peers.iter().min() != Some(&id) {
                return;
            }
            peers
        } else {
            vec![id]
        };
        let focused_peer = || {
            self.focused_pane()
                .filter(|pane| peers.contains(pane))
                .unwrap_or(id)
        };
        match event {
            // Tab titles, running dots and the saved conversation follow
            // each session; its other changes don't touch the chrome.
            SessionEvent::ChromeChanged => {
                let view = session.read(cx);
                let (file, conversation, cwd) =
                    (view.session_file(), view.conversation(), view.cwd().clone());
                let (mut changed, mut file_changed, mut cwd_changed) = (false, false, false);
                for peer in &peers {
                    let pane = self.panes.get_mut(peer).unwrap();
                    let previous_completion = pane.unseen_completion;
                    if own_session {
                        // An alert may already have marked the new conversation.
                        pane.unseen_completion =
                            previous_completion.filter(|&generation| generation == conversation);
                    }
                    changed |= pane.sync_chrome(cx)
                        || pane.conversation != conversation
                        || pane.cwd != cwd
                        || pane.unseen_completion != previous_completion;
                    file_changed |= pane.session_file != file;
                    cwd_changed |= pane.cwd != cwd;
                    pane.conversation = conversation;
                    pane.session_file.clone_from(&file);
                    pane.cwd.clone_from(&cwd);
                }
                if cwd_changed {
                    self.resolve_agent_worktree(&cwd, cx);
                }
                if file_changed || cwd_changed {
                    self.schedule_save(cx);
                }
                // An agent that just started may have the docs skill.
                if let Some((Overlay::Docs(view), _)) = &self.overlay {
                    let (view, dir) = (view.clone(), self.docs_skill_dir(cx));
                    view.update(cx, |view, cx| view.set_skill_dir(dir, cx));
                }
                if changed {
                    // An open switcher lists every workspace's activity.
                    if let Some((Overlay::Palette(view), _)) = &self.overlay {
                        let (view, rows) = (view.clone(), self.workspace_rows());
                        view.update(cx, |view, cx| view.set_workspaces(rows, cx));
                    }
                    cx.notify();
                }
            }
            SessionEvent::OpenProviders => self.open_providers(window, cx),
            SessionEvent::OpenCodexAccounts(feed) => {
                self.open_codex_accounts(id, session, feed.clone(), window, cx);
            }
            // A double Ctrl+C closes the shown peer as ⌘W does.
            SessionEvent::CloseRequested if peers.len() > 1 => {
                let pane = focused_peer();
                let workspace = cx.entity().downgrade();
                // Leave event ownership intact until all subscribers have run.
                window.defer(cx, move |window, cx| {
                    let _ = workspace.update(cx, |this, cx| this.close_pane(pane, window, cx));
                });
            }
            SessionEvent::CloseRequested => self.close_pane(id, window, cx),
            SessionEvent::NewInWorkspace => {
                let root = self
                    .pane_location(focused_peer())
                    .map(|(space, _)| &self.spaces[space])
                    .unwrap_or_else(|| self.space())
                    .root
                    .clone();
                session.update(cx, |session, cx| session.change_cwd(root, window, cx));
                self.schedule_save(cx);
            }
            SessionEvent::OpenScreen(screen) => {
                self.open_screen(*screen, Some(session.clone()), window, cx)
            }
            SessionEvent::Effort(level) => {
                if let Some(level) = crate::shared::surge::Level::of(level) {
                    self.play_surge(level, cx)
                }
            }
            SessionEvent::DesignCanvas(canvas) => {
                self.show_design_canvas(canvas.clone(), id, window, cx)
            }
            SessionEvent::Device(intent) => {
                // A device an agent starts itself still shows in the app.
                if crate::features::devices::hub(cx).read(cx).prefs().enabled {
                    let intent = intent.clone();
                    self.devices
                        .update(cx, |panel, cx| panel.follow(intent, cx));
                }
            }
            SessionEvent::DeviceCommand(command) => {
                let command = command.clone();
                self.devices
                    .update(cx, |panel, cx| panel.activity(command, cx));
            }
            SessionEvent::OpenWeb(url) => self.open_web(url.clone(), Some(id), true, window, cx),
            SessionEvent::OpenFile { path, line } => {
                self.open_file_at(path.clone(), *line, window, cx)
            }
            SessionEvent::AgentWeb(url) => {
                self.open_agent_page(url.clone(), Some(id), true, window, cx)
            }
            SessionEvent::Notice { level, message } => {
                let source = self.pane_title(id);
                let origin = notices::Origin {
                    pane: id,
                    conversation: session.read(cx).conversation(),
                };
                let (level, message) = (*level, message.clone());
                self.notices.update(cx, |store, cx| {
                    let now = std::time::Instant::now();
                    store.push(level, message, source, Some(origin), now);
                    cx.notify();
                });
                cx.notify();
            }
            SessionEvent::Alert(alert) => {
                let source = self.pane_title(id);
                let origin = notices::Origin {
                    pane: id,
                    conversation: session.read(cx).conversation(),
                };
                if own_session
                    && *alert == gentle_core::notifications::Alert::TurnEnded
                    && !self
                        .viewed_pane(window)
                        .is_some_and(|pane| peers.contains(&pane))
                {
                    for peer in &peers {
                        self.panes.get_mut(peer).unwrap().unseen_completion =
                            Some(origin.conversation);
                    }
                }
                let level = match alert {
                    gentle_core::notifications::Alert::ContextHigh => {
                        gentle_core::transcript::NoticeLevel::Warning
                    }
                    _ => gentle_core::transcript::NoticeLevel::Info,
                };
                let message = crate::shared::i18n::t(alert.label()).to_string();
                self.notices.update(cx, |store, cx| {
                    let now = std::time::Instant::now();
                    store.alert(level, message, source, Some(origin), now);
                    cx.notify();
                });
                cx.notify();
            }
        }
    }

    /// A terminal or history (`target` = folder), file (`target` = file) or
    /// canvas (`target` = its file, or a folder for a new one) pane from the
    /// registered factory; a notice when there is none.
    pub(super) fn new_factory_pane(
        &mut self,
        kind: PaneKind,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PaneId> {
        let root = self.root()?.to_path_buf();
        self.new_factory_pane_at(kind, target, &root, window, cx)
    }

    fn new_factory_pane_at(
        &mut self,
        kind: PaneKind,
        target: PathBuf,
        root: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PaneId> {
        let factories = PaneFactories::get(cx);
        let factory = match kind {
            PaneKind::Terminal => factories.terminal,
            PaneKind::File => factories.file,
            PaneKind::History => factories.history,
            PaneKind::Canvas => factories.canvas,
            PaneKind::Browser => factories.browser,
            PaneKind::Database => factories.database,
            PaneKind::Office => factories.office,
            PaneKind::Agent => None,
        };
        let Some(factory) = factory else {
            window.push_notification(
                Notification::info(
                    crate::shared::i18n::t("{kind} panes are not available in this build.")
                        .replace(
                            "{kind}",
                            crate::shared::i18n::t(match kind {
                                PaneKind::File => "File",
                                PaneKind::History => "Git",
                                PaneKind::Canvas => "Canvas",
                                PaneKind::Office => "Osdy Office",
                                PaneKind::Browser => "Browser",
                                PaneKind::Database => "Database",
                                _ => "Terminal",
                            }),
                        ),
                ),
                cx,
            );
            return None;
        };
        // A canvas started from a folder gets a new file; the folder stays
        // its cwd, so splitting from it opens the next one there too.
        let (canvas_cwd, target) = match kind {
            PaneKind::Canvas if target.extension().is_none_or(|e| e != "json") => {
                (Some(target), crate::features::canvas::new_canvas_path())
            }
            _ => (None, target),
        };
        let item = factory(
            if kind == PaneKind::Browser {
                root.to_path_buf()
            } else {
                target.clone()
            },
            window,
            cx,
        );
        let (cwd, path) = match kind {
            PaneKind::File => (
                target
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| root.to_path_buf()),
                Some(target),
            ),
            PaneKind::Canvas => (
                canvas_cwd.unwrap_or_else(|| root.to_path_buf()),
                Some(target),
            ),
            _ => (target, None),
        };
        Some(self.insert_factory_pane(item, cwd, path, window, cx))
    }

    fn insert_factory_pane(
        &mut self,
        item: PaneItem,
        cwd: PathBuf,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneId {
        let kind = item.kind;
        let id = self.alloc_id();
        // A terminal whose shell exits (`exit`, Ctrl-D) closes its pane; a
        // double Ctrl+C at its idle prompt closes it as ⌘W does.
        let subscriptions = item
            .view
            .clone()
            .downcast::<crate::features::terminal::TerminalView>()
            .ok()
            .map(|terminal| {
                cx.subscribe_in(
                    &terminal,
                    window,
                    move |this, _, event: &crate::features::terminal::TerminalEvent, window, cx| {
                        use crate::features::terminal::TerminalEvent;
                        match event {
                            TerminalEvent::Exited => this.close_pane_now(id, window, cx),
                            TerminalEvent::CloseRequested => this.close_pane(id, window, cx),
                            TerminalEvent::TitleChanged => {}
                        }
                    },
                )
            })
            .into_iter()
            .collect();
        let mut pane = Pane {
            item,
            session: None,
            cwd,
            path,
            session_file: None,
            conversation: 0,
            unseen_completion: None,
            title: SharedString::default(),
            running: false,
            needs_you: false,
            background: Background::default(),
            _subscriptions: subscriptions,
        };
        pane.sync_chrome(cx);
        if kind == PaneKind::Canvas
            && let Ok(canvas) = pane.item.view.clone().downcast::<CanvasView>()
        {
            canvas.update(cx, |canvas, _| canvas.set_cwd(pane.cwd.clone()));
            pane._subscriptions.push(cx.subscribe_in(
                &canvas,
                window,
                move |this, _, event: &CanvasEvent, window, cx| match event {
                    CanvasEvent::AgentStarted(session) => {
                        this.subscribe_floating_agent(id, session, window, cx);
                    }
                    CanvasEvent::Notice(Ok(text)) => {
                        window.push_notification(Notification::success(text.clone()), cx)
                    }
                    CanvasEvent::Notice(Err(error)) => {
                        window.push_notification(Notification::warning(error.clone()), cx)
                    }
                },
            ));
        }
        if let Ok(browser) = pane.item.view.clone().downcast::<BrowserView>() {
            browser.update(cx, |view, _| view.bind_pane(id, pane.cwd.clone()));
            pane._subscriptions.push(cx.subscribe_in(
                &browser,
                window,
                move |this, _, event: &BrowserTabChanged, window, cx| match event {
                    BrowserTabChanged::EditManual => this.open_manual_editor(id, window, cx),
                    BrowserTabChanged::EditManualStep(step) => {
                        this.open_manual_step(id, step, window, cx)
                    }
                    BrowserTabChanged::Page => {
                        this.refresh_titles(cx);
                        this.schedule_save(cx);
                    }
                    BrowserTabChanged::AgentStarted(session) => {
                        this.subscribe_floating_agent(id, session, window, cx);
                    }
                    BrowserTabChanged::AgentEnded => {
                        if let Some(pane) = this.panes.get_mut(&id) {
                            pane.session_file = None;
                            // Its tab stops showing the agent working.
                            if pane.sync_chrome(cx) {
                                cx.notify();
                            }
                        }
                        this.schedule_save(cx);
                    }
                },
            ));
        }
        if let Ok(database) = pane.item.view.clone().downcast::<DatabaseView>() {
            pane._subscriptions.push(cx.subscribe(
                &database,
                |this, _, event: &DatabaseEvent, cx| match event {
                    DatabaseEvent::Changed => {
                        this.refresh_titles(cx);
                        this.schedule_save(cx);
                    }
                },
            ));
        }
        self.panes.insert(id, pane);
        id
    }

    pub(super) fn database_view(&self, id: PaneId) -> Option<Entity<DatabaseView>> {
        self.panes.get(&id)?.item.view.clone().downcast().ok()
    }

    pub(super) fn terminal_view(&self, id: PaneId) -> Option<Entity<TerminalView>> {
        self.panes.get(&id)?.item.view.clone().downcast().ok()
    }

    pub(super) fn browser_view(&self, id: PaneId) -> Option<Entity<BrowserView>> {
        self.panes.get(&id)?.item.view.clone().downcast().ok()
    }

    /// The canvas pane `id` shows, if it is one.
    pub(super) fn canvas_view(&self, id: PaneId) -> Option<Entity<CanvasView>> {
        self.panes.get(&id)?.item.view.clone().downcast().ok()
    }

    /// A pane for an already built file view of `path`.
    pub(super) fn file_pane(&mut self, item: PaneItem, path: PathBuf, cx: &App) -> PaneId {
        let id = self.alloc_id();
        let cwd = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.space().root.clone());
        let mut pane = Pane {
            item,
            session: None,
            cwd,
            path: Some(path),
            session_file: None,
            conversation: 0,
            unseen_completion: None,
            title: SharedString::default(),
            running: false,
            needs_you: false,
            background: Background::default(),
            _subscriptions: Vec::new(),
        };
        pane.sync_chrome(cx);
        self.panes.insert(id, pane);
        id
    }

    pub(super) fn new_pane(
        &mut self,
        kind: PaneKind,
        target: PathBuf,
        prompt: Option<String>,
        resume: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PaneId> {
        self.current_space()?;
        match kind {
            // Register the pane before starting its backend. Activation
            // starts shown agents after the new tab has been inserted.
            PaneKind::Agent => Some(self.new_agent_pane(target, prompt, resume, false, window, cx)),
            PaneKind::Terminal
            | PaneKind::File
            | PaneKind::History
            | PaneKind::Canvas
            | PaneKind::Office
            | PaneKind::Browser
            | PaneKind::Database => self.new_factory_pane(kind, target, window, cx),
        }
    }

    /// Pane `saved` of workspace `space`, in the folder it was saved in.
    /// When that folder is gone, an agent keeps it and says so (see
    /// `BackendStatus::FolderMissing`): its conversation never resumes
    /// elsewhere. A terminal, Git or Office pane, which holds nothing to
    /// lose, opens in the workspace's folder and says so, still saved with
    /// its own.
    pub(super) fn restore_pane_in_space(
        &mut self,
        space: usize,
        saved: &SavedPane,
        mut tab_panes: impl Iterator<Item = PaneId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PaneId> {
        let root = self.spaces[space].root.clone();
        let opened_in = |cx: &mut Context<Self>, window: &mut Window| {
            if saved.cwd.is_dir() {
                return saved.cwd.clone();
            }
            let instead = if root.is_dir() {
                root.clone()
            } else {
                crate::cli::default_cwd()
            };
            window.push_notification(
                Notification::warning(fill(
                    t("Folder not found: {path}. The {pane} opened in {fallback} instead."),
                    &[
                        ("path", &saved.cwd.to_string_lossy()),
                        (
                            "pane",
                            t(match saved.kind {
                                PaneKind::History => "Git pane",
                                PaneKind::Office => "Osdy Office pane",
                                _ => "terminal",
                            }),
                        ),
                        ("fallback", &instead.to_string_lossy()),
                    ],
                )),
                cx,
            );
            instead
        };
        let id = match saved.kind {
            PaneKind::Agent => {
                if let Some(path) = &saved.session {
                    let matches = |session: &Entity<SessionView>| {
                        session
                            .read(cx)
                            .session_file()
                            .is_some_and(|file| same_file(&file, path))
                    };
                    if tab_panes.any(|id| {
                        self.panes
                            .get(&id)
                            .and_then(|pane| pane.session.as_ref())
                            .is_some_and(matches)
                    }) {
                        // One SessionView cannot render twice in a tab.
                        return None;
                    }
                    if let Some(session) = self
                        .panes
                        .values()
                        .filter_map(|pane| pane.session.as_ref())
                        .find(|session| matches(session))
                        .cloned()
                    {
                        return Some(self.mirror_agent_pane(session, window, cx));
                    }
                }
                let resume = saved.session.clone().filter(|p| p.exists());
                // Started once its tab is shown (see `start_shown`).
                return Some(self.new_agent_pane(
                    saved.cwd.clone(),
                    None,
                    resume,
                    false,
                    window,
                    cx,
                ));
            }
            PaneKind::Terminal => {
                PaneFactories::get(cx).terminal.as_ref()?;
                let cwd = opened_in(cx, window);
                self.new_factory_pane_at(PaneKind::Terminal, cwd, &root, window, cx)?
            }
            PaneKind::File => {
                let path = saved.path.clone().filter(|p| p.is_file())?;
                PaneFactories::get(cx).file.as_ref()?;
                return self.new_factory_pane_at(PaneKind::File, path, &root, window, cx);
            }
            PaneKind::Office => {
                PaneFactories::get(cx).office.as_ref()?;
                if self
                    .panes
                    .values()
                    .any(|pane| pane.item.kind == PaneKind::Office)
                {
                    return None;
                }
                let cwd = opened_in(cx, window);
                self.new_factory_pane_at(PaneKind::Office, cwd, &root, window, cx)?
            }
            PaneKind::Browser => {
                PaneFactories::get(cx).browser.as_ref()?;
                // Its agent works in the folder it had and picks up its
                // conversation there (or says its folder is gone), as a
                // canvas's does.
                let id = self.new_factory_pane_at(
                    PaneKind::Browser,
                    saved.cwd.clone(),
                    &root,
                    window,
                    cx,
                )?;
                let resume = saved.session.clone().filter(|p| p.exists());
                if let Some(pane) = self.panes.get_mut(&id) {
                    pane.session_file = resume.clone();
                }
                if let Some(browser) = self.browser_view(id) {
                    browser.update(cx, |view, cx| {
                        if let Some(saved) = &saved.browser {
                            view.restore(saved, cx);
                        }
                        if let Some(resume) = resume {
                            view.resume_agent(resume);
                        }
                    });
                }
                id
            }
            PaneKind::Database => {
                PaneFactories::get(cx).database.as_ref()?;
                // Its folder only starts the file dialogs: a missing one costs
                // nothing.
                let cwd = saved.cwd.clone();
                let id = self.new_factory_pane_at(PaneKind::Database, cwd, &root, window, cx)?;
                if let (Some(view), Some(saved)) = (self.database_view(id), &saved.database) {
                    view.update(cx, |view, cx| view.restore(saved, window, cx));
                }
                id
            }
            PaneKind::History => {
                PaneFactories::get(cx).history.as_ref()?;
                let cwd = opened_in(cx, window);
                self.new_factory_pane_at(PaneKind::History, cwd, &root, window, cx)?
            }
            PaneKind::Canvas => {
                let path = saved.path.clone()?;
                PaneFactories::get(cx).canvas.as_ref()?;
                let id = self.new_factory_pane_at(PaneKind::Canvas, path, &root, window, cx)?;
                // Its agent works in the folder it had and picks up its
                // conversation the next time it opens (or says its folder
                // is gone, as an agent tab does).
                let resume = saved.session.clone().filter(|p| p.exists());
                if let Some(pane) = self.panes.get_mut(&id) {
                    pane.cwd = saved.cwd.clone();
                    pane.session_file = resume.clone();
                }
                if let Some(canvas) = self.canvas_view(id) {
                    canvas.update(cx, |canvas, _| {
                        canvas.set_cwd(saved.cwd.clone());
                        if let Some(resume) = resume {
                            canvas.resume_agent(resume);
                        }
                    });
                }
                return Some(id);
            }
        };
        // Saved with its own folder, wherever it opened.
        if let Some(pane) = self.panes.get_mut(&id) {
            pane.cwd = saved.cwd.clone();
        }
        Some(id)
    }

    pub(super) fn open_tab(
        &mut self,
        kind: PaneKind,
        target: PathBuf,
        prompt: Option<String>,
        resume: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.new_pane(kind, target, prompt, resume, window, cx) else {
            return;
        };
        self.push_pane_tab(pane, window, cx);
    }

    /// Build tab `tab_index` of workspace `space_index` if it is still an
    /// unbuilt placeholder.
    pub(super) fn ensure_tab_built(
        &mut self,
        space_index: usize,
        tab_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self
            .spaces
            .get(space_index)
            .and_then(|space| space.tabs.get(tab_index))
            .and_then(|tab| tab.state.unbuilt())
            .cloned();
        let Some(saved) = saved else {
            return;
        };
        let tab_id = self.spaces[space_index].tabs[tab_index].id;
        let leaves = saved.layout.leaves();
        let mut built: Vec<Option<PaneId>> = Vec::new();
        let tree = saved.layout.filter_map(&mut |pane: &SavedPane| {
            let id = self.restore_pane_in_space(
                space_index,
                pane,
                built.iter().flatten().copied(),
                window,
                cx,
            );
            if let Some(id) = id {
                self.keep_office((tab_id, built.len()), id, window, cx);
            }
            built.push(id);
            id
        });
        let Some(tree) = tree else {
            // Nothing could be restored; keep the workspace empty if this
            // was its last tab, rather than silently launching another agent.
            self.spaces[space_index].tabs.remove(tab_index);
            tab_panel::after_removal(&mut self.spaces[space_index], tab_index);
            self.prune_tab_selection(cx);
            return;
        };
        let focused = built
            .get(saved.focused.min(leaves.len().saturating_sub(1)))
            .copied()
            .flatten()
            .or_else(|| tree.leaves().first().copied())
            .unwrap_or_default();
        if let Some(tab) = self.spaces[space_index].tabs.get_mut(tab_index) {
            tab.state.set_built(tree, focused);
        }
        self.saved_panes_opened(tab_id, &saved.layout, &built);
        self.normalize_browser_tab(space_index, tab_index);
    }

    pub(super) fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let space_index = self.current;
        let Some(space) = self.current_space_mut() else {
            return;
        };
        let index = index.min(space.tabs.len().saturating_sub(1));
        tab_panel::record_previous(space, index);
        space.active = index;
        // A tab that restores nothing (its file is gone) is dropped and the
        // tab shown before it (else the next one) takes its place, so the
        // shown tab is always built.
        loop {
            let active = self.spaces[space_index].active;
            if !self.spaces[space_index]
                .tabs
                .get(active)
                .is_some_and(|t| !t.is_built())
            {
                break;
            }
            self.ensure_tab_built(space_index, active, window, cx);
        }
        self.focus_active(window, cx);
        self.start_shown(window, cx);
        cx.emit(WorkspaceEvent::ActivePaneChanged);
        self.schedule_save(cx);
        cx.notify();
    }

    /// Start the backends of the shown tab's agents: restored tabs start the
    /// first time they are shown rather than all at launch.
    pub(super) fn start_shown(&self, window: &mut Window, cx: &mut App) {
        let Some(tab) = self.tab() else { return };
        self.start_tab_agents(tab, window, cx);
    }

    #[cfg(all(test, unix))]
    pub(crate) fn remote_test_floating_agent(
        &mut self,
        space: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SessionView> {
        crate::app::integration::register(cx);
        let root = self.spaces[space].root.clone();
        let pane = self
            .new_factory_pane_at(PaneKind::Browser, root.clone(), &root, window, cx)
            .unwrap();
        self.append_pane_tab(space, pane);
        self.browser_view(pane)
            .unwrap()
            .update(cx, |browser, cx| browser.test_manual_pair(window, cx))
    }

    pub(super) fn tab_agents(&self, tab: &Tab) -> impl Iterator<Item = &Entity<SessionView>> {
        tab.leaves()
            .into_iter()
            .filter_map(|id| self.panes.get(&id)?.session.as_ref())
    }

    fn start_tab_agents(&self, tab: &Tab, window: &mut Window, cx: &mut App) {
        for session in self.tab_agents(tab) {
            session.update(cx, |s, cx| s.ensure_started(window, cx));
        }
    }

    /// Build the existing tab in place, without changing the selected space
    /// or tab in the desktop window.
    pub(crate) fn start_remote_tab(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<remote_protocol::Started, remote_protocol::ErrorCode> {
        use remote_protocol::ErrorCode;
        let (space, index) = self
            .remote_tab_location(id, window)
            .ok_or(ErrorCode::NotFound)?;
        let tab = &self.spaces[space].tabs[index];
        let local_id = tab.id;
        if let Some(saved) = tab.state.unbuilt() {
            // Restoring a legacy mixed browser layout can split it into
            // new tabs. Leave it for normal desktop activation to repair.
            if saved.layout.len() > 1
                && !Self::allows_tiling(saved.layout.leaves().into_iter().map(|pane| pane.kind))
            {
                return Err(ErrorCode::NotReady);
            }
            self.ensure_tab_built(space, index, window, cx);
            self.schedule_save(cx);
            cx.notify();
        }
        let tab = self.spaces[space]
            .tabs
            .get(index)
            .filter(|tab| tab.id == local_id)
            .ok_or(ErrorCode::NotFound)?;
        self.start_tab_agents(tab, window, cx);
        Ok(remote_protocol::Started {
            agent_ids: self.tab_agents(tab).map(Self::remote_agent_id).collect(),
        })
    }

    /// Where the tab the phone names as `id` is: `(space, index)`.
    fn remote_tab_location(&self, id: &str, window: &Window) -> Option<(usize, usize)> {
        let scope = window.window_handle().window_id().as_u64();
        self.spaces.iter().enumerate().find_map(|(space, s)| {
            s.tabs
                .iter()
                .position(|tab| tab_id(scope, tab.id) == id)
                .map(|index| (space, index))
        })
    }

    pub(crate) fn open_remote_terminal(
        &mut self,
        workspace_id: &str,
        size: remote_protocol::TerminalSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<remote_protocol::Terminal, remote_protocol::ErrorCode> {
        use remote_protocol::ErrorCode;
        let space = self
            .remote_space_index(workspace_id)
            .ok_or(ErrorCode::NotFound)?;
        let cwd = self.spaces[space].root.clone();
        let item = TerminalView::pane(cwd.clone(), Some(size), window, cx);
        let terminal = item
            .view
            .clone()
            .downcast::<TerminalView>()
            .ok()
            .and_then(|view| view.read(cx).remote_terminal())
            .ok_or(ErrorCode::NotReady)?;
        let pane = self.insert_factory_pane(item, cwd, None, window, cx);
        if space == self.current {
            self.push_pane_tab(pane, window, cx);
        } else {
            self.append_pane_tab(space, pane);
            self.schedule_save(cx);
            cx.notify();
        }
        Ok(terminal)
    }

    /// Close the tab as the desktop's close does once confirmed: the phone
    /// asked its user first, so nothing is asked here. A tab holding edits
    /// not yet saved on the desktop, which the phone can't see, stays open.
    /// An emptied workspace stays too, without the last-tab question.
    pub(crate) fn close_remote_tab(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), remote_protocol::ErrorCode> {
        use remote_protocol::ErrorCode;
        let (space, index) = self
            .remote_tab_location(id, window)
            .ok_or(ErrorCode::NotFound)?;
        let tab = &self.spaces[space].tabs[index];
        if !tab.is_built() {
            self.close_unbuilt_tab(space, index, false, window, cx);
            return Ok(());
        }
        let leaves = tab.leaves();
        let draft = leaves.iter().any(|pane| {
            self.browser_view(*pane)
                .is_some_and(|browser| browser.read(cx).manual_draft().is_dirty())
        });
        if draft
            || !self.unsaved_titles(leaves.clone(), cx).is_empty()
            || !self.query_titles(leaves.clone(), cx).is_empty()
            || !self.transaction_titles(leaves, cx).is_empty()
        {
            return Err(ErrorCode::NotReady);
        }
        self.close_built_tab(space, index, false, true, window, cx);
        Ok(())
    }

    pub(crate) fn resume_remote_tab(
        &mut self,
        workspace_id: &str,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<remote_protocol::Resumed, remote_protocol::ErrorCode> {
        self.add_remote_agent_tab(workspace_id, Some(path), window, cx)
    }

    /// A new agent tab with a new conversation in the workspace's folder, as
    /// New Tab opens one, without changing the selected space or tab.
    pub(crate) fn new_remote_tab(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<remote_protocol::Resumed, remote_protocol::ErrorCode> {
        self.add_remote_agent_tab(workspace_id, None, window, cx)
    }

    fn add_remote_agent_tab(
        &mut self,
        workspace_id: &str,
        resume: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<remote_protocol::Resumed, remote_protocol::ErrorCode> {
        let space = self
            .remote_space_index(workspace_id)
            .ok_or(remote_protocol::ErrorCode::NotFound)?;
        let cwd = self.spaces[space].root.clone();
        let pane = self.new_agent_pane(cwd, None, resume, false, window, cx);
        let index = self.append_pane_tab(space, pane);
        let tab = &self.spaces[space].tabs[index];
        self.start_tab_agents(tab, window, cx);
        let scope = window.window_handle().window_id().as_u64();
        let result = remote_protocol::Resumed {
            tab_id: tab_id(scope, tab.id),
            agent_ids: self.tab_agents(tab).map(Self::remote_agent_id).collect(),
        };
        self.schedule_save(cx);
        cx.notify();
        Ok(result)
    }

    /// Focus the active tab's focused pane, or the workspace's own root
    /// handle when there is no pane (an empty workspace): the root handle is
    /// what keeps the window-level shortcuts reachable there.
    pub(super) fn focus_active(&self, window: &mut Window, cx: &mut App) {
        if let Some(pane) = self.focused_pane().and_then(|id| self.panes.get(&id)) {
            pane.item.focus.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn focus_pane(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tab_mut()
            && tab.state.contains(&pane)
        {
            tab.state.set_focused(pane);
            cx.emit(WorkspaceEvent::ActivePaneChanged);
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// The selected pane is only being viewed in an active, uncovered workspace.
    fn viewed_pane(&self, window: &Window) -> Option<PaneId> {
        if window.is_window_active() && self.overlay.is_none() {
            self.focused_pane()
        } else {
            None
        }
    }

    pub(super) fn acknowledge_completion(&mut self, window: &Window) {
        let Some(id) = self.viewed_pane(window) else {
            return;
        };
        let session = self.panes.get(&id).and_then(|pane| pane.session.clone());
        for (&peer, pane) in &mut self.panes {
            if peer == id
                || session
                    .as_ref()
                    .is_some_and(|session| pane.session.as_ref() == Some(session))
            {
                pane.unseen_completion = None;
            }
        }
    }

    /// Whether a notice's pane is still open and still shows the session
    /// that sent it.
    pub(super) fn notice_reach(&self, origin: &notices::Origin) -> notices::Reach {
        origin.reach(self.panes.get(&origin.pane).map(|p| p.conversation))
    }

    pub(super) fn pane_location(&self, pane: PaneId) -> Option<(usize, usize)> {
        self.spaces.iter().enumerate().find_map(|(space, item)| {
            item.tabs
                .iter()
                .position(|tab| tab.state.contains(&pane))
                .map(|tab| (space, tab))
        })
    }

    /// Show the pane wherever it lives: its workspace, its tab, then focus.
    pub(super) fn reveal_pane(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((space, tab)) = self.pane_location(pane) else {
            return;
        };
        if space != self.current {
            // Switch directly to the tab holding the pane, not the old selection.
            self.spaces[space].active = tab;
            self.switch_workspace(space, window, cx);
        } else {
            self.activate(tab, window, cx);
        }
        self.focus_pane(pane, window, cx);
    }

    /// Split the focused pane: with `what`, that kind and target; otherwise
    /// the focused pane's kind in its folder (or on its file).
    pub(super) fn split(
        &mut self,
        axis: SplitAxis,
        what: Option<(PaneKind, PathBuf)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_tile_current(what.as_ref().map(|(kind, _)| *kind)) {
            return;
        }
        let Some(focused) = self.focused_pane() else {
            if let Some(root) = self.root().map(Path::to_path_buf) {
                self.open_tab(PaneKind::Agent, root, None, None, window, cx);
            }
            return;
        };
        let (kind, target) = match what {
            Some(what) => what,
            None => {
                let pane = &self.panes[&focused];
                let kind = pane.item.kind;
                let target = match (kind, &pane.path) {
                    (PaneKind::File, Some(path)) => path.clone(),
                    _ => self.pane_cwd(pane, cx),
                };
                (kind, target)
            }
        };
        let Some(pane) = self.new_pane(kind, target, None, None, window, cx) else {
            return;
        };
        self.place_beside(pane, focused, axis, false, window, cx);
    }

    /// Put the new `pane` beside `target` in the shown tab (before it: left
    /// or above), and focus it; its own tab when `target` has no room.
    fn place_beside(
        &mut self,
        pane: PaneId,
        target: PaneId,
        axis: SplitAxis,
        before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let room = self
            .pane_sizes(window, cx)
            .into_iter()
            .find(|(id, ..)| *id == target)
            .is_none_or(|(_, w, h)| fits_split(axis, w, h));
        if !room {
            self.push_pane_tab(pane, window, cx);
            return;
        }
        if let Some(tree) = self.tab_mut().and_then(|t| t.built_tree_mut()) {
            tree.insert(&target, pane, axis, before);
        }
        self.focus_pane(pane, window, cx);
        self.schedule_save(cx);
    }

    /// The kind of tab `tab_id`'s focused pane, built or still saved.
    pub(super) fn tab_drop_kind(&self, tab_id: usize) -> Option<PaneKind> {
        let tab = self.find_tab(tab_id)?;
        match tab.state.focused() {
            Some(pane) => self.pane_kind(pane),
            None => tab.state.saved_focused().map(|saved| saved.kind),
        }
    }

    pub(super) fn tab_location(&self, tab_id: usize) -> Option<(usize, usize)> {
        self.spaces.iter().enumerate().find_map(|(space, entry)| {
            let tab = entry.tabs.iter().position(|tab| tab.id == tab_id)?;
            Some((space, tab))
        })
    }

    fn find_tab(&self, tab_id: usize) -> Option<&Tab> {
        let (space, index) = self.tab_location(tab_id)?;
        Some(&self.spaces[space].tabs[index])
    }

    fn focused_tab_agent(&self, tab: &Tab) -> Option<&Entity<SessionView>> {
        self.panes.get(&tab.focused()?)?.session.as_ref()
    }

    /// Whether tab `tab_id` dropped on `target` duplicates its pane there (a
    /// browser anywhere: its copy opens as a tab).
    pub(super) fn can_drop_tab(&self, tab_id: usize, target: PaneId, cx: &App) -> bool {
        let Some(kind) = self.tab_drop_kind(tab_id) else {
            return false;
        };
        if kind == PaneKind::Browser {
            return true;
        }
        if !Self::allows_tiling(self.pane_kind(target)) || !self.can_tile_current(Some(kind)) {
            return false;
        }
        if kind != PaneKind::Agent {
            return true;
        }
        let Some(destination) = self.tab().filter(|tab| tab.state.contains(&target)) else {
            return false;
        };
        let Some(source) = self.find_tab(tab_id) else {
            return false;
        };
        if let Some(session) = self.focused_tab_agent(source) {
            return !self.tab_agents(destination).any(|peer| peer == session);
        }
        // A lazy source is identified by its saved file until it is built.
        source.state.saved_focused().is_some_and(|saved| {
            saved.session.as_ref().is_none_or(|path| {
                !self.tab_agents(destination).any(|peer| {
                    (peer.read(cx).session_file()).is_some_and(|file| same_file(&file, path))
                })
            })
        })
    }

    /// Whether a file from the tree dropped on `target` opens beside it. An
    /// agent takes it into its prompt instead.
    pub(super) fn can_drop_file(&self, target: PaneId) -> bool {
        let kind = self.pane_kind(target);
        kind.is_some_and(|kind| kind != PaneKind::Agent)
            && Self::allows_tiling(kind)
            && self.can_tile_current(Some(PaneKind::File))
    }

    /// File `path` dropped on `target` at `zone`: it opens on that side (the
    /// middle splits right). A folder opens nothing.
    pub(super) fn drop_file(
        &mut self,
        path: PathBuf,
        target: PaneId,
        zone: DropZone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !path.is_file() || !self.can_drop_file(target) {
            return;
        }
        let Some(pane) = self.new_factory_pane(PaneKind::File, path, window, cx) else {
            return;
        };
        let (axis, before) = zone.placement().unwrap_or((SplitAxis::Horizontal, false));
        self.place_beside(pane, target, axis, before, window, cx);
    }

    /// Tab `tab_id` dropped on `target` at `zone`: a copy of its focused pane
    /// opens on that side (the middle splits right); the tab stays. A
    /// browser never tiles: its copy opens as a tab with the same page.
    pub(super) fn drop_tab(
        &mut self,
        tab_id: usize,
        target: PaneId,
        zone: DropZone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_drop_tab(tab_id, target, cx) {
            return;
        }
        let kind = self.tab_drop_kind(tab_id);
        let pane = if kind == Some(PaneKind::Agent) {
            let Some((space, index)) = self.tab_location(tab_id) else {
                return;
            };
            self.ensure_tab_built(space, index, window, cx);
            let Some(session) = self
                .find_tab(tab_id)
                .and_then(|tab| self.focused_tab_agent(tab))
                .cloned()
            else {
                return;
            };
            if !self.can_drop_tab(tab_id, target, cx) {
                return;
            }
            // Preserve identity even for a new agent without a session file.
            self.mirror_agent_pane(session, window, cx)
        } else {
            let Some(tab) = self.find_tab(tab_id) else {
                return;
            };
            let saved = match tab.state.focused() {
                Some(pane) => self.saved_pane(pane, cx),
                None => tab.state.saved_focused().cloned(),
            };
            // A canvas or browser's floating agent starts afresh in the copy.
            let Some(saved) = saved.map(|saved| SavedPane {
                session: None,
                ..saved
            }) else {
                return;
            };
            let Some(pane) =
                self.restore_pane_in_space(self.current, &saved, std::iter::empty(), window, cx)
            else {
                return;
            };
            pane
        };
        if kind == Some(PaneKind::Browser) {
            self.push_pane_tab(pane, window, cx);
            self.schedule_save(cx);
            return;
        }
        let (axis, before) = zone.placement().unwrap_or((SplitAxis::Horizontal, false));
        self.place_beside(pane, target, axis, before, window, cx);
        if kind == Some(PaneKind::Agent) {
            self.start_shown(window, cx);
        }
    }

    /// A new pane tiled like Hyprland's dwindle: the focused pane splits
    /// along its longer side (the other one if only that fits), so panes
    /// spiral in instead of lining up in one row. No room: a new tab.
    pub(super) fn tile(
        &mut self,
        what: Option<(PaneKind, PathBuf)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.focused_pane();
        let axis = self
            .pane_sizes(window, cx)
            .into_iter()
            .find(|(id, ..)| Some(*id) == focused)
            .and_then(|(_, w, h)| tile_axis(w, h))
            // No size yet, or no room either way: `split` opens a tab.
            .unwrap_or(SplitAxis::Horizontal);
        self.split(axis, what, window, cx);
    }

    pub(super) fn split_with_kind(
        &mut self,
        kind: PaneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(cwd) = self.active_cwd(cx) {
            self.tile(Some((kind, cwd)), window, cx);
        }
    }

    /// Drop `moving` on `target` at `zone`: beside it on that side, or swap
    /// the two in the middle. A side whose halves wouldn't fit swaps instead.
    pub(super) fn move_pane(
        &mut self,
        moving: PaneId,
        target: PaneId,
        zone: DropZone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_drop_pane(moving, target) {
            return;
        }
        let placement = zone.placement().filter(|(axis, _)| {
            self.pane_sizes(window, cx)
                .into_iter()
                .find(|(id, ..)| *id == target)
                .is_none_or(|(_, w, h)| fits_split(*axis, w, h))
        });
        let Some((axis, before)) = placement else {
            self.swap_panes(moving, target, cx);
            return;
        };
        if let Some(tab) = self.tab_mut()
            && let Some(tree) = tab.built_tree_mut()
        {
            let new_tree = std::mem::replace(tree, PaneTree::Leaf(moving));
            *tree = new_tree.moved(&moving, &target, axis, before);
            tab.state.set_focused(moving);
            cx.emit(WorkspaceEvent::ActivePaneChanged);
        }
        self.schedule_save(cx);
        cx.notify();
    }

    /// Close `pane`, asking first when it holds unsaved edits or its agent
    /// is working or waiting on you.
    pub(super) fn close_pane(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        // A browser always occupies a whole tab, including for Close Pane.
        if self.pane_kind(pane) == Some(PaneKind::Browser)
            && let Some((space, index)) = self.pane_location(pane)
        {
            self.close_tab_in_space(space, index, window, cx);
            return;
        }
        self.close_pane_after_asking(pane, window, cx, move |this, window, cx| {
            this.close_pane_now(pane, window, cx)
        });
    }

    /// Run `close` at once, or on confirm when `pane` holds unsaved edits or
    /// its agent is working or waiting on you.
    pub(super) fn close_pane_after_asking(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
        close: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let stops = self.closing([pane], cx);
        if stops.is_empty() {
            close(self, window, cx);
        } else {
            self.confirm_close(stops, window, cx, close);
        }
    }

    /// What closing `panes` loses or stops.
    pub(super) fn closing(
        &self,
        panes: impl IntoIterator<Item = PaneId> + Clone,
        cx: &App,
    ) -> Closing {
        Closing {
            unsaved: self.unsaved_titles(panes.clone(), cx),
            queries: self.query_titles(panes.clone(), cx),
            transactions: self.transaction_titles(panes.clone(), cx),
            busy: self.busy_titles(panes, cx),
        }
    }

    /// Titles of the Database panes among `panes` with a script running.
    pub(super) fn query_titles(
        &self,
        panes: impl IntoIterator<Item = PaneId>,
        cx: &App,
    ) -> Vec<SharedString> {
        self.database_titles(panes, DatabaseView::is_running, cx)
    }

    /// Titles of the Database panes among `panes` with a transaction open.
    pub(super) fn transaction_titles(
        &self,
        panes: impl IntoIterator<Item = PaneId>,
        cx: &App,
    ) -> Vec<SharedString> {
        self.database_titles(panes, DatabaseView::has_open_transaction, cx)
    }

    fn database_titles(
        &self,
        panes: impl IntoIterator<Item = PaneId>,
        which: fn(&DatabaseView) -> bool,
        cx: &App,
    ) -> Vec<SharedString> {
        panes
            .into_iter()
            .filter_map(|id| self.database_view(id))
            .filter(|view| which(view.read(cx)))
            .map(|view| view.read(cx).title())
            .collect()
    }

    /// Titles of the file panes among `panes` with edits not yet saved.
    pub(super) fn unsaved_titles(
        &self,
        panes: impl IntoIterator<Item = PaneId>,
        cx: &App,
    ) -> Vec<SharedString> {
        panes
            .into_iter()
            .filter_map(|id| self.panes.get(&id))
            .filter(|p| p.item.unsaved.as_ref().is_some_and(|u| u(cx)))
            .map(|p| (p.item.title)(cx))
            .collect()
    }

    /// The pane's agent, including one hosted inside a canvas or browser.
    pub(super) fn closing_agent(&self, id: PaneId, cx: &App) -> Option<Entity<SessionView>> {
        let pane = self.panes.get(&id)?;
        pane.session.clone().or_else(|| pane.floating_agent(cx))
    }

    /// Agents with no peer outside the entire set of panes being closed.
    fn stopping_agents(
        &self,
        panes: impl IntoIterator<Item = PaneId>,
        cx: &App,
    ) -> Vec<Entity<SessionView>> {
        let closing: Vec<_> = panes.into_iter().collect();
        let mut seen = HashSet::new();
        closing
            .iter()
            .filter_map(|&id| self.closing_agent(id, cx))
            .filter(|agent| {
                seen.insert(agent.entity_id())
                    && self
                        .session_peers(agent)
                        .all(|peer| closing.contains(&peer))
            })
            .collect()
    }

    pub(super) fn busy_titles(
        &self,
        panes: impl IntoIterator<Item = PaneId>,
        cx: &App,
    ) -> Vec<SharedString> {
        self.stopping_agents(panes, cx)
            .into_iter()
            .filter_map(|agent| Self::busy_title(agent.read(cx)))
            .collect()
    }

    pub(super) fn busy_agent_title(&self, id: PaneId, cx: &App) -> Option<SharedString> {
        Self::busy_title(self.closing_agent(id, cx)?.read(cx))
    }

    /// Use the live state: even a prompt the backend hasn't picked up yet
    /// needs protecting.
    fn busy_title(agent: &SessionView) -> Option<SharedString> {
        (agent.busy() || agent.needs_you()).then(|| SharedString::from(agent.title()))
    }

    /// "Close anyway?" for files with unsaved edits, agents at work, and
    /// scripts running or transactions open in a database; `then` runs only on
    /// confirm.
    pub(super) fn confirm_close(
        &mut self,
        Closing {
            unsaved,
            busy,
            queries,
            transactions,
        }: Closing,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let names = |titles: &[SharedString]| {
            titles
                .iter()
                .map(|t| format!("\u{201c}{}\u{201d}", t.trim_end_matches(" •")))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let title = match (unsaved.len(), busy.len()) {
            (0, 0) if queries.is_empty() => match transactions.as_slice() {
                [_] => t("Close {names} with an open transaction?")
                    .replace("{names}", &names(&transactions)),
                all => t("Close {count} tabs with open transactions?")
                    .replace("{count}", &all.len().to_string()),
            },
            (0, 0) if !transactions.is_empty() => {
                t("Close with work running or unsaved?").to_string()
            }
            (0, 0) if queries.len() == 1 => {
                t("Stop the script in {names} and close it?").replace("{names}", &names(&queries))
            }
            (0, 0) => t("Stop {count} scripts and close their tabs?")
                .replace("{count}", &queries.len().to_string()),
            _ if !queries.is_empty() || !transactions.is_empty() => {
                t("Close with work running or unsaved?").to_string()
            }
            (0, 1) => crate::shared::i18n::t("Stop {names} and close it?")
                .replace("{names}", &names(&busy)),
            (0, n) => crate::shared::i18n::t("Stop {count} agents and close them?")
                .replace("{count}", &n.to_string()),
            (1, 0) => crate::shared::i18n::t("Close {names} without saving?")
                .replace("{names}", &names(&unsaved)),
            (n, 0) => crate::shared::i18n::t("Close {count} files without saving?")
                .replace("{count}", &n.to_string()),
            _ => crate::shared::i18n::t("Close unsaved files and working agents?").to_string(),
        };
        let mut lines = Vec::new();
        if !unsaved.is_empty() {
            lines.push(
                crate::shared::i18n::t(
                    "Unsaved edits in {names} are lost. {shortcut} saves first.",
                )
                .replace("{shortcut}", &ui::shortcut("S"))
                .replace("{names}", &names(&unsaved)),
            );
        }
        if !busy.is_empty() {
            lines.push(crate::shared::i18n::t(if busy.len() == 1 {
                "{names} is working or waiting for your answer; closing stops it. The conversation is kept: {shortcut} reopens it."
            } else {
                "{names} are working or waiting for your answer; closing stops them. The conversation is kept: {shortcut} reopens it."
            }).replace("{shortcut}", closed::REOPEN_KEY).replace("{names}", &names(&busy)));
        }
        if !queries.is_empty() {
            lines.push(t(if queries.len() == 1 {
                "{names} is running a script in a database; closing stops it. What it already did outside a transaction stays."
            } else {
                "{names} are running scripts in a database; closing stops them. What they already did outside a transaction stays."
            }).replace("{names}", &names(&queries)));
        }
        if !transactions.is_empty() {
            lines.push(t(if transactions.len() == 1 {
                "{names} has an open transaction in a database; closing undoes its changes. Run COMMIT first to keep them."
            } else {
                "{names} have open transactions in databases; closing undoes their changes. Run COMMIT first to keep them."
            }).replace("{names}", &names(&transactions)));
        }
        let description = lines.join(" ");
        let ok = crate::shared::i18n::t(if !busy.is_empty() || !queries.is_empty() {
            "Stop and close"
        } else if !transactions.is_empty() {
            "Close anyway"
        } else {
            "Close without saving"
        });
        let this = cx.entity().downgrade();
        let then = Rc::new(then);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, then) = (this.clone(), then.clone());
            alert
                .title(title.clone())
                .description(description.clone())
                .ok_text(ok)
                .cancel_text(crate::shared::i18n::t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let then = then.clone();
                    let _ = this.update(cx, |this, cx| then(this, window, cx));
                    true
                })
        });
    }

    pub(crate) fn close_pane_now(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((space, index)) = self.pane_location(pane) else {
            return;
        };
        if self.spaces[space].tabs[index].state.len() == 1 {
            self.close_tab_now_in_space(space, index, window, cx);
            return;
        }
        self.remember_close(space, index, &[pane], cx);
        let active = space == self.current && index == self.spaces[space].active;
        let tab = &mut self.spaces[space].tabs[index];
        let tree = tab.built_tree_mut().expect("pane belongs to a built tab");
        let next = tree.focus_after_close(&pane);
        if let Some(new_tree) = tree.clone().without(&pane) {
            *tree = new_tree;
        }
        if tab.state.focused() == Some(pane)
            && let Some(next) = next
        {
            tab.state.set_focused(next);
        }
        // Only the last owner dropping the session shuts its backend down.
        self.panes.remove(&pane);
        if active {
            self.focus_active(window, cx);
            cx.emit(WorkspaceEvent::ActivePaneChanged);
        }
        self.announce_close(window, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    /// Close tab `index`, asking first when any of its panes holds unsaved
    /// edits or an agent at work.
    pub(super) fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab_in_space(self.current, index, window, cx);
    }

    /// Close a tab from a sidebar row or menu, resolving its current index
    /// by identity rather than by a possibly stale row position.
    pub(super) fn close_tab_by_id(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((space, index)) = self.tab_location(id) {
            self.close_tab_in_space(space, index, window, cx);
        }
    }

    /// Close tab `index` of workspace `space`. Unbuilt tabs close without
    /// a confirmation and can be reopened from the closed tab stack.
    pub(super) fn close_tab_in_space(
        &mut self,
        space: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.spaces.get(space).and_then(|s| s.tabs.get(index)) else {
            return;
        };
        if !tab.is_built() {
            self.close_unbuilt_tab(space, index, true, window, cx);
            return;
        }
        let leaves = tab.leaves();
        if let [pane] = leaves.as_slice()
            && let Some(browser) = self.browser_view(*pane)
            && browser.read(cx).manual_draft().is_dirty()
        {
            use crate::features::browser::manual_editor::confirm_unsaved;

            let (id, pane) = (tab.id, *pane);
            let workspace = cx.entity().downgrade();
            let browser = browser.downgrade();
            confirm_unsaved(
                browser.clone(),
                "Close without saving",
                window,
                cx,
                move |window, cx| {
                    let _ = workspace.update(cx, |this, cx| {
                        let browser = browser.clone();
                        let finish =
                            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                                let Some((space, index)) = this.pane_location(pane) else {
                                    return;
                                };
                                if this.spaces[space].tabs[index].id != id {
                                    return;
                                }
                                if let Some((Overlay::ManualEditor(editor), _)) = &this.overlay
                                    && editor.read(cx).edits(&browser)
                                {
                                    this.close_overlay(window, cx);
                                }
                                this.close_tab_now_in_space(space, index, window, cx);
                            };
                        let stops = Closing {
                            busy: this.busy_titles([pane], cx),
                            ..Closing::default()
                        };
                        if stops.is_empty() {
                            finish(this, window, cx);
                        } else {
                            this.confirm_close(stops, window, cx, finish);
                        }
                    });
                },
            );
            return;
        }
        let stops = self.closing(leaves, cx);
        if stops.is_empty() {
            self.close_tab_now_in_space(space, index, window, cx);
        } else {
            let id = tab.id;
            self.confirm_close(stops, window, cx, move |this, window, cx| {
                // The tab may have moved while the dialog was open.
                let index = this
                    .spaces
                    .get(space)
                    .and_then(|s| s.tabs.iter().position(|t| t.id == id));
                if let Some(index) = index {
                    this.close_tab_now_in_space(space, index, window, cx);
                }
            });
        }
    }

    /// `last_tab_rule`: an emptied workspace closes or asks as Configuration
    /// says ([`Self::after_last_tab`]); without it, it stays.
    fn close_unbuilt_tab(
        &mut self,
        space: usize,
        index: usize,
        last_tab_rule: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (saved, tab_id, pinned) = {
            let tab = self.spaces.get(space).and_then(|s| s.tabs.get(index));
            let saved = tab.and_then(|t| t.state.unbuilt()).cloned();
            let id = tab.map(|t| t.id).unwrap_or(0);
            let pinned = tab.map(|t| t.pinned).unwrap_or(false);
            (saved, id, pinned)
        };
        let Some(saved) = saved else { return };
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
        if let Some(closed) = closed::Closed::unbuilt(space, tab_id, index, pinned, saved, title) {
            if self.closed.len() == closed::KEEP {
                self.closed.remove(0);
            }
            self.closed.push(closed);
        }
        self.spaces[space].tabs.remove(index);
        self.finish_tab_close(space, index, last_tab_rule, true, window, cx);
    }

    #[cfg(test)]
    pub(super) fn close_tab_now(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_tab_now_in_space(self.current, index, window, cx);
    }

    pub(super) fn close_tab_now_in_space(
        &mut self,
        space: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_built_tab(space, index, true, true, window, cx);
    }

    /// Close built tab `index` without asking; `last_tab_rule` as in
    /// [`Self::close_unbuilt_tab`]. Without `remember` the close leaves no
    /// reopen history and no notice (a tab that never held anything).
    pub(super) fn close_built_tab(
        &mut self,
        space: usize,
        index: usize,
        last_tab_rule: bool,
        remember: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.spaces[space].tabs.len() {
            return;
        }
        if remember {
            let leaves = self.spaces[space].tabs[index].leaves();
            self.remember_close(space, index, &leaves, cx);
        }
        let tab = self.spaces[space].tabs.remove(index);
        for pane in tab.leaves() {
            if let Some(browser) = self.browser_view(pane) {
                browser.update(cx, |browser, cx| browser.close_page(cx));
            }
            self.panes.remove(&pane);
        }
        self.finish_tab_close(space, index, last_tab_rule, remember, window, cx);
    }

    fn finish_tab_close(
        &mut self,
        space: usize,
        index: usize,
        last_tab_rule: bool,
        announce: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        tab_panel::after_removal(&mut self.spaces[space], index);
        self.prune_tab_selection(cx);
        if announce {
            self.announce_close(window, cx);
        }
        if space == self.current && !self.space().tabs.is_empty() {
            self.activate(self.space().active, window, cx);
        } else {
            // Closing the last tab leaves an empty workspace with no pane to
            // own the keyboard: keep the root handle focused so the
            // window-level shortcuts stay reachable there.
            if space == self.current {
                self.focus_active(window, cx);
                cx.emit(WorkspaceEvent::ActivePaneChanged);
            }
            self.schedule_save(cx);
            cx.notify();
            if last_tab_rule && self.spaces[space].tabs.is_empty() {
                self.after_last_tab(space, window, cx, |_, _, _, _| {});
            }
        }
    }

    pub(super) fn swap_panes(&mut self, a: PaneId, b: PaneId, cx: &mut Context<Self>) {
        if a == b {
            return;
        }
        if let Some(tab) = self.tab_mut()
            && let Some(tree) = tab.built_tree_mut()
            && tree.contains(&a)
            && tree.contains(&b)
        {
            tree.swap(&a, &b);
            self.schedule_save(cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::component::WindowExt as _;

    use super::super::tab_panel::tests::with_workspace;
    use super::{PaneKind, SavedPane, Space};

    /// An agent tab restored in a folder that's gone (a removed worktree)
    /// stays there with its conversation, before and after it starts: it is
    /// saved exactly as it was, and says so itself rather than in a notice.
    #[gpui::test]
    fn a_restored_agent_keeps_a_folder_that_is_gone(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("gs-restore-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let conversation = root.join("conversation.jsonl");
        std::fs::write(&conversation, "").unwrap();
        let saved = SavedPane {
            kind: PaneKind::Agent,
            cwd: root.join("shop.worktrees").join("restore-me"),
            path: None,
            session: Some(conversation),
            browser: None,
            database: None,
        };
        let space = Space::new("shop".into(), root.clone());
        with_workspace(cx, vec![space], 0, move |workspace, window, cx| {
            let id = workspace
                .restore_pane_in_space(0, &saved, std::iter::empty(), window, cx)
                .unwrap();
            assert_eq!(workspace.saved_pane(id, cx).as_ref(), Some(&saved));
            let session = workspace.panes[&id].session.clone().unwrap();
            session.update(cx, |session, cx| session.ensure_started(window, cx));
            assert_eq!(workspace.saved_pane(id, cx).as_ref(), Some(&saved));
            assert_eq!(window.notifications(cx).len(), 0);
        });
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[gpui::test]
    fn palette_profile_picker_reveals_the_agent_from_a_terminal_tab(cx: &mut TestAppContext) {
        use crate::features::palette::PaletteAction;

        let root = std::env::temp_dir();
        let missing = root.join(format!("gs-profile-picker-missing-{}", std::process::id()));
        assert!(!missing.exists());
        let space = Space::new("profile picker".into(), root.clone());
        with_workspace(cx, vec![space], 0, move |ws, window, cx| {
            ws.open_tab(PaneKind::Agent, missing, None, None, window, cx);
            let agent = ws.visible_session().expect("the agent tab is shown");
            ws.open_tab(PaneKind::Terminal, root, None, None, window, cx);
            assert!(ws.visible_session().is_none());
            assert!(ws.active_session().as_ref() == Some(&agent));
            ws.run_palette_action(PaletteAction::SessionProfile, window, cx);
            assert!(ws.visible_session().as_ref() == Some(&agent));
        });
    }

    /// A Database pane is saved with its connection and file, comes back
    /// without connecting, tiles like any other and asks before a close or a
    /// quit stops its script; a phone can't close it then.
    #[gpui::test]
    fn a_database_pane_is_saved_and_a_running_script_asks_first(cx: &mut TestAppContext) {
        use super::super::worktrees::Work;
        use crate::features::database::tests::{leave_transaction_open, pane, start_running};
        use crate::features::workspaces::SavedDatabase;
        use crate::shared::pane::PaneFactories;
        use gentle_core::remote::protocol::ErrorCode;

        let name = format!("gs-database-pane-{:x}", getrandom::u64().unwrap());
        let root = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&root).unwrap();
        let dir = root.clone();
        let space = Space::new("ventas".into(), root.clone());
        let other = Space::new("otro".into(), root.clone());
        let shown = std::rc::Rc::new(std::cell::Cell::new(None));
        let handle = shown.clone();
        with_workspace(cx, vec![space, other], 0, move |ws, window, cx| {
            let folder = dir.clone();
            let factories = PaneFactories::get(cx);
            cx.set_global(PaneFactories {
                database: Some(std::rc::Rc::new(move |_, window, cx| {
                    pane(folder.clone(), window, cx)
                })),
                ..factories
            });
            let saved = SavedPane {
                kind: PaneKind::Database,
                cwd: dir.clone(),
                path: None,
                session: None,
                browser: None,
                database: Some(SavedDatabase {
                    connection: Some("a1".into()),
                    file: None,
                }),
            };
            let id = ws
                .restore_pane_in_space(0, &saved, std::iter::empty(), window, cx)
                .unwrap();
            assert_eq!(ws.saved_pane(id, cx).as_ref(), Some(&saved));
            ws.push_pane_tab(id, window, cx);
            assert!(ws.can_tile_current(Some(PaneKind::Terminal)));
            assert!(ws.closing([id], cx).is_empty() && ws.may_close(window, cx));

            let view = ws.database_view(id).unwrap();
            // Running, or with a transaction that closing would undo.
            for work in [Work::Script, Work::Transaction] {
                view.update(cx, |view, _| match work {
                    Work::Script => start_running(view),
                    _ => leave_transaction_open(view),
                });
                // Told apart: agreeing to stop a script isn't agreeing to undo
                // the transaction it leaves.
                assert_eq!(ws.work_at_stake([id], cx), [(id, work)]);
                assert!(!ws.closing([id], cx).is_empty());
                ws.close_pane(id, window, cx);
                assert!(window.has_active_dialog(cx));
                window.close_all_dialogs(cx);
                ws.close_tab(0, window, cx);
                assert!(window.has_active_dialog(cx));
                window.close_all_dialogs(cx);
                assert!(!ws.may_close(window, cx));
                window.close_all_dialogs(cx);
                let scope = window.window_handle().window_id().as_u64();
                let tab = ws.remote_workspaces(scope, cx)[0].tabs[0].clone();
                assert!(tab.agents.is_empty() && tab.terminals.is_empty());
                assert_eq!(
                    ws.close_remote_tab(&tab.id, window, cx),
                    Err(ErrorCode::NotReady)
                );
                assert!(ws.panes.contains_key(&id));
            }
            ws.confirm_delete_workspace(0, window, cx);
            handle.set(Some(window.window_handle()));
        });
        let mut cx = gpui_kit::VisualTestContext::from_window(shown.get().unwrap(), cx);
        cx.run_until_parked();
        let warning =
            crate::shared::i18n::t("1 transaction is open in a database and will be undone.");
        assert!(cx.debug_bounds(warning).is_some());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The phone can't see edits not yet saved on the desktop: a remote
    /// close keeps such a tab, and asks nothing on the desktop.
    #[gpui::test]
    fn a_remote_close_keeps_a_tab_with_unsaved_edits(cx: &mut TestAppContext) {
        use gentle_core::remote::protocol::ErrorCode;

        use super::super::with_remote_test_workspace;
        use crate::features::workspaces::SavedTab;
        use crate::shared::pane::PaneTree;

        // Missing cwd exercises real startup without launching a backend.
        let root =
            std::env::temp_dir().join(format!("gs-remote-close-unsaved-{}", std::process::id()));
        assert!(!root.exists());
        let agent = SavedTab {
            layout: PaneTree::Leaf(SavedPane {
                kind: PaneKind::Agent,
                cwd: root.clone(),
                path: None,
                session: None,
                browser: None,
                database: None,
            }),
            pinned: false,
            focused: 0,
        };
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            cx.set_reduce_motion(true);
        });
        with_remote_test_workspace(cx, root, vec![agent], move |workspace, window, cx| {
            let scope = window.window_handle().window_id().as_u64();
            let tab = workspace.remote_workspaces(scope, cx)[1].tabs[0].id.clone();
            workspace.start_remote_tab(&tab, window, cx).unwrap();
            let pane = workspace.spaces[1].tabs[0].leaves()[0];
            workspace.panes.get_mut(&pane).unwrap().item.unsaved = Some(std::rc::Rc::new(|_| true));
            let before = workspace.remote_workspaces(scope, cx);
            assert_eq!(
                workspace.close_remote_tab(&tab, window, cx),
                Err(ErrorCode::NotReady)
            );
            assert_eq!(workspace.remote_workspaces(scope, cx), before);
            assert!(workspace.panes.contains_key(&pane));
            assert!(!window.has_active_dialog(cx));
        });
    }

    /// A browser or canvas tab shows its floating agent working, in both
    /// tab presentations, until that agent settles or ends.
    #[cfg(unix)]
    #[gpui::test]
    fn browser_and_canvas_tabs_show_their_floating_agent_working(cx: &mut TestAppContext) {
        use gpui_kit::{Entity, VisualTestContext};
        use pi_rpc::Incoming;
        use serde_json::json;

        use crate::features::{browser::BrowserView, session::SessionView};

        let dir = std::env::temp_dir().join(format!("gs-floating-running-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let canvas_file = dir.join("canvas.json");
        let mut setup = None;
        super::super::stages::tests::with_workspace(cx, |workspace, window, cx| {
            crate::app::integration::register(cx);
            workspace.update(cx, |w, cx| {
                let root = w.space().root.clone();
                w.open_tab(PaneKind::Browser, root, None, None, window, cx);
                let browser = w.focused_pane().unwrap();
                let browser_view = w.browser_view(browser).unwrap();
                let browser_agent =
                    browser_view.update(cx, |view, cx| view.test_manual_pair(window, cx));
                w.subscribe_floating_agent(browser, &browser_agent, window, cx);
                w.open_tab(PaneKind::Canvas, canvas_file, None, None, window, cx);
                let canvas = w.focused_pane().unwrap();
                let canvas_agent = w
                    .canvas_view(canvas)
                    .unwrap()
                    .update(cx, |view, cx| view.test_agent(window, cx));
                w.subscribe_floating_agent(canvas, &canvas_agent, window, cx);
                setup = Some((
                    workspace.clone(),
                    window.window_handle(),
                    browser_view,
                    [(browser, browser_agent), (canvas, canvas_agent)],
                ));
            });
        });
        let (workspace, window, browser_view, agents) = setup.unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        // Horizontal strip and vertical sidebar, for the tab holding `pane`.
        let shown_running = |pane, cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, _| {
                let index = w.space().tabs.iter().position(|t| t.state.contains(&pane));
                let index = index.unwrap();
                let horizontal = w.tab_running(&w.space().tabs[index]);
                let vertical = w.sidebar_tabs(w.current)[index].running;
                assert_eq!(horizontal, vertical);
                horizontal
            })
        };
        let receive = |session: &Entity<SessionView>, event, cx: &mut VisualTestContext| {
            session.update_in(cx, |session, window, cx| {
                session.receive_for_test(vec![Incoming::Event(event)], window, cx);
            });
            cx.run_until_parked();
        };
        let settled = json!({"type": "agent_settled", "aborted": false});
        for (pane, session) in &agents {
            assert!(!shown_running(*pane, &mut cx));
            receive(session, json!({"type": "agent_start"}), &mut cx);
            assert!(shown_running(*pane, &mut cx));
            receive(session, settled.clone(), &mut cx);
            assert!(!shown_running(*pane, &mut cx));
        }
        let (browser, session) = &agents[0];
        receive(session, json!({"type": "agent_start"}), &mut cx);
        assert!(shown_running(*browser, &mut cx));
        browser_view.update_in(&mut cx, BrowserView::end_agent);
        cx.run_until_parked();
        assert!(!shown_running(*browser, &mut cx));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
