//! Search over meetings (titles, notes, transcript lines) and dictation history.
//!
//! SQLite FTS5 with the trigram tokenizer: it matches any part of a word, ignores case and
//! works for Japanese, which has no spaces between words. The indexes are "external
//! content" tables kept in sync by triggers, so every write path (including ones added
//! later) updates them without code here. Terms shorter than three characters can't use a
//! trigram index, so those searches (and databases without the index) scan with LIKE.
//!
//! All user input goes in as bound parameters. For MATCH, each term is also quoted as an
//! FTS5 string, so characters like `"`, `*`, `-` or words like OR/NEAR are just text.

use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{params_from_iter, Connection};
use serde::Serialize;

use super::{Entry, MeetingSummary, Store};

/// At most this many terms are searched for; the rest of a pasted paragraph is ignored.
const MAX_TERMS: usize = 8;
/// Longest term kept, in characters.
const MAX_TERM_CHARS: usize = 100;
/// Matches listed under each meeting (the count says how many more there are).
const MATCHES_SHOWN: usize = 5;
const MAX_MEETINGS: usize = 100;
/// Snippet length in characters, and how much comes before the match.
const SNIPPET_CHARS: usize = 150;
const SNIPPET_LEAD: usize = 45;

/// Creates the full-text indexes on first run (and fills them from what's already
/// stored). Returns whether they're usable.
pub(super) fn migrate(conn: &Connection) -> bool {
    match try_migrate(conn) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("search index unavailable, searching without it: {e}");
            false
        }
    }
}

/// One index per table: `(index, table, columns)`.
const INDEXES: [(&str, &str, &[&str]); 3] = [
    ("meeting_lines_fts", "meeting_lines", &["text", "translation"]),
    ("meetings_fts", "meetings", &["title", "notes"]),
    ("history_fts", "history", &["text", "raw_text"]),
];

fn try_migrate(conn: &Connection) -> rusqlite::Result<()> {
    // All or nothing, like the other migrations: a half-made index would never be rebuilt.
    let tx = conn.unchecked_transaction()?;
    for (index, table, columns) in INDEXES {
        let exists = tx
            .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?
            .exists([index])?;
        if exists {
            continue;
        }
        let cols = columns.join(", ");
        let new = columns.iter().map(|c| format!("new.{c}")).collect::<Vec<_>>().join(", ");
        let old = columns.iter().map(|c| format!("old.{c}")).collect::<Vec<_>>().join(", ");
        // Only constant names go into this SQL, never user input.
        tx.execute_batch(&format!(
            "CREATE VIRTUAL TABLE {index} USING fts5({cols}, content='{table}', content_rowid='id', tokenize='trigram');
             CREATE TRIGGER {index}_ai AFTER INSERT ON {table} BEGIN
                INSERT INTO {index}(rowid, {cols}) VALUES (new.id, {new});
             END;
             CREATE TRIGGER {index}_ad AFTER DELETE ON {table} BEGIN
                INSERT INTO {index}({index}, rowid, {cols}) VALUES ('delete', old.id, {old});
             END;
             CREATE TRIGGER {index}_au AFTER UPDATE OF {cols} ON {table} BEGIN
                INSERT INTO {index}({index}, rowid, {cols}) VALUES ('delete', old.id, {old});
                INSERT INTO {index}(rowid, {cols}) VALUES (new.id, {new});
             END;
             INSERT INTO {index}({index}) VALUES ('rebuild');"
        ))?;
    }
    tx.commit()
}

/// The words searched for: split at spaces, without duplicates, capped in number and length.
pub fn terms(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in query.split_whitespace() {
        let word: String = word.chars().filter(|c| !c.is_control()).take(MAX_TERM_CHARS).collect();
        if !word.is_empty() && !out.iter().any(|t| t.to_lowercase() == word.to_lowercase()) {
            out.push(word);
        }
        if out.len() == MAX_TERMS {
            break;
        }
    }
    out
}

/// An FTS5 MATCH expression that finds rows containing every term as plain text: each
/// term becomes a quoted string (`"` doubled inside), joined by spaces (AND).
pub fn fts_query(terms: &[String]) -> String {
    terms.iter().map(|t| format!("\"{}\"", t.replace('"', "\"\""))).collect::<Vec<_>>().join(" ")
}

/// A LIKE pattern for "contains `term`", for use with `ESCAPE '\'`.
pub fn like_pattern(term: &str) -> String {
    let mut out = String::with_capacity(term.len() + 2);
    out.push('%');
    for c in term.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// Trigram search needs at least three characters per term.
fn can_use_index(fts: bool, terms: &[String]) -> bool {
    fts && terms.iter().all(|t| t.chars().count() >= 3)
}

/// `(a LIKE ?1 ESCAPE '\' OR b LIKE ?1 ESCAPE '\') AND (… ?2 …)`: every term in one of the columns.
fn like_where(columns: &[&str], terms: usize) -> String {
    (1..=terms)
        .map(|n| {
            let any = columns.iter().map(|c| format!("{c} LIKE ?{n} ESCAPE '\\'")).collect::<Vec<_>>().join(" OR ");
            format!("({any})")
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Case-folds one character at a time, so positions in the folded text are positions in
/// the original (lowercasing a whole string can change its length).
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn find_folded(hay: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()].iter().zip(needle).all(|(a, b)| fold(*a) == *b))
}

/// Whether `text` contains every term (ignoring case).
pub fn contains_all(text: &str, terms: &[String]) -> bool {
    let hay: Vec<char> = text.chars().collect();
    terms.iter().all(|t| find_folded(&hay, &t.chars().map(fold).collect::<Vec<_>>()).is_some())
}

/// A short, single-line piece of `text` around the first term found, with "…" where it
/// was cut. The UI highlights the terms itself.
pub fn snippet(text: &str, terms: &[String]) -> String {
    let flat: Vec<char> = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    if flat.len() <= SNIPPET_CHARS {
        return flat.into_iter().collect();
    }
    let first = terms
        .iter()
        .filter_map(|t| find_folded(&flat, &t.chars().map(fold).collect::<Vec<_>>()))
        .min()
        .unwrap_or(0);
    let mut start = first.saturating_sub(SNIPPET_LEAD).min(flat.len() - SNIPPET_CHARS);
    // Start at a word when there's one close by.
    if start > 0 {
        if let Some(space) = flat[start..first].iter().position(|c| *c == ' ') {
            start += space + 1;
        }
    }
    let end = (start + SNIPPET_CHARS).min(flat.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&flat[start..end]);
    if end < flat.len() {
        out.push('…');
    }
    out
}

/// Notes are Markdown; search snippets read better without the markup at line starts.
fn plain_notes(notes: &str) -> String {
    notes
        .lines()
        .map(|l| l.trim_start_matches(['#', '-', '*', '>', ' ']).trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchMatch {
    /// "title", "notes" or "line".
    pub kind: &'static str,
    pub line_id: Option<i64>,
    pub start_ms: Option<i64>,
    pub speaker: Option<String>,
    pub snippet: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingHit {
    pub meeting: MeetingSummary,
    /// The first few matches: title, then notes, then transcript lines in order.
    pub matches: Vec<SearchMatch>,
    /// All matches in this meeting.
    pub total: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingSearch {
    /// The terms actually searched for, for highlighting.
    pub terms: Vec<String>,
    pub hits: Vec<MeetingHit>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistorySearch {
    pub terms: Vec<String>,
    pub entries: Vec<Entry>,
}

struct LineRow {
    id: i64,
    meeting_id: i64,
    speaker: Option<String>,
    source: String,
    start_ms: i64,
    text: String,
    translation: Option<String>,
}

impl Store {
    /// Meetings whose title, notes or transcript lines contain every term, newest first.
    /// A line matches when the terms are all in it (or its translation).
    pub fn search_meetings(&self, query: &str) -> Result<MeetingSearch> {
        let terms = terms(query);
        if terms.is_empty() {
            return Ok(MeetingSearch { terms, hits: Vec::new() });
        }
        let indexed = can_use_index(self.fts, &terms);
        let (lines, meetings) = {
            let conn = self.conn.lock();
            let (line_sql, meeting_sql, args): (String, String, Vec<String>) = if indexed {
                (
                    "SELECT l.id, l.meeting_id, l.speaker, l.source, l.start_ms, l.text, l.translation
                     FROM meeting_lines_fts JOIN meeting_lines l ON l.id = meeting_lines_fts.rowid
                     WHERE meeting_lines_fts MATCH ?1 ORDER BY l.meeting_id DESC, l.start_ms, l.id"
                        .into(),
                    "SELECT m.id, m.title, m.notes FROM meetings_fts JOIN meetings m ON m.id = meetings_fts.rowid
                     WHERE meetings_fts MATCH ?1"
                        .into(),
                    vec![fts_query(&terms)],
                )
            } else {
                (
                    format!(
                        "SELECT l.id, l.meeting_id, l.speaker, l.source, l.start_ms, l.text, l.translation
                         FROM meeting_lines l WHERE {} ORDER BY l.meeting_id DESC, l.start_ms, l.id",
                        like_where(&["l.text", "l.translation"], terms.len())
                    ),
                    format!(
                        "SELECT m.id, m.title, m.notes FROM meetings m WHERE {}",
                        like_where(&["m.title", "m.notes"], terms.len())
                    ),
                    terms.iter().map(|t| like_pattern(t)).collect(),
                )
            };
            let lines = conn
                .prepare(&line_sql)?
                .query_map(params_from_iter(&args), |r| {
                    Ok(LineRow {
                        id: r.get(0)?,
                        meeting_id: r.get(1)?,
                        speaker: r.get(2)?,
                        source: r.get(3)?,
                        start_ms: r.get(4)?,
                        text: r.get(5)?,
                        translation: r.get(6)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let meetings = conn
                .prepare(&meeting_sql)?
                .query_map(params_from_iter(&args), |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            (lines, meetings)
        };

        // Newest meeting first; within one, title, notes, then lines in transcript order.
        let mut found: BTreeMap<std::cmp::Reverse<i64>, Vec<SearchMatch>> = BTreeMap::new();
        for (id, title, notes) in meetings {
            let list = found.entry(std::cmp::Reverse(id)).or_default();
            let notes = notes.map(|n| plain_notes(&n)).unwrap_or_default();
            if contains_all(&title, &terms) {
                list.push(SearchMatch { kind: "title", line_id: None, start_ms: None, speaker: None, snippet: title.clone() });
            }
            // Also when the terms are split between title and notes.
            if !notes.is_empty() && (contains_all(&notes, &terms) || !contains_all(&title, &terms)) {
                list.push(SearchMatch { kind: "notes", line_id: None, start_ms: None, speaker: None, snippet: snippet(&notes, &terms) });
            }
        }
        for line in lines {
            // The translation is shown when the match is only there.
            let shown = match &line.translation {
                Some(t) if !contains_all(&line.text, &terms) && contains_all(t, &terms) => t.as_str(),
                _ => line.text.as_str(),
            };
            let speaker = line.speaker.or_else(|| (line.source == "me").then(|| "You".to_string()));
            found.entry(std::cmp::Reverse(line.meeting_id)).or_default().push(SearchMatch {
                kind: "line",
                line_id: Some(line.id),
                start_ms: Some(line.start_ms),
                speaker,
                snippet: snippet(shown, &terms),
            });
        }

        let mut summaries: std::collections::HashMap<i64, MeetingSummary> =
            self.list_meetings()?.into_iter().map(|m| (m.id, m)).collect();
        let hits = found
            .into_iter()
            .filter_map(|(std::cmp::Reverse(id), mut matches)| {
                let meeting = summaries.remove(&id)?;
                let total = matches.len();
                matches.truncate(MATCHES_SHOWN);
                Some(MeetingHit { meeting, matches, total })
            })
            .filter(|h| h.total > 0)
            .take(MAX_MEETINGS)
            .collect();
        Ok(MeetingSearch { terms, hits })
    }

    /// Dictations whose text (or text before polish) contains every term, newest first.
    pub fn search_history(&self, query: &str, limit: u32) -> Result<HistorySearch> {
        let terms = terms(query);
        if terms.is_empty() {
            return Ok(HistorySearch { terms, entries: Vec::new() });
        }
        const COLUMNS: &str = "h.id, h.created_at, h.text, h.raw_text, h.app, h.duration_ms, h.latency_ms, h.words, h.polished";
        let (sql, mut args): (String, Vec<String>) = if can_use_index(self.fts, &terms) {
            (
                format!(
                    "SELECT {COLUMNS} FROM history_fts JOIN history h ON h.id = history_fts.rowid
                     WHERE history_fts MATCH ?1 ORDER BY h.id DESC LIMIT ?2"
                ),
                vec![fts_query(&terms)],
            )
        } else {
            (
                format!(
                    "SELECT {COLUMNS} FROM history h WHERE {} ORDER BY h.id DESC LIMIT ?{}",
                    like_where(&["h.text", "h.raw_text"], terms.len()),
                    terms.len() + 1
                ),
                terms.iter().map(|t| like_pattern(t)).collect(),
            )
        };
        args.push(limit.to_string());
        let conn = self.conn.lock();
        let entries = conn
            .prepare(&sql)?
            .query_map(params_from_iter(&args), |r| {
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
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(HistorySearch { terms, entries })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{MeetingLine, NewEntry};

    fn t(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn terms_are_split_deduplicated_and_capped() {
        assert_eq!(terms("  budget  Budget review\t"), t(&["budget", "review"]));
        assert_eq!(terms("a b c d e f g h i j").len(), MAX_TERMS);
        assert!(terms("   ").is_empty());
        assert_eq!(terms(&"x".repeat(500))[0].chars().count(), MAX_TERM_CHARS);
    }

    #[test]
    fn fts_terms_are_quoted() {
        assert_eq!(fts_query(&t(&["budget", "review"])), r#""budget" "review""#);
        // Quotes are doubled, so they can't end the string early.
        assert_eq!(fts_query(&t(&[r#"say"hi"#])), r#""say""hi""#);
        // Operators and syntax stay plain text inside the quotes.
        assert_eq!(fts_query(&t(&["OR", "NEAR(a", "col:x*", "-y"])), r#""OR" "NEAR(a" "col:x*" "-y""#);
    }

    #[test]
    fn like_wildcards_are_escaped() {
        assert_eq!(like_pattern("50%"), r"%50\%%");
        assert_eq!(like_pattern("a_b"), r"%a\_b%");
        assert_eq!(like_pattern(r"c:\x"), r"%c:\\x%");
        assert_eq!(like_where(&["a", "b"], 2), r"(a LIKE ?1 ESCAPE '\' OR b LIKE ?1 ESCAPE '\') AND (a LIKE ?2 ESCAPE '\' OR b LIKE ?2 ESCAPE '\')");
    }

    #[test]
    fn snippets_center_on_the_match() {
        let text = format!("{} the budget was approved {}", "word ".repeat(40), "more ".repeat(40));
        let s = snippet(&text, &t(&["BUDGET"]));
        assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
        assert!(s.contains("budget was approved"), "{s}");
        assert!(s.chars().count() <= SNIPPET_CHARS + 2);
        assert_eq!(snippet("short\n line", &t(&["line"])), "short line");
        // Characters whose lowercase is longer (İ) don't shift positions.
        assert!(contains_all("İstanbul meeting", &t(&["meeting"])));
    }

    struct TempDb(std::path::PathBuf);
    impl Drop for TempDb {
        fn drop(&mut self) {
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", self.0.display()));
            }
        }
    }

    fn temp_store(name: &str) -> (Store, TempDb) {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("murmur-{name}-{}-{nanos}.sqlite", std::process::id()));
        (Store::open(&path).unwrap(), TempDb(path))
    }

    fn line(meeting_id: i64, start_ms: i64, text: &str) -> MeetingLine {
        MeetingLine {
            id: 0,
            meeting_id,
            source: "them".into(),
            speaker: Some("Guest".into()),
            start_ms,
            end_ms: start_ms + 1000,
            text: text.into(),
            translation: None,
            language: None,
            voice: None,
            manual: false,
        }
    }

    #[test]
    fn meeting_search_follows_edits_and_deletes() {
        let (store, _db) = temp_store("search");
        assert!(store.fts, "FTS5 with trigram should be in the bundled SQLite");
        let m = store.create_meeting("Weekly sync", "en", false).unwrap();
        let mut a = line(m.id, 0, "Let's talk about the Budget for Q3.");
        let mut b = line(m.id, 5000, "サンプルの予算について話しましょう");
        store.add_line(&mut a).unwrap();
        store.add_line(&mut b).unwrap();
        store.set_notes(m.id, "## Decisions\n- Budget approved at 100% of ask", false).unwrap();

        let r = store.search_meetings("budget").unwrap();
        assert_eq!(r.hits.len(), 1);
        assert_eq!(r.hits[0].total, 2);
        assert_eq!(r.hits[0].matches[0].kind, "notes");
        assert_eq!(r.hits[0].matches[1].line_id, Some(a.id));

        // Japanese has no spaces; trigram still finds a word inside the sentence.
        assert_eq!(store.search_meetings("予算について").unwrap().hits[0].matches[0].line_id, Some(b.id));
        // Short terms go through LIKE; wildcards in them are literal.
        assert_eq!(store.search_meetings("Q3").unwrap().hits.len(), 1);
        assert_eq!(store.search_meetings("100%").unwrap().hits.len(), 1);
        assert!(store.search_meetings("%").unwrap().hits[0].matches.iter().all(|x| x.kind == "notes"));
        assert!(store.search_meetings("_").unwrap().hits.is_empty());
        // Query syntax is just text: no error, no match-everything.
        for q in [r#"""#, r#"budget" OR "x"#, "NEAR(budget", "budget*", "-budget", "title:sync", "'; DROP TABLE meetings; --"] {
            let r = store.search_meetings(q).unwrap();
            assert!(r.hits.iter().all(|h| h.total <= 1), "{q}");
        }
        assert_eq!(store.search_meetings("weekly").unwrap().hits[0].matches[0].kind, "title");

        // Edits and deletes keep the index in step (triggers).
        store.edit_line(m.id, a.id, "Let's talk about hiring.").unwrap();
        assert_eq!(store.search_meetings("budget").unwrap().hits[0].total, 1);
        assert_eq!(store.search_meetings("hiring").unwrap().hits[0].matches[0].line_id, Some(a.id));
        store.rename_meeting(m.id, "Planning").unwrap();
        assert!(store.search_meetings("weekly").unwrap().hits.is_empty());
        store.delete_meeting(m.id).unwrap();
        assert!(store.search_meetings("hiring").unwrap().hits.is_empty());
        assert!(store.search_meetings("budget").unwrap().hits.is_empty());
    }

    #[test]
    fn history_search_matches_text_and_original() {
        let (store, _db) = temp_store("history");
        fn entry<'a>(text: &'a str, raw: &'a str) -> NewEntry<'a> {
            NewEntry { text, raw_text: raw, app: "Notepad", duration_ms: 1000, latency_ms: 300, polished: text != raw }
        }
        store.insert(&entry("Send the invoice to the GitHub team.", "send the invoice to the get hub team")).unwrap();
        store.insert(&entry("Lunch at noon", "Lunch at noon")).unwrap();
        assert_eq!(store.search_history("invoice github", 50).unwrap().entries.len(), 1);
        assert_eq!(store.search_history("get", 50).unwrap().entries.len(), 1);
        assert_eq!(store.search_history("at", 50).unwrap().entries.len(), 1);
        assert!(store.search_history("dinner", 50).unwrap().entries.is_empty());
        let id = store.search_history("lunch", 50).unwrap().entries[0].id;
        store.delete(id).unwrap();
        assert!(store.search_history("lunch", 50).unwrap().entries.is_empty());
    }
}
