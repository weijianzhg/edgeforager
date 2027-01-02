//! Page through the watcher's append-only run ledger. Keep file offsets in
//! memory, never a second copy of the audit history or private report text.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    io::{BufRead, BufReader},
    os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    path::Path,
};

const PAGE_SIZE: usize = 20;
const MAX_LINE: u64 = 4 * 1024 * 1024;

// Explicitly project the fields used by Activity. A newly added ledger field
// (including nested diagnostics) must not automatically become public API.
#[derive(Deserialize, Serialize)]
struct Run {
    time: String,
    mandate_id: String,
    status: String,
    revision: Option<String>,
    captured: Option<String>,
    snapshot_id: Option<String>,
    card_id: Option<String>,
    last_fresh_card: Option<String>,
    news_failures: Option<u64>,
    verdict: Option<String>,
    category: Option<String>,
    failures: Option<u64>,
    feed_errors: Option<u64>,
    closed: Option<Vec<String>>,
    stale: Option<Vec<String>>,
    missing: Option<Vec<String>>,
    oldest_quote: Option<i64>,
    deferred: Option<Deferred>,
    event_moves: Option<Prices>,
    provider_check: Option<Coverage>,
    market_insights: Option<Coverage>,
    attention: Option<Attention>,
}

#[derive(Deserialize, Serialize)]
struct Deferred {
    reason: Option<String>,
    retry_at: Option<i64>,
}
#[derive(Deserialize, Serialize)]
struct Coverage {
    requested: Option<u64>,
    received: Option<u64>,
    groups: Option<u64>,
    new: Option<u64>,
    sent: Option<u64>,
    delivery: Option<Vec<String>>,
}
#[derive(Deserialize, Serialize)]
struct Attention {
    unavailable: Option<bool>,
    alert: Option<Vec<Vec<String>>>,
    watch: Option<Vec<Vec<String>>>,
    reviewed: Option<u64>,
    invalid: Option<u64>,
}
#[derive(Deserialize, Serialize)]
struct Prices {
    polymarket: Option<u64>,
    kalshi: Option<u64>,
    compared: Option<u64>,
    price_moves: Option<u64>,
    triggered: Option<u64>,
    qualified: Option<u64>,
    thin: Option<u64>,
    depth_unavailable: Option<u64>,
    partial_prices: Option<bool>,
    unverified_trades: Option<u64>,
    trade_gaps: Option<TradeGaps>,
    news_coverage: Option<News>,
    sent: Option<u64>,
    delivery: Option<Vec<String>>,
}
#[derive(Deserialize, Serialize)]
struct TradeGaps {
    missing_history: Option<u64>,
    stale: Option<u64>,
    price_mismatch: Option<u64>,
}
#[derive(Deserialize, Serialize)]
struct News {
    topics: Option<u64>,
    items: Option<u64>,
    missing: Option<u64>,
}

type Entry = (chrono::DateTime<chrono::Utc>, u64, usize);
type Version = (u64, u64, i64, i64, u64);
static INDEX: Mutex<Option<(Version, Vec<Entry>)>> = Mutex::new(None);

fn index(file: &fs::File, size: u64) -> Result<Vec<Entry>> {
    let mut reader = BufReader::new(file.take(size));
    let mut entries = Vec::new();
    let mut line = Vec::new();
    let mut offset = 0;
    loop {
        line.clear();
        let len = reader
            .by_ref()
            .take(MAX_LINE)
            .read_until(b'\n', &mut line)?;
        if len == 0 {
            break;
        }
        if len as u64 == MAX_LINE && !line.ends_with(b"\n") {
            offset += reader.skip_until(b'\n')? as u64;
        } else if let Ok(run) = serde_json::from_slice::<Run>(&line)
            && !run.mandate_id.is_empty()
            && let Ok(time) = run.time.parse::<chrono::DateTime<chrono::Utc>>()
        {
            entries.push((time, offset, len));
        }
        offset += len as u64;
    }
    // Retain simultaneous attempts. Later appends break timestamp ties.
    entries.sort_unstable_by_key(|&(time, offset, _)| Reverse((time, offset)));
    Ok(entries)
}

pub(super) fn page(root: &Path, query: &str) -> Result<Vec<u8>> {
    let mut requested = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        ensure!(key == "page" && requested.is_none(), "Invalid run filter");
        requested = Some(value.parse::<usize>()?);
    }
    let audit = root.join("audit");
    let path = audit.join("mandate_runs.jsonl");
    if !audit.try_exists()? || !audit.symlink_metadata()?.is_dir() || !path.try_exists()? {
        return Ok(serde_json::to_vec(
            &json!({"runs":[], "count":0, "page":1, "pages":1}),
        )?);
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(meta.is_file(), "Expected a regular watch log.");
    let version = (
        meta.dev(),
        meta.ino(),
        meta.ctime(),
        meta.ctime_nsec(),
        meta.len(),
    );
    let mut cache = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    if cache.as_ref().is_none_or(|(v, _)| *v != version) {
        *cache = Some((version, index(&file, meta.len())?));
    }
    let entries = &cache.as_ref().unwrap().1;
    let count = entries.len();
    let pages = count.div_ceil(PAGE_SIZE).max(1);
    let page = requested.unwrap_or(1).clamp(1, pages);
    let offset = (page - 1) * PAGE_SIZE;
    let selected = entries[offset..count.min(offset + PAGE_SIZE)].to_vec();
    drop(cache);
    let mut runs = Vec::with_capacity(selected.len());
    let mut line = Vec::new();
    for (_, start, len) in selected {
        line.resize(len, 0);
        file.read_exact_at(&mut line, start)?;
        runs.push(serde_json::from_slice::<Run>(&line)?);
    }
    Ok(serde_json::to_vec(
        &json!({"runs":runs, "count":count, "pages":pages, "page":page}),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn get(root: &Path, query: &str) -> Result<V> {
        Ok(serde_json::from_slice(&page(root, query)?)?)
    }

    #[test]
    fn empty_history_and_invalid_filters() -> Result<()> {
        let dir = tempfile::tempdir()?;
        assert_eq!(
            get(dir.path(), "")?,
            json!({"runs":[],"count":0,"page":1,"pages":1})
        );
        assert!(get(dir.path(), "page=a").is_err());
        assert!(get(dir.path(), "page=2&page=1").is_err());
        assert!(get(dir.path(), "project=foo").is_err());
        Ok(())
    }

    #[test]
    fn all_projects_and_revisions_newest_first() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir(root.join("audit"))?;
        let log = root.join("audit/mandate_runs.jsonl");
        let mut file = fs::File::create(&log)?;
        writeln!(file, "malformed")?;
        for i in (0..23).rev() {
            writeln!(
                file,
                "{}",
                json!({"time": format!("2026-12-01T00:00:{i:02}Z"), "mandate_id":"p","status":"Completed","revision":format!("r{i}")})
            )?;
        }
        let first = get(root, "")?;
        assert_eq!(first["count"], 23);
        assert_eq!(first["runs"].as_array().unwrap().len(), 20);
        assert_eq!(first["runs"][0]["revision"], "r22");
        writeln!(
            file,
            "{}",
            json!({"time":"2026-12-01T01:00:22+01:00","mandate_id":"q","status":"Completed","private":"foo","event_moves":{"triggered":1, "news_coverage":{"items":4, "private":"foo"}}})
        )?;
        let first = get(root, "page=1")?;
        assert_eq!(first["count"], 24);
        assert_eq!(first["runs"][0]["mandate_id"], "q");
        assert_eq!(first["runs"][0]["event_moves"]["news_coverage"]["items"], 4);
        assert!(!first.to_string().contains("private"));
        assert_eq!(first["runs"][1]["revision"], "r22");
        let last = get(root, "page=999")?;
        assert_eq!(last["page"], 2);
        assert_eq!(last["pages"], 2);
        assert_eq!(last["runs"].as_array().unwrap().len(), 4);
        assert_eq!(last["runs"][3]["revision"], "r0");
        Ok(())
    }

    #[test]
    fn refuses_symlinked_ledger() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir(root.join("audit"))?;
        fs::write(root.join("private"), "")?;
        std::os::unix::fs::symlink(root.join("private"), root.join("audit/mandate_runs.jsonl"))?;
        assert!(get(root, "").is_err());
        Ok(())
    }
}
