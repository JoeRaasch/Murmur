# Murmur architecture

Notes for contributors. Read this first, then `docs/meeting-contract.md` (the backend ↔ UI
contract for meetings, settings and events), `docs/PRIVACY.md` (what leaves the PC and
when) and `docs/DISTRIBUTION.md` (what changes from PC to PC).

---

## What it is

Murmur is a Windows dictation app: hold a shortcut, speak, and the text is typed into
whatever app has focus. Speech recognition runs locally (whisper.cpp, on an NVIDIA GPU
when there is one). It also transcribes meetings (mic + computer audio), translates
lines into English as they come in, and writes meeting notes, either locally
(llama.cpp) or with a cloud model (Claude, ChatGPT or Gemini, with the user's own key).

## Stack

Tauri 2: a Rust backend in `src-tauri/src` and a React 19 + TypeScript + motion frontend
in `src`, rendered in WebView2. Three windows: `splash`, `main` and `overlay` (the
dictation pill).

## Building

You need Windows 10/11 x64, Node 24 with npm, Rust stable (MSVC toolchain) and the
WebView2 runtime (already on Windows 11).

```sh
npm ci
npx tsc --noEmit -p .                  # frontend types
npm test                               # frontend unit tests (search ranking, settings index)
(cd src-tauri && cargo test --lib)     # backend unit tests
npx tauri dev                          # hot-reloading dev build
npx tauri build                        # release exe + NSIS installer
```

Before the first build, stage the native DLLs in `src-tauri/native` (see "Native DLLs"
in the README). Close Murmur before `tauri build`, or its exe can't be replaced.
Outputs:

- `src-tauri/target/release/murmur.exe`
- `src-tauri/target/release/bundle/nsis/Murmur_<version>_x64-setup.exe`

Debug builds accept synthesized key presses when `MURMUR_ACCEPT_INJECTED=1` is set, so
scripts can drive the hotkey for end-to-end tests. Release builds always ignore them.

## Where things live at run time

| What | Where |
|---|---|
| Settings | `%APPDATA%\com.joeraasch.murmur\settings.json` |
| API keys and calendar link (DPAPI-encrypted) | `%APPDATA%\com.joeraasch.murmur\api-keys.bin` |
| History + meetings DB | `%LOCALAPPDATA%\com.joeraasch.murmur\murmur.sqlite` (moved from `%APPDATA%` once by `store::move_to_local`; the old file is renamed `.moved-to-local`) |
| Meeting audio | `%LOCALAPPDATA%\Murmur\meetings\<id>-<timestamp>\{me,them}.wav` by default (Settings → Recordings folder) |
| Engines and models | The components folder chosen in setup (default `%LOCALAPPDATA%\Murmur\components`) |

---

## Architecture map (backend, `src-tauri/src`)

| File | Job |
|---|---|
| `lib.rs` | App setup, `Core` state, every Tauri command, the dictation pipeline (`process`), the hotkey controller, startup/splash, window events |
| `hotkey.rs` | Low-level keyboard hook (WH_KEYBOARD_LL) on its own thread: push-to-talk combo, paste-last combo, shortcut recording, Win/Alt masking, stale-key handling, `window_key` |
| `paste.rs` | Clipboard + Ctrl+V insert, full-format clipboard snapshot/restore, one paste at a time, text cleaning |
| `rules.rs` | Spoken commands, replacements, snippets (pure functions, unit-tested) |
| `learn.rs` | Learning from corrections: UI Automation read-back after a paste, diff, filters |
| `cloud.rs` | Claude / OpenAI Responses / Gemini over raw HTTP, model listing |
| `secrets.rs` | DPAPI key store (keys never go to the UI, only "…abcd"). The `ANTHROPIC_API_KEY` / `OPENAI_API_KEY` / `GEMINI_API_KEY` environment fallback works in debug builds only. An undecryptable file is renamed `.unreadable-<time>` before a save |
| `polish.rs` | Cleanup/translation prompt for dictation |
| `command.rs` | Command Mode: read the selection (UIA, else Ctrl+C), rewrite it with the local command model, paste |
| `whisper.rs` | whisper-server lifecycle (per-launch secret URL path) + transcription |
| `parakeet.rs` | NVIDIA Parakeet (sherpa-onnx) as an alternative English engine for meetings |
| `llm.rs` | llama-server lifecycle (per-launch API key), interruptible `stop` |
| `meeting.rs` | Meeting mode: capture, VAD, transcription queue, echo filter, drafts, translation, finisher (speakers + notes) |
| `audio.rs`, `vad.rs`, `diarize.rs` | Capture/resample, Silero VAD, sherpa-onnx speaker tracking/diarization |
| `voices.rs`, `store/voices.rs` | Remembered voices: voice prints learned from named lines, matching (live, speaker pass, imports), Settings commands |
| `app_audio.rs` | Lists the Apps playing sound and records one as Them (Windows process loopback) |
| `callwatch.rs` | Detects other apps using the mic (offer to transcribe) |
| `components.rs` | First-run downloads; pinned SHA-256 per file; model sizes (`SPEECH_VARIANTS`, `COMMAND_VARIANTS`); resumable downloads (`.murmur-partial`); private install folders and protected ACLs |
| `hardware.rs` | What the PC has (DXGI adapters and their memory, NVIDIA driver version, RAM, physical cores, ARM, AVX2, nvcuda.dll via `GetSystemDirectoryW`), its tier and what suits it (`tier`, `recommend`, `assess`; pure and unit-tested) |
| `report.rs` | "Report a problem" / "Suggest a feature" (Help): builds the GitHub issue-form address with the version and PC details (no transcripts, names or folders) and opens it in the browser; refuses any other address |
| `speedtest.rs` | "Test speed": times a bundled 7 s SAPI-made English sentence (`resources/speed-test.wav`, compiled in) with the dictation engine in use |
| `settings.rs` | Settings with tolerant load/merge; `known_terms`, `limit`, `upgrade` |
| `erase.rs` | Start fresh: the erase-on-start marker, the deletion guard (no drive roots, profile, system folders or links), recordings, Murmur's own component files, and the files erased at the next start before anything opens them |
| `store.rs` | SQLite: history, meetings, lines |
| `store/search.rs` | Full-text search (FTS5 trigram, LIKE fallback) over meetings and history; its migration and triggers |
| `library.rs`, `export.rs`, `playback.rs` | Search/export/playback commands; Markdown, text, SRT, VTT formatting; the `murmur-audio` scheme that serves a meeting's mixed recording |
| `overlay.rs`, `chrome.rs`, `foreground.rs`, `sounds.rs`, `child.rs` | Pill window, title-bar colors, active-app name, chimes, child processes in a job object |
| `import.rs` | Transcribing an audio/video file into a meeting: ffmpeg or WAV decode → them.wav → VAD → whisper → speaker pass → notes |
| `link.rs` | Transcribing from a link: URL check, yt-dlp arguments, its progress/info lines, plain-language errors; the download then goes through `import.rs` |
| `calendar.rs` | Calendar link: published Outlook ICS feed (link in the DPAPI store), own ICS parser (time zones, recurrence), "meeting on now", whisper hint |
| `asr_bench.rs` | Dev-only, ignored test comparing Parakeet with whisper on a saved meeting |

The frontend lives in `src`: `App.tsx` and `pages/*` for the main window, `overlay.tsx`
for the pill, `splash.tsx` for startup, `lib/api.ts` for the typed command wrappers.

### The dictation pipeline

`lib.rs::process`: whisper (or Parakeet: `hear_dictation`, when `dictationEngine` is "parakeet" and the language is English or auto; it falls back to whisper) → `tidy` → `rules::replace` → `rules::spoken_commands` →
local translation or polish (local or cloud) → `rules::replace_again` (on model output)
→ `rules::expand_snippets` (only triggers the user actually said) → paste →
`learn::watch`. History's `raw_text` is the text before any model ("show original").

### Tauri commands: three places

Every Tauri command must be listed in **three** places, or it fails at run time:

1. `generate_handler!` in `lib.rs`
2. `COMMANDS` in `build.rs`
3. `allow-<name>` in `capabilities/main.json`

The splash and overlay windows have their own minimal capability files.

---

## Hard-won lessons (read before touching these areas)

1. **Murmur's own window hides all keys from keyboard hooks.** While the main window
   (Chromium/WebView2) has focus, *no* low-level hook on the PC gets *any* key, Murmur's
   included. This was confirmed with an independent low-level hook logger that records
   the foreground app. Re-registering the hook doesn't help. Fix: the page reports key
   codes (`src/lib/windowKeys.ts` → `window_key` command → `hotkey::window_key`), which
   run through the same handling without hiding or masking anything. Anything new that
   depends on the hook must also work through `window_key`, or it will break while
   Murmur is in front.
2. **`GetAsyncKeyState` reports nothing held to a background app.** Using it to detect
   stuck keys killed the shortcut entirely. Stale keys (releases missed during
   Ctrl+Alt+Del/Win+L) are detected by timing instead: a key silent for 5 s when a *new*
   key is pressed is treated as released (never on auto-repeats, so long holds are fine).
3. **Never emit a Tauri event while holding a lock that a listener takes.** `app.listen`
   handlers run synchronously on the emitting thread. `meeting-status` has a listener
   (`update_call_watch`) that reads the meeting status, so emitting it under the status
   lock deadlocked the finisher, and then deleting a meeting froze the window.
4. **Windows must be created after state is managed.** The windows are `create: false` in
   `tauri.conf.json` and built in `setup` after `manage()` *and* after the components
   manager is set. Otherwise a fast webview calls a command into missing state (blank
   window, or a panic in `components()`).
5. **Second drives are writable by all users by default** (a new NTFS drive grants
   Authenticated Users Modify). `components::tamper_warning` only *warns* (Settings →
   Speech engine); copying engines to a protected folder would put about 1 GB on C:, and
   refusing to run them would break Murmur. Network drives and links are hard-refused
   (`may_run`).
6. **settings.json can have a BOM** (hand edits). `Settings::load` strips it, and loads
   field by field so one bad value only resets that field (backup kept as `.bak`).
7. **`to_lowercase` can change byte length**, so never use its indices on the original
   string (use `to_ascii_lowercase` for tag stripping).
8. **"period" and "colon" are ordinary words.** Spoken punctuation for those two only counts
   where whisper heard a pause. See `rules.rs` tests for the cases that matter.
9. **Hook timing:** the hook callback must stay fast (Windows drops slow hooks). No I/O,
   locks only briefly, no COM. Work goes to the controller thread over a channel.
10. **Python in Git Bash:** `python - <<EOF` hangs (stdin); use `python -c "…" </dev/null`
    or a script file. `sed` with `\c` in replacement text writes control characters; use
    an editor for anything with backslashes.
11. **Recording one App (process loopback, `app_audio.rs`).** What cost time to find out:
    `GetMixFormat` isn't supported on this kind of stream, so we choose the format ourselves
    (48 kHz, 32-bit float, stereo) and `Initialize` accepts it. Windows sends *no* packets while
    the App is silent, so the pump pads the gap with silence (`silence_to_fill`, shared with the
    meeting streams) or Them's timeline falls behind the clock. A parent process id can be reused
    after the parent exits, so the climb to an App's top-level process only trusts a parent that
    was created before its child (creation time from `GetProcessTimes`). And a browser's stream
    holds *every* tab's sound, not just the call's; the picker says so. The activation parameters
    handed to `ActivateAudioInterfaceAsync` live on the heap, owned by the completion handler, so
    a late callback after our timeout never reads freed stack.

---

## Testing and debugging

- **Unit tests:** `(cd src-tauri && cargo test --lib)` for the backend (rules, learning
  filters, calendar parsing, export formats, search, voices and more), `npm test` for
  the frontend, `npx tsc --noEmit -p .` for types. Add tests for any text-rule change;
  they've caught most bugs. A few tests are `#[ignore]`d because they need real
  recordings or downloaded models; each says which environment variables it reads.
  `audio::tests::mic_start_timing` (`cargo test --lib mic_start_timing -- --ignored --nocapture`)
  measures how fast the microphone starts.
- **Drive the real UI:** start a **debug** build with
  `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223` (release builds remove
  every `WEBVIEW2_*` variable at startup, `lib.rs::drop_webview_overrides`, so CDP only works on
  debug builds), then
  `node tools/dev/cdp.mjs 9223 url=http://tauri.localhost/ shot out.png` (screenshot) or
  `... eval "<js>"`. In `eval`, `window.__TAURI_INTERNALS__.invoke(cmd, args)` calls
  backend commands directly. Restart normally afterwards, without the port.
- **Keyboard problems:** compare what Murmur did with an independent low-level hook that
  logs modifier keys and the foreground app. The newest hook is called first, so start
  order matters when comparing.
- **Hung window:** `Get-Process … Responding` itself hangs when the UI thread is stuck.
  Reason from locks (see lesson 3).

## Hardware tiers

`hardware::current()` probes once per run and caches an `Assessment` (sent to the UI inside
`ComponentsStatus.hardware`). Tiers, in the order they're tested:

| Tier | Rule | Recommends |
|---|---|---|
| `very-low` | ARM, under ~7.4 GB RAM, or ≤2 physical cores | Whisper base or Parakeet, everything else cloud, no meeting drafts, a warning |
| `low-nvidia` | NVIDIA with CUDA and < 5.8 GB VRAM, or a known driver older than 551 | Turbo q5_0 on CUDA, the CPU backup engine; translation, polish and notes cloud |
| `mid` | NVIDIA 5.8–11.8 GB | Turbo on CUDA, TranslateGemma, the 4B command model; notes cloud |
| `high` | NVIDIA ≥ 11.8 GB | Turbo, TranslateGemma, 9B command model; notes local only with ≥ 22 GB |
| `igpu` | AMD/Intel (or NVIDIA without nvcuda.dll) and ≥ 15.5 GB RAM | Parakeet (English) or Whisper small on the CPU; TranslateGemma through llama.cpp's Vulkan build |
| `cpu` | anything else | As `igpu`, translation cloud; meeting drafts every 4 s |

The recommendation only pre-selects components in setup and, on a first setup, sets the
dictation/translation/polish/notes engines; nothing changes for an existing install. Settings
keep working unchanged: `speechModel` and `commandModelSize` are empty for them, which means
"whatever `modelPath`/`commandModel` points at".

Speech engine start (`lib.rs::start_whisper`): the GPU build is started (it must also pass a
warm-up clip); if it fails and `whisperServerCpu` is installed, the CPU build takes over and the
status says so; otherwise the error carries `fix: "download-cpu-engine"`. whisper-server gets
one thread per physical core on the processor (up to 8). llama-server no longer gets `-ngl 99`:
b11757 fits layers to free VRAM itself (`--fit` on, `-ngl auto` by default).

whisper.cpp b5454 has no Windows Vulkan build (only CPU, BLAS/OpenBLAS, CUDA 11.8/12.4, and ARM64
CPU/OpenCL-Adreno), so AMD/Intel PCs run speech on the processor; only llama.cpp uses Vulkan.
