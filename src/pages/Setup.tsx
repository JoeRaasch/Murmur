import { AnimatePresence, motion } from "motion/react";
import {
  AudioLines,
  Check,
  Cpu,
  FolderOpen,
  Languages,
  MessageCircleQuestion,
  Mic,
  RotateCw,
  ShieldCheck,
  Sparkles,
  X,
  Zap,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ComponentChip, PathText, ProgressBar } from "../components/downloads";
import { HotkeyPicker } from "../components/HotkeyPicker";
import { isModelComponentId, LOCAL_MODEL_FIELD, LocalModelOffer, useLocalModelCandidates } from "../components/LocalModel";
import { Keys, Mark, Segmented } from "../components/controls";
import { SpeedCheck } from "../components/SpeedCheck";
import { modelTerms } from "../lib/modelTerms";
import { ThisPc } from "../components/ThisPc";
import { ApiKeyField, ProviderPicker, useApiKeys } from "../components/cloud";
import {
  api,
  type ApiKeys,
  type CloudProvider,
  type Component,
  type ComponentId,
  type ComponentsStatus,
  type LocalModelCandidate,
  type LocalModelCheck,
  type ModelEngine,
  type Recommendation,
  type Settings,
} from "../lib/api";
import { providerInfo } from "../lib/cloud";
import { bytesDone, downloadable, formatBytes, GPU_LINE, isActive, STATE_LABEL } from "../lib/components";
import { hotkeyLabels } from "../lib/hotkey";

const STEPS = ["welcome", "storage", "components", "downloading", "shortcut", "cloud", "done"] as const;
type Step = (typeof STEPS)[number];

const STEP_NAMES: Record<Step, string> = {
  welcome: "Welcome",
  storage: "Storage",
  components: "Components",
  downloading: "Download",
  shortcut: "Shortcut",
  cloud: "Cloud AI",
  done: "Done",
};

const spring = { type: "spring", stiffness: 420, damping: 38 } as const;

const slide = {
  enter: (dir: number) => ({ opacity: 0, x: dir * 28 }),
  center: { opacity: 1, x: 0 },
  exit: (dir: number) => ({ opacity: 0, x: dir * -20, transition: { duration: 0.14 } }),
};

function StepDots({ step }: { step: Step }) {
  const at = STEPS.indexOf(step);
  return (
    <div className="step-dots" role="img" aria-label={`Step ${at + 1} of ${STEPS.length}: ${STEP_NAMES[step]}`}>
      {STEPS.map((s, i) => (
        <motion.span
          key={s}
          className="step-dot"
          data-state={i < at ? "done" : i === at ? "current" : "next"}
          animate={{ width: i === at ? 22 : 6 }}
          transition={spring}
        />
      ))}
    </div>
  );
}

function Head({ eyebrow, title, children }: { eyebrow?: string; title: string; children?: ReactNode }) {
  return (
    <>
      {eyebrow && <div className="eyebrow">{eyebrow}</div>}
      <h1 className="title setup-title">{title}</h1>
      {children && <p className="subtitle">{children}</p>}
    </>
  );
}

function Point({ icon: Icon, title, children }: { icon: typeof Mic; title: string; children: ReactNode }) {
  return (
    <div className="setup-point">
      <div className="feature-icon">
        <Icon size={17} />
      </div>
      <div>
        <div className="feature-title" style={{ marginTop: 0 }}>
          {title}
        </div>
        <div className="feature-text">{children}</div>
      </div>
    </div>
  );
}

function Welcome() {
  return (
    <>
      <Mark size={52} />
      <div style={{ height: 22 }} />
      <Head title="Welcome to Murmur">Speak instead of typing, and get every meeting written down.</Head>
      <div className="setup-points">
        <Point icon={Mic} title="Dictation anywhere">
          Hold a shortcut, talk, and your words appear wherever your cursor is.
        </Point>
        <Point icon={AudioLines} title="Meeting transcripts">
          A live transcript of any call or meeting, with English translation as people speak.
        </Point>
        <Point icon={ShieldCheck} title="Runs on this PC">
          Speech is recognised on your computer, so your audio stays here.
        </Point>
      </div>
    </>
  );
}

function FreeSpace({ status }: { status: ComponentsStatus }) {
  return status.freeBytes === null ? null : <span className="tabular">{formatBytes(status.freeBytes)} free on this drive</span>;
}

function Storage({ status, onStatus }: { status: ComponentsStatus; onStatus: (s: ComponentsStatus) => void }) {
  const [error, setError] = useState<string | null>(null);
  const choose = () => {
    setError(null);
    api
      .chooseComponentsDir()
      .then((s) => s && onStatus(s))
      .catch((e) => setError(String(e)));
  };
  const Gpu = status.gpu === "nvidia" ? Zap : Cpu;
  return (
    <>
      <Head eyebrow="Storage" title="Where should Murmur keep its models?">
        Speech and translation models are large files. Pick a drive with room to spare.
      </Head>
      <div className="card setup-card">
        <div className="row">
          <div className="folder-icon">
            <FolderOpen size={17} />
          </div>
          <div className="row-main">
            <div className="row-label path-text" title={status.dir}>
              <PathText path={status.dir} />
            </div>
            <div className="row-hint">
              <FreeSpace status={status} />
            </div>
          </div>
          <button className="btn" onClick={choose} disabled={status.downloading}>
            Change folder…
          </button>
        </div>
      </div>
      {error && <div className="inline-error" style={{ marginTop: 12 }}>{error}</div>}
      <div className="gpu-line" data-gpu={status.gpu}>
        <Gpu size={15} /> {GPU_LINE[status.gpu]}
      </div>
    </>
  );
}

function Checkbox({ checked, locked }: { checked: boolean; locked?: boolean }) {
  return (
    <span className="checkbox" data-checked={checked} data-locked={locked}>
      <AnimatePresence initial={false}>
        {checked && (
          <motion.span
            style={{ display: "grid" }}
            initial={{ scale: 0.4, opacity: 0 }}
            animate={{ scale: 1, opacity: 1 }}
            exit={{ scale: 0.4, opacity: 0 }}
            transition={{ type: "spring", stiffness: 600, damping: 30 }}
          >
            <Check size={13} strokeWidth={3} />
          </motion.span>
        )}
      </AnimatePresence>
    </span>
  );
}

/** The sizes a model comes in, as chips; the one suiting this PC has a dot. */
function VariantPicker({ component: c, onChoose }: { component: Component; onChoose: (variant: string) => void }) {
  return (
    <div className="variant-picker" role="radiogroup" aria-label={`${c.name} size`}>
      {[...c.variants].sort((a, b) => a.sizeBytes - b.sizeBytes).map((v) => (
        <button
          key={v.id}
          className="variant-chip"
          role="radio"
          aria-checked={v.id === c.variant}
          aria-pressed={v.id === c.variant}
          title={v.recommended ? `${v.purpose} Recommended for this PC.` : v.purpose}
          onClick={() => v.id !== c.variant && onChoose(v.id)}
        >
          {v.recommended && <span className="variant-star" />}
          {v.name.replace(/^Whisper (large-v3 )?/, "").replace(", ", " ").replace(/^Qwen 3\.5 /, "")}
          <span className="variant-size tabular">{formatBytes(v.sizeBytes)}</span>
        </button>
      ))}
    </div>
  );
}

function PickItem({
  component: c,
  checked,
  onToggle,
  onVariant,
  candidates,
  onUsed,
}: {
  component: Component;
  checked: boolean;
  onToggle: () => void;
  onVariant: (variant: string) => void;
  candidates: LocalModelCandidate[];
  onUsed: (used: LocalModelCheck) => void;
}) {
  return (
    <div className="pick-item">
      <PickRow component={c} checked={checked} onToggle={onToggle} />
      {isModelComponentId(c.id) && <LocalModelOffer component={c} candidates={candidates} onUsed={onUsed} />}
      <AnimatePresence initial={false}>
        {checked && !c.installed && c.variants.length > 1 && (
          <motion.div
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={spring}
            style={{ overflow: "hidden" }}
          >
            <VariantPicker component={c} onChoose={onVariant} />
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

function PickRow({ component: c, checked, onToggle }: { component: Component; checked: boolean; onToggle: () => void }) {
  const locked = c.required || c.installed || isActive(c.state);
  return (
    <button className="pick-row" role="checkbox" aria-checked={checked} aria-disabled={locked} onClick={() => !locked && onToggle()}>
      {c.installed ? (
        <span className="checkbox" data-installed="true">
          <Check size={13} strokeWidth={3} />
        </span>
      ) : (
        <Checkbox checked={checked} locked={c.required} />
      )}
      <span className="row-main">
        <span className="pick-title">
          {c.name}
          {c.required && !c.installed && <span className="tag">Required</span>}
          {c.recommended && !c.required && !c.installed && <span className="tag tag-fit">Recommended for this PC</span>}
        </span>
        {c.usedFor && (
          <span className="used-for" style={{ display: "block" }}>
            {c.usedFor}
          </span>
        )}
        <span className="row-hint" style={{ display: "block" }}>
          {c.purpose}
          {c.advice && !c.installed && <span className="pick-advice">{c.advice}</span>}
          {modelTerms(c.id) && <span className="pick-advice">{modelTerms(c.id)}</span>}
          {c.localFile && c.installed && (
            <span className="pick-advice" title={c.localFile}>
              Uses your own copy where it is, so there's nothing to download.
            </span>
          )}
        </span>
      </span>
      <span className="pick-size tabular" data-installed={c.installed}>
        {c.installed ? (c.localFile ? "On this PC" : "Installed") : isActive(c.state) ? STATE_LABEL[c.state] : formatBytes(c.sizeBytes)}
      </span>
    </button>
  );
}

/** Whether the two recommendations (English or other languages) differ in anything setup shows. */
function languageMatters(status: ComponentsStatus) {
  const { english, otherLanguages } = status.hardware;
  return english.dictationEngine !== otherLanguages.dictationEngine || english.components.join() !== otherLanguages.components.join();
}

function Components({
  status,
  selected,
  onToggle,
  onVariant,
  total,
  english,
  onEnglish,
  fit,
  onUsed,
}: {
  status: ComponentsStatus;
  selected: Set<ComponentId>;
  onToggle: (id: ComponentId) => void;
  onVariant: (id: ComponentId, variant: string) => void;
  total: number;
  english: boolean;
  onEnglish: (english: boolean) => void;
  fit: Recommendation;
  onUsed: (used: LocalModelCheck) => void;
}) {
  const candidates = useLocalModelCandidates();
  const tooBig = status.freeBytes !== null && total > status.freeBytes;
  return (
    <>
      <Head eyebrow="Components" title="Choose what to download">
        Murmur looked at this PC and picked what suits it. Dictation needs the speech engine and model; the rest can wait.
      </Head>
      <ThisPc info={status.hardware}>
        {fit.warning && <div className="inline-warn">{fit.warning}</div>}
        {languageMatters(status) && (
          <div className="this-pc-question">
            <span>You'll mostly dictate in</span>
            <Segmented<"en" | "other">
              value={english ? "en" : "other"}
              onChange={(v) => onEnglish(v === "en")}
              options={[
                { value: "en", label: "English" },
                { value: "other", label: "Other languages" },
              ]}
            />
          </div>
        )}
      </ThisPc>
      <div className="card setup-card pick-list">
        {status.items.map((c) => (
          <PickItem
            key={c.id}
            component={c}
            checked={c.installed || c.required || selected.has(c.id)}
            onToggle={() => onToggle(c.id)}
            onVariant={(v) => onVariant(c.id, v)}
            candidates={candidates}
            onUsed={onUsed}
          />
        ))}
      </div>
      <div className="setup-total tabular">
        <span>{total > 0 ? "Total download" : "Nothing to download"}</span>
        {total > 0 && <b>{formatBytes(total)}</b>}
      </div>
      <AnimatePresence initial={false}>
        {tooBig && (
          <motion.div
            className="inline-warn"
            initial={{ opacity: 0, height: 0, marginTop: 0 }}
            animate={{ opacity: 1, height: "auto", marginTop: 12 }}
            exit={{ opacity: 0, height: 0, marginTop: 0 }}
            transition={spring}
          >
            That's more than the {formatBytes(status.freeBytes ?? 0)} free on this drive. Choose fewer components or another
            folder.
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}

function Downloading({
  status,
  requested,
  settings,
  onSettings,
  onStatus,
}: {
  status: ComponentsStatus;
  requested: Set<ComponentId>;
  settings: Settings;
  onSettings: (s: Settings) => void;
  onStatus: (s: ComponentsStatus) => void;
}) {
  const items = status.items.filter((c) => requested.has(c.id) || isActive(c.state));
  const size = items.reduce((n, c) => n + c.sizeBytes, 0);
  const done = items.reduce((n, c) => n + bytesDone(c), 0);
  const percent = size > 0 ? Math.floor((done / size) * 100) : 100;
  const allDone = items.every((c) => c.installed);
  const [retryError, setRetryError] = useState<string | null>(null);
  const retry = (id: ComponentId) => {
    setRetryError(null);
    api.downloadComponents([id]).catch((e) => setRetryError(String(e)));
  };

  return (
    <>
      <Head
        eyebrow="Download"
        title={allDone ? "Everything is downloaded" : status.ready ? "Dictation is ready" : "Downloading"}
      >
        {allDone
          ? "All set. Each file was checked before it was installed."
          : status.ready
            ? "The rest keep downloading in the background while you finish setting up."
            : "This depends on your connection. Each file is checked before it's installed."}
      </Head>
      <div className="overall">
        <span className="overall-percent tabular">
          {percent}
          <span className="stat-unit">%</span>
        </span>
        <span className="row-hint tabular">
          {formatBytes(done)} of {formatBytes(size)}
        </span>
      </div>
      <div className="card setup-card">
        {items.map((c) => (
          <div key={c.id} className="row download-row">
            <div className="row-main">
              <div className="download-head">
                <span className="row-label truncate">{c.name}</span>
                <ComponentChip component={c} />
              </div>
              <ProgressBar component={c} />
              <div className="row-hint tabular download-bytes">
                {c.installed
                  ? formatBytes(c.sizeBytes)
                  : c.state === "downloading"
                    ? `${formatBytes(c.receivedBytes)} of ${formatBytes(c.sizeBytes)}`
                    : formatBytes(c.sizeBytes)}
              </div>
              {c.state === "error" && c.error && <div className="inline-error" style={{ marginTop: 10 }}>{c.error}</div>}
            </div>
            {c.state === "error" && (
              <button className="btn" onClick={() => retry(c.id)}>
                <RotateCw size={14} /> Retry
              </button>
            )}
          </div>
        ))}
      </div>
      {retryError && <div className="inline-error" style={{ marginTop: 12 }}>{retryError}</div>}
      <AnimatePresence initial={false}>
        {status.ready && (
          <motion.div initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} transition={spring}>
            <SpeedCheck settings={settings} status={status} onSettings={onSettings} onStatus={onStatus} auto />
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}

function Shortcut({ settings, onSettings }: { settings: Settings; onSettings: (s: Settings) => void }) {
  return (
    <>
      <Head eyebrow="Shortcut" title="Pick your dictation shortcut">
        Hold it to talk, let go to finish. Tap it once to go hands-free. Ctrl + Win works well for most people.
      </Head>
      <div className="card setup-card shortcut-card">
        <HotkeyPicker align="start" value={settings.hotkey} onChange={(hotkey) => onSettings({ ...settings, hotkey })} />
      </div>
    </>
  );
}

function CloudStep({
  settings,
  onSettings,
  keys,
  onKeySaved,
}: {
  settings: Settings;
  onSettings: (s: Settings) => void;
  keys: ApiKeys;
  onKeySaved: (provider: CloudProvider, hint: string | null) => void;
}) {
  const cloud = providerInfo(settings.cloudProvider);
  const viaCloud = [settings.translationEngine === "cloud" && "translation", settings.notesEngine === "cloud" && "notes"].filter(
    Boolean,
  ) as string[];
  const translationText =
    viaCloud.length === 0
      ? "Only if you switch them to the cloud in Settings. They run on this PC by default."
      : `You've set ${viaCloud.join(" and ")} to use the cloud, so ${viaCloud.length > 1 ? "they need" : "it needs"} a key.`;
  return (
    <>
      <Head eyebrow="Optional" title="Connect an AI model">
        Murmur works without it. With an API key for Claude, ChatGPT or Gemini, it can also help with:
      </Head>
      <div className="setup-points" style={{ marginTop: 22 }}>
        <Point icon={Sparkles} title="Polish">
          Removes filler words, applies your self-corrections and matches the tone of the app.
        </Point>
        <Point icon={MessageCircleQuestion} title="What did I miss?">
          A quick recap of the last few minutes while a meeting is still going.
        </Point>
        <Point icon={Languages} title="Translation and notes">
          {translationText}
        </Point>
      </div>
      <div className="card setup-card">
        <div className="row">
          <div className="row-main">
            <div className="row-label">Provider</div>
            <div className="row-hint">You can change this later in Settings.</div>
          </div>
          <ProviderPicker value={settings.cloudProvider} onChange={(cloudProvider) => onSettings({ ...settings, cloudProvider })} />
        </div>
        <div className="row">
          <div className="row-main">
            <div className="row-label">{cloud.company} API key</div>
            <div className="row-hint">Encrypted for your Windows account on this PC. Make one at {cloud.keysUrl}.</div>
          </div>
          <ApiKeyField provider={cloud.id} hint={keys[cloud.id]} onSaved={(h) => onKeySaved(cloud.id, h)} />
        </div>
      </div>
    </>
  );
}

function Done({ settings, status }: { settings: Settings; status: ComponentsStatus }) {
  const stillDownloading = status.items.some((c) => isActive(c.state));
  return (
    <div className="setup-done">
      <motion.div
        className="done-badge"
        initial={{ scale: 0.5, opacity: 0 }}
        animate={{ scale: 1, opacity: 1 }}
        transition={{ type: "spring", stiffness: 380, damping: 22, delay: 0.08 }}
      >
        <Check size={26} strokeWidth={2.6} />
      </motion.div>
      <Head title="You're all set" />
      <div className="done-line">
        <span className="hero-title">Hold</span>
        <Keys keys={hotkeyLabels(settings.hotkey)} />
        <span className="hero-title">and speak</span>
      </div>
      <p className="subtitle" style={{ margin: "14px auto 0" }}>
        Text appears wherever your cursor is. Tap the shortcut once to go hands-free, and press Esc to cancel.
      </p>
      {stillDownloading && (
        <p className="row-hint" style={{ marginTop: 18 }}>
          The other components are still downloading. You can follow them in Settings.
        </p>
      )}
    </div>
  );
}

export function Setup({
  status,
  settings,
  canClose,
  onStatus,
  onSettings,
  onFinish,
  onClose,
}: {
  status: ComponentsStatus;
  settings: Settings;
  /** Setup was opened again from Settings and nothing is missing, so it can be closed. */
  canClose: boolean;
  onStatus: (s: ComponentsStatus) => void;
  onSettings: (s: Settings) => void;
  onFinish: () => void;
  onClose: () => void;
}) {
  const [step, setStep] = useState<Step>("welcome");
  const [dir, setDir] = useState(1);
  // Mostly English? Decides between Parakeet and a smaller whisper on PCs without a fast graphics card.
  const [english, setEnglish] = useState(() =>
    settings.language === "auto" ? navigator.language.toLowerCase().startsWith("en") : settings.language === "en",
  );
  const fit = english ? status.hardware.english : status.hardware.otherLanguages;
  const recommendedSet = (r: Recommendation) =>
    new Set<ComponentId>([...status.items.filter((c) => c.required).map((c) => c.id), ...r.components]);
  const [selected, setSelected] = useState<Set<ComponentId>>(() => recommendedSet(fit));
  const [requested, setRequested] = useState<Set<ComponentId>>(() => new Set(status.items.filter((c) => isActive(c.state)).map((c) => c.id)));
  const [actionError, setActionError] = useState<string | null>(null);
  const [leaving, setLeaving] = useState(false);
  const { keys, saved } = useApiKeys();
  const hasKey = keys[settings.cloudProvider] !== null;
  const finishing = useRef<Promise<void> | null>(null);
  const body = useRef<HTMLDivElement>(null);

  const go = (next: Step) => {
    setDir(STEPS.indexOf(next) >= STEPS.indexOf(step) ? 1 : -1);
    setActionError(null);
    setStep(next);
  };

  // Braces matter: scrollTo() returns a Promise in current WebView2, and an
  // effect must not return anything but a cleanup function.
  useEffect(() => {
    body.current?.scrollTo({ top: 0 });
  }, [step]);

  // Mark setup complete as soon as the last step shows, so closing the window there still counts.
  useEffect(() => {
    if (step === "done" && !finishing.current) finishing.current = api.finishOnboarding().catch(() => {});
  }, [step]);

  const toDownload = useMemo(
    () => status.items.filter((c) => downloadable(c) && (c.required || selected.has(c.id))),
    [status.items, selected],
  );
  const total = toDownload.reduce((n, c) => n + c.sizeBytes, 0);
  const downloadedAny = requested.size > 0;

  // The model sizes that suit this PC, unless a size was chosen already or the model is installed.
  const applySizes = (r: Recommendation) => {
    const pick = (id: ComponentId, size: string) => {
      const c = status.items.find((i) => i.id === id);
      if (!c || c.installed || !size || c.variant === size) return;
      api.setComponentVariant(id, size).then(onStatus).catch((e) => setActionError(String(e)));
    };
    if (!settings.speechModel) pick("speech-model", r.speechModel);
    if (!settings.commandModelSize) pick("command-model", r.commandModel);
  };
  const sized = useRef(false);
  useEffect(() => {
    if (step === "components" && !sized.current) {
      sized.current = true;
      applySizes(fit);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step]);

  const chooseEnglish = (en: boolean) => {
    setEnglish(en);
    const r = en ? status.hardware.english : status.hardware.otherLanguages;
    setSelected(recommendedSet(r));
    const speech = status.items.find((c) => c.id === "speech-model");
    if (speech && !speech.installed && speech.variant !== r.speechModel) {
      api.setComponentVariant("speech-model", r.speechModel).then(onStatus).catch((e) => setActionError(String(e)));
    }
  };

  const chooseVariant = (id: ComponentId, variant: string) =>
    api
      .setComponentVariant(id, variant)
      .then(onStatus)
      .catch((e) => setActionError(String(e)));

  const toggle = (id: ComponentId) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  /** On a first setup, where dictation, translation, polish and notes run, to suit this PC. */
  const applyEngines = () => {
    if (status.onboarded) return;
    const have = (id: ComponentId) => selected.has(id) || status.items.some((c) => c.id === id && c.installed);
    // A model ticked here or already on this PC runs here, whatever the tier would pick; the cloud
    // is only the suggestion for something this PC won't have.
    const local = (model: ComponentId, fallback: ModelEngine): ModelEngine =>
      have(model) && have("translator-engine") ? "local" : fallback;
    onSettings({
      ...settings,
      dictationEngine: fit.dictationEngine === "parakeet" && have("english-speech-model") ? "parakeet" : "whisper",
      translationEngine: local("translator-model", fit.translation),
      notesEngine: local("notes-model", fit.notes),
      polishEngine: local("command-model", fit.polish),
    });
  };

  const download = () => {
    applyEngines();
    const ids = toDownload.map((c) => c.id);
    if (ids.length === 0) {
      // Nothing new to fetch; only wait on the download screen if something is still on its way.
      const active = status.items.filter((c) => isActive(c.state)).map((c) => c.id);
      setRequested((prev) => new Set([...prev, ...active]));
      go(active.length > 0 || !status.ready ? "downloading" : "shortcut");
      return;
    }
    setRequested((prev) => new Set([...prev, ...ids]));
    go("downloading");
    api.downloadComponents(ids).catch((e) => setActionError(String(e)));
  };

  const cancel = () => api.cancelDownloads().catch((e) => setActionError(String(e)));

  const finish = () => {
    setLeaving(true);
    (finishing.current ?? api.finishOnboarding().catch(() => {})).then(onFinish);
  };

  const back = (to: Step) => (
    <button className="btn" onClick={() => go(to)}>
      Back
    </button>
  );

  const footer: Record<Step, ReactNode> = {
    welcome: (
      <>
        <span className="grow" />
        <button className="btn btn-primary btn-wide" onClick={() => go("storage")}>
          Get started
        </button>
      </>
    ),
    storage: (
      <>
        {back("welcome")}
        <span className="grow" />
        <button className="btn btn-primary btn-wide" onClick={() => go("components")}>
          Continue
        </button>
      </>
    ),
    components: (
      <>
        {back("storage")}
        <span className="grow" />
        <button className="btn btn-primary btn-wide tabular" onClick={download}>
          {total > 0 ? `Download ${formatBytes(total)}` : "Continue"}
        </button>
      </>
    ),
    downloading: (
      <>
        {status.downloading ? (
          <button className="btn" onClick={cancel}>
            Cancel
          </button>
        ) : (
          back("components")
        )}
        <span className="grow" />
        {!status.ready && <span className="row-hint foot-hint">Continue once dictation is ready</span>}
        <button className="btn btn-primary btn-wide" onClick={() => go("shortcut")} disabled={!status.ready}>
          Continue
        </button>
      </>
    ),
    shortcut: (
      <>
        {back(downloadedAny ? "downloading" : "components")}
        <span className="grow" />
        <button className="btn btn-primary btn-wide" onClick={() => go("cloud")}>
          Continue
        </button>
      </>
    ),
    cloud: (
      <>
        {back("shortcut")}
        <span className="grow" />
        {!hasKey && (
          <button className="btn" onClick={() => go("done")}>
            Skip for now
          </button>
        )}
        <button className="btn btn-primary btn-wide" onClick={() => go("done")} disabled={!hasKey}>
          Continue
        </button>
      </>
    ),
    done: (
      <>
        <span className="grow" />
        <button className="btn btn-primary btn-wide" onClick={finish} disabled={leaving || !status.ready}>
          Start using Murmur
        </button>
        <span className="grow" />
      </>
    ),
  };

  return (
    <div className="setup-surface">
      <div className="setup-top">
        <div className="brand" style={{ padding: 0 }}>
          <Mark /> Murmur
        </div>
        <StepDots step={step} />
        <div style={{ display: "flex", justifyContent: "flex-end" }}>
          {canClose && (
            <button className="icon-btn" aria-label="Close setup" title="Close setup" onClick={onClose}>
              <X size={16} />
            </button>
          )}
        </div>
      </div>

      <div className="setup-body" ref={body}>
        <AnimatePresence mode="wait" custom={dir} initial={false}>
          <motion.div
            key={step}
            className="setup-step"
            data-step={step}
            custom={dir}
            variants={slide}
            initial="enter"
            animate="center"
            exit="exit"
            transition={spring}
          >
            {step === "welcome" && <Welcome />}
            {step === "storage" && <Storage status={status} onStatus={onStatus} />}
            {step === "components" && (
              <Components
                status={status}
                selected={selected}
                onToggle={toggle}
                onVariant={chooseVariant}
                total={total}
                english={english}
                onEnglish={chooseEnglish}
                fit={fit}
                onUsed={(used) => onSettings({ ...settings, [LOCAL_MODEL_FIELD[used.role]]: used.path })}
              />
            )}
            {step === "downloading" && (
              <Downloading status={status} requested={requested} settings={settings} onSettings={onSettings} onStatus={onStatus} />
            )}
            {step === "shortcut" && <Shortcut settings={settings} onSettings={onSettings} />}
            {step === "cloud" && <CloudStep settings={settings} onSettings={onSettings} keys={keys} onKeySaved={saved} />}
            {step === "done" && <Done settings={settings} status={status} />}
            {actionError && <div className="inline-error" style={{ marginTop: 14 }}>{actionError}</div>}
          </motion.div>
        </AnimatePresence>
      </div>

      <div className="setup-foot">
        <AnimatePresence mode="wait" initial={false}>
          <motion.div
            key={step}
            className="setup-foot-inner"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0, transition: { duration: 0.1 } }}
            transition={{ duration: 0.18 }}
          >
            {footer[step]}
          </motion.div>
        </AnimatePresence>
      </div>
    </div>
  );
}
