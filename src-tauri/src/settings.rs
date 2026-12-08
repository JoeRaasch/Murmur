use std::path::Path;

/// A path that names an existing file.
fn is_file(path: &str) -> bool {
    !path.trim().is_empty() && Path::new(path).is_file()
}

use serde::{Deserialize, Serialize};

use crate::rules::Rule;

/// Longest meeting topic given to whisper; its prompt holds about 220 tokens.
const MEETING_CONTEXT_CHARS: usize = 200;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Push-to-talk shortcut as virtual-key codes (see hotkey.rs).
    pub hotkey: Vec<u32>,
    /// Whisper language code, or "auto".
    pub language: String,
    /// Whisper's built-in translation into English.
    pub translate: bool,
    pub whisper_server: String,
    pub model_path: String,
    pub polish_enabled: bool,
    /// Where polish runs: "local" (the command model on this PC) or "cloud".
    /// Empty in settings from before local polish; `upgrade` fills it in.
    pub polish_engine: String,
    /// How much polish may change: "light" (punctuation, capitals and filler
    /// words only) or "full" (also self-corrections, lists and tone).
    pub polish_style: String,
    /// Only read, to move keys from older versions into the encrypted key
    /// store (see secrets.rs); never written back.
    #[serde(skip_serializing)]
    pub anthropic_api_key: String,
    /// Which cloud model to use: "claude", "openai" or "gemini".
    pub cloud_provider: String,
    /// The Claude model.
    pub polish_model: String,
    pub openai_model: String,
    pub gemini_model: String,
    pub sounds: bool,
    pub trailing_space: bool,
    pub restore_clipboard: bool,
    pub dictionary: Vec<String>,
    /// Always-applied "heard → write" fixes (see rules.rs).
    pub replacements: Vec<Rule>,
    /// Trigger phrases that expand into saved text.
    pub snippets: Vec<Rule>,
    /// "New line", "comma", "scratch that"… are carried out, not typed.
    pub spoken_commands: bool,
    /// Pastes the last dictation again; empty turns it off.
    pub paste_last_hotkey: Vec<u32>,
    /// Watch for corrections to pasted text and offer them as replacements.
    pub learn_corrections: bool,
    /// Corrections the user said "No thanks" to; never offered again.
    pub ignored_corrections: Vec<Rule>,
    /// Whisper language for meetings, or "auto".
    pub meeting_language: String,
    /// Translate non-English meeting lines into English.
    pub meeting_translate: bool,
    /// Offer to transcribe when another app starts using the microphone.
    pub call_detection: bool,
    pub sherpa_models: String,
    /// "local" (llama.cpp on this PC) or "cloud" (the cloud provider).
    pub translation_engine: String,
    /// "local" or "cloud".
    pub notes_engine: String,
    pub llama_server: String,
    pub translation_model: String,
    pub notes_model: String,
    /// Meeting recordings, one folder per meeting.
    pub meeting_audio_dir: String,
    /// Where downloaded engines and models go (see components.rs).
    pub components_dir: String,
    /// First-run setup has been completed.
    pub onboarded: bool,
    /// Command Mode: select text, hold `command_hotkey`, say what to change.
    pub command_enabled: bool,
    pub command_hotkey: Vec<u32>,
    /// "local" (the command model on this PC) or "cloud" (the cloud
    /// provider, only when the user picked it).
    pub command_engine: String,
    /// GGUF for the local command model.
    pub command_model: String,
    /// Unload the command model after this many idle minutes; 0 keeps it loaded.
    pub command_idle_minutes: u32,
    /// Unload the speech engine after this many idle minutes, to free
    /// graphics memory; 0 keeps it loaded. It loads again when needed.
    pub speech_idle_minutes: u32,
    /// ffmpeg.exe, for transcribing audio and video files (see import.rs).
    pub ffmpeg_path: String,
    /// Speech engine for meetings in English: "whisper" or "parakeet". Other
    /// languages (and "auto") always use whisper; Parakeet only knows English.
    pub meeting_engine: String,
    /// What meetings are about ("Product planning: OKRs, KPIs, roadmap"), given to whisper
    /// as a hint so it spells the jargon right. Parakeet can't use it.
    pub meeting_context: String,
    /// Folder holding the Parakeet model folder (see parakeet.rs).
    pub parakeet_dir: String,
    /// Whisper language for the mic ("You") in meetings; empty means the same
    /// as `meeting_language`. Lets the user speak English while the others speak Japanese.
    pub my_meeting_language: String,
    /// The App last chosen under "Listen to" (its key, see app_audio.rs); empty
    /// means All computer audio. Kept even when that App isn't running.
    pub meeting_them_app: String,
    /// yt-dlp.exe, for transcribing from a link (see link.rs).
    pub link_reader_path: String,
    /// Learn the voices of people the user names in meetings and name them
    /// automatically later (see voices.rs).
    pub remember_voices: bool,
    /// Big models used in place from a folder the user picked (see
    /// components.rs): their size and change time when they were verified,
    /// so a changed file is checked again before it's loaded.
    pub model_checks: Vec<ModelCheck>,
    /// Which whisper model size to use (see components::SPEECH_VARIANTS);
    /// empty keeps whatever `model_path` points at (large-v3 turbo for
    /// installs from before sizes existed).
    pub speech_model: String,
    /// Which command/polish model size (see components::COMMAND_VARIANTS); empty as above.
    pub command_model_size: String,
    /// whisper-server.exe built for the processor, used when the GPU build
    /// won't start (NVIDIA PCs only; elsewhere `whisper_server` is that build).
    pub whisper_server_cpu: String,
    /// Engine for dictation: "whisper", or "parakeet" (English only; other
    /// dictation languages still use whisper).
    pub dictation_engine: String,
    /// The last speed test (see speedtest.rs), if one has run.
    pub speed_test: Option<SpeedTest>,
}

/// A model file verified once and used where it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModelCheck {
    pub path: String,
    pub size: u64,
    /// Last-modified time, in nanoseconds since 1970.
    pub modified: u64,
    pub sha256: String,
    /// The user chose this file themselves ("Use a file you already have",
    /// see local_models.rs): it's their copy, not one of Murmur's pinned
    /// downloads, and Murmur never replaces it.
    pub chosen: bool,
    /// What a chosen file was recognised as (`local_models::Identity::counts_as`):
    /// a command model size ("9b", "4b"), "translategemma", "qwen3.8-27b", or "".
    pub counts_as: String,
}

/// How long dictating a 5-second sample took on this PC.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpeedTest {
    pub seconds: f32,
    /// "whisper" or "parakeet".
    pub engine: String,
    /// The whisper model's file name, or Parakeet's.
    pub model: String,
    /// The engine ran on the graphics card.
    pub gpu: bool,
    /// How long the sample is, in seconds.
    #[serde(default)]
    pub sample_seconds: f32,
}

/// The command model's file name (see components.rs), looked for next to the translator.
const COMMAND_MODEL_FILE: &str = "Qwen3.5-9B-Q4_K_M.gguf";

/// Where an ffmpeg installed by hand is looked for, when none is set.
const FFMPEG_PLACES: &[&str] = &[r"C:\ffmpeg\bin\ffmpeg.exe", r"C:\Program Files\ffmpeg\bin\ffmpeg.exe"];

/// %LOCALAPPDATA%\Murmur\<leaf>
fn local_data(leaf: &str) -> String {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    Path::new(&base).join("Murmur").join(leaf).to_string_lossy().to_string()
}

impl Default for Settings {
    fn default() -> Self {
        let notes_model = default_notes_model();
        Self {
            hotkey: crate::hotkey::DEFAULT_HOTKEY.to_vec(),
            language: "auto".into(),
            translate: false,
            // Engine and model paths are filled in when components install.
            whisper_server: String::new(),
            model_path: String::new(),
            polish_enabled: false,
            // Filled in by `upgrade`: local, unless older settings had cloud polish on.
            polish_engine: String::new(),
            // Filled in by `upgrade`: full for whoever already had polish on, else light.
            polish_style: String::new(),
            anthropic_api_key: String::new(),
            cloud_provider: "claude".into(),
            polish_model: "claude-opus-5-5".into(),
            openai_model: "gpt-6.1-sol".into(),
            gemini_model: "gemini-3.8-flash".into(),
            sounds: true,
            trailing_space: true,
            restore_clipboard: true,
            dictionary: Vec::new(),
            replacements: Vec::new(),
            snippets: Vec::new(),
            spoken_commands: true,
            paste_last_hotkey: crate::hotkey::DEFAULT_PASTE_LAST.to_vec(),
            learn_corrections: true,
            ignored_corrections: Vec::new(),
            meeting_language: "auto".into(),
            meeting_translate: false,
            call_detection: true,
            sherpa_models: String::new(),
            translation_engine: "local".into(),
            // Always local: nothing goes to the cloud unless the user chooses it.
            // Without the notes model, notes stop and ask instead.
            notes_engine: "local".into(),
            llama_server: String::new(),
            translation_model: String::new(),
            notes_model,
            meeting_audio_dir: local_data("meetings"),
            components_dir: local_data("components"),
            onboarded: false,
            command_enabled: false,
            command_hotkey: crate::hotkey::DEFAULT_COMMAND.to_vec(),
            // Local only unless the user picks the cloud in Settings.
            command_engine: "local".into(),
            command_model: String::new(),
            command_idle_minutes: 10,
            speech_idle_minutes: 0,
            ffmpeg_path: String::new(),
            meeting_engine: "whisper".into(),
            meeting_context: String::new(),
            parakeet_dir: String::new(),
            my_meeting_language: String::new(),
            meeting_them_app: String::new(),
            link_reader_path: String::new(),
            remember_voices: true,
            model_checks: Vec::new(),
            speech_model: String::new(),
            command_model_size: String::new(),
            whisper_server_cpu: String::new(),
            dictation_engine: "whisper".into(),
            speed_test: None,
        }
    }
}

/// The Qwen 3.8 27B GGUF that Unsloth Studio downloaded, if it's there.
fn default_notes_model() -> String {
    let hub = std::env::var("USERPROFILE").unwrap_or_default() + r"\.cache\huggingface\hub\models--unsloth--Qwen3.8-27B-GGUF\snapshots";
    std::fs::read_dir(&hub)
        .ok()
        .and_then(|snapshots| {
            snapshots
                .filter_map(|e| e.ok())
                .map(|e| e.path().join("Qwen3.8-27B-UD-Q4_K_XL.gguf"))
                .find(|p| p.exists())
        })
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

impl Settings {
    /// Applies the fields present in `changes` on top of `self`, skipping any
    /// that don't parse. Fields the caller doesn't know about stay as they
    /// are, so a stale copy in the UI can't undo what the backend set.
    pub fn merged(&self, changes: serde_json::Value) -> Self {
        let serde_json::Value::Object(changes) = changes else { return self.clone() };
        let mut merged = serde_json::to_value(self).expect("settings serialize");
        for (key, value) in changes {
            let mut candidate = merged.clone();
            candidate[&key] = value;
            if serde_json::from_value::<Self>(candidate.clone()).is_ok() {
                merged = candidate;
            }
        }
        serde_json::from_value(merged).unwrap_or_else(|_| self.clone())
    }

    /// Loads settings, keeping every field that still parses. One bad or
    /// unknown value (say, from another version) only resets that field, and
    /// the original file is backed up before anything overwrites it.
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else { return Self::default() };
        // Some editors save UTF-8 with a byte-order mark, which JSON parsers reject.
        let raw = raw.trim_start_matches('\u{feff}');
        if let Ok(settings) = serde_json::from_str(raw) {
            return settings;
        }
        let _ = std::fs::copy(path, path.with_extension("json.bak"));
        let Ok(serde_json::Value::Object(saved)) = serde_json::from_str::<serde_json::Value>(raw) else {
            eprintln!("settings.json is unreadable; using defaults (backup kept as settings.json.bak)");
            return Self::default();
        };
        let mut merged = serde_json::to_value(Self::default()).expect("settings serialize");
        for (key, value) in saved {
            let mut candidate = merged.clone();
            candidate[&key] = value;
            if serde_json::from_value::<Self>(candidate.clone()).is_ok() {
                merged = candidate;
            } else {
                eprintln!("settings.json: ignoring invalid value for {key}");
            }
        }
        serde_json::from_value(merged).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    /// Translation runs on this PC: chosen in Settings, or set to the cloud
    /// with no API key saved while the translator and its model are here
    /// (nothing leaves the PC that way). Never the other way round: local
    /// translation never falls back to the cloud.
    pub fn local_translation(&self) -> bool {
        self.translation_engine == "local" || (!self.cloud_ready() && is_file(&self.translation_model) && is_file(&self.llama_server))
    }

    /// A key is saved for the chosen cloud provider.
    fn cloud_ready(&self) -> bool {
        crate::cloud::api_key(self).is_ok()
    }

    pub fn local_notes(&self) -> bool {
        self.notes_engine == "local"
    }

    /// Anything but an explicit "cloud" counts as local.
    pub fn local_command(&self) -> bool {
        self.command_engine != "cloud"
    }

    /// Like `local_translation`: set to the cloud without a key, the command
    /// model on this PC polishes when it's here.
    pub fn local_polish(&self) -> bool {
        self.polish_engine != "cloud" || (!self.cloud_ready() && is_file(&self.command_model) && is_file(&self.llama_server))
    }

    /// Dictation goes to Parakeet: chosen, and the dictation language is
    /// English (or detected, which Parakeet takes as English).
    pub fn dictation_uses_parakeet(&self) -> bool {
        self.dictation_engine == "parakeet" && (self.language == "en" || self.language == "auto")
    }

    /// Brings values from older versions up to date: the cloud engine used
    /// to be called "claude", before other providers existed.
    pub fn upgrade(&mut self) {
        // Polish used to be cloud only: whoever had it on keeps the cloud.
        if self.polish_engine.is_empty() {
            self.polish_engine = if self.polish_enabled { "cloud" } else { "local" }.into();
        }
        // A command model next to the translator (where models installed by hand often sit) saves a download.
        if !Path::new(&self.command_model).is_file() {
            if let Some(found) = Path::new(&self.translation_model).parent().map(|dir| dir.join(COMMAND_MODEL_FILE)).filter(|p| p.is_file()) {
                self.command_model = found.to_string_lossy().into_owned();
            }
        }
        for engine in [&mut self.translation_engine, &mut self.notes_engine] {
            if engine != "local" {
                *engine = "cloud".into();
            }
        }
        // A Parakeet model next to the meeting models (where it's often installed by hand) saves a download.
        if !crate::parakeet::available(Path::new(&self.parakeet_dir)) && crate::parakeet::available(Path::new(&self.sherpa_models)) {
            self.parakeet_dir = self.sherpa_models.clone();
        }
        if self.meeting_engine != "parakeet" {
            self.meeting_engine = "whisper".into();
        }
        if self.dictation_engine != "parakeet" {
            self.dictation_engine = "whisper".into();
        }
        // GPT-5.5 was the default before OpenAI's GPT-6 models; whoever kept it moves on.
        if self.openai_model == "gpt-5.5" {
            self.openai_model = "gpt-6.1-sol".into();
        }
        if self.polish_style.is_empty() {
            self.polish_style = if self.polish_enabled { "full" } else { "light" }.into();
        }
        if self.polish_style != "full" {
            self.polish_style = "light".into();
        }
        // An ffmpeg the user already has (in a usual hand-install place) saves a download.
        if !Path::new(&self.ffmpeg_path).is_file() {
            if let Some(found) = FFMPEG_PLACES.iter().find(|p| Path::new(p).is_file()) {
                self.ffmpeg_path = found.to_string();
            }
        }
    }

    /// Dictionary words plus the short spellings replacement rules produce:
    /// everything whisper and the cloud model should spell the user's way.
    pub fn known_terms(&self) -> Vec<&str> {
        let mut terms: Vec<&str> = self.dictionary.iter().map(|w| w.trim()).filter(|w| !w.is_empty()).collect();
        for r in &self.replacements {
            let w = r.write.trim();
            // Numbers and addresses aren't spelling hints, and these go to the
            // cloud model with every polished dictation.
            let private = w.chars().any(|c| c.is_ascii_digit()) || w.contains('@');
            if !w.is_empty() && w.len() <= 40 && !w.contains('\n') && !private && !terms.iter().any(|t| t.eq_ignore_ascii_case(w)) {
                terms.push(w);
            }
        }
        terms
    }

    /// Keeps the rule lists to sizes that can't slow dictation down or grow
    /// without end; anything past the limits is dropped.
    pub fn limit(&mut self) {
        fn trim(rules: &mut Vec<Rule>, count: usize, heard_max: usize, write_max: usize) {
            rules.retain(|r| !r.heard.trim().is_empty() && !r.write.trim().is_empty());
            rules.retain(|r| r.heard.chars().count() <= heard_max && r.write.chars().count() <= write_max);
            rules.truncate(count);
        }
        trim(&mut self.replacements, 500, 100, 200);
        trim(&mut self.snippets, 200, 100, 4000);
        // The newest "No thanks" answers matter most.
        let excess = self.ignored_corrections.len().saturating_sub(1000);
        self.ignored_corrections.drain(..excess);
    }

    /// The language the mic side of a meeting is transcribed in.
    pub fn my_language(&self) -> &str {
        if self.my_meeting_language.is_empty() {
            &self.meeting_language
        } else {
            &self.my_meeting_language
        }
    }

    /// Whisper's prompt for meetings: what they're about, then the vocabulary.
    pub fn meeting_prompt(&self) -> String {
        self.meeting_prompt_with(None)
    }

    /// Like `meeting_prompt`, with the calendar event the meeting was started
    /// for added to the topic (subject, attendee names, a bit of the
    /// description; see `calendar::about`), all within the same 200 characters.
    pub fn meeting_prompt_with(&self, event: Option<&crate::calendar::Event>) -> String {
        let about = crate::calendar::about(&self.meeting_context, event, MEETING_CONTEXT_CHARS);
        format!("{about} {}", self.vocabulary_prompt()).trim().to_string()
    }

    /// Whisper's initial prompt; listing names and jargon biases it toward
    /// spelling them the way the user does.
    pub fn vocabulary_prompt(&self) -> String {
        let words: Vec<&str> = self.known_terms();
        if words.is_empty() {
            String::new()
        } else {
            format!("Vocabulary: {}.", words.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn my_language_follows_the_meeting_unless_set() {
        let mut s = Settings { meeting_language: "ja".into(), ..Settings::default() };
        assert_eq!(s.my_language(), "ja");
        s.my_meeting_language = "en".into();
        assert_eq!(s.my_language(), "en");
    }

    #[test]
    fn them_app_defaults_to_empty_and_round_trips() {
        let s = Settings::default();
        assert_eq!(s.meeting_them_app, "");
        let s = Settings { meeting_them_app: "brave".into(), ..s };
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["meetingThemApp"], "brave");
        let back: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(back.meeting_them_app, "brave");
        // A settings file from before this setting existed still loads.
        let mut old = serde_json::to_value(Settings::default()).unwrap();
        old.as_object_mut().unwrap().remove("meetingThemApp");
        assert_eq!(serde_json::from_value::<Settings>(old).unwrap().meeting_them_app, "");
    }
}
