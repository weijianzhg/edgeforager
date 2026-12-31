//! Bayesian inference primitives:
//! 1. Beta-Bernoulli conjugate updater (`quant bayes`) for continuation/hit-rate
//!    probabilities with equal-tail credible intervals and P(p > threshold).
//! 2. Online Bayesian ridge regression helper (`BayesianRidge`) used by
//!    `backtest` for strictly causal continuous-feature forecasting.

use super::math::{beta_cdf, beta_quantile, round6, solve_linear};
use anyhow::{Result, ensure};
use clap::Args;
use serde_json::{Value as V, json};

#[derive(Args)]
pub(crate) struct BayesArgs {
    /// Observed successes (e.g. directional continuations)
    #[arg(long)]
    pub(crate) successes: f64,
    /// Observed failures
    #[arg(long)]
    pub(crate) failures: f64,
    /// Beta prior alpha (default 1.0 = uniform prior)
    #[arg(long, default_value_t = 1.0)]
    pub(crate) prior_alpha: f64,
    /// Beta prior beta (default 1.0 = uniform prior)
    #[arg(long, default_value_t = 1.0)]
    pub(crate) prior_beta: f64,
    /// Probability threshold p0 for computing P(p > p0 | data)
    #[arg(long, default_value_t = 0.5)]
    pub(crate) threshold: f64,
    /// Credible interval level in (0, 1) (default 0.95)
    #[arg(long, default_value_t = 0.95)]
    pub(crate) credible: f64,
}

pub(crate) fn run(args: BayesArgs) -> Result<V> {
    ensure!(
        args.successes >= 0.0 && args.failures >= 0.0,
        "successes and failures must be non-negative"
    );
    ensure!(
        args.prior_alpha > 0.0 && args.prior_beta > 0.0,
        "prior_alpha and prior_beta must be > 0"
    );
    ensure!(
        args.threshold > 0.0 && args.threshold < 1.0,
        "threshold must be strictly between 0 and 1"
    );
    ensure!(
        args.credible > 0.0 && args.credible < 1.0,
        "credible must be strictly between 0 and 1"
    );

    let a = args.prior_alpha + args.successes;
    let b = args.prior_beta + args.failures;
    ensure!(
        a.is_finite() && b.is_finite() && a + b <= 1e8,
        "Posterior requires finite counts and total shape <= 100 million"
    );
    let mean = a / (a + b);
    let var = (a * b) / ((a + b).powi(2) * (a + b + 1.0));
    let tail = 0.5 * (1.0 - args.credible);
    let lower = beta_quantile(tail, a, b);
    let upper = beta_quantile(1.0 - tail, a, b);
    let median = beta_quantile(0.5, a, b);
    let prob_above = beta_cdf(1.0 - args.threshold, b, a);
    ensure!(
        [lower, upper, median, prob_above]
            .iter()
            .all(|v| v.is_finite()),
        "Beta evaluation did not converge"
    );
    let n = args.successes + args.failures;

    Ok(json!({
        "tool": "bayes",
        "model": "beta_bernoulli",
        "prior": {"alpha": round6(args.prior_alpha), "beta": round6(args.prior_beta)},
        "observations": {"successes": round6(args.successes), "failures": round6(args.failures), "n": round6(n)},
        "posterior": {
            "alpha": round6(a),
            "beta": round6(b),
            "mean": round6(mean),
            "median": round6(median),
            "std": round6(var.sqrt()),
            "credible_level": args.credible,
            "credible_interval": [round6(lower), round6(upper)],
            "threshold": args.threshold,
            "prob_above_threshold": round6(prob_above),
        }
    }))
}

/// Strictly causal conjugate Gaussian Bayesian linear (ridge) regression:
///   w ~ N(0, (1/lambda) * sigma^2 * I)
///   y_t | x_t, w ~ N(w^T x_t, sigma^2)
/// Maintains sufficient statistics (X^T X + lambda*I) and (X^T y) incrementally
/// so predictions at time t only ever use observations resolved by t.
pub(crate) struct BayesianRidge {
    dim: usize,

    xtx: Vec<Vec<f64>>,
    xty: Vec<f64>,
    n: usize,
    sum_y2: f64,
}

impl BayesianRidge {
    pub(crate) fn new(dim: usize, lambda: f64) -> Self {
        let mut xtx = vec![vec![0.0; dim]; dim];
        for (i, row) in xtx.iter_mut().enumerate() {
            row[i] = lambda.max(1e-6);
        }
        Self {
            dim,

            xtx,
            xty: vec![0.0; dim],
            n: 0,
            sum_y2: 0.0,
        }
    }

    pub(crate) fn update(&mut self, x: &[f64], y: f64) {
        if x.len() != self.dim || !y.is_finite() || x.iter().any(|v| !v.is_finite()) {
            return;
        }
        for i in 0..self.dim {
            self.xty[i] += x[i] * y;
            for j in 0..self.dim {
                self.xtx[i][j] += x[i] * x[j];
            }
        }
        self.sum_y2 += y * y;
        self.n += 1;
    }

    /// Posterior mean weight vector w_hat = (X^T X + lambda I)^(-1) X^T y.
    pub(crate) fn weights(&self) -> Option<Vec<f64>> {
        if self.n < self.dim + 2 {
            return None;
        }
        solve_linear(self.xtx.clone(), self.xty.clone())
    }

    /// Predictive mean and probability P(y > 0 | x, D) using posterior predictive variance.
    pub(crate) fn predict(&self, x: &[f64]) -> Option<(f64, f64)> {
        if x.len() != self.dim || self.n < self.dim + 4 {
            return None;
        }
        let w = self.weights()?;
        let mu: f64 = w.iter().zip(x.iter()).map(|(a, b)| a * b).sum();
        // With w | variance ~ N(0, variance/lambda I) and the scale prior
        // p(variance) proportional to 1/variance, integrating out both gives
        // a Student t with n degrees of freedom and this squared scale.
        let penalized_sse =
            (self.sum_y2 - w.iter().zip(&self.xty).map(|(a, b)| a * b).sum::<f64>()).max(0.);
        let solved = solve_linear(self.xtx.clone(), x.to_vec())?;
        let leverage = x
            .iter()
            .zip(solved)
            .map(|(a, b)| a * b)
            .sum::<f64>()
            .max(0.);
        let df = self.n as f64;
        let scale2 = penalized_sse * (1. + leverage) / df;
        if scale2 == 0. {
            return Some((mu, 0.5));
        }
        let z = mu / scale2.sqrt();
        let tail = 0.5 * beta_cdf(df / (df + z * z), df / 2., 0.5);
        let prob_up = if z < 0. { tail } else { 1. - tail };
        prob_up.is_finite().then_some((mu, prob_up))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beta_bernoulli_matches_reference() {
        let out = run(BayesArgs {
            successes: 68.0,
            failures: 32.0,
            prior_alpha: 1.0,
            prior_beta: 1.0,
            threshold: 0.5,
            credible: 0.95,
        })
        .unwrap();
        let mean = out["posterior"]["mean"].as_f64().unwrap();
        assert!((mean - 69.0 / 102.0).abs() < 1e-5);
        let ci = out["posterior"]["credible_interval"].as_array().unwrap();
        let lo = ci[0].as_f64().unwrap();
        let hi = ci[1].as_f64().unwrap();
        assert!(lo > 0.57 && lo < 0.59, "lo={lo}");
        assert!(hi > 0.75 && hi < 0.77, "hi={hi}");
        assert!(out["posterior"]["prob_above_threshold"].as_f64().unwrap() > 0.999);
    }

    #[test]
    fn bayesian_ridge_learns_positive_signal() {
        let mut model = BayesianRidge::new(2, 1.0);
        for i in 0..60 {
            let x = if i % 2 == 0 { 1.0 } else { -1.0 };
            let y = 0.02 * x + 0.001 * ((i % 3) as f64 - 1.0);
            model.update(&[1.0, x], y);
        }
        let (mu_pos, p_pos) = model.predict(&[1.0, 1.0]).unwrap();
        let (mu_neg, p_neg) = model.predict(&[1.0, -1.0]).unwrap();
        assert!(mu_pos > 0.01 && p_pos > 0.9, "mu={mu_pos}, p={p_pos}");
        assert!(mu_neg < -0.01 && p_neg < 0.1, "mu={mu_neg}, p={p_neg}");
    }
}
