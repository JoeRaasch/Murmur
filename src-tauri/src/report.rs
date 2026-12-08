//! "Report a problem" and "Suggest a feature" (Help page): opens the
//! project's GitHub issue form in the browser, with the Murmur version and
//! PC details filled in. Nothing is sent from here: the person reads the
//! form and submits it themselves. The details never include transcripts,
//! dictation, names, folders or keys.

use anyhow::{bail, Result};

use crate::hardware;
use crate::settings::Settings;

/// Where the issue forms live (`.github/ISSUE_TEMPLATE`).
const ISSUES: &str = "https://github.com/JoeRaasch/murmur/issues/new";

/// Murmur's version, from Cargo.toml.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The lines that go in the form's "Murmur and PC details" box.
pub fn details(settings: &Settings) -> String {
    let a = hardware::current();
    let speech = if settings.dictation_engine == "parakeet" {
        "Parakeet".to_string()
    } else {
        let model = std::path::Path::new(&settings.model_path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "none yet".into());
        format!("Whisper ({model})")
    };
    [
        format!("Murmur {}", version()),
        windows_version(),
        a.summary.clone(),
        format!("PC type: {} · {}", tier_name(a.tier), a.hardware.arch),
        format!("Dictation: {speech}"),
    ]
    .join("\n")
}

fn tier_name(tier: hardware::Tier) -> &'static str {
    match tier {
        hardware::Tier::High => "fast NVIDIA card",
        hardware::Tier::Mid => "mid-range NVIDIA card",
        hardware::Tier::LowNvidia => "small NVIDIA card",
        hardware::Tier::Igpu => "AMD or Intel graphics",
        hardware::Tier::Cpu => "processor only",
        hardware::Tier::VeryLow => "low-power PC",
    }
}

/// "Windows 11 24H2 (build 26100)", read from the registry.
fn windows_version() -> String {
    let build: u32 = reg_string("CurrentBuildNumber").and_then(|b| b.parse().ok()).unwrap_or(0);
    // ProductName says "Windows 10" on Windows 11 too; the build number tells them apart.
    let name = if build >= 22000 { "Windows 11" } else { "Windows 10" };
    match reg_string("DisplayVersion") {
        Some(v) => format!("{name} {v} (build {build})"),
        None => format!("{name} (build {build})"),
    }
}

pub(crate) fn reg_string(value: &str) -> Option<String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key = HSTRING::from(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let value = HSTRING::from(value);
    let mut buf = [0u16; 128];
    let mut bytes = (buf.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if result.is_err() {
        return None;
    }
    let len = (bytes as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]);
    let text = text.trim_end_matches('\0').trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The issue form's address: "bug" (with the details filled in) or "idea".
pub fn url(kind: &str, details: &str) -> Result<String> {
    Ok(match kind {
        "bug" => format!("{ISSUES}?template=bug.yml&details={}", encode(details)),
        "idea" => format!("{ISSUES}?template=feature.yml"),
        _ => bail!("unknown kind of report"),
    })
}

/// Percent-encodes everything but unreserved characters (RFC 3986).
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Opens an address from `url` in the default browser.
pub fn open(url: &str) -> Result<()> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    // Only ever the project's own issue pages.
    if !url.starts_with(ISSUES) {
        bail!("refusing to open {url}");
    }
    let target = HSTRING::from(url);
    let result = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(target.as_ptr()), None, None, SW_SHOWNORMAL) };
    // ShellExecute returns a value above 32 on success.
    if result.0 as isize <= 32 {
        bail!("Windows couldn't open the browser");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_links_go_to_the_issue_forms() {
        let bug = url("bug", "Murmur 0.1.0\nWindows 11 24H2 (build 26100)").unwrap();
        assert!(bug.starts_with("https://github.com/JoeRaasch/murmur/issues/new?template=bug.yml&details="));
        assert!(bug.ends_with("Murmur%200.1.0%0AWindows%2011%2024H2%20%28build%2026100%29"));
        assert_eq!(url("idea", "").unwrap(), "https://github.com/JoeRaasch/murmur/issues/new?template=feature.yml");
        assert!(url("anything else", "").is_err());
    }

    #[test]
    fn only_the_issue_pages_open() {
        assert!(open("https://example.com/").is_err());
        assert!(open("file:///C:/Windows/System32/calc.exe").is_err());
    }

    /// What a report starts with on this PC: `cargo test --lib report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn print_details_on_this_pc() {
        println!("{}", details(&Settings::default()));
    }

    #[test]
    fn details_hold_no_folders() {
        let s = Settings { model_path: r"C:\Users\Someone\models\ggml-small.bin".into(), ..Settings::default() };
        let text = details(&s);
        assert!(text.starts_with(&format!("Murmur {}", version())));
        assert!(text.contains("Whisper (ggml-small.bin)"));
        assert!(!text.contains("Someone"));
    }
}
