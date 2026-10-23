import { AnimatePresence, motion } from "motion/react";
import { Sparkles } from "lucide-react";
import type { Rule } from "../lib/api";

/** Floats at the bottom of the window when Murmur noticed a correction to something it typed. */
export function CorrectionBanner({ rule, more, onAnswer }: { rule: Rule | null; more: number; onAnswer: (rule: Rule, add: boolean) => void }) {
  return (
    <AnimatePresence>
      {rule && (
        <motion.div
          key={`${rule.heard}→${rule.write}`}
          className="call-banner bottom"
          role="status"
          initial={{ opacity: 0, y: 14, x: "-50%", scale: 0.97 }}
          animate={{ opacity: 1, y: 0, x: "-50%", scale: 1 }}
          exit={{ opacity: 0, y: 10, x: "-50%", scale: 0.98, transition: { duration: 0.16 } }}
          transition={{ type: "spring", stiffness: 460, damping: 34 }}
        >
          <span className="call-icon">
            <Sparkles size={16} />
          </span>
          <div className="row-main">
            <div className="row-label truncate">
              Always write <strong>{rule.write}</strong> instead of <strong>{rule.heard}</strong>?
            </div>
            <div className="row-hint truncate">
              You corrected this after Murmur typed it.{more > 0 && ` ${more} more in Dictionary.`}
            </div>
          </div>
          <button className="btn" onClick={() => onAnswer(rule, false)}>
            No thanks
          </button>
          <button className="btn btn-primary" onClick={() => onAnswer(rule, true)}>
            Add
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
