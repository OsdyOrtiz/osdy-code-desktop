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
}

pub use native::{areas, initialize, move_to, resize, sample, set_click_through};

#[cfg(target_os = "macos")]
mod native {
    use gentle_core::pets::DesktopArea;
    use gpui_kit::{App, Window};
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSEvent, NSPanel, NSScreen, NSView, NSWindow, NSWindowStyleMask};
    use objc2_foundation::{NSPoint, NSSize};

    use super::*;

    fn host(window: &Window) -> Option<Retained<NSWindow>> {
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        // GPUI owns this AppKit view for the lifetime of `window`.
        let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        view.window()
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
        let frame = host(window)?.frame();
        let cursor = NSEvent::mouseLocation();
        Some(Sample {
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

    pub fn resize(window: &Window, size: Size<Pixels>) {
        if let Some(host) = host(window) {
            host.setContentSize(NSSize::new(
                f32::from(size.width).into(),
                f32::from(size.height).into(),
            ));
        }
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
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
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
                unsafe { RemoveWindowSubclass(hwnd, Some(pet_messages), id) };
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

    pub fn resize(window: &Window, size: Size<Pixels>) {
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
