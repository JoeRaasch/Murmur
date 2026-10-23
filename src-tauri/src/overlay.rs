//! The floating dictation pill. It's a transparent, click-through, topmost
//! window that never takes focus, so the app being dictated into keeps it.

use tauri::{AppHandle, Manager};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, SetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};

/// Distance between the pill window and the bottom of the work area, in pixels.
const BOTTOM_MARGIN: i32 = 28;

fn hwnd(app: &AppHandle) -> Option<HWND> {
    let window = app.get_webview_window("overlay")?;
    window.hwnd().ok().map(|h| h.0 as HWND)
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("overlay") {
        window.set_ignore_cursor_events(true)?;
    }
    if let Some(h) = hwnd(app) {
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize);
        }
    }
    reposition(app);
    Ok(())
}

/// Centers the pill above the taskbar on the monitor the user is typing on,
/// and shows it without activating it.
pub fn reposition(app: &AppHandle) {
    let Some(h) = hwnd(app) else { return };
    unsafe {
        let target = GetForegroundWindow();
        let monitor = MonitorFromWindow(if target.is_null() { h } else { target }, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }
        let work: RECT = info.rcWork;
        let mut rect: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut rect);
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let pos = POINT {
            x: work.left + (work.right - work.left - width) / 2,
            y: work.bottom - height - BOTTOM_MARGIN,
        };
        SetWindowPos(h, HWND_TOPMOST, pos.x, pos.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}
