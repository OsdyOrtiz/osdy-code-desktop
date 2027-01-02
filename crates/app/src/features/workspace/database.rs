//! The window's two places, Projects and Database: the switch between them and
//! what of the workspaces gives way. Opening or focusing a tab always goes to
//! Projects first (`show_projects`), or it would look like nothing happened.

use gpui_kit::component::Selectable as _;

use super::database_window::DatabaseWindow;
use super::*;
use crate::features::database::{AgentEvent, DatabaseEvent, DatabaseScreen, Work};
use crate::features::workspaces::SavedDatabase;

/// The Database screen, outside every workspace.
#[derive(Default)]
pub(super) struct Database {
    /// Made the first time it is shown, then kept while hidden.
    pub(super) screen: Option<Entity<DatabaseScreen>>,
    /// It is in the workspace's place.
    pub(super) shown: bool,
    /// It is in this window of its own.
    pub(super) window: Option<AnyWindowHandle>,
    /// Something runs in it, or a transaction is open. Kept here so that
    /// drawing the title bar never reads the screen.
    working: bool,
    /// As it was saved, until the screen is made.
    saved: Option<SavedDatabase>,
    _events: Option<Subscription>,
    _window_closed: Option<Subscription>,
}

impl Database {
    /// Hidden, and without a screen yet.
    pub(super) fn saved(saved: Option<SavedDatabase>) -> Self {
        Self {
            saved,
            ..Self::default()
        }
    }

    /// The screen while it shows.
    pub(super) fn screen(&self) -> Option<&Entity<DatabaseScreen>> {
        self.screen.as_ref().filter(|_| self.shown)
    }

    pub(super) fn work(&self, cx: &App) -> Work {
        (self.screen.as_ref()).map_or_else(Work::default, |screen| screen.read(cx).work(cx))
    }

    /// What its assistant has running, for quitting.
    pub(super) fn assistant_work(&self, cx: &App) -> gentle_core::quit::Running {
        let agent = self.screen.as_ref().map(|screen| screen.read(cx).agent());
        agent.map_or_else(Default::default, |agent| agent.read(cx).running_work(cx))
    }

    /// Bring `working` up to date; whether it changed.
    pub(super) fn sync(&mut self, cx: &App) -> bool {
        let work = self.work(cx);
        let working = work.running + work.transactions > 0;
        std::mem::replace(&mut self.working, working) != working
    }

    /// `None` when it was never used.
    pub(super) fn snapshot(&self, cx: &App) -> Option<SavedDatabase> {
        let saved = match &self.screen {
            Some(screen) => screen.read(cx).snapshot(cx),
            None => self.saved.clone()?,
        };
        let saved = SavedDatabase {
            shown: self.shown || self.window.is_some(),
            ..saved
        };
        (saved != SavedDatabase::default()).then_some(saved)
    }
}

impl Workspace {
    /// Go to the Database screen. It never connects by itself.
    pub(super) fn show_database(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popups(window, cx);
        if let Some(own) = self.database.window {
            let _ = own.update(cx, |_, window, _| window.activate_window());
            return;
        }
        if self.database.screen.is_none() {
            let cwd = self.active_cwd(cx).or_else(dirs::home_dir);
            let saved = self.database.saved.take().unwrap_or_default();
            let screen =
                cx.new(|cx| DatabaseScreen::new(cwd.unwrap_or_default(), &saved, window, cx));
            self.set_database_screen(screen, window, cx);
        }
        self.database.shown = true;
        self.focus_active(window, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    pub(super) fn set_database_screen(
        &mut self,
        screen: Entity<DatabaseScreen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.database._events = Some(cx.subscribe_in(
            &screen,
            window,
            |this, _, event: &DatabaseEvent, window, cx| match event {
                DatabaseEvent::OwnWindow => this.open_database_window(window, cx),
                DatabaseEvent::Agent(event) => this.on_assistant(event, window, cx),
                DatabaseEvent::Changed => {
                    if this.database.sync(cx) {
                        cx.notify();
                    }
                    this.schedule_save(cx);
                }
            },
        ));
        self.database.screen = Some(screen);
    }

    /// What the screen's assistant asks, as an agent's tab does. No phone and
    /// no pane has it.
    fn on_assistant(&mut self, event: &AgentEvent, window: &mut Window, cx: &mut Context<Self>) {
        use gentle_core::notifications::Alert;
        use gentle_core::transcript::NoticeLevel;

        let now = std::time::Instant::now();
        let source = SharedString::from(t("Database assistant"));
        match event {
            AgentEvent::Changed => {}
            AgentEvent::OpenProviders => {
                // The screen may be in its own window; the providers are here.
                window.activate_window();
                self.open_providers(window, cx);
            }
            AgentEvent::OpenMemory(target) => {
                // Here too. Its project goes with it: the folder is for Sync.
                window.activate_window();
                let folder = self.active_cwd(cx).or_else(std::env::home_dir);
                self.open_memory(folder.unwrap_or_default(), target.clone(), window, cx);
            }
            AgentEvent::Notice { level, message } => {
                let (level, message) = (*level, message.clone());
                self.notices.update(cx, |store, cx| {
                    store.push(level, message, source, None, now);
                    cx.notify();
                });
                cx.notify();
            }
            AgentEvent::Alert(alert) => {
                let level = match alert {
                    Alert::ContextHigh => NoticeLevel::Warning,
                    _ => NoticeLevel::Info,
                };
                let message = t(alert.label()).to_owned();
                self.notices.update(cx, |store, cx| {
                    store.alert(level, message, source, None, now);
                    cx.notify();
                });
                cx.notify();
            }
        }
    }

    /// Move the live screen to a window of its own.
    fn open_database_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = self.database.screen.clone() else {
            return;
        };
        if self.database.window.is_some() {
            return;
        }
        let own = match DatabaseWindow::open(screen.clone(), cx) {
            Ok(own) => own,
            Err(error) => {
                let text = crate::shared::i18n::Message::with_error(
                    "The window couldn't be opened: {error}",
                    error,
                );
                window.push_notification(Notification::warning(text.render()), cx);
                return screen.update(cx, |screen, cx| screen.move_to_window(false, window, cx));
            }
        };
        self.database.window = Some(own);
        let (home, workspace) = (window.window_handle(), cx.weak_entity());
        self.database._window_closed = Some(cx.on_window_closed(move |cx, closed| {
            if closed == own.window_id() {
                let _ = home.update(cx, |_, window, cx| {
                    let _ = workspace.update(cx, |this, cx| this.dock_database(window, cx));
                });
            } else if closed == home.window_id() {
                let _ = own.update(cx, |_, window, _| window.remove_window());
            }
        }));
        self.show_projects(cx);
        cx.notify();
    }

    /// Its window closed: the screen is here again, as it was there.
    fn dock_database(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.database.window = None;
        if let Some(screen) = &self.database.screen {
            screen.update(cx, |screen, cx| screen.move_to_window(false, window, cx));
        }
        window.activate_window();
        self.show_database(window, cx);
    }

    /// Back to the workspaces, for whoever opens or focuses something there.
    pub(super) fn show_projects(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.database.shown) {
            self.database.sync(cx);
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// The switch: also closes a screen that covers both places, unless it is
    /// at work.
    fn switch_place(&mut self, database: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_some() && self.database.window.is_none() {
            self.on_close_overlay(&CloseOverlay, window, cx);
        }
        if database {
            self.show_database(window, cx);
        } else if self.database.shown {
            self.show_projects(cx);
            self.focus_active(window, cx);
        }
    }

    pub(super) fn on_open_database(
        &mut self,
        _: &OpenDatabase,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_place(!self.database.shown, window, cx);
    }

    /// "Projects | Database", always in the same place of the title bar.
    pub(super) fn render_place_switch(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let shown = self.database.shown;
        let working = !shown && self.database.window.is_none() && self.database.working;
        let shortcut = ui::shortcut_shift("L");
        let place = |id: &'static str, database: bool, icon, label: &'static str| {
            let tip = t(if !database {
                "Workspaces and their tabs ({shortcut})"
            } else if working {
                "SQL Server · a script is running or a transaction is open ({shortcut})"
            } else {
                "SQL Server: queries and objects ({shortcut})"
            })
            .replace("{shortcut}", &shortcut);
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .xsmall()
                .h_full()
                .map(|button| match compact {
                    true => button.p_0().w(rems(28. / 16.)),
                    false => button.px_2p5().label(label),
                })
                .icon(Icon::new(icon))
                .accessibility_label(label)
                .selected(database == shown)
                .toggled(database == shown)
                .tooltip(tip)
                .when(database && working, |button| {
                    button.child(
                        div()
                            .debug_selector(|| "place-database-working".into())
                            .size(rems(6. / 16.))
                            .rounded_full()
                            .bg(ui::accent()),
                    )
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.switch_place(database, window, cx);
                }))
        };
        h_flex()
            .debug_selector(|| "place-switch".into())
            .flex_none()
            // Its buttons are 28 px tall inside the border.
            .h(rems(30. / 16.))
            .gap(px(2.))
            .rounded_lg()
            .bg(ui::well())
            .border_1()
            .border_color(ui::border())
            // Clicks here are not title-bar drags.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(place(
                "place-projects",
                false,
                IconName::Folder,
                t("Projects"),
            ))
            .child(place(
                "place-database",
                true,
                IconName::Database,
                t("Database"),
            ))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{
        Action, AppContext as _, Context, Entity, Focusable as _, Modifiers, TestAppContext,
        VisualTestContext, Window, WindowOptions, px, size,
    };

    use super::super::tab_panel::tests::{
        configure_responsive_docks, draw_workspace_row, space_with, test_workspace,
        test_workspace_row,
    };
    // Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
    use super::{
        Category, CloseOverlay, ClosePane, CloseTab, Database, DatabaseScreen, NewTab,
        NewTerminalTab, NextTab, OpenDatabase, PaletteAction, PrevTab, SavedDatabase, SavedState,
        Workspace,
    };
    use crate::features::database::tests::{
        hide_server, put_to_work, results, screen, scripts, sign_in_and_run, type_in,
    };
    use crate::features::workspaces::{SavedQuery, SavedServer};

    /// A folder removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let name = format!("osdy-database-place-{:x}", getrandom::u64().unwrap());
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A drawn window with a workspace of one terminal tab and an empty one,
    /// on Projects.
    fn open(
        cx: &mut TestAppContext,
        temp: &Temp,
        saved: SavedDatabase,
    ) -> (Entity<Workspace>, VisualTestContext) {
        let spaces = vec![space_with("Uno", &[1]), space_with("Dos", &[])];
        let (_, workspace) = test_workspace(cx, spaces, 0);
        cx.update(|cx| {
            crate::shared::themes::init(cx);
            crate::features::browser::init(cx);
            crate::features::hydration::init(cx);
            crate::features::active_break::init(cx);
            crate::features::database::bind_keys(cx);
            cx.set_reduce_motion(true);
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| gpui_kit::base::Root::new(workspace.clone(), window, cx))
            })
            .unwrap()
        });
        let mut cx = VisualTestContext::from_window(handle, cx);
        cx.simulate_resize(size(px(1280.), px(820.)));
        let dir = temp.0.clone();
        workspace.update_in(&mut cx, |ws, window, cx| {
            let screen = screen(&dir, &saved, window, cx);
            ws.set_database_screen(screen, window, cx);
            ws.activate(0, window, cx);
        });
        cx.run_until_parked();
        // About the tab's folder, which isn't there: it covers a corner.
        cx.update(|window, cx| window.clear_notifications(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        (workspace, cx)
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }

    fn act(cx: &mut VisualTestContext, action: impl Action) {
        cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
        cx.run_until_parked();
    }

    fn asks(cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| window.has_active_dialog(cx))
    }

    fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
        cx.debug_bounds(selector).is_some()
    }

    fn the_screen(ws: &Entity<Workspace>, cx: &VisualTestContext) -> Entity<DatabaseScreen> {
        ws.read_with(cx, |ws, _| ws.database.screen.clone().unwrap())
    }

    fn tabs(ws: &Entity<Workspace>, cx: &VisualTestContext) -> Vec<usize> {
        ws.read_with(cx, |ws, _| {
            ws.spaces.iter().map(|space| space.tabs.len()).collect()
        })
    }

    #[gpui::test]
    fn the_switch_keeps_both_places_as_they_were(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        let switch = cx.debug_bounds("place-switch").unwrap();
        assert!(drawn(cx, "workspace-chip") && !drawn(cx, "database-screen"));
        click(cx, "place-database");
        assert!(drawn(cx, "database-screen"));
        for hidden in [
            "workspace-chip",
            "horizontal-tab-strip",
            "sidebar-adjacent-body",
        ] {
            assert!(!drawn(cx, hidden), "{hidden}");
        }
        assert_eq!(cx.debug_bounds("place-switch").unwrap(), switch);

        let screen = the_screen(&ws, cx);
        cx.update(|window, cx| {
            type_in(&screen, "SELECT 1", window, cx);
            put_to_work(&screen, true, false, cx);
        });
        cx.run_until_parked();
        assert!(!drawn(cx, "place-database-working"), "it is in sight");
        click(cx, "place-projects");
        assert!(drawn(cx, "workspace-chip") && !drawn(cx, "database-screen"));
        assert!(drawn(cx, "place-database-working"));
        // Another workspace has the same screen.
        ws.update_in(cx, |ws, window, cx| ws.switch_workspace(1, window, cx));
        act(cx, OpenDatabase);
        assert_eq!(the_screen(&ws, cx), screen);
        cx.update(|_, cx| {
            assert_eq!(scripts(&screen, cx), ["SELECT 1"]);
            assert_eq!(screen.read(cx).work(cx).running, 1);
        });
        act(cx, OpenDatabase);
        assert!(!drawn(cx, "database-screen"));
        // Without a server there is nothing to save of it.
        ws.update_in(cx, |ws, _, cx| assert_eq!(ws.snapshot(cx).database, None));

        // Narrow, it is only icons, in the same place.
        cx.simulate_resize(size(px(720.), px(480.)));
        cx.run_until_parked();
        let narrow = cx.debug_bounds("place-switch").unwrap();
        assert!(narrow.size.width < switch.size.width);
        assert_eq!(narrow.origin.x, switch.origin.x);
    }

    #[gpui::test]
    fn the_tab_shortcuts_are_the_queries_while_the_screen_shows(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        click(cx, "place-database");
        let screen = the_screen(&ws, cx);
        let count = |cx: &mut VisualTestContext| cx.update(|_, cx| scripts(&screen, cx).len());
        // Behind the connections there is no query to close or add.
        act(cx, ClosePane);
        act(cx, NewTab);
        assert_eq!((count(cx), tabs(&ws, cx)), (1, vec![1, 0]));

        cx.update(|_, cx| put_to_work(&screen, false, false, cx));
        act(cx, NewTab);
        assert_eq!((count(cx), tabs(&ws, cx)), (2, vec![1, 0]));
        cx.update(|window, cx| type_in(&screen, "SELECT 2", window, cx));
        act(cx, PrevTab);
        act(cx, NextTab);
        act(cx, ClosePane);
        assert!(asks(cx), "the second one's text isn't saved");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(count(cx), 1);
        for close in [true, false] {
            match close {
                true => act(cx, ClosePane),
                false => act(cx, CloseTab),
            }
            assert_eq!((count(cx), tabs(&ws, cx)), (1, vec![1, 0]));
        }
        assert!(ws.read_with(cx, |ws, _| ws.database.shown));
    }

    fn has_card(cx: &mut VisualTestContext) -> bool {
        drawn(cx, "database-agent-card")
    }

    /// Out of the connections' page, with a second query and the assistant.
    fn with_assistant(
        ws: &Entity<Workspace>,
        cx: &mut VisualTestContext,
    ) -> Entity<DatabaseScreen> {
        click(cx, "place-database");
        let screen = the_screen(ws, cx);
        cx.update(|_, cx| put_to_work(&screen, false, false, cx));
        act(cx, NewTab);
        cx.update(|window, cx| type_in(&screen, "SELECT 2", window, cx));
        cx.run_until_parked();
        click(cx, "database-assistant");
        assert!(has_card(cx));
        screen
    }

    #[gpui::test]
    fn the_shortcuts_inside_the_assistant_leave_the_queries_alone(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        let screen = with_assistant(&ws, cx);
        let state = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| (scripts(&screen, cx), screen.read(cx).snapshot(cx)))
        };
        let before = state(cx);
        act(cx, NewTab);
        act(cx, NextTab);
        act(cx, PrevTab);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(state(cx) == before && has_card(cx) && !asks(cx));
        // Closing is of the card, which only hides.
        for close in [true, false] {
            match close {
                true => act(cx, ClosePane),
                false => act(cx, CloseTab),
            }
            assert!(state(cx) == before && !has_card(cx) && !asks(cx));
            click(cx, "database-assistant");
            assert!(has_card(cx));
        }
        assert_eq!(tabs(&ws, cx), [1, 0]);
        // With the keyboard in the editor they are the queries' again.
        act(cx, ClosePane);
        act(cx, NewTab);
        assert_eq!(cx.update(|_, cx| scripts(&screen, cx).len()), 3);
    }

    #[gpui::test]
    fn the_assistant_goes_with_the_screen_to_its_window_and_back(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        let screen = with_assistant(&ws, cx);
        let session = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| screen.read(cx).agent().read(cx).session_for_test())
        };
        let before = session(cx);
        let mut popup = detach(&ws, cx);
        assert!(has_card(&mut popup) && !has_card(cx));
        assert!(session(cx) == before);
        // Its shortcuts there too.
        popup.update(|window, cx| {
            let agent = screen.read(cx).agent();
            agent.update(cx, |agent, cx| agent.focus(window, cx));
        });
        act(&mut popup, ClosePane);
        assert!(!has_card(&mut popup) && !asks(&mut popup));
        click(&mut popup, "database-assistant");
        click(&mut popup, "database-window-dock");
        cx.run_until_parked();
        assert!(has_card(cx) && session(cx) == before);
    }

    #[gpui::test]
    fn quitting_counts_the_assistant_and_what_it_said_comes_back(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        let screen = with_assistant(&ws, cx);
        cx.update(|window, cx| {
            type_in(&screen, "", window, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(ws.update(cx, |ws, cx| ws.may_close(window, cx)));
            let agent = screen.read(cx).agent();
            agent.update(cx, |agent, cx| agent.run_for_test(window, cx));
        });
        cx.run_until_parked();
        assert!(!ws.update_in(cx, |ws, window, cx| ws.may_close(window, cx)));
        assert!(asks(cx));

        // Its conversation is saved, and waits for the person to open it.
        let file = temp.0.join("database-agent/sessions/a.jsonl");
        let saved = SavedDatabase {
            agent: Some(file.clone()),
            ..SavedDatabase::default()
        };
        let (again, started) = cx.update(|window, cx| {
            let again = super::super::super::database::tests::screen(&temp.0, &saved, window, cx);
            let agent = again.read(cx).agent();
            let started = agent.read(cx).session_for_test().is_some();
            (again, started)
        });
        assert!(!started, "it started by itself");
        assert_eq!(cx.update(|_, cx| again.read(cx).snapshot(cx)), saved);
        // Phones are told nothing of it.
        ws.update_in(cx, |ws, _, cx| {
            let phone = format!("{:?}", ws.remote_workspaces(1, cx));
            assert!(
                !phone.contains("database-agent") && !phone.contains("Agent"),
                "{phone}"
            );
        });
    }

    #[gpui::test]
    fn opening_or_focusing_a_tab_goes_to_projects(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        type Act = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);
        let goes: [(&str, Act); 6] = [
            ("a new tab", |ws, window, cx| {
                ws.on_new_terminal_tab(&NewTerminalTab, window, cx);
            }),
            ("a notice", |ws, window, cx| {
                let pane = ws.spaces[0].tabs[0].leaves()[0];
                ws.reveal_pane(pane, window, cx);
            }),
            ("a workspace", |ws, window, cx| {
                ws.switch_workspace(1, window, cx)
            }),
            ("a request", |ws, window, cx| {
                let request = crate::platform::instance::OpenRequest {
                    folder: Some(std::env::temp_dir()),
                    prompt: None,
                    url: None,
                    device: None,
                };
                ws.open_request(request, window, cx);
            }),
            ("a command", |ws, window, cx| {
                ws.run_palette_action(PaletteAction::NewTerminalTab, window, cx);
            }),
            ("a sidebar", |ws, window, cx| {
                ws.run_palette_action(PaletteAction::ToggleSidebar, window, cx);
            }),
        ];
        for (what, go) in goes {
            ws.update_in(cx, |ws, window, cx| ws.show_database(window, cx));
            cx.run_until_parked();
            assert!(drawn(cx, "database-screen"), "{what}");
            ws.update_in(cx, go);
            cx.run_until_parked();
            assert!(!ws.read_with(cx, |ws, _| ws.database.shown), "{what}");
            assert!(!drawn(cx, "database-screen"), "{what}");
        }

        // A tab that closes by itself doesn't: the person is somewhere else.
        ws.update_in(cx, |ws, window, cx| {
            ws.switch_workspace(0, window, cx);
            ws.show_database(window, cx);
            ws.close_tab(0, window, cx);
            assert!(ws.database.shown);
            ws.delete_workspace(0, window, cx);
            assert!(ws.database.shown);
        });
    }

    #[gpui::test]
    fn a_screen_over_the_database_returns_to_it(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        ws.update_in(cx, |ws, window, cx| {
            ws.run_palette_action(PaletteAction::Database, window, cx);
            ws.open_palette(Category::All, window, cx);
        });
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, _| ws.overlay.is_some() && ws.database.shown));
        act(cx, CloseOverlay);
        assert!(ws.read_with(cx, |ws, _| ws.overlay.is_none() && ws.database.shown));
        let focus = the_screen(&ws, cx).read_with(cx, |screen, cx| screen.focus_handle(cx));
        cx.update(|window, cx| assert!(focus.contains_focused(window, cx)));
        // And leaving gives the keyboard back to the pane.
        click(cx, "place-projects");
        ws.update_in(cx, |ws, window, _| {
            let pane = ws.focused_pane().unwrap();
            assert!(ws.panes[&pane].item.focus.is_focused(window));
        });
    }

    /// Nothing docked or floating is over the screen, nor its web views, and
    /// it comes back as it was.
    #[gpui::test]
    fn what_docks_beside_the_workspace_waits(cx: &mut TestAppContext) {
        use crate::shared::floating::Mode;

        let temp = Temp::new();
        let (ws, mut cx) = test_workspace_row(cx);
        let cx = &mut cx;
        ws.update_in(cx, |ws, window, cx| {
            configure_responsive_docks(cx);
            let screen = screen(&temp.0, &SavedDatabase::default(), window, cx);
            ws.set_database_screen(screen, window, cx);
            ws.open_blank_card(window, cx);
            ws.devices.update(cx, |panel, cx| {
                panel.show(cx);
                panel.set_mode(Mode::Floating, cx);
            });
        });
        let docked = [
            "browser-dock-toggle",
            "files-slide-surface",
            "tabs-slide-surface",
            "devices-floating-card",
        ];
        for (database, rounds) in [(false, "before"), (true, "database"), (false, "after")] {
            ws.update_in(cx, |ws, window, cx| match database {
                true => ws.show_database(window, cx),
                false => ws.show_projects(cx),
            });
            draw_workspace_row(cx, 1900.);
            for selector in docked {
                assert_eq!(drawn(cx, selector), !database, "{rounds}: {selector}");
            }
        }
        // A floating card too.
        click(cx, "browser-dock-toggle");
        assert_eq!(ws.read_with(cx, |ws, cx| ws.floating_stages(cx)), 1);
        for database in [false, true, false] {
            ws.update_in(cx, |ws, window, cx| match database {
                true => ws.show_database(window, cx),
                false => ws.show_projects(cx),
            });
            draw_workspace_row(cx, 1900.);
            assert_eq!(drawn(cx, "browser-dock-toggle"), !database);
        }
        // A card opened from there is to be seen.
        ws.update_in(cx, |ws, window, cx| {
            ws.show_database(window, cx);
            ws.open_blank_card(window, cx);
            assert!(!ws.database.shown);
        });
    }

    #[gpui::test]
    fn quitting_asks_for_what_works_in_the_hidden_screen(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        let may_close = |cx: &mut VisualTestContext| {
            let may = ws.update_in(cx, |ws, window, cx| ws.may_close(window, cx));
            assert_eq!(asks(cx), !may);
            cx.update(|window, cx| window.close_all_dialogs(cx));
            cx.run_until_parked();
            may
        };
        assert!(may_close(cx));
        let screen = the_screen(&ws, cx);
        for (running, transaction) in [(true, false), (false, true)] {
            cx.update(|_, cx| put_to_work(&screen, running, transaction, cx));
            assert!(!may_close(cx), "{running} {transaction}");
        }
        cx.update(|_, cx| put_to_work(&screen, false, false, cx));
        assert!(may_close(cx));
        cx.update(|window, cx| type_in(&screen, "SELECT 1", window, cx));
        cx.run_until_parked();
        assert!(!may_close(cx));
    }

    #[gpui::test]
    fn the_layout_file_only_has_it_once_used_and_phones_never(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let saved = SavedDatabase {
            shown: false,
            servers: vec![SavedServer {
                connection: "a1".into(),
                queries: vec![SavedQuery {
                    file: None,
                    database: Some("ventas".into()),
                }],
                active: 0,
            }],
            active: 0,
            agent: None,
        };
        let (ws, mut cx) = open(cx, &temp, saved.clone());
        let cx = &mut cx;
        ws.update_in(cx, |ws, window, cx| {
            // Never shown, it is written back as it was read, or not at all.
            let used = std::mem::replace(&mut ws.database, Database::saved(Some(saved.clone())));
            assert_eq!(ws.snapshot(cx).database.as_ref(), Some(&saved));
            ws.database = Database::default();
            let json = serde_json::to_string(&ws.snapshot(cx)).unwrap();
            assert!(!json.contains("database"), "{json}");
            ws.database = used;

            ws.show_database(window, cx);
            let shown = ws.snapshot(cx);
            let expected = SavedDatabase {
                shown: true,
                ..saved
            };
            assert_eq!(shown.database.as_ref(), Some(&expected));
            let json = serde_json::to_string(&shown).unwrap();
            let back: SavedState = serde_json::from_str(&json).unwrap();
            assert_eq!(back.database, Some(expected));

            let phone = format!("{:?}", ws.remote_workspaces(1, cx));
            for told in ["a1", "ventas", "Query", "database"] {
                assert!(!phone.contains(told), "{phone}");
            }
        });
    }

    /// The screen's window, once opened from its button.
    fn detach(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> VisualTestContext {
        click(cx, "database-own-window");
        let popup = ws.read_with(cx, |ws, _| ws.database.window.unwrap());
        let popup = VisualTestContext::from_window(popup, cx);
        popup.simulate_resize(size(px(1180.), px(760.)));
        popup.run_until_parked();
        popup
    }

    /// The window's own close button.
    fn close(popup: &mut VisualTestContext) {
        assert!(popup.simulate_close());
        popup.update(|window, _| window.remove_window());
    }

    #[gpui::test]
    fn a_running_script_answers_across_windows(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        click(cx, "place-database");
        let screen = the_screen(&ws, cx);
        let mut server = cx.update(|window, cx| sign_in_and_run(&screen, window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| server.run(&screen, window, cx));
        cx.run_until_parked();
        let work = |cx: &mut VisualTestContext| cx.update(|_, cx| screen.read(cx).work(cx));

        // Under the title bar in both windows, off it while it has a color.
        let top = px(super::render::TITLE_BAR_HEIGHT + super::render::bar_gap());
        assert_eq!(cx.debug_bounds("database-screen").unwrap().top(), top);
        let mut popup = detach(&ws, cx);
        assert_eq!(popup.debug_bounds("database-screen").unwrap().top(), top);
        // One of them is where `open` made the workspace.
        assert_eq!(cx.update(|_, cx| cx.windows().len()), 3);
        assert!(drawn(&mut popup, "database-screen") && !drawn(cx, "database-screen"));
        assert!(drawn(cx, "workspace-chip"));
        server.answer();
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| results(&screen, cx)), 1);
        assert!(drawn(&mut popup, "database-cell-0-1"));
        // It isn't hidden, and the switch only brings it forward.
        assert!(!drawn(cx, "place-database-working"));
        click(cx, "place-database");
        assert!(!drawn(cx, "database-screen"));
        // Saved as on Database, not as in a window.
        let saved = ws.update_in(cx, |ws, _, cx| ws.snapshot(cx).database.unwrap());
        assert!(saved.shown);

        // Its shortcuts are the screen's, and its questions are asked there.
        act(&mut popup, ClosePane);
        assert!(asks(&mut popup) && !asks(cx));
        // A window that is asking something doesn't close.
        assert!(!popup.simulate_close());
        popup.simulate_keystrokes("escape");
        popup.run_until_parked();
        act(&mut popup, NewTab);
        cx.update(|_, cx| assert_eq!(scripts(&screen, cx), ["SELECT 1", ""]));
        assert_eq!(tabs(&ws, cx), [1, 0]);

        // Back, with the script still running behind another query.
        click(&mut popup, "database-window-dock");
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| cx.windows().len()), 2);
        assert!(drawn(cx, "database-screen"));
        assert!(server.is_untouched());
        click(cx, "place-projects");
        assert_eq!(work(cx).running, 1);
        server.finish();
        cx.run_until_parked();
        assert_eq!((work(cx).running, work(cx).transactions), (0, 1));
        cx.update(|_, cx| assert_eq!(scripts(&screen, cx), ["SELECT 1", ""]));

        // Again, closed as any window; what answers right then arrives.
        click(cx, "place-database");
        click(cx, "database-query-0");
        cx.update(|window, cx| server.run(&screen, window, cx));
        let mut popup = detach(&ws, cx);
        server.answer();
        close(&mut popup);
        cx.run_until_parked();
        server.finish();
        cx.run_until_parked();
        assert_eq!(work(cx).running, 0);
        assert_eq!(cx.update(|_, cx| results(&screen, cx)), 1);
        assert!(drawn(cx, "database-cell-0-1"));
    }

    #[gpui::test]
    fn a_hidden_server_answers_across_windows(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        click(cx, "place-database");
        let screen = the_screen(&ws, cx);
        let mut server = cx.update(|window, cx| sign_in_and_run(&screen, window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| server.run(&screen, window, cx));
        let mut popup = detach(&ws, cx);
        // Made and hidden in the window, and drawn in none after it.
        popup.update(|window, cx| hide_server(&screen, window, cx));
        popup.run_until_parked();
        close(&mut popup);
        cx.run_until_parked();
        click(cx, "place-projects");
        server.answer();
        server.finish();
        cx.run_until_parked();
        let work = cx.update(|_, cx| screen.read(cx).work(cx));
        assert_eq!((work.running, work.transactions), (0, 1));
    }

    #[gpui::test]
    fn the_main_window_takes_the_databases_along(cx: &mut TestAppContext) {
        let temp = Temp::new();
        let (ws, mut cx) = open(cx, &temp, SavedDatabase::default());
        let cx = &mut cx;
        click(cx, "place-database");
        let screen = the_screen(&ws, cx);
        cx.update(|_, cx| put_to_work(&screen, true, false, cx));
        cx.run_until_parked();
        let popup = detach(&ws, cx);
        // Quitting asks in the main window.
        assert!(!ws.update_in(cx, |ws, window, cx| ws.may_close(window, cx)));
        assert!(asks(cx));
        cx.update(|window, _| window.remove_window());
        let left = popup.cx.update(|cx| cx.windows().len());
        assert_eq!(left, 1, "its own is still open");
    }
}
