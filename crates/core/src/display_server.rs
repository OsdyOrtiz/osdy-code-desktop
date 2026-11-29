//! Which display server the app's window uses on Linux. Only X11 has child
//! windows, which the in-app browser (WebKitGTK) needs, so under a Wayland
//! session the window runs on XWayland whenever one is reachable, unless the
//! user asks for native Wayland with [`NATIVE_WAYLAND_ENV`].

use std::ffi::OsStr;

/// Any value but empty or `0` keeps the window on Wayland under a Wayland
/// session, at the cost of the in-app browser.
pub const NATIVE_WAYLAND_ENV: &str = "GENTLE_SHELL_GPUI_WAYLAND";

/// The display server a Linux window connects to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayServer {
    Wayland,
    X11,
    /// Neither variable names one: GPUI starts headless.
    None,
}

/// The window's display server from the session's `WAYLAND_DISPLAY` and
/// `DISPLAY` and the user's [`NATIVE_WAYLAND_ENV`]. GPUI alone prefers
/// Wayland; the app prefers X11 (XWayland under a Wayland session) so the
/// in-app browser can embed, and stays on Wayland only when asked to or when
/// no X server is named. Empty variables name nothing, as in GPUI.
pub fn linux_window(
    wayland_display: Option<&OsStr>,
    x11_display: Option<&OsStr>,
    native_wayland: Option<&OsStr>,
) -> DisplayServer {
    let set = |value: Option<&OsStr>| value.is_some_and(|value| !value.is_empty());
    let native = native_wayland.is_some_and(|value| !value.is_empty() && value != "0");
    match (set(wayland_display), set(x11_display)) {
        (true, true) if native => DisplayServer::Wayland,
        (_, true) => DisplayServer::X11,
        (true, false) => DisplayServer::Wayland,
        (false, false) => DisplayServer::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(value: &str) -> Option<&OsStr> {
        Some(OsStr::new(value))
    }

    #[test]
    fn a_wayland_session_with_xwayland_runs_the_window_on_x11_unless_the_user_opts_out() {
        let (wayland, x11) = (os("wayland-0"), os(":0"));
        assert_eq!(linux_window(wayland, x11, None), DisplayServer::X11);
        assert_eq!(linux_window(wayland, x11, os("0")), DisplayServer::X11);
        assert_eq!(linux_window(wayland, x11, os("")), DisplayServer::X11);
        assert_eq!(linux_window(wayland, x11, os("1")), DisplayServer::Wayland);
    }

    #[test]
    fn only_the_display_servers_the_session_names_are_used() {
        // Wayland without XWayland stays on Wayland; X11 alone is X11, even
        // when the user asked for Wayland.
        assert_eq!(
            linux_window(os("wayland-0"), None, None),
            DisplayServer::Wayland
        );
        assert_eq!(
            linux_window(os("wayland-0"), os(""), None),
            DisplayServer::Wayland
        );
        assert_eq!(linux_window(None, os(":0"), os("1")), DisplayServer::X11);
        assert_eq!(linux_window(os(""), os(":0"), os("1")), DisplayServer::X11);
        assert_eq!(linux_window(os(""), None, None), DisplayServer::None);
    }
}
