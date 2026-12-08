import type { AudioApp } from "./api";

/** Web browsers: recording one records every tab's sound, so the picker says so. Keys are `AudioApp.key`. */
const BROWSER_KEYS = ["brave", "chrome", "msedge", "firefox", "opera", "vivaldi", "arc"];

export function isBrowserKey(key: string): boolean {
  return BROWSER_KEYS.includes(key.trim().toLowerCase());
}

/**
 * The key the "Listen to" select shows. `picked` is the user's choice this visit
 * (undefined = not touched, null = All computer audio). Untouched, the remembered App
 * shows only while it is playing sound; otherwise All computer audio, and the
 * remembered setting is left alone.
 */
export function listenToKey(picked: AudioApp | null | undefined, remembered: string, apps: AudioApp[]): string {
  if (picked !== undefined) return picked?.key ?? "";
  return apps.some((a) => a.key === remembered) ? remembered : "";
}
