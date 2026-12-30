//! Strictly causal chronological walk-forward & controlled ablation backtester.
//!
//! Directly tests whether causal wavelet energy and/or Order Flow Imbalance (OFI)
//! add out-of-sample predictive value over baseline momentum across one or more
//! forward horizons:
//!   - A_momentum:       rolling return velocity
//!   - B_wave:           momentum + causal Morlet wavelet energy & directional wave
//!   - C_microstructure: Cont-Kukanov-Stoikov OFI + depth imbalance (when BBO present)
//!   - D_combined:       momentum + wavelet (+ microstructure if present)
//!   - E_bayesian:       online Bayesian ridge posterior predictive probability
//!
//! Enforces strict Point-in-Time discipline: when forecasting horizon `h` at bar `t`,
//! the model is only updated with training pairs `(x_s, y_s)` whose outcome resolved
//! at or before `t` (`s + h <= t`). Uses circular block bootstrap (block_len = h)
//! to report 95% CIs that account for overlapping horizons.

use super::{
    DataSourceArgs,
    bayes::BayesianRidge,
    load_series,
    math::{block_bootstrap_mean_ci, mean, round6, spearman, std_sample},
    microstructure::compute_ofi_series,
    wavelet::{compute_causal_wavelets, log_returns},
};
use anyhow::{Result, ensure};
use clap::Args;
use serde_json::{Value as V, json};

#[derive(Args)]
pub(crate) struct BacktestArgs {
    #[command(flatten)]
    pub(crate) source: DataSourceArgs,
    /// Comma-separated forward horizons in bars (e.g. 1,3,6,12)
    #[arg(long, value_delimiter = ',', default_values_t = vec![1usize, 3, 6])]
    pub(crate) horizons: Vec<usize>,
    /// Comma-separated causal wavelet periods in bars
    #[arg(long, value_delimiter = ',', default_values_t = vec![4.0, 8.0, 16.0])]
    pub(crate) periods: Vec<f64>,
    /// Momentum lookback window in bars
    #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=200))]
    pub(crate) momentum_window: u32,
    /// Round-trip transaction/spread cost in bps subtracted per signal trade
    #[arg(long, default_value_t = 2.0)]
    pub(crate) cost_bps: f64,
    /// Minimum probability edge above 0.50 required to enter a directional trade (e.g. 0.02 -> p >= 0.52 or <= 0.48)
    #[arg(long, default_value_t = 0.02)]
    pub(crate) min_prob_edge: f64,
    /// Ridge prior penalty lambda for online models
    #[arg(long, default_value_t = 2.0)]
    pub(crate) ridge_lambda: f64,
}

struct EvalMetrics {
    n_oos: usize,
    n_trades: usize,
    directional_acc: f64,
    acc_ci_95: (f64, f64),
    ic_spearman: Option<f64>,
    brier_score: f64,
    mean_net_bps: f64,
    net_bps_ci_95: (f64, f64),
    gross_mean_bps: f64,
    sharpe_per_bar: Option<f64>,
    max_drawdown_bps: f64,
}

impl EvalMetrics {
    fn to_json(&self) -> V {
        json!({
            "n_oos": self.n_oos,
            "n_trades": self.n_trades,
            "directional_accuracy": round6(self.directional_acc),
            "accuracy_ci_95": [round6(self.acc_ci_95.0), round6(self.acc_ci_95.1)],
            "ic_spearman": self.ic_spearman.map(round6),
            "brier_score": round6(self.brier_score),
            "gross_mean_bps": round6(self.gross_mean_bps),
            "net_mean_bps": round6(self.mean_net_bps),
            "net_bps_ci_95": [round6(self.net_bps_ci_95.0), round6(self.net_bps_ci_95.1)],
            "sharpe_per_obs": self.sharpe_per_bar.map(round6),
            "max_drawdown_bps": round6(self.max_drawdown_bps),
        })
    }
}

/// Evaluate one feature set strictly walk-forward at horizon `h` bars.
fn evaluate_model(
    features: &[Option<Vec<f64>>],
    prices: &[f64],
    horizon: usize,
    cost_bps: f64,
    min_prob_edge: f64,
    lambda: f64,
    seed: u64,
) -> Option<EvalMetrics> {
    let n = prices.len();
    if n <= horizon + 20 {
        return None;
    }
    let dim = features.iter().find_map(|f| f.as_ref().map(|v| v.len()))?;
    // Prepend intercept 1.0 -> dim + 1
    let mut model = BayesianRidge::new(dim + 1, lambda);

    // Running causal standardization (Welford-like online mean/var) per feature
    let mut feat_count = 0usize;
    let mut feat_mean = vec![0.0; dim];
    let mut feat_m2 = vec![0.0; dim];

    let mut preds = Vec::new();
    let mut actuals = Vec::new();
    let mut hits = Vec::new();
    let mut briers = Vec::new();
    let mut gross_rets_bps = Vec::new();
    let mut net_rets_bps = Vec::new();
    let mut n_trades = 0usize;

    // Cache standardized feature vectors at each bar t so delayed update at t + h
    // uses the exact feature vector that was observable at bar t.
    let mut std_feats: Vec<Option<Vec<f64>>> = vec![None; n];

    for t in 0..(n - horizon) {
        // 1. Ingest any past observation s whose outcome has NOW resolved (s + horizon == t)
        if t >= horizon {
            let s = t - horizon;
            if let Some(ref xs) = std_feats[s]
                && prices[s] > 0.0
                && prices[t] > 0.0
            {
                let y_s = (prices[t] / prices[s]).ln();
                model.update(xs, y_s);
            }
        }

        // 2. Standardize current bar's raw features causally (using stats up to t)
        let Some(ref raw) = features[t] else {
            continue;
        };
        feat_count += 1;
        let mut z_vec = Vec::with_capacity(dim + 1);
        z_vec.push(1.0); // intercept
        for j in 0..dim {
            let delta = raw[j] - feat_mean[j];
            feat_mean[j] += delta / feat_count as f64;
            let delta2 = raw[j] - feat_mean[j];
            feat_m2[j] += delta * delta2;
            let sd = if feat_count > 2 {
                (feat_m2[j] / (feat_count - 1) as f64).max(1e-12).sqrt()
            } else {
                1.0
            };
            z_vec.push(((raw[j] - feat_mean[j]) / sd).clamp(-5.0, 5.0));
        }

        // 3. Predict out-of-sample BEFORE outcome at t + horizon is ever seen
        if let Some((pred_ret, prob_up)) = model.predict(&z_vec) {
            let p0 = prices[t];
            let p1 = prices[t + horizon];
            if p0 > 0.0 && p1 > 0.0 {
                let fwd_ret = (p1 / p0).ln();
                let y_up = if fwd_ret > 0.0 { 1.0 } else { 0.0 };
                let hit = if (prob_up >= 0.5 && fwd_ret > 0.0) || (prob_up < 0.5 && fwd_ret < 0.0) {
                    1.0
                } else {
                    0.0
                };
                let brier = (prob_up - y_up).powi(2);

                let side = if prob_up >= 0.5 + min_prob_edge {
                    1.0
                } else if prob_up <= 0.5 - min_prob_edge {
                    -1.0
                } else {
                    0.0
                };
                let gross_bps = side * fwd_ret * 10_000.0;
                let net_bps = if side != 0.0 {
                    n_trades += 1;
                    gross_bps - cost_bps
                } else {
                    0.0
                };

                preds.push(pred_ret);
                actuals.push(fwd_ret);
                hits.push(hit);
                briers.push(brier);
                gross_rets_bps.push(gross_bps);
                net_rets_bps.push(net_bps);
            }
        }

        std_feats[t] = Some(z_vec);
    }

    let n_oos = hits.len();
    if n_oos < 10 {
        return None;
    }

    let block_len = horizon.max(1);
    let acc_ci = block_bootstrap_mean_ci(&hits, block_len, 400, seed);
    let net_ci = block_bootstrap_mean_ci(&net_rets_bps, block_len, 400, seed ^ 0x55aa_1234);

    let mean_net = mean(&net_rets_bps);
    let std_net = std_sample(&net_rets_bps);
    let sharpe = if std_net > 1e-12 {
        Some(mean_net / std_net)
    } else {
        None
    };

    // Cumulative equity curve & max drawdown (bps)
    let mut equity = 0.0_f64;
    let mut peak = 0.0_f64;
    let mut max_dd = 0.0_f64;
    for &r in &net_rets_bps {
        equity += r;
        if equity > peak {
            peak = equity;
        }
        let dd = peak - equity;
        if dd > max_dd {
            max_dd = dd;
        }
    }

    Some(EvalMetrics {
        n_oos,
        n_trades,
        directional_acc: mean(&hits),
        acc_ci_95: acc_ci,
        ic_spearman: spearman(&preds, &actuals),
        brier_score: mean(&briers),
        mean_net_bps: mean_net,
        net_bps_ci_95: net_ci,
        gross_mean_bps: mean(&gross_rets_bps),
        sharpe_per_bar: sharpe,
        max_drawdown_bps: max_dd,
    })
}

pub(crate) fn run(args: BacktestArgs, db_path: Option<&std::path::Path>) -> Result<V> {
    ensure!(!args.horizons.is_empty(), "Provide at least one horizon");
    ensure!(
        !args.periods.is_empty(),
        "Provide at least one wavelet period"
    );
    let loaded = load_series(&args.source, db_path)?;
    let n = loaded.bars.len();
    ensure!(
        n >= 30,
        "Need at least 30 observations for walk-forward backtest (got {n})"
    );

    let prices: Vec<f64> = loaded.bars.iter().map(|b| b.price).collect();
    let returns = log_returns(&loaded.bars);
    let ws = compute_causal_wavelets(&returns, &args.periods, 3.5);
    let ofi_steps = compute_ofi_series(&loaded.bars);
    let has_ofi = ofi_steps.iter().filter(|v| v.is_some()).count() >= 25;

    // Build strictly causal feature matrices for each ablation
    let w = args.momentum_window as usize;
    let mut feat_a: Vec<Option<Vec<f64>>> = vec![None; n]; // A: Momentum (velocity + accel)
    let mut feat_b: Vec<Option<Vec<f64>>> = vec![None; n]; // B: Wave (momentum + causal wavelet energy + real)
    let mut feat_c: Vec<Option<Vec<f64>>> = vec![None; n]; // C: Microstructure (OFI + depth imbalance)
    let mut feat_d: Vec<Option<Vec<f64>>> = vec![None; n]; // D: Combined

    let mut rolling_ofi = 0.0;
    let mut ofi_buf = std::collections::VecDeque::new();

    for t in 0..n {
        // Momentum velocity & acceleration
        let mom = if t > w {
            let v_now = mean(&returns[t + 1 - w..=t]);
            let v_prev = mean(&returns[t - w..t]);
            Some((v_now, v_now - v_prev))
        } else {
            None
        };

        // Causal wavelet features across scales
        let wave: Option<Vec<f64>> = {
            let mut v = Vec::with_capacity(ws.periods_bars.len() * 2);
            let mut ok = true;
            for s in 0..ws.periods_bars.len() {
                if let (Some(e), Some(re)) = (ws.energies[s][t], ws.real_parts[s][t]) {
                    v.push(e);
                    v.push(re);
                } else {
                    ok = false;
                    break;
                }
            }
            if ok { Some(v) } else { None }
        };

        // Microstructure features
        if let Some(o) = ofi_steps[t] {
            ofi_buf.push_back(o);
            rolling_ofi += o;
            if ofi_buf.len() > w
                && let Some(old) = ofi_buf.pop_front()
            {
                rolling_ofi -= old;
            }
        }
        let micro = if has_ofi && ofi_buf.len() >= w {
            let depth_imb = match (loaded.bars[t].bid_size, loaded.bars[t].ask_size) {
                (Some(qb), Some(qa)) if qb + qa > 0.0 => (qb - qa) / (qb + qa),
                _ => 0.0,
            };
            Some(vec![rolling_ofi, depth_imb])
        } else {
            None
        };

        if let Some((vel, acc)) = mom {
            feat_a[t] = Some(vec![vel, acc]);
            if let Some(ref wv) = wave {
                let mut b_vec = vec![vel, acc];
                b_vec.extend_from_slice(wv);
                feat_b[t] = Some(b_vec.clone());
                if let Some(ref mc) = micro {
                    b_vec.extend_from_slice(mc);
                }
                feat_d[t] = Some(b_vec);
            }
        }
        if let Some(mc) = micro {
            feat_c[t] = Some(mc);
        }
    }

    let mut horizon_results = Vec::new();
    for &h in &args.horizons {
        if h == 0 || h >= n / 2 {
            continue;
        }
        let eval_a = evaluate_model(
            &feat_a,
            &prices,
            h,
            args.cost_bps,
            args.min_prob_edge,
            args.ridge_lambda,
            101 + h as u64,
        );
        let eval_b = evaluate_model(
            &feat_b,
            &prices,
            h,
            args.cost_bps,
            args.min_prob_edge,
            args.ridge_lambda,
            202 + h as u64,
        );
        let eval_c = if has_ofi {
            evaluate_model(
                &feat_c,
                &prices,
                h,
                args.cost_bps,
                args.min_prob_edge,
                args.ridge_lambda,
                303 + h as u64,
            )
        } else {
            None
        };
        let eval_d = evaluate_model(
            &feat_d,
            &prices,
            h,
            args.cost_bps,
            args.min_prob_edge,
            args.ridge_lambda,
            404 + h as u64,
        );

        let wave_delta_brier = match (&eval_a, &eval_b) {
            (Some(a), Some(b)) => Some(round6(a.brier_score - b.brier_score)), // positive = wave improved Brier
            _ => None,
        };
        let wave_delta_net_bps = match (&eval_a, &eval_b) {
            (Some(a), Some(b)) => Some(round6(b.mean_net_bps - a.mean_net_bps)),
            _ => None,
        };

        horizon_results.push(json!({
            "horizon_bars": h,
            "approx_horizon_sec": round6(h as f64 * loaded.stats.median_dt_sec),
            "models": {
                "A_momentum": eval_a.as_ref().map(EvalMetrics::to_json),
                "B_wave": eval_b.as_ref().map(EvalMetrics::to_json),
                "C_microstructure": eval_c.as_ref().map(EvalMetrics::to_json),
                "D_combined": eval_d.as_ref().map(EvalMetrics::to_json),
            },
            "ablation_wave_vs_momentum": {
                "brier_improvement": wave_delta_brier,
                "net_bps_delta": wave_delta_net_bps,
                "interpretation": "positive brier_improvement and net_bps_delta indicate causal wavelet features added out-of-sample value over momentum alone"
            }
        }));
    }

    let mut warnings = loaded.warnings.clone();
    if !has_ofi {
        warnings.push(
            "C_microstructure skipped (no BBO bid/ask sizes in series); D_combined equals B_wave."
                .into(),
        );
    }

    Ok(json!({
        "tool": "backtest",
        "causal": true,
        "protocol": "chronological_walk_forward_bayesian_ridge",
        "source": loaded.source_label,
        "series": loaded.stats,
        "cost_bps": args.cost_bps,
        "min_prob_edge": args.min_prob_edge,
        "wavelet_periods_bars": ws.periods_bars,
        "warmup_bars": ws.warmup_bars,
        "microstructure_available": has_ofi,
        "horizons": horizon_results,
        "warnings": warnings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn walk_forward_backtest_runs_cleanly_on_synthetic_wave_series() {
        let mut prices = Vec::with_capacity(160);
        let mut p = 100.0;
        for i in 0..160 {
            let r = 0.004 * (2.0 * PI * (i as f64) / 10.0).sin();
            p *= r.exp();
            prices.push(p);
        }
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        writeln!(tmp, "ts,price").unwrap();
        for (i, &px) in prices.iter().enumerate() {
            writeln!(tmp, "{},{:.6}", 1_700_000_000 + i as i64 * 60, px).unwrap();
        }
        let out = run(
            BacktestArgs {
                source: DataSourceArgs {
                    instrument: None,
                    file: Some(tmp.path().to_path_buf()),
                    price_field: None,
                    since: None,
                    before: None,
                    limit: 5000,
                },
                horizons: vec![1, 3],
                periods: vec![5.0, 10.0],
                momentum_window: 3,
                cost_bps: 1.0,
                min_prob_edge: 0.01,
                ridge_lambda: 1.0,
            },
            None,
        )
        .unwrap();
        assert_eq!(out["causal"], true);
        let h1 = &out["horizons"][0];
        assert!(h1["models"]["A_momentum"]["n_oos"].as_u64().unwrap() > 40);
        assert!(h1["models"]["B_wave"]["n_oos"].as_u64().unwrap() > 40);
        // On a pure periodic wave, B_wave should have high directional accuracy (> 0.65)
        let acc_b = h1["models"]["B_wave"]["directional_accuracy"]
            .as_f64()
            .unwrap();
        assert!(acc_b > 0.65, "acc_b={acc_b}");
    }
}
