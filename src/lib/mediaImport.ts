import { useCallback, useEffect, useState } from "react";
import { api, AUDIO_EXTENSIONS, events, VIDEO_EXTENSIONS, type ImportStatus } from "./api";
import { useNotesProgress } from "./meeting";

const IDLE: ImportStatus = { state: "idle", meetingId: null, title: null, error: null, sourceUrl: null, notes: "none" };

/**
 * Transcribing an audio or video file into a meeting, kept at the app level (like the meeting
 * session) so its progress survives switching pages.
 */
export function useMediaImport() {
  const [status, setStatus] = useState<ImportStatus>(IDLE);

  useEffect(() => {
    let live = false;
    const unsub = events.importStatus((s) => {
      live = true;
      setStatus(s);
    });
    api
      .getImportStatus()
      .then((s) => !live && setStatus(s))
      .catch(() => {});
    return () => void unsub.then((off) => off());
  }, []);

  const notes = useNotesProgress(status.state === "running" ? status.meetingId : null);

  /**
   * Rejects with the backend's message, e.g. one starting with DECODER_MISSING. The status itself
   * comes from `import-status` events, which arrive in order (a short file can finish before the
   * command's own reply).
   */
  const start = useCallback((path: string) => api.importMedia(path), []);
  /** The same for a link; rejects with one starting with LINK_TOOLS_MISSING when yt-dlp or FFmpeg is missing. */
  const startLink = useCallback((url: string) => api.importLink(url), []);

  return { status, notes, start, startLink, cancel: api.cancelImport };
}

export type MediaImport = ReturnType<typeof useMediaImport>;

/** The file name of a full path, for messages. */
export function fileName(path: string) {
  return path.split(/[\\/]/).pop() || path;
}

/** Whether Murmur takes this file, by its extension. */
export function isMediaFile(path: string) {
  const ext = fileName(path).split(".").pop()?.toLowerCase() ?? "";
  return fileName(path).includes(".") && (AUDIO_EXTENSIONS.includes(ext) || VIDEO_EXTENSIONS.includes(ext));
}

/**
 * Whether pasted text is a single web link (http or https), so pasting it on the Meetings page can offer to transcribe
 * it. The backend checks it again, more strictly.
 */
export function isWebLink(text: string) {
  const t = text.trim();
  if (!/^https?:\/\/\S+$/i.test(t) || t.length > 2048) return false;
  try {
    return new URL(t).hostname.length > 0;
  } catch {
    return false;
  }
}

/** "youtube.com" for a link, for short messages. */
export function siteOf(url: string) {
  try {
    return new URL(url.trim()).hostname.replace(/^(www|m)\./, "");
  } catch {
    return url;
  }
}
