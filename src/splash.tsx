import "@fontsource-variable/inter";
import "./styles/splash.css";
import "./lib/report-errors";
import { invoke } from "./lib/api";
import { listen } from "@tauri-apps/api/event";
import { AnimatePresence, MotionConfig, motion, useMotionValueEvent, useSpring, useTransform } from "motion/react";
import { StrictMode, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";

interface Startup {
  progress: number;
  step: string;
  done: boolean;
  error: string | null;
}

/** Keep the splash up at least this long, so a fast start doesn't just flash. */
const MIN_VISIBLE_MS = 1100;
const BARS = [0.45, 0.75, 1, 0.7, 0.4];

function Mark() {
  return (
    <div className="mark" aria-hidden>
      {BARS.map((h, i) => (
        <motion.span
          key={i}
          className="mark-bar"
          style={{ height: `${h * 100}%` }}
          animate={{ scaleY: [1, 0.55 + (i % 2) * 0.2, 1] }}
          transition={{ duration: 1.1, repeat: Infinity, ease: "easeInOut", delay: i * 0.12 }}
        />
      ))}
    </div>
  );
}

function Splash() {
  const [state, setState] = useState<Startup>({ progress: 0, step: "Starting", done: false, error: null });
  const [leaving, setLeaving] = useState(false);
  const mountedAt = useRef(performance.now());
  // The bar eases toward the backend's figure instead of jumping between steps.
  const progress = useSpring(0, { stiffness: 70, damping: 20, restDelta: 0.05 });
  const percent = useTransform(progress, (v) => Math.round(v));
  const fill = useTransform(progress, (v) => v / 100);
  const [shown, setShown] = useState(0);
  useMotionValueEvent(progress, "change", setShown);

  useEffect(() => {
    invoke<Startup>("get_startup").then(setState).catch(() => {});
    const off = listen<Startup>("startup", (e) => setState(e.payload));
    return () => {
      off.then((f) => f());
    };
  }, []);

  useEffect(() => {
    progress.set(state.progress);
  }, [state.progress, progress]);

  // Leave once the bar has visibly reached the end.
  useEffect(() => {
    if (!state.done || state.error || leaving || shown < 99.5) return;
    const wait = Math.max(250, MIN_VISIBLE_MS - (performance.now() - mountedAt.current));
    const t = window.setTimeout(() => setLeaving(true), wait);
    return () => window.clearTimeout(t);
  }, [state.done, state.error, shown, leaving]);

  const finish = () => invoke("splash_finished").catch(() => {});
  // Say "Ready" only once the bar has caught up, not while it's still filling.
  const step = state.done && shown < 99 ? "Starting Murmur" : state.step;

  return (
    <div className="stage">
      <AnimatePresence onExitComplete={finish}>
        {!leaving && (
          <motion.div
            key="card"
            className="card"
            data-tauri-drag-region
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.985, transition: { duration: 0.22, ease: [0.4, 0, 1, 1] } }}
            transition={{ type: "spring", stiffness: 340, damping: 30 }}
          >
            <div className="brand" data-tauri-drag-region>
              <Mark />
              <div>
                <div className="name">Murmur</div>
                <div className="tagline">Voice to text, right on this PC</div>
              </div>
            </div>

            <div className="status">
              {state.error ? (
                <motion.div className="error" initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }}>
                  <div className="error-text">{state.error}</div>
                  <button className="continue" onClick={() => setLeaving(true)}>
                    Open Murmur anyway
                  </button>
                </motion.div>
              ) : (
                <>
                  <div className="row">
                    <div className="step">
                      <AnimatePresence mode="popLayout" initial={false}>
                        <motion.span
                          key={step}
                          initial={{ opacity: 0, y: 6 }}
                          animate={{ opacity: 1, y: 0 }}
                          exit={{ opacity: 0, y: -6 }}
                          transition={{ duration: 0.22 }}
                        >
                          {step}
                          {step !== "Ready" && "…"}
                        </motion.span>
                      </AnimatePresence>
                    </div>
                    <div className="percent">
                      <motion.span>{percent}</motion.span>%
                    </div>
                  </div>
                  <div className="track" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(shown)}>
                    <motion.div className="fill" style={{ scaleX: fill }} />
                  </div>
                </>
              )}
            </div>

            <div className="footer">v{__APP_VERSION__} · on-device</div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <MotionConfig reducedMotion="user">
      <Splash />
    </MotionConfig>
  </StrictMode>,
);
