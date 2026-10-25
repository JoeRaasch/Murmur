//! Cloud model client, shared by polish, translation, recaps and meeting
//! notes. Talks to Claude (Anthropic Messages API), ChatGPT (OpenAI Responses
//! API) or Gemini (Google generateContent) over raw HTTP; there are no
//! official Rust SDKs. The provider and its model come from Settings.

use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use reqwest::blocking::{Client, RequestBuilder};
use serde_json::{json, Value};

use crate::secrets;
use crate::settings::Settings;

pub struct Request<'a> {
    pub system: &'a str,
    pub user: String,
    pub max_tokens: u32,
    /// "low" for quick rewrites, "medium" or higher for notes.
    pub effort: &'a str,
    pub timeout: Duration,
    /// JSON Schema for structured output; the reply text is then valid JSON.
    pub schema: Option<Value>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Claude,
    OpenAi,
    Gemini,
}

impl Provider {
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "claude" => Some(Self::Claude),
            "openai" => Some(Self::OpenAi),
            "gemini" => Some(Self::Gemini),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::OpenAi => "ChatGPT",
            Self::Gemini => "Gemini",
        }
    }

    pub const ALL: [Provider; 3] = [Self::Claude, Self::OpenAi, Self::Gemini];
}

pub fn provider(settings: &Settings) -> Provider {
    Provider::parse(&settings.cloud_provider).unwrap_or(Provider::Claude)
}

fn model(settings: &Settings) -> &str {
    match provider(settings) {
        Provider::Claude => &settings.polish_model,
        Provider::OpenAi => &settings.openai_model,
        Provider::Gemini => &settings.gemini_model,
    }
}

pub fn api_key(settings: &Settings) -> Result<String> {
    let p = provider(settings);
    secrets::get(p.id()).ok_or_else(|| anyhow!("Add an API key for {} in Settings", p.name()))
}

/// Model ids go into URLs and request bodies; refuse anything odd.
fn check_model(model: &str) -> Result<()> {
    let ok = !model.is_empty() && model.len() <= 100 && model.chars().all(|c| c.is_ascii_alphanumeric() || "-._:".contains(c));
    if !ok {
        bail!("\"{model}\" isn't a valid model name");
    }
    Ok(())
}

/// One HTTP client for every cloud request, so each dictation reuses the
/// open connection instead of paying for DNS, TCP and TLS again. Every request
/// sets its own timeout (`RequestBuilder::timeout`, which also covers reading
/// the reply).
fn client() -> Result<&'static Client> {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    // No redirects: the API key headers must never be sent on to another host.
    let built = Client::builder().redirect(reqwest::redirect::Policy::none()).build()?;
    Ok(CLIENT.get_or_init(|| built))
}

pub fn complete(settings: &Settings, req: Request) -> Result<String> {
    let key = api_key(settings)?;
    let model = model(settings);
    check_model(model)?;
    let client = client()?;
    let text = match provider(settings) {
        Provider::Claude => claude(client, &key, model, req)?,
        Provider::OpenAi => openai(client, &key, model, req)?,
        Provider::Gemini => gemini(client, &key, model, req)?,
    };
    Ok(text.trim().to_string())
}

/// Sends the request and returns the JSON reply, or the provider's error message.
fn send(request: RequestBuilder, who: &str) -> Result<Value> {
    let resp = request.send()?;
    let status = resp.status();
    let value: Value = resp.json()?;
    if !status.is_success() {
        let message = value["error"]["message"].as_str().unwrap_or("request failed");
        bail!("{who} API {status}: {message}");
    }
    Ok(value)
}

fn claude(client: &Client, key: &str, model: &str, req: Request) -> Result<String> {
    let mut output_config = json!({ "effort": req.effort });
    if let Some(schema) = req.schema {
        output_config["format"] = json!({ "type": "json_schema", "schema": schema });
    }
    let mut body = json!({
        "model": model,
        "max_tokens": req.max_tokens,
        "output_config": output_config,
        "system": req.system,
        "messages": [{ "role": "user", "content": req.user }],
    });
    // Haiku has no server-side refusal fallback; the other current models do.
    let use_fallbacks = !model.starts_with("claude-haiku");
    if use_fallbacks {
        body["fallbacks"] = json!("default");
    }
    let mut request = client
        .post("https://api.anthropic.com/v1/messages")
        .timeout(req.timeout)
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .json(&body);
    if use_fallbacks {
        request = request.header("anthropic-beta", "server-side-fallback-2026-07-01");
    }
    let value = send(request, "Claude")?;
    match value["stop_reason"].as_str() {
        Some("refusal") => bail!("Claude declined this request"),
        Some("max_tokens") => bail!("Claude's reply was cut off"),
        _ => {}
    }
    Ok(value["content"]
        .as_array()
        .map(|blocks| blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect())
        .unwrap_or_default())
}

/// OpenAI's reasoning models take an effort level; older chat models reject it.
fn openai_reasons(model: &str) -> bool {
    ["gpt-5", "gpt-6", "o1", "o3", "o4"].iter().any(|p| model.starts_with(p))
}

fn openai(client: &Client, key: &str, model: &str, req: Request) -> Result<String> {
    let mut body = json!({
        "model": model,
        "instructions": req.system,
        "input": req.user,
        "max_output_tokens": req.max_tokens,
        "store": false,
    });
    if openai_reasons(model) {
        body["reasoning"] = json!({ "effort": req.effort });
    }
    if let Some(schema) = req.schema {
        body["text"] = json!({ "format": { "type": "json_schema", "name": "result", "schema": schema, "strict": true } });
    }
    let value = send(client.post("https://api.openai.com/v1/responses").timeout(req.timeout).bearer_auth(key).json(&body), "OpenAI")?;
    if value["status"] == "incomplete" {
        bail!("ChatGPT's reply was cut off ({})", value["incomplete_details"]["reason"].as_str().unwrap_or("incomplete"));
    }
    let mut text = String::new();
    for item in value["output"].as_array().into_iter().flatten().filter(|i| i["type"] == "message") {
        for part in item["content"].as_array().into_iter().flatten() {
            match part["type"].as_str() {
                Some("output_text") => text.push_str(part["text"].as_str().unwrap_or("")),
                Some("refusal") => bail!("ChatGPT declined this request"),
                _ => {}
            }
        }
    }
    Ok(text)
}

fn gemini(client: &Client, key: &str, model: &str, req: Request) -> Result<String> {
    let mut config = json!({ "maxOutputTokens": req.max_tokens });
    // Gemini 3 and later think by default; keep quick jobs quick.
    let numbered = model.strip_prefix("gemini-").and_then(|v| v.split(['.', '-']).next()).and_then(|v| v.parse::<u32>().ok());
    if req.effort == "low" && numbered.is_some_and(|v| v >= 3) {
        config["thinkingConfig"] = json!({ "thinkingLevel": "low" });
    }
    if let Some(schema) = req.schema {
        config["responseMimeType"] = json!("application/json");
        config["responseJsonSchema"] = schema;
    }
    let body = json!({
        "systemInstruction": { "parts": [{ "text": req.system }] },
        "contents": [{ "role": "user", "parts": [{ "text": req.user }] }],
        "generationConfig": config,
    });
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let value = send(client.post(url).timeout(req.timeout).header("x-goog-api-key", key).json(&body), "Gemini")?;
    if let Some(reason) = value["promptFeedback"]["blockReason"].as_str() {
        bail!("Gemini declined this request ({reason})");
    }
    let candidate = &value["candidates"][0];
    match candidate["finishReason"].as_str() {
        Some("MAX_TOKENS") => bail!("Gemini's reply was cut off"),
        Some("SAFETY" | "RECITATION" | "PROHIBITED_CONTENT" | "BLOCKLIST") => bail!("Gemini declined this request"),
        _ => {}
    }
    Ok(candidate["content"]["parts"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter(|p| p["thought"] != true)
                .filter_map(|p| p["text"].as_str())
                .collect()
        })
        .unwrap_or_default())
}

/// Text models the key can use, newest first where the API says, for the
/// model picker. Claude's short list is built into the UI.
pub fn list_models(provider: Provider) -> Result<Vec<String>> {
    let key = secrets::get(provider.id()).ok_or_else(|| anyhow!("Add an API key for {} first", provider.name()))?;
    let client = client()?;
    const TIMEOUT: Duration = Duration::from_secs(15);
    let mut models: Vec<String> = match provider {
        Provider::Claude => {
            let request = client
                .get("https://api.anthropic.com/v1/models?limit=100")
                .timeout(TIMEOUT)
                .header("x-api-key", &key)
                .header("anthropic-version", "2023-06-01");
            let value = send(request, "Claude")?;
            value["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(String::from)).collect()
        }
        Provider::OpenAi => {
            let value = send(client.get("https://api.openai.com/v1/models").timeout(TIMEOUT).bearer_auth(&key), "OpenAI")?;
            const NOT_TEXT: &[&str] = &["audio", "realtime", "image", "transcribe", "tts", "search", "embedding", "moderation", "codex"];
            let mut found: Vec<(i64, String)> = value["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| Some((m["created"].as_i64().unwrap_or(0), m["id"].as_str()?.to_string())))
                .filter(|(_, id)| (id.starts_with("gpt-") || id.starts_with('o')) && !NOT_TEXT.iter().any(|w| id.contains(w)))
                .collect();
            found.sort_by(|a, b| b.0.cmp(&a.0));
            found.into_iter().map(|(_, id)| id).collect()
        }
        Provider::Gemini => {
            let request = client.get("https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000").timeout(TIMEOUT).header("x-goog-api-key", &key);
            let value = send(request, "Gemini")?;
            const NOT_TEXT: &[&str] = &["embedding", "tts", "image", "live", "audio", "aqa", "veo", "imagen"];
            value["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| m["supportedGenerationMethods"].as_array().is_some_and(|g| g.iter().any(|g| g == "generateContent")))
                .filter_map(|m| m["name"].as_str()?.strip_prefix("models/").map(String::from))
                .filter(|id| id.starts_with("gemini-") && !NOT_TEXT.iter().any(|w| id.contains(w)))
                .collect()
        }
    };
    models.retain(|m| check_model(m).is_ok());
    models.dedup();
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn one_client_is_shared() {
        let a = client().unwrap() as *const Client;
        let b = client().unwrap() as *const Client;
        assert_eq!(a, b);
    }

    #[test]
    fn timeout_is_set_per_request() {
        let request = client().unwrap().get("https://example.invalid/").timeout(Duration::from_secs(7)).build().unwrap();
        assert_eq!(request.timeout(), Some(&Duration::from_secs(7)));
    }

    #[test]
    fn shared_client_does_not_follow_redirects() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let reply = "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream.write_all(reply.as_bytes()).unwrap();
        });
        let resp = client().unwrap().get(format!("http://{addr}/")).timeout(Duration::from_secs(5)).send().unwrap();
        assert_eq!(resp.status().as_u16(), 302);
        server.join().unwrap();
    }
}
