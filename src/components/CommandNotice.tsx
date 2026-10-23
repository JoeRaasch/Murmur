import { AnimatePresence, motion } from "motion/react";
import { WandSparkles } from "lucide-react";

/** Floats at the bottom of the window when Command Mode couldn't run and the user can fix it in Settings. */
export function CommandNotice({
  message,
  onOpenSettings,
  onDismiss,
}: {
  message: string | null;
  onOpenSettings: () => void;
  onDismiss: () => void;
}) {
  return (
    <AnimatePresence>
      {message && (
        <motion.div
          key={message}
          className="call-banner bottom"
          role="status"
          initial={{ opacity: 0, y: 14, x: "-50%", scale: 0.97 }}
          animate={{ opacity: 1, y: 0, x: "-50%", scale: 1 }}
          exit={{ opacity: 0, y: 10, x: "-50%", scale: 0.98, transition: { duration: 0.16 } }}
          transition={{ type: "spring", stiffness: 460, damping: 34 }}
        >
          <span className="call-icon">
            <WandSparkles size={16} />
          </span>
          <div className="row-main">
            <div className="row-label truncate">Command Mode didn't run</div>
            <div className="row-hint truncate" title={message}>
              {message}. Nothing was sent anywhere.
            </div>
          </div>
          <button className="btn" onClick={onDismiss}>
            Dismiss
          </button>
          <button className="btn btn-primary" onClick={onOpenSettings}>
            Open Settings
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
