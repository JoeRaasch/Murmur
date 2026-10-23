# Notes for coding agents

You've been pointed at Murmur, to answer questions about how it works or to fix or improve it.
This file gets you up to speed. For questions about using the app, go straight to
`docs/USER_GUIDE.md`. Before changing code, read all of this file, then the documents it
points to for the area you're working on.

## What Murmur is

A Windows dictation app. The user holds a shortcut, speaks, and the text is typed into
whatever app has focus. Speech recognition runs on the user's own PC (whisper.cpp, or NVIDIA
Parakeet for English). It also records and transcribes meetings (microphone plus computer
audio), translates lines into English as they arrive, writes meeting notes, and rewrites
selected text by voice (Command Mode). Translation, notes and Command Mode run locally
through llama.cpp, or with a cloud model (Claude, ChatGPT or Gemini) using the user's own
API key.

The people using it are mostly not developers. Many run it on ordinary laptops with no
NVIDIA graphics card, so Murmur detects the hardware and picks models to fit
(`hardware.rs`; "Hardware tiers" in `docs/ARCHITECTURE.md`).

**Stack:** Tauri 2. Rust backend in `src-tauri/src`, React 19 + TypeScript + motion frontend
in `src`, rendered in WebView2. Three windows: `splash`, `main` and `overlay` (the dictation
pill).

## Read next

| Document | When |
|---|---|
| `docs/USER_GUIDE.md` | Questions about **using** Murmur: shortcuts, settings, meetings, components, privacy. It's the in-app Help and Privacy pages in one file, so answer from it rather than guessing from code. |
| `docs/ARCHITECTURE.md` | Always, before changing code. Build steps, file map, the dictation pipeline, hard-won lessons, testing. |
| `docs/meeting-contract.md` | Any change to Tauri commands, events, settings or the types the UI receives. |
| `docs/PRIVACY.md` | Anything that touches the network, stored data, the clipboard or other apps' text. |
| `docs/DISTRIBUTION.md` | Installing, components, models, or anything that differs from PC to PC. |
| `README.md` | What users see and are told. |

## Build and check

```sh
npm ci
npx tsc --noEmit -p .                  # frontend types
npm test                               # frontend unit tests
(cd src-tauri && cargo test --lib)     # backend unit tests
(cd src-tauri && cargo build)          # also validates the capability files
npx tauri build                        # release exe + NSIS installer
```

The first build needs the native DLLs staged in `src-tauri/native` ("Native DLLs" in the
README). All four checks must pass before you call a change done.

## Rules that keep Murmur safe

These aren't style preferences. Each one protects users or fixes a bug that was hard to find.

**Privacy**
- Nothing goes to the cloud automatically. A cloud request happens only for a feature the
  user switched to the cloud, or after they approved that one request. Enforce it in the
  backend, not only the UI. When a local step can't run, stop and ask; never fall back to
  the cloud on your own.
- Every new network request goes in `docs/PRIVACY.md` and in the in-app Help → Privacy
  (`privacySections` in `src/pages/help/content.tsx`). Keep the two in step.
- No telemetry, analytics, crash reporting or automatic update checks.
- Never store or log keystrokes. The keyboard hook keeps only which keys are down.
- Text read from other apps (learning from corrections, Command Mode) never comes from
  password fields, terminals or password managers.
- API keys and the calendar link live only in the DPAPI store (`secrets.rs`). The UI only
  ever receives the last four characters.

**Downloads and engines**
- Every downloaded component is pinned to a SHA-256 and a size in `components.rs`. Take
  hashes from the publisher (for Hugging Face, the API's `lfs.oid`; for GitHub, the release
  asset); never make one up. If you can't verify a file, leave it out.
- Engines run only from Murmur's private, permission-protected folder, and never from
  network drives or through links.

**Code**
- A new Tauri command goes in three places: `generate_handler!` in `lib.rs`, `COMMANDS` in
  `build.rs`, and `allow-<name>` in `capabilities/main.json`.
- Never emit a Tauri event while holding a lock that a listener also takes. Listeners run on
  the emitting thread, and this has frozen the app before.
- The keyboard hook callback must stay fast: no I/O, no COM, locks only briefly. Send work
  to the controller thread.
- While Murmur's own window has focus, Windows hides keys from every low-level hook. Any
  feature that relies on the hook must also work through `window_key`.
- Release builds must not load anything remote. The CSP is strict and the frontend makes no
  `fetch` calls.

## Testing without harming anyone's data

- Debug builds use the same settings, history and keys as the user's installed Murmur. Before
  running `npx tauri dev`, set `MURMUR_PROFILE_DIR` to an empty scratch folder. It works only
  in debug builds and moves the settings, keys and database there.
- Only one Murmur runs at a time (single-instance). Don't close the user's running copy
  without asking.
- Synthetic key presses are ignored unless `MURMUR_ACCEPT_INJECTED=1` is set (debug builds
  only).
- To look at the UI, run the dev build with
  `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223` and use
  `tools/dev/cdp.mjs` to take screenshots of Murmur's own window or evaluate JavaScript.
  Release builds remove that variable on purpose. Take screenshots of Murmur's window only,
  never of the user's whole screen.
- Look at the screens you changed (light and dark) before handing work back.

## What not to commit

- Real transcripts, meeting titles, people's names, calendar entries, dictation samples,
  recordings or screenshots of someone's own data. Tests and examples use neutral labels
  ("Speaker One", "Host", "Weekly sync"), not names.
- Keys, ICS links, `.env` files, databases, WAV/MP3 files, model files, or the staged DLLs
  (`.gitignore` covers most of these).

## Style

- Rust: plain `anyhow` errors with sentences a user can read, since many reach the UI.
  Prefer pure, unit-tested functions for parsing and rules (see `rules.rs`, `calendar.rs`,
  `hardware.rs`).
- UI: match the existing look. Use the tokens in `src/styles`, `lucide-react` icons, and
  short purposeful `motion` animations. Always show what the user is waiting on (progress,
  sizes, time left).
- Writing in the UI and docs: plain, friendly English for non-developers. Say what happened
  and what to do next.
- Settings rows get an id in `src/lib/settingsIndex.ts`; `npm test` fails if a row and the
  index disagree.
- When a feature changes, update its Help topic in `src/pages/help/content.tsx` (every claim
  there was checked against the code), then run `npm run user-guide` to rebuild
  `docs/USER_GUIDE.md`. `npm test` fails if the guide is out of date. Never edit the guide by
  hand.
