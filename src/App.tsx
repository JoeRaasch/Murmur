import { AnimatePresence, MotionConfig, motion } from "motion/react";
import { BookA, Check, CircleAlert, CircleHelp, House, Settings as Gear, Users } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Mark } from "./components/controls";
import { CommandNotice } from "./components/CommandNotice";
import { CorrectionBanner } from "./components/CorrectionBanner";
import { GlobalSearch, SearchTrigger, type Page, type SearchTarget } from "./components/GlobalSearch";
import { CallBanner } from "./components/meeting/CallBanner";
import { api, events, type CallDetected, type EngineStatus, type Entry, type PhaseName, type Rule, type Settings, type Stats } from "./lib/api";
import { useComponents } from "./lib/components";
import { useLocalModels } from "./lib/localModels";
import { useMeetingSession } from "./lib/meeting";
import { useMediaImport } from "./lib/mediaImport";
import { Dictionary } from "./pages/Dictionary";
import { Help } from "./pages/Help";
import { Home } from "./pages/Home";
import { Meetings } from "./pages/Meetings";
import { Settings as SettingsPage } from "./pages/Settings";
import { Setup } from "./pages/Setup";

const NAV: { id: Page; label: string; icon: typeof House }[] = [
  { id: "home", label: "Home", icon: House },
  { id: "dictionary", label: "Dictionary", icon: BookA },
  { id: "meetings", label: "Meetings", icon: Users },
  { id: "settings", label: "Settings", icon: Gear },
  { id: "help", label: "Help", icon: CircleHelp },
];

const spring = { type: "spring", stiffness: 520, damping: 40 } as const;

/** The page each kind of search result opens. */
const PAGE_OF: Record<Exclude<SearchTarget["kind"], "page">, Page> = {
  setting: "settings",
  help: "help",
  dictionary: "dictionary",
  meeting: "meetings",
  history: "home",
};

type Jump = SearchTarget & { seq: number };

export function App() {
  const [page, setPageNow] = useState<Page>("home");
  // Where the last search result pointed; the page it's for reads it. `seq` makes each choice new.
  const [jump, setJump] = useState<Jump | null>(null);
  const jumpSeq = useRef(0);
  const [searchOpen, setSearchOpen] = useState(false);
  const searchReturn = useRef<HTMLElement | null>(null);
  const setPage = (p: Page) => {
    setJump(null);
    setPageNow(p);
  };
  const [settings, setSettings] = useState<Settings | null>(null);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [stats, setStats] = useState<Stats | null>(null);
  const [engine, setEngine] = useState<EngineStatus>({ state: "starting", message: null });
  const [phase, setPhase] = useState<PhaseName>("idle");
  const [saved, setSaved] = useState(false);
  // A save the backend refused (say, an engine path naming the wrong program).
  const [saveError, setSaveError] = useState<string | null>(null);
  const saveTimer = useRef<number | undefined>(undefined);
  const savedTimer = useRef<number | undefined>(undefined);
  const meeting = useMeetingSession();
  const mediaImport = useMediaImport();
  const localModels = useLocalModels();
  const components = useComponents();
  // Setup opened again from Settings. First-run setup shows on its own while anything required is missing.
  const [setupOpen, setSetupOpen] = useState(false);
  const revealed = useRef(false);
  const [call, setCall] = useState<CallDetected | null>(null);
  const [callStarting, setCallStarting] = useState(false);
  const [callError, setCallError] = useState<string | null>(null);

  // Show the window only once real content is ready, and it's known whether setup comes first,
  // so it never flashes empty or flashes the wrong screen.
  useEffect(() => {
    if (!settings || !components.loaded || revealed.current) return;
    revealed.current = true;
    requestAnimationFrame(() => api.revealMain());
  }, [settings, components.loaded]);

  const refreshStats = useCallback(() => api.getStats().then(setStats).catch(() => {}), []);

  useEffect(() => {
    Promise.all([api.getSettings(), api.getHistory(), api.getEngine()]).then(([s, h, e]) => {
      setSettings(s);
      setEntries(h);
      setEngine(e);
    });
    refreshStats();
    const unsubs = [
      events.historyAdded((entry) => {
        setEntries((prev) => [entry, ...prev]);
        refreshStats();
      }),
      events.engine(setEngine),
      events.phase((e) => setPhase(e.phase)),
    ];
    return () => unsubs.forEach((p) => p.then((off) => off()));
  }, [refreshStats]);

  useEffect(() => {
    const unsubs = [
      events.callDetected((c) => {
        setCall(c);
        setCallError(null);
      }),
      events.callEnded(({ pid }) => setCall((c) => (c?.pid === pid ? null : c))),
    ];
    return () => unsubs.forEach((p) => p.then((off) => off()));
  }, []);

  // Corrections the user made to text Murmur typed, offered as replacements.
  const [corrections, setCorrections] = useState<Rule[]>([]);
  useEffect(() => {
    api.getCorrections().then(setCorrections).catch(() => {});
    const off = events.corrections(setCorrections);
    return () => {
      off.then((f) => f());
    };
  }, []);

  // Command Mode couldn't run (say, its model isn't installed); the pill said so too.
  const [commandNotice, setCommandNotice] = useState<string | null>(null);
  useEffect(() => {
    const off = events.commandNotice(({ message }) => setCommandNotice(message));
    return () => {
      off.then((f) => f());
    };
  }, []);

  // A meeting that is already recording makes the offer moot.
  const meetingActive = meeting.status.state !== "idle";
  useEffect(() => {
    if (meetingActive) setCall(null);
  }, [meetingActive]);

  const transcribeCall = () => {
    if (!call) return;
    setCallStarting(true);
    setCallError(null);
    api
      // No App for an unknown process: an explicit All computer audio (empty), not the remembered app.
      .startMeeting(undefined, `${call.app} call`, call.themKey ?? "")
      .then((status) => {
        meeting.setStatus(status);
        // Remember the call app, as a pick in Listen to would.
        if (call.themKey && settings && settings.meetingThemApp !== call.themKey) {
          updateSettings({ ...settings, meetingThemApp: call.themKey });
        }
        setCall(null);
        setPage("meetings");
      })
      .catch((e) => setCallError(String(e)))
      .finally(() => setCallStarting(false));
  };

  const updateSettings = (next: Settings) => {
    setSettings(next);
    window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(() => {
      api
        .saveSettings(next)
        .then(() => {
          setSaved(true);
          setSaveError(null);
          window.clearTimeout(savedTimer.current);
          savedTimer.current = window.setTimeout(() => setSaved(false), 1400);
        })
        .catch((e) => {
          // Nothing was saved: show why, and go back to what is saved so the
          // refused value doesn't block every later change.
          setSaveError(String(e));
          window.clearTimeout(savedTimer.current);
          savedTimer.current = window.setTimeout(() => setSaveError(null), 6000);
          api.getSettings().then(setSettings).catch(() => {});
        });
    }, 350);
  };

  /** Adds (or replaces) the replacement for `rule.heard`. */
  const withReplacement = (s: Settings, rule: Rule): Settings => ({
    ...s,
    replacements: [rule, ...s.replacements.filter((r) => r.heard.trim().toLowerCase() !== rule.heard.trim().toLowerCase())],
  });

  const answerCorrection = (rule: Rule, add: boolean) => {
    if (!settings) return;
    updateSettings(add ? withReplacement(settings, rule) : { ...settings, ignoredCorrections: [...settings.ignoredCorrections, rule] });
    setCorrections((list) => list.filter((r) => !(r.heard === rule.heard && r.write === rule.write)));
    api.forgetCorrection(rule).catch(() => {});
  };

  const deleteEntry = (id: number) => {
    setEntries((prev) => prev.filter((e) => e.id !== id));
    api.deleteHistory(id).then(refreshStats);
  };

  const cs = components.status;
  const needsSetup = !!cs && (!cs.onboarded || !cs.ready);
  const showSetup = !!cs && (setupOpen || needsSetup);

  const openSearch = () => {
    searchReturn.current = document.activeElement as HTMLElement | null;
    setSearchOpen(true);
  };
  const closeSearch = () => {
    setSearchOpen(false);
    // Back to where the user was (the sidebar box, a text field…).
    searchReturn.current?.focus?.({ preventScroll: true });
    searchReturn.current = null;
  };
  const chooseResult = (target: SearchTarget) => {
    closeSearch();
    if (target.kind === "page") {
      setPage(target.page);
      if (target.helpTab) setJump({ kind: "help", tab: target.helpTab, section: "", topic: "", seq: ++jumpSeq.current });
      return;
    }
    setPageNow(PAGE_OF[target.kind]);
    setJump({ ...target, seq: ++jumpSeq.current });
  };

  // Ctrl+K anywhere in the main window opens search (and closes it again); not during setup.
  const searchKey = useRef({ open: openSearch, close: closeSearch, available: false, isOpen: false });
  searchKey.current = { open: openSearch, close: closeSearch, available: !!settings && !showSetup, isOpen: searchOpen };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "k" || e.repeat) return;
      const s = searchKey.current;
      if (!s.available) return;
      e.preventDefault();
      if (s.isOpen) s.close();
      else s.open();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const finishSetup = () => {
    components.setStatus((s) => s && { ...s, onboarded: true });
    setSetupOpen(false);
    setPage("home");
  };

  if (!settings || !components.loaded) return null;

  const toast = (
    <AnimatePresence>
      {saved && (
        <motion.div
          className="toast"
          initial={{ opacity: 0, y: 12, x: "-50%", scale: 0.96 }}
          animate={{ opacity: 1, y: 0, x: "-50%", scale: 1 }}
          exit={{ opacity: 0, y: 8, x: "-50%", scale: 0.98 }}
          transition={{ type: "spring", stiffness: 520, damping: 34 }}
        >
          <Check size={15} /> Saved
        </motion.div>
      )}
      {saveError && !saved && (
        <motion.div
          className="toast"
          role="alert"
          initial={{ opacity: 0, y: 12, x: "-50%", scale: 0.96 }}
          animate={{ opacity: 1, y: 0, x: "-50%", scale: 1 }}
          exit={{ opacity: 0, y: 8, x: "-50%", scale: 0.98 }}
          transition={{ type: "spring", stiffness: 520, damping: 34 }}
          onClick={() => setSaveError(null)}
        >
          <CircleAlert size={15} /> Not saved: {saveError}
        </motion.div>
      )}
    </AnimatePresence>
  );

  return (
    <MotionConfig reducedMotion="user">
      <AnimatePresence mode="wait" initial={false}>
        {showSetup && cs ? (
          <motion.div
            key="setup"
            className="setup"
            initial={{ opacity: 0, scale: 0.99 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: 0.99, transition: { duration: 0.16 } }}
            transition={{ type: "spring", stiffness: 380, damping: 36 }}
          >
            <Setup
              status={cs}
              settings={settings}
              canClose={!needsSetup}
              onStatus={components.setStatus}
              onSettings={updateSettings}
              onFinish={finishSetup}
              onClose={() => setSetupOpen(false)}
            />
            {toast}
          </motion.div>
        ) : (
          <motion.div
            key="shell"
            className="shell"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0, transition: { duration: 0.12 } }}
            transition={{ duration: 0.2 }}
          >
            <nav className="sidebar">
              <div className="brand">
                <Mark /> Murmur
              </div>
              <SearchTrigger onOpen={openSearch} />
              {NAV.map((item) => (
                <button key={item.id} className="nav-item" data-active={page === item.id} onClick={() => setPage(item.id)}>
                  {page === item.id && <motion.span layoutId="nav-pill" className="nav-pill" transition={spring} />}
                  <item.icon size={17} strokeWidth={page === item.id ? 2.2 : 1.9} />
                  {item.label}
                  {item.id === "dictionary" && corrections.length > 0 ? (
                    <span className="nav-badge nav-badge-new tabular" aria-label={`${corrections.length} suggestions`}>
                      {corrections.length}
                    </span>
                  ) : (
                    item.id === "dictionary" &&
                    settings.dictionary.length > 0 && <span className="nav-badge tabular">{settings.dictionary.length}</span>
                  )}
                  <AnimatePresence>
                    {item.id === "meetings" && meeting.status.state === "recording" && (
                      <motion.span
                        className="nav-rec"
                        aria-label="Recording"
                        initial={{ opacity: 0, scale: 0.4 }}
                        animate={{ opacity: 1, scale: 1 }}
                        exit={{ opacity: 0, scale: 0.4 }}
                        transition={spring}
                      >
                        <span className="rec-dot" />
                      </motion.span>
                    )}
                  </AnimatePresence>
                </button>
              ))}
              <div className="sidebar-footer">
                <span className="eyebrow">v{__APP_VERSION__} · on-device</span>
              </div>
            </nav>

            <main className="content">
              <AnimatePresence mode="popLayout" initial={false}>
                <motion.div
                  key={page}
                  className="page"
                  initial={{ opacity: 0, y: 8 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={{ opacity: 0, y: -4, transition: { duration: 0.12 } }}
                  transition={{ type: "spring", stiffness: 420, damping: 38 }}
                >
                  {page === "home" && (
                    <Home
                      entries={entries}
                      stats={stats}
                      engine={engine}
                      hotkey={settings.hotkey}
                      phase={phase}
                      onDelete={deleteEntry}
                      onAlwaysWrite={(rule) => updateSettings(withReplacement(settings, rule))}
                      jump={jump?.kind === "history" ? jump : null}
                    />
                  )}
                  {page === "dictionary" && (
                    <Dictionary
                      settings={settings}
                      onChange={updateSettings}
                      pending={corrections}
                      onAnswer={answerCorrection}
                      jump={jump?.kind === "dictionary" ? jump : null}
                    />
                  )}
                  {page === "meetings" && <Meetings
                      session={meeting}
                      settings={settings}
                      onSettings={updateSettings}
                      localModels={localModels}
                      importing={mediaImport}
                      components={components.status}
                      jump={jump?.kind === "meeting" ? jump : null}
                    />}
                  {page === "settings" && (
                    <SettingsPage
                      settings={settings}
                      engine={engine}
                      localModels={localModels}
                      components={cs}
                      onComponents={components.setStatus}
                      onRunSetup={() => setSetupOpen(true)}
                      onChange={updateSettings}
                      jump={jump?.kind === "setting" ? jump : null}
                    />
                  )}
                  {page === "help" && <Help settings={settings} jump={jump?.kind === "help" ? jump : null} />}
                </motion.div>
              </AnimatePresence>

              <CallBanner
                call={meetingActive ? null : call}
                starting={callStarting}
                error={callError}
                onTranscribe={transcribeCall}
                onDismiss={() => setCall(null)}
              />
              <CommandNotice
                message={commandNotice}
                onOpenSettings={() => {
                  setCommandNotice(null);
                  setPage("settings");
                }}
                onDismiss={() => setCommandNotice(null)}
              />
              <CorrectionBanner
                rule={page === "dictionary" || commandNotice ? null : (corrections[0] ?? null)}
                more={corrections.length - 1}
                onAnswer={answerCorrection}
              />

              {toast}
            </main>
            <GlobalSearch open={searchOpen} settings={settings} components={cs} onChoose={chooseResult} onClose={closeSearch} />
          </motion.div>
        )}
      </AnimatePresence>
    </MotionConfig>
  );
}
