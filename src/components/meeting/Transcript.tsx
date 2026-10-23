import { AnimatePresence, motion } from "motion/react";
import { AudioLines, CalendarDays, Check, Play, UserRound } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { MeetingDraft, MeetingLine } from "../../lib/api";
import { clock, type TranscriptActions, type UndoOffer } from "../../lib/meeting";
import { Segmented } from "../controls";
import { Highlight } from "../search";

const spring = { type: "spring", stiffness: 420, damping: 36 } as const;
const NO_NAMES: string[] = [];

/** A run of consecutive lines from one speaker, so the label is shown once per turn. */
interface Turn {
  key: number;
  source: MeetingLine["source"];
  speaker: string;
  lines: MeetingLine[];
}

const NONE: ReadonlySet<string> = new Set();

// A long silence starts a new turn even when the same person keeps talking.
const TURN_GAP_MS = 45_000;

const labelOf = (line: MeetingLine) => line.speaker ?? (line.source === "me" ? "You" : "Speaker");
const isAutoLabel = (speaker: string) => /^Speaker \d+$/.test(speaker);

function toTurns(lines: MeetingLine[]): Turn[] {
  const turns: Turn[] = [];
  for (const line of lines) {
    const speaker = labelOf(line);
    const last = turns.at(-1);
    const prev = last?.lines.at(-1);
    if (last && prev && last.speaker === speaker && last.source === line.source && line.startMs - prev.endMs < TURN_GAP_MS) {
      last.lines.push(line);
    } else {
      turns.push({ key: line.id, source: line.source, speaker, lines: [line] });
    }
  }
  return turns;
}

/** Everyone in the meeting, in order of first appearance, with their line counts. */
interface Person {
  name: string;
  lines: number;
  tone: number;
  me: boolean;
}

/** What the transcript shares with its speaker menus and lines. */
interface Ctx {
  actions?: TranscriptActions;
  people: Person[];
  /** Names from the meeting's calendar invitation, offered as quick choices. */
  invited: string[];
  /** Keeps the live view from scrolling away while something is being edited. */
  hold: (on: boolean) => void;
  find?: TranscriptFind;
  /** Plays the recording from this point (ms). */
  onPlay?: (ms: number) => void;
  /** Speaker names Murmur filled in by recognising a remembered voice. */
  recognised: ReadonlySet<string>;
}

/** Find in the transcript: the words to highlight, and the line that is the current match. */
export interface TranscriptFind {
  terms: string[];
  /** Matching lines. */
  matches: ReadonlySet<number>;
  activeId: number | null;
  /** Changes on every next/previous, so the same line scrolls into view again. */
  seq: number;
}

function useHold(ctx: Ctx, on: boolean) {
  const { hold } = ctx;
  useEffect(() => {
    if (!on) return;
    hold(true);
    return () => hold(false);
  }, [on, hold]);
}

/**
 * "Who's speaking?": move a part (or one line) to someone, or, with "All N lines", rename that
 * speaker everywhere; picking a name already in the meeting then merges the two.
 */
function SpeakerMenu({
  ctx,
  current,
  ids,
  single,
  onClose,
}: {
  ctx: Ctx;
  current: string;
  /** The lines this menu was opened for. */
  ids: number[];
  single: boolean;
  onClose: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [above, setAbove] = useState(false);
  const total = ctx.people.find((p) => p.name === current)?.lines ?? ids.length;
  // The mic is always you, so "You" is never renamed everywhere.
  const canRenameAll = current !== "You" && total > ids.length;
  // A name Murmur guessed from someone's voice is corrected everywhere, like "Speaker 2".
  const guessed = isAutoLabel(current) || ctx.recognised.has(current);
  const [scope, setScope] = useState<"part" | "all">(canRenameAll && !single && guessed ? "all" : "part");
  const [name, setName] = useState("");

  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    const r = box.current?.getBoundingClientRect();
    if (r && r.bottom > window.innerHeight - 12) setAbove(true);
    // Focus without scrolling the transcript to the box.
    input.current?.focus({ preventScroll: true });
  }, []);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) onClose();
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [onClose]);

  const choose = (raw: string) => {
    const typed = raw.trim();
    if (!typed || !ctx.actions) return;
    // Typing an existing name in another case still means that person.
    const to = ctx.people.find((p) => p.name.toLowerCase() === typed.toLowerCase())?.name ?? typed;
    onClose();
    if (to === current) return;
    // When these are all of this speaker's lines, naming them is naming the speaker, so lines
    // still to come from the same voice get the name too.
    const everything = scope === "all" || (!canRenameAll && current !== "You" && ids.length >= total);
    if (everything) ctx.actions.renameSpeaker(current, to);
    else ctx.actions.moveLines(ids, to);
  };

  const scopeLabel = single || ids.length === 1 ? "This line" : `These ${ids.length} lines`;
  // Invited people not yet in the transcript.
  const known = new Set(ctx.people.map((p) => p.name.toLowerCase()));
  const invited = ctx.invited.filter((n) => !known.has(n.toLowerCase()));

  return (
    <motion.div
      ref={box}
      className="speaker-menu"
      data-above={above || undefined}
      role="dialog"
      aria-label="Who's speaking?"
      initial={{ opacity: 0, scale: 0.97 }}
      animate={{ opacity: 1, scale: 1 }}
      exit={{ opacity: 0, scale: 0.98, transition: { duration: 0.1 } }}
      transition={{ type: "spring", stiffness: 560, damping: 38 }}
    >
      <div className="speaker-menu-title">Who's speaking?</div>
      {canRenameAll && (
        <div className="speaker-menu-scope">
          <Segmented<"part" | "all">
            value={scope}
            onChange={setScope}
            options={[
              { value: "part", label: scopeLabel },
              { value: "all", label: `All ${total} lines` },
            ]}
          />
        </div>
      )}
      <div className="speaker-menu-list" role="listbox">
        {ctx.people.map((p) => (
          <button
            key={p.name}
            className="speaker-menu-item"
            role="option"
            aria-selected={p.name === current}
            onClick={() => choose(p.name)}
          >
            <span className="speaker-dot" data-tone={p.me ? "me" : p.tone} />
            <span className="speaker-menu-name">{p.name}</span>
            {p.name === current ? (
              <Check size={14} className="speaker-menu-check" />
            ) : (
              <span className="speaker-menu-count tabular">{p.lines || ""}</span>
            )}
          </button>
        ))}
        {invited.length > 0 && (
          <>
            <div className="speaker-menu-group">Invited</div>
            {invited.map((n) => (
              <button key={`invited-${n}`} className="speaker-menu-item" role="option" aria-selected={false} onClick={() => choose(n)}>
                <CalendarDays size={12} className="speaker-menu-invited" />
                <span className="speaker-menu-name">{n}</span>
              </button>
            ))}
          </>
        )}
      </div>
      <form
        className="speaker-menu-new"
        onSubmit={(e) => {
          e.preventDefault();
          choose(name);
        }}
      >
        <input
          ref={input}
          value={name}
          placeholder={scope === "all" ? `Rename ${current}…` : "Someone else…"}
          aria-label="Name"
          onChange={(e) => setName(e.target.value)}
        />
      </form>
      <div className="speaker-menu-hint">
        {scope === "all"
          ? `Every line by ${current}, including new ones. Pick someone above to merge.`
          : ids.length === 1
            ? "Only this line changes."
            : "Only this part changes."}
      </div>
    </motion.div>
  );
}

/** A small mark on a name Murmur recognised by voice, so it's clear Murmur filled it in. */
function RecognisedMark() {
  return (
    <span className="speaker-recognised" aria-label="Recognised by voice">
      <AudioLines size={11} strokeWidth={2.4} />
    </span>
  );
}

function SpeakerLabel({ turn, tone, ctx }: { turn: Turn; tone: number; ctx: Ctx }) {
  const [open, setOpen] = useState(false);
  useHold(ctx, open);
  const recognised = turn.source === "them" && ctx.recognised.has(turn.speaker) && turn.lines.some((l) => !l.manual);

  if (!ctx.actions) {
    return (
      <span
        className="speaker"
        data-source={turn.source}
        data-tone={tone}
        title={recognised ? "Recognised by voice" : undefined}
      >
        {turn.speaker}
        {recognised && <RecognisedMark />}
      </span>
    );
  }

  return (
    <span className="speaker-anchor">
      <button
        className="speaker speaker-btn"
        data-source={turn.source}
        data-tone={tone}
        aria-expanded={open}
        title={recognised ? "Recognised by voice. Click to correct it" : "Change who said this"}
        onClick={() => setOpen((o) => !o)}
      >
        {turn.speaker}
        {recognised && <RecognisedMark />}
      </button>
      <AnimatePresence>
        {open && (
          <SpeakerMenu
            ctx={ctx}
            current={turn.speaker}
            ids={turn.lines.map((l) => l.id)}
            single={false}
            onClose={() => setOpen(false)}
          />
        )}
      </AnimatePresence>
    </span>
  );
}

function LineEditor({ text, onDone }: { text: string; onDone: (text: string | null) => void }) {
  const [value, setValue] = useState(text);
  const area = useRef<HTMLTextAreaElement>(null);
  const done = useRef(false);

  useLayoutEffect(() => {
    const el = area.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${el.scrollHeight}px`;
  }, [value]);
  useLayoutEffect(() => {
    const el = area.current;
    el?.focus();
    el?.setSelectionRange(el.value.length, el.value.length);
  }, []);

  const finish = (save: boolean) => {
    if (done.current) return;
    done.current = true;
    const next = value.replace(/\s+/g, " ").trim();
    onDone(save && next && next !== text ? next : null);
  };

  return (
    <textarea
      ref={area}
      className="tline-editor"
      value={value}
      rows={1}
      aria-label="Edit line"
      onChange={(e) => setValue(e.target.value)}
      onBlur={() => finish(true)}
      onKeyDown={(e) => {
        // Enter and Escape belong to the input method while it's converting (Japanese, Chinese).
        if (e.nativeEvent.isComposing) return;
        if (e.key === "Enter" && !e.shiftKey) {
          e.preventDefault();
          finish(true);
        }
        if (e.key === "Escape") {
          e.preventDefault();
          finish(false);
        }
      }}
    />
  );
}

function Line({ line, animate, ctx }: { line: MeetingLine; animate: boolean; ctx: Ctx }) {
  const [editing, setEditing] = useState(false);
  const [menu, setMenu] = useState(false);
  useHold(ctx, editing || menu);
  const editable = !!ctx.actions;
  const found = ctx.find?.matches.has(line.id) ? (ctx.find.activeId === line.id ? "active" : "match") : undefined;
  const terms = found ? ctx.find!.terms : null;

  return (
    <motion.div
      className="tline"
      data-line-id={line.id}
      data-found={found}
      data-editable={editable || undefined}
      data-active={editing || menu || undefined}
      initial={animate ? { opacity: 0, y: 6 } : false}
      animate={{ opacity: 1, y: 0 }}
      transition={spring}
    >
      {ctx.onPlay ? (
        <button
          className="tline-time tline-play tabular"
          title="Play from here"
          aria-label={`Play from ${clock(line.startMs)}`}
          onClick={() => ctx.onPlay?.(line.startMs)}
        >
          <Play size={10} className="tline-play-icon" aria-hidden />
          {clock(line.startMs)}
        </button>
      ) : (
        <span className="tline-time tabular">{clock(line.startMs)}</span>
      )}
      <div className="tline-body">
        {editing ? (
          <LineEditor
            text={line.text}
            onDone={(text) => {
              setEditing(false);
              if (text !== null) ctx.actions?.editLine(line.id, text);
            }}
          />
        ) : (
          <div
            className="tline-text"
            title={editable ? "Click to edit" : undefined}
            onClick={() => {
              // A drag to select text for copying isn't a request to edit.
              if (editable && !window.getSelection()?.toString()) setEditing(true);
            }}
          >
            {terms ? <Highlight text={line.text} terms={terms} /> : line.text}
          </div>
        )}
        <AnimatePresence initial={false}>
          {line.translation && !editing && (
            <motion.div
              key="translation"
              className="tline-translation"
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: "auto" }}
              exit={{ opacity: 0, height: 0 }}
              transition={{ type: "spring", stiffness: 380, damping: 36 }}
            >
              <div style={{ paddingTop: 3 }}>{terms ? <Highlight text={line.translation} terms={terms} /> : line.translation}</div>
            </motion.div>
          )}
        </AnimatePresence>
      </div>
      {editable && !editing && (
        <span className="speaker-anchor tline-who">
          <button
            className="icon-btn tline-who-btn"
            aria-label="Change who said this line"
            title="Change who said this line"
            onClick={() => setMenu((m) => !m)}
          >
            <UserRound size={14} />
          </button>
          <AnimatePresence>
            {menu && <SpeakerMenu ctx={ctx} current={labelOf(line)} ids={[line.id]} single onClose={() => setMenu(false)} />}
          </AnimatePresence>
        </span>
      )}
    </motion.div>
  );
}

/**
 * The sentence still being spoken. It updates in place as the draft grows, so it never re-enters;
 * when the finished line arrives it is simply replaced by it.
 */
function DraftLine({ draft, tone }: { draft: MeetingDraft; tone: number }) {
  return (
    <motion.div
      className="tline tline-draft"
      data-tone={tone}
      aria-busy="true"
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      transition={spring}
    >
      <span className="tline-time" aria-hidden>
        <span className="draft-dot" />
      </span>
      <div className="tline-body">
        <div className="tline-text">{draft.text}</div>
        <AnimatePresence initial={false}>
          {draft.translation && (
            <motion.div
              key="translation"
              className="tline-translation"
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: "auto" }}
              exit={{ opacity: 0, height: 0 }}
              transition={{ type: "spring", stiffness: 380, damping: 36 }}
            >
              <div style={{ paddingTop: 3 }}>{draft.translation}</div>
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </motion.div>
  );
}

/**
 * One chronological transcript for both streams. In live mode new turns and lines animate in;
 * a saved meeting renders without entrance motion so long transcripts open instantly. With
 * `actions`, lines can be edited and speakers changed.
 */
export function Transcript({
  lines,
  live = false,
  draft = null,
  actions,
  onHold,
  find,
  onPlay,
  invited = NO_NAMES,
  recognised = NONE,
}: {
  lines: MeetingLine[];
  live?: boolean;
  /** A provisional line for the sentence being spoken right now, shown at the end. */
  draft?: MeetingDraft | null;
  actions?: TranscriptActions;
  /** True while a line is being edited or a speaker menu is open. */
  onHold?: (held: boolean) => void;
  find?: TranscriptFind;
  /** Shows a play button on each line (saved meetings with a recording). */
  onPlay?: (ms: number) => void;
  /** Names from the meeting's calendar invitation, offered when naming a speaker. */
  invited?: string[];
  /** Speaker names Murmur filled in by recognising a remembered voice; they get a small mark. */
  recognised?: ReadonlySet<string> | string[];
}) {
  const turns = useMemo(() => toTurns(lines), [lines]);
  const recognisedSet = useMemo(() => (recognised instanceof Set ? recognised : new Set(recognised)), [recognised]);

  // Colors follow the order speakers first appear, so a rename keeps someone's color. Lines moved
  // by hand count last, so moving one line doesn't recolor everyone.
  const tones = useMemo(() => {
    const order = new Map<string, number>();
    const add = (speaker: string) => !order.has(speaker) && order.set(speaker, (order.size % 6) + 1);
    for (const t of turns) if (t.source === "them" && t.lines.some((l) => !l.manual)) add(t.speaker);
    for (const t of turns) if (t.source === "them") add(t.speaker);
    return order;
  }, [turns]);

  const people = useMemo(() => {
    const byName = new Map<string, Person>();
    for (const line of lines) {
      const name = labelOf(line);
      const p = byName.get(name) ?? { name, lines: 0, tone: tones.get(name) ?? 0, me: name === "You" };
      p.lines += 1;
      byName.set(name, p);
    }
    if (!byName.has("You")) byName.set("You", { name: "You", lines: 0, tone: 0, me: true });
    return [...byName.values()];
  }, [lines, tones]);

  // Stable across new lines, so an open editor doesn't release and re-take its hold.
  const holds = useRef(0);
  const onHoldRef = useRef(onHold);
  onHoldRef.current = onHold;
  const hold = useCallback((on: boolean) => {
    const before = holds.current;
    holds.current = Math.max(0, before + (on ? 1 : -1));
    if ((before === 0) !== (holds.current === 0)) onHoldRef.current?.(holds.current > 0);
  }, []);
  const ctx = useMemo<Ctx>(
    () => ({ actions, people, invited, hold, find, onPlay, recognised: recognisedSet }),
    [actions, people, invited, hold, find, onPlay, recognisedSet],
  );

  // Bring the current find match into view.
  const root = useRef<HTMLDivElement>(null);
  const activeId = find?.activeId ?? null;
  useEffect(() => {
    if (activeId === null) return;
    root.current?.querySelector(`[data-line-id="${activeId}"]`)?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [activeId, find?.seq]);

  // The draft is credited to whoever last spoke on the computer-audio side; the speaker pass only
  // runs on finished lines, so that is a guess shown softly. It joins their turn when it continues it.
  const last = turns.at(-1);
  const lastThem = turns.findLast((t) => t.source === "them");
  const draftSpeaker = lastThem?.lines[0].speaker != null ? lastThem.speaker : null;
  const draftTone = draftSpeaker ? (tones.get(draftSpeaker) ?? 0) : 0;
  const draftJoins =
    draft !== null &&
    last !== undefined &&
    last === lastThem &&
    draftSpeaker !== null &&
    draft.startMs - (last.lines.at(-1)?.endMs ?? 0) < TURN_GAP_MS;

  return (
    <div className="transcript" ref={root}>
      <AnimatePresence initial={false}>
        {turns.map((turn) => (
          <motion.section
            key={turn.key}
            className="turn"
            data-source={turn.source}
            initial={live ? { opacity: 0, y: 8 } : false}
            animate={{ opacity: 1, y: 0 }}
            transition={spring}
          >
            <div className="turn-head">
              <SpeakerLabel turn={turn} tone={tones.get(turn.speaker) ?? 0} ctx={ctx} />
            </div>
            <AnimatePresence initial={false}>
              {turn.lines.map((line, i) => (
                <Line key={line.id} line={line} animate={live && i > 0} ctx={ctx} />
              ))}
            </AnimatePresence>
            {draftJoins && draft && turn === last && <DraftLine key="draft" draft={draft} tone={draftTone} />}
          </motion.section>
        ))}
      </AnimatePresence>
      {draft && !draftJoins && (
        <motion.section
          key="draft"
          className="turn"
          data-source="them"
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          transition={spring}
        >
          <div className="turn-head">
            <span className="speaker speaker-draft" data-source="them" data-tone={draftTone}>
              {draftSpeaker ?? "…"}
            </span>
          </div>
          <DraftLine draft={draft} tone={draftTone} />
        </motion.section>
      )}
    </div>
  );
}

/** "Line moved to Guest · Undo", for a few seconds after each transcript edit. */
export function UndoBar({ offer, onDismiss }: { offer: UndoOffer | null; onDismiss: () => void }) {
  return (
    <AnimatePresence>
      {offer && (
        <motion.div
          key={offer.key}
          className="undo-bar"
          role="status"
          initial={{ opacity: 0, y: 12, x: "-50%", scale: 0.97 }}
          animate={{ opacity: 1, y: 0, x: "-50%", scale: 1 }}
          exit={{ opacity: 0, y: 8, x: "-50%", scale: 0.98 }}
          transition={{ type: "spring", stiffness: 520, damping: 34 }}
        >
          <span className="undo-text">{offer.message}</span>
          <button className="undo-btn" onClick={offer.undo}>
            Undo
          </button>
          <button className="undo-close" aria-label="Dismiss" onClick={onDismiss}>
            ×
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
