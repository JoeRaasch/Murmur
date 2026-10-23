import { AnimatePresence, motion } from "motion/react";
import { Download, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, type Component, type ComponentsStatus, type ComponentVariant, type Settings } from "../lib/api";
import { formatBytes, isActive } from "../lib/components";
import { NvidiaMark, WhisperMark } from "./brands";
import { ProgressBar } from "./downloads";

/** Short names for the list; the full name is in the tooltip. */
const SHORT: Record<string, string> = {
  tiny: "Tiny",
  base: "Base",
  small: "Small",
  medium: "Medium",
  "large-v3-turbo": "Turbo",
  "large-v3-turbo-q5_0": "Turbo compact",
  "large-v3": "Large v3",
};

const reveal = {
  initial: { opacity: 0, height: 0 },
  animate: { opacity: 1, height: "auto" },
  exit: { opacity: 0, height: 0 },
  transition: { type: "spring", stiffness: 420, damping: 40 },
} as const;

function memory(mb: number, gpu: boolean) {
  if (!mb) return null;
  return `${(mb / 1024).toFixed(1)} GB ${gpu ? "graphics memory" : "memory"}`;
}

/**
 * Every speech model Murmur offers, with its size and memory, what's on this PC and which one
 * dictation uses: Whisper in seven sizes, and NVIDIA Parakeet for English. Choosing one downloads
 * it if needed (a copy already here is only checked); sizes not in use can go to the Recycle Bin.
 */
export function SpeechModels({
  settings,
  status,
  onEngine,
  onStatus,
}: {
  settings: Settings;
  status: ComponentsStatus;
  onEngine: (engine: Settings["dictationEngine"]) => void;
  onStatus: (s: ComponentsStatus) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  // Parakeet becomes the dictation engine once its download has finished.
  const [parakeetWanted, setParakeetWanted] = useState(false);
  // A size being switched to, and the one to go back to if its download fails or is cancelled.
  const pending = useRef<{ to: string; from: string | null; seen: boolean } | null>(null);
  const speech = status.items.find((c) => c.id === "speech-model");
  const parakeet = status.items.find((c) => c.id === "english-speech-model");

  useEffect(() => {
    const p = pending.current;
    if (!p || !speech) return;
    if (isActive(speech.state)) {
      p.seen = true;
      return;
    }
    if (speech.installed && speech.variant === p.to) {
      pending.current = null;
      return;
    }
    if (!p.seen && speech.state !== "error") return;
    pending.current = null;
    const name = SHORT[p.to] ?? p.to;
    setError(speech.state === "error" ? `${name} didn't download: ${speech.error ?? "unknown error"}` : `${name} wasn't downloaded.`);
    if (p.from) api.setComponentVariant("speech-model", p.from).then(onStatus).catch(() => {});
  }, [speech?.state, speech?.installed, speech?.variant]);

  useEffect(() => {
    if (!parakeetWanted || !parakeet) return;
    if (parakeet.installed && !isActive(parakeet.state)) {
      setParakeetWanted(false);
      onEngine("parakeet");
    } else if (parakeet.state === "error") {
      setParakeetWanted(false);
    }
  }, [parakeetWanted, parakeet?.installed, parakeet?.state]);

  if (!speech) return null;

  const english = settings.language === "en" || settings.language === "auto";
  const parakeetOn = settings.dictationEngine === "parakeet" && english && !!parakeet?.installed;
  const gpu = status.gpu === "nvidia";
  const busy = status.downloading;
  const sizes = [...speech.variants].sort((a, b) => a.sizeBytes - b.sizeBytes);

  const run = (p: Promise<unknown>) => {
    setError(null);
    p.catch((e) => setError(String(e)));
  };
  const chooseWhisper = (v: ComponentVariant) =>
    run(
      (async () => {
        if (settings.dictationEngine !== "whisper") onEngine("whisper");
        if (v.inUse) return;
        const from = speech.variants.find((x) => x.inUse)?.id ?? null;
        pending.current = { to: v.id, from, seen: false };
        try {
          onStatus(await api.setComponentVariant("speech-model", v.id));
          await api.downloadComponents(["speech-model"]);
        } catch (e) {
          pending.current = null;
          if (from) onStatus(await api.setComponentVariant("speech-model", from));
          throw e;
        }
      })(),
    );
  const chooseParakeet = () => {
    if (!parakeet || parakeet.installed) return onEngine("parakeet");
    setParakeetWanted(true);
    run(api.downloadComponents(["english-speech-model"]).catch((e) => {
      setParakeetWanted(false);
      throw e;
    }));
  };
  const remove = (v: ComponentVariant) => {
    setConfirming(null);
    run(api.removeComponentVariant("speech-model", v.id).then(onStatus));
  };

  return (
    <div className="model-picker">
      <div className="model-group">
        <WhisperMark size={14} />
        <span className="model-group-name">Whisper</span>
        <span className="model-group-note">OpenAI · about 100 languages · uses your Dictionary words</span>
      </div>
      {sizes.map((v) => {
        const active = v.inUse && !parakeetOn;
        const loading = isActive(speech.state) && speech.variant === v.id;
        return (
          <ModelRow
            key={v.id}
            name={SHORT[v.id] ?? v.name}
            title={v.name}
            purpose={v.purpose}
            size={v.sizeBytes}
            memory={memory(v.vramMb, gpu)}
            onPc={v.onPc}
            active={active}
            badge={v.inUse && parakeetOn ? "Meetings" : v.recommended ? "Best fit" : null}
            progress={loading ? speech : null}
            failed={null}
            busy={busy}
            onChoose={() => chooseWhisper(v)}
            removable={v.removable}
            confirming={confirming === v.id}
            onAskRemove={() => setConfirming(v.id)}
            onCancelRemove={() => setConfirming(null)}
            onRemove={() => remove(v)}
          />
        );
      })}
      {parakeet && (
        <>
          <div className="model-group">
            <NvidiaMark size={14} />
            <span className="model-group-name">Parakeet</span>
            <span className="model-group-note">NVIDIA · English only · fast on any processor</span>
          </div>
          <ModelRow
            name="Parakeet 0.6B"
            title="NVIDIA Parakeet TDT 0.6B v2"
            purpose={
              english
                ? "Word for word and very fast, even without a graphics card. Doesn't use your Dictionary words as hints."
                : "Only for English. Set your dictation language to English or Detect automatically to use it."
            }
            size={parakeet.sizeBytes}
            memory="runs on the processor"
            onPc={parakeet.installed}
            active={parakeetOn}
            badge={null}
            progress={isActive(parakeet.state) ? parakeet : null}
            failed={parakeet.state === "error" ? parakeet.error : null}
            busy={busy}
            disabled={!english}
            onChoose={chooseParakeet}
          />
        </>
      )}
      <AnimatePresence initial={false}>
        {error && (
          <motion.div className="inline-error model-error" {...reveal}>
            {error}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

function ModelRow(props: {
  name: string;
  title: string;
  purpose: string;
  size: number;
  memory: string | null;
  onPc: boolean;
  active: boolean;
  badge: string | null;
  progress: Component | null;
  failed: string | null;
  busy: boolean;
  disabled?: boolean;
  onChoose: () => void;
  removable?: boolean;
  confirming?: boolean;
  onAskRemove?: () => void;
  onCancelRemove?: () => void;
  onRemove?: () => void;
}) {
  const p = props;
  const dot = p.active ? "active" : p.onPc ? "ready" : "idle";
  return (
    <div className="model-row" data-active={p.active || undefined} data-disabled={p.disabled || undefined}>
      <div className="model-line">
        <span className="dot" data-state={dot} />
        <span className="model-name" title={p.title}>
          {p.name}
        </span>
        <span className="model-meta tabular">
          {formatBytes(p.size)}
          {p.memory && ` · ${p.memory}`}
        </span>
        {p.badge && <span className={p.badge === "Best fit" ? "tag tag-fit" : "tag"}>{p.badge}</span>}
        <span className="model-actions">
          {p.active ? (
            <span className="model-active">In use</span>
          ) : p.progress ? null : (
            <button
              className={p.onPc ? "btn" : "btn btn-primary"}
              disabled={p.busy || p.disabled}
              title={p.busy ? "Wait for the current download to finish" : undefined}
              onClick={p.onChoose}
            >
              {!p.onPc && <Download size={14} />}
              {p.onPc ? "Use" : "Download"}
            </button>
          )}
          {p.removable && !p.active && (
            <button
              className="icon-btn"
              aria-label={`Move ${p.name} to the Recycle Bin`}
              title="Move to the Recycle Bin"
              disabled={p.busy}
              onClick={p.onAskRemove}
            >
              <Trash2 size={15} />
            </button>
          )}
        </span>
      </div>
      <div className="model-purpose">{p.purpose}</div>
      <AnimatePresence initial={false}>
        {p.progress && (
          <motion.div className="model-progress" {...reveal}>
            <ProgressBar component={p.progress} />
          </motion.div>
        )}
        {p.failed && !p.progress && (
          <motion.div className="inline-error" {...reveal}>
            {p.failed}
          </motion.div>
        )}
        {p.confirming && (
          <motion.div className="model-confirm" {...reveal}>
            <span>
              Move {p.name} ({formatBytes(p.size)}) to the Recycle Bin? You can restore it from there. Empty the Recycle Bin to
              get the space back.
            </span>
            <span className="model-confirm-actions">
              <button className="btn" onClick={p.onCancelRemove}>
                Cancel
              </button>
              <button className="btn btn-stop" onClick={p.onRemove}>
                Move to Recycle Bin
              </button>
            </span>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
