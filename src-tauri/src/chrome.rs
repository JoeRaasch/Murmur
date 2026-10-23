//! Window-frame colors. Windows paints title bars in the system accent color when
//! that setting is on, which clashes with the app; this sets them to match.

use tauri::{Theme, WebviewWindow};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
    DWMWA_USE_IMMERSIVE_DARK_MODE,
};

/// COLORREF is 0x00BBGGRR.
const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (b as u32) << 16 | (g as u32) << 8 | r as u32
}

pub fn apply(window: &WebviewWindow) {
    let Ok(handle) = window.hwnd() else { return };
    let hwnd = handle.0 as HWND;
    let dark = matches!(window.theme(), Ok(Theme::Dark));
    let (caption, text, border) = if dark {
        (rgb(0x1c, 0x1c, 0x20), rgb(0xd4, 0xd4, 0xda), rgb(0x2a, 0x2a, 0x30))
    } else {
        (rgb(0xf2, 0xf2, 0xf4), rgb(0x2a, 0x2a, 0x30), rgb(0xdc, 0xdc, 0xe0))
    };
    let dark_flag: i32 = dark as i32;
    unsafe {
        let set = |attr: i32, value: *const core::ffi::c_void, size: u32| {
            DwmSetWindowAttribute(hwnd, attr as u32, value, size);
        };
        set(DWMWA_USE_IMMERSIVE_DARK_MODE as i32, &dark_flag as *const _ as _, 4);
        set(DWMWA_CAPTION_COLOR as i32, &caption as *const _ as _, 4);
        set(DWMWA_TEXT_COLOR as i32, &text as *const _ as _, 4);
        set(DWMWA_BORDER_COLOR as i32, &border as *const _ as _, 4);
    }
}
