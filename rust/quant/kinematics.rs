//! Price kinematics & market regime diagnostics.
//!
//! Computes rolling log-return velocity (1st derivative), acceleration (2nd derivative),
//! realized volatility, lag-1..5 autocorrelation, Lo-MacKinlay Variance Ratio,
//! and Rescaled-Range (R/S) Hurst exponent so an agent can check whether a series
//! exhibits wave/trending persistence vs random walk or mean reversion.

use super::{
    DataSourceArgs, load_series,
    math::{autocorr, hurst_rs, mean, round6, std_sample, two_sided_normal_p, variance_ratio},
    wavelet::log_returns,
};
use anyhow::{Result, ensure};
use clap::Args;
use serde_json::{Value as V, json};

#[derive(Args)]
pub(crate) struct KinematicsArgs {
    #[command(flatten)]
    pub(crate) source: DataSourceArgs,
    /// Rolling window in bars for velocity, acceleration and volatility
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u32).range(2..=500))]
    pub(crate) window: u32,
    /// Variance-ratio aggregation horizon q (bars)
    #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(2..=60))]
    pub(crate) vr_q: u32,
}

pub(crate) fn run(args: KinematicsArgs, db_path: Option<&std::path::Path>) -> Result<V> {
    let loaded = load_series(&args.source, db_path)?;
    let window = args.window as usize;
    let vr_q = args.vr_q as usize;
    ensure!(
        loaded.bars.len() >= window + 3,
        "Need at least {} observations for window={} (got {})",
        window + 3,
        window,
        loaded.bars.len()
    );

    let rets = log_returns(&loaded.bars);
    let r = &rets[1..]; // drop leading 0.0
    let n = r.len();
    let w = window.min(n);

    // Causal rolling velocity (mean log return over window) & acceleration (delta velocity)
    let mut velocities = Vec::with_capacity(n);
    let mut accels = Vec::with_capacity(n);
    for i in 0..n {
        if i + 1 < w {
            continue;
        }
        let v = mean(&r[i + 1 - w..=i]);
        if let Some(&prev_v) = velocities.last() {
            accels.push(v - prev_v);
        }
        velocities.push(v);
    }

    let latest_vel = velocities.last().copied().unwrap_or(0.0);
    let latest_acc = accels.last().copied().unwrap_or(0.0);
    let recent_vol = std_sample(&r[n - w..]);
    let full_vol = std_sample(r);
    let vel_std = std_sample(&velocities);
    let vel_z = if vel_std > 1e-15 {
        Some((latest_vel - mean(&velocities)) / vel_std)
    } else {
        None
    };

    let mut acf = serde_json::Map::new();
    for lag in 1..=5 {
        if let Some(c) = autocorr(r, lag) {
            acf.insert(format!("lag_{lag}"), json!(round6(c)));
        }
    }

    let vr = variance_ratio(r, vr_q).map(|(ratio, z, robust)| {
        json!({
            "q_bars": vr_q,
            "variance_ratio": round6(ratio),
            "robust_z_score": robust.map(round6),
            "robust_p_value": robust.map(|v| round6(two_sided_normal_p(v))),
            "homoskedastic_z_score": round6(z),
            "homoskedastic_p_value": round6(two_sided_normal_p(z)),
        })
    });

    let hurst = hurst_rs(r);

    let first_p = loaded.bars.first().unwrap().price;
    let last_p = loaded.bars.last().unwrap().price;
    let total_ret_bps = if first_p > 0.0 {
        ((last_p / first_p) - 1.0) * 10_000.0
    } else {
        0.0
    };

    Ok(json!({
        "tool": "kinematics",
        "causal": true,
        "source": loaded.source_label,
        "series": loaded.stats,
        "window_bars": w,
        "total_return_bps": round6(total_ret_bps),
        "latest_velocity_bps_per_bar": round6(latest_vel * 10_000.0),
        "latest_velocity_zscore": vel_z.map(round6),
        "latest_acceleration_bps_per_bar2": round6(latest_acc * 10_000.0),
        "recent_volatility_bps": round6(recent_vol * 10_000.0),
        "full_volatility_bps": round6(full_vol * 10_000.0),
        "autocorrelation": acf,
        "variance_ratio": vr,
        "hurst_rs": hurst.map(round6),
        "hurst_caveat": "Descriptive R/S slope only. Finite samples and short memory can bias it. No regime or significance inferred.",
        "warnings": loaded.warnings,
    }))
}
