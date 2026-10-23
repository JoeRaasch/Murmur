<p align="center">
  <img src="docs/images/banner.png" alt="Murmur: hold a key, talk, and it types for you. Voice dictation and meeting notes for Windows; speech recognition runs on your own PC." width="100%">
</p>

<p align="center">
  <a href="https://github.com/JoeRaasch/Murmur/releases"><img alt="Version" src="https://img.shields.io/github/v/release/JoeRaasch/Murmur?include_prereleases&label=version&color=5145ff"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-4f8bff">
  <a href="LICENSE"><img alt="MIT licence" src="https://img.shields.io/github/license/JoeRaasch/Murmur?color=8b7cff"></a>
  <a href="https://github.com/JoeRaasch/Murmur/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/JoeRaasch/Murmur/total?color=3a3a44"></a>
</p>

<p align="center">
  <b><a href="https://github.com/JoeRaasch/Murmur/releases">Download for Windows</a></b>
  &nbsp;·&nbsp; <a href="docs/USER_GUIDE.md">User guide</a>
  &nbsp;·&nbsp; <a href="CHANGELOG.md">What's new</a>
  &nbsp;·&nbsp; <a href="../../issues">Report a problem</a>
</p>

# Murmur

Murmur is a voice dictation app for Windows. Hold a shortcut, talk, and the text is typed into whatever app has focus. Speech recognition runs on your own PC with whisper.cpp (on your NVIDIA GPU if you have one). It can also transcribe meetings, translate them into English as they happen and write meeting notes. Nothing leaves your PC unless you choose a cloud model (Claude, ChatGPT or Gemini, with your own API key) for a feature.

<p align="center">
  <img src="docs/images/screenshot-setup.png" alt="Setup: Murmur checks this PC (an NVIDIA RTX 4060 with 8 GB) and recommends what to download" width="49%">
  <img src="docs/images/screenshot-settings.png" alt="Settings: the speech engine, the model in use and a dictation speed of 0.2 seconds" width="49%">
</p>
<p align="center"><sub>Setup looks at your PC and picks models that run well on it (left). Settings shows how fast dictation is (right).</sub></p>

## Download and install

1. Download `Murmur_<version>_x64-setup.exe` from the [Releases](../../releases) page.
2. Run it. The installer isn't signed, so Windows shows **"Windows protected your PC"**. Click **More info → Run anyway**.
3. It installs for your Windows account only, so no admin rights are needed.
4. On first launch, setup asks where to keep the speech models, downloads what you pick (each file is checked against a pinned SHA-256), and lets you choose your shortcut.

## System requirements

- Windows 10 or 11, 64-bit.
- Works best with an NVIDIA GPU (driver 551 or newer). Without one Murmur uses CPU builds and lighter models (see the tiers below).
- Disk space for the parts you download:

| Component | Size | Needed for |
|---|---|---|
| Speech engine (whisper.cpp; CUDA build on NVIDIA, CPU build otherwise) | 685 MB / 9 MB | Required |
| Backup speech engine (whisper.cpp CPU build), NVIDIA PCs only | 9 MB | Dictating when the graphics card's engine won't start |
| Speech model: Whisper large-v3 turbo (default), turbo compact (q5_0), tiny, base, small, medium or large-v3 | 1.6 GB / 574 MB / 78 MB / 148 MB / 488 MB / 1.5 GB / 3.1 GB | Required (one of them). Settings → Speech engine lists every size with its download size and graphics memory, and moves a size you no longer use to the Recycle Bin. |
| English speech model (NVIDIA Parakeet TDT 0.6B) | 482 MB | Fast English dictation and meetings on the processor |
| Meeting models (speech detection, speaker separation) | 36 MB | Meetings |
| Language model engine (llama.cpp; CUDA on NVIDIA, Vulkan otherwise) | 272 MB / 37 MB | Local translation and notes |
| Translation model (TranslateGemma 4B) | 2.5 GB | Local translation |
| Notes model (Qwen 3.8 27B), off by default | 17.6 GB | Local meeting notes |
| Command model: Qwen 3.5 9B or 4B, off by default | 5.7 GB / 2.7 GB | Command Mode and polish on this PC |
| Video & audio decoder (FFmpeg), off by default | 115 MB | Transcribing MP3, MP4 and other files, and links |
| Link reader (yt-dlp), off by default | 18 MB | Transcribing YouTube and other video links |

Already have one of these models? Murmur finds Qwen 3.8 27B, Qwen 3.5 9B/4B and TranslateGemma 4B in LM Studio, Ollama, Hugging Face, GPT4All and Jan folders on the PC and offers to use the file where it is ("Use it" in setup or Settings → Components), or you can choose any GGUF file with "Use a file you already have…". Nothing is downloaded for it.

Setup looks at the PC (graphics card and its memory, RAM, processor cores) and pre-selects what suits it; anything can still be changed. Rough dictation times for a 7-second sentence (setup and Settings → Speech engine → Test speed measure the real figure on each PC). Settings → Speech engine can also unload the speech engine after 5 to 60 idle minutes ("Free graphics memory"); it loads again when you next dictate:

| This PC | What setup picks | Dictation |
|---|---|---|
| NVIDIA, 12 GB or more | Turbo on the GPU, local translation; Command Mode and local notes (24 GB cards) fit too | about 0.1 s |
| NVIDIA, 6–11 GB | Turbo on the GPU, local translation, the 4B command model; notes in the cloud | about 0.1–0.3 s |
| NVIDIA, under 6 GB (or a driver older than 551) | Turbo compact on the GPU; translation, polish and notes in the cloud | about 0.3–1 s |
| AMD or Intel graphics, 16 GB RAM | Parakeet for English, Whisper small otherwise, both on the processor; translation through Vulkan | about 0.5–1 s with Parakeet, 2–5 s with Whisper small |
| No usable graphics card, 8 GB RAM | As above, translation in the cloud; live meeting drafts update every 4 s | about 0.5–1.5 s with Parakeet, 3–6 s with Whisper small |
| Under 8 GB RAM, two cores, or ARM | Parakeet or Whisper base; everything else in the cloud; no live meeting drafts | several seconds |

Measured here: an RTX 4090 took 0.08 s with turbo and Parakeet took 0.23 s on a 16-core Ryzen. The processor figures above are estimates for typical 4–8 core laptops, not measurements.

The recommended set is about 5 GB on a PC with an NVIDIA GPU and about 1 GB on one without. The speech engine plus the translator use about 5–6 GB of video memory; the local notes model needs about 17 GB more. See [docs/DISTRIBUTION.md](docs/DISTRIBUTION.md) for what can differ from PC to PC.

## Using it

- **Hold Ctrl + Win** and speak. Release to type the text.
- **Tap** the shortcut to go hands-free; press it again to finish.
- **Esc** cancels.
- **Alt + Shift + Z** pastes your last dictation again, if it was in the last 10 minutes (Settings → Paste last dictation).
- Say **"new line"**, **"new paragraph"**, **"comma"**, **"period"**, **"question mark"** or **"scratch that"** (drops the last sentence). These work without polish; "period" and "colon" only count where you pause, so "the Victorian period was" and "a new line of products" are left alone.
- **Command Mode** (Settings → Command Mode, off until you turn it on): select text in any app, **hold Ctrl + Win + Alt** and say what to change ("make this shorter", "translate to Japanese", "turn this into bullet points"). Murmur replaces the selection; Ctrl+Z in the app undoes it. With nothing selected, it writes what you asked for at the cursor. Runs on a local model (Qwen 3.5 9B, a 5.7 GB download) unless you choose the cloud for it; never in terminals, password fields or password managers.
- **Ctrl + K** (or **Search** at the top of the sidebar) searches everything at once: settings, Help and Privacy, the Dictionary, meetings and dictation history.
- Closing the window keeps Murmur running in the tray.
- Every shortcut can be changed in Settings.

### Dictionary

- **Words** are a hint to the speech model, so names and jargon are more likely to come out right.
- **Replacements** always apply: when whisper writes "git hub", Murmur writes "GitHub". Whole words, any capitalisation, longest rule first, in dictation and meeting transcripts. Select a word in your history on Home and choose "Always write as…" to make one.
- **Snippets** expand a spoken trigger ("insert my address") into saved text, after any polish so no model rewrites them, and only when you actually said the trigger. Dictation only.
- **Learning from corrections**: after a paste, Murmur reads that text box back for a minute while its window stays in front. If you retype a word or two of what it typed into something that looks alike ("Kubernetis" → "Kubernetes"), it offers a replacement. It never reads password fields, terminals or password managers, only counts edits you typed yourself inside the pasted words, ignores grammar edits, and never learns anything with digits, @ or a web address. Nothing is added until you click Add.
- History keeps each dictation before any model rewrote it: on a polished entry, "show original" switches to it.

### Meetings

Start a recording on the Meetings page (or from the banner Murmur shows when another app starts using the mic). Murmur records your mic as "You" and the computer's audio as everyone else, cuts both at pauses, and transcribes them live. Remote voices get speaker labels (click one to rename it). Once you name someone, Murmur remembers their voice and names them in later meetings and transcribed files (Settings → Remembered voices lists, renames and forgets them; voice prints stay on your PC). When you stop, an offline pass re-checks who said what and notes are written, on your PC or by the cloud model. With "Translate to English" on, non-English lines get an English translation underneath.

Translation and notes run locally by default, through llama.cpp: TranslateGemma 4B translates each line in a fraction of a second, and Qwen 3.8 27B writes the notes after the meeting. Either can be switched to the cloud model in Settings. "What did I miss?" always uses the cloud model and asks first. Audio for each meeting is kept in `%LOCALAPPDATA%\Murmur\meetings` (Settings → Recordings folder) until you delete the meeting.

Search all meetings (titles, notes and transcripts) from the Meetings page, or press **Ctrl+F** in a meeting to find in its transcript. A saved meeting plays back both sides of the recording; hover a line's time to play from there. **Export** saves it as Markdown, plain text or SRT/WebVTT subtitles, or saves the recording as WAV or MP3.

**Calendar** (Settings → Meetings → Calendar): paste your Outlook calendar's published ICS link. When a recording starts, the meeting on now names it, its subject, invited people and description help the speech model spell things right, and the invited people are offered when you name a speaker. The link is stored encrypted like the API keys. Nothing is fetched without one.

**Transcribe a file or link** (Meetings page): pick or drop an audio or video file, or paste a YouTube (or other video site) link, and it becomes a meeting with a transcript, speakers and notes, all transcribed on your PC. Files other than WAV need the FFmpeg decoder; links also need yt-dlp. Both are offered the first time and only download when you click. Public videos only: Murmur never signs in to sites.

If you use speakers rather than a headset, the mic hears the other side; Murmur drops mic lines that repeat what was just said remotely, but a headset gives the cleanest "You" track. Recording a meeting may need everyone's consent where you are, so tell people when you transcribe.

## Privacy

Speech recognition, translation and notes run on your PC by default. Nothing goes to the cloud automatically: cloud requests happen only for a feature you turned on, or after you approve that one request, and always with your own API key. There is no telemetry, analytics, crash reporting or auto-update. API keys and the calendar link are encrypted with Windows DPAPI for your account. The full list of every network request Murmur makes is in [docs/PRIVACY.md](docs/PRIVACY.md) (and in the app under Help → Privacy).

Uninstalling keeps your settings, history and recordings for a reinstall; **Settings → Start fresh** erases everything and starts over from setup.

## Problems and ideas

Use **Report a problem** or **Suggest a feature** at the bottom of Murmur's Help page. They open a
short form on this repository's [Issues](../../issues) page with your Murmur version and type of PC
filled in. You need a free GitHub account, and reports are public, so leave out transcripts,
names and keys. Security problems: see [SECURITY.md](SECURITY.md).

## Asking an AI agent about Murmur

The full user guide is in [docs/USER_GUIDE.md](docs/USER_GUIDE.md), the same text as the app's
Help and Privacy pages. Point your agent at it to ask how anything works. To change the code with
a coding agent, point it at [AGENTS.md](AGENTS.md) first: it explains how Murmur is built, how to
test it, and the rules that keep people's data safe.

## Build from source

You need:

- Windows 10/11 x64
- [Node.js 24](https://nodejs.org/) with npm
- [Rust](https://rustup.rs/) stable, MSVC toolchain (Visual Studio Build Tools with "Desktop development with C++")
- The Microsoft Visual C++ Redistributable 2015–2022 (x64), which most PCs already have

Keep the folder path short (for example `C:\src\murmur` or `Documents\murmur`): a deep folder can push build files past Windows' 260-character path limit, and the link step then fails with `LNK1104: cannot open file`.

```sh
npm ci
npx tauri dev       # hot-reloading dev build
npx tauri build     # release exe + NSIS installer in src-tauri/target/release/bundle/nsis
```

### Native DLLs

The installer bundles seven DLLs from `src-tauri/native` (listed under `bundle.resources` in `src-tauri/tauri.conf.json`). They aren't in the repository, and the build stops with "resource path `native…` doesn't exist" until they're there. Stage them once:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/stage-native.ps1
```

The script builds the `sherpa-onnx-sys` crate on its own (it downloads the prebuilt sherpa-onnx and ONNX Runtime libraries for Windows and copies `onnxruntime.dll`, `onnxruntime_providers_shared.dll`, `sherpa-onnx-c-api.dll` and `sherpa-onnx-cxx-api.dll` next to the build output in `src-tauri/target/debug`), then copies those four plus the Visual C++ runtime (`msvcp140.dll`, `vcruntime140.dll`, `vcruntime140_1.dll`, from the Visual C++ Redistributable in `C:WindowsSystem32`) into `src-tauri/native`. It stops and names any DLL it can't find. CI and the release workflow run the same script.

The engines and models themselves (whisper.cpp, llama.cpp and the rest) aren't built from this repository: the app downloads them on first run.

### Tests

```sh
npx tsc --noEmit -p .
npm test
(cd src-tauri && cargo test --lib)
```

To contribute, see [CONTRIBUTING.md](CONTRIBUTING.md). [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the code fits together, the rules for adding Tauri commands, and lessons learned the hard way. [docs/meeting-contract.md](docs/meeting-contract.md) is the contract between the backend and the UI.

## Credits and licences

Murmur builds on these projects. Engines and models aren't part of this repository or the installer: the app downloads each one from its publisher when you pick it. Licences below were checked against each project's licence file or model card.

| Project | Licence |
|---|---|
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | MIT |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | MIT |
| [OpenAI Whisper](https://github.com/openai/whisper) model weights (ggml files from [ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp)) | MIT |
| [NVIDIA Parakeet TDT 0.6B v2](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2) (int8 ONNX export by sherpa-onnx) | [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/) |
| [Silero VAD](https://github.com/snakers4/silero-vad) | MIT |
| [pyannote segmentation 3.0](https://huggingface.co/pyannote/segmentation-3.0) | MIT |
| [3D-Speaker](https://github.com/modelscope/3D-Speaker) CAM++ speaker embedding | Apache-2.0 |
| [TranslateGemma 4B](https://huggingface.co/google/translategemma-4b-it) (GGUF by [mradermacher](https://huggingface.co/mradermacher/translategemma-4b-it-GGUF)) | [Gemma Terms of Use](https://ai.google.dev/gemma/terms) |
| [Qwen 3.8 27B](https://huggingface.co/Qwen/Qwen3.8-27B), [Qwen 3.5 9B](https://huggingface.co/Qwen/Qwen3.5-9B) and [4B](https://huggingface.co/Qwen/Qwen3.5-4B) (GGUFs by [Unsloth](https://huggingface.co/unsloth)) | Apache-2.0 |
| [FFmpeg](https://ffmpeg.org/) ([Gyan](https://www.gyan.dev/ffmpeg/builds/) essentials build, runs as a separate program) | GPL-3.0 |
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) | Unlicense |

Bundled in the installer: [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) (Apache-2.0), [ONNX Runtime](https://github.com/microsoft/onnxruntime) (MIT), the Microsoft Visual C++ runtime, the [Inter](https://github.com/rsms/inter) font (SIL Open Font License 1.1), and the Rust crates and npm packages Murmur is built from. The app itself is built with [Tauri](https://tauri.app/), React and Rust.

Gemma is provided under and subject to the Gemma Terms of Use found at [ai.google.dev/gemma/terms](https://ai.google.dev/gemma/terms).

[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) has the full list with every licence text and the required attributions; the installer puts a copy next to `murmur.exe`. After changing dependencies, rebuild its package lists with `node scripts/third-party-notices.mjs`.

## License

Murmur is released under the [MIT License](LICENSE).
