//! Local North Star benchmark (`eval`, `inspect`) and live operational telemetry (`audit`).
mod autonomy;
mod dataset;
mod eval;
mod render;
mod score;

use crate::{home, state};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value as V;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    command: Commands,
}

#[derive(clap::Subcommand)]
enum Commands {
    /// List the local benchmark dataset cases, gold answers, and why each matters
    Inspect(InspectArgs),
    /// Check host rules offline or measure unattended agent success with --engine live
    Eval(eval::EvalArgs),
    /// Measure autonomous success on every trial across matching live reports
    Consistency {
        /// Saved live evaluations from repeated attempts with the same configuration
        #[arg(required = true, num_args = 2..)]
        reports: Vec<PathBuf>,
        /// Print structured JSON
        #[arg(long)]
        json: bool,
    },
    /// Audit live ~/.edgeforager/state mandates and show 5-stage decision waterfalls
    Audit(AuditArgs),
    #[command(hide = true)]
    LiveWorker(eval::LiveWorkerArgs),
}

#[derive(clap::Args)]
struct InspectArgs {
    /// Dataset suite to display: smoke or full
    #[arg(long, default_value = "full")]
    suite: String,
    /// Optional custom dataset JSON path (defaults to embedded dataset-v1)
    #[arg(long)]
    dataset: Option<PathBuf>,
    /// Print structured JSON instead of a table
    #[arg(long)]
    json: bool,
}

#[derive(clap::Args)]
struct AuditArgs {
    /// Filter by mandate ID or case-insensitive name substring
    #[arg(long)]
    mandate: Option<String>,
    /// Lookback window in hours (0 = all recorded history)
    #[arg(long, default_value_t = 24)]
    hours: u64,
    /// Number of latest runs per mandate to expand in the 5-stage decision waterfall
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=20))]
    trace_runs: u32,
    /// Target mandate count for scaling projection
    #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..=10000))]
    scale: u32,
    /// Write structured JSON report to this path
    #[arg(long)]
    save_baseline: Option<PathBuf>,
    /// Compare current metrics against a previously saved baseline JSON
    #[arg(long)]
    compare: Option<PathBuf>,
    /// Print structured JSON instead of formatted terminal output
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Debug)]
pub(super) struct MandateInfo {
    pub id: String,
    pub name: String,
    pub interval_seconds: u64,
    pub extras: Vec<String>,
    pub symbols: Vec<String>,
}

#[derive(Clone, Debug)]
pub(super) struct RunEntry {
    pub mandate_id: String,
    pub snapshot_id: Option<String>,
    pub captured: Option<String>,
    pub time: Option<String>,
    pub card_id: Option<String>,
    pub status: String,
    pub verdict: Option<String>,
    pub feed_errors: u64,
    pub sort_ts: i64,
    pub raw: V,
}

#[derive(Default, Debug)]
pub(super) struct WarehouseInventory {
    pub present: bool,
    pub instruments: u64,
    pub observations: u64,
    pub documents: u64,
    pub outcomes: u64,
    pub coverage_gaps: u64,
    pub by_symbol: BTreeMap<String, u64>,
}

pub(super) fn stamp_dt(v: Option<&V>) -> Option<DateTime<Utc>> {
    let s = v?.as_str()?;
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

pub(super) fn stamp_secs(s: Option<&str>) -> Option<i64> {
    let raw = s?;
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|d| d.timestamp())
}

fn read_json_if_exists(path: &Path) -> Result<Option<V>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let bytes = fs::read(path).with_context(|| format!("Reading {}", path.display()))?;
    let val =
        serde_json::from_slice(&bytes).with_context(|| format!("Parsing {}", path.display()))?;
    Ok(Some(val))
}

fn string_vec(v: &V, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(V::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(V::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn collect_symbols(settings: &V) -> Vec<String> {
    let mut out = BTreeSet::new();
    for key in ["stocks", "commodities"] {
        for sym in string_vec(settings, key) {
            if !sym.trim().is_empty() {
                out.insert(sym.trim().to_ascii_uppercase());
            }
        }
    }
    if let Some(plugins) = settings.get("plugins").and_then(V::as_array) {
        for p in plugins {
            if let Some(sym) = p
                .get("params")
                .and_then(|x| x.get("symbol"))
                .and_then(V::as_str)
                && !sym.trim().is_empty()
            {
                out.insert(sym.trim().to_ascii_uppercase());
            }
        }
    }
    out.into_iter().collect()
}

fn load_mandates(home_dir: &Path) -> Result<Vec<MandateInfo>> {
    let mut out = Vec::new();
    let profile = read_json_if_exists(&home_dir.join("profile.json"))?;
    let collection = read_json_if_exists(&home_dir.join("collection.json"))?;
    if let Some(p) = profile.as_ref() {
        let enabled = p
            .get("mandate_enabled")
            .and_then(V::as_bool)
            .unwrap_or(true);
        if enabled {
            let settings = collection.as_ref().unwrap_or(&V::Null);
            out.push(MandateInfo {
                id: "default".to_owned(),
                name: p
                    .get("mandate_name")
                    .and_then(V::as_str)
                    .unwrap_or("Main research")
                    .to_owned(),
                interval_seconds: settings.get("interval").and_then(V::as_u64).unwrap_or(600),
                extras: string_vec(settings, "extras"),
                symbols: collect_symbols(settings),
            });
        }
    }
    if let Some(list) = read_json_if_exists(&home_dir.join("mandates.json"))?
        && let Some(arr) = list.as_array()
    {
        for m in arr {
            let enabled = m.get("enabled").and_then(V::as_bool).unwrap_or(true);
            if !enabled {
                continue;
            }
            let Some(id) = m.get("id").and_then(V::as_str) else {
                continue;
            };
            let settings = m.get("settings").unwrap_or(&V::Null);
            out.push(MandateInfo {
                id: id.to_owned(),
                name: m.get("name").and_then(V::as_str).unwrap_or(id).to_owned(),
                interval_seconds: settings.get("interval").and_then(V::as_u64).unwrap_or(3600),
                extras: string_vec(settings, "extras"),
                symbols: collect_symbols(settings),
            });
        }
    }
    Ok(out)
}

fn parse_run(raw: V, cutoff: Option<i64>) -> Option<RunEntry> {
    let mandate_id = raw.get("mandate_id")?.as_str()?.to_owned();
    let captured = raw.get("captured").and_then(V::as_str).map(str::to_owned);
    let time = raw.get("time").and_then(V::as_str).map(str::to_owned);
    let sort_ts = stamp_secs(time.as_deref()).or_else(|| stamp_secs(captured.as_deref()))?;
    if let Some(min_ts) = cutoff
        && sort_ts < min_ts
    {
        return None;
    }
    let snapshot_id = raw
        .get("snapshot_id")
        .and_then(V::as_str)
        .map(str::to_owned);
    let card_id = raw.get("card_id").and_then(V::as_str).map(str::to_owned);
    let status = raw
        .get("status")
        .and_then(V::as_str)
        .unwrap_or("Unknown")
        .to_owned();
    let verdict = raw.get("verdict").and_then(V::as_str).map(str::to_owned);
    let feed_errors = raw.get("feed_errors").and_then(V::as_u64).unwrap_or(0);
    Some(RunEntry {
        mandate_id,
        snapshot_id,
        captured,
        time,
        card_id,
        status,
        verdict,
        feed_errors,
        sort_ts,
        raw,
    })
}

fn load_runs(state_dir: &Path, cutoff: Option<i64>) -> Result<Vec<RunEntry>> {
    let audit = state_dir.join("audit");
    if !audit.try_exists()? {
        return Ok(Vec::new());
    }
    let mut dedup: BTreeMap<(String, String, String), RunEntry> = BTreeMap::new();
    let mut insert = |entry: RunEntry| {
        let key = (
            entry.mandate_id.clone(),
            entry.snapshot_id.clone().unwrap_or_default(),
            entry
                .captured
                .clone()
                .or_else(|| entry.time.clone())
                .unwrap_or_default(),
        );
        dedup
            .entry(key)
            .and_modify(|existing| {
                if entry.sort_ts >= existing.sort_ts {
                    *existing = entry.clone();
                }
            })
            .or_insert(entry);
    };

    let log = audit.join("mandate_runs.jsonl");
    if log.try_exists()? {
        let file = fs::File::open(&log)?;
        let reader = BufReader::new(file);
        for line in reader.lines() {
            let Ok(line) = line else {
                continue;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(raw) = serde_json::from_str::<V>(trimmed)
                && let Some(entry) = parse_run(raw, cutoff)
            {
                insert(entry);
            }
        }
    }

    let runs_dir = audit.join("runs");
    if runs_dir.try_exists()? && runs_dir.is_dir() {
        for item in fs::read_dir(&runs_dir)? {
            let Ok(item) = item else { continue };
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(Some(raw)) = read_json_if_exists(&path)
                && let Some(entry) = parse_run(raw, cutoff)
            {
                insert(entry);
            }
        }
    }

    Ok(dedup.into_values().collect())
}

fn load_cards_and_traces(
    state_dir: &Path,
    runs: &mut Vec<RunEntry>,
    cutoff: Option<i64>,
) -> Result<(HashMap<String, V>, HashMap<String, V>)> {
    let cards_dir = state_dir.join("cards");
    let traces_dir = state_dir.join("traces");
    let mut cards = HashMap::new();
    let mut traces = HashMap::new();
    let mut linked_cards: BTreeSet<String> = BTreeSet::new();

    for r in runs.iter() {
        if let Some(cid) = &r.card_id {
            linked_cards.insert(cid.clone());
            if let Ok(Some(card)) = read_json_if_exists(&cards_dir.join(format!("{cid}.json"))) {
                cards.insert(cid.clone(), card);
            }
            if let Ok(Some(trace)) = read_json_if_exists(&traces_dir.join(format!("{cid}.json"))) {
                traces.insert(cid.clone(), trace);
            }
        }
    }

    if cards_dir.try_exists()? && cards_dir.is_dir() {
        for item in fs::read_dir(&cards_dir)? {
            let Ok(item) = item else { continue };
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if linked_cards.contains(stem) {
                continue;
            }
            if let Ok(Some(card)) = read_json_if_exists(&path) {
                let ts = stamp_secs(card.get("created_utc").and_then(V::as_str))
                    .or_else(|| stamp_secs(card.get("observed_utc").and_then(V::as_str)));
                if let (Some(min_ts), Some(t)) = (cutoff, ts)
                    && t < min_ts
                {
                    continue;
                }
                if let Some(t) = ts {
                    let cid = card
                        .get("card_id")
                        .and_then(V::as_str)
                        .unwrap_or(stem)
                        .to_owned();
                    let mid = card
                        .get("mandate_id")
                        .and_then(V::as_str)
                        .unwrap_or("default")
                        .to_owned();
                    let trace = read_json_if_exists(&traces_dir.join(format!("{cid}.json")))
                        .ok()
                        .flatten();
                    if let Some(tr) = trace {
                        traces.insert(cid.clone(), tr);
                    }
                    runs.push(RunEntry {
                        mandate_id: mid,
                        snapshot_id: card
                            .get("snapshot_id")
                            .and_then(V::as_str)
                            .map(str::to_owned),
                        captured: card
                            .get("observed_utc")
                            .and_then(V::as_str)
                            .map(str::to_owned),
                        time: card
                            .get("created_utc")
                            .and_then(V::as_str)
                            .map(str::to_owned),
                        card_id: Some(cid.clone()),
                        status: "Completed".to_owned(),
                        verdict: card.get("verdict").and_then(V::as_str).map(str::to_owned),
                        feed_errors: 0,
                        sort_ts: t,
                        raw: serde_json::json!({}),
                    });
                    cards.insert(cid, card);
                }
            }
        }
    }

    Ok((cards, traces))
}

fn load_warehouse(state_dir: &Path) -> WarehouseInventory {
    let db_path = state_dir.join("warehouse.sqlite3");
    if !db_path.is_file() {
        return WarehouseInventory::default();
    }
    let Ok(conn) = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return WarehouseInventory::default();
    };
    let count_table = |table: &str| -> u64 {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        conn.query_row(&sql, [], |r| r.get::<_, i64>(0))
            .ok()
            .filter(|&v| v >= 0)
            .unwrap_or(0) as u64
    };
    let mut by_symbol = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT UPPER(i.symbol), COUNT(o.id)
         FROM instruments i
         LEFT JOIN observations o ON o.instrument_id = i.instrument_id
         GROUP BY UPPER(i.symbol)",
    ) && let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
    {
        for row in rows.flatten() {
            if row.1 >= 0 {
                by_symbol.insert(row.0, row.1 as u64);
            }
        }
    }

    WarehouseInventory {
        present: true,
        instruments: count_table("instruments"),
        observations: count_table("observations"),
        documents: count_table("documents"),
        outcomes: count_table("outcomes"),
        coverage_gaps: count_table("coverage_gaps"),
        by_symbol,
    }
}

fn run_audit(args: AuditArgs) -> Result<()> {
    let home_dir = home();
    let state_dir = state();
    let now = Utc::now();
    let cutoff = if args.hours == 0 {
        None
    } else {
        Some((now - Duration::hours(args.hours as i64)).timestamp())
    };

    let mut mandates = load_mandates(&home_dir)?;
    if let Some(filter) = args.mandate.as_deref() {
        let f_low = filter.to_ascii_lowercase();
        mandates.retain(|m| {
            m.id == filter
                || m.id.to_ascii_lowercase().contains(&f_low)
                || m.name.to_ascii_lowercase().contains(&f_low)
        });
    }

    let mut runs = load_runs(&state_dir, cutoff)?;
    let (cards, traces) = load_cards_and_traces(&state_dir, &mut runs, cutoff)?;
    let warehouse = load_warehouse(&state_dir);
    let auto_swarm = read_json_if_exists(&state_dir.join("audit").join("auto_swarm.json"))?;

    let mut report = score::evaluate(score::EvaluateInput {
        generated_utc: now,
        window_hours: args.hours,
        scale_target: args.scale,
        state_root: &state_dir.to_string_lossy(),
        mandates: &mandates,
        runs: &runs,
        cards: &cards,
        traces: &traces,
        warehouse: &warehouse,
        auto_swarm: auto_swarm.as_ref(),
        trace_runs: args.trace_runs as usize,
    });

    if let Some(base_path) = &args.compare {
        ensure!(
            base_path.is_file(),
            "Baseline file not found: {}",
            base_path.display()
        );
        let base_bytes = fs::read(base_path)
            .with_context(|| format!("Reading baseline {}", base_path.display()))?;
        let baseline: V = serde_json::from_slice(&base_bytes)
            .with_context(|| format!("Parsing baseline {}", base_path.display()))?;
        report["comparison"] = score::compare(&report, &baseline);
    }

    if let Some(save_path) = &args.save_baseline {
        if let Some(parent) = save_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(save_path, serde_json::to_string_pretty(&report)?)
            .with_context(|| format!("Writing baseline {}", save_path.display()))?;
    }

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        render::print(&report);
    }
    Ok(())
}

pub fn run(args: Args) -> Result<()> {
    match args.command {
        Commands::Inspect(a) => {
            let ds = dataset::load(a.dataset.as_deref(), &a.suite, None)?;
            let view = dataset::inspect_view(&ds);
            if a.json {
                println!("{}", serde_json::to_string_pretty(&view)?);
            } else {
                render::print_inspect(&view);
            }
            Ok(())
        }
        Commands::Eval(a) => eval::run(a),
        Commands::Consistency { reports, json } => {
            let result = autonomy::consistency(&reports)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!(
                    "Autonomous success on all {} trials (pass^{})",
                    result["trials"], result["trials"]
                );
                render::print_autonomy(&result);
            }
            Ok(())
        }
        Commands::Audit(a) => run_audit(a),
        Commands::LiveWorker(a) => eval::run_live_worker(a),
    }
}
