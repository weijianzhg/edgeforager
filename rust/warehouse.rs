//! Point-in-Time (PiT) local SQLite market & social data warehouse.
//!
//! Security and epistemic invariants:
//! - The host owns `state/warehouse.sqlite3` and appends public observations,
//!   versioned documents (news, contract rules, X posts), engagement snapshots,
//!   deterministic NLP signals, settled outcomes and coverage gaps.
//! - OpenShell B NEVER mounts the host warehouse directly; the host materializes
//!   a physically truncated, read-only SQLite slice (`seen_ts <= cutoff`).
//! - OpenShell C receives an unseen holdout slice (`slice_c.sqlite3`) and runs
//!   deterministic verification over observations, liquidity buckets and signals.

pub(crate) mod ingest;
pub(crate) mod query;
pub(crate) mod scenario;
pub(crate) mod slice;

use crate::state;
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand, ValueEnum};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value as V, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) const SCHEMA_SQL: &str = include_str!("warehouse/schema.sql");

const BASE_PAIR: &str = "base-dex:WETH-USDC";

fn base_mid(calc: &V) -> Option<f64> {
    ["eth_usd_mid", "spot_mid_usdc"]
        .iter()
        .find_map(|key| calc[*key].as_f64().filter(|p| p.is_finite() && *p > 0.))
}

pub(crate) fn default_path() -> PathBuf {
    state().join("warehouse.sqlite3")
}

/// Open (and initialize if needed) a writable warehouse database in WAL mode.
pub(crate) fn open(path: impl AsRef<Path>) -> Result<Connection> {
    let path = path.as_ref();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let db =
        Connection::open(path).with_context(|| format!("Opening warehouse {}", path.display()))?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;",
    )?;
    db.execute_batch(SCHEMA_SQL)?;
    Ok(db)
}

/// Open an existing warehouse or PiT slice strictly read-only.
pub(crate) fn open_readonly(path: impl AsRef<Path>) -> Result<Connection> {
    let path = path.as_ref();
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("Opening read-only warehouse {}", path.display()))?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA query_only = ON;")?;
    Ok(db)
}

pub(crate) fn status(db: &Connection, path: Option<&Path>) -> Result<V> {
    let count = |table: &str| -> Result<i64> {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        Ok(db.query_row(&sql, [], |r| r.get(0))?)
    };
    let (earliest_obs, latest_obs): (Option<i64>, Option<i64>) = db.query_row(
        "SELECT MIN(seen_ts), MAX(seen_ts) FROM observations",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (earliest_doc, latest_doc): (Option<i64>, Option<i64>) = db.query_row(
        "SELECT MIN(seen_ts), MAX(seen_ts) FROM documents",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut stmt = db.prepare(
        "SELECT asset_class, COUNT(*) FROM instruments GROUP BY asset_class ORDER BY asset_class",
    )?;
    let mut by_asset = serde_json::Map::new();
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (k, v) = row?;
        by_asset.insert(k, json!(v));
    }
    let size_bytes = path
        .and_then(|p| fs::metadata(p).ok())
        .map(|m| m.len())
        .unwrap_or(0);
    Ok(json!({
        "path": path.map(|p| p.display().to_string()),
        "size_bytes": size_bytes,
        "counts": {
            "instruments": count("instruments")?,
            "observations": count("observations")?,
            "orderbook_buckets": count("orderbook_buckets")?,
            "documents": count("documents")?,
            "social_authors": count("social_authors")?,
            "social_metrics": count("social_metrics")?,
            "document_signals": count("document_signals")?,
            "outcomes": count("outcomes")?,
            "coverage_gaps": count("coverage_gaps")?,
        },
        "instruments_by_asset_class": by_asset,
        "observations_seen_range": [earliest_obs, latest_obs],
        "documents_seen_range": [earliest_doc, latest_doc],
    }))
}

pub(crate) fn export_jsonl(
    db: &Connection,
    out_dir: &Path,
    tables: &[String],
    since: Option<i64>,
    before: Option<i64>,
) -> Result<V> {
    fs::create_dir_all(out_dir)?;
    let all = [
        "instruments",
        "observations",
        "orderbook_buckets",
        "social_authors",
        "documents",
        "social_metrics",
        "document_signals",
        "outcomes",
        "coverage_gaps",
    ];
    let selected: Vec<&str> = if tables.is_empty() {
        all.to_vec()
    } else {
        let mut out = Vec::new();
        for t in tables {
            ensure!(all.contains(&t.as_str()), "Unsupported export table: {t}");
            out.push(t.as_str());
        }
        out
    };
    let since_ts = since.unwrap_or(0);
    let before_ts = before.unwrap_or(i64::MAX);
    let mut exported = serde_json::Map::new();
    for table in selected {
        let sql = match table {
            "instruments" => {
                "SELECT json_object('instrument_id',instrument_id,'asset_class',asset_class,'venue',venue,'symbol',symbol,'metadata_json',metadata_json,'first_seen_ts',first_seen_ts) FROM instruments WHERE first_seen_ts>=?1 AND first_seen_ts<=?2 ORDER BY instrument_id"
            }
            "observations" => {
                "SELECT json_object('id',id,'instrument_id',instrument_id,'event_ts',event_ts,'seen_ts',seen_ts,'snapshot_id',snapshot_id,'mid',mid,'bid',bid,'ask',ask,'volume_24h',volume_24h,'extra_json',extra_json) FROM observations WHERE seen_ts>=?1 AND seen_ts<=?2 ORDER BY seen_ts, id"
            }
            "orderbook_buckets" => {
                "SELECT json_object('id',id,'instrument_id',instrument_id,'event_ts',event_ts,'seen_ts',seen_ts,'side',side,'size_usd',size_usd,'avg_fill',avg_fill,'slippage_bps',slippage_bps) FROM orderbook_buckets WHERE seen_ts>=?1 AND seen_ts<=?2 ORDER BY seen_ts, id"
            }
            "social_authors" => {
                "SELECT json_object('author_id',author_id,'platform',platform,'handle',handle,'list_tag',list_tag,'followers',followers,'updated_ts',updated_ts) FROM social_authors WHERE updated_ts>=?1 AND updated_ts<=?2 ORDER BY author_id"
            }
            "documents" => {
                "SELECT json_object('id',id,'doc_type',doc_type,'source',source,'external_id',external_id,'version',version,'published_ts',published_ts,'seen_ts',seen_ts,'deleted_seen_ts',deleted_seen_ts,'instrument_id',instrument_id,'author_id',author_id,'title',title,'body',body,'triage_status',triage_status,'sha256',sha256,'extra_json',extra_json) FROM documents WHERE seen_ts>=?1 AND seen_ts<=?2 ORDER BY seen_ts, id"
            }
            "social_metrics" => {
                "SELECT json_object('id',id,'doc_id',doc_id,'seen_ts',seen_ts,'likes',likes,'reposts',reposts,'replies',replies,'views',views) FROM social_metrics WHERE seen_ts>=?1 AND seen_ts<=?2 ORDER BY seen_ts, id"
            }
            "document_signals" => {
                "SELECT json_object('id',id,'doc_id',doc_id,'scored_ts',scored_ts,'model_version',model_version,'topic_tag',topic_tag,'sentiment',sentiment,'urgency',urgency,'entities_json',entities_json) FROM document_signals WHERE scored_ts>=?1 AND scored_ts<=?2 ORDER BY scored_ts, id"
            }
            "outcomes" => {
                "SELECT json_object('id',id,'instrument_id',instrument_id,'ref_event_ts',ref_event_ts,'resolved_ts',resolved_ts,'seen_ts',seen_ts,'outcome_type',outcome_type,'value',value,'source_note',source_note) FROM outcomes WHERE seen_ts>=?1 AND seen_ts<=?2 ORDER BY seen_ts, id"
            }
            "coverage_gaps" => {
                "SELECT json_object('id',id,'feed',feed,'start_ts',start_ts,'end_ts',end_ts,'reason',reason) FROM coverage_gaps WHERE start_ts>=?1 AND start_ts<=?2 ORDER BY start_ts, id"
            }
            _ => bail!("Unknown table {table}"),
        };
        let file_path = out_dir.join(format!("{table}.jsonl"));
        let mut writer = std::io::BufWriter::new(fs::File::create(&file_path)?);
        let mut stmt = db.prepare(sql)?;
        let mut rows = stmt.query((since_ts, before_ts))?;
        let mut count = 0u64;
        while let Some(row) = rows.next()? {
            let line: String = row.get(0)?;
            writeln!(writer, "{line}")?;
            count += 1;
        }
        writer.flush()?;
        exported.insert(table.to_owned(), json!(count));
    }
    Ok(json!({
        "out_dir": out_dir.display().to_string(),
        "since": since,
        "before": before,
        "tables": exported
    }))
}

#[derive(Args)]
pub struct WarehouseArgs {
    /// Override warehouse SQLite path (defaults to ~/.edgeforager/state/warehouse.sqlite3)
    #[arg(long)]
    pub db: Option<PathBuf>,
    #[command(subcommand)]
    pub command: WarehouseCmd,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ImportFormat {
    XJsonl,
    DocumentsJsonl,
    ObservationsCsv,
    OutcomesJsonl,
    SnapshotJson,
}

#[derive(Subcommand)]
pub enum WarehouseCmd {
    /// Show table counts, coverage ranges and disk usage
    Status,
    /// Import X feeds, articles/documents, historical observations, outcomes or snapshots
    Import {
        path: PathBuf,
        #[arg(long, value_enum)]
        format: ImportFormat,
    },
    /// Backfill public Yahoo Finance historical OHLCV bars into the local warehouse
    BackfillYahoo {
        /// Comma-separated Yahoo Finance symbols (e.g. ZS=F,ZC=F,DBA,BG,ADM,AGRO,DE)
        #[arg(long, value_delimiter = ',', required = true)]
        symbols: Vec<String>,
        /// Yahoo chart range (use 1d, 5d or 1mo for five-minute bars)
        #[arg(long, default_value = "6mo")]
        range: String,
        /// Yahoo chart interval (5m, 1h, 1d, 1wk)
        #[arg(long, default_value = "1d")]
        interval: String,
    },
    /// Export warehouse tables as JSONL for external inspection (DuckDB/Polars/Python)
    Export {
        out_dir: PathBuf,
        #[arg(long, value_delimiter = ',')]
        tables: Vec<String>,
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        before: Option<i64>,
    },
    /// Materialize a physically truncated, read-only Point-in-Time SQLite slice
    Slice {
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        before: i64,
        #[arg(long)]
        since: Option<i64>,
        #[arg(long)]
        asset_class: Option<String>,
    },
    /// Query the warehouse (or a read-only PiT slice) offline
    Query {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Run the built-in cross-market Energy Supply-Shock PiT replay & validation test
    ReplayScenario {
        /// Optional path to a custom scenario JSON fixture; uses the built-in fixture when omitted
        #[arg(long)]
        fixture: Option<PathBuf>,
    },
}

pub fn cli(args: WarehouseArgs) -> Result<()> {
    let db_path = args.db.unwrap_or_else(default_path);
    match args.command {
        WarehouseCmd::Status => {
            let db = open(&db_path)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&status(&db, Some(&db_path))?)?
            );
        }
        WarehouseCmd::Import { path, format } => {
            let mut db = open(&db_path)?;
            let summary = match format {
                ImportFormat::XJsonl => ingest::import_x_jsonl_file(&mut db, &path)?,
                ImportFormat::DocumentsJsonl => {
                    ingest::import_documents_jsonl_file(&mut db, &path)?
                }
                ImportFormat::ObservationsCsv => {
                    ingest::import_observations_csv_file(&mut db, &path)?
                }
                ImportFormat::OutcomesJsonl => ingest::import_outcomes_jsonl_file(&mut db, &path)?,
                ImportFormat::SnapshotJson => {
                    let bundle = crate::read_json(&path)?;
                    ingest::ingest_bundle(&mut db, &bundle)?
                }
            };
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        WarehouseCmd::BackfillYahoo {
            symbols,
            range,
            interval,
        } => {
            let mut db = open(&db_path)?;
            let summary = ingest::backfill_yahoo(&mut db, &symbols, &range, &interval)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        WarehouseCmd::Export {
            out_dir,
            tables,
            since,
            before,
        } => {
            let db = open_readonly(&db_path)?;
            let summary = export_jsonl(&db, &out_dir, &tables, since, before)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        WarehouseCmd::Slice {
            out,
            before,
            since,
            asset_class,
        } => {
            let src = open_readonly(&db_path)?;
            let summary =
                slice::materialize_slice(&src, &out, before, since, asset_class.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        WarehouseCmd::Query { args } => {
            let db = open_readonly(&db_path)?;
            let argv: Vec<String> = std::iter::once("warehouse".to_owned())
                .chain(args)
                .collect();
            let result = query::run(&db, &argv, None)?;
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        WarehouseCmd::ReplayScenario { fixture } => {
            let report = scenario::run_energy_supply_shock(fixture.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
    }
    Ok(())
}
