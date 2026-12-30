//! Pure-Rust, plugin-style quantitative research toolkit for EdgeForager.
//!
//! Designed for zero prompt bloat (progressive discovery via `quant list` and
//! `quant help <tool>`) and strict Point-in-Time (PiT) causality across both
//! the local SQLite warehouse (`--instrument`) and local CSV/JSONL files (`--file`).

pub(crate) mod backtest;
pub(crate) mod bayes;
pub(crate) mod kinematics;
pub(crate) mod math;
pub(crate) mod microstructure;
pub(crate) mod wavelet;

use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Parser, Subcommand};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value as V, json};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub(crate) struct Bar {
    pub(crate) ts: i64,
    pub(crate) price: f64,
    pub(crate) bid: Option<f64>,
    pub(crate) ask: Option<f64>,
    pub(crate) bid_size: Option<f64>,
    pub(crate) ask_size: Option<f64>,
    #[allow(dead_code)]
    pub(crate) volume: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SeriesStats {
    pub(crate) n_obs: usize,
    pub(crate) first_ts: i64,
    pub(crate) last_ts: i64,
    pub(crate) median_dt_sec: f64,
    pub(crate) min_dt_sec: i64,
    pub(crate) max_dt_sec: i64,
    pub(crate) irregular: bool,
    pub(crate) has_bbo_prices: bool,
    pub(crate) has_bbo_sizes: bool,
}

pub(crate) struct LoadedSeries {
    pub(crate) source_label: String,
    pub(crate) bars: Vec<Bar>,
    pub(crate) stats: SeriesStats,
    pub(crate) warnings: Vec<String>,
}

#[derive(Args, Clone)]
pub(crate) struct DataSourceArgs {
    /// Warehouse instrument ID or symbol (e.g. equities-public:NVDA or NVDA)
    #[arg(long)]
    pub(crate) instrument: Option<String>,
    /// Local CSV or JSONL file (e.g. /sandbox/inputs/quotes.jsonl or exported bars)
    #[arg(long)]
    pub(crate) file: Option<PathBuf>,
    /// Optional numeric column/field name when reading --file (defaults to mid/price/close)
    #[arg(long)]
    pub(crate) price_field: Option<String>,
    /// Inclusive lower Unix timestamp bound
    #[arg(long)]
    pub(crate) since: Option<i64>,
    /// Inclusive upper Unix timestamp bound (clamped to PiT slice cutoff when present)
    #[arg(long)]
    pub(crate) before: Option<i64>,
    /// Maximum number of observations to load (newest rows if truncated)
    #[arg(long, default_value_t = 5000, value_parser = clap::value_parser!(u32).range(10..=50000))]
    pub(crate) limit: u32,
}

#[derive(Args)]
pub struct QuantArgs {
    /// Override warehouse SQLite path (defaults to ~/.edgeforager/state/warehouse.sqlite3)
    #[arg(long)]
    pub db: Option<PathBuf>,
    /// Quant tool and arguments (e.g. `list`, `help wavelet`, `wavelet --instrument NVDA`)
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub args: Vec<String>,
}

#[derive(Parser)]
#[command(name = "quant", disable_help_subcommand = true)]
struct QuantCli {
    #[command(subcommand)]
    cmd: QuantCmd,
}

#[derive(Subcommand)]
enum QuantCmd {
    /// List available quantitative research tools (compact catalog)
    List,
    /// Show exact usage, formulas and caveats for a specific quant tool
    Help { tool: Option<String> },
    /// Strictly causal Morlet Continuous Wavelet Transform (energy, phase, dominant period)
    Wavelet(wavelet::WaveletArgs),
    /// Price kinematics & regime diagnostics (velocity, acceleration, ACF, Variance Ratio, Hurst)
    Kinematics(kinematics::KinematicsArgs),
    /// Market microstructure: Cont-Kukanov-Stoikov Order Flow Imbalance & top-of-book liquidity
    Ofi(microstructure::OfiArgs),
    /// Conjugate Beta-Bernoulli posterior, credible interval and P(p > threshold)
    Bayes(bayes::BayesArgs),
    /// Chronological walk-forward & controlled ablation backtest (Momentum vs Wave vs OFI)
    Backtest(backtest::BacktestArgs),
}

fn catalog() -> V {
    json!({
        "registry": "edgeforager-quant-v1",
        "usage": "quant help <tool> for exact flags, formulas and examples",
        "tools": [
            {
                "name": "wavelet",
                "category": "signal",
                "causal": true,
                "summary": "Strictly causal Morlet CWT: per-scale wave energy E(a,t), energy delta, phase and dominant period.",
                "requires": "price series (--instrument or --file)"
            },
            {
                "name": "kinematics",
                "category": "regime",
                "causal": true,
                "summary": "Rolling log-return velocity, acceleration, volatility, ACF(1..5), Variance Ratio and R/S Hurst exponent.",
                "requires": "price series (--instrument or --file)"
            },
            {
                "name": "ofi",
                "category": "microstructure",
                "causal": true,
                "summary": "Cont-Kukanov-Stoikov Order Flow Imbalance, rolling OFI z-score, spread bps and depth imbalance.",
                "requires": "BBO series with bid, ask, bid_size, ask_size (--instrument or --file)"
            },
            {
                "name": "bayes",
                "category": "inference",
                "causal": true,
                "summary": "Exact Beta-Bernoulli posterior mean, credible interval and P(p > threshold) from observed outcomes.",
                "requires": "--successes S --failures F"
            },
            {
                "name": "backtest",
                "category": "evaluation",
                "causal": true,
                "summary": "Chronological walk-forward ablation (A: momentum, B: wave, C: OFI, D: combined) with costs & block-bootstrap 95% CIs.",
                "requires": "price series (>= 30 bars) via --instrument or --file"
            }
        ]
    })
}

fn help_for(tool: Option<&str>) -> Result<V> {
    let Some(name) = tool else {
        return Ok(catalog());
    };
    let doc = match name {
        "wavelet" => json!({
            "tool": "wavelet",
            "formula": "One-sided causal DC-corrected Morlet kernel on log-returns: W(a,t) = sum_{tau=0}^{L-1} r[t-tau] * psi_a(tau), E(a,t) = |W(a,t)|^2. Strictly zero future leakage.",
            "flags": "--instrument ID | --file PATH [--periods 4,8,16,32] [--unit bars|seconds] [--cycles 4.0] [--since UNIX] [--before UNIX] [--out /sandbox/workspace/wave.jsonl]",
            "caveats": "First warmup_bars are masked (no edge distortion). Check series.median_dt_sec before choosing --unit seconds.",
            "example": "quant wavelet --instrument NVDA --periods 4,8,16 --unit bars"
        }),
        "kinematics" => json!({
            "tool": "kinematics",
            "formula": "Rolling mean log-return (velocity), 1st difference of velocity (acceleration), lag 1..5 ACF, Lo-MacKinlay Variance Ratio VR(q), and Rescaled-Range Hurst exponent H (H>0.5 persistent, H~0.5 random walk, H<0.5 mean-reverting).",
            "flags": "--instrument ID | --file PATH [--window 10] [--vr-q 5] [--since UNIX] [--before UNIX]",
            "caveats": "Run this first to check whether a market shows persistence/wave structure before fitting complex models.",
            "example": "quant kinematics --instrument NVDA --window 10 --vr-q 5"
        }),
        "ofi" => json!({
            "tool": "ofi",
            "formula": "Cont-Kukanov-Stoikov (2014): e_n = I{Pb>=Pb_prev}*qb - I{Pb<=Pb_prev}*qb_prev - I{Pa<=Pa_prev}*qa + I{Pa>=Pa_prev}*qa_prev, plus rolling OFI z-score and (qb-qa)/(qb+qa) depth imbalance.",
            "flags": "--instrument ID | --file PATH [--window 20] [--since UNIX] [--before UNIX]",
            "caveats": "Requires bid, ask, bid_size, ask_size. Reports available:false with missing_fields on OHLCV-only series.",
            "example": "quant ofi --file /sandbox/inputs/bbo.csv --window 20"
        }),
        "bayes" => json!({
            "tool": "bayes",
            "formula": "Conjugate Beta-Bernoulli: p|D ~ Beta(alpha+S, beta+F). Exact credible interval via regularized incomplete beta inversion and P(p > threshold).",
            "flags": "--successes S --failures F [--prior-alpha 1.0] [--prior-beta 1.0] [--threshold 0.5] [--credible 0.95]",
            "caveats": "Assumes exchangeable Bernoulli trials; for overlapping-horizon series, prefer block-bootstrap CIs in quant backtest.",
            "example": "quant bayes --successes 68 --failures 32 --threshold 0.5"
        }),
        "backtest" => json!({
            "tool": "backtest",
            "formula": "Strictly causal walk-forward online Bayesian ridge regression updated only after s + horizon <= t. Compares A_momentum, B_wave, C_microstructure, D_combined across --horizons with transaction --cost-bps and circular block-bootstrap 95% CIs (block_len = horizon).",
            "flags": "--instrument ID | --file PATH [--horizons 1,3,6] [--periods 4,8,16] [--momentum-window 5] [--cost-bps 2.0] [--min-prob-edge 0.02] [--ridge-lambda 2.0]",
            "caveats": "Needs >= 30 observations. Positive brier_improvement and net_bps_delta in ablation_wave_vs_momentum indicate wavelet features added OOS value over momentum.",
            "example": "quant backtest --instrument NVDA --horizons 1,3,5 --cost-bps 2.0"
        }),
        other => bail!("Unknown quant tool '{other}'. Run `quant list` to see available tools."),
    };
    Ok(doc)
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

fn resolve_instrument(db: &Connection, query: &str) -> Result<String> {
    // 1. Exact instrument_id match
    let exact: Option<String> = db
        .query_row(
            "SELECT instrument_id FROM instruments WHERE instrument_id = ?1",
            params![query],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = exact {
        return Ok(id);
    }
    // 2. Case-insensitive symbol match
    let mut stmt = db.prepare(
        "SELECT instrument_id FROM instruments WHERE UPPER(symbol) = UPPER(?1) ORDER BY instrument_id",
    )?;
    let matches: Vec<String> = stmt
        .query_map(params![query], |r| r.get(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    match matches.len() {
        1 => Ok(matches.into_iter().next().unwrap()),
        0 => bail!(
            "Instrument '{query}' not found in warehouse. Run `warehouse coverage` to list available instruments."
        ),
        _ => bail!(
            "Ambiguous symbol '{query}'; matches: {}. Pass the full instrument_id.",
            matches.join(", ")
        ),
    }
}

fn extract_opt_f64(extra: &V, keys: &[&str]) -> Option<f64> {
    keys.iter()
        .find_map(|k| extra.get(*k).and_then(V::as_f64))
        .filter(|v| v.is_finite())
}

fn load_from_warehouse(
    db_path: &Path,
    instrument: &str,
    since: Option<i64>,
    before: Option<i64>,
    limit: usize,
) -> Result<(String, Vec<Bar>)> {
    let db = crate::warehouse::open_readonly(db_path)?;
    let cutoff = slice_cutoff(&db)?;
    let effective_before = match (before, cutoff) {
        (Some(b), Some(c)) => b.min(c),
        (Some(b), None) => b,
        (None, Some(c)) => c,
        (None, None) => i64::MAX,
    };
    let effective_since = since.unwrap_or(0);
    let id = resolve_instrument(&db, instrument)?;

    let mut stmt = db.prepare(
        "SELECT event_ts, mid, bid, ask, volume_24h, extra_json
         FROM observations
         WHERE instrument_id = ?1
           AND seen_ts <= ?2
           AND event_ts >= ?3
           AND event_ts <= ?2
         ORDER BY event_ts DESC, id DESC
         LIMIT ?4",
    )?;
    let mut rows = Vec::new();
    let iter = stmt.query_map(
        params![id, effective_before, effective_since, limit as i64],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<f64>>(1)?,
                r.get::<_, Option<f64>>(2)?,
                r.get::<_, Option<f64>>(3)?,
                r.get::<_, Option<f64>>(4)?,
                r.get::<_, String>(5)?,
            ))
        },
    )?;
    for item in iter {
        let (ts, mid, bid, ask, vol, extra_raw) = item?;
        let price = mid
            .filter(|v| v.is_finite() && *v > 0.0)
            .or(match (bid, ask) {
                (Some(b), Some(a)) if b > 0.0 && a > 0.0 => Some(0.5 * (b + a)),
                _ => None,
            });
        let Some(price) = price else {
            continue;
        };
        let extra: V = serde_json::from_str(&extra_raw).unwrap_or(V::Null);
        let bid_size = extract_opt_f64(&extra, &["bid_size", "bid_sz", "bid_qty", "qb"]);
        let ask_size = extract_opt_f64(&extra, &["ask_size", "ask_sz", "ask_qty", "qa"]);
        let volume = vol.or_else(|| extract_opt_f64(&extra, &["volume", "vol", "size"]));
        rows.push(Bar {
            ts,
            price,
            bid,
            ask,
            bid_size,
            ask_size,
            volume,
        });
    }
    rows.reverse(); // chronological ascending
    Ok((format!("warehouse:{id}"), rows))
}

fn parse_ts_str(s: &str) -> Option<i64> {
    let t = s.trim();
    if let Ok(i) = t.parse::<i64>() {
        // Handle millisecond or nanosecond Unix timestamps gracefully
        if i > 100_000_000_000_000 {
            return Some(i / 1_000_000_000);
        } else if i > 100_000_000_000 {
            return Some(i / 1_000);
        }
        return Some(i);
    }
    chrono::DateTime::parse_from_rfc3339(t)
        .ok()
        .map(|d| d.timestamp())
}

fn load_from_file(
    path: &Path,
    price_field: Option<&str>,
    since: Option<i64>,
    before: Option<i64>,
    limit: usize,
) -> Result<(String, Vec<Bar>)> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut bars = Vec::new();
    let since_ts = since.unwrap_or(i64::MIN);
    let before_ts = before.unwrap_or(i64::MAX);

    if ext == "jsonl" || ext == "ndjson" || ext == "json" {
        let reader = BufReader::new(
            File::open(path).with_context(|| format!("Opening {}", path.display()))?,
        );
        let price_keys: Vec<&str> = match price_field {
            Some(k) => vec![k],
            None => vec!["price", "mid", "close", "last", "small_bps", "value"],
        };
        for line in reader.lines() {
            let line = line?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<V>(trimmed) else {
                continue;
            };
            let ts = ["event_ts", "ts", "timestamp", "t", "time"]
                .iter()
                .find_map(|k| {
                    v.get(*k).and_then(|val| {
                        val.as_i64().or_else(|| val.as_str().and_then(parse_ts_str))
                    })
                });
            let Some(ts) = ts else {
                continue;
            };
            if ts < since_ts || ts > before_ts {
                continue;
            }
            let bid = extract_opt_f64(&v, &["bid", "bid_px", "best_bid"]);
            let ask = extract_opt_f64(&v, &["ask", "ask_px", "best_ask"]);
            let price = extract_opt_f64(&v, &price_keys).or(match (bid, ask) {
                (Some(b), Some(a)) if b > 0.0 && a > 0.0 => Some(0.5 * (b + a)),
                _ => None,
            });
            let Some(price) = price else {
                continue;
            };
            bars.push(Bar {
                ts,
                price,
                bid,
                ask,
                bid_size: extract_opt_f64(&v, &["bid_size", "bid_sz", "bid_qty", "qb"]),
                ask_size: extract_opt_f64(&v, &["ask_size", "ask_sz", "ask_qty", "qa"]),
                volume: extract_opt_f64(&v, &["volume", "vol", "size"]),
            });
        }
    } else {
        let mut rdr =
            csv::Reader::from_path(path).with_context(|| format!("Opening {}", path.display()))?;
        let headers: Vec<String> = rdr
            .headers()?
            .iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .collect();
        let find_col = |names: &[&str]| -> Option<usize> {
            names
                .iter()
                .find_map(|n| headers.iter().position(|h| h == n))
        };
        let ts_col = find_col(&[
            "event_ts",
            "ts",
            "timestamp",
            "t",
            "time",
            "ts_event",
            "datetime",
        ])
        .context("CSV missing timestamp column (expected event_ts/ts/timestamp/t/time)")?;
        let price_col = match price_field {
            Some(f) => headers
                .iter()
                .position(|h| h == &f.to_ascii_lowercase())
                .with_context(|| format!("CSV missing requested price_field '{f}'"))?,
            None => find_col(&["price", "mid", "close", "last", "value"])
                .or_else(|| find_col(&["bid", "bid_px"]))
                .context("CSV missing price column (expected price/mid/close/last)")?,
        };
        let bid_col = find_col(&["bid", "bid_px", "bid_px_00", "best_bid"]);
        let ask_col = find_col(&["ask", "ask_px", "ask_px_00", "best_ask"]);
        let bsz_col = find_col(&["bid_size", "bid_sz", "bid_sz_00", "bid_qty", "qb"]);
        let asz_col = find_col(&["ask_size", "ask_sz", "ask_sz_00", "ask_qty", "qa"]);
        let vol_col = find_col(&["volume", "vol", "size"]);

        for rec in rdr.records() {
            let rec = rec?;
            let Some(ts) = rec.get(ts_col).and_then(parse_ts_str) else {
                continue;
            };
            if ts < since_ts || ts > before_ts {
                continue;
            }
            let parse_opt = |col: Option<usize>| -> Option<f64> {
                col.and_then(|c| rec.get(c))
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
            };
            let bid = parse_opt(bid_col);
            let ask = parse_opt(ask_col);
            let price = parse_opt(Some(price_col)).or(match (bid, ask) {
                (Some(b), Some(a)) if b > 0.0 && a > 0.0 => Some(0.5 * (b + a)),
                _ => None,
            });
            let Some(price) = price else {
                continue;
            };
            bars.push(Bar {
                ts,
                price,
                bid,
                ask,
                bid_size: parse_opt(bsz_col),
                ask_size: parse_opt(asz_col),
                volume: parse_opt(vol_col),
            });
        }
    }

    bars.sort_by_key(|b| b.ts);
    if bars.len() > limit {
        bars = bars.split_off(bars.len() - limit);
    }
    Ok((format!("file:{}", path.display()), bars))
}

pub(crate) fn load_series(args: &DataSourceArgs, db_path: Option<&Path>) -> Result<LoadedSeries> {
    let (source_label, bars) = match (&args.instrument, &args.file) {
        (Some(inst), None) => {
            let path = db_path
                .map(Path::to_path_buf)
                .unwrap_or_else(crate::warehouse::default_path);
            load_from_warehouse(&path, inst, args.since, args.before, args.limit as usize)?
        }
        (None, Some(file)) => load_from_file(
            file,
            args.price_field.as_deref(),
            args.since,
            args.before,
            args.limit as usize,
        )?,
        (Some(_), Some(_)) => bail!("Specify either --instrument or --file, not both"),
        (None, None) => bail!("Specify either --instrument ID or --file PATH"),
    };

    ensure!(!bars.is_empty(), "No observations found for {source_label}");

    let mut dts: Vec<f64> = bars
        .windows(2)
        .map(|w| (w[1].ts - w[0].ts) as f64)
        .filter(|&dt| dt > 0.0)
        .collect();
    let median_dt = if dts.is_empty() {
        0.0
    } else {
        math::median(&dts)
    };
    dts.sort_by(|a, b| a.total_cmp(b));
    let min_dt = dts.first().copied().unwrap_or(0.0) as i64;
    let max_dt = dts.last().copied().unwrap_or(0.0) as i64;
    let irregular = median_dt > 0.0 && (max_dt as f64) > median_dt * 3.0;
    let has_bbo_prices = bars.iter().any(|b| b.bid.is_some() && b.ask.is_some());
    let has_bbo_sizes = bars
        .iter()
        .any(|b| b.bid_size.is_some() && b.ask_size.is_some());

    let mut warnings = Vec::new();
    if irregular {
        warnings.push(format!(
            "Irregular timestamps detected (median_dt={median_dt:.1}s, min_dt={min_dt}s, max_dt={max_dt}s); bar-indexed scales reflect observation count rather than uniform wall-clock time."
        ));
    }

    let stats = SeriesStats {
        n_obs: bars.len(),
        first_ts: bars.first().unwrap().ts,
        last_ts: bars.last().unwrap().ts,
        median_dt_sec: math::round6(median_dt),
        min_dt_sec: min_dt,
        max_dt_sec: max_dt,
        irregular,
        has_bbo_prices,
        has_bbo_sizes,
    };

    Ok(LoadedSeries {
        source_label,
        bars,
        stats,
        warnings,
    })
}

/// Dispatch a `quant ...` invocation (used by both OpenShell B guest and host CLI).
pub(crate) fn run(args: &[String], db_path: Option<&Path>) -> Result<V> {
    if args.is_empty() || args.len() == 1 && args[0] == "quant" {
        return Ok(catalog());
    }
    let argv: Vec<String> = if args.first().is_some_and(|s| s == "quant") {
        args.to_vec()
    } else {
        std::iter::once("quant".to_owned())
            .chain(args.iter().cloned())
            .collect()
    };
    let cli = QuantCli::try_parse_from(&argv).map_err(|e| anyhow::anyhow!("{e}"))?;
    match cli.cmd {
        QuantCmd::List => Ok(catalog()),
        QuantCmd::Help { tool } => help_for(tool.as_deref()),
        QuantCmd::Wavelet(a) => wavelet::run(a, db_path),
        QuantCmd::Kinematics(a) => kinematics::run(a, db_path),
        QuantCmd::Ofi(a) => microstructure::run(a, db_path),
        QuantCmd::Bayes(a) => bayes::run(a),
        QuantCmd::Backtest(a) => backtest::run(a, db_path),
    }
}

/// Host CLI entrypoint (`edgeforager quant ...`).
pub fn cli(args: QuantArgs) -> Result<()> {
    let db_path = args.db.unwrap_or_else(crate::warehouse::default_path);
    let out = run(&args.args, Some(&db_path))?;
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
