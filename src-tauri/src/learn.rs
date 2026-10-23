//! The dictionary that learns. After a paste, Murmur reads the text box it
//! pasted into back for a minute (through UI Automation, as screen readers
//! do). If the user fixes a word or two of what was pasted ("Kubernetis" → "Kubernetes"),
//! that's offered as a replacement rule. Nothing changes until they accept it.
//!
//! Kept narrow on purpose: only the box that received the paste, only while
//! its window stays in front, never password fields, terminals or password
//! managers, and only edits the user typed themselves, inside the pasted
//! words. Names only: anything with digits, @ or a web address is never
//! learned, so a page that rewrites text can't plant a lookalike address.
//! The text read is kept in memory for the comparison and nowhere else.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tauri::{AppHandle, Emitter};
use windows::core::Interface;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationValuePattern, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::rules::Rule;
use crate::settings::Settings;

/// How long after a paste corrections are looked for.
const WATCH_FOR: Duration = Duration::from_secs(60);
const POLL_EVERY: Duration = Duration::from_millis(1500);
/// Text boxes longer than this aren't read (a whole document, say).
const MAX_TEXT: usize = 20_000;
/// A UI Automation call into an app that stopped responding gives up after this.
const UIA_TIMEOUT_MS: u32 = 2000;
/// A correction is a re-spelling, not a rewrite: at most this many words
/// either side, and similar enough letters.
const MAX_WORDS: usize = 3;
const MIN_SIMILARITY: f32 = 0.6;
/// Short words need to be closer still, or "cat" → "hat" would pass.
const MIN_SIMILARITY_SHORT: f32 = 0.75;

/// Terminals, by name as `foreground::active_app` reports them ("Terminal"
/// is Windows Terminal). Their text is never read (tokens, command output),
/// and text pasted into them never contains a line break, which would run
/// the command. VS Code's integrated terminal runs inside the editor's own
/// process and can't be told apart from it, so VS Code isn't listed.
const TERMINALS: &[&str] = &[
    "terminal", "windowsterminal", "wt", "openconsole", "cmd", "powershell", "pwsh", "powershell_ise", "conhost",
    "putty", "kitty", "mintty", "wezterm", "wezterm-gui", "alacritty", "tabby", "hyper", "mobaxterm", "conemu",
    "conemu64", "termius", "wsl", "bash",
];

/// Password managers: their text is never read.
const PASSWORD_MANAGERS: &[&str] =
    &["1password", "bitwarden", "keepass", "keepassxc", "lastpass", "dashlane", "keeper", "enpass", "proton pass", "protonpass"];

/// A terminal (see `TERMINALS`).
pub fn is_terminal(app: &str) -> bool {
    TERMINALS.contains(&app.trim().to_lowercase().as_str())
}

/// A terminal or password manager, whose text Murmur never reads (Command
/// Mode uses this list too).
pub fn never_read(app: &str) -> bool {
    is_terminal(app) || PASSWORD_MANAGERS.contains(&app.trim().to_lowercase().as_str())
}

/// Bumped on every paste, so only the newest paste is watched.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// Suggestions waiting for the user's answer.
static PENDING: Mutex<Vec<Rule>> = parking_lot::const_mutex(Vec::new());

pub fn pending() -> Vec<Rule> {
    PENDING.lock().clone()
}

/// Only the main window shows suggestions.
fn announce(app: &AppHandle, list: Vec<Rule>) {
    let _ = app.emit_to("main", "corrections", list);
}

/// The user answered (Add or No thanks): drop it from the list.
pub fn forget(app: &AppHandle, rule: &Rule) {
    let list = {
        let mut pending = PENDING.lock();
        pending.retain(|r| !(r.heard == rule.heard && r.write == rule.write));
        pending.clone()
    };
    announce(app, list);
}

fn offer(app: &AppHandle, rule: Rule) {
    let list = {
        let mut pending = PENDING.lock();
        if pending.iter().any(|r| r.heard.eq_ignore_ascii_case(&rule.heard)) {
            return;
        }
        pending.push(rule);
        pending.clone()
    };
    announce(app, list);
}

/// Starts watching the focused text box for corrections to `pasted`, which
/// went into `target_app`.
pub fn watch(app: AppHandle, settings: Arc<Mutex<Settings>>, pasted: String, target_app: &str) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    if never_read(target_app) {
        return;
    }
    std::thread::spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        if let Some(rule) = watch_focused(generation, &pasted) {
            let s = settings.lock().clone();
            let known = s.replacements.iter().chain(&s.ignored_corrections).any(|r| r.heard.eq_ignore_ascii_case(&rule.heard));
            if !known && s.learn_corrections {
                offer(&app, rule);
            }
        }
        CoUninitialize();
    });
}

/// The text of a text box: its document (capped), or its value for simple
/// fields.
unsafe fn read(element: &IUIAutomationElement) -> Option<String> {
    if element.CurrentIsPassword().is_ok_and(|p| p.as_bool()) {
        return None;
    }
    let text = if let Ok(text) = element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
        text.DocumentRange().ok()?.GetText(MAX_TEXT as i32 + 1).ok()?.to_string()
    } else {
        let value = element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok()?;
        value.CurrentValue().ok()?.to_string()
    };
    (text.chars().count() <= MAX_TEXT).then_some(text)
}

unsafe fn watch_focused(generation: u64, pasted: &str) -> Option<Rule> {
    // Let the app take the paste in first.
    std::thread::sleep(Duration::from_millis(600));
    let window = GetForegroundWindow();
    let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
    if let Ok(timeouts) = automation.cast::<IUIAutomation2>() {
        let _ = timeouts.SetConnectionTimeout(UIA_TIMEOUT_MS);
        let _ = timeouts.SetTransactionTimeout(UIA_TIMEOUT_MS);
    }
    let element = automation.GetFocusedElement().ok()?;
    let before = read(&element)?;
    let typed_at_start = crate::hotkey::typed_count();
    let started = Instant::now();
    let mut last: Option<Rule> = None;
    while started.elapsed() < WATCH_FOR {
        std::thread::sleep(POLL_EVERY);
        // A newer paste, or the user moved to another window: stop reading.
        if GENERATION.load(Ordering::SeqCst) != generation || GetForegroundWindow() != window {
            return None;
        }
        let now = read(&element)?;
        let found = match edit(&before, &now, pasted) {
            Edit::Unchanged | Edit::InProgress => None,
            Edit::Correction(rule) => Some(rule),
            // Something other than a small fix to the paste: the user has
            // moved on (sent the message, kept writing), so stop watching.
            Edit::Other => return None,
        };
        // Offer it once it has stayed the same for a poll (a word still being
        // typed isn't suggested half-finished), and only if the user typed:
        // a page script or a co-editor changing the text isn't a correction.
        let user_typed = crate::hotkey::typed_count() > typed_at_start;
        if found.is_some() && found == last && user_typed {
            return found;
        }
        last = found;
    }
    None
}

#[derive(Debug, PartialEq)]
enum Edit {
    Unchanged,
    /// A small change inside the pasted words that isn't a usable
    /// correction yet (a word half deleted or retyped).
    InProgress,
    Correction(Rule),
    Other,
}

fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

fn lower_words(text: &str) -> Vec<String> {
    text.split_whitespace().map(|w| bare(w).to_lowercase()).collect()
}

/// Where `pasted` sits in `words` (the last place it occurs), as a word range.
fn locate(words: &[String], pasted: &[String]) -> Option<std::ops::Range<usize>> {
    if pasted.is_empty() || pasted.len() > words.len() {
        return None;
    }
    (0..=words.len() - pasted.len()).rev().find(|&i| words[i..i + pasted.len()] == *pasted).map(|i| i..i + pasted.len())
}

/// What changed between `before` and `now`, judged against where `pasted` is.
fn edit(before: &str, now: &str, pasted: &str) -> Edit {
    if before == now {
        return Edit::Unchanged;
    }
    let a: Vec<&str> = before.split_whitespace().collect();
    let b: Vec<&str> = now.split_whitespace().collect();
    let Some(span) = locate(&lower_words(before), &lower_words(pasted)) else { return Edit::Other };
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (start, end) = (prefix, a.len() - suffix);
    // The change has to be inside the words Murmur typed.
    if start < span.start || end > span.end || (start == end && b.len() == a.len()) {
        return if start == end && a.len() == b.len() { Edit::Unchanged } else { Edit::Other };
    }
    let removed: Vec<&str> = a[start..end].iter().map(|w| bare(w)).filter(|w| !w.is_empty()).collect();
    let added: Vec<&str> = b[prefix..b.len() - suffix].iter().map(|w| bare(w)).filter(|w| !w.is_empty()).collect();
    if removed.len() > MAX_WORDS || added.len() > MAX_WORDS {
        return Edit::Other;
    }
    match correction(&removed, &added) {
        Some(rule) => Edit::Correction(rule),
        None => Edit::InProgress,
    }
}

/// Text that could be an address, number or link: never learned, so text a
/// page or app rewrites can't turn into "always write this lookalike".
fn looks_sensitive(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_digit())
        || text.contains(['@', '/', '\\', ':'])
        || text.to_lowercase().contains("www")
        || text.split_whitespace().any(|w| bare(w).contains('.'))
}

/// Only letters of one script, ordinary punctuation and spaces: no invisible
/// characters, and no Latin word with a Cyrillic or Greek lookalike inside.
fn plain_text(text: &str) -> bool {
    let mut scripts = 0u8;
    for c in text.chars() {
        let script = match c as u32 {
            0x0041..=0x024F => 1,
            0x0370..=0x03FF => 2,
            0x0400..=0x04FF => 4,
            _ if c.is_alphabetic() => 8,
            _ if c == ' ' || c == '-' || c == '\'' || c == '’' => 0,
            _ => return false,
        };
        scripts |= script;
    }
    scripts.count_ones() <= 1
}

/// "report" → "reports", "its" → "it's": grammar, not a mishearing.
fn only_grammar(a: &str, b: &str) -> bool {
    let strip = |s: &str| s.replace(['\'', '’'], "");
    let (a, b) = (strip(a), strip(b));
    if a == b {
        return true;
    }
    let (short, long) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    long.strip_prefix(short.as_str()).is_some_and(|rest| matches!(rest, "s" | "es" | "d" | "ed" | "ing" | "ly"))
}

/// Is `removed` → `added` a re-spelling worth remembering?
fn correction(removed: &[&str], added: &[&str]) -> Option<Rule> {
    if removed.is_empty() || added.is_empty() {
        return None;
    }
    let (heard, write) = (removed.join(" "), added.join(" "));
    let (h, w) = (heard.to_lowercase(), write.to_lowercase());
    if heard == write || write.len() > 60 || looks_sensitive(&heard) || looks_sensitive(&write) {
        return None;
    }
    if !plain_text(&heard) || !plain_text(&write) || only_grammar(&h, &w) {
        return None;
    }
    let needed = if h.chars().count().max(w.chars().count()) < 5 { MIN_SIMILARITY_SHORT } else { MIN_SIMILARITY };
    (h == w || similarity(&h, &w) >= needed).then_some(Rule { heard, write })
}

/// 1 for the same letters, 0 for nothing in common (edit distance based).
fn similarity(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            let next = (row[j + 1] + 1).min(row[j] + 1).min(prev + cost);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    let longest = a.len().max(b.len()).max(1);
    1.0 - row[b.len()] as f32 / longest as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_are_recognised() {
        for app in [
            "Terminal", "Cmd", "Powershell", "Pwsh", "Mintty", "Wezterm-gui", "Alacritty", "Tabby", "Hyper",
            "MobaXterm", "ConEmu", "ConEmu64", "Kitty", "Putty", "WindowsTerminal", "OpenConsole",
        ] {
            assert!(is_terminal(app), "{app}");
            assert!(never_read(app), "{app}");
        }
        for app in ["VS Code", "Notepad", "Chrome", "Word"] {
            assert!(!is_terminal(app), "{app}");
        }
        assert!(never_read("1Password") && !is_terminal("1Password"));
    }

    fn rule(heard: &str, write: &str) -> Edit {
        Edit::Correction(Rule { heard: heard.into(), write: write.into() })
    }

    #[test]
    fn spots_a_respelled_word() {
        let pasted = "Deploy it with Kubernetis today.";
        let before = format!("Hi team, {pasted} Thanks");
        let now = "Hi team, Deploy it with Kubernetes today. Thanks";
        assert_eq!(edit(&before, now, pasted), rule("Kubernetis", "Kubernetes"));
    }

    #[test]
    fn spots_a_two_word_fix() {
        let pasted = "I use jango rest daily";
        assert_eq!(edit(pasted, "I use Django Rest daily", pasted), rule("jango rest", "Django Rest"));
    }

    #[test]
    fn a_word_being_retyped_is_in_progress() {
        let pasted = "Deploy it with Kubernetis today.";
        assert_eq!(edit(pasted, "Deploy it with  today.", pasted), Edit::InProgress);
        assert_eq!(edit(pasted, "Deploy it with Kube today.", pasted), Edit::InProgress);
    }

    #[test]
    fn ignores_rewrites_and_other_text() {
        let pasted = "See you Tuesday.";
        // A different word, not a re-spelling.
        assert_eq!(edit(pasted, "See you Wednesday.", pasted), Edit::InProgress);
        // A whole sentence rewritten.
        assert_eq!(edit(pasted, "Can't make it this week, sorry about that.", pasted), Edit::Other);
        // A change outside what was pasted.
        let before = format!("Dear team, {pasted}");
        assert_eq!(edit(&before, "Dear crew, See you Tuesday.", pasted), Edit::Other);
    }

    #[test]
    fn only_the_pasted_copy_counts() {
        // "team" is in the paste too, but the user edited the earlier one.
        let pasted = "I told the team hi";
        let before = format!("Dear team, {pasted}");
        assert_eq!(edit(&before, "Dear crew, I told the team hi", pasted), Edit::Other);
    }

    #[test]
    fn grammar_and_short_words_are_not_learned() {
        assert_eq!(correction(&["report"], &["reports"]), None);
        assert_eq!(correction(&["its"], &["it's"]), None);
        assert_eq!(correction(&["Cat"], &["Hat"]), None);
    }

    #[test]
    fn addresses_numbers_and_lookalikes_are_never_learned() {
        assert_eq!(correction(&["sales@acme.com"], &["sales@acrne.com"]), None);
        assert_eq!(correction(&["paypal.com"], &["paypa1.com"]), None);
        assert_eq!(correction(&["Acme"], &["Acmе"]), None); // Cyrillic е
        assert_eq!(correction(&["GitHub"], &["Git\u{200B}Hub"]), None);
    }
}
