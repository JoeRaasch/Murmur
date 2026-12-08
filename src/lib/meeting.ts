import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, applyLineUpdate, events, type MeetingDraft, type MeetingLine, type MeetingStatus, type NotesProgress } from "./api";

const IDLE: MeetingStatus = { state: "idle", meetingId: null, startedAt: null, title: null, error: null, notes: "none", listeningTo: null };

/** Inserts a line in start-time order. The two streams finish lines independently, so they can arrive out of order. */
function insertLine(lines: MeetingLine[], line: MeetingLine) {
  if (lines.some((l) => l.id === line.id)) return lines.map((l) => (l.id === line.id ? line : l));
  let i = lines.length;
  while (i > 0 && lines[i - 1].startMs > line.startMs) i--;
  return [...lines.slice(0, i), line, ...lines.slice(i)];
}

/**
 * The meeting in progress, kept at the app level so the live transcript survives switching pages.
 * Levels are left out on purpose: they arrive ~15 times a second and the meters read them directly.
 */
export function useMeetingSession() {
  const [status, setStatus] = useState<MeetingStatus>(IDLE);
  const [lines, setLines] = useState<MeetingLine[]>([]);
  // The sentence someone on the computer-audio side is still speaking. Only "them" sends drafts for now.
  const [draft, setDraft] = useState<MeetingDraft | null>(null);
  // Names Murmur filled in by recognising a remembered voice.
  const [recognised, setRecognised] = useState<ReadonlySet<string>>(new Set());
  const currentId = useRef<number | null>(null);

  const adopt = useCallback((next: MeetingStatus) => {
    if (next.meetingId !== null && next.meetingId !== currentId.current) {
      currentId.current = next.meetingId;
      setLines([]);
      setDraft(null);
      setRecognised(new Set());
      // Picks up lines transcribed before this window was listening, e.g. after a reload.
      if (next.state !== "idle") {
        const id = next.meetingId;
        api
          .getMeeting(id)
          .then((d) => {
            if (currentId.current !== id) return;
            setLines((prev) => d.lines.reduce(insertLine, prev));
            setRecognised((prev) => new Set([...prev, ...d.recognised]));
          })
          .catch(() => {});
      }
    }
    if (next.state !== "recording") setDraft(null);
    setStatus(next);
  }, []);

  useEffect(() => {
    api.getMeetingStatus().then(adopt).catch(() => {});
    const unsubs = [
      events.meetingStatus(adopt),
      events.meetingLine((line) => {
        if (currentId.current === null) currentId.current = line.meetingId;
        if (line.meetingId !== currentId.current) return;
        setLines((prev) => insertLine(prev, line));
        // The finished line replaces the draft. A late line from an earlier sentence leaves it alone.
        if (line.source === "them") setDraft((d) => (d && line.endMs >= d.startMs ? null : d));
      }),
      events.meetingDraft((d) => {
        if (d.source !== "them") return;
        // An empty draft clears speech up to its startMs; a draft of a newer sentence stays.
        setDraft((current) => (d.text.trim() ? d : current && current.startMs >= d.startMs ? current : null));
      }),
      events.meetingLineUpdate((u) => setLines((prev) => prev.map((l) => applyLineUpdate(l, u)))),
      events.meetingRecognised((r) => {
        if (r.meetingId === currentId.current) setRecognised((prev) => new Set([...prev, r.name]));
      }),
    ];
    return () => unsubs.forEach((p) => p.then((off) => off()));
  }, [adopt]);

  // Kept here, always listening: the speaker step announces itself only once, when it starts.
  const notes = useNotesProgress(status.meetingId);

  return { status, lines, draft, recognised, setStatus: adopt, setLines, notes };
}

export type MeetingSession = ReturnType<typeof useMeetingSession>;

export interface NotesTracked {
  progress: NotesProgress | null;
  /** When the current stage began, and when anything last arrived. */
  stageSince: number;
  lastHeard: number;
}

/** Follows `notes-progress` for one meeting. A null id keeps what was last heard. */
export function useNotesProgress(meetingId: number | null) {
  const [tracked, setTracked] = useState<NotesTracked>(() => ({ progress: null, stageSince: Date.now(), lastHeard: Date.now() }));
  /** Forgets the last run, before notes are written again. */
  const reset = useCallback(() => setTracked({ progress: null, stageSince: Date.now(), lastHeard: Date.now() }), []);
  useEffect(() => {
    if (meetingId === null) return;
    setTracked((t) => (t.progress?.meetingId === meetingId ? t : { progress: null, stageSince: Date.now(), lastHeard: Date.now() }));
    const unsub = events.notesProgress((p) => {
      if (p.meetingId !== meetingId) return;
      const now = Date.now();
      setTracked((t) => ({
        progress: p,
        stageSince: t.progress?.stage === p.stage && t.progress.part === p.part ? t.stageSince : now,
        lastHeard: now,
      }));
    });
    return () => void unsub.then((off) => off());
  }, [meetingId]);
  return { ...tracked, reset };
}


type LinesUpdater = (update: (lines: MeetingLine[]) => MeetingLine[]) => void;

/** What the transcript lets the user change. */
export interface TranscriptActions {
  /** Renames a speaker on every line; a name already in use merges the two. */
  renameSpeaker: (from: string, to: string) => void;
  /** Credits just these lines to someone. */
  moveLines: (ids: number[], to: string) => void;
  editLine: (id: number, text: string) => void;
}

export interface UndoOffer {
  key: number;
  message: string;
  undo: () => void;
}

const UNDO_MS = 10_000;

/** A line's speaker before an edit, for undo. */
interface Before {
  speaker: string | null;
  manual: boolean;
}

/**
 * Transcript edits for one meeting: applied on screen at once, saved in the background (put back
 * if saving fails), and each one offers an undo for a few seconds.
 */
export function useTranscriptEdits(meetingId: number | null, lines: MeetingLine[], setLines: LinesUpdater) {
  const [offer, setOffer] = useState<UndoOffer | null>(null);
  const current = useRef(lines);
  current.current = lines;

  useEffect(() => {
    if (!offer) return;
    const t = window.setTimeout(() => setOffer(null), UNDO_MS);
    return () => window.clearTimeout(t);
  }, [offer]);

  const actions = useMemo<TranscriptActions | undefined>(() => {
    if (meetingId === null) return undefined;
    const id = meetingId;

    const propose = (message: string, undo: () => void) =>
      setOffer({
        key: Date.now(),
        message,
        undo: () => {
          setOffer(null);
          undo();
        },
      });

    const setSpeakers = (speakers: Map<number, string | null>, manual?: boolean) =>
      setLines((prev) =>
        prev.map((l) => (speakers.has(l.id) ? { ...l, speaker: speakers.get(l.id) ?? null, manual: manual ?? l.manual } : l)),
      );

    /**
     * Puts lines back to the speakers they had and whether those were chosen by hand, each group
     * in one call. A line that had no speaker can't be put back to none, so it keeps the new one.
     */
    const restore = (before: Map<number, Before>) => {
      const groups = new Map<string, { speaker: string; manual: boolean; ids: number[] }>();
      for (const [lineId, b] of before) {
        if (b.speaker === null) continue;
        const key = `${b.manual}\u0000${b.speaker}`;
        const group = groups.get(key) ?? { speaker: b.speaker, manual: b.manual, ids: [] };
        group.ids.push(lineId);
        groups.set(key, group);
      }
      setLines((prev) =>
        prev.map((l) => {
          const b = before.get(l.id);
          return b && b.speaker !== null ? { ...l, speaker: b.speaker, manual: b.manual } : l;
        }),
      );
      for (const g of groups.values()) api.setLineSpeaker(id, g.ids, g.speaker, g.manual).catch(() => {});
    };

    const speakersOf = (pick: (l: MeetingLine) => boolean) =>
      new Map(current.current.filter(pick).map((l) => [l.id, { speaker: l.speaker, manual: l.manual }] as const));
    const speakerOnly = (before: Map<number, Before>) => new Map([...before].map(([k, b]) => [k, b.speaker]));

    return {
      renameSpeaker(from, to) {
        const before = speakersOf((l) => l.speaker === from);
        const merging = current.current.some((l) => l.speaker === to);
        setSpeakers(new Map([...before.keys()].map((k) => [k, to])));
        api.renameSpeaker(id, from, to).catch(() => setSpeakers(speakerOnly(before)));
        propose(merging ? `${from} merged into ${to}` : `${from} renamed to ${to}`, () => {
          if (merging) return restore(before);
          setSpeakers(speakerOnly(before));
          api.renameSpeaker(id, to, from).catch(() => {});
        });
      },
      moveLines(ids, to) {
        const before = speakersOf((l) => ids.includes(l.id));
        setSpeakers(new Map(ids.map((k) => [k, to])), true);
        api.setLineSpeaker(id, ids, to).catch(() => restore(before));
        propose(`${ids.length === 1 ? "Line" : `${ids.length} lines`} moved to ${to}`, () => restore(before));
      },
      editLine(lineId, text) {
        const old = current.current.find((l) => l.id === lineId);
        if (!old || old.text === text) return;
        const put = (t: string, translation: string | null) =>
          setLines((prev) => prev.map((l) => (l.id === lineId ? { ...l, text: t, translation } : l)));
        put(text, null);
        api.editLine(id, lineId, text).catch(() => put(old.text, old.translation));
        propose("Line edited", () => {
          put(old.text, old.translation);
          api.editLine(id, lineId, old.text).catch(() => {});
        });
      },
    };
  }, [meetingId, setLines]);

  return { actions, offer, dismiss: () => setOffer(null) };
}

const pad = (n: number) => n.toString().padStart(2, "0");

/** 4:07, or 1:04:07 past the hour. */
export function clock(ms: number) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return h > 0 ? `${h}:${pad(m)}:${pad(s % 60)}` : `${pad(m)}:${pad(s % 60)}`;
}

/** 38 sec, 42 min, 1 hr 5 min. */
export function duration(ms: number) {
  const min = Math.round(ms / 60000);
  if (ms < 60000) return `${Math.max(0, Math.round(ms / 1000))} sec`;
  if (min < 60) return `${min} min`;
  const h = Math.floor(min / 60);
  return min % 60 ? `${h} hr ${min % 60} min` : `${h} hr`;
}

export function meetingDate(iso: string) {
  const d = new Date(iso);
  const today = new Date();
  const yesterday = new Date();
  yesterday.setDate(today.getDate() - 1);
  const time = d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  if (d.toDateString() === today.toDateString()) return `Today, ${time}`;
  if (d.toDateString() === yesterday.toDateString()) return `Yesterday, ${time}`;
  const sameYear = d.getFullYear() === today.getFullYear();
  const day = d.toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric", year: sameYear ? undefined : "numeric" });
  return `${day}, ${time}`;
}

export const LANGUAGE_NAMES: Record<string, string> = {
  auto: "Detected language",
  en: "English",
  ja: "Japanese",
  es: "Spanish",
  fr: "French",
  de: "German",
  zh: "Chinese",
  ko: "Korean",
  pt: "Portuguese",
  it: "Italian",
  nl: "Dutch",
};
