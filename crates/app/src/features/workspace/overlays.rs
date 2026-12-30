//! Screens drawn over the workspace: palette, settings, providers, sessions,
//! usage, memory, profiles, onboarding; and the surge. Floating web and
//! device cards live in `stages.rs`.

use super::*;
use crate::features::remote::{root_workspace, workspace_windows};
use gpui_kit::base::Root;

/// What a palette command changes inside a workspace, where it must be seen:
/// the rest opens a screen or asks something over either place, or goes to a
/// tab by itself.
fn acts_on_workspace(action: &PaletteAction) -> bool {
    matches!(
        action,
        PaletteAction::Agents
            | PaletteAction::SessionProfile
            | PaletteAction::NewSession
            | PaletteAction::Command(_)
            | PaletteAction::Screen(Screen::Agents | Screen::Jobs)
            | PaletteAction::Devices
            | PaletteAction::NewTab
            | PaletteAction::NewBrowserCard
            | PaletteAction::BrowserCard { .. }
            | PaletteAction::TilePane
            | PaletteAction::SplitRight
            | PaletteAction::SplitDown
            | PaletteAction::ClosePane
            | PaletteAction::ToggleSidebar
            | PaletteAction::SetTabLayout(_)
    )
}

impl Workspace {
    // ── Screens ─────────────────────────────────────────────────────────────

    /// Drop the old screen before a replacement takes focus. Start from the
    /// same focus as a fresh open so the old screen cannot strand the keyboard.
    pub(super) fn prepare_overlay_replacement(&mut self, window: &mut Window, cx: &mut App) {
        if self.overlay.take().is_some() {
            self.focus_active(window, cx);
        }
    }

    /// Open the switcher on `category`; the same shortcut again closes it, the
    /// other one changes category.
    pub(super) fn open_palette(
        &mut self,
        category: Category,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root().map(Path::to_path_buf) else {
            return;
        };
        if let Some((Overlay::Palette(view), _)) = &self.overlay {
            if view.read(cx).category() == category {
                self.close_overlay(window, cx);
            } else {
                view.update(cx, |view, cx| view.set_category(category, window, cx));
            }
            return;
        }
        // Before the switcher takes the keyboard from the card.
        let browser_card = self.focused_card(window, cx);
        self.start_active_session(window, cx);
        let commands = self
            .active_session()
            .map(|t| t.read(cx).commands())
            .unwrap_or_default();
        let workspaces = self.workspace_rows();
        let input = PaletteInput {
            commands,
            workspaces,
            root,
            category,
            tab_layout: self.tab_layout,
            browser_card,
        };
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| PaletteView::new(input, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &PaletteEvent, window, cx| match event {
                PaletteEvent::Close => this.close_overlay(window, cx),
                PaletteEvent::Run(PaletteAction::RenameWorkspace { index, name }) => {
                    // Renaming happens in place; the switcher stays open.
                    this.rename_workspace(*index, name.clone(), cx);
                }
                PaletteEvent::Run(action) => {
                    this.close_overlay(window, cx);
                    this.run_palette_action(action.clone(), window, cx);
                }
            },
        );
        self.overlay = Some((Overlay::Palette(view), subscription));
        cx.notify();
    }

    /// Every workspace as the switcher lists it, with what its agents do.
    pub(super) fn workspace_rows(&self) -> Vec<WorkspaceRow> {
        self.spaces
            .iter()
            .enumerate()
            .map(|(index, space)| WorkspaceRow {
                index,
                name: space.name.clone(),
                tabs: space.tabs.len(),
                current: index == self.current,
                activity: self.space_activity(space),
            })
            .collect()
    }

    pub(super) fn run_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let needs_agent = matches!(
            action,
            PaletteAction::Agents
                | PaletteAction::SessionProfile
                | PaletteAction::NewSession
                | PaletteAction::Command(_)
                | PaletteAction::Screen(_)
        );
        if needs_agent {
            self.ensure_agent_built(window, cx);
        }
        if acts_on_workspace(&action) {
            self.show_projects(cx);
        }
        let tab = self.active_session();
        match action {
            PaletteAction::Providers => self.open_providers(window, cx),
            PaletteAction::Sessions => self.open_sessions(window, cx),
            PaletteAction::Profiles => self.open_profiles(window, cx),
            PaletteAction::SessionProfile => {
                if let Some(session) = tab {
                    let pane = self
                        .panes
                        .iter()
                        .find(|(_, pane)| pane.session.as_ref() == Some(&session))
                        .map(|(id, _)| *id);
                    if let Some(pane) = pane {
                        self.reveal_pane(pane, window, cx);
                    }
                    session.update(cx, |session, cx| {
                        session.ensure_started(window, cx);
                        session.open_profile_picker(window, cx);
                    });
                }
            }
            PaletteAction::Database => self.show_database(window, cx),
            PaletteAction::Usage => self.open_usage(window, cx),
            PaletteAction::OsdyPal => self.open_osdy_pal(window, cx),
            PaletteAction::WhatsNew => self.open_whats_new(window, cx),
            PaletteAction::Docs => self.open_docs(window, cx),
            PaletteAction::History => {
                if let Some(cwd) = self.active_cwd(cx) {
                    self.open_history(cwd, window, cx);
                }
            }
            PaletteAction::Devices => self.devices.update(cx, |panel, cx| panel.show(cx)),
            PaletteAction::Settings => self.open_settings(window, cx),
            PaletteAction::Setup => self.open_onboarding(None, window, cx),
            PaletteAction::Welcome => self.open_welcome(None, window, cx),
            PaletteAction::InstallGsd => self.install_gsd(window, cx),
            PaletteAction::OpenExplorer => self.open_explorer(window, cx),
            PaletteAction::NewTab => self.on_new_tab(&NewTab, window, cx),
            PaletteAction::NewWorktree => {
                if let Some(cwd) = self.active_cwd(cx) {
                    self.open_create_worktree(cwd, None, window, cx);
                }
            }
            PaletteAction::NewTerminalTab => self.on_new_terminal_tab(&NewTerminalTab, window, cx),
            PaletteAction::NewCanvasTab => self.on_new_canvas_tab(&NewCanvasTab, window, cx),
            PaletteAction::NewBrowserTab => self.open_browser_tab(window, cx),
            PaletteAction::Office => self.open_office(None, window, cx),
            PaletteAction::NewBrowserCard => self.open_blank_card(window, cx),
            PaletteAction::TilePane => self.tile(None, window, cx),
            PaletteAction::SplitRight => self.split(SplitAxis::Horizontal, None, window, cx),
            PaletteAction::SplitDown => self.split(SplitAxis::Vertical, None, window, cx),
            PaletteAction::NewAgentPane => self.split_with_kind(PaneKind::Agent, window, cx),
            PaletteAction::NewTerminalPane => self.split_with_kind(PaneKind::Terminal, window, cx),
            PaletteAction::ClosePane => self.on_close_pane(&ClosePane, window, cx),
            PaletteAction::ReopenClosed => self.reopen_closed(window, cx),
            PaletteAction::ToggleSidebar => self.request_sidebar(cx),
            PaletteAction::SetTabLayout(layout) => self.set_tab_layout(layout, cx),
            PaletteAction::Agents => {
                if let Some(session) = tab {
                    // Agents is rendered inside its owning session, not as a
                    // workspace overlay. Reveal that pane before opening it:
                    // active_session can fall back to an agent in another tab.
                    let pane = self
                        .panes
                        .iter()
                        .find(|(_, pane)| pane.session.as_ref() == Some(&session))
                        .map(|(id, _)| *id);
                    if let Some(pane) = pane {
                        self.reveal_pane(pane, window, cx);
                    }
                    session.update(cx, |s, cx| {
                        s.ensure_started(window, cx);
                        s.open_agents_panel(AgentsTab::Agents, cx);
                    });
                    cx.notify();
                } else {
                    window.push_notification(
                        Notification::info(crate::shared::i18n::t(
                            "Open an agent tab first to view its agents and jobs.",
                        )),
                        cx,
                    );
                }
            }
            PaletteAction::NewSession => {
                if let Some(tab) = tab {
                    tab.update(cx, |s, cx| s.new_session(window, cx));
                }
            }
            PaletteAction::Command(name) => {
                if let Some(tab) = tab {
                    tab.update(cx, |s, cx| s.run_prompt(format!("/{name}"), cx));
                }
            }
            PaletteAction::Screen(screen) => self.open_screen(screen, tab, window, cx),
            PaletteAction::SwitchWorkspace(index) => self.switch_workspace(index, window, cx),
            PaletteAction::RenameWorkspace { index, name } => {
                self.rename_workspace(index, name, cx)
            }
            PaletteAction::DeleteWorkspace(index) => {
                self.confirm_delete_workspace(index, window, cx)
            }
            PaletteAction::CreateWorkspace {
                name,
                pick_folder: false,
            } => {
                if let Some(root) = self.active_cwd(cx) {
                    self.create_workspace(Some(name), root, window, cx);
                }
            }
            PaletteAction::CreateWorkspace {
                name,
                pick_folder: true,
            } => self.pick_workspace_folder(Some(name), window, cx),
            PaletteAction::OpenFile(path) => self.open_file(path, window, cx),
            PaletteAction::SwitchBranch(branch) => self.confirm_switch_branch(branch, window, cx),
            PaletteAction::BrowserCard { stage, command } => {
                self.run_card_command(stage, command, window, cx)
            }
        }
    }

    /// The folder explorer (⌘O / Ctrl+O), from the focused pane's folder.
    pub(super) fn open_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((Overlay::Explorer(_), _)) = &self.overlay {
            self.close_overlay(window, cx);
            return;
        }
        let Some(dir) = self.active_cwd(cx) else {
            if self.overlay.is_none() {
                self.pick_workspace_folder(None, window, cx);
            }
            return;
        };
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| ExplorerView::new(dir, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &ExplorerEvent, window, cx| {
                this.close_overlay(window, cx);
                match event {
                    ExplorerEvent::OpenAgent(folder) => {
                        if this.show_folder(folder.clone(), window, cx) {
                            this.open_default_agent(window, cx);
                        }
                    }
                    ExplorerEvent::OpenTerminal(folder) => {
                        // Its terminal is the new workspace's first tab.
                        this.show_folder(folder.clone(), window, cx);
                        this.open_tab(PaneKind::Terminal, folder.clone(), None, None, window, cx);
                    }
                    ExplorerEvent::OpenFile(path) => this.open_file(path.clone(), window, cx),
                    ExplorerEvent::Close => {}
                }
            },
        );
        self.overlay = Some((Overlay::Explorer(view), subscription));
        cx.notify();
    }

    /// Show the workspace rooted at `folder`, creating it; whether it was
    /// created, so the caller opens its first tab (`open_default_agent`
    /// unless it opens another). `ocd <folder>` and the explorer land here.
    pub(super) fn show_folder(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let folder = workspaces::root_key(folder);
        let (index, created) =
            match workspaces::find_root(self.spaces.iter().map(|s| &s.root), &folder) {
                Some(index) => (index, false),
                None => (self.push_space(None, folder), true),
            };
        self.switch_workspace(index, window, cx);
        created
    }

    /// Palette → Install `ocd` command; the result arrives as a notification.
    fn install_gsd(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::platform::gsd::install() })
                .await;
            let _ = cx.update(|window, cx| {
                let note = match result {
                    Ok(message) => Notification::success(message),
                    Err(message) => Notification::error(message),
                };
                window.push_notification(note, cx);
            });
        })
        .detach();
    }

    /// Play an effort level's surge over the window; another change
    /// restarts it at the new level.
    pub(super) fn play_surge(
        &mut self,
        level: crate::shared::surge::Level,
        cx: &mut Context<Self>,
    ) {
        self.surge_runs += 1;
        let run = self.surge_runs;
        self.surge = Some((run, std::time::Instant::now(), level));
        self._surge_end = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(level.duration()).await;
            let _ = this.update(cx, |this, cx| {
                if this.surge.is_some_and(|(playing, _, _)| playing == run) {
                    this.surge = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// The Agents window of `session` (else the active one), on `tab`.
    fn open_agents_window(
        &mut self,
        tab: AgentsTab,
        session: Option<Entity<SessionView>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = session.or_else(|| self.active_session()) {
            session.update(cx, |s, cx| s.open_agents_panel(tab, cx));
        }
    }

    /// The native screen of a terminal-only Gentle Shell command; `session`
    /// is the agent it concerns (the one that ran it, else the active one).
    pub(super) fn open_screen(
        &mut self,
        screen: Screen,
        session: Option<Entity<SessionView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match screen {
            Screen::Usage => self.open_usage(window, cx),
            Screen::Stats => {
                self.open_usage(window, cx);
                if let Some((Overlay::Usage(view), _)) = &self.overlay {
                    view.update(cx, |view, cx| view.show_stats(cx));
                }
            }
            Screen::Agents => self.open_agents_window(AgentsTab::Agents, session, cx),
            // Background jobs are the Jobs tab of the Agents window.
            Screen::Jobs => self.open_agents_window(AgentsTab::Jobs, session, cx),
            Screen::Profiles => self.open_profiles(window, cx),
            Screen::Palette => {
                self.close_overlay(window, cx);
                self.open_palette(Category::Commands, window, cx);
            }
            Screen::Changes => {
                let cwd = match &session {
                    Some(session) => Some(session.read(cx).cwd().clone()),
                    None => self.active_cwd(cx),
                };
                if let Some(cwd) = cwd {
                    self.close_overlay(window, cx);
                    self.open_review(cwd, window, cx);
                }
            }
        }
    }

    /// Reuse the window's Office, even when it is a lazy restored tab.
    pub(super) fn open_office(
        &mut self,
        workspace: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.spaces.iter().enumerate().find_map(|(space, item)| {
            let tab = item.tabs.iter().position(|tab| {
                if let Some(saved) = tab.state.unbuilt() {
                    saved
                        .layout
                        .leaves()
                        .iter()
                        .any(|pane| pane.kind == PaneKind::Office)
                } else {
                    tab.leaves()
                        .into_iter()
                        .any(|id| self.pane_kind(id) == Some(PaneKind::Office))
                }
            })?;
            Some((space, tab))
        });
        if let Some((space, tab)) = open {
            if space == self.current {
                self.activate(tab, window, cx);
            } else {
                self.spaces[space].active = tab;
                self.switch_workspace(space, window, cx);
            }
        } else if let Some(space) = workspace {
            self.open_workspace_tab(space, PaneKind::Office, window, cx);
        } else if let Some(cwd) = self.active_cwd(cx) {
            self.open_tab(PaneKind::Office, cwd, None, None, window, cx);
        }
    }

    /// The review screen of the repository `cwd` is in, as a modal over the
    /// window (Esc closes it).
    pub(super) fn open_review(
        &mut self,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| ReviewView::new(cwd, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &ReviewEvent, window, cx| match event {
                ReviewEvent::Close => this.close_overlay(window, cx),
                // Opened like the Files sidebar opens it, once the review
                // is out of the way.
                ReviewEvent::OpenFile(path) => {
                    this.close_overlay(window, cx);
                    this.open_file(path.clone(), window, cx);
                }
            },
        );
        // Focused, so Esc reaches the workspace's CloseOverlay through it.
        view.focus_handle(cx).focus(window, cx);
        self.overlay = Some((Overlay::Review(view), subscription));
        cx.notify();
    }

    /// The window's active agent tab (`active_session`) is the one the
    /// sessions screen asks to list and switch, when its Gentle Shell offers
    /// it; its backend is started (probe included) first.
    pub(crate) fn open_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_active_session(window, cx);
        let Some(cwd) = self.active_cwd(cx) else {
            return;
        };
        let session = self.active_session();
        let current = session.as_ref().and_then(|t| t.read(cx).session_file());
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| SessionsView::new(cwd, current, session, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &SessionsEvent, window, cx| match event {
                SessionsEvent::Close => this.close_overlay(window, cx),
                SessionsEvent::NewSession => {
                    this.close_overlay(window, cx);
                    if let Some(tab) = this.active_session() {
                        tab.update(cx, |s, cx| s.new_session(window, cx));
                    }
                }
                SessionsEvent::Open { path, cwd } => {
                    this.close_overlay(window, cx);
                    let path = path.clone();
                    if Some(cwd) == this.active_cwd(cx).as_ref() {
                        if let Some(tab) = this.active_session() {
                            let weak = tab.downgrade();
                            let retry = path.clone();
                            let asked = tab.update(cx, |s, cx| {
                                s.ask_before_session_change(cx, move |_, cx| {
                                    let _ =
                                        weak.update(cx, |s, cx| s.open_session(retry.clone(), cx));
                                })
                            });
                            if !asked {
                                tab.update(cx, |s, cx| s.open_session(path, cx));
                            }
                        }
                    } else {
                        this.open_tab(PaneKind::Agent, cwd.clone(), None, Some(path), window, cx);
                    }
                }
            },
        );
        self.overlay = Some((Overlay::Sessions(view), subscription));
        cx.notify();
    }

    /// Osdy Office's New session: a new agent in this project, in its own tab.
    /// Office stays shown, with the new session chosen.
    pub(crate) fn new_office_session(
        &mut self,
        office: WeakEntity<OfficeView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(root) = self.root().map(Path::to_path_buf) {
            let id = self.add_office_agent(root, None, window, cx);
            cx.defer(move |cx| {
                let _ = office.update(cx, |office, cx| office.show_office(id, cx));
            });
        }
    }

    /// Osdy Office's Resume session: this project's history. It has no agent
    /// tab to switch, unlike [`Self::open_sessions`], so the app reads the
    /// files and the chosen session gets a tab of its own.
    pub(crate) fn open_office_sessions(
        &mut self,
        office: WeakEntity<OfficeView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root().map(Path::to_path_buf) else {
            return;
        };
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| SessionsView::new(root, None, None, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &SessionsEvent, window, cx| {
                this.close_overlay(window, cx);
                match event {
                    SessionsEvent::Close => {}
                    SessionsEvent::NewSession => {
                        this.new_office_session(office.clone(), window, cx)
                    }
                    SessionsEvent::Open { path, cwd } => this.resume_office_session(
                        path.clone(),
                        cwd.clone(),
                        office.clone(),
                        window,
                        cx,
                    ),
                }
            },
        );
        self.overlay = Some((Overlay::Sessions(view), subscription));
        cx.notify();
    }

    /// Choose in `office` the session saved in `path`, opening it here unless
    /// a window has it open: two agents would write the same file.
    fn resume_office_session(
        &mut self,
        path: PathBuf,
        cwd: PathBuf,
        office: WeakEntity<OfficeView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, own) = (cx.entity(), window.window_handle());
        // Every window can be read once this one's update ends.
        cx.defer(move |cx| {
            // A running floating agent goes first, and one yet to open last:
            // it isn't writing while another has the session.
            let floating = |live, cx: &mut App| {
                Self::find_in_windows(cx, |ws, window, cx| {
                    ws.reveal_floating_file(&path, live, window, cx)
                        .then_some(())
                })
                .is_some()
            };
            if floating(true, cx) {
                return;
            }
            let open =
                Self::find_in_windows(cx, |ws, window, cx| ws.start_office_file(&path, window, cx));
            if open.is_none() && floating(false, cx) {
                return;
            }
            let id = open.or_else(|| {
                own.update(cx, |_, window, cx| {
                    this.update(cx, |ws, cx| {
                        ws.add_office_agent(cwd, Some(path), window, cx)
                    })
                })
                .ok()
            });
            if let Some(id) = id {
                let _ = office.update(cx, |office, cx| office.show_office(id, cx));
            }
        });
    }

    /// The first answer of a window's workspace. Not from inside an update of
    /// one of them.
    fn find_in_windows<R>(
        cx: &mut App,
        mut ask: impl FnMut(&mut Self, &mut Window, &mut Context<Self>) -> Option<R>,
    ) -> Option<R> {
        workspace_windows(cx).into_iter().find_map(|handle| {
            handle
                .update(cx, |root, window, cx| {
                    let workspace = root_workspace(root.downcast::<Root>().ok()?.read(cx))?;
                    workspace.update(cx, |ws, cx| ask(ws, window, cx))
                })
                .ok()
                .flatten()
        })
    }

    /// Show the canvas or browser of this window whose floating agent, which
    /// has no office, has the session saved in `file`; whether there is one.
    /// `live`: it runs already. Otherwise, the pane keeps the session for the
    /// agent it opens next, and a notice says so.
    fn reveal_floating_file(
        &mut self,
        file: &Path,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let has = |open: Option<PathBuf>| open.is_some_and(|open| same_file(&open, file));
        if !live {
            let restored = self.spaces.iter().enumerate().find_map(|(space, item)| {
                let tab = item.tabs.iter().position(|tab| {
                    tab.state.unbuilt().is_some_and(|saved| {
                        (saved.layout.leaves().into_iter())
                            .any(|pane| pane.kind != PaneKind::Agent && has(pane.session))
                    })
                })?;
                Some((space, tab))
            });
            if let Some((space, tab)) = restored {
                self.ensure_tab_built(space, tab, window, cx);
            }
        }
        let pane = self.panes.iter().find_map(|(id, pane)| {
            let open = match pane.floating_agent(cx) {
                Some(agent) => agent.read(cx).session_file(),
                None if live || pane.session.is_some() => None,
                None => pane.session_file.clone(),
            };
            has(open).then_some(*id)
        });
        let Some(pane) = pane else {
            return false;
        };
        window.activate_window();
        self.reveal_pane(pane, window, cx);
        if let Some(canvas) = self.canvas_view(pane) {
            canvas.update(cx, |view, cx| view.reveal_existing_agent(window, cx));
        } else if let Some(browser) = self.browser_view(pane) {
            browser.update(cx, |view, cx| view.reveal_existing_agent(window, cx));
        }
        if self.closing_agent(pane, cx).is_none() {
            window.push_notification(
                Notification::info(t(
                    "This pane's agent has that session. Open the agent here, or close the pane to resume it in Office.",
                )),
                cx,
            );
        }
        true
    }

    /// The office of the session saved in `file`, when an agent tab of this
    /// window has it. A restored tab starts, without being shown.
    fn start_office_file(
        &mut self,
        file: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let window_id = window.window_handle().window_id().as_u64();
        let live = |ws: &Self, cx: &App| {
            ws.sessions().into_iter().find(|session| {
                let open = session.read(cx).session_file();
                open.is_some_and(|open| same_file(&open, file))
            })
        };
        if let Some(session) = live(self, cx) {
            session.update(cx, |session, cx| session.ensure_started(window, cx));
            return Some(Self::office_of(&session, cx));
        }
        let (tab, saved) = self
            .spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .find_map(|tab| {
                let (place, _) = Self::saved_agents(window_id, tab).find(|(_, pane)| {
                    (pane.session.as_ref()).is_some_and(|open| same_file(open, file))
                })?;
                Some((tab_id(window_id, tab.id), SwappedOffices::at(&place, cx)))
            })?;
        // One that can't start here keeps its office, which says to open it.
        let _ = self.start_remote_tab(&tab, window, cx);
        Some(live(self, cx).map_or(saved, |session| Self::office_of(&session, cx)))
    }

    /// A started agent in a new tab at the end of this project's, without
    /// showing it; its office.
    fn add_office_agent(
        &mut self,
        cwd: PathBuf,
        resume: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        let pane = self.new_agent_pane(cwd, None, resume, false, window, cx);
        self.append_pane_tab(self.current, pane);
        let session = self.panes[&pane].session.clone().expect("an agent pane");
        session.update(cx, |session, cx| session.ensure_started(window, cx));
        self.schedule_save(cx);
        cx.notify();
        Self::office_of(&session, cx)
    }

    fn office_of(session: &Entity<SessionView>, cx: &App) -> String {
        let id = session.read(cx).office_id().map(str::to_owned);
        id.unwrap_or_else(|| Self::remote_agent_id(session))
    }

    pub(super) fn open_manual_editor(
        &mut self,
        id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::browser::manual_editor::ManualEditor;

        let Some(browser) = self.browser_view(id) else {
            return;
        };
        if browser.read(cx).has_embedded_manual_editor() {
            return;
        }
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| ManualEditor::new(&browser, window, cx));
        window.focus(&view.read(cx).focus_handle(cx), cx);
        self.show_manual_editor(view, window, cx);
    }

    pub(super) fn open_manual_step(
        &mut self,
        id: PaneId,
        step: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::browser::manual_editor::ManualEditor;

        let Some(browser) = self.browser_view(id) else {
            return;
        };
        let Some(storyboard) = browser.read(cx).embedded_manual_editor() else {
            return;
        };
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| {
            let mut view = ManualEditor::new(&browser, window, cx).returning_to(storyboard);
            view.begin_step(step, window, cx);
            view
        });
        self.show_manual_editor(view, window, cx);
    }

    fn show_manual_editor(
        &mut self,
        view: Entity<crate::features::browser::manual_editor::ManualEditor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::browser::manual_editor::ManualEditorEvent;
        let subscription =
            cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                ManualEditorEvent::Close => this.close_overlay(window, cx),
            });
        self.overlay = Some((Overlay::ManualEditor(view), subscription));
        cx.notify();
    }

    pub(super) fn open_codex_accounts(
        &mut self,
        pane: PaneId,
        session: &Entity<SessionView>,
        feed: gentle_core::codex_accounts::Feed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = session.downgrade();
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| AccountsView::new(feed, session, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &PickerEvent, window, cx| {
                if !matches!(event, PickerEvent::ViewUsage(_)) {
                    this.close_overlay(window, cx);
                }
                // Never redirect the selection to whichever tab is active now.
                if !this.panes.contains_key(&pane) {
                    return;
                }
                let _ = owner.update(cx, |session, cx| match event {
                    PickerEvent::Close => {}
                    PickerEvent::Command(command) | PickerEvent::ViewUsage(command) => {
                        session.run_codex_account_command(command.clone(), cx)
                    }
                    PickerEvent::InvalidName => session.codex_account_error(
                        crate::shared::i18n::t(
                            "This Codex account name cannot be selected here. Use Manage accounts…",
                        )
                        .into(),
                        cx,
                    ),
                });
            },
        );
        self.overlay = Some((Overlay::CodexAccounts(view), subscription));
        cx.notify();
    }

    pub(super) fn open_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_active_session(window, cx);
        let Some(cwd) = self.active_cwd(cx) else {
            return;
        };
        let models = self
            .active_session()
            .map(|t| ProfilesView::session_models(&t, cx))
            .unwrap_or_default();
        let session = self.active_session();
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| ProfilesView::new(cwd, models, session, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &ProfilesEvent, window, cx| match event {
                ProfilesEvent::Close => this.close_overlay(window, cx),
                event => {
                    if let Some(tab) = this.active_session() {
                        forward_to_session(&tab, event, cx);
                    }
                }
            },
        );
        self.overlay = Some((Overlay::Profiles(view), subscription));
        cx.notify();
    }

    /// An app update now available, listed in the bell once per version.
    pub(super) fn announce_update(&mut self, cx: &mut Context<Self>) {
        use crate::features::app_update::{AppUpdate, Status};
        let Some(Status::Available(release)) =
            cx.try_global::<AppUpdate>().map(|update| &update.status)
        else {
            return;
        };
        if self.announced_update.as_ref() == Some(&release.version) {
            return;
        }
        let version = release.version.clone();
        let message = crate::shared::i18n::t("Osdy Code Desktop {version} is available")
            .replace("{version}", &version);
        self.announced_update = Some(version);
        self.notices.update(cx, |store, cx| {
            let now = std::time::Instant::now();
            store.alert(
                gentle_core::transcript::NoticeLevel::Info,
                message,
                "Osdy Code Desktop".into(),
                None,
                now,
            );
            cx.notify();
        });
    }

    /// Configuration on its Updates page, for the title-bar update pill.
    pub(super) fn open_app_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(SettingsPage::Updates, window, cx);
    }

    pub(super) fn open_osdy_pal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_page(SettingsPage::OsdyPal, window, cx);
    }

    /// Configuration › Devices (Osdy Code Go), from the title bar's menu.
    pub(super) fn open_remote_devices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_page(SettingsPage::RemoteAccess, window, cx);
    }

    /// Shows `page`, in the Configuration already open or a new one.
    fn open_settings_page(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((Overlay::Settings(view), _)) = &self.overlay {
            view.update(cx, |view, cx| view.navigate_to(page, cx));
        } else {
            self.open_settings_at(page, window, cx);
        }
    }

    pub(crate) fn companion(&self) -> Entity<crate::features::pets::PetOverlay> {
        self.pet.clone()
    }

    /// Configuration's update status is asked of the window's active agent
    /// tab when its Gentle Shell reports it.
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(SettingsPage::General, window, cx);
    }

    fn open_settings_at(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_active_session(window, cx);
        let cwd = self.setup_cwd(cx);
        let session = self.active_session();
        let workspace = cx.entity();
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| SettingsView::new(cwd, workspace, self, session, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, view, event: &SettingsEvent, window, cx| match event {
                SettingsEvent::Close => this.close_overlay(window, cx),
                SettingsEvent::PageChanged => cx.notify(),
                SettingsEvent::TabLayoutChanged(layout) => this.set_tab_layout(*layout, cx),
                SettingsEvent::SidebarCompactChanged(compact) => {
                    this.set_sidebar_compact(*compact, cx);
                }
                SettingsEvent::FilesSidebarStyleChanged(style) => {
                    use crate::features::settings::FilesSidebarStyle;
                    this.set_files_sidebar_style(
                        *style != FilesSidebarStyle::Hidden,
                        *style == FilesSidebarStyle::IconRail,
                        cx,
                    );
                }
                SettingsEvent::OpenProfiles => this.open_profiles(window, cx),
                SettingsEvent::Changed => {
                    for tab in this.sessions() {
                        tab.update(cx, |session, cx| session.reload_models(window, cx));
                    }
                }
                SettingsEvent::DevicesChanged(prefs) => {
                    let prefs = *prefs;
                    crate::features::devices::hub(cx)
                        .update(cx, |hub, cx| hub.set_prefs(prefs, cx));
                    pi_rpc::set_system_prompt(crate::features::devices::agent_instructions(prefs));
                    if !prefs.enabled {
                        this.devices.update(cx, |panel, cx| panel.hide(cx));
                    }
                    cx.notify();
                }
                SettingsEvent::MusicChanged => {
                    this.music.update(cx, |music, cx| music.refresh(cx));
                }
                SettingsEvent::BackendUpdated => {
                    for tab in this.sessions() {
                        tab.update(cx, |session, cx| session.restart_for_update(window, cx));
                    }
                }
                SettingsEvent::Setup(event) => {
                    let usable = view.read(cx).setup_usable(cx);
                    this.on_setup_event(event, usable, window, cx);
                }
                SettingsEvent::ShellCommand(text) => {
                    let view = view.downgrade();
                    use crate::shared::i18n::Message;
                    let report = move |result, cx: &mut App| {
                        let _ = view.update(cx, |view, cx| view.shell_done(result, cx));
                    };
                    match this.active_session() {
                        Some(session) => session.update(cx, |session, cx| {
                            session.run_extension_command(text.clone(), cx, move |result, cx| {
                                report(result.map_err(Message::raw), cx);
                            })
                        }),
                        None => report(
                            Err(Message::new(
                                "Open an agent tab first: Gentle Shell applies this setting.",
                            )),
                            cx,
                        ),
                    }
                }
            },
        );
        view.update(cx, |view, cx| view.navigate_to(page, cx));
        self.overlay = Some((Overlay::Settings(view), subscription));
        cx.notify();
    }

    /// Where an open agent tab found the docs skill, if any did.
    pub(super) fn docs_skill_dir(&self, cx: &App) -> Option<PathBuf> {
        self.active_session()
            .into_iter()
            .chain(self.sessions())
            .find_map(|s| s.read(cx).skill_dir(crate::features::docs::SKILL))
    }

    pub(super) fn open_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root().map(Path::to_path_buf) else {
            return;
        };
        let skill = self.docs_skill_dir(cx);
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| DocsView::new(root.clone(), skill, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &DocsEvent, window, cx| match event {
                DocsEvent::Close => this.close_overlay(window, cx),
                DocsEvent::Run(prompt) => {
                    this.close_overlay(window, cx);
                    this.open_tab(
                        PaneKind::Agent,
                        root.clone(),
                        Some(prompt.clone()),
                        None,
                        window,
                        cx,
                    );
                }
                DocsEvent::Open(path) => {
                    this.close_overlay(window, cx);
                    this.open_file(path.clone(), window, cx);
                }
            },
        );
        self.overlay = Some((Overlay::Docs(view), subscription));
        cx.notify();
    }

    /// The Memory screen for `cwd`'s project, or on `target`'s project and
    /// memory (a session's Engram status).
    pub(super) fn open_memory(
        &mut self,
        cwd: PathBuf,
        target: gentle_core::engram::MemoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| MemoryView::new(cwd, target, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &MemoryEvent, window, cx| match event {
                MemoryEvent::Close => this.close_overlay(window, cx),
            },
        );
        self.overlay = Some((Overlay::Memory(view), subscription));
        cx.notify();
    }

    pub(super) fn on_open_whats_new(
        &mut self,
        _: &OpenWhatsNew,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_whats_new(window, cx);
    }

    /// Offers, once, the update the startup check found: after startup's own
    /// screens, with no overlay or dialog over the window. Download & install
    /// starts it (the title-bar pill shows the progress), Skip this version
    /// skips it, Not now leaves it in the title bar.
    pub(super) fn maybe_offer_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::features::app_update;
        if !self.startup_settled
            || self.overlay.is_some()
            || whats_new::auto_pending(cx)
            || window.has_active_dialog(cx)
        {
            return;
        }
        let Some(release) = app_update::take_startup_offer(cx) else {
            return;
        };
        let version = release.version;
        window.open_dialog(cx, move |dialog, _, _| {
            let (skip, install) = (version.clone(), version.clone());
            dialog
                .title(t("Update available"))
                .child(
                    t("Osdy Code Desktop {version} is available. Download and install it now?")
                        .replace("{version}", &version),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .justify_end()
                        .child(ui::click_through(
                            Button::new("app-update-offer-skip")
                                .ghost()
                                .small()
                                .label(t("Skip this version")),
                            true,
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                if app_update::offers(&skip, cx) {
                                    app_update::skip(cx);
                                }
                            },
                        ))
                        .child(ui::click_through(
                            Button::new("app-update-offer-later")
                                .secondary()
                                .small()
                                .label(t("Not now")),
                            true,
                            |_, window, cx| window.close_dialog(cx),
                        ))
                        .child(ui::click_through(
                            Button::new("app-update-offer-install")
                                .primary()
                                .small()
                                .icon(Icon::new(IconName::ArrowDown))
                                .label(t("Download & install")),
                            true,
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                if app_update::offers(&install, cx) {
                                    app_update::install(cx);
                                }
                            },
                        )),
                )
        });
    }

    pub(super) fn maybe_open_whats_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_none() && whats_new::auto_pending(cx) {
            self.open_whats_new(window, cx);
        }
    }

    pub(super) fn open_whats_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resume_welcome.is_some()
            || matches!(
                &self.overlay,
                Some((
                    Overlay::Welcome(_) | Overlay::Onboarding(_) | Overlay::WhatsNew(_),
                    _
                ))
            )
            || !cx.has_global::<whats_new::State>()
        {
            return;
        }
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| WhatsNewView::new(window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, _, _: &whats_new::Close, window, cx| {
                this.close_overlay(window, cx);
            },
        );
        self.overlay = Some((Overlay::WhatsNew(view), subscription));
        cx.notify();
    }

    pub(super) fn open_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The Subscription tab reads through the active agent's RPC slice, so
        // its backend must be started (probe included) before it is opened.
        self.start_active_session(window, cx);
        let session = self.active_session();
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| UsageView::new(window, cx, session));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &UsageEvent, window, cx| match event {
                UsageEvent::Close => this.close_overlay(window, cx),
            },
        );
        self.overlay = Some((Overlay::Usage(view), subscription));
        cx.notify();
    }

    pub(super) fn open_providers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = self.setup_cwd(cx);
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| ProvidersView::new(cwd, window, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &ProvidersEvent, window, cx| match event {
                ProvidersEvent::Close => {
                    this.close_overlay(window, cx);
                    // Signed in from the welcome screen: back to its sequence.
                    if let Some(view) = this.resume_welcome.take() {
                        this.attach_welcome(view, window, cx);
                    }
                }
                ProvidersEvent::Changed => {
                    for tab in this.sessions() {
                        tab.update(cx, |session, cx| session.reload_credentials(window, cx));
                    }
                }
                ProvidersEvent::Terminal(cwd, command) => {
                    this.close_overlay(window, cx);
                    this.open_setup_terminal(cwd.clone(), command.clone(), window, cx);
                }
            },
        );
        self.overlay = Some((Overlay::Providers(view), subscription));
        cx.notify();
    }

    /// The onboarding screen; `probe` is a look at the machine already taken.
    pub(super) fn open_onboarding(
        &mut self,
        probe: Option<Probe>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_overlay_replacement(window, cx);
        let view = cx.new(|cx| OnboardingView::new(probe, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, view, event: &OnboardingEvent, window, cx| {
                let usable = view.read(cx).usable();
                this.on_setup_event(event, usable, window, cx);
            },
        );
        self.overlay = Some((Overlay::Onboarding(view), subscription));
        cx.notify();
    }

    /// The first-run welcome screen; `probe` is a look at the machine already
    /// taken. ⌘K → "Welcome screen" shows it again.
    pub(super) fn open_welcome(
        &mut self,
        probe: Option<Probe>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resume_welcome = None;
        let view = cx.new(|cx| WelcomeView::new(probe, cx));
        self.attach_welcome(view, window, cx);
    }

    /// Show `view` (new, or back from Providers) and route its events.
    pub(super) fn attach_welcome(
        &mut self,
        view: Entity<WelcomeView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subscription = cx.subscribe_in(
            &view,
            window,
            |this, view, event: &WelcomeEvent, window, cx| match event {
                WelcomeEvent::Close => this.close_overlay(window, cx),
                // Providers takes the window; closing it returns to the welcome.
                WelcomeEvent::Setup(OnboardingEvent::SignIn) => {
                    this.resume_welcome = Some(view.clone());
                    this.close_overlay(window, cx);
                    this.open_providers(window, cx);
                }
                WelcomeEvent::Setup(event) => {
                    let usable = view.read(cx).usable(cx);
                    this.on_setup_event(event, usable, window, cx);
                }
            },
        );
        self.prepare_overlay_replacement(window, cx);
        view.read(cx).focus_handle().clone().focus(window, cx);
        self.overlay = Some((Overlay::Welcome(view), subscription));
        cx.notify();
    }

    /// An action from the setup checklist, on the onboarding screen or in
    /// Configuration (which is closed first, like the screen, when the action
    /// moves elsewhere). `usable`: gentle-shell can start as of its last look.
    pub(super) fn on_setup_event(
        &mut self,
        event: &OnboardingEvent,
        usable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            OnboardingEvent::Close => self.close_overlay(window, cx),
            OnboardingEvent::Installed => {
                if usable {
                    self.retry_failed_sessions(window, cx);
                }
            }
            OnboardingEvent::SignIn => {
                self.close_overlay(window, cx);
                self.open_providers(window, cx);
            }
            OnboardingEvent::Terminal(command) => {
                self.close_overlay(window, cx);
                let home = dirs::home_dir().unwrap_or_else(|| self.setup_cwd(cx));
                self.open_setup_terminal(home, command.clone(), window, cx);
            }
        }
    }

    /// Global setup and sign-in don't need a workspace; their probes work
    /// from a neutral directory without creating a workspace or session.
    fn setup_cwd(&self, cx: &App) -> PathBuf {
        self.active_cwd(cx).unwrap_or_else(std::env::temp_dir)
    }

    /// A terminal tab in `cwd` (where its agents run) with `command` typed at
    /// the prompt for the user to run (it may ask for a password); the
    /// clipboard holds it when the terminal can't take it.
    pub(super) fn open_setup_terminal(
        &mut self,
        cwd: PathBuf,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.new_pane(PaneKind::Terminal, cwd, None, None, window, cx) else {
            cx.write_to_clipboard(ClipboardItem::new_string(command));
            window.push_notification(
                Notification::info(crate::shared::i18n::t(
                    "The setup command is on your clipboard: run it in a terminal.",
                )),
                cx,
            );
            return;
        };
        self.push_pane_tab(pane, window, cx);
        let terminal = self.panes.get(&pane).and_then(|p| {
            p.item
                .view
                .clone()
                .downcast::<crate::features::terminal::TerminalView>()
                .ok()
        });
        let note = match terminal {
            Some(terminal) => {
                terminal.update(cx, |terminal, cx| terminal.type_when_ready(command, cx));
                "The command is typed in this terminal: press Enter to run it. Reopen Setup & requirements from the command palette when it's done."
            }
            None => {
                cx.write_to_clipboard(ClipboardItem::new_string(command));
                "The setup command is on your clipboard: paste it here and press Enter. Reopen Setup & requirements from the command palette when it's done."
            }
        };
        window.push_notification(Notification::info(crate::shared::i18n::t(note)), cx);
    }

    /// Start again every agent tab whose backend could not start (onboarding
    /// just made gentle-shell available).
    pub(super) fn retry_failed_sessions(&self, window: &mut Window, cx: &mut Context<Self>) {
        for tab in self.sessions() {
            tab.update(cx, |session, cx| session.retry_start(window, cx));
        }
    }
}
