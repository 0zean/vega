//! The heterogeneous autoregressive model of realised variance (Corsi,
//! 2009): tomorrow's variance from today's, the past week's and the past
//! month's.
//!
//! RV(t+1) = β₀ + β_d·RV(t) + β_w·RV_w(t) + β_m·RV_m(t) + ε,
//!
//! with RV_w the mean of the last [`WEEK`] days and RV_m of the last
//! [`MONTH`], each ending on day t. Coefficients are ordinary least squares
//! over every day with a full month behind it, solved by Householder QR on
//! columns scaled to unit size, so a series of variances near 1e-4 is as
//! well conditioned as one near 1.
//!
//! A forecast h days ahead sums the daily forecasts, each fed back in as
//! the next day's variance. A daily forecast below zero is taken as zero.
//! [`forecast_at`] fits on and forecasts from days up to t only, so
//! nothing after t can reach it.
//!
//! **The guarded fit** ([`Har::fit_guarded`], M11-04) is the one a
//! simulation can run on. Plain least squares on a few thousand squared
//! returns is at the mercy of its largest: one day of 40% can leave a
//! negative coefficient, forecasts of zero or less, or coefficients that
//! sum past one, so that a shock never dies away. The guarded fit is least
//! squares with no slope below zero; its slopes are then scaled down, if
//! they sum to more than [`MAX_PERSISTENCE`], to sum to exactly that; and
//! where they were scaled, or the intercept is not positive, the intercept
//! is set so that the model's long-run variance is the sample's mean. Every
//! forecast it makes from variances that are not negative is then positive.
//! It is then refitted three times in the same way, each day weighted by
//! one over the variance the fit before gave it: squared returns are so
//! fat-tailed that unweighted least squares answers to its few wildest
//! days, and on eighty years of a HAR process's own data it misses the
//! process's coefficients by a wide margin where the weighted fit finds
//! them (`m11_04_the_guarded_fit_recovers_the_process_…`).

/// Days in the weekly average.
pub const WEEK: usize = 5;
/// Days in the monthly average.
pub const MONTH: usize = 22;
/// Regression rows a fit needs, above the four coefficients.
const MIN_ROWS: usize = 8;

/// HAR coefficients.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Har {
    pub intercept: f64,
    pub daily: f64,
    pub weekly: f64,
    pub monthly: f64,
}

/// Why no model or forecast was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HarError {
    #[error("a HAR fit needs at least {need} days of variance, not {got}")]
    TooShort { need: usize, got: usize },
    #[error("variances must be finite and not negative")]
    BadVariance,
    #[error("the regressors are collinear, so the coefficients are not unique")]
    Singular,
}

/// Days a fit needs: a month of history and [`MIN_ROWS`] targets after it.
pub const MIN_DAYS: usize = MONTH + MIN_ROWS;

/// The most a guarded fit's slopes may sum to: a shock's effect on the
/// variance then halves in about 34 days at the slowest.
pub const MAX_PERSISTENCE: f64 = 0.98;

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

/// The regressors for the day that ends `history`.
fn regressors(history: &[f64]) -> [f64; 4] {
    let n = history.len();
    [
        1.0,
        history[n - 1],
        mean(&history[n - WEEK..]),
        mean(&history[n - MONTH..]),
    ]
}

impl Har {
    /// OLS over every day of `rv` with a month behind it and a day after.
    pub fn fit(rv: &[f64]) -> Result<Self, HarError> {
        if rv.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err(HarError::BadVariance);
        }
        if rv.len() < MIN_DAYS {
            return Err(HarError::TooShort {
                need: MIN_DAYS,
                got: rv.len(),
            });
        }
        let (rows, targets): (Vec<[f64; 4]>, Vec<f64>) = (MONTH - 1..rv.len() - 1)
            .map(|t| (regressors(&rv[..=t]), rv[t + 1]))
            .unzip();
        let [intercept, daily, weekly, monthly] =
            least_squares(&rows, &targets).ok_or(HarError::Singular)?;
        Ok(Self {
            intercept,
            daily,
            weekly,
            monthly,
        })
    }

    /// The slopes' sum: the share of a shock to the variance that carries
    /// to the long run. Below one, the variance reverts to
    /// [`Har::long_run`].
    pub fn persistence(&self) -> f64 {
        self.daily + self.weekly + self.monthly
    }

    /// The variance the forecasts settle at, when the persistence is below
    /// one.
    pub fn long_run(&self) -> f64 {
        self.intercept / (1.0 - self.persistence())
    }

    /// Least squares as [`Har::fit`], held to slopes that are not negative
    /// and sum to at most [`MAX_PERSISTENCE`], with a positive intercept,
    /// then reweighted by its own fitted variances: see the module's notes.
    pub fn fit_guarded(rv: &[f64]) -> Result<Self, HarError> {
        // Refuses what the plain fit refuses, for the same reasons.
        if rv.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err(HarError::BadVariance);
        }
        if rv.len() < MIN_DAYS {
            return Err(HarError::TooShort {
                need: MIN_DAYS,
                got: rv.len(),
            });
        }
        let (rows, targets): (Vec<[f64; 4]>, Vec<f64>) = (MONTH - 1..rv.len() - 1)
            .map(|t| (regressors(&rv[..=t]), rv[t + 1]))
            .unzip();
        let level = mean(rv);
        let mut model = guarded_on(&rows, &targets, level)?;
        // Refit with each day weighted by one over the variance the last
        // fit gave it, so a quiet day counts for as much as a wild one.
        for _ in 0..REWEIGHTS {
            let weights: Vec<f64> = rows
                .iter()
                .map(|row| {
                    let fitted = model.intercept
                        + model.daily * row[1]
                        + model.weekly * row[2]
                        + model.monthly * row[3];
                    1.0 / fitted
                })
                .collect();
            let weighted: Vec<[f64; 4]> = rows
                .iter()
                .zip(&weights)
                .map(|(row, w)| row.map(|x| x * w))
                .collect();
            let scaled: Vec<f64> = targets.iter().zip(&weights).map(|(y, w)| y * w).collect();
            model = guarded_on(&weighted, &scaled, level)?;
        }
        Ok(model)
    }

    /// The variance forecast for the day after `history` ends. `history`
    /// needs at least a month.
    pub fn next(&self, history: &[f64]) -> f64 {
        let [_, d, w, m] = regressors(history);
        (self.intercept + self.daily * d + self.weekly * w + self.monthly * m).max(0.0)
    }

    /// The forecasts for each of the `horizon` days after `history` ends,
    /// each fed back in as that day's variance.
    pub fn daily_forecasts(&self, history: &[f64], horizon: usize) -> Vec<f64> {
        let mut extended: Vec<f64> = history[history.len() - MONTH..].to_vec();
        let mut out = Vec::with_capacity(horizon);
        for _ in 0..horizon {
            let next = self.next(&extended);
            out.push(next);
            extended.remove(0);
            extended.push(next);
        }
        out
    }

    /// The variance over the `horizon` days after `history` ends: the sum
    /// of the daily forecasts.
    pub fn forecast(&self, history: &[f64], horizon: usize) -> f64 {
        self.daily_forecasts(history, horizon).iter().sum()
    }
}

/// The `horizon`-day variance forecast made at the end of day `t`, from a
/// model fitted on days up to `t` alone.
pub fn forecast_at(rv: &[f64], t: usize, horizon: usize) -> Result<f64, HarError> {
    let known = &rv[..=t.min(rv.len() - 1)];
    Ok(Har::fit(known)?.forecast(known, horizon))
}

/// Refits of a guarded fit, each weighted by the one before.
const REWEIGHTS: usize = 3;

/// Least squares of `y` on `rows` with no slope below zero, the slopes
/// scaled to sum to at most [`MAX_PERSISTENCE`], and a positive intercept:
/// set, where the slopes were scaled or it was not, so that the long-run
/// variance is `level`.
fn guarded_on(rows: &[[f64; 4]], y: &[f64], level: f64) -> Result<Har, HarError> {
    // Least squares with slopes held at or above zero is plain least
    // squares on the slopes it leaves in: of the eight choices of which to
    // leave in, the best whose slopes are all positive.
    let mut best: Option<([f64; 4], f64)> = None;
    for mask in 0..8_usize {
        let slopes: Vec<usize> = (1..4).filter(|j| mask & (1 << (j - 1)) != 0).collect();
        let Some(beta) = fit_on(rows, y, &slopes) else {
            continue;
        };
        if beta[1..].iter().any(|b| *b < 0.0) {
            continue;
        }
        let error: f64 = rows
            .iter()
            .zip(y)
            .map(|(row, y)| {
                let fitted: f64 = row.iter().zip(&beta).map(|(x, b)| x * b).sum();
                (y - fitted) * (y - fitted)
            })
            .sum();
        if best.as_ref().is_none_or(|(_, least)| error < *least) {
            best = Some((beta, error));
        }
    }
    let ([mut intercept, mut daily, mut weekly, mut monthly], _) =
        best.ok_or(HarError::Singular)?;
    let sum = daily + weekly + monthly;
    let scaled = sum > MAX_PERSISTENCE;
    if scaled {
        let shrink = MAX_PERSISTENCE / sum;
        daily *= shrink;
        weekly *= shrink;
        monthly *= shrink;
    }
    if scaled || intercept <= 0.0 {
        if level <= 0.0 {
            return Err(HarError::Singular);
        }
        intercept = (1.0 - (daily + weekly + monthly)) * level;
    }
    Ok(Har {
        intercept,
        daily,
        weekly,
        monthly,
    })
}

/// Least squares on the intercept and the columns `slopes` of `rows`
/// alone: the coefficients in their four places, zero where left out.
fn fit_on(rows: &[[f64; 4]], y: &[f64], slopes: &[usize]) -> Option<[f64; 4]> {
    fn on<const P: usize>(rows: &[[f64; 4]], y: &[f64], columns: [usize; P]) -> Option<[f64; 4]> {
        let chosen: Vec<[f64; P]> = rows.iter().map(|row| columns.map(|j| row[j])).collect();
        let beta = least_squares(&chosen, y)?;
        let mut out = [0.0; 4];
        for (j, b) in columns.iter().zip(beta) {
            out[*j] = b;
        }
        Some(out)
    }
    match *slopes {
        [] => on(rows, y, [0]),
        [a] => on(rows, y, [0, a]),
        [a, b] => on(rows, y, [0, a, b]),
        [a, b, c] => on(rows, y, [0, a, b, c]),
        _ => None,
    }
}

/// Least squares by Householder QR, columns scaled to unit RMS first.
/// `None` when a column is zero or the columns are collinear.
// Index loops: the reflections read as the matrix algebra they are.
#[allow(clippy::needless_range_loop)]
fn least_squares<const P: usize>(rows: &[[f64; P]], y: &[f64]) -> Option<[f64; P]> {
    let m = rows.len();
    let scale: [f64; P] =
        std::array::from_fn(|j| (rows.iter().map(|r| r[j] * r[j]).sum::<f64>() / m as f64).sqrt());
    if scale.iter().any(|s| s.is_nan() || *s <= 0.0) {
        return None;
    }
    let mut a: Vec<[f64; P]> = rows
        .iter()
        .map(|r| std::array::from_fn(|j| r[j] / scale[j]))
        .collect();
    let mut b = y.to_vec();
    for k in 0..P {
        let norm = (k..m).map(|i| a[i][k] * a[i][k]).sum::<f64>().sqrt();
        if norm == 0.0 {
            return None;
        }
        let alpha = if a[k][k] > 0.0 { -norm } else { norm };
        let mut v: Vec<f64> = (k..m).map(|i| a[i][k]).collect();
        v[0] -= alpha;
        let vv: f64 = v.iter().map(|x| x * x).sum();
        if vv == 0.0 {
            continue;
        }
        for j in k..P {
            let dot: f64 = (k..m).map(|i| v[i - k] * a[i][j]).sum();
            let f = 2.0 * dot / vv;
            for i in k..m {
                a[i][j] -= f * v[i - k];
            }
        }
        let dot: f64 = (k..m).map(|i| v[i - k] * b[i]).sum();
        let f = 2.0 * dot / vv;
        for i in k..m {
            b[i] -= f * v[i - k];
        }
    }
    // Back substitution on R, then undo the column scaling.
    let largest = (0..P).map(|k| a[k][k].abs()).fold(0.0, f64::max);
    let mut beta = [0.0; P];
    for k in (0..P).rev() {
        if a[k][k].abs() <= 1e-12 * largest {
            return None;
        }
        let rest: f64 = (k + 1..P).map(|j| a[k][j] * beta[j]).sum();
        beta[k] = (b[k] - rest) / a[k][k];
    }
    Some(std::array::from_fn(|j| beta[j] / scale[j]))
}
