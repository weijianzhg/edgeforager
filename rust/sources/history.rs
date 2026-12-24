//! Opt-in local SQLite history and atomic latest-snapshot storage for public data commands.
use super::core::bound;
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Map, Value as V, json};
use std::{
    fs,
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Only persist deliberately saved public readings. Never store the search query.
pub fn record(folder: &Path, payload: &V) -> Result<()> {
    fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(folder, fs::Permissions::from_mode(0o700));
    }
    let db_path = folder.join("history.sqlite");
    let mut conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS runs(id INTEGER PRIMARY KEY, ts INTEGER, topic TEXT);
         CREATE TABLE IF NOT EXISTS series_points(run_id INTEGER, metric_id TEXT, source TEXT,
             label TEXT, value REAL, unit TEXT, source_date TEXT, stale INTEGER);
         CREATE INDEX IF NOT EXISTS by_metric ON series_points(metric_id, run_id);
         CREATE TABLE IF NOT EXISTS prediction_books(run_id INTEGER, market_id TEXT,
             venue TEXT, title TEXT, probability REAL, volume REAL, volume_unit TEXT, closes TEXT);
         CREATE INDEX IF NOT EXISTS by_market ON prediction_books(market_id, run_id);",
    )?;
    let tx = conn.transaction()?;
    let topic = payload
        .get("topic")
        .and_then(V::as_str)
        .unwrap_or("predictions");
    tx.execute(
        "INSERT INTO runs(ts, topic) VALUES (?1, ?2)",
        params![now_unix(), topic],
    )?;
    let run_id = tx.last_insert_rowid();

    for key in ["cards", "derived"] {
        if let Some(items) = payload.get(key).and_then(V::as_array) {
            for card in items {
                let stale_int = i64::from(card["stale"].as_bool().unwrap_or(false));
                tx.execute(
                    "INSERT INTO series_points VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![
                        run_id,
                        card["id"].as_str().unwrap_or(""),
                        card["source"].as_str().unwrap_or(""),
                        card["title"].as_str().unwrap_or(""),
                        card["latest"].as_f64(),
                        card["unit"].as_str().unwrap_or(""),
                        card["as_of"].as_str().unwrap_or(""),
                        stale_int,
                    ],
                )?;
            }
        }
    }

    if let Some(markets) = payload.get("markets").and_then(V::as_object) {
        for (venue, rows) in markets {
            if let Some(arr) = rows.as_array() {
                for market in arr {
                    let pct = market.get("probability_pct").and_then(V::as_f64);
                    let prob = pct.map(|p| p / 100.0);
                    let id = market["id"].as_str().unwrap_or("");
                    tx.execute(
                        "INSERT INTO prediction_books VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                        params![
                            run_id,
                            format!("{venue}:{id}"),
                            venue,
                            market["title"].as_str().unwrap_or(""),
                            prob,
                            market.get("volume").and_then(V::as_f64),
                            market.get("volume_unit").and_then(V::as_str),
                            market.get("closes").and_then(V::as_str),
                        ],
                    )?;
                }
            }
        }
    }
    tx.commit()?;

    if payload.get("topic").is_some() {
        let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer(&mut tmp, payload)?;
        tmp.flush()?;
        tmp.persist(folder.join("latest.json"))
            .map_err(|e| e.error)
            .context("Failed to persist latest.json")?;
    }
    Ok(())
}

pub fn query(
    folder: &Path,
    action: &str,
    metric_id: &str,
    market_id: &str,
    days: f64,
    limit: i64,
) -> Result<V> {
    let path = folder.join("history.sqlite");
    if !path.is_file() {
        bail!("Save a snapshot or search first");
    }
    let days_i = bound(days.round() as i64, 36500)? as f64;
    let since = (now_unix() as f64 - days_i * 86400.0) as i64;
    let limit = bound(limit, 2000)? as i64;
    let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;

    match action {
        "status" => {
            let (runs, latest): (i64, Option<i64>) =
                conn.query_row("SELECT COUNT(*), MAX(ts) FROM runs", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            Ok(json!({"runs": runs, "latest": latest}))
        }
        "metrics" => {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT metric_id, source, label FROM series_points ORDER BY metric_id LIMIT ?1",
            )?;
            let rows = stmt
                .query_map(params![limit], |r| {
                    Ok(json!({
                        "metric_id": r.get::<_, String>(0)?,
                        "source": r.get::<_, String>(1)?,
                        "label": r.get::<_, String>(2)?,
                    }))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(json!({"metrics": rows}))
        }
        "books" => {
            let mut stmt = conn.prepare(
                "SELECT p.run_id, p.market_id, p.venue, p.title, p.probability, p.volume, p.volume_unit, p.closes, r.ts \
                 FROM prediction_books p JOIN runs r ON r.id = p.run_id \
                 WHERE r.ts >= ?1 AND (?2 = '' OR p.market_id = ?2) \
                 ORDER BY r.id DESC LIMIT ?3",
            )?;
            let rows = stmt
                .query_map(params![since, market_id, limit], |r| {
                    let mut m = Map::new();
                    m.insert("run_id".into(), json!(r.get::<_, i64>(0)?));
                    m.insert("market_id".into(), json!(r.get::<_, String>(1)?));
                    m.insert("venue".into(), json!(r.get::<_, String>(2)?));
                    m.insert("title".into(), json!(r.get::<_, String>(3)?));
                    m.insert("probability".into(), json!(r.get::<_, Option<f64>>(4)?));
                    m.insert("volume".into(), json!(r.get::<_, Option<f64>>(5)?));
                    m.insert("volume_unit".into(), json!(r.get::<_, Option<String>>(6)?));
                    m.insert("closes".into(), json!(r.get::<_, Option<String>>(7)?));
                    m.insert("ts".into(), json!(r.get::<_, i64>(8)?));
                    Ok(V::Object(m))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(json!({"markets": rows}))
        }
        "series" => {
            if metric_id.is_empty() {
                bail!("Choose a metric ID");
            }
            let mut stmt = conn.prepare(
                "SELECT p.run_id, p.metric_id, p.source, p.label, p.value, p.unit, p.source_date, p.stale, r.ts \
                 FROM series_points p JOIN runs r ON r.id = p.run_id \
                 WHERE r.ts >= ?1 AND p.metric_id = ?2 \
                 ORDER BY r.id DESC LIMIT ?3",
            )?;
            let mut points = stmt
                .query_map(params![since, metric_id, limit], |r| {
                    let mut m = Map::new();
                    m.insert("run_id".into(), json!(r.get::<_, i64>(0)?));
                    m.insert("metric_id".into(), json!(r.get::<_, String>(1)?));
                    m.insert("source".into(), json!(r.get::<_, String>(2)?));
                    m.insert("label".into(), json!(r.get::<_, String>(3)?));
                    m.insert("value".into(), json!(r.get::<_, Option<f64>>(4)?));
                    m.insert("unit".into(), json!(r.get::<_, Option<String>>(5)?));
                    m.insert("source_date".into(), json!(r.get::<_, Option<String>>(6)?));
                    m.insert("stale".into(), json!(r.get::<_, i64>(7)?));
                    m.insert("ts".into(), json!(r.get::<_, i64>(8)?));
                    Ok(V::Object(m))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let last = points
                .first()
                .and_then(|p| p.get("value"))
                .cloned()
                .unwrap_or(V::Null);
            points.reverse();
            Ok(json!({"last": last, "points": points}))
        }
        _ => bail!("Choose a metric ID"),
    }
}
