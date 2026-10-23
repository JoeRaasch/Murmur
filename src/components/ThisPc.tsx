import { motion } from "motion/react";
import { Cpu, Gauge, Zap } from "lucide-react";
import type { ReactNode } from "react";
import type { HardwareInfo, Tier } from "../lib/api";

/** How much of the meter a tier fills, out of five. */
const TIER_LEVEL: Record<Tier, number> = { high: 5, mid: 4, "low-nvidia": 3, igpu: 3, cpu: 2, "very-low": 1 };

/** Plain words for each tier, shown beside the meter. */
export const TIER_NAME: Record<Tier, string> = {
  high: "Fast graphics card",
  mid: "Graphics card",
  "low-nvidia": "Compact graphics card",
  igpu: "Processor and graphics",
  cpu: "Processor",
  "very-low": "Light PC",
};

function TierMeter({ tier }: { tier: Tier }) {
  const level = TIER_LEVEL[tier];
  return (
    <span className="tier-meter" data-tier={tier} role="img" aria-label={`${level} of 5`}>
      {[1, 2, 3, 4, 5].map((i) => (
        <motion.span
          key={i}
          className="tier-bar"
          data-on={i <= level}
          style={{ height: 6 + i * 3 }}
          initial={{ scaleY: 0.2, opacity: 0 }}
          animate={{ scaleY: 1, opacity: 1 }}
          transition={{ type: "spring", stiffness: 520, damping: 30, delay: 0.12 + i * 0.05 }}
        />
      ))}
    </span>
  );
}

/**
 * What Murmur found on this PC and what it means, in plain words: the graphics card and memory, a meter, the
 * verdict and why. `children` go at the bottom (setup's language question, Settings' speed result).
 */
export function ThisPc({ info, compact, children }: { info: HardwareInfo; compact?: boolean; children?: ReactNode }) {
  const Icon = info.tier === "high" || info.tier === "mid" || info.tier === "low-nvidia" ? Zap : info.tier === "very-low" ? Gauge : Cpu;
  return (
    <div className="this-pc" data-compact={compact} data-tier={info.tier}>
      <div className="this-pc-head">
        <div className="this-pc-icon">
          <Icon size={18} />
        </div>
        <div className="row-main">
          <div className="this-pc-eyebrow">This PC</div>
          <div className="this-pc-summary">{info.summary}</div>
        </div>
        <div className="this-pc-tier">
          <TierMeter tier={info.tier} />
          <span>{TIER_NAME[info.tier]}</span>
        </div>
      </div>
      <div className="this-pc-verdict">{info.verdict}</div>
      <div className="row-hint">{info.reason}</div>
      {children}
    </div>
  );
}

/** The meter and the tier's name, for a Settings row. */
export function TierBadge({ tier }: { tier: Tier }) {
  return (
    <span className="this-pc-tier tier-badge">
      <TierMeter tier={tier} />
      <span>{TIER_NAME[tier]}</span>
    </span>
  );
}
