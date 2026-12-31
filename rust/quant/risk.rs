//! Historical price risk over the selected observations. No annualisation or interpolation.
use super::{Bar, DataSourceArgs, load_series, math::round6};
use anyhow::{Result, ensure};
use clap::Args;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Args)]
pub(super) struct RiskArgs {
    #[command(flatten)]
    source: DataSourceArgs,
    /// Last N price changes (N+1 observations). Defaults to the entire selected series.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=49999))]
    window: Option<u32>,
}

pub(super) enum Metric {
    Volatility,
    Drawdown,
}

pub(super) fn run(args: RiskArgs, db_path: Option<&Path>, metric: Metric) -> Result<Value> {
    let loaded = load_series(&args.source, db_path)?;
    let n = loaded.bars.len();
    let window = args.window.map_or(n - 1, |w| w as usize);
    ensure!(
        window > 0 && n > window,
        "Need at least {} observations for the risk window (got {n})",
        window.max(1) + 1
    );
    let bars = &loaded.bars[n - window - 1..];
    let mut out = match metric {
        Metric::Volatility => volatility(bars, loaded.stats.step_sec),
        Metric::Drawdown => drawdown(bars),
    };
    out["causal"] = json!(true);
    out["source"] = json!(loaded.source_label);
    out["series"] = json!(loaded.stats);
    out["warnings"] = json!(loaded.warnings);
    out["window_bars"] = json!(window);
    out["window_start_ts"] = json!(bars[0].ts);
    out["window_end_ts"] = json!(bars[window].ts);
    Ok(out)
}

fn volatility(bars: &[Bar], step: i64) -> Value {
    let mut regular = 0.0;
    let mut gaps = 0.0;
    let mut gap_count = 0;
    for pair in bars.windows(2) {
        // Subtract logs to keep returns finite even for extreme price ratios.
        let r = pair[1].price.ln() - pair[0].price.ln();
        if pair[1].ts - pair[0].ts == step {
            regular += r * r;
        } else {
            gaps += r * r;
            gap_count += 1;
        }
    }
    let n = bars.len() - 1;
    let total = regular + gaps;
    json!({
        "tool": "volatility",
        "realised_volatility_bps": round6(total.sqrt() * 10_000.0),
        "regular_returns": n - gap_count,
        "gap_returns": gap_count,
        "regular_volatility_bps": (n > gap_count).then(|| round6(regular.sqrt() * 10_000.0)),
        "gap_volatility_bps": (gap_count > 0).then(|| round6(gaps.sqrt() * 10_000.0)),
        "gap_share_of_variance": (total > 0.0).then(|| round6(gaps / total)),
    })
}

fn drawdown(bars: &[Bar]) -> Value {
    let mut high = 0;
    let mut worst = None;
    let mut maximum = 0.0;
    let mut current = 0.0;
    for (i, bar) in bars.iter().enumerate() {
        if bar.price >= bars[high].price {
            high = i;
        }
        current = 1.0 - bar.price / bars[high].price;
        if current > maximum {
            maximum = current;
            worst = Some((high, i));
        }
    }
    let episode = worst.map(|(peak, trough)| {
        let recovery = bars[trough + 1..]
            .iter()
            .find(|b| b.price >= bars[peak].price);
        json!({
            "peak_ts": bars[peak].ts,
            "trough_ts": bars[trough].ts,
            "recovery_ts": recovery.map(|b| b.ts),
            "peak_price": bars[peak].price,
            "trough_price": bars[trough].price,
        })
    });
    json!({
        "tool": "drawdown",
        "max_drawdown_bps": round6(maximum * 10_000.0),
        "max_drawdown_episode": episode,
        "current_drawdown_bps": round6(current * 10_000.0),
        "current_peak_ts": bars[high].ts,
        "bars_since_peak": bars.len() - 1 - high,
    })
}
