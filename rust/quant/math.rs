//! Pure-Rust statistical and numerical primitives with zero external math crates.
//!
//! Includes:
//! - Log-gamma (Lanczos), regularized incomplete Beta $I_x(a, b)$ (Lentz CF),
//!   and numerical inverse Beta CDF for Bayesian credible intervals
//! - Normal CDF / two-sided p-value
//! - Summary statistics, Spearman rank correlation (IC), autocorrelation
//! - Rescaled-range (R/S) Hurst exponent and Lo-MacKinlay Variance Ratio
//! - Deterministic circular block bootstrap for overlapping-horizon CIs
//! - Small dense linear solver (Gaussian elimination with partial pivoting)
//!   for online Bayesian ridge regression

use std::f64::consts::{PI, SQRT_2};

pub(crate) fn round6(x: f64) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    (x * 1_000_000.0).round() / 1_000_000.0
}

pub(crate) fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.iter().sum::<f64>() / xs.len() as f64
}

pub(crate) fn std_sample(xs: &[f64]) -> f64 {
    if xs.len() < 2 {
        return 0.0;
    }
    let m = mean(xs);
    let var = xs.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (xs.len() - 1) as f64;
    var.max(0.0).sqrt()
}

pub(crate) fn quantile_sorted(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let q = q.clamp(0.0, 1.0);
    let pos = q * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let frac = pos - lo as f64;
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

pub(crate) fn median(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    let mut s: Vec<f64> = xs.iter().copied().filter(|x| x.is_finite()).collect();
    if s.is_empty() {
        return 0.0;
    }
    s.sort_by(|a, b| a.total_cmp(b));
    quantile_sorted(&s, 0.5)
}

/// Abramowitz & Stegun 7.1.26 error function approximation (max error < 1.5e-7).
pub(crate) fn erf(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let poly = t
        * (0.254829592
            + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    sign * (1.0 - poly * (-x * x).exp())
}

pub(crate) fn normal_cdf(x: f64) -> f64 {
    0.5 * (1.0 + erf(x / SQRT_2))
}

pub(crate) fn two_sided_normal_p(z: f64) -> f64 {
    (2.0 * (1.0 - normal_cdf(z.abs()))).clamp(0.0, 1.0)
}

/// Lanczos approximation of ln(Gamma(z)) for z > 0.
pub(crate) fn ln_gamma(z: f64) -> f64 {
    const COEFFS: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if z < 0.5 {
        return PI.ln() - (PI * z).sin().abs().ln() - ln_gamma(1.0 - z);
    }
    let z = z - 1.0;
    let mut x = COEFFS[0];
    for (i, &c) in COEFFS.iter().enumerate().skip(1) {
        x += c / (z + i as f64);
    }
    let t = z + 7.5;
    0.5 * (2.0 * PI).ln() + (z + 0.5) * t.ln() - t + x.ln()
}

/// Continued fraction for regularized incomplete beta I_x(a, b) (Numerical Recipes / Lentz).
fn beta_cf(a: f64, b: f64, x: f64) -> f64 {
    const MAX_ITER: usize = 20_000;
    const EPS: f64 = 3.0e-12;
    const FPMIN: f64 = 1.0e-30;

    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < FPMIN {
        d = FPMIN;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..=MAX_ITER {
        let m_f = m as f64;
        let m2 = 2.0 * m_f;
        let aa = m_f * (b - m_f) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        h *= d * c;

        let aa = -(a + m_f) * (qab + m_f) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < EPS {
            return h;
        }
    }
    // Never silently use an unconverged continued fraction.
    f64::NAN
}

/// Regularized incomplete beta function I_x(a, b) = CDF of Beta(a, b) at x in [0, 1].
pub(crate) fn beta_cdf(x: f64, a: f64, b: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    if a == b && x == 0.5 {
        return 0.5;
    }
    let ln_bt = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (-x).ln_1p();
    let bt = ln_bt.exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        (bt * beta_cf(a, b, x) / a).clamp(0.0, 1.0)
    } else {
        (1.0 - bt * beta_cf(b, a, 1.0 - x) / b).clamp(0.0, 1.0)
    }
}

/// Inverse CDF (quantile) of Beta(a, b) via monotone bisection to 1e-10 accuracy.
pub(crate) fn beta_quantile(p: f64, a: f64, b: f64) -> f64 {
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        let cdf = beta_cdf(mid, a, b);
        if !cdf.is_finite() {
            return f64::NAN;
        }
        if cdf < p {
            lo = mid;
        } else {
            hi = mid;
        }
        if (hi - lo) < 1e-11 {
            break;
        }
    }
    0.5 * (lo + hi)
}

/// Pearson correlation between two equal-length slices.
pub(crate) fn pearson(x: &[f64], y: &[f64]) -> Option<f64> {
    if x.len() != y.len() || x.len() < 3 {
        return None;
    }
    let mx = mean(x);
    let my = mean(y);
    let mut num = 0.0;
    let mut dx2 = 0.0;
    let mut dy2 = 0.0;
    for (&a, &b) in x.iter().zip(y.iter()) {
        let da = a - mx;
        let db = b - my;
        num += da * db;
        dx2 += da * da;
        dy2 += db * db;
    }
    let denom = (dx2 * dy2).sqrt();
    if denom <= 1e-15 {
        None
    } else {
        Some((num / denom).clamp(-1.0, 1.0))
    }
}

fn ranks(xs: &[f64]) -> Vec<f64> {
    let mut idx: Vec<(usize, f64)> = xs.iter().copied().enumerate().collect();
    idx.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out = vec![0.0; xs.len()];
    let mut i = 0;
    while i < idx.len() {
        let mut j = i + 1;
        while j < idx.len() && (idx[j].1 - idx[i].1).abs() <= 1e-15 {
            j += 1;
        }
        let avg_rank = 0.5 * ((i + 1) + j) as f64;
        for k in i..j {
            out[idx[k].0] = avg_rank;
        }
        i = j;
    }
    out
}

/// Spearman rank correlation (Information Coefficient).
pub(crate) fn spearman(x: &[f64], y: &[f64]) -> Option<f64> {
    if x.len() != y.len() || x.len() < 3 {
        return None;
    }
    let rx = ranks(x);
    let ry = ranks(y);
    pearson(&rx, &ry)
}

/// Sample autocorrelation at lag k >= 1.
pub(crate) fn autocorr(xs: &[f64], lag: usize) -> Option<f64> {
    if lag == 0 || xs.len() <= lag + 2 {
        return None;
    }
    let m = mean(xs);
    let denom: f64 = xs.iter().map(|x| (x - m).powi(2)).sum();
    if denom <= 1e-15 {
        return None;
    }
    let num: f64 = xs[lag..]
        .iter()
        .zip(xs[..xs.len() - lag].iter())
        .map(|(a, b)| (a - m) * (b - m))
        .sum();
    Some((num / denom).clamp(-1.0, 1.0))
}

/// Lo-MacKinlay Variance Ratio VR(q) = Var(q-period return) / (q * Var(1-period return)).
/// VR > 1 suggests positive serial correlation / trending; VR < 1 suggests mean reversion.
pub(crate) fn variance_ratio(returns: &[f64], q: usize) -> Option<(f64, f64, Option<f64>)> {
    if q < 2 || returns.len() < q * 4 {
        return None;
    }
    let n = returns.len();
    let mu = mean(returns);
    let var1 = returns.iter().map(|r| (r - mu).powi(2)).sum::<f64>() / (n - 1) as f64;
    if var1 <= 1e-18 {
        return None;
    }
    let mut q_rets = Vec::with_capacity(n - q + 1);
    let mut acc: f64 = returns[..q].iter().sum();
    q_rets.push(acc);
    for i in q..n {
        acc += returns[i] - returns[i - q];
        q_rets.push(acc);
    }
    let q_mu = q as f64 * mu;
    let m_denom = (q as f64) * (n - q + 1) as f64 * (1.0 - (q as f64) / (n as f64));
    if m_denom <= 0.0 {
        return None;
    }
    let var_q = q_rets.iter().map(|r| (r - q_mu).powi(2)).sum::<f64>() / m_denom;
    let vr = var_q / var1;
    // Homoskedastic asymptotic variance of VR(q): 2*(2q-1)*(q-1) / (3*q*n)
    let asym_var = (2.0 * (2 * q - 1) as f64 * (q - 1) as f64) / (3.0 * (q * n) as f64);
    let z = if asym_var > 0.0 {
        (vr - 1.0) / asym_var.sqrt()
    } else {
        0.0
    };
    // Lo-MacKinlay heteroskedasticity-consistent variance of the ratio.
    let sq: Vec<_> = returns.iter().map(|x| (x - mu).powi(2)).collect();
    let scale = sq.iter().sum::<f64>().powi(2);
    let robust = (1..q)
        .map(|lag| {
            let weight = 2.0 * (1.0 - lag as f64 / q as f64);
            weight.powi(2) * sq[lag..].iter().zip(&sq).map(|(a, b)| a * b).sum::<f64>() / scale
        })
        .sum::<f64>();
    Some((vr, z, (robust > 0.).then(|| (vr - 1.) / robust.sqrt())))
}

/// Rescaled-range (R/S) Hurst exponent estimate over multiple sub-window sizes.
/// H > 0.5 indicates persistence/trending; H ~ 0.5 random walk; H < 0.5 mean reversion.
pub(crate) fn hurst_rs(returns: &[f64]) -> Option<f64> {
    let n = returns.len();
    if n < 24 {
        return None;
    }
    let mut log_sizes = Vec::new();
    let mut log_rs = Vec::new();
    let mut size = 8usize;
    while size <= n / 2 {
        let blocks = n / size;
        if blocks >= 2 {
            let mut rs_vals = Vec::with_capacity(blocks);
            for b in 0..blocks {
                let slice = &returns[b * size..(b + 1) * size];
                let m = mean(slice);
                let s = std_sample(slice);
                if s <= 1e-15 {
                    continue;
                }
                let mut cum = 0.0;
                let mut min_c = 0.0_f64;
                let mut max_c = 0.0_f64;
                for &x in slice {
                    cum += x - m;
                    min_c = min_c.min(cum);
                    max_c = max_c.max(cum);
                }
                let r = max_c - min_c;
                if r > 0.0 {
                    rs_vals.push(r / s);
                }
            }
            if !rs_vals.is_empty() {
                log_sizes.push((size as f64).ln());
                log_rs.push(mean(&rs_vals).ln());
            }
        }
        size = ((size as f64) * 1.5).round() as usize;
        if size <= log_sizes.len() {
            break;
        }
    }
    if log_sizes.len() < 2 {
        return None;
    }
    let mx = mean(&log_sizes);
    let my = mean(&log_rs);
    let num: f64 = log_sizes
        .iter()
        .zip(log_rs.iter())
        .map(|(x, y)| (x - mx) * (y - my))
        .sum();
    let den: f64 = log_sizes.iter().map(|x| (x - mx).powi(2)).sum();
    if den <= 1e-15 {
        None
    } else {
        Some((num / den).clamp(0.0, 1.0))
    }
}

/// Deterministic xorshift64* PRNG for reproducible block bootstrap.
struct Rng64(u64);
impl Rng64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        })
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound.max(1)
    }
}

/// Circular block bootstrap 95% confidence interval for the mean of a serially correlated series
/// (e.g., overlapping-horizon returns or hit indicators).
pub(crate) fn block_bootstrap_mean_ci(
    xs: &[f64],
    block_len: usize,
    n_boot: usize,
    seed: u64,
) -> (f64, f64) {
    let n = xs.len();
    if n == 0 {
        return (0.0, 0.0);
    }
    if n == 1 {
        return (xs[0], xs[0]);
    }
    let b = block_len.clamp(1, n);
    // Constant time per block, even for long overlapping horizons.
    let mut prefix = Vec::with_capacity(2 * n + 1);
    prefix.push(0.);
    for &value in xs.iter().chain(xs) {
        prefix.push(prefix.last().unwrap() + value);
    }
    let mut rng = Rng64::new(seed);
    let mut means = Vec::with_capacity(n_boot);
    for _ in 0..n_boot {
        let mut sum = 0.0;
        for offset in (0..n).step_by(b) {
            let start = rng.next_usize(n);
            sum += prefix[start + b.min(n - offset)] - prefix[start];
        }
        means.push(sum / n as f64);
    }
    means.sort_by(|a, b| a.total_cmp(b));
    (
        quantile_sorted(&means, 0.025),
        quantile_sorted(&means, 0.975),
    )
}

/// Solve A * x = b for small dense square matrix A (d x d) via Gaussian elimination with partial pivoting.
pub(crate) fn solve_linear(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    if n == 0 || a.len() != n || a.iter().any(|row| row.len() != n) {
        return None;
    }
    for col in 0..n {
        let mut pivot = col;
        let mut max_val = a[col][col].abs();
        for (row, r_vals) in a.iter().enumerate().skip(col + 1) {
            if r_vals[col].abs() > max_val {
                max_val = r_vals[col].abs();
                pivot = row;
            }
        }
        if max_val < 1e-12 {
            return None;
        }
        if pivot != col {
            a.swap(col, pivot);
            b.swap(col, pivot);
        }
        let diag = a[col][col];
        for row in (col + 1)..n {
            let factor = a[row][col] / diag;
            if factor == 0.0 {
                continue;
            }
            for k in col..n {
                a[row][k] -= factor * a[col][k];
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let mut sum = b[i];
        for k in (i + 1)..n {
            sum -= a[i][k] * x[k];
        }
        x[i] = sum / a[i][i];
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beta_cdf_and_quantile_match_known_values() {
        // Uniform Beta(1, 1)
        assert!((beta_cdf(0.25, 1.0, 1.0) - 0.25).abs() < 1e-9);
        assert!((beta_quantile(0.73, 1.0, 1.0) - 0.73).abs() < 1e-9);

        // Beta(69, 33): mean = 69/102 = 0.67647, 95% CI around [0.583, 0.763]
        let lo = beta_quantile(0.025, 69.0, 33.0);
        let hi = beta_quantile(0.975, 69.0, 33.0);
        assert!((lo - 0.583).abs() < 0.005, "lo={lo}");
        assert!((hi - 0.763).abs() < 0.005, "hi={hi}");
        assert!((beta_cdf(lo, 69.0, 33.0) - 0.025).abs() < 1e-7);
        assert!((beta_cdf(hi, 69.0, 33.0) - 0.975).abs() < 1e-7);
    }

    #[test]
    fn large_beta_matches_reference() {
        let a = 10_000_001.;
        assert_eq!(beta_cdf(0.5, a, a), 0.5);
        assert!((beta_cdf(0.50001, a, a) - 0.5356349640537461).abs() < 2e-7);
        assert!((beta_quantile(0.975, a, a) - 0.5002191306164044).abs() < 1e-9);
    }

    #[test]
    fn normal_cdf_and_p_values_are_accurate() {
        assert!((normal_cdf(0.0) - 0.5).abs() < 1e-7);
        assert!((normal_cdf(1.96) - 0.975).abs() < 5e-4);
        assert!((two_sided_normal_p(1.96) - 0.05).abs() < 1e-3);
    }

    #[test]
    fn hurst_distinguishes_trending_from_mean_reverting() {
        // Strong persistent series: all positive drift + smooth oscillation
        let trending: Vec<f64> = (0..256)
            .map(|i| 0.01 + 0.005 * ((i as f64) * 0.05).sin())
            .collect();
        // Alternating mean-reverting series
        let alternating: Vec<f64> = (0..256)
            .map(|i| if i % 2 == 0 { 0.01 } else { -0.01 })
            .collect();
        let h_trend = hurst_rs(&trending).unwrap();
        let h_rev = hurst_rs(&alternating).unwrap();
        assert!(h_trend > 0.6, "h_trend={h_trend}");
        assert!(h_rev < 0.35, "h_rev={h_rev}");
    }

    #[test]
    fn linear_solver_and_robust_variance_ratio_match_reference() {
        let x = solve_linear(vec![vec![4., 1.], vec![1., 3.]], vec![1., 0.]).unwrap();
        assert!((x[0] - 3. / 11.).abs() < 1e-10);
        assert!((x[1] + 1. / 11.).abs() < 1e-10);
        // Eight centered returns, sum of squares 30, adjacent squared
        // products 148 and squared two-bar returns summing to 6.
        let (vr, _, robust) = variance_ratio(&[1., -1., 2., -2., 3., -3., 1., -1.], 2).unwrap();
        assert!((vr - 0.13333333333333333).abs() < 1e-10);
        assert!((robust.unwrap() - (-2.137186834969645)).abs() < 1e-10);
    }
}
