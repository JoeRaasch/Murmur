import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { LiveMeeting } from "../components/meeting/LiveMeeting";
import { MeetingDetail } from "../components/meeting/MeetingDetail";
import { MeetingList } from "../components/meeting/MeetingList";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api, AUDIO_EXTENSIONS, DECODER_MISSING, LINK_TOOLS_MISSING, VIDEO_EXTENSIONS, type ComponentsStatus, type LocalModels, type Settings } from "../lib/api";
import { cloudName } from "../lib/cloud";
import type { MeetingFocus } from "../lib/library";
import { useTranscriptEdits, type MeetingSession, type NotesTracked } from "../lib/meeting";
import { NotesProgressView } from "../components/meeting/NotesProgress";
import { DropOverlay, ImportCard, ImportProgress } from "../components/meeting/ImportFile";
import { isMediaFile, isWebLink, type MediaImport } from "../lib/mediaImport";

/** `seq` tells apart two openings of the same meeting (search chose another line in it). */
type View = { kind: "list" } | { kind: "detail"; id: number; focus?: MeetingFocus; seq?: number };

// Stop showing "writing notes" if they never arrive, e.g. when there is no API key.
// The local model has to load first and writes more slowly, so it gets longer.
const NOTES_PATIENCE_MS = { cloud: 3 * 60_000, local: 8 * 60_000 } as const;

function Finishing({
  title,
  local,
  noNotes,
  cloudName,
  notes,
  onSkip,
}: {
  title: string | null;
  local: boolean;
  noNotes: boolean;
  cloudName: string;
  notes: NotesTracked;
  onSkip: () => Promise<void>;
}) {
  const [skipping, setSkipping] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const skip = () => {
    setSkipping(true);
    setError(null);
    onSkip().catch((e) => {
      setSkipping(false);
      setError(String(e));
    });
  };
  return (
    <div className="page-inner finishing">
      <motion.div
        className="finishing-inner"
        initial={{ opacity: 0, scale: 0.98 }}
        animate={{ opacity: 1, scale: 1 }}
        transition={{ type: "spring", stiffness: 300, damping: 30 }}
      >
        <div className="eyebrow">{title || "Meeting"} ended</div>
        <div className="finishing-title">{local ? "Wrapping up on this PC" : "Wrapping up"}</div>
        <div className="row-hint" style={{ marginTop: 6, fontSize: 13 }}>
          You can keep using Murmur in the meantime.
        </div>
        <NotesProgressView tracked={notes} local={local} cloudName={cloudName} withSpeakers noNotes={noNotes} />
        <button className="btn" style={{ marginTop: 24 }} onClick={skip} disabled={skipping}>
          {skipping ? "Skipping…" : noNotes ? "Skip the rest" : "Skip notes"}
        </button>
        {error && <div className="inline-error" style={{ marginTop: 14 }}>{error}</div>}
      </motion.div>
    </div>
  );
}

export function Meetings({
  session,
  settings,
  onSettings,
  localModels,
  importing,
  components,
  jump,
}: {
  session: MeetingSession;
  settings: Settings;
  onSettings: (next: Settings) => void;
  localModels: LocalModels;
  importing: MediaImport;
  components: ComponentsStatus | null;
  /** A meeting chosen in search, opened at the matching line (with find) or its notes. */
  jump?: { id: number; focus: MeetingFocus; seq: number } | null;
}) {
  const { status, lines, draft } = session;
  const localNotes = settings.notesEngine === "local";
  const [view, setView] = useState<View>(jump ? { kind: "detail", id: jump.id, focus: jump.focus, seq: jump.seq } : { kind: "list" });
  useEffect(() => {
    if (jump) setView({ kind: "detail", id: jump.id, focus: jump.focus, seq: jump.seq });
  }, [jump]);
  const [starting, setStarting] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notesPending, setNotesPending] = useState<number | null>(null);
  const [query, setQuery] = useState("");
  const edits = useTranscriptEdits(status.state === "recording" ? status.meetingId : null, lines, session.setLines);
  const activeId = useRef<number | null>(status.state !== "idle" ? status.meetingId : null);
  const wasActive = useRef(status.state !== "idle");
  // Notes were skipped for the meeting that just ended, so its page shouldn't wait for them.
  const skippedNotes = useRef(false);
  // The ending meeting's notes plan; the idle status that follows doesn't carry it.
  const notesPlan = useRef(status.notes);

  // When a meeting ends while this page is open, go straight to it so the notes appear there.
  // The id is remembered while recording because an idle status may not carry it.
  useEffect(() => {
    if (status.state !== "idle") {
      if (status.meetingId !== null) activeId.current = status.meetingId;
      notesPlan.current = status.notes;
      if (status.state === "recording") skippedNotes.current = false;
      wasActive.current = true;
      return;
    }
    setStopping(false);
    if (wasActive.current && activeId.current !== null) {
      setView({ kind: "detail", id: activeId.current });
      setNotesPending(status.error || skippedNotes.current || notesPlan.current === "none" ? null : activeId.current);
    }
    wasActive.current = false;
    skippedNotes.current = false;
  }, [status]);

  // Transcribing a file: a file waiting for the decoder download, errors, and dragging over the window.
  // A link: what's typed in the link field (null while it's closed), and a link waiting for its downloads.
  const [needsDecoder, setNeedsDecoder] = useState<string | null>(null);
  const [needsLinkTools, setNeedsLinkTools] = useState<string | null>(null);
  const [linkDraft, setLinkDraft] = useState<string | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  const [errorFromLink, setErrorFromLink] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const importWasRunning = useRef(importing.status.state === "running");

  // When a file finishes while this page is open, open its meeting (with any notes problem shown there).
  useEffect(() => {
    const s = importing.status;
    if (s.state === "running") {
      importWasRunning.current = true;
      return;
    }
    if (!importWasRunning.current) return;
    importWasRunning.current = false;
    if (s.meetingId !== null) {
      setDetailError(s.error);
      setView({ kind: "detail", id: s.meetingId });
    } else {
      setView({ kind: "list" });
      setImportError(s.error);
      setErrorFromLink(!!s.sourceUrl);
    }
  }, [importing.status]);

  const transcribeFile = (path: string) => {
    setImportError(null);
    setErrorFromLink(false);
    setNeedsDecoder(null);
    setNeedsLinkTools(null);
    if (!isMediaFile(path)) {
      setView({ kind: "list" });
      setImportError(`Murmur can transcribe audio (${AUDIO_EXTENSIONS.join(", ")}) and video (${VIDEO_EXTENSIONS.join(", ")}) files.`);
      return;
    }
    importing.start(path).catch((e) => {
      setView({ kind: "list" });
      if (String(e).includes(DECODER_MISSING)) setNeedsDecoder(path);
      else setImportError(String(e));
    });
  };
  const transcribeLink = (url: string) => {
    setImportError(null);
    setErrorFromLink(true);
    setNeedsDecoder(null);
    setNeedsLinkTools(null);
    importing
      .startLink(url)
      .then(() => setLinkDraft(null))
      .catch((e) => {
        setView({ kind: "list" });
        if (String(e).includes(LINK_TOOLS_MISSING)) setNeedsLinkTools(url.trim());
        else setImportError(String(e));
      });
  };
  const chooseFile = () => {
    setImportError(null);
    api
      .pickMediaFile()
      .then((path) => path && transcribeFile(path))
      .catch((e) => setImportError(String(e)));
  };

  // Dropping a file anywhere on this page transcribes it (not while a meeting or a file is running).
  const canDrop = status.state === "idle" && importing.status.state === "idle";
  const dropRef = useRef(transcribeFile);
  dropRef.current = transcribeFile;
  useEffect(() => {
    if (!canDrop) return;
    const off = getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter") setDragging(p.paths.length > 0);
      else if (p.type === "leave") setDragging(false);
      else if (p.type === "drop") {
        setDragging(false);
        if (p.paths[0]) dropRef.current(p.paths[0]);
      }
    });
    return () => {
      setDragging(false);
      void off.then((f) => f());
    };
  }, [canDrop]);

  // Pasting a link anywhere on the list (not into a text box) opens the link field with it, ready to transcribe.
  const onList = canDrop && view.kind === "list";
  useEffect(() => {
    if (!onList) return;
    const onPaste = (e: ClipboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target?.closest("input, textarea, select, [contenteditable]:not([contenteditable=false])")) return;
      const text = e.clipboardData?.getData("text/plain") ?? "";
      if (!isWebLink(text)) return;
      e.preventDefault();
      setImportError(null);
      setNeedsLinkTools(null);
      setLinkDraft(text.trim());
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [onList]);

  const skipNotes = () => {
    skippedNotes.current = true;
    return api.cancelNotes().catch((e) => {
      skippedNotes.current = false;
      throw e;
    });
  };

  useEffect(() => {
    if (notesPending === null) return;
    const t = window.setTimeout(() => setNotesPending(null), NOTES_PATIENCE_MS[localNotes ? "local" : "cloud"]);
    return () => window.clearTimeout(t);
  }, [notesPending, localNotes]);

  const start = (title: string, themSource?: string) => {
    setStarting(true);
    setError(null);
    api
      .startMeeting(title || undefined, undefined, themSource)
      .then(session.setStatus)
      .catch((e) => setError(String(e)))
      .finally(() => setStarting(false));
  };

  const stop = () => {
    setStopping(true);
    api
      .stopMeeting()
      .then(session.setStatus)
      .catch((e) => {
        setStopping(false);
        session.setStatus({ ...status, error: String(e) });
      });
  };

  const key =
    status.state === "recording"
      ? "live"
      : status.state === "finishing"
        ? "finishing"
        : importing.status.state === "running"
          ? "importing"
          : view.kind === "detail"
          ? `detail-${view.id}-${view.seq ?? 0}`
          : "list";

  return (
    <>
    <DropOverlay visible={dragging && canDrop} />
    <AnimatePresence mode="wait" initial={false}>
      <motion.div
        key={key}
        className={key === "live" ? "fill" : undefined}
        initial={{ opacity: 0, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        exit={{ opacity: 0, y: -4, transition: { duration: 0.12 } }}
        transition={{ type: "spring", stiffness: 420, damping: 38 }}
      >
        {status.state === "recording" ? (
          <LiveMeeting
            status={status}
            lines={lines}
            draft={draft}
            translator={settings.meetingTranslate && settings.translationEngine === "local" ? localModels.translator : null}
            stopping={stopping}
            onStop={stop}
            actions={edits.actions}
            undo={edits.offer}
            onDismissUndo={edits.dismiss}
            cloudName={cloudName(settings)}
            recognised={session.recognised}
          />
        ) : status.state === "finishing" ? (
          <Finishing
            title={status.title}
            local={status.notes !== "cloud"}
            noNotes={status.notes === "none"}
            cloudName={cloudName(settings)}
            notes={session.notes}
            onSkip={skipNotes}
          />
        ) : importing.status.state === "running" ? (
          <ImportProgress
            title={importing.status.title}
            sourceUrl={importing.status.sourceUrl}
            local={importing.status.notes !== "cloud"}
            noNotes={importing.status.notes === "none"}
            cloudName={cloudName(settings)}
            notes={importing.notes}
            onCancel={importing.cancel}
          />
        ) : view.kind === "detail" ? (
          <MeetingDetail
            key={`${view.id}-${view.seq ?? 0}`}
            initialError={detailError}
            id={view.id}
            focus={view.focus}
            notesPending={notesPending === view.id}
            notesEngine={settings.notesEngine}
            cloudName={cloudName(settings)}
            onBack={() => {
              setDetailError(null);
              setView({ kind: "list" });
            }}
            onDeleted={() => {
              setDetailError(null);
              setView({ kind: "list" });
            }}
          />
        ) : (
          <MeetingList
            settings={settings}
            onSettings={onSettings}
            starting={starting}
            error={error ?? status.error}
            onStart={start}
            onOpen={(id, focus) => {
              setDetailError(null);
              setView({ kind: "detail", id, focus });
            }}
            query={query}
            onQuery={setQuery}
            extra={
              <ImportCard
                components={components}
                needsDecoder={needsDecoder}
                needsLinkTools={needsLinkTools}
                linkDraft={linkDraft}
                error={importError}
                errorFromLink={errorFromLink}
                onChoose={chooseFile}
                onTranscribe={transcribeFile}
                onTranscribeLink={transcribeLink}
                onLinkDraft={setLinkDraft}
                onDismiss={() => {
                  setNeedsDecoder(null);
                  setNeedsLinkTools(null);
                }}
              />
            }
          />
        )}
      </motion.div>
    </AnimatePresence>
    </>
  );
}
