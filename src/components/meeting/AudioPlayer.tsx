import { Pause, Play } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type CSSProperties, type RefObject } from "react";
import type { MeetingLine } from "../../lib/api";
import { meetingAudioUrl } from "../../lib/library";
import { clock } from "../../lib/meeting";

const RATES = [1, 1.25, 1.5, 2, 0.75];

/** The last line starting at or before `ms`, if it's still being spoken then. */
function lineAt(lines: MeetingLine[], ms: number): MeetingLine | null {
  let lo = 0;
  let hi = lines.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].startMs <= ms) {
      found = mid;
      lo = mid + 1;
    } else hi = mid - 1;
  }
  const line = found >= 0 ? lines[found] : null;
  return line && ms <= line.endMs + 750 ? line : null;
}

/**
 * The meeting's recording (both sides mixed) with play/pause, a seek bar and speed. The line
 * being played is marked in the transcript straight on the page, so a long transcript isn't
 * re-rendered several times a second.
 */
export function AudioPlayer({
  meetingId,
  durationMs,
  lines,
  audio,
}: {
  meetingId: number;
  durationMs: number;
  lines: MeetingLine[];
  /** Lets the transcript's play buttons start playback from a line. */
  audio: RefObject<HTMLAudioElement | null>;
}) {
  const src = useMemo(() => meetingAudioUrl(meetingId), [meetingId]);
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [length, setLength] = useState(durationMs);
  const [rate, setRate] = useState(1);
  const [failed, setFailed] = useState(false);

  const linesRef = useRef(lines);
  linesRef.current = lines;
  const marked = useRef<Element | null>(null);
  const mark = (ms: number | null) => {
    const line = ms === null ? null : lineAt(linesRef.current, ms);
    const el = line ? document.querySelector(`.transcript [data-line-id="${line.id}"]`) : null;
    if (el === marked.current) return;
    marked.current?.removeAttribute("data-playing");
    el?.setAttribute("data-playing", "");
    marked.current = el;
  };
  useEffect(() => () => mark(null), []);

  const toggle = () => {
    const a = audio.current;
    if (!a) return;
    if (a.paused) a.play().catch(() => setFailed(true));
    else a.pause();
  };

  const progress = length > 0 ? Math.min(1, time / length) : 0;

  return (
    <div className="player" data-failed={failed || undefined}>
      <audio
        ref={audio}
        src={src}
        preload="metadata"
        onPlay={() => {
          setPlaying(true);
          setFailed(false);
        }}
        onPause={() => setPlaying(false)}
        onEnded={() => mark(null)}
        onLoadedMetadata={(e) => Number.isFinite(e.currentTarget.duration) && setLength(e.currentTarget.duration * 1000)}
        onTimeUpdate={(e) => {
          const ms = e.currentTarget.currentTime * 1000;
          setTime(ms);
          mark(e.currentTarget.paused && ms === 0 ? null : ms);
        }}
        onError={() => setFailed(true)}
      />
      <button className="player-play" onClick={toggle} aria-label={playing ? "Pause" : "Play recording"} title={playing ? "Pause" : "Play recording"}>
        {playing ? <Pause size={15} fill="currentColor" /> : <Play size={15} fill="currentColor" />}
      </button>
      {failed ? (
        <span className="player-error">Couldn't play the recording.</span>
      ) : (
        <>
          <span className="player-time tabular">{clock(time)}</span>
          <input
            className="player-seek"
            type="range"
            min={0}
            max={Math.max(1, Math.round(length))}
            step={250}
            value={Math.round(time)}
            aria-label="Position in the recording"
            style={{ "--progress": progress } as CSSProperties}
            onChange={(e) => {
              const ms = Number(e.target.value);
              setTime(ms);
              if (audio.current) audio.current.currentTime = ms / 1000;
            }}
          />
          <span className="player-time tabular">{clock(length)}</span>
          <button
            className="player-rate tabular"
            title="Playback speed"
            aria-label={`Playback speed ${rate}×`}
            onClick={() => {
              const next = RATES[(RATES.indexOf(rate) + 1) % RATES.length];
              setRate(next);
              if (audio.current) audio.current.playbackRate = next;
            }}
          >
            {rate}×
          </button>
        </>
      )}
    </div>
  );
}
