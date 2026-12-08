<!-- Generated from src/pages/help/content.tsx by `npm run user-guide`. Don't edit by hand. -->

# Murmur user guide

This is the same text as Murmur's Help and Privacy pages, in one file. It describes the default
shortcuts (hold **Ctrl + Win** to dictate); if someone changed theirs, Murmur's own Help shows
theirs. Where it says "the cloud model", that's whichever of Claude, ChatGPT or Gemini they
picked in Settings → Cloud AI.

# Help

## Getting started

### What Murmur does

Murmur turns your voice into text. Hold a shortcut, talk, let go, and what you said is typed into whatever app you're using: email, chat, documents, anything with a text box.

It can also transcribe meetings and calls, translate them into English, and write notes when they end. Speech recognition runs on this PC; nothing goes to the cloud unless you turn on a cloud feature yourself.

### First-run setup

The first time you open Murmur, setup walks you through a few steps:

1. **Where to keep the models.** They're big, so pick a drive with room. The default is `%LOCALAPPDATA%\Murmur\components`. If you already have the files (say, a copy from a colleague), choose that folder: Murmur checks each file and only downloads what's missing.
2. **What to download.** Murmur looks at your PC (graphics card, memory, processor) and pre-selects what suits it, marked **Recommended for this PC**. On a PC without a fast NVIDIA graphics card it picks lighter models, and asks whether you mostly dictate in English (then Parakeet, a fast English model, does dictation). The speech engine and speech model are required; the rest are for meetings and translation. See Components below.
3. **Downloading.** You can carry on once dictation is ready; the rest keep downloading in the background. Murmur then times a short built-in sentence to show how fast dictation is on your PC, and if it's slow it offers a quicker setup in one click. A download that breaks off carries on where it stopped next time.
4. **Your shortcut.** Any one to three keys. **Ctrl + Win** is the default.
5. **A cloud AI model**, optional. Only needed for "What did I miss?", or if you want translation or notes done in the cloud. You can add one later.

To see setup again, go to *Settings → Components → Run setup again*.

### Components

Murmur's engines and models are downloaded separately, so you only get what you need.

| Component | What it's for |
|---|---|
| **Speech engine** | whisper.cpp, which turns your voice into text. Required. |
| **Backup speech engine** | The processor build of whisper.cpp (9 MB), on NVIDIA PCs. Takes over if the graphics card's engine won't start. |
| **Speech model** | Required. Whisper large-v3 turbo (1.6 GB, the default), turbo compact (574 MB, for smaller graphics cards), small (488 MB), base (148 MB) or tiny (78 MB) for slow PCs, or the older medium (1.5 GB) and large-v3 (3.1 GB). Pick and manage them in Settings → Speech engine. |
| **English speech model** | NVIDIA Parakeet, 482 MB. Fast English dictation and meetings on the processor. |
| **Meeting models** | Speech detection and speaker separation for meetings. About 36 MB. |
| **Command model** | Qwen 3.5 9B (5.7 GB) or the smaller 4B (2.7 GB), for Command Mode and polish on this PC. |
| **Language model engine** | llama.cpp, which runs the local translation, meeting notes, polish and Command Mode models. |
| **Translation model** | TranslateGemma 4B, about 2.5 GB. Translates into English on this PC. |
| **Notes model** | Qwen 3.8 27B, about 17.6 GB. Writes meeting notes on this PC. Needs about 17 GB of graphics memory, so it's off by default. |

Each file is checked against a fingerprint built into Murmur before it's installed, so a damaged or swapped download is never used. Download or retry any of them in *Settings → Components*.

**Already have one of the models?** If LM Studio, Ollama, Hugging Face, GPT4All or Jan already put Qwen 3.8 27B, Qwen 3.5 or TranslateGemma on your PC, setup and *Settings → Components* show "Found in …" under that model with **Use it**. Or click **Use a file you already have…** and choose any GGUF model file. Murmur reads the file once to fingerprint it (a big model takes a minute or two), then uses it where it is, with nothing to download. Murmur only looks at those apps' model folders on this PC, and only at the start of each file. A different model works too, but Murmur is tuned for these, so notes, translation or Command Mode may be weaker.

### Choosing a speech model

*Settings → Speech engine* lists every speech model you can use: Whisper in seven sizes (tiny, base, small, turbo compact, medium, large-v3 turbo and large-v3) and NVIDIA Parakeet, which only knows English and runs on the processor. Large-v3 turbo is the default.

Each row shows the download size and how much graphics memory the model uses while it's loaded (measured on an RTX 4090; other cards differ a little). A dot marks a model that's on this PC, and the one in use. Click **Download** to get a size, or **Use** to switch to one you already have. A size that's already on this PC, in Murmur's models folder or next to the model in use, is checked and used instead of being downloaded again.

To get disk space back, click the trash button on a size you no longer use. It goes to the Windows Recycle Bin, so you can still restore it. Murmur never removes the model in use or a file you chose yourself, and only does it on a drive of this PC. If Windows would delete the file for good instead (it's too big for the Recycle Bin, or the bin is off), it asks you first.

**Free graphics memory** unloads the speech engine after 5, 15, 30 or 60 minutes without use, so other programs can have the graphics card. It never unloads during a dictation, meeting, file transcription or download. The next time you dictate, use Command Mode, start a meeting or transcribe a file, Murmur loads it again, which takes a moment. It's off by default.

### Murmur in the tray

Closing the window doesn't quit Murmur: it keeps running in the system tray so your shortcut keeps working. Click the tray icon to open the window again, or right-click it and choose **Quit Murmur**.

### Credits and licences

Murmur is free and open source under the MIT License. The engines and models it downloads come from other projects, each under its own licence:

| Component | Licence |
|---|---|
| whisper.cpp and llama.cpp (engines) | MIT |
| OpenAI Whisper speech models | MIT |
| NVIDIA Parakeet TDT 0.6B v2 | CC-BY-4.0, by NVIDIA (creativecommons.org/licenses/by/4.0). Converted to ONNX int8 by the sherpa-onnx project. |
| Meeting models: Silero VAD, pyannote segmentation 3.0, 3D-Speaker CAM++ | MIT, MIT and Apache-2.0 |
| TranslateGemma 4B | Gemma is provided under and subject to the Gemma Terms of Use found at ai.google.dev/gemma/terms (and the Prohibited Use Policy at ai.google.dev/gemma/prohibited_use_policy). |
| Qwen 3.8 27B, Qwen 3.5 9B and 4B | Apache-2.0, by Alibaba Cloud (Qwen) |
| FFmpeg (Gyan essentials build) | GPL-3.0; runs as a separate program |
| yt-dlp | Unlicense |

The full list, including the libraries built into Murmur itself and every licence text, is in `THIRD_PARTY_NOTICES.md` next to `murmur.exe` in Murmur's install folder.

## Dictation

### Talking to type

- **Ctrl + Win**: Hold, speak, and let go. Your words are typed where the cursor is.
- **Ctrl + Win**: Tap it quickly instead to go hands-free. Press it again when you're done.
- **Esc**: Cancel while Murmur is listening. Nothing is typed.
- **Alt + Shift + Z**: Type your last dictation again, if it was in the last 10 minutes.

Click into a text box first, then talk. A small pill shows that Murmur is listening and how loud you are. With *Sounds* on, a soft chime plays when listening starts and stops.

Pressing any other key while you hold the shortcut stops listening and throws the recording away.

### Where the text goes

Murmur types by pasting: it puts the text on the clipboard, presses Ctrl+V for you, then puts back whatever you had copied before (text, images or files). Turn that off with *Settings → Restore clipboard*.

A space is added after each dictation so back-to-back ones don't run together (*Settings → Add a space after each dictation*). Every dictation is also saved in your history on Home.

If you only breathed or the recording was very short, Murmur says **Didn't catch that** and types nothing.

### Paste last dictation

Press **Alt + Shift + Z** to type your last dictation again, wherever the cursor is. Handy when it went into the wrong window.

It only works for dictations from the last 10 minutes, so an old one never turns up by accident. Change the keys or turn it off in *Settings → Paste last dictation*. If you give it the same keys as your dictation shortcut, it turns itself off.

### Language

Murmur detects the language you speak. If you always use the same one, pick it in *Settings → Dictation → Language*: that's a little faster and more accurate.

## Spoken commands

### What you can say

Say these while dictating and Murmur carries them out instead of typing them:

| Say | You get |
|---|---|
| "new line" | Starts a new line |
| "new paragraph" | Leaves a blank line and starts a new paragraph |
| "comma" | , |
| "period" or "full stop" | . |
| "question mark" | ? |
| "exclamation mark" or "exclamation point" | ! |
| "colon" | : |
| "semicolon" | ; |
| "scratch that" | Removes the sentence you just said |

After a full stop, question mark or exclamation mark, the next word starts with a capital letter.

### When a command is just a word

"Period" and "colon" are everyday words too, so they only count when you pause right after them. "The Victorian period was…" stays as you said it.

After words like "the", "a", "my", "next" or "trial", commands are left as words: "a new line of products" and "the trial period" are typed normally.

Commands work without any cloud model, in dictation only (not in meeting transcripts). Turn them off in *Settings → Spoken commands*.

## Dictionary

### Words

Add names, products and jargon you use often under *Dictionary → Words*. Murmur hands them to the speech model as a hint, so they're more likely to come out spelled your way. It's a hint, not a rule: for a word that keeps coming out wrong, add a replacement.

### Replacements

A replacement fixes a mistake the speech model keeps making: when it writes "git hub", Murmur writes "GitHub" instead. Replacements always apply, in dictation and in meeting transcripts. They match whole words, in any capitalisation, and the longest one wins.

The quickest way to make one: on Home, select the wrong word (up to four words) in a dictation and click **Always write as…**. Or add it under *Dictionary → Replacements*.

### Snippets

A snippet types saved text when you say its trigger: say "insert my address" and your address appears. Good for addresses, sign-offs and links you share often. Add them under *Dictionary → Snippets*.

- Pick a trigger of two or three words you wouldn't say otherwise. A one-word trigger fires whenever you say that word.
- Snippets are typed exactly as saved, even with polish on: no model rewrites them.
- They only fire when you actually said the trigger.
- They work in dictation, not in meetings.

### Learning from corrections

When you retype a word Murmur just typed ("Kubernetis" → "Kubernetes"), it asks: **Always write Kubernetes instead of Kubernetis?** The question shows as a banner and on the Dictionary page. Click **Add** to make it a replacement, or **No thanks**, and it won't ask about that one again.

How it works, and what it leaves alone:

- For one minute after a paste, while that window stays in front, Murmur reads back the text box it typed into, the way a screen reader does.
- It only counts small re-spellings you typed yourself, inside the words Murmur typed: up to three words, and only if they look alike. Grammar edits are ignored.
- It never reads password fields, terminals or password managers, and never learns anything with numbers, an @ or a web address.
- What it reads stays in memory for the comparison and is not saved anywhere.

Turn it off in *Settings → Learn from corrections*.

## Cleanup & translation

### Polish (off by default)

Polish cleans up each dictation before it's typed. Choose how much it may change in *Settings → Dictation → Polish*:

- **Light** (the default for new users): adds punctuation and capital letters and removes "um" and "uh". Every other word stays exactly as you said it, in the same order.
- **Full**: also removes other filler ("you know"), keeps only your self-corrections ("Tuesday, no, Wednesday" becomes "Wednesday"), turns spoken lists into lists and matches the tone of the app you're in.

Turn it on in *Settings → Dictation → Polish*, then choose where it runs:

- **Local**: Qwen 3.5 9B on your GPU, the same model as Command Mode (a 5.7 GB download the first time). Usually adds a quarter of a second, about a second for a long paragraph. Nothing leaves this PC. The model loads when you start talking and unloads after it's been idle a while; while meeting notes are being written it steps aside and dictations are typed unpolished.
- **The cloud model**: needs your own API key and adds about a second. See Privacy for exactly what is sent.

If polish fails or doesn't answer, Murmur types what you said without it. It does the same when polish adds or drops too many words, so a model that gets carried away can't change what you meant.

Polished dictations are marked in your history; click **Polished · show original** to see what you actually said.

### Speak another language, type English

Turn on *Settings → Dictation → Translate to English* and speak Japanese (or another language): Murmur types the English.

By default this runs on this PC with TranslateGemma (the Translation model component), so nothing leaves your computer. You can switch it to the cloud model under *Settings → Meetings → Translation*; that choice covers dictation and meetings. With polish on the cloud model, it polishes and translates in one step; with local polish, the translation is polished on this PC afterwards.

If the local translation fails, Murmur types what you said in the original language.

## Meetings

### Starting and stopping

1. Open **Meetings**, type a title if you like, and click **Start recording**.
2. Talk as usual. Lines appear a few seconds after someone finishes a sentence.
3. Click **Stop** when the meeting is over. Murmur sorts out who said what and writes notes.

It works with any call app (Zoom, Teams, Meet and the rest) because it records your mic and your computer's audio. Nobody joins the call. A red dot next to Meetings in the sidebar shows that a recording is running.

> Laws and company rules may require everyone's consent. Tell people when a meeting is being transcribed.

### Choosing what to record

The **Listen to** picker sets what Murmur records as the other side. **All computer audio** (the default) records whatever plays on your Windows default speakers or headphones. Pick an app, such as Teams or Zoom, to record only that app's sound, whichever speakers or headset it plays to.

The picker lists the apps playing sound right now. If your call app isn't listed, start the call and click the refresh button beside the picker. A web browser records all of its tabs.

Murmur remembers the app you picked last time and picks it again if it's playing. If it isn't, it uses **All computer audio**. Starting a meeting from the call prompt picks the call app for you, and remembers it too.

While recording, a chip shows what Murmur listens to for the other side. If the app closes, the chip says **Waiting for [app]…** and Murmur reconnects by itself when the app plays sound again. Your mic keeps recording meanwhile.

> Choosing an app needs Windows 10 version 2004 or later. On older versions the picker is hidden and All computer audio is used.

### You and everyone else

Your microphone is always **You**. The other people on the call are recorded from the source you chose under **Listen to** (by default, your default speakers or headphones) and labelled by voice: Speaker 1, Speaker 2, and so on. The two level meters at the top show both sides.

While someone on the other side is mid-sentence, a grey draft of what they've said so far updates every second and a half. It's replaced by the final line when they pause.

If you use speakers rather than a headset, your mic also hears the other side. Murmur drops your lines that repeat what was just said remotely, but a headset gives the cleanest result.

### Translation

Turn on *Settings → Meetings → Translate to English* and every line in another language gets an English translation underneath. It runs on this PC by default (TranslateGemma). For meetings held in Japanese, set *Meeting language* to Japanese: that's more accurate than detecting.

### You speak English, they speak Japanese

*Meeting language* is what the others speak; *Your language*, right under it, is what you speak into the mic. Set Meeting language to Japanese and Your language to English, and turn on Translate to English: their lines get an English translation underneath, and yours stay as you said them.

Left at "Same as meeting", your mic uses the meeting language too.

### Fixing who said what

Click a speaker's name in the transcript. **Who's speaking?** opens:

- **This line** or **These N lines** changes only that part of the conversation.
- **All N lines** renames that speaker everywhere, including lines still to come. Name someone once and every line follows.
- Pick a name from the list, or type a new one. Picking someone who's already there under **All N lines** merges the two into one person.
- To move a single line, use the person button at the end of that line.

You is always your microphone, so it can't be renamed everywhere.

### Remembered voices

Once you name someone, Murmur learns their voice. In later meetings and transcribed files it names them for you: during the meeting once they've said a few sentences, or when it sorts out speakers at the end. A name Murmur filled in this way has a small sound-wave mark next to it.

- **Wrong person?** Click the name and pick or type the right one under **All N lines**. Murmur relearns that meeting, so the mistake doesn't stick.
- Murmur learns only from names you gave. Names it filled in itself teach it nothing until you change them.
- Two people never get the same name in one meeting. When two voices sound like the same person, the closer one gets the name.
- Your own voice (**You**) is never learned.

*Settings → Remembered voices* lists everyone Murmur knows. **Rename** fixes a spelling (renaming "Organiser" to "Organizer" merges the two), and **Forget** deletes a voice. Meetings it was learned from won't teach it again; naming the person in a new meeting starts over. Turn **Remember voices** off to stop learning and recognising.

> A voice print is a short list of numbers that describes how someone sounds, not a recording. Prints are kept in Murmur's database on this PC and never leave it. People who sound alike, or a bad line (a call that cuts out), can still fool it; check the names after an important meeting.

### Editing the transcript

Click a line to fix its text. **Enter** saves, **Esc** cancels. Selecting text with the mouse doesn't open the editor, so you can still copy. If the meeting is being translated, the line is translated again.

After every change an **Undo** bar appears at the bottom for 10 seconds. This works while recording and in saved meetings.

### What did I miss?

While recording, click **What did I miss?** for a short recap of the last 2, 3, 5 or 10 minutes, written by the cloud model.

This is the one meeting feature that always uses the cloud, so it asks first. The panel says what will be sent, and nothing leaves this PC until you click **Send to the cloud model**. It asks again each time you open it. It needs an API key.

### Notes

When you stop, Murmur re-checks who said what and then writes notes: topics, decisions and next steps. By default the notes are written on this PC by the Notes model. A checklist shows each step:

- Separating speakers
- Loading the notes model
- Reading the transcript, with a percentage
- Writing the notes, with a live preview and word count

You can keep using Murmur meanwhile, or click **Skip notes**. If a step runs long you'll see **Taking longer than usual…**. To have the cloud model write notes instead (faster, and no 17 GB model), switch *Settings → Meetings → Notes* to the cloud model.

**If the notes model isn't installed**, Murmur doesn't quietly use the cloud. It stops, keeps any notes you already have, and offers **Use the cloud model this time**. Click it only if you're happy to send that transcript, or download the Notes model in *Settings → Components*.

### Saved meetings

Open a meeting from the list to see its **Notes** and **Transcript**. Click the title to rename it. From there you can copy the notes, write or regenerate them, and delete the meeting.

If you edit the transcript after the notes were written, you'll see **The transcript changed after these notes were written** with a **Regenerate** button.

Each meeting's audio is kept in the recordings folder (*Settings → Meetings → Recordings folder*) until you delete the meeting. Deleting a meeting deletes its audio too.

### Call detection

When Zoom, Teams or another app has been using your microphone for a few seconds, Murmur shows a banner: **[App] is using your microphone**, with **Transcribe this call**. Clicking it starts a meeting named after the app. Dismiss it to ignore that call. Nothing is recorded until you click.

The banner doesn't appear while a meeting is already recording. Turn it off in *Settings → Meetings → Offer to transcribe calls*.

### Calendar

Link your Outlook calendar and Murmur knows which meeting you're in. When you start a recording (or click **Transcribe this call**), the meeting that's on now, or starts within 10 minutes, is used:

- **Title:** the meeting is named after it, unless you typed a title.
- **Spelling hints:** its subject, the people invited and the start of its description are given to the speech engine along with your own "What's it about?" topic, so names and jargon come out right (Whisper only).
- **Speaker names:** the people invited are offered in **Who's speaking?**, under Invited.

The Meetings page shows the meeting it will use, e.g. **Now: Weekly sync · until 3:30 PM**. All-day events and cancelled meetings are skipped; when two meetings overlap, the one that fills more of the next half hour wins. Transcribing a file never uses the calendar.

**Getting the link (Outlook on the web)**

1. Open Outlook on the web (`outlook.office.com`) and click the gear to open Settings.
2. Go to *Calendar → Shared calendars*.
3. Under **Publish a calendar**, pick your calendar and **Can view all details** (sometimes called Full details), then click **Publish**.
4. Two links appear. Click the **ICS** link, choose **Copy link**, and paste it in *Settings → Meetings → Calendar*, then click **Connect**.

> Anyone who has the link can read your calendar, so Murmur stores it encrypted like your API keys and only shows its start. To cut the link off, choose **Unpublish** in the same Outlook settings. Some work accounts have publishing turned off by their IT admin: if there's no "Publish a calendar" section, ask them. Outlook doesn't always include the invited people in published calendars; then only the title and description are used.

Murmur reads the calendar when you connect it, when you click the refresh button next to it, and every 15 minutes while it runs. **Remove** deletes the link and forgets the meetings it read.

## Command Mode

### Rewrite selected text by voice

Select text in any app, hold **Ctrl + Win + Alt** and say what to change, then let go. Murmur replaces the selection with the result. Things to try: "make this shorter", "fix the grammar", "turn this into bullet points", "translate to Japanese".

1. Turn it on in *Settings → Command Mode* and download the **Command model** there (about 5.7 GB, once).
2. Select some text, for example a paragraph in an email.
3. Hold **Ctrl + Win + Alt**, say your instruction, and let go. The pill says **Rewriting…** while it works.

- **Nothing selected?** Murmur writes new text at the cursor instead ("write a polite reply saying I'll be late").
- **Changed your mind?** Press Ctrl+Z in the app: the rewrite was pasted, so it undoes like any paste. The original is also kept in History under "show original".
- Hold the keys while you speak; a quick tap does nothing.
- It never runs in terminals or password managers.

> It runs on this PC. The model stays loaded while Command Mode is on and unloads after a few idle minutes (you can change that), and it makes room when meeting notes are being written. It only uses the cloud model if you choose that in *Settings → Command Mode*; if the local model is missing it stops and tells you, and nothing is sent.

## Search, playback & export

### Search

**Search everything:** click *Search* at the top of the sidebar, or press **Ctrl + K** anywhere in Murmur. One box looks through settings, Help and Privacy, your Dictionary (words, replacements and snippets), every meeting (titles, notes and transcripts) and your dictation history. Results are grouped by where they are; type a page's name ("Meetings") to jump straight there.

- **↑ + ↓**: Move through the results.
- **Enter**: Open the result: the setting, topic, word, meeting line or dictation is shown and briefly lit up.
- **Esc**: Close the search and go back to where you were.

Each page still has its own search box too:

- **Meetings:** type in the search box at the top of the Meetings page (or press Ctrl+F there). It looks through titles, notes and every transcript. Click a result to open that meeting at the matching line.
- **Inside a meeting:** press Ctrl+F on the meeting page. Enter jumps to the next match, Shift+Enter to the previous one, Esc closes the find bar.
- **Dictation history:** use the search box above History on the Home page.

### Listen to a meeting

A player sits at the bottom of a meeting's page, with both sides of the call mixed together. To hear a particular moment, hover a line and click its time: playback starts there. Meetings whose recording was deleted or moved have no player.

### Export or copy

On a meeting's page, use the export button to save it as:

| Format | What you get |
|---|---|
| Markdown | Title, date, notes and the full transcript with times and speakers. |
| Plain text | The same, without formatting. |
| Subtitles (SRT or VTT) | The transcript as captions, to play with the recording in a video player. |
| Recording (WAV) | The meeting's audio, your mic and everyone else mixed as in playback. Full quality, about 115 MB an hour. |
| Recording (MP3) | The same audio at about a quarter of the size (29 MB an hour). Needs the Video & audio decoder from Settings → Components. |

The recording choices appear when the meeting still has its audio (it's kept until you delete the meeting). Copy transcript puts the whole transcript on the clipboard instead.

## Transcribe a file or link

### Audio or video files

Turn a recording you already have into a meeting with a transcript, speakers and notes: a voice memo, a recorded call, a video.

1. On the Meetings page, click **Choose file…** (under Transcribe a file or link) and pick the file, or drag the file onto the page.
2. Watch the progress: reading the file, transcribing (with a percentage), separating speakers, writing notes.
3. The meeting opens when it's done, named after the file.

- **WAV** files work straight away. **MP3, M4A, MP4, MOV, MKV, WebM** and most other audio and video need the free **Video & audio decoder** (115 MB). Murmur offers to download it the first time; nothing downloads until you click.
- Cancel while it's transcribing and the half-done meeting is removed. Skip notes later and the transcript stays.
- A file can't be transcribed during a live meeting, and a meeting can't start while a file is being transcribed.
- Notes follow the same rules as meetings: on this PC unless you chose the cloud, and never sent without asking.

### YouTube and other links

Transcribe a talk, lecture or interview straight from its web page: YouTube, Vimeo and the many other video and audio sites the free **yt-dlp** tool knows.

1. Copy the video's address from your browser. On the Meetings page, click **Paste link…**, paste it and click **Transcribe**. Or press Ctrl+V anywhere on the Meetings page (outside a text box) and the link field opens with it.
2. Watch the progress: downloading the sound (with a percentage), then the same steps as a file.
3. The meeting opens when it's done, named after the video, with its address under the title.

- The first time, Murmur offers to download the **Link reader** (yt-dlp, 18 MB) and, if you don't have it yet, the **Video & audio decoder** (115 MB). Nothing downloads until you click.
- Only the sound is downloaded, into that meeting's folder, and it's deleted once it's been read. The meeting keeps its own recording for playback, like a transcribed file.
- Public videos only: Murmur doesn't sign in to sites or use your browser's cookies, so private, members-only and age-restricted videos can't be transcribed. Live streams can be once they've ended.
- Sites change often, and an old link reader can stop working with them. When Murmur comes with a newer one, *Settings → Components* shows **Update available** next to the Link reader.
- Only transcribe videos you're allowed to use.

### Faster English transcripts (Parakeet)

For meetings and files in English you can switch the speech engine to **Parakeet** in *Settings → Meetings → English speech engine* (it appears when the meeting language or your language is English). Parakeet is faster, writes what was said word for word and doesn't invent names, but it only knows English and can't use your Dictionary words as hints. It needs the **English speech model** (482 MB) from *Settings → Components*.

Dictation can use Parakeet too: pick it in the speech model list in *Settings → Speech engine*. On a PC without a fast NVIDIA graphics card it's several times quicker than Whisper. It's used when your dictation language is English or Detect automatically; for other languages Whisper still does the work.

## History

### Your dictations on Home

Home lists your recent dictations by day, with the app you dictated into, the word count and how long Murmur took. Use the buttons beside each one to copy or delete it.

- **Polished · show original** switches a polished dictation to what you actually said.
- Select a few words and click **Always write as…** to make a replacement.
- The tiles at the top show words today, total words, your speaking pace and Murmur's average turnaround.

History is stored only on this PC.

## Settings overview

### What's where

|  |  |
|---|---|
| **Dictation** | Shortcut, language, translate to English, polish (this PC or the cloud), spoken commands, paste last dictation, learn from corrections. |
| **Meetings** | Meeting language, translation and who does it (this PC or the cloud), notes engine, recordings folder, call detection. |
| **Cloud AI** | Which provider (Claude, ChatGPT or Gemini), your API key and the model. |
| **Behavior** | Sounds, the space after each dictation, restoring the clipboard. |
| **Components** | What's installed, downloads, the components folder, and setup again. |
| **Speech engine** | This PC, whether the speech engine is running (with a restart button), the speech model list (Whisper in seven sizes, or Parakeet), Free graphics memory, and Test speed. |
| **Advanced paths** | Where each engine and model file is. Filled in for you when a component installs. |
| **Start fresh** | Erase everything Murmur keeps and start over from setup (see Troubleshooting → Starting over). |

Changes save on their own; a small Saved message confirms it.

## Troubleshooting

### The shortcut does nothing

- Another app may use the same keys. **Ctrl + Win** can clash with PowerToys, virtual-desktop tools or another dictation app. Pick different keys in *Settings → Dictation → Shortcut* (Right Alt or Right Ctrl work well) or change the other app.
- Check the chip on Home. It should say **Ready · on-device**. If it says **Engine offline**, use the restart button in *Settings → Speech engine*.
- Make sure Murmur is still running in the tray. Closing the window keeps it running, but Quit Murmur stops it.

### Murmur doesn't hear me

- Murmur uses your Windows default microphone. Check which one that is in Windows' Sound settings.
- In Windows Settings → Privacy & security → Microphone, **Let desktop apps access your microphone** must be on.

### Murmur only hears me in a call

By default Murmur records whatever plays on your **default** speakers or headphones. If your call app plays to a different headset, the "Them" meter stays flat and only your lines appear. In *Meetings → Listen to*, pick that app (for example **Teams**) and start the recording. Picking an app works whatever device it plays to.

### The first use is slow

Models have to load into memory before they can work. The speech model loads when Murmur starts. The translator loads the first time it's needed, and the notes model only while it writes notes, so the first translation and every set of local notes take longer to start. After that, dictation usually takes a fraction of a second on an NVIDIA graphics card, and one to three seconds without one.

### Notes stopped: the notes model is missing

Notes are set to run on this PC, but the Notes model isn't installed. Murmur never switches to the cloud on its own, so it stops and asks. Download the Notes model in *Settings → Components* (about 17.6 GB, and it needs a graphics card with about 17 GB of memory), click **Use the cloud model this time**, or switch *Settings → Meetings → Notes* to the cloud model.

### The speech engine won't start

On an NVIDIA PC the speech engine needs a graphics driver from version 551 or newer. Update the driver, then restart the engine in *Settings → Speech engine*. Until then Murmur can dictate on the processor: it switches to the **Backup speech engine** by itself when that's installed, or *Settings → Speech engine* offers to download it (9 MB). If a component shows an error in *Settings → Components*, click **Retry**.

### Paste last says there's nothing to paste

It only pastes dictations from the last 10 minutes. Older ones are still in your history on Home, where you can copy them.

### Starting over

*Settings → Start fresh → Erase everything…* deletes everything Murmur keeps about you and restarts into first-run setup, as if you'd just installed it:

- Settings: your shortcuts, Dictionary words, replacements and snippets.
- API keys and the calendar link.
- Your dictation history.
- Every meeting, with its transcript, notes and recordings.
- Remembered voices.

**Keep downloaded models** is ticked to begin with, so the speech engine and models stay and setup finds them ready. Untick it to delete what Murmur downloaded into its components folder too. Model files from other apps (LM Studio, Ollama, Hugging Face) that you chose to use are never touched, and neither is anything else in your folders: Murmur deletes only the files it wrote, and a Recordings or components folder you picked is removed only if nothing else is left in it.

Murmur asks twice, because it can't be undone. It won't start while a meeting is being recorded or wrapped up, a file or link is being transcribed, or downloads are running; it tells you what to stop first. Some files are in use while Murmur runs, so they're deleted as it starts again.

> Uninstalling Murmur on its own keeps your data, so a reinstall picks up where you left off. To remove it, use Start fresh before you uninstall, or delete `%APPDATA%\com.joeraasch.murmur`, `%LOCALAPPDATA%\com.joeraasch.murmur` and `%LOCALAPPDATA%\Murmur` yourself afterwards (plus your Recordings or components folder if you chose your own).

### Reporting a problem or suggesting a feature

At the bottom of this page, **Report a problem** and **Suggest a feature** open a short form on GitHub in your browser. A problem report starts with your Murmur version, Windows version and type of PC filled in, so there's less to type. Nothing is sent until you submit the form there, and you'll need a free GitHub account.

> Reports are public. Leave out transcripts, people's names, API keys and anything else private.

# Privacy

## In short

### Nothing goes to the cloud on its own

Speech recognition, spoken commands, replacements, snippets, local translation, speaker separation and local notes all run on this PC. Murmur only goes online when you download components, and when you use a cloud feature you turned on or approved.

When something set to run locally can't (say, the notes model is missing), Murmur stops and asks. It never falls back to the cloud by itself.

There are no accounts, no analytics, no crash reports and no update checks.

## What goes online

### Component downloads

Only when you click Download, in setup or in *Settings → Components*. Files come from the projects' official releases:

| Site | What |
|---|---|
| `github.com` | Speech engine (whisper.cpp), language model engine (llama.cpp), meeting models (sherpa-onnx), video & audio decoder (FFmpeg), link reader (yt-dlp) |
| `huggingface.co` | Speech model, translation model, notes model |

Both sites hand the actual file over to their download servers. Murmur only follows secure (https) links, and checks every file against a SHA-256 fingerprint built into Murmur. A file that doesn't match is thrown away. The request carries nothing about you. Murmur uses your Windows proxy settings for this and its other internet requests.

Files picked from a folder you already have are checked the same way. Engines and meeting models are copied into a private folder only you can change; big models on a network share are copied too, and ones used where they are get checked again if they ever change.

### Transcribing a link

Only when you paste a link and click Transcribe. The link reader (yt-dlp) then opens that page and downloads its sound straight from the site, much as your browser would, so the site sees your internet address and the video you asked for. It doesn't sign in or read your browser's cookies, and Murmur turns off its settings files, plugins and cache.

The sound is saved in that meeting's folder, transcribed on this PC, and deleted once it's been read. The meeting keeps the page's address. Links to this PC or to local network addresses typed as numbers (like 192.168.x.x) are refused; site names are looked up by the link reader.

### Cloud AI, only when you use it

Requests go only to the provider you chose (the cloud model right now), with your own API key: `api.anthropic.com` for Claude, `api.openai.com` for ChatGPT, or `generativelanguage.googleapis.com` for Gemini.

| Feature | When, and what's sent |
|---|---|
| **Polish** | When you turn it on and set it to the cloud (local polish sends nothing). Each dictation's text, the name of the app you're dictating into, your dictionary words and short replacement spellings (not ones with numbers or @), and your snippet triggers (not the snippet text). |
| **Dictation translation** | When Translate to English is on and Translation is set to the cloud. The same as polish. |
| **Meeting translation** | When it's on and set to the cloud. Each line to translate, with up to six earlier lines for context. A line you edit is sent again to re-translate it. |
| **Notes** | When Notes is set to the cloud. The whole transcript, with speaker names, times and any translations. |
| **Use the cloud model this time** | Only when you click it, after local notes couldn't run. The whole transcript of that one meeting. |
| **What did I miss?** | Only after you click Send. The last 2 to 10 minutes of the transcript, as you chose. |
| **Model list** | When you open Settings with a key saved, Murmur asks the provider which models your key can use, for the Model list. Only the key is sent. |

Your audio is never sent anywhere: only text. What the provider does with it is covered by their own data policy. With a free Gemini key, Google may use what you send to improve its products and people may review it; a paid (billing) key doesn't. Murmur never follows a redirect with your key, so it only ever goes to the provider's own address.

### Your calendar, when you link it

With a calendar link saved (*Settings → Meetings → Calendar*), Murmur downloads that calendar from Outlook (`outlook.office365.com`, or whatever site the link points to) when you connect it, when you click refresh, and every 15 minutes while it runs. Nothing is sent but the request for the link itself. The meetings it reads stay in memory; only the title and invited names of the meeting you record are saved with that meeting. Without a link, Murmur never contacts a calendar.

### Problem reports, when you send one

**Report a problem** (bottom of Help) opens a GitHub form in your browser with these lines filled in: the Murmur version, the Windows version, the graphics card and memory, the type of PC, and whether dictation uses Whisper (with the model's file name) or Parakeet. No transcripts, dictation, names, folders or keys. Murmur itself sends nothing; the form reaches GitHub, publicly, only if you submit it.

## Helpers on this PC

### Speech and translation servers

The speech engine (whisper-server) and the translator (llama-server) run as small servers inside Murmur. They listen only on `127.0.0.1`, which other computers can't reach, and each launch gets a new random secret, so even web pages open in your browser can't use them. They stop when Murmur quits.

### Reading back what Murmur typed

Learning from corrections reads the text box Murmur just typed into, for one minute, never in password fields, terminals or password managers. What it reads stays in memory and is never saved or sent. (VS Code's built-in terminal looks like the editor to Windows, so it's treated as the editor.)

### The clipboard

Murmur types by pasting: it puts the text on the clipboard, presses Ctrl+V, and then puts back what you had copied. Its own text and what it puts back are marked so Windows clipboard history (Win+V), cloud clipboard sync and clipboard tools skip them. If what you had copied came from a password manager, Murmur leaves the clipboard empty instead of putting the password back, so the password manager can still clear it on time.

Pasting into a terminal never includes a line break (it would run the command): line breaks become spaces.

Command Mode reads your selection through Windows accessibility first. Only apps that don't support that get a Ctrl+C; Murmur restores the clipboard right after, but if Win+V clipboard history is on, Windows may already have kept that copy. History keeps your spoken instruction and the result, never the text you selected.

### Remembered voices

When you name a speaker in a meeting, Murmur keeps a voice print of that person (numbers describing how they sound, worked out on this PC from the meeting's recording) in its database, so it can name them in later meetings. Voice prints are never sent anywhere. Settings → Remembered voices lists them; Forget deletes one, and turning Remember voices off stops learning new ones.

## Your API keys

### Encrypted for your Windows account

API keys are encrypted with Windows' own data protection (DPAPI), so only your Windows account on this PC can read them. They're kept in `api-keys.bin`, not in the settings file, and Murmur's window only ever shows the last four characters. Each key is sent only to its own provider. Your calendar link is kept the same way, and the window only shows its site and last four characters.

## Where your data is

### On this PC

| What | Where |
|---|---|
| Settings, dictionary, replacements, snippets | `%APPDATA%\com.joeraasch.murmur\settings.json` |
| API keys and calendar link (encrypted) | `%APPDATA%\com.joeraasch.murmur\api-keys.bin` |
| Dictation history, meetings, transcripts, notes and voice prints | `%LOCALAPPDATA%\com.joeraasch.murmur\murmur.sqlite` |
| Meeting audio | `%LOCALAPPDATA%\Murmur\meetings` by default (Settings → Meetings → Recordings folder) |
| Engines and models | The components folder you chose in setup |

Deleting a dictation or a meeting removes it from the database; deleting a meeting also deletes its audio. Voices learned from a deleted meeting stay remembered until you Forget them in Settings. Uninstalling Murmur leaves these files, so a reinstall keeps your history.

Settings → Start fresh erases all of it at once (keeping the downloaded models unless you untick that) and restarts into setup. Model files from other apps are never touched.

The database stays on this PC rather than in your roaming Windows profile. Older versions kept it in %APPDATA%; Murmur copies it over once, checks the copy, and renames the old file to murmur.sqlite.moved-to-local instead of deleting it. If your API key file can't be read (say, it came from another PC), Murmur keeps it as api-keys.bin.unreadable-… rather than overwriting it.
