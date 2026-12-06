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
//!
//! **Shared origins** (M11-06). Models are not all scored over the same
//! years: one built on option prices starts when option history does, and
//! any model can fail to fit at an origin. A mean over a model's own
//! origins then says as much about which years it saw as about the model.
//! So the board ([`board`]) scores every model on the origins all of them
//! have, ranks on that, calls equal scores a tie, and says for each row
//! how many origins it shares with the best. Two models are compared
//! ([`compare`]) on the origins both have, by the Diebold–Mariano
//! statistic of their CRPS differences: the mean difference over its
//! standard error. Origins do not overlap, so the differences are taken as
//! independent and no autocorrelation correction is made.
//!
//! An origin where a model was asked for a forecast and could not be
//! fitted is kept apart from one it was never offered
//! ([`Attempt`], [`ModelRecord::unfitted`]): it is counted and shown.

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
        log_score: forecast.log_pdf(outcome),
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

/// The Kolmogorov–Smirnov statistic of `values` against the uniform
/// distribution on [0, 1]: the largest gap between their empirical cdf
/// and the diagonal. 0 with no values.
pub fn uniform_ks_statistic(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len() as f64;
    sorted
        .iter()
        .enumerate()
        .map(|(i, &u)| (u - i as f64 / n).max((i + 1) as f64 / n - u))
        .fold(0.0, f64::max)
}

/// The asymptotic p-value of the Kolmogorov–Smirnov test that `values`
/// are uniform on [0, 1], with Stephens' small-sample correction.
pub fn uniform_ks_p_value(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    let d = uniform_ks_statistic(values);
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
    /// Origins where a forecast was asked for and the model could not be
    /// fitted, ascending.
    pub unfitted: Vec<usize>,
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

    /// The score at `origin`, if that origin was scored.
    pub fn at(&self, origin: usize) -> Option<&Score> {
        self.scores
            .binary_search_by_key(&origin, |s| s.origin)
            .ok()
            .map(|i| &self.scores[i])
            .or_else(|| self.scores.iter().find(|s| s.origin == origin))
    }

    /// The Kolmogorov–Smirnov statistic of the PITs against uniform.
    pub fn ks_statistic(&self) -> f64 {
        uniform_ks_statistic(&self.pits())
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
/// does not make (`None`) is skipped and that origin goes unscored, and
/// uncounted: see [`score_attempts`] to tell a failed fit from an origin
/// outside the model's reach.
pub fn score_model(
    name: &str,
    prices: &[f64],
    horizon: usize,
    mut forecast_at: impl FnMut(usize) -> Option<Box<dyn TerminalDistribution>>,
) -> ModelRecord {
    score_attempts(name, prices, horizon, |t| match forecast_at(t) {
        Some(forecast) => Attempt::Forecast(forecast),
        None => Attempt::NotOffered,
    })
}

/// What a model made of one origin.
pub enum Attempt {
    /// The origin is outside what the model is scored on: before its
    /// warm-up, or before its data begin.
    NotOffered,
    /// A forecast was due and the model could not be fitted.
    Unfitted,
    Forecast(Box<dyn TerminalDistribution>),
}

/// [`score_model`], keeping count of the origins where the model could
/// not be fitted.
pub fn score_attempts(
    name: &str,
    prices: &[f64],
    horizon: usize,
    mut attempt_at: impl FnMut(usize) -> Attempt,
) -> ModelRecord {
    let (mut scores, mut unfitted) = (Vec::new(), Vec::new());
    for t in origins(prices.len(), horizon) {
        match attempt_at(t) {
            Attempt::NotOffered => {}
            Attempt::Unfitted => unfitted.push(t),
            Attempt::Forecast(forecast) => {
                scores.push(score(forecast.as_ref(), t, prices[t + horizon]));
            }
        }
    }
    ModelRecord {
        name: name.to_string(),
        scores,
        unfitted,
    }
}

// --- Shared origins -----------------------------------------------------------

/// Two records on the origins both were scored on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Comparison {
    /// Origins both have.
    pub origins: usize,
    /// Each one's mean CRPS over them; `None` with none.
    pub first_crps: Option<f64>,
    pub second_crps: Option<f64>,
    /// The Diebold–Mariano statistic of the CRPS differences, first minus
    /// second: their mean over its standard error. Positive says the
    /// second scored better. `None` with fewer than two shared origins, or
    /// where the two score the same at every one; infinite where the
    /// difference is the same at every origin and not zero.
    pub statistic: Option<f64>,
}

/// `first` against `second` on their shared origins.
pub fn compare(first: &ModelRecord, second: &ModelRecord) -> Comparison {
    let differences: Vec<(f64, f64)> = first
        .scores
        .iter()
        .filter_map(|a| second.at(a.origin).map(|b| (a.crps, b.crps)))
        .collect();
    let n = differences.len();
    let mean = |pick: fn(&(f64, f64)) -> f64| {
        (n > 0).then(|| differences.iter().map(pick).sum::<f64>() / n as f64)
    };
    let statistic = (n >= 2)
        .then(|| {
            let d = Summary::of(differences.iter().map(|(a, b)| a - b));
            let error = d.mean_error();
            if error > 0.0 {
                Some(d.mean / error)
            } else if d.mean == 0.0 {
                None
            } else {
                Some(f64::INFINITY.copysign(d.mean))
            }
        })
        .flatten();
    Comparison {
        origins: n,
        first_crps: mean(|p| p.0),
        second_crps: mean(|p| p.1),
        statistic,
    }
}

/// One record's place on the board.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Standing {
    /// Which of the records given to [`board`] this is.
    pub index: usize,
    /// 1 for the best; records that tie have the same rank.
    pub rank: usize,
    /// Whether another record has this rank.
    pub tied: bool,
    /// Mean CRPS and log score over the origins every record has.
    pub crps: Estimate,
    pub log_score: Estimate,
    /// Origins this record has in common with the best one (its own count,
    /// for the best).
    pub shared_with_best: usize,
}

/// The records ranked on the origins all of them were scored on.
#[derive(Debug, Clone, PartialEq)]
pub struct Board {
    /// Origins every record has: what the standings' scores are over.
    pub common: usize,
    /// Best CRPS first; ties in the order given.
    pub standings: Vec<Standing>,
}

/// Ranks `records` by mean CRPS on the origins they all share. Scores
/// equal to within rounding tie. With no origin common to all, each is
/// scored on its own origins instead, `common` is 0 and the ranks say
/// little: the caller should say so.
pub fn board(records: &[&ModelRecord]) -> Board {
    let common: Vec<usize> = match records.first() {
        None => Vec::new(),
        Some(first) => first
            .scores
            .iter()
            .map(|s| s.origin)
            .filter(|&t| records[1..].iter().all(|r| r.at(t).is_some()))
            .collect(),
    };
    let on_common = |record: &ModelRecord, pick: fn(&Score) -> f64| {
        if common.is_empty() {
            Estimate::mean(record.scores.iter().map(pick))
        } else {
            let values: Vec<f64> = common
                .iter()
                .filter_map(|&t| record.at(t).map(pick))
                .collect();
            Estimate::mean(values.into_iter())
        }
    };
    let mut standings: Vec<Standing> = records
        .iter()
        .enumerate()
        .map(|(index, record)| Standing {
            index,
            rank: 0,
            tied: false,
            crps: on_common(record, |s| s.crps),
            log_score: on_common(record, |s| s.log_score),
            shared_with_best: 0,
        })
        .collect();
    standings.sort_by(|a, b| a.crps.value.total_cmp(&b.crps.value));
    let same = |a: f64, b: f64| (a - b).abs() <= 1e-12 * a.abs().max(b.abs());
    for i in 0..standings.len() {
        standings[i].rank = if i > 0 && same(standings[i].crps.value, standings[i - 1].crps.value) {
            standings[i - 1].rank
        } else {
            i + 1
        };
    }
    let ranks: Vec<usize> = standings.iter().map(|s| s.rank).collect();
    let best = standings.first().map(|s| s.index);
    for standing in &mut standings {
        standing.tied = ranks.iter().filter(|&&r| r == standing.rank).count() > 1;
        if let Some(best) = best {
            standing.shared_with_best = records[standing.index]
                .scores
                .iter()
                .filter(|s| records[best].at(s.origin).is_some())
                .count();
        }
    }
    Board {
        common: common.len(),
        standings,
    }
}
