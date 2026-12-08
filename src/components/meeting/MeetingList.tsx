import { AnimatePresence, motion } from "motion/react";
import {
  AudioLines,
  ChevronRight,
  Languages,
  ListChecks,
  MessageCircleQuestion,
  NotebookText,
  RefreshCw,
  ShieldCheck,
  Trash2,
  Users,
  Volume2,
} from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { isBrowserKey, listenToKey } from "../../lib/audioApps";
import { api, events, type AudioApp, type MeetingSummary, type Settings } from "../../lib/api";
import { cloudName } from "../../lib/cloud";
import type { MeetingFocus } from "../../lib/library";
import { duration, LANGUAGE_NAMES, meetingDate } from "../../lib/meeting";
import { SearchField } from "../search";
import { CalendarNow } from "../calendar";
import { useCalendar } from "../../lib/calendar";
import { MeetingSearchResults } from "./MeetingSearch";

/** What meeting mode does, worded for where translation and notes actually run. */
function featuresFor(settings: Settings) {
  const localNotes = settings.notesEngine === "local";
  const cloud = cloudName(settings);
  const sentToCloud = [
    settings.translationEngine === "cloud" && "translation",
    "recaps",
    !localNotes && "notes",
  ].filter(Boolean) as string[];
  const cloudList = sentToCloud.length > 1 ? `${sentToCloud.slice(0, -1).join(", ")} and ${sentToCloud.at(-1)}` : sentToCloud[0];
  return [
    { icon: AudioLines, title: "Any call app, no bot", text: "Records your mic and your computer's audio, so Zoom, Teams, Meet and the rest just work. Nobody joins the call." },
    { icon: Languages, title: "English or Japanese", text: "A live transcript in the language being spoken, with an English translation under each line if you want one." },
    { icon: Users, title: "Who said what", text: "You on one side, everyone else by speaker. Name someone once and every line follows." },
    { icon: MessageCircleQuestion, title: "What did I miss?", text: "A quick recap of the last few minutes while the meeting is still going." },
    {
      icon: ListChecks,
      title: localNotes ? "Notes written on this PC" : `Notes by ${cloud}`,
      text: "Topics, decisions and next steps, written when the meeting ends.",
    },
    {
      icon: ShieldCheck,
      title: "Stays on this PC",
      text: `Audio and transcripts are stored locally. Only ${cloudList} ${sentToCloud.length > 1 ? "go" : "goes"} to ${cloud}.`,
    },
  ];
}

const spring = { type: "spring", stiffness: 380, damping: 32 } as const;

const swap = {
  initial: { opacity: 0, scale: 0.96 },
  animate: { opacity: 1, scale: 1 },
  exit: { opacity: 0, scale: 0.98, transition: { duration: 0.1 } },
  transition: { type: "spring", stiffness: 520, damping: 38 },
} as const;

function MeetingRow({
  meeting,
  index,
  onOpen,
  onDelete,
}: {
  meeting: MeetingSummary;
  index: number;
  onOpen: () => void;
  onDelete: () => Promise<void>;
}) {
  const [confirming, setConfirming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [failed, setFailed] = useState(false);

  const remove = () => {
    setDeleting(true);
    setFailed(false);
    onDelete().catch(() => {
      setDeleting(false);
      setFailed(true);
    });
  };

  return (
    <motion.div
      layout="position"
      className="meeting-item"
      data-confirming={confirming}
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, height: 0, transition: { duration: 0.2 } }}
      transition={{ ...spring, delay: Math.min(index, 8) * 0.025 }}
      onKeyDown={(e) => {
        if (confirming && e.key === "Escape") setConfirming(false);
      }}
    >
      <button className="meeting-row" onClick={onOpen}>
        <div className="row-main">
          <div className="meeting-row-title">
            <span className="truncate">{meeting.title || "Untitled meeting"}</span>
            {meeting.hasNotes && (
              <span className="badge">
                <NotebookText size={11} /> Notes
              </span>
            )}
          </div>
          <div className="meeting-meta tabular">
            <span>{meetingDate(meeting.startedAt)}</span>
            <span>{duration(meeting.durationMs)}</span>
            <span>
              {meeting.lineCount} {meeting.lineCount === 1 ? "line" : "lines"}
            </span>
          </div>
          {meeting.preview && <div className="meeting-preview">{meeting.preview}</div>}
        </div>
      </button>
      <div className="meeting-actions">
        <AnimatePresence mode="popLayout" initial={false}>
          {confirming ? (
            <motion.div key="confirm" className="confirm" {...swap}>
              <span className="confirm-text">{failed ? "Couldn't delete" : "Delete meeting?"}</span>
              <button className="btn" autoFocus onClick={() => setConfirming(false)} disabled={deleting}>
                Cancel
              </button>
              <button className="btn btn-danger" onClick={remove} disabled={deleting}>
                Delete
              </button>
            </motion.div>
          ) : (
            <motion.div key="actions" className="meeting-tools" {...swap}>
              <button
                className="icon-btn"
                aria-label={`Delete ${meeting.title || "meeting"}`}
                title="Delete meeting"
                onClick={() => {
                  setFailed(false);
                  setConfirming(true);
                }}
              >
                <Trash2 size={15} />
              </button>
              <ChevronRight size={16} className="meeting-chevron" aria-hidden />
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </motion.div>
  );
}

export function MeetingList({
  settings,
  onSettings,
  starting,
  error,
  onStart,
  onOpen,
  extra,
  query,
  onQuery,
}: {
  settings: Settings;
  onSettings: (next: Settings) => void;
  starting: boolean;
  error: string | null;
  /** `themSource` is the chosen app's key; left out, Them is All computer audio. */
  onStart: (title: string, themSource?: string) => void;
  onOpen: (id: number, focus?: MeetingFocus) => void;
  /** Shown under the start card (transcribing a file). */
  extra?: ReactNode;
  /** The search box, kept by the page so it survives opening a result and coming back. */
  query: string;
  onQuery: (query: string) => void;
}) {
  const [meetings, setMeetings] = useState<MeetingSummary[] | null>(null);
  const [title, setTitle] = useState("");
  const [calendar] = useCalendar();
  const searchBox = useRef<HTMLInputElement>(null);
  const [apps, setApps] = useState<AudioApp[]>([]);
  // The pick made this visit: undefined = untouched (the remembered app shows if it is playing).
  const [picked, setPicked] = useState<AudioApp | null | undefined>(undefined);
  const [appsSupported, setAppsSupported] = useState(true);
  const [loadingApps, setLoadingApps] = useState(false);

  // Apps playing sound right now: read on arrival, on opening the picker and on Refresh.
  const refreshApps = () => {
    setLoadingApps(true);
    api
      .listAudioApps()
      .then((list) => {
        setApps(list.apps);
        setAppsSupported(list.supported);
      })
      .catch(() => setApps([]))
      .finally(() => setLoadingApps(false));
  };
  useEffect(refreshApps, []);

  // Ctrl+F searches all meetings.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "f" && searchBox.current) {
        e.preventDefault();
        searchBox.current.focus();
        searchBox.current.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    const refresh = () => api.listMeetings().then(setMeetings).catch(() => setMeetings((m) => m ?? []));
    refresh();
    const unsubs = [events.meetingNotes(refresh), events.meetingStatus((s) => s.state === "idle" && refresh())];
    return () => unsubs.forEach((p) => p.then((off) => off()));
  }, []);

  const language = LANGUAGE_NAMES[settings.meetingLanguage] ?? settings.meetingLanguage;
  const mine = settings.myMeetingLanguage && settings.myMeetingLanguage !== settings.meetingLanguage
    ? LANGUAGE_NAMES[settings.myMeetingLanguage] ?? settings.myMeetingLanguage
    : null;
  const listenKey = listenToKey(picked, settings.meetingThemApp, apps);
  const listenApp = apps.find((a) => a.key === listenKey) ?? (picked?.key === listenKey ? picked : null);
  // Untouched: leave the choice to the backend, which applies the remembered app the same way.
  const start = () => onStart(title.trim(), picked === undefined ? undefined : listenKey);

  return (
    <div className="page-inner">
      <h1 className="title">Meetings</h1>
      <p className="subtitle">Transcribe calls and in-person meetings, then get notes when they end.</p>

      <div className="card hero start-card">
        <div className="hero-glow" />
        <div className="start-row">
          <input
            className="input"
            placeholder={calendar?.now ? calendar.now.subject : "Title (optional)"}
            title={calendar?.now ? "Leave empty to use the calendar's title" : undefined}
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && !starting && start()}
          />
          <button className="btn btn-primary btn-record" onClick={start} disabled={starting}>
            <span className="record-glyph" />
            {starting ? "Starting…" : "Start recording"}
          </button>
        </div>
        <input
          className="input topic-input"
          placeholder="What's it about? e.g. Product planning: OKRs, KPIs, roadmap (helps spell jargon)"
          value={settings.meetingContext}
          maxLength={200}
          title={
            settings.meetingLanguage === "en" && settings.meetingEngine === "parakeet"
              ? "Used by Whisper. Parakeet, your English engine, can't take hints; add fixes to the Dictionary as replacements instead."
              : "Given to the speech engine as a hint. It's remembered for your next meetings."
          }
          onChange={(e) => onSettings({ ...settings, meetingContext: e.target.value })}
          onKeyDown={(e) => e.key === "Enter" && !starting && start()}
        />
        {appsSupported && (<>
        <div className="listen-row">
          <Volume2 size={15} className="listen-icon" aria-hidden />
          <label htmlFor="listen-to">Listen to</label>
          <select
            id="listen-to"
            className="input"
            value={listenKey}
            title="Which sound is recorded as the other people. An app is heard whichever speakers or headset it plays to."
            onFocus={refreshApps}
            onChange={(e) => {
              const app = apps.find((a) => a.key === e.target.value) ?? null;
              setPicked(app);
              // Remembered for next time; unchanged when the app merely isn't playing.
              onSettings({ ...settings, meetingThemApp: app?.key ?? "" });
            }}
          >
            <option value="">All computer audio</option>
            {/* An app that stopped playing stays chosen until the user picks something else. */}
            {picked && !apps.some((a) => a.key === picked.key) && <option value={picked.key}>{picked.name}</option>}
            {apps.map((a) => (
              <option key={a.key} value={a.key}>
                {a.name}
              </option>
            ))}
          </select>
          <button
            className="icon-btn"
            type="button"
            aria-label="Refresh the list of apps"
            title="Refresh the list of apps playing sound"
            onClick={refreshApps}
            disabled={loadingApps}
          >
            <RefreshCw size={15} />
          </button>
        </div>
        {listenApp && isBrowserKey(listenApp.key) && (
          <p className="listen-hint">Records all of {listenApp.name}'s sound, from every tab.</p>
        )}
        </>)}
        <div className="hero-hint">
          <span>
            <b>Mic</b> and <b>computer audio</b>
          </span>
          <span>
            {mine ? (
              <>
                You in <b>{mine}</b>, others in <b>{language}</b>
              </>
            ) : (
              <b>{language}</b>
            )}
            {settings.meetingTranslate && " with English translation"}
          </span>
          <span>Change these in Settings</span>
          <CalendarNow status={calendar} />
        </div>
        <AnimatePresence>
          {error && (
            <motion.div
              className="inline-error"
              initial={{ opacity: 0, height: 0, marginTop: 0 }}
              animate={{ opacity: 1, height: "auto", marginTop: 14 }}
              exit={{ opacity: 0, height: 0, marginTop: 0 }}
            >
              {error}
            </motion.div>
          )}
        </AnimatePresence>
      </div>

      {extra}

      {meetings === null ? null : meetings.length === 0 ? (
        <>
          <div className="section-title">How it works</div>
          <div className="feature-grid" style={{ marginTop: 0 }}>
            {featuresFor(settings).map((f, i) => (
              <motion.div
                key={f.title}
                className="card feature"
                initial={{ opacity: 0, y: 10 }}
                animate={{ opacity: 1, y: 0 }}
                transition={{ ...spring, delay: 0.04 * i }}
              >
                <div className="feature-icon">
                  <f.icon size={17} />
                </div>
                <div className="feature-title">{f.title}</div>
                <div className="feature-text">{f.text}</div>
              </motion.div>
            ))}
          </div>
        </>
      ) : (
        <>
          <div className="section-row">
            <div className="section-title">
              {query.trim() ? "Search results" : "Past meetings"}
              {!query.trim() && <span className="tabular" style={{ color: "var(--text-3)", marginLeft: 4 }}>{meetings.length}</span>}
            </div>
            <SearchField
              value={query}
              onChange={onQuery}
              placeholder="Search meetings"
              label="Search titles, notes and transcripts"
              inputRef={searchBox}
            />
          </div>
          {query.trim() ? (
            <MeetingSearchResults query={query} onOpen={onOpen} />
          ) : (
            <div className="card meeting-list">
              <AnimatePresence>
                {meetings.map((m, i) => (
                  <MeetingRow
                    key={m.id}
                    meeting={m}
                    index={i}
                    onOpen={() => onOpen(m.id)}
                    onDelete={() => api.deleteMeeting(m.id).then(() => setMeetings((list) => list && list.filter((x) => x.id !== m.id)))}
                  />
                ))}
              </AnimatePresence>
            </div>
          )}
        </>
      )}
    </div>
  );
}
