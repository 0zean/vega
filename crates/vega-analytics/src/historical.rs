//! L2, the historical distribution: filtered historical simulation
//! (Barone-Adesi, Engle and Mancini, 2008) with a HAR forecast for scale
//! (docs/DESIGN.md section 7).
//!
//! **Filter.** Each day has a variance proxy, and M3-05's HAR model is
//! fitted to the proxies by its guarded fit (M11-04): slopes that are not
//! negative and sum to less than one, and forecasts that are positive.
//! From returns alone the proxy is r(t)². From bars it is range-based:
//! the squared overnight return plus Parkinson's (ln H/L)² / (4 ln 2),
//! scaled by one factor so that its sum over the sample is the squared
//! returns'. A range sees the day's whole path where a squared return sees
//! its two ends, so it is several times less noisy; a bar with no range
//! (high equal to low, open equal to close) gives r(t)² again. Each day
//! from the first with a month behind it gets its conditional variance,
//! the model's one-day forecast made the evening before, and the return
//! divided by its square root is that day's filtered residual. The
//! residuals are then centred and scaled to mean 0 and variance 1 over the
//! sample (variance with divisor n), so drawing from them uniformly adds
//! exactly no drift and no variance. A history of fewer than
//! [`MIN_RETURNS`] returns is not fitted: [`HISTORY_TOO_SHORT`].
//!
//! **Simulation.** Day k's log return is
//!
//! ```text
//! d/252 + √v(k)·z(k),
//! ```
//!
//! with z(k) drawn uniformly, with replacement, from the residuals: the
//! model sets the scale, the asset's own history the shape (skew, fat
//! tails). v(k) is the HAR forecast from the month of proxies before day
//! k, and on a path those are the path's own: each day's squared shock
//! v(k)·z(k)² is the next day's newest proxy, as in Barone-Adesi, Engle and
//! Mancini. A large draw therefore raises the variance of the days after
//! it, on that path, and the terminal distribution has the fat tails that
//! clustering gives. The expected variance of day k is unchanged by this:
//! it is still the forecast made at the end of the history with each
//! forecast fed back in. Path i draws from stream i of the seed alone
//! (M3-01), so the same seed gives the same paths on any number of
//! threads.
//!
//! **Drift.** d is the mean log return per year ([`Drift::Log`]), and
//! L2's is the underlying's own, shrunk ([`FilteredHistory::shrunk_drift`]):
//! the sample mean of its daily log returns, pulled towards the neutral
//! drift, the risk-neutral forward's (the rate less the carry, less half
//! the mean forecast variance). The weight on the sample is t² / (t² + 4),
//! t being how many standard errors the sample mean is from the neutral
//! drift: a half at two standard errors, little for the mean of an
//! ordinary stock, which is not measurable in ten years, and most of it
//! for the decay of a volatility ETP, which is.
//!
//! **Fixed variances.** [`HistoricalModel::new`] is the simulation with a
//! stated variance for each day and no feedback, and a drift μ of the
//! price: day k's log return is μ/252 − v(k)/2 + √v(k)·z(k), so that with
//! [`Innovations::Normal`] the terminal price is exactly the lognormal
//! with forward S·e^(μ·d/252) and log variance Σ v(k).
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

/// Returns a history needs before L2 is fitted to it: about a year.
pub const MIN_RETURNS: usize = 250;

/// Reason code for a history of fewer than [`MIN_RETURNS`] returns.
pub const HISTORY_TOO_SHORT: &str = "history_too_short";

/// The distance, in standard errors, at which the sample mean and the
/// neutral drift are weighted equally.
pub const DRIFT_HALF_T: f64 = 2.0;

/// Why L2 cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum HistoricalError {
    #[error("returns must be finite")]
    BadReturn,
    #[error("a history of {got} returns is too short: L2 needs {need}")]
    HistoryTooShort { need: usize, got: usize },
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

/// A drift per year.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Drift {
    /// Of the price: each day's log return has mean μ/252 less half that
    /// day's variance.
    Price(f64),
    /// Of the log price: each day's log return has mean d/252.
    Log(f64),
}

/// A history's mean return, shrunk towards a neutral drift. Every figure
/// is a mean log return per year.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShrunkDrift {
    /// The sample's.
    pub sample: f64,
    /// What it is shrunk towards.
    pub neutral: f64,
    /// Standard errors from `neutral` to `sample`.
    pub t: f64,
    /// The weight on `sample`: t² / (t² + [`DRIFT_HALF_T`]²).
    pub weight: f64,
    /// `neutral + weight × (sample − neutral)`.
    pub drift: f64,
}

/// An underlying's returns run through the HAR filter.
#[derive(Debug, Clone, PartialEq)]
pub struct FilteredHistory {
    model: Har,
    /// Each day's variance proxy.
    rv: Vec<f64>,
    variances: Vec<f64>,
    residuals: Residuals,
    /// Of the daily log returns: their mean and its standard error.
    mean_return: f64,
    mean_error: f64,
}

impl FilteredHistory {
    /// From daily log returns, oldest first: the proxy is each one's
    /// square.
    pub fn from_returns(returns: &[f64]) -> Result<Self, HistoricalError> {
        let proxy: Vec<f64> = returns.iter().map(|r| r * r).collect();
        Self::filtered(returns, proxy)
    }

    /// `returns` filtered by a model fitted to `proxy`, one per return.
    fn filtered(returns: &[f64], rv: Vec<f64>) -> Result<Self, HistoricalError> {
        if returns.iter().any(|r| !r.is_finite()) {
            return Err(HistoricalError::BadReturn);
        }
        if returns.len() < MIN_RETURNS {
            return Err(HistoricalError::HistoryTooShort {
                need: MIN_RETURNS,
                got: returns.len(),
            });
        }
        let n = returns.len() as f64;
        let mean_return = returns.iter().sum::<f64>() / n;
        let spread = returns
            .iter()
            .map(|r| (r - mean_return) * (r - mean_return))
            .sum::<f64>()
            / (n - 1.0);
        let mean_error = (spread / n).sqrt();
        let model = Har::fit_guarded(&rv)?;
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
            mean_return,
            mean_error,
        })
    }

    /// From split-adjusted bars: close-to-close returns, filtered by a
    /// model fitted to the range-based proxy (see the module's notes).
    /// Where a bar's prices give no finite proxy, the squared returns are
    /// used throughout.
    pub fn from_bars(bars: &DailyBars) -> Result<Self, HistoricalError> {
        let returns: Vec<f64> = bars.log_returns().into_iter().map(|(_, r)| r).collect();
        let ratio = |a: vega_domain::Price, b: vega_domain::Price| {
            f64::try_from(a.value() / b.value()).map_or(f64::NAN, f64::ln)
        };
        let ranged: Vec<f64> = bars
            .bars()
            .windows(2)
            .map(|pair| {
                if pair[0].close.value().is_zero() || pair[1].low.value().is_zero() {
                    return f64::NAN;
                }
                let overnight = ratio(pair[1].open, pair[0].close);
                let range = ratio(pair[1].high, pair[1].low);
                overnight * overnight + range * range / (4.0 * std::f64::consts::LN_2)
            })
            .collect();
        let squared: f64 = returns.iter().map(|r| r * r).sum();
        let total: f64 = ranged.iter().sum();
        let scale = squared / total;
        if !(total.is_finite() && total > 0.0 && scale.is_finite()) {
            return Self::from_returns(&returns);
        }
        Self::filtered(&returns, ranged.iter().map(|v| v * scale).collect())
    }

    /// The mean log return per year to simulate with, over a horizon of
    /// `days`: the sample's, shrunk towards the drift of a price growing at
    /// `neutral` per year (see the module's notes).
    pub fn shrunk_drift(&self, neutral: f64, days: usize) -> ShrunkDrift {
        let forecast = self.forecast_variances(days.max(1));
        let variance = forecast.iter().sum::<f64>() / forecast.len() as f64 * TRADING_DAYS;
        let neutral = neutral - 0.5 * variance;
        let sample = self.mean_return * TRADING_DAYS;
        let gap = sample - neutral;
        let t = gap / (self.mean_error * TRADING_DAYS);
        // Returns that never vary have a mean that is known exactly.
        let weight = if t.is_finite() {
            t * t / (t * t + DRIFT_HALF_T * DRIFT_HALF_T)
        } else if gap == 0.0 {
            0.0
        } else {
            1.0
        };
        ShrunkDrift {
            sample,
            neutral,
            t,
            weight,
            drift: neutral + weight * gap,
        }
    }

    /// The variance proxies the model was fitted to, one per return.
    pub fn proxies(&self) -> &[f64] {
        &self.rv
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

/// Where each day's variance comes from.
#[derive(Debug, Clone, PartialEq)]
enum Scale {
    /// Stated: per day, the log-return drift μ/252 − v/2, and √v.
    Fixed(Vec<(f64, f64)>),
    /// The model's forecast from the month of proxies before the day, the
    /// path's own squared shocks among them.
    Feedback {
        model: Har,
        /// The last [`MONTH`] proxies of the history.
        recent: Vec<f64>,
        days: usize,
        /// Per day.
        drift: Drift,
    },
}

/// L2's dynamics over one horizon: a starting price, a drift and each
/// day's variance.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoricalModel {
    spot: f64,
    scale: Scale,
    total_variance: f64,
    innovations: Innovations,
}

impl HistoricalModel {
    /// Fixed variances: `drift` is the price's, per year; `variances`
    /// holds one variance per trading day.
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
            scale: Scale::Fixed(
                variances
                    .iter()
                    .map(|v| (daily_drift - 0.5 * v, v.sqrt()))
                    .collect(),
            ),
            total_variance: variances.iter().sum(),
            innovations,
        })
    }

    /// Variance feedback: over `days` trading days, each day's variance is
    /// `model`'s forecast from the month of proxies before it, which
    /// starts as the last [`MONTH`] of `recent` and takes in each day's
    /// squared shock. `drift` is per year.
    pub fn with_feedback(
        spot: f64,
        drift: Drift,
        model: Har,
        recent: &[f64],
        days: usize,
        innovations: Innovations,
    ) -> Result<Self, HistoricalError> {
        let (Drift::Price(per_year) | Drift::Log(per_year)) = drift;
        if !(spot.is_finite() && spot > 0.0 && per_year.is_finite()) {
            return Err(HistoricalError::BadSpot);
        }
        if days == 0 || recent.len() < MONTH || recent.iter().any(|v| !(v.is_finite() && *v >= 0.0))
        {
            return Err(HistoricalError::BadVariances);
        }
        let recent = recent[recent.len() - MONTH..].to_vec();
        // The expected variance of each day: the forecasts fed back in.
        let expected = model.daily_forecasts(&recent, days);
        if expected.iter().any(|v| !(v.is_finite() && *v > 0.0)) {
            return Err(HistoricalError::BadVariances);
        }
        Ok(Self {
            spot,
            scale: Scale::Feedback {
                model,
                recent,
                days,
                drift: match drift {
                    Drift::Price(mu) => Drift::Price(mu / TRADING_DAYS),
                    Drift::Log(d) => Drift::Log(d / TRADING_DAYS),
                },
            },
            total_variance: expected.iter().sum(),
            innovations,
        })
    }

    /// L2 proper: `history`'s model with variance feedback over `days`,
    /// its residuals, and its own mean return shrunk towards the drift of
    /// a price growing at `neutral` per year
    /// ([`FilteredHistory::shrunk_drift`]).
    pub fn from_history(
        history: &FilteredHistory,
        spot: f64,
        neutral: f64,
        days: usize,
    ) -> Result<Self, HistoricalError> {
        if !neutral.is_finite() {
            return Err(HistoricalError::BadSpot);
        }
        Self::with_feedback(
            spot,
            Drift::Log(history.shrunk_drift(neutral, days).drift),
            history.model,
            &history.rv,
            days,
            Innovations::Bootstrap(history.residuals.clone()),
        )
    }

    pub fn spot(&self) -> f64 {
        self.spot
    }

    /// Trading days in the horizon.
    pub fn horizon_days(&self) -> usize {
        match &self.scale {
            Scale::Fixed(days) => days.len(),
            Scale::Feedback { days, .. } => *days,
        }
    }

    /// The variance of the terminal log return about its mean: the sum of
    /// the daily variances, each the expected one under feedback.
    pub fn total_variance(&self) -> f64 {
        self.total_variance
    }

    /// Path `index`'s cumulative log return after each day.
    fn log_path(&self, seed: u64, index: usize, out: &mut [f64]) {
        match &self.innovations {
            Innovations::Bootstrap(residuals) => {
                let z = residuals.values();
                let mut stream = Uniforms::new(seed, index as u64);
                self.walk(out, || z[stream.next_index(z.len())]);
            }
            Innovations::Normal => {
                let mut stream = Normals::new(seed, index as u64);
                self.walk(out, || stream.next_normal());
            }
        }
    }

    /// One path: each day's standardised move from `draw`.
    fn walk(&self, out: &mut [f64], mut draw: impl FnMut() -> f64) {
        let mut cumulative = 0.0;
        match &self.scale {
            Scale::Fixed(days) => {
                for (value, (drift, sd)) in out.iter_mut().zip(days) {
                    cumulative += drift + sd * draw();
                    *value = cumulative;
                }
            }
            Scale::Feedback {
                model,
                recent,
                drift,
                ..
            } => {
                let mut window = recent.clone();
                for value in out.iter_mut() {
                    let variance = model.next(&window);
                    let shock = variance.sqrt() * draw();
                    let step = match drift {
                        Drift::Price(mu) => mu - 0.5 * variance,
                        Drift::Log(d) => *d,
                    };
                    cumulative += step + shock;
                    *value = cumulative;
                    window.rotate_left(1);
                    window[MONTH - 1] = shock * shock;
                }
            }
        }
    }

    /// Each path's terminal log return, in path order.
    pub fn terminal_log_returns(&self, seed: u64, paths: usize) -> Vec<f64> {
        let mut out = vec![0.0; self.horizon_days()];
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
            steps: self.horizon_days(),
            years: self.horizon_days() as f64 / TRADING_DAYS,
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
