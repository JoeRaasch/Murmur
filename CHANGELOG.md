# What's new in Murmur

Every version, newest first. Download any of them from the
[Releases](https://github.com/JoeRaasch/Murmur/releases) page.

**How versions are numbered** (`MAJOR.MINOR.PATCH`, e.g. 0.1.1):

- **PATCH** (0.1.**1** → 0.1.**2**): fixes and small improvements. Safe to install over the last one.
- **MINOR** (0.**1**.x → 0.**2**.0): new features.
- **MAJOR** (**0**.x → **1**.0): 1.0 is when Murmur is settled. Until then, 0.x means it's young
  and still changing.

Installing a new version over an old one keeps your settings, history, meetings and downloaded
models.

## [Unreleased]

Nothing yet.

## [0.1.1] (2026-10-22)

The first public release.

### Dictation
- Hold **Ctrl + Win**, talk and let go: the text is typed into whatever app has focus. Tap the
  shortcut to go hands-free; **Esc** cancels.
- Spoken commands: "new line", "new paragraph", "comma", "period", "scratch that" and more.
- A Dictionary of words, replacements and snippets, and learning from your corrections.
- Optional polish and translation into English, on your PC or with a cloud model.
- **Command Mode**: select text, hold **Ctrl + Win + Alt** and say what to change.
- **Alt + Shift + Z** pastes your last dictation again.

### Meetings
- Records your microphone and the computer's audio, transcribes both live and labels speakers.
- Remembers voices you name, translates lines into English and writes notes when the meeting
  ends.
- Transcribe an audio or video file, or a YouTube link.
- Search, play back and export meetings (Markdown, text, subtitles, WAV or MP3).

### Fits your PC
- Setup checks your graphics card, memory and processor, and picks models that run well on it,
  from a fast NVIDIA card down to an ordinary laptop.
- Uses models you already have from LM Studio, Ollama or Hugging Face instead of downloading
  them again.
- A built-in speed test shows how fast dictation is on your PC.

### Private by default
- Speech recognition runs on your PC. Nothing goes to the cloud unless you turn a cloud feature
  on, with your own API key.
- No telemetry, analytics or automatic update checks.
- Every download is checked against a pinned fingerprint before it's used.

### Help and support
- In-app Help and Privacy pages, also in [docs/USER_GUIDE.md](docs/USER_GUIDE.md).
- **Report a problem** and **Suggest a feature** at the bottom of Help.
- **Settings → Start fresh** erases everything and restarts into setup.

[Unreleased]: https://github.com/JoeRaasch/Murmur/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/JoeRaasch/Murmur/releases/tag/v0.1.1
