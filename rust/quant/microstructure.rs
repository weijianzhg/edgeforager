//! Market microstructure: Cont–Kukanov–Stoikov (2014) Order Flow Imbalance (OFI)
//! and top-of-book liquidity / spread diagnostics.
//!
//! Works on any series that contains bid/ask prices and sizes (e.g., BBO/MBP-1 CSV/JSONL
//! or warehouse observations with bid/ask + sizes in extra_json). When BBO/size fields
//! are absent (such as Yahoo OHLCV bars), reports missing_fields clearly instead of
//! fabricating zeros.

use super::{
    Bar, DataSourceArgs, load_series,
    math::{mean, round6, std_sample},
};
use anyhow::{Result, ensure};
use clap::Args;
use serde_json::{Value as V, json};

#[derive(Args)]
pub(crate) struct OfiArgs {
    #[command(flatten)]
    pub(crate) source: DataSourceArgs,
    /// Rolling window in bars for cumulative OFI and z-score
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(2..=1000))]
    pub(crate) window: u32,
}

/// Compute strictly causal step-by-step Cont–Kukanov–Stoikov OFI series.
/// Returns None for bars lacking valid (bid, ask, bid_size, ask_size).
pub(crate) fn compute_ofi_series(bars: &[Bar]) -> Vec<Option<f64>> {
    let mut out = vec![None; bars.len()];
    let mut prev: Option<(f64, f64, f64, f64)> = None;
    for (i, b) in bars.iter().enumerate() {
        let cur = match (b.bid, b.ask, b.bid_size, b.ask_size) {
            (Some(pb), Some(pa), Some(qb), Some(qa))
                if pb.is_finite()
                    && pa.is_finite()
                    && qb.is_finite()
                    && qa.is_finite()
                    && pb > 0.0
                    && pa > 0.0
                    && qb >= 0.0
                    && qa >= 0.0 =>
            {
                Some((pb, pa, qb, qa))
            }
            _ => None,
        };
        if let (Some((pb, pa, qb, qa)), Some((pb_prev, pa_prev, qb_prev, qa_prev))) = (cur, prev) {
            let mut e = 0.0;
            if pb >= pb_prev {
                e += qb;
            }
            if pb <= pb_prev {
                e -= qb_prev;
            }
            if pa <= pa_prev {
                e -= qa;
            }
            if pa >= pa_prev {
                e += qa_prev;
            }
            out[i] = Some(e);
        }
        if cur.is_some() {
            prev = cur;
        }
    }
    out
}

pub(crate) fn run(args: OfiArgs, db_path: Option<&std::path::Path>) -> Result<V> {
    let loaded = load_series(&args.source, db_path)?;
    ensure!(
        loaded.bars.len() >= 2,
        "Need at least 2 observations for OFI"
    );

    let spreads_bps: Vec<f64> = loaded
        .bars
        .iter()
        .filter_map(|b| match (b.bid, b.ask) {
            (Some(bid), Some(ask)) if bid > 0.0 && ask >= bid => {
                let mid = 0.5 * (bid + ask);
                Some(((ask - bid) / mid) * 10_000.0)
            }
            _ => None,
        })
        .collect();

    let ofi_steps = compute_ofi_series(&loaded.bars);
    let valid_ofi: Vec<f64> = ofi_steps.iter().filter_map(|&v| v).collect();

    if valid_ofi.is_empty() {
        let mut missing = Vec::new();
        if loaded
            .bars
            .iter()
            .all(|b| b.bid.is_none() || b.ask.is_none())
        {
            missing.push("bid/ask");
        }
        if loaded
            .bars
            .iter()
            .all(|b| b.bid_size.is_none() || b.ask_size.is_none())
        {
            missing.push("bid_size/ask_size");
        }
        return Ok(json!({
            "tool": "ofi",
            "available": false,
            "source": loaded.source_label,
            "series": loaded.stats,
            "missing_fields": missing,
            "spread_bps_summary": if spreads_bps.is_empty() { V::Null } else {
                json!({
                    "count": spreads_bps.len(),
                    "mean_bps": round6(mean(&spreads_bps)),
                    "latest_bps": round6(*spreads_bps.last().unwrap()),
                })
            },
            "hint": "OFI requires top-of-book bid, ask, bid_size, and ask_size (e.g. MBP-1/BBO CSV or JSONL with bid,ask,bid_size,ask_size columns).",
            "warnings": loaded.warnings,
        }));
    }

    let w = (args.window as usize).min(valid_ofi.len());
    let mut rolling_sums = Vec::with_capacity(valid_ofi.len());
    for i in (w - 1)..valid_ofi.len() {
        let sum: f64 = valid_ofi[i + 1 - w..=i].iter().sum();
        rolling_sums.push(sum);
    }
    let latest_ofi = *valid_ofi.last().unwrap();
    let latest_rolling = *rolling_sums.last().unwrap_or(&latest_ofi);
    let roll_mean = mean(&rolling_sums);
    let roll_std = std_sample(&rolling_sums);
    let latest_z = if roll_std > 1e-15 {
        Some((latest_rolling - roll_mean) / roll_std)
    } else {
        None
    };

    // Depth imbalance (bid_size - ask_size) / (bid_size + ask_size)
    let depth_imb: Vec<f64> = loaded
        .bars
        .iter()
        .filter_map(|b| match (b.bid_size, b.ask_size) {
            (Some(qb), Some(qa)) if qb + qa > 0.0 => Some((qb - qa) / (qb + qa)),
            _ => None,
        })
        .collect();

    Ok(json!({
        "tool": "ofi",
        "available": true,
        "causal": true,
        "source": loaded.source_label,
        "series": loaded.stats,
        "window_bars": w,
        "valid_ofi_bars": valid_ofi.len(),
        "latest_step_ofi": round6(latest_ofi),
        "latest_rolling_ofi": round6(latest_rolling),
        "latest_rolling_ofi_zscore": latest_z.map(round6),
        "mean_step_ofi": round6(mean(&valid_ofi)),
        "std_step_ofi": round6(std_sample(&valid_ofi)),
        "latest_depth_imbalance": depth_imb.last().map(|&v| round6(v)),
        "mean_depth_imbalance": if depth_imb.is_empty() { None } else { Some(round6(mean(&depth_imb))) },
        "spread_bps": if spreads_bps.is_empty() { V::Null } else {
            json!({
                "mean_bps": round6(mean(&spreads_bps)),
                "latest_bps": round6(*spreads_bps.last().unwrap()),
            })
        },
        "warnings": loaded.warnings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cont_kukanov_stoikov_ofi_matches_definition() {
        let bars = vec![
            Bar {
                ts: 1,
                price: 100.0,
                bid: Some(99.9),
                ask: Some(100.1),
                bid_size: Some(10.0),
                ask_size: Some(10.0),
                volume: None,
            },
            // Bid rises to 100.0 (size 15 -> +15), ask unchanged (size drops 10->4 -> +10 - 4 = +6) => OFI = +21
            Bar {
                ts: 2,
                price: 100.05,
                bid: Some(100.0),
                ask: Some(100.1),
                bid_size: Some(15.0),
                ask_size: Some(4.0),
                volume: None,
            },
        ];
        let ofi = compute_ofi_series(&bars);
        assert_eq!(ofi[0], None);
        assert!((ofi[1].unwrap() - 21.0).abs() < 1e-9);
    }
}
