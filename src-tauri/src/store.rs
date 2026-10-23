//! Local dictation history in SQLite.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::Result;
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

mod migrate;
mod search;
mod voices;
pub use migrate::{move_to_local, MOVED_SUFFIX};
pub use search::{HistorySearch, MeetingSearch};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: i64,
    pub created_at: String,
    pub text: String,
    pub raw_text: String,
    pub app: String,
    pub duration_ms: i64,
    pub latency_ms: i64,
    pub words: i64,
    pub polished: bool,
}

pub struct NewEntry<'a> {
    pub text: &'a str,
    pub raw_text: &'a str,
    pub app: &'a str,
    pub duration_ms: i64,
    pub latency_ms: i64,
    pub polished: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub words_today: i64,
    pub words_total: i64,
    pub dictations: i64,
    pub avg_wpm: f64,
    pub avg_latency_ms: f64,
}

pub struct Store {
    conn: Mutex<Connection>,
    /// The full-text index exists (see `search`); otherwise searches scan.
    fts: bool,
}

/// Whitespace words, or characters for scripts written without spaces.
pub fn count_words(text: &str) -> i64 {
    let spaced = text.split_whitespace().count() as i64;
    let cjk = text
        .chars()
        .filter(|c| matches!(*c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF))
        .count() as i64;
    if cjk > spaced { cjk } else { spaced }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                text TEXT NOT NULL,
                raw_text TEXT NOT NULL,
                app TEXT NOT NULL DEFAULT '',
                duration_ms INTEGER NOT NULL,
                latency_ms INTEGER NOT NULL,
                words INTEGER NOT NULL,
                polished INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS history_created ON history(created_at);
             CREATE TABLE IF NOT EXISTS meetings (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                started_at TEXT NOT NULL,
                duration_ms INTEGER NOT NULL DEFAULT 0,
                language TEXT NOT NULL,
                translate INTEGER NOT NULL DEFAULT 0,
                notes TEXT
             );
             CREATE TABLE IF NOT EXISTS meeting_lines (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                meeting_id INTEGER NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                source TEXT NOT NULL,
                speaker TEXT,
                start_ms INTEGER NOT NULL,
                end_ms INTEGER NOT NULL,
                text TEXT NOT NULL,
                translation TEXT,
                language TEXT
             );
             CREATE INDEX IF NOT EXISTS meeting_lines_meeting ON meeting_lines(meeting_id, start_ms);",
        )?;
        // Added after the first release: where each meeting's audio was saved.
        let has_audio_dir = conn
            .prepare("SELECT 1 FROM pragma_table_info('meetings') WHERE name = 'audio_dir'")?
            .exists([])?;
        if !has_audio_dir {
            conn.execute_batch("ALTER TABLE meetings ADD COLUMN audio_dir TEXT;")?;
        }
        // Added later: the voice the speaker tracking heard on each line (kept
        // apart from the name shown), whether the user set the line's speaker
        // by hand, names given to voices, and notes older than the transcript.
        let has_voice = conn
            .prepare("SELECT 1 FROM pragma_table_info('meeting_lines') WHERE name = 'voice'")?
            .exists([])?;
        if !has_voice {
            // All or nothing, so a failure halfway can't leave a column missing for good.
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE meeting_lines ADD COLUMN voice TEXT;
                 ALTER TABLE meeting_lines ADD COLUMN manual INTEGER NOT NULL DEFAULT 0;
                 UPDATE meeting_lines SET voice = speaker WHERE source = 'them' AND speaker LIKE 'Speaker %';
                 ALTER TABLE meetings ADD COLUMN notes_stale INTEGER NOT NULL DEFAULT 0;
                 COMMIT;",
            )?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meeting_speakers (
                meeting_id INTEGER NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                voice TEXT NOT NULL,
                name TEXT NOT NULL,
                PRIMARY KEY (meeting_id, voice)
             );
             CREATE TABLE IF NOT EXISTS meeting_calendar (
                meeting_id INTEGER PRIMARY KEY REFERENCES meetings(id) ON DELETE CASCADE,
                subject TEXT NOT NULL,
                attendees TEXT NOT NULL
             );",
        )?;
        // Added later: the web page a meeting was transcribed from (link.rs).
        let has_source = conn
            .prepare("SELECT 1 FROM pragma_table_info('meetings') WHERE name = 'source_url'")?
            .exists([])?;
        if !has_source {
            conn.execute_batch("ALTER TABLE meetings ADD COLUMN source_url TEXT;")?;
        }
        voices::migrate(&conn)?;
        let fts = search::migrate(&conn);
        Ok(Self { conn: Mutex::new(conn), fts })
    }

    pub fn insert(&self, e: &NewEntry) -> Result<Entry> {
        let created_at = chrono::Local::now().to_rfc3339();
        let words = count_words(e.text);
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO history (created_at, text, raw_text, app, duration_ms, latency_ms, words, polished)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![created_at, e.text, e.raw_text, e.app, e.duration_ms, e.latency_ms, words, e.polished],
        )?;
        Ok(Entry {
            id: conn.last_insert_rowid(),
            created_at,
            text: e.text.to_string(),
            raw_text: e.raw_text.to_string(),
            app: e.app.to_string(),
            duration_ms: e.duration_ms,
            latency_ms: e.latency_ms,
            words,
            polished: e.polished,
        })
    }

    pub fn list(&self, limit: u32) -> Result<Vec<Entry>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, created_at, text, raw_text, app, duration_ms, latency_ms, words, polished
             FROM history ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |r| {
            Ok(Entry {
                id: r.get(0)?,
                created_at: r.get(1)?,
                text: r.get(2)?,
                raw_text: r.get(3)?,
                app: r.get(4)?,
                duration_ms: r.get(5)?,
                latency_ms: r.get(6)?,
                words: r.get(7)?,
                polished: r.get::<_, i64>(8)? != 0,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn.lock().execute("DELETE FROM history WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn stats(&self) -> Result<Stats> {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let conn = self.conn.lock();
        let (words_total, dictations, total_ms, avg_latency): (i64, i64, i64, f64) = conn.query_row(
            "SELECT COALESCE(SUM(words),0), COUNT(*), COALESCE(SUM(duration_ms),0), COALESCE(AVG(latency_ms),0)
             FROM history",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let words_today: i64 = conn.query_row(
            "SELECT COALESCE(SUM(words),0) FROM history WHERE substr(created_at,1,10) = ?1",
            [today],
            |r| r.get(0),
        )?;
        let avg_wpm = if total_ms > 0 { words_total as f64 / (total_ms as f64 / 60_000.0) } else { 0.0 };
        Ok(Stats { words_today, words_total, dictations, avg_wpm, avg_latency_ms: avg_latency })
    }

    // ---------- Meetings ----------

    pub fn create_meeting(&self, title: &str, language: &str, translate: bool) -> Result<MeetingSummary> {
        let started_at = chrono::Local::now().to_rfc3339();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO meetings (title, started_at, language, translate) VALUES (?1, ?2, ?3, ?4)",
            params![title, started_at, language, translate],
        )?;
        Ok(MeetingSummary {
            id: conn.last_insert_rowid(),
            title: title.to_string(),
            started_at,
            duration_ms: 0,
            line_count: 0,
            language: language.to_string(),
            translate,
            has_notes: false,
            notes_stale: false,
            preview: String::new(),
        })
    }

    pub fn set_audio_dir(&self, id: i64, dir: &str) -> Result<()> {
        self.conn.lock().execute("UPDATE meetings SET audio_dir = ?2 WHERE id = ?1", params![id, dir])?;
        Ok(())
    }

    /// The web page a meeting was transcribed from.
    pub fn set_source_url(&self, id: i64, url: &str) -> Result<()> {
        self.conn.lock().execute("UPDATE meetings SET source_url = ?2 WHERE id = ?1", params![id, url])?;
        Ok(())
    }

    pub fn audio_dir(&self, id: i64) -> Result<Option<String>> {
        Ok(self.conn.lock().query_row("SELECT audio_dir FROM meetings WHERE id = ?1", [id], |r| r.get(0))?)
    }

    pub fn finish_meeting(&self, id: i64, duration_ms: i64) -> Result<()> {
        self.conn.lock().execute("UPDATE meetings SET duration_ms = ?2 WHERE id = ?1", params![id, duration_ms])?;
        Ok(())
    }

    pub fn rename_meeting(&self, id: i64, title: &str) -> Result<()> {
        self.conn.lock().execute("UPDATE meetings SET title = ?2 WHERE id = ?1", params![id, title])?;
        Ok(())
    }

    /// Remembers the calendar event a meeting was recorded for (see calendar.rs).
    pub fn set_meeting_calendar(&self, id: i64, subject: &str, attendees: &[String]) -> Result<()> {
        self.conn.lock().execute(
            "INSERT OR REPLACE INTO meeting_calendar (meeting_id, subject, attendees) VALUES (?1, ?2, ?3)",
            params![id, subject, serde_json::to_string(attendees)?],
        )?;
        Ok(())
    }

    /// Names of the people invited to the meeting's calendar event; empty without one.
    pub fn meeting_attendees(&self, id: i64) -> Result<Vec<String>> {
        let json: Option<String> = self
            .conn
            .lock()
            .query_row("SELECT attendees FROM meeting_calendar WHERE meeting_id = ?1", [id], |r| r.get(0))
            .optional()?;
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default())
    }

    /// Stores notes. `stale`: the transcript changed while they were written.
    pub fn set_notes(&self, id: i64, notes: &str, stale: bool) -> Result<()> {
        self.conn
            .lock()
            .execute("UPDATE meetings SET notes = ?2, notes_stale = ?3 WHERE id = ?1", params![id, notes, stale])?;
        Ok(())
    }

    /// The transcript changed after its notes were written.
    fn mark_notes_stale(conn: &Connection, id: i64) -> Result<()> {
        conn.execute("UPDATE meetings SET notes_stale = 1 WHERE id = ?1 AND notes IS NOT NULL AND notes != ''", [id])?;
        Ok(())
    }

    /// Returns whether the meeting existed.
    pub fn delete_meeting(&self, id: i64) -> Result<bool> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM meeting_speakers WHERE meeting_id = ?1", [id])?;
        conn.execute("DELETE FROM meeting_calendar WHERE meeting_id = ?1", [id])?;
        conn.execute("DELETE FROM meeting_recognised WHERE meeting_id = ?1", [id])?;
        conn.execute("DELETE FROM meeting_lines WHERE meeting_id = ?1", [id])?;
        Ok(conn.execute("DELETE FROM meetings WHERE id = ?1", [id])? > 0)
    }

    /// Every meeting's id, for Start fresh (erase.rs).
    pub fn meeting_ids(&self) -> Result<Vec<i64>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT id FROM meetings ORDER BY id")?;
        let ids = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
        Ok(ids)
    }

    pub fn list_meetings(&self) -> Result<Vec<MeetingSummary>> {
        self.summaries(None)
    }

    /// All meetings newest first, or just `only`.
    fn summaries(&self, only: Option<i64>) -> Result<Vec<MeetingSummary>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT m.id, m.title, m.started_at, m.duration_ms, m.language, m.translate, m.notes,
                    (SELECT COUNT(*) FROM meeting_lines l WHERE l.meeting_id = m.id),
                    (SELECT group_concat(text, ' ') FROM
                        (SELECT text FROM meeting_lines l WHERE l.meeting_id = m.id ORDER BY start_ms LIMIT 4)),
                    m.notes_stale
             FROM meetings m WHERE ?1 IS NULL OR m.id = ?1 ORDER BY m.id DESC",
        )?;
        let rows = stmt.query_map([only], |r| {
            let notes: Option<String> = r.get(6)?;
            let transcript: Option<String> = r.get(8)?;
            Ok(MeetingSummary {
                id: r.get(0)?,
                title: r.get(1)?,
                started_at: r.get(2)?,
                duration_ms: r.get(3)?,
                language: r.get(4)?,
                translate: r.get::<_, i64>(5)? != 0,
                has_notes: notes.as_deref().is_some_and(|n| !n.is_empty()),
                notes_stale: r.get::<_, i64>(9)? != 0,
                line_count: r.get(7)?,
                preview: preview(notes.as_deref().or(transcript.as_deref()).unwrap_or("")),
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn meeting(&self, id: i64) -> Result<MeetingDetail> {
        let summary = self
            .summaries(Some(id))?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("Meeting not found"))?;
        let conn = self.conn.lock();
        let (notes, source_url): (Option<String>, Option<String>) =
            conn.query_row("SELECT notes, source_url FROM meetings WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        drop(conn);
        let mut recognised: Vec<String> = self.recognised_names(id)?.into_iter().collect();
        recognised.sort();
        Ok(MeetingDetail { meeting: summary, lines: self.lines(id)?, notes, source_url, recognised })
    }

    pub fn lines(&self, meeting_id: i64) -> Result<Vec<MeetingLine>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, meeting_id, source, speaker, start_ms, end_ms, text, translation, language, voice, manual
             FROM meeting_lines WHERE meeting_id = ?1 ORDER BY start_ms, id",
        )?;
        let rows = stmt.query_map([meeting_id], |r| {
            Ok(MeetingLine {
                id: r.get(0)?,
                meeting_id: r.get(1)?,
                source: r.get(2)?,
                speaker: r.get(3)?,
                start_ms: r.get(4)?,
                end_ms: r.get(5)?,
                text: r.get(6)?,
                translation: r.get(7)?,
                language: r.get(8)?,
                voice: r.get(9)?,
                manual: r.get::<_, i64>(10)? != 0,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Saves a new line and fills in its id. A voice the user already named
    /// gets that name, so a rename carries on to lines heard afterwards.
    pub fn add_line(&self, line: &mut MeetingLine) -> Result<()> {
        let conn = self.conn.lock();
        if let Some(voice) = &line.voice {
            let name: Option<String> = conn
                .query_row(
                    "SELECT name FROM meeting_speakers WHERE meeting_id = ?1 AND voice = ?2",
                    params![line.meeting_id, voice],
                    |r| r.get(0),
                )
                .optional()?;
            if name.is_some() {
                line.speaker = name;
            }
        }
        conn.execute(
            "INSERT INTO meeting_lines (meeting_id, source, speaker, start_ms, end_ms, text, translation, language, voice, manual)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                line.meeting_id,
                line.source,
                line.speaker,
                line.start_ms,
                line.end_ms,
                line.text,
                line.translation,
                line.language,
                line.voice,
                line.manual
            ],
        )?;
        line.id = conn.last_insert_rowid();
        Ok(())
    }

    /// Stores a translation of `source`, unless the line's text has changed
    /// since (the user edited it). Returns whether it was stored.
    pub fn set_translation(&self, line_id: i64, source: &str, translation: &str) -> Result<bool> {
        let n = self.conn.lock().execute(
            "UPDATE meeting_lines SET translation = ?3 WHERE id = ?1 AND text = ?2",
            params![line_id, source, translation],
        )?;
        Ok(n > 0)
    }

    /// Applies the speaker pass's labels in one go: `(line, voice, speaker it
    /// had when planned, new speaker)`. Lines the user changed since are
    /// skipped. Returns the ids that changed.
    pub fn apply_relabel(&self, meeting_id: i64, changes: &[(i64, &str, Option<&str>, &str)]) -> Result<Vec<i64>> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let mut changed = Vec::new();
        for &(id, voice, was, speaker) in changes {
            let n = tx.execute(
                "UPDATE meeting_lines SET voice = ?3, speaker = ?5
                 WHERE id = ?1 AND meeting_id = ?2 AND manual = 0 AND speaker IS ?4",
                params![id, meeting_id, voice, was, speaker],
            )?;
            if n > 0 {
                changed.push(id);
            }
        }
        if !changed.is_empty() {
            Self::mark_notes_stale(&tx, meeting_id)?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Records names for voices (after the speaker pass relabels them).
    pub fn set_speaker_names(&self, meeting_id: i64, names: &HashMap<String, String>) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        for (voice, name) in names {
            tx.execute(
                "INSERT INTO meeting_speakers (meeting_id, voice, name) VALUES (?1, ?2, ?3)
                 ON CONFLICT (meeting_id, voice) DO UPDATE SET name = excluded.name",
                params![meeting_id, voice, name],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Renames a speaker across a meeting, including lines still to come from
    /// the same voices. Renaming to a name already in use merges the two.
    /// Returns the ids of the changed lines.
    pub fn rename_speaker(&self, meeting_id: i64, from: &str, to: &str) -> Result<Vec<i64>> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let (ids, voices) = {
            let mut stmt = tx.prepare("SELECT id, voice, manual FROM meeting_lines WHERE meeting_id = ?1 AND speaker = ?2")?;
            let rows = stmt.query_map(params![meeting_id, from], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)? != 0))
            })?;
            let rows = rows.collect::<Result<Vec<_>, _>>()?;
            let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
            // Lines moved by hand to this speaker say nothing about their voice.
            let voices: HashSet<String> = rows.into_iter().filter(|r| !r.2).filter_map(|r| r.1).collect();
            (ids, voices)
        };
        tx.execute(
            "UPDATE meeting_lines SET speaker = ?3 WHERE meeting_id = ?1 AND speaker = ?2",
            params![meeting_id, from, to],
        )?;
        tx.execute("UPDATE meeting_speakers SET name = ?3 WHERE meeting_id = ?1 AND name = ?2", params![meeting_id, from, to])?;
        Self::drop_recognised(&tx, meeting_id, from)?;
        for voice in voices {
            tx.execute(
                "INSERT INTO meeting_speakers (meeting_id, voice, name) VALUES (?1, ?2, ?3)
                 ON CONFLICT (meeting_id, voice) DO UPDATE SET name = excluded.name",
                params![meeting_id, voice, to],
            )?;
        }
        Self::mark_notes_stale(&tx, meeting_id)?;
        tx.commit()?;
        Ok(ids)
    }

    /// Credits these lines to `speaker`. `manual`: the user's choice for these
    /// lines only (the speaker pass keeps it). Otherwise (an undo) `speaker`
    /// is what their voices are called again, for lines still to come too.
    /// Returns the ids that belong to the meeting.
    pub fn set_line_speaker(&self, meeting_id: i64, ids: &[i64], speaker: &str, manual: bool) -> Result<Vec<i64>> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let mut changed = Vec::new();
        for &id in ids {
            let n = tx.execute(
                "UPDATE meeting_lines SET speaker = ?3, manual = ?4 WHERE id = ?1 AND meeting_id = ?2",
                params![id, meeting_id, speaker, manual],
            )?;
            if n > 0 {
                changed.push(id);
            }
            if !manual {
                tx.execute(
                    "INSERT INTO meeting_speakers (meeting_id, voice, name)
                     SELECT meeting_id, voice, ?3 FROM meeting_lines WHERE id = ?1 AND meeting_id = ?2 AND voice IS NOT NULL
                     ON CONFLICT (meeting_id, voice) DO UPDATE SET name = excluded.name",
                    params![id, meeting_id, speaker],
                )?;
            }
        }
        // A voice not named yet whose every line now carries this name is that person: the
        // speaker tracking often hears one person as a few voices. Its new lines get the name.
        tx.execute(
            "INSERT OR IGNORE INTO meeting_speakers (meeting_id, voice, name)
             SELECT DISTINCT l.meeting_id, l.voice, ?2 FROM meeting_lines l
             WHERE l.meeting_id = ?1 AND l.voice IS NOT NULL AND l.speaker = ?2
               AND l.voice NOT IN (SELECT voice FROM meeting_speakers WHERE meeting_id = ?1)
               AND NOT EXISTS (SELECT 1 FROM meeting_lines o
                               WHERE o.meeting_id = ?1 AND o.voice = l.voice AND o.speaker IS NOT ?2)",
            params![meeting_id, speaker],
        )?;
        Self::mark_notes_stale(&tx, meeting_id)?;
        tx.commit()?;
        Ok(changed)
    }

    /// Replaces a line's text. Its translation no longer matches, so it's
    /// cleared. Returns the line as it is now.
    pub fn edit_line(&self, meeting_id: i64, id: i64, text: &str) -> Result<MeetingLine> {
        {
            let conn = self.conn.lock();
            let n = conn.execute(
                "UPDATE meeting_lines SET text = ?3, translation = NULL WHERE id = ?1 AND meeting_id = ?2",
                params![id, meeting_id, text],
            )?;
            if n == 0 {
                anyhow::bail!("That line no longer exists");
            }
            Self::mark_notes_stale(&conn, meeting_id)?;
        }
        self.lines(meeting_id)?
            .into_iter()
            .find(|l| l.id == id)
            .ok_or_else(|| anyhow::anyhow!("That line no longer exists"))
    }
}

fn preview(text: &str) -> String {
    let flat: String = text
        .lines()
        .map(|l| l.trim_start_matches(['#', '-', '*', ' ']).trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() > 140 {
        flat.chars().take(139).collect::<String>() + "…"
    } else {
        flat
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingSummary {
    pub id: i64,
    pub title: String,
    pub started_at: String,
    pub duration_ms: i64,
    pub line_count: i64,
    pub language: String,
    pub translate: bool,
    pub has_notes: bool,
    /// The transcript was edited after the notes were written.
    pub notes_stale: bool,
    pub preview: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingLine {
    pub id: i64,
    pub meeting_id: i64,
    pub source: String,
    pub speaker: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub translation: Option<String>,
    pub language: Option<String>,
    /// The speaker tracking's own label ("Speaker 3") for a "them" line; the
    /// shown `speaker` is the name given to that voice, if any.
    #[serde(skip)]
    pub voice: Option<String>,
    /// The user chose this line's speaker; the speaker pass leaves it alone.
    pub manual: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingDetail {
    pub meeting: MeetingSummary,
    pub lines: Vec<MeetingLine>,
    pub notes: Option<String>,
    /// The web page it was transcribed from, for a meeting made from a link.
    pub source_url: Option<String>,
    /// Speaker names Murmur filled in by recognising a remembered voice.
    pub recognised: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(meeting_id: i64, start_s: i64, voice: &str) -> MeetingLine {
        MeetingLine {
            id: 0,
            meeting_id,
            source: "them".into(),
            speaker: Some(voice.into()),
            start_ms: start_s * 1000,
            end_ms: start_s * 1000 + 900,
            text: "hello".into(),
            translation: None,
            language: None,
            voice: Some(voice.into()),
            manual: false,
        }
    }

    #[test]
    fn naming_all_of_a_voice_carries_on_to_new_lines() {
        let path = std::env::temp_dir().join(format!("murmur-store-test-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        let id = store.create_meeting("t", "en", false).unwrap().id;
        let add = |start: i64, voice: &str| {
            let mut l = line(id, start, voice);
            store.add_line(&mut l).unwrap();
            l.id
        };
        let a = add(1, "Speaker 3");
        let b = add(2, "Speaker 3");
        let c = add(3, "Speaker 7");
        let d = add(4, "Speaker 7");
        // Both lines of Speaker 3 named Host: Speaker 3 is Host from now on.
        store.set_line_speaker(id, &[a, b], "Host", true).unwrap();
        // Only one of Speaker 7's lines moved: Speaker 7 stays unnamed.
        store.set_line_speaker(id, &[c], "Host", true).unwrap();
        let mut next3 = line(id, 5, "Speaker 3");
        store.add_line(&mut next3).unwrap();
        let mut next7 = line(id, 6, "Speaker 7");
        store.add_line(&mut next7).unwrap();
        assert_eq!(next3.speaker.as_deref(), Some("Host"));
        assert_eq!(next7.speaker.as_deref(), Some("Speaker 7"));
        let _ = d;
        drop(store);
        let _ = std::fs::remove_file(&path);
    }
}
