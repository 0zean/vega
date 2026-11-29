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

/// Least squares by Householder QR, columns scaled to unit RMS first.
/// `None` when a column is zero or the columns are collinear.
// Index loops: the reflections read as the matrix algebra they are.
#[allow(clippy::needless_range_loop)]
fn least_squares(rows: &[[f64; 4]], y: &[f64]) -> Option<[f64; 4]> {
    const P: usize = 4;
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
