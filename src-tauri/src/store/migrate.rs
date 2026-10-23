//! Moving the database out of the roaming profile. Older versions kept
//! murmur.sqlite in %APPDATA% (Roaming), which a domain's roaming profile
//! copies to a server at every sign-out. It now lives in %LOCALAPPDATA%.
//! The move copies, checks the copy and only then renames the old file
//! (never deletes it), so nothing is lost if any step fails.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use rusqlite::{Connection, OpenFlags};

/// Suffix the old database gets once the copy is in use.
pub const MOVED_SUFFIX: &str = ".moved-to-local";

/// `path` with `suffix` added to its name (SQLite's "-wal" and "-shm" files).
fn companion(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Row counts of every ordinary table, sorted by name.
fn row_counts(conn: &Connection) -> Result<Vec<(String, i64)>> {
    let names: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
             AND (sql IS NULL OR sql NOT LIKE 'CREATE VIRTUAL TABLE%') ORDER BY name",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    names
        .into_iter()
        .map(|name| {
            let quoted = name.replace('"', "\"\"");
            let n: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM \"{quoted}\""), [], |r| r.get(0))?;
            Ok((name, n))
        })
        .collect()
}

/// Moves the database at `old` to `new` when `new` doesn't exist yet and
/// `old` does. Returns whether it moved. On an error nothing has changed at
/// `old`, and the caller keeps using it.
///
/// Steps: fold the old write-ahead log into the database (checkpoint), count
/// the rows of every table, copy the database (and any -wal/-shm left) into
/// a staging folder next to `new`, open the copy and check it (quick_check
/// and the same row counts), move it into place, then rename the old file
/// to `murmur.sqlite.moved-to-local`.
pub fn move_to_local(old: &Path, new: &Path) -> Result<bool> {
    if new.exists() || !old.is_file() || old == new {
        return Ok(false);
    }
    let dir = new.parent().context("the new database path has no folder")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;

    let expected = {
        let conn = Connection::open_with_flags(old, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .with_context(|| format!("opening {}", old.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // Best effort: an old database not in WAL mode has nothing to fold in.
        let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        row_counts(&conn).context("reading the old database")?
    };

    let staging = dir.join(format!(".murmur-migrate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;
    let result = (|| -> Result<()> {
        let copy = staging.join(new.file_name().context("no file name")?);
        std::fs::copy(old, &copy).context("copying the database")?;
        for suffix in ["-wal", "-shm"] {
            let from = companion(old, suffix);
            if from.is_file() {
                std::fs::copy(&from, companion(&copy, suffix)).context("copying the database log")?;
            }
        }
        {
            let conn = Connection::open(&copy).context("opening the copy")?;
            let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            if check != "ok" {
                bail!("the copy failed its check: {check}");
            }
            let got = row_counts(&conn)?;
            if got != expected {
                bail!("the copy has different row counts ({got:?} instead of {expected:?})");
            }
            // Closing folds any log back in, leaving one file.
        }
        // Log files first, so the database never sits in place without them.
        for suffix in ["-wal", "-shm"] {
            let from = companion(&copy, suffix);
            if from.is_file() {
                std::fs::rename(&from, companion(new, suffix))?;
            }
        }
        std::fs::rename(&copy, new).context("moving the copy into place")?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    if let Err(e) = result {
        // Leave nothing half-moved behind: the old database stays in use.
        if !new.exists() {
            for suffix in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(companion(new, suffix));
            }
        }
        return Err(e);
    }

    // The copy is in use from now on; keep the original under another name.
    for suffix in ["-wal", "-shm"] {
        let from = companion(old, suffix);
        if from.is_file() {
            let _ = std::fs::rename(&from, companion(&from, MOVED_SUFFIX));
        }
    }
    if let Err(e) = std::fs::rename(old, companion(old, MOVED_SUFFIX)) {
        eprintln!("database copied to {}, but the old one couldn't be renamed: {e}", new.display());
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{NewEntry, Store};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("murmur-migrate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn history_count(path: &Path) -> i64 {
        Connection::open(path).unwrap().query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn the_database_moves_to_local_app_data() {
        let base = temp("move");
        let (roaming, local) = (base.join("Roaming"), base.join("Local"));
        let old = roaming.join("murmur.sqlite");
        let new = local.join("murmur.sqlite");
        {
            let store = Store::open(&old).unwrap();
            for i in 0..25 {
                let text = format!("dictation number {i}");
                store
                    .insert(&NewEntry { text: &text, raw_text: &text, app: "Notepad", duration_ms: 1000, latency_ms: 200, polished: false })
                    .unwrap();
            }
        }
        // A second connection holding WAL content while the move runs.
        let open_writer = Connection::open(&old).unwrap();
        open_writer
            .execute("INSERT INTO history (created_at, text, raw_text, app, duration_ms, latency_ms, words, polished) VALUES ('2026-10-22T00:00:00Z', 'late', 'late', 'x', 0, 0, 1, 0)", [])
            .unwrap();
        drop(open_writer);

        assert!(move_to_local(&old, &new).unwrap());
        assert!(!old.exists());
        assert!(roaming.join("murmur.sqlite.moved-to-local").is_file());
        assert_eq!(history_count(&new), 26);
        assert_eq!(history_count(&roaming.join("murmur.sqlite.moved-to-local")), 26);
        // The copy works as a store, and a second run does nothing.
        assert_eq!(Store::open(&new).unwrap().list(100).unwrap().len(), 26);
        assert!(!move_to_local(&old, &new).unwrap());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn nothing_changes_when_the_copy_cant_be_made() {
        let base = temp("fail");
        let old = base.join("Roaming").join("murmur.sqlite");
        let new = base.join("Local").join("murmur.sqlite");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, b"this is not a database, but it is someone's file").unwrap();
        assert!(move_to_local(&old, &new).is_err());
        assert!(old.is_file() && !new.exists());
        assert_eq!(std::fs::read(&old).unwrap(), b"this is not a database, but it is someone's file");
        assert!(std::fs::read_dir(base.join("Local")).unwrap().next().is_none(), "no staging left behind");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn an_existing_local_database_is_left_alone() {
        let base = temp("exists");
        let old = base.join("Roaming").join("murmur.sqlite");
        let new = base.join("Local").join("murmur.sqlite");
        Store::open(&old).unwrap();
        Store::open(&new).unwrap();
        assert!(!move_to_local(&old, &new).unwrap());
        assert!(old.is_file());
        // Nothing at all to move.
        assert!(!move_to_local(&base.join("nowhere.sqlite"), &base.join("Local2").join("murmur.sqlite")).unwrap());
        let _ = std::fs::remove_dir_all(&base);
    }
}
