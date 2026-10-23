import { AnimatePresence, motion } from "motion/react";
import { Check, Download } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { library, type ExportFormat } from "../../lib/library";

const FORMATS: { format: ExportFormat; label: string; hint: string }[] = [
  { format: "markdown", label: "Markdown", hint: ".md · title, notes and transcript" },
  { format: "text", label: "Plain text", hint: ".txt · title, notes and transcript" },
  { format: "srt", label: "Subtitles (SRT)", hint: ".srt · transcript with timings" },
  { format: "vtt", label: "Subtitles (WebVTT)", hint: ".vtt · transcript with timings" },
];

const AUDIO: { format: ExportFormat; label: string; hint: string }[] = [
  { format: "audio-wav", label: "Recording (WAV)", hint: ".wav · both sides, full quality" },
  { format: "audio-mp3", label: "Recording (MP3)", hint: ".mp3 · about a quarter of the size" },
];

/** "Export" with a menu of formats; each asks where to save the file. The recording is
 * offered when the meeting has one. */
export function ExportMenu({
  meetingId,
  hasAudio,
  onError,
}: {
  meetingId: number;
  hasAudio: boolean;
  onError: (message: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => box.current && !box.current.contains(e.target as Node) && setOpen(false);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const save = (format: ExportFormat) => {
    setOpen(false);
    setSaving(true);
    library
      .exportMeeting(meetingId, format)
      .then((path) => {
        if (!path) return;
        setSaved(true);
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => setSaved(false), 1800);
      })
      .catch((e) => onError(String(e)))
      .finally(() => setSaving(false));
  };

  return (
    <span className="export-anchor" ref={box}>
      <button className="btn" aria-expanded={open} aria-haspopup="menu" onClick={() => setOpen((o) => !o)} disabled={saving}>
        {saved ? <Check size={15} color="var(--ok)" /> : <Download size={15} />} {saved ? "Saved" : saving ? "Saving…" : "Export"}
      </button>
      <AnimatePresence>
        {open && (
          <motion.div
            className="export-menu"
            role="menu"
            initial={{ opacity: 0, scale: 0.97 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: 0.98, transition: { duration: 0.1 } }}
            transition={{ type: "spring", stiffness: 560, damping: 38 }}
          >
            {FORMATS.map((f, i) => (
              <button key={f.format} className="export-item" role="menuitem" autoFocus={i === 0} onClick={() => save(f.format)}>
                <span className="export-item-label">{f.label}</span>
                <span className="export-item-hint">{f.hint}</span>
              </button>
            ))}
            {hasAudio && (
              <>
                <div className="export-divider" role="separator" />
                {AUDIO.map((f) => (
                  <button key={f.format} className="export-item" role="menuitem" onClick={() => save(f.format)}>
                    <span className="export-item-label">{f.label}</span>
                    <span className="export-item-hint">{f.hint}</span>
                  </button>
                ))}
              </>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </span>
  );
}
