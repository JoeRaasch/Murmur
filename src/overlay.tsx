import "@fontsource-variable/inter";
import "./styles/overlay.css";
import "./lib/report-errors";
import { AnimatePresence, MotionConfig, motion } from "motion/react";
import { Check, Lock, Sparkles, TriangleAlert, WandSparkles } from "lucide-react";
import { StrictMode, useEffect, useRef, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { events, type PhaseEvent } from "./lib/api";

const BARS = 11;
/** Center bars move most, like a voice-memo waveform. */
const ENVELOPE = Array.from({ length: BARS }, (_, i) => 0.42 + 0.58 * Math.sin((Math.PI * (i + 0.5)) / BARS));
const spring = { type: "spring", stiffness: 560, damping: 36, mass: 0.7 } as const;

/** Maps RMS to 0–1 on a dB scale: about −64 dBFS is silent, −20 dBFS is full height. */
function normalize(rms: number) {
  const db = 20 * Math.log10(rms + 1e-7);
  return Math.min(1, Math.max(0, (db + 64) / 44));
}

function Waveform() {
  const [heights, setHeights] = useState<number[]>(() => Array(BARS).fill(0.18));
  const smooth = useRef(0);
  useEffect(() => {
    const off = events.level((rms) => {
      const target = normalize(rms);
      // Fast attack, slower release reads as "alive" without jitter.
      smooth.current = target > smooth.current ? target * 0.7 + smooth.current * 0.3 : smooth.current * 0.78 + target * 0.22;
      const v = smooth.current;
      setHeights(ENVELOPE.map((e) => Math.max(0.18, v * e * (0.7 + Math.random() * 0.6))));
    });
    return () => {
      off.then((f) => f());
    };
  }, []);
  return (
    <div className="wave">
      {heights.map((h, i) => (
        <span key={i} className="bar" style={{ transform: `scaleY(${h})` }} />
      ))}
    </div>
  );
}

function Thinking() {
  return (
    <div className="thinking">
      {[0, 1, 2].map((i) => (
        <motion.span
          key={i}
          className="think-dot"
          animate={{ y: [0, -4, 0], opacity: [0.45, 1, 0.45] }}
          transition={{ duration: 0.9, repeat: Infinity, delay: i * 0.12, ease: "easeInOut" }}
        />
      ))}
    </div>
  );
}

type View = { key: string; body: ReactNode; tone?: "error" };

function view(e: PhaseEvent): View | null {
  switch (e.phase) {
    case "listening":
      return { key: "listen", body: <Waveform /> };
    case "locked":
      return {
        key: "locked",
        body: (
          <>
            <Lock size={13} className="muted" />
            <Waveform />
            <span className="stop" />
          </>
        ),
      };
    case "command":
      return {
        key: "command",
        body: (
          <>
            <WandSparkles size={14} className="sparkle" />
            <Waveform />
          </>
        ),
      };
    case "rewriting":
    case "writing":
      return {
        key: `${e.phase}-${e.message}`,
        body: (
          <>
            <WandSparkles size={14} className="sparkle" />
            <span className="label shimmer">{e.phase === "writing" ? "Writing" : "Rewriting"}</span>
            {e.message && <span className="label muted instruction">{e.message}</span>}
          </>
        ),
      };
    case "processing":
      return { key: "proc", body: <Thinking /> };
    case "polishing":
      return {
        key: `polish-${e.message ?? ""}`,
        body: (
          <>
            <Sparkles size={14} className="sparkle" />
            <span className="label shimmer">{e.message ?? "Polishing"}</span>
          </>
        ),
      };
    case "done":
      return {
        key: "done",
        body: (
          <>
            <motion.span initial={{ scale: 0.4, rotate: -30 }} animate={{ scale: 1, rotate: 0 }} transition={spring} className="ok">
              <Check size={14} strokeWidth={3} />
            </motion.span>
            <span className="label">{e.message ?? `${e.words ?? 0} words`}</span>
          </>
        ),
      };
    case "error":
    case "cancelled":
      return {
        key: `msg-${e.message}`,
        tone: e.phase === "error" ? "error" : undefined,
        body: (
          <>
            {e.phase === "error" && <TriangleAlert size={14} className="warn" />}
            <span className="label">{e.message}</span>
          </>
        ),
      };
    default:
      return null;
  }
}

function Overlay() {
  const [current, setCurrent] = useState<View | null>(null);
  const hideTimer = useRef<number | undefined>(undefined);

  useEffect(() => {
    const off = events.phase((e) => {
      window.clearTimeout(hideTimer.current);
      setCurrent(view(e));
      // A command's "Ctrl+Z undoes it" needs a moment longer to read.
      const linger = e.phase === "done" ? (e.message ? 1800 : 900) : e.phase === "error" ? 2400 : e.phase === "cancelled" ? 1100 : 0;
      if (linger) hideTimer.current = window.setTimeout(() => setCurrent(null), linger);
    });
    return () => {
      off.then((f) => f());
    };
  }, []);

  return (
    <div className="stage">
      <AnimatePresence>
        {current && (
          <motion.div
            key="pill"
            layout
            className="pill"
            data-tone={current.tone}
            initial={{ opacity: 0, scale: 0.6, y: 14, filter: "blur(4px)" }}
            animate={{ opacity: 1, scale: 1, y: 0, filter: "blur(0px)" }}
            exit={{ opacity: 0, scale: 0.7, y: 10, filter: "blur(4px)", transition: { duration: 0.18 } }}
            transition={spring}
          >
            <AnimatePresence mode="popLayout" initial={false}>
              <motion.div
                key={current.key}
                className="pill-body"
                initial={{ opacity: 0, scale: 0.85 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0, scale: 0.85, transition: { duration: 0.1 } }}
                transition={spring}
              >
                {current.body}
              </motion.div>
            </AnimatePresence>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <MotionConfig reducedMotion="user">
      <Overlay />
    </MotionConfig>
  </StrictMode>,
);
