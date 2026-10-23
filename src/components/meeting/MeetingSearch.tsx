import { motion } from "motion/react";
import { NotebookText } from "lucide-react";
import { useEffect, useState } from "react";
import { library, useDebounced, type MeetingFocus, type MeetingSearch } from "../../lib/library";
import { clock, meetingDate } from "../../lib/meeting";
import { Highlight } from "../search";

const spring = { type: "spring", stiffness: 380, damping: 32 } as const;

/**
 * Meetings whose title, notes or transcript mention the query, with the matching lines.
 * Clicking a line opens the meeting's transcript at that line.
 */
export function MeetingSearchResults({
  query,
  onOpen,
}: {
  query: string;
  onOpen: (id: number, focus: MeetingFocus) => void;
}) {
  const settled = useDebounced(query.trim(), 160);
  const [result, setResult] = useState<MeetingSearch | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!settled) return;
    let current = true;
    library
      .searchMeetings(settled)
      .then((r) => {
        if (!current) return;
        setResult(r);
        setError(null);
      })
      .catch((e) => current && setError(String(e)));
    return () => {
      current = false;
    };
  }, [settled]);

  if (error) return <div className="inline-error">{error}</div>;
  // Keep showing the last results while the next search runs, so the list doesn't flash.
  if (!result) return null;
  if (!result.hits.length) {
    return (
      <div className="card empty">
        <div className="empty-title">No meetings mention “{settled}”</div>
        <div style={{ marginTop: 6 }}>Titles, notes and transcripts are all searched.</div>
      </div>
    );
  }

  const { terms } = result;
  return (
    <div className="card meeting-list search-results">
      {result.hits.map((hit, i) => {
        const { meeting } = hit;
        const lines = hit.matches.filter((m) => m.kind !== "title");
        const more = hit.total - hit.matches.length;
        return (
          <motion.div
            key={meeting.id}
            className="search-hit"
            initial={{ opacity: 0, y: 4 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ ...spring, delay: Math.min(i, 8) * 0.02 }}
          >
            <button className="search-hit-head" onClick={() => onOpen(meeting.id, { query: settled })}>
              <span className="meeting-row-title">
                <span className="truncate">
                  <Highlight text={meeting.title || "Untitled meeting"} terms={terms} />
                </span>
              </span>
              <span className="meeting-meta tabular">
                <span>{meetingDate(meeting.startedAt)}</span>
                <span>
                  {hit.total} {hit.total === 1 ? "match" : "matches"}
                </span>
              </span>
            </button>
            {lines.map((m, j) => (
              <button
                key={m.lineId ?? `${m.kind}-${j}`}
                className="search-match"
                onClick={() =>
                  onOpen(meeting.id, m.kind === "line" && m.lineId !== null ? { query: settled, lineId: m.lineId } : { query: settled, tab: "notes" })
                }
              >
                <span className="search-match-when tabular">
                  {m.kind === "line" ? clock(m.startMs ?? 0) : <NotebookText size={13} aria-label="Notes" />}
                </span>
                <span className="search-match-text">
                  {m.kind === "line" && m.speaker && <span className="search-match-speaker">{m.speaker}</span>}
                  <Highlight text={m.snippet} terms={terms} />
                </span>
              </button>
            ))}
            {more > 0 && (
              <button className="search-more" onClick={() => onOpen(meeting.id, { query: settled, tab: "transcript" })}>
                {more} more in this meeting
              </button>
            )}
          </motion.div>
        );
      })}
    </div>
  );
}
