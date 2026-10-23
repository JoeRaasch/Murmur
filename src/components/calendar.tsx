import { AnimatePresence, motion } from "motion/react";
import { CalendarDays, RotateCw } from "lucide-react";
import { useState } from "react";
import { calendarApi, timeOf, type CalendarStatus, type CalendarEvent } from "../lib/calendar";

/** How to get the ICS link from Outlook on the web. Also in Help → Meetings → Calendar. */
export function CalendarSteps() {
  return (
    <ol className="calendar-steps">
      <li>
        Open <b>Outlook on the web</b> (outlook.office.com) and click the <b>gear</b> (Settings).
      </li>
      <li>
        Go to <b>Calendar → Shared calendars</b>.
      </li>
      <li>
        Under <b>Publish a calendar</b>, pick <b>Calendar</b> and <b>Can view all details</b> (sometimes called Full details), then
        click <b>Publish</b>.
      </li>
      <li>
        Two links appear. Click the <b>ICS</b> link, choose <b>Copy link</b>, and paste it here.
      </li>
    </ol>
  );
}

/**
 * Settings → Meetings → Calendar. The link is checked by reading the calendar before it's saved,
 * then stored encrypted; afterwards only its host shows ("outlook.office365.com/…k3Qw").
 */
export function CalendarLinkField({
  status,
  onStatus,
  width = 300,
}: {
  status: CalendarStatus | null;
  onStatus: (s: CalendarStatus) => void;
  width?: number;
}) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState<"connect" | "refresh" | "remove" | null>(null);
  const [error, setError] = useState<string | null>(null);

  const run = (kind: "connect" | "refresh" | "remove", p: Promise<CalendarStatus>, after?: () => void) => {
    setBusy(kind);
    setError(null);
    p.then((s) => {
      onStatus(s);
      after?.();
    })
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(null));
  };
  const connect = () =>
    run("connect", calendarApi.setLink(draft), () => {
      setEditing(false);
      setDraft("");
    });

  const linked = status?.linked ?? false;
  const showInput = editing || !linked;
  const dot = status?.state === "ok" ? "ready" : status?.state === "error" ? "error" : "starting";

  return (
    <div className="key-field" style={{ width }}>
      <AnimatePresence mode="popLayout" initial={false}>
        {showInput ? (
          <motion.form
            key="input"
            className="key-line"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onSubmit={(e) => {
              e.preventDefault();
              if (draft.trim() && !busy) connect();
            }}
          >
            <input
              className="input"
              type="password"
              autoComplete="off"
              spellCheck={false}
              placeholder="https://outlook.office365.com/…/calendar.ics"
              aria-label="Calendar ICS link"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
            />
            <button className="btn" type="submit" disabled={busy !== null || !draft.trim()}>
              {busy === "connect" ? "Checking…" : "Connect"}
            </button>
            {linked && (
              <button className="btn" type="button" onClick={() => setEditing(false)}>
                Cancel
              </button>
            )}
          </motion.form>
        ) : (
          <motion.div key="saved" className="calendar-linked" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}>
            <span className="chip calendar-chip" title={status?.hint ?? undefined}>
              <span className="dot" data-state={busy === "refresh" ? "starting" : dot} />
              <span className="calendar-chip-text">
                {busy === "refresh" || status?.state === "loading" ? "Reading your calendar…" : (status?.message ?? "Linked")}
              </span>
            </span>
            {status?.hint && <span className="calendar-hint tabular">{status.hint}</span>}
            <div className="key-line">
              <button
                className="btn btn-icon"
                title="Read the calendar again now"
                aria-label="Refresh calendar"
                disabled={busy !== null}
                onClick={() => run("refresh", calendarApi.refresh())}
              >
                <RotateCw size={14} />
              </button>
              <button className="btn" onClick={() => setEditing(true)}>
                Replace
              </button>
              <button className="btn" disabled={busy !== null} onClick={() => run("remove", calendarApi.setLink(""))}>
                Remove
              </button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
      {error && <div className="inline-error key-error">{error}</div>}
    </div>
  );
}

/** The meeting on now (or next), shown softly under the Start recording card so it's clear it'll be used. */
export function CalendarNow({ status }: { status: CalendarStatus | null }) {
  if (!status?.linked) return null;
  const line = (label: string, e: CalendarEvent, when: string) => (
    <>
      {label}: <b>{e.subject}</b> · {when}
    </>
  );
  const content = status.now
    ? line(new Date(status.now.start) > new Date() ? "Starting soon" : "Now", status.now, `until ${timeOf(status.now.end)}`)
    : status.next
      ? line("Next", status.next, timeOf(status.next.start))
      : null;
  if (!content) return null;
  return (
    <span
      className="calendar-now"
      title={status.now ? "A recording started now is named after this meeting and gets its names as hints." : undefined}
    >
      <CalendarDays size={13} />
      <span className="calendar-now-text">{content}</span>
    </span>
  );
}
