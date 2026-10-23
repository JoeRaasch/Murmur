// Every section and row on the Settings page, as data. The Settings page renders each row's
// label (and its hint, unless the hint depends on other settings) from here, and the
// search in the sidebar searches this list, so the two can't drift apart.
// `settingsIndex.test.ts` fails if a Row on the page has no entry here, or the other way round.
//
// No runtime imports: the unit tests load this file straight into Node.

export interface SettingRowDef {
  /** Stable id, unique within its section; the full id is "section.row". */
  id: string;
  label: string;
  /** Shown under the label. Rows whose hint changes with other settings show their own, but this is still what search reads. */
  hint: string;
  /** Other words people might search for (not shown). */
  keywords?: string;
  /** The row only shows while this other row (full id) is turned on; search then opens that one. */
  under?: string;
  /** Why the row may be hidden, shown in search results: "Shows when Polish is on". */
  when?: string;
}

export interface SettingSectionDef {
  id: string;
  title: string;
  keywords?: string;
  rows: readonly SettingRowDef[];
}

export const SETTINGS_SECTIONS = [
  {
    id: "dictation",
    title: "Dictation",
    rows: [
      { id: "shortcut", label: "Shortcut", hint: "Hold to talk. Tap once to go hands-free, then press again to finish.", keywords: "hotkey keys keyboard push to talk" },
      { id: "language", label: "Language", hint: "Picking your language is a little faster and more accurate than detecting it." },
      {
        id: "translate",
        label: "Translate to English",
        hint: "Speak any language and Murmur types English. Uses TranslateGemma on this PC, or the cloud model.",
        keywords: "translation japanese",
      },
      {
        id: "polish",
        label: "Polish",
        hint: "Tidies what you said with an AI model: punctuation and filler words (Light), or also self-corrections and tone (Full). Adds a moment on this PC, about a second in the cloud.",
        keywords: "cleanup clean up filler um uh",
      },
      {
        id: "polish-engine",
        label: "Polish runs on",
        hint: "Local (Qwen 3.5 9B on your GPU, nothing leaves this PC) or the cloud model, which needs an API key.",
        under: "dictation.polish",
        when: "Shows when Polish is on",
      },
      {
        id: "polish-style",
        label: "How much polish changes",
        hint: "Light: punctuation, capitals and um/uh only, every other word as you said it. Full: also self-corrections, lists and tone. If polish changes too much, Murmur types what you said instead.",
        keywords: "cleanup light full reword mutate change words",
        under: "dictation.polish",
        when: "Shows when Polish is on",
      },
      {
        id: "polish-model",
        label: "Polish model",
        hint: "Loads when you start talking and stays loaded (about 7 GB of GPU memory) until it's been idle a while. Steps aside while meeting notes are written; dictation then pastes unpolished.",
        keywords: "qwen download",
        under: "dictation.polish",
        when: "Shows when Polish runs on this PC",
      },
      {
        id: "spoken-commands",
        label: "Spoken commands",
        hint: 'Say "new line", "new paragraph", "comma", "period", "question mark" or "scratch that" (removes the last sentence). Works without polish.',
        keywords: "punctuation",
      },
      { id: "paste-last", label: "Paste last dictation", hint: "Types your last dictation again, wherever the cursor is.", keywords: "shortcut hotkey repeat" },
      {
        id: "learn",
        label: "Learn from corrections",
        hint: "When you retype a word Murmur typed, it offers to always write it your way. It reads only the box it just typed into, for a minute while that window stays in front. Never password fields, terminals or password managers, and never numbers, emails or links.",
        keywords: "replacements suggestions",
      },
    ],
  },
  {
    id: "command",
    title: "Command Mode",
    rows: [
      {
        id: "enabled",
        label: "Rewrite by voice",
        hint: 'Select text in any app, hold the shortcut and say what to change: "make this shorter", "translate to Japanese", "turn this into bullet points". With nothing selected, Murmur writes what you ask for at the cursor. Never in terminals, password fields or password managers.',
        keywords: "command mode",
      },
      {
        id: "shortcut",
        label: "Shortcut",
        hint: "Hold while you speak, then let go. Ctrl+Z in the app undoes the change.",
        keywords: "hotkey keys keyboard command mode",
        under: "command.enabled",
        when: "Shows when Command Mode is on",
      },
      {
        id: "engine",
        label: "Runs on",
        hint: "Local (Qwen 3.5 9B on your GPU, nothing leaves this PC) or the cloud model, which needs an API key.",
        keywords: "command mode",
        under: "command.enabled",
        when: "Shows when Command Mode is on",
      },
      {
        id: "model",
        label: "Command model",
        hint: "Stays loaded while Command Mode is on (about 7 GB of GPU memory), so rewrites start straight away. Steps aside while meeting notes are written.",
        keywords: "qwen download",
        under: "command.enabled",
        when: "Shows when Command Mode runs on this PC",
      },
      {
        id: "idle",
        label: "Unload when unused",
        hint: "Frees the GPU memory; the next rewrite then takes a few seconds longer.",
        keywords: "command mode memory vram",
        under: "command.enabled",
        when: "Shows when Command Mode runs on this PC",
      },
    ],
  },
  {
    id: "meetings",
    title: "Meetings",
    rows: [
      {
        id: "language",
        label: "Meeting language",
        hint: "What the others speak. Choose Japanese for meetings held in Japanese; it's more accurate than detecting.",
      },
      {
        id: "my-language",
        label: "Your language",
        hint: "What you speak into the mic. Choose English when you speak English and the others speak Japanese.",
        keywords: "meeting language mic",
      },
      {
        id: "engine",
        label: "English speech engine",
        hint: "Whisper, the same engine as dictation, or Parakeet: faster, writes what was said word for word and never invents names.",
        keywords: "parakeet whisper",
        under: "meetings.language",
        when: "Shows when a meeting language is English",
      },
      {
        id: "translate",
        label: "Translate to English",
        hint: "Adds an English line under everything said in another language.",
        keywords: "meeting translation japanese",
      },
      {
        id: "translation",
        label: "Translation",
        hint: "Runs TranslateGemma on your GPU, about 0.15 s a line, or the cloud model. Also used for dictation.",
        keywords: "translategemma local cloud",
      },
      {
        id: "translator-model",
        label: "Translator model",
        hint: "TranslateGemma's load state.",
        keywords: "translategemma",
        under: "meetings.translation",
        when: "Shows when translation runs on this PC",
      },
      {
        id: "notes",
        label: "Notes",
        hint: "Runs Qwen 3.8 27B on your GPU, loaded only while writing notes, or the cloud model, faster and better for long meetings.",
        keywords: "meeting notes summary local cloud",
      },
      { id: "recordings", label: "Recordings folder", hint: "Each meeting's audio is kept here until you delete the meeting.", keywords: "audio folder path" },
      {
        id: "calls",
        label: "Offer to transcribe calls",
        hint: "When Zoom, Teams or another app starts using your mic, Murmur asks if you want a transcript.",
        keywords: "call detection zoom teams",
      },
      {
        id: "calendar",
        label: "Calendar",
        hint: "Your Outlook calendar's ICS link. The meeting on now names the recording, and its subject and attendees help spell names. Read every 15 minutes; the link is stored encrypted.",
        keywords: "outlook ics link",
      },
    ],
  },
  {
    id: "voices",
    title: "Remembered voices",
    rows: [
      {
        id: "remember",
        label: "Remember voices",
        hint: "When you name a speaker, Murmur learns their voice and names them in later meetings and files. Voice prints stay on this PC.",
        keywords: "speakers people names",
      },
    ],
  },
  {
    id: "cloud",
    title: "Cloud AI",
    rows: [
      {
        id: "provider",
        label: "Provider",
        hint: "Used for polish and recaps, and for translation or notes when they're set to the cloud.",
        keywords: "claude chatgpt gemini anthropic openai google",
      },
      {
        id: "key",
        label: "API key",
        hint: "Encrypted for your Windows account on this PC.",
        keywords: "anthropic openai google claude chatgpt gemini",
      },
      { id: "model", label: "Model", hint: "Every model your key can use is listed.", keywords: "claude chatgpt gemini" },
    ],
  },
  {
    id: "behavior",
    title: "Behavior",
    rows: [
      { id: "sounds", label: "Sounds", hint: "A soft chime when listening starts and stops.", keywords: "chime audio" },
      { id: "trailing-space", label: "Add a space after each dictation", hint: "So back-to-back dictations don't run together.", keywords: "trailing space" },
      {
        id: "clipboard",
        label: "Restore clipboard",
        hint: "Puts back whatever you had copied (text, images, files) after Murmur pastes.",
        keywords: "paste copy",
      },
    ],
  },
  {
    id: "components",
    title: "Components",
    keywords: "downloads models engines lm studio ollama hugging face existing file already have",
    rows: [
      { id: "folder", label: "Components folder", hint: "Where the engines and models are kept.", keywords: "models downloads path" },
      { id: "hardware", label: "Get what this PC needs", hint: "Downloads what's recommended for this PC (Speech engine below says why), or runs setup again.", keywords: "gpu nvidia cuda setup hardware download all missing recommended" },
    ],
  },
  {
    id: "engine",
    title: "Speech engine",
    rows: [
      {
        id: "this-pc",
        label: "This PC",
        hint: "The graphics card and memory Murmur found, and what this PC is good for.",
        keywords: "hardware gpu nvidia graphics card vram memory ram tier",
      },
      {
        id: "status",
        label: "Status",
        hint: "whisper.cpp on your GPU or processor. Audio never leaves this PC. Restart it here.",
        keywords: "whisper restart engine",
      },
      {
        id: "model",
        label: "Speech model",
        hint: "Turns your voice into text. Whisper in seven sizes (about 100 languages) or NVIDIA Parakeet (English, fast on the processor), each with its download size and memory. Switch, download, or move sizes you don't use to the Recycle Bin.",
        keywords: "whisper parakeet dictation engine english tiny base small medium turbo large accuracy vram graphics memory download delete remove recycle bin size",
      },
      {
        id: "idle",
        label: "Free graphics memory",
        hint: "Unloads the speech model when you haven't used it for a while, for other programs on the graphics card. The next dictation then takes a second or two longer.",
        keywords: "vram gpu memory unload idle sleep",
      },
      {
        id: "speed",
        label: "Test speed",
        hint: "Times a short built-in sentence with the engine you use, and suggests a faster setup if it's slow.",
        keywords: "benchmark speed slow latency",
      },
    ],
  },
  {
    id: "advanced",
    title: "Advanced paths",
    keywords: "files folders",
    rows: [
      { id: "model-path", label: "Speech model file", hint: "Where the whisper model is.", keywords: "whisper ggml path" },
      { id: "whisper-server", label: "Speech server", hint: "whisper-server.exe.", keywords: "whisper path" },
      { id: "llama-server", label: "llama.cpp server", hint: "Runs the local translator and notes models.", keywords: "path" },
      { id: "translation-model", label: "Translator model", hint: "The TranslateGemma file.", keywords: "translategemma path gguf choose lm studio ollama" },
      { id: "notes-model", label: "Notes model", hint: "The Qwen notes model file.", keywords: "qwen path gguf choose lm studio ollama" },
      { id: "command-model", label: "Command model", hint: "The Qwen model file for Command Mode and polish.", keywords: "qwen path gguf choose lm studio ollama" },
      { id: "ffmpeg", label: "Video & audio decoder", hint: "ffmpeg.exe, for transcribing files other than WAV.", keywords: "ffmpeg path" },
      { id: "link-reader", label: "Link reader", hint: "yt-dlp.exe, for transcribing YouTube and other links.", keywords: "yt-dlp youtube path" },
    ],
  },
  {
    id: "start-fresh",
    title: "Start fresh",
    keywords: "reset erase",
    rows: [
      {
        id: "erase",
        label: "Erase everything and start over",
        hint: "Settings, API keys, history, meetings and recordings, remembered voices. Murmur restarts into setup.",
        keywords: "reset factory wipe delete all data clear remove uninstall start over",
      },
    ],
  },
] as const satisfies readonly SettingSectionDef[];

type Section = (typeof SETTINGS_SECTIONS)[number];

export type SettingSectionId = Section["id"];

/** "section.row", checked by TypeScript, so a Row can only name a row that's listed here. */
export type SettingId = Section extends infer S
  ? S extends { id: infer A extends string; rows: readonly (infer R)[] }
    ? R extends { id: infer B extends string }
      ? `${A}.${B}`
      : never
    : never
  : never;

export interface SettingEntry extends SettingRowDef {
  /** "section.row" */
  key: string;
  section: SettingSectionDef;
}

/** Every row, with its full id and section. */
export const SETTING_ROWS: SettingEntry[] = SETTINGS_SECTIONS.flatMap((section: SettingSectionDef) =>
  section.rows.map((row) => ({ ...row, key: `${section.id}.${row.id}`, section })),
);

const byKey = new Map(SETTING_ROWS.map((r) => [r.key, r]));

export function settingRow(id: SettingId): SettingEntry {
  return byKey.get(id)!;
}

export function settingSection(id: SettingSectionId): SettingSectionDef {
  return SETTINGS_SECTIONS.find((s) => s.id === id)!;
}

/** The id a component's row carries in Settings → Components. */
export const componentRowId = (component: string) => `components.item-${component}`;
