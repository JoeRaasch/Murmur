//! Downloads and installs what Murmur needs (speech engine, models, the local
//! translator) into one folder the user picks, so the app can be handed to
//! someone who has none of it. Every file is checked against a pinned SHA-256
//! before it's used, and engines only ever run from a fresh folder that only
//! this user (plus SYSTEM and Administrators) can change.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

use crate::settings::{ModelCheck, Settings};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    File,
    /// zip or tar.bz2, unpacked with Windows' built-in tar.exe.
    Archive,
}

struct Artifact {
    url: &'static str,
    sha256: &'static str,
    size: u64,
    kind: Kind,
    /// Archives only: the folder inside that holds the files Murmur keeps...
    keep_dir: &'static str,
    /// ...and their pinned SHA-256s. Nothing else in the archive is installed.
    keep: &'static [(&'static str, &'static str)],
}

struct Spec {
    id: &'static str,
    name: &'static str,
    purpose: &'static str,
    required: bool,
    /// Subfolder of the components folder.
    folder: &'static str,
    /// The folder holds only this component and is replaced as a whole when
    /// it installs (otherwise it's shared and the component is one file in it).
    own_folder: bool,
    /// The program this component runs, in its archive's `keep_dir`.
    exe: Option<&'static str>,
    artifacts: Vec<Artifact>,
}

fn file(url: &'static str, sha256: &'static str, size: u64) -> Artifact {
    Artifact { url, sha256, size, kind: Kind::File, keep_dir: "", keep: &[] }
}

fn archive(
    url: &'static str,
    sha256: &'static str,
    size: u64,
    keep_dir: &'static str,
    keep: &'static [(&'static str, &'static str)],
) -> Artifact {
    Artifact { url, sha256, size, kind: Kind::Archive, keep_dir, keep }
}

/// A downloadable size of a model; the settings name which one is wanted.
pub struct Variant {
    pub id: &'static str,
    pub name: &'static str,
    pub purpose: &'static str,
    url: &'static str,
    sha256: &'static str,
    pub size: u64,
    /// Graphics memory while loaded, in MB (measured with whisper.cpp b5454
    /// CUDA, flash attention on); 0 where not measured.
    pub vram_mb: u32,
    /// Used when the settings name no size.
    pub default: bool,
}

impl Variant {
    fn artifact(&self) -> Artifact {
        file(self.url, self.sha256, self.size)
    }

    fn file_name(&self) -> &'static str {
        self.url.rsplit('/').next().unwrap_or("")
    }
}

/// Whisper models, from ggerganov/whisper.cpp on Hugging Face (hashes and
/// sizes from its LFS metadata), heaviest to lightest. The `default` one is
/// what `speech_model` left empty means, so settings from before variants
/// keep working.
pub const SPEECH_VARIANTS: &[Variant] = &[
    Variant {
        id: crate::hardware::SPEECH_LARGE,
        name: "Whisper large-v3",
        purpose: "The most accurate Whisper, in about 100 languages. Twice as slow as turbo and needs twice the graphics memory, for a small gain.",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin",
        sha256: "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2",
        size: 3_095_033_483,
        vram_mb: 3_880,
        default: false,
    },
    Variant {
        id: crate::hardware::SPEECH_MEDIUM,
        name: "Whisper medium",
        purpose: "The older middle size. Turbo is as big, faster and usually more accurate, so pick this only if turbo gives you trouble.",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium.bin",
        sha256: "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
        size: 1_533_763_059,
        vram_mb: 2_250,
        default: false,
    },
    Variant {
        id: crate::hardware::SPEECH_TURBO,
        name: "Whisper large-v3 turbo",
        purpose: "Fast, accurate recognition in about 100 languages. Best with an NVIDIA graphics card.",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin",
        sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
        size: 1_624_555_275,
        vram_mb: 2_200,
        default: true,
    },
    Variant {
        id: crate::hardware::SPEECH_TURBO_Q5,
        name: "Whisper large-v3 turbo, compact",
        purpose: "The same model at a third of the size, for graphics cards with less memory. Very slightly less accurate.",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        size: 574_041_195,
        vram_mb: 1_190,
        default: false,
    },
    Variant {
        id: crate::hardware::SPEECH_SMALL,
        name: "Whisper small",
        purpose: "A lighter model that runs well on the processor, in about 100 languages. Less accurate than turbo.",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        size: 487_601_967,
        vram_mb: 1_150,
        default: false,
    },
    Variant {
        id: crate::hardware::SPEECH_BASE,
        name: "Whisper base",
        purpose: "A very light model, for slow PCs. Noticeably less accurate; Parakeet is better for English.",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        size: 147_951_465,
        vram_mb: 700,
        default: false,
    },
    Variant {
        id: crate::hardware::SPEECH_TINY,
        name: "Whisper tiny",
        purpose: "The smallest Whisper. Quick anywhere but makes many mistakes; for trying Murmur out on a very slow PC.",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin",
        sha256: "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21",
        size: 77_691_713,
        vram_mb: 610,
        default: false,
    },
];

/// Command Mode and local polish models, from unsloth's GGUFs on Hugging Face.
pub const COMMAND_VARIANTS: &[Variant] = &[
    Variant {
        id: crate::hardware::COMMAND_9B,
        name: "Qwen 3.5 9B",
        purpose: "Rewrites selected text when you speak an instruction (Command Mode), and polishes dictation on this PC. About 7 GB of GPU memory while it's loaded.",
        url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/main/Qwen3.5-9B-Q4_K_M.gguf",
        sha256: "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8",
        size: 5_680_522_464,
        vram_mb: 0,
        default: true,
    },
    Variant {
        id: crate::hardware::COMMAND_4B,
        name: "Qwen 3.5 4B",
        purpose: "A smaller Command Mode and polish model that fits next to speech on 6–8 GB graphics cards. About 4 GB of GPU memory while it's loaded.",
        url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf",
        sha256: "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
        size: 2_740_937_888,
        vram_mb: 0,
        default: false,
    },
];

fn variant(list: &'static [Variant], id: &str) -> &'static Variant {
    list.iter().find(|v| v.id == id).or_else(|| list.iter().find(|v| v.default)).unwrap_or(&list[0])
}

/// The variants a component offers, and which one the settings ask for.
fn variants_of<'a>(id: &str, s: &'a Settings) -> Option<(&'static [Variant], &'a str)> {
    match id {
        "speech-model" => Some((SPEECH_VARIANTS, &s.speech_model)),
        "command-model" => Some((COMMAND_VARIANTS, &s.command_model_size)),
        _ => None,
    }
}

/// Whether the installed file is the variant the settings ask for. No
/// choice made (empty) accepts whatever is installed, so files set up by
/// hand or before variants existed stay in use.
fn variant_matches(id: &str, s: &Settings) -> bool {
    let Some((list, chosen)) = variants_of(id, s) else { return true };
    if chosen.is_empty() {
        return true;
    }
    let path = match id {
        "speech-model" => &s.model_path,
        _ => &s.command_model,
    };
    let wanted = variant(list, chosen).file_name();
    Path::new(path).file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(wanted))
        || chosen_file(s, path).is_some_and(|c| c.counts_as == chosen)
}

/// The components folder the settings name, or the default one.
fn folder_of(s: &Settings) -> PathBuf {
    if s.components_dir.trim().is_empty() { default_dir() } else { PathBuf::from(&s.components_dir) }
}

/// The model file a component with sizes uses now.
fn current_model<'a>(s: &'a Settings, id: &str) -> &'a str {
    match id {
        "speech-model" => &s.model_path,
        _ => &s.command_model,
    }
}

/// A file called `name` of `size` bytes in the folder of the model in use
/// (where models kept by hand sit together), not yet checked.
fn sibling_copy(s: &Settings, id: &str, name: &str, size: u64) -> Option<PathBuf> {
    if variants_of(id, s).is_none() {
        return None;
    }
    let path = Path::new(current_model(s, id)).parent()?.join(name);
    // The same limits as a file the user picks (`check_and_use`).
    if win::is_remote(&path) || is_reparse(&path) || path.parent().is_some_and(is_reparse) {
        return None;
    }
    fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == size).then_some(path)
}

/// Where a size of a model is already on this PC (Murmur's models folder,
/// or beside the model in use), going by name and size.
fn variant_copy(s: &Settings, id: &str, v: &Variant) -> Option<PathBuf> {
    let own = folder_of(s).join("models").join(v.file_name());
    if fs::symlink_metadata(&own).is_ok_and(|m| m.is_file() && m.len() == v.size) {
        return Some(own);
    }
    sibling_copy(s, id, v.file_name(), v.size)
}

/// The record of a file the user chose to use in place (see `use_local`), if `path` is one.
fn chosen_file<'a>(s: &'a Settings, path: &str) -> Option<&'a ModelCheck> {
    s.model_checks.iter().find(|c| c.chosen && same_path(&c.path, path))
}

/// What a model file the user chose was recognised as (`ModelCheck::counts_as`),
/// so a TranslateGemma blob without its name still gets its own prompt.
pub fn counts_as(path: &str) -> Option<String> {
    CHECKS.lock().iter().find(|c| c.chosen && same_path(&c.path, path)).map(|c| c.counts_as.clone())
}

/// Whether `path` is on a network drive (or can't be resolved to a local one).
pub fn on_network_drive(path: &Path) -> bool {
    win::is_remote(path)
}

/// whisper.cpp b5454 for the processor (no GPU needed).
fn whisper_cpu() -> Artifact {
    archive(
        "https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-bin-x64.zip",
        "6ba69e3482d7826214f90a6a9c84ca07782aec1e1d0c6a7c30c994fd5d816ccb",
        8_928_640,
        "Release",
        WHISPER_CPU,
    )
}

fn specs(nvidia: bool, s: &Settings) -> Vec<Spec> {
    let speech_engine = if nvidia {
        archive(
            "https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-bin-win-cuda-12.4.0-x64.zip",
            "afef0b881c500958921c3f5523b50e59ee2ec9b6f5cbd25b324c51ed308a957a",
            684_913_404,
            "Release",
            WHISPER_CUDA,
        )
    } else {
        whisper_cpu()
    };
    let speech_model = variant(SPEECH_VARIANTS, &s.speech_model);
    let command_model = variant(COMMAND_VARIANTS, &s.command_model_size);
    // The CUDA build reuses the CUDA libraries that ship with whisper.cpp
    // (identical files), which saves a 391 MB download.
    let translator_engine = if nvidia {
        archive(
            "https://github.com/ggml-org/llama.cpp/releases/download/b11757/llama-b11757-bin-win-cuda-12.4-x64.zip",
            "43ba04a99c4bea739bdd9830127250280b3c5065aeb8aade047c1917795aea3e",
            271_949_960,
            "",
            LLAMA_CUDA,
        )
    } else {
        archive(
            "https://github.com/ggml-org/llama.cpp/releases/download/b11757/llama-b11757-bin-win-vulkan-x64.zip",
            "5561afe6522d9b9f3cd29c4712e56f9e262716abfb17f7e11c3a832d134c4467",
            36_751_485,
            "",
            LLAMA_VULKAN,
        )
    };
    let mut list = vec![
        Spec {
            id: "speech-engine",
            name: "Speech engine",
            purpose: "whisper.cpp, which turns your voice into text on this PC.",
            required: true,
            folder: "whisper-cpp",
            own_folder: true,
            exe: Some("whisper-server.exe"),
            artifacts: vec![speech_engine],
        },
        Spec {
            id: "speech-model",
            name: "Speech model",
            purpose: speech_model.purpose,
            required: true,
            folder: "models",
            own_folder: false,
            exe: None,
            artifacts: vec![speech_model.artifact()],
        },
        Spec {
            id: "meeting-models",
            name: "Meeting models",
            purpose: "Speech detection and speaker separation for meetings.",
            required: false,
            folder: "sherpa-models",
            own_folder: true,
            exe: None,
            artifacts: vec![
                file(
                    "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
                    "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
                    643_854,
                ),
                archive(
                    "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2",
                    "24615ee884c897d9d2ba09bb4d30da6bb1b15e685065962db5b02e76e4996488",
                    6_958_444,
                    "sherpa-onnx-pyannote-segmentation-3-0",
                    PYANNOTE,
                ),
                file(
                    "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx",
                    "aa3cfc16963a10586a9393f5035d6d6b57e98d358b347f80c2a30bf4f00ceba2",
                    28_281_164,
                ),
            ],
        },
        Spec {
            id: "translator-engine",
            name: "Language model engine",
            purpose: "llama.cpp, which runs the local translation and notes models.",
            required: false,
            folder: "llama-cpp",
            own_folder: true,
            exe: Some("llama-server.exe"),
            artifacts: vec![translator_engine],
        },
        Spec {
            id: "translator-model",
            name: "Translation model",
            purpose: "TranslateGemma 4B: live translation into English, about 0.15 s a line.",
            required: false,
            folder: "models",
            own_folder: false,
            exe: None,
            artifacts: vec![file(
                "https://huggingface.co/mradermacher/translategemma-4b-it-GGUF/resolve/main/translategemma-4b-it.Q4_K_M.gguf",
                "81200d03e843d2ec1ece6eeafe7d13cb6e5211e1fcd336ade55790b683a08330",
                2_489_909_760,
            )],
        },
        Spec {
            id: "notes-model",
            name: "Notes model",
            purpose: "Qwen 3.8 27B: writes meeting notes on this PC. Needs about 17 GB of GPU memory; Claude can do this instead.",
            required: false,
            folder: "models",
            own_folder: false,
            exe: None,
            artifacts: vec![file(
                "https://huggingface.co/unsloth/Qwen3.8-27B-GGUF/resolve/main/Qwen3.8-27B-UD-Q4_K_XL.gguf",
                "3f227079003add2511437e5b1e94812e363385225bf6a9b47b0054a72bc8b01e",
                17_559_178_144,
            )],
        },
        Spec {
            id: "command-model",
            name: "Command model",
            purpose: command_model.purpose,
            required: false,
            folder: "models",
            own_folder: false,
            exe: None,
            artifacts: vec![command_model.artifact()],
        },
        Spec {
            id: "english-speech-model",
            name: "English speech model",
            purpose: "NVIDIA Parakeet: fast English dictation and meetings on the processor, and it never invents names. English only.",
            required: false,
            folder: "parakeet",
            own_folder: true,
            exe: None,
            artifacts: vec![archive(
                "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8.tar.bz2",
                "157c157bc51155e03e37d2466522a3a737dd9c72bb25f36eb18912964161e1ad",
                482_468_385,
                crate::parakeet::MODEL_DIR,
                PARAKEET,
            )],
        },
        Spec {
            id: "media-decoder",
            name: "Video & audio decoder",
            purpose: "FFmpeg, which reads MP3, M4A, MP4 and other files so they can be transcribed. WAV files don't need it.",
            required: false,
            folder: "ffmpeg",
            own_folder: true,
            exe: Some("ffmpeg.exe"),
            artifacts: vec![archive(
                "https://github.com/GyanD/codexffmpeg/releases/download/9.0.2/ffmpeg-9.0.2-essentials_build.zip",
                "60f467265b1e312373dbcd92200c2618a74850f98d3d078e94296bb3fa2047ba",
                114_768_076,
                r"ffmpeg-9.0.2-essentials_build\bin",
                FFMPEG,
            )],
        },
        Spec {
            id: "link-reader",
            name: "Link reader",
            purpose: "yt-dlp, which downloads the sound of a YouTube video or other web page so it can be transcribed. Needs the video & audio decoder too.",
            required: false,
            folder: "yt-dlp",
            own_folder: true,
            exe: Some("yt-dlp.exe"),
            // A single program rather than an archive; `keep` names it so a
            // copy found in a shared folder is checked like an engine's.
            artifacts: vec![Artifact { keep: YTDLP, ..file(YTDLP_URL, YTDLP[0].1, YTDLP_SIZE) }],
        },
    ];
    if nvidia {
        // On NVIDIA PCs the main engine is the CUDA build; this one takes
        // over when that can't start (an old driver, a broken install).
        list.insert(
            1,
            Spec {
                id: "speech-engine-cpu",
                name: "Backup speech engine",
                purpose: "whisper.cpp for the processor. Murmur switches to it if the graphics card's engine won't start, say after a driver update.",
                required: false,
                folder: "whisper-cpp-cpu",
                own_folder: true,
                exe: Some("whisper-server.exe"),
                artifacts: vec![whisper_cpu()],
            },
        );
    }
    list
}

/// yt-dlp 2026.08.19, the official yt-dlp.exe from github.com/yt-dlp/yt-dlp.
/// The hash matches that release's SHA2-256SUMS and GitHub's digest.
///
/// Sites change (YouTube above all) and old yt-dlp versions stop working
/// with them, so this pin needs bumping every few months: take the newest
/// release's yt-dlp.exe line from its SHA2-256SUMS, and its size. A copy
/// installed from an older pin then shows "Update available" (see
/// `link_reader_outdated`) and Download replaces it. yt-dlp's own `-U`
/// self-update is never used: it would swap the program for one that wasn't checked.
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/download/2026.08.19/yt-dlp.exe";
const YTDLP_SIZE: u64 = 17_840_399;
const YTDLP: &[(&str, &str)] = &[("yt-dlp.exe", "66674953fe251b89f4d08c5f0e35e0728679bd67ab3d7d05c0562af101dd3e7a")];

/// FFmpeg 9.0.2 "essentials" (static, GPL) by Gyan Doshi, the build ffmpeg.org
/// links for Windows: only ffmpeg.exe is kept. The archive's hash matches
/// gyan.dev's published ffmpeg-release-essentials.zip.sha256 and GitHub's digest.
const FFMPEG: &[(&str, &str)] = &[("ffmpeg.exe", "3256173f3f8bffd7df12227c68adf68025edb1832273a9530688a7bb1ed8edec")];

// What Murmur keeps from each engine archive: the server and every DLL beside
// it (ggml loads any ggml-*.dll it finds there, so nothing else may be).

/// whisper.cpp b5454, whisper-bin-x64.zip, Release\.
const WHISPER_CPU: &[(&str, &str)] = &[
    ("whisper-server.exe", "a97456e747f28e7bb09c1dac35f40d94404c5ecffa74aaaaa7a3753ea6543121"),
    ("SDL2.dll", "de23db1694a3c7a4a735e7ecd3d214b2023cc2267922c6c35d30c7fc7370d677"),
    ("ggml-base.dll", "bede0d6b2d387236ecd2b5dd676d51c8984b5b6e0ae461a12174e9c01345c5f0"),
    ("ggml-cpu-alderlake.dll", "d8f5c56ea490394eeae8b271650f2647aecd039a542d6df9e0140726e62a4603"),
    ("ggml-cpu-cannonlake.dll", "74127b40abd4f595d9db6af0fa313a02e18ff42fc228bfa05281e7c788dd4507"),
    ("ggml-cpu-cascadelake.dll", "4b11c427b844eeac87529af9a8d94b35aad2024666beb2a35e59fe3077e4b81e"),
    ("ggml-cpu-haswell.dll", "1306b1014c8118d27234d8ddc0e66ced1f8c8476bf85071595fd182ea9b7263b"),
    ("ggml-cpu-icelake.dll", "2b4dc4c66e7d8fe2807283816e9cf3b7f7d0556f59df34069871e37eab8aed40"),
    ("ggml-cpu-sandybridge.dll", "04edbdebc01a1d421062a960881a4f34d520d99693999518243f332406444c6e"),
    ("ggml-cpu-skylakex.dll", "1774714cf93621406ff35344b54715619a83242ae3e331e44d98a3b35ce801be"),
    ("ggml-cpu-sse42.dll", "f060318772c4c2dbac312bbfff6ea700b85dbc502bb38585a7186d06d549301a"),
    ("ggml-cpu-x64.dll", "4b4b05caba40d4309b5d710ef74c59ba190516b8489f27bdb1ba11ae33c6e9d3"),
    ("ggml.dll", "31fe18616d872af9b6134b47a6dff8072ae4ecbe5df0273f4f8dc36766c9db8e"),
    ("llama.dll", "74b7857b05951c0dff4c7baf796205433c84ee40c9bbb0bda3f182d4425ce339"),
    ("parakeet.dll", "abe7399d64a67b1ebcb8d33becd07c67cbf186cb0d2bab34a4264feefdc337c4"),
    ("whisper.dll", "034396d75bb5720c1851674ff64a96192b58f6927b68d334ebd254ce6cad9674"),
];

/// whisper.cpp b5454, whisper-bin-win-cuda-12.4.0-x64.zip, Release\.
const WHISPER_CUDA: &[(&str, &str)] = &[
    ("whisper-server.exe", "77f90f930174702b45e546ffad6b1bbc1226b566775f291237a44e713a80b924"),
    ("SDL2.dll", "de23db1694a3c7a4a735e7ecd3d214b2023cc2267922c6c35d30c7fc7370d677"),
    ("cublas64_12.dll", "e40202fe4223c1cd2d2dce7beec59e1ed61c7801bd827309183be9b50e358f4c"),
    ("cublasLt64_12.dll", "2a896460bef60ed57ef32b0875812f355a6984e671d638bb632f5e8c1d7a831f"),
    ("cudart64_12.dll", "d28e42265da7462162a54da6b7a99ea4fa2caf8139d862bb500db875d0b32dfc"),
    ("ggml-base.dll", "c1913240deccc0e3129b10c9fa1abca72a3cd26dc613329b90e936eab95e486e"),
    ("ggml-cpu-alderlake.dll", "425d2501d54b143e980f2b36a3457d2da6a7a6087e31c4ed012587fc5614a238"),
    ("ggml-cpu-cannonlake.dll", "883c4cc45121823621ab284d0d5d4749f60aa3961ad30bf5faafaacd07ebd82f"),
    ("ggml-cpu-cascadelake.dll", "5d7873ecee4195b04be94b3844c5463fbaae794207abd4cd5d16538fa8f72d97"),
    ("ggml-cpu-haswell.dll", "51fdc42862b5d928e098ffac393b0bfb26a889ac794e5194bf44eb14d503b9c5"),
    ("ggml-cpu-icelake.dll", "f058b6a05fc5f0db3bbc0f0c699d4d9b1d98e4d7bb4a2b6bdc7cd85171a90b5c"),
    ("ggml-cpu-sandybridge.dll", "33824adeabfaef0c7daea1e7c1dd754488a52a225a4f2386deb5ba9a419c60ce"),
    ("ggml-cpu-skylakex.dll", "2f5e7687e5a014b2b6c5a1eaca243be4ca9d77910f5cb956c20343cdf4749903"),
    ("ggml-cpu-sse42.dll", "bffa72877d666493dfbed2e28667c90f06177a537b0d119580bbe55c18e6ea1e"),
    ("ggml-cpu-x64.dll", "9ae1c396a439e2d060dc779199434a47944ec08d5f973b98a4babee43499965e"),
    ("ggml-cuda.dll", "e728ca1baad3ce9cee8b1e96fdc4d7e033ba558ef219c7e4594b007e32570ccc"),
    ("ggml.dll", "3f1e7f8deb26a37b44280e9b0286e4061b5a582484beb3002e13f8cb7bde219b"),
    ("llama.dll", "728c0669de1a36c20f6da0ca097488fe39625f22050d404359470d352d2046fa"),
    ("nvblas64_12.dll", "e42a77405e6e4b1cc661dcfcddead35ec62dcf59c6f9be1a3b5fab73d1f4c616"),
    ("nvrtc-builtins64_124.dll", "79888dba26c51475ea21fc7b47d2b9dd5b1ffaecc8e5ea22a49fa5f5a722eb43"),
    ("nvrtc64_120_0.dll", "3aa3cd8aa10437e212760c0e1ed730807811ec3bc330216dbfde4b26211d2243"),
    ("parakeet.dll", "5b541fcfba4004b76218ab1c951ea2cc7ae63b9ae9c8967c6b8ed5e5ad9f959a"),
    ("whisper.dll", "ef910400009cbb62ae3dbd115a080bfb039f8138eac3785bb657effdfc235dc2"),
];

/// The CUDA libraries llama.cpp's CUDA build borrows from whisper.cpp's.
const CUDA_LIBS: &[(&str, &str)] = &[
    ("cudart64_12.dll", "d28e42265da7462162a54da6b7a99ea4fa2caf8139d862bb500db875d0b32dfc"),
    ("cublas64_12.dll", "e40202fe4223c1cd2d2dce7beec59e1ed61c7801bd827309183be9b50e358f4c"),
    ("cublasLt64_12.dll", "2a896460bef60ed57ef32b0875812f355a6984e671d638bb632f5e8c1d7a831f"),
];

/// llama.cpp b11757, llama-b11757-bin-win-vulkan-x64.zip (flat).
const LLAMA_VULKAN: &[(&str, &str)] = &[
    ("llama-server.exe", "fdb5127dc8a032bd1f90b4c868cf478a3c7903bfa3749079bddc3e9df0a35512"),
    ("ggml-base.dll", "a087b5c53b669cdcd624af30b501ea104ead9f73d172ceb7086b288443c9ed7b"),
    ("ggml-cpu-alderlake.dll", "2fb1e4a15fbc6ebba4f8890dba65e5c37eaf7eac9d8411e85c09deca9028928c"),
    ("ggml-cpu-cannonlake.dll", "54eeed35712cda4ed211aa3db6380653b560f66faca15c7a7fac1257d8499ba4"),
    ("ggml-cpu-cascadelake.dll", "1afcfdc160cae923604ba36c80a7b453d8870f79d57326eb3f1df5afb96cc6a5"),
    ("ggml-cpu-cooperlake.dll", "7e84a010069d662453e1f598ba267128e9b0515eb44cc59691a357b50b7644c0"),
    ("ggml-cpu-haswell.dll", "339a4454cff8e37477a44fe7fcf42fdad2ff808b6e8ec97f82ee26214bf080ed"),
    ("ggml-cpu-icelake.dll", "af9671589bd227930879ee7bb78b421989ab4ba8822f7f33ae7fd5dda6930884"),
    ("ggml-cpu-ivybridge.dll", "bb542fcfa68306b5ebca8e6b7a32764bd43abe4ad87f7a3430f9cf076e0577d7"),
    ("ggml-cpu-piledriver.dll", "8bb87edb541320ed7ba8cfe151cae0b8b445cf5405f79e3dae6dc12e04e25b32"),
    ("ggml-cpu-sandybridge.dll", "2774772dfe8157fc34a637211cdf99cedd63d387936ea6f3c924bedcb6da1867"),
    ("ggml-cpu-sapphirerapids.dll", "3c459970d6967333302e728175eebb25032d36efea23f27c6e5f6005f8aeff31"),
    ("ggml-cpu-skylakex.dll", "01befe22de448cf79cad0003321ee44f74824d3956008d76124d2b2a7d3b6fbd"),
    ("ggml-cpu-sse42.dll", "e47811a9849765e3f630109151862753c1583fa12dabbfd98ddaaa31cb968154"),
    ("ggml-cpu-x64.dll", "c4c40c05da0718c2f8db4120e9c3559feae24442db7de15d4d054059326d8f93"),
    ("ggml-cpu-zen4.dll", "f2a6d725a3fc31717240f3342bf952cc2952e274488de279d896a3a0db1a26e0"),
    ("ggml-rpc.dll", "43243b316e62bdb339da3f81269fa135424731400f00b447cf06436f0c61914f"),
    ("ggml-vulkan.dll", "86ace398aecc90dea240334013093fc3a1b547680720ae43a43e9f0023fbbf6f"),
    ("ggml.dll", "ad4cb95a8440f921d93cb05f9d03fd2ac13d0bfecdca9bd5dc5845aff22e7be6"),
    ("libomp.dll", "a12116ba72d1d6820407cf30be23da04ce79d6bb8a71a5ee71759c5a1faa6f1c"),
    ("llama-batched-bench-impl.dll", "3ecdef7f88d32e613ff4ae39be80718f75b3201839ff2e89dfef9ecec31f9390"),
    ("llama-bench-impl.dll", "7f4501eeb7e968bf0688388268d9fa44ff2611c5764ce9267d24e2b4b16e1d72"),
    ("llama-cli-impl.dll", "8a09f0776833471430ebfb21d0273c6a31b9b7684bf7775afacd577bc4c7cdcb"),
    ("llama-common.dll", "dff2ed26ea3c478a7b9c14fab9ab0a381385e36a564ebcf15c10d056d5f71b40"),
    ("llama-completion-impl.dll", "8ebf6f6b972dccaeebb3134351638cb17ff0fb3d09f7ae2f208eb0b506ab9201"),
    ("llama-fit-params-impl.dll", "c8eaa1fbc0690c4a55ba0238f270beccc945c3ce631ff44277b19a01f3e74d08"),
    ("llama-perplexity-impl.dll", "f2ce05cc0f4d411c541d6ce802bbb4fa28c695d0118cb625a1b9fff70ccb2ccf"),
    ("llama-quantize-impl.dll", "928829fdadd49f87079e7ab00aea6f4ccac9e2d3259f40384ca05a4b8f68ac5d"),
    ("llama-server-impl.dll", "91e0a889033575c607bd33b5def8847224de192006de01d37aff4ff677e5a0f9"),
    ("llama.dll", "85c442052621afa7db654ba52994339d520cdbf0b3a990b4cec4ddd95d933636"),
    ("mtmd.dll", "ec69af63dfa4499a14ebffafff05105887092186d312edcfe5fae09f011ff880"),
];

/// llama.cpp b11757, llama-b11757-bin-win-cuda-12.4-x64.zip (flat).
const LLAMA_CUDA: &[(&str, &str)] = &[
    ("llama-server.exe", "fdb5127dc8a032bd1f90b4c868cf478a3c7903bfa3749079bddc3e9df0a35512"),
    ("ggml-base.dll", "a087b5c53b669cdcd624af30b501ea104ead9f73d172ceb7086b288443c9ed7b"),
    ("ggml-cpu-alderlake.dll", "2fb1e4a15fbc6ebba4f8890dba65e5c37eaf7eac9d8411e85c09deca9028928c"),
    ("ggml-cpu-cannonlake.dll", "54eeed35712cda4ed211aa3db6380653b560f66faca15c7a7fac1257d8499ba4"),
    ("ggml-cpu-cascadelake.dll", "1afcfdc160cae923604ba36c80a7b453d8870f79d57326eb3f1df5afb96cc6a5"),
    ("ggml-cpu-cooperlake.dll", "7e84a010069d662453e1f598ba267128e9b0515eb44cc59691a357b50b7644c0"),
    ("ggml-cpu-haswell.dll", "339a4454cff8e37477a44fe7fcf42fdad2ff808b6e8ec97f82ee26214bf080ed"),
    ("ggml-cpu-icelake.dll", "af9671589bd227930879ee7bb78b421989ab4ba8822f7f33ae7fd5dda6930884"),
    ("ggml-cpu-ivybridge.dll", "bb542fcfa68306b5ebca8e6b7a32764bd43abe4ad87f7a3430f9cf076e0577d7"),
    ("ggml-cpu-piledriver.dll", "8bb87edb541320ed7ba8cfe151cae0b8b445cf5405f79e3dae6dc12e04e25b32"),
    ("ggml-cpu-sandybridge.dll", "2774772dfe8157fc34a637211cdf99cedd63d387936ea6f3c924bedcb6da1867"),
    ("ggml-cpu-sapphirerapids.dll", "3c459970d6967333302e728175eebb25032d36efea23f27c6e5f6005f8aeff31"),
    ("ggml-cpu-skylakex.dll", "01befe22de448cf79cad0003321ee44f74824d3956008d76124d2b2a7d3b6fbd"),
    ("ggml-cpu-sse42.dll", "e47811a9849765e3f630109151862753c1583fa12dabbfd98ddaaa31cb968154"),
    ("ggml-cpu-x64.dll", "c4c40c05da0718c2f8db4120e9c3559feae24442db7de15d4d054059326d8f93"),
    ("ggml-cpu-zen4.dll", "f2a6d725a3fc31717240f3342bf952cc2952e274488de279d896a3a0db1a26e0"),
    ("ggml-cuda.dll", "a22ad282b137ca045317d34b29cc55abc31fb83e980bc40035ca5aac702bf47a"),
    ("ggml-rpc.dll", "43243b316e62bdb339da3f81269fa135424731400f00b447cf06436f0c61914f"),
    ("ggml.dll", "ad4cb95a8440f921d93cb05f9d03fd2ac13d0bfecdca9bd5dc5845aff22e7be6"),
    ("libomp.dll", "a12116ba72d1d6820407cf30be23da04ce79d6bb8a71a5ee71759c5a1faa6f1c"),
    ("llama-batched-bench-impl.dll", "3ecdef7f88d32e613ff4ae39be80718f75b3201839ff2e89dfef9ecec31f9390"),
    ("llama-bench-impl.dll", "7f4501eeb7e968bf0688388268d9fa44ff2611c5764ce9267d24e2b4b16e1d72"),
    ("llama-cli-impl.dll", "8a09f0776833471430ebfb21d0273c6a31b9b7684bf7775afacd577bc4c7cdcb"),
    ("llama-common.dll", "dff2ed26ea3c478a7b9c14fab9ab0a381385e36a564ebcf15c10d056d5f71b40"),
    ("llama-completion-impl.dll", "8ebf6f6b972dccaeebb3134351638cb17ff0fb3d09f7ae2f208eb0b506ab9201"),
    ("llama-fit-params-impl.dll", "c8eaa1fbc0690c4a55ba0238f270beccc945c3ce631ff44277b19a01f3e74d08"),
    ("llama-perplexity-impl.dll", "f2ce05cc0f4d411c541d6ce802bbb4fa28c695d0118cb625a1b9fff70ccb2ccf"),
    ("llama-quantize-impl.dll", "928829fdadd49f87079e7ab00aea6f4ccac9e2d3259f40384ca05a4b8f68ac5d"),
    ("llama-server-impl.dll", "91e0a889033575c607bd33b5def8847224de192006de01d37aff4ff677e5a0f9"),
    ("llama.dll", "85c442052621afa7db654ba52994339d520cdbf0b3a990b4cec4ddd95d933636"),
    ("mtmd.dll", "ec69af63dfa4499a14ebffafff05105887092186d312edcfe5fae09f011ff880"),
];

/// sherpa-onnx-pyannote-segmentation-3-0.tar.bz2: only the model is used.
/// Parakeet TDT 0.6B v2 (int8), from sherpa-onnx's asr-models release.
const PARAKEET: &[(&str, &str)] = &[
    ("encoder.int8.onnx", "a32b12d17bbbc309d0686fbbcc2987b5e9b8333a7da83fa6b089f0a2acd651ab"),
    ("decoder.int8.onnx", "b6bb64963457237b900e496ee9994b59294526439fbcc1fecf705b31a15c6b4e"),
    ("joiner.int8.onnx", "7946164367946e7f9f29a122407c3252b680dbae9a51343eb2488d057c3c43d2"),
    ("tokens.txt", "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d"),
];

const PYANNOTE: &[(&str, &str)] = &[("model.onnx", "220ad67ca923bef2fa91f2390c786097bf305bceb5e261d4af67b38e938e1079")];

/// Free space kept spare beyond what an install itself needs.
const HEADROOM: u64 = 256 << 20;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    id: &'static str,
    name: &'static str,
    purpose: String,
    size_bytes: u64,
    required: bool,
    /// Suits this PC (see hardware.rs); pre-checked in setup.
    recommended: bool,
    /// A short note about this component on this PC ("Needs about 17 GB of
    /// graphics memory…"), if there's something to say.
    advice: Option<String>,
    installed: bool,
    state: &'static str,
    received_bytes: u64,
    error: Option<String>,
    /// The sizes on offer (speech and command models), and the one chosen.
    variants: Vec<VariantInfo>,
    variant: Option<&'static str>,
    /// Which of Murmur's features need it, in one sentence ("Used for …").
    used_for: &'static str,
    /// A model file of the user's own that Murmur uses where it is ("Use a
    /// file you already have"), instead of a download.
    local_file: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantInfo {
    id: &'static str,
    name: &'static str,
    purpose: &'static str,
    size_bytes: u64,
    /// Graphics memory while loaded, in MB; 0 when not known.
    vram_mb: u32,
    /// Suits this PC.
    recommended: bool,
    /// A copy is on this PC (it may still be checked before it's used).
    on_pc: bool,
    /// The file Murmur uses now.
    in_use: bool,
    /// Can go to the Recycle Bin from Settings: on this PC, not in use.
    removable: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentsStatus {
    dir: String,
    free_bytes: Option<u64>,
    gpu: &'static str,
    /// This PC's hardware, tier and what suits it.
    hardware: crate::hardware::Assessment,
    pub ready: bool,
    onboarded: bool,
    downloading: bool,
    items: Vec<Component>,
}

/// Which of Murmur's features a component is for, in words for the user.
fn used_for(id: &str) -> &'static str {
    match id {
        "speech-engine" => "Used for dictation, meetings and transcribing files: it runs the speech model.",
        "speech-engine-cpu" => "Used for dictation and meetings when the graphics card's engine can't start.",
        "speech-model" => "Used for dictation, meetings and transcribing files: it recognises your words.",
        "english-speech-model" => "Used for English dictation and meetings when you choose Parakeet.",
        "meeting-models" => "Used for meetings: finds when someone is speaking and tells voices apart.",
        "translator-engine" => "Used for translation, meeting notes, polish and Command Mode on this PC: it runs those language models.",
        "translator-model" => "Used for meetings and dictation in another language: translates into English on this PC.",
        "notes-model" => "Used after a meeting: writes the summary, decisions and action items on this PC.",
        "command-model" => "Used for Command Mode and polish on this PC: rewrites selected text, and tidies dictation.",
        "media-decoder" => "Used for transcribing audio and video files.",
        "link-reader" => "Used for transcribing a YouTube video or other web page from its link.",
        _ => "",
    }
}

/// A plain note about a component on this PC, when there's one worth showing.
fn advice(id: &str, a: &crate::hardware::Assessment) -> Option<String> {
    use crate::hardware::Tier;
    let vram = a.hardware.best().filter(|g| g.vendor == crate::hardware::Vendor::Nvidia).map_or(0, |g| g.dedicated_vram_mb);
    let gb = (vram as f64 / 1024.0).round();
    let tier = a.tier;
    let text = match id {
        "notes-model" if a.english.notes == "local" => format!("Fits this PC's {gb} GB graphics card next to speech and translation."),
        "notes-model" if tier.cpu_only() => "Too slow without an NVIDIA graphics card; the cloud writes notes instead.".into(),
        "notes-model" => format!("Needs about 17 GB of graphics memory and this card has {gb} GB; the cloud writes notes instead."),
        "command-model" if tier.cpu_only() => "Slow without an NVIDIA graphics card; the cloud does Command Mode and polish better here.".into(),
        "command-model" if tier == Tier::LowNvidia => "Too large for this graphics card next to speech; use the cloud for Command Mode and polish.".into(),
        "command-model" if tier == Tier::Mid => "The 4B size fits this graphics card next to speech.".into(),
        "translator-model" if tier == Tier::Igpu => "Runs on your graphics through Vulkan; a line takes a moment longer than on NVIDIA.".into(),
        "translator-model" if matches!(tier, Tier::Cpu | Tier::VeryLow) => "Slow on the processor alone; the cloud translates instead.".into(),
        "translator-model" if tier == Tier::LowNvidia => "Shares the small graphics card with speech; the cloud translates faster here.".into(),
        "english-speech-model" if tier.cpu_only() => "For English, several times faster than whisper on this PC's processor.".into(),
        _ => return None,
    };
    Some(text)
}

#[derive(Clone, Default)]
struct Progress {
    state: &'static str,
    received: u64,
    error: Option<String>,
}

pub struct Components {
    app: AppHandle,
    settings: Arc<Mutex<Settings>>,
    settings_path: PathBuf,
    nvidia: bool,
    progress: Mutex<HashMap<&'static str, Progress>>,
    /// A download or verification job is running.
    downloading: AtomicBool,
    cancel: AtomicBool,
    /// Runs when the speech engine and model become available.
    on_speech_ready: Box<dyn Fn() + Send + Sync>,
}

/// NVIDIA's driver installs nvcuda.dll; without it the CUDA builds can't run.
fn has_nvidia() -> bool {
    crate::hardware::has_cuda()
}

pub fn default_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("Murmur").join("components")
}

fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    // Walk up to an existing folder; the components folder may not exist yet.
    let existing = dir.ancestors().find(|p| p.exists())?;
    let wide: Vec<u16> = existing.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

/// A symbolic link, junction or other reparse point (never followed).
fn is_reparse(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}

fn refuse_link(path: &Path) -> Result<()> {
    if is_reparse(path) {
        bail!("{} is a link; Murmur won't install through it", path.display());
    }
    Ok(())
}

/// Opens a file to read, refusing links and keeping others from writing to it meanwhile.
fn open_read(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Looks for `names` (lowercase) under `dir`, without going through links or
/// junctions, at most a few levels deep and over so many entries, so a huge
/// or looping share can't stall setup.
fn scan(dir: &Path, names: &[String]) -> HashMap<String, Vec<PathBuf>> {
    const MAX_DEPTH: usize = 4;
    const MAX_ENTRIES: usize = 20_000;
    const MAX_MATCHES: usize = 4;
    let mut found: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut seen = 0;
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((folder, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                return found;
            }
            // From the directory listing itself: doesn't follow links.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if meta.is_dir() {
                if depth < MAX_DEPTH && !name.starts_with(".murmur-") {
                    stack.push((entry.path(), depth + 1));
                }
            } else if names.contains(&name) {
                let matches = found.entry(name).or_default();
                if matches.len() < MAX_MATCHES {
                    matches.push(entry.path());
                }
            }
        }
    }
    found
}

fn exists(path: &str) -> bool {
    !path.trim().is_empty() && Path::new(path).is_file()
}

/// Whether a component is usable with the current settings, in the size
/// (variant) they ask for.
fn installed(id: &str, s: &Settings) -> bool {
    present(id, s) && variant_matches(id, s)
}

fn present(id: &str, s: &Settings) -> bool {
    match id {
        "speech-engine" => exists(&s.whisper_server),
        "speech-engine-cpu" => exists(&s.whisper_server_cpu),
        "speech-model" => exists(&s.model_path),
        "meeting-models" => {
            let dir = Path::new(&s.sherpa_models);
            dir.join(crate::vad::MODEL_FILE).is_file() && crate::diarize::SpeakerModels::in_dir(dir).exist()
        }
        "translator-engine" => exists(&s.llama_server),
        "translator-model" => exists(&s.translation_model),
        "notes-model" => exists(&s.notes_model),
        "command-model" => exists(&s.command_model),
        "media-decoder" => exists(&s.ffmpeg_path),
        "link-reader" => exists(&s.link_reader_path),
        "english-speech-model" => crate::parakeet::available(Path::new(&s.parakeet_dir)),
        _ => false,
    }
}

/// Installed, but not the version this Murmur pins (only the link reader
/// is updated this way; see `YTDLP`).
fn outdated(id: &str, s: &Settings) -> bool {
    id == "link-reader" && installed(id, s) && link_reader_outdated(&s.link_reader_path)
}

/// Whether the yt-dlp at `path` is a different file from the pinned one.
/// The answer is remembered per path, size and change time, since the
/// components list asks often.
pub fn link_reader_outdated(path: &str) -> bool {
    type Seen = Option<(String, u64, Option<SystemTime>, bool)>;
    static SEEN: Mutex<Seen> = Mutex::new(None);
    let Ok(meta) = fs::metadata(path) else { return false };
    let (len, modified) = (meta.len(), meta.modified().ok());
    if let Some((p, l, m, answer)) = SEEN.lock().as_ref() {
        if p == path && *l == len && *m == modified {
            return *answer;
        }
    }
    let answer = len != YTDLP_SIZE || {
        let digest = open_read(Path::new(path)).and_then(|mut f| {
            let (mut hasher, mut buf) = (Sha256::new(), vec![0u8; 1 << 16]);
            loop {
                match f.read(&mut buf)? {
                    0 => return Ok(hex(&hasher.finalize())),
                    n => hasher.update(&buf[..n]),
                }
            }
        });
        digest.map_or(true, |d| d != YTDLP[0].1)
    };
    *SEEN.lock() = Some((path.to_string(), len, modified, answer));
    answer
}

/// The settings path a component fills in.
fn field<'a>(s: &'a mut Settings, id: &str) -> Option<&'a mut String> {
    match id {
        "speech-engine" => Some(&mut s.whisper_server),
        "speech-engine-cpu" => Some(&mut s.whisper_server_cpu),
        "speech-model" => Some(&mut s.model_path),
        "meeting-models" => Some(&mut s.sherpa_models),
        "translator-engine" => Some(&mut s.llama_server),
        "translator-model" => Some(&mut s.translation_model),
        "notes-model" => Some(&mut s.notes_model),
        "command-model" => Some(&mut s.command_model),
        "media-decoder" => Some(&mut s.ffmpeg_path),
        "link-reader" => Some(&mut s.link_reader_path),
        "english-speech-model" => Some(&mut s.parakeet_dir),
        _ => None,
    }
}

/// The model file a single-file model component uses.
fn model_path<'a>(s: &'a Settings, id: &str) -> Option<&'a str> {
    match id {
        "translator-model" => Some(&s.translation_model),
        "notes-model" => Some(&s.notes_model),
        "command-model" => Some(&s.command_model),
        _ => None,
    }
}

/// Is there everything needed to dictate? Any speech model will do, even
/// while a different size is on its way.
pub fn speech_ready(s: &Settings) -> bool {
    present("speech-engine", s) && present("speech-model", s)
}

/// The speech engine at `exe` is a GPU build (it has a CUDA or Vulkan backend beside it).
pub fn is_gpu_engine(exe: &str) -> bool {
    Path::new(exe).parent().is_some_and(|d| d.join("ggml-cuda.dll").is_file() || d.join("ggml-vulkan.dll").is_file())
}

/// Components whose files murmur.exe itself parses (ONNX models read by
/// sherpa-onnx). Like engines, they're always copied into a private folder
/// and never used from a folder someone else picked or can change.
fn in_process(id: &str) -> bool {
    matches!(id, "meeting-models" | "english-speech-model")
}

/// Whether a model file murmur.exe parses itself may be loaded: on this PC
/// and not reached through a link. Applies to paths set by hand too.
pub fn may_load(model: &Path) -> Result<()> {
    if win::is_remote(model) {
        bail!(
            "{} is on a network drive; Murmur only loads its meeting models from this PC. Download them in Settings → Components",
            model.display()
        );
    }
    if is_reparse(model) || model.parent().is_some_and(is_reparse) {
        bail!("{} goes through a link", model.display());
    }
    Ok(())
}

/// Models verified once and used in place (see `ModelCheck`).
static CHECKS: Mutex<Vec<ModelCheck>> = Mutex::new(Vec::new());

fn modified_ns(meta: &fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)
}

fn same_path(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = open_read(path).with_context(|| format!("reading {}", path.display()))?;
    let (mut hasher, mut buf) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        match file.read(&mut buf).context("reading failed")? {
            0 => return Ok(hex(&hasher.finalize())),
            n => hasher.update(&buf[..n]),
        }
    }
}

/// Checks a model before it's loaded. A model Murmur verified and used in
/// place (from a folder picked in setup) must still be that file: when its
/// size or change time differs from when it was verified, it's hashed again
/// and refused if it no longer matches. Paths set by hand have no record
/// and pass.
pub fn check_model(path: &str) -> Result<()> {
    let Some(check) = CHECKS.lock().iter().find(|c| same_path(&c.path, path)).cloned() else { return Ok(()) };
    let meta = fs::metadata(path).with_context(|| format!("Model not found at {path}"))?;
    let (size, modified) = (meta.len(), modified_ns(&meta));
    if size == check.size && modified == check.modified {
        return Ok(());
    }
    if size == check.size && sha256_file(Path::new(path))? == check.sha256 {
        if let Some(c) = CHECKS.lock().iter_mut().find(|c| same_path(&c.path, path)) {
            c.modified = modified;
        }
        return Ok(());
    }
    if check.chosen {
        bail!("{path} has changed since Murmur checked it, so it won't be used. Choose it again in Settings → Components to check it once more");
    }
    bail!(
        "{path} has changed since Murmur checked it, so it won't be used. Download the model again in Settings → Components, or pick a folder with a good copy"
    )
}

/// Whether the engine at `exe` may start at all: it's on this PC and not
/// reached through a link. (See `tamper_warning` for folder permissions.)
pub fn may_run(exe: &str) -> Result<()> {
    let exe = Path::new(exe);
    let dir = exe.parent().ok_or_else(|| anyhow!("{} isn't a full path", exe.display()))?;
    if win::is_remote(exe) {
        bail!("{} is on a network drive; Murmur only runs engines from this PC", exe.display());
    }
    if is_reparse(exe) || is_reparse(dir) {
        bail!("{} goes through a link", exe.display());
    }
    Ok(())
}

/// A warning when other users of this PC could replace the engine or its
/// DLLs. Not a hard stop: that's how a second drive's folders are set up by
/// default, and copying engines elsewhere could fill up drive C.
pub fn tamper_warning(exe: &str) -> Option<String> {
    let exe = Path::new(exe);
    let dir = exe.parent()?;
    let dlls = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .take(500)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dll")));
    [dir.to_path_buf(), exe.to_path_buf()]
        .into_iter()
        .chain(dlls)
        .find(|p| win::writable_by_others(p))
        .map(|open| format!("Other users of this PC can change {}. Move the components folder somewhere only you can write to.", open.display()))
}

/// `tamper_warning` for every engine Murmur runs: speech, then local models.
pub fn engines_tamper_warning(settings: &crate::settings::Settings) -> Option<String> {
    [&settings.whisper_server, &settings.whisper_server_cpu, &settings.llama_server, &settings.ffmpeg_path, &settings.link_reader_path]
        .into_iter()
        .filter(|exe| Path::new(exe.as_str()).is_file())
        .find_map(|exe| tamper_warning(exe))
}

fn nonce() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{t:x}{:x}{:x}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed))
}

/// Creates `path` if it isn't there yet, private to this user where the file
/// system allows.
pub fn ensure_dir(path: &Path) -> Result<()> {
    if path.is_dir() {
        // An existing folder is used as it is; engines and in-process models
        // only ever go into fresh private folders inside it (TempDir, checked
        // again in finish_folder), so it doesn't need to be private itself.
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    match win::create_private_dir(path) {
        Ok(()) => Ok(()),
        Err(_) if path.is_dir() => Ok(()),
        Err(_) => fs::create_dir(path).with_context(|| format!("creating {}", path.display())),
    }
}

/// Where unfinished downloads wait for the next try, under the components
/// (or engine) folder. Kept apart from the per-install temp folders, which
/// `sweep` clears.
const PARTIAL_DIR: &str = ".murmur-partial";

/// Partial downloads nobody came back for are dropped after this long.
const PARTIAL_KEEP: Duration = Duration::from_secs(14 * 24 * 3600);

/// The file an artifact downloads into, in `PARTIAL_DIR` beside `tmp`, named
/// by its pinned hash so a part of another version is never resumed.
fn partial_path(tmp: &TempDir, artifact: &Artifact) -> Result<PathBuf> {
    let root = tmp.0.parent().ok_or_else(|| anyhow!("{} has no parent folder", tmp.0.display()))?;
    let dir = root.join(PARTIAL_DIR);
    refuse_link(&dir)?;
    if !dir.is_dir() {
        match win::create_private_dir(&dir) {
            Err(_) if !tmp.1 => fs::create_dir(&dir).or_else(|e| if dir.is_dir() { Ok(()) } else { Err(e) }),
            other => other.or_else(|e| if dir.is_dir() { Ok(()) } else { Err(e) }),
        }
        .with_context(|| format!("creating {}", dir.display()))?;
    }
    // An engine's download must be as private as its install folder; if this
    // one isn't, download straight into the install folder (no resuming).
    if tmp.1 && win::writable_by_others(&dir) {
        return Ok(tmp.0.join(format!("resume-{}", file_name(artifact))));
    }
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let old = entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > PARTIAL_KEEP);
        if old {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(dir.join(format!("{}-{}.part", &artifact.sha256[..16], file_name(artifact))))
}

/// Removes what an interrupted install left behind in `root`.
fn sweep(root: &Path) {
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(".murmur-") && name != PARTIAL_DIR {
            let path = entry.path();
            let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path));
        }
    }
}

/// A fresh private folder for one download or install, removed when dropped.
/// The flag: it had to be private (an engine's).
struct TempDir(PathBuf, bool);

impl TempDir {
    /// `private`: fail unless only this user and administrators can change it.
    fn new(root: &Path, private: bool) -> Result<Self> {
        sweep(root);
        for _ in 0..8 {
            let path = root.join(format!(".murmur-tmp-{}", nonce()));
            let made = match win::create_private_dir(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) if !private => fs::create_dir(&path),
                other => other,
            };
            made.with_context(|| format!("creating a folder in {}", root.display()))?;
            let dir = Self(path, private);
            if private && win::writable_by_others(&dir.0) {
                bail!("Murmur can't make a private folder in {}", root.display());
            }
            return Ok(dir);
        }
        bail!("couldn't create a folder in {}", root.display())
    }

    /// A new empty folder inside, with the same permissions.
    fn sub(&self, name: &str) -> Result<PathBuf> {
        let path = self.0.join(name);
        fs::create_dir(&path)?;
        Ok(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Left in every folder Murmur installs an engine or model set into, so an
/// update only ever replaces a folder that is Murmur's own.
pub const OWNED_MARK: &str = "installed-by-murmur.txt";

/// Whether an install may replace `dir`: it isn't there, or it's Murmur's
/// own (it has the mark, or, from before the mark existed, it holds nothing
/// but files Murmur writes there). A folder of someone else's that happens to
/// have the same name (say their own `ffmpeg`) is never replaced.
fn ours(dir: &Path, known: &[PathBuf]) -> bool {
    let Ok(meta) = fs::symlink_metadata(dir) else { return true };
    if !meta.is_dir() || is_reparse(dir) {
        return false;
    }
    if fs::symlink_metadata(dir.join(OWNED_MARK)).is_ok_and(|m| m.is_file()) {
        return true;
    }
    let mut stack = vec![dir.to_path_buf()];
    let mut seen = 0;
    while let Some(folder) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { return false };
        for entry in entries.flatten() {
            seen += 1;
            let path = entry.path();
            if seen > 2_000 || is_reparse(&path) {
                return false;
            }
            if entry.metadata().is_ok_and(|m| m.is_dir()) {
                stack.push(path);
                continue;
            }
            let Ok(rel) = path.strip_prefix(dir) else { return false };
            let rel = rel.to_string_lossy();
            if !known.iter().any(|k| k.to_string_lossy().eq_ignore_ascii_case(&rel)) {
                return false;
            }
        }
    }
    true
}

/// Where an install of `folder` goes in `root`: Murmur's own folder of that
/// name, or, when someone else's folder has the name, Murmur's folder beside
/// it (`<folder>-<nonce>`, reused by later updates).
fn install_target(root: &Path, folder: &str) -> PathBuf {
    let known = layout().own.into_iter().find(|(f, _)| *f == folder).map(|(_, files)| files).unwrap_or_default();
    let plain = root.join(folder);
    if ours(&plain, &known) {
        return plain;
    }
    let prefix = format!("{}-", folder.to_lowercase());
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let marked = fs::symlink_metadata(path.join(OWNED_MARK)).is_ok_and(|m| m.is_file());
        if name.starts_with(&prefix) && marked && !is_reparse(&path) {
            return path;
        }
    }
    root.join(format!("{folder}-{}", nonce()))
}

/// Moves a finished install into place, replacing any earlier one. If the
/// earlier one is in use (a running engine), the new one goes beside it.
fn replace_folder(staging: &Path, target: &Path) -> Result<PathBuf> {
    let parent = target.parent().ok_or_else(|| anyhow!("{} has no parent folder", target.display()))?;
    let aside = parent.join(format!(".murmur-old-{}", nonce()));
    let cleared = fs::symlink_metadata(target).is_err() || fs::rename(target, &aside).is_ok();
    let placed = if cleared && fs::rename(staging, target).is_ok() {
        target.to_path_buf()
    } else {
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        let beside = parent.join(format!("{name}-{}", nonce()));
        fs::rename(staging, &beside).with_context(|| format!("installing into {}", beside.display()))?;
        beside
    };
    if fs::symlink_metadata(&aside).is_ok() {
        let _ = fs::remove_dir_all(&aside).or_else(|_| fs::remove_file(&aside));
    }
    Ok(placed)
}

fn file_name(artifact: &Artifact) -> &'static str {
    artifact.url.rsplit('/').next().unwrap_or("download")
}

/// llama.cpp's CUDA build, which borrows whisper.cpp's CUDA libraries.
fn needs_cuda_libs(spec: &Spec) -> bool {
    spec.id == "translator-engine" && spec.artifacts[0].keep.iter().any(|(name, _)| *name == "ggml-cuda.dll")
}

/// The Visual C++ runtime files `copy_runtime` may put beside an engine.
const RUNTIME_DLLS: [&str; 3] = ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"];

/// What Murmur itself writes into a components folder, as `install` and
/// `finish_folder` lay it out. Start fresh (erase.rs) deletes exactly this.
pub struct Layout {
    /// Each component's own folder and the files Murmur puts in it, relative
    /// to that folder, for every build on offer (CUDA, Vulkan, CPU).
    pub own: Vec<(&'static str, Vec<PathBuf>)>,
    /// The shared model folder.
    pub models_folder: &'static str,
    /// Every model file Murmur downloads into it, in every size.
    pub models: Vec<&'static str>,
}

pub fn layout() -> Layout {
    let s = Settings::default();
    let mut own: Vec<(&'static str, Vec<PathBuf>)> = Vec::new();
    let mut models: Vec<&'static str> = SPEECH_VARIANTS.iter().chain(COMMAND_VARIANTS).map(Variant::file_name).collect();
    let mut models_folder = "models";
    for spec in specs(true, &s).into_iter().chain(specs(false, &s)) {
        if !spec.own_folder {
            models_folder = spec.folder;
            models.extend(spec.artifacts.iter().map(file_name));
            continue;
        }
        let mut files: Vec<PathBuf> = vec![PathBuf::from(OWNED_MARK)];
        for art in &spec.artifacts {
            match art.kind {
                Kind::File => files.push(PathBuf::from(file_name(art))),
                Kind::Archive => files.extend(art.keep.iter().map(|(name, _)| Path::new(art.keep_dir).join(name))),
            }
        }
        if spec.exe.is_some() {
            let keep_dir = Path::new(spec.artifacts[0].keep_dir);
            files.extend(RUNTIME_DLLS.iter().map(|name| keep_dir.join(name)));
            if spec.id == "translator-engine" {
                files.extend(CUDA_LIBS.iter().map(|(name, _)| keep_dir.join(name)));
            }
        }
        match own.iter_mut().find(|(folder, _)| *folder == spec.folder) {
            Some((_, list)) => list.extend(files),
            None => own.push((spec.folder, files)),
        }
    }
    for (_, files) in &mut own {
        files.sort();
        files.dedup();
    }
    models.sort_unstable();
    models.dedup();
    Layout { own, models_folder, models }
}

/// Every component that has a settings field, for `keep_installed`.
const COMPONENT_IDS: &[&str] = &[
    "speech-engine",
    "speech-engine-cpu",
    "speech-model",
    "meeting-models",
    "translator-engine",
    "translator-model",
    "notes-model",
    "command-model",
    "media-decoder",
    "link-reader",
    "english-speech-model",
];

/// Start fresh with "Keep downloaded models": the new settings still point at
/// the installed engines and models (and the files used in place), so setup
/// finds them ready instead of downloading them again.
pub fn keep_installed(from: &Settings, to: &mut Settings) {
    let mut from = from.clone();
    for id in COMPONENT_IDS {
        if let (Some(value), Some(slot)) = (field(&mut from, id).cloned(), field(to, id)) {
            *slot = value;
        }
    }
    to.components_dir = from.components_dir;
    to.model_checks = from.model_checks;
    to.speech_model = from.speech_model;
    to.command_model_size = from.command_model_size;
}

/// A symbolic link, junction or other reparse point (for erase.rs).
pub fn is_link(path: &Path) -> bool {
    is_reparse(path)
}

impl Components {
    /// A download, or a check of a file found on the PC, is running.
    pub fn is_busy(&self) -> bool {
        self.downloading.load(Ordering::Relaxed)
    }

    /// The components folder from the settings (the default one if unset).
    pub fn folder(&self) -> PathBuf {
        self.dir()
    }
}

/// Turns bytes processed into a component's progress figure.
struct Meter<'a> {
    owner: &'a Components,
    id: &'static str,
    state: &'static str,
    done: u64,
    /// Bytes this step will process, and the figure shown once they're done.
    total: u64,
    shown: u64,
}

impl Meter<'_> {
    fn set(&mut self, state: &'static str) {
        self.state = state;
        self.add(0);
    }

    fn add(&mut self, n: u64) {
        self.done += n;
        let shown = if self.total == 0 { 0 } else { (self.done as u128 * self.shown as u128 / self.total as u128) as u64 };
        self.owner.set_progress(self.id, self.state, shown.min(self.shown), None);
    }
}

/// Every component with its state and what suits this PC (`hardware`).
fn component_items(nvidia: bool, s: &Settings, progress: &HashMap<&'static str, Progress>, hardware: &crate::hardware::Assessment) -> Vec<Component> {
    // Setup asks whether the person mostly speaks English; until then the
    // dictation language decides ("auto" counts as English).
    let fit = if s.language == "en" || s.language == "auto" { &hardware.english } else { &hardware.other_languages };
    specs(nvidia, s)
        .into_iter()
        .map(|spec| {
            let installed = installed(spec.id, s);
            let p = progress.get(spec.id).cloned().unwrap_or_default();
            let state = if !p.state.is_empty() && p.state != "installed" {
                p.state
            } else if installed && outdated(spec.id, s) {
                "outdated"
            } else if installed {
                "installed"
            } else {
                "missing"
            };
            let recommended_variant = |id: &str| match spec.id {
                "speech-model" => fit.speech_model == id,
                _ => fit.command_model == id,
            };
            let (variants, chosen) = match variants_of(spec.id, s) {
                Some((list, chosen)) => (
                    list.iter()
                        .map(|v| {
                            let copy = variant_copy(s, spec.id, v);
                            let in_use = present(spec.id, s) && copy.as_deref().is_some_and(|c| same_path(&c.to_string_lossy(), current_model(s, spec.id)));
                            VariantInfo {
                                id: v.id,
                                name: v.name,
                                purpose: v.purpose,
                                size_bytes: v.size,
                                vram_mb: v.vram_mb,
                                recommended: recommended_variant(v.id),
                                on_pc: copy.is_some(),
                                in_use,
                                removable: !in_use && copy.as_deref().is_some_and(|c| win::on_fixed_drive(c) && chosen_file(s, &c.to_string_lossy()).is_none()),
                            }
                        })
                        .collect(),
                    Some(variant(list, chosen).id),
                ),
                None => (Vec::new(), None),
            };
            Component {
                id: spec.id,
                name: spec.name,
                purpose: match variants_of(spec.id, s) {
                    Some((list, chosen)) => format!("{}: {}{}", variant(list, chosen).name, spec.purpose[..1].to_lowercase(), &spec.purpose[1..]),
                    None => spec.purpose.to_string(),
                },
                size_bytes: spec.artifacts.iter().map(|a| a.size).sum(),
                required: spec.required,
                recommended: spec.required || fit.components.contains(&spec.id),
                advice: advice(spec.id, hardware),
                installed,
                state,
                received_bytes: p.received,
                error: p.error,
                variants,
                variant: chosen,
                used_for: used_for(spec.id),
                local_file: model_path(s, spec.id).filter(|p| installed && chosen_file(s, p).is_some()).map(String::from),
            }
        })
    .collect()
}

impl Components {
    pub fn new(
        app: AppHandle,
        settings: Arc<Mutex<Settings>>,
        settings_path: PathBuf,
        on_speech_ready: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        *CHECKS.lock() = settings.lock().model_checks.clone();
        Self {
            app,
            settings,
            settings_path,
            nvidia: has_nvidia(),
            progress: Mutex::new(Default::default()),
            downloading: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            on_speech_ready: Box::new(on_speech_ready),
        }
    }

    fn dir(&self) -> PathBuf {
        folder_of(&self.settings.lock())
    }

    /// Where engines go: the components folder, unless that's on a network
    /// drive or a file system without permissions.
    fn engine_root(&self) -> PathBuf {
        let dir = self.dir();
        if win::can_be_private(&dir) { dir } else { default_dir() }
    }

    pub fn status(&self) -> ComponentsStatus {
        let s = self.settings.lock().clone();
        let progress = self.progress.lock().clone();
        let hardware = crate::hardware::current();
        let items = component_items(self.nvidia, &s, &progress, hardware);
        let dir = self.dir();
        ComponentsStatus {
            dir: dir.to_string_lossy().to_string(),
            free_bytes: free_bytes(&dir),
            gpu: if self.nvidia { "nvidia" } else { "cpu" },
            hardware: hardware.clone(),
            ready: speech_ready(&s),
            onboarded: s.onboarded,
            downloading: self.downloading.load(Ordering::Relaxed),
            items,
        }
    }

    fn emit(&self) {
        let _ = self.app.emit("components", self.status());
    }

    fn set_progress(&self, id: &'static str, state: &'static str, received: u64, error: Option<String>) {
        self.progress.lock().insert(id, Progress { state, received, error });
    }

    pub fn set_dir(self: &Arc<Self>, dir: &str) -> Result<()> {
        if self.downloading.load(Ordering::Relaxed) {
            bail!("Wait for the downloads to finish before changing the folder");
        }
        let path = PathBuf::from(dir);
        ensure_dir(&path).with_context(|| format!("Can't use {dir}"))?;
        self.update_settings(|s| s.components_dir = dir.to_string())?;
        self.adopt_existing(Some(&path));
        self.emit();
        Ok(())
    }

    /// Re-copies (after verifying them) engines that would run from a network
    /// drive or a folder other users can change into Murmur's private folder.
    /// Runs in the background; meant for startup.
    pub fn secure_engines(self: &Arc<Self>) {
        if !self.downloading.load(Ordering::Relaxed) {
            self.adopt_existing(None);
        }
    }

    /// Uses verified copies of anything already in `dir` (in any layout), so a
    /// team can share a prepared folder instead of everyone downloading the
    /// same files. Engines are copied into a private folder first; models are
    /// used where they are. Engines already set up somewhere unsafe are
    /// re-copied too. Hashing runs on a background thread.
    fn adopt_existing(self: &Arc<Self>, dir: Option<&Path>) {
        let mut s = self.settings.lock().clone();
        let all = specs(self.nvidia, &s);
        let wanted = |spec: &Spec| {
            spec.exe.unwrap_or(if spec.own_folder { crate::vad::MODEL_FILE } else { file_name(&spec.artifacts[0]) }).to_lowercase()
        };
        let names: Vec<String> = all.iter().map(wanted).collect();
        let found = dir.map(|d| scan(d, &names)).unwrap_or_default();
        let mut work: Vec<(&'static str, Vec<PathBuf>, bool)> = Vec::new();
        for spec in &all {
            let current = field(&mut s, spec.id).cloned().unwrap_or_default();
            if installed(spec.id, &s) {
                if let (Some(_), Err(e)) = (spec.exe, may_run(&current)) {
                    eprintln!("{}: {e:#}; copying it into a private folder", spec.id);
                    work.push((spec.id, vec![PathBuf::from(current)], true));
                } else if spec.exe.is_none() && in_process(spec.id) {
                    // The folder; adopt_from finds the rest from this file in it.
                    let probe = Path::new(&current).join(crate::vad::MODEL_FILE);
                    if let Err(e) = may_load(Path::new(&current)) {
                        eprintln!("{}: {e:#}; copying it into a private folder", spec.id);
                        work.push((spec.id, vec![probe], true));
                    }
                }
            } else if let Some(paths) = found.get(&wanted(spec)) {
                work.push((spec.id, paths.clone(), false));
            }
        }
        if work.is_empty() || self.downloading.swap(true, Ordering::Relaxed) {
            return;
        }
        for (id, _, _) in &work {
            self.set_progress(id, "queued", 0, None);
        }
        self.run_job(move |this| {
            for (id, candidates, securing) in work {
                if this.cancel.load(Ordering::Relaxed) {
                    this.set_progress(id, "", 0, None);
                    continue;
                }
                match this.adopt(id, &candidates) {
                    Ok(true) => this.set_progress(id, "installed", 0, None),
                    Ok(false) if securing => {
                        eprintln!("{id}: not a version Murmur knows, so it stays where it is");
                        this.set_progress(id, "", 0, None);
                    }
                    Ok(false) => this.set_progress(
                        id,
                        "missing",
                        0,
                        Some("Found in the folder, but not the version Murmur expects, so it wasn't used".into()),
                    ),
                    Err(e) if this.cancel.load(Ordering::Relaxed) => {
                        eprintln!("checking {id} cancelled: {e:#}");
                        this.set_progress(id, "", 0, None);
                    }
                    Err(e) => this.set_progress(id, "error", 0, Some(format!("{e:#}"))),
                }
            }
            if speech_ready(&this.settings.lock()) {
                (this.on_speech_ready)();
            }
        });
    }

    /// Tries each found copy of a component against every build of it that
    /// can run here. False if none matches its pinned hashes.
    fn adopt(&self, id: &str, candidates: &[PathBuf]) -> Result<bool> {
        let settings = self.settings.lock().clone();
        let mut variants: Vec<Spec> = specs(self.nvidia, &settings).into_iter().filter(|s| s.id == id).collect();
        if self.nvidia && variants.first().is_some_and(|s| s.exe.is_some()) {
            variants.extend(specs(false, &settings).into_iter().filter(|s| s.id == id));
        }
        for path in candidates {
            for spec in &variants {
                if self.adopt_from(spec, path)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn adopt_from(&self, spec: &Spec, path: &Path) -> Result<bool> {
        let shown: u64 = spec.artifacts.iter().map(|a| a.size).sum();
        let dir = path.parent().ok_or_else(|| anyhow!("{} has no folder", path.display()))?;
        if spec.exe.is_some() {
            // Copy, hashing what's written, into a fresh private folder.
            let art = &spec.artifacts[0];
            let sizes: Option<Vec<u64>> = art.keep.iter().map(|(name, _)| fs::metadata(dir.join(name)).ok().map(|m| m.len())).collect();
            let Some(sizes) = sizes else { return Ok(false) };
            let mut meter = Meter { owner: self, id: spec.id, state: "verifying", done: 0, total: sizes.iter().sum(), shown };
            let root = self.engine_root();
            ensure_dir(&root)?;
            let tmp = TempDir::new(&root, true)?;
            let staging = tmp.sub("install")?;
            let dest = staging.join(art.keep_dir);
            fs::create_dir_all(&dest)?;
            for (name, sha) in art.keep {
                if !self.take_file(&dir.join(name), &dest.join(name), sha, false, Some(&mut meter))? {
                    return Ok(false);
                }
            }
            self.finish_folder(spec, &staging, &root, Some(dir))?;
            return Ok(true);
        }
        // Models: verify them. Ones murmur.exe parses itself are copied into a
        // private folder like engines; big model files are copied when they're
        // on a network drive and otherwise used where they are, with their
        // size and change time recorded for `check_model`.
        let expected: Vec<(PathBuf, &str, Option<u64>)> = if spec.own_folder {
            spec.artifacts
                .iter()
                .flat_map(|a| match a.kind {
                    Kind::File => vec![(dir.join(file_name(a)), a.sha256, Some(a.size))],
                    Kind::Archive => a.keep.iter().map(|(n, sha)| (dir.join(a.keep_dir).join(n), *sha, None)).collect(),
                })
                .collect()
        } else {
            let a = &spec.artifacts[0];
            vec![(path.to_path_buf(), a.sha256, Some(a.size))]
        };
        let mut total = 0;
        let mut first_meta = None;
        for (file, _, size) in &expected {
            let Ok(meta) = fs::symlink_metadata(file) else { return Ok(false) };
            if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || size.is_some_and(|s| s != meta.len()) {
                return Ok(false);
            }
            total += meta.len();
            first_meta.get_or_insert(meta);
        }
        let mut meter = Meter { owner: self, id: spec.id, state: "verifying", done: 0, total, shown };

        if in_process(spec.id) {
            let root = self.engine_root();
            ensure_dir(&root)?;
            refuse_link(&root)?;
            self.check_space(spec, &root)?;
            let tmp = TempDir::new(&root, true)?;
            let staging = tmp.sub("install")?;
            for (file, sha, _) in &expected {
                let rel = file.strip_prefix(dir).map_err(|_| anyhow!("{} is outside {}", file.display(), dir.display()))?;
                let dst = staging.join(rel);
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                // Hashed while copying, then once more from the private copy.
                if !self.take_file(file, &dst, sha, false, Some(&mut meter))? || self.hash_file(&dst, None)? != *sha {
                    return Ok(false);
                }
            }
            self.finish_folder(spec, &staging, &root, None)?;
            return Ok(true);
        }

        if !spec.own_folder && (win::is_remote(path) || is_reparse(dir)) {
            // Copy from the share, hashing what's written.
            let art = &spec.artifacts[0];
            let root = if win::is_remote(&self.dir()) { default_dir() } else { self.dir() };
            ensure_dir(&root)?;
            let folder = root.join(spec.folder);
            ensure_dir(&folder)?;
            refuse_link(&folder)?;
            let target = folder.join(file_name(art));
            refuse_link(&target)?;
            self.check_space(spec, &root)?;
            let tmp = TempDir::new(&root, false)?;
            let part = tmp.0.join(format!("{}.part", file_name(art)));
            if !self.take_file(path, &part, art.sha256, false, Some(&mut meter))? {
                return Ok(false);
            }
            fs::rename(&part, &target).with_context(|| format!("saving {}", target.display()))?;
            self.set_path(spec.id, &target)?;
            return Ok(true);
        }

        for (file, sha, _) in &expected {
            if self.hash_file(file, Some(&mut meter))? != *sha {
                return Ok(false);
            }
        }
        if !spec.own_folder {
            // Recorded from before hashing, so a change during it is caught later.
            let meta = first_meta.ok_or_else(|| anyhow!("{} vanished", path.display()))?;
            self.record_check(ModelCheck {
                path: path.to_string_lossy().to_string(),
                size: meta.len(),
                modified: modified_ns(&meta),
                sha256: spec.artifacts[0].sha256.to_string(),
                ..Default::default()
            })?;
        }
        self.set_path(spec.id, if spec.own_folder { dir } else { path })?;
        Ok(true)
    }

    /// Remembers a model used in place, for `check_model`.
    fn record_check(&self, check: ModelCheck) -> Result<()> {
        {
            let mut checks = CHECKS.lock();
            checks.retain(|c| !same_path(&c.path, &check.path));
            checks.push(check.clone());
        }
        self.update_settings(|s| {
            s.model_checks.retain(|c| !same_path(&c.path, &check.path));
            s.model_checks.push(check);
        })
    }

    pub fn finish_onboarding(&self) -> Result<()> {
        self.update_settings(|s| s.onboarded = true)?;
        self.emit();
        Ok(())
    }

    fn update_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<()> {
        let mut s = self.settings.lock();
        change(&mut s);
        s.save(&self.settings_path)
    }

    fn set_path(&self, id: &str, path: &Path) -> Result<()> {
        let path = path.to_string_lossy().to_string();
        self.update_settings(|s| {
            if let Some(f) = field(s, id) {
                *f = path;
            }
        })
    }

    /// Chooses which size of a model (see `SPEECH_VARIANTS`, `COMMAND_VARIANTS`)
    /// Murmur should use. Until it's downloaded (Download then also finds and
    /// checks a copy fetched earlier) it shows as missing, and the size in use
    /// keeps working.
    pub fn set_variant(&self, id: &str, choice: &str) -> Result<()> {
        let list = match id {
            "speech-model" => SPEECH_VARIANTS,
            "command-model" => COMMAND_VARIANTS,
            _ => bail!("{id} comes in one size"),
        };
        if !list.iter().any(|v| v.id == choice) {
            bail!("Unknown size {choice}");
        }
        if self.downloading.load(Ordering::Relaxed) && self.progress.lock().get(id).is_some_and(|p| matches!(p.state, "queued" | "downloading" | "verifying")) {
            bail!("Wait for this download to finish before choosing another size");
        }
        self.update_settings(|s| match id {
            "speech-model" => s.speech_model = choice.to_string(),
            _ => s.command_model_size = choice.to_string(),
        })?;
        self.emit();
        Ok(())
    }

    /// Moves a downloaded size of a model that isn't in use to the Recycle
    /// Bin, to get its space back. Only Murmur's pinned files (checked by
    /// hash), in its models folder or beside the model in use; never the one
    /// in use or a file the user chose.
    pub fn remove_variant(&self, id: &str, choice: &str) -> Result<()> {
        let list = match id {
            "speech-model" => SPEECH_VARIANTS,
            "command-model" => COMMAND_VARIANTS,
            _ => bail!("{id} comes in one size"),
        };
        let v = list.iter().find(|v| v.id == choice).ok_or_else(|| anyhow!("Unknown size {choice}"))?;
        if self.downloading.load(Ordering::Relaxed) {
            bail!("Wait for the downloads to finish, then try again");
        }
        let s = self.settings.lock().clone();
        let path = variant_copy(&s, id, v).ok_or_else(|| anyhow!("{} isn't on this PC", v.name))?;
        let text = path.to_string_lossy().to_string();
        if same_path(&text, current_model(&s, id)) {
            bail!("{} is the one Murmur uses now. Choose another size first", v.name);
        }
        if chosen_file(&s, &text).is_some() {
            bail!("{} is a file you chose yourself, so Murmur leaves it alone", path.display());
        }
        if !win::on_fixed_drive(&path) || is_reparse(&path) {
            bail!("{} isn't on a drive with a Recycle Bin, so Murmur won't remove it", path.display());
        }
        if sha256_file(&path)? != v.sha256 {
            bail!("{} isn't the file Murmur downloads, so Murmur leaves it alone", path.display());
        }
        let owner = self.app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as *mut std::ffi::c_void);
        win::to_recycle_bin(&path, owner).map_err(|e| anyhow!("Couldn't move {} to the Recycle Bin: {e}", v.name))?;
        CHECKS.lock().retain(|c| !same_path(&c.path, &text));
        self.update_settings(|s| s.model_checks.retain(|c| !same_path(&c.path, &text)))?;
        self.emit();
        Ok(())
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Uses a model file the user already has (checked by `local_models::check`)
    /// where it is: hashes it once (progress as this component's "verifying"
    /// state in `components` events), records it for `check_model` and points
    /// the settings at it. Blocks until done; run it off the UI thread.
    pub fn use_local(&self, file: &crate::local_models::Checked) -> Result<()> {
        let id = file.role;
        let path = Path::new(&file.path);
        if self.downloading.swap(true, Ordering::Relaxed) {
            bail!("Wait for the downloads to finish, then try again");
        }
        self.cancel.store(false, Ordering::Relaxed);
        let ticking = AtomicBool::new(true);
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                while ticking.load(Ordering::Relaxed) {
                    self.emit();
                    std::thread::sleep(Duration::from_millis(250));
                }
            });
            let result = self.check_and_use(id, path, file.counts_as);
            ticking.store(false, Ordering::Relaxed);
            result
        });
        self.set_progress(id, if result.is_ok() { "installed" } else { "" }, 0, None);
        self.downloading.store(false, Ordering::Relaxed);
        self.emit();
        result
    }

    fn check_and_use(&self, id: &'static str, path: &Path, counts_as: &str) -> Result<()> {
        // Recorded from before hashing, so a change during it is caught later.
        let meta = fs::symlink_metadata(path).with_context(|| format!("{} isn't there any more", path.display()))?;
        if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            bail!("{} isn't a plain file", path.display());
        }
        if win::is_remote(path) || path.parent().is_some_and(is_reparse) {
            bail!("{} is on a network drive or reached through a link, so Murmur won't load it", path.display());
        }
        let shown = specs(self.nvidia, &self.settings.lock()).iter().find(|s| s.id == id).map_or(meta.len(), |s| s.artifacts[0].size);
        let mut meter = Meter { owner: self, id, state: "verifying", done: 0, total: meta.len(), shown };
        meter.set("verifying");
        let sha256 = self.hash_file(path, Some(&mut meter)).map_err(|e| {
            if self.cancel.load(Ordering::Relaxed) { anyhow!("Cancelled") } else { e }
        })?;
        let text = path.to_string_lossy().to_string();
        self.record_check(ModelCheck {
            path: text.clone(),
            size: meta.len(),
            modified: modified_ns(&meta),
            sha256,
            chosen: true,
            counts_as: counts_as.to_string(),
        })?;
        self.update_settings(|s| {
            if let Some(f) = field(s, id) {
                *f = text;
            }
            // A command model counts as the size it was recognised as; another
            // model leaves no size chosen, which accepts whatever file is set.
            if id == "command-model" {
                s.command_model_size = COMMAND_VARIANTS.iter().find(|v| v.id == counts_as).map(|v| v.id.to_string()).unwrap_or_default();
            }
        })
    }

    /// Downloads the requested components (plus any missing required ones)
    /// on a background thread; a requested one that's outdated is replaced.
    /// Progress goes out as `components` events.
    pub fn download(self: &Arc<Self>, ids: Vec<String>) -> Result<()> {
        if self.downloading.swap(true, Ordering::Relaxed) {
            bail!("A download is already running");
        }
        let s = self.settings.lock().clone();
        let queue: Vec<Spec> = specs(self.nvidia, &s)
            .into_iter()
            .filter(|spec| {
                let asked = ids.iter().any(|i| i == spec.id);
                (!installed(spec.id, &s) && (spec.required || asked)) || (asked && outdated(spec.id, &s))
            })
            .collect();
        for spec in &queue {
            self.set_progress(spec.id, "queued", 0, None);
        }
        self.run_job(move |this| {
            for spec in queue {
                if this.cancel.load(Ordering::Relaxed) {
                    this.set_progress(spec.id, "", 0, None);
                    continue;
                }
                match this.install(&spec) {
                    Ok(()) => {
                        this.set_progress(spec.id, "installed", 0, None);
                        if matches!(spec.id, "speech-engine" | "speech-engine-cpu" | "speech-model") && speech_ready(&this.settings.lock()) {
                            (this.on_speech_ready)();
                        }
                    }
                    Err(e) if this.cancel.load(Ordering::Relaxed) => {
                        eprintln!("download of {} cancelled: {e:#}", spec.id);
                        this.set_progress(spec.id, "", 0, None);
                    }
                    Err(e) => this.set_progress(spec.id, "error", 0, Some(format!("{e:#}"))),
                }
            }
        });
        Ok(())
    }

    /// Runs `job` on a background thread, with progress events at a steady
    /// rate. The caller has already set `downloading`.
    fn run_job(self: &Arc<Self>, job: impl FnOnce(&Components) + Send + 'static) {
        self.cancel.store(false, Ordering::Relaxed);
        self.emit();
        let this = self.clone();
        std::thread::spawn(move || {
            let ticking = Arc::new(AtomicBool::new(true));
            {
                let (this, ticking) = (this.clone(), ticking.clone());
                std::thread::spawn(move || {
                    while ticking.load(Ordering::Relaxed) {
                        this.emit();
                        std::thread::sleep(Duration::from_millis(250));
                    }
                });
            }
            job(&this);
            ticking.store(false, Ordering::Relaxed);
            this.downloading.store(false, Ordering::Relaxed);
            this.emit();
        });
    }

    fn install(&self, spec: &Spec) -> Result<()> {
        // Engines, and models murmur.exe parses itself, go into private folders.
        let engine = spec.exe.is_some() || in_process(spec.id);
        let root = if engine { self.engine_root() } else { self.dir() };
        ensure_dir(&root)?;
        let total: u64 = spec.artifacts.iter().map(|a| a.size).sum();
        let mut meter = Meter { owner: self, id: spec.id, state: "downloading", done: 0, total, shown: total };

        if !spec.own_folder {
            let art = &spec.artifacts[0];
            let folder = root.join(spec.folder);
            ensure_dir(&folder)?;
            refuse_link(&folder)?;
            let target = folder.join(file_name(art));
            refuse_link(&target)?;
            if CHECKS.lock().iter().any(|c| c.chosen && same_path(&c.path, &target.to_string_lossy())) && target.exists() {
                bail!("{} is a model file you chose to use, so Murmur won't download over it", target.display());
            }
            // A verified copy may already be there (say, settings were reset).
            if fs::metadata(&target).is_ok_and(|m| m.is_file() && m.len() == art.size) {
                meter.set("verifying");
                if self.hash_file(&target, Some(&mut meter))? == art.sha256 {
                    return self.set_path(spec.id, &target);
                }
                meter.done = 0;
            }
            // Or next to the size in use, for models kept in a folder of the
            // user's own: checked once and recorded, so a change is caught.
            let beside = sibling_copy(&self.settings.lock(), spec.id, file_name(art), art.size).filter(|p| *p != target);
            if let Some(beside) = beside {
                // Recorded from before hashing; a file that changes meanwhile isn't used.
                let meta = fs::symlink_metadata(&beside)?;
                meter.set("verifying");
                let hash = self.hash_file(&beside, Some(&mut meter))?;
                let after = fs::symlink_metadata(&beside)?;
                let unchanged = after.len() == meta.len() && modified_ns(&after) == modified_ns(&meta);
                if unchanged && hash == art.sha256 {
                    self.record_check(ModelCheck {
                        path: beside.to_string_lossy().to_string(),
                        size: meta.len(),
                        modified: modified_ns(&meta),
                        sha256: art.sha256.to_string(),
                        chosen: false,
                        counts_as: String::new(),
                    })?;
                    return self.set_path(spec.id, &beside);
                }
                meter.done = 0;
            }
            self.check_space(spec, &root)?;
            let tmp = TempDir::new(&root, false)?;
            let part = self.fetch(art, &tmp, &mut meter)?;
            refuse_link(&target)?;
            fs::rename(&part, &target).with_context(|| format!("saving {}", target.display()))?;
            return self.set_path(spec.id, &target);
        }

        self.check_space(spec, &root)?;
        let tmp = TempDir::new(&root, engine)?;
        let staging = tmp.sub("install")?;
        for (i, art) in spec.artifacts.iter().enumerate() {
            let part = self.fetch(art, &tmp, &mut meter)?;
            match art.kind {
                Kind::File => fs::rename(&part, staging.join(file_name(art)))?,
                Kind::Archive => {
                    meter.set("extracting");
                    let unpacked = tmp.sub(&format!("unpacked-{i}"))?;
                    extract(&part, &unpacked)?;
                    let _ = fs::remove_file(&part);
                    let (from, to) = (unpacked.join(art.keep_dir), staging.join(art.keep_dir));
                    fs::create_dir_all(&to)?;
                    for (name, sha) in art.keep {
                        if !self.take_file(&from.join(name), &to.join(name), sha, true, None)? {
                            bail!("{name} in the download doesn't match its pinned hash");
                        }
                    }
                }
            }
        }
        self.finish_folder(spec, &staging, &root, None)
    }

    fn check_space(&self, spec: &Spec, root: &Path) -> Result<()> {
        // Archives need room for themselves and what they unpack to.
        let need: u64 = spec.artifacts.iter().map(|a| if a.kind == Kind::Archive { a.size * 3 } else { a.size }).sum::<u64>() + HEADROOM;
        match free_bytes(root) {
            Some(free) if free < need => bail!(
                "Not enough free space in {}: {} needs about {:.1} GB",
                root.display(),
                spec.name,
                need as f64 / 1e9
            ),
            _ => Ok(()),
        }
    }

    /// Adds the runtime pieces an engine needs, moves the finished folder
    /// into place and points the settings at it.
    fn finish_folder(&self, spec: &Spec, staging: &Path, root: &Path, cuda_source: Option<&Path>) -> Result<()> {
        let keep_dir = spec.artifacts[0].keep_dir;
        if spec.exe.is_some() {
            let exe_dir = staging.join(keep_dir);
            copy_runtime(&exe_dir);
            if needs_cuda_libs(spec) {
                self.borrow_cuda_libraries(&exe_dir, cuda_source)?;
            }
        }
        fs::write(staging.join(OWNED_MARK), spec.id).context("marking the install as Murmur's")?;
        let folder = replace_folder(staging, &install_target(root, spec.folder))?;
        if (spec.exe.is_some() || in_process(spec.id)) && win::writable_by_others(&folder) {
            let _ = fs::remove_dir_all(&folder);
            bail!("Murmur couldn't make {} private to you, so it wasn't installed there", folder.display());
        }
        match spec.exe {
            Some(exe) => self.set_path(spec.id, &folder.join(keep_dir).join(exe)),
            None => self.set_path(spec.id, &folder),
        }
    }

    /// Streams one file into `tmp`, hashing as it goes, and returns its path
    /// once it matches its pinned size and hash.
    fn fetch(&self, artifact: &Artifact, tmp: &TempDir, meter: &mut Meter) -> Result<PathBuf> {
        meter.set("downloading");
        let host = host(artifact.url);
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            // Per read: a stalled download fails (and Cancel takes effect)
            // instead of hanging.
            .timeout(Duration::from_secs(30))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.url().scheme() != "https" {
                    attempt.error("refused a redirect away from https")
                } else if attempt.previous().len() >= 10 {
                    attempt.error("too many redirects")
                } else {
                    attempt.follow()
                }
            }))
            .build()?;
        // An earlier attempt may have left part of the file (see `partial_dir`):
        // ask only for the rest, and hash what's there first so the check
        // still covers the whole file.
        let part = partial_path(tmp, artifact)?;
        let mut have = fs::symlink_metadata(&part).map(|m| if m.is_file() { m.len() } else { 0 }).unwrap_or(0);
        if have >= artifact.size {
            let _ = fs::remove_file(&part);
            have = 0;
        }
        let mut hasher = Sha256::new();
        if have > 0 {
            meter.set("verifying");
            let mut existing = open_read(&part).with_context(|| format!("reading {}", part.display()))?;
            let read = self.pump_into(&mut existing, None, Some(meter), "reading the partial download failed", &mut hasher)?;
            if read != have {
                bail!("the partial download changed while it was read; try again");
            }
            meter.set("downloading");
        }
        let mut request = client.get(artifact.url).header("User-Agent", "Murmur");
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let resp = request.send().with_context(|| format!("couldn't reach {host}"))?;
        let resumed = have > 0 && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT && {
            let range = resp.headers().get("Content-Range").and_then(|v| v.to_str().ok()).unwrap_or("");
            range == format!("bytes {have}-{}/{}", artifact.size - 1, artifact.size)
        };
        if !resp.status().is_success() {
            bail!("{host} returned {}", resp.status());
        }
        if !resumed && have > 0 {
            // The server sent the whole file (or a range Murmur didn't ask
            // for): start again from the beginning.
            if resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
                let _ = fs::remove_file(&part);
                bail!("{host} sent the wrong part of the file; try again");
            }
            have = 0;
            hasher = Sha256::new();
            meter.done = 0;
        }
        let expected = artifact.size - have;
        if resp.content_length().is_some_and(|n| n != expected) {
            bail!("{host} offered a file of an unexpected size");
        }
        let mut file = if resumed {
            OpenOptions::new().append(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&part)
        } else {
            refuse_link(&part)?;
            OpenOptions::new().write(true).create(true).truncate(true).open(&part)
        }
        .with_context(|| format!("writing {}", part.display()))?;
        let mut body = resp.take(expected + 1);
        let got = self.pump_into(&mut body, Some(&mut file), Some(meter), "the download stalled or was interrupted", &mut hasher);
        file.flush()?;
        drop(file);
        // Cancelled or cut off: what arrived stays for the next try.
        let received = have + got?;
        if received > artifact.size {
            let _ = fs::remove_file(&part);
            bail!("{host} sent more than expected");
        }
        if received < artifact.size {
            bail!("the download from {host} ended early; try again and it will carry on where it stopped");
        }
        meter.set("verifying");
        if hex(&hasher.finalize()) != artifact.sha256 {
            let _ = fs::remove_file(&part);
            bail!("{} failed its integrity check; try again", file_name(artifact));
        }
        // Into this install's own folder, so nothing else touches it from here.
        let done = tmp.0.join(format!("{}.part", file_name(artifact)));
        fs::rename(&part, &done).with_context(|| format!("moving {}", part.display()))?;
        Ok(done)
    }

    /// Copies `from` into `to` (if given) while hashing it, stopping on
    /// cancel. Returns the SHA-256 and the byte count.
    fn pump(&self, from: &mut dyn Read, to: Option<&mut File>, meter: Option<&mut Meter>, reading: &'static str) -> Result<(String, u64)> {
        let mut hasher = Sha256::new();
        let count = self.pump_into(from, to, meter, reading, &mut hasher)?;
        Ok((hex(&hasher.finalize()), count))
    }

    /// `pump`, adding to a hash already under way. Returns the byte count.
    fn pump_into(
        &self,
        from: &mut dyn Read,
        mut to: Option<&mut File>,
        mut meter: Option<&mut Meter>,
        reading: &'static str,
        hasher: &mut Sha256,
    ) -> Result<u64> {
        let mut buf = vec![0u8; 1 << 20];
        let mut count = 0u64;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            let n = from.read(&mut buf).context(reading)?;
            if n == 0 {
                break;
            }
            if let Some(to) = to.as_deref_mut() {
                to.write_all(&buf[..n]).context("writing to disk (is it full?)")?;
            }
            hasher.update(&buf[..n]);
            count += n as u64;
            if let Some(meter) = meter.as_deref_mut() {
                meter.add(n as u64);
            }
        }
        Ok(count)
    }

    fn hash_file(&self, path: &Path, meter: Option<&mut Meter>) -> Result<String> {
        let mut file = open_read(path).with_context(|| format!("reading {}", path.display()))?;
        Ok(self.pump(&mut file, None, meter, "reading failed")?.0)
    }

    /// Puts `src` at `dst` (moving it, or copying while hashing) and checks it
    /// against `sha256`. False, with nothing left at `dst`, if it's missing,
    /// a link or a different file.
    fn take_file(&self, src: &Path, dst: &Path, sha256: &str, move_it: bool, meter: Option<&mut Meter>) -> Result<bool> {
        if is_reparse(src) || !src.is_file() {
            return Ok(false);
        }
        let digest = if move_it {
            fs::rename(src, dst)?;
            self.hash_file(dst, meter)?
        } else {
            let mut from = open_read(src).with_context(|| format!("reading {}", src.display()))?;
            let mut to = OpenOptions::new().write(true).create_new(true).open(dst).with_context(|| format!("writing {}", dst.display()))?;
            self.pump(&mut from, Some(&mut to), meter, "reading failed")?.0
        };
        if digest != sha256 {
            let _ = fs::remove_file(dst);
            return Ok(false);
        }
        Ok(true)
    }

    /// llama.cpp's CUDA build needs the same CUDA 12.4 libraries whisper.cpp
    /// ships with; copy verified ones over instead of downloading them again.
    fn borrow_cuda_libraries(&self, llama_dir: &Path, also: Option<&Path>) -> Result<()> {
        let whisper = PathBuf::from(&self.settings.lock().whisper_server);
        let sources: Vec<&Path> = also.into_iter().chain(whisper.parent()).collect();
        for (name, sha) in CUDA_LIBS {
            let mut copied = false;
            for dir in &sources {
                if self.take_file(&dir.join(name), &llama_dir.join(name), sha, false, None)? {
                    copied = true;
                    break;
                }
            }
            if !copied {
                bail!("The speech engine's CUDA libraries are missing; reinstall the speech engine");
            }
        }
        Ok(())
    }
}

/// whisper.cpp and llama.cpp need the Visual C++ runtime. Windows Update keeps
/// System32's copy patched, so the engines load that one when it's there;
/// only on a PC without it does Murmur's bundled copy go beside the engine.
fn copy_runtime(dir: &Path) {
    let system = crate::hardware::system_dir();
    let bundled = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    for name in RUNTIME_DLLS {
        let target = dir.join(name);
        if system.join(name).is_file() || target.exists() {
            continue;
        }
        if let Some(source) = bundled.as_ref().map(|d| d.join(name)).filter(|p| p.is_file()) {
            let _ = fs::copy(source, target);
        }
    }
}

/// Unpacks `archive` into the empty folder `into`. tar.exe refuses absolute
/// paths, `..` and writing through links in the archive.
fn extract(archive: &Path, into: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let status = std::process::Command::new(crate::hardware::system_dir().join("tar.exe"))
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(into)
        .creation_flags(0x0800_0000)
        .status()
        .context("unpacking (tar.exe)")?;
    if !status.success() {
        bail!("couldn't unpack {}", archive.display());
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn host(url: &str) -> &str {
    url.split('/').nth(2).unwrap_or(url)
}

/// Drive types, permissions and private folders.
mod win {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Path, PathBuf, Prefix};
    use std::ptr::null_mut;

    use windows_sys::core::{BOOL, PCWSTR, PWSTR};
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, GENERIC_ALL, GENERIC_WRITE, HANDLE, WIN32_ERROR};
    use windows_sys::Win32::Security::{
        GetAce, GetTokenInformation, TokenUser, ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, INHERIT_ONLY_ACE,
        OBJECT_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateDirectoryW, GetDriveTypeW, GetVolumeInformationW, GetVolumePathNameW, DELETE, FILE_APPEND_DATA,
        FILE_DELETE_CHILD, FILE_WRITE_DATA, WRITE_DAC, WRITE_OWNER,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // From advapi32 (Win32_Security_Authorization), declared here so no
    // extra windows-sys feature is needed.
    const SE_FILE_OBJECT: i32 = 1;
    const SDDL_REVISION_1: u32 = 1;
    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertSidToStringSidW(sid: PSID, string_sid: *mut PWSTR) -> BOOL;
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            string_sd: PCWSTR,
            revision: u32,
            sd: *mut PSECURITY_DESCRIPTOR,
            size: *mut u32,
        ) -> BOOL;
        fn GetNamedSecurityInfoW(
            name: PCWSTR,
            object_type: i32,
            info: OBJECT_SECURITY_INFORMATION,
            owner: *mut PSID,
            group: *mut PSID,
            dacl: *mut *mut ACL,
            sacl: *mut *mut ACL,
            sd: *mut PSECURITY_DESCRIPTOR,
        ) -> WIN32_ERROR;
    }

    const DRIVE_UNKNOWN: u32 = 0;
    const DRIVE_NO_ROOT_DIR: u32 = 1;
    const DRIVE_REMOTE: u32 = 4;
    const FILE_PERSISTENT_ACLS: u32 = 8;
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    /// Rights that let someone change a file or what's in a folder.
    const WRITE_RIGHTS: u32 =
        FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_DELETE_CHILD | DELETE | WRITE_DAC | WRITE_OWNER | GENERIC_WRITE | GENERIC_ALL;
    /// SYSTEM, Administrators and TrustedInstaller.
    const TRUSTED: [&str; 3] = ["S-1-5-18", "S-1-5-32-544", "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"];

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    /// The nearest existing folder at or above `path`, with links resolved.
    fn resolved(path: &Path) -> Option<PathBuf> {
        let abs = std::path::absolute(path).ok()?;
        let existing = abs.ancestors().find(|p| p.exists())?;
        std::fs::canonicalize(existing).ok()
    }

    /// On a network drive or share, or somewhere that can't be told.
    pub fn is_remote(path: &Path) -> bool {
        let Some(path) = resolved(path) else { return true };
        let Some(Component::Prefix(prefix)) = path.components().next() else { return true };
        match prefix.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                let root: Vec<u16> = format!("{}:\\", d as char).encode_utf16().chain(Some(0)).collect();
                matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, DRIVE_REMOTE | DRIVE_UNKNOWN | DRIVE_NO_ROOT_DIR)
            }
            _ => true,
        }
    }

    /// On a hard drive of this PC, the only kind with a Recycle Bin.
    pub fn on_fixed_drive(path: &Path) -> bool {
        const DRIVE_FIXED: u32 = 3;
        let Some(path) = resolved(path) else { return false };
        let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
        match prefix.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                let root: Vec<u16> = format!("{}:\\", d as char).encode_utf16().chain(Some(0)).collect();
                unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
            }
            _ => false,
        }
    }

    /// Moves a file to the Recycle Bin. If Windows would delete it for good
    /// instead (too big for the bin, or the bin is off), it asks first.
    pub fn to_recycle_bin(path: &Path, owner: Option<*mut std::ffi::c_void>) -> io::Result<()> {
        use windows::Win32::UI::Shell::{
            SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE,
            SHFILEOPSTRUCTW,
        };
        // A list of paths, so it ends with two NULs.
        let mut from = wide(path);
        from.push(0);
        let mut op = SHFILEOPSTRUCTW {
            hwnd: windows::Win32::Foundation::HWND(owner.unwrap_or(null_mut())),
            wFunc: FO_DELETE,
            pFrom: windows::core::PCWSTR(from.as_ptr()),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING).0 as u16,
            ..Default::default()
        };
        let code = unsafe { SHFileOperationW(&mut op) };
        if code != 0 {
            return Err(io::Error::other(format!("Windows couldn't move it to the Recycle Bin (code {code})")));
        }
        if op.fAnyOperationsAborted.as_bool() || path.exists() {
            return Err(io::Error::other("It wasn't moved to the Recycle Bin"));
        }
        Ok(())
    }

    /// Whether `path` can hold folders only this user can change: on this PC,
    /// on a file system with permissions (NTFS, ReFS; not FAT or exFAT).
    pub fn can_be_private(path: &Path) -> bool {
        if is_remote(path) {
            return false;
        }
        let Some(existing) = resolved(path) else { return false };
        // GetVolumePathNameW wants a plain C:\ path, not \\?\C:\.
        let plain = existing.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let mut volume = [0u16; 261];
        let mut flags = 0u32;
        let ok = unsafe {
            GetVolumePathNameW(wide(Path::new(&plain)).as_ptr(), volume.as_mut_ptr(), volume.len() as u32) != 0
                && GetVolumeInformationW(volume.as_ptr(), null_mut(), 0, null_mut(), null_mut(), &mut flags, null_mut(), 0) != 0
        };
        ok && flags & FILE_PERSISTENT_ACLS != 0
    }

    unsafe fn sid_string(sid: PSID) -> Option<String> {
        let mut s: PWSTR = null_mut();
        if ConvertSidToStringSidW(sid, &mut s) == 0 {
            return None;
        }
        let len = (0..).take_while(|&i| *s.add(i) != 0).count();
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(s, len));
        LocalFree(s.cast());
        Some(out)
    }

    fn user_sid() -> Option<String> {
        unsafe {
            let mut token: HANDLE = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return None;
            }
            let mut buf = [0u64; 64];
            let mut len = 0u32;
            let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), size_of_val(&buf) as u32, &mut len);
            CloseHandle(token);
            if ok == 0 {
                return None;
            }
            sid_string((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid)
        }
    }

    /// Creates a folder only this user, SYSTEM and Administrators can use;
    /// what's created inside inherits that, and nothing inherits from above.
    pub fn create_private_dir(path: &Path) -> io::Result<()> {
        let user = user_sid().ok_or_else(|| io::Error::other("couldn't read this user's account"))?;
        let sddl: Vec<u16> = format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{user})").encode_utf16().chain(Some(0)).collect();
        unsafe {
            let mut sd: PSECURITY_DESCRIPTOR = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) == 0 {
                return Err(io::Error::last_os_error());
            }
            let attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };
            let ok = CreateDirectoryW(wide(path).as_ptr(), &attrs);
            let err = io::Error::last_os_error();
            LocalFree(sd);
            if ok == 0 { Err(err) } else { Ok(()) }
        }
    }

    /// Whether anyone but this user, SYSTEM, Administrators or TrustedInstaller
    /// may change `path`. True when it can't be told.
    pub fn writable_by_others(path: &Path) -> bool {
        let Some(user) = user_sid() else { return true };
        unsafe {
            let mut dacl: *mut ACL = null_mut();
            let mut sd: PSECURITY_DESCRIPTOR = null_mut();
            let name = wide(path);
            let err = GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut sd,
            );
            if err != 0 {
                return true;
            }
            // No DACL at all means everyone has full access.
            let open = dacl.is_null()
                || (0..(*dacl).AceCount as u32).any(|i| {
                    let mut ace = null_mut();
                    if GetAce(dacl, i, &mut ace) == 0 {
                        return true;
                    }
                    let ace = &*(ace as *const ACCESS_ALLOWED_ACE);
                    if ace.Header.AceType != ACCESS_ALLOWED_ACE_TYPE
                        || ace.Header.AceFlags as u32 & INHERIT_ONLY_ACE != 0
                        || ace.Mask & WRITE_RIGHTS == 0
                    {
                        return false;
                    }
                    let sid = sid_string(&ace.SidStart as *const u32 as PSID);
                    !sid.is_some_and(|s| s == user || TRUSTED.contains(&s.as_str()))
                });
            LocalFree(sd);
            open
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_elses_folder_of_the_same_name_is_never_replaced() {
        let root = std::env::temp_dir().join(format!("murmur-owned-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("ffmpeg").join("bin")).unwrap();
        // Their own FFmpeg, with a file Murmur never writes.
        fs::write(root.join("ffmpeg").join("bin").join("ffmpeg.exe"), b"theirs").unwrap();
        fs::write(root.join("ffmpeg").join("notes.txt"), b"theirs").unwrap();
        let target = install_target(&root, "ffmpeg");
        assert_ne!(target, root.join("ffmpeg"));
        assert!(target.file_name().unwrap().to_string_lossy().starts_with("ffmpeg-"));
        // Murmur's folder beside it is found again on the next update.
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join(OWNED_MARK), b"media-decoder").unwrap();
        assert_eq!(install_target(&root, "ffmpeg"), target);
        // Nothing of theirs was touched.
        assert_eq!(fs::read(root.join("ffmpeg").join("notes.txt")).unwrap(), b"theirs");

        // Murmur's own folder (marked, or only Murmur's files) is replaced in place.
        let ours_dir = root.join("whisper-cpp");
        fs::create_dir_all(&ours_dir).unwrap();
        fs::write(ours_dir.join(OWNED_MARK), b"speech-engine").unwrap();
        assert_eq!(install_target(&root, "whisper-cpp"), ours_dir);
        let known = vec![PathBuf::from("Release").join("whisper-server.exe")];
        let legacy = root.join("legacy");
        fs::create_dir_all(legacy.join("Release")).unwrap();
        fs::write(legacy.join("Release").join("whisper-server.exe"), b"x").unwrap();
        assert!(ours(&legacy, &known));
        fs::write(legacy.join("readme.md"), b"someone's").unwrap();
        assert!(!ours(&legacy, &known));
        assert!(ours(&root.join("not-there"), &known));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn models_parsed_in_process_are_marked() {
        assert!(in_process("meeting-models") && in_process("english-speech-model"));
        assert!(!in_process("speech-model") && !in_process("notes-model") && !in_process("speech-engine"));
    }

    #[test]
    fn a_changed_model_is_checked_again() {
        let dir = std::env::temp_dir().join(format!("murmur-model-check-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let model = dir.join("model.gguf");
        fs::write(&model, b"good model bytes").unwrap();
        let path = model.to_string_lossy().to_string();
        let meta = fs::metadata(&model).unwrap();
        let sha = sha256_file(&model).unwrap();
        CHECKS.lock().push(ModelCheck { path: path.to_uppercase(), size: meta.len(), modified: modified_ns(&meta), sha256: sha, ..Default::default() });

        // Unchanged: no hashing needed.
        assert!(check_model(&path).is_ok());
        // Touched but the same bytes: hashed again and accepted.
        let later = SystemTime::now() + Duration::from_secs(5);
        File::options().write(true).open(&model).unwrap().set_modified(later).unwrap();
        assert!(check_model(&path).is_ok());
        // Different bytes of the same size: refused.
        fs::write(&model, b"evil model bytes").unwrap();
        let err = check_model(&path).unwrap_err().to_string();
        assert!(err.contains("has changed"), "{err}");
        // A path with no record (set by hand) isn't checked.
        let other = dir.join("other.gguf");
        fs::write(&other, b"anything").unwrap();
        assert!(check_model(&other.to_string_lossy()).is_ok());

        CHECKS.lock().retain(|c| !same_path(&c.path, &path));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_models_may_load() {
        let dir = std::env::temp_dir();
        assert!(may_load(&dir.join("silero_vad.onnx")).is_ok());
    }

    use crate::hardware::{assess, fake, Vendor};

    fn settings_with_model(path: &str) -> Settings {
        Settings { model_path: path.into(), ..Settings::default() }
    }

    #[test]
    fn no_size_chosen_keeps_any_installed_model() {
        // Settings from before sizes existed: whatever model_path names stays in use.
        let s = settings_with_model(r"M:\Tools\whisper-models\ggml-large-v3-turbo.bin");
        assert!(variant_matches("speech-model", &s));
        let s = settings_with_model(r"D:\models\my-own-whisper.bin");
        assert!(variant_matches("speech-model", &s));
        assert_eq!(variant(SPEECH_VARIANTS, "").id, crate::hardware::SPEECH_TURBO);
    }

    #[test]
    fn a_chosen_size_must_be_the_installed_file() {
        let mut s = settings_with_model(r"C:\c\models\ggml-large-v3-turbo.bin");
        s.speech_model = "small".into();
        assert!(!variant_matches("speech-model", &s));
        s.model_path = r"C:\c\models\GGML-SMALL.BIN".into();
        assert!(variant_matches("speech-model", &s));
        // The spec downloads the chosen size.
        let spec = specs(false, &s).into_iter().find(|x| x.id == "speech-model").unwrap();
        assert!(spec.artifacts[0].url.ends_with("/ggml-small.bin"));
        assert_eq!(spec.artifacts[0].size, 487_601_967);
    }

    #[test]
    fn backup_engine_only_on_nvidia() {
        let s = Settings::default();
        assert!(specs(true, &s).iter().any(|x| x.id == "speech-engine-cpu"));
        assert!(!specs(false, &s).iter().any(|x| x.id == "speech-engine-cpu"));
        // Every pinned hash is a full SHA-256.
        for nvidia in [true, false] {
            for spec in specs(nvidia, &s) {
                for a in &spec.artifacts {
                    assert_eq!(a.sha256.len(), 64, "{}", a.url);
                    assert!(a.url.starts_with("https://"));
                }
            }
        }
        for v in SPEECH_VARIANTS.iter().chain(COMMAND_VARIANTS) {
            assert_eq!(v.sha256.len(), 64, "{}", v.id);
        }
    }

    #[test]
    fn recommended_components_follow_the_tier() {
        let s = Settings::default();
        let cpu = assess(&fake(None, 16, 4));
        let items = component_items(false, &s, &HashMap::new(), &cpu);
        let rec = |id: &str| items.iter().find(|c| c.id == id).unwrap().recommended;
        assert!(rec("english-speech-model"));
        assert!(!rec("translator-model"));
        let high = assess(&fake(Some((Vendor::Nvidia, 24_564)), 64, 16));
        let items = component_items(true, &s, &HashMap::new(), &high);
        let rec = |id: &str| items.iter().find(|c| c.id == id).unwrap().recommended;
        assert!(rec("translator-model") && rec("speech-engine-cpu"));
        assert!(!rec("english-speech-model"));
    }

    #[test]
    fn a_chosen_file_counts_as_the_size_it_was_recognised_as() {
        let chosen = |counts_as: &str| ModelCheck { path: r"D:\LM Studio\qwen3.5-4b-instruct-q8_0.gguf".into(), chosen: true, counts_as: counts_as.into(), ..Default::default() };
        let mut s = Settings { command_model: r"d:\lm studio\QWEN3.5-4B-INSTRUCT-Q8_0.GGUF".into(), command_model_size: "4b".into(), ..Settings::default() };
        s.model_checks = vec![chosen("4b")];
        assert!(variant_matches("command-model", &s));
        // Choosing the other size asks for a download (which never touches this file).
        s.command_model_size = "9b".into();
        assert!(!variant_matches("command-model", &s));
        // Another model leaves no size chosen, which accepts it.
        s.model_checks = vec![chosen("")];
        s.command_model_size.clear();
        assert!(variant_matches("command-model", &s));
        // A record from a verified download isn't a chosen file.
        s.model_checks = vec![ModelCheck { chosen: false, ..chosen("4b") }];
        s.command_model_size = "4b".into();
        assert!(!variant_matches("command-model", &s));
    }

    #[test]
    fn a_chosen_file_shows_as_installed_where_it_is() {
        let dir = std::env::temp_dir().join(format!("murmur-chosen-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let model = dir.join("sha256-abc");
        fs::write(&model, b"model").unwrap();
        let path = model.to_string_lossy().to_string();
        let mut s = Settings { notes_model: path.clone(), ..Settings::default() };
        let hw = assess(&fake(Some((Vendor::Nvidia, 24_564)), 64, 16));
        let notes = |s: &Settings| component_items(true, s, &HashMap::new(), &hw).into_iter().find(|c| c.id == "notes-model").unwrap();
        // Set by hand: installed, but not shown as the user's own file.
        assert!(notes(&s).installed && notes(&s).local_file.is_none());
        s.model_checks = vec![ModelCheck { path: path.clone(), chosen: true, counts_as: "qwen3.8-27b".into(), ..Default::default() }];
        assert_eq!(notes(&s).local_file.as_deref(), Some(path.as_str()));
        assert_eq!(notes(&s).state, "installed");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Writes what Settings and setup would get on made-up PCs, for UI
    /// screenshots with a fake backend: MURMUR_DUMP=<file.json>.
    #[test]
    #[ignore]
    fn dump_status_for_fake_pcs() {
        let out = std::env::var("MURMUR_DUMP").expect("MURMUR_DUMP");
        let named = |name: &str, hw: crate::hardware::Hardware| {
            let a = assess(&hw);
            let nvidia = a.hardware.has_cuda;
            let mut s = Settings { notes_model: String::new(), ..Settings::default() };
            s.speech_model = a.english.speech_model.into();
            let items = component_items(nvidia, &s, &HashMap::new(), &a);
            (name.to_string(), serde_json::json!({ "hardware": a, "gpu": if nvidia { "nvidia" } else { "cpu" }, "items": items }))
        };
        let mut high = fake(Some((Vendor::Nvidia, 24_564)), 64, 16);
        high.gpus[0].name = "NVIDIA GeForce RTX 4090".into();
        let mut mid = fake(Some((Vendor::Nvidia, 8_188)), 16, 8);
        mid.gpus[0].name = "NVIDIA GeForce RTX 4060".into();
        let mut low = fake(Some((Vendor::Nvidia, 4_096)), 16, 6);
        low.gpus[0].name = "NVIDIA GeForce GTX 1650".into();
        let mut igpu = fake(Some((Vendor::Intel, 128)), 16, 4);
        igpu.gpus[0].name = "Intel(R) Iris(R) Xe Graphics".into();
        let mut cpu = fake(Some((Vendor::Intel, 128)), 8, 4);
        cpu.gpus[0].name = "Intel(R) UHD Graphics".into();
        let mut very_low = fake(Some((Vendor::Intel, 128)), 4, 2);
        very_low.gpus[0].name = "Intel(R) UHD Graphics 600".into();
        let all: serde_json::Map<String, serde_json::Value> = [
            named("high", high),
            named("mid", mid),
            named("low-nvidia", low),
            named("igpu", igpu),
            named("cpu", cpu),
            named("very-low", very_low),
        ]
        .into_iter()
        .collect();
        std::fs::write(out, serde_json::to_string_pretty(&all).unwrap()).unwrap();
    }
}
