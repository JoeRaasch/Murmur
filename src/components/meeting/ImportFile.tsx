import { AnimatePresence, motion } from "motion/react";
import { Download, FileAudio, FileUp, Link2, RotateCw } from "lucide-react";
import { useState, type ReactNode } from "react";
import { api, type Component, type ComponentsStatus } from "../../lib/api";
import { formatBytes, isActive } from "../../lib/components";
import type { NotesTracked } from "../../lib/meeting";
import { fileName, siteOf } from "../../lib/mediaImport";
import { ComponentChip, ProgressBar } from "../downloads";
import { NotesProgressView } from "./NotesProgress";

const reveal = {
  initial: { opacity: 0, height: 0 },
  animate: { opacity: 1, height: "auto" },
  exit: { opacity: 0, height: 0 },
  transition: { type: "spring", stiffness: 420, damping: 40 },
} as const;

/** A button that downloads whichever of `tools` are missing, with their progress; once all are installed, `ready` instead. */
function ToolsDownload({
  components,
  tools,
  label,
  ready,
}: {
  components: ComponentsStatus | null;
  tools: Component[];
  label: string;
  ready: ReactNode;
}) {
  const [error, setError] = useState<string | null>(null);
  const missing = tools.filter((c) => !c.installed);
  const size = missing.reduce((n, c) => n + c.sizeBytes, 0);
  const busy = tools.some((c) => isActive(c.state));
  const download = () => {
    setError(null);
    api.downloadComponents(missing.map((c) => c.id)).catch((e) => setError(String(e)));
  };
  const failed = tools.find((c) => c.state === "error" && c.error);
  return (
    <>
      {tools
        .filter((c) => isActive(c.state))
        .map((c) => (
          <div key={c.id} className="import-decoder-progress">
            {tools.length > 1 && <span className="import-tool-name">{c.name}</span>}
            <ProgressBar component={c} />
            <ComponentChip component={c} />
          </div>
        ))}
      {(error || failed) && (
        <div className="inline-error" style={{ marginTop: 10 }}>
          {error ?? failed?.error}
        </div>
      )}
      {missing.length === 0 ? (
        ready
      ) : (
        <button className="btn btn-primary tabular" onClick={download} disabled={busy || components?.downloading}>
          <Download size={14} /> {label}
          {size > 0 ? ` · ${formatBytes(size)}` : ""}
        </button>
      )}
    </>
  );
}

/**
 * "Transcribe a file or link" on the meetings list. A file that needs the decoder (FFmpeg), or a link while the link
 * reader (yt-dlp) or the decoder is missing, gets an offer to download them (only when the user clicks), and then the
 * transcription. "Paste link…" opens a field for a YouTube or other video link.
 */
export function ImportCard({
  components,
  needsDecoder,
  needsLinkTools,
  linkDraft,
  error,
  errorFromLink,
  onChoose,
  onTranscribe,
  onTranscribeLink,
  onLinkDraft,
  onDismiss,
}: {
  components: ComponentsStatus | null;
  /** The file waiting for the decoder, if any. */
  needsDecoder: string | null;
  /** The link waiting for the link reader or the decoder, if any. */
  needsLinkTools: string | null;
  /** The link being typed or pasted; null while the field is closed. */
  linkDraft: string | null;
  error: string | null;
  /** The error is about a link (so an outdated link reader is worth offering to update). */
  errorFromLink: boolean;
  onChoose: () => void;
  onTranscribe: (path: string) => void;
  onTranscribeLink: (url: string) => void;
  onLinkDraft: (draft: string | null) => void;
  onDismiss: () => void;
}) {
  const decoder = components?.items.find((c) => c.id === "media-decoder") ?? null;
  const reader = components?.items.find((c) => c.id === "link-reader") ?? null;
  const linkTools = [reader, decoder].filter((c): c is Component => c !== null);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const submit = () => linkDraft?.trim() && onTranscribeLink(linkDraft.trim());
  const update = () => {
    setUpdateError(null);
    api.downloadComponents(["link-reader"]).catch((e) => setUpdateError(String(e)));
  };

  return (
    <div className="card import-card">
      <div className="row">
        <span className="import-icon" aria-hidden>
          <FileAudio size={17} />
        </span>
        <div className="row-main">
          <div className="row-label">Transcribe a file or link</div>
          <div className="row-hint">
            Audio or video from this PC (MP3, M4A, WAV, MP4, MOV and more), or a YouTube or other video link. You can
            also drop a file or paste a link on this page.
          </div>
        </div>
        <div className="import-buttons">
          <button className="btn" onClick={() => onLinkDraft(linkDraft === null ? "" : null)} aria-expanded={linkDraft !== null}>
            <Link2 size={14} /> Paste link…
          </button>
          <button className="btn" onClick={onChoose}>
            <FileUp size={14} /> Choose file…
          </button>
        </div>
      </div>
      <AnimatePresence initial={false}>
        {linkDraft !== null && !needsLinkTools && (
          <motion.div key="link" className="import-decoder" {...reveal}>
            <div className="import-decoder-inner">
              <div className="import-link-row">
                <input
                  className="input"
                  type="url"
                  autoFocus
                  spellCheck={false}
                  placeholder="https://www.youtube.com/watch?v=…"
                  aria-label="Link to a video"
                  value={linkDraft}
                  onChange={(e) => onLinkDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") submit();
                    if (e.key === "Escape") onLinkDraft(null);
                  }}
                />
                <button className="btn btn-primary" onClick={submit} disabled={!linkDraft.trim()}>
                  Transcribe
                </button>
              </div>
              <div className="row-hint" style={{ marginTop: 8 }}>
                Public videos only: Murmur doesn't sign in to sites. The sound is downloaded to this PC, transcribed
                here, then the download is deleted.
              </div>
            </div>
          </motion.div>
        )}
        {needsLinkTools && (
          <motion.div key="link-tools" className="import-decoder" {...reveal}>
            <div className="import-decoder-inner">
              <div className="row-label">
                {linkTools.every((c) => c.installed) ? "The link reader is ready" : "Links need the link reader"}
              </div>
              <div className="row-hint">
                yt-dlp downloads the sound from YouTube and other video sites, and FFmpeg reads it. Murmur downloads
                what's missing once and checks it before use.
              </div>
              <div className="import-decoder-actions">
                <ToolsDownload
                  components={components}
                  tools={linkTools}
                  label={reader?.installed ? "Download decoder" : decoder?.installed ? "Download link reader" : "Download both"}
                  ready={
                    <button className="btn btn-primary" onClick={() => onTranscribeLink(needsLinkTools)}>
                      Transcribe the {siteOf(needsLinkTools)} link
                    </button>
                  }
                />
                <button className="btn" onClick={onDismiss}>
                  Not now
                </button>
              </div>
            </div>
          </motion.div>
        )}
        {needsDecoder && (
          <motion.div key="decoder" className="import-decoder" {...reveal}>
            <div className="import-decoder-inner">
              <div className="row-label">“{fileName(needsDecoder)}” needs the video &amp; audio decoder</div>
              <div className="row-hint">
                FFmpeg reads MP3, M4A, video and other formats on this PC. Murmur downloads it once
                {decoder ? ` (${formatBytes(decoder.sizeBytes)})` : ""} and checks it before using it. WAV files work without it.
              </div>
              <div className="import-decoder-actions">
                <ToolsDownload
                  components={components}
                  tools={decoder ? [decoder] : []}
                  label="Download decoder"
                  ready={
                    <button className="btn btn-primary" onClick={() => onTranscribe(needsDecoder)}>
                      Transcribe {fileName(needsDecoder)}
                    </button>
                  }
                />
                <button className="btn" onClick={onDismiss}>
                  Not now
                </button>
              </div>
            </div>
          </motion.div>
        )}
        {error && (
          <motion.div key="error" {...reveal}>
            <div style={{ padding: "0 20px 16px" }}>
              <div className="inline-error">{error}</div>
              {errorFromLink && reader && (reader.state === "outdated" || isActive(reader.state)) && (
                <div className="import-decoder-progress">
                  {isActive(reader.state) ? (
                    <>
                      <ProgressBar component={reader} />
                      <ComponentChip component={reader} />
                    </>
                  ) : (
                    <button className="btn" onClick={update} disabled={components?.downloading}>
                      <RotateCw size={14} /> Update link reader · {formatBytes(reader.sizeBytes)}
                    </button>
                  )}
                </div>
              )}
              {updateError && (
                <div className="inline-error" style={{ marginTop: 10 }}>
                  {updateError}
                </div>
              )}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

/**
 * The screen while a file or link is transcribed: the same checklist as wrapping up a meeting, with downloading (a
 * link), reading and transcribing first.
 */
export function ImportProgress({
  title,
  sourceUrl,
  local,
  noNotes,
  cloudName,
  notes,
  onCancel,
}: {
  title: string | null;
  /** Set for a link. */
  sourceUrl: string | null;
  local: boolean;
  noNotes: boolean;
  cloudName: string;
  notes: NotesTracked;
  onCancel: () => Promise<void>;
}) {
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const stage = notes.progress?.stage;
  // Until the transcript is complete, stopping discards it; afterwards it only skips speakers and notes.
  const early = !stage || stage === "downloading" || stage === "decoding" || stage === "transcribing";
  const cancel = () => {
    setCancelling(true);
    setError(null);
    onCancel().catch((e) => {
      setCancelling(false);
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
        <div className="eyebrow">{sourceUrl ? `Transcribing a link · ${siteOf(sourceUrl)}` : "Transcribing a file"}</div>
        <div className="finishing-title">{title || (sourceUrl ? "Your video" : "Your file")}</div>
        <div className="row-hint" style={{ marginTop: 6, fontSize: 13 }}>
          {sourceUrl ? "Transcribed on this PC once the sound is downloaded." : "On this PC."} You can keep using Murmur
          in the meantime.
        </div>
        <NotesProgressView
          tracked={notes}
          local={local}
          cloudName={cloudName}
          withSpeakers
          fromFile={!sourceUrl}
          fromLink={!!sourceUrl}
          noNotes={noNotes}
        />
        <button className="btn" style={{ marginTop: 24 }} onClick={cancel} disabled={cancelling}>
          {cancelling ? "Stopping…" : early ? "Cancel" : noNotes ? "Skip the rest" : "Skip notes"}
        </button>
        {early && !cancelling && (
          <div className="row-hint" style={{ marginTop: 8 }}>
            Cancelling now discards this transcript.
          </div>
        )}
        {error && <div className="inline-error" style={{ marginTop: 14 }}>{error}</div>}
      </motion.div>
    </div>
  );
}

/** Shown over the meetings page while a file is dragged over the window. */
export function DropOverlay({ visible }: { visible: boolean }) {
  return (
    <AnimatePresence>
      {visible && (
        <motion.div
          className="drop-overlay"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.12 }}
        >
          <motion.div
            className="drop-target"
            initial={{ scale: 0.96 }}
            animate={{ scale: 1 }}
            transition={{ type: "spring", stiffness: 420, damping: 30 }}
          >
            <FileAudio size={26} />
            <div className="drop-title">Drop to transcribe</div>
            <div className="row-hint">Audio or video file</div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
