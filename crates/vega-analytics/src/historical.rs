//! L2, the historical distribution: filtered historical simulation
//! (Barone-Adesi, Engle and Mancini, 2008) with a HAR forecast for scale
//! (docs/DESIGN.md section 7).
//!
//! **Filter.** Daily log returns r(t) give a variance proxy r(t)², and
//! M3-05's HAR model is fitted to it. Each day from the first with a month
//! behind it gets its conditional variance, the model's one-day forecast
//! made the evening before, and the return divided by its square root is
//! that day's filtered residual. The residuals are then centred and scaled
//! to mean 0 and variance 1 over the sample (variance with divisor n), so
//! drawing from them uniformly adds exactly no drift and no variance.
//!
//! **Simulation.** Over a horizon of d trading days the variance of day k
//! is the HAR forecast v(k) made at the end of the history, each daily
//! forecast fed back as the next day's variance. Day k's log return is
//!
//! ```text
//! μ/252 − v(k)/2 + √v(k)·z(k),
//! ```
//!
//! with z(k) drawn uniformly, with replacement, from the residuals: the
//! forecast sets the scale, the asset's own history the shape (skew, fat
//! tails). μ is a drift per year; the −v/2 term makes it the price's drift
//! when z is normal, so with [`Innovations::Normal`] the terminal price is
//! exactly the lognormal with forward S·e^(μ·d/252) and log variance
//! Σ v(k). Path i draws from stream i of the seed alone (M3-01), so the
//! same seed gives the same paths on any number of threads.
//!
//! **Distribution.** [`Historical`] is a [`TerminalDistribution`] over a
//! fixed set of simulated terminal prices: the cdf and quantiles are the
//! sample's own, the density a Gaussian kernel estimate in log price.

use vega_quant::har::{Har, HarError, MONTH};
use vega_quant::normal;
use vega_quant::paths::{Normals, PathError, PathSpec, Paths, Uniforms, simulate_with};

use crate::distribution::TerminalDistribution;
use crate::history::DailyBars;

/// Trading days in a year, for the drift and for a path's length in years.
pub const TRADING_DAYS: f64 = 252.0;

/// Why L2 cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum HistoricalError {
    #[error("returns must be finite")]
    BadReturn,
    #[error(transparent)]
    Har(#[from] HarError),
    #[error(
        "the HAR forecast of day {day}'s variance is not positive, so its residual is undefined"
    )]
    NonPositiveVariance { day: usize },
    #[error("residuals need at least two distinct values")]
    FlatResiduals,
    #[error("the spot must be positive and finite, and the drift finite")]
    BadSpot,
    #[error("a horizon needs at least one day, each with a positive finite variance")]
    BadVariances,
    #[error("a distribution needs at least two paths")]
    TooFewPaths,
    #[error(transparent)]
    Paths(#[from] PathError),
}

/// Draws scaled to mean 0 and variance 1 over the sample.
#[derive(Debug, Clone, PartialEq)]
pub struct Residuals(Vec<f64>);

impl Residuals {
    /// `raw` less its mean, over the root mean square of the result.
    pub fn standardised(raw: &[f64]) -> Result<Self, HistoricalError> {
        if raw.iter().any(|v| !v.is_finite()) {
            return Err(HistoricalError::BadReturn);
        }
        let n = raw.len() as f64;
        let mean = raw.iter().sum::<f64>() / n;
        let centred: Vec<f64> = raw.iter().map(|v| v - mean).collect();
        let sd = (centred.iter().map(|d| d * d).sum::<f64>() / n).sqrt();
        if raw.len() < 2 || !(sd.is_finite() && sd > 0.0) {
            return Err(HistoricalError::FlatResiduals);
        }
        Ok(Self(centred.iter().map(|d| d / sd).collect()))
    }

    pub fn values(&self) -> &[f64] {
        &self.0
    }
}

/// An underlying's returns run through the HAR filter.
#[derive(Debug, Clone, PartialEq)]
pub struct FilteredHistory {
    model: Har,
    rv: Vec<f64>,
    variances: Vec<f64>,
    residuals: Residuals,
}

impl FilteredHistory {
    /// From daily log returns, oldest first.
    pub fn from_returns(returns: &[f64]) -> Result<Self, HistoricalError> {
        if returns.iter().any(|r| !r.is_finite()) {
            return Err(HistoricalError::BadReturn);
        }
        let rv: Vec<f64> = returns.iter().map(|r| r * r).collect();
        let model = Har::fit(&rv)?;
        let variances: Vec<f64> = (MONTH..rv.len()).map(|t| model.next(&rv[..t])).collect();
        if let Some(k) = variances.iter().position(|v| *v <= 0.0) {
            return Err(HistoricalError::NonPositiveVariance { day: MONTH + k });
        }
        let raw: Vec<f64> = returns[MONTH..]
            .iter()
            .zip(&variances)
            .map(|(r, v)| r / v.sqrt())
            .collect();
        Ok(Self {
            model,
            rv,
            variances,
            residuals: Residuals::standardised(&raw)?,
        })
    }

    /// From split-adjusted bars' close-to-close returns.
    pub fn from_bars(bars: &DailyBars) -> Result<Self, HistoricalError> {
        let returns: Vec<f64> = bars.log_returns().into_iter().map(|(_, r)| r).collect();
        Self::from_returns(&returns)
    }

    /// The HAR model fitted to the squared returns.
    pub fn model(&self) -> &Har {
        &self.model
    }

    /// Each filtered day's conditional variance, from day [`MONTH`] of the
    /// returns on: the forecast made the evening before.
    pub fn conditional_variances(&self) -> &[f64] {
        &self.variances
    }

    /// The standardised residuals, one per filtered day.
    pub fn residuals(&self) -> &Residuals {
        &self.residuals
    }

    /// The variance forecast for each of the `days` after the history ends.
    pub fn forecast_variances(&self, days: usize) -> Vec<f64> {
        self.model.daily_forecasts(&self.rv, days)
    }
}

/// What a day's standardised move is drawn from.
#[derive(Debug, Clone, PartialEq)]
pub enum Innovations {
    /// Uniformly, with replacement, from these residuals.
    Bootstrap(Residuals),
    /// Independent standard normals.
    Normal,
}

/// L2's dynamics over one horizon: a starting price, a drift and a variance
/// for each day.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoricalModel {
    spot: f64,
    daily_drift: f64,
    /// Per day: the log-return drift μ/252 − v/2, and √v.
    days: Vec<(f64, f64)>,
    total_variance: f64,
    innovations: Innovations,
}

impl HistoricalModel {
    /// `drift` is per year; `variances` holds one variance per trading day.
    pub fn new(
        spot: f64,
        drift: f64,
        variances: &[f64],
        innovations: Innovations,
    ) -> Result<Self, HistoricalError> {
        if !(spot.is_finite() && spot > 0.0 && drift.is_finite()) {
            return Err(HistoricalError::BadSpot);
        }
        if variances.is_empty() || variances.iter().any(|v| !(v.is_finite() && *v > 0.0)) {
            return Err(HistoricalError::BadVariances);
        }
        let daily_drift = drift / TRADING_DAYS;
        Ok(Self {
            spot,
            daily_drift,
            days: variances
                .iter()
                .map(|v| (daily_drift - 0.5 * v, v.sqrt()))
                .collect(),
            total_variance: variances.iter().sum(),
            innovations,
        })
    }

    /// L2 proper: `history`'s forecast variances over `days` and its
    /// residuals.
    pub fn from_history(
        history: &FilteredHistory,
        spot: f64,
        drift: f64,
        days: usize,
    ) -> Result<Self, HistoricalError> {
        Self::new(
            spot,
            drift,
            &history.forecast_variances(days),
            Innovations::Bootstrap(history.residuals.clone()),
        )
    }

    pub fn spot(&self) -> f64 {
        self.spot
    }

    /// Trading days in the horizon.
    pub fn horizon_days(&self) -> usize {
        self.days.len()
    }

    /// The variance of the terminal log return: the sum of the daily ones.
    pub fn total_variance(&self) -> f64 {
        self.total_variance
    }

    /// Path `index`'s cumulative log return after each day.
    fn log_path(&self, seed: u64, index: usize, out: &mut [f64]) {
        let mut cumulative = 0.0;
        match &self.innovations {
            Innovations::Bootstrap(residuals) => {
                let z = residuals.values();
                let mut stream = Uniforms::new(seed, index as u64);
                for (value, (drift, sd)) in out.iter_mut().zip(&self.days) {
                    cumulative += drift + sd * z[stream.next_index(z.len())];
                    *value = cumulative;
                }
            }
            Innovations::Normal => {
                let mut stream = Normals::new(seed, index as u64);
                for (value, (drift, sd)) in out.iter_mut().zip(&self.days) {
                    cumulative += drift + sd * stream.next_normal();
                    *value = cumulative;
                }
            }
        }
    }

    /// Each path's terminal log return, in path order.
    pub fn terminal_log_returns(&self, seed: u64, paths: usize) -> Vec<f64> {
        let mut out = vec![0.0; self.days.len()];
        (0..paths)
            .map(|i| {
                self.log_path(seed, i, &mut out);
                out[out.len() - 1]
            })
            .collect()
    }

    /// Price paths, start included, one step per trading day.
    pub fn paths(&self, seed: u64, paths: usize, threads: usize) -> Result<Paths, HistoricalError> {
        let spec = PathSpec {
            paths,
            steps: self.days.len(),
            years: self.days.len() as f64 / TRADING_DAYS,
            seed,
            antithetic: false,
        };
        Ok(simulate_with(&spec, threads, |index, path| {
            path[0] = self.spot;
            self.log_path(seed, index, &mut path[1..]);
            for value in &mut path[1..] {
                *value = self.price(*value);
            }
        })?)
    }

    fn price(&self, log_return: f64) -> f64 {
        self.spot * libm::exp(log_return)
    }

    /// The terminal distribution of `paths` simulated paths.
    pub fn distribution(&self, seed: u64, paths: usize) -> Result<Historical, HistoricalError> {
        if paths < 2 {
            return Err(HistoricalError::TooFewPaths);
        }
        let mut sorted = self.terminal_log_returns(seed, paths);
        sorted.sort_by(f64::total_cmp);
        let n = sorted.len() as f64;
        let mean = sorted.iter().sum::<f64>() / n;
        let sd = (sorted.iter().map(|r| (r - mean) * (r - mean)).sum::<f64>() / (n - 1.0)).sqrt();
        let iqr = sorted[order_index(0.75, sorted.len())] - sorted[order_index(0.25, sorted.len())];
        // Silverman's rule of thumb.
        let spread = if iqr > 0.0 { sd.min(iqr / 1.34) } else { sd };
        let bandwidth = 0.9 * spread * n.powf(-0.2);
        Ok(Historical {
            mean: sorted.iter().map(|r| self.price(*r)).sum::<f64>() / n,
            model: self.clone(),
            sorted,
            bandwidth,
        })
    }
}

/// The 0-based order statistic for probability `p` of `n` values: the
/// smallest value with at least a share p of the sample at or below it.
pub fn order_index(p: f64, n: usize) -> usize {
    ((p * n as f64).ceil() as usize).clamp(1, n) - 1
}

/// L2 at one horizon: the empirical distribution of simulated terminal
/// prices.
#[derive(Debug, Clone, PartialEq)]
pub struct Historical {
    model: HistoricalModel,
    /// Terminal log returns, ascending.
    sorted: Vec<f64>,
    mean: f64,
    /// Kernel bandwidth, in log return.
    bandwidth: f64,
}

impl Historical {
    pub fn model(&self) -> &HistoricalModel {
        &self.model
    }

    /// The simulated terminal log returns, ascending.
    pub fn log_returns(&self) -> &[f64] {
        &self.sorted
    }

    /// The kernel bandwidth in log return.
    pub fn bandwidth(&self) -> f64 {
        self.bandwidth
    }

    fn log_return(&self, x: f64) -> f64 {
        (x / self.model.spot).ln()
    }
}

impl TerminalDistribution for Historical {
    /// A Gaussian kernel estimate in log price, per $1 of price.
    fn pdf(&self, x: f64) -> f64 {
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        let r = self.log_return(x);
        let h = self.bandwidth;
        // Kernels beyond 9 bandwidths add less than 1e-17 each.
        let lo = self.sorted.partition_point(|v| *v < r - 9.0 * h);
        let hi = self.sorted.partition_point(|v| *v <= r + 9.0 * h);
        let sum: f64 = self.sorted[lo..hi]
            .iter()
            .map(|v| normal::pdf((r - v) / h))
            .sum();
        sum / (self.sorted.len() as f64 * h * x)
    }

    /// Where the kernel sum underflows, the nearest path's kernel alone,
    /// in log form: it dominates the sum there, so the log score of an
    /// outcome beyond every path is very negative but finite.
    fn log_pdf(&self, x: f64) -> f64 {
        let density = self.pdf(x);
        if density > 0.0 || x.is_nan() || x <= 0.0 {
            return density.ln();
        }
        let r = self.log_return(x);
        let at = self.sorted.partition_point(|v| *v < r);
        let nearest = [at.checked_sub(1), (at < self.sorted.len()).then_some(at)]
            .into_iter()
            .flatten()
            .map(|i| (r - self.sorted[i]).abs())
            .fold(f64::INFINITY, f64::min);
        let h = self.bandwidth;
        let z = nearest / h;
        -0.5 * z * z - 0.5 * (std::f64::consts::TAU).ln() - (self.sorted.len() as f64 * h * x).ln()
    }

    /// The share of simulated prices at or below `x`.
    fn cdf(&self, x: f64) -> f64 {
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        // On prices, not log returns: ln(x / spot) need not give back the
        // exact log return a quantile came from.
        let price = |v: &f64| self.model.price(*v);
        self.sorted.partition_point(|v| price(v) <= x) as f64 / self.sorted.len() as f64
    }

    /// The simulated price at [`order_index`].
    fn quantile(&self, p: f64) -> f64 {
        self.model
            .price(self.sorted[order_index(p, self.sorted.len())])
    }

    fn mean(&self) -> f64 {
        self.mean
    }

    /// Exactly, from the simulated prices: the cdf is a step function, so
    /// quadrature would only approximate it.
    fn crps(&self, y: f64) -> f64 {
        let prices: Vec<f64> = self.sorted.iter().map(|r| self.model.price(*r)).collect();
        crate::scoring::crps_empirical(&prices, y)
    }

    /// `n` fresh terminal prices from the same model.
    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        self.model
            .terminal_log_returns(seed, n)
            .into_iter()
            .map(|r| self.model.price(r))
            .collect()
    }
}
