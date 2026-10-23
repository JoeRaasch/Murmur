import { AnimatePresence, motion } from "motion/react";
import { Check, Copy, RotateCw, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Segmented } from "../controls";
import { api } from "../../lib/api";
import { Markdown } from "../../lib/markdown";
import { Shimmer, useCopied } from "./parts";

type Minutes = "2" | "3" | "5" | "10";

const MINUTES: { value: Minutes; label: string }[] = [
  { value: "2", label: "2 min" },
  { value: "3", label: "3 min" },
  { value: "5", label: "5 min" },
  { value: "10", label: "10 min" },
];

const sheet = { type: "spring", stiffness: 420, damping: 40 } as const;

/**
 * "What did I miss?" — a slide-over from the right edge of the content area with a short recap
 * of the last few minutes. It renders into the content card so it is clipped to its rounded corners.
 */
export function RecapPanel({ open, cloudName, onClose }: { open: boolean; cloudName: string; onClose: () => void }) {
  const [minutes, setMinutes] = useState<Minutes>("3");
  // Nothing is sent until the user says so, each time the panel opens.
  const [agreed, setAgreed] = useState(false);
  const [recap, setRecap] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [copied, copy] = useCopied();
  const request = useRef(0);

  const load = useCallback((m: Minutes) => {
    const id = ++request.current;
    setLoading(true);
    setError(null);
    api
      .whatDidIMiss(Number(m), true)
      .then((text) => id === request.current && setRecap(text))
      .catch((e) => id === request.current && setError(String(e)))
      .finally(() => id === request.current && setLoading(false));
  }, []);

  useEffect(() => {
    if (!open) {
      setAgreed(false);
      setRecap(null);
      setError(null);
    }
  }, [open]);

  const send = () => {
    setAgreed(true);
    load(minutes);
  };

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const host = document.querySelector("main.content");
  if (!host) return null;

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
            onClick={onClose}
          />
          <motion.aside
            key="sheet"
            className="sheet"
            role="dialog"
            aria-label="What did I miss?"
            initial={{ x: "104%" }}
            animate={{ x: 0 }}
            exit={{ x: "104%" }}
            transition={sheet}
          >
            <header className="sheet-head">
              <div>
                <div className="sheet-title">What did I miss?</div>
                <div className="row-hint">A recap of the last few minutes, written by {cloudName} in the cloud.</div>
              </div>
              <button className="icon-btn" aria-label="Close" onClick={onClose}>
                <X size={16} />
              </button>
            </header>
            <div className="sheet-tools">
              <Segmented<Minutes>
                value={minutes}
                options={MINUTES}
                onChange={(m) => {
                  setMinutes(m);
                  if (agreed) load(m);
                }}
              />
              <span style={{ flex: 1 }} />
              <button className="icon-btn" aria-label="Ask again" disabled={loading || !agreed} onClick={() => load(minutes)}>
                <RotateCw size={15} />
              </button>
              <button className="icon-btn" aria-label="Copy recap" disabled={!recap || loading} onClick={() => recap && copy(recap)}>
                {copied ? <Check size={15} color="var(--ok)" /> : <Copy size={15} />}
              </button>
            </div>
            <div className="sheet-body">
              <AnimatePresence mode="wait" initial={false}>
                <motion.div
                  key={!agreed ? "ask" : loading ? "loading" : error ? "error" : "recap"}
                  initial={{ opacity: 0, y: 4 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={{ opacity: 0, transition: { duration: 0.1 } }}
                  transition={{ duration: 0.2 }}
                >
                  {!agreed ? (
                    <div className="consent">
                      <div className="consent-text">
                        This sends the last {minutes} minutes of the transcript to {cloudName}. Nothing leaves this PC until
                        you say so.
                      </div>
                      <button className="btn btn-primary" onClick={send}>
                        Send to {cloudName}
                      </button>
                    </div>
                  ) : loading ? (
                    <Shimmer lines={6} />
                  ) : error ? (
                    <div className="inline-error">{error}</div>
                  ) : recap ? (
                    <Markdown source={recap} />
                  ) : null}
                </motion.div>
              </AnimatePresence>
            </div>
          </motion.aside>
        </>
      )}
    </AnimatePresence>,
    host,
  );
}
