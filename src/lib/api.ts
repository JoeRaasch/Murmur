import { invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/**
 * The window can load before the backend has finished starting and registered
 * its state; calls made in that moment fail with "state not managed". Retry
 * those briefly instead of leaving the page blank.
 */
export async function invoke<T>(command: string, args?: InvokeArgs): Promise<T> {
  for (let attempt = 0; ; attempt++) {
    try {
      return await tauriInvoke<T>(command, args);
    } catch (e) {
      if (attempt >= 50 || !String(e).includes("state not managed")) throw e;
      await new Promise((r) => setTimeout(r, 100));
    }
  }
}

/**
 * A shortcut as Windows virtual-key codes, 1–3 keys. Generic modifier codes (0x10 Shift, 0x11 Ctrl,
 * 0x12 Alt, 0x5B Win) mean either side; side-specific codes (0xA0–0xA5) appear for single-key shortcuts.
 */
export type Hotkey = number[];

/** A replacement or a snippet. */
export interface Rule {
  heard: string;
  write: string;
}

/** Who translates and who writes notes: a model on this PC through llama.cpp, or the cloud provider. */
export type ModelEngine = "local" | "cloud";

/** The cloud model Murmur uses for polish, recaps, and translation or notes when set to "cloud". */
export type CloudProvider = "claude" | "openai" | "gemini";

/** Per provider: "…abcd" when a key is saved (or set in the environment), else null. The key itself never reaches the UI. */
export type ApiKeys = Record<CloudProvider, string | null>;

export interface Settings {
  hotkey: Hotkey;
  language: string;
  translate: boolean;
  whisperServer: string;
  modelPath: string;
  polishEnabled: boolean;
  /** Where polish runs: the command model on this PC, or the cloud model. */
  polishEngine: ModelEngine;
  /** "light": punctuation, capitals and filler words only; "full": also self-corrections, lists and tone. */
  polishStyle: "light" | "full";
  cloudProvider: CloudProvider;
  /** The Claude model. */
  polishModel: string;
  openaiModel: string;
  geminiModel: string;
  sounds: boolean;
  trailingSpace: boolean;
  restoreClipboard: boolean;
  dictionary: string[];
  /** Always-applied fixes: when whisper writes `heard`, Murmur writes `write`. */
  replacements: Rule[];
  /** Say `heard` (the trigger) and `write` is typed. */
  snippets: Rule[];
  /** "New line", "comma", "scratch that"… are carried out instead of typed. */
  spokenCommands: boolean;
  /** Pastes the last dictation again. Empty means off. */
  pasteLastHotkey: Hotkey;
  /** Watch for corrections to pasted text and offer them as replacements. */
  learnCorrections: boolean;
  /** Suggestions the user turned down; never offered again. */
  ignoredCorrections: Rule[];
  meetingLanguage: string;
  meetingTranslate: boolean;
  callDetection: boolean;
  translationEngine: ModelEngine;
  notesEngine: ModelEngine;
  /** llama.cpp's llama-server, used for both local models. */
  llamaServer: string;
  /** GGUF for the local translator (TranslateGemma). */
  translationModel: string;
  /** GGUF for the local notes model (Qwen). */
  notesModel: string;
  /** Where meeting recordings are kept, one folder per meeting. */
  meetingAudioDir: string;
  /** Command Mode: select text, hold `commandHotkey`, say what to change. */
  commandEnabled: boolean;
  commandHotkey: Hotkey;
  /** "local" unless the user chose the cloud for Command Mode. */
  commandEngine: ModelEngine;
  /** GGUF for the local command model. */
  commandModel: string;
  /** Unload the command model after this many idle minutes; 0 keeps it loaded. */
  commandIdleMinutes: number;
  /** Unload the speech engine after this many idle minutes to free graphics memory; `0` keeps it loaded. */
  speechIdleMinutes: number;
  /** ffmpeg.exe, for transcribing audio and video files. Filled in when the decoder installs. */
  ffmpegPath: string;
  /** Engine for meetings in English. Other languages always use whisper. */
  meetingEngine: "whisper" | "parakeet";
  /** What meetings are about, given to whisper as a hint ("Product planning: OKRs, KPIs, roadmap"). */
  meetingContext: string;
  /** Mic ("You") language in meetings; "" = same as meetingLanguage. */
  myMeetingLanguage: string;
  /** The app last chosen under Listen to (its key); empty = All computer audio. */
  meetingThemApp: string;
  /** Folder holding the Parakeet model. Filled in when it installs. */
  parakeetDir: string;
  /** yt-dlp.exe, for transcribing from a link. Filled in when the link reader installs. */
  linkReaderPath: string;
  /** Learn the voices of people named in meetings and name them automatically later. */
  rememberVoices: boolean;
  /** Speech model size (see Component.variants); "" keeps whatever modelPath points at. Set with setComponentVariant. */
  speechModel: string;
  /** Command/polish model size; "" as above. Set with setComponentVariant. */
  commandModelSize: string;
  /** The processor build of whisper-server, used when the GPU build won't start (NVIDIA PCs). */
  whisperServerCpu: string;
  /** Dictation engine. Parakeet only applies when the dictation language is English or "auto". */
  dictationEngine: "whisper" | "parakeet";
  /** The last speed test, if any. Set by runSpeedTest. */
  speedTest: SpeedTest | null;
}

/** How long dictating Murmur's built-in sample sentence took on this PC. */
export interface SpeedTest {
  seconds: number;
  engine: "whisper" | "parakeet";
  /** The whisper model's file name, or Parakeet's. */
  model: string;
  /** Ran on the graphics card. */
  gpu: boolean;
  /** Length of the sample, in seconds (about 7). */
  sampleSeconds: number;
}

export interface Entry {
  id: number;
  createdAt: string;
  text: string;
  rawText: string;
  app: string;
  durationMs: number;
  latencyMs: number;
  words: number;
  polished: boolean;
}

export interface Stats {
  wordsToday: number;
  wordsTotal: number;
  dictations: number;
  avgWpm: number;
  avgLatencyMs: number;
}

export type PhaseName =
  | "idle"
  | "listening"
  | "locked"
  | "processing"
  | "polishing"
  /** Command Mode is listening for an instruction. */
  | "command"
  /** Command Mode is rewriting the selection; `message` is the spoken instruction. */
  | "rewriting"
  /** Command Mode with nothing selected: writing new text; `message` is the instruction. */
  | "writing"
  | "done"
  | "error"
  | "cancelled";

export interface PhaseEvent {
  phase: PhaseName;
  message: string | null;
  words: number | null;
}

export interface EngineStatus {
  /** "asleep": unloaded after sitting idle (`speechIdleMinutes`); loads again when needed. */
  state: "starting" | "ready" | "asleep" | "error";
  message: string | null;
  /** Something the user can do about an error: download the processor engine (the GPU one wouldn't start). */
  fix?: "download-cpu-engine" | null;
}

export type MeetingState = "idle" | "starting" | "recording" | "finishing";

/** How a meeting's notes get written: on this PC, by the cloud model, or not at all (no API key and no notes model). */
export type NotesPlan = "local" | "cloud" | "none";

export interface MeetingStatus {
  state: MeetingState;
  meetingId: number | null;
  startedAt: string | null;
  title: string | null;
  error: string | null;
  notes: NotesPlan;
  /** What Them is recorded from while a meeting records; `waiting` while an app has closed and Murmur is reconnecting. */
  listeningTo: ListeningTo | null;
}

export interface ListeningTo {
  /** The app's friendly name, or "All computer audio". */
  name: string;
  waiting: boolean;
}

/** An app playing sound right now, offered by "Listen to". `key` is stable between runs (its program name, lower case). */
export interface AudioApp {
  key: string;
  name: string;
}

/** `list_audio_apps`: `supported` is false on a Windows too old to record one app (the picker is hidden then). */
export interface AudioAppList {
  supported: boolean;
  apps: AudioApp[];
}

export interface MeetingSummary {
  id: number;
  title: string;
  startedAt: string;
  durationMs: number;
  lineCount: number;
  language: string;
  translate: boolean;
  hasNotes: boolean;
  /** The transcript was edited after the notes were written. */
  notesStale: boolean;
  preview: string;
}

export interface MeetingLine {
  id: number;
  meetingId: number;
  source: "me" | "them";
  /** "You" for the mic; "Speaker N" or a user-given name for computer audio. */
  speaker: string | null;
  startMs: number;
  endMs: number;
  text: string;
  translation: string | null;
  language: string | null;
  /** The user chose this line's speaker; the end-of-meeting speaker pass keeps it. */
  manual: boolean;
}

export interface MeetingDetail {
  meeting: MeetingSummary;
  lines: MeetingLine[];
  notes: string | null;
  /** The web page it was transcribed from, for a meeting made from a link. */
  sourceUrl: string | null;
  /** Speaker names Murmur filled in by recognising a remembered voice (not yet corrected by the user). */
  recognised: string[];
}

/** Someone whose voice Murmur remembers. */
export interface RememberedVoice {
  name: string;
  /** Meetings the voice was learned from. */
  meetings: number;
  /** Seconds of speech it was learned from. */
  seconds: number;
  updatedAt: string;
}

export interface MeetingLineUpdate {
  id: number;
  text?: string;
  translation?: string;
  speaker?: string;
  manual?: boolean;
}

/**
 * Wrapping up a meeting: sorting out speakers, then writing notes. A transcribed file first goes through decoding and
 * transcribing; a link is downloaded before that.
 */
export interface NotesProgress {
  meetingId: number;
  stage: "downloading" | "decoding" | "transcribing" | "speakers" | "loading" | "reading" | "writing" | "combining";
  /** 0–1 when the real progress is known. */
  fraction: number | null;
  /** How long this stage usually takes, when there's no real progress. */
  estimateMs: number | null;
  /** Long meetings are summarised in parts. */
  part: number;
  parts: number;
  /** Notes words written so far (transcribing a file: words transcribed). */
  words: number;
  /** The notes written so far (transcribing a file: the latest lines). */
  preview: string | null;
}

/** Transcribing an audio or video file into a meeting. */
export interface ImportStatus {
  state: "idle" | "running";
  /** The meeting it goes into. When idle: the finished meeting, or null if it was cancelled or failed early. */
  meetingId: number | null;
  /** The meeting title: the file's name, or the page's title for a link ("Video from youtube.com" until it's known). */
  title: string | null;
  error: string | null;
  /** The web page, when it's a link rather than a file. */
  sourceUrl: string | null;
  notes: NotesPlan;
}

export interface MeetingLevels {
  me: number;
  them: number;
}

export interface MeetingNotes {
  meetingId: number;
  notes: string;
}

/** A provisional transcript of the sentence someone is still speaking. `text: ""` clears it. */
export interface MeetingDraft {
  source: "me" | "them";
  startMs: number;
  text: string;
  translation: string | null;
}

export type LocalModelRole = "translator" | "notes" | "command";

export interface LocalModelStatus {
  state: "starting" | "ready" | "stopped" | "error";
  message: string | null;
}

export interface LocalModelEvent extends LocalModelStatus {
  role: LocalModelRole;
}

export type LocalModels = Record<LocalModelRole, LocalModelStatus>;

export interface CallDetected {
  app: string;
  pid: number;
  /** The `AudioApp.key` of the call app (a browser's helper process gives the browser); null when it has none. */
  themKey: string | null;
}

export type ComponentId =
  | "speech-engine"
  | "speech-engine-cpu"
  | "speech-model"
  | "meeting-models"
  | "translator-engine"
  | "translator-model"
  | "notes-model"
  | "command-model"
  | "media-decoder"
  | "link-reader"
  | "english-speech-model";

/** "outdated": installed, but a newer pinned version can be downloaded (the link reader only). */
export type ComponentState = "missing" | "installed" | "outdated" | "queued" | "downloading" | "verifying" | "extracting" | "error";

/** Something Murmur downloads into the components folder: an engine build or a model. */
export interface Component {
  id: ComponentId;
  name: string;
  /** One plain sentence: what it's for. */
  purpose: string;
  /** Download size. */
  sizeBytes: number;
  required: boolean;
  /** Suits this PC (see `HardwareInfo`); pre-checked in setup. */
  recommended: boolean;
  /** A short note about this component on this PC, if there's one worth showing. */
  advice: string | null;
  installed: boolean;
  state: ComponentState;
  /** While downloading. */
  receivedBytes: number;
  error: string | null;
  /** Sizes on offer (speech and command models), and the chosen one. Empty otherwise. */
  variants: ComponentVariant[];
  variant: string | null;
  /** Which of Murmur's features need it: "Used for …". */
  usedFor: string;
  /** A model file of the user's own that Murmur uses where it is (see `useLocalModel`), instead of a download. */
  localFile: string | null;
}

/** The components a model file the user already has can stand in for. */
export type ModelComponentId = "notes-model" | "command-model" | "translator-model";

/** A model found on this PC (LM Studio, Hugging Face, Ollama…) that fits one of Murmur's roles. */
export interface LocalModelCandidate {
  role: ModelComponentId;
  path: string;
  /** "LM Studio", "Hugging Face", "Ollama", "GPT4All", "Jan" or "Murmur's folder". */
  source: string;
  /** "Qwen 3.8 27B · Q4_K_M · 16.4 GB" */
  display: string;
  sizeBytes: number;
  quant: string | null;
}

/** A model file checked for a role (its header, not yet its hash). */
export interface LocalModelCheck {
  role: ModelComponentId;
  /** The file Murmur loads (a Hugging Face snapshot link becomes its blob). */
  path: string;
  display: string;
  sizeBytes: number;
  /** The model Murmur is tuned for in this role. */
  exact: boolean;
  /** Set when it's another model: what to expect. */
  warning: string | null;
}

export interface ComponentVariant {
  id: string;
  name: string;
  purpose: string;
  sizeBytes: number;
  /** Graphics memory while loaded, in MB; 0 when not known. */
  vramMb: number;
  /** Suits this PC. */
  recommended: boolean;
  /** A copy is on this PC (it's checked before it's used). */
  onPc: boolean;
  /** The file Murmur uses now. */
  inUse: boolean;
  /** Can go to the Recycle Bin: on this PC and not in use. */
  removable: boolean;
}

/** What this PC can run, from hardware.rs. */
export type Tier = "high" | "mid" | "low-nvidia" | "igpu" | "cpu" | "very-low";

export interface Gpu {
  vendor: "nvidia" | "amd" | "intel" | "other";
  name: string;
  dedicatedVramMb: number;
}

/** What suits this PC, for someone who mostly speaks English or other languages. */
export interface Recommendation {
  speechModel: string;
  dictationEngine: "whisper" | "parakeet";
  /** Component ids to pre-check. */
  components: ComponentId[];
  /** Command/polish model size, or "" when the cloud suits better. */
  commandModel: string;
  translation: ModelEngine;
  notes: ModelEngine;
  polish: ModelEngine;
  /** How often live meeting drafts update; null means off. */
  draftEveryMs: number | null;
  warning: string | null;
}

export interface HardwareInfo {
  hardware: {
    gpus: Gpu[];
    bestGpu: number | null;
    ramMb: number;
    physicalCores: number;
    logicalCores: number;
    arch: "x64" | "arm64";
    nvidiaDriver: number | null;
    hasCuda: boolean;
    hasAvx2: boolean;
  };
  tier: Tier;
  /** "NVIDIA GeForce RTX 4060 · 8 GB · 16 GB memory" */
  summary: string;
  /** "Good for local dictation and translation" */
  verdict: string;
  /** Why this tier, in a sentence. */
  reason: string;
  english: Recommendation;
  otherLanguages: Recommendation;
}

export interface ComponentsStatus {
  /** The components folder. */
  dir: string;
  /** Free space on that drive. */
  freeBytes: number | null;
  gpu: "nvidia" | "cpu";
  /** This PC's hardware, tier and what suits it. */
  hardware: HardwareInfo;
  /** All required components are installed. */
  ready: boolean;
  /** Setup has been completed once. */
  onboarded: boolean;
  downloading: boolean;
  items: Component[];
}

/** What the splash shows while the app starts. */
export interface StartupStatus {
  progress: number;
  step: string;
  done: boolean;
  error: string | null;
  /** Required components are missing; the main window shows setup. */
  needsSetup: boolean;
}

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  getHistory: (limit = 200) => invoke<Entry[]>("get_history", { limit }),
  deleteHistory: (id: number) => invoke<void>("delete_history", { id }),
  getStats: () => invoke<Stats>("get_stats"),
  getEngine: () => invoke<EngineStatus>("get_engine"),
  restartEngine: () => invoke<void>("restart_engine"),
  revealMain: () => invoke<void>("reveal_main"),

  /** Without a title the meeting is named after the calendar event on now, else `fallbackTitle`, else the time. */
  /** `themSource` is an `AudioApp.key` to record Them from that app only; leave it out for All computer audio. */
  startMeeting: (title?: string, fallbackTitle?: string, themSource?: string) =>
    invoke<MeetingStatus>("start_meeting", { title, fallbackTitle, themSource }),
  /** Apps playing sound right now, by friendly name (empty on a Windows too old to record one app). */
  listAudioApps: () => invoke<AudioAppList>("list_audio_apps"),
  stopMeeting: () => invoke<MeetingStatus>("stop_meeting"),
  getMeetingStatus: () => invoke<MeetingStatus>("get_meeting_status"),
  listMeetings: () => invoke<MeetingSummary[]>("list_meetings"),
  getMeeting: (id: number) => invoke<MeetingDetail>("get_meeting", { id }),
  deleteMeeting: (id: number) => invoke<void>("delete_meeting", { id }),
  renameMeeting: (id: number, title: string) => invoke<void>("rename_meeting", { id, title }),
  renameSpeaker: (meetingId: number, from: string, to: string) => invoke<void>("rename_speaker", { meetingId, from, to }),
  /** `manual: false` (an undo) also makes `speaker` the name of these lines' voices again. */
  setLineSpeaker: (meetingId: number, ids: number[], speaker: string, manual = true) =>
    invoke<void>("set_line_speaker", { meetingId, ids, speaker, manual }),
  editLine: (meetingId: number, id: number, text: string) => invoke<void>("edit_line", { meetingId, id, text }),
  /** `sendToCloud` must come from the user agreeing to send the excerpt. */
  whatDidIMiss: (minutes: number, sendToCloud: boolean) => invoke<string>("what_did_i_miss", { minutes, sendToCloud }),
  /** `cloudThisOnce`: the user chose the cloud for these notes although notes are set to stay local. */
  regenerateNotes: (id: number, cloudThisOnce = false) => invoke<string>("regenerate_notes", { id, cloudThisOnce }),
  getLocalModels: () => invoke<LocalModels>("get_local_models"),
  /** Stops speaker separation and notes for the meeting that just ended. Notes can be written later. */
  cancelNotes: () => invoke<void>("cancel_notes"),
  /** Opens the native file picker for audio and video files. Null when cancelled. */
  pickMediaFile: () => invoke<string | null>("pick_media_file"),
  /** Starts transcribing a file into a new meeting. Progress arrives as `notes-progress`, the end as `import-status`. */
  importMedia: (path: string) => invoke<ImportStatus>("import_media", { path }),
  /** Starts downloading a web page's sound (YouTube and others) and transcribing it, like `importMedia`. */
  importLink: (url: string) => invoke<ImportStatus>("import_link", { url }),
  getImportStatus: () => invoke<ImportStatus>("get_import_status"),
  /** Before the transcript is complete this removes the meeting; afterwards it only skips speakers and notes. */
  cancelImport: () => invoke<void>("cancel_import"),

  getStartup: () => invoke<StartupStatus>("get_startup"),
  getComponents: () => invoke<ComponentsStatus>("get_components"),
  /** Opens the native folder picker. Null when cancelled. */
  chooseComponentsDir: () => invoke<ComponentsStatus | null>("choose_components_dir"),
  /**
   * Progress arrives as `components` events. Missing required components are always included; a requested one that's
   * "outdated" is replaced.
   */
  downloadComponents: (ids: ComponentId[]) => invoke<void>("download_components", { ids }),
  /** Chooses a size of the speech or command model; it shows as missing until downloaded. */
  setComponentVariant: (id: ComponentId, variant: string) =>
    invoke<ComponentsStatus>("set_component_variant", { id, variant }),
  /** Moves a downloaded size that isn't in use to the Recycle Bin. */
  removeComponentVariant: (id: ComponentId, variant: string) =>
    invoke<ComponentsStatus>("remove_component_variant", { id, variant }),
  /** Looks for the notes, command and translation models in LM Studio, Hugging Face, Ollama, GPT4All and Jan folders (headers only). */
  findLocalModels: () => invoke<LocalModelCandidate[]>("find_local_models"),
  /** Opens the file picker for a model file and checks it for `role`. Null when cancelled. Doesn't use it yet. */
  pickLocalModel: (role: ModelComponentId) => invoke<LocalModelCheck | null>("pick_local_model", { role }),
  /**
   * Uses a model file the user already has for `role`: hashes it once (progress as the component's "verifying" state in
   * `components` events) and sets the model path. Resolves when it's in use.
   */
  useLocalModel: (role: ModelComponentId, path: string) => invoke<LocalModelCheck>("use_local_model", { role, path }),
  /** Times dictation of a built-in sentence with the engine in use (waits for it to start) and saves the result. */
  runSpeedTest: () => invoke<SpeedTest>("run_speed_test"),
  cancelDownloads: () => invoke<void>("cancel_downloads"),
  finishOnboarding: () => invoke<void>("finish_onboarding"),
  /** Captures the next key combination pressed. Rejects with "Cancelled" (Esc) or "Timed out". Doesn't save. */
  recordHotkey: () => invoke<number[]>("record_hotkey"),
  /** Stops a `recordHotkey` in progress so the hook stops capturing keys. */
  cancelRecordHotkey: () => invoke<void>("cancel_record_hotkey"),

  /** Murmur's version and the PC details a problem report starts with (no transcripts, names or folders). */
  problemDetails: () => invoke<{ version: string; details: string }>("problem_details"),
  /** Opens the GitHub form for a problem or an idea in the browser; nothing is sent from Murmur. */
  openReport: (kind: "bug" | "idea") => invoke<void>("open_report", { kind }),

  getApiKeys: () => invoke<ApiKeys>("get_api_keys"),
  /** Saves the key encrypted for this Windows account; an empty key removes it. Resolves to the new hint. */
  setApiKey: (provider: CloudProvider, key: string) => invoke<string | null>("set_api_key", { provider, key }),
  /** The models the saved key can use. */
  listCloudModels: (provider: CloudProvider) => invoke<string[]>("list_cloud_models", { provider }),

  /** Corrections Murmur noticed after pasting, waiting for Add or No thanks. */
  getCorrections: () => invoke<Rule[]>("get_corrections"),
  /** Takes a suggestion off the list once answered. Saving the rule (or ignoring it) is up to the caller. */
  forgetCorrection: (rule: Rule) => invoke<void>("forget_correction", { rule }),

  /** Everyone whose voice Murmur remembers, by name. */
  listVoices: () => invoke<RememberedVoice[]>("list_voices"),
  /** Forgets a voice; the meetings it was learned from won't teach it again. */
  forgetVoice: (name: string) => invoke<void>("forget_voice", { name }),
  /** Renames a remembered person; an existing name merges the two. Past meetings keep their names. */
  renameVoice: (from: string, to: string) => invoke<void>("rename_voice", { from, to }),
  /** What Start fresh would erase (counts and sizes), and why it can't run now, if it can't. */
  eraseSummary: () => invoke<EraseSummary>("erase_summary"),
  /** Erases everything and restarts Murmur into setup. Rejects with a plain reason while a meeting, import or download runs. */
  eraseEverything: (keepModels: boolean) => invoke<void>("erase_everything", { keepModels }),
};

/** Settings → Start fresh: what would be erased. */
export interface EraseSummary {
  meetings: number;
  dictations: number;
  voices: number;
  recordingsBytes: number;
  /** What Murmur downloaded into its components folders. */
  modelsBytes: number;
  /** "Stop the meeting first, then try again." while something is running. */
  busy: string | null;
}

export const events = {
  phase: (cb: (e: PhaseEvent) => void): Promise<UnlistenFn> => listen<PhaseEvent>("phase", (e) => cb(e.payload)),
  level: (cb: (level: number) => void): Promise<UnlistenFn> => listen<number>("level", (e) => cb(e.payload)),
  historyAdded: (cb: (entry: Entry) => void): Promise<UnlistenFn> =>
    listen<Entry>("history-added", (e) => cb(e.payload)),
  engine: (cb: (status: EngineStatus) => void): Promise<UnlistenFn> =>
    listen<EngineStatus>("engine", (e) => cb(e.payload)),

  meetingStatus: (cb: (status: MeetingStatus) => void): Promise<UnlistenFn> =>
    listen<MeetingStatus>("meeting-status", (e) => cb(e.payload)),
  meetingLine: (cb: (line: MeetingLine) => void): Promise<UnlistenFn> =>
    listen<MeetingLine>("meeting-line", (e) => cb(e.payload)),
  meetingLineUpdate: (cb: (update: MeetingLineUpdate) => void): Promise<UnlistenFn> =>
    listen<MeetingLineUpdate>("meeting-line-update", (e) => cb(e.payload)),
  meetingLevels: (cb: (levels: MeetingLevels) => void): Promise<UnlistenFn> =>
    listen<MeetingLevels>("meeting-levels", (e) => cb(e.payload)),
  meetingNotes: (cb: (notes: MeetingNotes) => void): Promise<UnlistenFn> =>
    listen<MeetingNotes>("meeting-notes", (e) => cb(e.payload)),
  notesProgress: (cb: (progress: NotesProgress) => void): Promise<UnlistenFn> =>
    listen<NotesProgress>("notes-progress", (e) => cb(e.payload)),
  meetingDraft: (cb: (draft: MeetingDraft) => void): Promise<UnlistenFn> =>
    listen<MeetingDraft>("meeting-draft", (e) => cb(e.payload)),
  localModel: (cb: (e: LocalModelEvent) => void): Promise<UnlistenFn> =>
    listen<LocalModelEvent>("local-model", (e) => cb(e.payload)),
  callDetected: (cb: (call: CallDetected) => void): Promise<UnlistenFn> =>
    listen<CallDetected>("call-detected", (e) => cb(e.payload)),
  components: (cb: (status: ComponentsStatus) => void): Promise<UnlistenFn> =>
    listen<ComponentsStatus>("components", (e) => cb(e.payload)),
  corrections: (cb: (pending: Rule[]) => void): Promise<UnlistenFn> => listen<Rule[]>("corrections", (e) => cb(e.payload)),
  /** Command Mode couldn't run and the user needs to act (e.g. the model isn't installed). */
  commandNotice: (cb: (e: { message: string }) => void): Promise<UnlistenFn> =>
    listen<{ message: string }>("command-notice", (e) => cb(e.payload)),
  importStatus: (cb: (status: ImportStatus) => void): Promise<UnlistenFn> =>
    listen<ImportStatus>("import-status", (e) => cb(e.payload)),
  callEnded: (cb: (e: { pid: number }) => void): Promise<UnlistenFn> =>
    listen<{ pid: number }>("call-ended", (e) => cb(e.payload)),
  /** A remote voice in a meeting was recognised as someone remembered and named after them. */
  meetingRecognised: (cb: (e: { meetingId: number; name: string }) => void): Promise<UnlistenFn> =>
    listen<{ meetingId: number; name: string }>("meeting-recognised", (e) => cb(e.payload)),
  /** The remembered voices changed (learned, renamed or forgotten). */
  voicesChanged: (cb: () => void): Promise<UnlistenFn> => listen("voices-changed", () => cb()),
};

/** How an import error starts when the file needs the decoder (FFmpeg) and it isn't installed. */
export const DECODER_MISSING = "This file needs the video & audio decoder";

/** How an import error starts when a link needs the link reader (yt-dlp) or the decoder and one isn't installed. */
export const LINK_TOOLS_MISSING = "Transcribing a link needs the link reader";

/** Files Murmur can transcribe (matches the backend). WAV doesn't need the decoder. */
export const AUDIO_EXTENSIONS = ["wav", "mp3", "m4a", "aac", "flac", "ogg", "opus", "wma"];
export const VIDEO_EXTENSIONS = ["mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv"];

/** How a notes error starts when local notes can't run (matches the backend), so the UI can offer the cloud. */
export const LOCAL_NOTES_MISSING = "The local notes model is missing";

/** Applies the fields a `meeting-line-update` carries, leaving the rest alone. */
export function applyLineUpdate(line: MeetingLine, update: MeetingLineUpdate): MeetingLine {
  if (line.id !== update.id) return line;
  return {
    ...line,
    text: update.text ?? line.text,
    translation: update.translation ?? line.translation,
    speaker: update.speaker ?? line.speaker,
    manual: update.manual ?? line.manual,
  };
}
