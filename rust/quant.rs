//! Pure-Rust, plugin-style quantitative research toolkit for EdgeForager.
//!
//! Designed for zero prompt bloat (progressive discovery via `quant list` and
//! `quant help <tool>`) and chronological evaluation across both
//! the local SQLite warehouse (`--instrument`) and local CSV/JSONL files (`--file`).

pub(crate) mod backtest;
pub(crate) mod bayes;
pub(crate) mod kinematics;
pub(crate) mod math;
pub(crate) mod microstructure;
mod risk;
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
    pub(crate) step_sec: i64,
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
    /// Use only Yahoo backfills at this interval, excluding live snapshots.
    #[arg(long, requires = "instrument")]
    pub(crate) backfill_interval: Option<String>,
    /// Expected observation spacing. Defaults to the first positive interval.
    #[arg(long, value_parser=clap::value_parser!(i64).range(1..))]
    pub(crate) step_sec: Option<i64>,
    /// Maximum number of observations to load (newest rows if truncated)
    #[arg(long, default_value_t = 50000, value_parser = clap::value_parser!(u32).range(10..=50000))]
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
    /// Realised volatility from squared log returns, split by observation spacing
    #[command(alias = "realised-volatility", alias = "realized-volatility")]
    Volatility(risk::RiskArgs),
    /// Current and maximum price drawdown, including recovery if observed
    Drawdown(risk::RiskArgs),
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
                "name": "volatility",
                "category": "risk",
                "causal": true,
                "summary": "Realised volatility in bps over the selected window, split into regular and irregular intervals.",
                "requires": "price series (>= 2 observations) via --instrument or --file"
            },
            {
                "name": "drawdown",
                "category": "risk",
                "causal": true,
                "summary": "Current and maximum price drawdown in bps, with peak, trough and recovery timestamps.",
                "requires": "price series (>= 2 observations) via --instrument or --file"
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
                "summary": "Beta-Bernoulli posterior mean, credible interval and P(p > threshold) from observed outcomes.",
                "requires": "--successes S --failures F"
            },
            {
                "name": "backtest",
                "category": "evaluation",
                "causal": true,
                "summary": "Chronological walk-forward ablation (momentum, wave, OFI, depth, joint book, combined) with costs & block-bootstrap 95% CIs.",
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
            "caveats": "Each scale masks its own warm-up. Supply --step-sec for seconds. Gaps do not create synthetic bars.",
            "example": "quant wavelet --instrument NVDA --periods 4,8,16 --unit bars"
        }),
        "kinematics" => json!({
            "tool": "kinematics",
            "formula": "Rolling mean log-return (velocity), 1st difference of velocity (acceleration), lag 1..5 ACF, Lo-MacKinlay Variance Ratio VR(q), and Rescaled-Range Hurst exponent H (descriptive only).",
            "flags": "--instrument ID | --file PATH [--window 10] [--vr-q 5] [--since UNIX] [--before UNIX]",
            "caveats": "Robust and constant-variance tests are asymptotic. Short samples can bias R/S.",
            "example": "quant kinematics --instrument NVDA --window 10 --vr-q 5"
        }),
        "volatility" | "realised-volatility" | "realized-volatility" => json!({
            "tool": "volatility",
            "formula": "10000 * sqrt(sum(log(P[t]/P[t-1])^2)). No demeaning or annualisation.",
            "flags": "--instrument ID | --file PATH [--window N] [--step-sec S] [--since UNIX] [--before UNIX]",
            "caveats": "Last N returns require N+1 prices. Default is all loaded prices. The total includes intervals differing from step-sec, reported separately as gaps. Variances add, volatilities do not. A missing group or undefined variance share is null.",
            "example": "quant volatility --instrument NVDA --backfill-interval 5m --step-sec 300 --window 12"
        }),
        "drawdown" => json!({
            "tool": "drawdown",
            "formula": "Positive loss in bps = 10000 * (1 - price / running peak). Report the latest loss and the largest observed loss.",
            "flags": "--instrument ID | --file PATH [--window N] [--since UNIX] [--before UNIX]",
            "caveats": "Last N changes require N+1 prices. Default is all loaded prices. Peaks reset at window start. The first worst trough uses the most recent equal peak. Recovery is the first subsequent price at or above that peak, or null. No decline gives a null episode. Intrabar lows are unknown.",
            "example": "quant drawdown --instrument NVDA --backfill-interval 1h --window 24"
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
            "formula": "Conjugate Beta-Bernoulli: p|D ~ Beta(alpha+S, beta+F). Equal-tail credible interval via regularized incomplete beta inversion and P(p > threshold).",
            "flags": "--successes S --failures F [--prior-alpha 1.0] [--prior-beta 1.0] [--threshold 0.5] [--credible 0.95]",
            "caveats": "Assumes exchangeable Bernoulli trials. Posterior shapes must sum to at most 100 million. Use the backtest for overlapping horizons.",
            "example": "quant bayes --successes 68 --failures 32 --threshold 0.5"
        }),
        "backtest" => json!({
            "tool": "backtest",
            "formula": "Online Student-t ridge, matched forecasts. A momentum, B A+wave, C OFI+depth, D B+C, E OFI alone, F depth alone. Resolved labels only. Paired circular bootstrap CIs.",
            "flags": "--instrument ID | --file PATH [--backfill-interval 5m] [--step-sec 300] [--limit 50000] [--horizons 1,3,6] [--periods 4,8,16] [--momentum-window 5] [--cost-bps 2.0] [--min-prob-edge 0.02] [--ridge-lambda 2.0]",
            "caveats": "Regular and gap scores are retrospective splits. Forecast returns overlap. Separate simulation enters next observation and holds one position for h bars. Costs are additional to quoted spreads. No passive fills assumed.",
            "example": "quant backtest --instrument NVDA --horizons 1,3,5 --cost-bps 2.0"
        }),
        other => bail!("Unknown quant tool '{other}'. Run `quant list` to see available tools."),
    };
    let mut doc = doc;
    if name != "bayes" {
        doc["source_options"] = json!(
            "--backfill-interval selects one Yahoo interval. --step-sec defaults to the first spacing. --limit defaults to 50000. Resample sub-second feeds before use."
        );
    }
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
    interval: Option<&str>,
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

    // Do not mix historical bar intervals or live snapshots silently.
    if interval.is_none() {
        let variants:i64=db.query_row(
          "SELECT COUNT(DISTINCT CASE WHEN snapshot_id LIKE 'yahoo-backfill-%' THEN COALESCE(json_extract(extra_json,'$.interval'),'unknown') ELSE 'live' END)
           FROM observations WHERE instrument_id=?1 AND seen_ts<=?2 AND event_ts BETWEEN ?3 AND ?2",
           params![id,effective_before,effective_since],|r|r.get(0))?;
        ensure!(
            variants <= 1,
            "Mixed warehouse series. Pass --backfill-interval (e.g. 5m or 1h) or select one source with --file"
        );
    }
    let mut stmt = db.prepare(
        "SELECT CASE WHEN snapshot_id LIKE 'yahoo-backfill-%' THEN event_ts ELSE MAX(seen_ts,event_ts) END AS available_ts, mid, bid, ask, volume_24h, extra_json
         FROM observations
         WHERE instrument_id = ?1
           AND seen_ts <= ?2
           AND event_ts >= ?3
           AND event_ts <= ?2
           AND (?5 IS NULL OR (snapshot_id LIKE 'yahoo-backfill-%' AND json_extract(extra_json,'$.interval')=?5))
         ORDER BY available_ts DESC, id DESC
         LIMIT ?4",
    )?;
    let mut rows = Vec::new();
    let iter = stmt.query_map(
        params![
            id,
            effective_before,
            effective_since,
            limit as i64,
            interval
        ],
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
        if i > 100_000_000_000_000_000 {
            return Some(i / 1_000_000_000);
        } else if i > 100_000_000_000_000 {
            return Some(i / 1_000_000);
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
                        val.as_i64()
                            .and_then(|n| parse_ts_str(&n.to_string()))
                            .or_else(|| val.as_str().and_then(parse_ts_str))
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
            Some(f) => Some(
                headers
                    .iter()
                    .position(|h| h == &f.to_ascii_lowercase())
                    .with_context(|| format!("CSV missing requested price_field '{f}'"))?,
            ),
            None => find_col(&["price", "mid", "close", "last", "value"]),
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
            let price = parse_opt(price_col).or(match (bid, ask) {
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
    let (source_label, mut bars) = match (&args.instrument, &args.file) {
        (Some(inst), None) => {
            let path = db_path
                .map(Path::to_path_buf)
                .unwrap_or_else(crate::warehouse::default_path);
            load_from_warehouse(
                &path,
                inst,
                args.backfill_interval.as_deref(),
                args.since,
                args.before,
                args.limit as usize + 1,
            )?
        }
        (None, Some(file)) => load_from_file(
            file,
            args.price_field.as_deref(),
            args.since,
            args.before,
            args.limit as usize + 1,
        )?,
        (Some(_), Some(_)) => bail!("Specify either --instrument or --file, not both"),
        (None, None) => bail!("Specify either --instrument ID or --file PATH"),
    };

    ensure!(!bars.is_empty(), "No observations found for {source_label}");

    let truncated = bars.len() > args.limit as usize;
    if truncated {
        bars.remove(0);
    }
    ensure!(
        bars.iter().all(|b| b.price.is_finite() && b.price > 0.),
        "Prices must be finite and positive"
    );
    ensure!(
        bars.windows(2)
            .all(|b| b[1].ts.checked_sub(b[0].ts).is_some_and(|x| x > 0)),
        "Duplicate or invalid timestamps. Resample to one observation per second or slower before analysis."
    );
    let step_sec = args
        .step_sec
        .unwrap_or_else(|| bars.get(1).map_or(1, |b| b.ts - bars[0].ts));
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
    let irregular = dts.iter().any(|d| *d != step_sec as f64);
    let has_bbo_prices = bars.iter().any(|b| b.bid.is_some() && b.ask.is_some());
    let has_bbo_sizes = bars
        .iter()
        .any(|b| b.bid_size.is_some() && b.ask_size.is_some());

    let mut warnings = Vec::new();
    if truncated {
        warnings.push(format!("Truncated to newest {} observations", args.limit));
    }
    if args.instrument.is_some() {
        warnings.push("Warehouse cutoffs apply at query time. Live records use availability time. Historical backfills use vendor bar timestamps and cannot prove historical availability.".into());
    }
    if irregular {
        warnings.push(format!(
            "Irregular timestamps detected (median_dt={median_dt:.1}s, min_dt={min_dt}s, max_dt={max_dt}s); bar-indexed scales reflect observation count rather than uniform wall-clock time."
        ));
    }

    let stats = SeriesStats {
        step_sec,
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
        QuantCmd::Volatility(a) => risk::run(a, db_path, risk::Metric::Volatility),
        QuantCmd::Drawdown(a) => risk::run(a, db_path, risk::Metric::Drawdown),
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

#[cfg(test)]
mod regression {
    use super::*;
    use std::io::Write;

    fn fixture(n: usize, quotes: impl Fn(usize) -> bool, gap: usize) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        writeln!(f, "ts,price,bid,ask,bid_size,ask_size").unwrap();
        for i in 0..n {
            let ts = 1700000000 + i + if i >= gap { 1000 } else { 0 };
            let px = 100. * (0.001 * i as f64 + 0.00001 * (i % 3) as f64).exp();
            let book = if quotes(i) {
                format!("{},{},{},{}", px - 0.01, px + 0.01, i % 7 + 1, i % 11 + 2)
            } else {
                ",,,".into()
            };
            writeln!(f, "{ts},{px},{book}").unwrap();
        }
        f
    }

    fn tool(file: &tempfile::NamedTempFile, cmd: &str, extra: &[&str]) -> V {
        let mut args = vec![cmd, "--file", file.path().to_str().unwrap()];
        args.extend(extra);
        run(
            &args.into_iter().map(String::from).collect::<Vec<_>>(),
            None,
        )
        .unwrap()
    }

    #[test]
    fn warehouse_filter_respects_source_and_availability() {
        let f = tempfile::NamedTempFile::new().unwrap();
        let db = Connection::open(f.path()).unwrap();
        db.execute_batch(r#"
        CREATE TABLE schema_meta(key,value);
        INSERT INTO schema_meta VALUES ('slice_cutoff_ts','500');
        CREATE TABLE instruments(instrument_id,symbol);
        INSERT INTO instruments VALUES('x','X');
        CREATE TABLE observations(id,instrument_id,event_ts,seen_ts,snapshot_id,mid,bid,ask,volume_24h,extra_json);
        INSERT INTO observations VALUES
        (1,'x',100,400,'yahoo-backfill-1mo-5m',5,NULL,NULL,NULL,'{"interval":"5m"}'),
        (2,'x',200,250,'live',6,NULL,NULL,NULL,'{}'),
        (3,'x',300,501,'yahoo-backfill-1mo-5m',7,NULL,NULL,NULL,'{"interval":"5m"}');
        "#).unwrap();
        assert!(load_from_warehouse(f.path(), "x", None, None, None, 10).is_err());
        let (_, bars) =
            load_from_warehouse(f.path(), "x", Some("5m"), None, Some(600), 10).unwrap();
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].price, 5.);
        let (_, live) = load_from_warehouse(f.path(), "x", None, None, Some(300), 10).unwrap();
        assert_eq!(live[0].ts, 250);
    }

    #[test]
    fn risk_tools_are_discoverable_from_the_guest() {
        let list = run(&["quant".into(), "list".into()], None).unwrap();
        for name in ["volatility", "drawdown"] {
            assert!(
                list["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|t| t["name"] == name)
            );
            let doc = run(&["quant".into(), "help".into(), name.into()], None).unwrap();
            assert_eq!(doc["tool"], name);
            assert!(doc["formula"].is_string());
        }
    }

    #[test]
    fn realised_volatility_splits_irregular_returns_without_demeaning() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        writeln!(f, "ts,price\n1,100\n2,200\n5,100\n6,100").unwrap();
        let out = tool(&f, "realised-volatility", &[]);
        assert_eq!(out["realised_volatility_bps"], 9802.581435);
        assert_eq!(out["regular_returns"], 2);
        assert_eq!(out["gap_returns"], 1);
        assert_eq!(out["regular_volatility_bps"], 6931.471806);
        assert_eq!(out["gap_share_of_variance"], 0.5);
        let flat = tool(&f, "volatility", &["--window", "1"]);
        assert_eq!(flat["realised_volatility_bps"], 0.0);
        assert!(flat["gap_volatility_bps"].is_null());
        assert!(flat["gap_share_of_variance"].is_null());
        let gap = tool(&f, "volatility", &["--window", "1", "--before", "5"]);
        assert!(gap["regular_volatility_bps"].is_null());
        assert_eq!(gap["gap_share_of_variance"], 1.0);
    }

    #[test]
    fn drawdown_uses_latest_equal_peak_and_observed_recovery_only() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        writeln!(f, "ts,price\n1,100\n2,100\n3,75\n4,90\n5,100\n6,95").unwrap();
        let out = tool(&f, "drawdown", &[]);
        assert_eq!(out["max_drawdown_bps"], 2500.0);
        assert_eq!(out["current_drawdown_bps"], 500.0);
        assert_eq!(out["bars_since_peak"], 1);
        let episode = &out["max_drawdown_episode"];
        assert_eq!(episode["peak_ts"], 2);
        assert_eq!(episode["trough_ts"], 3);
        assert_eq!(episode["recovery_ts"], 5);
        let past = tool(&f, "drawdown", &["--before", "4"]);
        assert!(past["max_drawdown_episode"]["recovery_ts"].is_null());
        assert_eq!(past["current_drawdown_bps"], 1000.0);
        let rising = tool(&f, "drawdown", &["--window", "2", "--before", "5"]);
        assert_eq!(rising["window_start_ts"], 3);
        assert_eq!(rising["max_drawdown_bps"], 0.0);
        assert!(rising["max_drawdown_episode"].is_null());
    }

    #[test]
    fn risk_windows_require_all_requested_returns() {
        let file = fixture(3, |_| false, 3);
        for name in ["volatility", "drawdown"] {
            for flags in [
                ["--before", "1700000000"],
                ["--window", "3"],
                ["--window", "0"],
            ] {
                let args = [
                    name,
                    "--file",
                    file.path().to_str().unwrap(),
                    flags[0],
                    flags[1],
                ];
                assert!(run(&args.map(str::to_string), None).is_err());
            }
        }
    }

    #[test]
    fn centered_velocity_and_truncation() {
        let file = fixture(31, |_| false, 31);
        let out = tool(&file, "kinematics", &["--window", "10"]);
        assert_eq!(out["latest_velocity_zscore"], -1.380131);
        let out = tool(&file, "kinematics", &["--limit", "20"]);
        assert_eq!(out["series"]["n_obs"], 20);
        assert!(out["warnings"][0].as_str().unwrap().contains("Truncated"));
    }

    #[test]
    fn low_energy_survives_export() {
        let file = fixture(50, |_| false, 50);
        let out = tempfile::NamedTempFile::new().unwrap();
        let summary = tool(
            &file,
            "wavelet",
            &["--periods", "4", "--out", out.path().to_str().unwrap()],
        );
        let raw = std::fs::read_to_string(out.path()).unwrap();
        let row: V = serde_json::from_str(raw.lines().last().unwrap()).unwrap();
        let energy = row["energy"]["p4"].as_f64().unwrap();
        assert!(energy > 0. && energy < 5e-7);
        assert_eq!(row["energy"]["p4"], summary["scales"][0]["latest_energy"]);
    }

    #[test]
    fn matched_book_models_skip_missing_rows_and_restart_after_gaps() {
        let file = fixture(180, |i| (45..160).contains(&i) && i != 100, 120);
        let ofi = tool(&file, "ofi", &["--window", "5"]);
        assert!(ofi["latest_step_ofi"].is_null());
        assert!(ofi["latest_rolling_ofi"].is_null());
        assert!(ofi["latest_depth_imbalance"].is_null());
        let out = tool(&file, "backtest", &["--horizons", "3"]);
        let h = &out["horizons"][0];
        // 115 book rows less one missing quote and three five-step restarts,
        // then 15 training labels with a three-bar horizon.
        assert_eq!(h["n_oos"], 82);
        assert_eq!(h["gaps"]["n_oos"], 3);
        assert_eq!(h["regular"]["n_oos"], 79);
        let models = h["models"].as_object().unwrap();
        assert_eq!(models.len(), 6);
        assert!(models.values().all(|m| m["n_oos"] == h["n_oos"]));
        assert!(h["execution"]["D_combined"]["available"] == false);
    }

    #[test]
    fn quote_midpoint_and_timestamp_units_match_across_formats() {
        let mut csv = tempfile::NamedTempFile::new().unwrap();
        writeln!(
            csv,
            "ts,bid,ask\n1700000000000000,90,110\n1700000001000000,99,101"
        )
        .unwrap();
        let mut json = tempfile::Builder::new()
            .suffix(".jsonl")
            .tempfile()
            .unwrap();
        for ts in [1700000000000_i64, 1700000001000] {
            writeln!(json, "{}", json!({"ts":ts,"bid":99,"ask":101})).unwrap();
        }
        for f in [csv, json] {
            let (_, rows) = load_from_file(f.path(), None, None, None, 100).unwrap();
            assert_eq!(rows[0].ts, 1700000000);
            assert_eq!(rows[0].price, 100.);
            assert_eq!(rows[1].ts - rows[0].ts, 1);
        }
    }
}
