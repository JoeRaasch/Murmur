import { AnimatePresence, motion } from "motion/react";
import { ArrowDown, Hourglass, MessageCircleQuestion, Square, Volume2 } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { LocalModelStatus, MeetingDraft, MeetingLine, MeetingStatus } from "../../lib/api";
import type { TranscriptActions, UndoOffer } from "../../lib/meeting";
import { Elapsed, LevelMeters } from "./parts";
import { RecapPanel } from "./RecapPanel";
import { Transcript, UndoBar } from "./Transcript";
import { useAttendees } from "../../lib/calendar";

/**
 * Keeps a scroll container pinned to the bottom while new content arrives, until the user
 * scrolls up. Scrolling back to the bottom pins it again. `hold` pauses following while the user
 * edits a line, so it doesn't scroll away under them.
 */
function useStickToBottom(lineCount: number) {
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const stuck = useRef(true);
  const held = useRef(false);
  const [pinned, setPinned] = useState(true);
  const [unseenFrom, setUnseenFrom] = useState(lineCount);

  const pin = (value: boolean) => {
    stuck.current = value;
    setPinned(value);
  };

  useEffect(() => {
    const el = scroller.current;
    const inner = content.current;
    if (!el || !inner) return;
    let lastTop = el.scrollTop;
    const onScroll = () => {
      const fromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
      // Only an upward scroll unpins, so content growing underneath never does.
      if (fromBottom < 24) pin(true);
      else if (el.scrollTop < lastTop - 2) pin(false);
      lastTop = el.scrollTop;
    };
    // Follows every size change, including translations that slide open after a line lands.
    const ro = new ResizeObserver(() => {
      if (stuck.current && !held.current) el.scrollTop = el.scrollHeight;
    });
    el.addEventListener("scroll", onScroll, { passive: true });
    ro.observe(inner);
    el.scrollTop = el.scrollHeight;
    return () => {
      el.removeEventListener("scroll", onScroll);
      ro.disconnect();
    };
  }, []);

  useLayoutEffect(() => {
    if (pinned) setUnseenFrom(lineCount);
  }, [pinned, lineCount]);

  const jump = () => {
    const el = scroller.current;
    if (!el) return;
    pin(true);
    const smooth = !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    el.scrollTo({ top: el.scrollHeight, behavior: smooth ? "smooth" : "auto" });
  };

  const hold = useCallback((on: boolean) => {
    held.current = on;
    const el = scroller.current;
    if (!on && stuck.current && el) el.scrollTop = el.scrollHeight;
  }, []);

  return { scroller, content, pinned, unseen: Math.max(0, lineCount - unseenFrom), jump, hold };
}

/** Shows the local translator only while it needs attention: loading, or failed. Ready says nothing. */
function TranslatorStatus({ status }: { status: LocalModelStatus | null }) {
  const shown = status && (status.state === "starting" || status.state === "error") ? status : null;
  return (
    <AnimatePresence initial={false}>
      {shown && (
        <motion.div
          key="translator"
          style={{ overflow: "hidden" }}
          initial={{ opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: "auto" }}
          exit={{ opacity: 0, height: 0 }}
          transition={{ type: "spring", stiffness: 420, damping: 40 }}
        >
          <div className="model-status" role="status">
            {shown.state === "starting" ? (
              <>
                <span className="dot" data-state="starting" /> Translator loading…
              </>
            ) : (
              <div className="inline-error">Translator couldn't load: {shown.message ?? "unknown error"}</div>
            )}
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/** What Them is listening to, or that Murmur is waiting for the app to play again. */
function ListeningChip({ listeningTo }: { listeningTo: MeetingStatus["listeningTo"] }) {
  if (!listeningTo) return null;
  const { name, waiting } = listeningTo;
  const Icon = waiting ? Hourglass : Volume2;
  return (
    <span className="chip listen-chip" data-waiting={waiting} role="status" title={waiting ? `Waiting for ${name}` : name}>
      <Icon size={14} />
      <span className="listen-chip-text">{waiting ? `Waiting for ${name}…` : name}</span>
    </span>
  );
}

export function LiveMeeting({
  status,
  lines,
  draft,
  translator,
  stopping,
  onStop,
  actions,
  undo,
  onDismissUndo,
  cloudName,
  recognised,
}: {
  status: MeetingStatus;
  lines: MeetingLine[];
  /** The sentence being spoken on the computer-audio side, shown provisionally at the end. */
  draft: MeetingDraft | null;
  /** The local translator's state when this meeting uses it, otherwise null. */
  translator: LocalModelStatus | null;
  stopping: boolean;
  onStop: () => void;
  actions?: TranscriptActions;
  undo: UndoOffer | null;
  onDismissUndo: () => void;
  /** "Claude", "ChatGPT" or "Gemini", for the recap. */
  cloudName: string;
  /** Speaker names filled in by recognising a remembered voice. */
  recognised?: ReadonlySet<string>;
}) {
  const [recapOpen, setRecapOpen] = useState(false);
  const { scroller, content, pinned, unseen, jump, hold } = useStickToBottom(lines.length);
  const invited = useAttendees(status.meetingId);

  return (
    <div className="live">
      <div className="live-top">
        <div className="eyebrow live-eyebrow">
          <span className="rec-dot" /> Recording
        </div>
        <h1 className="title">{status.title || "Meeting"}</h1>

        <div className="card live-bar">
          <div className="live-clock">
            <Elapsed since={status.startedAt} />
          </div>
          <LevelMeters />
          <ListeningChip listeningTo={status.listeningTo} />
          <span style={{ flex: 1 }} />
          <button className="btn" onClick={() => setRecapOpen(true)} disabled={lines.length === 0}>
            <MessageCircleQuestion size={16} /> What did I miss?
          </button>
          <button className="btn btn-stop" onClick={onStop} disabled={stopping}>
            <Square size={12} fill="currentColor" strokeWidth={0} /> {stopping ? "Stopping…" : "Stop"}
          </button>
        </div>
        <TranslatorStatus status={translator} />
        {status.error && <div className="inline-error" style={{ marginTop: 10 }}>{status.error}</div>}
      </div>

      <div className="live-scroll" ref={scroller}>
        <div ref={content}>
          {lines.length === 0 && !draft ? (
            <motion.div className="live-waiting" initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: 0.2 }}>
              <div className="empty-title">Listening</div>
              <div style={{ marginTop: 6 }}>Lines appear here a few seconds after someone finishes a sentence.</div>
            </motion.div>
          ) : (
            <Transcript lines={lines} draft={draft} live actions={actions} onHold={hold} invited={invited} recognised={recognised} />
          )}
        </div>
      </div>

      <AnimatePresence>
        {!pinned && (
          <motion.button
            className="jump-pill"
            onClick={jump}
            initial={{ opacity: 0, y: 10, x: "-50%", scale: 0.96 }}
            animate={{ opacity: 1, y: 0, x: "-50%", scale: 1 }}
            exit={{ opacity: 0, y: 8, x: "-50%", scale: 0.98 }}
            transition={{ type: "spring", stiffness: 520, damping: 34 }}
          >
            <ArrowDown size={14} /> Jump to latest
            {unseen > 0 && <span className="jump-count tabular">{unseen}</span>}
          </motion.button>
        )}
      </AnimatePresence>

      <UndoBar offer={undo} onDismiss={onDismissUndo} />
      <RecapPanel open={recapOpen} cloudName={cloudName} onClose={() => setRecapOpen(false)} />
    </div>
  );
}
