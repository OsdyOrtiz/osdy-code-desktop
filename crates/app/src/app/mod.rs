//! Composition root: starts GPUI, installs themes, key bindings and menus,
//! and opens the window around the workspace.

pub mod integration;

use std::path::PathBuf;

use gentle_core::interface_size;
use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::*;

use crate::features::workspace::{
    ClosePane, CloseTab, FocusNextPane, FocusPrevPane, NewBrowserCard, NewBrowserTab, NewCanvasTab,
    NewTab, NewTerminalTab, NextTab, PrevTab, Quit, ReopenClosed, SplitDown, SplitRight, TilePane,
    ToggleSidebar, Workspace,
};
use crate::{
    features::app_update, features::files, features::session, features::workspace,
    platform::instance, shared::assets, shared::themes,
};

actions!(gentle, [ZoomIn, ZoomOut, ActualSize]);

/// Runs the app until its last window closes. `requests` carries later
/// launches' folders and prompts to this window.
pub fn run(
    folder: Option<PathBuf>,
    prompt: Option<String>,
    url: Option<String>,
    requests: async_channel::Receiver<instance::Incoming>,
) {
    let app = gpui_kit::application().with_assets(assets::AppAssets);
    // Under a Wayland session the window runs on XWayland, where the in-app
    // browser can embed (`platform::display`).
    #[cfg(target_os = "linux")]
    let app = match crate::platform::display::windowing() {
        Some(request) => app.with_windowing(request),
        None => app,
    };
    app.run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        themes::init(cx);
        crate::shared::i18n::init(cx);
        crate::features::browser::init(cx);
        #[cfg(target_os = "macos")]
        crate::platform::icons::set_dock_icon();
        app_update::init(cx);
        crate::features::hydration::init(cx);
        crate::features::usage::osdy::init(cx);
        crate::features::active_break::init(cx);
        crate::features::pets::init(cx);
        crate::features::pets::hatch::init(cx);
        crate::shared::kisses::init(cx);
        crate::features::genui::mode::init(cx);
        crate::features::session::input_style::init(cx);
        crate::features::backend::init(cx);
        crate::features::remote::init(cx);
        workspace::last_tab::init(cx);
        workspace::new_agent::init(cx);
        crate::features::diagnostics::start(cx);

        bind_keys(cx);
        cx.on_action(|_: &ZoomIn, cx| step_interface_size(interface_size::bigger, cx));
        cx.on_action(|_: &ZoomOut, cx| step_interface_size(interface_size::smaller, cx));
        cx.on_action(|_: &ActualSize, cx| themes::set_interface_size(interface_size::DEFAULT, cx));
        set_menus(cx);
        cx.on_window_closed(|cx, _closed| {
            #[cfg(any(target_os = "macos", windows))]
            {
                use crate::features::pets;
                pets::window_closed(_closed, cx);
                if cx
                    .windows()
                    .into_iter()
                    .all(|window| pets::is_desktop_window(window, cx))
                {
                    cx.defer(|cx| {
                        pets::close_desktop(cx);
                        cx.quit();
                    });
                }
            }
            #[cfg(not(any(target_os = "macos", windows)))]
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size(px(1280.), px(820.)), cx)),
            window_min_size: Some(size(px(720.), px(480.))),
            window_background: WindowBackgroundAppearance::Blurred,
            titlebar: Some(TitlebarOptions {
                title: Some("Osdy Code".into()),
                appears_transparent: true,
                // Centered in the 36 px title bar (workspace.rs).
                traffic_light_position: Some(point(px(14.), px(11.))),
            }),
            app_id: Some("io.github.osdyortiz.osdy-code-desktop".into()),
            #[cfg(target_os = "linux")]
            icon: crate::platform::icons::window_icon(),
            ..TitleBar::window_options()
        };
        integration::register(cx);
        let (handle, workspace) = gpui_kit::open_window(options, cx, |window, cx| {
            let workspace = cx
                .new(|cx| Workspace::new(folder.clone(), prompt.clone(), url.clone(), window, cx));
            integration::attach_sidebar(&workspace, window, cx);
            // Closing the window quits: ask first when work would stop.
            let closing = workspace.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                closing
                    .update(cx, |w, cx| w.may_close(window, cx))
                    .unwrap_or(true)
            });
            workspace
        })
        .expect("failed to open the Osdy Code Desktop window");
        // ⌘Q / Ctrl+Q and the menu's Quit ask first too. A key's action
        // arrives while the window is busy dispatching it: ask after.
        let quitting = workspace.downgrade();
        cx.on_action(move |_: &Quit, cx| {
            let quitting = quitting.clone();
            cx.defer(move |cx| {
                let asked = handle.update(cx, |_, window, cx| {
                    quitting.update(cx, |w, cx| w.request_quit(window, cx))
                });
                if !matches!(asked, Ok(Ok(()))) {
                    cx.quit();
                }
            });
        });
        // Requests from later launches: bring this window forward and act on them.
        // Weak, so quitting releases the workspace (and stops its tabs' backends).
        let workspace = workspace.downgrade();
        cx.spawn(async move |cx| {
            while let Ok(incoming) = requests.recv().await {
                let request = match incoming {
                    instance::Incoming::Open(request) => request,
                    instance::Incoming::Workspace { command, reply } => {
                        let activate = matches!(
                            &command,
                            gentle_core::workspace_commands::Command::Create { .. }
                                | gentle_core::workspace_commands::Command::Switch { .. }
                        );
                        let answered = handle.update(cx, |_, window, cx| {
                            workspace.update(cx, |w, cx| w.workspace_command(command, window, cx))
                        });
                        let result = match answered {
                            Ok(Ok(result)) => result,
                            _ => Err("The window is closed".into()),
                        };
                        if activate && result.is_ok() {
                            cx.update(|cx| cx.activate(true));
                        }
                        let _ = reply.send(result);
                        continue;
                    }
                    // An agent driving a page doesn't pull the window forward.
                    instance::Incoming::Browser {
                        op,
                        manual_grant,
                        reply,
                    } => {
                        let answered = handle.update(cx, |_, window, cx| {
                            workspace.update(cx, |w, cx| {
                                w.browser_request_with_grant(
                                    op,
                                    manual_grant,
                                    reply.clone(),
                                    window,
                                    cx,
                                )
                            })
                        });
                        if !matches!(answered, Ok(Ok(()))) {
                            let _ = reply.send(gentle_core::browser::error(
                                "closed",
                                "the window is closed",
                            ));
                        }
                        continue;
                    }
                };
                // An agent's `gentle-device` doesn't pull the window forward.
                let activate = request.device.is_none();
                let _ = handle.update(cx, |_, window, cx| {
                    if activate {
                        window.activate_window();
                    }
                    let _ = workspace.update(cx, |w, cx| w.open_request(request, window, cx));
                });
                if activate {
                    cx.update(|cx| cx.activate(true));
                }
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// The interface size one step from the current one, in every window.
fn step_interface_size(step: fn(u16) -> u16, cx: &mut App) {
    let now = cx.global::<themes::Themes>().interface_size;
    themes::set_interface_size(step(now), cx);
}

fn bind_keys(cx: &mut App) {
    // Cmd on macOS, Ctrl elsewhere.
    macro_rules! key {
        ($k:literal) => {
            if cfg!(target_os = "macos") {
                concat!("cmd-", $k)
            } else {
                concat!("ctrl-", $k)
            }
        };
    }
    // A new tiled pane is ctrl-shift-d off macOS: ctrl-d belongs to terminals.
    // ⌘⇧T is a new terminal tab, so reopening takes ⌥⌘T; off macOS
    // ctrl-alt-t opens the desktop's terminal, hence the extra shift.
    let (tile, split_down, workspaces, reopen) = if cfg!(target_os = "macos") {
        ("cmd-d", "cmd-shift-d", "ctrl-cmd-k", "cmd-alt-t")
    } else {
        (
            "ctrl-shift-d",
            "ctrl-shift-e",
            "ctrl-alt-k",
            "ctrl-alt-shift-t",
        )
    };
    cx.bind_keys([
        KeyBinding::new(key!("t"), NewTab, None),
        KeyBinding::new(key!("shift-t"), NewTerminalTab, None),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-e"
            } else {
                "ctrl-alt-shift-e"
            },
            NewCanvasTab,
            None,
        ),
        KeyBinding::new(key!("alt-shift-b"), NewBrowserTab, None),
        KeyBinding::new(key!("shift-b"), NewBrowserCard, None),
        KeyBinding::new(key!("w"), ClosePane, None),
        KeyBinding::new(key!("shift-w"), CloseTab, None),
        KeyBinding::new(reopen, ReopenClosed, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        KeyBinding::new(tile, TilePane, None),
        KeyBinding::new(split_down, SplitDown, None),
        KeyBinding::new(key!("]"), FocusNextPane, None),
        KeyBinding::new(key!("["), FocusPrevPane, None),
        KeyBinding::new(key!("b"), ToggleSidebar, None),
        KeyBinding::new(key!("q"), Quit, None),
        KeyBinding::new("escape", workspace::CloseOverlay, Some("GentleWorkspace")),
        // A maximized browser card first; otherwise Esc goes on to the window.
        KeyBinding::new(
            "escape",
            crate::features::browser::RestoreCard,
            Some(crate::features::browser::CONTEXT),
        ),
        KeyBinding::new("escape", session::Abort, Some(session::CONTEXT)),
        KeyBinding::new(key!("."), session::Stop, Some(session::CONTEXT)),
        KeyBinding::new(
            key!("shift-a"),
            session::ToggleAgents,
            Some(session::CONTEXT),
        ),
        KeyBinding::new(key!("n"), session::NewSession, Some(session::CONTEXT)),
        // ⌘⇧D, or Ctrl+Shift+D, splits.
        KeyBinding::new(key!("shift-l"), workspace::OpenDatabase, None),
        KeyBinding::new(key!("k"), workspace::OpenPalette, None),
        KeyBinding::new(key!("o"), workspace::OpenExplorer, None),
        KeyBinding::new(workspaces, workspace::OpenWorkspaces, None),
        KeyBinding::new(key!("shift-o"), workspace::OpenSessions, None),
        KeyBinding::new(key!(","), workspace::OpenSettings, None),
        // Interface size. Bindings run before a terminal sees the keys. ⌘+
        // is shift-= on most layouts; the platforms report it either way.
        KeyBinding::new(key!("="), ZoomIn, None),
        KeyBinding::new(key!("+"), ZoomIn, None),
        KeyBinding::new(key!("shift-="), ZoomIn, None),
        KeyBinding::new(key!("-"), ZoomOut, None),
        KeyBinding::new(key!("0"), ActualSize, None),
    ]);
    files::FileView::bind_keys(cx);
    crate::features::canvas::bind_keys(cx);
    crate::features::database::bind_keys(cx);
}

pub(crate) fn set_menus(cx: &mut App) {
    use crate::shared::i18n::t;

    cx.set_menus(vec![
        Menu {
            name: "Osdy Code".into(),
            items: vec![
                MenuItem::action(t("New Tab"), NewTab),
                MenuItem::action(t("New Terminal Tab"), NewTerminalTab),
                MenuItem::action(t("New Canvas Tab"), NewCanvasTab),
                MenuItem::action(t("New browser tab"), NewBrowserTab),
                MenuItem::action(t("New Browser Card"), NewBrowserCard),
                MenuItem::action(t("New Pane (Tiled)"), TilePane),
                MenuItem::action(t("Split Right"), SplitRight),
                MenuItem::action(t("Split Down"), SplitDown),
                MenuItem::action(t("Close Pane"), ClosePane),
                MenuItem::action(t("Close Tab"), CloseTab),
                MenuItem::action(t("Reopen Closed Pane"), ReopenClosed),
                MenuItem::separator(),
                MenuItem::action(t("Toggle Sidebar"), ToggleSidebar),
                MenuItem::action(t("Database"), workspace::OpenDatabase),
                MenuItem::action(t("Configuration…"), workspace::OpenSettings),
                MenuItem::action(t("Osdy Pal"), workspace::OpenOsdyPal),
                MenuItem::separator(),
                MenuItem::action(t("Zoom In"), ZoomIn),
                MenuItem::action(t("Zoom Out"), ZoomOut),
                MenuItem::action(t("Actual Size"), ActualSize),
                MenuItem::separator(),
                MenuItem::action(t("Quit Osdy Code"), Quit),
            ],
            disabled: false,
        },
        Menu {
            name: t("Help").into(),
            items: vec![MenuItem::action(t("What's new"), workspace::OpenWhatsNew)],
            disabled: false,
        },
    ]);
}
