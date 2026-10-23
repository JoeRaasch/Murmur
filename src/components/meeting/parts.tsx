import { useEffect, useRef, useState, type RefObject } from "react";
import { events } from "../../lib/api";
import { clock } from "../../lib/meeting";

/** Maps RMS to a meter position on a -54..0 dB scale, which tracks how loud speech sounds. */
function toMeter(rms: number) {
  if (rms <= 0) return 0;
  const db = 20 * Math.log10(rms);
  return Math.min(1, Math.max(0, (db + 54) / 54));
}

/**
 * "You" and "Them" level meters. The levels arrive ~15 times a second, so they are written
 * straight to a CSS variable instead of going through React state.
 */
export function LevelMeters() {
  const me = useRef<HTMLSpanElement>(null);
  const them = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const shown = { me: 0, them: 0 };
    const unsub = events.meetingLevels((levels) => {
      for (const key of ["me", "them"] as const) {
        const target = toMeter(levels[key]);
        // Rise fast, fall gently, like a VU meter.
        shown[key] = target > shown[key] ? target : shown[key] * 0.72 + target * 0.28;
        (key === "me" ? me : them).current?.style.setProperty("--level", shown[key].toFixed(3));
      }
    });
    return () => void unsub.then((off) => off());
  }, []);

  return (
    <div className="meters">
      <Meter label="You" source="me" fill={me} />
      <Meter label="Them" source="them" fill={them} />
    </div>
  );
}

function Meter({ label, source, fill }: { label: string; source: string; fill: RefObject<HTMLSpanElement | null> }) {
  return (
    <div className="meter" data-source={source}>
      <span className="meter-label">{label}</span>
      <span className="meter-track">
        <span className="meter-fill" ref={fill} />
      </span>
    </div>
  );
}

/** Time since the meeting started, ticking once a second. */
export function Elapsed({ since }: { since: string | null }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, []);
  const start = since ? new Date(since).getTime() : now;
  return <span className="tabular">{clock(now - start)}</span>;
}

/** Placeholder lines while Claude is writing. */
export function Shimmer({ lines = 5 }: { lines?: number }) {
  const widths = [92, 78, 86, 64, 88, 71, 58, 82];
  return (
    <div className="shimmer" aria-label="Loading" role="status">
      {Array.from({ length: lines }, (_, i) => (
        <span key={i} className="shimmer-line" style={{ width: `${widths[i % widths.length]}%`, animationDelay: `${i * 80}ms` }} />
      ))}
    </div>
  );
}

/** Flips to a check for a moment after something is copied. */
export function useCopied(): [boolean, (text: string) => Promise<void>] {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const copy = async (text: string) => {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setCopied(false), 1400);
  };
  return [copied, copy];
}
