//! L4: a model of a volatility ETP's price, for UVXY, VXX and the like
//! (docs/DESIGN.md section 7, "Volatility ETPs").
//!
//! The log price is a decaying trend plus a deviation from it that is
//! pulled back towards zero and jumps upward:
//!
//! ln S(t) = ln S(0) + d·t + y(t),
//! dy = −κ·y dt + σ dW + J dN − λ·η dt,
//!
//! with d the decay drift (negative in contango: the cost of rolling
//! futures that option prices do not contain), κ the speed at which spikes
//! revert, N a Poisson process of rate λ and J exponential jumps of mean η.
//! The −λη dt compensates the jumps, so with y(0) = 0 the mean log return
//! over T is d·T whether or not there are jumps. With κ = 0 and no jumps
//! the model is GBM with drift d + σ²/2, and is stepped with the same
//! arithmetic, so it gives GBM's paths bit for bit.
//!
//! Each step of `dt` years is exact for the diffusion: y moves to
//! y·e^(−κ dt) + σ·√((1 − e^(−2κ dt)) / 2κ)·z, plus the jumps of the step.
//! Normals come from M3-01's streams, the same draws a GBM run with the
//! same spec uses; jump counts and sizes from a separate uniform stream per
//! path, so both are fixed by the seed and the path alone.
//!
//! **Drift and the term structure.** The decay depends on how steep the
//! VIX futures curve is. Alpaca has no futures, so the slope is proxied by
//! the price ratio of a short-term to a mid-term VIX futures ETP
//! ([`term_structure_proxy`]); [`SlopeDrift`] maps it to a decay.
//!
//! **Fitting** ([`fit`]) takes daily log prices. The trend and the
//! reversion come from least squares of x(k+1) on 1, t(k) and x(k), solved
//! by partialling out the trend (Frisch–Waugh) so the near-collinearity of
//! a trending price with time does no harm: φ = e^(−κ dt), and the time
//! coefficient is (1 − φ)·d. The residuals are then a mixture of plain
//! normal days and days with a jump, normal plus exponential (the
//! exponentially modified Gaussian); σ, λ and η are its maximum-likelihood
//! fit, by Nelder–Mead.

use serde::Serialize;
use vega_domain::{Decimal, NaiveDate};
use vega_quant::normal;
use vega_quant::paths::{PathError, PathSpec, Paths, Uniforms, draws, simulate_with};

use crate::history::DailyBars;

/// The key mixed into a run's seed for its jump streams, so they share
/// nothing with its normal streams.
const JUMP_STREAMS: u64 = 0x4A55_4D50_5354_524D;

/// Trading days in a year: the time step of daily data.
pub const TRADING_DAYS: f64 = 252.0;

/// Why the model cannot be simulated or fitted.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum EtpError {
    #[error("the spot must be positive and finite")]
    BadSpot,
    #[error("parameters must be finite, and vol, reversion, jump rate and jump size not negative")]
    BadParameters,
    #[error("a fit needs at least {need} prices, not {got}")]
    TooShort { need: usize, got: usize },
    #[error("prices must be positive and finite")]
    BadPrices,
    #[error("the prices do not vary about their trend")]
    Degenerate,
    #[error(transparent)]
    Paths(#[from] PathError),
}

/// L4's parameters, all per year.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EtpModel {
    pub spot: f64,
    /// d: the mean log return per year.
    pub decay: f64,
    /// σ of the deviation's diffusion, per square-root year.
    pub vol: f64,
    /// κ: how fast the deviation from trend reverts, per year.
    pub reversion: f64,
    /// λ: expected jumps per year.
    pub jump_rate: f64,
    /// η: the mean jump in log price.
    pub jump_mean: f64,
    /// y(0): how far the log price starts above its trend.
    pub deviation: f64,
}

impl EtpModel {
    fn check(&self) -> Result<(), EtpError> {
        if !(self.spot.is_finite() && self.spot > 0.0) {
            return Err(EtpError::BadSpot);
        }
        let non_negative = |v: f64| v.is_finite() && v >= 0.0;
        let ok = self.decay.is_finite()
            && self.deviation.is_finite()
            && non_negative(self.vol)
            && non_negative(self.reversion)
            && non_negative(self.jump_rate)
            && non_negative(self.jump_mean);
        if !ok {
            return Err(EtpError::BadParameters);
        }
        Ok(())
    }

    /// The share of the deviation left after `dt` years, and the diffusion's
    /// standard deviation per unit σ over the step.
    fn step_terms(&self, dt: f64) -> (f64, f64) {
        if self.reversion == 0.0 {
            (1.0, dt.sqrt())
        } else {
            let k = self.reversion;
            (
                (-k * dt).exp(),
                ((1.0 - (-2.0 * k * dt).exp()) / (2.0 * k)).sqrt(),
            )
        }
    }

    /// Price paths over `spec` on `threads` threads.
    pub fn paths(&self, spec: &PathSpec, threads: usize) -> Result<Paths, EtpError> {
        self.check()?;
        let dt = spec.dt();
        let (keep, sd) = self.step_terms(dt);
        let compensation = self.jump_rate * self.jump_mean * dt;
        let expected_jumps = self.jump_rate * dt;
        Ok(simulate_with(spec, threads, |index, path| {
            let z = draws(spec, index);
            let mut uniforms = Uniforms::new(spec.seed ^ JUMP_STREAMS, index as u64);
            let mut s = self.spot;
            let mut y = self.deviation;
            path[0] = s;
            for (k, value) in path[1..].iter_mut().enumerate() {
                let jumps = if expected_jumps > 0.0 {
                    jump_sum(&mut uniforms, expected_jumps, self.jump_mean)
                } else {
                    0.0
                };
                let dy = y * (keep - 1.0) + self.vol * sd * z[k] + (jumps - compensation);
                y += dy;
                s *= libm::exp(self.decay * dt + dy);
                *value = s;
            }
        })?)
    }

    /// Each path's log return over `spec`, in path order.
    pub fn terminal_log_returns(
        &self,
        spec: &PathSpec,
        threads: usize,
    ) -> Result<Vec<f64>, EtpError> {
        let paths = self.paths(spec, threads)?;
        Ok(paths.terminal().map(|s| (s / self.spot).ln()).collect())
    }
}

/// The total of a step's jumps: a Poisson count of mean `mean` by
/// inversion, each jump exponential with mean `size`.
fn jump_sum(uniforms: &mut Uniforms, mean: f64, size: f64) -> f64 {
    let u = uniforms.next_uniform();
    let (mut count, mut p) = (0u32, (-mean).exp());
    let mut cumulative = p;
    while u > cumulative && count < 1_000 {
        count += 1;
        p *= mean / f64::from(count);
        cumulative += p;
    }
    (0..count)
        .map(|_| -size * uniforms.next_uniform().ln())
        .sum()
}

// --- Term structure -----------------------------------------------------------

/// The term-structure proxy: on each date both series have a close, the
/// short-term ETP's close over the mid-term one's, exactly.
pub fn term_structure_proxy(short: &DailyBars, mid: &DailyBars) -> Vec<(NaiveDate, Decimal)> {
    let mut out = Vec::new();
    let (a, b) = (short.bars(), mid.bars());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].date.cmp(&b[j].date) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                if !b[j].close.value().is_zero() {
                    out.push((a[i].date, a[i].close.value() / b[j].close.value()));
                }
                i += 1;
                j += 1;
            }
        }
    }
    out
}

/// The decay drift as a function of the term-structure proxy:
/// d = base + sensitivity · ln(proxy / neutral). A proxy at `neutral`
/// gives the base decay.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SlopeDrift {
    pub base: f64,
    pub sensitivity: f64,
    pub neutral: f64,
}

impl SlopeDrift {
    pub fn decay(&self, proxy: f64) -> f64 {
        self.base + self.sensitivity * (proxy / self.neutral).ln()
    }
}

// --- Fitting --------------------------------------------------------------------

/// Prices a fit needs.
pub const MIN_PRICES: usize = 60;

/// A fitted model and what it was fitted on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EtpFit {
    /// Spot and deviation are the last price's.
    pub model: EtpModel,
    pub prices: usize,
    /// φ = e^(−κ dt), the day-to-day persistence of the deviation.
    pub persistence: f64,
}

/// L4 fitted to `log_prices`, spaced `dt` years apart.
pub fn fit(log_prices: &[f64], dt: f64) -> Result<EtpFit, EtpError> {
    let n = log_prices.len();
    if n < MIN_PRICES {
        return Err(EtpError::TooShort {
            need: MIN_PRICES,
            got: n,
        });
    }
    if log_prices.iter().any(|x| !x.is_finite()) || !(dt.is_finite() && dt > 0.0) {
        return Err(EtpError::BadPrices);
    }
    let times: Vec<f64> = (0..n).map(|k| k as f64 * dt).collect();
    let (now, next) = (&log_prices[..n - 1], &log_prices[1..]);
    let t = &times[..n - 1];

    // φ from the deviations of x(k+1) and x(k) from their fits on 1, t(k).
    let detrended = |values: &[f64]| {
        let (a, b) = line(t, values);
        values
            .iter()
            .zip(t)
            .map(|(v, t)| v - a - b * t)
            .collect::<Vec<f64>>()
    };
    let (dev_now, dev_next) = (detrended(now), detrended(next));
    let squares: f64 = dev_now.iter().map(|v| v * v).sum();
    if squares.is_nan() || squares <= 0.0 {
        return Err(EtpError::Degenerate);
    }
    let raw_phi = dev_now
        .iter()
        .zip(&dev_next)
        .map(|(a, b)| a * b)
        .sum::<f64>()
        / squares;
    let phi = raw_phi.min(1.0);

    // Then the intercept and time coefficient of x(k+1) − φ·x(k).
    let target: Vec<f64> = next.iter().zip(now).map(|(x1, x)| x1 - phi * x).collect();
    let (intercept, slope) = line(t, &target);
    let (decay, reversion, start) = if phi < 1.0 {
        let decay = slope / (1.0 - phi);
        // intercept = d·dt + (1 − φ)·x(0)
        (
            decay,
            -phi.ln() / dt,
            (intercept - decay * dt) / (1.0 - phi),
        )
    } else {
        let decay = (log_prices[n - 1] - log_prices[0]) / times[n - 1];
        (decay, 0.0, log_prices[0])
    };
    let residuals: Vec<f64> = target
        .iter()
        .zip(t)
        .map(|(y, t)| y - intercept - slope * t)
        .collect();

    let mixture = fit_mixture(&residuals).ok_or(EtpError::Degenerate)?;
    let (_, sd_per_vol) = EtpModel { reversion, ..UNIT }.step_terms(dt);
    let last = log_prices[n - 1];
    Ok(EtpFit {
        model: EtpModel {
            spot: last.exp(),
            decay,
            vol: mixture.sd / sd_per_vol,
            reversion,
            jump_rate: -(1.0 - mixture.share).ln() / dt,
            jump_mean: mixture.jump_mean,
            deviation: last - start - decay * times[n - 1],
        },
        prices: n,
        persistence: phi,
    })
}

/// L4 fitted to daily closes, a trading day apart.
pub fn fit_bars(bars: &DailyBars) -> Result<EtpFit, EtpError> {
    let logs: Vec<f64> = bars.bars().iter().map(|b| b.close.as_f64().ln()).collect();
    if logs.iter().any(|x| !x.is_finite()) {
        return Err(EtpError::BadPrices);
    }
    fit(&logs, 1.0 / TRADING_DAYS)
}

const UNIT: EtpModel = EtpModel {
    spot: 1.0,
    decay: 0.0,
    vol: 1.0,
    reversion: 0.0,
    jump_rate: 0.0,
    jump_mean: 0.0,
    deviation: 0.0,
};

/// Least-squares line through (x, y): (intercept, slope).
fn line(x: &[f64], y: &[f64]) -> (f64, f64) {
    let n = x.len() as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let sxx: f64 = x.iter().map(|v| (v - mx).powi(2)).sum();
    let sxy: f64 = x.iter().zip(y).map(|(a, b)| (a - mx) * (b - my)).sum();
    let slope = sxy / sxx;
    (my - slope * mx, slope)
}

/// A day's move: normal with probability 1 − share, normal plus one
/// exponential jump otherwise, centred so the mean is zero.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Mixture {
    sd: f64,
    share: f64,
    jump_mean: f64,
}

impl Mixture {
    fn log_density(&self, u: f64) -> f64 {
        let (s, p, eta) = (self.sd, self.share, self.jump_mean);
        let v = u + p * eta;
        let plain = (1.0 - p).ln() + normal::pdf(v / s).ln() - s.ln();
        let tail = normal::cdf(v / s - s / eta);
        let jump = p.ln() - eta.ln() + s * s / (2.0 * eta * eta) - v / eta + tail.ln();
        let top = plain.max(jump);
        if top == f64::NEG_INFINITY {
            return f64::NEG_INFINITY;
        }
        top + ((plain - top).exp() + (jump - top).exp()).ln()
    }
}

/// The maximum-likelihood mixture for `residuals`, searched in log sd,
/// logit share and log jump size.
fn fit_mixture(residuals: &[f64]) -> Option<Mixture> {
    let mut sorted: Vec<f64> = residuals.iter().map(|u| u.abs()).collect();
    sorted.sort_by(f64::total_cmp);
    let mad = sorted[sorted.len() / 2] * 1.482_6;
    if mad.is_nan() || mad <= 0.0 {
        return None;
    }
    let decode = |p: &[f64; 3]| Mixture {
        sd: p[0].exp(),
        share: 1.0 / (1.0 + (-p[1]).exp()),
        jump_mean: p[2].exp(),
    };
    let cost = |p: &[f64; 3]| {
        let m = decode(p);
        let total: f64 = residuals.iter().map(|&u| m.log_density(u)).sum();
        if total.is_finite() {
            -total
        } else {
            f64::INFINITY
        }
    };
    let start = [mad.ln(), (0.02_f64 / 0.98).ln(), (4.0 * mad).ln()];
    let best = nelder_mead(&cost, start, [0.3, 1.0, 0.5], 4_000);
    Some(decode(&best))
}

/// Nelder–Mead minimisation from `start`, with initial steps `steps`.
fn nelder_mead(
    f: &impl Fn(&[f64; 3]) -> f64,
    start: [f64; 3],
    steps: [f64; 3],
    max_evaluations: usize,
) -> [f64; 3] {
    let mut simplex: Vec<([f64; 3], f64)> = (0..4)
        .map(|i| {
            let mut p = start;
            if i > 0 {
                p[i - 1] += steps[i - 1];
            }
            (p, f(&p))
        })
        .collect();
    let mut evaluations = 4;
    let combine = |a: &[f64; 3], b: &[f64; 3], t: f64| -> [f64; 3] {
        std::array::from_fn(|j| a[j] + t * (b[j] - a[j]))
    };
    while evaluations < max_evaluations {
        simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
        let (best, worst) = (simplex[0].1, simplex[3].1);
        if (worst - best).abs() <= 1e-12 * best.abs().max(1.0) {
            break;
        }
        let centroid: [f64; 3] =
            std::array::from_fn(|j| simplex[..3].iter().map(|(p, _)| p[j]).sum::<f64>() / 3.0);
        let reflected = combine(&centroid, &simplex[3].0, -1.0);
        let fr = f(&reflected);
        evaluations += 1;
        if fr < simplex[0].1 {
            let expanded = combine(&centroid, &simplex[3].0, -2.0);
            let fe = f(&expanded);
            evaluations += 1;
            simplex[3] = if fe < fr {
                (expanded, fe)
            } else {
                (reflected, fr)
            };
        } else if fr < simplex[2].1 {
            simplex[3] = (reflected, fr);
        } else {
            let contracted = if fr < simplex[3].1 {
                combine(&centroid, &reflected, 0.5)
            } else {
                combine(&centroid, &simplex[3].0, 0.5)
            };
            let fc = f(&contracted);
            evaluations += 1;
            if fc < fr.min(simplex[3].1) {
                simplex[3] = (contracted, fc);
            } else {
                let best = simplex[0].0;
                for vertex in simplex.iter_mut().skip(1) {
                    let p = combine(&best, &vertex.0, 0.5);
                    *vertex = (p, f(&p));
                    evaluations += 1;
                }
            }
        }
    }
    simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
    simplex[0].0
}
