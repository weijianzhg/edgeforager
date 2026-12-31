//! Matched expanding-window forecasts. At t only outcomes through t can
//! enter training. Elapsed-time strata are constructed after prediction.
//! Forecast scores overlap. Only the separate execution replay uses capital.
use super::{
    Bar, DataSourceArgs,
    bayes::BayesianRidge,
    load_series,
    math::{block_bootstrap_mean_ci, mean, median, round6, spearman},
    microstructure::{compute_ofi_series, depth, rolling_ofi},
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
    /// Round-trip cost in bps. Execution also crosses the spread when quoted.
    #[arg(long, default_value_t = 2.0)]
    pub(crate) cost_bps: f64,
    /// Minimum probability edge above 0.50 required to enter a directional trade (e.g. 0.02 -> p >= 0.52 or <= 0.48)
    #[arg(long, default_value_t = 0.02)]
    pub(crate) min_prob_edge: f64,
    /// Ridge prior penalty lambda for online models
    #[arg(long, default_value_t = 2.0)]
    pub(crate) ridge_lambda: f64,
}

const NAMES: [&str; 6] = [
    "A_momentum",
    "B_wave",
    "C_microstructure",
    "D_combined",
    "E_ofi",
    "F_depth",
];

struct Design {
    // A single standardized row per timestamp. Each model selects a fixed
    // subset, so scaling, missing rows and training dates are identical.
    rows: Vec<Option<Vec<f64>>>,
    columns: Vec<Vec<usize>>,
    warmup: usize,
}

fn design(bars: &[Bar], args: &BacktestArgs, step: i64, book: bool) -> Design {
    let r = log_returns(bars);
    let wave = compute_causal_wavelets(&r, &args.periods, 3.5);
    let w = args.momentum_window as usize;
    let warmup = wave.warmup_bars.max(w + 1);
    let flows = rolling_ofi(&compute_ofi_series(bars, step), w);
    let end = 3 + args.periods.len() * 2;
    let dim = end + if book { 2 } else { 0 };
    let mut columns: Vec<Vec<usize>> = vec![(0..3).collect(), (0..end).collect()];
    if book {
        columns.extend([
            vec![0, end, end + 1],
            (0..dim).collect(),
            vec![0, end],
            vec![0, end + 1],
        ]);
    }
    let mut rows = vec![None; bars.len()];
    let mut avg = vec![0.; dim];
    let mut m2 = vec![0.; dim];
    let mut count = 0.;
    for t in warmup..bars.len() {
        let v = mean(&r[t + 1 - w..=t]);
        let mut x = vec![1., v, v - mean(&r[t - w..t])];
        for (energy, real) in wave.energies.iter().zip(&wave.real_parts) {
            x.extend([energy[t].unwrap(), real[t].unwrap()]);
        }
        if book {
            let (Some(flow), Some(imb)) = (flows[t], depth(&bars[t])) else {
                continue;
            };
            x.extend([flow, imb]);
        }
        count += 1.;
        for j in 1..dim {
            let d = x[j] - avg[j];
            avg[j] += d / count;
            m2[j] += d * (x[j] - avg[j]);
            x[j] = if count > 1. && m2[j] > 0. {
                ((x[j] - avg[j]) / (m2[j] / (count - 1.)).sqrt()).clamp(-5., 5.)
            } else {
                0.
            };
        }
        rows[t] = Some(x);
    }
    Design {
        rows,
        columns,
        warmup,
    }
}

#[derive(Clone, Copy)]
struct Forecast {
    t: usize,
    prediction: f64,
    actual: f64,
    side: f64,
    loss: f64,
    hit: f64,
}

fn predict(
    design: &Design,
    cols: &[usize],
    bars: &[Bar],
    h: usize,
    args: &BacktestArgs,
) -> Result<Vec<Forecast>> {
    let mut model = BayesianRidge::new(cols.len(), args.ridge_lambda);
    let mut n = 0;
    let mut out = vec![];
    let min_train = design.columns.iter().map(Vec::len).max().unwrap() + 4;
    let select = |x: &[f64]| cols.iter().map(|&j| x[j]).collect::<Vec<_>>();
    for t in 0..bars.len() - h {
        if t >= h
            && let Some(x) = &design.rows[t - h]
        {
            model.update(&select(x), (bars[t].price / bars[t - h].price).ln());
            n += 1;
        }
        let Some(x) = &design.rows[t] else { continue };
        if n < min_train {
            continue;
        }
        let (prediction, p) = model
            .predict(&select(x))
            .ok_or_else(|| anyhow::anyhow!("Invalid predictive distribution at row {t}"))?;
        let side = if p >= 0.5 + args.min_prob_edge {
            1.
        } else if p <= 0.5 - args.min_prob_edge {
            -1.
        } else {
            0.
        };
        let actual = (bars[t + h].price / bars[t].price).ln();
        let up = f64::from(actual > 0.);
        out.push(Forecast {
            t,
            prediction,
            actual,
            side,
            loss: (p - up).powi(2),
            hit: f64::from((p >= 0.5) == (actual > 0.)),
        });
    }
    Ok(out)
}

// Intervals describe the observed forecast sequence, conditional on the
// trained models. Avoid reporting a degenerate interval for tiny samples.
fn interval(values: &[f64], block: usize) -> Option<[f64; 2]> {
    if values.len() / block < 5 {
        return None;
    }
    let (lo, hi) = block_bootstrap_mean_ci(values, block, 1000, 122);
    Some([round6(lo), round6(hi)])
}

struct Scores {
    loss: Vec<f64>,
    net: Vec<f64>,
    summary: V,
}

fn score(rows: &[Forecast], idx: &[usize], cost: f64, block: usize) -> Scores {
    let values = |f: fn(&Forecast) -> f64| idx.iter().map(|&i| f(&rows[i])).collect::<Vec<_>>();
    let actual = values(|x| x.actual);
    let pred = values(|x| x.prediction);
    let hits = values(|x| x.hit);
    let loss = values(|x| x.loss);
    let gross = values(|x| x.side * x.actual.exp_m1() * 1e4);
    let sides = values(|x| x.side);
    let net: Vec<_> = gross
        .iter()
        .zip(&sides)
        .map(|(g, s)| g - s.abs() * cost)
        .collect();
    let summary = json!({
        "n_oos":idx.len(),"n_trades":sides.iter().filter(|&&s|s!=0.).count(),
        "directional_accuracy":round6(mean(&hits)),"accuracy_ci_95":interval(&hits,block),
        "ic_spearman":spearman(&pred,&actual).map(round6),"brier_score":round6(mean(&loss)),
        "gross_mean_bps":round6(mean(&gross)),"net_mean_bps":round6(mean(&net)),
        "net_bps_ci_95":interval(&net,block)
    });
    Scores { loss, net, summary }
}

fn paired(base: &Scores, other: &Scores, block: usize) -> V {
    let diff = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x - y).collect::<Vec<_>>();
    let net = diff(&other.net, &base.net);
    let brier = diff(&base.loss, &other.loss);
    json!({"net_bps_delta":round6(mean(&net)),"net_bps_delta_ci_95":interval(&net,block),
           "brier_improvement":round6(mean(&brier)),"brier_improvement_ci_95":interval(&brier,block)})
}

fn cohort(outputs: &[Vec<Forecast>], idx: &[usize], elapsed: &[f64], cost: f64, h: usize) -> V {
    if idx.is_empty() {
        return V::Null;
    }
    let block = h.max((idx.len() as f64).cbrt().ceil() as usize);
    let scores: Vec<_> = outputs
        .iter()
        .map(|rows| score(rows, idx, cost, block))
        .collect();
    let models: serde_json::Map<_, _> = NAMES
        .iter()
        .zip(&scores)
        .map(|(&key, s)| (key.into(), s.summary.clone()))
        .collect();
    let mut report = json!({
        "n_oos":idx.len(),"bootstrap_block_bars":block,
        "median_elapsed_sec":median(&idx.iter().map(|&i|elapsed[i]).collect::<Vec<_>>()),
        "models":models,
        "ablation_wave_vs_momentum":paired(&scores[0],&scores[1],block)
    });
    if scores.len() == 6 {
        report["joint_vs_depth"] = paired(&scores[5], &scores[2], block);
        report["joint_vs_ofi"] = paired(&scores[4], &scores[2], block);
        report["combined_vs_joint"] = paired(&scores[2], &scores[3], block);
    }
    report
}

/// One unit of equity per entry, no stacking, mark open positions at
/// liquidation prices. No future session filter or maker fill assumption.
fn simulate(rows: &[Forecast], bars: &[Bar], h: usize, cost: f64, quotes: bool) -> V {
    let mut free = 0;
    let (mut equity, mut peak, mut drawdown) = (1_f64, 1_f64, 0_f64);
    let mut trades = 0;
    let px = |b: &Bar, buy: bool| -> Option<f64> {
        if !quotes {
            return Some(b.price);
        }
        let (bid, ask) = (b.bid?, b.ask?);
        (bid > 0. && ask >= bid).then_some(if buy { ask } else { bid })
    };
    for row in rows {
        let start = row.t + 1;
        if row.side == 0. || start < free || start + h >= bars.len() {
            continue;
        }
        let Some(entry) = px(&bars[start], row.side > 0.) else {
            continue;
        };
        let initial = equity;
        trades += 1;
        for b in &bars[start..=start + h] {
            let Some(mark) = px(b, row.side < 0.) else {
                return json!({"available":false,"reason":"Missing liquidation quote during a position"});
            };
            equity = initial * (1. + row.side * (mark / entry - 1.) - cost / 1e4);
            peak = peak.max(equity);
            drawdown = drawdown.max(1. - equity / peak);
            if equity <= 0. {
                return json!({"available":false,"reason":"Capital exhausted"});
            }
        }
        free = start + h;
    }
    json!({"available":true,"trades":trades,"total_return_bps":round6((equity-1.)*1e4),
           "max_drawdown_bps":round6(drawdown*1e4),"pricing":if quotes{"cross_bid_ask"}else{"bar_price_proxy"}})
}

pub(crate) fn run(args: BacktestArgs, db_path: Option<&std::path::Path>) -> Result<V> {
    ensure!(
        args.cost_bps.is_finite()
            && args.cost_bps >= 0.
            && (0.0..0.5).contains(&args.min_prob_edge)
            && args.ridge_lambda.is_finite()
            && args.ridge_lambda >= 1e-6,
        "Invalid cost, probability edge or ridge penalty"
    );
    ensure!(
        !args.periods.is_empty()
            && args.periods.len() <= 16
            && args
                .periods
                .iter()
                .enumerate()
                .all(|(i, p)| p.is_finite() && *p >= 2. && !args.periods[..i].contains(p)),
        "Use 1-16 distinct finite periods >= 2 bars"
    );
    let loaded = load_series(&args.source, db_path)?;
    let bars = &loaded.bars;
    ensure!(bars.len() >= 30, "Need at least 30 observations");
    ensure!(
        !args.horizons.is_empty() && args.horizons.iter().all(|&h| h > 0 && h < bars.len() / 2),
        "Horizons must be positive and below half the sample length"
    );
    let step = loaded.stats.step_sec;
    let book = loaded.stats.has_bbo_sizes;
    let data = design(bars, &args, step, book);
    let mut horizons = vec![];
    let mut warnings = loaded.warnings;
    if !book {
        warnings.push("No book sizes. Reporting only momentum and momentum plus wave.".into());
    }
    let mut breaks = vec![0; bars.len()];
    for i in 1..bars.len() {
        breaks[i] = breaks[i - 1] + usize::from(bars[i].ts - bars[i - 1].ts != step);
    }
    for &h in &args.horizons {
        let outputs = data
            .columns
            .iter()
            .map(|cols| predict(&data, cols, bars, h, &args))
            .collect::<Result<Vec<_>>>()?;
        let rows = &outputs[0];
        if rows.len() < 10 {
            warnings.push(format!(
                "h={h}: fewer than ten matched forecasts after warm-up and missing data"
            ));
            horizons.push(json!({"horizon_bars":h,"n_oos":rows.len(),"models":null}));
            continue;
        }
        let ids: Vec<_> = (0..rows.len()).collect();
        let (regular, gaps): (Vec<_>, Vec<_>) = ids.iter().copied().partition(|&i| {
            let t = rows[i].t;
            breaks[t] == breaks[t + h]
        });
        let elapsed: Vec<_> = rows
            .iter()
            .map(|x| bars[x.t + h].ts as f64 - bars[x.t].ts as f64)
            .collect();
        let report = |indices: &[usize]| cohort(&outputs, indices, &elapsed, args.cost_bps, h);
        let mut result = report(&ids);
        result["horizon_bars"] = json!(h);
        result["regular"] = if gaps.is_empty() {
            result.clone()
        } else {
            report(&regular)
        };
        result["gaps"] = report(&gaps);
        result["execution"] = V::Object(
            NAMES
                .iter()
                .zip(&outputs)
                .map(|(&key, x)| {
                    (
                        key.into(),
                        simulate(x, bars, h, args.cost_bps, loaded.stats.has_bbo_prices),
                    )
                })
                .collect(),
        );
        horizons.push(result);
    }
    Ok(json!({
        "tool":"backtest",
        "protocol":"matched_expanding_student_t_ridge",
        "source":loaded.source_label,
        "series":loaded.stats,
        "cost_bps":args.cost_bps,
        "min_prob_edge":args.min_prob_edge,
        "ridge_lambda":args.ridge_lambda,
        "momentum_window":args.momentum_window,
        "wavelet_periods_bars":args.periods,
        "warmup_bars":data.warmup,
        "microstructure_available":book,
        "horizons":horizons,
        "warnings":warnings,
        "score_basis":"Overlapping simple returns per forecast including abstentions. Up versus non-up. Regular and gap rows split retrospectively, training includes both.",
        "execution_basis":"Enter one observation later, hold h bars. One 1x position, spread plus cost on quotes, bar-price proxy otherwise. Includes gaps. No partial fills or impact.",
        "uncertainty":"Pointwise circular block bootstrap, 1000 draws, null below five blocks. No adjustment for multiple comparisons."
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn replay_delays_entries_marks_drawdown_and_never_stacks() {
        let rows: Vec<_> = (0..4)
            .map(|t| Forecast {
                t,
                side: 1.,
                prediction: 0.,
                actual: 0.,
                loss: 0.,
                hit: 0.,
            })
            .collect();
        let bars: Vec<_> = [20., 100., 80., 110., 100., 121.]
            .iter()
            .enumerate()
            .map(|(i, &price)| Bar {
                ts: i as i64,
                price,
                bid: Some(price - 1.),
                ask: Some(price + 1.),
                bid_size: None,
                ask_size: None,
                volume: None,
            })
            .collect();
        let result = simulate(&rows, &bars, 2, 0., false);
        assert_eq!(result["trades"], 2);
        assert_eq!(result["total_return_bps"], 2100.);
        assert_eq!(result["max_drawdown_bps"], 2000.);
        let crossed = simulate(&rows, &bars, 2, 1., true);
        assert_eq!(
            crossed["total_return_bps"],
            round6(((109. / 101. - 0.0001) * (120. / 111. - 0.0001) - 1.) * 10000.)
        );
    }

    #[test]
    fn paired_interval_resamples_differences() {
        let a = Scores {
            net: (0..60).map(|x| x as f64).collect(),
            loss: vec![0.25; 60],
            summary: V::Null,
        };
        let b = Scores {
            net: a.net.iter().map(|v| v + 2.).collect(),
            loss: vec![0.20; 60],
            summary: V::Null,
        };
        let report = paired(&a, &b, 5);
        assert_eq!(report["net_bps_delta_ci_95"], json!([2., 2.]));
        assert_eq!(report["brier_improvement_ci_95"], json!([0.05, 0.05]));
        assert!(interval(&a.net, 20).is_none());
    }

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
                    step_sec: None,
                    backfill_interval: None,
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
        assert_eq!(out["protocol"], "matched_expanding_student_t_ridge");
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
