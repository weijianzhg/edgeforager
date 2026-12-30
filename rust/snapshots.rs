//! Immutable public readings. A mandate advances its own pointer only when it
//! runs. A slower watch can still need a snapshot after a faster one moves on.
use crate::{db_open, db_open_readonly, digest, mandates::Mandate, now, state};
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{collections::HashMap, path::PathBuf, sync::Arc};

fn path() -> PathBuf {
    state().join("watch-snapshots.sqlite3")
}

#[derive(Default)]
pub(crate) struct Batch<T> {
    loaded: HashMap<String, Arc<T>>,
}

// The revision covers both the feed selection and its schedule. Only the
// public payload is content-addressed. Private instructions stay out of it.
impl<T: DeserializeOwned> Batch<T> {
    pub fn load(&mut self, m: &Mandate) -> Result<Option<Arc<T>>> {
        if !path().try_exists()? {
            return Ok(None);
        }
        let mut conn = db_open_readonly(path())?;
        let db = conn.transaction()?;
        let Some(id) = db
            .query_row(
                "SELECT snapshot FROM watches WHERE watch=? AND revision=? AND expires>?",
                params![digest(&m.id), m.revision(), now()],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        else {
            return Ok(None);
        };
        if let Some(found) = self.loaded.get(&id) {
            return Ok(Some(found.clone()));
        }
        let bytes: Vec<u8> =
            db.query_row("SELECT data FROM snapshots WHERE id=?", [&id], |r| r.get(0))?;
        let value = Arc::new(serde_json::from_slice::<T>(&bytes)?);
        // Bound a long-running dashboard's cache, even if the roster changes.
        if self.loaded.len() >= 8 {
            self.loaded.clear();
        }
        self.loaded.insert(id, value.clone());
        Ok(Some(value))
    }
}

pub(crate) fn publish<T: Serialize>(mandates: &[&Mandate], value: &T) -> Result<()> {
    if mandates.is_empty() {
        return Ok(());
    }
    let bytes = serde_json::to_vec(value)?;
    let id = digest(&bytes);
    let mut db = db_open(path())?;
    let tx = db.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS snapshots(id TEXT PRIMARY KEY, data BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS watches(watch TEXT PRIMARY KEY, revision TEXT NOT NULL,
        snapshot TEXT NOT NULL REFERENCES snapshots(id), expires INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS by_snapshot ON watches(snapshot);",
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO snapshots VALUES (?,?)",
        params![id, bytes],
    )?;
    for m in mandates {
        // Event comparisons can span two full intervals plus collection time.
        let ttl = if m.settings.market_insights() {
            86400
        } else {
            2 * m.settings.interval as i64 + 300
        };
        tx.execute(
            "INSERT OR REPLACE INTO watches VALUES (?,?,?,?)",
            params![digest(&m.id), m.revision(), id, now() + ttl],
        )?;
    }
    tx.execute("DELETE FROM watches WHERE expires<=?", [now()])?;
    tx.execute(
        "DELETE FROM snapshots WHERE NOT EXISTS
        (SELECT 1 FROM watches WHERE snapshot=snapshots.id)",
        [],
    )?;
    tx.commit()?;
    Ok(())
}
