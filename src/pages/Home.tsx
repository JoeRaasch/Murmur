import { AnimatePresence, motion } from "motion/react";
import { Check, Copy, Sparkles, Trash2 } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Keys, EngineChip } from "../components/controls";
import { Highlight, SearchField } from "../components/search";
import type { EngineStatus, Entry, Hotkey, PhaseName, Rule, Stats } from "../lib/api";
import { hotkeyLabels } from "../lib/hotkey";
import { library, useDebounced, type HistorySearch } from "../lib/library";
import { reveal } from "../lib/reveal";

/** Starts a Command Mode entry's rawText; the rest is the spoken instruction (command.rs). */
const COMMAND_PREFIX = "Command Mode: ";

function greeting() {
  const h = new Date().getHours();
  return h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
}

function dayLabel(d: Date) {
  const today = new Date();
  const yesterday = new Date();
  yesterday.setDate(today.getDate() - 1);
  if (d.toDateString() === today.toDateString()) return "Today";
  if (d.toDateString() === yesterday.toDateString()) return "Yesterday";
  return d.toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric" });
}

function formatNumber(n: number) {
  return n >= 10_000 ? `${(n / 1000).toFixed(1)}k` : n.toLocaleString();
}

/** Under an entry: turn the selected words into a replacement rule. */
function AlwaysWrite({ heard, onSave, onClose }: { heard: string; onSave: (rule: Rule) => void; onClose: () => void }) {
  const [write, setWrite] = useState(heard);
  const save = () => write.trim() && write.trim() !== heard && onSave({ heard, write: write.trim() });
  return (
    <motion.div
      className="always-write"
      initial={{ opacity: 0, height: 0 }}
      animate={{ opacity: 1, height: "auto" }}
      exit={{ opacity: 0, height: 0 }}
      transition={{ type: "spring", stiffness: 420, damping: 38 }}
    >
      <span className="row-hint">
        Always write <b>{heard}</b> as
      </span>
      <input
        className="input"
        autoFocus
        spellCheck={false}
        value={write}
        onChange={(e) => setWrite(e.target.value)}
        onFocus={(e) => e.target.select()}
        onKeyDown={(e) => {
          if (e.key === "Enter") save();
          if (e.key === "Escape") onClose();
        }}
      />
      <button className="btn" onClick={onClose}>
        Cancel
      </button>
      <button className="btn btn-primary" onClick={save} disabled={!write.trim() || write.trim() === heard}>
        Save
      </button>
    </motion.div>
  );
}

function EntryRow({
  entry,
  terms,
  onDelete,
  onAlwaysWrite,
}: {
  entry: Entry;
  /** Search words to highlight. */
  terms?: string[];
  onDelete: (id: number) => void;
  onAlwaysWrite: (rule: Rule) => void;
}) {
  const [copied, setCopied] = useState(false);
  // "Original" is the text before any model rewrote it (fixed rules still applied).
  const hasOriginal = entry.polished && entry.rawText.trim() !== "" && entry.rawText !== entry.text;
  // Command Mode keeps the spoken instruction, not the text it rewrote (command.rs, COMMAND_PREFIX).
  const isCommand = entry.rawText.startsWith(COMMAND_PREFIX);
  const [showOriginal, setShowOriginal] = useState(false);
  const shown = hasOriginal && showOriginal ? (isCommand ? entry.rawText.slice(COMMAND_PREFIX.length) : entry.rawText) : entry.text;
  const [selection, setSelection] = useState<string | null>(null);
  const [fixing, setFixing] = useState<string | null>(null);
  const time = new Date(entry.createdAt).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  const copy = async () => {
    await navigator.clipboard.writeText(shown);
    setCopied(true);
    setTimeout(() => setCopied(false), 1200);
  };
  // A few selected words can become an "always write it like this" rule.
  const noteSelection = () => {
    const picked = window.getSelection()?.toString().trim() ?? "";
    setSelection(picked && picked.length <= 60 && picked.split(/\s+/).length <= 4 && !picked.includes("\n") ? picked : null);
  };
  return (
    <motion.div
      layout
      className="entry"
      data-jump={`entry:${entry.id}`}
      initial={{ opacity: 0, y: -8, scale: 0.99 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={{ opacity: 0, height: 0, paddingTop: 0, paddingBottom: 0, transition: { duration: 0.2 } }}
      transition={{ type: "spring", stiffness: 420, damping: 36 }}
    >
      <div className="entry-time tabular">{time}</div>
      <div>
        <div className="entry-text" onMouseUp={noteSelection} onKeyUp={noteSelection}>
          {terms?.length ? <Highlight text={shown} terms={terms} /> : shown}
        </div>
        <div className="entry-meta">
          {entry.app && <span>{entry.app}</span>}
          <span className="tabular">{entry.words} words</span>
          <span className="tabular">{entry.latencyMs} ms</span>
          {entry.polished &&
            (hasOriginal ? (
              <button className="meta-toggle" aria-pressed={showOriginal} onClick={() => setShowOriginal(!showOriginal)}>
                <Sparkles size={12} />{" "}
                {isCommand
                  ? showOriginal
                    ? "Instruction · show result"
                    : "Command · show instruction"
                  : showOriginal
                    ? "Original · show polished"
                    : "Polished · show original"}
              </button>
            ) : (
              <span style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
                <Sparkles size={12} /> Polished
              </span>
            ))}
          <AnimatePresence>
            {selection && !fixing && (
              <motion.button
                className="meta-toggle"
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                // Keep the selection: act on mouse down, before the click clears it.
                onMouseDown={(e) => {
                  e.preventDefault();
                  setFixing(selection);
                }}
              >
                Always write as…
              </motion.button>
            )}
          </AnimatePresence>
        </div>
        <AnimatePresence initial={false}>
          {fixing && (
            <AlwaysWrite
              heard={fixing}
              onClose={() => setFixing(null)}
              onSave={(rule) => {
                onAlwaysWrite(rule);
                setFixing(null);
                setSelection(null);
              }}
            />
          )}
        </AnimatePresence>
      </div>
      <div className="entry-actions">
        <button className="icon-btn" onClick={copy} aria-label="Copy">
          <AnimatePresence mode="wait" initial={false}>
            <motion.span
              key={copied ? "ok" : "copy"}
              initial={{ scale: 0.6, opacity: 0 }}
              animate={{ scale: 1, opacity: 1 }}
              exit={{ scale: 0.6, opacity: 0 }}
              transition={{ duration: 0.12 }}
              style={{ display: "grid" }}
            >
              {copied ? <Check size={15} color="var(--ok)" /> : <Copy size={15} />}
            </motion.span>
          </AnimatePresence>
        </button>
        <button className="icon-btn" onClick={() => onDelete(entry.id)} aria-label="Delete">
          <Trash2 size={15} />
        </button>
      </div>
    </motion.div>
  );
}

export function Home({
  entries,
  stats,
  engine,
  hotkey,
  phase,
  onDelete,
  onAlwaysWrite,
  jump,
}: {
  entries: Entry[];
  stats: Stats | null;
  engine: EngineStatus;
  hotkey: Hotkey;
  phase: PhaseName;
  onDelete: (id: number) => void;
  /** Saves a replacement made from selected words in an entry. */
  onAlwaysWrite: (rule: Rule) => void;
  /** A dictation chosen in search: history is searched the same way and the entry lights up. */
  jump?: { query: string; entryId: number; seq: number } | null;
}) {
  // Searching covers all history, not just the entries loaded here.
  const [query, setQuery] = useState(jump?.query ?? "");
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!jump) return;
    setQuery(jump.query);
    const want = `entry:${jump.entryId}`;
    // The search results take a moment to arrive.
    return reveal(() => [...(root.current?.querySelectorAll<HTMLElement>("[data-jump]") ?? [])].find((el) => el.dataset.jump === want) ?? null, {
      waitMs: 3000,
    });
  }, [jump]);
  const settled = useDebounced(query.trim(), 160);
  const [found, setFound] = useState<HistorySearch | null>(null);
  const [searchError, setSearchError] = useState<string | null>(null);
  useEffect(() => {
    if (!settled) {
      setFound(null);
      setSearchError(null);
      return;
    }
    let current = true;
    library
      .searchHistory(settled)
      .then((r) => {
        if (!current) return;
        setFound(r);
        setSearchError(null);
      })
      .catch((e) => current && setSearchError(String(e)));
    return () => {
      current = false;
    };
    // New dictations (and deletions) show up in the results too.
  }, [settled, entries]);
  const searching = !!query.trim();
  // Until the first results arrive, the list stays as it was instead of flashing empty.
  const shown = searching && found ? found.entries : entries;

  const groups = useMemo(() => {
    const map = new Map<string, Entry[]>();
    for (const e of shown) {
      const label = dayLabel(new Date(e.createdAt));
      map.set(label, [...(map.get(label) ?? []), e]);
    }
    return [...map.entries()];
  }, [shown]);

  const listening = phase === "listening" || phase === "locked" || phase === "command";
  const tiles = [
    { label: "Words today", value: formatNumber(stats?.wordsToday ?? 0) },
    { label: "Total words", value: formatNumber(stats?.wordsTotal ?? 0) },
    { label: "Speaking pace", value: Math.round(stats?.avgWpm ?? 0).toString(), unit: "wpm" },
    { label: "Avg. turnaround", value: Math.round(stats?.avgLatencyMs ?? 0).toString(), unit: "ms" },
  ];

  return (
    <div className="page-inner" ref={root}>
      <div className="eyebrow">
        {new Date().toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric" })}
      </div>
      <h1 className="title">{greeting()}</h1>

      <div className="card hero">
        <div className="hero-glow" />
        <div className="hero-top">
          <div style={{ display: "flex", alignItems: "center", gap: 14 }}>
            <span className="hero-title">{listening ? "Listening…" : "Hold"}</span>
            <Keys keys={hotkeyLabels(hotkey)} active={listening} />
            {!listening && <span className="hero-title">and speak</span>}
          </div>
          <EngineChip status={engine} />
        </div>
        <div className="hero-hint">
          <span>
            <b>Tap</b> to go hands-free
          </span>
          <span>
            <b>Esc</b> to cancel
          </span>
          <span>Text appears wherever your cursor is</span>
        </div>
      </div>

      <div className="stats">
        {tiles.map((t) => (
          <div key={t.label} className="card stat">
            <div className="stat-label">{t.label}</div>
            <div className="stat-value tabular">
              {t.value}
              {t.unit && <span className="stat-unit">{t.unit}</span>}
            </div>
          </div>
        ))}
      </div>

      {entries.length > 0 && (
        <div className="history-search">
          <SearchField value={query} onChange={setQuery} placeholder="Search history" label="Search your dictation history" />
        </div>
      )}

      {entries.length === 0 ? (
        <div className="card empty">
          <div className="empty-title">Nothing dictated yet</div>
          <div style={{ marginTop: 6 }}>Click into any text field, hold the shortcut, and talk.</div>
        </div>
      ) : searchError ? (
        <div className="inline-error">{searchError}</div>
      ) : searching && found && settled === query.trim() && found.entries.length === 0 ? (
        <div className="card empty">
          <div className="empty-title">Nothing in your history mentions “{settled}”</div>
        </div>
      ) : (
        groups.map(([label, items]) => (
          <section key={label}>
            <div className="day-label">{label}</div>
            <AnimatePresence initial={false}>
              {items.map((e) => (
                <EntryRow key={e.id} entry={e} terms={searching ? found?.terms : undefined} onDelete={onDelete} onAlwaysWrite={onAlwaysWrite} />
              ))}
            </AnimatePresence>
          </section>
        ))
      )}
    </div>
  );
}
