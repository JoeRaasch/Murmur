//! Remembered voices in the database (see voices.rs for how they're learned
//! and used).
//!
//! - `voice_prints`: what each meeting taught about each person, one row per
//!   person per meeting. A person's print mixes their rows, so re-learning a
//!   meeting after a correction replaces only that meeting's part. Rows stay
//!   when a meeting is deleted: the person is still remembered.
//! - `voice_forgotten`: people the user told Murmur to forget, per meeting they
//!   were learned from, so re-learning that meeting doesn't bring them back.
//! - `voice_aliases`: people renamed in Settings ("Organiser" → "Organizer"), so a
//!   meeting whose lines still say the old name teaches the new one.
//! - `meeting_recognised`: names Murmur gave in a meeting by recognising a
//!   voice. They teach nothing until the user confirms them.
//! - `voice_learned`: meetings already learned from, so past meetings are
//!   learned once after an update.
//!
//! Names compare without regard to case ("host" is Host).

use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

use super::Store;
use crate::voices::{self, Learned, Print, RememberedVoice};

pub(super) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS voice_prints (
            name TEXT NOT NULL COLLATE NOCASE,
            meeting_id INTEGER NOT NULL,
            embedding BLOB NOT NULL,
            clips INTEGER NOT NULL,
            speech_ms INTEGER NOT NULL,
            updated_at TEXT NOT NULL,
            PRIMARY KEY (name, meeting_id)
         );
         CREATE TABLE IF NOT EXISTS voice_forgotten (
            name TEXT NOT NULL COLLATE NOCASE,
            meeting_id INTEGER NOT NULL,
            PRIMARY KEY (name, meeting_id)
         );
         CREATE TABLE IF NOT EXISTS meeting_recognised (
            meeting_id INTEGER NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
            name TEXT NOT NULL COLLATE NOCASE,
            score REAL NOT NULL,
            PRIMARY KEY (meeting_id, name)
         );
         CREATE TABLE IF NOT EXISTS voice_aliases (
            name TEXT PRIMARY KEY COLLATE NOCASE,
            now_called TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS voice_learned (
            meeting_id INTEGER PRIMARY KEY
         );",
    )
}

fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn from_blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

impl Store {
    /// Everyone remembered, each with their print mixed from all their meetings.
    pub fn voice_prints(&self) -> Result<Vec<Print>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT name, embedding, clips FROM voice_prints ORDER BY name, meeting_id")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, from_blob(&r.get::<_, Vec<u8>>(1)?), r.get::<_, i64>(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut people: Vec<(String, Vec<(Vec<f32>, usize)>)> = Vec::new();
        for (name, embedding, clips) in rows {
            match people.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                Some((_, parts)) => parts.push((embedding, clips.max(0) as usize)),
                None => people.push((name, vec![(embedding, clips.max(0) as usize)])),
            }
        }
        Ok(people
            .into_iter()
            .filter_map(|(name, parts)| voices::combine(&parts).map(|embedding| Print { name, embedding }))
            .collect())
    }

    /// Everyone remembered, for Settings, by name.
    pub fn remembered_voices(&self) -> Result<Vec<RememberedVoice>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT name, COUNT(*), SUM(speech_ms) / 1000, MAX(updated_at) FROM voice_prints
             GROUP BY name ORDER BY name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(RememberedVoice { name: r.get(0)?, meetings: r.get(1)?, seconds: r.get(2)?, updated_at: r.get(3)? })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Replaces what meeting `id` taught with `learned`.
    pub fn set_meeting_voices(&self, id: i64, learned: &[Learned]) -> Result<()> {
        let now = chrono::Local::now().to_rfc3339();
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM voice_prints WHERE meeting_id = ?1", [id])?;
        for l in learned {
            let name: String = tx
                .query_row("SELECT now_called FROM voice_aliases WHERE name = ?1", [&l.name], |r| r.get(0))
                .optional()?
                .unwrap_or_else(|| l.name.clone());
            // Two spellings of one person in a meeting: the one with more to learn from wins.
            tx.execute(
                "INSERT INTO voice_prints (name, meeting_id, embedding, clips, speech_ms, updated_at)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6
                 WHERE NOT EXISTS (SELECT 1 FROM voice_forgotten WHERE name IN (?1, ?7) AND meeting_id = ?2)
                 ON CONFLICT (name, meeting_id) DO UPDATE SET embedding = excluded.embedding,
                    clips = excluded.clips, speech_ms = excluded.speech_ms, updated_at = excluded.updated_at
                 WHERE excluded.clips > voice_prints.clips",
                params![name, id, to_blob(&l.embedding), l.clips as i64, l.speech_ms, now, l.name],
            )?;
        }
        tx.execute("INSERT OR IGNORE INTO voice_learned (meeting_id) VALUES (?1)", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn mark_voices_learned(&self, id: i64) -> Result<()> {
        self.conn.lock().execute("INSERT OR IGNORE INTO voice_learned (meeting_id) VALUES (?1)", [id])?;
        Ok(())
    }

    /// Meetings with names in them that haven't been learned from yet, oldest first.
    pub fn meetings_to_learn(&self) -> Result<Vec<i64>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT m.id FROM meetings m
             WHERE m.id NOT IN (SELECT meeting_id FROM voice_learned)
               AND EXISTS (SELECT 1 FROM meeting_lines l WHERE l.meeting_id = m.id AND l.source = 'them'
                           AND l.speaker IS NOT NULL AND l.speaker NOT LIKE 'Speaker %')
             ORDER BY m.id",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Forgets a person: every meeting's part of their print goes, and those
    /// meetings won't teach it again.
    pub fn forget_voice(&self, name: &str) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO voice_forgotten (name, meeting_id) SELECT name, meeting_id FROM voice_prints WHERE name = ?1",
            [name],
        )?;
        tx.execute("DELETE FROM voice_prints WHERE name = ?1", [name])?;
        tx.commit()?;
        Ok(())
    }

    /// Renames a remembered person. Renaming to someone already remembered
    /// merges them (a meeting that taught both keeps the larger part).
    pub fn rename_voice(&self, from: &str, to: &str) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        if from.eq_ignore_ascii_case(to) {
            tx.execute("UPDATE voice_prints SET name = ?2 WHERE name = ?1", params![from, to])?;
        } else {
            tx.execute(
                "DELETE FROM voice_prints AS a WHERE a.name = ?1 AND EXISTS
                    (SELECT 1 FROM voice_prints b WHERE b.name = ?2 AND b.meeting_id = a.meeting_id AND b.clips >= a.clips)",
                params![from, to],
            )?;
            tx.execute(
                "DELETE FROM voice_prints AS b WHERE b.name = ?2 AND EXISTS
                    (SELECT 1 FROM voice_prints a WHERE a.name = ?1 AND a.meeting_id = b.meeting_id)",
                params![from, to],
            )?;
            tx.execute("UPDATE voice_prints SET name = ?2 WHERE name = ?1", params![from, to])?;
        }
        // Meetings whose lines still say the old name teach the new one.
        tx.execute("DELETE FROM voice_aliases WHERE name = ?1", [to])?;
        tx.execute("UPDATE voice_aliases SET now_called = ?2 WHERE now_called = ?1", params![from, to])?;
        tx.execute(
            "INSERT INTO voice_aliases (name, now_called) VALUES (?1, ?2)
             ON CONFLICT (name) DO UPDATE SET now_called = excluded.now_called",
            params![from, to],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Names forgotten for meeting `id`, lowercase.
    pub fn forgotten_voices(&self, id: i64) -> Result<HashSet<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT name FROM voice_forgotten WHERE meeting_id = ?1")?;
        let rows = stmt.query_map([id], |r| r.get::<_, String>(0))?;
        Ok(rows.map(|r| r.map(|n| n.to_lowercase())).collect::<Result<_, _>>()?)
    }

    /// Names Murmur recognised by voice in meeting `id` and the user hasn't confirmed.
    pub fn recognised_names(&self, id: i64) -> Result<HashSet<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT name FROM meeting_recognised WHERE meeting_id = ?1")?;
        let rows = stmt.query_map([id], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The user renamed a speaker in meeting `id`: a recognised name they
    /// renamed away from is no longer in this meeting. (Renaming someone *to*
    /// a recognised name leaves it recognised: the other voice carrying it
    /// hasn't been checked by the user.)
    pub(super) fn drop_recognised(conn: &Connection, id: i64, from: &str) -> Result<()> {
        conn.execute("DELETE FROM meeting_recognised WHERE meeting_id = ?1 AND name = ?2", params![id, from])?;
        Ok(())
    }

    /// A live voice was recognised as `name`: from now on its lines carry the
    /// name, and so do its lines so far that only had the voice's label.
    /// Nothing happens when the user already named that voice, or gave the
    /// name to another voice in this meeting. Returns the lines renamed, or None
    /// when nothing was named.
    pub fn recognise_voice(&self, meeting_id: i64, voice: &str, name: &str, score: f32) -> Result<Option<Vec<i64>>> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let named: Option<String> = tx
            .query_row(
                "SELECT name FROM meeting_speakers WHERE meeting_id = ?1 AND voice = ?2",
                params![meeting_id, voice],
                |r| r.get(0),
            )
            .optional()?;
        let recognised_before: bool = tx
            .prepare("SELECT 1 FROM meeting_recognised WHERE meeting_id = ?1 AND name = ?2")?
            .exists(params![meeting_id, name])?;
        let users_name = !recognised_before
            && tx
                .prepare("SELECT 1 FROM meeting_lines WHERE meeting_id = ?1 AND speaker = ?2 COLLATE NOCASE")?
                .exists(params![meeting_id, name])?;
        if named.is_some() || users_name {
            return Ok(None);
        }
        tx.execute("INSERT INTO meeting_speakers (meeting_id, voice, name) VALUES (?1, ?2, ?3)", params![meeting_id, voice, name])?;
        tx.execute(
            "INSERT INTO meeting_recognised (meeting_id, name, score) VALUES (?1, ?2, ?3)
             ON CONFLICT (meeting_id, name) DO UPDATE SET score = MAX(score, excluded.score)",
            params![meeting_id, name, score],
        )?;
        let ids = {
            let mut stmt = tx.prepare(
                "SELECT id FROM meeting_lines WHERE meeting_id = ?1 AND voice = ?2 AND manual = 0 AND speaker IS ?2",
            )?;
            let rows = stmt.query_map(params![meeting_id, voice], |r| r.get::<_, i64>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        tx.execute(
            "UPDATE meeting_lines SET speaker = ?3 WHERE meeting_id = ?1 AND voice = ?2 AND manual = 0 AND speaker IS ?2",
            params![meeting_id, voice, name],
        )?;
        tx.commit()?;
        Ok(Some(ids))
    }

    /// The speaker pass recognised these names in meeting `id`.
    pub fn add_recognised(&self, id: i64, names: &[(String, f32)]) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        for (name, score) in names {
            tx.execute(
                "INSERT INTO meeting_recognised (meeting_id, name, score) VALUES (?1, ?2, ?3)
                 ON CONFLICT (meeting_id, name) DO UPDATE SET score = MAX(score, excluded.score)",
                params![id, name, score],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::MeetingLine;
    use super::*;

    fn temp_store(tag: &str) -> (Store, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("murmur-voices-{tag}-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        (Store::open(&path).unwrap(), path)
    }

    fn learned(name: &str, v: &[f32], clips: usize) -> Learned {
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        Learned { name: name.into(), embedding: v.iter().map(|x| x / n).collect(), clips, speech_ms: clips as i64 * 5000 }
    }

    fn them(meeting_id: i64, start_s: i64, voice: &str) -> MeetingLine {
        MeetingLine {
            id: 0,
            meeting_id,
            source: "them".into(),
            speaker: Some(voice.into()),
            start_ms: start_s * 1000,
            end_ms: start_s * 1000 + 3000,
            text: "hi".into(),
            translation: None,
            language: None,
            voice: Some(voice.into()),
            manual: false,
        }
    }

    #[test]
    fn prints_mix_meetings_and_relearning_replaces_one() {
        let (store, path) = temp_store("mix");
        store.set_meeting_voices(1, &[learned("Host", &[1.0, 0.0], 10), learned("Guest", &[0.0, 1.0], 10)]).unwrap();
        store.set_meeting_voices(2, &[learned("host", &[1.0, 0.2], 10)]).unwrap();
        let prints = store.voice_prints().unwrap();
        assert_eq!(prints.len(), 2);
        let host = prints.iter().find(|p| p.name == "Host").unwrap();
        assert!(host.embedding[1] > 0.0 && host.embedding[1] < 0.2);
        // Meeting 1 corrected: what was Host there was really Guest.
        store.set_meeting_voices(1, &[learned("Guest", &[0.0, 1.0], 10)]).unwrap();
        let voices = store.remembered_voices().unwrap();
        assert_eq!(voices.iter().map(|v| (v.name.as_str(), v.meetings)).collect::<Vec<_>>(), vec![("Guest", 1), ("host", 1)]);
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn forgotten_people_stay_forgotten_for_those_meetings() {
        let (store, path) = temp_store("forget");
        store.set_meeting_voices(1, &[learned("Host", &[1.0, 0.0], 10)]).unwrap();
        store.forget_voice("host").unwrap();
        assert!(store.voice_prints().unwrap().is_empty());
        store.set_meeting_voices(1, &[learned("Host", &[1.0, 0.0], 10)]).unwrap();
        assert!(store.voice_prints().unwrap().is_empty());
        assert!(store.forgotten_voices(1).unwrap().contains("host"));
        // Named again in a new meeting: remembered again.
        store.set_meeting_voices(2, &[learned("Host", &[1.0, 0.0], 10)]).unwrap();
        assert_eq!(store.voice_prints().unwrap().len(), 1);
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn renaming_a_person_merges_prints() {
        let (store, path) = temp_store("rename");
        store.set_meeting_voices(1, &[learned("Organiser", &[1.0, 0.0], 4)]).unwrap();
        store.set_meeting_voices(2, &[learned("Organizer", &[1.0, 0.1], 10), learned("Organiser", &[1.0, 0.0], 3)]).unwrap();
        store.rename_voice("Organiser", "Organizer").unwrap();
        let voices = store.remembered_voices().unwrap();
        assert_eq!(voices.len(), 1);
        assert_eq!((voices[0].name.as_str(), voices[0].meetings), ("Organizer", 2));
        // Re-learning meeting 1, where lines still say "Organiser", teaches Organizer.
        store.set_meeting_voices(1, &[learned("Organiser", &[1.0, 0.0], 4)]).unwrap();
        let voices = store.remembered_voices().unwrap();
        assert_eq!((voices.len(), voices[0].name.as_str(), voices[0].meetings), (1, "Organizer", 2));
        // And back again.
        store.rename_voice("Organizer", "Organiser").unwrap();
        store.set_meeting_voices(2, &[learned("Organizer", &[1.0, 0.1], 10)]).unwrap();
        let voices = store.remembered_voices().unwrap();
        assert_eq!((voices.len(), voices[0].name.as_str(), voices[0].meetings), (1, "Organiser", 2));
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_recognised_voice_names_its_lines_but_never_overrides_the_user() {
        let (store, path) = temp_store("recognise");
        let id = store.create_meeting("t", "en", false).unwrap().id;
        let mut a = them(id, 1, "Speaker 1");
        store.add_line(&mut a).unwrap();
        let mut b = them(id, 2, "Speaker 2");
        store.add_line(&mut b).unwrap();
        // The user calls Speaker 2 "Guest".
        store.rename_speaker(id, "Speaker 2", "Guest").unwrap();
        // Speaker 1 recognised as Host: its line so far and its next lines say Host.
        assert_eq!(store.recognise_voice(id, "Speaker 1", "Host", 0.8).unwrap(), Some(vec![a.id]));
        let mut c = them(id, 3, "Speaker 1");
        store.add_line(&mut c).unwrap();
        assert_eq!(c.speaker.as_deref(), Some("Host"));
        assert!(store.recognised_names(id).unwrap().contains("Host"));
        // Speaker 2 is already Guest; Speaker 3 can't take the user's "Guest".
        assert!(store.recognise_voice(id, "Speaker 2", "Host", 0.9).unwrap().is_none());
        let mut d = them(id, 4, "Speaker 3");
        store.add_line(&mut d).unwrap();
        assert!(store.recognise_voice(id, "Speaker 3", "guest", 0.9).unwrap().is_none());
        // The user corrects Host to Moderator: Host is no longer a recognised name here.
        store.rename_speaker(id, "Host", "Moderator").unwrap();
        assert!(store.recognised_names(id).unwrap().is_empty());
        drop(store);
        let _ = std::fs::remove_file(&path);
    }
}
