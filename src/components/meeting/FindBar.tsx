import { motion } from "motion/react";
import { ChevronDown, ChevronUp, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { MeetingLine } from "../../lib/api";
import { matchesAll, searchTerms } from "../../lib/library";
import { SearchField } from "../search";
import type { TranscriptFind } from "./Transcript";

/**
 * Find in one meeting's transcript. A line matches when it (or its translation) contains every
 * word, the same rule as the meetings search, so a result opened from there is always found here.
 */
export function useTranscriptFind(lines: MeetingLine[], initial?: { query: string; lineId?: number }) {
  const [open, setOpen] = useState(!!initial?.query);
  const [query, setQuery] = useState(initial?.query ?? "");
  const [activeId, setActiveId] = useState<number | null>(initial?.lineId ?? null);
  const [seq, setSeq] = useState(0);
  const terms = useMemo(() => searchTerms(query.trim()), [query]);
  const ids = useMemo(
    () => (terms.length ? lines.filter((l) => matchesAll(`${l.text}\n${l.translation ?? ""}`, terms)).map((l) => l.id) : []),
    [lines, terms],
  );

  // A new query starts at its first match; an edit that removes the current match moves on.
  // (Not before the transcript has loaded, or the line a search result points at would be lost.)
  const lastTerms = useRef(terms);
  useEffect(() => {
    const changed = lastTerms.current !== terms;
    lastTerms.current = terms;
    const lost = activeId === null ? ids.length > 0 : lines.length > 0 && !ids.includes(activeId);
    if (changed || lost) setActiveId(ids[0] ?? null);
  }, [ids, terms]);

  const index = activeId === null ? -1 : ids.indexOf(activeId);
  const step = (by: 1 | -1) => {
    if (!ids.length) return;
    const next = index < 0 ? (by > 0 ? 0 : ids.length - 1) : (index + by + ids.length) % ids.length;
    setActiveId(ids[next]);
    setSeq((n) => n + 1);
  };

  const find = useMemo<TranscriptFind | undefined>(
    () => (open && terms.length ? { terms, matches: new Set(ids), activeId, seq } : undefined),
    [open, terms, ids, activeId, seq],
  );

  return {
    open,
    setOpen,
    query,
    setQuery,
    count: ids.length,
    /** 1-based position of the current match, 0 when none. */
    position: index + 1,
    next: () => step(1),
    prev: () => step(-1),
    find,
  };
}

export type TranscriptFindState = ReturnType<typeof useTranscriptFind>;

/** The find box above the transcript: Enter for next, Shift+Enter for previous, Esc to close. */
export function FindBar({ state, focusKey }: { state: TranscriptFindState; focusKey: number }) {
  const input = useRef<HTMLInputElement>(null);
  // Ctrl+F while the bar is already open puts the cursor back in it.
  useEffect(() => {
    input.current?.focus({ preventScroll: true });
    input.current?.select();
  }, [focusKey]);

  const { query, count, position } = state;
  return (
    <motion.div
      className="find-bar"
      initial={{ opacity: 0, y: -4 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ type: "spring", stiffness: 520, damping: 38 }}
    >
      <SearchField
        value={query}
        onChange={state.setQuery}
        placeholder="Find in transcript"
        label="Find in transcript"
        inputRef={input}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return;
          if (e.key === "Enter") {
            e.preventDefault();
            if (e.shiftKey) state.prev();
            else state.next();
          }
          if (e.key === "Escape") {
            e.preventDefault();
            state.setOpen(false);
          }
        }}
      >
        {query.trim() && (
          <span className="find-count tabular" aria-live="polite">
            {count ? `${position || "–"} of ${count}` : "No matches"}
          </span>
        )}
      </SearchField>
      <button className="icon-btn" aria-label="Previous match" title="Previous (Shift+Enter)" onClick={state.prev} disabled={!count}>
        <ChevronUp size={16} />
      </button>
      <button className="icon-btn" aria-label="Next match" title="Next (Enter)" onClick={state.next} disabled={!count}>
        <ChevronDown size={16} />
      </button>
      <button className="icon-btn" aria-label="Close find" title="Close (Esc)" onClick={() => state.setOpen(false)}>
        <X size={15} />
      </button>
    </motion.div>
  );
}
