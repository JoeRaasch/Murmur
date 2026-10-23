import { AnimatePresence, motion } from "motion/react";
import { Download, RotateCw, Zap } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, type ComponentsStatus, type Settings, type SpeedTest } from "../lib/api";
import { formatBytes, isActive } from "../lib/components";

/** Above this, a dictation of the sample feels slow and a lighter setup is suggested. */
export const SLOW_SECONDS = 1.5;

/** "0.3 s", "1.8 s", "12 s". */
export function formatSeconds(s: number) {
  if (s < 0.1) return "under 0.1 s";
  return s < 10 ? `${s.toFixed(1)} s` : `${Math.round(s)} s`;
}

/** Parakeet applies to dictation in English or with the language detected. */
const englishDictation = (s: Settings) => s.language === "en" || s.language === "auto";

/** What would make dictation quicker on this PC, if anything. */
function suggestion(settings: Settings, status: ComponentsStatus) {
  const parakeet = status.items.find((c) => c.id === "english-speech-model");
  if (englishDictation(settings) && settings.dictationEngine !== "parakeet" && parakeet) {
    return { kind: "parakeet" as const, installed: parakeet.installed, size: parakeet.sizeBytes };
  }
  const model = status.items.find((c) => c.id === "speech-model");
  if (!model || model.variants.length === 0) return null;
  // The next lighter one by memory. Medium is skipped: turbo is as big and faster.
  const current = model.variants.find((v) => v.id === model.variant);
  if (!current) return null;
  const next = model.variants
    .filter((v) => v.id !== "medium" && v.vramMb > 0 && v.vramMb < current.vramMb)
    .sort((a, b) => b.vramMb - a.vramMb)[0];
  return next ? { kind: "smaller" as const, variant: next } : null;
}

interface Props {
  settings: Settings;
  status: ComponentsStatus;
  onSettings: (s: Settings) => void;
  onStatus: (s: ComponentsStatus) => void;
  /** Run once when there's no result yet and dictation is ready (setup, right after the install). */
  auto?: boolean;
}

/**
 * Times dictation of Murmur's built-in sentence and says what it means. When it's slow, one click switches to
 * Parakeet (English) or a smaller speech model, downloading it first if needed. Returns the pieces, so setup can
 * show them as a card and Settings as a row.
 */
export function useSpeedCheck({ settings, status, onSettings, onStatus, auto }: Props) {
  const [result, setResult] = useState<SpeedTest | null>(settings.speedTest);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** A switch to Parakeet waiting for its download to finish. */
  const [awaitingParakeet, setAwaitingParakeet] = useState(false);
  const started = useRef(false);

  useEffect(() => setResult(settings.speedTest), [settings.speedTest]);

  const run = () => {
    setRunning(true);
    setError(null);
    api
      .runSpeedTest()
      .then((r) => {
        setResult(r);
        onSettings({ ...settings, speedTest: r });
      })
      .catch((e) => setError(String(e)))
      .finally(() => setRunning(false));
  };

  useEffect(() => {
    if (auto && !started.current && !settings.speedTest && status.ready) {
      started.current = true;
      run();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [auto, status.ready]);

  const parakeet = status.items.find((c) => c.id === "english-speech-model");
  useEffect(() => {
    if (awaitingParakeet && parakeet?.installed) {
      setAwaitingParakeet(false);
      onSettings({ ...settings, dictationEngine: "parakeet" });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [awaitingParakeet, parakeet?.installed]);

  const slow = !!result && result.seconds > SLOW_SECONDS;
  const tip = slow ? suggestion(settings, status) : null;
  const downloadingFix =
    (awaitingParakeet && !!parakeet && isActive(parakeet.state)) ||
    status.items.some((c) => c.id === "speech-model" && isActive(c.state));

  const act = () => {
    if (!tip) return;
    setError(null);
    if (tip.kind === "parakeet") {
      if (tip.installed) onSettings({ ...settings, dictationEngine: "parakeet" });
      else {
        setAwaitingParakeet(true);
        api.downloadComponents(["english-speech-model"]).catch((e) => {
          setAwaitingParakeet(false);
          setError(String(e));
        });
      }
    } else {
      api
        .setComponentVariant("speech-model", tip.variant.id)
        .then((s) => {
          onStatus(s);
          return api.downloadComponents(["speech-model"]);
        })
        .catch((e) => setError(String(e)));
    }
  };

  const state: "running" | "result" | "none" = running ? "running" : result ? "result" : "none";

  const title: ReactNode = running ? (
    "Timing a short sentence on this PC…"
  ) : result ? (
    <>
      A {Math.round(result.sampleSeconds)}-second dictation takes <b className="tabular">{formatSeconds(result.seconds)}</b> here
    </>
  ) : (
    "How fast is dictation here?"
  );

  const hint: string = running
    ? "Waits for the speech engine if it's still starting, then dictates about 7 seconds of speech. Nothing is recorded."
    : result
      ? (result.engine === "parakeet"
          ? "Parakeet on the processor"
          : `Whisper (${result.model}) on the ${result.gpu ? "graphics card" : "processor"}`) +
        (slow
          ? tip?.kind === "parakeet"
            ? ". For English, Parakeet is several times faster on the processor."
            : tip
              ? `. ${tip.variant.name} would be quicker, at some cost in accuracy.`
              : ". This PC is slow for local speech recognition."
          : ". That feels instant.")
      : "Times a short built-in sentence with the engine you use. Nothing is recorded.";

  const actions = (
    <>
      {tip && !running && (
        <button className="btn btn-primary tabular" onClick={act} disabled={status.downloading || downloadingFix}>
          {downloadingFix ? (
            "Downloading…"
          ) : tip.kind === "parakeet" ? (
            tip.installed ? (
              "Use Parakeet for English"
            ) : (
              <>
                <Download size={14} /> Get Parakeet · {formatBytes(tip.size)}
              </>
            )
          ) : (
            <>
              <Download size={14} /> {tip.variant.name} · {formatBytes(tip.variant.sizeBytes)}
            </>
          )}
        </button>
      )}
      {!running && (
        <button className="btn" onClick={run} disabled={!status.ready}>
          <RotateCw size={14} /> {result ? "Test again" : "Test speed"}
        </button>
      )}
    </>
  );

  return { state, key: `${state}-${result?.seconds ?? ""}`, slow, title, hint, actions, error };
}

/** The speed check as a card (setup's download step). */
export function SpeedCheck(props: Props) {
  const check = useSpeedCheck(props);
  return (
    <div className="speed-card" aria-live="polite">
      <AnimatePresence mode="wait" initial={false}>
        <motion.div key={check.key} className="speed-body" {...fade}>
          <SpeedMark state={check.state} slow={check.slow} />
          <div className="row-main">
            <div className="row-label">{check.title}</div>
            <div className="row-hint">{check.hint}</div>
          </div>
        </motion.div>
      </AnimatePresence>
      <div className="row-stack speed-actions">{check.actions}</div>
      {check.error && <div className="inline-error speed-error">{check.error}</div>}
    </div>
  );
}

/** Spinner while timing, a green or amber dot for the result. */
export function SpeedMark({ state, slow }: { state: "running" | "result" | "none"; slow: boolean }) {
  if (state === "running") return <span className="speed-spinner" />;
  if (state === "result") return <span className="speed-dot" data-slow={slow} />;
  return <Zap size={16} className="speed-icon" />;
}

const fade = {
  initial: { opacity: 0, y: 4 },
  animate: { opacity: 1, y: 0 },
  exit: { opacity: 0, y: -4, transition: { duration: 0.12 } },
  transition: { type: "spring", stiffness: 420, damping: 34 },
} as const;
