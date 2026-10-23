//! Transcribes an audio or video file into a meeting. The file is decoded to
//! 16 kHz mono (by ffmpeg, or directly for plain WAV) into the meeting's
//! them.wav, cut at pauses (Silero VAD), and each piece is transcribed by the
//! whisper server with the same cleaning as a live meeting. Then come the same
//! speaker pass, translation and notes as a recorded meeting.
//!
//! A link (link.rs) is downloaded first, into the meeting's folder, and then
//! goes the same way; the download is deleted once it's decoded.
//!
//! Only one file at a time, and never while a meeting is being recorded: both
//! use the speech engine and the GPU. Progress goes out as `notes-progress`
//! (stages "downloading" for a link, "decoding" and "transcribing", then the
//! usual ones) and the job's state as `import-status`.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::meeting::{self, Deps, NotesProgress};
use crate::settings::Settings;
use crate::store::MeetingLine;
use crate::{audio, diarize, link, vad, whisper};

const SR: u64 = audio::TARGET_RATE as u64;

pub const AUDIO_EXTENSIONS: &[&str] = &["wav", "mp3", "m4a", "aac", "flac", "ogg", "opus", "wma"];
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv"];

/// The start of the error when a file needs the decoder and it isn't
/// installed; the UI then offers to download it (the user starts that).
pub const DECODER_MISSING: &str = "This file needs the video & audio decoder";

/// Progress events at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);
/// Whisper failing this many pieces in a row means the engine is gone.
const MAX_FAILURES: usize = 3;
/// Latest lines shown while transcribing.
const PREVIEW_LINES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// Read directly; ffmpeg only if it's a kind of WAV that can't be.
    Wav,
    Audio,
    Video,
}

/// What kind of file this is, from its extension; None if it isn't one Murmur takes.
pub fn classify(path: &Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext == "wav" {
        Some(MediaKind::Wav)
    } else if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Audio)
    } else if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

/// Checks that `path` is a file Murmur can take: a full path to an ordinary
/// file (not a folder or a device) with a known extension.
pub fn check_file(path: &Path) -> Result<MediaKind> {
    if !path.is_absolute() {
        bail!("Choose a file on this PC");
    }
    let text = path.to_string_lossy();
    if text.starts_with(r"\\.\") || text.to_ascii_uppercase().starts_with(r"\\?\GLOBALROOT") {
        bail!("That isn't a file Murmur can open");
    }
    let kind = classify(path).ok_or_else(|| {
        anyhow!(
            "Murmur can transcribe audio ({}) and video ({}) files",
            AUDIO_EXTENSIONS.join(", "),
            VIDEO_EXTENSIONS.join(", ")
        )
    })?;
    let meta = std::fs::metadata(path).with_context(|| format!("Can't open {}", path.display()))?;
    if !meta.is_file() {
        bail!("{} isn't a file", path.display());
    }
    if meta.len() == 0 {
        bail!("{} is empty", path.display());
    }
    Ok(kind)
}

/// ffmpeg's arguments: the first sound track of `input` as 16 kHz mono
/// 16-bit PCM on stdout. The "file:" prefix makes ffmpeg read the path as a
/// plain file whatever it looks like, and the whitelist stops the file from
/// pulling in anything but local files (playlists, network streams).
pub fn ffmpeg_args(input: &Path) -> Vec<OsString> {
    let mut file = OsString::from("file:");
    file.push(input.as_os_str());
    let before = ["-hide_banner", "-nostdin", "-nostats", "-loglevel", "info", "-protocol_whitelist", "file", "-i"];
    let after = ["-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1"];
    before.iter().map(OsString::from).chain([file]).chain(after.iter().map(OsString::from)).collect()
}

/// The length ffmpeg reports for its input ("  Duration: 01:02:03.45, start: …"), in seconds.
pub fn parse_duration(line: &str) -> Option<f64> {
    let stamp = line.trim_start().strip_prefix("Duration:")?.split(',').next()?.trim();
    let mut parts = stamp.split(':');
    let (h, m, s) = (parts.next()?.parse::<f64>().ok()?, parts.next()?.parse::<f64>().ok()?, parts.next()?.parse::<f64>().ok()?);
    if parts.next().is_some() || h < 0.0 || m < 0.0 || s < 0.0 {
        return None;
    }
    Some(h * 3600.0 + m * 60.0 + s)
}

/// How far along, 0–1, from samples done out of an expected total; None
/// when the total isn't known.
pub fn fraction(done: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (done as f64 / total as f64).min(1.0) as f32)
}

/// Turns ffmpeg's ffmpeg error output into one plain sentence.
fn decoder_error(tail: &[String]) -> String {
    if tail.iter().any(|l| l.contains("matches no streams") || l.contains("for option 'map'")) {
        return "This file has no sound to transcribe".into();
    }
    let last = tail.iter().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().to_string());
    match last {
        Some(line) => format!("The decoder couldn't read this file: {line}"),
        None => "The decoder couldn't read this file".into(),
    }
}

/// 16-bit little-endian bytes into samples, carrying an odd byte over to
/// the next read.
fn pcm16(bytes: &[u8], carry: &mut Option<u8>, out: &mut Vec<i16>) {
    out.clear();
    let mut rest = bytes;
    if let Some(low) = carry.take() {
        let Some((&high, tail)) = rest.split_first() else {
            *carry = Some(low);
            return;
        };
        out.push(i16::from_le_bytes([low, high]));
        rest = tail;
    }
    let pairs = rest.chunks_exact(2);
    *carry = pairs.remainder().first().copied();
    out.extend(pairs.map(|p| i16::from_le_bytes([p[0], p[1]])));
}

/// Deletes a link's download from a meeting folder and, with `all`, the
/// meeting's recordings and the folder itself.
fn remove_files(dir: &Path, all: bool) {
    let download = dir.join(link::DOWNLOAD_FOLDER);
    if download.is_dir() {
        if let Err(e) = std::fs::remove_dir_all(&download) {
            eprintln!("couldn't delete {}: {e}", download.display());
        }
    }
    if all {
        meeting::delete_recordings(dir);
    }
}

/// The ffmpeg to use, if one is set up and allowed to run.
pub fn ffmpeg_exe(settings: &Settings) -> Result<Option<PathBuf>> {
    let path = settings.ffmpeg_path.trim();
    if path.is_empty() || !Path::new(path).is_file() {
        return Ok(None);
    }
    crate::components::may_run(path)?;
    Ok(Some(PathBuf::from(path)))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportStatus {
    /// "idle" or "running".
    pub state: &'static str,
    pub meeting_id: Option<i64>,
    pub title: Option<String>,
    pub error: Option<String>,
    /// The web page, when it's a link rather than a file.
    pub source_url: Option<String>,
    /// How notes will be written: "local", "cloud" or "none" (see `meeting::notes_plan`).
    pub notes: &'static str,
}

impl ImportStatus {
    fn idle(meeting_id: Option<i64>, title: Option<String>, error: Option<String>, source_url: Option<String>) -> Self {
        Self { state: "idle", meeting_id, title, error, source_url, notes: "none" }
    }
}

const IDLE: u8 = 0;
const DOWNLOADING: u8 = 1;
const DECODING: u8 = 2;
const TRANSCRIBING: u8 = 3;
const SPEAKERS: u8 = 4;
const NOTES: u8 = 5;

/// What a job does once its meeting exists: (importer, deps, meeting id,
/// meeting folder) → Ok(false) if the meeting was discarded.
type Job = Box<dyn FnOnce(&Importer, &Deps, i64, &Path) -> Result<bool> + Send>;

pub struct Importer {
    status: Mutex<ImportStatus>,
    /// Shared with `Meetings`: set while a file is being transcribed.
    busy: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    stage: AtomicU8,
    /// The running ffmpeg, so a cancel can stop it mid-file.
    decoder: Mutex<Option<Child>>,
    /// The running yt-dlp (with what it started), for a link.
    downloader: Mutex<Option<crate::child::Tree>>,
}

impl Importer {
    pub fn new(busy: Arc<AtomicBool>) -> Self {
        Self {
            status: Mutex::new(ImportStatus::idle(None, None, None, None)),
            busy,
            cancelled: Arc::new(AtomicBool::new(false)),
            stage: AtomicU8::new(IDLE),
            decoder: Mutex::new(None),
            downloader: Mutex::new(None),
        }
    }

    pub fn status(&self) -> ImportStatus {
        self.status.lock().clone()
    }

    /// The meeting a file is being transcribed into, which mustn't be deleted yet.
    pub fn meeting_id(&self) -> Option<i64> {
        let status = self.status.lock();
        (status.state == "running").then_some(status.meeting_id).flatten()
    }

    fn set_status(&self, app: &AppHandle, status: ImportStatus) {
        *self.status.lock() = status.clone();
        // Emitted after the lock is released (docs/ARCHITECTURE.md, lesson 3).
        let _ = app.emit("import-status", status);
    }

    /// Stops the job. Before the transcript is complete the meeting is
    /// removed again; after it, the transcript stays and only the speaker
    /// pass or notes are skipped.
    pub fn cancel(&self, deps: &Deps) {
        if !self.busy.load(Ordering::SeqCst) || self.status.lock().state != "running" {
            return;
        }
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(child) = self.decoder.lock().as_mut() {
            let _ = child.kill();
        }
        if let Some(tree) = self.downloader.lock().as_mut() {
            tree.kill();
        }
        // Unloading the local notes model aborts a generation in progress.
        if self.stage.load(Ordering::SeqCst) == NOTES {
            deps.notes_llm.stop();
        }
    }

    /// Checks the file and starts transcribing it in the background.
    pub fn start(self: &Arc<Self>, deps: &Deps, path: &str) -> Result<ImportStatus> {
        let path = PathBuf::from(path.trim());
        let kind = check_file(&path)?;
        let settings = deps.settings.lock().clone();
        let ffmpeg = ffmpeg_exe(&settings)?;
        if ffmpeg.is_none() && kind != MediaKind::Wav {
            bail!("{DECODER_MISSING}. Download it in Settings → Components, or here.");
        }
        let title = path
            .file_stem()
            .map(|s| s.to_string_lossy().trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Transcribed file".into());
        let job: Job = Box::new(move |this, deps, id, dir| this.run(deps, id, &path, kind, ffmpeg.as_deref(), dir));
        self.launch(deps, &settings, title, None, job)
    }

    /// Checks the link and starts downloading and transcribing it in the background.
    pub fn start_link(self: &Arc<Self>, deps: &Deps, url: &str) -> Result<ImportStatus> {
        let url = link::check_url(url)?;
        let settings = deps.settings.lock().clone();
        let (ytdlp, ffmpeg) = (link::ytdlp_exe(&settings)?, ffmpeg_exe(&settings)?);
        // Nearly everything a site offers is compressed, so the decoder is needed too.
        let (Some(ytdlp), Some(ffmpeg)) = (ytdlp, ffmpeg) else {
            bail!("{}. Download it in Settings → Components, or here.", link::LINK_TOOLS_MISSING);
        };
        // Until yt-dlp reports the real title.
        let (title, address) = (format!("Video from {}", link::site(&url)), url.to_string());
        let job: Job = Box::new(move |this, deps, id, dir| this.run_link(deps, id, &url, &ytdlp, &ffmpeg, dir));
        self.launch(deps, &settings, title, Some(address), job)
    }

    /// Creates the meeting and its folder, then runs `job` on a background thread.
    fn launch(self: &Arc<Self>, deps: &Deps, settings: &Settings, title: String, source_url: Option<String>, job: Job) -> Result<ImportStatus> {
        if !deps.whisper.is_running() {
            bail!("The speech engine is still starting");
        }
        let vad_model = Path::new(&settings.sherpa_models).join(vad::MODEL_FILE);
        if !vad_model.is_file() {
            bail!("Transcribing a file needs the meeting models: download them in Settings → Components");
        }

        // Paired with `Meetings::start`, which sets its flag and then checks this one.
        if self.busy.swap(true, Ordering::SeqCst) {
            bail!("A file is already being transcribed");
        }
        if deps.recording.load(Ordering::SeqCst) {
            self.busy.store(false, Ordering::SeqCst);
            bail!("Stop the meeting that's being recorded first: both use the speech engine");
        }

        let created = (|| -> Result<(i64, PathBuf)> {
            let meeting = deps.store.create_meeting(&title, &settings.meeting_language, settings.meeting_translate)?;
            // Id plus time, like recorded meetings, so a fresh database never reuses a folder.
            let folder = format!("{}-{}", meeting.id, chrono::Local::now().format("%Y%m%d-%H%M%S"));
            let dir = meeting::audio_base(settings, &deps.data_dir).join(folder);
            let ready = crate::components::ensure_dir(&dir)
                .and_then(|_| deps.store.set_audio_dir(meeting.id, &dir.to_string_lossy()))
                .and_then(|_| source_url.as_deref().map_or(Ok(()), |url| deps.store.set_source_url(meeting.id, url)));
            if let Err(e) = ready {
                let _ = deps.store.delete_meeting(meeting.id);
                meeting::delete_recordings(&dir);
                bail!("Couldn't create the recordings folder: {e}");
            }
            Ok((meeting.id, dir))
        })();
        let (id, dir) = match created {
            Ok(made) => made,
            Err(e) => {
                self.busy.store(false, Ordering::SeqCst);
                return Err(e);
            }
        };

        self.cancelled.store(false, Ordering::SeqCst);
        let first = if source_url.is_some() { (DOWNLOADING, "downloading") } else { (DECODING, "decoding") };
        self.stage.store(first.0, Ordering::SeqCst);
        let notes = meeting::notes_plan(&deps.settings.lock().clone());
        let status = ImportStatus { state: "running", meeting_id: Some(id), title: Some(title), error: None, source_url, notes };
        self.set_status(&deps.app, status.clone());
        // A link's size isn't known until yt-dlp has read the page.
        let fraction = if first.0 == DOWNLOADING { None } else { Some(0.0) };
        NotesProgress { fraction, ..NotesProgress::new(id, first.1) }.send(&deps.app);

        let (this, deps) = (self.clone(), deps.clone());
        std::thread::Builder::new().name("import".into()).spawn(move || {
            let result = job(&this, &deps, id, &dir);
            let (kept, error) = match result {
                Ok(kept) => (kept, None),
                Err(e) => {
                    let removed = this.stage.load(Ordering::SeqCst) <= TRANSCRIBING;
                    if removed {
                        let _ = deps.store.delete_meeting(id);
                    }
                    remove_files(&dir, removed);
                    (!removed, Some(format!("{e:#}")))
                }
            };
            this.stage.store(IDLE, Ordering::SeqCst);
            this.busy.store(false, Ordering::SeqCst);
            // The title may have changed on the way (a link's page title).
            let (title, source_url) = {
                let s = this.status.lock();
                (s.title.clone(), s.source_url.clone())
            };
            this.set_status(&deps.app, ImportStatus::idle(kept.then_some(id), title, error, source_url));
        })?;
        Ok(status)
    }

    fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::SeqCst) {
            bail!("cancelled");
        }
        Ok(())
    }

    /// The whole job. Ok(false): cancelled before the transcript was done,
    /// so the meeting was removed. Errors before then remove it too (see `start`).
    fn run(&self, deps: &Deps, id: i64, path: &Path, kind: MediaKind, ffmpeg: Option<&Path>, dir: &Path) -> Result<bool> {
        let wav = dir.join("them.wav");
        let decoded = self.decode(deps, id, path, kind, ffmpeg, &wav);
        // A link's download isn't needed once its sound is in them.wav.
        remove_files(dir, false);
        let total = match decoded {
            Err(_) if self.cancelled.load(Ordering::SeqCst) => return self.discard(deps, id, dir),
            other => other?,
        };
        if total < SR / 2 {
            bail!("This file has no sound to transcribe");
        }
        deps.store.finish_meeting(id, (total * 1000 / SR) as i64)?;

        self.stage.store(TRANSCRIBING, Ordering::SeqCst);
        let settings = deps.settings.lock().clone();
        let (translate_tx, translator) = if settings.meeting_translate {
            meeting::warm_translator(deps, true);
            let (tx, rx) = channel();
            let deps = deps.clone();
            let handle = std::thread::Builder::new()
                .name("import-translate".into())
                .spawn(move || meeting::translate_loop(&deps, rx))?;
            (Some(tx), Some(handle))
        } else {
            (None, None)
        };
        let transcribed = self.transcribe(deps, id, &settings, &wav, total, translate_tx);
        // Lets the translator finish what's queued, then frees its VRAM
        // unless dictation translation uses it.
        if let Some(handle) = translator {
            let _ = handle.join();
            let s = deps.settings.lock().clone();
            if !(s.translate && s.local_translation()) && !deps.recording.load(Ordering::SeqCst) {
                deps.translator.stop();
            }
        }
        let lines = match transcribed {
            Err(_) if self.cancelled.load(Ordering::SeqCst) => return self.discard(deps, id, dir),
            other => other?,
        };

        self.stage.store(SPEAKERS, Ordering::SeqCst);
        if lines == 0 {
            bail!("No speech was found in this file");
        }
        if self.check().is_err() {
            return Ok(true);
        }
        if let Err(e) = meeting::relabel_speakers(deps, id) {
            eprintln!("speaker pass on an imported file failed: {e:#}");
        }
        crate::voices::relearn(deps, id);
        if self.check().is_err() {
            return Ok(true);
        }

        // No cloud key and no local notes model: there's no notes stage.
        if meeting::notes_plan(&deps.settings.lock().clone()) == "none" {
            return Ok(true);
        }
        // Notes never go to the cloud on their own: with local notes and the
        // model missing, this stops and the meeting page offers the choice.
        self.stage.store(NOTES, Ordering::SeqCst);
        let (done_tx, done_rx) = channel();
        {
            let (deps, cancelled) = (deps.clone(), self.cancelled.clone());
            std::thread::spawn(move || {
                let _ = done_tx.send(meeting::write_notes(&deps, id, &cancelled, false));
            });
        }
        let result = loop {
            if self.cancelled.load(Ordering::SeqCst) {
                return Ok(true);
            }
            match done_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(result) => break result,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break Err(anyhow!("notes stopped unexpectedly")),
            }
        };
        result.map(|_| true).map_err(|e| anyhow!("Notes weren't written: {e:#}"))
    }

    /// Cancelled before the transcript was complete: nothing worth keeping.
    fn discard(&self, deps: &Deps, id: i64, dir: &Path) -> Result<bool> {
        let _ = deps.store.delete_meeting(id);
        remove_files(dir, true);
        Ok(false)
    }

    // ---------- Links ----------

    /// Downloads the sound of `url` into the meeting's folder, names the
    /// meeting after the page, then carries on as for a file.
    fn run_link(&self, deps: &Deps, id: i64, url: &reqwest::Url, ytdlp: &Path, ffmpeg: &Path, dir: &Path) -> Result<bool> {
        let folder = dir.join(link::DOWNLOAD_FOLDER);
        crate::components::ensure_dir(&folder)?;
        let app = deps.app.clone();
        let mut last_sent = Instant::now() - PROGRESS_EVERY;
        let downloaded = link::download(
            ytdlp,
            url,
            &folder,
            Some(ffmpeg),
            &self.cancelled,
            &self.downloader,
            |info| self.name_after(deps, id, info),
            |fraction| {
                if last_sent.elapsed() >= PROGRESS_EVERY || fraction == Some(1.0) {
                    last_sent = Instant::now();
                    NotesProgress { fraction, ..NotesProgress::new(id, "downloading") }.send(&app);
                }
            },
        );
        let file = match downloaded {
            Err(_) if self.cancelled.load(Ordering::SeqCst) => return self.discard(deps, id, dir),
            other => other?.0,
        };
        self.stage.store(DECODING, Ordering::SeqCst);
        NotesProgress { fraction: Some(0.0), ..NotesProgress::new(id, "decoding") }.send(&deps.app);
        // ffmpeg reads whatever the site sent (webm, m4a, mp4, …).
        let kind = match classify(&file) {
            Some(MediaKind::Wav) | None => MediaKind::Video,
            Some(kind) => kind,
        };
        self.run(deps, id, &file, kind, Some(ffmpeg), dir)
    }

    /// Titles the meeting after the page and keeps its address.
    fn name_after(&self, deps: &Deps, id: i64, info: &link::Info) {
        let page = info.webpage_url.as_deref().and_then(|u| link::check_url(u).ok()).map(|u| u.to_string());
        if let Some(url) = &page {
            let _ = deps.store.set_source_url(id, url);
        }
        let title = info.clean_title();
        if let Some(title) = &title {
            let _ = deps.store.rename_meeting(id, title);
        }
        let mut status = self.status();
        status.title = title.or(status.title);
        status.source_url = page.or(status.source_url);
        self.set_status(&deps.app, status);
    }

    // ---------- Decoding ----------

    /// Writes the file's sound to `wav` as 16 kHz mono 16-bit and returns
    /// the number of samples.
    fn decode(&self, deps: &Deps, id: i64, path: &Path, kind: MediaKind, ffmpeg: Option<&Path>, wav: &Path) -> Result<u64> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: audio::TARGET_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let app = deps.app.clone();
        let mut out = Output {
            writer: hound::WavWriter::create(wav, spec).with_context(|| format!("writing {}", wav.display()))?,
            written: 0,
            expected: 0,
            last_sent: Instant::now(),
            report: Box::new(move |fraction| NotesProgress { fraction, ..NotesProgress::new(id, "decoding") }.send(&app)),
        };
        if kind == MediaKind::Wav {
            match hound::WavReader::open(path) {
                Ok(reader) => decode_wav(&self.cancelled, reader, &mut out)?,
                Err(e) => match ffmpeg {
                    // Compressed or unusual WAVs: let ffmpeg read them.
                    Some(exe) => self.decode_ffmpeg(exe, path, &mut out)?,
                    None => bail!("{DECODER_MISSING} to read this WAV file ({e})"),
                },
            }
        } else {
            let exe = ffmpeg.ok_or_else(|| anyhow!("{DECODER_MISSING}"))?;
            self.decode_ffmpeg(exe, path, &mut out)?;
        }
        let written = out.written;
        out.writer.finalize().context("finishing the audio file")?;
        Ok(written)
    }

    fn decode_ffmpeg(&self, exe: &Path, path: &Path, out: &mut Output) -> Result<()> {
        let mut child = crate::child::spawn_piped(exe, ffmpeg_args(path))?;
        let mut stdout = child.stdout.take().ok_or_else(|| anyhow!("the decoder gave no output"))?;
        let stderr = child.stderr.take().ok_or_else(|| anyhow!("the decoder gave no output"))?;
        *self.decoder.lock() = Some(child);

        // ffmpeg reports the length on stderr before decoding starts; the
        // last lines there explain a failure.
        let duration_ms = Arc::new(AtomicU64::new(0));
        let tail = Arc::new(Mutex::new(VecDeque::<String>::new()));
        let log = {
            let (duration_ms, tail) = (duration_ms.clone(), tail.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).split(b'\n').map_while(|l| l.ok()) {
                    let line = String::from_utf8_lossy(&line).trim_end().to_string();
                    if let Some(seconds) = parse_duration(&line) {
                        let _ = duration_ms.compare_exchange(0, (seconds * 1000.0) as u64, Ordering::SeqCst, Ordering::SeqCst);
                    }
                    let mut tail = tail.lock();
                    tail.push_back(line);
                    if tail.len() > 12 {
                        tail.pop_front();
                    }
                }
            })
        };

        let mut buf = vec![0u8; 1 << 16];
        let mut carry = None;
        let mut samples = Vec::with_capacity(buf.len() / 2);
        let read = (|| -> Result<()> {
            loop {
                self.check()?;
                let n = stdout.read(&mut buf).context("reading from the decoder")?;
                if n == 0 {
                    return Ok(());
                }
                if out.expected == 0 {
                    out.expected = duration_ms.load(Ordering::SeqCst) * SR / 1000;
                }
                pcm16(&buf[..n], &mut carry, &mut samples);
                out.write(samples.iter().copied())?;
            }
        })();
        let mut child = self.decoder.lock().take();
        if read.is_err() {
            if let Some(c) = child.as_mut() {
                let _ = c.kill();
            }
        }
        let status = child.as_mut().map(|c| c.wait());
        let _ = log.join();
        read?;
        self.check()?;
        match status {
            Some(Ok(s)) if s.success() => Ok(()),
            Some(Ok(_)) => bail!("{}", decoder_error(&tail.lock().iter().cloned().collect::<Vec<_>>())),
            Some(Err(e)) => Err(e).context("waiting for the decoder"),
            None => bail!("the decoder stopped unexpectedly"),
        }
    }

    // ---------- Transcription ----------

    /// Cuts the decoded audio at pauses and transcribes each piece into the
    /// meeting. Reads the file in one-second blocks, so long files never sit
    /// in memory. Returns the number of lines.
    fn transcribe(
        &self,
        deps: &Deps,
        id: i64,
        settings: &Settings,
        wav: &Path,
        total: u64,
        translate: Option<Sender<(i64, String, Option<String>)>>,
    ) -> Result<usize> {
        let models = PathBuf::from(&settings.sherpa_models);
        let mut vad = vad::Vad::new(&models.join(vad::MODEL_FILE))?;
        let speaker_models = diarize::SpeakerModels::in_dir(&models);
        let tracker = speaker_models
            .exist()
            .then(|| diarize::SpeakerTracker::new(&speaker_models).map_err(|e| eprintln!("speaker tracker unavailable: {e:#}")).ok())
            .flatten()
            .map(|mut t| {
                if settings.remember_voices {
                    t.remember(deps.store.voice_prints().unwrap_or_default());
                }
                t
            });
        let mut pieces = Pieces {
            deps,
            id,
            language: settings.meeting_language.clone(),
            translate,
            tracker,
            last_speaker: None,
            previous: String::new(),
            lines: 0,
            words: 0,
            recent: VecDeque::new(),
            failures: 0,
        };
        let mut progress = NotesProgress { fraction: Some(0.0), ..NotesProgress::new(id, "transcribing") };
        progress.send(&deps.app);
        let mut last_sent = Instant::now();

        let mut samples = hound::WavReader::open(wav)?.into_samples::<i16>();
        let mut block: Vec<f32> = Vec::with_capacity(SR as usize);
        let mut fed = 0u64;
        loop {
            self.check()?;
            block.clear();
            for s in samples.by_ref().take(SR as usize) {
                block.push(s.context("reading the decoded audio")? as f32 / 32768.0);
            }
            if block.is_empty() {
                vad.flush();
            } else {
                vad.accept(&block);
                fed += block.len() as u64;
            }
            while let Some(seg) = vad.pop() {
                self.check()?;
                pieces.transcribe(seg)?;
            }
            if block.is_empty() {
                break;
            }
            if last_sent.elapsed() >= PROGRESS_EVERY {
                last_sent = Instant::now();
                progress.fraction = fraction(fed, total);
                progress.words = pieces.words;
                progress.preview = (!pieces.recent.is_empty()).then(|| pieces.recent.iter().cloned().collect::<Vec<_>>().join("\n"));
                progress.send(&deps.app);
            }
        }
        progress.fraction = Some(1.0);
        progress.words = pieces.words;
        progress.send(&deps.app);
        Ok(pieces.lines)
    }
}

/// Reads a WAV file of any rate, channel count and sample format into `out`
/// as 16 kHz mono, a second at a time.
fn decode_wav<R: Read>(cancelled: &AtomicBool, reader: hound::WavReader<R>, out: &mut Output) -> Result<()> {
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    if spec.sample_rate == 0 {
        bail!("This WAV file has no sample rate");
    }
    out.expected = reader.duration() as u64 * SR / spec.sample_rate as u64;
    // Checked from the header, before anything is decoded.
    if out.expected > MAX_SAMPLES {
        return Err(too_long());
    }
    let samples: Box<dyn Iterator<Item = hound::Result<f32>>> = match spec.sample_format {
        hound::SampleFormat::Float => Box::new(reader.into_samples::<f32>()),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            Box::new(reader.into_samples::<i32>().map(move |s| s.map(|v| v as f32 * scale)))
        }
    };
    let mut resampler = audio::Resampler::new(spec.sample_rate);
    let mut block: Vec<f32> = Vec::with_capacity(SR as usize);
    let (mut frame_sum, mut in_frame) = (0.0f32, 0usize);
    for sample in samples {
        frame_sum += sample.context("reading the WAV file")?;
        in_frame += 1;
        if in_frame == channels {
            block.push(frame_sum / channels as f32);
            (frame_sum, in_frame) = (0.0, 0);
            if block.len() == SR as usize {
                if cancelled.load(Ordering::SeqCst) {
                    bail!("cancelled");
                }
                let pcm = resampler.process(&block);
                out.write(pcm.iter().map(|&s| to_i16(s)))?;
                block.clear();
            }
        }
    }
    let mut pcm = resampler.process(&block);
    if spec.sample_rate != audio::TARGET_RATE {
        pcm.extend(resampler.finish());
    }
    // The resampler's flush can run a little past the end.
    if out.expected > 0 {
        pcm.truncate(out.expected.saturating_sub(out.written) as usize);
    }
    out.write(pcm.iter().map(|&s| to_i16(s)))
}

fn to_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16
}

/// Longest recording transcribed from a file or link. The speaker pass reads
/// a whole recording into memory (4 bytes a sample), so this keeps it under
/// about 1 GB.
pub const MAX_SECONDS: u64 = 4 * 3600;
const MAX_SAMPLES: u64 = MAX_SECONDS * SR;

fn too_long() -> anyhow::Error {
    anyhow!("This recording is longer than {} hours, the most Murmur transcribes at once. Split it into parts first", MAX_SECONDS / 3600)
}

/// The meeting's them.wav being written, with decoding progress.
struct Output {
    writer: hound::WavWriter<std::io::BufWriter<std::fs::File>>,
    written: u64,
    /// Samples expected in all, when known.
    expected: u64,
    last_sent: Instant,
    /// Sends how far along decoding is.
    report: Box<dyn FnMut(Option<f32>) + Send>,
}

impl Output {
    fn write(&mut self, samples: impl Iterator<Item = i16>) -> Result<()> {
        if self.expected > MAX_SAMPLES {
            return Err(too_long());
        }
        for s in samples {
            if self.written >= MAX_SAMPLES {
                return Err(too_long());
            }
            self.writer.write_sample(s).context("writing the audio file (is the disk full?)")?;
            self.written += 1;
        }
        if self.last_sent.elapsed() >= PROGRESS_EVERY {
            self.last_sent = Instant::now();
            (self.report)(fraction(self.written, self.expected));
        }
        Ok(())
    }
}

/// Transcribes pieces one after another, like a meeting's "them" side.
struct Pieces<'a> {
    deps: &'a Deps,
    id: i64,
    language: String,
    translate: Option<Sender<(i64, String, Option<String>)>>,
    tracker: Option<diarize::SpeakerTracker>,
    last_speaker: Option<String>,
    /// The end of the previous line, as a hint for spelling.
    previous: String,
    lines: usize,
    words: usize,
    recent: VecDeque<String>,
    failures: usize,
}

impl Pieces<'_> {
    fn transcribe(&mut self, seg: vad::VadSegment) -> Result<()> {
        if seg.samples.len() < meeting::MIN_SEGMENT {
            return Ok(());
        }
        let heard_speaker = self.tracker.as_mut().and_then(|t| t.identify(&seg.samples));
        for r in self.tracker.as_mut().map(|t| t.take_recognised()).unwrap_or_default() {
            meeting::recognise_voice(self.deps, self.id, &r.voice, &r.name, r.score);
        }
        if heard_speaker.is_some() {
            self.last_speaker = heard_speaker.clone();
        }
        // Too short to judge: most likely whoever spoke last.
        let speaker = heard_speaker.or_else(|| self.last_speaker.clone());

        let (vocabulary, replacements) = {
            let s = self.deps.settings.lock();
            (s.meeting_prompt(), s.replacements.clone())
        };
        let previous = if seg.samples.len() >= meeting::HINT_MIN_SEGMENT { self.previous.as_str() } else { "" };
        let prompt = format!("{vocabulary} {previous}").trim().to_string();
        let heard = match meeting::hear(&self.deps, &self.language, &seg.samples, &prompt) {
            Ok(heard) => {
                self.failures = 0;
                heard
            }
            Err(e) => {
                self.failures += 1;
                if self.failures >= MAX_FAILURES {
                    bail!("The speech engine stopped responding: {e:#}");
                }
                eprintln!("transcribing a piece of an imported file: {e:#}");
                return Ok(());
            }
        };
        let text = crate::rules::replace(&whisper::strip_name_tags(&whisper::tidy(&heard.text)), &replacements);
        if text.is_empty() || heard.no_speech > meeting::MAX_NO_SPEECH {
            return Ok(());
        }
        let start_ms = (seg.start_sample as u64 * 1000 / SR) as i64;
        let end_ms = start_ms + (seg.samples.len() as u64 * 1000 / SR) as i64;
        let mut line = MeetingLine {
            id: 0,
            meeting_id: self.id,
            source: "them".into(),
            speaker: speaker.clone(),
            start_ms,
            end_ms,
            text,
            translation: None,
            language: heard.language,
            voice: speaker,
            manual: false,
        };
        self.deps.store.add_line(&mut line)?;
        self.previous = line.text.chars().rev().take(200).collect::<Vec<_>>().into_iter().rev().collect();
        self.lines += 1;
        self.words += line.text.split_whitespace().count();
        self.recent.push_back(line.text.clone());
        if self.recent.len() > PREVIEW_LINES {
            self.recent.pop_front();
        }
        if let (Some(tx), false) = (&self.translate, whisper::is_english(line.language.as_deref(), &line.text)) {
            let _ = tx.send((line.id, line.text.clone(), line.language.clone()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_files_by_extension() {
        assert_eq!(classify(Path::new(r"C:\a\talk.WAV")), Some(MediaKind::Wav));
        assert_eq!(classify(Path::new(r"C:\a\talk.mp3")), Some(MediaKind::Audio));
        assert_eq!(classify(Path::new(r"C:\a\talk.Opus")), Some(MediaKind::Audio));
        assert_eq!(classify(Path::new(r"C:\a\call.mkv")), Some(MediaKind::Video));
        assert_eq!(classify(Path::new(r"C:\a\call.m4v")), Some(MediaKind::Video));
        assert_eq!(classify(Path::new(r"C:\a\notes.txt")), None);
        assert_eq!(classify(Path::new(r"C:\a\noextension")), None);
        assert_eq!(classify(Path::new(r"C:\a\mp3")), None);
    }

    #[test]
    fn refuses_what_isnt_a_plain_file() {
        assert!(check_file(Path::new("relative.mp3")).is_err());
        assert!(check_file(Path::new(r"\\.\pipe\x.mp3")).is_err());
        assert!(check_file(Path::new(r"C:\Windows")).is_err());
        let dir = std::env::temp_dir().join(format!("murmur-import-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.mp4")).unwrap();
        assert!(check_file(&dir.join("folder.mp4")).is_err());
        std::fs::write(dir.join("empty.wav"), b"").unwrap();
        assert!(check_file(&dir.join("empty.wav")).is_err());
        std::fs::write(dir.join("talk.m4a"), b"x").unwrap();
        assert_eq!(check_file(&dir.join("talk.m4a")).unwrap(), MediaKind::Audio);
        std::fs::write(dir.join("talk.exe"), b"x").unwrap();
        assert!(check_file(&dir.join("talk.exe")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ffmpeg_reads_only_the_named_file() {
        let path = Path::new(r"C:\Users\Someone\My Videos\-i http:evil.mp4");
        let args = ffmpeg_args(path);
        let i = args.iter().position(|a| a == "-i").unwrap();
        // The path is one argument, marked as a plain file, after the whitelist.
        assert_eq!(args[i + 1], OsString::from(r"file:C:\Users\Someone\My Videos\-i http:evil.mp4"));
        let whitelist = args.iter().position(|a| a == "-protocol_whitelist").unwrap();
        assert!(whitelist < i && args[whitelist + 1] == "file");
        assert_eq!(args.last().unwrap(), "pipe:1");
        for pair in [["-ar", "16000"], ["-ac", "1"], ["-f", "s16le"], ["-map", "0:a:0"]] {
            assert!(args.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1]), "{pair:?}");
        }
        assert!(args.iter().any(|a| a == "-nostdin"));
    }

    #[test]
    fn reads_ffmpegs_duration() {
        assert_eq!(parse_duration("  Duration: 00:00:05.00, start: 0.000000, bitrate: 187 kb/s"), Some(5.0));
        assert_eq!(parse_duration("  Duration: 01:02:03.50, start: 0.000000"), Some(3723.5));
        assert_eq!(parse_duration("  Duration: N/A, start: 0.000000, bitrate: N/A"), None);
        assert_eq!(parse_duration("Stream #0:1: Audio: aac"), None);
    }

    #[test]
    fn progress_math() {
        assert_eq!(fraction(0, 0), None);
        assert_eq!(fraction(50, 100), Some(0.5));
        assert_eq!(fraction(150, 100), Some(1.0));
        // Two hours of 16 kHz audio doesn't overflow or lose the end.
        let total = 2 * 3600 * SR;
        assert_eq!(fraction(total, total), Some(1.0));
        assert!((fraction(total / 4, total).unwrap() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn pcm_bytes_split_anywhere() {
        let samples: Vec<i16> = vec![0, 1, -1, i16::MAX, i16::MIN, 1234];
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        for split in 0..=bytes.len() {
            let (mut carry, mut out, mut all) = (None, Vec::new(), Vec::new());
            for part in [&bytes[..split], &bytes[split..]] {
                pcm16(part, &mut carry, &mut out);
                all.extend_from_slice(&out);
            }
            assert_eq!(all, samples, "split at {split}");
            assert_eq!(carry, None);
        }
        let (mut carry, mut out) = (None, Vec::new());
        pcm16(&[7], &mut carry, &mut out);
        assert!(out.is_empty());
        pcm16(&[], &mut carry, &mut out);
        assert_eq!(carry, Some(7));
    }

    #[test]
    fn explains_decoder_failures() {
        let no_sound = vec!["Failed to set value '0:a:0' for option 'map': Invalid argument".to_string(), "Error opening output files".into()];
        assert_eq!(decoder_error(&no_sound), "This file has no sound to transcribe");
        let broken = vec!["something".to_string(), "moov atom not found".into(), String::new()];
        assert_eq!(decoder_error(&broken), "The decoder couldn't read this file: moov atom not found");
    }

    /// A 44.1 kHz stereo 24-bit WAV comes out as 16 kHz mono at the right
    /// length and loudness; an 8-bit and a float one too.
    #[test]
    fn reads_any_wav_as_16k_mono() {
        let dir = std::env::temp_dir().join(format!("murmur-wav-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cases = [
            (44_100, 2, 24, hound::SampleFormat::Int),
            (8_000, 1, 8, hound::SampleFormat::Int),
            (48_000, 2, 32, hound::SampleFormat::Float),
            (16_000, 1, 16, hound::SampleFormat::Int),
        ];
        for (rate, channels, bits, format) in cases {
            let input = dir.join(format!("in-{rate}-{bits}.wav"));
            let spec = hound::WavSpec { channels, sample_rate: rate, bits_per_sample: bits, sample_format: format };
            let mut w = hound::WavWriter::create(&input, spec).unwrap();
            let frames = rate as usize * 3 / 2;
            for i in 0..frames {
                let v = 0.5 * (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin();
                for _ in 0..channels {
                    match format {
                        hound::SampleFormat::Float => w.write_sample(v).unwrap(),
                        hound::SampleFormat::Int => w.write_sample((v * ((1i64 << (bits - 1)) - 1) as f32) as i32).unwrap(),
                    }
                }
            }
            w.finalize().unwrap();

            let output = dir.join(format!("out-{rate}-{bits}.wav"));
            let out_spec =
                hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
            let reports = Arc::new(AtomicU64::new(0));
            let mut out = Output {
                writer: hound::WavWriter::create(&output, out_spec).unwrap(),
                written: 0,
                expected: 0,
                last_sent: Instant::now() - PROGRESS_EVERY,
                report: {
                    let reports = reports.clone();
                    Box::new(move |_| {
                        reports.fetch_add(1, Ordering::SeqCst);
                    })
                },
            };
            decode_wav(&AtomicBool::new(false), hound::WavReader::open(&input).unwrap(), &mut out).unwrap();
            let written = out.written;
            out.writer.finalize().unwrap();
            assert!(written.abs_diff(24_000) <= 2, "{rate} Hz: {written} samples");
            assert!(reports.load(Ordering::SeqCst) > 0);
            let decoded: Vec<f32> = hound::WavReader::open(&output).unwrap().into_samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
            // A 0.5 sine has an RMS of about 0.354 (8-bit loses a little).
            let rms = audio::rms(&decoded[2000..22_000]);
            assert!((rms - 0.354).abs() < 0.02, "{rate} Hz {bits}-bit: rms {rms}");
        }
        let cancelled = AtomicBool::new(true);
        let input = dir.join("in-44100-24.wav");
        let mut out = Output {
            writer: hound::WavWriter::create(dir.join("x.wav"), hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int }).unwrap(),
            written: 0,
            expected: 0,
            last_sent: Instant::now(),
            report: Box::new(|_| {}),
        };
        assert!(decode_wav(&cancelled, hound::WavReader::open(&input).unwrap(), &mut out).is_err());
        drop(out);

        // Over four hours (by its header) is refused before decoding.
        let long = dir.join("long.wav");
        let slow = hound::WavSpec { channels: 1, sample_rate: 1, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&long, slow).unwrap();
        for _ in 0..(MAX_SECONDS + 1) {
            w.write_sample(0i16).unwrap();
        }
        w.finalize().unwrap();
        let mut out = Output {
            writer: hound::WavWriter::create(dir.join("y.wav"), hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int }).unwrap(),
            written: 0,
            expected: 0,
            last_sent: Instant::now(),
            report: Box::new(|_| {}),
        };
        let err = decode_wav(&AtomicBool::new(false), hound::WavReader::open(&long).unwrap(), &mut out).unwrap_err().to_string();
        assert!(err.contains("longer than 4 hours"), "{err}");
        assert_eq!(out.written, 0);
        drop(out);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Runs the real decoder on a file: `MURMUR_FFMPEG=…\ffmpeg.exe MURMUR_MEDIA=…\file.mp4
    /// cargo test --lib import::tests::decodes_a_real_file -- --ignored`.
    #[test]
    #[ignore]
    fn decodes_a_real_file() {
        let exe = PathBuf::from(std::env::var("MURMUR_FFMPEG").expect("MURMUR_FFMPEG"));
        let media = PathBuf::from(std::env::var("MURMUR_MEDIA").expect("MURMUR_MEDIA"));
        let mut child = crate::child::spawn_piped(&exe, ffmpeg_args(&media)).unwrap();
        let mut bytes = Vec::new();
        child.stdout.take().unwrap().read_to_end(&mut bytes).unwrap();
        let mut log = String::new();
        child.stderr.take().unwrap().read_to_string(&mut log).unwrap();
        assert!(child.wait().unwrap().success(), "{log}");
        let seconds = log.lines().find_map(parse_duration).expect("a duration");
        let decoded = bytes.len() as f64 / 2.0 / SR as f64;
        assert!((decoded - seconds).abs() < 0.5, "decoded {decoded} s of {seconds} s");
    }
}
