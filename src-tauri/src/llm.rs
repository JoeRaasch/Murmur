//! Local language models served by llama.cpp's `llama-server` (OpenAI-style
//! API on localhost). Used for live translation (TranslateGemma) and for
//! meeting notes (Qwen). Each `LocalLlm` owns one server process, loaded on
//! demand and unloaded when nothing needs it, to keep VRAM free.

use std::path::Path;
use std::process::Child;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use reqwest::blocking::Client;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::child;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelStatus {
    pub state: &'static str,
    pub message: Option<String>,
}

/// What a streamed chat reports as it goes.
pub enum Streamed<'a> {
    /// Tokens of the prompt read so far.
    Reading { done: u64, total: u64 },
    /// The next piece of the reply.
    Writing(&'a str),
}

pub struct LocalLlm {
    role: &'static str,
    app: AppHandle,
    child: Mutex<Option<Child>>,
    port: Mutex<u16>,
    /// Per-launch API key. llama-server allows any web origin by default, so
    /// without it a page in the user's browser could use or read the model.
    key: Mutex<String>,
    /// The GGUF currently loaded, so a settings change triggers a reload.
    model: Mutex<String>,
    status: Mutex<LocalModelStatus>,
    /// Serialises start/stop so two callers can't launch two servers.
    lifecycle: Mutex<()>,
    /// Bumped by every `stop`, so a load that began before it gives up.
    stops: AtomicU64,
    client: Client,
}

impl LocalLlm {
    pub fn new(role: &'static str, app: AppHandle) -> Self {
        Self {
            role,
            app,
            child: Mutex::new(None),
            port: Mutex::new(0),
            key: Mutex::new(String::new()),
            model: Mutex::new(String::new()),
            status: Mutex::new(LocalModelStatus { state: "stopped", message: None }),
            lifecycle: Mutex::new(()),
            stops: AtomicU64::new(0),
            // Localhost only: never through the system proxy.
            client: Client::builder().timeout(Duration::from_secs(600)).no_proxy().build().expect("http client"),
        }
    }

    pub fn status(&self) -> LocalModelStatus {
        self.status.lock().clone()
    }

    fn set_status(&self, state: &'static str, message: Option<String>) {
        let status = LocalModelStatus { state, message };
        *self.status.lock() = status.clone();
        let _ = self.app.emit("local-model", json!({ "role": self.role, "state": status.state, "message": status.message }));
    }

    pub fn is_running(&self) -> bool {
        match self.child.lock().as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)) && self.status.lock().state == "ready",
            None => false,
        }
    }

    /// True when `model` is loaded and answering, so `ensure` won't wait.
    pub fn is_loaded(&self, model: &str) -> bool {
        self.is_running() && *self.model.lock() == model
    }

    /// Loads `model` (no-op if it's already loaded) and blocks until the
    /// server answers. `context` is the context window in tokens.
    pub fn ensure(&self, server: &str, model: &str, context: u32) -> Result<()> {
        let stops = self.stops.load(Ordering::SeqCst);
        let _guard = self.lifecycle.lock();
        if self.stops.load(Ordering::SeqCst) != stops {
            bail!("The local {} model was stopped", self.role);
        }
        if self.is_running() && *self.model.lock() == model {
            return Ok(());
        }
        // Check before stopping, so a mistyped path doesn't take down a
        // working model mid-meeting.
        if !Path::new(model).exists() {
            bail!("Model not found at {model}");
        }
        crate::components::check_model(model)?;
        self.stop_locked();
        self.set_status("starting", None);
        match self.launch(server, model, context, stops) {
            Ok(()) => {
                *self.model.lock() = model.to_string();
                self.set_status("ready", None);
                Ok(())
            }
            Err(e) => {
                self.stop_locked();
                self.set_status("error", Some(e.to_string()));
                Err(e)
            }
        }
    }

    fn launch(&self, server: &str, model: &str, context: u32, stops: u64) -> Result<()> {
        let port = child::free_port()?;
        let key = child::secret()?;
        let mut args: Vec<String> = [
            "-m", model, "--host", "127.0.0.1", "--port", &port.to_string(),
            "--api-key", &key, "--no-slots",
            // No -ngl: llama.cpp b11757 fits the layers to the free graphics
            // memory itself (--fit is on by default, -ngl defaults to auto), so
            // a small card gets part of the model instead of failing to load.
            "-c", &context.to_string(), "-np", "1", "-fa", "on",
            // An 8-bit KV cache halves its VRAM at no noticeable quality cost.
            "-ctk", "q8_0", "-ctv", "q8_0",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        if is_translategemma(model) {
            // Its bundled template demands a structured message the server can't
            // produce, so use the plain Gemma template.
            args.extend(["--no-jinja", "--chat-template", "gemma"].map(String::from));
        }
        crate::components::may_run(server)?;
        *self.child.lock() = Some(child::spawn_hidden(server, &args)?);
        *self.port.lock() = port;
        *self.key.lock() = key.clone();

        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(240) {
            if self.stops.load(Ordering::SeqCst) != stops {
                bail!("The local {} model was stopped", self.role);
            }
            if let Some(c) = self.child.lock().as_mut() {
                if !matches!(c.try_wait(), Ok(None)) {
                    bail!("llama-server exited while loading; is there enough free VRAM?");
                }
            }
            let ready = self
                .client
                .get(format!("http://127.0.0.1:{port}/health"))
                .bearer_auth(&key)
                .timeout(Duration::from_millis(800))
                .send()
                .ok()
                .filter(|r| r.status().is_success())
                .is_some();
            if ready {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        bail!("llama-server did not finish loading")
    }

    /// Unloads the model. A load in progress is abandoned rather than waited
    /// for: its process is killed straight away and `launch` notices.
    pub fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
        if let Some(c) = self.child.lock().as_mut() {
            let _ = c.kill();
        }
        let _guard = self.lifecycle.lock();
        self.stop_locked();
    }

    fn stop_locked(&self) {
        let had = self.child.lock().is_some();
        if let Some(mut c) = self.child.lock().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        *self.port.lock() = 0;
        self.key.lock().clear();
        self.model.lock().clear();
        if had || self.status.lock().state != "stopped" {
            self.set_status("stopped", None);
        }
    }

    /// Waits up to `timeout` for a load another thread started.
    pub fn wait_ready(&self, timeout: Duration) -> bool {
        let started = Instant::now();
        while started.elapsed() < timeout {
            match self.status.lock().state {
                "ready" => return true,
                "error" | "stopped" => return false,
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    /// Number of tokens `text` takes for the loaded model.
    pub fn count_tokens(&self, text: &str) -> Result<usize> {
        let port = *self.port.lock();
        if port == 0 {
            bail!("The local {} model isn't loaded", self.role);
        }
        let value: Value = self
            .client
            .post(format!("http://127.0.0.1:{port}/tokenize"))
            .bearer_auth(self.key.lock().clone())
            .timeout(Duration::from_secs(60))
            .json(&json!({ "content": text }))
            .send()?
            .error_for_status()?
            .json()?;
        value["tokens"].as_array().map(Vec::len).ok_or_else(|| anyhow!("local model: no token count"))
    }

    /// Like `chat`, but streamed: `progress` hears how much of the prompt the
    /// model has read, then each piece of the reply as it's written.
    pub fn chat_stream(
        &self,
        messages: Value,
        max_tokens: u32,
        schema: Option<Value>,
        timeout: Duration,
        mut progress: impl FnMut(Streamed),
    ) -> Result<String> {
        let port = *self.port.lock();
        if port == 0 {
            bail!("The local {} model isn't loaded", self.role);
        }
        let mut body = json!({
            "messages": messages,
            "max_tokens": max_tokens,
            "temperature": 0.2,
            "chat_template_kwargs": { "enable_thinking": false },
            "stream": true,
            "return_progress": true,
        });
        if let Some(schema) = schema {
            body["response_format"] = json!({ "type": "json_schema", "json_schema": { "schema": schema } });
        }
        let resp = self
            .client
            .post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
            .bearer_auth(self.key.lock().clone())
            .timeout(timeout)
            .json(&body)
            .send()?;
        if !resp.status().is_success() {
            let value: Value = resp.json().unwrap_or_default();
            bail!("local model: {}", value["error"]["message"].as_str().unwrap_or("request failed"));
        }
        let mut text = String::new();
        for line in std::io::BufRead::lines(std::io::BufReader::new(resp)) {
            let line = line?;
            let Some(data) = line.strip_prefix("data: ") else { continue };
            if data.trim() == "[DONE]" {
                break;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(data) else { continue };
            if let Some(message) = chunk["error"]["message"].as_str() {
                bail!("local model: {message}");
            }
            let p = &chunk["prompt_progress"];
            if let (Some(done), Some(total)) = (p["processed"].as_u64(), p["total"].as_u64()) {
                progress(Streamed::Reading { done, total });
            }
            if let Some(piece) = chunk["choices"][0]["delta"]["content"].as_str() {
                text.push_str(piece);
                progress(Streamed::Writing(piece));
            }
        }
        if text.trim().is_empty() {
            bail!("local model returned no text");
        }
        Ok(text.trim().to_string())
    }

    /// One chat completion. `schema` constrains the reply to JSON.
    pub fn chat(&self, messages: Value, max_tokens: u32, schema: Option<Value>, timeout: Duration) -> Result<String> {
        let port = *self.port.lock();
        if port == 0 {
            bail!("The local {} model isn't loaded", self.role);
        }
        let mut body = json!({
            "messages": messages,
            "max_tokens": max_tokens,
            "temperature": 0.2,
            // Qwen-style models: answer directly instead of reasoning first.
            "chat_template_kwargs": { "enable_thinking": false },
        });
        if let Some(schema) = schema {
            body["response_format"] = json!({ "type": "json_schema", "json_schema": { "schema": schema } });
        }
        let resp = self
            .client
            .post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
            .bearer_auth(self.key.lock().clone())
            .timeout(timeout)
            .json(&body)
            .send()?;
        let status = resp.status();
        let value: Value = resp.json()?;
        if !status.is_success() {
            bail!("local model: {}", value["error"]["message"].as_str().unwrap_or("request failed"));
        }
        value["choices"][0]["message"]["content"]
            .as_str()
            .map(|s| s.trim().to_string())
            .ok_or_else(|| anyhow!("local model returned no text"))
    }

    /// Translates one line into English.
    pub fn translate(&self, model: &str, text: &str, language: Option<&str>) -> Result<String> {
        let messages = if is_translategemma(model) {
            json!([{ "role": "user", "content": translategemma_prompt(language_label(language, text), text) }])
        } else {
            json!([
                { "role": "system", "content": "Translate the user's text into natural, concise English. It is speech-to-text output; translate what the speaker most likely meant. Output only the translation." },
                { "role": "user", "content": text },
            ])
        };
        self.chat(messages, 400, None, Duration::from_secs(20))
    }
}

impl Drop for LocalLlm {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.lock().take() {
            let _ = c.kill();
        }
    }
}

fn is_translategemma(model: &str) -> bool {
    Path::new(model).file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("translategemma"))
        // A file the user chose may be named for its hash (an Ollama or Hugging Face blob).
        || crate::components::counts_as(model).as_deref() == Some("translategemma")
}

//// The prompt format TranslateGemma was trained on. Without a known source
/// language it's asked to work that out itself rather than being told a
/// wrong one.
fn translategemma_prompt(label: Option<(String, String)>, text: &str) -> String {
    match label {
        Some((name, code)) => format!(
            "You are a professional {name} ({code}) to English (en) translator. Your goal is to accurately convey the meaning and nuances of the original {name} text while adhering to English grammar, vocabulary, and cultural sensitivities. Produce only the English translation, without any additional explanations or commentary. Please translate the following {name} text into English:\n\n\n{text}"
        ),
        None => format!(
            "You are a professional translator into English (en). Work out the source language yourself. Your goal is to accurately convey the meaning and nuances of the original text while adhering to English grammar, vocabulary, and cultural sensitivities. Produce only the English translation, without any additional explanations or commentary. Please translate the following text into English:\n\n\n{text}"
        ),
    }
}

/// Whisper reports full language names ("japanese"); TranslateGemma's prompt
/// wants a display name and an ISO code. When whisper's label is missing or
/// says English for text that plainly isn't, guess from the script. None
/// when the language can't be told: the model then works it out (claiming
/// Japanese for, say, Russian made it translate badly).
fn language_label(language: Option<&str>, text: &str) -> Option<(String, String)> {
    let mut lang = language.unwrap_or("").trim().to_lowercase();
    if lang.is_empty() || lang == "english" || lang == "en" || lang == "auto" {
        let has = |range: std::ops::RangeInclusive<u32>| text.chars().any(|c| range.contains(&(c as u32)));
        lang = if has(0x3040..=0x30FF) {
            "japanese".into()
        } else if has(0xAC00..=0xD7AF) {
            "korean".into()
        } else if has(0x4E00..=0x9FFF) {
            "chinese".into()
        } else if has(0x0400..=0x04FF) {
            "russian".into()
        } else if has(0x0600..=0x06FF) {
            "arabic".into()
        } else {
            String::new()
        };
    }
    const KNOWN: &[(&str, &str, &str)] = &[
        ("japanese", "Japanese", "ja"), ("chinese", "Chinese", "zh"), ("korean", "Korean", "ko"),
        ("spanish", "Spanish", "es"), ("french", "French", "fr"), ("german", "German", "de"),
        ("portuguese", "Portuguese", "pt"), ("italian", "Italian", "it"), ("dutch", "Dutch", "nl"),
        ("russian", "Russian", "ru"), ("ukrainian", "Ukrainian", "uk"), ("polish", "Polish", "pl"),
        ("swedish", "Swedish", "sv"), ("danish", "Danish", "da"), ("norwegian", "Norwegian", "no"),
        ("finnish", "Finnish", "fi"), ("turkish", "Turkish", "tr"), ("arabic", "Arabic", "ar"),
        ("hindi", "Hindi", "hi"), ("vietnamese", "Vietnamese", "vi"), ("thai", "Thai", "th"),
        ("indonesian", "Indonesian", "id"), ("greek", "Greek", "el"), ("czech", "Czech", "cs"),
        ("hebrew", "Hebrew", "he"), ("romanian", "Romanian", "ro"), ("hungarian", "Hungarian", "hu"),
    ];
    KNOWN
        .iter()
        .find(|(name, _, code)| *name == lang || *code == lang)
        .map(|(_, name, code)| (name.to_string(), code.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_labels() {
        assert_eq!(language_label(Some("japanese"), "こんにちは"), Some(("Japanese".into(), "ja".into())));
        assert_eq!(language_label(Some("es"), "hola"), Some(("Spanish".into(), "es".into())));
        // Whisper said English, but the text is Korean.
        assert_eq!(language_label(Some("english"), "안녕하세요"), Some(("Korean".into(), "ko".into())));
        assert_eq!(language_label(None, "Привет"), Some(("Russian".into(), "ru".into())));
        assert_eq!(language_label(Some("swedish"), "hej"), Some(("Swedish".into(), "sv".into())));
        // Unknown: no guess (it used to say Japanese).
        assert_eq!(language_label(None, "bonjour tout le monde"), None);
        assert_eq!(language_label(Some("auto"), "hallo"), None);
        assert_eq!(language_label(Some("klingon"), "nuqneH"), None);
    }

    #[test]
    fn prompt_without_a_language_lets_the_model_decide() {
        let p = translategemma_prompt(None, "hallo");
        assert!(!p.contains("Japanese"));
        assert!(p.contains("Work out the source language"));
        assert!(translategemma_prompt(Some(("French".into(), "fr".into())), "salut").contains("French (fr)"));
    }
}
