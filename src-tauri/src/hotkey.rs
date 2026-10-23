//! Global push-to-talk hotkey using a low-level keyboard hook.
//!
//! The shortcut is any combination of one to three keys, stored as Windows
//! virtual-key codes. The generic modifier codes (Shift 0x10, Ctrl 0x11,
//! Alt 0x12, Win 0x5B) match either side; anything else matches exactly.
//!
//! The hook runs on its own thread with a message loop. It only tracks key state
//! and forwards edge events over a channel, so the callback stays well under the
//! Windows hook timeout.

use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage,
    HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

const VK_ESCAPE: u32 = 0x1B;
const VK_SHIFT: u32 = 0x10;
const VK_CTRL: u32 = 0x11;
const VK_ALT: u32 = 0x12;
const VK_SHIFT_L: u32 = 0xA0;
const VK_SHIFT_R: u32 = 0xA1;
const VK_CTRL_L: u32 = 0xA2;
const VK_CTRL_R: u32 = 0xA3;
const VK_ALT_L: u32 = 0xA4;
const VK_ALT_R: u32 = 0xA5;
const VK_WIN_L: u32 = 0x5B;
const VK_WIN_R: u32 = 0x5C;
/// Unassigned virtual key, injected so a released Win or Alt key doesn't open
/// the Start menu or focus an app's menu bar.
const VK_MASK: u16 = 0xE8;

pub const MAX_KEYS: usize = 3;
/// Ctrl + Win.
pub const DEFAULT_HOTKEY: [u32; 2] = [VK_CTRL, VK_WIN_L];
/// Alt + Shift + Z.
pub const DEFAULT_PASTE_LAST: [u32; 3] = [VK_SHIFT, VK_ALT, 0x5A];
/// Ctrl + Win + Alt: the dictation shortcut plus Alt. Pressing it starts
/// dictating on the way and turns into Command Mode once Alt joins.
pub const DEFAULT_COMMAND: [u32; 3] = [VK_CTRL, VK_WIN_L, VK_ALT];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The hotkey combination became fully pressed.
    Down,
    /// The hotkey combination was released.
    Up,
    /// Escape was pressed while recording.
    Cancel,
    /// Another key was pressed while the hotkey was held, so the user is typing
    /// a different shortcut (for example Ctrl+Win+Left).
    OtherKey,
    /// The paste-last shortcut was pressed.
    PasteLast,
    /// The Command Mode shortcut became fully pressed.
    CommandDown,
    /// The Command Mode shortcut was released.
    CommandUp,
}

static SENDER: OnceLock<Sender<Event>> = OnceLock::new();
static COMBO: [AtomicU32; MAX_KEYS] = [const { AtomicU32::new(0) }; MAX_KEYS];
static COMBO_LEN: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The paste-last shortcut; length 0 when it's off.
static PASTE: [AtomicU32; MAX_KEYS] = [const { AtomicU32::new(0) }; MAX_KEYS];
static PASTE_LEN: AtomicUsize = AtomicUsize::new(0);
static PASTE_ACTIVE: AtomicBool = AtomicBool::new(false);
/// The Command Mode shortcut; length 0 when Command Mode is off.
static COMMAND: [AtomicU32; MAX_KEYS] = [const { AtomicU32::new(0) }; MAX_KEYS];
static COMMAND_LEN: AtomicUsize = AtomicUsize::new(0);
static COMMAND_ACTIVE: AtomicBool = AtomicBool::new(false);
static USED: AtomicBool = AtomicBool::new(false);
static RECORDING: AtomicBool = AtomicBool::new(false);
static KEYS: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
/// Ordinary keys in the shortcut whose key-down was hidden from apps, so the
/// matching key-up is hidden too.
static SWALLOWED: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
/// Debug builds accept synthesized input when `MURMUR_ACCEPT_INJECTED=1`, so
/// the hotkey flow can be driven by test scripts.
static ACCEPT_INJECTED: AtomicBool = AtomicBool::new(false);
/// Tags keystrokes Murmur injects itself, so the hook can always skip them.
pub const OWN_INPUT_TAG: usize = 0x4D55_524D;

/// While the user is choosing a new shortcut: where the result goes.
static CAPTURE: Mutex<Option<Capture>> = parking_lot::const_mutex(None);

struct Capture {
    /// Which `record` call this is, so one ending can't clear a newer one.
    id: u64,
    keys: Vec<u32>,
    /// Keys already down when recording began (say, the Enter that clicked
    /// the button). Their repeats and key-ups pass through untouched.
    held: Vec<u32>,
    done: Sender<Result<Vec<u32>, String>>,
}

static NEXT_CAPTURE: AtomicU64 = AtomicU64::new(1);

/// Keys that type something. On their own they'd make a shortcut the user
/// can no longer type with, so they're only allowed in a combination.
fn is_typing_key(vk: u32) -> bool {
    matches!(vk,
        0x08 | 0x09 | 0x0D | 0x20 // Backspace, Tab, Enter, Space
        | 0x25..=0x28             // arrows
        | 0x2E                    // Delete
        | 0x30..=0x39 | 0x41..=0x5A // digits, letters
        | 0x60..=0x6F             // numpad
        | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2 // punctuation
    ) || vk == VK_ESCAPE
}

fn down(vk: u32) -> bool {
    KEYS[vk as usize].load(Ordering::Relaxed)
}

fn is_modifier(vk: u32) -> bool {
    matches!(
        vk,
        VK_SHIFT | VK_CTRL | VK_ALT | VK_SHIFT_L | VK_SHIFT_R | VK_CTRL_L | VK_CTRL_R | VK_ALT_L | VK_ALT_R | VK_WIN_L
            | VK_WIN_R
    )
}

/// Does a pressed key (always side-specific from the hook) satisfy one key of the shortcut?
fn satisfies(spec: u32, vk: u32) -> bool {
    match spec {
        VK_SHIFT => matches!(vk, VK_SHIFT_L | VK_SHIFT_R),
        VK_CTRL => matches!(vk, VK_CTRL_L | VK_CTRL_R),
        VK_ALT => matches!(vk, VK_ALT_L | VK_ALT_R),
        VK_WIN_L => matches!(vk, VK_WIN_L | VK_WIN_R),
        other => other == vk,
    }
}

fn combo() -> impl Iterator<Item = u32> {
    let len = COMBO_LEN.load(Ordering::Relaxed);
    (0..len).map(|i| COMBO[i].load(Ordering::Relaxed))
}

fn spec_down(spec: u32) -> bool {
    (0..256u32).any(|k| down(k) && satisfies(spec, k))
}

fn combo_down() -> bool {
    COMBO_LEN.load(Ordering::Relaxed) > 0 && combo().all(spec_down)
}

fn is_hotkey_key(vk: u32) -> bool {
    combo().any(|spec| satisfies(spec, vk))
}

/// All of the shortcut's other keys are held, so `vk` completes it.
fn completes_combo(vk: u32) -> bool {
    combo().filter(|&spec| !satisfies(spec, vk)).all(spec_down)
}

fn paste_combo() -> impl Iterator<Item = u32> {
    let len = PASTE_LEN.load(Ordering::Relaxed);
    (0..len).map(|i| PASTE[i].load(Ordering::Relaxed))
}

fn is_paste_key(vk: u32) -> bool {
    paste_combo().any(|spec| satisfies(spec, vk))
}

fn paste_down() -> bool {
    PASTE_LEN.load(Ordering::Relaxed) > 0 && paste_combo().all(spec_down)
}

fn command_combo() -> impl Iterator<Item = u32> {
    let len = COMMAND_LEN.load(Ordering::Relaxed);
    (0..len).map(|i| COMMAND[i].load(Ordering::Relaxed))
}

fn is_command_key(vk: u32) -> bool {
    command_combo().any(|spec| satisfies(spec, vk))
}

fn command_down() -> bool {
    COMMAND_LEN.load(Ordering::Relaxed) > 0 && command_combo().all(spec_down)
}

fn needs_mask(vk: u32) -> bool {
    matches!(vk, VK_WIN_L | VK_WIN_R | VK_ALT_L | VK_ALT_R)
}

fn send(event: Event) {
    if let Some(tx) = SENDER.get() {
        let _ = tx.send(event);
    }
}

fn key_input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: OWN_INPUT_TAG,
            },
        },
    }
}

/// A press and release of the unassigned mask key.
fn send_mask() {
    let inputs = [key_input(VK_MASK, false), key_input(VK_MASK, true)];
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

/// When each key last sent a key-down (a press or an auto-repeat), in the
/// hook's millisecond clock.
static LAST_DOWN: [AtomicU32; 256] = [const { AtomicU32::new(0) }; 256];
/// A key that's "down" but has been silent this long when a new key is
/// pressed is assumed to have been released without the hook hearing it.
const STALE_AFTER_MS: u32 = 5000;

/// Windows doesn't always tell the hook about a release: keys let go on the
/// secure desktop (Ctrl+Alt+Del, Win+L, a UAC prompt) stay "down" here.
/// GetAsyncKeyState can't settle it either: it reports nothing as held to a
/// background app like Murmur. So go by time instead. A key really being
/// held keeps sending repeats until another key is pressed after it, so when
/// a new key goes down, a key that has been silent for seconds is stale. A
/// stale Alt then can't turn a capital Z into the paste-last shortcut.
/// Only called for fresh presses, never for repeats, so holding the
/// dictation shortcut for minutes is fine.
fn forget_stale_keys(pressed: u32, now: u32) {
    for k in 0..256u32 {
        if k != pressed && down(k) && now.wrapping_sub(LAST_DOWN[k as usize].load(Ordering::Relaxed)) > STALE_AFTER_MS {
            KEYS[k as usize].store(false, Ordering::Relaxed);
        }
    }
}

/// Real (not injected) key presses so far; the correction watcher uses it
/// to tell the user's own edits from a page or app changing the text.
static TYPED: AtomicU64 = AtomicU64::new(0);

pub fn typed_count() -> u64 {
    TYPED.load(Ordering::Relaxed)
}

/// Swallows the real key-up and replays it after a masking keystroke.
fn release_masked(vk: u32) {
    let inputs = [
        key_input(VK_MASK, false),
        key_input(VK_MASK, true),
        key_input(vk as u16, true),
    ];
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

/// In a combination, either side of a modifier should work; a single key
/// (Right Alt, Right Ctrl) stays exactly that key.
fn normalise(keys: &[u32]) -> Vec<u32> {
    if keys.len() == 1 {
        return keys.to_vec();
    }
    let mut out: Vec<u32> = Vec::new();
    for &k in keys {
        let generic = match k {
            VK_SHIFT_L | VK_SHIFT_R => VK_SHIFT,
            VK_CTRL_L | VK_CTRL_R => VK_CTRL,
            VK_ALT_L | VK_ALT_R => VK_ALT,
            VK_WIN_R => VK_WIN_L,
            other => other,
        };
        if !out.contains(&generic) {
            out.push(generic);
        }
    }
    out
}

/// Recording a new shortcut: every key is hidden from apps until the user
/// lets go, then the combination is reported. Returns true to swallow.
fn capture_key(vk: u32, is_down: bool, is_up: bool) -> bool {
    let mut guard = CAPTURE.lock();
    let Some(capture) = guard.as_mut() else { return false };
    if capture.held.contains(&vk) {
        if is_up {
            capture.held.retain(|&k| k != vk);
        }
        return false;
    }
    if is_down {
        if vk == VK_ESCAPE && capture.keys.is_empty() {
            let _ = capture.done.send(Err("Cancelled".into()));
            *guard = None;
            return true;
        }
        if !capture.keys.contains(&vk) && capture.keys.len() < MAX_KEYS {
            capture.keys.push(vk);
        }
    }
    if is_up && !capture.keys.is_empty() && !capture.keys.iter().any(|&k| down(k)) {
        let result = match capture.keys.as_slice() {
            [single] if is_typing_key(*single) => {
                Err("A single typing key can't be the shortcut. Hold a modifier with it, or pick a key like F8".into())
            }
            keys => Ok(normalise(keys)),
        };
        let _ = capture.done.send(result);
        *guard = None;
    }
    true
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let injected = kb.flags & LLKHF_INJECTED != 0;
        let ours = kb.dwExtraInfo == OWN_INPUT_TAG;
        let accept = !injected || (!ours && ACCEPT_INJECTED.load(Ordering::Relaxed));
        if accept && kb.vkCode < 256 {
            let msg = wparam as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            if !injected && is_down {
                TYPED.fetch_add(1, Ordering::Relaxed);
            }
            if on_key(kb.vkCode, is_down, is_up, kb.time, false) {
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

/// Keys pressed while Murmur's own window has focus. Chromium (the window's
/// webview) takes the keyboard for itself then: no low-level hook on the PC,
/// Murmur's included, sees those keys, so the page reports them instead and
/// they go through the same handling. The page already has the key, so
/// nothing is hidden or masked for these.
pub fn window_key(vk: u32, is_down: bool) {
    if vk == 0 || vk >= 256 {
        return;
    }
    let now = LAST_DOWN.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
    on_key(vk, is_down, !is_down, now, true);
}

/// One key event, from the hook or from Murmur's window. True if it should
/// be hidden from apps.
fn on_key(vk: u32, is_down: bool, is_up: bool, time: u32, from_window: bool) -> bool {
    let repeat = is_down && down(vk);
    if is_down || is_up {
        KEYS[vk as usize].store(is_down, Ordering::Relaxed);
    }
    if is_down {
        LAST_DOWN[vk as usize].store(time, Ordering::Relaxed);
        if !repeat && !from_window {
            forget_stale_keys(vk, time);
        }
    }
    // A key whose press was hidden has its release hidden too, even if
    // the shortcut changed or recording started in between.
    let was_swallowed = !from_window && is_up && SWALLOWED[vk as usize].swap(false, Ordering::Relaxed);
    if capture_key(vk, is_down, is_up) || (was_swallowed && CAPTURE.lock().is_some()) {
        return true;
    }

    if is_down && vk == VK_ESCAPE && RECORDING.load(Ordering::Relaxed) {
        send(Event::Cancel);
    }
    // A key outside both shortcuts while one is held: the user is typing a
    // different shortcut. (Alt joining Ctrl+Win is Command Mode, not that.)
    let holding = ACTIVE.load(Ordering::Relaxed) || COMMAND_ACTIVE.load(Ordering::Relaxed);
    if is_down && holding && !is_hotkey_key(vk) && !is_command_key(vk) {
        send(Event::OtherKey);
    }

    // The paste-last shortcut fires once, as it's completed.
    let paste_now = paste_down();
    if paste_now && !PASTE_ACTIVE.swap(true, Ordering::Relaxed) {
        USED.store(true, Ordering::Relaxed);
        // The shortcut's letter is hidden, so Windows sees only Alt +
        // Shift, its "switch keyboard layout" chord. A masking
        // keystroke now stops that, whichever key is let go first.
        if !from_window && [VK_ALT_L, VK_ALT_R, VK_WIN_L, VK_WIN_R].iter().any(|&k| down(k)) {
            send_mask();
        }
        send(Event::PasteLast);
    } else if !paste_now {
        PASTE_ACTIVE.store(false, Ordering::Relaxed);
    }

    // An ordinary key in a shortcut (F8, Space, the Z of Shift+Alt+Z…)
    // mustn't also type into the app, so hide it whenever it completes
    // the shortcut.
    let command_now = command_down();
    let completes = (is_hotkey_key(vk) && completes_combo(vk))
        || (is_paste_key(vk) && paste_now)
        || (is_command_key(vk) && command_now);
    let ordinary = (is_hotkey_key(vk) || is_paste_key(vk) || is_command_key(vk)) && !is_modifier(vk);
    let mut swallow = false;
    if from_window {
        // Already delivered to the page; nothing to hide.
    } else if ordinary && is_down && completes {
        SWALLOWED[vk as usize].store(true, Ordering::Relaxed);
        swallow = true;
    } else if was_swallowed {
        swallow = true;
    }

    let now = combo_down();
    let was = ACTIVE.load(Ordering::Relaxed);
    if now && !was {
        ACTIVE.store(true, Ordering::Relaxed);
        USED.store(true, Ordering::Relaxed);
        send(Event::Down);
    } else if !now && was {
        ACTIVE.store(false, Ordering::Relaxed);
        send(Event::Up);
    }
    // After the dictation events, so a press that completes both shortcuts
    // at once starts listening first and then switches to Command Mode.
    let command_was = COMMAND_ACTIVE.load(Ordering::Relaxed);
    if command_now && !command_was {
        COMMAND_ACTIVE.store(true, Ordering::Relaxed);
        USED.store(true, Ordering::Relaxed);
        send(Event::CommandDown);
    } else if !command_now && command_was {
        COMMAND_ACTIVE.store(false, Ordering::Relaxed);
        send(Event::CommandUp);
    }
    if swallow {
        return true;
    }

    let shortcut_key = |k: u32| is_hotkey_key(k) || is_paste_key(k) || is_command_key(k);
    if is_up && shortcut_key(vk) && USED.load(Ordering::Relaxed) {
        let any_left = (0..256u32).any(|k| shortcut_key(k) && down(k));
        if !any_left {
            USED.store(false, Ordering::Relaxed);
        }
        if needs_mask(vk) && !from_window {
            release_masked(vk);
            return true;
        }
    }
    false
}

/// Installs the hook on a dedicated thread. Call once.
pub fn install(tx: Sender<Event>, hotkey: &[u32]) {
    set_hotkey(hotkey);
    let _ = SENDER.set(tx);
    if cfg!(debug_assertions) && std::env::var("MURMUR_ACCEPT_INJECTED").as_deref() == Ok("1") {
        ACCEPT_INJECTED.store(true, Ordering::Relaxed);
    }
    std::thread::Builder::new()
        .name("hotkey-hook".into())
        .spawn(|| unsafe {
            let module = GetModuleHandleW(null_mut());
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module, 0);
            if hook.is_null() {
                eprintln!("failed to install keyboard hook: {}", std::io::Error::last_os_error());
                return;
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .expect("spawn hotkey thread");
}

/// Sets the shortcut; an empty or oversized list falls back to Ctrl + Win.
pub fn set_hotkey(keys: &[u32]) {
    let keys: Vec<u32> = keys.iter().copied().filter(|&k| k > 0 && k < 256).collect();
    let keys = if keys.is_empty() || keys.len() > MAX_KEYS { DEFAULT_HOTKEY.to_vec() } else { keys };
    COMBO_LEN.store(0, Ordering::Relaxed);
    for (slot, key) in COMBO.iter().zip(&keys) {
        slot.store(*key, Ordering::Relaxed);
    }
    COMBO_LEN.store(keys.len(), Ordering::Relaxed);
}

/// Sets the paste-last shortcut; an empty list turns it off.
pub fn set_paste_last(keys: &[u32]) {
    let keys: Vec<u32> = keys.iter().copied().filter(|&k| k > 0 && k < 256).collect();
    PASTE_LEN.store(0, Ordering::Relaxed);
    if keys.is_empty() || keys.len() > MAX_KEYS {
        return;
    }
    for (slot, key) in PASTE.iter().zip(&keys) {
        slot.store(*key, Ordering::Relaxed);
    }
    PASTE_LEN.store(keys.len(), Ordering::Relaxed);
}

/// Sets the Command Mode shortcut; an empty list turns it off.
pub fn set_command(keys: &[u32]) {
    let keys: Vec<u32> = keys.iter().copied().filter(|&k| k > 0 && k < 256).collect();
    COMMAND_LEN.store(0, Ordering::Relaxed);
    if keys.is_empty() || keys.len() > MAX_KEYS {
        return;
    }
    for (slot, key) in COMMAND.iter().zip(&keys) {
        slot.store(*key, Ordering::Relaxed);
    }
    COMMAND_LEN.store(keys.len(), Ordering::Relaxed);
}

/// Either side of a modifier as the same key, sorted, no repeats.
fn generic_set(keys: &[u32]) -> Vec<u32> {
    let mut out: Vec<u32> = keys
        .iter()
        .map(|&k| match k {
            VK_SHIFT_L | VK_SHIFT_R => VK_SHIFT,
            VK_CTRL_L | VK_CTRL_R => VK_CTRL,
            VK_ALT_L | VK_ALT_R => VK_ALT,
            VK_WIN_R => VK_WIN_L,
            other => other,
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Why the Command Mode shortcut `command` can't be used next to the
/// dictation and paste-last shortcuts, or None if it can.
///
/// It may contain the whole dictation shortcut (Ctrl+Win+Alt over Ctrl+Win):
/// dictation starts on the way and switches to Command Mode when the last key
/// joins. It may not be the same as dictation, or part of it (then every
/// dictation would complete it), and it may not overlap paste-last that way
/// either way round.
pub fn command_clash(command: &[u32], dictation: &[u32], paste: &[u32]) -> Option<&'static str> {
    let c = generic_set(command);
    if c.is_empty() {
        return None;
    }
    let dictation = if dictation.is_empty() { DEFAULT_HOTKEY.to_vec() } else { dictation.to_vec() };
    let d = generic_set(&dictation);
    let within = |a: &[u32], b: &[u32]| a.iter().all(|k| b.contains(k));
    if within(&c, &d) {
        return Some("That's part of your dictation shortcut");
    }
    let p = generic_set(paste);
    if !p.is_empty() && (within(&c, &p) || within(&p, &c)) {
        return Some("That overlaps your paste-last shortcut");
    }
    None
}

/// Would the paste-last shortcut `paste` clash with the dictation shortcut
/// `dictation`? They clash when one's keys include all of the other's (either
/// side of a modifier counting as the same key): pressing the longer one
/// always completes the shorter one on the way.
pub fn shortcuts_clash(paste: &[u32], dictation: &[u32]) -> bool {
    let generic = |k: &[u32]| -> Vec<u32> {
        let mut out: Vec<u32> = k
            .iter()
            .map(|&k| match k {
                VK_SHIFT_L | VK_SHIFT_R => VK_SHIFT,
                VK_CTRL_L | VK_CTRL_R => VK_CTRL,
                VK_ALT_L | VK_ALT_R => VK_ALT,
                VK_WIN_R => VK_WIN_L,
                other => other,
            })
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    };
    let dictation = if dictation.is_empty() { DEFAULT_HOTKEY.to_vec() } else { dictation.to_vec() };
    let (a, b) = (generic(paste), generic(&dictation));
    !a.is_empty() && (a.iter().all(|k| b.contains(k)) || b.iter().all(|k| a.contains(k)))
}

/// Captures the next combination the user presses (up to three keys),
/// returned once they're all released. Esc alone cancels.
pub fn record(timeout: Duration) -> Result<Vec<u32>, String> {
    let (tx, rx) = channel();
    let id = NEXT_CAPTURE.fetch_add(1, Ordering::Relaxed);
    let held = (0..256u32).filter(|&k| down(k)).collect();
    let replaced = CAPTURE.lock().replace(Capture { id, keys: Vec::new(), held, done: tx });
    if let Some(older) = replaced {
        let _ = older.done.send(Err("Cancelled".into()));
    }
    let result = rx.recv_timeout(timeout).unwrap_or_else(|_| Err("Timed out".into()));
    let mut capture = CAPTURE.lock();
    if capture.as_ref().is_some_and(|c| c.id == id) {
        *capture = None;
    }
    result
}

/// Ends a `record` in progress, as if Esc had been pressed.
pub fn cancel_record() {
    if let Some(capture) = CAPTURE.lock().take() {
        let _ = capture.done.send(Err("Cancelled".into()));
    }
}

pub fn set_recording(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
}

/// Waits until no modifier keys are held, so a synthesized Ctrl+V isn't
/// turned into Ctrl+Win+V or Ctrl+Shift+V. False if they're still held when
/// `timeout` runs out. (Goes by the hook's record of the keys; Windows'
/// GetAsyncKeyState reports nothing held to a background app.)
pub fn wait_until_released(timeout: Duration) -> bool {
    let start = Instant::now();
    let modifiers = [
        VK_SHIFT_L, VK_SHIFT_R, VK_CTRL_L, VK_CTRL_R, VK_ALT_L, VK_ALT_R, VK_WIN_L, VK_WIN_R,
    ];
    let held = || modifiers.iter().any(|&k| down(k));
    while held() {
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}
