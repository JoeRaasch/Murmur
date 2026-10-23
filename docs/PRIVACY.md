# Network and privacy

Every network request Murmur makes, when it happens and what it carries, checked against the code
(2026-10-22). The in-app version for users is Help → Privacy (`src/pages/help/content.tsx`,
`privacySections`); keep the two in step.

**Murmur's rule: nothing goes to the cloud automatically, ever.** Cloud requests happen only for a
feature the user turned on in Settings, or after they approved that one request. When a local
step can't run, Murmur stops and asks; it never falls back to the cloud.

How this list was made: every HTTP client in `src-tauri/src` (`reqwest` is the only one; the
frontend makes no `fetch` calls and loads no remote resources, fonts are bundled through
`@fontsource-variable/inter`). Search for `Client::builder`, `.get(` and `.post(` to re-check.
Only these files build clients: `components.rs`, `cloud.rs`, `calendar.rs` (internet) and
`whisper.rs` / `llm.rs` (localhost only). The internet clients use the Windows proxy settings
(reqwest's `system-proxy` feature), so they work behind a company proxy; the localhost clients
are built with `.no_proxy()` and never go through one.

There is no updater, telemetry, analytics or crash reporting (`Cargo.toml` has only the dialog
and single-instance plugins; `src/lib/report-errors.ts` reports to the local terminal log).

## 1. Component downloads (internet)

`components.rs` → `Manager::download` → `fetch`. Runs only when the user clicks Download
(setup or Settings → Components; command `download_components`). Never on startup.

| Component | URL host | Pinned in `specs()` |
|---|---|---|
| Speech engine (whisper.cpp b5454, CUDA or CPU) | `github.com/ggml-org/whisper.cpp/releases` | SHA-256 + size, plus a SHA-256 for every kept exe/DLL |
| Backup speech engine (whisper.cpp b5454 CPU build; NVIDIA PCs) | `github.com/ggml-org/whisper.cpp/releases` | SHA-256 + size, plus kept files |
| Speech model (`ggml-large-v3-turbo.bin`, `ggml-large-v3-turbo-q5_0.bin`, `ggml-large-v3.bin`, `ggml-medium.bin`, `ggml-small.bin`, `ggml-base.bin` or `ggml-tiny.bin`) | `huggingface.co/ggerganov/whisper.cpp` | SHA-256 + size |
| English speech model (Parakeet TDT 0.6B v2 int8) | `github.com/k2-fsa/sherpa-onnx/releases` | SHA-256 + size, plus kept files |
| Meeting models (Silero VAD, pyannote segmentation, CAM++) | `github.com/k2-fsa/sherpa-onnx/releases` | SHA-256 + size |
| Language model engine (llama.cpp b11757, CUDA or Vulkan) | `github.com/ggml-org/llama.cpp/releases` | SHA-256 + size, plus kept files |
| Translation model (TranslateGemma 4B Q4_K_M) | `huggingface.co/mradermacher/translategemma-4b-it-GGUF` | SHA-256 + size |
| Notes model (Qwen 3.8 27B UD-Q4_K_XL) | `huggingface.co/unsloth/Qwen3.8-27B-GGUF` | SHA-256 + size |
| Command model (Qwen 3.5 9B or 4B, Q4_K_M) | `huggingface.co/unsloth/Qwen3.5-9B-GGUF`, `huggingface.co/unsloth/Qwen3.5-4B-GGUF` | SHA-256 + size |
| Video & audio decoder (FFmpeg 9.0.2 essentials, Gyan Doshi's build) | `github.com/GyanD/codexffmpeg/releases` | SHA-256 + size, plus `ffmpeg.exe`'s own |
| Link reader (yt-dlp 2026.08.19) | `github.com/yt-dlp/yt-dlp/releases` | SHA-256 + size (from the release's `SHA2-256SUMS`) |

- `https_only(true)`; redirects (GitHub and Hugging Face both redirect to their file CDNs) are
  followed only to https, at most 10.
- Request headers: `User-Agent: Murmur`, and `Range: bytes=<n>-` when resuming a partial download. Nothing else about the user.
- The hardware check (`hardware.rs`) and the speed test (`speedtest.rs`) run entirely on the PC and send nothing anywhere.
- Size is checked against `Content-Length` up front and while streaming; the SHA-256 is checked
  before anything is unpacked or installed. A mismatch throws the file away.
- Timeouts: 20 s connect, 30 s per read.
- Files found locally ("Skipping the downloads" in `DISTRIBUTION.md`) are hashed the same way;
  nothing is downloaded for them. Engines and the meeting models (which Murmur itself reads) are
  copied into a private folder and hashed again there; big model files on a network drive are
  copied too. A big model used where it is has its size and change time recorded
  (`settings.modelChecks`); if either changes, it's hashed again before loading and refused if it
  no longer matches (`components::check_model`).

## 1b. Transcribing a link (internet)

`link.rs::download`, from `import_link`. Runs only when the user pastes a link and clicks
Transcribe. yt-dlp (the Link reader component) requests that page and its media from the site
itself (YouTube, Vimeo, …) as a browser would: the site sees the user's IP address and which
video. Nothing else about the user is sent: `--ignore-config`, `--no-plugin-dirs`,
`--no-cache-dir`, no cookies or browser sign-in, no `-U` self-update. Links are http(s) only;
`check_url` refuses `localhost` and literal addresses of this PC or the local network (loopback,
unspecified, link-local such as 169.254.x.x and fe80::, private 10/172.16/192.168, CGNAT 100.64/10,
IPv6 unique-local, and IPv4 written as IPv6). Host names are not resolved by Murmur: yt-dlp
resolves them, so a public name that points at a local address isn't caught. The sound is saved in the meeting's folder
(`<meeting>\download\`) and deleted once it's decoded; the meeting keeps the page address in
`meetings.source_url`. YouTube may also be asked for its player script to read the formats; with no
JavaScript runtime installed yt-dlp warns and uses the formats it can get without one.

## 2. Cloud model requests (internet)

`cloud.rs`. Endpoints, each with the user's own key from `secrets.rs`:

| Provider | Request | Key sent as |
|---|---|---|
| Claude | `POST https://api.anthropic.com/v1/messages` | `x-api-key` header |
| ChatGPT | `POST https://api.openai.com/v1/responses` (with `"store": false`) | Bearer header |
| Gemini | `POST https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent` | `x-goog-api-key` header (never in the URL) |

With a free Gemini key, Google may use what is sent to improve its products and people may review it; a paid (billing) key doesn't. Settings → Cloud AI says so next to the Gemini choice.

Polish (cloud or local) has a safety check: if the rewrite adds or drops too many words, the dictation is typed as heard. The default `polishStyle` is `light` (punctuation, capitals and um/uh only).

Only the provider selected in Settings → Cloud AI (`settings.cloud_provider`) is called. These
clients follow no redirects (`redirect::Policy::none()`), so the key headers can never be sent on
to another host.
Every `cloud::complete` call site:

| Caller | When it runs | What is sent |
|---|---|---|
| `polish.rs::polish`, from `lib.rs::process` | Dictation with **Polish** on and set to **cloud** (`polish_engine`; `polish_locally` sends nothing), or **Translate to English** on with Translation set to cloud | Dictated text (after replacements and spoken commands), foreground app name, `known_terms()` (dictionary words plus replacement spellings ≤ 40 chars without digits, `@` or newlines), snippet **triggers** (not their text). Failure pastes the raw text. |
| `meeting.rs` cloud translation worker (`cloud::complete` with the `translations` schema) | Meeting with Translate on and Translation = cloud | Batches of up to 8 non-English lines, plus up to 6 earlier lines as context |
| `meeting.rs::retranslate` | User edits a line in a translated meeting, Translation = cloud | That line's new text |
| `meeting.rs::what_did_i_miss` | User clicks **Send to …** in the recap panel (`what_did_i_miss { sendToCloud: true }`; refuses without it) | Last 2/3/5/10 minutes of transcript: times, speaker names, text, translations |
| `meeting.rs::write_notes` (cloud branch) | Notes = cloud, **or** the user clicked **Use … this time** after `LOCAL_NOTES_MISSING` (`regenerate_notes { cloudThisOnce: true }`) | Whole transcript: times, speaker names, text, translations |

Not sent to the cloud: audio (never), live drafts (translated locally only, `draft_loop`),
local notes with a missing model (error `LOCAL_NOTES_MISSING` instead of a fallback).

Model listing: `cloud::list_models` (`list_cloud_models` command), called by `ModelSelect` in
`src/components/cloud.tsx` when Settings is open and a key is saved. `GET` on
`api.anthropic.com/v1/models`, `api.openai.com/v1/models` or
`generativelanguage.googleapis.com/v1beta/models`; carries only the key. Saving a key
(`set_api_key`) makes no request.

## 2b. Calendar feed (internet, only with a link saved)

`calendar.rs::download`: `GET` on the published-calendar ICS link the user pasted in Settings →
Meetings → Calendar (Outlook: `outlook.office365.com/owa/calendar/…/calendar.ics`). Only https
(`webcal://` is read as https; `http://` and anything else are refused). Carries nothing but the
link itself and a `Murmur/<version>` user agent. Runs when the link is saved (`set_calendar_link`,
which reads it once to check it), when the user clicks refresh (`refresh_calendar`), and every
15 minutes while Murmur runs (`calendar::start`), never without a link. 30 s timeout, 30 MB cap.
Error messages never contain the link (`reqwest::Error::without_url`).

The link is a secret (anyone holding it can read the calendar): it's stored in `api-keys.bin`
under `"calendar"` (no environment-variable fallback) and the UI only gets
`host/…last4` (`calendar::mask`). Events stay in memory; the subject and invited names of the
event a meeting was recorded for are saved in `meeting_calendar` with that meeting.
None of it is sent to a cloud model: the subject, names and description go only into the local
whisper prompt. (A name the user picks for a speaker becomes part of the transcript, like any
typed name, and goes wherever the transcript goes.)

## 2c. Problem reports (browser, only when the user clicks)

`report.rs`, commands `problem_details` and `open_report`. **Report a problem** / **Suggest a
feature** at the bottom of Help open `https://github.com/JoeRaasch/murmur/issues/new` in the
default browser (`ShellExecuteW`; `report::open` refuses any other address). A problem report
carries a `details` query parameter with: Murmur version, Windows version and build, the graphics
card and memory summary, the hardware tier, and the dictation engine (Whisper with the model file
name, or Parakeet). No transcripts, dictation, names, folders or keys. Murmur makes no request
itself: the browser loads the form, and nothing reaches GitHub (publicly) unless the user submits it.

## 3. Local helper servers (localhost only)

| Server | Started in | Listens on | Protection |
|---|---|---|---|
| `whisper-server.exe` | `whisper.rs::start` | `127.0.0.1:<free port>` (`child::free_port`) | Random 24-byte secret as the URL path prefix (`--request-path /<secret>`; whisper-server has no API key option) |
| `llama-server.exe` (translator and notes) | `llm.rs::launch` | `127.0.0.1:<free port>` | Random 24-byte secret as `--api-key`; every request, `/health` included, sends it as a Bearer token |

Secrets come from `child::secret` (`BCryptGenRandom`), new on every launch. Both servers are
children in a job object (`child.rs`), so they end with Murmur. Requests Murmur makes to them:
`/health` and `/inference` under the secret prefix (whisper); `/health`, `/tokenize` and
`/v1/chat/completions` (llama). These clients ignore proxy settings (`.no_proxy()`).

## 4. Other local data access (no network)

- **Learning from corrections** (`learn.rs`): UI Automation read-back of the text box that got
  the paste, for 60 s, polling every 1.5 s, while that window stays in front. Skips password
  fields, terminals (`TERMINALS`) and password managers (`PASSWORD_MANAGERS`). Text is kept in
  memory only. VS Code's integrated terminal can't be told apart from the editor (same process),
  so it's treated as the editor.
- **Clipboard** (`paste.rs`): every paste puts the text on the clipboard marked
  `CanIncludeInClipboardHistory=0`, `CanUploadToCloudClipboard=0` and
  `ExcludeClipboardContentFromMonitorProcessing`, presses Ctrl+V, then puts back what was there
  (with the same three markers). If what was there carries `ExcludeClipboardContentFromMonitorProcessing`
  (password managers set it on a copied password), it is **not** put back: the clipboard is left
  empty, so the password manager's own auto-clear still works. Text pasted into a terminal never
  contains a line break or tab (they become spaces), since a line break would run the command.
- **Command Mode** (`command.rs`): reads the selection with UI Automation first. Only apps
  without it get the Ctrl+C fallback (`paste::copy_selection`); the clipboard is then restored
  (or emptied) at once, but the app's own copy happened outside Murmur and Windows clipboard
  history (Win+V) may already have recorded it; that entry can't be removed afterwards. History
  stores the spoken instruction and the result (`raw_text` = `"Command Mode: " + instruction`),
  never the selected text.
- **Call detection** (`callwatch.rs`): polls WASAPI capture sessions for which processes use a
  mic. Reads process names only.
- **Finding models already on the PC** (`local_models.rs`, when setup's Components step or
  Settings → Components opens): lists the model folders of LM Studio, the Hugging Face cache,
  Ollama (its manifests, to find the model blob), GPT4All, Jan and Murmur's own components
  folder, and reads the first few MB of each `.gguf` file there (the GGUF header with the
  model's name). No network; skips links, junctions and network drives; stops after 8 s or
  40,000 entries. Nothing is copied or sent anywhere. A file the user then chooses is read once
  in full to record its SHA-256 in settings (`modelChecks`, with `chosen: true`).

## 5. Stored data

| What | Where | Code |
|---|---|---|
| Settings (dictionary, replacements, snippets in plain JSON) | `%APPDATA%\com.joeraasch.murmur\settings.json` | `settings.rs`, `lib.rs` setup |
| API keys and the calendar link, DPAPI-encrypted for the Windows account (entropy `"Murmur API keys v1"`); UI only gets the last four characters (calendar: host + last four). A file that can't be decrypted (another PC or account) is renamed `api-keys.bin.unreadable-<time>` before the next save, never overwritten. Release builds never read keys from environment variables; debug builds fall back to `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY` | `%APPDATA%\com.joeraasch.murmur\api-keys.bin` | `secrets.rs` |
| History, meetings, lines, notes, speaker names, each meeting's calendar subject and invited names, Command Mode instructions (not the selected text) | `%LOCALAPPDATA%\com.joeraasch.murmur\murmur.sqlite` (not in the roaming profile; older versions' `%APPDATA%` copy is moved there once, checked, and the old file renamed `murmur.sqlite.moved-to-local`) | `store.rs`, `store/migrate.rs` |
| A link's address (`meetings.source_url`) | `murmur.sqlite` | `store.rs`, `import.rs` |

| Voice prints of people the user named in meetings (CAM++ speaker embeddings, 192 numbers per person per meeting, worked out on this PC from `them.wav`; never sent anywhere; kept after a meeting is deleted, until Forget in Settings) | same database: `voice_prints`, `voice_aliases`, `voice_forgotten`, `meeting_recognised`, `voice_learned` | `voices.rs`, `store/voices.rs` |
| Meeting audio, `me.wav` + `them.wav` per meeting, folders created private (`components::ensure_dir`) | `settings.meeting_audio_dir`, default `%LOCALAPPDATA%\Murmur\meetings` | `meeting.rs` |
| Engines and models | `settings.components_dir`, default `%LOCALAPPDATA%\Murmur\components` | `components.rs` |

`MURMUR_PROFILE_DIR` (dev only) moves the settings, keys and database elsewhere. Release builds
remove `WEBVIEW2_*` environment variables at startup, so nothing can start Murmur with WebView2
remote debugging on. Deleting a
meeting deletes its audio folder; uninstalling leaves all of the above. Settings → Speech engine can move an unused downloaded model size to the Windows Recycle Bin (`components.rs::remove_variant`; never the size in use, never a file the user chose, only on a local hard drive; Windows asks first if it would delete the file for good). The idle unload (`speechIdleMinutes`) only frees memory and touches no files.

Settings → Start fresh (`erase.rs`, `erase_everything`) erases all of the above at the user's
request, after two confirmations: each meeting's `me.wav`/`them.wav` (and a leftover link
download) from the folder recorded for it, then the Recordings folder only if empty; with "Keep
downloaded models" unticked, the files Murmur installed in its components folder (`components::layout`;
never a `modelChecks` file used in place, nothing on a network drive, nothing through a link);
then, at the restart and before anything opens them, `settings.json` (+ `.bak`), `api-keys.bin`
(+ `.unreadable-*`), `murmur.sqlite` (+ `-wal`, `-shm`, the roaming `.moved-to-local` copies) and
the WebView2 profile (`%LOCALAPPDATA%\com.joeraasch.murmur\EBWebView`). Only names Murmur writes are
deleted, and a guard refuses drive roots, the user profile and its usual folders, the app data
roots, Windows and Program Files. With models kept, the new `settings.json` holds only the
component paths and `modelChecks`.

## Checklist for new features

- A new HTTP call goes in this file and in `privacySections`.
- Cloud use needs either a setting the user turned on or a per-request OK in the UI, enforced
  in the backend (like `what_did_i_miss`'s `send_to_cloud`), not only in the UI.
- No automatic fallback from a local step to the cloud.
