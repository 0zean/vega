//! The scoreboard: every model's past forecasts scored on what happened
//! (docs/DESIGN.md section 7, "So Vega keeps score").
//!
//! **Scores**, per forecast and realised price y:
//!
//! - CRPS, ∫ (F(x) − 1{x ≥ y})² dx, in price units; lower is better. It
//!   rewards a forecast for being both sharp and right. See
//!   [`TerminalDistribution::crps`].
//! - Log score, ln f(y); higher is better. Harsh on a forecast that gave
//!   the outcome almost no density.
//! - PIT, F(y). A calibrated model's PIT values are uniform: a hump says
//!   it was too wide, a U too narrow, a slope that it leaned one way.
//!
//! **Origins** are non-overlapping: a forecast every `horizon` days, so no
//! two scored periods share a day and the scores are close to independent.
//! A forecast at origin t is made from data up to t alone and scored on
//! the price at t + horizon.

use crate::distribution::TerminalDistribution;
use crate::path_stats::Estimate;
use vega_quant::paths::Summary;

/// One forecast's scores.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    /// The origin, as an index into the price series.
    pub origin: usize,
    pub outcome: f64,
    pub crps: f64,
    pub log_score: f64,
    pub pit: f64,
}

/// Scores `forecast` on `outcome`.
pub fn score(forecast: &dyn TerminalDistribution, origin: usize, outcome: f64) -> Score {
    Score {
        origin,
        outcome,
        crps: forecast.crps(outcome),
        log_score: forecast.pdf(outcome).ln(),
        pit: forecast.cdf(outcome),
    }
}

/// CRPS estimated from two independent samples of the forecast, in its
/// energy form E|X − y| − ½E|X − X′|, pairing `a[i]` with `b[i]`.
pub fn crps_from_draws(a: &[f64], b: &[f64], outcome: f64) -> Estimate {
    let terms: Vec<f64> = a
        .iter()
        .zip(b)
        .map(|(x, x2)| (x - outcome).abs() - 0.5 * (x - x2).abs())
        .collect();
    let summary = Summary::of(terms.iter().copied());
    Estimate {
        value: summary.mean,
        error: summary.mean_error(),
    }
}

/// CRPS of the empirical distribution of `sorted` (ascending) at `y`,
/// exactly: (1/n)Σ|xᵢ − y| − (1/n²)Σₖ x₍ₖ₎(2k − n − 1).
pub fn crps_empirical(sorted: &[f64], y: f64) -> f64 {
    let n = sorted.len() as f64;
    let spread: f64 = sorted.iter().map(|x| (x - y).abs()).sum::<f64>() / n;
    let gini: f64 = sorted
        .iter()
        .enumerate()
        .map(|(k, x)| x * (2.0 * (k as f64 + 1.0) - n - 1.0))
        .sum::<f64>()
        / (n * n);
    spread - gini
}

/// CRPS by quadrature of the cdf: Simpson's rule on each side of `y`, from
/// the 1e-10 quantile to the 1 − 1e-10 one, with (1 − F)² written through
/// the survival function so an upper tail keeps its precision. What lies
/// beyond adds at most 1e-10 of the distance to the mean.
pub fn crps_by_quadrature(forecast: &(impl TerminalDistribution + ?Sized), y: f64) -> f64 {
    const TAIL: f64 = 1e-10;
    const STEPS: usize = 4_000;
    let lo = forecast.quantile(TAIL).min(y);
    let hi = forecast.quantile(1.0 - TAIL).max(y);
    let simpson = |a: f64, b: f64, f: &dyn Fn(f64) -> f64| -> f64 {
        if b <= a {
            return 0.0;
        }
        let h = (b - a) / STEPS as f64;
        let inner: f64 = (1..STEPS)
            .map(|i| {
                let w = if i % 2 == 1 { 4.0 } else { 2.0 };
                w * f(a + i as f64 * h)
            })
            .sum();
        (f(a) + inner + f(b)) * h / 3.0
    };
    let below = simpson(lo, y, &|x| forecast.cdf(x).powi(2));
    let above = simpson(y, hi, &|x| forecast.sf(x).powi(2));
    below + above
}

/// Forecast origins for `horizon`-day forecasts over `days` days of
/// prices (indices 0 to days − 1): 0, horizon, 2·horizon, ... while the
/// outcome day is in the series.
pub fn origins(days: usize, horizon: usize) -> Vec<usize> {
    if horizon == 0 {
        return Vec::new();
    }
    (0..days)
        .step_by(horizon)
        .take_while(|t| t + horizon < days)
        .collect()
}

/// The asymptotic p-value of the Kolmogorov–Smirnov test that `values`
/// are uniform on [0, 1], with Stephens' small-sample correction.
pub fn uniform_ks_p_value(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len() as f64;
    let d = sorted
        .iter()
        .enumerate()
        .map(|(i, &u)| (u - i as f64 / n).max((i + 1) as f64 / n - u))
        .fold(0.0, f64::max);
    let root = n.sqrt();
    let lambda = (root + 0.12 + 0.11 / root) * d;
    // Q(λ) = 2 Σ (−1)^(k−1) e^(−2k²λ²), summed until the terms vanish.
    let mut p = 0.0;
    for k in 1..=100 {
        let term = (-2.0 * (k * k) as f64 * lambda * lambda).exp();
        p += if k % 2 == 1 { 2.0 * term } else { -2.0 * term };
        if term < 1e-12 {
            break;
        }
    }
    p.clamp(0.0, 1.0)
}

/// One model's record over the origins it was scored on.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRecord {
    pub name: String,
    pub scores: Vec<Score>,
}

impl ModelRecord {
    /// Mean CRPS and its standard error over origins.
    pub fn crps(&self) -> Estimate {
        Estimate::mean(self.scores.iter().map(|s| s.crps))
    }

    /// Mean log score and its standard error over origins.
    pub fn log_score(&self) -> Estimate {
        Estimate::mean(self.scores.iter().map(|s| s.log_score))
    }

    pub fn pits(&self) -> Vec<f64> {
        self.scores.iter().map(|s| s.pit).collect()
    }

    /// PIT counts in `bins` equal bins of [0, 1].
    pub fn pit_histogram(&self, bins: usize) -> Vec<usize> {
        let mut counts = vec![0; bins];
        for s in &self.scores {
            let bin = ((s.pit * bins as f64) as usize).min(bins - 1);
            counts[bin] += 1;
        }
        counts
    }
}

/// Scores the forecasts `forecast_at(t)` makes at each of `origins(prices,
/// horizon)` against the price `horizon` days later. A forecast the model
/// cannot make (`None`) is skipped and that origin goes unscored.
pub fn score_model(
    name: &str,
    prices: &[f64],
    horizon: usize,
    mut forecast_at: impl FnMut(usize) -> Option<Box<dyn TerminalDistribution>>,
) -> ModelRecord {
    let scores = origins(prices.len(), horizon)
        .into_iter()
        .filter_map(|t| {
            let forecast = forecast_at(t)?;
            Some(score(forecast.as_ref(), t, prices[t + horizon]))
        })
        .collect();
    ModelRecord {
        name: name.to_string(),
        scores,
    }
}
