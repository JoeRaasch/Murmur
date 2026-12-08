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

## [0.3.1] (2026-12-08)

- "Separating speakers" after a long meeting is about 2–3 times quicker on PCs with several CPU cores: Murmur now works on pieces of the recording at the same time. An hour-long meeting went from about 3 minutes to about 1 on a test PC, with the same speakers.

## [0.3.0] (2026-12-08)

- Meetings can record a single app's sound. The new **Listen to** picker on Meetings has **All computer audio** (the default) or any app playing sound now, with a refresh button. Picking an app records only its sound, so a call app that plays to a headset that isn't the Windows default is heard too ("Murmur only hears me" fixed). A web browser records all its tabs. Murmur remembers the last app and picks it again when it plays; starting from the call prompt picks the call app. While recording, a chip shows what Murmur listens to for the other side, and if the app closes Murmur waits for it and reconnects by itself. Needs Windows 10 version 2004 or later.
- Cloud polish is quicker after the first dictation: Murmur keeps one connection to the cloud
  model open instead of starting a new one every time.
- The first translated dictation says "Loading translator…" in the pill while the translator
  loads, instead of waiting without a word. If the translator was unloaded (for example after a
  meeting), it starts loading as soon as you start talking.
- Release builds: the GitHub actions they use are pinned to exact versions, they no longer reuse
  an earlier build's cache, and the backend tests run before the installer is built.

## [0.2.1] (2026-10-23)

0.2.0 was built but never published; everything it had is here, with fixes from a code and
security review.

### Speech models
- Settings → Speech engine now has a speech model picker instead of the Whisper/Parakeet switch and
  the size list. It shows Whisper in seven sizes (tiny, base, small, large-v3 turbo compact, medium,
  large-v3 turbo and large-v3) and NVIDIA Parakeet (English only, runs on the processor). Each row
  shows the download size and how much graphics memory it needs, whether it is on this PC or in use,
  and a Download or Use button.
- A size you no longer use can be moved to the Windows Recycle Bin from the same list. Murmur never
  removes the size in use or a file you chose yourself, and Windows asks first if it would delete
  the file for good.
- A size that is already on the PC (in Murmur's models folder or next to the model in use) is
  checked and used instead of being downloaded again.
- **Free graphics memory**: unload the speech engine after 5, 15, 30 or 60 idle minutes. It loads
  again the next time you dictate, use Command Mode, start a meeting, import a file or link, or run
  Test speed. It never unloads in the middle of a dictation, meeting, import or download.
- Settings → Components and Setup say what each part is used for.
- Settings → Components: installed translation, notes and Command Mode models have a **Change file…**
  button to use another model file on this PC (checked like setup does).
- A local model that isn't in memory says "Loads when needed" instead of "Not loaded".
- The "Translator engine" is now called "Language model engine", because it runs translation, meeting
  notes, polish and Command Mode.

### Polish
- New **Light** style: punctuation, capitals and um/uh only, every other word stays. It's the default
  for new users; if you already had Polish on, you stay on **Full**.
  **Full** keeps the old behaviour: also self-corrections, lists and tone.
- A safety check on cloud and local polish: if the result adds or drops too many words, Murmur types
  what you said instead.

### Cloud AI
- Local/cloud switches (polish, Command Mode, translation, notes) say **Local** or **Cloud**, with the
  chosen provider's logo; the line under each still names the provider.
- Up-to-date model suggestions: Claude Fable 5.1 added; ChatGPT now offers GPT-6.1 Sol (the new
  default; settings still on GPT-5.5 move to it), GPT-6 Astra and GPT-6 Luna; Gemini adds 3.5 Flash
  Lite and 3.1 Pro (preview). With a key saved, the list still shows every model the key can use.
- The provider picker shows logos for Claude and Gemini (ChatGPT gets a plain icon).
- A note on Gemini: with a free key, Google may use what you send to improve its products and people
  may review it. A paid (billing) key doesn't.

### Fixes from the review
- A speech model beside the one in use is only reused from a local drive, never through a link, and
  not if it changes while it's being checked. Removing a size checks it is Murmur's own file first.
- If the speech engine can't load again after being unloaded, the next dictation tries again.
- Light polish no longer rejects numbers ("twenty twenty six" → 2026), spelled-out letters, curly
  apostrophes, or Dutch and Portuguese words that look like "um" and "er".
- A cancelled or failed size download switches back to the size you had; Parakeet becomes the
  dictation engine only once it's downloaded.
- Test speed suggests a lighter model that is actually faster; "Change file…" keeps its messages;
  the translation model says "Not downloaded" when it isn't there.

### For developers
- `scripts/stage-native.ps1` works with a restored build cache (it failed in CI since 0.1.1).
- New test `audio::tests::mic_start_timing` (ignored by default) measures how fast the microphone starts.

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

[Unreleased]: https://github.com/JoeRaasch/Murmur/compare/v0.2.1...HEAD
[0.2.1]: https://github.com/JoeRaasch/Murmur/compare/v0.1.1...v0.2.1
[0.1.1]: https://github.com/JoeRaasch/Murmur/releases/tag/v0.1.1
