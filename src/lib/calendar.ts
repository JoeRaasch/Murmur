import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { invoke } from "./api";

/** One meeting on the linked calendar. Times are RFC 3339. */
export interface CalendarEvent {
  subject: string;
  start: string;
  end: string;
}

/** The calendar link's state. The link itself never reaches the UI, only `hint`. */
export interface CalendarStatus {
  linked: boolean;
  /** e.g. "outlook.office365.com/…k3Qw". */
  hint: string | null;
  state: "off" | "loading" | "ok" | "error";
  /** "Connected · 12 meetings this week", or what went wrong. */
  message: string | null;
  syncedAt: string | null;
  /** The meeting a recording started now would be matched to. */
  now: CalendarEvent | null;
  /** The next meeting later today (within 12 hours). */
  next: CalendarEvent | null;
}

export const calendarApi = {
  get: () => invoke<CalendarStatus>("get_calendar"),
  /** Checks the link by reading the calendar, then saves it encrypted. Rejects with a plain message. Empty removes it. */
  setLink: (link: string) => invoke<CalendarStatus>("set_calendar_link", { link }),
  refresh: () => invoke<CalendarStatus>("refresh_calendar"),
  /** People invited to the calendar event a meeting was recorded for. */
  attendees: (meetingId: number) => invoke<string[]>("get_meeting_attendees", { id: meetingId }),
};

/** The calendar's status, kept current: on every change from the backend, and once a minute as time moves on. */
export function useCalendar() {
  const [status, setStatus] = useState<CalendarStatus | null>(null);
  useEffect(() => {
    let live = true;
    const load = () =>
      calendarApi
        .get()
        .then((s) => live && setStatus(s))
        .catch(() => {});
    load();
    const timer = window.setInterval(load, 60_000);
    const off = listen<CalendarStatus>("calendar", (e) => live && setStatus(e.payload));
    return () => {
      live = false;
      window.clearInterval(timer);
      void off.then((f) => f());
    };
  }, []);
  return [status, setStatus] as const;
}

/** Names from the meeting's calendar invitation, offered when naming speakers. */
export function useAttendees(meetingId: number | null) {
  const [names, setNames] = useState<string[]>([]);
  useEffect(() => {
    setNames([]);
    if (meetingId === null) return;
    let live = true;
    calendarApi
      .attendees(meetingId)
      .then((n) => live && setNames(n))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [meetingId]);
  return names;
}

/** "3:30 PM" in the user's own clock style. */
export const timeOf = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
