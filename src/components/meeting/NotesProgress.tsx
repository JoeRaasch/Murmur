import { AnimatePresence, motion } from "motion/react";
import { Check } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { NotesProgress } from "../../lib/api";
import { clock, type NotesTracked as Tracked } from "../../lib/meeting";

type Stage = NotesProgress["stage"];

// With nothing new for this long, say it's slower than usual instead of looking stuck.
const QUIET_MS = 30_000;

/** Re-renders every `ms` while mounted, for timers and estimated bars. */
function useNow(ms: number) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), ms);
    return () => window.clearInterval(t);
  }, [ms]);
  return now;
}

function Bar({ fraction, estimated }: { fraction: number; estimated: boolean }) {
  return (
    <div className="np-bar" data-estimated={estimated || undefined}>
      <motion.div
        className="np-bar-fill"
        initial={false}
        animate={{ scaleX: Math.max(0.02, Math.min(1, fraction)) }}
        transition={{ type: "spring", stiffness: 120, damping: 26 }}
      />
    </div>
  );
}

const seconds = (ms: number) => (ms < 60_000 ? `${Math.max(1, Math.round(ms / 1000))} s` : `${Math.round(ms / 60_000)} min`);

/**
 * The steps of wrapping up a meeting as a checklist: separating speakers, loading the notes model,
 * reading the transcript (a real percentage), then the notes appearing as they're written.
 */
export function NotesProgressView({
  tracked,
  local,
  cloudName,
  withSpeakers,
  fromFile = false,
  fromLink = false,
  noNotes = false,
}: {
  tracked: Tracked;
  local: boolean;
  cloudName: string;
  /** The speaker pass runs only right after a meeting, not when notes are rewritten. */
  withSpeakers: boolean;
  /** A transcribed file: reading and transcribing it come first. */
  fromFile?: boolean;
  /** A link: downloading it comes before reading and transcribing. */
  fromLink?: boolean;
  /** No API key and no notes model, so there's no notes step. */
  noNotes?: boolean;
}) {
  const now = useNow(250);
  const started = useRef(Date.now());
  const { progress, stageSince, lastHeard } = tracked;
  const stage: Stage | null = progress?.stage ?? null;

  const steps: { stage: Stage; label: string }[] = [
    ...(fromLink ? [{ stage: "downloading" as const, label: "Downloading the sound" }] : []),
    ...(fromFile || fromLink
      ? [
          { stage: "decoding" as const, label: fromLink ? "Reading the sound" : "Reading the file" },
          { stage: "transcribing" as const, label: "Transcribing" },
        ]
      : []),
    ...(withSpeakers ? [{ stage: "speakers" as const, label: "Separating speakers" }] : []),
    ...(noNotes
      ? []
      : local
      ? [
          { stage: "loading" as const, label: "Loading the notes model" },
          { stage: "reading" as const, label: "Reading the transcript" },
          { stage: "writing" as const, label: "Writing the notes" },
        ]
      : [{ stage: "writing" as const, label: `${cloudName} is writing the notes` }]),
  ];
  // Combining the parts of a long meeting is the last step of writing.
  const shownStage: Stage | null = stage === "combining" ? "writing" : stage;
  const currentIndex = shownStage ? steps.findIndex((s) => s.stage === shownStage) : 0;
  const inStage = now - stageSince;
  const quiet = now - lastHeard > QUIET_MS && (stage === "reading" || stage === "writing");
  const overdue = progress?.estimateMs != null && inStage > progress.estimateMs * 1.5;
  const parts = progress && progress.parts > 1 ? ` · part ${progress.part} of ${progress.parts}` : "";

  const detail = (s: Stage) => {
    if (!progress) return null;
    if (s === "speakers" || s === "loading") {
      const estimate = progress.estimateMs;
      return (
        <>
          <Bar fraction={estimate ? Math.min(0.95, inStage / estimate) : 0.3} estimated />
          <div className="np-note">
            {estimate ? (overdue ? "Taking longer than usual…" : `Usually about ${seconds(estimate)}`) : "Working…"}
          </div>
        </>
      );
    }
    if (s === "downloading" || s === "decoding" || s === "transcribing") {
      const f = progress.fraction;
      const words = s === "transcribing" && progress.words > 0 ? ` · ${progress.words.toLocaleString()} words` : "";
      return (
        <>
          <Bar fraction={f ?? 0.3} estimated={f === null} />
          <div className="np-note tabular">
            {f === null ? (s === "downloading" ? "Opening the page…" : "Working…") : `${Math.round(f * 100)}%${words}`}
          </div>
          {s === "transcribing" && progress.preview && <Preview text={progress.preview} />}
        </>
      );
    }
    if (s === "reading") {
      const f = progress.fraction ?? 0;
      return (
        <>
          <Bar fraction={f} estimated={false} />
          <div className="np-note tabular">
            {Math.round(f * 100)}%{parts}
            {quiet && " · taking longer than usual"}
          </div>
        </>
      );
    }
    if (!local) return <div className="np-note">This usually takes under a minute.</div>;
    return (
      <>
        <div className="np-note tabular">
          {stage === "combining" ? "Combining the parts · " : parts ? `${parts.slice(3)} · ` : ""}
          {progress.words} {progress.words === 1 ? "word" : "words"}
          {quiet && " · taking longer than usual"}
        </div>
        {progress.preview && <Preview text={progress.preview} />}
      </>
    );
  };

  return (
    <div className="np">
      <ol className="np-steps">
        {steps.map((s, i) => {
          const state = i < currentIndex ? "done" : i === currentIndex && progress ? "active" : "waiting";
          return (
            <li key={s.stage} className="np-step" data-state={state}>
              <span className="np-icon" aria-hidden>
                {state === "done" ? <Check size={13} strokeWidth={2.6} /> : state === "active" ? <span className="np-spin" /> : null}
              </span>
              <div className="np-body">
                <div className="np-label">{s.label}</div>
                <AnimatePresence initial={false}>
                  {state === "active" && (
                    <motion.div
                      key="detail"
                      className="np-detail"
                      initial={{ opacity: 0, height: 0 }}
                      animate={{ opacity: 1, height: "auto" }}
                      exit={{ opacity: 0, height: 0 }}
                      transition={{ type: "spring", stiffness: 380, damping: 36 }}
                    >
                      {detail(s.stage)}
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            </li>
          );
        })}
      </ol>
      <div className="np-total tabular">{clock(now - started.current)} so far</div>
    </div>
  );
}

/** The last few lines of the notes being written, scrolled to the newest. */
function Preview({ text }: { text: string }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [text]);
  return (
    <div className="np-preview" ref={box}>
      {text}
      <span className="np-caret" />
    </div>
  );
}
