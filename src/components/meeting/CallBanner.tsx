import { AnimatePresence, motion } from "motion/react";
import { Mic } from "lucide-react";
import type { CallDetected } from "../../lib/api";

/** Floats over the top of the content area when another app starts using the microphone. */
export function CallBanner({
  call,
  starting,
  error,
  onTranscribe,
  onDismiss,
}: {
  call: CallDetected | null;
  starting: boolean;
  error: string | null;
  onTranscribe: () => void;
  onDismiss: () => void;
}) {
  return (
    <AnimatePresence>
      {call && (
        <motion.div
          key={call.pid}
          className="call-banner"
          role="alert"
          initial={{ opacity: 0, y: -14, x: "-50%", scale: 0.97 }}
          animate={{ opacity: 1, y: 0, x: "-50%", scale: 1 }}
          exit={{ opacity: 0, y: -10, x: "-50%", scale: 0.98, transition: { duration: 0.16 } }}
          transition={{ type: "spring", stiffness: 460, damping: 34 }}
        >
          <span className="call-icon">
            <Mic size={16} />
          </span>
          <div className="row-main">
            <div className="row-label truncate">{call.app} is using your microphone</div>
            <div className="row-hint truncate">{error ?? "Murmur can transcribe the call and write notes when it ends."}</div>
          </div>
          <button className="btn" onClick={onDismiss}>
            Not now
          </button>
          <button className="btn btn-primary" onClick={onTranscribe} disabled={starting}>
            {starting ? "Starting…" : "Transcribe this call"}
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
