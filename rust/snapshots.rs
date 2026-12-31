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

// Chat and the watcher usually run in different processes. A new collection
// replaces the last public snapshot for that exact plan, independently of
// watch baselines. Reading a snapshot never extends its lifetime.
const RECENT_SECONDS: i64 = 30;

fn recent_path() -> PathBuf {
    state().join("recent-public.sqlite3")
}

fn store_recent(
    path: &std::path::Path,
    plan: &crate::plan::Plan,
    captured: i64,
    bundle: &serde_json::Value,
) -> Result<()> {
    let key = digest(serde_json::to_vec(plan)?);
    let bytes = serde_json::to_vec(bundle)?;
    let mut db = db_open(path)?;
    let tx = db.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS recent (
        plan TEXT PRIMARY KEY, captured INTEGER NOT NULL, data BLOB NOT NULL
    )",
    )?;
    tx.execute(
        "DELETE FROM recent WHERE captured < ? OR captured > ?",
        params![captured - RECENT_SECONDS, now()],
    )?;
    tx.execute(
        "INSERT INTO recent VALUES (?,?,?) ON CONFLICT(plan) DO UPDATE SET
         captured=excluded.captured, data=excluded.data WHERE excluded.captured>=recent.captured",
        params![key, captured, bytes],
    )?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn remember(plan: &crate::plan::Plan, captured: i64, bundle: &serde_json::Value) {
    // A cache write failure must never break a live run.
    if let Err(err) = store_recent(&recent_path(), plan, captured, bundle) {
        eprintln!("Skipping snapshot cache: {err}");
    }
}

fn load_recent(
    path: &std::path::Path,
    plan: &crate::plan::Plan,
    clock: i64,
) -> Option<serde_json::Value> {
    let key = digest(serde_json::to_vec(plan).ok()?);
    let db = db_open_readonly(path).ok()?;
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT data FROM recent WHERE plan=? AND captured BETWEEN ? AND ?",
            params![key, clock - RECENT_SECONDS, clock],
            |row| row.get(0),
        )
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn recent(plan: &crate::plan::Plan) -> Option<serde_json::Value> {
    load_recent(&recent_path(), plan, now())
}

#[test]
fn fresh_public_snapshot_is_shared_only_for_the_complete_plan() -> Result<()> {
    use crate::plan::Plan;
    use serde_json::json;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("recent.sqlite3");
    let full = Plan {
        stocks: vec!["AMD".into(), "NVDA".into()],
        rss: vec!["markets".into()],
        ..Default::default()
    };
    let clock = now();
    assert!(load_recent(&path, &full, clock).is_none());
    let bundle = json!({"snapshot_id":"new", "instruments":[{"symbol":"AMD"},{"symbol":"NVDA"}]});
    store_recent(&path, &full, clock, &bundle)?;
    store_recent(&path, &full, clock - 1, &json!({"snapshot_id":"older"}))?;
    assert_eq!(load_recent(&path, &full, clock), Some(bundle.clone()));
    assert_eq!(load_recent(&path, &full, clock + 30), Some(bundle));
    assert!(load_recent(&path, &full, clock + 31).is_none());
    assert!(load_recent(&path, &full, clock - 1).is_none());
    let mut changed = full.clone();
    changed.rss.clear();
    assert!(load_recent(&path, &changed, clock).is_none());
    let mut changed = full;
    changed.stocks.pop();
    assert!(load_recent(&path, &changed, clock).is_none());
    Ok(())
}
