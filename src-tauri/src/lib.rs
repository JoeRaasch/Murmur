#[cfg(test)]
mod asr_bench;
mod app_audio;
mod audio;
mod calendar;
mod callwatch;
mod child;
mod chrome;
mod command;
mod components;
mod cloud;
mod diarize;
mod erase;
mod export;
mod foreground;
mod hardware;
mod hotkey;
mod import;
mod learn;
mod link;
mod library;
mod llm;
mod local_models;
mod meeting;
mod overlay;
mod parakeet;
mod paste;
mod playback;
mod polish;
mod rules;
mod secrets;
mod settings;
mod sounds;
mod report;
mod speedtest;
mod store;
mod vad;
mod voices;
mod whisper;

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Listener, Manager, RunEvent, State, WindowEvent};

use settings::Settings;

/// A press shorter than this locks hands-free mode instead of stopping.
const TAP_TO_LOCK: Duration = Duration::from_millis(300);
/// A dictation that turns into Command Mode (Alt joining Ctrl+Win) must do
/// so this soon after it started.
const COMMAND_SWITCH: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Listening(Instant),
    Locked,
    Processing,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PhaseEvent {
    phase: &'static str,
    message: Option<String>,
    words: Option<i64>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct EngineStatus {
    state: &'static str,
    message: Option<String>,
    /// Something the user can do about it, for a button: "download-cpu-engine".
    fix: Option<&'static str>,
}

/// The speech engine started, and how (for the status line).
struct Started {
    /// Shown under the status: a fallback that happened, or a warning.
    note: Option<String>,
}

/// Why the speech engine couldn't start, in plain words, and what would fix it.
struct StartError {
    message: String,
    fix: Option<&'static str>,
}

/// The speech engine was unloaded after sitting idle (Settings → Speech
/// engine, "Free graphics memory"), and loads again when something needs it.
static ASLEEP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Held while the engine is put to sleep or woken, so the two can't cross.
static WAKING: Mutex<()> = Mutex::new(());
/// What the engine ran with when it was unloaded: (engine, model, on the GPU).
static SLEPT_WITH: Mutex<Option<(String, String, bool)>> = Mutex::new(None);

/// Loads the speech engine again if it was unloaded while idle, and waits
/// until it's ready. Does nothing when it's running, or stopped for another reason.
fn wake_whisper(core: &Core) -> anyhow::Result<()> {
    let _one = WAKING.lock();
    if core.whisper.is_running() || !ASLEEP.load(std::sync::atomic::Ordering::SeqCst) {
        // About to be used: the idle watcher mustn't stop it in between.
        core.whisper.touch();
        return Ok(());
    }
    set_engine(&core.app, core, "starting", Some("Loading the speech model again".into()));
    let s = core.settings.lock().clone();
    match start_whisper(core, &s, &|_, _| {}) {
        Ok(started) => {
            set_engine(&core.app, core, "ready", started.note.or_else(|| components::engines_tamper_warning(&s)));
            Ok(())
        }
        Err(e) => {
            set_engine_with(&core.app, core, "error", Some(e.message.clone()), e.fix);
            anyhow::bail!(e.message)
        }
    }
}

/// Unloads the speech engine once it has gone unused for the minutes the
/// settings ask for (never during a dictation, meeting, import or download).
fn watch_speech_idle(core: Arc<Core>) {
    std::thread::Builder::new()
        .name("speech-idle".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(20));
            let minutes = core.settings.lock().speech_idle_minutes;
            if minutes == 0 || !core.whisper.is_running() || core.whisper.idle_for() < Duration::from_secs(60 * minutes as u64) {
                continue;
            }
            let _one = WAKING.lock();
            if erase_busy(&core).is_some() || !core.whisper.is_running() {
                continue;
            }
            *SLEPT_WITH.lock() = core.whisper.running_with();
            ASLEEP.store(true, std::sync::atomic::Ordering::SeqCst);
            core.whisper.stop();
            set_engine(
                &core.app,
                &core,
                "asleep",
                Some(format!(
                    "Unloaded after {} without use, to free graphics memory. It loads again when you dictate.",
                    if minutes == 1 { "a minute".to_string() } else { format!("{minutes} minutes") }
                )),
            );
        })
        .expect("spawn speech idle thread");
}

/// Starts whisper with the settings' engine. If that's the GPU build and it
/// won't start (old driver, not enough graphics memory), the processor build
/// takes over when it's installed; otherwise the error says how to get it.
fn start_whisper(core: &Core, s: &Settings, progress: &dyn Fn(f32, &'static str)) -> Result<Started, StartError> {
    let started = start_whisper_once(core, s, progress);
    // A failed start leaves it asleep, so the next dictation tries again.
    if started.is_ok() {
        ASLEEP.store(false, std::sync::atomic::Ordering::SeqCst);
    }
    started
}

fn start_whisper_once(core: &Core, s: &Settings, progress: &dyn Fn(f32, &'static str)) -> Result<Started, StartError> {
    let gpu = components::is_gpu_engine(&s.whisper_server);
    let first = core.whisper.start_on(&s.whisper_server, &s.model_path, gpu, progress);
    let Err(e) = first else { return Ok(Started { note: None }) };
    if !gpu {
        return Err(StartError { message: format!("The speech engine couldn't start: {e}"), fix: None });
    }
    eprintln!("GPU speech engine failed: {e:#}");
    let cpu = &s.whisper_server_cpu;
    if std::path::Path::new(cpu).is_file() {
        progress(0.0, "Your graphics card's engine didn't start, so using the processor");
        return match core.whisper.start_on(cpu, &s.model_path, false, progress) {
            Ok(()) => Ok(Started {
                note: Some(
                    "Running on the processor: the graphics card's engine didn't start. Updating the NVIDIA driver usually fixes this.".into(),
                ),
            }),
            Err(e2) => Err(StartError {
                message: format!("Neither speech engine could start. Graphics card: {e}. Processor: {e2}"),
                fix: None,
            }),
        };
    }
    Err(StartError {
        message: format!(
            "The speech engine for your NVIDIA graphics card didn't start ({e}). Updating the NVIDIA driver usually fixes this, or download the processor engine (9 MB) to dictate without the graphics card."
        ),
        fix: Some("download-cpu-engine"),
    })
}

struct Core {
    app: AppHandle,
    settings: Arc<Mutex<Settings>>,
    settings_path: PathBuf,
    data_dir: PathBuf,
    store: Arc<store::Store>,
    whisper: Arc<whisper::Whisper>,
    audio: audio::Recorder,
    phase: Mutex<Phase>,
    target_app: Mutex<String>,
    engine: Mutex<EngineStatus>,
    meetings: Arc<meeting::Meetings>,
    /// Transcribing an audio or video file into a meeting.
    importer: Arc<import::Importer>,
    calls: Mutex<Option<callwatch::CallWatch>>,
    translator: Arc<llm::LocalLlm>,
    notes_llm: Arc<llm::LocalLlm>,
    parakeet: Arc<Mutex<Option<(String, Arc<parakeet::Parakeet>)>>>,
    /// Command Mode's rewrite model (see command.rs).
    command_llm: Arc<llm::LocalLlm>,
    startup: Mutex<Startup>,
    components: std::sync::OnceLock<Arc<components::Components>>,
    /// Murmur's folders, for Start fresh (erase.rs).
    folders: erase::Folders,
}

/// What the splash screen shows while Murmur gets ready.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Startup {
    /// 0–100.
    progress: f32,
    step: String,
    done: bool,
    error: Option<String>,
    /// Required components are missing; the main window shows setup.
    needs_setup: bool,
    /// The splash has finished its exit animation.
    #[serde(skip)]
    splash_finished: bool,
    /// The main window has rendered and can be shown without a blank flash.
    #[serde(skip)]
    main_ready: bool,
}

impl Core {
    fn report(&self, progress: f32, step: &str) {
        let mut s = self.startup.lock();
        // Never move backwards; steps can overlap.
        s.progress = s.progress.max(progress.min(100.0));
        s.step = step.to_string();
        let _ = self.app.emit("startup", s.clone());
    }

    fn finish_startup(&self, error: Option<String>) {
        let mut s = self.startup.lock();
        s.done = true;
        if error.is_none() {
            s.progress = 100.0;
            s.step = "Ready".into();
        }
        s.error = error;
        let _ = self.app.emit("startup", s.clone());
    }

    /// Swaps the splash for the main window once both are ready for it.
    fn maybe_show_main(&self) {
        let ready = {
            let s = self.startup.lock();
            s.splash_finished && s.main_ready
        };
        if ready {
            show_main(&self.app);
            if let Some(splash) = self.app.get_webview_window("splash") {
                let _ = splash.close();
            }
        }
    }

    fn deps(&self) -> meeting::Deps {
        meeting::Deps {
            app: self.app.clone(),
            whisper: self.whisper.clone(),
            store: self.store.clone(),
            settings: self.settings.clone(),
            data_dir: self.data_dir.clone(),
            translator: self.translator.clone(),
            notes_llm: self.notes_llm.clone(),
            parakeet: self.parakeet.clone(),
            recording: self.meetings.recording_flag(),
        }
    }

    /// Call offers make no sense while Murmur is already recording a meeting.
    fn update_call_watch(&self) {
        if let Some(watch) = self.calls.lock().as_ref() {
            watch.set_enabled(self.settings.lock().call_detection && !self.meetings.is_recording());
        }
    }
}

fn emit_phase(app: &AppHandle, phase: &'static str, message: Option<String>, words: Option<i64>) {
    let _ = app.emit("phase", PhaseEvent { phase, message, words });
}

fn set_engine(app: &AppHandle, core: &Core, state: &'static str, message: Option<String>) {
    set_engine_with(app, core, state, message, None);
}

fn set_engine_with(app: &AppHandle, core: &Core, state: &'static str, message: Option<String>, fix: Option<&'static str>) {
    let status = EngineStatus { state, message, fix };
    *core.engine.lock() = status.clone();
    let _ = app.emit("engine", status);
}

fn start_engine(app: AppHandle, core: Arc<Core>) {
    std::thread::spawn(move || {
        set_engine(&app, &core, "starting", None);
        let s = core.settings.lock().clone();
        match start_whisper(&core, &s, &|_, _| {}) {
            Ok(started) => set_engine(&app, &core, "ready", started.note.or_else(|| components::engines_tamper_warning(&s))),
            Err(e) => set_engine_with(&app, &core, "error", Some(e.message), e.fix),
        }
    });
}

/// First launch of the engines, reporting each step to the splash screen.
fn start_up(app: AppHandle, core: Arc<Core>) {
    std::thread::spawn(move || {
        core.report(12.0, "Getting your microphone and shortcut ready");
        let s = core.settings.lock().clone();
        // A fresh install: nothing to start yet; the main window runs setup.
        if !components::speech_ready(&s) {
            core.startup.lock().needs_setup = true;
            core.report(60.0, "Preparing setup");
            core.finish_startup(None);
            return;
        }
        set_engine(&app, &core, "starting", None);
        // The speech model is most of the wait: 15–85%.
        let result = start_whisper(&core, &s, &|fraction, step| {
            core.report(15.0 + 70.0 * fraction, step);
        });
        let started = match result {
            Ok(started) => started,
            Err(e) => {
                set_engine_with(&app, &core, "error", Some(e.message.clone()), e.fix);
                core.finish_startup(Some(e.message));
                return;
            }
        };
        set_engine(&app, &core, "ready", started.note.or_else(|| components::engines_tamper_warning(&s)));
        if s.dictation_uses_parakeet() {
            core.report(86.0, "Loading the English speech model");
            if let Err(e) = meeting::load_parakeet(&core.parakeet, &s.parakeet_dir) {
                eprintln!("Parakeet didn't load at startup: {e:#}");
            }
        }
        // Only wait for the translator when dictation needs it right away.
        if s.translate && s.local_translation() {
            core.report(88.0, "Loading the translator");
            if let Err(e) = core.translator.ensure(&s.llama_server, &s.translation_model, meeting::TRANSLATOR_CONTEXT) {
                eprintln!("translator didn't load at startup: {e}");
            }
        }
        core.report(97.0, "Almost there");
        core.finish_startup(None);
    });
}

/// Loads Parakeet in the background, so the first English dictation with it
/// doesn't wait the second or two that takes.
fn warm_parakeet(core: &Arc<Core>) {
    let core = core.clone();
    std::thread::spawn(move || {
        let dir = core.settings.lock().parakeet_dir.clone();
        if parakeet::available(std::path::Path::new(&dir)) {
            let _ = meeting::load_parakeet(&core.parakeet, &dir);
        }
    });
}

fn start_listening(app: &AppHandle, core: &Arc<Core>) {
    // English dictation through Parakeet doesn't need whisper to be up.
    let parakeet_ready = {
        let s = core.settings.lock();
        s.dictation_uses_parakeet() && parakeet::available(std::path::Path::new(&s.parakeet_dir))
    };
    if !core.whisper.is_running() && !parakeet_ready && ASLEEP.load(std::sync::atomic::Ordering::SeqCst) {
        // Unloaded while idle: load it while the user talks.
        let core = core.clone();
        std::thread::spawn(move || {
            if let Err(e) = wake_whisper(&core) {
                eprintln!("speech engine didn't load again: {e:#}");
            }
        });
    } else if !core.whisper.is_running() && !parakeet_ready {
        let message = if components::speech_ready(&core.settings.lock()) {
            "Speech engine is still starting"
        } else {
            "Finish setup in Murmur to start dictating"
        };
        emit_phase(app, "error", Some(message.into()), None);
        return;
    }
    *core.target_app.lock() = foreground::active_app();
    match core.audio.start() {
        Ok(()) => {
            *core.phase.lock() = Phase::Listening(Instant::now());
            hotkey::set_recording(true);
            overlay::reposition(app);
            if core.settings.lock().sounds {
                sounds::start();
            }
            emit_phase(app, "listening", None, None);
            // Local polish: the model may have been unloaded while idle, so
            // load it while the user talks.
            command::warm(core);
            // Same for the translator (stopped after a meeting, or it failed
            // to load at startup).
            let s = core.settings.lock().clone();
            if s.translate && s.local_translation() && !core.translator.is_loaded(&s.translation_model) {
                meeting::warm_translator(&core.deps(), false);
            }
        }
        Err(e) => emit_phase(app, "error", Some(e.to_string()), None),
    }
}

fn cancel(app: &AppHandle, core: &Arc<Core>, message: Option<&str>) {
    core.audio.cancel();
    command::disarm();
    hotkey::set_recording(false);
    *core.phase.lock() = Phase::Idle;
    emit_phase(app, if message.is_some() { "cancelled" } else { "idle" }, message.map(String::from), None);
}

fn finish(app: &AppHandle, core: &Arc<Core>) {
    *core.phase.lock() = Phase::Processing;
    hotkey::set_recording(false);
    emit_phase(app, "processing", None, None);
    let app = app.clone();
    let core = core.clone();
    std::thread::spawn(move || {
        match process(&app, &core) {
            Ok(Some(entry)) => {
                let words = entry.words;
                let _ = app.emit("history-added", entry);
                emit_phase(&app, "done", None, Some(words));
            }
            Ok(None) => emit_phase(&app, "error", Some("Didn't catch that".into()), None),
            Err(e) => emit_phase(&app, "error", Some(e.to_string()), None),
        }
        *core.phase.lock() = Phase::Idle;
    });
}

fn process(app: &AppHandle, core: &Core) -> anyhow::Result<Option<store::Entry>> {
    let clip = core.audio.stop()?;
    // Chime only once the mic is closed, so it isn't part of the clip.
    if core.settings.lock().sounds {
        sounds::stop();
    }
    if clip.seconds() < 0.3 || !audio::has_speech(&clip) {
        return Ok(None);
    }
    let s = core.settings.lock().clone();
    let target = core.target_app.lock().clone();
    let started = Instant::now();

    let samples = audio::resample_to_16k(&clip.samples, clip.rate);
    let heard = hear_dictation(app, core, &s, &samples)?;
    let heard_text = whisper::tidy(&heard.text);
    // The fixed rules come first, so the models below see the user's spellings
    // and line breaks; snippets are expanded last, so no model rewrites them.
    let mut raw = rules::replace(&heard_text, &s.replacements);
    if s.spoken_commands {
        raw = rules::spoken_commands(&raw);
    }
    if raw.trim().is_empty() {
        return Ok(None);
    }

    let mut text = raw.clone();
    let mut polished = false;
    // The turbo whisper model can't translate, so translation goes through the
    // local translator or the cloud model.
    let to_english = s.translate && !heard.is_english();
    // Cloud polish translates and cleans up in one go; local polish cleans up
    // after the translator (and translates itself only if that failed).
    let cloud_polish = s.polish_enabled && !s.local_polish();
    let local_polish = s.polish_enabled && s.local_polish();
    if to_english && !cloud_polish && s.local_translation() {
        // Loading TranslateGemma takes a few seconds: say so in the pill
        // rather than wait silently.
        let loading = !core.translator.is_loaded(&s.translation_model);
        emit_phase(app, "polishing", loading.then(|| "Loading translator…".to_string()), None);
        let english = core
            .translator
            .ensure(&s.llama_server, &s.translation_model, meeting::TRANSLATOR_CONTEXT)
            .and_then(|_| {
                if loading {
                    emit_phase(app, "polishing", None, None);
                }
                core.translator.translate(&s.translation_model, &raw, heard.language.as_deref())
            });
        // If translation fails, type what was said rather than lose the dictation.
        match english {
            Ok(english) if !english.is_empty() => {
                text = english;
                polished = true;
            }
            Ok(_) => {}
            Err(e) => eprintln!("translation failed, pasting the original: {e}"),
        }
    } else if cloud_polish || to_english {
        emit_phase(app, "polishing", None, None);
        let options = polish::Options { clean_up: cloud_polish, to_english };
        match polish::polish(&s, &raw, &target, options) {
            Ok(t) if !t.is_empty() => {
                text = t;
                polished = true;
            }
            Ok(_) => {}
            Err(e) => eprintln!("polish failed, pasting raw text: {e}"),
        }
    }
    if local_polish {
        emit_phase(app, "polishing", None, None);
        let options = polish::Options { clean_up: true, to_english: to_english && !polished };
        match polish::polish_locally(core, &s, &text, &target, options) {
            Ok(t) if !t.is_empty() => {
                text = t;
                polished = true;
            }
            Ok(_) => {}
            Err(e) => eprintln!("local polish failed, pasting unpolished text: {e}"),
        }
    }
    // A model can bring back a misspelling the rules had fixed.
    let text = if polished { rules::replace_again(&text, &s.replacements) } else { text };
    // Only snippets the user actually said, judged on their own words.
    let text = rules::expand_snippets(&text, &raw, &s.snippets);
    // History's "Original" is this: the user's words with the fixed rules
    // applied, before any model rewrote them.
    let raw = rules::expand_snippets(&raw, &raw, &s.snippets);

    let typed = typed_form(&text, s.trailing_space);
    hotkey::wait_until_released(Duration::from_millis(800));
    paste::paste(&typed, s.restore_clipboard)?;
    if s.learn_corrections {
        learn::watch(app.clone(), core.settings.clone(), typed, &target);
    }

    let entry = core.store.insert(&store::NewEntry {
        text: &text,
        raw_text: &raw,
        app: &target,
        duration_ms: (clip.seconds() * 1000.0) as i64,
        latency_ms: started.elapsed().as_millis() as i64,
        polished,
    })?;
    Ok(Some(entry))
}

/// Transcribes a dictation with the engine chosen for it: Parakeet for
/// English when the user (or setup, on a PC without a fast graphics card)
/// picked it, whisper otherwise. If Parakeet fails, whisper takes over, and
/// the user is told once.
fn hear_dictation(app: &AppHandle, core: &Core, s: &Settings, samples: &[f32]) -> anyhow::Result<whisper::Heard> {
    if s.dictation_uses_parakeet() {
        match meeting::load_parakeet(&core.parakeet, &s.parakeet_dir) {
            Ok(model) => {
                let text = model.transcribe(samples);
                return Ok(whisper::Heard { text, language: Some("english".into()), no_speech: 0.0 });
            }
            Err(e) => {
                eprintln!("Parakeet dictation failed: {e:#}");
                static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                if wake_whisper(core).is_err() || !core.whisper.is_running() {
                    anyhow::bail!("The English speech model couldn't load. Reinstall it in Settings → Components, or switch dictation to Whisper");
                }
                // Once, on the speech engine's status line (Settings → Speech engine).
                if !TOLD.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    set_engine(
                        app,
                        core,
                        "ready",
                        Some("The English speech model (Parakeet) couldn't load, so Whisper is transcribing your dictation. Reinstall it in Settings → Components.".into()),
                    );
                }
            }
        }
    }
    wake_whisper(core)?;
    core.whisper.transcribe(audio::encode_wav(samples)?, &s.language, &s.vocabulary_prompt())
}

/// The text as pasted: with the trailing space, unless it ends a line anyway.
fn typed_form(text: &str, trailing_space: bool) -> String {
    let mut typed = text.to_string();
    if trailing_space && !typed.ends_with('\n') {
        typed.push(' ');
    }
    typed
}

/// Only dictations this recent can be pasted again, so an old (perhaps
/// private) one never turns up by accident.
const PASTE_LAST_WITHIN: chrono::TimeDelta = chrono::TimeDelta::minutes(10);

/// Pastes the most recent dictation again (the paste-last shortcut).
fn paste_last(app: &AppHandle, core: &Arc<Core>) {
    let (app, core) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        let Some(entry) = core.store.list(1).ok().and_then(|mut e| e.pop()) else {
            emit_phase(&app, "error", Some("Nothing dictated yet".into()), None);
            return;
        };
        let recent = chrono::DateTime::parse_from_rfc3339(&entry.created_at)
            .is_ok_and(|at| chrono::Local::now().signed_duration_since(at) <= PASTE_LAST_WITHIN);
        if !recent {
            emit_phase(&app, "error", Some("Nothing dictated in the last 10 minutes".into()), None);
            return;
        }
        let s = core.settings.lock().clone();
        // Let go of the shortcut first, or Ctrl+V turns into Shift+Alt+Ctrl+V.
        if !hotkey::wait_until_released(Duration::from_millis(1500)) {
            emit_phase(&app, "error", Some("Let go of the keys to paste".into()), None);
            return;
        }
        overlay::reposition(&app);
        match paste::paste(&typed_form(&entry.text, s.trailing_space), s.restore_clipboard) {
            Ok(()) => emit_phase(&app, "done", None, Some(entry.words)),
            Err(e) => emit_phase(&app, "error", Some(e.to_string()), None),
        }
    });
}

fn controller(app: AppHandle, core: Arc<Core>, rx: Receiver<hotkey::Event>) {
    use hotkey::Event;
    for event in rx {
        let phase = *core.phase.lock();
        match (event, phase) {
            (Event::Down, Phase::Idle) => start_listening(&app, &core),
            (Event::Down, Phase::Locked) => finish(&app, &core),
            // Command Mode: from idle, or switching a dictation that just
            // started (its shortcut is part of this one) into a command.
            (Event::CommandDown, Phase::Idle) => {
                start_listening(&app, &core);
                if matches!(*core.phase.lock(), Phase::Listening(_)) {
                    command::arm(&app, &core);
                }
            }
            (Event::CommandDown, Phase::Listening(since)) => {
                if since.elapsed() < COMMAND_SWITCH {
                    command::arm(&app, &core);
                } else {
                    // Well into a dictation: an extra key cancels, as before.
                    cancel(&app, &core, None);
                }
            }
            // Whichever of the two shortcuts is let go first ends a command.
            (Event::Up | Event::CommandUp, Phase::Listening(since)) if command::armed() => {
                if since.elapsed() < TAP_TO_LOCK {
                    cancel(&app, &core, Some("Hold the keys while you speak"));
                } else {
                    command::finish(&app, &core);
                }
            }
            (Event::Up, Phase::Listening(since)) => {
                if since.elapsed() < TAP_TO_LOCK {
                    *core.phase.lock() = Phase::Locked;
                    emit_phase(&app, "locked", None, None);
                } else {
                    finish(&app, &core);
                }
            }
            (Event::Cancel, Phase::Listening(_) | Phase::Locked) => cancel(&app, &core, Some("Cancelled")),
            (Event::OtherKey, Phase::Listening(_)) => cancel(&app, &core, None),
            (Event::PasteLast, Phase::Idle) => paste_last(&app, &core),
            _ => {}
        }
    }
}

/// Streams the mic level to the pill at ~30 fps while recording.
fn level_pump(app: AppHandle, core: Arc<Core>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(33));
        if matches!(*core.phase.lock(), Phase::Listening(_) | Phase::Locked) {
            let _ = app.emit_to("overlay", "level", core.audio.level());
        }
    });
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        // Show first: a window's first show can inherit "minimized" from the launcher.
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[tauri::command]
fn get_settings(core: State<Arc<Core>>) -> Settings {
    core.settings.lock().clone()
}

/// An engine path set from the UI: empty, or `expected` (any case) that
/// `components::may_run` accepts.
fn check_engine_path(path: &str, expected: &str) -> Result<(), String> {
    if path.trim().is_empty() {
        return Ok(());
    }
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if !name.eq_ignore_ascii_case(expected) {
        return Err(format!("Pick {expected} here (that file is {})", if name.is_empty() { path } else { &name }));
    }
    components::may_run(path).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_settings(app: AppHandle, core: State<Arc<Core>>, settings: serde_json::Value) -> Result<(), String> {
    let settings = {
        let current = core.settings.lock().clone();
        let mut next = current.merged(settings);
        // Set through their own commands, never from a (possibly stale) UI copy.
        next.onboarded = current.onboarded;
        next.components_dir = current.components_dir.clone();
        next.model_checks = current.model_checks.clone();
        // A path that doesn't point at a file mustn't replace one that does
        // (e.g. a UI copy from before a component finished installing).
        let keep = |new: &mut String, old: &String, is_dir: bool| {
            let ok = |p: &str| if is_dir { std::path::Path::new(p).is_dir() } else { std::path::Path::new(p).is_file() };
            if !ok(new) && ok(old) {
                *new = old.clone();
            }
        };
        keep(&mut next.whisper_server, &current.whisper_server, false);
        keep(&mut next.whisper_server_cpu, &current.whisper_server_cpu, false);
        // Set through set_component_variant, which checks the choice.
        next.speech_model = current.speech_model.clone();
        next.command_model_size = current.command_model_size.clone();
        next.speed_test = current.speed_test.clone();
        keep(&mut next.model_path, &current.model_path, false);
        keep(&mut next.sherpa_models, &current.sherpa_models, true);
        keep(&mut next.llama_server, &current.llama_server, false);
        keep(&mut next.translation_model, &current.translation_model, false);
        keep(&mut next.notes_model, &current.notes_model, false);
        keep(&mut next.command_model, &current.command_model, false);
        keep(&mut next.ffmpeg_path, &current.ffmpeg_path, false);
        keep(&mut next.link_reader_path, &current.link_reader_path, false);
        // A changed engine path must name the right program and be allowed
        // to run (not on a network drive, not through a link).
        for (new, old, name) in [
            (&next.whisper_server, &current.whisper_server, "whisper-server.exe"),
            (&next.whisper_server_cpu, &current.whisper_server_cpu, "whisper-server.exe"),
            (&next.llama_server, &current.llama_server, "llama-server.exe"),
            (&next.ffmpeg_path, &current.ffmpeg_path, "ffmpeg.exe"),
            (&next.link_reader_path, &current.link_reader_path, "yt-dlp.exe"),
        ] {
            if new != old {
                check_engine_path(new, name)?;
            }
        }
        // Pressing one shortcut mustn't also complete the other; dictation wins.
        if hotkey::shortcuts_clash(&next.paste_last_hotkey, &next.hotkey) {
            next.paste_last_hotkey.clear();
        }
        next.limit();
        next
    };
    let restart_engine = {
        let current = core.settings.lock();
        current.whisper_server != settings.whisper_server || current.model_path != settings.model_path
    };
    hotkey::set_hotkey(&settings.hotkey);
    hotkey::set_paste_last(&settings.paste_last_hotkey);
    settings.save(&core.settings_path).map_err(|e| e.to_string())?;
    let wants_translator = settings.translate && settings.local_translation();
    let wants_parakeet = settings.dictation_uses_parakeet();
    *core.settings.lock() = settings;
    if wants_parakeet {
        warm_parakeet(core.inner());
    }
    core.update_call_watch();
    command::apply_settings(core.inner());
    // Keep the translator loaded only while something can use it.
    if wants_translator {
        meeting::warm_translator(&core.deps(), false);
    } else if !core.meetings.is_recording() {
        let translator = core.translator.clone();
        std::thread::spawn(move || translator.stop());
    }
    if restart_engine {
        start_engine(app, core.inner().clone());
    }
    Ok(())
}

/// Async so waiting on slow audio devices never blocks the UI thread.
#[tauri::command]
async fn start_meeting(
    core: State<'_, Arc<Core>>,
    title: Option<String>,
    fallback_title: Option<String>,
    them_source: Option<String>,
) -> Result<meeting::MeetingStatus, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        wake_whisper(&core).map_err(|e| e.to_string())?;
        let status = core.meetings.start(&core.deps(), title, fallback_title, them_source).map_err(|e| e.to_string())?;
        core.update_call_watch();
        Ok(status)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The Apps playing sound right now, for the "Listen to" picker. Empty on a
/// Windows too old to record one App. Async: it reads the audio sessions.
#[tauri::command]
async fn list_audio_apps() -> Result<app_audio::AppList, String> {
    tauri::async_runtime::spawn_blocking(|| app_audio::list().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn stop_meeting(core: State<Arc<Core>>) -> Result<meeting::MeetingStatus, String> {
    core.meetings.stop(&core.deps()).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_meeting_status(core: State<Arc<Core>>) -> meeting::MeetingStatus {
    core.meetings.status()
}

#[tauri::command]
fn list_meetings(core: State<Arc<Core>>) -> Result<Vec<store::MeetingSummary>, String> {
    core.store.list_meetings().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_meeting(core: State<Arc<Core>>, id: i64) -> Result<store::MeetingDetail, String> {
    core.store.meeting(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_meeting(core: State<Arc<Core>>, id: i64) -> Result<(), String> {
    if core.meetings.status().meeting_id == Some(id) {
        return Err("Stop the meeting before deleting it".into());
    }
    if core.meetings.is_finishing(id) {
        return Err("This meeting is still being wrapped up. Try again in a moment".into());
    }
    if core.importer.meeting_id() == Some(id) {
        return Err("This file is still being transcribed. Cancel it first".into());
    }
    // Look the folder up before the row (which records it) is gone, and only
    // touch the disk if the meeting actually existed.
    let settings = core.settings.lock().clone();
    let dir = meeting::meeting_dir(&core.store, &settings, &core.data_dir, id);
    if core.store.delete_meeting(id).map_err(|e| e.to_string())? {
        meeting::delete_recordings(&dir);
    }
    Ok(())
}

#[tauri::command]
fn get_local_models(core: State<Arc<Core>>) -> serde_json::Value {
    serde_json::json!({
        "translator": core.translator.status(),
        "notes": core.notes_llm.status(),
        "command": core.command_llm.status(),
    })
}

#[tauri::command]
fn rename_meeting(core: State<Arc<Core>>, id: i64, title: String) -> Result<(), String> {
    core.store.rename_meeting(id, title.trim()).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_speaker(app: AppHandle, core: State<Arc<Core>>, meeting_id: i64, from: String, to: String) -> Result<(), String> {
    let to = to.trim();
    if to.is_empty() {
        return Err("Name can't be empty".into());
    }
    for id in core.store.rename_speaker(meeting_id, &from, to).map_err(|e| e.to_string())? {
        let _ = app.emit("meeting-line-update", serde_json::json!({ "id": id, "speaker": to }));
    }
    voices::named(&core, meeting_id);
    Ok(())
}

#[tauri::command]
fn set_line_speaker(
    app: AppHandle,
    core: State<Arc<Core>>,
    meeting_id: i64,
    ids: Vec<i64>,
    speaker: String,
    manual: Option<bool>,
) -> Result<(), String> {
    let speaker = speaker.trim();
    if speaker.is_empty() {
        return Err("Name can't be empty".into());
    }
    let manual = manual.unwrap_or(true);
    for id in core.store.set_line_speaker(meeting_id, &ids, speaker, manual).map_err(|e| e.to_string())? {
        let _ = app.emit("meeting-line-update", serde_json::json!({ "id": id, "speaker": speaker, "manual": manual }));
    }
    voices::named(&core, meeting_id);
    Ok(())
}

#[tauri::command]
fn edit_line(app: AppHandle, core: State<Arc<Core>>, meeting_id: i64, id: i64, text: String) -> Result<(), String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err("A line can't be empty".into());
    }
    let line = core.store.edit_line(meeting_id, id, &text).map_err(|e| e.to_string())?;
    let _ = app.emit("meeting-line-update", serde_json::json!({ "id": id, "text": text }));
    meeting::retranslate(&core.deps(), line);
    Ok(())
}

#[tauri::command]
async fn what_did_i_miss(core: State<'_, Arc<Core>>, minutes: u32, send_to_cloud: Option<bool>) -> Result<String, String> {
    let (meetings, deps) = (core.meetings.clone(), core.deps());
    let send = send_to_cloud.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || meetings.what_did_i_miss(&deps, minutes, send))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn regenerate_notes(core: State<'_, Arc<Core>>, id: i64, cloud_this_once: Option<bool>) -> Result<String, String> {
    let cloud_this_once = cloud_this_once.unwrap_or(false);
    if core.meetings.is_recording() && core.settings.lock().local_notes() && !cloud_this_once {
        // Loading the notes model would push the live translator out of VRAM.
        return Err("Local notes can be written once the current meeting ends".into());
    }
    let deps = core.deps();
    tauri::async_runtime::spawn_blocking(move || {
        meeting::write_notes(&deps, id, &std::sync::atomic::AtomicBool::new(false), cloud_this_once)
    })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Opens the file picker for a recording to transcribe; `None` if cancelled.
#[tauri::command]
async fn pick_media_file(app: AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    tauri::async_runtime::spawn_blocking(move || {
        let all: Vec<&str> = import::AUDIO_EXTENSIONS.iter().chain(import::VIDEO_EXTENSIONS).copied().collect();
        let picked = app
            .dialog()
            .file()
            .set_title("Choose a recording to transcribe")
            .add_filter("Audio and video", &all)
            .add_filter("Audio", import::AUDIO_EXTENSIONS)
            .add_filter("Video", import::VIDEO_EXTENSIONS)
            .blocking_pick_file();
        match picked {
            None => Ok(None),
            Some(file) => file.into_path().map(|p| Some(p.to_string_lossy().to_string())).map_err(|e| e.to_string()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Starts transcribing an audio or video file into a new meeting.
#[tauri::command]
async fn import_media(core: State<'_, Arc<Core>>, path: String) -> Result<import::ImportStatus, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        wake_whisper(&core).map_err(|e| format!("{e:#}"))?;
        core.importer.start(&core.deps(), &path).map_err(|e| format!("{e:#}"))
    })
        .await
        .map_err(|e| e.to_string())?
}

/// Starts downloading the sound of a web page (YouTube and others) and transcribing it into a new meeting.
#[tauri::command]
async fn import_link(core: State<'_, Arc<Core>>, url: String) -> Result<import::ImportStatus, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        wake_whisper(&core).map_err(|e| format!("{e:#}"))?;
        core.importer.start_link(&core.deps(), &url).map_err(|e| format!("{e:#}"))
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_import_status(core: State<Arc<Core>>) -> import::ImportStatus {
    core.importer.status()
}

#[tauri::command]
fn cancel_import(core: State<Arc<Core>>) {
    core.importer.cancel(&core.deps());
}

#[tauri::command]
fn get_history(core: State<Arc<Core>>, limit: u32) -> Result<Vec<store::Entry>, String> {
    core.store.list(limit).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_history(core: State<Arc<Core>>, id: i64) -> Result<(), String> {
    core.store.delete(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_stats(core: State<Arc<Core>>) -> Result<store::Stats, String> {
    core.store.stats().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_engine(core: State<Arc<Core>>) -> EngineStatus {
    core.engine.lock().clone()
}

#[tauri::command]
fn restart_engine(app: AppHandle, core: State<Arc<Core>>) {
    start_engine(app, core.inner().clone());
}

/// Called by the main window once it has rendered. During startup it waits
/// for the splash; afterwards (e.g. a webview reload) it shows straight away.
#[tauri::command]
fn reveal_main(core: State<Arc<Core>>) {
    let startup_over = {
        let mut s = core.startup.lock();
        s.main_ready = true;
        s.splash_finished
    };
    if startup_over {
        show_main(&core.app);
    } else {
        core.maybe_show_main();
    }
}

#[tauri::command]
fn get_startup(core: State<Arc<Core>>) -> Startup {
    core.startup.lock().clone()
}

/// The splash has played its exit animation (or the user chose to continue
/// after an error).
#[tauri::command]
fn splash_finished(core: State<Arc<Core>>) {
    core.startup.lock().splash_finished = true;
    core.maybe_show_main();
}

/// What Start fresh would erase, for its confirmation (Settings → Start fresh).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EraseSummary {
    meetings: usize,
    dictations: i64,
    voices: usize,
    recordings_bytes: u64,
    /// What Murmur downloaded into its components folders.
    models_bytes: u64,
    /// Why it can't run right now ("Stop the meeting first…"), if it can't.
    busy: Option<String>,
}

/// Something running that Start fresh mustn't pull the files from under.
fn erase_busy(core: &Core) -> Option<String> {
    let status = core.meetings.status();
    let reason = if status.state == "finishing" || core.meetings.any_finishing() {
        "A meeting is still being wrapped up. Wait for its notes to finish (or skip them), then try again."
    } else if core.meetings.is_recording() {
        "Stop the meeting first, then try again."
    } else if core.meetings.importing_flag().load(std::sync::atomic::Ordering::SeqCst) {
        "A file or link is still being transcribed. Cancel it first, then try again."
    } else if components(core).is_busy() {
        "Downloads are still running. Cancel them in Settings → Components first, then try again."
    } else if !matches!(*core.phase.lock(), Phase::Idle) {
        "Finish dictating first, then try again."
    } else {
        return None;
    };
    Some(reason.into())
}

/// Every meeting's recordings folder, looked up the way deleting a meeting does.
fn meeting_folders(core: &Core, settings: &Settings) -> anyhow::Result<Vec<(i64, PathBuf)>> {
    let ids = core.store.meeting_ids()?;
    Ok(ids.into_iter().map(|id| (id, meeting::meeting_dir(&core.store, settings, &core.data_dir, id))).collect())
}

fn components_plan(core: &Core, settings: &Settings, guard: &erase::Guard) -> erase::Plan {
    let mut roots = vec![components(core).folder()];
    roots.extend(erase::component_roots(settings, &core.folders));
    erase::plan_components(&roots, &components::layout(), &erase::in_place(settings), guard)
}

#[tauri::command]
async fn erase_summary(core: State<'_, Arc<Core>>) -> Result<EraseSummary, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<EraseSummary> {
        let settings = core.settings.lock().clone();
        let folders = meeting_folders(&core, &settings)?;
        let guard = core.folders.guard();
        Ok(EraseSummary {
            meetings: folders.len(),
            dictations: core.store.stats()?.dictations,
            voices: core.store.remembered_voices()?.len(),
            recordings_bytes: erase::recordings_size(&folders),
            models_bytes: erase::plan_size(&components_plan(&core, &settings, &guard)),
            busy: erase_busy(&core),
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

/// Start fresh: erases settings, keys, history, meetings and their
/// recordings, remembered voices and (unless `keep_models`) what Murmur
/// downloaded, then restarts into setup. Recordings and models go now; what
/// Murmur holds open goes at the restart (`erase::on_start`).
#[tauri::command]
async fn erase_everything(app: AppHandle, core: State<'_, Arc<Core>>, keep_models: bool) -> Result<(), String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<()> {
        if let Some(why) = erase_busy(&core) {
            anyhow::bail!(why);
        }
        // The marker first: if it can't be written, nothing is deleted.
        erase::write_marker(&core.folders.local, keep_models)
            .map_err(|e| anyhow::anyhow!("Murmur couldn't get ready to erase ({e}), so nothing was deleted."))?;
        core.whisper.stop();
        core.translator.stop();
        core.notes_llm.stop();
        core.command_llm.stop();
        *core.parakeet.lock() = None;
        let settings = core.settings.lock().clone();
        let guard = core.folders.guard();
        // Recordings folders, removed once empty (never with anything else in them).
        let mut parents: Vec<PathBuf> = Vec::new();
        if !settings.meeting_audio_dir.trim().is_empty() {
            parents.push(PathBuf::from(settings.meeting_audio_dir.trim()));
        }
        parents.extend([
            core.folders.default_recordings(),
            core.data_dir.join("meetings"),
            core.folders.local.join("meetings"),
            core.folders.roaming.join("meetings"),
        ]);
        let recordings = match meeting_folders(&core, &settings) {
            Ok(list) => erase::erase_recordings(&list, &parents, &guard),
            Err(e) => erase::Report { problems: vec![format!("couldn't list the meetings: {e:#}")], ..Default::default() },
        };
        recordings.log("recordings");
        if !keep_models {
            // Engines were just stopped; give their files a moment to close.
            erase::run_plan(&components_plan(&core, &settings, &guard), &guard, 10).log("components");
        }
        app.request_restart();
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

fn components(core: &Core) -> &Arc<components::Components> {
    core.components.get().expect("components initialised in setup")
}

#[tauri::command]
fn get_components(core: State<Arc<Core>>) -> components::ComponentsStatus {
    components(&core).status()
}

/// Opens the folder picker; `None` if the user cancels.
#[tauri::command]
async fn choose_components_dir(app: AppHandle, core: State<'_, Arc<Core>>) -> Result<Option<components::ComponentsStatus>, String> {
    use tauri_plugin_dialog::DialogExt;
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = app.dialog().file().set_title("Where should Murmur keep its models?").blocking_pick_folder() else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|e| e.to_string())?;
        components(&core).set_dir(&path.to_string_lossy()).map_err(|e| e.to_string())?;
        Ok(Some(components(&core).status()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn download_components(core: State<Arc<Core>>, ids: Vec<String>) -> Result<(), String> {
    components(&core).download(ids).map_err(|e| e.to_string())
}

/// Chooses a size of the speech or command model ("small", "4b"…); see
/// components::SPEECH_VARIANTS. Download it with `download_components`.
#[tauri::command]
fn set_component_variant(core: State<Arc<Core>>, id: String, variant: String) -> Result<components::ComponentsStatus, String> {
    components(&core).set_variant(&id, &variant).map_err(|e| e.to_string())?;
    Ok(components(&core).status())
}

/// Moves a downloaded size of a model that isn't in use to the Recycle Bin.
#[tauri::command]
async fn remove_component_variant(core: State<'_, Arc<Core>>, id: String, variant: String) -> Result<components::ComponentsStatus, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        components(&core).remove_variant(&id, &variant).map_err(|e| e.to_string())?;
        Ok(components(&core).status())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Looks for the notes, command and translation models in the folders of
/// LM Studio, Hugging Face, Ollama, GPT4All, Jan and Murmur itself (file
/// Murmur's version and the PC details a problem report starts with (see report.rs).
#[tauri::command]
fn problem_details(core: State<Arc<Core>>) -> serde_json::Value {
    let settings = core.settings.lock().clone();
    serde_json::json!({ "version": report::version(), "details": report::details(&settings) })
}

/// Opens the GitHub form for a problem ("bug", with the details filled in)
/// or an idea ("idea") in the browser. Nothing is sent from Murmur.
#[tauri::command]
fn open_report(core: State<Arc<Core>>, kind: String) -> Result<(), String> {
    let settings = core.settings.lock().clone();
    let url = report::url(&kind, &report::details(&settings)).map_err(|e| e.to_string())?;
    report::open(&url).map_err(|e| e.to_string())
}

/// headers only); see local_models.rs.
#[tauri::command]
async fn find_local_models(core: State<'_, Arc<Core>>) -> Result<Vec<local_models::Candidate>, String> {
    let dir = core.settings.lock().components_dir.clone();
    let models = if dir.trim().is_empty() { components::default_dir() } else { std::path::PathBuf::from(dir) }.join("models");
    tauri::async_runtime::spawn_blocking(move || local_models::find(Some(models), components::on_network_drive))
        .await
        .map_err(|e| e.to_string())
}

/// Opens the file picker for a model file of the user's own and checks it
/// for `role` (a component id) without hashing it; `None` if cancelled.
#[tauri::command]
async fn pick_local_model(app: AppHandle, role: String) -> Result<Option<local_models::Checked>, String> {
    use tauri_plugin_dialog::DialogExt;
    local_models::role_of(&role).map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let picked = app
            .dialog()
            .file()
            .set_title(format!("Choose a model for {}", local_models::role_label(&role)))
            .add_filter("GGUF models", &["gguf"])
            // Ollama keeps its models as blobs without an extension.
            .add_filter("All files", &["*"])
            .blocking_pick_file();
        let Some(file) = picked else { return Ok(None) };
        let path = file.into_path().map_err(|e| e.to_string())?;
        local_models::check(&role, &path, components::on_network_drive).map(Some).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Uses a model file the user already has for `role`: checks it, hashes it
/// once (progress in `components` events) and sets the role's model path.
/// Resolves to the check, with a warning when it's not the model Murmur is tuned for.
#[tauri::command]
async fn use_local_model(core: State<'_, Arc<Core>>, role: String, path: String) -> Result<local_models::Checked, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let checked = local_models::check(&role, std::path::Path::new(&path), components::on_network_drive).map_err(|e| format!("{e:#}"))?;
        components(&core).use_local(&checked).map_err(|e| format!("{e:#}"))?;
        Ok(checked)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Times dictation of a short built-in English sentence with the engine in
/// use, saves the result in the settings and returns it. Waits (up to a
/// minute and a half) for a speech engine that's still starting.
#[tauri::command]
async fn run_speed_test(core: State<'_, Arc<Core>>) -> Result<settings::SpeedTest, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = core.settings.lock().clone();
        if !s.dictation_uses_parakeet() || !parakeet::available(std::path::Path::new(&s.parakeet_dir)) {
            wake_whisper(&core).map_err(|e| e.to_string())?;
        }
        if !s.dictation_uses_parakeet() {
            let started = Instant::now();
            while !core.whisper.is_running() {
                if core.engine.lock().state == "error" {
                    return Err("The speech engine isn't running. See Settings → Speech engine".to_string());
                }
                if started.elapsed() > Duration::from_secs(90) {
                    return Err("The speech engine is taking too long to start".to_string());
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        let result = speedtest::run(&core.whisper, &core.parakeet, &s).map_err(|e| e.to_string())?;
        let mut settings = core.settings.lock();
        settings.speed_test = Some(result.clone());
        settings.save(&core.settings_path).map_err(|e| e.to_string())?;
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn cancel_downloads(core: State<Arc<Core>>) {
    components(&core).cancel();
}

#[tauri::command]
fn finish_onboarding(core: State<Arc<Core>>) -> Result<(), String> {
    components(&core).finish_onboarding().map_err(|e| e.to_string())
}

/// Captures the next key combination for a new shortcut. Doesn't save it.
#[tauri::command]
async fn record_hotkey() -> Result<Vec<u32>, String> {
    tauri::async_runtime::spawn_blocking(|| hotkey::record(Duration::from_secs(10)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn cancel_record_hotkey() {
    hotkey::cancel_record();
}

/// A key pressed or released while Murmur's own window has focus, which the
/// keyboard hook can't see then (see hotkey::window_key).
#[tauri::command]
fn window_key(vk: u32, down: bool) {
    hotkey::window_key(vk, down);
}

/// Async: unloading the notes model can take a moment, and must never hold
/// up the UI thread.
#[tauri::command]
async fn cancel_notes(core: State<'_, Arc<Core>>) -> Result<(), String> {
    let (meetings, deps) = (core.meetings.clone(), core.deps());
    tauri::async_runtime::spawn_blocking(move || meetings.cancel_notes(&deps)).await.map_err(|e| e.to_string())
}

/// Which cloud providers have a key, as "…abcd" hints. The keys themselves
/// never go to the UI.
#[tauri::command]
fn get_api_keys() -> serde_json::Map<String, serde_json::Value> {
    cloud::Provider::ALL.iter().map(|p| (p.id().to_string(), serde_json::json!(secrets::hint(p.id())))).collect()
}

/// Saves a provider's key (encrypted); an empty key removes it.
#[tauri::command]
fn set_api_key(provider: String, key: String) -> Result<Option<String>, String> {
    let p = cloud::Provider::parse(&provider).ok_or("Unknown provider")?;
    if key.len() > 512 || key.chars().any(|c| c.is_control()) {
        return Err("That doesn't look like an API key".into());
    }
    secrets::set(p.id(), &key).map_err(|e| e.to_string())?;
    Ok(secrets::hint(p.id()))
}

/// The calendar link's state (never the link itself) and the meeting on now.
#[tauri::command]
fn get_calendar() -> calendar::CalendarStatus {
    calendar::status()
}

/// Checks and saves the calendar's ICS link (encrypted); empty removes it.
#[tauri::command]
async fn set_calendar_link(app: AppHandle, link: String) -> Result<calendar::CalendarStatus, String> {
    tauri::async_runtime::spawn_blocking(move || calendar::set_link(&app, &link).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

/// Reads the calendar again now.
#[tauri::command]
async fn refresh_calendar(app: AppHandle) -> Result<calendar::CalendarStatus, String> {
    tauri::async_runtime::spawn_blocking(move || calendar::refresh(&app)).await.map_err(|e| e.to_string())
}

/// Names of the people invited to a meeting, from the calendar event it was recorded for.
#[tauri::command]
fn get_meeting_attendees(core: State<Arc<Core>>, id: i64) -> Result<Vec<String>, String> {
    core.store.meeting_attendees(id).map_err(|e| e.to_string())
}

/// Corrections noticed after pastes, waiting for Add or No thanks.
#[tauri::command]
fn get_corrections() -> Vec<rules::Rule> {
    learn::pending()
}

/// The user answered a suggestion; the UI saves the rule itself.
#[tauri::command]
fn forget_correction(app: AppHandle, rule: rules::Rule) {
    learn::forget(&app, &rule);
}

/// The models a provider's key can use, for the model picker.
#[tauri::command]
async fn list_cloud_models(provider: String) -> Result<Vec<String>, String> {
    let p = cloud::Provider::parse(&provider).ok_or("Unknown provider")?;
    tauri::async_runtime::spawn_blocking(move || cloud::list_models(p))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Lets the webviews report uncaught errors to the terminal log.
#[tauri::command]
fn log_error(window: tauri::Window, message: String) {
    eprintln!("[{}] {message}", window.label());
}

/// Release builds ignore WebView2's environment variables
/// (WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS and the rest), so another program
/// can't start Murmur with remote debugging on and read or drive its
/// window. Debug builds keep them for CDP testing (ARCHITECTURE.md).
fn drop_webview_overrides() {
    if cfg!(debug_assertions) {
        return;
    }
    let names: Vec<std::ffi::OsString> = std::env::vars_os()
        .map(|(k, _)| k)
        .filter(|k| k.to_string_lossy().to_ascii_uppercase().starts_with("WEBVIEW2_"))
        .collect();
    for name in names {
        std::env::remove_var(name);
    }
}

pub fn run() {
    drop_webview_overrides();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_dialog::init())
        // Meeting playback: murmur-audio://<meeting id>, mixed from its recordings.
        .register_asynchronous_uri_scheme_protocol(playback::SCHEME, playback::handle)
        .setup(|app| {
            let handle = app.handle().clone();
            let mut config_dir = app.path().app_config_dir()?;
            // The database and the fallback recordings folder live in
            // %LOCALAPPDATA%, not the roaming profile (which a domain copies
            // to a server at sign-out). Older versions used %APPDATA%.
            let mut roaming_dir = app.path().app_data_dir()?;
            let mut data_dir = app.path().app_local_data_dir()?;
            let mut webview_dir = data_dir.join(erase::WEBVIEW_FOLDER);
            let mut murmur_dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into())).join("Murmur");
            let mut profile = None;
            // Debug builds can run against a throwaway profile, to test a
            // first launch without touching the real settings and history.
            if cfg!(debug_assertions) {
                if let Ok(dir) = std::env::var("MURMUR_PROFILE_DIR") {
                    config_dir = PathBuf::from(&dir);
                    roaming_dir = PathBuf::from(&dir);
                    data_dir = PathBuf::from(&dir);
                    // Start fresh stays inside the profile too.
                    webview_dir = data_dir.join(erase::WEBVIEW_FOLDER);
                    murmur_dir = data_dir.join("Murmur");
                    profile = Some(data_dir.clone());
                }
            }
            let folders = erase::Folders {
                config: config_dir.clone(),
                roaming: roaming_dir.clone(),
                local: data_dir.clone(),
                webview: webview_dir,
                murmur: murmur_dir,
                profile,
            };
            // Start fresh: what Murmur held open is erased now, before the
            // database, the settings or any window opens it.
            let erased = erase::on_start(&folders);
            // Copy, check, then rename the old one; on any failure keep using it.
            if let Err(e) = store::move_to_local(&roaming_dir.join("murmur.sqlite"), &data_dir.join("murmur.sqlite")) {
                eprintln!("couldn't move the database to {}: {e:#}; using the old one", data_dir.display());
                data_dir = roaming_dir.clone();
            }
            meeting::set_legacy_audio_dir(roaming_dir.join("meetings"));
            let settings_path = config_dir.join("settings.json");
            let mut settings = Settings::load(&settings_path);
            secrets::init(config_dir.join("api-keys.bin"));
            settings.upgrade();
            // Older versions kept the Claude key in settings.json in plain
            // text; move it into the encrypted store.
            if !settings.anthropic_api_key.trim().is_empty() {
                match secrets::set("claude", &settings.anthropic_api_key) {
                    Ok(()) => settings.anthropic_api_key.clear(),
                    Err(e) => eprintln!("couldn't move the Claude key into the key store: {e}"),
                }
            }
            let _ = settings.save(&settings_path);
            // Installs from before first-run setup existed are already set up
            // (not after Start fresh, which may keep the models but shows setup).
            if !erased && !settings.onboarded && components::speech_ready(&settings) {
                settings.onboarded = true;
                let _ = settings.save(&settings_path);
            }
            let hotkey_choice = settings.hotkey.clone();
            let paste_last_choice = settings.paste_last_hotkey.clone();

            let meetings = Arc::new(meeting::Meetings::new());
            let importer = Arc::new(import::Importer::new(meetings.importing_flag()));
            let core = Arc::new(Core {
                app: handle.clone(),
                settings: Arc::new(Mutex::new(settings)),
                settings_path,
                store: Arc::new(store::Store::open(&data_dir.join("murmur.sqlite"))?),
                data_dir,
                whisper: Arc::new(whisper::Whisper::new()),
                audio: audio::Recorder::new(),
                phase: Mutex::new(Phase::Idle),
                target_app: Mutex::new(String::new()),
                engine: Mutex::new(EngineStatus { state: "starting", message: None, fix: None }),
                meetings,
                importer,
                calls: Mutex::new(None),
                translator: Arc::new(llm::LocalLlm::new("translator", handle.clone())),
                notes_llm: Arc::new(llm::LocalLlm::new("notes", handle.clone())),
                parakeet: Arc::new(Mutex::new(None)),
                command_llm: Arc::new(llm::LocalLlm::new("command", handle.clone())),
                startup: Mutex::new(Startup {
                    progress: 8.0,
                    step: "Opening your history".into(),
                    done: false,
                    error: None,
                    needs_setup: false,
                    splash_finished: false,
                    main_ready: false,
                }),
                components: std::sync::OnceLock::new(),
                folders,
            });
            app.manage(core.clone());
            {
                // When setup installs the speech engine and model, start them.
                let handle = handle.clone();
                let components = components::Components::new(handle.clone(), core.settings.clone(), core.settings_path.clone(), move || {
                    // Also when a new speech model size (or the backup engine
                    // after a failed start) arrives: restart unless the running
                    // engine already uses what the settings say.
                    if let Some(core) = handle.try_state::<Arc<Core>>() {
                        let s = core.settings.lock().clone();
                        let same = |(exe, model, _): (String, String, bool)| {
                            model == s.model_path && (exe == s.whisper_server || exe == s.whisper_server_cpu)
                        };
                        // Unloaded while idle with these same files: it loads when next needed.
                        let asleep = ASLEEP.load(std::sync::atomic::Ordering::SeqCst) && SLEPT_WITH.lock().clone().is_some_and(same);
                        let current = asleep || core.whisper.running_with().is_some_and(same);
                        if !current {
                            start_engine(handle.clone(), core.inner().clone());
                        }
                    }
                });
                let components = Arc::new(components);
                // Engines set up on a network drive or behind a link get a
                // verified local copy before anything runs them.
                components.secure_engines();
                let _ = core.components.set(components);
            }
            // The windows are created only now, once everything their
            // commands use exists; created from the config they could load
            // first and call into state that isn't there yet.
            for config in app.config().app.windows.iter().filter(|w| !w.create) {
                tauri::WebviewWindowBuilder::from_config(&handle, config)?.build()?;
            }

            {
                let emitter = handle.clone();
                let watch = callwatch::CallWatch::spawn(std::process::id(), move |event| match event {
                    callwatch::CallEvent::Started { app, pid } => {
                        // The mic-holding process may be a browser helper: send the App key
                        // the "Listen to" list would use for it (null when it has none).
                        let them_key = app_audio::key_for_pid(pid);
                        let _ = emitter.emit("call-detected", serde_json::json!({ "app": app, "pid": pid, "themKey": them_key }));
                    }
                    callwatch::CallEvent::Ended { pid } => {
                        let _ = emitter.emit("call-ended", serde_json::json!({ "pid": pid }));
                    }
                });
                *core.calls.lock() = Some(watch);
                core.update_call_watch();
                // Re-enable call offers once a meeting finishes.
                let core = core.clone();
                handle.listen("meeting-status", move |_| core.update_call_watch());
            }

            start_up(handle.clone(), core.clone());
            calendar::start(handle.clone());
            let (tx, rx) = std::sync::mpsc::channel();
            hotkey::install(tx, &hotkey_choice);
            hotkey::set_paste_last(&paste_last_choice);
            command::setup(&handle, core.clone());
            watch_speech_idle(core.clone());
            voices::setup(core.clone());
            {
                let (handle, core) = (handle.clone(), core.clone());
                std::thread::Builder::new()
                    .name("controller".into())
                    .spawn(move || controller(handle, core, rx))?;
            }
            level_pump(handle.clone(), core.clone());
            overlay::setup(&handle)?;
            if let Some(main) = app.get_webview_window("main") {
                chrome::apply(&main);
            }
            {
                // Normally the splash hands over to the main window. If either
                // webview never reports in, don't leave the user with nothing.
                let core = core.clone();
                std::thread::spawn(move || {
                    let started = Instant::now();
                    while !core.startup.lock().done && started.elapsed() < Duration::from_secs(90) {
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    std::thread::sleep(Duration::from_secs(8));
                    let mut s = core.startup.lock();
                    if !(s.splash_finished && s.main_ready) {
                        s.splash_finished = true;
                        s.main_ready = true;
                        drop(s);
                        core.maybe_show_main();
                    }
                });
            }

            let open = MenuItem::with_id(app, "open", "Open Murmur", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Murmur", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            TrayIconBuilder::with_id("tray")
                .icon(app.default_window_icon().cloned().expect("app icon"))
                .tooltip("Murmur")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show_main(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window keeps Murmur running in the tray.
            match event {
                WindowEvent::CloseRequested { api, .. } if window.label() == "main" => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                // Recording a new shortcut swallows every key; never let that
                // carry on once the user has switched to another app.
                WindowEvent::Focused(false) if window.label() == "main" => hotkey::cancel_record(),
                WindowEvent::ThemeChanged(_) if window.label() == "main" => {
                    if let Some(main) = window.app_handle().get_webview_window("main") {
                        chrome::apply(&main);
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            get_history,
            delete_history,
            get_stats,
            get_engine,
            restart_engine,
            reveal_main,
            get_startup,
            splash_finished,
            log_error,
            start_meeting,
            list_audio_apps,
            stop_meeting,
            get_meeting_status,
            list_meetings,
            get_meeting,
            delete_meeting,
            rename_meeting,
            rename_speaker,
            set_line_speaker,
            edit_line,
            what_did_i_miss,
            regenerate_notes,
            get_local_models,
            get_components,
            choose_components_dir,
            download_components,
            set_component_variant,
            remove_component_variant,
            find_local_models,
            problem_details,
            open_report,
            pick_local_model,
            use_local_model,
            run_speed_test,
            cancel_downloads,
            finish_onboarding,
            record_hotkey,
            cancel_record_hotkey,
            window_key,
            cancel_notes,
            get_api_keys,
            set_api_key,
            list_cloud_models,
            get_corrections,
            forget_correction,
            pick_media_file,
            import_media,
            get_calendar,
            set_calendar_link,
            refresh_calendar,
            get_meeting_attendees,
            import_link,
            get_import_status,
            cancel_import,
            library::search_meetings,
            library::search_history,
            library::meeting_as_text,
            library::export_meeting,
            library::meeting_audio,
            voices::list_voices,
            voices::forget_voice,
            voices::rename_voice,
            erase_summary,
            erase_everything
        ])
        .build(tauri::generate_context!())
        .expect("error while building Murmur");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            if let Some(core) = app.try_state::<Arc<Core>>() {
                core.whisper.stop();
                core.translator.stop();
                core.notes_llm.stop();
                core.command_llm.stop();
            }
        }
    });
}
