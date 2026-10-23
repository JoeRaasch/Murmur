# Giving Murmur to your team

## What they install

Send them `Murmur_<version>_x64-setup.exe` (built in `src-tauri\target\release\bundle\nsis\`). It's about 10 MB and installs per-user, so no admin rights are needed. On first launch, setup walks them through:

1. **Where to keep the models.** Defaults to `%LOCALAPPDATA%\Murmur\components`; any folder or drive works.
2. **What to download.** Files come from the projects' official GitHub and Hugging Face releases and are checked against pinned SHA-256 hashes.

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

Downloads that break off (a dropped connection, Cancel, closing Murmur) carry on where they stopped next time: the partial file waits in `.murmur-partial` in the components folder (dropped after two weeks), and the hash check still covers the whole file.

3. **Their own API key for Claude, ChatGPT or Gemini**, optional. Used for polish, "What did I miss?", and translation or notes when those are set to the cloud. Keys are encrypted with Windows DPAPI for that Windows account; the UI only ever shows the last four characters.
4. **Their shortcut.** Any one to three keys.

### Skipping the downloads

If someone already has the files (for example a copy of another PC's components folder, or a shared network folder), pick that folder in setup. Murmur finds the files in any layout (up to four folders deep) and checks each one against the SHA-256 of the exact release it expects; files that don't match are ignored and downloaded instead. Engines (the exe and its DLLs) and the meeting models (which Murmur reads itself) are never used from the chosen folder: they are copied into a private folder that only that Windows user, SYSTEM and Administrators can change, under the components folder, or `%LOCALAPPDATA%\Murmur\components` if that folder is on a network drive, and hashed again after the copy. A size of the speech or command model that is already in Murmur's models folder, or beside the model in use (only on a local drive and not through a link), is checked against its SHA-256 and used instead of being downloaded again; a file that changes while it is checked is not used. Settings → Speech engine moves a downloaded size that isn't in use to the Windows Recycle Bin (only Murmur's own file, checked by its SHA-256; never the one in use, never a file the user chose, and only on a local hard drive). The big model files (speech, translation, notes, command) are copied too when they're on a network share; on a local drive they're used where they are, and Murmur remembers each file's size and change time. If a file changes, it's checked against its hash again before it's loaded, and refused if it no longer matches. If an engine sits in a folder other users can write to (the default on a second drive), Settings → Speech engine shows a warning.

**Models someone already has.** If a co-worker already downloaded Qwen 3.8 27B (or Qwen 3.5 9B/4B, or TranslateGemma 4B) with another app, they don't need Murmur's 17.6 GB copy. Setup's Components step and Settings → Components look in the usual places on that PC: LM Studio (`%USERPROFILE%\.lmstudio\models`, `%USERPROFILE%\.cache\lm-studio\models`), the Hugging Face cache (`HF_HUB_CACHE`, `HF_HOME\hub`, else `%USERPROFILE%\.cache\huggingface\hub`), Ollama (`OLLAMA_MODELS`, else `%USERPROFILE%\.ollama\models`: the manifest names the model blob), GPT4All, Jan, and Murmur's own `models` folder. A match shows under its row ("Found in LM Studio: Qwen 3.8 27B · Q4_K_M · 16.4 GB", any quantization, the one closest to Murmur's download first) with **Use it**; every model row also has **Use a file you already have…** (and Advanced paths a **Choose…** button) for any GGUF file. The search only reads folder listings and the first few MB of each `.gguf` file (its header names the model); it skips links, junctions and network drives and gives up after 8 seconds or 40,000 entries. Choosing a file reads it once in full to record its SHA-256 (a 17 GB file takes a minute or two; the row shows the percentage), then it's used where it is and protected like the adopted files above: changed afterwards, it's refused until it's chosen again. Another model than the one Murmur is tuned for is allowed with a warning (notes, translation or Command Mode may be weaker). Murmur never downloads over a file someone chose, and choosing another command model size later downloads Murmur's copy beside it.

## What can still differ from your setup

| Area | What they'll see | What to do |
|---|---|---|
| **Unsigned installer** | Windows SmartScreen says "Windows protected your PC". Some antivirus tools are wary of apps that hook the keyboard, type keystrokes and download executables. | Tell them to click **More info → Run anyway**. For a wider rollout, sign the installer (for example with Azure Trusted Signing) and ask IT to allow-list it. |
| **No NVIDIA GPU** | CPU builds and lighter models are used (see the tiers above). English dictation through Parakeet stays under about a second on most laptops; Whisper small takes a few seconds. Live meeting drafts update every 4 s instead of 1.5 s. | Let setup pick, and use the cloud model for translation and notes. Test speed in Settings → Speech engine shows the real figure. |
| **Old NVIDIA driver** | The CUDA builds need a driver with CUDA 12.4 support (version 551 or newer). Setup reads the driver version and recommends the lighter tier. If the GPU engine won't start, Murmur switches to the backup (processor) engine when it's installed, or Settings → Speech engine offers to download it (9 MB). | Update the NVIDIA driver. |
| **GPU memory** | The speech engine plus the language model engine need about 5–6 GB of VRAM. llama.cpp fits as many layers as free memory allows, so a small card runs the translator partly on the processor (slower) instead of failing. The local notes model needs about 17 GB more, which in practice means a 24 GB card. | Keep notes in the cloud unless they have a 24 GB card. |
| **Microphone privacy** | If *Settings → Privacy & security → Microphone → Let desktop apps access your microphone* is off, Murmur hears nothing. | Turn it on. |
| **Speakers instead of a headset** | In meetings the mic hears the other side. Murmur filters most of the echo, but a headset gives the cleanest "You" track. | Use a headset for meetings. |
| **Cloud model costs** | Each person's key is billed to whoever owns it. A shared key means shared billing. | Decide on per-person keys or one organisation key. |
| **Firewalls and proxies** | Murmur uses the Windows proxy settings for downloads, the cloud models and the calendar. Downloads from github.com and huggingface.co may still be blocked. | Share a prepared components folder (see above). |
| **Updates** | There's no auto-update yet. A new version means re-running the installer; settings, history and components are kept. | Hand out new installers, or add Tauri's updater plugin later. |
| **Shortcut clashes** | Ctrl + Win can clash with other tools (PowerToys, virtual-desktop utilities). | Each person can pick another shortcut in setup or Settings. |
| **Transcribing links** | YouTube changes often, and an old yt-dlp stops working with it (errors like "the site wouldn't hand over the sound"). Some videos (private, members-only, age-restricted) never work because Murmur doesn't sign in. | Ship new Murmur builds with a newer pinned yt-dlp; each PC then shows **Update available** for the Link reader. Make sure people only transcribe videos they're allowed to use. |
| **Recording meetings** | Laws and company policy may require everyone's consent. | Tell participants when a meeting is being transcribed. |
| **Windows 10** | Works, but without the Mica window material. WebView2 is installed automatically if it's missing. | Nothing to do. |

## Where things live on each PC

| What | Where |
|---|---|
| Settings (API keys are not in here: they're encrypted with DPAPI in `api-keys.bin` next to it) | `%APPDATA%\com.joeraasch.murmur\settings.json` |
| Dictation and meeting history (kept out of the roaming profile; older versions' copy in `%APPDATA%` is moved here on first start) | `%LOCALAPPDATA%\com.joeraasch.murmur\murmur.sqlite` |
| Meeting audio | `%LOCALAPPDATA%\Murmur\meetings` by default (Settings → Recordings folder) |
| Engines and models | The components folder chosen in setup |

Uninstalling removes the app but leaves these, so a reinstall keeps everyone's history. To remove
them, use Settings → Start fresh first (it erases settings, keys, history, meetings, recordings and
remembered voices, optionally the downloaded models, and restarts into setup), or delete
`%APPDATA%\com.joeraasch.murmur`, `%LOCALAPPDATA%\com.joeraasch.murmur` and `%LOCALAPPDATA%\Murmur`
by hand.
