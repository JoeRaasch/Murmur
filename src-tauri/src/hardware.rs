//! What this PC can run: graphics cards (with their own memory), RAM, cores,
//! processor type and whether NVIDIA's CUDA driver is there. From that, a
//! plain-language tier and the components and settings that suit it, so a
//! modest laptop gets a setup that keeps dictation quick instead of the
//! large models a 24 GB graphics card can carry.
//!
//! `probe` reads the hardware (once; `current` caches it). `assess` is pure,
//! so the tier rules are unit-tested with made-up PCs.

use std::path::PathBuf;
use std::sync::OnceLock;

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

impl Vendor {
    fn from_pci(id: u32) -> Self {
        match id {
            0x10DE => Self::Nvidia,
            0x1002 | 0x1022 => Self::Amd,
            0x8086 => Self::Intel,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub vendor: Vendor,
    pub name: String,
    /// The card's own memory; integrated graphics report a small carve-out.
    pub dedicated_vram_mb: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub gpus: Vec<Gpu>,
    /// Index into `gpus`: NVIDIA first, then the most dedicated memory.
    pub best_gpu: Option<usize>,
    pub ram_mb: u64,
    pub physical_cores: u32,
    pub logical_cores: u32,
    /// "x64" or "arm64" (the processor, not this build of Murmur).
    pub arch: &'static str,
    /// NVIDIA driver version as NVIDIA writes it (e.g. 566.36), when the
    /// graphics driver reports it.
    pub nvidia_driver: Option<f32>,
    /// nvcuda.dll is in the system folder, so CUDA builds can run.
    pub has_cuda: bool,
    pub has_avx2: bool,
}

impl Hardware {
    pub fn best(&self) -> Option<&Gpu> {
        self.best_gpu.and_then(|i| self.gpus.get(i))
    }

    fn nvidia(&self) -> Option<&Gpu> {
        self.best().filter(|g| g.vendor == Vendor::Nvidia)
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tier {
    /// NVIDIA with 12 GB or more.
    High,
    /// NVIDIA with 6–11 GB.
    Mid,
    /// NVIDIA with less than 6 GB, or a driver too old for the CUDA builds.
    LowNvidia,
    /// AMD or Intel graphics, 16 GB of RAM or more.
    Igpu,
    /// No usable graphics card, 8 GB of RAM or more.
    Cpu,
    /// Under 8 GB of RAM, two cores or fewer, or an ARM processor.
    VeryLow,
}

impl Tier {
    /// The engines run on the processor.
    pub fn cpu_only(self) -> bool {
        matches!(self, Tier::Igpu | Tier::Cpu | Tier::VeryLow)
    }
}

/// The oldest driver with CUDA 12.4, which the CUDA builds need.
pub const MIN_NVIDIA_DRIVER: f32 = 551.0;

/// Whisper models Murmur can download, smallest last. See `components::speech_variant`.
pub const SPEECH_LARGE: &str = "large-v3";
pub const SPEECH_MEDIUM: &str = "medium";
pub const SPEECH_TURBO: &str = "large-v3-turbo";
pub const SPEECH_TURBO_Q5: &str = "large-v3-turbo-q5_0";
pub const SPEECH_SMALL: &str = "small";
pub const SPEECH_BASE: &str = "base";
pub const SPEECH_TINY: &str = "tiny";

/// Command/polish model sizes. See `components::command_variant`.
pub const COMMAND_9B: &str = "9b";
pub const COMMAND_4B: &str = "4b";

/// What suits a tier. `english` is whether the person mostly speaks English
/// (Setup asks), which decides between Parakeet and a smaller whisper.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recommendation {
    /// Speech model variant (see the SPEECH_* names).
    pub speech_model: &'static str,
    /// "whisper" or "parakeet".
    pub dictation_engine: &'static str,
    /// Component ids to pre-check in setup.
    pub components: Vec<&'static str>,
    /// Command/polish model variant, or "" when the cloud suits better.
    pub command_model: &'static str,
    /// "local" or "cloud".
    pub translation: &'static str,
    pub notes: &'static str,
    pub polish: &'static str,
    /// Live meeting drafts: how often the unfinished sentence is re-transcribed.
    /// None turns drafts off.
    pub draft_every_ms: Option<u64>,
    /// Shown in setup when this PC will struggle.
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assessment {
    pub hardware: Hardware,
    pub tier: Tier,
    /// One line: "NVIDIA GeForce RTX 4060 · 8 GB".
    pub summary: String,
    /// What it means, in plain words.
    pub verdict: String,
    /// Why this tier (shown under the verdict).
    pub reason: String,
    pub english: Recommendation,
    pub other_languages: Recommendation,
}

fn gb(mb: u64) -> String {
    let gb = mb as f64 / 1024.0;
    // Windows reports a little under the size on the box (16 GB shows as 15.7).
    if gb >= 3.0 {
        format!("{} GB", gb.round())
    } else {
        format!("{gb:.1} GB")
    }
}

pub fn tier(hw: &Hardware) -> (Tier, String) {
    let ram = hw.ram_mb;
    if hw.arch == "arm64" {
        return (Tier::VeryLow, "This PC has an ARM processor, which runs Murmur's engines more slowly.".into());
    }
    if ram < 7_600 {
        // 8 GB machines report a little under 8192 MB.
        return (Tier::VeryLow, format!("This PC has {} of memory; local models need more.", gb(ram)));
    }
    if hw.physical_cores <= 2 {
        return (Tier::VeryLow, format!("This PC's processor has {} cores; speech recognition needs more.", hw.physical_cores));
    }
    if let Some(gpu) = hw.nvidia() {
        let vram = gpu.dedicated_vram_mb;
        if !hw.has_cuda {
            // The card is there but CUDA isn't: treat it like any other graphics.
            let (tier, _) = without_nvidia(hw);
            return (tier, "The NVIDIA driver's CUDA part is missing, so the engines use the processor. Installing NVIDIA's driver fixes that.".into());
        }
        if hw.nvidia_driver.is_some_and(|v| v < MIN_NVIDIA_DRIVER) {
            return (
                Tier::LowNvidia,
                format!(
                    "The NVIDIA driver ({:.2}) is older than {MIN_NVIDIA_DRIVER:.0}, which the graphics card engines need. Update it for full speed.",
                    hw.nvidia_driver.unwrap_or_default()
                ),
            );
        }
        // Cards report a little under their size (a 12 GB card ≈ 12 270 MB).
        return if vram >= 11_800 {
            (Tier::High, format!("{} of graphics memory runs speech, translation and Command Mode on the card.", gb(vram)))
        } else if vram >= 5_800 {
            (Tier::Mid, format!("{} of graphics memory fits speech and translation; larger models go to the cloud.", gb(vram)))
        } else {
            (Tier::LowNvidia, format!("{} of graphics memory fits a compact speech model; the rest goes to the cloud.", gb(vram)))
        };
    }
    without_nvidia(hw)
}

fn without_nvidia(hw: &Hardware) -> (Tier, String) {
    let other_gpu = hw.best().filter(|g| matches!(g.vendor, Vendor::Amd | Vendor::Intel | Vendor::Nvidia));
    if other_gpu.is_some() && hw.ram_mb >= 15_500 {
        return (Tier::Igpu, format!("No NVIDIA graphics card, so speech runs on the processor; {} of memory leaves room for local translation.", gb(hw.ram_mb)));
    }
    (Tier::Cpu, "No NVIDIA graphics card, so speech runs on the processor.".into())
}

fn verdict(tier: Tier) -> &'static str {
    match tier {
        Tier::High => "Great for everything on this PC: dictation, translation and Command Mode",
        Tier::Mid => "Good for local dictation and translation",
        Tier::LowNvidia => "Good for local dictation; translation and notes work best in the cloud",
        Tier::Igpu => "Fine for dictation; meeting drafts update a little slower",
        Tier::Cpu => "Fine for dictation; translation and notes work best in the cloud",
        Tier::VeryLow => "Dictation works, but slowly; everything else is best in the cloud",
    }
}

pub fn recommend(hw: &Hardware, tier: Tier, english: bool) -> Recommendation {
    let vram = hw.nvidia().map_or(0, |g| g.dedicated_vram_mb);
    let mut components = vec!["speech-engine", "speech-model", "meeting-models"];
    let gpu = |components: &mut Vec<&'static str>| {
        // A 9 MB processor engine, used if the graphics card's won't start.
        components.push("speech-engine-cpu");
    };
    match tier {
        Tier::High => {
            gpu(&mut components);
            components.extend(["translator-engine", "translator-model"]);
            Recommendation {
                speech_model: SPEECH_TURBO,
                dictation_engine: "whisper",
                components,
                command_model: COMMAND_9B,
                translation: "local",
                // The notes model needs about 17 GB next to speech and translation.
                notes: if vram >= 22_000 { "local" } else { "cloud" },
                polish: "local",
                draft_every_ms: Some(1500),
                warning: None,
            }
        }
        Tier::Mid => {
            gpu(&mut components);
            components.extend(["translator-engine", "translator-model"]);
            Recommendation {
                speech_model: SPEECH_TURBO,
                dictation_engine: "whisper",
                components,
                command_model: COMMAND_4B,
                translation: "local",
                notes: "cloud",
                polish: "local",
                draft_every_ms: Some(1500),
                warning: None,
            }
        }
        Tier::LowNvidia => {
            gpu(&mut components);
            Recommendation {
                speech_model: SPEECH_TURBO_Q5,
                dictation_engine: "whisper",
                components,
                command_model: "",
                translation: "cloud",
                notes: "cloud",
                polish: "cloud",
                draft_every_ms: Some(1500),
                warning: None,
            }
        }
        Tier::Igpu | Tier::Cpu => {
            if english {
                components.push("english-speech-model");
            }
            if tier == Tier::Igpu {
                // llama.cpp's Vulkan build runs TranslateGemma on AMD and Intel graphics.
                components.extend(["translator-engine", "translator-model"]);
            }
            Recommendation {
                speech_model: SPEECH_SMALL,
                dictation_engine: if english { "parakeet" } else { "whisper" },
                components,
                command_model: "",
                translation: if tier == Tier::Igpu { "local" } else { "cloud" },
                notes: "cloud",
                polish: "cloud",
                draft_every_ms: Some(4000),
                warning: None,
            }
        }
        Tier::VeryLow => {
            if english {
                components.push("english-speech-model");
            }
            Recommendation {
                speech_model: SPEECH_BASE,
                dictation_engine: if english { "parakeet" } else { "whisper" },
                components,
                command_model: "",
                translation: "cloud",
                notes: "cloud",
                polish: "cloud",
                draft_every_ms: None,
                warning: Some(
                    "This PC is below what Murmur is built for. Dictation will take a few seconds, live meeting drafts are off, and translation, polish and notes work best with a cloud model."
                        .into(),
                ),
            }
        }
    }
}

/// Everything setup and Settings show about this PC.
pub fn assess(hw: &Hardware) -> Assessment {
    let (tier, reason) = tier(hw);
    let summary = match hw.best() {
        Some(g) if g.vendor == Vendor::Nvidia || g.dedicated_vram_mb >= 1_000 => {
            format!("{} · {} · {} memory", g.name, gb(g.dedicated_vram_mb), gb(hw.ram_mb))
        }
        Some(g) => format!("{} · {} memory", g.name, gb(hw.ram_mb)),
        None => format!("{} cores · {} memory", hw.physical_cores, gb(hw.ram_mb)),
    };
    Assessment {
        tier,
        summary,
        verdict: verdict(tier).into(),
        reason,
        english: recommend(hw, tier, true),
        other_languages: recommend(hw, tier, false),
        hardware: hw.clone(),
    }
}

/// The hardware, read once per run.
pub fn current() -> &'static Assessment {
    static CACHE: OnceLock<Assessment> = OnceLock::new();
    CACHE.get_or_init(|| assess(&probe()))
}

/// Windows' system folder (normally C:\Windows\System32), from Windows itself.
pub fn system_dir() -> PathBuf {
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 520];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        return PathBuf::from(root).join("System32");
    }
    PathBuf::from(String::from_utf16_lossy(&buf[..len]))
}

/// NVIDIA's driver installs nvcuda.dll; without it the CUDA builds can't run.
pub fn has_cuda() -> bool {
    system_dir().join("nvcuda.dll").is_file()
}

/// Reads this PC's hardware. Never fails: what can't be read is left empty.
pub fn probe() -> Hardware {
    let found = probe::gpus();
    let best_gpu = found
        .iter()
        .enumerate()
        .max_by_key(|(_, f)| (f.gpu.vendor == Vendor::Nvidia, f.gpu.dedicated_vram_mb))
        .map(|(i, _)| i);
    let logical = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(4);
    let nvidia_driver = best_gpu
        .map(|i| &found[i])
        .filter(|f| f.gpu.vendor == Vendor::Nvidia)
        .and_then(|f| f.umd)
        .map(nvidia_version);
    Hardware {
        best_gpu,
        gpus: found.into_iter().map(|f| f.gpu).collect(),
        ram_mb: probe::ram_mb(),
        physical_cores: probe::physical_cores().unwrap_or(logical.div_ceil(2).max(1)),
        logical_cores: logical,
        arch: probe::arch(),
        nvidia_driver,
        has_cuda: has_cuda(),
        has_avx2: probe::avx2(),
    }
}

mod probe {
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIDevice, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, GlobalMemoryStatusEx, RelationProcessorCore, IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64,
        MEMORYSTATUSEX, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};

    use super::{Gpu, Vendor};

    pub struct Found {
        pub gpu: Gpu,
        /// The user-mode driver version DXGI reports (a.b.c.d packed in 16-bit parts).
        pub umd: Option<i64>,
    }

    pub fn gpus() -> Vec<Found> {
        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return Vec::new() };
        let mut found: Vec<Found> = Vec::new();
        for i in 0..16 {
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else { break };
            let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
            // Microsoft Basic Render Driver and other software adapters.
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || desc.VendorId == 0x1414 {
                continue;
            }
            let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len]).trim().to_string();
            // The same card can be listed once per output on some laptops.
            if found.iter().any(|f| f.gpu.name == name && f.gpu.dedicated_vram_mb == (desc.DedicatedVideoMemory as u64 >> 20)) {
                continue;
            }
            let umd = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }.ok();
            found.push(Found {
                gpu: Gpu { vendor: Vendor::from_pci(desc.VendorId), name, dedicated_vram_mb: desc.DedicatedVideoMemory as u64 >> 20 },
                umd,
            });
        }
        found
    }

    pub fn ram_mb() -> u64 {
        let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        match unsafe { GlobalMemoryStatusEx(&mut status) } {
            Ok(()) => status.ullTotalPhys >> 20,
            Err(_) => 0,
        }
    }

    pub fn physical_cores() -> Option<u32> {
        let mut len = 0u32;
        let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len) };
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        let ptr = buf.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
        unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, Some(ptr), &mut len) }.ok()?;
        // Variable-size records, one per physical core.
        let (mut offset, mut cores) = (0usize, 0u32);
        while offset < len as usize {
            let record = unsafe { &*(buf.as_ptr().cast::<u8>().add(offset).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()) };
            if record.Size == 0 {
                break;
            }
            cores += 1;
            offset += record.Size as usize;
        }
        (cores > 0).then_some(cores)
    }

    pub fn arch() -> &'static str {
        let (mut process, mut native) = (IMAGE_FILE_MACHINE(0), IMAGE_FILE_MACHINE(0));
        let ok = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) }.is_ok();
        if ok && native == IMAGE_FILE_MACHINE_ARM64 {
            "arm64"
        } else {
            "x64"
        }
    }

    pub fn avx2() -> bool {
        #[cfg(target_arch = "x86_64")]
        {
            std::arch::is_x86_feature_detected!("avx2")
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            false
        }
    }
}

/// NVIDIA writes its driver version as the last five digits of the Windows
/// driver version: 32.0.15.6636 (packed as four 16-bit parts) → 566.36.
fn nvidia_version(umd: i64) -> f32 {
    let part = |shift: u32| ((umd >> shift) & 0xFFFF) as u32;
    let (build, revision) = (part(16), part(0));
    let digits = (build % 10) * 10_000 + revision;
    digits as f32 / 100.0
}

/// A made-up PC for tests: a graphics card (vendor, MB) or none, RAM in GB, physical cores.
#[cfg(test)]
pub fn fake(vendor: Option<(Vendor, u64)>, ram_gb: u64, cores: u32) -> Hardware {
    let gpus: Vec<Gpu> = vendor
        .map(|(vendor, vram)| Gpu { vendor, name: "Test GPU".into(), dedicated_vram_mb: vram })
        .into_iter()
        .collect();
    Hardware {
        best_gpu: (!gpus.is_empty()).then_some(0),
        gpus,
        ram_mb: ram_gb * 1024 - 300,
        physical_cores: cores,
        logical_cores: cores * 2,
        arch: "x64",
        nvidia_driver: Some(566.36),
        has_cuda: vendor.is_some_and(|(v, _)| v == Vendor::Nvidia),
        has_avx2: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pc(vendor: Option<(Vendor, u64)>, ram_gb: u64, cores: u32) -> Hardware {
        fake(vendor, ram_gb, cores)
    }

    #[test]
    fn tiers_follow_the_graphics_card_and_memory() {
        assert_eq!(tier(&pc(Some((Vendor::Nvidia, 24_564)), 64, 16)).0, Tier::High);
        assert_eq!(tier(&pc(Some((Vendor::Nvidia, 12_282)), 32, 8)).0, Tier::High);
        assert_eq!(tier(&pc(Some((Vendor::Nvidia, 8_188)), 16, 8)).0, Tier::Mid);
        assert_eq!(tier(&pc(Some((Vendor::Nvidia, 6_144)), 16, 6)).0, Tier::Mid);
        assert_eq!(tier(&pc(Some((Vendor::Nvidia, 4_096)), 16, 6)).0, Tier::LowNvidia);
        assert_eq!(tier(&pc(Some((Vendor::Intel, 128)), 16, 4)).0, Tier::Igpu);
        assert_eq!(tier(&pc(Some((Vendor::Amd, 8_192)), 32, 8)).0, Tier::Igpu);
        assert_eq!(tier(&pc(Some((Vendor::Intel, 128)), 8, 4)).0, Tier::Cpu);
        assert_eq!(tier(&pc(None, 12, 4)).0, Tier::Cpu);
        assert_eq!(tier(&pc(Some((Vendor::Intel, 128)), 4, 4)).0, Tier::VeryLow);
        assert_eq!(tier(&pc(Some((Vendor::Nvidia, 8_192)), 16, 2)).0, Tier::VeryLow);
    }

    #[test]
    fn old_drivers_missing_cuda_and_arm_step_down() {
        let mut old = pc(Some((Vendor::Nvidia, 24_564)), 64, 16);
        old.nvidia_driver = Some(537.58);
        let (t, why) = tier(&old);
        assert_eq!(t, Tier::LowNvidia);
        assert!(why.contains("537.58"), "{why}");

        // No driver version reported: judged by memory alone.
        old.nvidia_driver = None;
        assert_eq!(tier(&old).0, Tier::High);

        let mut no_cuda = pc(Some((Vendor::Nvidia, 8_192)), 32, 8);
        no_cuda.has_cuda = false;
        assert_eq!(tier(&no_cuda).0, Tier::Igpu);
        no_cuda.ram_mb = 8 * 1024 - 300;
        assert_eq!(tier(&no_cuda).0, Tier::Cpu);

        let mut arm = pc(Some((Vendor::Other, 0)), 32, 12);
        arm.arch = "arm64";
        assert_eq!(tier(&arm).0, Tier::VeryLow);
    }

    #[test]
    fn recommendations_fit_the_tier() {
        let high = pc(Some((Vendor::Nvidia, 24_564)), 64, 16);
        let r = recommend(&high, Tier::High, true);
        assert_eq!(r.speech_model, SPEECH_TURBO);
        assert_eq!(r.notes, "local");
        assert!(r.components.contains(&"translator-model"));
        let r = recommend(&pc(Some((Vendor::Nvidia, 16_000)), 32, 8), Tier::High, true);
        assert_eq!(r.notes, "cloud", "16 GB can't hold the notes model next to the rest");

        let r = recommend(&pc(Some((Vendor::Nvidia, 8_192)), 16, 8), Tier::Mid, true);
        assert_eq!(r.command_model, COMMAND_4B);

        let r = recommend(&pc(Some((Vendor::Nvidia, 4_096)), 16, 8), Tier::LowNvidia, true);
        assert_eq!(r.speech_model, SPEECH_TURBO_Q5);
        assert_eq!(r.translation, "cloud");
        assert!(!r.components.contains(&"translator-model"));

        let cpu = pc(None, 16, 4);
        let en = recommend(&cpu, Tier::Cpu, true);
        assert_eq!((en.dictation_engine, en.speech_model), ("parakeet", SPEECH_SMALL));
        assert!(en.components.contains(&"english-speech-model"));
        assert_eq!(en.draft_every_ms, Some(4000));
        let other = recommend(&cpu, Tier::Cpu, false);
        assert_eq!(other.dictation_engine, "whisper");
        assert!(!other.components.contains(&"english-speech-model"));
        assert!(!other.components.contains(&"speech-engine-cpu"), "the main engine is already the processor build");

        let igpu = recommend(&pc(Some((Vendor::Intel, 128)), 16, 4), Tier::Igpu, false);
        assert_eq!(igpu.translation, "local");

        let low = recommend(&pc(None, 4, 2), Tier::VeryLow, true);
        assert_eq!(low.speech_model, SPEECH_BASE);
        assert_eq!(low.draft_every_ms, None);
        assert!(low.warning.is_some());
    }

    #[test]
    fn summary_names_the_card_and_memory() {
        let a = assess(&pc(Some((Vendor::Nvidia, 8_188)), 32, 8));
        assert_eq!(a.summary, "Test GPU · 8 GB · 32 GB memory");
        let a = assess(&pc(None, 8, 4));
        assert_eq!(a.summary, "4 cores · 8 GB memory");
    }

    #[test]
    fn reads_nvidia_driver_versions() {
        let pack = |a: i64, b: i64, c: i64, d: i64| (a << 48) | (b << 32) | (c << 16) | d;
        assert!((nvidia_version(pack(32, 0, 15, 6636)) - 566.36).abs() < 0.001);
        assert!((nvidia_version(pack(31, 0, 15, 5161)) - 551.61).abs() < 0.001);
    }

    /// Prints what this PC is detected as: `cargo test --lib -- --ignored this_pc --nocapture`.
    #[test]
    #[ignore]
    fn this_pc() {
        let a = current();
        println!("{:#?}", a.hardware);
        println!("tier {:?}: {} / {} / {}", a.tier, a.summary, a.verdict, a.reason);
        println!("recommended (English): {:?}", a.english);
    }
}
