//! Runs whisper.cpp's `whisper-server` as a hidden child process with the model
//! kept loaded on the GPU, and sends it WAV clips over localhost.

use std::path::Path;
use std::process::Child;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use reqwest::blocking::{multipart, Client};
use serde::Deserialize;

use crate::child;

pub struct Whisper {
    child: Mutex<Option<Child>>,
    /// `http://127.0.0.1:<port>/<secret>`; empty when not running.
    base: Mutex<String>,
    /// Held for a whole start, so two restarts can't kill each other's server.
    lifecycle: Mutex<()>,
    /// What the server was started with (see `running_with`).
    running: Mutex<Option<(String, String, bool)>>,
    /// When it last started or transcribed, for the idle unload.
    last_used: Mutex<Instant>,
    client: Client,
}

/// Processor threads for whisper-server. On the processor that's one per
/// physical core (hyper-threads only slow it down), up to 8; on a GPU the
/// processor only feeds the card.
fn threads(gpu: bool, hw: &crate::hardware::Hardware) -> u32 {
    if gpu {
        hw.logical_cores.clamp(1, 8)
    } else {
        hw.physical_cores.clamp(1, 8)
    }
}

#[derive(Deserialize)]
struct InferenceResponse {
    text: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    segments: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    #[serde(default)]
    no_speech_prob: f32,
}

pub struct Heard {
    pub text: String,
    /// Detected (or forced) language as whisper names it, e.g. "english", "japanese".
    pub language: Option<String>,
    /// Highest per-segment no-speech probability; high means likely a hallucination.
    pub no_speech: f32,
}

impl Heard {
    pub fn is_english(&self) -> bool {
        is_english(self.language.as_deref(), &self.text)
    }
}

/// Whether text needs no translation into English. Whisper's language label
/// can say "english" for a clip that mixes languages while the text itself
/// came out in Japanese, so the script of the text has the final say.
pub fn is_english(language: Option<&str>, text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let non_latin = text.chars().filter(|c| c.is_alphabetic() && !c.is_ascii()).count();
    if letters > 0 && non_latin * 3 > letters {
        return false;
    }
    language.is_none_or(|l| l.eq_ignore_ascii_case("english") || l.eq_ignore_ascii_case("en"))
}

impl Whisper {
    pub fn new() -> Self {
        Self {
            child: Mutex::new(None),
            base: Mutex::new(String::new()),
            lifecycle: Mutex::new(()),
            running: Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            client: Client::builder()
                .timeout(Duration::from_secs(120))
                // Localhost only: never through the system proxy.
                .no_proxy()
                .build()
                .expect("http client"),
        }
    }

    pub fn is_running(&self) -> bool {
        let mut child = self.child.lock();
        match child.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// Starts the server and blocks until it answers or 60 s pass. `progress`
    /// gets a 0–1 estimate of how far loading has got, with a step label.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn start(&self, server_exe: &str, model: &str, progress: &dyn Fn(f32, &'static str)) -> Result<()> {
        self.start_on(server_exe, model, crate::components::is_gpu_engine(server_exe), progress)
    }

    /// `start`, saying whether the build runs on the graphics card (this
    /// changes what the steps say and how many processor threads it gets).
    pub fn start_on(&self, server_exe: &str, model: &str, gpu: bool, progress: &dyn Fn(f32, &'static str)) -> Result<()> {
        progress(0.0, "Starting the speech engine");
        let _guard = self.lifecycle.lock();
        self.stop();
        if !Path::new(model).exists() {
            bail!("Speech model not found at {model}");
        }
        crate::components::check_model(model)?;
        let port = child::free_port()?;
        // whisper-server has no API key, and it allows any web origin and a
        // /load endpoint that swaps the model. A secret path prefix keeps web
        // pages (which can reach localhost) from finding any of it.
        let secret = child::secret()?;
        let threads = threads(gpu, &crate::hardware::current().hardware);
        let args: Vec<String> = [
            "-m", model, "--host", "127.0.0.1", "--port", &port.to_string(),
            "--request-path", &format!("/{secret}"),
            // -sns suppresses non-speech tokens, which cuts down invented "Thank you."-style lines.
            "-fa", "-sns", "-t", &threads.to_string(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        crate::components::may_run(server_exe)?;
        *self.child.lock() = Some(child::spawn_hidden(server_exe, &args)?);
        let base = format!("http://127.0.0.1:{port}/{secret}");
        *self.base.lock() = base.clone();
        let (loading, warming) = if gpu {
            ("Loading the speech model onto your GPU", "Warming up the GPU")
        } else {
            ("Loading the speech model", "Warming up the speech engine")
        };

        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(60) {
            if !self.is_running() {
                self.base.lock().clear();
                bail!("whisper-server exited during startup");
            }
            // Loading usually takes ~2 s; ease toward 90% so the bar keeps moving
            // without claiming to be done.
            let t = started.elapsed().as_secs_f32();
            progress(0.9 * (1.0 - (-t / 1.2).exp()), loading);
            let ok = self
                .client
                .get(format!("{base}/health"))
                .timeout(Duration::from_millis(500))
                .send()
                .map(|r| r.status().is_success())
                .unwrap_or(false);
            if ok {
                progress(0.95, warming);
                // A GPU build can load and still fail on its first clip (out of
                // graphics memory, a driver problem): that counts as not starting.
                if let Err(e) = self.warm_up() {
                    self.stop();
                    bail!("the speech engine loaded but couldn't transcribe: {e}");
                }
                *self.running.lock() = Some((server_exe.to_string(), model.to_string(), gpu));
                *self.last_used.lock() = Instant::now();
                progress(1.0, "Speech engine ready");
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        self.stop();
        bail!("whisper-server did not become ready")
    }

    /// What the running server was started with: (engine, model, on the GPU).
    pub fn running_with(&self) -> Option<(String, String, bool)> {
        if self.is_running() { self.running.lock().clone() } else { None }
    }

    /// The first CUDA inference is ~4x slower than the rest, so run one on silence.
    fn warm_up(&self) -> Result<()> {
        let silence = vec![0.0f32; crate::audio::TARGET_RATE as usize];
        let wav = crate::audio::encode_wav(&silence)?;
        self.transcribe(wav, "en", "").map(|_| ())
    }

    pub fn stop(&self) {
        self.base.lock().clear();
        *self.running.lock() = None;
        if let Some(mut child) = self.child.lock().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Counts as a use, for the idle unload.
    pub fn touch(&self) {
        *self.last_used.lock() = Instant::now();
    }

    /// How long since it last started or transcribed.
    pub fn idle_for(&self) -> Duration {
        self.last_used.lock().elapsed()
    }

    pub fn transcribe(&self, wav: Vec<u8>, language: &str, prompt: &str) -> Result<Heard> {
        *self.last_used.lock() = Instant::now();
        let base = self.base.lock().clone();
        if base.is_empty() {
            bail!("Speech engine is not running");
        }
        let audio = multipart::Part::bytes(wav).file_name("audio.wav").mime_str("audio/wav")?;
        let mut form = multipart::Form::new()
            .part("file", audio)
            .text("response_format", "verbose_json")
            .text("temperature", "0")
            .text("language", if language.is_empty() { "auto".to_string() } else { language.to_string() });
        if !prompt.is_empty() {
            form = form.text("prompt", prompt.to_string());
        }
        let resp = self
            .client
            .post(format!("{base}/inference"))
            .multipart(form)
            .send()
            .map_err(|e| anyhow!("Speech engine request failed: {e}"))?;
        if !resp.status().is_success() {
            bail!("Speech engine returned {}", resp.status());
        }
        let body: InferenceResponse = resp.json()?;
        Ok(Heard {
            text: body.text,
            language: body.language,
            no_speech: body.segments.iter().map(|s| s.no_speech_prob).fold(0.0, f32::max),
        })
    }
}

impl Drop for Whisper {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Joins whisper's line breaks and drops non-speech tags like `[BLANK_AUDIO]`.
pub fn tidy(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '[' => in_tag = true,
            ']' if in_tag => in_tag = false,
            _ if in_tag => {}
            _ => out.push(ch),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Titles whisper puts after an invented name ("Keynote Speaker, Ph.D.:").
const NAME_TITLES: &[&str] = &["Ph.D", "PhD", "M.D", "MD", "Jr", "Sr", "Esq", "MBA"];

/// Capitalised words that start ordinary sentences, so "Hey Team- wait" or
/// "Thank You:" are never taken for a name tag.
const NOT_NAMES: &[&str] = &[
    "I", "I'm", "I'll", "I've", "So", "And", "But", "Or", "Yeah", "Yes", "No", "Okay", "OK", "Oh", "Well", "Hey",
    "Hi", "Hello", "The", "This", "That", "These", "Those", "It", "It's", "We", "You", "They", "He", "She", "What",
    "Why", "How", "When", "Where", "Who", "Like", "Um", "Uh", "Right", "Thank", "Thanks", "Sorry", "Let", "Let's",
    "If", "Because", "Then", "Now", "Just", "Maybe", "Also", "Actually", "Please", "Good", "Great", "Sure", "Wait",
    "Note", "Step", "Question", "Answer", "Part", "Chapter", "Number", "Option", "Plan",
];

fn is_name_word(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_uppercase())
        && chars.all(|c| c.is_alphabetic() || c == '\'' || c == '-')
        && !word.ends_with('-')
        && !NOT_NAMES.contains(&word)
}

fn is_title(word: &str) -> bool {
    NAME_TITLES.contains(&word.trim_end_matches('.'))
}

/// How many words at the start of `words` form an invented speaker tag, if any.
fn tag_len(words: &[&str]) -> Option<usize> {
    for n in 1..=4.min(words.len()) {
        let (names, last) = (&words[..n - 1], words[n - 1]);
        if !names.iter().all(|w| is_name_word(w)) {
            return None;
        }
        // "Speaker One-" (one word alone is too likely to be speech). A bare colon isn't
        // taken: "Google Drive: we put it there" is speech, and whisper's tags with a
        // colon carry a title.
        if let Some(stem) = last.strip_suffix('-') {
            if n >= 2 && is_name_word(stem) {
                return Some(n);
            }
        }
        // "Keynote Speaker, Ph.D.:", "Keynote Speaker, Ph.D .:"
        if let Some(stem) = last.strip_suffix(',') {
            if !is_name_word(stem) {
                return None;
            }
            let title = *words.get(n)?;
            if let Some(core) = title.strip_suffix(':') {
                return is_title(core).then_some(n + 1);
            }
            let after = *words.get(n + 1)?;
            return (is_title(title) && (after == ":" || after == ".:")).then_some(n + 2);
        }
    }
    None
}

/// Whisper learned from captions that put the speaker's name before each line,
/// and on meeting audio it invents such names ("Speaker One- Yeah.",
/// "Panel Guest, Ph.D.: Um."). Removes those tags at the start of the text or
/// of a sentence. Speaker labels come from Murmur's own speaker tracking.
pub fn strip_name_tags(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut kept: Vec<&str> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let sentence_start = kept.last().is_none_or(|w| w.ends_with(['.', '?', '!']));
        if sentence_start {
            if let Some(n) = tag_len(&words[i..]) {
                i += n;
                continue;
            }
        }
        kept.push(words[i]);
        i += 1;
    }
    kept.join(" ")
}

#[cfg(test)]
mod tests {
    use super::strip_name_tags as strip;

    #[test]
    fn removes_invented_name_tags() {
        // The shapes of tag whisper invented on meeting audio.
        assert_eq!(strip("Panel Guest, Ph.D.: Uh,"), "Uh,");
        assert_eq!(strip("Speaker One- So it was a right balance, if anything."), "So it was a right balance, if anything.");
        assert_eq!(strip("Speaker One- Yeah."), "Yeah.");
        assert_eq!(
            strip("Studio Guest- In this way, we don't have to like mask them out."),
            "In this way, we don't have to like mask them out."
        );
        assert_eq!(strip("Keynote Speaker, Ph.D.: Like DNX HR. Keynote Speaker, Ph.D .: That's what it is."), "Like DNX HR. That's what it is.");
        assert_eq!(strip("Médico Invitado, M.D.: Um."), "Um.");
        assert_eq!(strip("Anyone? Caller Two- Yeah, I would say."), "Anyone? Yeah, I would say.");
        assert_eq!(strip("I'm trying to pull here. Front Desk- Let's put everything here."), "I'm trying to pull here. Let's put everything here.");
        assert_eq!(strip("Back Office- Yeah."), "Yeah.");
        assert_eq!(strip("Panel Guest, Ph.D.:"), "");
    }

    #[test]
    fn keeps_real_speech() {
        for text in [
            "Sorry, I said a lot of words, team.",
            "And some doesn't. So if the- Are you talking about the degrading thing?",
            "Hey Team- wait a second.",
            "Thank You: that was great.",
            "We went to Lake Town- no, the coast.",
            "Note: the render is done.",
            "Operator- can you hear me?",
            "Spider-Man is fine.",
            "Ask Tech Support, they know.",
            "It was Tech-Support, Ph.D. who said it.",
            "Google Drive: we put it there.",
            "Action Items: send the cut.",
        ] {
            assert_eq!(strip(text), text);
        }
    }
}
