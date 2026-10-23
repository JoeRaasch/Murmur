//! API keys for the cloud models (and the calendar link, see calendar.rs),
//! kept out of settings.json. They're stored
//! encrypted with Windows DPAPI, so only this Windows account on this PC can
//! read them, and the UI only ever sees whether a key is set and its last
//! four characters.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{bail, Result};
use parking_lot::Mutex;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

struct Keys {
    path: PathBuf,
    /// Provider id ("claude", "openai", "gemini") → key.
    keys: BTreeMap<String, String>,
    /// The file was there but couldn't be decrypted (another PC or Windows
    /// account, or damaged). It's set aside before the next save instead of
    /// being overwritten.
    unreadable: bool,
}

static KEYS: OnceLock<Mutex<Keys>> = OnceLock::new();

/// Mixed into the encryption, so other apps using DPAPI for this account
/// can't decrypt the file by accident.
const ENTROPY: &[u8] = b"Murmur API keys v1";

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 }
}

fn protect(plain: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let input = blob(plain);
    let entropy = blob(ENTROPY);
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let ok = unsafe {
        if encrypt {
            CryptProtectData(&input, std::ptr::null(), &entropy, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, std::ptr::null_mut(), &entropy, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        }
    };
    if ok == 0 {
        bail!("Windows couldn't {} the API keys: {}", if encrypt { "encrypt" } else { "decrypt" }, std::io::Error::last_os_error());
    }
    let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { LocalFree(out.pbData as _) };
    Ok(bytes)
}

fn read(path: &Path) -> Keys {
    let empty = |unreadable| Keys { path: path.to_path_buf(), keys: BTreeMap::new(), unreadable };
    let Ok(sealed) = std::fs::read(path) else { return empty(false) };
    match protect(&sealed, false).and_then(|plain| Ok(serde_json::from_slice(&plain)?)) {
        Ok(keys) => Keys { path: path.to_path_buf(), keys, unreadable: false },
        Err(e) => {
            eprintln!("API keys unreadable (from another PC or account?): {e}. The file is kept and set aside before the next save.");
            empty(true)
        }
    }
}

/// Loads the key file. Call once at startup, before anything asks for a key.
pub fn init(path: PathBuf) {
    let _ = KEYS.set(Mutex::new(read(&path)));
}

/// Renames an unreadable key file to `api-keys.bin.unreadable-<timestamp>`
/// so saving a new key never destroys keys another account could still read.
fn set_aside(path: &Path) -> Result<PathBuf> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "api-keys.bin".into());
    let backup = path.with_file_name(format!("{name}.unreadable-{stamp}"));
    std::fs::rename(path, &backup)?;
    eprintln!("Unreadable API key file kept as {}", backup.display());
    Ok(backup)
}

/// Writes the keys, setting an unreadable file aside first.
fn save(store: &mut Keys) -> Result<()> {
    if let Some(dir) = store.path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if store.unreadable {
        if store.path.exists() {
            set_aside(&store.path)?;
        }
        store.unreadable = false;
    }
    let sealed = protect(&serde_json::to_vec(&store.keys)?, true)?;
    let tmp = store.path.with_extension("tmp");
    std::fs::write(&tmp, sealed)?;
    std::fs::rename(&tmp, &store.path)?;
    Ok(())
}

fn env_var(provider: &str) -> Option<&'static str> {
    match provider {
        "claude" => Some("ANTHROPIC_API_KEY"),
        "openai" => Some("OPENAI_API_KEY"),
        "gemini" => Some("GEMINI_API_KEY"),
        // Other secrets (the calendar link) only come from the store.
        _ => None,
    }
}

/// The saved key, or (debug builds only, for development) the provider's
/// usual environment variable. Release builds never read keys from the
/// environment, so another program can't slip one in.
pub fn get(provider: &str) -> Option<String> {
    let saved = KEYS.get().and_then(|k| k.lock().keys.get(provider).cloned());
    saved
        .or_else(|| cfg!(debug_assertions).then(|| env_var(provider).and_then(|v| std::env::var(v).ok())).flatten())
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

/// Saves (or, when empty, removes) a key.
pub fn set(provider: &str, key: &str) -> Result<()> {
    let Some(store) = KEYS.get() else { bail!("API keys aren't loaded yet") };
    let mut store = store.lock();
    let key = key.trim();
    if key.is_empty() {
        store.keys.remove(provider);
    } else {
        store.keys.insert(provider.to_string(), key.to_string());
    }
    save(&mut store)
}

/// What the UI may show about a key: "…abcd", or `None` when there isn't one.
pub fn hint(provider: &str) -> Option<String> {
    let key = get(provider)?;
    let tail: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    Some(format!("…{tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_key_file_is_kept_before_saving() {
        let dir = std::env::temp_dir().join(format!("murmur-secrets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("api-keys.bin");
        std::fs::write(&path, b"not a DPAPI blob").unwrap();

        let mut store = read(&path);
        assert!(store.unreadable && store.keys.is_empty());
        store.keys.insert("claude".into(), "sk-new".into());
        save(&mut store).unwrap();

        let kept: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("api-keys.bin.unreadable-"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read(kept[0].path()).unwrap(), b"not a DPAPI blob");
        // The new file reads back, and a second save doesn't set anything else aside.
        let mut again = read(&path);
        assert!(!again.unreadable);
        assert_eq!(again.keys.get("claude").map(String::as_str), Some("sk-new"));
        save(&mut again).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
