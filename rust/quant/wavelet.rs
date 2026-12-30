//! Strictly causal Morlet Continuous Wavelet Transform (CWT).
//!
//! Unlike centered FFT-based CWT (which leaks future prices into past bars),
//! each complex wavelet coefficient W(scale, t) is computed strictly from
//! past-and-present returns r[t - L + 1 ..= t] using a one-sided, zero-mean
//! (DC-corrected), L2-normalized Morlet kernel.

use super::{
    Bar, DataSourceArgs, load_series,
    math::{mean, round6, std_sample},
};
use anyhow::{Result, ensure};
use clap::Args;
use serde_json::{Value as V, json};
use std::{
    f64::consts::PI,
    fs::File,
    io::{BufWriter, Write},
    path::PathBuf,
};

#[derive(Args)]
pub(crate) struct WaveletArgs {
    #[command(flatten)]
    pub(crate) source: DataSourceArgs,
    /// Comma-separated scales (periods in bars, or seconds if --unit seconds)
    #[arg(long, value_delimiter = ',', default_values_t = vec![4.0, 8.0, 16.0, 32.0])]
    pub(crate) periods: Vec<f64>,
    /// Interpret --periods as "bars" or "seconds" (converted via step_sec)
    #[arg(long, default_value = "bars", value_parser = ["bars", "seconds"])]
    pub(crate) unit: String,
    /// Dimensionless Morlet frequency (omega_0); higher = sharper frequency, slower reaction
    #[arg(long, default_value_t = 4.0)]
    pub(crate) cycles: f64,
    /// Optional JSONL path (e.g. /sandbox/workspace/wavelet.jsonl) to export per-bar features
    #[arg(long)]
    pub(crate) out: Option<PathBuf>,
}

/// One-sided causal Morlet kernel for a given period (in bars).
/// tau = 0 is the current bar, tau = len-1 is the oldest bar in the causal window.
pub(crate) struct CausalMorletKernel {
    pub(crate) period_bars: f64,
    pub(crate) re: Vec<f64>,
    pub(crate) im: Vec<f64>,
}

impl CausalMorletKernel {
    pub(crate) fn new(period_bars: f64, cycles: f64) -> Self {
        let period = period_bars.max(2.0);
        let cycles = cycles.clamp(1.5, 12.0);
        // Gaussian width sigma in bars with omega * sigma = cycles
        let sigma = (cycles * period) / (2.0 * PI);
        // Causal half-window length: truncate at 2.5*sigma (capped to keep latency bounded)
        let len = ((2.5 * sigma).ceil() as usize).clamp(4, 2048);
        let omega = 2.0 * PI / period;

        let mut re = Vec::with_capacity(len);
        let mut im = Vec::with_capacity(len);
        let mut env = Vec::with_capacity(len);
        for tau in 0..len {
            let t = tau as f64;
            // Half-Gaussian causal envelope peaking near tau=0 (most recent bar)
            let g = (-0.5 * (t / sigma).powi(2)).exp();
            env.push(g);
            re.push(g * (omega * t).cos());
            im.push(-g * (omega * t).sin());
        }
        // DC-correction (admissibility): subtract weighted mean so constant drift yields 0
        let env_sum: f64 = env.iter().sum();
        if env_sum > 0.0 {
            let mean_re = re.iter().sum::<f64>() / env_sum;
            let mean_im = im.iter().sum::<f64>() / env_sum;
            for i in 0..len {
                re[i] -= mean_re * env[i];
                im[i] -= mean_im * env[i];
            }
        }
        // L2-normalize so energy is directly comparable across scales
        let norm = re
            .iter()
            .zip(im.iter())
            .map(|(r, m)| r * r + m * m)
            .sum::<f64>()
            .sqrt();
        if norm > 1e-15 {
            for i in 0..len {
                re[i] /= norm;
                im[i] /= norm;
            }
        }
        Self {
            period_bars: period,
            re,
            im,
        }
    }

    /// Evaluate causal wavelet coefficient at index `idx` of `returns` (uses only returns[..=idx]).
    /// Returns None during warm-up (idx + 1 < kernel length).
    pub(crate) fn eval(&self, returns: &[f64], idx: usize) -> Option<(f64, f64)> {
        let len = self.re.len();
        if idx + 1 < len {
            return None;
        }
        let mut r_acc = 0.0;
        let mut i_acc = 0.0;
        for tau in 0..len {
            let val = returns[idx - tau];
            r_acc += val * self.re[tau];
            i_acc += val * self.im[tau];
        }
        Some((r_acc, i_acc))
    }

    pub(crate) fn len(&self) -> usize {
        self.re.len()
    }
}

/// Per-bar causal wavelet features across multiple scales.
pub(crate) struct WaveletSeries {
    pub(crate) periods_bars: Vec<f64>,
    pub(crate) warmup_bars: usize,
    /// energies[scale_idx][bar_idx] (None during warm-up)
    pub(crate) energies: Vec<Vec<Option<f64>>>,
    /// real_parts[scale_idx][bar_idx] (signed directional wave component)
    pub(crate) real_parts: Vec<Vec<Option<f64>>>,
    /// phases[scale_idx][bar_idx] in [-pi, pi]
    pub(crate) phases: Vec<Vec<Option<f64>>>,
}

pub(crate) fn compute_causal_wavelets(
    returns: &[f64],
    periods_bars: &[f64],
    cycles: f64,
) -> WaveletSeries {
    let kernels: Vec<CausalMorletKernel> = periods_bars
        .iter()
        .map(|&p| CausalMorletKernel::new(p, cycles))
        .collect();
    let warmup_bars = kernels.iter().map(|k| k.len()).max().unwrap_or(0);
    let n = returns.len();
    let mut energies = vec![vec![None; n]; kernels.len()];
    let mut real_parts = vec![vec![None; n]; kernels.len()];
    let mut phases = vec![vec![None; n]; kernels.len()];
    for (s, k) in kernels.iter().enumerate() {
        for i in 0..n {
            // The leading zero is padding, not an observed return.
            if i >= k.len()
                && let Some((re, im)) = k.eval(returns, i)
            {
                energies[s][i] = Some(re * re + im * im);
                real_parts[s][i] = Some(re);
                phases[s][i] = Some(im.atan2(re));
            }
        }
    }
    WaveletSeries {
        periods_bars: kernels.iter().map(|k| k.period_bars).collect(),
        warmup_bars,
        energies,
        real_parts,
        phases,
    }
}

pub(crate) fn log_returns(bars: &[Bar]) -> Vec<f64> {
    if bars.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(bars.len());
    out.push(0.0);
    for w in bars.windows(2) {
        let p0 = w[0].price;
        let p1 = w[1].price;
        let r = if p0 > 0.0 && p1 > 0.0 {
            (p1 / p0).ln()
        } else {
            0.0
        };
        out.push(r);
    }
    out
}

pub(crate) fn run(args: WaveletArgs, db_path: Option<&std::path::Path>) -> Result<V> {
    ensure!(!args.periods.is_empty(), "Provide at least one period");
    ensure!(
        args.periods.len() <= 32
            && args.periods.iter().all(|p| p.is_finite() && *p > 0.)
            && (1.5..=12.).contains(&args.cycles),
        "Use up to 32 finite positive periods and cycles in [1.5, 12]"
    );
    let loaded = load_series(&args.source, db_path)?;
    ensure!(
        loaded.bars.len() >= 10,
        "Need at least 10 observations for causal wavelet analysis (got {})",
        loaded.bars.len()
    );

    let mut warnings = loaded.warnings.clone();
    let periods_bars: Vec<f64> = if args.unit == "seconds" {
        let dt = loaded.stats.step_sec as f64;
        args.periods
            .iter()
            .map(|&sec| {
                let bars = sec / dt;
                if bars < 2.0 {
                    warnings.push(format!(
                        "Requested {sec}s period is below Nyquist for step_sec={dt:.1}s; clamped to 2 bars"
                    ));
                }
                bars.max(2.0)
            })
            .collect()
    } else {
        args.periods.iter().map(|&p| p.max(2.0)).collect()
    };

    ensure!(
        !periods_bars
            .iter()
            .enumerate()
            .any(|(i, p)| periods_bars[..i].contains(p)),
        "Duplicate wavelet periods after conversion"
    );
    let returns = log_returns(&loaded.bars);
    let ws = compute_causal_wavelets(&returns, &periods_bars, args.cycles);

    if ws.warmup_bars >= loaded.bars.len() {
        warnings.push(format!(
            "Largest scale needs {} warm-up bars but only {} bars are available; reduce --periods or --cycles",
            ws.warmup_bars,
            loaded.bars.len()
        ));
    }

    // Optional JSONL export for downstream composition
    let mut exported_rows = 0usize;
    if let Some(out_path) = &args.out {
        let mut writer = BufWriter::new(File::create(out_path)?);
        for (i, bar) in loaded.bars.iter().enumerate() {
            let mut scale_e = serde_json::Map::new();
            let mut scale_re = serde_json::Map::new();
            for (s, &p) in ws.periods_bars.iter().enumerate() {
                let key = format!("p{p}");
                if let Some(e) = ws.energies[s][i] {
                    scale_e.insert(key.clone(), json!(e));
                }
                if let Some(r) = ws.real_parts[s][i] {
                    scale_re.insert(key, json!(r));
                }
            }
            let row = json!({
                "ts": bar.ts,
                "price": bar.price,
                "log_return": returns[i],
                "energy": scale_e,
                "wave_re": scale_re
            });
            serde_json::to_writer(&mut writer, &row)?;
            writeln!(writer)?;
            exported_rows += 1;
        }
        writer.flush()?;
    }

    // Compact summary per scale
    let mut scale_summaries = Vec::new();
    let last_idx = loaded.bars.len() - 1;
    let mut dominant_scale: Option<(f64, f64)> = None;
    let mut total_latest_energy = 0.0;
    for series in &ws.energies {
        if let Some(e) = series[last_idx] {
            total_latest_energy += e;
        }
    }

    for (s, &p) in ws.periods_bars.iter().enumerate() {
        let vals: Vec<f64> = ws.energies[s].iter().filter_map(|&v| v).collect();
        let valid_n = vals.len();
        let latest_e = ws.energies[s][last_idx];
        let prev_e = if last_idx > 0 {
            ws.energies[s][last_idx - 1]
        } else {
            None
        };
        let energy_delta = match (latest_e, prev_e) {
            (Some(a), Some(b)) => Some(a - b),
            _ => None,
        };
        let m = mean(&vals);
        let sd = std_sample(&vals);
        let z = latest_e.and_then(|e| if sd > 1e-15 { Some((e - m) / sd) } else { None });
        let share = latest_e.map(|e| {
            if total_latest_energy > 1e-15 {
                e / total_latest_energy
            } else {
                0.0
            }
        });
        if let Some(e) = latest_e
            && dominant_scale.is_none_or(|(_, best)| e > best)
        {
            dominant_scale = Some((p, e));
        }
        scale_summaries.push(json!({
            "period_bars": round6(p),
            "approx_period_sec": round6(p * loaded.stats.step_sec as f64),
            "valid_bars": valid_n,
            "mean_energy": m,
            "latest_energy": latest_e,
            "latest_energy_zscore": z.map(round6),
            "latest_energy_share": share.map(round6),
            "latest_energy_delta": energy_delta,
            "latest_wave_re": ws.real_parts[s][last_idx],
            "latest_phase_rad": ws.phases[s][last_idx].map(round6),
        }));
    }

    Ok(json!({
        "tool": "wavelet",
        "causal": true,
        "source": loaded.source_label,
        "series": loaded.stats,
        "cycles": args.cycles,
        "warmup_bars": ws.warmup_bars,
        "dominant_period_bars": dominant_scale.map(|(p, _)| round6(p)),
        "scales": scale_summaries,
        "exported_file": args.out.as_ref().map(|p| json!({"path": p.display().to_string(), "rows": exported_rows})),
        "warnings": warnings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn causal_wavelet_has_zero_future_leakage() {
        let mut r1: Vec<f64> = (0..80).map(|i| ((i as f64) * 0.4).sin() * 0.01).collect();
        let mut r2 = r1.clone();
        // Mutate future bars drastically after index 50
        for x in &mut r2[51..] {
            *x += 5.0;
        }
        let w1 = compute_causal_wavelets(&r1, &[6.0, 12.0], 3.0);
        let w2 = compute_causal_wavelets(&r2, &[6.0, 12.0], 3.0);
        for s in 0..2 {
            for t in 0..=50 {
                assert_eq!(w1.energies[s][t], w2.energies[s][t], "leak at s={s}, t={t}");
                assert_eq!(w1.real_parts[s][t], w2.real_parts[s][t]);
            }
        }
        // Constant drift produces ~0 wavelet energy due to DC admissibility correction
        r1.fill(0.02);
        let w_dc = compute_causal_wavelets(&r1, &[6.0], 3.0);
        let last_e = w_dc.energies[0][79].unwrap();
        assert!(last_e < 1e-24, "DC leak: {last_e}");
    }

    #[test]
    fn causal_wavelet_detects_dominant_frequency() {
        // Pure sine wave with period = 10 bars
        let returns: Vec<f64> = (0..160)
            .map(|i| (2.0 * PI * (i as f64) / 10.0).sin() * 0.01)
            .collect();
        let ws = compute_causal_wavelets(&returns, &[4.0, 10.0, 28.0], 4.0);
        let e4 = ws.energies[0][159].unwrap();
        let e10 = ws.energies[1][159].unwrap();
        let e28 = ws.energies[2][159].unwrap();
        assert!(
            e10 > e4 * 3.0 && e10 > e28 * 3.0,
            "e4={e4}, e10={e10}, e28={e28}"
        );
    }
}
