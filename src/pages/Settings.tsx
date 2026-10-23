import { AnimatePresence, motion } from "motion/react";
import { ChevronDown, Download, RotateCw } from "lucide-react";
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { EngineChip, ModelChip, Segmented, Toggle } from "../components/controls";
import { ComponentChip, PathText, ProgressBar } from "../components/downloads";
import { HotkeyPicker } from "../components/HotkeyPicker";
import {
  isModelComponentId,
  LOCAL_MODEL_FIELD,
  ChangeModelFile,
  LocalModelOffer,
  useLocalModelCandidates,
  useLocalModelUse,
} from "../components/LocalModel";
import { RememberedVoices } from "../components/RememberedVoices";
import { EraseSheet } from "../components/StartFresh";
import { SpeedMark, useSpeedCheck } from "../components/SpeedCheck";
import { TierBadge } from "../components/ThisPc";
import { ApiKeyField, ModelSelect, ProviderPicker, providerNote, useApiKeys } from "../components/cloud";
import { SpeechModels } from "../components/SpeechModels";
import { ProviderMark } from "../components/brands";
import { CalendarLinkField, CalendarSteps } from "../components/calendar";
import { useCalendar } from "../lib/calendar";
import { modelTerms } from "../lib/modelTerms";
import { providerInfo } from "../lib/cloud";
import { COMMAND_PRESETS, commandClash, PASTE_LAST_PRESETS, sameHotkey } from "../lib/hotkey";
import {
  api,
  type ComponentId,
  type ComponentsStatus,
  type EngineStatus,
  type LocalModelCheck,
  type ModelComponentId,
  type LocalModels,
  type CloudProvider,
  type ModelEngine,
  type Settings as SettingsT,
} from "../lib/api";
import { downloadable, formatBytes, isActive, progressOf } from "../lib/components";
import { reveal } from "../lib/reveal";
import {
  componentRowId,
  SETTING_ROWS,
  settingRow,
  settingSection,
  type SettingId,
  type SettingSectionId,
} from "../lib/settingsIndex";

const LANGUAGES = [
  ["auto", "Detect automatically"],
  ["en", "English"],
  ["ja", "Japanese"],
  ["es", "Spanish"],
  ["fr", "French"],
  ["de", "German"],
  ["zh", "Chinese"],
  ["ko", "Korean"],
  ["pt", "Portuguese"],
  ["it", "Italian"],
  ["nl", "Dutch"],
] as const;

/** Local or Cloud; the hint under each switch names the provider, and its logo marks Cloud. */
const engines = (provider: CloudProvider) => [
  { value: "local" as ModelEngine, label: "Local" },
  { value: "cloud" as ModelEngine, label: "Cloud", icon: <ProviderMark provider={provider} size={13} /> },
];

/** Saves on blur or Enter, because changing these paths restarts the engine that uses them. */
function CommitInput({ value, onCommit, width = 380 }: { value: string; onCommit: (v: string) => void; width?: number }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => draft.trim() !== value && onCommit(draft.trim());
  return (
    <input
      className="input"
      style={{ width }}
      spellCheck={false}
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && commit()}
    />
  );
}

interface RowProps {
  /** The row in `settingsIndex.ts`; its label and hint come from there, so search always matches the page. */
  id: SettingId;
  /** Only where the label itself changes (the API key row names the company). */
  label?: string;
  /** For hints that change with other settings; `null` for none. The index's hint otherwise. */
  hint?: ReactNode;
  children: ReactNode;
}

/** A row that only applies to one choice above it, so it slides open and shut with that choice. */
function RevealRow({ show, ...row }: RowProps & { show: boolean }) {
  return (
    <AnimatePresence initial={false}>
      {show && (
        <motion.div
          className="row-reveal"
          initial={{ opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: "auto" }}
          exit={{ opacity: 0, height: 0 }}
          transition={{ type: "spring", stiffness: 420, damping: 40 }}
        >
          <Row {...row} />
        </motion.div>
      )}
    </AnimatePresence>
  );
}

function Row({ id, label, hint, children }: RowProps) {
  const def = settingRow(id);
  const shownHint = hint === undefined ? def.hint : hint;
  return (
    <div className="row" data-setting={id}>
      <div className="row-main">
        <div className="row-label">{label ?? def.label}</div>
        {shownHint && <div className="row-hint">{shownHint}</div>}
      </div>
      {children}
    </div>
  );
}

/** A section's title, from the index (search results name the section too). */
function SectionTitle({ id }: { id: SettingSectionId }) {
  return (
    <div className="section-title" data-setting-section={id}>
      {settingSection(id).title}
    </div>
  );
}

/** Every component with its state, the folder they live in, and setup again. */
function ComponentsCard({
  status,
  onStatus,
  onRunSetup,
  onUsed,
}: {
  status: ComponentsStatus;
  onStatus: (s: ComponentsStatus) => void;
  onRunSetup: () => void;
  /** A model file of the user's own is now in use. */
  onUsed: (used: LocalModelCheck) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const candidates = useLocalModelCandidates();
  const run = (p: Promise<unknown>) => {
    setError(null);
    p.catch((e) => setError(String(e)));
  };
  const download = (ids: ComponentId[]) => run(api.downloadComponents(ids));
  const choose = () => run(api.chooseComponentsDir().then((s) => s && onStatus(s)));
  // Only what suits this PC (and updates to what's already there): "all
  // missing" would put a 17 GB notes model on a laptop that can't run it.
  const missing = status.items.filter(
    (c) => downloadable(c) && (c.required || c.recommended || c.state !== "missing"),
  );
  const missingSize = missing.reduce((n, c) => n + c.sizeBytes, 0);

  return (
    <div className="card">
      <Row
        id="components.folder"
        hint={
          <>
            <span className="path-text" title={status.dir}>
              <PathText path={status.dir} />
            </span>
            {status.freeBytes !== null && <span className="tabular"> · {formatBytes(status.freeBytes)} free</span>}
          </>
        }
      >
        <button
          className="btn"
          onClick={choose}
          disabled={status.downloading}
          title={status.downloading ? "Wait for downloads to finish" : undefined}
        >
          Change folder…
        </button>
      </Row>
      {status.items.map((c) => (
        <div key={c.id} className="row component-row" data-setting={componentRowId(c.id)}>
          <div className="row-main">
            <div className="row-label">
              {c.name}
              {c.required && <span className="tag">Required</span>}
            </div>
            {c.usedFor && <div className="used-for">{c.usedFor}</div>}
            <div className="row-hint">{c.purpose}</div>
            {modelTerms(c.id) && <div className="row-hint">{modelTerms(c.id)}</div>}
            {c.localFile && c.installed && (
              <div className="local-file path-text" title={c.localFile}>
                Your own copy, used where it is: <PathText path={c.localFile} />
              </div>
            )}
            {isModelComponentId(c.id) && <LocalModelOffer component={c} candidates={candidates} onUsed={onUsed} bar={false} />}
            <AnimatePresence initial={false}>
              {isActive(c.state) && (
                <motion.div
                  className="component-progress"
                  initial={{ opacity: 0, height: 0 }}
                  animate={{ opacity: 1, height: "auto" }}
                  exit={{ opacity: 0, height: 0 }}
                  transition={{ type: "spring", stiffness: 420, damping: 40 }}
                >
                  <ProgressBar component={c} />
                </motion.div>
              )}
            </AnimatePresence>
            {c.state === "error" && c.error && (
              <div className="inline-error" style={{ marginTop: 8 }}>
                {c.error}
              </div>
            )}
          </div>
          <span className="component-size tabular">{formatBytes(c.sizeBytes)}</span>
          <ComponentChip component={c} />
          <span className="component-action">
            {isModelComponentId(c.id) && c.installed && (
              <ChangeModelFile component={c} onUsed={onUsed} disabled={status.downloading} />
            )}
            {downloadable(c) && (
              <button className="btn" onClick={() => download([c.id])}>
                {c.state === "error" ? <RotateCw size={14} /> : <Download size={14} />}
                {c.state === "error" ? "Retry" : c.state === "outdated" ? "Update" : "Download"}
              </button>
            )}
          </span>
        </div>
      ))}
      <Row id="components.hardware">
        <div className="row-stack">
          {status.downloading ? (
            <button className="btn" onClick={() => run(api.cancelDownloads())}>
              Cancel downloads
            </button>
          ) : (
            missing.length > 1 && (
              <button className="btn tabular" onClick={() => download(missing.map((c) => c.id))}>
                <Download size={14} /> Download recommended · {formatBytes(missingSize)}
              </button>
            )
          )}
          <button className="btn" onClick={onRunSetup}>
            Run setup again
          </button>
        </div>
      </Row>
      {error && (
        <div style={{ padding: "0 20px 16px" }}>
          <div className="inline-error">{error}</div>
        </div>
      )}
    </div>
  );
}

/** A model path in Advanced paths: type it, or choose a file (checked and hashed once, like a model found on the PC). */
function ModelPath({ value, choosing, onCommit }: { value: string; choosing: ModelChoice; onCommit: (path: string) => void }) {
  return (
    <div className="path-with-button">
      <CommitInput width={300} value={value} onCommit={onCommit} />
      <button className="btn" onClick={choosing.pick} disabled={choosing.checking !== null}>
        Choose…
      </button>
    </div>
  );
}

type ModelChoice = ReturnType<typeof useLocalModelUse>;

/** What a model path row says while its file is chosen and checked, and after. */
function modelPathHint(choosing: ModelChoice, status: ComponentsStatus | null, role: ModelComponentId): ReactNode {
  const item = status?.items.find((c) => c.id === role);
  const percent = item?.state === "verifying" ? Math.floor(progressOf(item) * 100) : 0;
  if (choosing.error) return <span className="hint-error">{choosing.error}</span>;
  if (choosing.checking)
    return (
      <span className="tabular">
        Checking {choosing.checking}… {percent}%
      </span>
    );
  if (choosing.warning) return <span className="hint-warn">{choosing.warning}</span>;
  return null;
}

/** One component's Download / Retry button, or its progress while it downloads. Nothing once it's installed. */
function GetComponent({ status, id, label }: { status: ComponentsStatus; id: ComponentId; label?: string }) {
  const [error, setError] = useState<string | null>(null);
  const item = status.items.find((c) => c.id === id);
  if (!item || item.installed) return null;
  if (isActive(item.state))
    return (
      <div style={{ width: 180 }}>
        <ProgressBar component={item} />
      </div>
    );
  return (
    <div className="row-stack">
      <button
        className="btn tabular"
        disabled={status.downloading}
        title={status.downloading ? "Wait for the current download to finish" : undefined}
        onClick={() => {
          setError(null);
          api.downloadComponents([id]).catch((e) => setError(String(e)));
        }}
      >
        {item.state === "error" ? <RotateCw size={14} /> : <Download size={14} />}
        {item.state === "error" ? "Retry" : (label ?? "Download")} · {formatBytes(item.sizeBytes)}
      </button>
      {(error || (item.state === "error" && item.error)) && <div className="inline-error">{error ?? item.error}</div>}
    </div>
  );
}

/** The speech engine section's speed test, as a row. */
function SpeedRow({
  settings,
  status,
  onSettings,
  onStatus,
}: {
  settings: SettingsT;
  status: ComponentsStatus;
  onSettings: (s: SettingsT) => void;
  onStatus: (s: ComponentsStatus) => void;
}) {
  const check = useSpeedCheck({ settings, status, onSettings, onStatus });
  return (
    <Row
      id="engine.speed"
      label={check.state === "none" ? undefined : "Dictation speed"}
      hint={
        <span className="speed-row-hint">
          <SpeedMark state={check.state} slow={check.slow} />
          <span>
            {check.state !== "none" && <span className="speed-row-title">{check.title}. </span>}
            {check.hint}
            {check.error && <span className="inline-error" style={{ display: "block", marginTop: 8 }}>{check.error}</span>}
          </span>
        </span>
      }
    >
      <div className="row-stack">{check.actions}</div>
    </Row>
  );
}

/** Command Mode's local model: download it here, then its load state. */
function CommandModelStatus({ status, model }: { status: ComponentsStatus | null; model: LocalModels["command"] }) {
  const [error, setError] = useState<string | null>(null);
  const item = status?.items.find((c) => c.id === "command-model");
  if (!item) return <ModelChip status={model} />;
  if (item.installed) return <ModelChip status={model} />;
  if (isActive(item.state))
    return (
      <div style={{ width: 220 }}>
        <ProgressBar component={item} />
      </div>
    );
  return (
    <div className="row-stack">
      <button
        className="btn tabular"
        disabled={status?.downloading}
        title={status?.downloading ? "Wait for the current download to finish" : undefined}
        onClick={() => {
          setError(null);
          api.downloadComponents(["command-model"]).catch((e) => setError(String(e)));
        }}
      >
        {item.state === "error" ? <RotateCw size={14} /> : <Download size={14} />}
        {item.state === "error" ? "Retry" : "Download"} · {formatBytes(item.sizeBytes)}
      </button>
      {(error || (item.state === "error" && item.error)) && <div className="inline-error">{error ?? item.error}</div>}
    </div>
  );
}

const SPEECH_IDLE_CHOICES = [
  [0, "Keep it loaded"],
  [5, "After 5 minutes"],
  [15, "After 15 minutes"],
  [30, "After 30 minutes"],
  [60, "After an hour"],
] as const;

const IDLE_CHOICES = [
  [5, "After 5 minutes"],
  [10, "After 10 minutes"],
  [30, "After 30 minutes"],
  [60, "After an hour"],
  [0, "Never"],
] as const;

/** A collapsed card of rows most people never need. */
function Disclosure({
  id,
  hint,
  open,
  onToggle,
  children,
}: {
  id: SettingSectionId;
  hint: string;
  open: boolean;
  onToggle: (open: boolean) => void;
  children: ReactNode;
}) {
  const title = settingSection(id).title;
  return (
    <>
      <button className="section-title disclosure" data-setting-section={id} aria-expanded={open} onClick={() => onToggle(!open)}>
        <motion.span
          style={{ display: "grid" }}
          animate={{ rotate: open ? 0 : -90 }}
          transition={{ type: "spring", stiffness: 520, damping: 38 }}
        >
          <ChevronDown size={14} />
        </motion.span>
        {title}
        <AnimatePresence initial={false}>
          {!open && (
            <motion.span className="disclosure-hint" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}>
              {hint}
            </motion.span>
          )}
        </AnimatePresence>
      </button>
      <AnimatePresence initial={false}>
        {open && (
          <motion.div
            className="disclosure-body"
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={{ type: "spring", stiffness: 420, damping: 40 }}
          >
            <div className="card">{children}</div>
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}

export function Settings({
  settings,
  engine,
  localModels,
  components,
  onComponents,
  onRunSetup,
  onChange,
  jump,
}: {
  settings: SettingsT;
  engine: EngineStatus;
  localModels: LocalModels;
  components: ComponentsStatus | null;
  onComponents: (s: ComponentsStatus) => void;
  onRunSetup: () => void;
  onChange: (s: SettingsT) => void;
  /** A row chosen in search: scroll to it and light it up. */
  jump?: { row: string; seq: number } | null;
}) {
  const set = <K extends keyof SettingsT>(key: K, value: SettingsT[K]) => onChange({ ...settings, [key]: value });
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [eraseOpen, setEraseOpen] = useState(false);
  const closeErase = useCallback(() => setEraseOpen(false), []);
  // The backend has already saved the path; this keeps the page's copy in step.
  const usedLocal = (used: LocalModelCheck) => set(LOCAL_MODEL_FIELD[used.role], used.path);
  const translatorChoice = useLocalModelUse("translator-model", usedLocal);
  const notesChoice = useLocalModelUse("notes-model", usedLocal);
  const commandChoice = useLocalModelUse("command-model", usedLocal);

  // A row chosen in search. Rows that only show under another choice (Polish runs on) fall back
  // to the row that turns them on; Advanced paths opens first.
  useEffect(() => {
    if (!jump) return;
    const def = SETTING_ROWS.find((r) => r.key === jump.row);
    const byAttr = (name: string, value: string) => document.querySelector<HTMLElement>(`[${name}="${CSS.escape(value)}"]`);
    if (def?.section.id === "advanced") {
      // Scroll once the card has slid open, so the page is tall enough to bring the row into view.
      setAdvancedOpen(true);
      return reveal(() => byAttr("data-setting", jump.row), { delayMs: 420 });
    }
    return reveal(
      () =>
        byAttr("data-setting", jump.row) ??
        (def?.under ? byAttr("data-setting", def.under) : null) ??
        byAttr("data-setting-section", def?.section.id ?? jump.row.split(".")[0]),
    );
  }, [jump]);
  const { keys, saved } = useApiKeys();
  const [calendar, setCalendar] = useCalendar();
  const [calendarHelp, setCalendarHelp] = useState(false);
  const cloud = providerInfo(settings.cloudProvider);
  const hasKey = keys[cloud.id] !== null;
  const ENGINES = engines(cloud.id);
  const localTranslation = settings.translationEngine === "local";
  const translatedBy = localTranslation ? "Uses TranslateGemma on this PC." : `Uses ${cloud.name}, which needs an API key.`;
  const commandOn = settings.commandEnabled;
  const localCommand = settings.commandEngine !== "cloud";
  const localPolish = settings.polishEngine !== "cloud";
  const commandProblem = commandClash(settings.commandHotkey, settings.hotkey, settings.pasteLastHotkey);
  const commandItem = components?.items.find((c) => c.id === "command-model");
  const commandName = commandItem?.variants.find((v) => v.id === commandItem.variant)?.name ?? "Qwen 3.5 9B";
  const speechItem = components?.items.find((c) => c.id === "speech-model");
  const onGpu = components?.gpu === "nvidia" && !(engine.message ?? "").startsWith("Running on the processor");

  return (
    <div className="page-inner">
      <h1 className="title">Settings</h1>

      <SectionTitle id="dictation" />
      <div className="card">
        <Row id="dictation.shortcut">
          <HotkeyPicker value={settings.hotkey} onChange={(v) => set("hotkey", v)} />
        </Row>
        <Row id="dictation.language">
          <select className="input" style={{ width: 220 }} value={settings.language} onChange={(e) => set("language", e.target.value)}>
            {LANGUAGES.map(([code, name]) => (
              <option key={code} value={code}>
                {name}
              </option>
            ))}
          </select>
        </Row>
        <Row id="dictation.translate" hint={`Speak any language and Murmur types English. ${translatedBy}`}>
          <Toggle label="Translate to English" checked={settings.translate} onChange={(v) => set("translate", v)} />
        </Row>
        <Row id="dictation.polish">
          <Toggle label="Polish" checked={settings.polishEnabled} onChange={(v) => set("polishEnabled", v)} />
        </Row>
        <RevealRow
          id="dictation.polish-engine"
          show={settings.polishEnabled}
          hint={
            localPolish
              ? `${commandName} on your GPU, the same model as Command Mode. Nothing leaves this PC.`
              : `Sends what you said to ${cloud.name}. Needs an API key.`
          }
        >
          <Segmented<ModelEngine> value={settings.polishEngine} onChange={(v) => set("polishEngine", v)} options={ENGINES} />
        </RevealRow>
        <RevealRow
          id="dictation.polish-style"
          show={settings.polishEnabled}
          hint={
            settings.polishStyle === "light"
              ? "Punctuation, capitals and um/uh only. Every other word stays as you said it."
              : "Also drops self-corrections and false starts, formats lists and matches the app's tone."
          }
        >
          <Segmented<"light" | "full">
            value={settings.polishStyle}
            onChange={(v) => set("polishStyle", v)}
            options={[
              { value: "light", label: "Light" },
              { value: "full", label: "Full" },
            ]}
          />
        </RevealRow>
        <RevealRow id="dictation.polish-model" show={settings.polishEnabled && localPolish && !(commandOn && localCommand)}>
          <CommandModelStatus status={components} model={localModels.command} />
        </RevealRow>
        <Row id="dictation.spoken-commands">
          <Toggle label="Spoken commands" checked={settings.spokenCommands} onChange={(v) => set("spokenCommands", v)} />
        </Row>
        <Row
          id="dictation.paste-last"
          hint={
            sameHotkey(settings.pasteLastHotkey, settings.hotkey)
              ? "That's your dictation shortcut, so this one is off."
              : "Types your last dictation again, wherever the cursor is."
          }
        >
          <HotkeyPicker
            value={settings.pasteLastHotkey}
            onChange={(v) => set("pasteLastHotkey", v)}
            presets={PASTE_LAST_PRESETS}
            allowOff
          />
        </Row>
        <Row id="dictation.learn">
          <Toggle label="Learn from corrections" checked={settings.learnCorrections} onChange={(v) => set("learnCorrections", v)} />
        </Row>
      </div>

      <SectionTitle id="command" />
      <div className="card">
        <Row id="command.enabled">
          <Toggle label="Command Mode" checked={commandOn} onChange={(v) => set("commandEnabled", v)} />
        </Row>
        <RevealRow id="command.shortcut" show={commandOn} hint={commandProblem ?? undefined}>
          <HotkeyPicker value={settings.commandHotkey} onChange={(v) => set("commandHotkey", v)} presets={COMMAND_PRESETS} />
        </RevealRow>
        <RevealRow
          id="command.engine"
          show={commandOn}
          hint={
            localCommand
              ? `${commandName} on your GPU. Nothing leaves this PC.`
              : `Sends the selected text and your instruction to ${cloud.name}. Needs an API key.`
          }
        >
          <Segmented<ModelEngine> value={settings.commandEngine} onChange={(v) => set("commandEngine", v)} options={ENGINES} />
        </RevealRow>
        <RevealRow id="command.model" show={commandOn && localCommand}>
          <CommandModelStatus status={components} model={localModels.command} />
        </RevealRow>
        <RevealRow id="command.idle" show={commandOn && localCommand}>
          <select
            className="input"
            style={{ width: 220 }}
            value={settings.commandIdleMinutes}
            onChange={(e) => set("commandIdleMinutes", Number(e.target.value))}
          >
            {IDLE_CHOICES.map(([minutes, label]) => (
              <option key={minutes} value={minutes}>
                {label}
              </option>
            ))}
          </select>
        </RevealRow>
      </div>

      <SectionTitle id="meetings" />
      <div className="card">
        <Row id="meetings.language">
          <select
            className="input"
            style={{ width: 220 }}
            value={settings.meetingLanguage}
            onChange={(e) => set("meetingLanguage", e.target.value)}
          >
            {LANGUAGES.map(([code, name]) => (
              <option key={code} value={code}>
                {name}
              </option>
            ))}
          </select>
        </Row>
        <Row id="meetings.my-language">
          <select
            className="input"
            style={{ width: 220 }}
            value={settings.myMeetingLanguage}
            onChange={(e) => set("myMeetingLanguage", e.target.value)}
          >
            <option value="">Same as meeting</option>
            {LANGUAGES.map(([code, name]) => (
              <option key={code} value={code}>
                {name}
              </option>
            ))}
          </select>
        </Row>
        <RevealRow
          id="meetings.engine"
          show={settings.meetingLanguage === "en" || settings.myMeetingLanguage === "en"}
          hint={
            settings.meetingEngine === "parakeet"
              ? "Parakeet: faster, writes what was said word for word and never invents names. Needs the English meeting model (Components)."
              : "Whisper: the same engine as dictation; uses your Dictionary words as hints."
          }
        >
          <Segmented<"whisper" | "parakeet">
            value={settings.meetingEngine}
            onChange={(v) => set("meetingEngine", v)}
            options={[
              { value: "whisper", label: "Whisper" },
              { value: "parakeet", label: "Parakeet" },
            ]}
          />
        </RevealRow>
        <Row id="meetings.translate" hint={`Adds an English line under everything said in another language. ${translatedBy}`}>
          <Toggle label="Translate meetings to English" checked={settings.meetingTranslate} onChange={(v) => set("meetingTranslate", v)} />
        </Row>
        <Row
          id="meetings.translation"
          hint={
            localTranslation
              ? "Runs TranslateGemma on your GPU, about 0.15 s a line. Nothing leaves this PC. Also used for dictation."
              : `${cloud.name} translates meetings and dictation. Needs an API key.`
          }
        >
          <Segmented<ModelEngine> value={settings.translationEngine} onChange={(v) => set("translationEngine", v)} options={ENGINES} />
        </Row>
        <RevealRow id="meetings.translator-model" show={localTranslation} hint={null}>
          <ModelChip
            status={localModels.translator}
            installed={components?.items.find((c) => c.id === "translator-model")?.installed ?? true}
          />
        </RevealRow>
        <Row
          id="meetings.notes"
          hint={
            settings.notesEngine === "local"
              ? "Runs Qwen 3.8 27B on your GPU, loaded only while writing notes. Nothing leaves this PC."
              : `${cloud.name} is faster and better for long meetings. Needs an API key.`
          }
        >
          <Segmented<ModelEngine> value={settings.notesEngine} onChange={(v) => set("notesEngine", v)} options={ENGINES} />
        </Row>
        <Row id="meetings.recordings">
          <CommitInput width={300} value={settings.meetingAudioDir} onCommit={(v) => set("meetingAudioDir", v)} />
        </Row>
        <Row id="meetings.calls">
          <Toggle label="Offer to transcribe calls" checked={settings.callDetection} onChange={(v) => set("callDetection", v)} />
        </Row>
        <Row
          id="meetings.calendar"
          hint={
            <>
              Your Outlook calendar's ICS link. The meeting on now names the recording, and its subject and attendees help spell
              names. Read every 15 minutes; the link is stored encrypted.{" "}
              <button className="link-btn calendar-help-btn" aria-expanded={calendarHelp} onClick={() => setCalendarHelp((o) => !o)}>
                {calendarHelp ? "Hide steps" : "How do I get the link?"}
              </button>
            </>
          }
        >
          <CalendarLinkField status={calendar} onStatus={setCalendar} />
        </Row>
        <AnimatePresence initial={false}>
          {calendarHelp && (
            <motion.div
              className="row-reveal"
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: "auto" }}
              exit={{ opacity: 0, height: 0 }}
              transition={{ type: "spring", stiffness: 420, damping: 40 }}
            >
              <div className="calendar-help">
                <CalendarSteps />
                <p>
                  Anyone with the link can see your calendar, so keep it to yourself; to cut it off, unpublish the calendar in the same
                  place. Some work accounts have publishing turned off by their IT admin: if there's no "Publish a calendar" section,
                  ask them.
                </p>
              </div>
            </motion.div>
          )}
        </AnimatePresence>
      </div>

      <SectionTitle id="voices" />
      <div className="card">
        <Row id="voices.remember">
          <Toggle label="Remember voices" checked={settings.rememberVoices} onChange={(v) => set("rememberVoices", v)} />
        </Row>
        <RememberedVoices />
      </div>

      <SectionTitle id="cloud" />
      <div className="card">
        <Row id="cloud.provider" hint={providerNote(settings.cloudProvider) ?? undefined}>
          <ProviderPicker value={settings.cloudProvider} onChange={(v) => set("cloudProvider", v)} />
        </Row>
        <Row
          id="cloud.key"
          label={`${cloud.company} API key`}
          hint={`Encrypted for your Windows account on this PC. Make one at ${cloud.keysUrl}.`}
        >
          <ApiKeyField provider={cloud.id} hint={keys[cloud.id]} onSaved={(h) => saved(cloud.id, h)} width={280} />
        </Row>
        <Row id="cloud.model" hint={hasKey ? "Every model your key can use is listed." : "Add a key to see every model it can use."}>
          <ModelSelect settings={settings} hasKey={hasKey} onChange={onChange} width={280} />
        </Row>
      </div>

      <SectionTitle id="behavior" />
      <div className="card">
        <Row id="behavior.sounds">
          <Toggle label="Sounds" checked={settings.sounds} onChange={(v) => set("sounds", v)} />
        </Row>
        <Row id="behavior.trailing-space">
          <Toggle label="Trailing space" checked={settings.trailingSpace} onChange={(v) => set("trailingSpace", v)} />
        </Row>
        <Row id="behavior.clipboard">
          <Toggle label="Restore clipboard" checked={settings.restoreClipboard} onChange={(v) => set("restoreClipboard", v)} />
        </Row>
      </div>

      {components && (
        <>
          <SectionTitle id="components" />
          <ComponentsCard status={components} onStatus={onComponents} onRunSetup={onRunSetup} onUsed={usedLocal} />
        </>
      )}

      <SectionTitle id="engine" />
      <div className="card">
        {components && (
          <Row
            id="engine.this-pc"
            label={components.hardware.summary}
            hint={`${components.hardware.verdict}. ${components.hardware.reason}`}
          >
            <TierBadge tier={components.hardware.tier} />
          </Row>
        )}
        <Row
          id="engine.status"
          hint={engine.message ?? `whisper.cpp on your ${onGpu ? "GPU" : "processor"}. Audio never leaves this PC.`}
        >
          {engine.fix === "download-cpu-engine" && components && (
            <GetComponent status={components} id="speech-engine-cpu" label="Get the processor engine" />
          )}
          <EngineChip status={engine} />
          <button className="icon-btn" aria-label="Restart engine" onClick={() => api.restartEngine()}>
            <RotateCw size={15} />
          </button>
        </Row>
        {components && speechItem && (
          <>
            <Row id="engine.model" hint={speechItem.usedFor}>{null}</Row>
            <SpeechModels settings={settings} status={components} onEngine={(v) => set("dictationEngine", v)} onStatus={onComponents} />
          </>
        )}
        <Row id="engine.idle">
          <select
            className="input"
            style={{ width: 220 }}
            value={settings.speechIdleMinutes}
            onChange={(e) => set("speechIdleMinutes", Number(e.target.value))}
          >
            {SPEECH_IDLE_CHOICES.map(([minutes, label]) => (
              <option key={minutes} value={minutes}>
                {label}
              </option>
            ))}
          </select>
        </Row>
        {components && <SpeedRow settings={settings} status={components} onSettings={onChange} onStatus={onComponents} />}
      </div>

      <Disclosure id="advanced" hint="Filled in when a component installs" open={advancedOpen} onToggle={setAdvancedOpen}>
        <Row id="advanced.model-path" hint={null}>
          <CommitInput value={settings.modelPath} onCommit={(v) => set("modelPath", v)} />
        </Row>
        <Row id="advanced.whisper-server" hint={null}>
          <CommitInput value={settings.whisperServer} onCommit={(v) => set("whisperServer", v)} />
        </Row>
        <Row id="advanced.llama-server">
          <CommitInput value={settings.llamaServer} onCommit={(v) => set("llamaServer", v)} />
        </Row>
        <Row id="advanced.translation-model" hint={modelPathHint(translatorChoice, components, "translator-model")}>
          <ModelPath value={settings.translationModel} choosing={translatorChoice} onCommit={(v) => set("translationModel", v)} />
        </Row>
        <Row id="advanced.notes-model" hint={modelPathHint(notesChoice, components, "notes-model")}>
          <ModelPath value={settings.notesModel} choosing={notesChoice} onCommit={(v) => set("notesModel", v)} />
        </Row>
        <Row id="advanced.command-model" hint={modelPathHint(commandChoice, components, "command-model")}>
          <ModelPath value={settings.commandModel} choosing={commandChoice} onCommit={(v) => set("commandModel", v)} />
        </Row>
        <Row id="advanced.ffmpeg">
          <CommitInput value={settings.ffmpegPath} onCommit={(v) => set("ffmpegPath", v)} />
        </Row>
        <Row id="advanced.link-reader">
          <CommitInput value={settings.linkReaderPath} onCommit={(v) => set("linkReaderPath", v)} />
        </Row>
      </Disclosure>

      <SectionTitle id="start-fresh" />
      <div className="card">
        <Row id="start-fresh.erase">
          <button className="btn btn-stop" onClick={() => setEraseOpen(true)}>
            Erase everything…
          </button>
        </Row>
      </div>
      <EraseSheet open={eraseOpen} onClose={closeErase} />
      <div style={{ height: 24 }} />
    </div>
  );
}
