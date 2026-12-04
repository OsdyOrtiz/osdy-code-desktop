//! Native operations on the desktop pet's GPUI window, on the UI thread.
//! Screen coordinates have a top-left origin: AppKit points on macOS and
//! virtual-screen device pixels on Windows (not GPUI's per-display pixels).

use gpui_kit::{Bounds, Pixels, Point, Size, point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub struct Sample {
    pub cursor: Point<Pixels>,
    pub frame: Bounds<Pixels>,
    /// Native screen units per GPUI logical pixel, not the backing scale on AppKit.
    pub screen_scale: f32,
    pub left_down: bool,
    #[cfg(target_os = "macos")]
    relative_cursor: Point<Pixels>,
}

impl Sample {
    pub fn relative_cursor(&self) -> Point<Pixels> {
        #[cfg(target_os = "macos")]
        {
            self.relative_cursor
        }
        #[cfg(windows)]
        {
            let delta = self.cursor - self.frame.origin;
            point(delta.x / self.screen_scale, delta.y / self.screen_scale)
        }
    }
}

#[cfg(target_os = "macos")]
pub use native::sync_backing;
pub use native::{areas, initialize, move_to, resize, sample, set_click_through};

#[cfg(target_os = "macos")]
mod native {
    use gentle_core::pets::{DesktopArea, desktop_backing_needs_refresh, desktop_size_update};
    use gpui_kit::{App, Window};
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, Message, msg_send};
    use objc2_app_kit::{NSEvent, NSPanel, NSScreen, NSView, NSWindow, NSWindowStyleMask};
    use objc2_foundation::{NSPoint, NSSize};

    use super::*;

    fn view(window: &Window) -> Option<&NSView> {
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        // GPUI owns this AppKit view for the lifetime of `window`.
        Some(unsafe { handle.ns_view.cast().as_ref() })
    }

    fn host(window: &Window) -> Option<Retained<NSWindow>> {
        view(window)?.window()
    }

    pub fn sync_backing(window: &Window, cx: &App, previous: &mut Option<f32>) {
        let Some(view) = view(window) else { return };
        let Some(screen) = view.window().and_then(|host| host.screen()) else {
            return;
        };
        // GPUI 0.3.11 reads the NSScreen scale (not the AppKit point-to-point
        // factor used for the logical window frame and input).
        let screen = screen.backingScaleFactor() as f32;
        let layer = view.layer().map(|layer| layer.contentsScale() as f32);
        let content = view.frame().size;
        let viewport = window.viewport_size();
        let stale_extent = desktop_size_update(
            (viewport.width.into(), viewport.height.into()),
            (content.width as f32, content.height as f32),
            1.,
        )
        .is_some();
        if !stale_extent
            && !desktop_backing_needs_refresh(*previous, screen, window.scale_factor(), layer)
        {
            return;
        }
        *previous = Some(screen);
        let view = view.retain();
        cx.foreground_executor()
            .spawn(async move {
                if view.window().is_some() {
                    // GPUI's NSView override repairs contentsScale, drawableSize
                    // and its cached scene/viewport via the resize callback. Run
                    // it after the current GPUI window update so that callback
                    // can update the window rather than reentering a borrowed one.
                    // SAFETY: this is GPUI's retained NSView, on the main thread.
                    let _: () = unsafe { msg_send![&*view, viewDidChangeBackingProperties] };
                }
            })
            .detach();
    }

    fn primary_top() -> Option<f64> {
        let screen = NSScreen::screens(MainThreadMarker::new()?).firstObject()?;
        let frame = screen.frame();
        Some(frame.origin.y + frame.size.height)
    }

    pub fn areas(_: &App) -> Vec<DesktopArea> {
        let Some(marker) = MainThreadMarker::new() else {
            return Vec::new();
        };
        let Some(top) = primary_top() else {
            return Vec::new();
        };
        // AppKit puts the screen containing the menu bar first.
        NSScreen::screens(marker)
            .iter()
            .map(|screen| {
                let rect = screen.visibleFrame();
                DesktopArea {
                    origin: (
                        rect.origin.x as f32,
                        (top - rect.origin.y - rect.size.height) as f32,
                    ),
                    size: (rect.size.width as f32, rect.size.height as f32),
                    scale: 1.,
                }
            })
            .collect()
    }

    pub fn initialize(window: &Window) -> bool {
        let Some(host) = host(window) else {
            return false;
        };
        host.setStyleMask(
            host.styleMask() - (NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView),
        );
        host.setHasShadow(false);
        host.setHidesOnDeactivate(false);
        host.setExcludedFromWindowsMenu(true);
        if let Some(panel) = host.downcast_ref::<NSPanel>() {
            panel.setBecomesKeyOnlyIfNeeded(true);
        }
        host.setIgnoresMouseEvents(true);
        true
    }

    pub fn sample(window: &Window) -> Option<Sample> {
        let top = primary_top()?;
        let host = host(window)?;
        let frame = host.frame();
        let cursor = NSEvent::mouseLocation();
        // Same coordinate space as GPUI's AppKit mouse events: content points,
        // independent of the display's backing scale.
        let local = host.convertPointFromScreen(cursor);
        let height = host.contentView()?.frame().size.height;
        Some(Sample {
            relative_cursor: point(px(local.x as f32), px((height - local.y) as f32)),
            cursor: point(px(cursor.x as f32), px((top - cursor.y) as f32)),
            frame: Bounds::new(
                point(
                    px(frame.origin.x as f32),
                    px((top - frame.origin.y - frame.size.height) as f32),
                ),
                size(px(frame.size.width as f32), px(frame.size.height as f32)),
            ),
            screen_scale: 1.,
            left_down: NSEvent::pressedMouseButtons() & 1 != 0,
        })
    }

    pub fn move_to(window: &Window, origin: Point<Pixels>) {
        if let (Some(host), Some(top)) = (host(window), primary_top()) {
            host.setFrameOrigin(NSPoint::new(
                f32::from(origin.x).into(),
                top - f64::from(f32::from(origin.y)) - host.frame().size.height,
            ));
        }
    }

    pub fn resize(window: &Window, size: Size<Pixels>, cx: &App) {
        let Some(view) = view(window).map(NSView::retain) else {
            return;
        };
        // AppKit may deliver its resize callback synchronously. Running it
        // during GPUI's window update can leave the scene at the old extent,
        // even though the native frame is already the requested size.
        cx.foreground_executor()
            .spawn(async move {
                if let Some(host) = view.window() {
                    let before = host.frame();
                    host.setContentSize(NSSize::new(
                        f32::from(size.width).into(),
                        f32::from(size.height).into(),
                    ));
                    let after = host.frame();
                    let top = before.origin.y + before.size.height;
                    if after.origin.y + after.size.height != top {
                        host.setFrameOrigin(NSPoint::new(before.origin.x, top - after.size.height));
                    }
                }
            })
            .detach();
    }

    pub fn set_click_through(window: &Window, through: bool) {
        if let Some(host) = host(window)
            && host.ignoresMouseEvents() != through
        {
            host.setIgnoresMouseEvents(through);
        }
    }
}

#[cfg(windows)]
mod native {
    use gentle_core::pets::DesktopArea;
    use gpui_kit::{App, Window};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HTTRANSPARENT, MA_NOACTIVATE,
        MONITORINFOF_PRIMARY, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SetWindowLongPtrW, SetWindowPos, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_NCHITTEST,
        WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    };

    use super::*;

    fn host(window: &Window) -> Option<HWND> {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        Some(HWND(handle.hwnd.get() as _))
    }

    pub fn areas(cx: &App) -> Vec<DesktopArea> {
        let mut areas = Vec::new();
        for display in cx.displays() {
            // GPUI 0.3.11 uses the native HMONITOR value as its Windows DisplayId.
            let handle = HMONITOR(u64::from(display.id()) as _);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (mut x, mut y) = (96, 96);
            // SAFETY: GPUI supplied this monitor handle; out-parameters live through each call.
            if !unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
                continue;
            }
            let _ = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
            let area = DesktopArea {
                origin: (info.rcWork.left as f32, info.rcWork.top as f32),
                size: (
                    (info.rcWork.right - info.rcWork.left) as f32,
                    (info.rcWork.bottom - info.rcWork.top) as f32,
                ),
                scale: x as f32 / 96.,
            };
            if info.dwFlags & MONITORINFOF_PRIMARY != 0 {
                areas.insert(0, area);
            } else {
                areas.push(area);
            }
        }
        areas
    }

    // GPUI responds to WM_MOUSEACTIVATE with MA_ACTIVATE, so merely setting
    // NOACTIVATE would not be sufficient. Don't eat the sprite's mouse-down.
    unsafe extern "system" fn pet_messages(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
        id: usize,
        _: usize,
    ) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST
                if unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) }
                    & WS_EX_TRANSPARENT.0 as isize
                    != 0 =>
            {
                return LRESULT(HTTRANSPARENT as isize);
            }
            WM_NCDESTROY => {
                // The window is going away; a failed removal leaves nothing to undo.
                let _ = unsafe { RemoveWindowSubclass(hwnd, Some(pet_messages), id) };
            }
            _ => {}
        }
        unsafe { DefSubclassProc(hwnd, msg, w, l) }
    }

    pub fn initialize(window: &Window) -> bool {
        let Some(hwnd) = host(window) else {
            return false;
        };
        // SAFETY: this is our live GPUI window, on the creating UI thread.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(
                hwnd,
                GWL_EXSTYLE,
                style | (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 as isize,
            );
            // Windows 11 outlines and rounds every top-level window, even a
            // transparent one, which frames the pet in a visible box. Windows 10
            // has neither attribute; the calls just fail there.
            let border = COLORREF(DWMWA_COLOR_NONE);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &border as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&border) as u32,
            );
            let corners = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corners as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&corners) as u32,
            );
            if !SetWindowSubclass(hwnd, Some(pet_messages), 1, 0).as_bool() {
                eprintln!(
                    "gentle-shell-gpui: could not install the desktop pet's non-activating window handler"
                );
            }
        }
        true
    }

    pub fn sample(window: &Window) -> Option<Sample> {
        let hwnd = host(window)?;
        let mut frame = RECT::default();
        let mut cursor = POINT::default();
        // SAFETY: live HWND and writable Win32 out-parameters.
        unsafe {
            GetWindowRect(hwnd, &mut frame).ok()?;
            GetCursorPos(&mut cursor).ok()?;
        }
        // Read the HWND's current DPI after any move, not GPUI's cached scale.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 {
            return None;
        }
        Some(Sample {
            cursor: point(px(cursor.x as f32), px(cursor.y as f32)),
            frame: Bounds::new(
                point(px(frame.left as f32), px(frame.top as f32)),
                size(
                    px((frame.right - frame.left) as f32),
                    px((frame.bottom - frame.top) as f32),
                ),
            ),
            screen_scale: dpi as f32 / 96.,
            left_down: unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0,
        })
    }

    pub fn move_to(window: &Window, origin: Point<Pixels>) {
        if let Some(hwnd) = host(window) {
            // SAFETY: live HWND on the creating UI thread; preserve size and stacking.
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    f32::from(origin.x).round() as i32,
                    f32::from(origin.y).round() as i32,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                )
            };
        }
    }

    pub fn resize(window: &Window, size: Size<Pixels>, _: &App) {
        if let Some(hwnd) = host(window) {
            // SAFETY: live HWND on its UI thread; size is already in device pixels.
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    f32::from(size.width).round() as i32,
                    f32::from(size.height).round() as i32,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
                )
            };
        }
    }

    pub fn set_click_through(window: &Window, through: bool) {
        let Some(hwnd) = host(window) else { return };
        // Preserve GPUI's DirectComposition styles; do not force a layered window.
        unsafe {
            let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let mask = WS_EX_TRANSPARENT.0 as isize;
            let style = if through {
                current | mask
            } else {
                current & !mask
            };
            if style != current {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
            }
        }
    }
}
