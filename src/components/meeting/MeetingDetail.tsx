import { AnimatePresence, motion } from "motion/react";
import { Check, ChevronLeft, Copy, Link2, NotebookText, RotateCw, Search, Trash2 } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Segmented } from "../controls";
import { api, applyLineUpdate, events, LOCAL_NOTES_MISSING, type MeetingDetail as Detail, type MeetingLine, type ModelEngine } from "../../lib/api";
import { duration, LANGUAGE_NAMES, meetingDate, useNotesProgress, useTranscriptEdits } from "../../lib/meeting";
import { library, type MeetingAudio, type MeetingFocus } from "../../lib/library";
import { Markdown } from "../../lib/markdown";
import { AudioPlayer } from "./AudioPlayer";
import { ExportMenu } from "./ExportMenu";
import { FindBar, useTranscriptFind } from "./FindBar";
import { useCopied } from "./parts";
import { siteOf } from "../../lib/mediaImport";
import { NotesProgressView } from "./NotesProgress";
import { Transcript, UndoBar } from "./Transcript";
import { useAttendees } from "../../lib/calendar";

type Tab = "notes" | "transcript";

const NO_LINES: MeetingLine[] = [];

const fade = {
  initial: { opacity: 0, y: 6 },
  animate: { opacity: 1, y: 0 },
  exit: { opacity: 0, transition: { duration: 0.1 } },
  transition: { type: "spring", stiffness: 420, damping: 38 },
} as const;

/** The meeting title as a heading you can click into. Saves on Enter or blur; Esc puts it back. */
function TitleField({ value, onCommit }: { value: string; onCommit: (title: string) => void }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    const next = draft.trim();
    if (next && next !== value) onCommit(next);
    else setDraft(value);
  };
  return (
    <input
      className="title title-input"
      value={draft}
      aria-label="Meeting title"
      spellCheck={false}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
        if (e.key === "Escape") {
          setDraft(value);
          requestAnimationFrame(() => (e.target as HTMLInputElement).blur());
        }
      }}
    />
  );
}

export function MeetingDetail({
  id,
  focus,
  notesPending,
  notesEngine,
  cloudName,
  onBack,
  onDeleted,
  initialError = null,
}: {
  id: number;
  /** Opened from a search result: show that line (or the notes) with the search words highlighted. */
  focus?: MeetingFocus;
  /** True right after the meeting ends, while the notes are still being written. */
  notesPending: boolean;
  notesEngine: ModelEngine;
  /** "Claude", "ChatGPT" or "Gemini", when notes are written in the cloud. */
  cloudName: string;
  onBack: () => void;
  onDeleted: () => void;
  /** A problem from how the meeting was made, e.g. notes that couldn't be written for a transcribed file. */
  initialError?: string | null;
}) {
  const [detail, setDetail] = useState<Detail | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab | null>(focus ? (focus.tab ?? (focus.lineId !== undefined ? "transcript" : null)) : null);
  const [regenerating, setRegenerating] = useState(false);
  const [actionError, setActionError] = useState<string | null>(initialError);
  const [confirmDelete, setConfirmDelete] = useState(false);
  // An edit makes notes written earlier out of date.
  const setLines = useCallback(
    (update: (lines: MeetingLine[]) => MeetingLine[]) =>
      setDetail((d) => d && { ...d, lines: update(d.lines), meeting: { ...d.meeting, notesStale: d.meeting.hasNotes } }),
    [],
  );
  const edits = useTranscriptEdits(id, detail?.lines ?? NO_LINES, setLines);
  const notesProgress = useNotesProgress(id);
  const invited = useAttendees(id);
  const [copied, copy] = useCopied();
  const top = useRef<HTMLDivElement>(null);
  // A search result lands in the transcript with find open; from the notes it only opens them.
  const find = useTranscriptFind(detail?.lines ?? NO_LINES, focus?.tab === "notes" ? undefined : focus);
  const [findFocus, setFindFocus] = useState(0);
  const [audioInfo, setAudioInfo] = useState<MeetingAudio | null>(null);
  const audio = useRef<HTMLAudioElement>(null);
  const playFrom = useCallback((ms: number) => {
    const a = audio.current;
    if (!a) return;
    a.currentTime = ms / 1000;
    void a.play().catch(() => {});
  }, []);

  // No player when the recording is gone (or the meeting is still being recorded).
  useEffect(() => {
    setAudioInfo(null);
    library
      .meetingAudio(id)
      .then(setAudioInfo)
      .catch(() => setAudioInfo(null));
  }, [id]);

  // Ctrl+F finds in the transcript.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.key.toLowerCase() !== "f") return;
      e.preventDefault();
      setTab("transcript");
      find.setOpen(true);
      setFindFocus((n) => n + 1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [find.setOpen]);

  useEffect(() => {
    top.current?.closest(".page")?.scrollTo({ top: 0 });
    api
      .getMeeting(id)
      .then(setDetail)
      .catch((e) => setLoadError(String(e)));
    const unsubs = [
      events.meetingLineUpdate((u) =>
        setDetail((d) => d && { ...d, lines: d.lines.map((l) => applyLineUpdate(l, u)) }),
      ),
      events.meetingRecognised((r) => {
        if (r.meetingId !== id) return;
        setDetail((d) => d && { ...d, recognised: [...d.recognised.filter((n) => n !== r.name), r.name] });
      }),
      events.meetingNotes((n) => {
        if (n.meetingId !== id) return;
        setDetail((d) => d && { ...d, notes: n.notes, meeting: { ...d.meeting, hasNotes: true } });
      }),
    ];
    return () => unsubs.forEach((p) => p.then((off) => off()));
  }, [id]);

  if (loadError) {
    return (
      <div className="page-inner" ref={top}>
        <BackButton onClick={onBack} />
        <div className="card empty">
          <div className="empty-title">This meeting couldn't be opened</div>
          <div style={{ marginTop: 6 }}>{loadError}</div>
        </div>
      </div>
    );
  }

  if (!detail) return <div className="page-inner" ref={top} />;

  const { meeting, lines, notes } = detail;
  const writing = regenerating || (notesPending && !notes);
  const shownTab: Tab = tab ?? (notes || writing ? "notes" : "transcript");

  const rename = (title: string) => {
    setDetail({ ...detail, meeting: { ...meeting, title } });
    api.renameMeeting(id, title).catch(() => setDetail((d) => d && { ...d, meeting: { ...d.meeting, title: meeting.title } }));
  };

  const regenerate = (cloudThisOnce = false) => {
    setRegenerating(true);
    setActionError(null);
    setTab("notes");
    notesProgress.reset();
    api
      .regenerateNotes(id, cloudThisOnce)
      // Re-read the meeting: edits made while the notes were written leave them out of date.
      .then((text) => api.getMeeting(id).then((fresh) => setDetail((d) => d && { ...d, notes: text, meeting: fresh.meeting })))
      .catch((e) => setActionError(String(e)))
      .finally(() => setRegenerating(false));
  };

  const remove = () => {
    api.deleteMeeting(id).then(onDeleted).catch((e) => {
      setConfirmDelete(false);
      setActionError(String(e));
    });
  };

  const language = LANGUAGE_NAMES[meeting.language] ?? meeting.language;

  return (
    <div className="page-inner" ref={top}>
      <BackButton onClick={onBack} />
      <TitleField value={meeting.title || "Untitled meeting"} onCommit={rename} />
      <div className="meeting-meta detail-meta tabular">
        <span>{meetingDate(meeting.startedAt)}</span>
        <span>{duration(meeting.durationMs)}</span>
        <span>
          {lines.length} {lines.length === 1 ? "line" : "lines"}
        </span>
        <span>
          {language}
          {meeting.translate && " → English"}
        </span>
      </div>
      {detail.sourceUrl && <SourceLink url={detail.sourceUrl} />}

      <div className="detail-toolbar">
        <Segmented<Tab>
          value={shownTab}
          onChange={setTab}
          options={[
            { value: "notes", label: "Notes" },
            { value: "transcript", label: "Transcript" },
          ]}
        />
        <span style={{ flex: 1 }} />
        <AnimatePresence mode="popLayout" initial={false}>
          {confirmDelete ? (
            <motion.div key="confirm" className="confirm" {...fade}>
              <span className="confirm-text">Delete this meeting and its audio?</span>
              <button className="btn" onClick={() => setConfirmDelete(false)}>
                Cancel
              </button>
              <button className="btn btn-danger" onClick={remove}>
                Delete
              </button>
            </motion.div>
          ) : (
            <motion.div key="actions" className="detail-actions" {...fade}>
              {shownTab === "transcript" && lines.length > 0 && (
                <button
                  className="icon-btn"
                  aria-label="Find in transcript"
                  title="Find in transcript (Ctrl+F)"
                  onClick={() => {
                    find.setOpen(true);
                    setFindFocus((n) => n + 1);
                  }}
                >
                  <Search size={15} />
                </button>
              )}
              {shownTab === "transcript" ? (
                <button
                  className="btn"
                  onClick={() => library.meetingAsText(id, "transcript").then(copy).catch((e) => setActionError(String(e)))}
                  disabled={!lines.length}
                >
                  {copied ? <Check size={15} color="var(--ok)" /> : <Copy size={15} />} {copied ? "Copied" : "Copy transcript"}
                </button>
              ) : (
                <button className="btn" onClick={() => notes && copy(notes)} disabled={!notes || writing}>
                  {copied ? <Check size={15} color="var(--ok)" /> : <Copy size={15} />} {copied ? "Copied" : "Copy notes"}
                </button>
              )}
              <ExportMenu meetingId={id} hasAudio={audioInfo !== null} onError={setActionError} />
              <button className="btn" onClick={() => regenerate()} disabled={writing || lines.length === 0}>
                <RotateCw size={15} /> {notes ? "Regenerate notes" : "Write notes"}
              </button>
              <button className="icon-btn" aria-label="Delete meeting" title="Delete meeting" onClick={() => setConfirmDelete(true)}>
                <Trash2 size={15} />
              </button>
            </motion.div>
          )}
        </AnimatePresence>
      </div>

      {actionError && (
        <div className="inline-error" style={{ marginTop: 14 }}>
          {actionError}
          {/* Local notes couldn't run: the user decides whether this meeting may go to the cloud. */}
          {actionError.includes(LOCAL_NOTES_MISSING) && (
            <div className="consent-actions">
              <button className="btn" onClick={() => regenerate(true)}>
                Use {cloudName} this time
              </button>
            </div>
          )}
        </div>
      )}

      <AnimatePresence mode="wait" initial={false}>
        <motion.div key={shownTab + (writing ? "-writing" : "")} {...fade}>
          {shownTab === "notes" ? (
            writing ? (
              <div className="card notes-card">
                <NotesProgressView tracked={notesProgress} local={notesEngine === "local"} cloudName={cloudName} withSpeakers={false} />
              </div>
            ) : notes ? (
              <>
                {meeting.notesStale && (
                  <div className="stale-notes" role="status">
                    <span>The transcript changed after these notes were written.</span>
                    <button className="btn" onClick={() => regenerate()}>
                      <RotateCw size={14} /> Regenerate
                    </button>
                  </div>
                )}
                <div className="card notes-card">
                  <Markdown source={notes} />
                </div>
              </>
            ) : (
              <div className="card empty">
                <div className="empty-title">No notes yet</div>
                <div style={{ marginTop: 6 }}>
                  {lines.length ? notesEngine === "local"
                      ? "Write topics, decisions and next steps from the transcript, on this PC."
                      : `Ask ${cloudName} to write topics, decisions and next steps from the transcript.` : "Nothing was transcribed in this meeting."}
                </div>
                {lines.length > 0 && (
                  <button className="btn btn-primary" style={{ marginTop: 18 }} onClick={() => regenerate()}>
                    <NotebookText size={15} /> Write notes
                  </button>
                )}
              </div>
            )
          ) : lines.length ? (
            <>
              <AnimatePresence initial={false}>{find.open && <FindBar key="find" state={find} focusKey={findFocus} />}</AnimatePresence>
              <div className="card transcript-card">
                <Transcript
                  lines={lines}
                  actions={edits.actions}
                  find={find.find}
                  onPlay={audioInfo ? playFrom : undefined}
                  invited={invited}
                  recognised={detail.recognised}
                />
              </div>
            </>
          ) : (
            <div className="card empty">
              <div className="empty-title">No transcript</div>
              <div style={{ marginTop: 6 }}>Nothing was picked up from the mic or the computer's audio.</div>
            </div>
          )}
        </motion.div>
      </AnimatePresence>
      {audioInfo && <AudioPlayer meetingId={id} durationMs={audioInfo.durationMs} lines={lines} audio={audio} />}
      <UndoBar offer={edits.offer} onDismiss={edits.dismiss} />
    </div>
  );
}

function BackButton({ onClick }: { onClick: () => void }) {
  return (
    <button className="back-btn" onClick={onClick}>
      <ChevronLeft size={16} /> Meetings
    </button>
  );
}

/** Where a meeting made from a link came from: the address (selectable) and a button that copies it. */
function SourceLink({ url }: { url: string }) {
  const [copied, copy] = useCopied();
  return (
    <div className="detail-source">
      <Link2 size={13} aria-hidden />
      <span className="detail-source-site">From {siteOf(url)}</span>
      <span className="detail-source-url" title={url}>
        {url}
      </span>
      <button className="icon-btn" onClick={() => void copy(url).catch(() => {})} title="Copy link" aria-label="Copy link">
        {copied ? <Check size={13} /> : <Copy size={13} />}
      </button>
    </div>
  );
}
