//! Read-only analytical and adversarial query interface over the warehouse or
//! a materialized OpenShell B PiT slice (`slice_b.sqlite3`).

use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value as V, json};

#[derive(Parser)]
#[command(name = "warehouse")]
struct QueryCli {
    #[command(subcommand)]
    cmd: QueryCmd,
}

#[derive(Subcommand)]
enum QueryCmd {
    /// Inspect available instruments, date ranges and coverage gaps
    Coverage,
    /// Return point-in-time price series and overlapping coverage gaps
    Series {
        #[arg(long)]
        instrument: String,
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        before: Option<i64>,
        #[arg(long, default_value_t = 200, value_parser = clap::value_parser!(u32).range(1..=2000))]
        limit: u32,
    },
    /// Return executable liquidity & slippage distribution at a target USD size
    Depth {
        #[arg(long)]
        instrument: String,
        #[arg(long, value_parser = ["buy", "sell"])]
        side: String,
        #[arg(long)]
        size_usd: f64,
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        before: Option<i64>,
    },
    /// Full-text search (FTS5) over the latest visible version of clean documents
    Search {
        query: String,
        #[arg(long)]
        doc_type: Option<String>,
        #[arg(long)]
        list_tag: Option<String>,
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        before: Option<i64>,
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..=50))]
        limit: u32,
    },
    /// Measure X/social posting & repost velocity z-score against a rolling baseline
    SocialVelocity {
        #[arg(long)]
        list_tag: String,
        #[arg(long)]
        topic_tag: Option<String>,
        #[arg(long)]
        as_of: i64,
        #[arg(long, default_value_t = 3600)]
        window_seconds: i64,
        #[arg(long, default_value_t = 14)]
        baseline_days: i64,
    },
    /// Adversarial Skeptic check: did the market move BEFORE the social burst?
    LeadLag {
        #[arg(long)]
        list_tag: String,
        #[arg(long)]
        topic_tag: String,
        #[arg(long)]
        instrument: String,
        #[arg(long)]
        since: i64,
        #[arg(long)]
        before: i64,
        #[arg(long, default_value_t = 1.0)]
        min_move_pct: f64,
        #[arg(long, default_value_t = -0.35, allow_negative_numbers = true)]
        max_sentiment: f64,
    },
    /// Query settled ground-truth outcomes
    Outcomes {
        #[arg(long)]
        instrument: Option<String>,
        #[arg(long)]
        outcome_type: Option<String>,
        #[arg(long)]
        before: Option<i64>,
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=500))]
        limit: u32,
    },
    /// Compare multi-asset returns, price percentiles, and optional long/short spread & correlation
    Compare {
        /// Comma-separated instrument IDs (e.g. yahoo-futures:ZS=F,yahoo-equities:BG,yahoo-equities:ADM)
        #[arg(long, value_delimiter = ',')]
        instruments: Vec<String>,
        #[arg(long)]
        long: Option<String>,
        #[arg(long)]
        short: Option<String>,
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        before: Option<i64>,
    },
}

fn slice_cutoff(db: &Connection) -> Result<Option<i64>> {
    let raw: Option<String> = db
        .query_row(
            "SELECT value FROM schema_meta WHERE key = 'slice_cutoff_ts'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(raw.and_then(|s| s.parse::<i64>().ok()))
}

fn clamp_before(requested: Option<i64>, ceiling: Option<i64>) -> i64 {
    match (requested, ceiling) {
        (Some(r), Some(c)) => r.min(c),
        (Some(r), None) => r,
        (None, Some(c)) => c,
        (None, None) => i64::MAX,
    }
}

/// Repeat bounded typed queries against the same host-owned slice staged for B.
/// Neither a shell nor the live warehouse is involved.
#[cfg(analyst_host)]
pub(crate) fn replay(path: &std::path::Path, queries: &[Vec<String>]) -> Result<V> {
    ensure!(
        (1..=3).contains(&queries.len()),
        "Unexpected warehouse query count"
    );
    let db = super::open_readonly(path)?;
    let cutoff = slice_cutoff(&db)?.ok_or_else(|| anyhow::anyhow!("Missing slice cutoff"))?;
    let mut readings = Vec::new();
    for args in queries {
        ensure!(
            args.first().is_some_and(|a| a == "warehouse"),
            "Invalid warehouse operation"
        );
        let parsed = QueryCli::try_parse_from(args)?;
        match &parsed.cmd {
            QueryCmd::SocialVelocity {
                baseline_days,
                as_of,
                ..
            } => ensure!(
                (1..=180).contains(baseline_days) && *as_of > 0,
                "Invalid replay window"
            ),
            QueryCmd::Compare { instruments, .. } => {
                ensure!(instruments.len() <= 12, "Too many instruments")
            }
            _ => {}
        }
        let result = execute(&db, parsed, Some(cutoff))?;
        readings.push(json!({"operation":args[1],"result":result}));
    }
    Ok(json!({"cutoff_ts":cutoff,"readings":readings}))
}

pub(crate) fn run(db: &Connection, args: &[String], ceiling: Option<i64>) -> Result<V> {
    execute(db, QueryCli::try_parse_from(args)?, ceiling)
}

fn execute(db: &Connection, parsed: QueryCli, ceiling: Option<i64>) -> Result<V> {
    let hard_ceiling = match (ceiling, slice_cutoff(db)?) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    match parsed.cmd {
        QueryCmd::Coverage => coverage(db, hard_ceiling),
        QueryCmd::Series {
            instrument,
            since,
            before,
            limit,
        } => series(
            db,
            &instrument,
            since.unwrap_or(0),
            clamp_before(before, hard_ceiling),
            limit,
        ),
        QueryCmd::Depth {
            instrument,
            side,
            size_usd,
            since,
            before,
        } => depth(
            db,
            &instrument,
            &side,
            size_usd,
            since.unwrap_or(0),
            clamp_before(before, hard_ceiling),
        ),
        QueryCmd::Search {
            query,
            doc_type,
            list_tag,
            since,
            before,
            limit,
        } => search(
            db,
            &query,
            doc_type.as_deref(),
            list_tag.as_deref(),
            since.unwrap_or(0),
            clamp_before(before, hard_ceiling),
            limit,
        ),
        QueryCmd::SocialVelocity {
            list_tag,
            topic_tag,
            as_of,
            window_seconds,
            baseline_days,
        } => {
            let effective_as_of = clamp_before(Some(as_of), hard_ceiling);
            social_velocity(
                db,
                &list_tag,
                topic_tag.as_deref(),
                effective_as_of,
                window_seconds,
                baseline_days,
            )
        }
        QueryCmd::LeadLag {
            list_tag,
            topic_tag,
            instrument,
            since,
            before,
            min_move_pct,
            max_sentiment,
        } => lead_lag(
            db,
            &list_tag,
            &topic_tag,
            &instrument,
            since,
            clamp_before(Some(before), hard_ceiling),
            min_move_pct,
            max_sentiment,
        ),
        QueryCmd::Outcomes {
            instrument,
            outcome_type,
            before,
            limit,
        } => outcomes(
            db,
            instrument.as_deref(),
            outcome_type.as_deref(),
            clamp_before(before, hard_ceiling),
            limit,
        ),
        QueryCmd::Compare {
            instruments,
            long,
            short,
            since,
            before,
        } => compare(
            db,
            &instruments,
            long.as_deref(),
            short.as_deref(),
            since.unwrap_or(0),
            clamp_before(before, hard_ceiling),
        ),
    }
}

fn coverage(db: &Connection, ceiling: Option<i64>) -> Result<V> {
    let mut stmt = db.prepare(
        "SELECT i.instrument_id, i.asset_class, i.venue, i.symbol,
                COUNT(o.id), MIN(o.event_ts), MAX(o.event_ts)
         FROM instruments i
         LEFT JOIN observations o ON o.instrument_id = i.instrument_id
         GROUP BY i.instrument_id
         ORDER BY i.asset_class, i.instrument_id",
    )?;
    let mut instruments = Vec::new();
    for r in stmt.query_map([], |row| {
        Ok(json!({
            "instrument_id": row.get::<_, String>(0)?,
            "asset_class": row.get::<_, String>(1)?,
            "venue": row.get::<_, String>(2)?,
            "symbol": row.get::<_, String>(3)?,
            "observations": row.get::<_, i64>(4)?,
            "earliest_event_ts": row.get::<_, Option<i64>>(5)?,
            "latest_event_ts": row.get::<_, Option<i64>>(6)?,
        }))
    })? {
        instruments.push(r?);
    }
    let mut gap_stmt = db.prepare(
        "SELECT feed, start_ts, end_ts, reason FROM coverage_gaps ORDER BY start_ts DESC LIMIT 25",
    )?;
    let mut gaps = Vec::new();
    for r in gap_stmt.query_map([], |row| {
        Ok(json!({
            "feed": row.get::<_, String>(0)?,
            "start_ts": row.get::<_, i64>(1)?,
            "end_ts": row.get::<_, i64>(2)?,
            "reason": row.get::<_, String>(3)?,
        }))
    })? {
        gaps.push(r?);
    }
    Ok(json!({
        "slice_cutoff_ts": ceiling,
        "instruments": instruments,
        "recent_coverage_gaps": gaps,
    }))
}

// Older Base captures stored the calculation but left the normalized mid empty.
// Recover it at read time so existing point-in-time slices stay immutable.
fn saved_extra(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<V> {
    Ok(serde_json::from_str(&row.get::<_, String>(column)?).unwrap_or_default())
}

pub(super) fn series(
    db: &Connection,
    instrument: &str,
    since: i64,
    before: i64,
    limit: u32,
) -> Result<V> {
    let mut stmt = db.prepare(
        "SELECT event_ts, seen_ts, mid, bid, ask, volume_24h, snapshot_id, extra_json
         FROM observations
         WHERE instrument_id = ?1 AND seen_ts >= ?2 AND seen_ts <= ?3
         ORDER BY event_ts DESC, seen_ts DESC
         LIMIT ?4",
    )?;
    let mut rows = Vec::new();
    for r in stmt.query_map(params![instrument, since, before, limit], |row| {
        let mut point = json!({
            "event_ts": row.get::<_, i64>(0)?,
            "seen_ts": row.get::<_, i64>(1)?,
            "mid": row.get::<_, Option<f64>>(2)?,
            "bid": row.get::<_, Option<f64>>(3)?,
            "ask": row.get::<_, Option<f64>>(4)?,
            "volume_24h": row.get::<_, Option<f64>>(5)?,
            "snapshot_id": row.get::<_, String>(6)?,
        });
        if point["snapshot_id"]
            .as_str()
            .is_some_and(|id| id.starts_with("yahoo-backfill-") && id.ends_with("-5m"))
        {
            let extra = saved_extra(row, 7)?;
            point["interval"] = json!("5m");
            point["bar_volume"] = json!(extra["bar_volume"].as_u64());
        }
        if instrument == super::BASE_PAIR {
            let extra = saved_extra(row, 7)?;
            let calc = &extra["calc"];
            if point["mid"].is_null() {
                point["mid"] = json!(super::base_mid(calc));
            }
            // A spot midpoint is not a sized quote. Preserve the route and
            // after-gas amounts without forwarding arbitrary snapshot fields.
            point["block"] = json!(extra["block"].as_u64());
            for size in ["0.07", "0.70"] {
                let leg = &calc["sizes"][size];
                point["sizes"][size] = json!({"net_usdc":leg["net_usdc"].as_f64(),
                    "buy_pool":leg["buy_pool"].as_str(),"sell_pool":leg["sell_pool"].as_str()});
            }
        }
        Ok(point)
    })? {
        rows.push(r?);
    }
    rows.reverse();
    let mut gap_stmt = db.prepare(
        "SELECT feed, start_ts, end_ts, reason FROM coverage_gaps
         WHERE end_ts >= ?1 AND start_ts <= ?2
         ORDER BY start_ts",
    )?;
    let mut gaps = Vec::new();
    for r in gap_stmt.query_map(params![since, before], |row| {
        Ok(json!({
            "feed": row.get::<_, String>(0)?,
            "start_ts": row.get::<_, i64>(1)?,
            "end_ts": row.get::<_, i64>(2)?,
            "reason": row.get::<_, String>(3)?,
        }))
    })? {
        gaps.push(r?);
    }
    let missing_action = if rows.is_empty() {
        let sym = instrument.rsplit(':').next().unwrap_or(instrument);
        Some(format!(
            "No local history for {instrument}. Run on the host: edgeforager warehouse backfill-yahoo --symbols {sym} --range 6mo --interval 1d (or import CSV via edgeforager warehouse import <file.csv> --format observations-csv)."
        ))
    } else {
        None
    };
    Ok(json!({
        "instrument_id": instrument,
        "since": since,
        "before": before,
        "count": rows.len(),
        "rows": rows,
        "coverage_gaps": gaps,
        "missing_data_action": missing_action,
    }))
}

fn depth(
    db: &Connection,
    instrument: &str,
    side: &str,
    size_usd: f64,
    since: i64,
    before: i64,
) -> Result<V> {
    ensure!(
        size_usd.is_finite() && size_usd > 0.0,
        "size_usd must be positive"
    );
    let mut stmt = db.prepare(
        "SELECT event_ts, seen_ts, size_usd, avg_fill, slippage_bps
         FROM orderbook_buckets
         WHERE instrument_id = ?1 AND side = ?2 AND size_usd >= ?3
           AND seen_ts >= ?4 AND seen_ts <= ?5
         ORDER BY size_usd ASC, seen_ts DESC
         LIMIT 200",
    )?;
    let mut slips = Vec::new();
    let mut latest = V::Null;
    for r in stmt.query_map(params![instrument, side, size_usd, since, before], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, f64>(2)?,
            row.get::<_, f64>(3)?,
            row.get::<_, f64>(4)?,
        ))
    })? {
        let (event_ts, seen_ts, bucket_usd, avg_fill, slip) = r?;
        if latest.is_null() {
            latest = json!({
                "event_ts": event_ts,
                "seen_ts": seen_ts,
                "bucket_size_usd": bucket_usd,
                "avg_fill": avg_fill,
                "slippage_bps": slip,
            });
        }
        slips.push(slip);
    }
    slips.sort_by(|a, b| a.total_cmp(b));
    let median = if slips.is_empty() {
        None
    } else {
        Some(slips[slips.len() / 2])
    };
    let p90 = if slips.is_empty() {
        None
    } else {
        Some(slips[((slips.len() - 1) * 9) / 10])
    };
    Ok(json!({
        "instrument_id": instrument,
        "side": side,
        "requested_size_usd": size_usd,
        "samples": slips.len(),
        "median_slippage_bps": median,
        "p90_slippage_bps": p90,
        "latest": latest,
    }))
}

fn search(
    db: &Connection,
    query: &str,
    doc_type: Option<&str>,
    list_tag: Option<&str>,
    since: i64,
    before: i64,
    limit: u32,
) -> Result<V> {
    ensure!(
        !query.trim().is_empty() && query.len() <= 128,
        "Query must be 1..=128 bytes"
    );
    // Quote the literal term for FTS5 safety against syntax injection.
    let fts_query = format!("\"{}\"", query.replace('"', "\"\""));
    let mut stmt = db.prepare(
        "SELECT d.id, d.doc_type, d.source, d.external_id, d.version, d.published_ts, d.seen_ts,
                d.title, d.body, a.handle, a.list_tag,
                (SELECT m.reposts FROM social_metrics m WHERE m.doc_id = d.id AND m.seen_ts <= ?3 ORDER BY m.seen_ts DESC LIMIT 1) AS reposts
         FROM documents_fts f
         JOIN documents d ON d.id = f.rowid
         LEFT JOIN social_authors a ON a.author_id = d.author_id
         WHERE documents_fts MATCH ?1
           AND d.seen_ts >= ?2 AND d.seen_ts <= ?3
           AND d.triage_status = 'clean'
           AND (d.deleted_seen_ts IS NULL OR d.deleted_seen_ts > ?3)
           AND NOT EXISTS (
               SELECT 1 FROM documents newer
               WHERE newer.source = d.source AND newer.external_id = d.external_id
                 AND newer.version > d.version AND newer.seen_ts <= ?3
           )
           AND (?4 IS NULL OR d.doc_type = ?4)
           AND (?5 IS NULL OR a.list_tag = ?5)
         ORDER BY d.seen_ts DESC
         LIMIT ?6",
    )?;
    let mut hits = Vec::new();
    for r in stmt.query_map(
        params![fts_query, since, before, doc_type, list_tag, limit],
        |row| {
            Ok(json!({
                "doc_id": row.get::<_, i64>(0)?,
                "doc_type": row.get::<_, String>(1)?,
                "source": row.get::<_, String>(2)?,
                "external_id": row.get::<_, String>(3)?,
                "version": row.get::<_, i64>(4)?,
                "published_ts": row.get::<_, i64>(5)?,
                "seen_ts": row.get::<_, i64>(6)?,
                "title": row.get::<_, String>(7)?,
                "body": row.get::<_, String>(8)?,
                "handle": row.get::<_, Option<String>>(9)?,
                "list_tag": row.get::<_, Option<String>>(10)?,
                "reposts_at_cutoff": row.get::<_, Option<i64>>(11)?,
                "untrusted": true,
            }))
        },
    )? {
        hits.push(r?);
    }
    Ok(json!({
        "query": query,
        "before": before,
        "returned": hits.len(),
        "untrusted": true,
        "hits": hits,
    }))
}

pub(crate) fn social_velocity(
    db: &Connection,
    list_tag: &str,
    topic_tag: Option<&str>,
    as_of: i64,
    window_seconds: i64,
    baseline_days: i64,
) -> Result<V> {
    ensure!(
        window_seconds >= 60 && baseline_days >= 1,
        "Invalid velocity window"
    );
    let baseline_start = as_of - baseline_days * 86400;
    let bucket_count = ((as_of - baseline_start) / window_seconds).max(1) as usize;

    // Fetch latest visible version of clean posts from this list_tag up to as_of,
    // avoiding double-counting edited posts, with pre-cutoff signal & engagement.
    let mut stmt = db.prepare(
        "SELECT d.id, d.seen_ts,
                COALESCE((SELECT m.reposts FROM social_metrics m WHERE m.doc_id = d.id AND m.seen_ts <= ?2 ORDER BY m.seen_ts DESC LIMIT 1), 0),
                (SELECT s.sentiment FROM document_signals s WHERE s.doc_id = d.id AND s.scored_ts <= ?2 AND (?3 IS NULL OR s.topic_tag = ?3) ORDER BY s.scored_ts DESC LIMIT 1)
         FROM documents d
         JOIN social_authors a ON a.author_id = d.author_id
         WHERE a.list_tag = ?1
           AND d.triage_status = 'clean'
           AND (d.deleted_seen_ts IS NULL OR d.deleted_seen_ts > ?2)
           AND NOT EXISTS (
               SELECT 1 FROM documents newer
               WHERE newer.source = d.source AND newer.external_id = d.external_id
                 AND newer.version > d.version AND newer.seen_ts <= ?2
           )
           AND d.seen_ts > ?4 AND d.seen_ts <= ?2",
    )?;

    let mut post_buckets = vec![0.0_f64; bucket_count];
    let mut repost_buckets = vec![0.0_f64; bucket_count];
    let mut current_sentiments = Vec::new();
    let current_start = as_of - window_seconds;

    for r in stmt.query_map(params![list_tag, as_of, topic_tag, baseline_start], |row| {
        Ok((
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, Option<f64>>(3)?,
        ))
    })? {
        let (seen_ts, reposts, sentiment) = r?;
        if topic_tag.is_some() && sentiment.is_none() {
            continue;
        }
        let idx =
            (((seen_ts - baseline_start - 1) / window_seconds) as usize).min(bucket_count - 1);
        post_buckets[idx] += 1.0;
        repost_buckets[idx] += reposts as f64;
        if seen_ts > current_start
            && let Some(s) = sentiment
        {
            current_sentiments.push(s);
        }
    }

    let current_posts = *post_buckets.last().unwrap_or(&0.0);
    let current_reposts = *repost_buckets.last().unwrap_or(&0.0);
    let history_posts = &post_buckets[..bucket_count.saturating_sub(1)];
    let (mean_posts, std_posts) = mean_std(history_posts);
    let z_posts = if std_posts > 1e-9 {
        (current_posts - mean_posts) / std_posts
    } else if current_posts > mean_posts {
        current_posts - mean_posts
    } else {
        0.0
    };
    let avg_sentiment = if current_sentiments.is_empty() {
        None
    } else {
        Some(current_sentiments.iter().sum::<f64>() / current_sentiments.len() as f64)
    };

    Ok(json!({
        "list_tag": list_tag,
        "topic_tag": topic_tag,
        "as_of": as_of,
        "window_seconds": window_seconds,
        "baseline_buckets": history_posts.len(),
        "current_posts": current_posts as u64,
        "current_reposts": current_reposts as u64,
        "baseline_mean_posts": (mean_posts * 1000.0).round() / 1000.0,
        "baseline_std_posts": (std_posts * 1000.0).round() / 1000.0,
        "velocity_z": (z_posts * 1000.0).round() / 1000.0,
        "avg_sentiment": avg_sentiment.map(|s| (s * 1000.0).round() / 1000.0),
    }))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn lead_lag(
    db: &Connection,
    list_tag: &str,
    topic_tag: &str,
    instrument: &str,
    since: i64,
    before: i64,
    min_move_pct: f64,
    max_sentiment: f64,
) -> Result<V> {
    // 1. Find earliest qualifying social signal in [since, before].
    let first_social: Option<(i64, i64, f64)> = db
        .query_row(
            "SELECT d.published_ts, s.scored_ts, s.sentiment
             FROM document_signals s
             JOIN documents d ON d.id = s.doc_id
             JOIN social_authors a ON a.author_id = d.author_id
             WHERE a.list_tag = ?1
               AND s.topic_tag = ?2
               AND s.sentiment <= ?3
               AND d.triage_status = 'clean'
               AND s.scored_ts >= ?4 AND s.scored_ts <= ?5
             ORDER BY s.scored_ts ASC
             LIMIT 1",
            params![list_tag, topic_tag, max_sentiment, since, before],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;

    // 2. Find baseline market price at/before `since`, then earliest >= min_move_pct jump.
    let base_price: Option<f64> = db
        .query_row(
            "SELECT mid FROM observations
             WHERE instrument_id = ?1 AND seen_ts <= ?2 AND mid IS NOT NULL
             ORDER BY event_ts DESC LIMIT 1",
            params![instrument, since],
            |r| r.get(0),
        )
        .optional()?;

    let mut first_move: Option<(i64, i64, f64)> = None;
    if let Some(p0) = base_price.filter(|p| *p > 0.0) {
        let mut stmt = db.prepare(
            "SELECT event_ts, seen_ts, mid FROM observations
             WHERE instrument_id = ?1 AND seen_ts >= ?2 AND seen_ts <= ?3 AND mid IS NOT NULL
             ORDER BY event_ts ASC",
        )?;
        for r in stmt.query_map(params![instrument, since, before], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, f64>(2)?,
            ))
        })? {
            let (ets, sts, mid) = r?;
            let pct = ((mid - p0) / p0) * 100.0;
            if pct.abs() >= min_move_pct {
                first_move = Some((ets, sts, pct));
                break;
            }
        }
    }

    let (lead_seconds, verdict) = match (first_social, first_move) {
        (Some((_, s_ts, _)), Some((_, m_ts, _))) => {
            let delta = m_ts - s_ts;
            let v = if delta > 0 {
                "SOCIAL_LEADS_MARKET"
            } else if delta < 0 {
                "REVERSE_CAUSALITY_MARKET_LED"
            } else {
                "SIMULTANEOUS"
            };
            (Some(delta), v)
        }
        (Some(_), None) => (None, "SOCIAL_WITHOUT_MARKET_MOVE"),
        (None, Some(_)) => (None, "MARKET_WITHOUT_SOCIAL_SIGNAL"),
        (None, None) => (None, "NO_EVENT"),
    };

    Ok(json!({
        "list_tag": list_tag,
        "topic_tag": topic_tag,
        "instrument_id": instrument,
        "window": [since, before],
        "first_social": first_social.map(|(p, s, sent)| json!({"published_ts": p, "scored_ts": s, "sentiment": sent})),
        "first_market_move": first_move.map(|(e, s, pct)| json!({"event_ts": e, "seen_ts": s, "move_pct": (pct * 1000.0).round() / 1000.0})),
        "lead_seconds": lead_seconds,
        "verdict": verdict,
    }))
}

fn outcomes(
    db: &Connection,
    instrument: Option<&str>,
    outcome_type: Option<&str>,
    before: i64,
    limit: u32,
) -> Result<V> {
    let mut stmt = db.prepare(
        "SELECT instrument_id, ref_event_ts, resolved_ts, seen_ts, outcome_type, value, source_note
         FROM outcomes
         WHERE seen_ts <= ?1
           AND (?2 IS NULL OR instrument_id = ?2)
           AND (?3 IS NULL OR outcome_type = ?3)
         ORDER BY seen_ts DESC
         LIMIT ?4",
    )?;
    let mut rows = Vec::new();
    for r in stmt.query_map(params![before, instrument, outcome_type, limit], |row| {
        Ok(json!({
            "instrument_id": row.get::<_, String>(0)?,
            "ref_event_ts": row.get::<_, i64>(1)?,
            "resolved_ts": row.get::<_, i64>(2)?,
            "seen_ts": row.get::<_, i64>(3)?,
            "outcome_type": row.get::<_, String>(4)?,
            "value": row.get::<_, f64>(5)?,
            "source_note": row.get::<_, String>(6)?,
        }))
    })? {
        rows.push(r?);
    }
    Ok(json!({
        "before": before,
        "count": rows.len(),
        "outcomes": rows,
    }))
}

fn mean_std(xs: &[f64]) -> (f64, f64) {
    if xs.is_empty() {
        return (0.0, 0.0);
    }
    let n = xs.len() as f64;
    let mean = xs.iter().sum::<f64>() / n;
    let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    (mean, var.sqrt())
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn load_series(db: &Connection, inst: &str, since: i64, before: i64) -> Result<Vec<(i64, f64)>> {
    let mut stmt = db.prepare(
        "SELECT event_ts, mid, CASE WHEN mid IS NULL THEN extra_json END FROM observations
         WHERE instrument_id = ?1 AND seen_ts >= ?2 AND seen_ts <= ?3 AND (mid IS NOT NULL OR instrument_id = ?4)
         ORDER BY event_ts ASC",
    )?;
    let mut out = Vec::new();
    let mut rows = stmt.query(params![inst, since, before, super::BASE_PAIR])?;
    while let Some(row) = rows.next()? {
        let price = match row.get::<_, Option<f64>>(1)? {
            Some(p) => Some(p),
            None => super::base_mid(&saved_extra(row, 2)?["calc"]),
        };
        if let Some(price) = price {
            out.push((row.get(0)?, price));
        }
    }
    Ok(out)
}

fn ret_over_bars(pts: &[(i64, f64)], lookback: usize) -> Option<f64> {
    if pts.len() <= lookback {
        return None;
    }
    let last = pts.last()?.1;
    let prev = pts[pts.len() - 1 - lookback].1;
    (prev > 0.0).then(|| ((last - prev) / prev) * 100.0)
}

fn compare(
    db: &Connection,
    instruments: &[String],
    long: Option<&str>,
    short: Option<&str>,
    since: i64,
    before: i64,
) -> Result<V> {
    let mut targets: Vec<String> = instruments.to_vec();
    for extra in [long, short].into_iter().flatten() {
        if !targets.iter().any(|s| s == extra) {
            targets.push(extra.to_owned());
        }
    }
    ensure!(
        !targets.is_empty(),
        "Provide --instruments and/or --long/--short"
    );

    let mut per_inst = serde_json::Map::new();
    let mut loaded = std::collections::BTreeMap::new();
    let mut missing_syms = Vec::new();
    for inst in &targets {
        let pts = load_series(db, inst, since, before)?;
        if pts.is_empty() {
            let sym = inst.rsplit(':').next().unwrap_or(inst).to_owned();
            if !missing_syms.contains(&sym) {
                missing_syms.push(sym);
            }
            per_inst.insert(inst.clone(), json!({"bars": 0}));
            continue;
        }
        let prices: Vec<f64> = pts.iter().map(|(_, p)| *p).collect();
        let first = prices[0];
        let last = *prices.last().unwrap();
        let full_ret = if first > 0.0 {
            Some(((last - first) / first) * 100.0)
        } else {
            None
        };
        let min_p = prices.iter().copied().fold(f64::INFINITY, f64::min);
        let max_p = prices.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let range_pct = if (max_p - min_p).abs() > 1e-12 {
            Some(((last - min_p) / (max_p - min_p)) * 100.0)
        } else {
            None
        };
        let (mean, std) = mean_std(&prices);
        let z = if std > 1e-12 {
            Some((last - mean) / std)
        } else {
            None
        };
        let step_rets: Vec<f64> = prices
            .windows(2)
            .filter(|w| w[0] > 0.0)
            .map(|w| (w[1] - w[0]) / w[0])
            .collect();
        let (_, step_vol) = mean_std(&step_rets);

        per_inst.insert(
            inst.clone(),
            json!({
                "bars": pts.len(),
                "first_ts": pts.first().map(|(t, _)| *t),
                "last_ts": pts.last().map(|(t, _)| *t),
                "first_price": round2(first),
                "last_price": round2(last),
                "ret_5_bars_pct": ret_over_bars(&pts, 5).map(round2),
                "ret_21_bars_pct": ret_over_bars(&pts, 21).map(round2),
                "ret_63_bars_pct": ret_over_bars(&pts, 63).map(round2),
                "ret_full_pct": full_ret.map(round2),
                "range_percentile": range_pct.map(round2),
                "price_zscore": z.map(round2),
                "step_vol_pct": round2(step_vol * 100.0),
            }),
        );
        loaded.insert(inst.clone(), pts);
    }

    let spread = if let (Some(l), Some(s)) = (long, short) {
        let lp = loaded.get(l);
        let sp = loaded.get(s);
        if let (Some(lp), Some(sp)) = (lp, sp) {
            // Align by UTC calendar day (event_ts / 86400) so futures and
            // equities with different session close timestamps match cleanly.
            let l_by_day: std::collections::BTreeMap<i64, f64> =
                lp.iter().map(|(t, p)| (*t / 86400, *p)).collect();
            let s_by_day: std::collections::BTreeMap<i64, f64> =
                sp.iter().map(|(t, p)| (*t / 86400, *p)).collect();
            let aligned: Vec<(i64, f64, f64)> = l_by_day
                .iter()
                .filter_map(|(day, lp_val)| {
                    s_by_day.get(day).map(|sp_val| (*day, *lp_val, *sp_val))
                })
                .collect();
            if aligned.len() >= 2 {
                let l0 = aligned[0].1;
                let s0 = aligned[0].2;
                let l_last = aligned.last().unwrap().1;
                let s_last = aligned.last().unwrap().2;
                let spread_ret_pct = (((l_last - l0) / l0) - ((s_last - s0) / s0)) * 100.0;
                let mut peak = 0.0_f64;
                let mut max_dd = 0.0_f64;
                for (_, lv, sv) in &aligned {
                    let cum = (((lv - l0) / l0) - ((sv - s0) / s0)) * 100.0;
                    if cum > peak {
                        peak = cum;
                    }
                    let dd = peak - cum;
                    if dd > max_dd {
                        max_dd = dd;
                    }
                }
                let lr: Vec<f64> = aligned
                    .windows(2)
                    .map(|w| (w[1].1 - w[0].1) / w[0].1)
                    .collect();
                let sr: Vec<f64> = aligned
                    .windows(2)
                    .map(|w| (w[1].2 - w[0].2) / w[0].2)
                    .collect();
                let (lm, ls) = mean_std(&lr);
                let (sm, ss) = mean_std(&sr);
                let corr = if ls > 1e-12 && ss > 1e-12 {
                    let cov = lr
                        .iter()
                        .zip(&sr)
                        .map(|(a, b)| (a - lm) * (b - sm))
                        .sum::<f64>()
                        / lr.len() as f64;
                    Some(cov / (ls * ss))
                } else {
                    None
                };
                json!({
                    "long": l,
                    "short": s,
                    "aligned_days": aligned.len(),
                    "spread_ret_pct": round2(spread_ret_pct),
                    "spread_max_drawdown_pct": round2(max_dd),
                    "daily_return_correlation": corr.map(|c| (c * 1000.0).round() / 1000.0),
                })
            } else {
                json!({"long": l, "short": s, "aligned_days": aligned.len()})
            }
        } else {
            V::Null
        }
    } else {
        V::Null
    };

    let missing_action = if missing_syms.is_empty() {
        None
    } else {
        Some(format!(
            "Missing local history for {}. Run on the host: edgeforager warehouse backfill-yahoo --symbols {} --range 6mo --interval 1d (or import via edgeforager warehouse import).",
            missing_syms.join(", "),
            missing_syms.join(",")
        ))
    };

    Ok(json!({
        "since": since,
        "before": before,
        "instruments": per_inst,
        "spread": spread,
        "missing_data_action": missing_action,
    }))
}
