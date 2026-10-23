//! Inserts text into whatever app has focus: put it on the clipboard, press
//! Ctrl+V, then put back what the user had copied.

use std::time::Duration;

use anyhow::Result;
use arboard::SetExtWindows;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardSequenceNumber,
    OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
};

const VK_CONTROL: u16 = 0x11;
const VK_V: u16 = 0x56;
const VK_C: u16 = 0x43;

fn key(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: crate::hotkey::OWN_INPUT_TAG,
            },
        },
    }
}

fn press_ctrl_v() {
    press_ctrl(VK_V);
}

fn press_ctrl(letter: u16) {
    let inputs = [key(VK_CONTROL, false), key(letter, false), key(letter, true), key(VK_CONTROL, true)];
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

/// Clipboard formats whose data isn't plain memory (bitmaps, metafiles,
/// palettes, owner-drawn, private and GDI-object formats). Windows
/// synthesises the common ones (CF_BITMAP from CF_DIB) on its own.
fn is_handle_format(format: u32) -> bool {
    matches!(format, 2 | 3 | 9 | 14 | 0x80 | 0x82 | 0x83 | 0x8E | 0x0200..=0x03FF)
}

/// More than this isn't worth holding on to; such a clipboard is left alone.
const MAX_SNAPSHOT: usize = 64 << 20;

/// What the user had on the clipboard before Murmur borrowed it.
enum Previous {
    Empty,
    /// Every memory-backed format, so rich text, HTML, images, files and
    /// apps' own formats (including the "don't record this" markers password
    /// managers set) all come back as they were.
    Formats(Vec<(u32, Vec<u8>)>),
    /// Couldn't be captured faithfully (e.g. very large); left alone rather
    /// than replaced with part of it.
    Other,
}

/// Opens the clipboard, retrying briefly while another app has it open.
fn open_clipboard() -> bool {
    for _ in 0..10 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

fn snapshot() -> Previous {
    if !open_clipboard() {
        return Previous::Other;
    }
    let mut formats = Vec::new();
    let mut total = 0usize;
    let mut complete = true;
    let mut format = 0;
    unsafe {
        loop {
            format = EnumClipboardFormats(format);
            if format == 0 {
                break;
            }
            if is_handle_format(format) {
                continue;
            }
            let handle = GetClipboardData(format);
            if handle.is_null() {
                continue;
            }
            let data = GlobalLock(handle) as *const u8;
            if data.is_null() {
                continue;
            }
            let size = GlobalSize(handle);
            total += size;
            if total > MAX_SNAPSHOT {
                GlobalUnlock(handle);
                complete = false;
                break;
            }
            formats.push((format, std::slice::from_raw_parts(data, size).to_vec()));
            GlobalUnlock(handle);
        }
        CloseClipboard();
    }
    match (complete, formats.is_empty()) {
        (false, _) => Previous::Other,
        (true, true) => Previous::Empty,
        // A password manager's content: cleared afterwards, never restored.
        (true, false) if is_sensitive(&formats) => Previous::Empty,
        (true, false) => Previous::Formats(formats),
    }
}

fn registered(name: &str) -> u32 {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
}

/// The marker password managers (and Murmur) set so clipboard history,
/// cloud sync and other clipboard monitors ignore the content.
const NO_MONITORING: &str = "ExcludeClipboardContentFromMonitorProcessing";

/// Whether a snapshot holds content its owner asked monitors to ignore (a
/// password manager's copied password). Such content is never put back:
/// the password manager clears the clipboard itself after a while, and a
/// restored copy would outlive that.
fn is_sensitive(formats: &[(u32, Vec<u8>)]) -> bool {
    let no_monitoring = registered(NO_MONITORING);
    formats.iter().any(|(f, _)| *f == no_monitoring)
}

/// Puts the snapshot back, marked as excluded from clipboard history, cloud
/// sync and clipboard monitors: it was already recorded (or deliberately
/// not) when the user copied it, and restoring it shouldn't add a second
/// entry.
fn restore(formats: &[(u32, Vec<u8>)]) {
    let no_history = registered("CanIncludeInClipboardHistory");
    let no_cloud = registered("CanUploadToCloudClipboard");
    let no_monitoring = registered(NO_MONITORING);
    if !open_clipboard() {
        return;
    }
    let zero = 0u32.to_ne_bytes();
    let originals = formats
        .iter()
        .filter(|(f, _)| *f != no_history && *f != no_cloud && *f != no_monitoring)
        .map(|(f, d)| (*f, d.as_slice()));
    let markers = [(no_history, &zero[..]), (no_cloud, &zero[..]), (no_monitoring, &zero[..])];
    unsafe {
        EmptyClipboard();
        for (format, data) in originals.chain(markers) {
            let memory = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1));
            if memory.is_null() {
                continue;
            }
            let target = GlobalLock(memory) as *mut u8;
            if target.is_null() {
                GlobalFree(memory);
                continue;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
            GlobalUnlock(memory);
            // On success the clipboard owns the memory.
            if SetClipboardData(format, memory).is_null() {
                GlobalFree(memory);
            }
        }
        CloseClipboard();
    }
}

fn clear() {
    if open_clipboard() {
        unsafe {
            EmptyClipboard();
            CloseClipboard();
        }
    }
}

/// Drops control characters a model might emit; a stray one pasted into a
/// terminal can act as a keystroke. Newlines and tabs are kept.
fn clean(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\n' | '\t' => Some(c),
            // Line and paragraph separators: an ordinary line break.
            '\u{2028}' | '\u{2029}' => Some('\n'),
            // Invisible formatting: zero-width spaces, direction overrides
            // (which can make text display as something else), word joiners
            // and byte-order marks. Zero-width joiners stay: emoji and some
            // scripts need them.
            '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}' | '\u{FEFF}' => None,
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// Text for a terminal: line breaks and tabs become single spaces, since a
/// line break runs the command and a tab completes it.
fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' | '\u{0B}' | '\u{0C}' | '\u{85}') {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// What is pasted: `clean`ed, and on one line when `terminal`.
fn prepare(text: &str, terminal: bool) -> String {
    let text = clean(text);
    if terminal { one_line(&text) } else { text }
}

/// One paste at a time, and the previous paste's clipboard restore finished
/// first. Otherwise a second paste would save the first one's text as "what
/// the user had copied", and their real clipboard would be lost.
static PASTING: parking_lot::Mutex<Option<std::thread::JoinHandle<()>>> = parking_lot::const_mutex(None);

/// What the user has selected in the app in front, read by pressing Ctrl+C
/// and waiting (up to `timeout`) for the clipboard to change. None when
/// nothing was copied (no selection, or an app that ignores Ctrl+C).
/// Whatever the user had on the clipboard is put back afterwards. Shares
/// `paste`'s turn, so the two never borrow the clipboard at the same time.
pub fn copy_selection(timeout: Duration) -> Result<Option<String>> {
    let mut turn = PASTING.lock();
    if let Some(restoring) = turn.take() {
        let _ = restoring.join();
    }
    let previous = snapshot();
    let before = unsafe { GetClipboardSequenceNumber() };
    press_ctrl(VK_C);
    let started = std::time::Instant::now();
    let mut changed = false;
    while started.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(15));
        if unsafe { GetClipboardSequenceNumber() } != before {
            changed = true;
            break;
        }
    }
    if !changed {
        return Ok(None);
    }
    // The app may write several formats one after another; let it finish.
    std::thread::sleep(Duration::from_millis(60));
    let text = arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok();
    // The selection never stays on the clipboard. (Clipboard history may
    // already have recorded the app's own copy; Command Mode tries UI
    // Automation first so this fallback is rare. See PRIVACY.md.)
    match previous {
        Previous::Formats(formats) => restore(&formats),
        // Nothing to put back (or a password manager's content): empty it.
        Previous::Empty | Previous::Other => clear(),
    }
    Ok(text.filter(|t| !t.is_empty()))
}

pub fn paste(text: &str, restore_clipboard: bool) -> Result<()> {
    let mut turn = PASTING.lock();
    if let Some(restoring) = turn.take() {
        let _ = restoring.join();
    }
    // Model output, snippets and spoken "new line" never put a line break
    // into a terminal, where it would run the command.
    let text = prepare(text, crate::learn::is_terminal(&crate::foreground::active_app()));
    let previous = if restore_clipboard { snapshot() } else { Previous::Other };
    let mut clipboard = arboard::Clipboard::new()?;
    // Keep dictations out of Win+V history, cloud clipboard sync and
    // clipboard monitors.
    clipboard.set().exclude_from_history().exclude_from_cloud().exclude_from_monitoring().text(text)?;
    drop(clipboard);
    let ours = unsafe { GetClipboardSequenceNumber() };
    // Give the clipboard owner change a moment to settle before the target app reads it.
    std::thread::sleep(Duration::from_millis(30));
    press_ctrl_v();

    if !matches!(previous, Previous::Other) {
        *turn = Some(std::thread::spawn(move || {
            // Apps read the clipboard asynchronously after Ctrl+V; restoring too
            // early pastes the old contents instead.
            std::thread::sleep(Duration::from_millis(450));
            // Leave it alone if anything (the user, another app) changed it meanwhile.
            if unsafe { GetClipboardSequenceNumber() } != ours {
                return;
            }
            match previous {
                Previous::Formats(formats) => restore(&formats),
                Previous::Empty => clear(),
                Previous::Other => {}
            }
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_get_one_line() {
        assert_eq!(prepare("git status\nrm -rf /\n", true), "git status rm -rf / ");
        assert_eq!(prepare("one\r\ntwo\n\nthree\tfour", true), "one two three four");
        assert_eq!(prepare("a\u{2028}b\u{2029}c", true), "a b c");
        assert_eq!(prepare("\nleading", true), "leading");
        // Anywhere else, line breaks and tabs are kept.
        assert_eq!(prepare("one\ntwo\tthree", false), "one\ntwo\tthree");
        assert_eq!(prepare("a\u{2028}b", false), "a\nb");
    }

    #[test]
    fn control_characters_are_dropped() {
        assert_eq!(prepare("ls\u{1b}[2J\u{7}", true), "ls[2J");
        assert_eq!(prepare("x\u{202E}y", false), "xy");
    }
}
