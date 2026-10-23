import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { api, type Hotkey } from "../lib/api";
import { HOTKEY_PRESETS, hotkeyLabels, sameHotkey, typesCharacter } from "../lib/hotkey";
import { Keys } from "./controls";

const swap = {
  initial: { opacity: 0, scale: 0.96 },
  animate: { opacity: 1, scale: 1 },
  exit: { opacity: 0, scale: 0.98, transition: { duration: 0.1 } },
  transition: { type: "spring", stiffness: 520, damping: 38 },
} as const;

/**
 * The dictation shortcut: its keycaps, "Change…" to record a new one from the keyboard,
 * and three quick picks. Saving is the caller's job, through `onChange`.
 */
export function HotkeyPicker({
  value,
  onChange,
  align = "end",
  presets = HOTKEY_PRESETS,
  allowOff = false,
}: {
  value: Hotkey;
  onChange: (keys: Hotkey) => void;
  align?: "start" | "end";
  presets?: { label: string; keys: Hotkey }[];
  /** Offers "Off", which sets an empty shortcut. */
  allowOff?: boolean;
}) {
  const [listening, setListening] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Bumped on Cancel, so a recording that resolves afterwards is ignored.
  const attempt = useRef(0);
  const recording = useRef(false);
  // Leaving the page mid-recording must release the keyboard hook too.
  useEffect(
    () => () => {
      attempt.current++;
      if (recording.current) api.cancelRecordHotkey().catch(() => {});
    },
    [],
  );

  const record = () => {
    const mine = ++attempt.current;
    recording.current = true;
    setListening(true);
    setError(null);
    api
      .recordHotkey()
      .then((keys) => {
        if (mine !== attempt.current) return;
        if (!keys.length) setError("No keys were picked up. Try again.");
        else onChange(keys);
      })
      .catch((e) => {
        if (mine !== attempt.current) return;
        const message = String(e);
        if (/cancel/i.test(message)) return;
        setError(/timed out/i.test(message) ? "No shortcut was pressed. Try again." : message);
      })
      .finally(() => {
        if (mine !== attempt.current) return;
        recording.current = false;
        setListening(false);
      });
  };

  const cancel = () => {
    attempt.current++;
    recording.current = false;
    setListening(false);
    // Release the keyboard hook so the next key press isn't swallowed.
    api.cancelRecordHotkey().catch(() => {});
  };

  const pick = (keys: Hotkey) => {
    cancel();
    setError(null);
    if (!sameHotkey(keys, value)) onChange(keys);
  };

  return (
    <div className="hotkey-picker" data-align={align}>
      <div className="hotkey-line">
        <div className="hotkey-well" data-listening={listening} aria-live="polite">
          <AnimatePresence mode="popLayout" initial={false}>
            {listening ? (
              <motion.span key="listening" className="hotkey-prompt" {...swap}>
                Press your new shortcut…
              </motion.span>
            ) : (
              <motion.span key={value.join("+")} style={{ display: "inline-flex" }} {...swap}>
                {value.length ? <Keys keys={hotkeyLabels(value)} /> : <span className="hotkey-prompt">Off</span>}
              </motion.span>
            )}
          </AnimatePresence>
        </div>
        {listening ? (
          <button className="link-btn" onClick={cancel}>
            Cancel
          </button>
        ) : (
          <button className="btn" onClick={record}>
            Change…
          </button>
        )}
      </div>
      <div className="hotkey-presets">
        {presets.map((p) => (
          <button key={p.label} className="link-btn" aria-pressed={sameHotkey(p.keys, value)} onClick={() => pick(p.keys)}>
            {p.label}
          </button>
        ))}
        {allowOff && (
          <button className="link-btn" aria-pressed={value.length === 0} onClick={() => pick([])}>
            Off
          </button>
        )}
      </div>
      <AnimatePresence initial={false}>
        {(error || (!listening && typesCharacter(value))) && (
          <motion.div
            key={error ? "error" : "warn"}
            className={error ? "hotkey-note hotkey-error" : "hotkey-note"}
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={{ type: "spring", stiffness: 420, damping: 40 }}
          >
            {error ?? "This key won't type while Murmur is running."}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
