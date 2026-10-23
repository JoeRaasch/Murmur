//! Models someone already has on this PC: if a co-worker downloaded Qwen 3.8
//! 27B with LM Studio, Ollama or Hugging Face, Murmur can use that file where
//! it is instead of downloading 17.6 GB again.
//!
//! Three parts, all bounded so a strange file or a huge folder can't stall
//! anything:
//! - a GGUF header reader (`parse_gguf`): the magic, the version and the few
//!   `general.*` metadata values that name a model, read from the first few MB;
//! - `identify`: which of Murmur's roles a file fits (notes, Command Mode and
//!   polish, translation) from that metadata and its file name;
//! - `find`: a scan of the places local AI apps keep their models (LM Studio,
//!   the Hugging Face cache, Ollama, GPT4All, Jan, Murmur's own folder).
//!
//! Nothing here goes on the network, follows a link it can't account for, or
//! reads more than file headers; the full-file hash happens only once the
//! user picks a file (`Components::use_local`).

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component as PathPart, Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

use crate::hardware::{COMMAND_4B, COMMAND_9B};

// ---------------------------------------------------------------------------
// GGUF header

/// How much of a file the header reader may consume. Names come first in
/// every GGUF writer Murmur knows; the tokenizer (often 5–10 MB) after, and
/// some writers put `general.file_type` after that.
const HEADER_BUDGET: u64 = 24 << 20;
/// More key/value pairs than any real model has.
const MAX_KV: u64 = 4096;
/// Keys are short ASCII names; anything longer means a broken file.
const MAX_KEY: u64 = 1024;
/// A single string value longer than this means a broken file (chat templates
/// are tens of KB).
const MAX_STRING: u64 = 16 << 20;
/// Array lengths beyond this mean a broken file (vocabularies are ~260k).
const MAX_ARRAY: u64 = 64 << 20;
/// Wanted string values are kept up to this length (they're names).
const KEEP_STRING: u64 = 256;

/// What the header of a GGUF file says about the model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GgufInfo {
    pub version: u32,
    pub architecture: Option<String>,
    pub name: Option<String>,
    pub basename: Option<String>,
    pub finetune: Option<String>,
    pub size_label: Option<String>,
    pub quantized_by: Option<String>,
    /// llama.cpp's `LLAMA_FTYPE` number (15 is Q4_K_M).
    pub file_type: Option<u32>,
    pub parameter_count: Option<u64>,
    /// `general.type`: "model", or "mmproj" for a vision add-on.
    pub kind: Option<String>,
}

#[derive(Debug)]
enum Stop {
    /// Read as much as allowed: what was found so far stands.
    Budget,
    Io(io::Error),
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Self {
        Stop::Io(e)
    }
}

struct Reader<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Reader<R> {
    fn take_budget(&mut self, n: u64) -> Result<(), Stop> {
        if n > self.left {
            return Err(Stop::Budget);
        }
        self.left -= n;
        Ok(())
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Stop> {
        self.take_budget(N as u64)?;
        let mut buf = [0u8; N];
        self.inner.read_exact(&mut buf)?;
        Ok(buf)
    }

    fn u32(&mut self) -> Result<u32, Stop> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, Stop> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn skip(&mut self, n: u64) -> Result<(), Stop> {
        self.take_budget(n)?;
        let copied = io::copy(&mut (&mut self.inner).take(n), &mut io::sink())?;
        if copied != n {
            return Err(Stop::Io(io::ErrorKind::UnexpectedEof.into()));
        }
        Ok(())
    }

    /// A GGUF string: u64 length, then UTF-8 bytes. Kept (lossily) when it's
    /// at most `keep` bytes long, skipped otherwise. Never allocates more than `keep`.
    fn string(&mut self, keep: u64, max: u64) -> Result<Option<String>, Stop> {
        let len = self.u64()?;
        if len > max {
            return Err(Stop::Io(io::Error::new(io::ErrorKind::InvalidData, "a length in the header is impossibly large")));
        }
        if len > keep {
            self.skip(len)?;
            return Ok(None);
        }
        self.take_budget(len)?;
        let mut buf = vec![0u8; len as usize];
        self.inner.read_exact(&mut buf)?;
        Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
    }
}

/// Bytes per value of a fixed-size GGUF type, `None` for strings and arrays.
fn fixed_size(kind: u32) -> Result<Option<u64>, Stop> {
    Ok(match kind {
        0 | 1 | 7 => Some(1),  // u8, i8, bool
        2 | 3 => Some(2),      // u16, i16
        4..=6 => Some(4),      // u32, i32, f32
        10..=12 => Some(8),    // u64, i64, f64
        8 | 9 => None,         // string, array
        _ => return Err(Stop::Io(io::Error::new(io::ErrorKind::InvalidData, "unknown value type in the header"))),
    })
}

/// Reads past one value of type `kind`.
fn skip_value<R: Read>(r: &mut Reader<R>, kind: u32, depth: u32) -> Result<(), Stop> {
    if let Some(n) = fixed_size(kind)? {
        return r.skip(n);
    }
    if kind == 8 {
        r.string(0, MAX_STRING)?;
        return Ok(());
    }
    // An array: element type, count, elements.
    if depth >= 2 {
        return Err(Stop::Io(io::Error::new(io::ErrorKind::InvalidData, "arrays nested too deep")));
    }
    let elem = r.u32()?;
    let count = r.u64()?;
    if count > MAX_ARRAY {
        return Err(Stop::Io(io::Error::new(io::ErrorKind::InvalidData, "an array in the header is impossibly long")));
    }
    if let Some(n) = fixed_size(elem)? {
        return r.skip(count * n);
    }
    for _ in 0..count {
        skip_value(r, elem, depth + 1)?;
    }
    Ok(())
}

/// A wanted integer value of any width (GGUF writers differ).
fn int_value<R: Read>(r: &mut Reader<R>, kind: u32) -> Result<Option<u64>, Stop> {
    Ok(match kind {
        0 => Some(r.array::<1>()?[0] as u64),
        2 => Some(u16::from_le_bytes(r.array()?) as u64),
        4 => Some(r.u32()? as u64),
        5 => Some(i32::from_le_bytes(r.array()?).max(0) as u64),
        10 => Some(r.u64()?),
        11 => Some(i64::from_le_bytes(r.array()?).max(0) as u64),
        _ => {
            skip_value(r, kind, 0)?;
            None
        }
    })
}

/// Reads the header of a GGUF file. Only the first `HEADER_BUDGET` bytes are
/// looked at; names found by then are returned even if the metadata goes on.
pub fn parse_gguf<R: Read>(source: R) -> Result<GgufInfo> {
    parse_gguf_within(source, HEADER_BUDGET)
}

fn parse_gguf_within<R: Read>(source: R, budget: u64) -> Result<GgufInfo> {
    let mut r = Reader { inner: source, left: budget };
    let fail = |e: Stop| match e {
        Stop::Io(e) if e.kind() == io::ErrorKind::UnexpectedEof => anyhow!("the file ends inside its header (an unfinished download?)"),
        Stop::Io(e) => anyhow!("its header is damaged: {e}"),
        Stop::Budget => anyhow!("its header is too large to read"),
    };
    let magic: [u8; 4] = r.array().map_err(fail)?;
    if &magic != b"GGUF" {
        bail!("not a GGUF model file");
    }
    let version = r.u32().map_err(fail)?;
    if !(2..=3).contains(&version) {
        bail!("GGUF version {version}, which Murmur's llama.cpp can't load");
    }
    let mut info = GgufInfo { version, ..Default::default() };
    let _tensors = r.u64().map_err(fail)?;
    let kv_count = r.u64().map_err(fail)?;
    if kv_count > MAX_KV {
        bail!("its header is damaged: {kv_count} metadata entries");
    }
    for _ in 0..kv_count {
        match read_kv(&mut r, &mut info) {
            Ok(true) => {}
            // The names come before the tokenizer; no need to read it.
            Ok(false) | Err(Stop::Budget) => break,
            Err(e) => return Err(fail(e)),
        }
    }
    Ok(info)
}

/// One key/value pair into `info`. False once the tokenizer starts and
/// everything wanted is known (the names come first).
fn read_kv<R: Read>(r: &mut Reader<R>, info: &mut GgufInfo) -> Result<bool, Stop> {
    let key = r.string(MAX_KEY, MAX_KEY)?.unwrap_or_default();
    let kind = r.u32()?;
    if key.starts_with("tokenizer.") && info.architecture.is_some() && info.file_type.is_some() {
        return Ok(false);
    }
    let text = |r: &mut Reader<R>| -> Result<Option<String>, Stop> {
        if kind == 8 {
            Ok(r.string(KEEP_STRING, MAX_STRING)?.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
        } else {
            skip_value(r, kind, 0)?;
            Ok(None)
        }
    };
    match key.as_str() {
        "general.architecture" => info.architecture = text(r)?,
        "general.name" => info.name = text(r)?,
        "general.basename" => info.basename = text(r)?,
        "general.finetune" => info.finetune = text(r)?,
        "general.size_label" => info.size_label = text(r)?,
        "general.quantized_by" => info.quantized_by = text(r)?,
        "general.type" => info.kind = text(r)?,
        "general.file_type" => info.file_type = int_value(r, kind)?.map(|n| n.min(u32::MAX as u64) as u32),
        "general.parameter_count" => info.parameter_count = int_value(r, kind)?,
        _ => skip_value(r, kind, 0)?,
    }
    Ok(true)
}

/// Opens a file to read without following a link, and reads its GGUF header.
pub fn read_gguf(path: &Path) -> Result<GgufInfo> {
    let file = open_read(path)?;
    parse_gguf(BufReader::with_capacity(64 << 10, file))
}

fn open_read(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// llama.cpp's names for `general.file_type`, for files whose name doesn't say.
fn file_type_name(n: u32) -> Option<&'static str> {
    Some(match n {
        0 => "F32",
        1 => "F16",
        2 => "Q4_0",
        3 => "Q4_1",
        7 => "Q8_0",
        8 => "Q5_0",
        9 => "Q5_1",
        10 => "Q2_K",
        11 => "Q3_K_S",
        12 => "Q3_K_M",
        13 => "Q3_K_L",
        14 => "Q4_K_S",
        15 => "Q4_K_M",
        16 => "Q5_K_S",
        17 => "Q5_K_M",
        18 => "Q6_K",
        19 => "IQ2_XXS",
        20 => "IQ2_XS",
        21 => "Q2_K_S",
        22 => "IQ3_XS",
        23 => "IQ3_XXS",
        24 => "IQ1_S",
        25 => "IQ4_NL",
        26 => "IQ3_S",
        27 => "IQ3_M",
        28 => "IQ2_S",
        29 => "IQ2_M",
        30 => "IQ4_XS",
        31 => "IQ1_M",
        32 => "BF16",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Which model is it?

/// Murmur's roles for a local model, named by their component ids.
pub const ROLES: [&str; 3] = ["notes-model", "command-model", "translator-model"];

/// What a role is tuned for, and the quantization Murmur downloads.
fn role_model(role: &str) -> (&'static str, &'static str) {
    match role {
        "notes-model" => ("Qwen 3.8 27B", "Q4_K_XL"),
        "command-model" => ("Qwen 3.5 9B or 4B", "Q4_K_M"),
        _ => ("TranslateGemma 4B", "Q4_K_M"),
    }
}

pub fn role_label(role: &str) -> &'static str {
    match role {
        "notes-model" => "meeting notes",
        "command-model" => "Command Mode and polish",
        _ => "translation",
    }
}

/// What a file was recognised as.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    /// The role it's made for, if it's one of the models Murmur is tuned for.
    pub role: Option<&'static str>,
    /// For `ModelCheck::counts_as`: a command model size ("9b", "4b"),
    /// "translategemma" (any size: it needs its own prompt), "qwen3.8-27b", or "".
    pub counts_as: &'static str,
    /// "Qwen 3.8 27B", or the file's own name for another model.
    pub model: String,
    pub quant: Option<String>,
}

impl Identity {
    /// Whether this is the model Murmur is tuned for in `role`.
    pub fn fits(&self, role: &str) -> bool {
        self.role == Some(role)
    }
}

/// The parameter count in billions from a size label ("27B", "4.5B").
fn label_billions(label: &str) -> Option<f32> {
    let l = label.trim().to_ascii_lowercase();
    let n = l.strip_suffix('b')?;
    n.parse::<f32>().ok().filter(|n| *n > 0.0)
}

/// A "27b" / "9B" / "0.6b" standing on its own in a name ("Qwen3.5-9B",
/// "qwen3.8:27b", "translategemma-4b-it"), not "a3b" or "e4b".
fn name_billions(text: &str) -> Option<f32> {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let starts = b[i].is_ascii_digit() && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'.'));
        if starts {
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
                j += 1;
            }
            let ends = j + 1 >= b.len() || !b[j + 1].is_ascii_alphanumeric();
            if j < b.len() && (b[j] | 0x20) == b'b' && ends {
                if let Ok(n) = text[i..j].parse::<f32>() {
                    if n > 0.0 {
                        return Some(n);
                    }
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

/// The Qwen version in a name: "3.8" from "Qwen3.8-27B", "qwen3.5:9b", "qwen-3.5".
fn qwen_version(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("qwen") {
        rest = &rest[at + 4..];
        let v = rest.trim_start_matches(['-', '_', ' ']);
        let len = v.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.').count();
        let version = v[..len].trim_end_matches('.');
        if !version.is_empty() {
            return Some(version.to_string());
        }
    }
    None
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.35
}

/// The quantization in a file name or tag ("Q4_K_M", "Q4_K_XL" from
/// "UD-Q4_K_XL", "IQ4_XS", "Q8_0", "BF16"), upper case.
pub fn quant_in_name(name: &str) -> Option<String> {
    let mut found = None;
    for piece in name.split(['-', '.', ' ', ':', '/', '\\']) {
        let p = piece.to_ascii_uppercase();
        let body = p.strip_prefix("IQ").or_else(|| p.strip_prefix('Q'));
        let quant = match body {
            Some(b) => b.starts_with(|c: char| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            None => matches!(p.as_str(), "F16" | "BF16" | "F32" | "FP16"),
        };
        if quant {
            found = Some(p);
        }
    }
    found
}

/// Which role a model fits, from its header (if readable) and a label: its
/// file name, or for an Ollama blob "name:tag".
pub fn identify(info: Option<&GgufInfo>, label: &str, file_size: u64) -> Identity {
    let meta = |f: fn(&GgufInfo) -> &Option<String>| info.and_then(|i| f(i).clone()).unwrap_or_default();
    let (basename, name, size_label) = (meta(|i| &i.basename), meta(|i| &i.name), meta(|i| &i.size_label));
    let haystack = format!("{basename} | {name} | {label}");
    let lower = haystack.to_ascii_lowercase();
    let billions = label_billions(&size_label)
        .or_else(|| name_billions(&lower))
        .or_else(|| info.and_then(|i| i.parameter_count).filter(|n| *n > 0).map(|n| n as f32 / 1e9));
    let quant = quant_in_name(label).or_else(|| info.and_then(|i| i.file_type).and_then(file_type_name).map(String::from));
    let other = || {
        let own = [name.as_str(), basename.as_str()]
            .into_iter()
            .find(|n| !n.is_empty() && n.len() <= 60 && !n.chars().any(char::is_control))
            .map(String::from);
        own.unwrap_or_else(|| {
            let stem = label.rsplit(['\\', '/']).next().unwrap_or(label);
            stem.strip_suffix(".gguf").or_else(|| stem.strip_suffix(".GGUF")).unwrap_or(stem).to_string()
        })
    };
    let squashed: String = lower.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let mmproj = lower.contains("mmproj")
        || info.is_some_and(|i| i.kind.as_deref() == Some("mmproj") || i.architecture.as_deref() == Some("clip"));
    let mut id = Identity { role: None, counts_as: "", model: other(), quant };
    if mmproj {
        return id;
    }
    if squashed.contains("translategemma") {
        id.counts_as = "translategemma";
        // An Ollama tag may not give a size; the 4B is about 2.5 GB at 4 bits.
        if billions.map_or(file_size > 0 && file_size < 5_000_000_000, |b| near(b, 4.0)) {
            id.role = Some("translator-model");
            id.model = "TranslateGemma 4B".into();
        }
        return id;
    }
    match qwen_version(&haystack).as_deref() {
        Some("3.8") => {
            if billions.map_or(file_size > 12_000_000_000, |b| near(b, 27.0)) {
                id.role = Some("notes-model");
                id.counts_as = "qwen3.8-27b";
                id.model = "Qwen 3.8 27B".into();
            }
        }
        Some("3.5") => {
            let size = billions.or_else(|| (file_size > 0).then_some(if file_size > 4_200_000_000 { 9.0 } else { 4.0 }));
            match size {
                Some(b) if near(b, 9.0) => {
                    id.role = Some("command-model");
                    id.counts_as = COMMAND_9B;
                    id.model = "Qwen 3.5 9B".into();
                }
                Some(b) if near(b, 4.0) => {
                    id.role = Some("command-model");
                    id.counts_as = COMMAND_4B;
                    id.model = "Qwen 3.5 4B".into();
                }
                _ => {}
            }
        }
        _ => {}
    }
    id
}

/// "Qwen 3.8 27B · Q4_K_M · 16.4 GB"
pub fn display(id: &Identity, size: u64) -> String {
    let mut parts = vec![id.model.clone()];
    if let Some(q) = &id.quant {
        parts.push(q.clone());
    }
    parts.push(format_gb(size));
    parts.join(" · ")
}

fn format_gb(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1} GB", n as f64 / 1e9)
    } else {
        format!("{} MB", (n as f64 / 1e6).round())
    }
}

/// How far a quantization is from the one Murmur downloads for a role: 0 is
/// the same, then the same bit width, then further away.
fn quant_distance(quant: Option<&str>, pinned: &str) -> u32 {
    let Some(q) = quant else { return 50 };
    if q.eq_ignore_ascii_case(pinned) {
        return 0;
    }
    let bits = |s: &str| -> Option<u32> {
        let s = s.trim_start_matches('I').trim_start_matches('Q');
        match s {
            _ if s.starts_with("F16") || s.starts_with("BF16") || s.starts_with("FP16") => Some(16),
            _ if s.starts_with("F32") => Some(32),
            _ => s.chars().next()?.to_digit(10),
        }
    };
    match (bits(&q.to_ascii_uppercase()), bits(pinned)) {
        (Some(a), Some(b)) if a == b => 1 + u32::from(q.to_ascii_uppercase().starts_with("IQ")),
        (Some(a), Some(b)) => 3 + a.abs_diff(b),
        _ => 50,
    }
}

// ---------------------------------------------------------------------------
// Checking a file someone picked

/// Smaller than any useful language model; protects against picking the wrong file.
const MIN_SIZE: u64 = 50_000_000;
const MAX_SIZE: u64 = 1 << 40;

/// A file checked as a model for a role (without hashing it yet).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    pub role: &'static str,
    /// The file Murmur will load: for a Hugging Face snapshot link, the blob it points at.
    pub path: String,
    pub display: String,
    pub size_bytes: u64,
    /// The model Murmur is tuned for in this role.
    pub exact: bool,
    /// Shown when it's another model.
    pub warning: Option<String>,
    #[serde(skip)]
    pub counts_as: &'static str,
}

pub fn role_of(role: &str) -> Result<&'static str> {
    ROLES.iter().copied().find(|r| *r == role).ok_or_else(|| anyhow!("Unknown model role {role}"))
}

/// Checks that `path` can be used for `role`: a regular GGUF file on this PC,
/// not reached through a link (a Hugging Face snapshot link is replaced by its
/// blob inside the same cache). Another model than the one Murmur is tuned for
/// is allowed with a warning.
pub fn check(role: &str, path: &Path, on_network: impl Fn(&Path) -> bool) -> Result<Checked> {
    let role = role_of(role)?;
    if !path.is_absolute() {
        bail!("Choose the model file itself");
    }
    let label = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut file = path.to_path_buf();
    let meta = fs::symlink_metadata(&file).map_err(|_| anyhow!("{} isn't there any more", path.display()))?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        file = resolve_hf_link(path).ok_or_else(|| {
            anyhow!("{} is a link to somewhere else. Choose the file it points to instead", path.display())
        })?;
    }
    if on_network(&file) {
        bail!("{} is on a network drive. Murmur only loads models from this PC; copy it to a local drive first", file.display());
    }
    if file.parent().is_some_and(is_link) {
        bail!("{} is in a folder reached through a link. Choose the file from its real folder", file.display());
    }
    let meta = fs::symlink_metadata(&file)?;
    if !meta.is_file() {
        bail!("{} isn't a file", file.display());
    }
    let size = meta.len();
    if size < MIN_SIZE {
        bail!("That file is only {}, too small to be a language model", format_gb(size));
    }
    if size > MAX_SIZE {
        bail!("That file is too large to be a model Murmur can load");
    }
    let info = read_gguf(&file).map_err(|e| anyhow!("Murmur can't use {label}: {e}"))?;
    if info.kind.as_deref() == Some("mmproj") || info.architecture.as_deref() == Some("clip") {
        bail!("{label} is a vision add-on (mmproj), not a language model. Choose the main model file");
    }
    let id = identify(Some(&info), &label, size);
    let exact = id.fits(role);
    let warning = (!exact).then(|| {
        let (tuned, _) = role_model(role);
        let worse = match role {
            "notes-model" => "may write weaker notes",
            "command-model" => "may follow spoken instructions less reliably",
            _ => "may translate less accurately or add extra words",
        };
        let elsewhere = id.role.filter(|r| *r != role).map(|r| format!(" This one is meant for {}.", role_label(r))).unwrap_or_default();
        format!("Murmur is tuned for {tuned}; other models {worse}.{elsewhere}")
    });
    Ok(Checked {
        role,
        path: file.to_string_lossy().into_owned(),
        display: display(&id, size),
        size_bytes: size,
        exact,
        warning,
        counts_as: id.counts_as,
    })
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}

// ---------------------------------------------------------------------------
// Hugging Face cache and Ollama layouts

/// Removes "." and ".." without touching the disk. None if ".." climbs past the root.
fn normalize(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            PathPart::CurDir => {}
            PathPart::ParentDir => {
                if !out.pop() || out.as_os_str().is_empty() {
                    return None;
                }
            }
            other => out.push(other),
        }
    }
    Some(out)
}

/// Where a Hugging Face snapshot link points, if that's a blob of the same
/// repository: `<repo>\snapshots\<rev>\…\x.gguf` → `<repo>\blobs\<hash>`.
/// Pure path arithmetic; the caller checks the blob on disk.
pub fn hf_blob_for(snapshot_file: &Path, target: &Path) -> Option<PathBuf> {
    let repo = snapshot_file.ancestors().find(|a| {
        a.parent().and_then(|p| p.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("snapshots"))
            && a.parent().and_then(Path::parent).and_then(Path::file_name).is_some_and(|n| n.to_string_lossy().starts_with("models--"))
    })?;
    let repo = repo.parent()?.parent()?;
    let joined = if target.is_absolute() { target.to_path_buf() } else { snapshot_file.parent()?.join(target) };
    let blob = normalize(&joined)?;
    let blobs = normalize(&repo.join("blobs"))?;
    let parent = blob.parent()?;
    let same = parent.as_os_str().to_string_lossy().eq_ignore_ascii_case(&blobs.as_os_str().to_string_lossy());
    let name = blob.file_name()?.to_string_lossy();
    (same && !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric())).then_some(blob)
}

/// A Hugging Face snapshot link resolved to its blob, if the blob is a regular
/// file inside the same cache repository.
pub fn resolve_hf_link(link: &Path) -> Option<PathBuf> {
    let target = fs::read_link(link).ok()?;
    let target = PathBuf::from(target.to_string_lossy().trim_start_matches(r"\\?\"));
    let blob = hf_blob_for(link, &target)?;
    let meta = fs::symlink_metadata(&blob).ok()?;
    (meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0).then_some(blob)
}

/// The model layer of an Ollama manifest: its blob name ("sha256-<hex>").
pub fn ollama_model_blob(manifest: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(manifest).ok()?;
    let layer = value["layers"]
        .as_array()?
        .iter()
        .find(|l| l["mediaType"].as_str() == Some("application/vnd.ollama.image.model"))?;
    let hex = layer["digest"].as_str()?.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("sha256-{hex}"))
}

/// "qwen3.8:27b" from `manifests\registry.ollama.ai\library\qwen3.8\27b`,
/// "unsloth/Qwen3.8-27B-GGUF:Q4_K_M" from `manifests\hf.co\unsloth\Qwen3.8-27B-GGUF\Q4_K_M`.
pub fn ollama_label(manifests: &Path, manifest: &Path) -> Option<String> {
    let rel = manifest.strip_prefix(manifests).ok()?;
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let (tag, rest) = parts.split_last()?;
    let rest = rest.get(1..)?; // drop the registry
    let rest: Vec<&str> = rest.iter().map(String::as_str).skip_while(|p| *p == "library").collect();
    (!rest.is_empty()).then(|| format!("{}:{tag}", rest.join("/")))
}

// ---------------------------------------------------------------------------
// Finding models on this PC

/// A model found on this PC that fits one of Murmur's roles.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub role: &'static str,
    pub path: String,
    /// "LM Studio", "Hugging Face", "Ollama", "GPT4All", "Jan", "Murmur's folder"
    pub source: &'static str,
    /// "Qwen 3.8 27B · Q4_K_M · 16.4 GB"
    pub display: String,
    pub size_bytes: u64,
    pub quant: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    /// Model files anywhere under the folder.
    Plain,
    /// `models--org--repo\snapshots\<rev>\…`
    HfHub,
    /// `manifests\…` naming blobs in `blobs\`.
    Ollama,
}

struct Place {
    source: &'static str,
    dir: PathBuf,
    layout: Layout,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Where local AI apps keep their models on this PC.
fn places(murmur_models: Option<PathBuf>) -> Vec<Place> {
    let home = env_path("USERPROFILE");
    let local = env_path("LOCALAPPDATA");
    let roaming = env_path("APPDATA");
    let mut list = Vec::new();
    let mut add = |source, dir: Option<PathBuf>, layout| {
        if let Some(dir) = dir {
            list.push(Place { source, dir, layout });
        }
    };
    let under = |base: &Option<PathBuf>, rel: &str| base.as_ref().map(|b| b.join(rel));
    add("LM Studio", under(&home, r".lmstudio\models"), Layout::Plain);
    add("LM Studio", under(&home, r".cache\lm-studio\models"), Layout::Plain);
    let hf = env_path("HF_HUB_CACHE")
        .or_else(|| env_path("HUGGINGFACE_HUB_CACHE"))
        .or_else(|| env_path("HF_HOME").map(|h| h.join("hub")))
        .or_else(|| under(&home, r".cache\huggingface\hub"));
    add("Hugging Face", hf, Layout::HfHub);
    add("Ollama", env_path("OLLAMA_MODELS").or_else(|| under(&home, r".ollama\models")), Layout::Ollama);
    add("GPT4All", under(&local, r"nomic.ai\GPT4All"), Layout::Plain);
    add("Jan", under(&home, r"jan\models"), Layout::Plain);
    add("Jan", under(&roaming, r"Jan\data\models"), Layout::Plain);
    add("Murmur's folder", murmur_models, Layout::Plain);
    list
}

/// Limits for one scan, so a huge or slow folder can't hold anything up.
struct Budget {
    deadline: Instant,
    entries: usize,
}

impl Budget {
    fn spend(&mut self) -> bool {
        if self.entries == 0 || Instant::now() > self.deadline {
            return false;
        }
        self.entries -= 1;
        true
    }
}

/// A file found by the walk: where it is, what to call it, its size.
struct Hit {
    path: PathBuf,
    label: String,
    size: u64,
}

/// Part of a split model (`-00002-of-00004`): Murmur only uses single-file models.
fn is_split(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.find("-of-").is_some_and(|at| {
        let before = &lower[..at];
        let digits = before.bytes().rev().take_while(u8::is_ascii_digit).count();
        digits >= 3 && before[..before.len() - digits].ends_with('-')
    })
}

fn wanted_file(name: &str, size: u64) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".gguf") && size >= MIN_SIZE && size <= MAX_SIZE && !lower.starts_with("mmproj") && !is_split(&lower)
}

/// GGUF files under `dir`, `depth` levels down at most. Links and junctions
/// are skipped (a Hugging Face snapshot link is resolved to its blob when
/// `hf` is set).
fn walk(dir: &Path, depth: usize, hf: bool, budget: &mut Budget, out: &mut Vec<Hit>) {
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((folder, level)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            if !budget.spend() {
                return;
            }
            // From the listing itself: doesn't follow links.
            let Ok(meta) = entry.metadata() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                if hf && name.to_ascii_lowercase().ends_with(".gguf") {
                    if let Some(blob) = resolve_hf_link(&path) {
                        let size = fs::metadata(&blob).map(|m| m.len()).unwrap_or(0);
                        if wanted_file(&name, size) {
                            out.push(Hit { path: blob, label: name, size });
                        }
                    }
                }
                continue;
            }
            if meta.is_dir() {
                if level < depth && !name.starts_with('.') {
                    stack.push((path, level + 1));
                }
            } else if wanted_file(&name, meta.len()) {
                out.push(Hit { path, label: name, size: meta.len() });
            }
        }
    }
}

fn hits(place: &Place, budget: &mut Budget) -> Vec<Hit> {
    let mut out = Vec::new();
    match place.layout {
        Layout::Plain => walk(&place.dir, 5, false, budget, &mut out),
        Layout::HfHub => {
            let Ok(repos) = fs::read_dir(&place.dir) else { return out };
            for repo in repos.flatten() {
                if !budget.spend() {
                    break;
                }
                let name = repo.file_name().to_string_lossy().into_owned();
                let is_dir = repo.metadata().is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0);
                if !is_dir || !name.starts_with("models--") {
                    continue;
                }
                let before = out.len();
                walk(&repo.path().join("snapshots"), 3, true, budget, &mut out);
                // "unsloth/Qwen3.8-27B-GGUF/x.gguf", so the repo name helps identify the file.
                let repo_name = name.trim_start_matches("models--").replace("--", "/");
                for hit in &mut out[before..] {
                    hit.label = format!("{repo_name}/{}", hit.label);
                }
            }
        }
        Layout::Ollama => {
            let manifests = place.dir.join("manifests");
            let mut files = Vec::new();
            walk_all(&manifests, 5, budget, &mut files);
            for manifest in files {
                let Ok(text) = read_small(&manifest, 64 << 10) else { continue };
                let (Some(blob), Some(label)) = (ollama_model_blob(&text), ollama_label(&manifests, &manifest)) else { continue };
                let path = place.dir.join("blobs").join(blob);
                let Ok(meta) = fs::symlink_metadata(&path) else { continue };
                if meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 && meta.len() >= MIN_SIZE {
                    out.push(Hit { path, label, size: meta.len() });
                }
            }
        }
    }
    out
}

/// Every regular file under `dir` (Ollama manifests have no extension).
fn walk_all(dir: &Path, depth: usize, budget: &mut Budget, out: &mut Vec<PathBuf>) {
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((folder, level)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            if !budget.spend() {
                return;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            if meta.is_dir() {
                if level < depth {
                    stack.push((entry.path(), level + 1));
                }
            } else if meta.len() <= 64 << 10 {
                out.push(entry.path());
            }
        }
    }
}

fn read_small(path: &Path, max: u64) -> io::Result<String> {
    let mut text = String::new();
    open_read(path)?.take(max).read_to_string(&mut text)?;
    Ok(text)
}

/// Looks in the usual places for the models Murmur uses, reading only file
/// headers. Each role's candidates come closest-to-what-Murmur-downloads first.
/// `on_network` skips places on network drives.
pub fn find(murmur_models: Option<PathBuf>, on_network: impl Fn(&Path) -> bool) -> Vec<Candidate> {
    let mut budget = Budget { deadline: Instant::now() + Duration::from_secs(8), entries: 40_000 };
    let mut found: Vec<(u32, Candidate)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for place in places(murmur_models) {
        if !place.dir.is_dir() || is_link(&place.dir) || on_network(&place.dir) {
            continue;
        }
        for hit in hits(&place, &mut budget) {
            let key = hit.path.to_string_lossy().to_lowercase();
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            // A file that isn't GGUF (or can't be read) is simply not a candidate.
            let Ok(info) = read_gguf(&hit.path) else { continue };
            let id = identify(Some(&info), &hit.label, hit.size);
            let Some(role) = id.role else { continue };
            let distance = quant_distance(id.quant.as_deref(), role_model(role).1);
            found.push((
                distance,
                Candidate {
                    role,
                    path: hit.path.to_string_lossy().into_owned(),
                    source: place.source,
                    display: display(&id, hit.size),
                    size_bytes: hit.size,
                    quant: id.quant.clone(),
                },
            ));
        }
    }
    found.sort_by_key(|(distance, c)| (ROLES.iter().position(|r| *r == c.role), *distance));
    found.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small GGUF v3 header with string and integer metadata, then a
    /// tokenizer array the reader should never need.
    struct Gguf(Vec<u8>, u64);

    impl Gguf {
        fn new() -> Self {
            let mut b = b"GGUF".to_vec();
            b.extend(3u32.to_le_bytes());
            b.extend(0u64.to_le_bytes()); // tensors
            b.extend(0u64.to_le_bytes()); // kv count, set in `bytes`
            Gguf(b, 0)
        }
        fn key(&mut self, k: &str, kind: u32) -> &mut Self {
            self.0.extend((k.len() as u64).to_le_bytes());
            self.0.extend(k.as_bytes());
            self.0.extend(kind.to_le_bytes());
            self.1 += 1;
            self
        }
        fn str(&mut self, k: &str, v: &str) -> &mut Self {
            self.key(k, 8);
            self.0.extend((v.len() as u64).to_le_bytes());
            self.0.extend(v.as_bytes());
            self
        }
        fn u32(&mut self, k: &str, v: u32) -> &mut Self {
            self.key(k, 4);
            self.0.extend(v.to_le_bytes());
            self
        }
        fn tokens(&mut self, n: u64) -> &mut Self {
            self.key("tokenizer.ggml.tokens", 9);
            self.0.extend(8u32.to_le_bytes());
            self.0.extend(n.to_le_bytes());
            for i in 0..n {
                let t = format!("tok{i}");
                self.0.extend((t.len() as u64).to_le_bytes());
                self.0.extend(t.as_bytes());
            }
            self
        }
        fn bytes(&self) -> Vec<u8> {
            let mut b = self.0.clone();
            b[16..24].copy_from_slice(&self.1.to_le_bytes());
            b
        }
    }

    fn qwen() -> Vec<u8> {
        let mut g = Gguf::new();
        g.str("general.architecture", "qwen38")
            .str("general.type", "model")
            .str("general.name", "Qwen3.8-27B")
            .str("general.basename", "Qwen3.8")
            .str("general.size_label", "27B")
            .str("general.quantized_by", "Unsloth")
            .key("general.tags", 9);
        g.0.extend(8u32.to_le_bytes());
        g.0.extend(1u64.to_le_bytes());
        g.0.extend(4u64.to_le_bytes());
        g.0.extend(b"text");
        g.u32("general.file_type", 15).key("qwen38.context_length", 10);
        g.0.extend(262_144u64.to_le_bytes());
        g.tokens(3);
        g.bytes()
    }

    #[test]
    fn reads_a_valid_header() {
        let info = parse_gguf(&qwen()[..]).unwrap();
        assert_eq!(info.version, 3);
        assert_eq!(info.architecture.as_deref(), Some("qwen38"));
        assert_eq!(info.name.as_deref(), Some("Qwen3.8-27B"));
        assert_eq!(info.basename.as_deref(), Some("Qwen3.8"));
        assert_eq!(info.size_label.as_deref(), Some("27B"));
        assert_eq!(info.quantized_by.as_deref(), Some("Unsloth"));
        assert_eq!(info.kind.as_deref(), Some("model"));
        assert_eq!(info.file_type, Some(15));
    }

    #[test]
    fn skips_big_arrays_and_long_strings_within_the_budget() {
        let mut g = Gguf::new();
        g.str("general.architecture", "llama").u32("general.file_type", 7).tokens(5000).str("general.name", "late");
        // The tokenizer ends the read once the names are known.
        let info = parse_gguf(&g.bytes()[..]).unwrap();
        assert_eq!((info.architecture.as_deref(), info.file_type, info.name), (Some("llama"), Some(7), None));
        // Otherwise it's read through; an over-long name isn't kept.
        let mut g = Gguf::new();
        g.tokens(5000).str("general.name", &"x".repeat(1000)).u32("general.file_type", 7);
        let info = parse_gguf(&g.bytes()[..]).unwrap();
        assert_eq!((info.name, info.file_type), (None, Some(7)));
        // A tiny budget stops early but keeps what came before.
        let info = parse_gguf_within(&g.bytes()[..], 200).unwrap();
        assert_eq!(info.file_type, None);
    }

    #[test]
    fn refuses_truncated_files_and_wrong_magic() {
        let full = qwen();
        for cut in [3, 10, 30, 60, 100] {
            assert!(parse_gguf(&full[..cut]).is_err(), "cut at {cut}");
        }
        let mut wrong = full.clone();
        wrong[..4].copy_from_slice(b"GGML");
        assert!(parse_gguf(&wrong[..]).unwrap_err().to_string().contains("not a GGUF"));
        let mut old = full.clone();
        old[4..8].copy_from_slice(&1u32.to_le_bytes());
        assert!(parse_gguf(&old[..]).is_err());
        assert!(parse_gguf(&b""[..]).is_err());
    }

    #[test]
    fn huge_length_fields_are_refused_without_allocating() {
        // A key claiming to be 2^63 bytes long.
        let mut b = Gguf::new().bytes();
        b[16..24].copy_from_slice(&1u64.to_le_bytes());
        b.extend((1u64 << 63).to_le_bytes());
        assert!(parse_gguf(&b[..]).is_err());
        // A value string of 2^40 bytes.
        let mut g = Gguf::new();
        g.key("general.name", 8);
        g.0.extend((1u64 << 40).to_le_bytes());
        assert!(parse_gguf(&g.bytes()[..]).is_err());
        // An array of 2^60 u64s.
        let mut g = Gguf::new();
        g.key("general.tags", 9);
        g.0.extend(10u32.to_le_bytes());
        g.0.extend((1u64 << 60).to_le_bytes());
        assert!(parse_gguf(&g.bytes()[..]).is_err());
        // A kv count of 2^62.
        let mut b = Gguf::new().bytes();
        b[16..24].copy_from_slice(&(1u64 << 62).to_le_bytes());
        assert!(parse_gguf(&b[..]).is_err());
        // An unknown value type.
        let mut g = Gguf::new();
        g.key("general.x", 99);
        assert!(parse_gguf(&g.bytes()[..]).is_err());
    }

    fn named(file: &str, size: u64) -> Identity {
        identify(None, file, size)
    }

    #[test]
    fn recognises_real_world_file_names() {
        let gb = 1_000_000_000;
        let id = named("Qwen3.8-27B-UD-Q4_K_XL.gguf", 17 * gb);
        assert_eq!((id.role, id.quant.as_deref(), id.counts_as), (Some("notes-model"), Some("Q4_K_XL"), "qwen3.8-27b"));
        assert_eq!(display(&id, 17_559_178_144), "Qwen 3.8 27B · Q4_K_XL · 17.6 GB");
        // LM Studio's lower-case names.
        let id = named("qwen3.8-27b-instruct-q4_k_m.gguf", 16 * gb);
        assert_eq!((id.role, id.quant.as_deref()), (Some("notes-model"), Some("Q4_K_M")));
        // bartowski's.
        assert_eq!(named("Qwen_Qwen3.8-27B-IQ4_XS.gguf", 15 * gb).role, Some("notes-model"));
        let id = named("translategemma-4b-it.Q4_K_M.gguf", 2 * gb);
        assert_eq!((id.role, id.quant.as_deref(), id.counts_as), (Some("translator-model"), Some("Q4_K_M"), "translategemma"));
        // TranslateGemma 12B still needs its prompt, but isn't the tuned size.
        let id = named("translategemma-12b-it-Q4_K_M.gguf", 7 * gb);
        assert_eq!((id.role, id.counts_as), (None, "translategemma"));
        let id = named("Qwen3.5-9B-Q4_K_M.gguf", 5 * gb);
        assert_eq!((id.role, id.counts_as, id.model.as_str()), (Some("command-model"), COMMAND_9B, "Qwen 3.5 9B"));
        let id = named("Qwen3.5-4B-Q8_0.gguf", 4 * gb);
        assert_eq!((id.role, id.counts_as, id.quant.as_deref()), (Some("command-model"), COMMAND_4B, Some("Q8_0")));
        // Other models and other sizes are "another model".
        let id = named("Meta-Llama-3-8B-Instruct-Q4_K_M.gguf", 5 * gb);
        assert_eq!((id.role, id.model.as_str()), (None, "Meta-Llama-3-8B-Instruct-Q4_K_M"));
        assert_eq!(named("llama-3-8b.gguf", 5 * gb).role, None);
        assert_eq!(named("Qwen3.8-35B-A3B-Q4_K_M.gguf", 20 * gb).role, None);
        assert_eq!(named("Qwen3.5-27B-Q4_K_M.gguf", 16 * gb).role, None);
        assert_eq!(named("Qwen2.5-7B-Instruct-Q4_K_M.gguf", 5 * gb).role, None);
        // Vision add-ons are never models.
        assert_eq!(named("mmproj-Qwen3.8-27B-F16.gguf", gb).role, None);
    }

    #[test]
    fn metadata_names_blobs_without_file_names() {
        // An Ollama blob: the tag, plus the header.
        let info = parse_gguf(&qwen()[..]).unwrap();
        let id = identify(Some(&info), "qwen3.8:27b", 16_400_000_000);
        assert_eq!(id.role, Some("notes-model"));
        assert_eq!(display(&id, 16_400_000_000), "Qwen 3.8 27B · Q4_K_M · 16.4 GB");
        // A tag without a size: the file size decides.
        let id = identify(None, "qwen3.5:latest", 6_600_000_000);
        assert_eq!(id.counts_as, COMMAND_9B);
        // Another model keeps its own name from the header.
        let other = GgufInfo { name: Some("Mistral Small 3.2".into()), size_label: Some("24B".into()), file_type: Some(17), ..Default::default() };
        let id = identify(Some(&other), "sha256-abc", 14_000_000_000);
        assert_eq!((id.role, display(&id, 14_000_000_000).as_str()), (None, "Mistral Small 3.2 · Q5_K_M · 14.0 GB"));
    }

    #[test]
    fn quantizations_closest_to_the_download_first() {
        assert_eq!(quant_distance(Some("Q4_K_XL"), "Q4_K_XL"), 0);
        assert!(quant_distance(Some("Q4_K_M"), "Q4_K_XL") < quant_distance(Some("Q5_K_M"), "Q4_K_XL"));
        assert!(quant_distance(Some("Q5_K_M"), "Q4_K_M") < quant_distance(Some("Q8_0"), "Q4_K_M"));
        assert!(quant_distance(Some("Q8_0"), "Q4_K_M") < quant_distance(None, "Q4_K_M"));
        assert!(quant_distance(Some("Q4_K_M"), "Q4_K_M") < quant_distance(Some("IQ4_XS"), "Q4_K_M"));
    }

    #[test]
    fn split_and_tiny_files_are_skipped() {
        assert!(is_split("qwen3.8-27b-q8_0-00001-of-00002.gguf"));
        assert!(!is_split("qwen3.8-27b-q4_k_m.gguf"));
        assert!(!wanted_file("model.gguf", 1000));
        assert!(!wanted_file("model.bin", 10_000_000_000));
        assert!(wanted_file("Model.GGUF", 10_000_000_000));
    }

    #[test]
    fn parses_ollama_manifests() {
        let digest = "a".repeat(64);
        let manifest = format!(
            r#"{{"schemaVersion":2,"config":{{"mediaType":"application/vnd.docker.container.image.v1+json","digest":"sha256:{}"}},
            "layers":[{{"mediaType":"application/vnd.ollama.image.template","digest":"sha256:{}"}},
                      {{"mediaType":"application/vnd.ollama.image.model","digest":"sha256:{digest}","size":16400000000}}]}}"#,
            "b".repeat(64),
            "c".repeat(64)
        );
        assert_eq!(ollama_model_blob(&manifest), Some(format!("sha256-{digest}")));
        // A digest that could climb out of the blobs folder, or no model layer.
        assert_eq!(ollama_model_blob(r#"{"layers":[{"mediaType":"application/vnd.ollama.image.model","digest":"sha256:..\\..\\x"}]}"#), None);
        assert_eq!(ollama_model_blob(r#"{"layers":[]}"#), None);
        assert_eq!(ollama_model_blob("not json"), None);
        let root = Path::new(r"C:\Users\Pat\.ollama\models\manifests");
        assert_eq!(ollama_label(root, &root.join(r"registry.ollama.ai\library\qwen3.8\27b")).as_deref(), Some("qwen3.8:27b"));
        assert_eq!(
            ollama_label(root, &root.join(r"hf.co\unsloth\Qwen3.8-27B-GGUF\Q4_K_M")).as_deref(),
            Some("unsloth/Qwen3.8-27B-GGUF:Q4_K_M")
        );
    }

    #[test]
    fn resolves_hugging_face_snapshot_links_inside_the_repo_only() {
        let repo = Path::new(r"C:\Users\Pat\.cache\huggingface\hub\models--unsloth--Qwen3.8-27B-GGUF");
        let link = repo.join(r"snapshots\0123abc\Qwen3.8-27B-UD-Q4_K_XL.gguf");
        let hash = "3f227079003add2511437e5b1e94812e363385225bf6a9b47b0054a72bc8b01e";
        assert_eq!(hf_blob_for(&link, Path::new(&format!(r"..\..\blobs\{hash}"))), Some(repo.join("blobs").join(hash)));
        // Files in a subfolder of the snapshot.
        let nested = repo.join(r"snapshots\0123abc\UD-Q4_K_XL\x.gguf");
        assert_eq!(hf_blob_for(&nested, Path::new(&format!(r"..\..\..\blobs\{hash}"))), Some(repo.join("blobs").join(hash)));
        // Absolute targets inside the repo are fine; anything else isn't.
        assert!(hf_blob_for(&link, &repo.join("blobs").join(hash)).is_some());
        assert_eq!(hf_blob_for(&link, Path::new(r"..\..\..\models--other--repo\blobs\abc")), None);
        assert_eq!(hf_blob_for(&link, Path::new(r"C:\Windows\System32\evil")), None);
        assert_eq!(hf_blob_for(&link, Path::new(r"..\..\blobs\..\..\x")), None);
        assert_eq!(hf_blob_for(&link, Path::new(r"..\..\blobs\sub\abc")), None);
        // Not in a snapshot at all.
        assert_eq!(hf_blob_for(Path::new(r"C:\models\x.gguf"), Path::new(r"..\blobs\abc")), None);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("murmur-local-models-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A sparse-ish file: a real GGUF header, then zeros up to `size`.
    fn write_model(path: &Path, header: &[u8], size: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut f = File::create(path).unwrap();
        std::io::Write::write_all(&mut f, header).unwrap();
        f.set_len(size).unwrap();
    }

    #[test]
    fn checks_a_picked_file() {
        let dir = temp_dir("check");
        let notes = dir.join("Qwen3.8-27B-UD-Q4_K_XL.gguf");
        write_model(&notes, &qwen(), MIN_SIZE + 1);
        let ok = check("notes-model", &notes, |_| false).unwrap();
        assert!(ok.exact && ok.warning.is_none(), "{ok:?}");
        assert_eq!(ok.counts_as, "qwen3.8-27b");
        // The same file for translation works, with a warning.
        let other = check("translator-model", &notes, |_| false).unwrap();
        assert!(!other.exact);
        let warning = other.warning.unwrap();
        assert!(warning.contains("TranslateGemma 4B") && warning.contains("meeting notes"), "{warning}");
        // Not GGUF, too small, missing, on a network drive, unknown role.
        let fake = dir.join("fake.gguf");
        write_model(&fake, b"PK\x03\x04", MIN_SIZE + 1);
        assert!(check("notes-model", &fake, |_| false).unwrap_err().to_string().contains("not a GGUF"));
        let small = dir.join("small.gguf");
        write_model(&small, &qwen(), 1000);
        assert!(check("notes-model", &small, |_| false).unwrap_err().to_string().contains("too small"));
        assert!(check("notes-model", &dir.join("gone.gguf"), |_| false).is_err());
        assert!(check("notes-model", &notes, |_| true).unwrap_err().to_string().contains("network drive"));
        assert!(check("speech-model", &notes, |_| false).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_models_in_plain_and_cache_layouts() {
        let dir = temp_dir("find");
        // Hugging Face on Windows without symlinks keeps plain copies in the snapshot.
        let hf = dir.join(r"hub\models--unsloth--Qwen3.8-27B-GGUF\snapshots\abc");
        write_model(&hf.join("Qwen3.8-27B-Q8_0.gguf"), &qwen(), MIN_SIZE + 2);
        write_model(&hf.join("Qwen3.8-27B-UD-Q4_K_XL.gguf"), &qwen(), MIN_SIZE + 1);
        write_model(&hf.join("mmproj-F16.gguf"), &qwen(), MIN_SIZE + 1);
        let mut budget = Budget { deadline: Instant::now() + Duration::from_secs(5), entries: 1000 };
        let place = Place { source: "Hugging Face", dir: dir.join("hub"), layout: Layout::HfHub };
        let mut labels: Vec<String> = hits(&place, &mut budget).into_iter().map(|h| h.label).collect();
        labels.sort();
        assert_eq!(labels, ["unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-Q8_0.gguf", "unsloth/Qwen3.8-27B-GGUF/Qwen3.8-27B-UD-Q4_K_XL.gguf"]);
        // Ollama: a manifest naming a blob.
        let ollama = dir.join("ollama");
        let digest = "d".repeat(64);
        let manifest = ollama.join(r"manifests\registry.ollama.ai\library\qwen3.8\27b");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::write(&manifest, format!(r#"{{"layers":[{{"mediaType":"application/vnd.ollama.image.model","digest":"sha256:{digest}"}}]}}"#)).unwrap();
        write_model(&ollama.join(format!(r"blobs\sha256-{digest}")), &qwen(), MIN_SIZE + 3);
        let place = Place { source: "Ollama", dir: ollama.clone(), layout: Layout::Ollama };
        let found = hits(&place, &mut budget);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].label, "qwen3.8:27b");
        assert!(found[0].path.ends_with(format!("sha256-{digest}")));
        let _ = fs::remove_dir_all(&dir);
    }

    /// Prints what this PC has: `cargo test --lib finds_models_on_this_pc -- --ignored --nocapture`.
    /// `MURMUR_MODEL_DIR` names one more folder whose GGUF files are identified (not scanned for).
    #[test]
    #[ignore]
    fn finds_models_on_this_pc() {
        let started = Instant::now();
        let found = find(Some(crate::components::default_dir().join("models")), crate::components::on_network_drive);
        println!("scan took {:?}, {} candidates", started.elapsed(), found.len());
        for c in &found {
            println!("{:<17} {:<16} {}  {}", c.role, c.source, c.display, c.path);
        }
        let Some(extra) = env_path("MURMUR_MODEL_DIR") else { return };
        for entry in fs::read_dir(extra).unwrap().flatten() {
            let path = entry.path();
            if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("gguf")) {
                continue;
            }
            let info = read_gguf(&path);
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let id = identify(info.as_ref().ok(), &entry.file_name().to_string_lossy(), size);
            println!("{:?} → {:?} {}  {:?}", path.file_name().unwrap(), id.role, display(&id, size), info);
        }
    }
}
