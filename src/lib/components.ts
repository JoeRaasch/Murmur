import { useEffect, useState } from "react";
import { api, events, type Component, type ComponentState, type ComponentsStatus } from "./api";

/**
 * The components folder and what's installed in it, kept at the app level so setup and Settings
 * read the same one. `loaded` turns true once the first snapshot has come back (or failed).
 */
export function useComponents() {
  const [status, setStatus] = useState<ComponentsStatus | null>(null);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    let live = false;
    const unsub = events.components((s) => {
      live = true;
      setStatus(s);
      setLoaded(true);
    });
    // An event that lands before the snapshot returns is newer, so the snapshot only fills in.
    api
      .getComponents()
      .then((s) => !live && setStatus(s))
      .catch(() => {})
      .finally(() => setLoaded(true));
    return () => void unsub.then((off) => off());
  }, []);

  return { status, setStatus, loaded };
}

/** 17.6 GB, 142 MB. Decimal units, as download sizes are usually quoted. */
export function formatBytes(n: number) {
  if (n >= 1e9) return `${(n / 1e9).toFixed(n >= 1e11 ? 0 : 1)} GB`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} MB`;
  if (n >= 1e3) return `${Math.round(n / 1e3)} KB`;
  return `${n} B`;
}

export const STATE_LABEL: Record<ComponentState, string> = {
  missing: "Not installed",
  installed: "Installed",
  outdated: "Update available",
  queued: "Waiting",
  downloading: "Downloading",
  verifying: "Checking",
  extracting: "Unpacking",
  error: "Failed",
};

export function isActive(state: ComponentState) {
  return state === "queued" || state === "downloading" || state === "verifying" || state === "extracting";
}

/** Installed and not being replaced by a newer download right now. */
export function isDone(c: Component) {
  return c.installed && !isActive(c.state);
}

/** How far along a component is, 0–1. */
export function progressOf(c: Component) {
  if (isDone(c) || c.state === "extracting") return 1;
  // Checking a file reports how far it has read (a copy found on the PC, or a file of the user's own).
  if (c.state === "verifying") return c.sizeBytes > 0 ? Math.min(1, c.receivedBytes / c.sizeBytes) : 1;
  if (c.state === "downloading" && c.sizeBytes > 0) return Math.min(1, c.receivedBytes / c.sizeBytes);
  return 0;
}

/** Bytes done, counting finished components as their full size. */
export function bytesDone(c: Component) {
  return progressOf(c) * c.sizeBytes;
}

/** Missing (or outdated) components that can be downloaded now (not already on their way), or a failed update. */
export function downloadable(c: Component) {
  return c.state === "missing" || c.state === "error" || c.state === "outdated";
}

export const GPU_LINE = {
  nvidia: "NVIDIA GPU found — using GPU builds",
  cpu: "No NVIDIA GPU — using CPU builds; dictation still works, a little slower",
} as const;
