//! Append-only, bitemporal ingestion into the local warehouse.
//!
//! Supports:
//! - Live/archive EdgeForager snapshot bundles (`ingest_bundle`),
//! - X / social JSONL feeds with engagement snapshots, edits, deletions and
//!   optional pre-scored NLP signals (`import_x_jsonl_file`),
//! - Historical market observations CSV (`import_observations_csv_file`),
//! - Settled ground-truth outcomes JSONL (`import_outcomes_jsonl_file`).

use crate::digest;
use anyhow::{Context, Result, ensure};
use chrono::DateTime;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value as V, json};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

fn parse_rfc3339(v: &V) -> Option<i64> {
    DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|d| d.timestamp())
}

fn upsert_instrument(
    tx: &Transaction<'_>,
    instrument_id: &str,
    asset_class: &str,
    venue: &str,
    symbol: &str,
    metadata: &V,
    first_seen_ts: i64,
) -> Result<()> {
    tx.execute(
        "INSERT INTO instruments(instrument_id, asset_class, venue, symbol, metadata_json, first_seen_ts)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(instrument_id) DO UPDATE SET
           metadata_json = CASE WHEN excluded.metadata_json != '{}' THEN excluded.metadata_json ELSE instruments.metadata_json END,
           first_seen_ts = MIN(instruments.first_seen_ts, excluded.first_seen_ts)",
        params![
            instrument_id,
            asset_class,
            venue,
            symbol,
            metadata.to_string(),
            first_seen_ts
        ],
    )?;
    Ok(())
}

/// Normalize and append an EdgeForager snapshot bundle into the warehouse.
/// Safe to call as a dual-write hook from `collection::stage()`.
pub(crate) fn ingest_bundle(db: &mut Connection, bundle: &V) -> Result<V> {
    let snapshot_id = bundle["snapshot_id"]
        .as_str()
        .context("Bundle missing snapshot_id")?;
    let asset_class = bundle["asset_class"].as_str().unwrap_or("unknown");
    let seen_ts = parse_rfc3339(&bundle["first_seen_utc"])
        .or_else(|| parse_rfc3339(&bundle["observed_utc"]))
        .or_else(|| bundle["block"].as_i64())
        .context("Bundle missing timestamp")?;
    let observed_ts = parse_rfc3339(&bundle["observed_utc"])
        .unwrap_or(seen_ts)
        .min(seen_ts);

    let tx = db.transaction()?;
    let mut obs_count = 0u64;
    let mut ob_count = 0u64;
    let mut doc_count = 0u64;
    let mut gap_count = 0u64;

    // 1. Standard instruments array (equities, commodities, prediction markets)
    for row in bundle["instruments"].as_array().into_iter().flatten() {
        let Some(symbol) = row["symbol"].as_str() else {
            continue;
        };
        let Some(price) = row["price"].as_f64().filter(|p| p.is_finite()) else {
            continue;
        };
        let venue = row["venue"]
            .as_str()
            .or_else(|| bundle["venue"].as_str())
            .unwrap_or(asset_class);
        let row_asset = row["asset_class"].as_str().unwrap_or(asset_class);
        let instrument_id = format!("{venue}:{symbol}");
        let event_ts = row["observed_ts"]
            .as_i64()
            .filter(|&t| t > 0 && t <= seen_ts + 5)
            .unwrap_or(observed_ts);

        let metadata = json!({
            "currency": row["currency"],
            "name": row["name"],
            "outcome_name": row["outcome_name"],
            "market_id": row["market_id"],
            "event_id": row["event_id"],
            "end_ts": row["end_ts"],
            "rules_sha256": row["rules_sha256"],
        });
        upsert_instrument(
            &tx,
            &instrument_id,
            row_asset,
            venue,
            symbol,
            &metadata,
            seen_ts,
        )?;

        let spread = row["spread"]
            .as_f64()
            .filter(|s| s.is_finite() && *s >= 0.0);
        let bid = row["bid"]
            .as_f64()
            .filter(|v| v.is_finite())
            .or_else(|| spread.map(|s| price - s * 0.5));
        let ask = row["ask"]
            .as_f64()
            .filter(|v| v.is_finite())
            .or_else(|| spread.map(|s| price + s * 0.5));
        let volume_24h = row["volume_24h"]
            .as_f64()
            .or_else(|| row["volume"].as_f64())
            .filter(|v| v.is_finite());

        let existing: Option<i64> = tx
            .query_row(
                "SELECT id FROM observations WHERE instrument_id=?1 AND event_ts=?2 LIMIT 1",
                params![instrument_id, event_ts],
                |r| r.get(0),
            )
            .optional()?;
        if existing.is_some() {
            continue;
        }

        tx.execute(
            "INSERT INTO observations(instrument_id, event_ts, seen_ts, snapshot_id, mid, bid, ask, volume_24h, extra_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                instrument_id,
                event_ts,
                seen_ts,
                snapshot_id,
                price,
                bid,
                ask,
                volume_24h,
                json!({
                    "change_pct": row["change_pct"],
                    "metadata_updated_ts": row["metadata_updated_ts"],
                })
                .to_string(),
            ],
        )?;
        obs_count += 1;
    }

    // 2. Base DEX raw_quotes if present
    if let Some(raw) = bundle["raw_quotes"].as_object()
        && let Some(block_ts) = raw.get("t").and_then(V::as_i64).filter(|&t| t > 0)
    {
        let event_ts = block_ts.min(seen_ts);
        let instrument_id = super::BASE_PAIR;
        upsert_instrument(
            &tx,
            instrument_id,
            "crypto",
            "base-dex",
            "WETH-USDC",
            &json!({"pools": ["U1", "U5", "P1", "P5"]}),
            seen_ts,
        )?;
        let mid = super::base_mid(&bundle["deterministic_calc"]);
        tx.execute(
            "INSERT INTO observations(instrument_id, event_ts, seen_ts, snapshot_id, mid, bid, ask, volume_24h, extra_json)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, NULL, ?6)",
            params![
                instrument_id,
                event_ts,
                seen_ts,
                snapshot_id,
                mid,
                json!({"block": raw.get("b"), "calc": bundle["deterministic_calc"]}).to_string()
            ],
        )?;
        obs_count += 1;
    }

    // 3. Supplemental orderbook depth / macro / spot references
    if let Some(supp) = bundle["supplement"].as_object() {
        for (key, record) in supp {
            if record["cached"] == true {
                continue;
            }
            let rec_seen = record["received_ms"]
                .as_i64()
                .map(|ms| ms / 1000)
                .filter(|&t| t > 0 && t <= seen_ts + 5)
                .unwrap_or(seen_ts);
            let source = record["source"].as_str().unwrap_or("supplement");
            if let Some(spot) = record["data"]["spot_usd"]
                .as_f64()
                .filter(|v| v.is_finite())
            {
                let instrument_id = format!("{source}:{key}");
                upsert_instrument(
                    &tx,
                    &instrument_id,
                    "commodity",
                    source,
                    key,
                    &json!({"kind": "spot_reference"}),
                    rec_seen,
                )?;
                tx.execute(
                    "INSERT INTO observations(instrument_id, event_ts, seen_ts, snapshot_id, mid, bid, ask, volume_24h, extra_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, NULL, ?6)",
                    params![
                        instrument_id,
                        rec_seen,
                        seen_ts,
                        snapshot_id,
                        spot,
                        record["data"].to_string()
                    ],
                )?;
                obs_count += 1;
            }
            if let Some(buckets) = record["data"]["buckets"].as_array() {
                let instrument_id = format!("{source}:{key}");
                upsert_instrument(
                    &tx,
                    &instrument_id,
                    asset_class,
                    source,
                    key,
                    &json!({"kind": "orderbook"}),
                    rec_seen,
                )?;
                for b in buckets {
                    if let (Some(side), Some(size_usd), Some(avg_fill), Some(slip)) = (
                        b["side"].as_str().filter(|s| matches!(*s, "buy" | "sell")),
                        b["size_usd"].as_f64().filter(|v| v.is_finite() && *v > 0.0),
                        b["avg_fill"].as_f64().filter(|v| v.is_finite()),
                        b["slippage_bps"].as_f64().filter(|v| v.is_finite()),
                    ) {
                        tx.execute(
                            "INSERT INTO orderbook_buckets(instrument_id, event_ts, seen_ts, side, size_usd, avg_fill, slippage_bps)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                            params![instrument_id, rec_seen, seen_ts, side, size_usd, avg_fill, slip],
                        )?;
                        ob_count += 1;
                    }
                }
            }
        }
    }

    // 4. Screened social/news documents
    for post in bundle["social_feed"]["posts"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let source = post["source"]
            .as_str()
            .or_else(|| post["platform"].as_str())
            .unwrap_or("social");
        let external_id = post["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| digest(post.to_string())[..16].to_owned());
        let post_seen = post["first_seen_ts"]
            .as_i64()
            .filter(|&t| t > 0)
            .unwrap_or(seen_ts);
        let published_ts = post["published_ts"]
            .as_i64()
            .or_else(|| post["created_utc"].as_i64())
            .filter(|&t| t > 0)
            .unwrap_or(post_seen)
            .min(post_seen);
        let title = post["title"].as_str().unwrap_or("");
        let body = post["excerpt"]
            .as_str()
            .or_else(|| post["body"].as_str())
            .unwrap_or("");
        let triage_status = if post["quarantined"] == true {
            "quarantined"
        } else if post["triage"]["flagged_hostile"] == true {
            "hostile"
        } else {
            "clean"
        };
        let doc_type = if post["platform"] == "x" || source == "x" {
            "x_post"
        } else {
            "news"
        };
        let sha = digest(format!("{title}\n{body}\n{triage_status}"));
        if insert_versioned_document(
            &tx,
            doc_type,
            source,
            &external_id,
            published_ts,
            post_seen,
            None,
            None,
            title,
            body,
            triage_status,
            &sha,
            &json!({"platform": post["platform"], "triage": post["triage"]}),
        )?
        .is_some()
        {
            doc_count += 1;
        }
    }

    // 5. Feed errors recorded as explicit coverage gaps
    for err in bundle["feed_errors"].as_array().into_iter().flatten() {
        if let Some(msg) = err.as_str().filter(|s| !s.trim().is_empty()) {
            let feed = msg.split([' ', ':', '/']).next().unwrap_or(asset_class);
            tx.execute(
                "INSERT INTO coverage_gaps(feed, start_ts, end_ts, reason) VALUES (?1, ?2, ?3, ?4)",
                params![feed, observed_ts, seen_ts, msg],
            )?;
            gap_count += 1;
        }
    }

    tx.commit()?;
    Ok(json!({
        "snapshot_id": snapshot_id,
        "observations": obs_count,
        "orderbook_buckets": ob_count,
        "documents": doc_count,
        "coverage_gaps": gap_count,
    }))
}

#[allow(clippy::too_many_arguments)]
fn insert_versioned_document(
    tx: &Transaction<'_>,
    doc_type: &str,
    source: &str,
    external_id: &str,
    published_ts: i64,
    seen_ts: i64,
    instrument_id: Option<&str>,
    author_id: Option<&str>,
    title: &str,
    body: &str,
    triage_status: &str,
    sha: &str,
    extra: &V,
) -> Result<Option<i64>> {
    let latest: Option<(i64, i64, String)> = tx
        .query_row(
            "SELECT id, version, sha256 FROM documents
             WHERE source=?1 AND external_id=?2
             ORDER BY version DESC LIMIT 1",
            params![source, external_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((_id, _ver, prev_sha)) = &latest
        && prev_sha == sha
    {
        return Ok(None);
    }
    let next_ver = latest.map_or(1, |(_, v, _)| v + 1);
    tx.execute(
        "INSERT INTO documents(doc_type, source, external_id, version, published_ts, seen_ts, instrument_id, author_id, title, body, triage_status, sha256, extra_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            doc_type,
            source,
            external_id,
            next_ver,
            published_ts,
            seen_ts,
            instrument_id,
            author_id,
            title,
            body,
            triage_status,
            sha,
            extra.to_string()
        ],
    )?;
    Ok(Some(tx.last_insert_rowid()))
}

/// Import X (Twitter) JSONL records with strict Point-in-Time invariants:
/// - `published_ts <= seen_ts`
/// - Engagement snapshots (`metrics`) are appended to `social_metrics` with their own `seen_ts`
/// - Edits create a new `version` row in `documents`
/// - Deletions stamp `deleted_seen_ts` rather than deleting the historical row
/// - Optional `signal` object is stamped into `document_signals` with `scored_ts >= seen_ts`
pub(crate) fn import_x_jsonl_file(db: &mut Connection, path: &Path) -> Result<V> {
    let file = File::open(path).with_context(|| format!("Opening {}", path.display()))?;
    import_x_jsonl_reader(db, BufReader::new(file))
}

pub(crate) fn import_x_jsonl_reader(db: &mut Connection, reader: impl BufRead) -> Result<V> {
    let tx = db.transaction()?;
    let mut authors = 0u64;
    let mut docs = 0u64;
    let mut deletions = 0u64;
    let mut metrics = 0u64;
    let mut signals = 0u64;

    for (idx, line) in reader.lines().enumerate() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let rec: V = serde_json::from_str(trimmed)
            .with_context(|| format!("Invalid JSON on line {}", idx + 1))?;

        // Deletion tombstone record: {"external_id":"...", "deleted_seen_ts": 12345}
        if let Some(del_ts) = rec["deleted_seen_ts"].as_i64() {
            let ext_id = rec["external_id"]
                .as_str()
                .context("Deletion record missing external_id")?;
            let source = rec["source"].as_str().unwrap_or("x");
            tx.execute(
                "UPDATE documents SET deleted_seen_ts = COALESCE(MIN(deleted_seen_ts, ?1), ?1)
                 WHERE source=?2 AND external_id=?3",
                params![del_ts, source, ext_id],
            )?;
            deletions += 1;
            continue;
        }

        let ext_id = rec["external_id"]
            .as_str()
            .or_else(|| rec["id"].as_str())
            .context("X record missing external_id/id")?;
        let source = rec["source"].as_str().unwrap_or("x");
        let published_ts = rec["published_ts"]
            .as_i64()
            .context("X record missing published_ts")?;
        let seen_ts = rec["seen_ts"]
            .as_i64()
            .context("X record missing seen_ts")?;
        ensure!(
            published_ts > 0 && seen_ts > 0 && published_ts <= seen_ts + 5,
            "PiT violation on X record {ext_id}: published_ts ({published_ts}) > seen_ts ({seen_ts})"
        );

        let author_id = if let Some(a) = rec["author"].as_object() {
            let aid = a
                .get("author_id")
                .and_then(V::as_str)
                .context("author missing author_id")?;
            let handle = a.get("handle").and_then(V::as_str).unwrap_or(aid);
            let list_tag = a.get("list_tag").and_then(V::as_str).unwrap_or("");
            let followers = a.get("followers").and_then(V::as_i64);
            tx.execute(
                "INSERT INTO social_authors(author_id, platform, handle, list_tag, followers, updated_ts)
                 VALUES (?1, 'x', ?2, ?3, ?4, ?5)
                 ON CONFLICT(author_id) DO UPDATE SET
                   handle = excluded.handle,
                   list_tag = CASE WHEN excluded.list_tag != '' THEN excluded.list_tag ELSE social_authors.list_tag END,
                   followers = COALESCE(excluded.followers, social_authors.followers),
                   updated_ts = MAX(social_authors.updated_ts, excluded.updated_ts)",
                params![aid, handle, list_tag, followers, seen_ts],
            )?;
            authors += 1;
            Some(aid.to_owned())
        } else {
            rec["author_id"].as_str().map(str::to_owned)
        };

        let title = rec["title"].as_str().unwrap_or("");
        let body = rec["body"]
            .as_str()
            .or_else(|| rec["text"].as_str())
            .unwrap_or("");
        let triage_status = rec["triage_status"].as_str().unwrap_or("clean");
        ensure!(
            matches!(triage_status, "clean" | "hostile" | "quarantined"),
            "Invalid triage_status: {triage_status}"
        );
        let instrument_id = rec["instrument_id"].as_str();
        let sha = digest(format!("{title}\n{body}\n{triage_status}"));

        let doc_id = match insert_versioned_document(
            &tx,
            "x_post",
            source,
            ext_id,
            published_ts,
            seen_ts,
            instrument_id,
            author_id.as_deref(),
            title,
            body,
            triage_status,
            &sha,
            &rec.get("extra").cloned().unwrap_or_else(|| json!({})),
        )? {
            Some(id) => {
                docs += 1;
                id
            }
            None => tx.query_row(
                "SELECT id FROM documents WHERE source=?1 AND external_id=?2 ORDER BY version DESC LIMIT 1",
                params![source, ext_id],
                |r| r.get(0),
            )?,
        };

        // Append engagement snapshot(s) with their own seen_ts
        if let Some(m) = rec["metrics"].as_object() {
            let m_seen = m.get("seen_ts").and_then(V::as_i64).unwrap_or(seen_ts);
            ensure!(
                m_seen >= published_ts,
                "Engagement snapshot seen_ts ({m_seen}) precedes published_ts ({published_ts})"
            );
            tx.execute(
                "INSERT INTO social_metrics(doc_id, seen_ts, likes, reposts, replies, views)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    doc_id,
                    m_seen,
                    m.get("likes").and_then(V::as_i64).unwrap_or(0),
                    m.get("reposts").and_then(V::as_i64).unwrap_or(0),
                    m.get("replies").and_then(V::as_i64).unwrap_or(0),
                    m.get("views").and_then(V::as_i64),
                ],
            )?;
            metrics += 1;
        }

        // Optional deterministic NLP signal stamped at scored_ts >= seen_ts
        if let Some(s) = rec["signal"].as_object() {
            let scored_ts = s.get("scored_ts").and_then(V::as_i64).unwrap_or(seen_ts);
            ensure!(
                scored_ts >= seen_ts,
                "PiT violation on signal: scored_ts ({scored_ts}) < seen_ts ({seen_ts})"
            );
            let model_version = s
                .get("model_version")
                .and_then(V::as_str)
                .unwrap_or("rule-v1");
            let topic_tag = s
                .get("topic_tag")
                .and_then(V::as_str)
                .context("signal missing topic_tag")?;
            let sentiment = s
                .get("sentiment")
                .and_then(V::as_f64)
                .context("signal missing sentiment")?;
            let urgency = s.get("urgency").and_then(V::as_f64).unwrap_or(0.5);
            let entities = s.get("entities").cloned().unwrap_or_else(|| json!([]));
            tx.execute(
                "INSERT INTO document_signals(doc_id, scored_ts, model_version, topic_tag, sentiment, urgency, entities_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    doc_id,
                    scored_ts,
                    model_version,
                    topic_tag,
                    sentiment,
                    urgency,
                    entities.to_string(),
                ],
            )?;
            signals += 1;
        }
    }

    tx.commit()?;
    Ok(json!({
        "authors_upserted": authors,
        "documents_inserted": docs,
        "deletions_marked": deletions,
        "social_metrics_inserted": metrics,
        "signals_inserted": signals,
    }))
}

#[derive(serde::Deserialize)]
struct ObsCsvRow {
    instrument_id: String,
    asset_class: String,
    venue: String,
    symbol: String,
    event_ts: i64,
    seen_ts: i64,
    mid: Option<f64>,
    bid: Option<f64>,
    ask: Option<f64>,
    volume_24h: Option<f64>,
    #[serde(default)]
    snapshot_id: String,
}

/// Import historical observations from CSV with bitemporal validation.
pub(crate) fn import_observations_csv_file(db: &mut Connection, path: &Path) -> Result<V> {
    let mut rdr =
        csv::Reader::from_path(path).with_context(|| format!("Opening CSV {}", path.display()))?;
    let tx = db.transaction()?;
    let mut inserted = 0u64;
    for result in rdr.deserialize::<ObsCsvRow>() {
        let row = result?;
        ensure!(
            row.event_ts > 0 && row.seen_ts > 0 && row.event_ts <= row.seen_ts + 5,
            "PiT violation in CSV for {}: event_ts ({}) > seen_ts ({})",
            row.instrument_id,
            row.event_ts,
            row.seen_ts
        );
        upsert_instrument(
            &tx,
            &row.instrument_id,
            &row.asset_class,
            &row.venue,
            &row.symbol,
            &json!({}),
            row.seen_ts,
        )?;
        let snap = if row.snapshot_id.is_empty() {
            format!("csv-import-{}", row.seen_ts)
        } else {
            row.snapshot_id
        };
        tx.execute(
            "INSERT INTO observations(instrument_id, event_ts, seen_ts, snapshot_id, mid, bid, ask, volume_24h, extra_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '{}')",
            params![
                row.instrument_id,
                row.event_ts,
                row.seen_ts,
                snap,
                row.mid,
                row.bid,
                row.ask,
                row.volume_24h,
            ],
        )?;
        inserted += 1;
    }
    tx.commit()?;
    Ok(json!({"observations_inserted": inserted}))
}

pub(crate) fn import_outcomes_jsonl_file(db: &mut Connection, path: &Path) -> Result<V> {
    let file = File::open(path).with_context(|| format!("Opening {}", path.display()))?;
    let tx = db.transaction()?;
    let mut inserted = 0u64;
    for (idx, line) in BufReader::new(file).lines().enumerate() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let rec: V = serde_json::from_str(trimmed)
            .with_context(|| format!("Invalid outcome JSON on line {}", idx + 1))?;
        let instrument_id = rec["instrument_id"]
            .as_str()
            .context("Outcome missing instrument_id")?;
        let ref_event_ts = rec["ref_event_ts"]
            .as_i64()
            .context("Outcome missing ref_event_ts")?;
        let resolved_ts = rec["resolved_ts"]
            .as_i64()
            .context("Outcome missing resolved_ts")?;
        let seen_ts = rec["seen_ts"].as_i64().unwrap_or(resolved_ts);
        ensure!(
            resolved_ts <= seen_ts + 5,
            "PiT violation on outcome: resolved_ts ({resolved_ts}) > seen_ts ({seen_ts})"
        );
        let outcome_type = rec["outcome_type"]
            .as_str()
            .context("Outcome missing outcome_type")?;
        let value = rec["value"].as_f64().context("Outcome missing value")?;
        let source_note = rec["source_note"].as_str().unwrap_or("");
        tx.execute(
            "INSERT INTO outcomes(instrument_id, ref_event_ts, resolved_ts, seen_ts, outcome_type, value, source_note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                instrument_id,
                ref_event_ts,
                resolved_ts,
                seen_ts,
                outcome_type,
                value,
                source_note,
            ],
        )?;
        inserted += 1;
    }
    tx.commit()?;
    Ok(json!({"outcomes_inserted": inserted}))
}

/// Import generic versioned documents (FT/Reuters articles, filings, contract
/// rules, macro releases) with optional PiT NLP signals.
pub(crate) fn import_documents_jsonl_file(db: &mut Connection, path: &Path) -> Result<V> {
    let file = File::open(path).with_context(|| format!("Opening {}", path.display()))?;
    let tx = db.transaction()?;
    let mut docs = 0u64;
    let mut signals = 0u64;
    for (idx, line) in BufReader::new(file).lines().enumerate() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let rec: V = serde_json::from_str(trimmed)
            .with_context(|| format!("Invalid document JSON on line {}", idx + 1))?;
        let doc_type = rec["doc_type"].as_str().unwrap_or("news");
        let source = rec["source"].as_str().context("Document missing source")?;
        let ext_id = rec["external_id"]
            .as_str()
            .or_else(|| rec["id"].as_str())
            .context("Document missing external_id/id")?;
        let published_ts = rec["published_ts"]
            .as_i64()
            .context("Document missing published_ts")?;
        let seen_ts = rec["seen_ts"].as_i64().unwrap_or(published_ts);
        ensure!(
            published_ts > 0 && seen_ts > 0 && published_ts <= seen_ts + 5,
            "PiT violation on document {ext_id}: published_ts ({published_ts}) > seen_ts ({seen_ts})"
        );
        let title = rec["title"].as_str().unwrap_or("");
        let body = rec["body"]
            .as_str()
            .or_else(|| rec["text"].as_str())
            .unwrap_or("");
        let triage_status = rec["triage_status"].as_str().unwrap_or("clean");
        ensure!(
            matches!(triage_status, "clean" | "hostile" | "quarantined"),
            "Invalid triage_status: {triage_status}"
        );
        let instrument_id = rec["instrument_id"].as_str();
        let sha = digest(format!("{title}\n{body}\n{triage_status}"));
        let doc_id = match insert_versioned_document(
            &tx,
            doc_type,
            source,
            ext_id,
            published_ts,
            seen_ts,
            instrument_id,
            None,
            title,
            body,
            triage_status,
            &sha,
            &rec.get("extra").cloned().unwrap_or_else(|| json!({})),
        )? {
            Some(id) => {
                docs += 1;
                id
            }
            None => tx.query_row(
                "SELECT id FROM documents WHERE source=?1 AND external_id=?2 ORDER BY version DESC LIMIT 1",
                params![source, ext_id],
                |r| r.get(0),
            )?,
        };
        if let Some(s) = rec["signal"].as_object() {
            let scored_ts = s.get("scored_ts").and_then(V::as_i64).unwrap_or(seen_ts);
            ensure!(
                scored_ts >= seen_ts,
                "PiT violation on signal: scored_ts ({scored_ts}) < seen_ts ({seen_ts})"
            );
            let model_version = s
                .get("model_version")
                .and_then(V::as_str)
                .unwrap_or("rule-v1");
            let topic_tag = s
                .get("topic_tag")
                .and_then(V::as_str)
                .context("signal missing topic_tag")?;
            let sentiment = s
                .get("sentiment")
                .and_then(V::as_f64)
                .context("signal missing sentiment")?;
            let urgency = s.get("urgency").and_then(V::as_f64).unwrap_or(0.5);
            let entities = s.get("entities").cloned().unwrap_or_else(|| json!([]));
            tx.execute(
                "INSERT INTO document_signals(doc_id, scored_ts, model_version, topic_tag, sentiment, urgency, entities_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    doc_id,
                    scored_ts,
                    model_version,
                    topic_tag,
                    sentiment,
                    urgency,
                    entities.to_string(),
                ],
            )?;
            signals += 1;
        }
    }
    tx.commit()?;
    Ok(json!({
        "documents_inserted": docs,
        "signals_inserted": signals,
    }))
}

/// Backfill historical OHLCV bars from Yahoo Finance's public chart endpoint.
/// Bars are tagged with `backfill: true` in `extra_json` and deduplicated by
/// instrument and timestamp. Keep completed five-minute bars separate from
/// quotes and coarser history, even when their timestamps coincide.
pub(crate) fn backfill_yahoo(
    db: &mut Connection,
    symbols: &[String],
    range: &str,
    interval: &str,
) -> Result<V> {
    ensure!(!symbols.is_empty(), "Provide at least one Yahoo symbol");
    ensure!(
        matches!(
            range,
            "1d" | "5d" | "1mo" | "3mo" | "6mo" | "1y" | "2y" | "5y"
        ),
        "Unsupported Yahoo range: {range}"
    );
    ensure!(
        matches!(interval, "5m" | "1h" | "1d" | "1wk"),
        "Unsupported Yahoo interval: {interval}"
    );
    ensure!(
        interval != "5m" || matches!(range, "1d" | "5d" | "1mo"),
        "For five-minute bars, choose --range 1d, 5d or 1mo"
    );
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (compatible; EdgeForager/0.4)")
        .build()?;
    let snap_id = format!("yahoo-backfill-{range}-{interval}");
    let mut per_symbol = serde_json::Map::new();
    let mut total_inserted = 0u64;

    for raw_sym in symbols {
        let sym = raw_sym.trim();
        ensure!(
            !sym.is_empty()
                && sym.len() <= 20
                && sym
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'=' | b'-' | b'.' | b'^')),
            "Invalid Yahoo symbol: {sym}"
        );
        let url = format!(
            "https://query1.finance.yahoo.com/v8/finance/chart/{sym}?range={range}&interval={interval}"
        );
        let resp: V = client
            .get(&url)
            .send()
            .with_context(|| format!("Fetching Yahoo chart for {sym}"))?
            .error_for_status()
            .with_context(|| format!("Yahoo HTTP error for {sym}"))?
            .json()
            .with_context(|| format!("Parsing Yahoo JSON for {sym}"))?;
        let result = resp["chart"]["result"]
            .as_array()
            .and_then(|a| a.first())
            .with_context(|| format!("Missing chart result for {sym}"))?;
        let (instrument_id, inserted) =
            store_chart(db, sym, interval, &snap_id, result, crate::now())?;
        total_inserted += inserted;
        per_symbol.insert(instrument_id, json!({"bars_inserted":inserted, "total_bars":result["timestamp"].as_array().map(Vec::len)}));
    }
    Ok(json!({
        "range": range,
        "interval": interval,
        "total_inserted": total_inserted,
        "instruments": per_symbol,
    }))
}

fn store_chart(
    db: &mut Connection,
    sym: &str,
    interval: &str,
    snap_id: &str,
    result: &V,
    received: i64,
) -> Result<(String, u64)> {
    let meta = &result["meta"];
    let five = interval == "5m";
    let market_time = meta["regularMarketTime"].as_i64().unwrap_or_default();
    if five {
        ensure!(
            meta["symbol"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(sym))
                && meta["dataGranularity"] == "5m"
                && market_time > 0,
            "Missing or mismatched five-minute chart for {sym}"
        );
    }
    let itype = meta["instrumentType"].as_str().unwrap_or("EQUITY");
    // Match the canonical asset_class and venue names used by live OpenShell A
    // captures so backfilled bars and live quotes form one continuous series.
    let (asset_class, venue) = if sym.ends_with("=F") || itype == "FUTURE" {
        ("commodities", "futures-energy")
    } else {
        ("stocks", "equities-public")
    };
    let instrument_id = format!("{venue}:{sym}");
    let timestamps = result["timestamp"]
        .as_array()
        .with_context(|| format!("Missing timestamps for {sym}"))?;
    let quote = result["indicators"]["quote"]
        .as_array()
        .and_then(|a| a.first())
        .with_context(|| format!("Missing quote indicators for {sym}"))?;
    let closes = quote["close"].as_array();
    let opens = quote["open"].as_array();
    let highs = quote["high"].as_array();
    let lows = quote["low"].as_array();
    let vols = quote["volume"].as_array();

    let tx = db.transaction()?;
    let first_ts = if five {
        received
    } else {
        timestamps
            .iter()
            .filter_map(V::as_i64)
            .min()
            .unwrap_or_else(crate::now)
    };
    upsert_instrument(
        &tx,
        &instrument_id,
        asset_class,
        venue,
        sym,
        &json!({
            "currency": meta["currency"],
            "exchange": meta["exchangeName"],
            "instrument_type": itype,
            "long_name": meta["longName"],
        }),
        first_ts,
    )?;

    let mut inserted = 0u64;
    for (i, ts_v) in timestamps.iter().enumerate() {
        let event = if five {
            crate::sources::completed_5m(ts_v, market_time, received)
        } else {
            ts_v.as_i64().filter(|&t| t > 0)
        };
        let Some(ts) = event else {
            continue;
        };
        let Some(close) = closes
            .and_then(|a| a.get(i))
            .and_then(V::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
        else {
            continue;
        };
        let exists: Option<i64> = tx
            .query_row(
                "SELECT id FROM observations WHERE instrument_id=?1 AND event_ts=?2
                 AND (snapshot_id GLOB 'yahoo-backfill-*-5m') = ?3 LIMIT 1",
                params![instrument_id, ts, five],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            continue;
        }
        let vol = vols
            .and_then(|a| a.get(i))
            .and_then(V::as_f64)
            .filter(|v| v.is_finite());
        let mut extra = json!({
            "backfill": true,
            "interval": interval,
            "open": opens.and_then(|a| a.get(i)).and_then(V::as_f64),
            "high": highs.and_then(|a| a.get(i)).and_then(V::as_f64),
            "low": lows.and_then(|a| a.get(i)).and_then(V::as_f64),
        });
        // A bar's contract/share count is not a rolling 24-hour total.
        let (seen, volume_24h) = if five {
            extra["bar_volume"] = json!(vols.and_then(|a| a.get(i)).and_then(V::as_u64));
            (received, None)
        } else {
            (ts, vol)
        };
        tx.execute(
            "INSERT INTO observations(instrument_id, event_ts, seen_ts, snapshot_id, mid, bid, ask, volume_24h, extra_json)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, ?6, ?7)",
            params![instrument_id, ts, seen, snap_id, close, volume_24h, extra.to_string()],
        )?;
        inserted += 1;
    }
    tx.commit()?;

    Ok((instrument_id, inserted))
}

#[test]
fn five_minute_bars_are_complete_idempotent_and_visible_only_after_import() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(super::SCHEMA_SQL)?;
    let data = json!({
        "meta":{"symbol":"GC=F","regularMarketTime":2110,"dataGranularity":"5m"},
        "timestamp":[900,1200,1500,1800,2100,2110],
        "indicators":{"quote":[{"close":[110,null,120,130,140,141],"volume":[10,42,null,0,12,13]}]}
    });
    let save = |db: &mut Connection, s: &str| {
        store_chart(db, s, "5m", "yahoo-backfill-5d-5m", &data, 2400)
    };
    assert!(save(&mut db, "SI=F").is_err());
    let (id, n) = save(&mut db, "GC=F")?;
    assert_eq!(n, 3);
    assert_eq!(save(&mut db, "GC=F")?.1, 0);
    let query = |before| super::query::series(&db, &id, 0, before, 100);
    assert_eq!(query(2399)?["count"], 0);
    let set = query(2400)?;
    let bars = set["rows"].as_array().unwrap();
    assert_eq!(bars.len(), 3);
    assert_eq!(bars[0]["event_ts"], 1200);
    assert_eq!(bars[0]["bar_volume"], 10);
    assert!(bars[1]["bar_volume"].is_null());
    assert_eq!(bars[2]["bar_volume"], 0);
    assert_eq!(bars[2]["mid"], 130.);
    assert!(
        bars.iter()
            .all(|b| b["volume_24h"].is_null() && b["interval"] == "5m")
    );
    Ok(())
}

#[test]
fn five_minute_volume_survives_an_hourly_observation_at_the_same_time() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(super::SCHEMA_SQL)?;
    let hourly =
        json!({"timestamp":[3600],"indicators":{"quote":[{"close":[101],"volume":[900]}]}});
    let five = json!({
        "meta":{"symbol":"GC=F","regularMarketTime":3600,"dataGranularity":"5m"},
        "timestamp":[3300],"indicators":{"quote":[{"close":[100],"volume":[12]}]}
    });
    let (id, _) = store_chart(&mut db, "GC=F", "1h", "yahoo-backfill-5d-1h", &hourly, 7200)?;
    let save = |db: &mut Connection, range: &str| {
        store_chart(
            db,
            "GC=F",
            "5m",
            &format!("yahoo-backfill-{range}-5m"),
            &five,
            7300,
        )
    };
    assert_eq!(save(&mut db, "1d")?.1, 1);
    assert_eq!(save(&mut db, "5d")?.1, 0);
    let result = super::query::series(&db, &id, 0, 7300, 10)?;
    let rows = result["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|r| r["mid"] == 100. && r["bar_volume"] == 12)
    );
    assert!(
        rows.iter()
            .any(|r| r["mid"] == 101. && r["bar_volume"].is_null())
    );
    Ok(())
}
