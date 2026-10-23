import { AnimatePresence, motion } from "motion/react";
import { Check, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api, type EraseSummary } from "../lib/api";
import { formatBytes } from "../lib/components";

const spring = { type: "spring", stiffness: 420, damping: 40 } as const;

type Step = "list" | "confirm" | "working";

const count = (n: number, one: string, many: string) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

/**
 * Settings → Start fresh: a sheet listing what will be erased, then a second "can't be undone"
 * step. The backend refuses while a meeting, import or download runs; the reason shows here.
 */
export function EraseSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [summary, setSummary] = useState<EraseSummary | null>(null);
  const [keepModels, setKeepModels] = useState(true);
  const [step, setStep] = useState<Step>("list");
  const [error, setError] = useState<string | null>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;
    setStep("list");
    setError(null);
    setKeepModels(true);
    setSummary(null);
    api
      .eraseSummary()
      .then(setSummary)
      .catch((e) => setError(String(e)));
  }, [open]);

  useEffect(() => {
    if (step === "confirm") cancelRef.current?.focus();
  }, [step]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && step !== "working") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, step, onClose]);

  const erase = () => {
    setStep("working");
    setError(null);
    // On success Murmur restarts, so this page simply goes away.
    api.eraseEverything(keepModels).catch((e) => {
      setError(String(e));
      setStep("list");
    });
  };

  const host = document.querySelector("main.content");
  if (!host) return null;
  const busy = summary?.busy ?? null;
  const models = summary?.modelsBytes ?? 0;

  const items: { label: string; detail?: string; counted?: boolean }[] = [
    { label: "Settings", detail: "your shortcuts, Dictionary words, replacements and snippets" },
    { label: "API keys and the calendar link" },
    { label: "History", counted: true, detail: summary ? count(summary.dictations, "dictation", "dictations") : undefined },
    {
      label: "Meetings and recordings",
      counted: true,
      detail: summary
        ? `${count(summary.meetings, "meeting", "meetings")} with transcripts and notes${summary.recordingsBytes > 0 ? ` · ${formatBytes(summary.recordingsBytes)} of audio` : ""}`
        : undefined,
    },
    { label: "Remembered voices", counted: true, detail: summary ? count(summary.voices, "person", "people") : undefined },
  ];
  if (!keepModels) items.push({ label: "Downloaded engines and models", detail: models > 0 ? formatBytes(models) : "none" });

  return createPortal(
    <AnimatePresence>
      {open && (
        <>
          <motion.div
            key="scrim"
            className="scrim"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.18 }}
            onClick={() => step !== "working" && onClose()}
          />
          <motion.aside
            key="sheet"
            className="sheet erase-sheet"
            role="alertdialog"
            aria-modal="true"
            aria-label="Erase everything"
            initial={{ x: "104%" }}
            animate={{ x: 0 }}
            exit={{ x: "104%" }}
            transition={spring}
          >
            <header className="sheet-head">
              <div>
                <div className="sheet-title">Erase everything and start over</div>
                <div className="row-hint">Murmur goes back to how it was when you installed it, then restarts into setup.</div>
              </div>
              <button className="icon-btn" aria-label="Close" onClick={onClose} disabled={step === "working"}>
                <X size={16} />
              </button>
            </header>
            <div className="sheet-body erase-body">
              <div className="erase-heading">What will be deleted</div>
              <ul className="erase-list">
                {items.map((item) => (
                  <motion.li key={item.label} layout initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ duration: 0.2 }}>
                    <span className="erase-dot" />
                    <span>
                      {item.label}
                      {item.detail && <span className="erase-detail tabular"> · {item.detail}</span>}
                      {item.counted && !summary && <span className="erase-detail"> · counting…</span>}
                    </span>
                  </motion.li>
                ))}
              </ul>
              <button
                className="erase-keep"
                role="checkbox"
                aria-checked={keepModels}
                disabled={step !== "list"}
                onClick={() => setKeepModels((k) => !k)}
              >
                <span className="checkbox" data-checked={keepModels}>
                  <AnimatePresence initial={false}>
                    {keepModels && (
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
                <span>
                  Keep downloaded models{models > 0 && <span className="tabular"> ({formatBytes(models)})</span>} so you don't have to
                  download them again
                </span>
              </button>
              <p className="erase-note">Model files from other apps (LM Studio, Ollama, Hugging Face) are never touched.</p>
              <AnimatePresence initial={false}>
                {(busy || error) && (
                  <motion.div
                    key="error"
                    className="inline-error"
                    role="alert"
                    initial={{ opacity: 0, height: 0 }}
                    animate={{ opacity: 1, height: "auto" }}
                    exit={{ opacity: 0, height: 0 }}
                    transition={spring}
                  >
                    {error ?? busy}
                  </motion.div>
                )}
              </AnimatePresence>
            </div>
            <footer className="erase-foot">
              <AnimatePresence mode="wait" initial={false}>
                {step === "list" && (
                  <motion.div key="list" className="erase-actions" {...swap}>
                    <span style={{ flex: 1 }} />
                    <button className="btn" onClick={onClose}>
                      Cancel
                    </button>
                    <button className="btn btn-stop" disabled={!summary || !!busy} onClick={() => setStep("confirm")}>
                      Erase…
                    </button>
                  </motion.div>
                )}
                {step === "confirm" && (
                  <motion.div key="confirm" className="erase-actions" {...swap}>
                    <div className="erase-warning">
                      <strong>This can't be undone.</strong>
                      <span>Everything listed above is deleted and Murmur restarts.</span>
                    </div>
                    <button ref={cancelRef} className="btn" onClick={onClose}>
                      Cancel
                    </button>
                    <button className="btn btn-danger" onClick={erase}>
                      Erase and restart
                    </button>
                  </motion.div>
                )}
                {step === "working" && (
                  <motion.div key="working" className="erase-working" {...swap} role="status">
                    <div className="erase-working-text">Erasing… Murmur restarts in a moment.</div>
                    <div className="erase-bar">
                      <span />
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>
            </footer>
          </motion.aside>
        </>
      )}
    </AnimatePresence>,
    host,
  );
}

const swap = {
  initial: { opacity: 0, y: 6 },
  animate: { opacity: 1, y: 0 },
  exit: { opacity: 0, y: -4, transition: { duration: 0.1 } },
  transition: { duration: 0.18 },
} as const;
