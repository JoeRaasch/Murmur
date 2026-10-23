import { motion } from "motion/react";
import { useId, type ReactNode } from "react";
import type { EngineStatus, LocalModelStatus } from "../lib/api";

const spring = { type: "spring", stiffness: 520, damping: 38 } as const;

/** Murmur's mark: five bars of a waveform on a dark tile. */
export function Mark({ size = 26 }: { size?: number }) {
  const id = useId();
  const glyph = Math.round(size * 0.54);
  return (
    <span className="brand-mark" style={{ width: size, height: size, borderRadius: size * 0.31 }}>
      <svg width={glyph} height={glyph} viewBox="0 0 24 24" fill="none" aria-hidden>
        <defs>
          <linearGradient id={id} x1="0" x2="1">
            <stop offset="0" stopColor="#8B7CFF" />
            <stop offset="1" stopColor="#4F8BFF" />
          </linearGradient>
        </defs>
        {[
          [3, 10, 4],
          [7.5, 7, 10],
          [12, 3, 18],
          [16.5, 7.5, 9],
          [21, 10, 4],
        ].map(([x, y, h]) => (
          <rect key={x} x={x - 1.25} y={y} width="2.5" height={h} rx="1.25" fill={`url(#${id})`} />
        ))}
      </svg>
    </span>
  );
}

export function Toggle({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <button className="toggle" role="switch" aria-checked={checked} aria-label={label} onClick={() => onChange(!checked)}>
      <motion.span className="toggle-knob" animate={{ x: checked ? 16 : 0 }} transition={spring} />
    </button>
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
}: {
  value: T;
  options: { value: T; label: string; icon?: ReactNode }[];
  onChange: (v: T) => void;
}) {
  const id = useId();
  return (
    <div className="segmented" role="group">
      {options.map((o) => (
        <button key={o.value} className="segment" aria-pressed={o.value === value} onClick={() => onChange(o.value)}>
          {o.value === value && <motion.span layoutId={`seg-${id}`} className="segment-pill" transition={spring} />}
          {o.icon}
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Keys({ keys, active = false }: { keys: string[]; active?: boolean }) {
  return (
    <span className="keys">
      {keys.map((k, i) => (
        <span key={`${i}-${k}`} className="keys" style={{ gap: 6 }}>
          {i > 0 && <span className="keys-plus">+</span>}
          <motion.span
            className="keycap"
            animate={
              active
                ? { y: 2, boxShadow: "inset 0 0 0 1px var(--accent), 0 0px 0 var(--stroke-strong)", color: "var(--accent)" }
                : { y: 0, boxShadow: "inset 0 0 0 1px var(--stroke-strong), 0 2px 0 var(--stroke-strong)", color: "var(--text)" }
            }
            transition={{ duration: 0.12 }}
          >
            {k}
          </motion.span>
        </span>
      ))}
    </span>
  );
}

export function EngineChip({ status }: { status: EngineStatus }) {
  const label =
    status.state === "ready"
      ? "Ready · on-device"
      : status.state === "starting"
        ? "Loading speech model"
        : status.state === "asleep"
          ? "Unloaded · loads when needed"
          : "Engine offline";
  return (
    <span className="chip" title={status.message ?? undefined}>
      <span className="dot" data-state={status.state} />
      {label}
    </span>
  );
}

/** A local llama.cpp model's state, in the same chip as the speech engine's. */
export function ModelChip({ status, installed = true }: { status: LocalModelStatus; installed?: boolean }) {
  const label = !installed
    ? "Not downloaded"
    : status.state === "ready"
      ? "Loaded"
      : status.state === "starting"
        ? "Loading"
        : status.state === "error"
          ? (status.message ?? "Couldn't load")
          : "Loads when needed";
  return (
    <span className="chip model-chip" title={status.message ?? undefined}>
      <span className="dot" data-state={status.state} />
      <span className="truncate">{label}</span>
    </span>
  );
}
