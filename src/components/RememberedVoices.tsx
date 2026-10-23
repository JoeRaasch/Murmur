import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState } from "react";
import { api, events, type RememberedVoice } from "../lib/api";

const swap = {
  initial: { opacity: 0, scale: 0.96 },
  animate: { opacity: 1, scale: 1 },
  exit: { opacity: 0, scale: 0.96 },
  transition: { type: "spring", stiffness: 520, damping: 38 },
} as const;

function learnedFrom(v: RememberedVoice): string {
  const meetings = v.meetings === 1 ? "1 meeting" : `${v.meetings} meetings`;
  const speech = v.seconds < 60 ? `${v.seconds} s` : `${Math.round(v.seconds / 60)} min`;
  return `Learned from ${meetings} · ${speech} of speech`;
}

/** One remembered person: rename in place, or forget (asks first). */
function VoiceRow({ voice, onError }: { voice: RememberedVoice; onError: (message: string) => void }) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(voice.name);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);

  const rename = () => {
    const to = draft.trim();
    setEditing(false);
    if (!to || to === voice.name) return setDraft(voice.name);
    setBusy(true);
    api
      .renameVoice(voice.name, to)
      .catch((e) => {
        setDraft(voice.name);
        onError(String(e));
      })
      .finally(() => setBusy(false));
  };

  const forget = () => {
    setBusy(true);
    api
      .forgetVoice(voice.name)
      .catch((e) => onError(String(e)))
      .finally(() => {
        setBusy(false);
        setConfirming(false);
      });
  };

  return (
    <motion.div
      layout="position"
      className="row voice-row"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0, height: 0, transition: { duration: 0.2 } }}
      onKeyDown={(e) => {
        if (confirming && e.key === "Escape") setConfirming(false);
      }}
    >
      <div className="row-main">
        {editing ? (
          <input
            className="input voice-name-input"
            autoFocus
            spellCheck={false}
            value={draft}
            aria-label={`New name for ${voice.name}`}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={rename}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing) return;
              if (e.key === "Enter") rename();
              if (e.key === "Escape") {
                setDraft(voice.name);
                setEditing(false);
              }
            }}
          />
        ) : (
          <div className="row-label">{voice.name}</div>
        )}
        <div className="row-hint tabular">{learnedFrom(voice)}</div>
      </div>
      <AnimatePresence mode="popLayout" initial={false}>
        {confirming ? (
          <motion.div key="confirm" className="confirm" {...swap}>
            <span className="confirm-text">Forget {voice.name}'s voice?</span>
            <button className="btn" autoFocus onClick={() => setConfirming(false)} disabled={busy}>
              Cancel
            </button>
            <button className="btn btn-danger" onClick={forget} disabled={busy}>
              Forget
            </button>
          </motion.div>
        ) : (
          <motion.div key="actions" className="row-stack" {...swap}>
            <button className="btn" onClick={() => setEditing(true)} disabled={busy || editing}>
              Rename
            </button>
            <button className="btn" onClick={() => setConfirming(true)} disabled={busy}>
              Forget
            </button>
          </motion.div>
        )}
      </AnimatePresence>
    </motion.div>
  );
}

/** Everyone whose voice Murmur remembers, for Settings → Meetings. */
export function RememberedVoices() {
  const [voices, setVoices] = useState<RememberedVoice[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const load = () =>
      api
        .listVoices()
        .then(setVoices)
        .catch((e) => setError(String(e)));
    load();
    const unlisten = events.voicesChanged(load);
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  if (voices === null) return null;
  return (
    <>
      {voices.length === 0 && (
        <div className="row">
          <div className="row-main">
            <div className="row-hint">
              Nobody yet. Name a speaker in a meeting (click "Speaker 2" and type a name) and Murmur learns their voice.
            </div>
          </div>
        </div>
      )}
      <AnimatePresence initial={false}>
        {voices.map((v) => (
          <VoiceRow key={v.name} voice={v} onError={setError} />
        ))}
      </AnimatePresence>
      {error && (
        <div className="row">
          <div className="row-hint voice-error">{error}</div>
        </div>
      )}
    </>
  );
}
