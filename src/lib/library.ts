import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { invoke, type Entry, type MeetingSummary } from "./api";

/** Search, export and playback: finding and reusing what Murmur has stored. All local. */

export interface SearchMatch {
  kind: "title" | "notes" | "line";
  lineId: number | null;
  startMs: number | null;
  speaker: string | null;
  /** A short piece of text around the match; highlight `terms` in it. */
  snippet: string;
}

export interface MeetingHit {
  meeting: MeetingSummary;
  /** The first few matches: title, notes, then transcript lines in order. */
  matches: SearchMatch[];
  /** All matches in the meeting. */
  total: number;
}

export interface MeetingSearch {
  /** The words actually searched for. */
  terms: string[];
  hits: MeetingHit[];
}

export interface HistorySearch {
  terms: string[];
  entries: Entry[];
}

export type ExportFormat = "markdown" | "text" | "srt" | "vtt" | "audio-wav" | "audio-mp3";

export interface MeetingAudio {
  durationMs: number;
}

/** Where a search result should land when the meeting opens. */
export interface MeetingFocus {
  query: string;
  lineId?: number;
  tab?: "notes" | "transcript";
}

export const library = {
  searchMeetings: (query: string) => invoke<MeetingSearch>("search_meetings", { query }),
  searchHistory: (query: string, limit = 200) => invoke<HistorySearch>("search_history", { query, limit }),
  /** The meeting in an export format, or "transcript": the transcript as shown, for the clipboard. */
  meetingAsText: (id: number, format: ExportFormat | "transcript") => invoke<string>("meeting_as_text", { id, format }),
  /** Opens a save dialog and writes the file. Resolves to the saved path, or null if cancelled. */
  exportMeeting: (id: number, format: ExportFormat) => invoke<string | null>("export_meeting", { id, format }),
  /** Null when the meeting has no playable recording. */
  meetingAudio: (id: number) => invoke<MeetingAudio | null>("meeting_audio", { id }),
};

/** The meeting's mixed recording (both sides), served by the backend's murmur-audio scheme. */
export function meetingAudioUrl(id: number) {
  return convertFileSrc(String(id), "murmur-audio");
}

/** The words a query searches for, as the backend splits them: by spaces, no repeats, at most 8. */
export function searchTerms(query: string): string[] {
  const out: string[] = [];
  for (const word of query.split(/\s+/)) {
    if (word && !out.some((t) => t.toLowerCase() === word.toLowerCase())) out.push(word);
    if (out.length === 8) break;
  }
  return out;
}

/** True when `text` contains every term, ignoring case. */
export function matchesAll(text: string, terms: string[]) {
  const hay = text.toLowerCase();
  return terms.every((t) => hay.includes(t.toLowerCase()));
}

/** `value`, once it has stopped changing for `ms`. */
export function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const t = window.setTimeout(() => setSettled(value), ms);
    return () => window.clearTimeout(t);
  }, [value, ms]);
  return settled;
}
