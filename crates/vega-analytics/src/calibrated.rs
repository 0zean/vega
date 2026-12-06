//! L3: the market-implied distribution moved to the real-world measure,
//! then pooled with the historical one (docs/DESIGN.md section 7).
//!
//! Three pieces, each a [`TerminalDistribution`] built from others:
//!
//! - **[`Rescaled`]**: the first, simplest transform. Implied variance is
//!   rescaled by (forecast realised vol / implied vol)²: each outcome's
//!   log distance from the forward is multiplied by the vol ratio, and the
//!   result is shifted so its mean stays at the forward. On a lognormal
//!   this gives exactly the lognormal at the forecast vol.
//! - **[`BetaCalibrated`]**: the two-parameter calibration of the CDF that
//!   replaces it once the archive has history: G(x) = B(F(x); a, b), with
//!   B the regularised incomplete beta function. (1, 1) is the identity;
//!   [`fit_beta`] estimates (a, b) from past PIT values by moments.
//! - **[`Pool`]**: a linear opinion pool, Σ wᵢ·Fᵢ, with the weights
//!   normalised to sum to one.
//!
//! **Default gating** ([`Gate`]): L3 is a candidate, not the default. It
//! becomes the default for an underlying only when, on the origins both it
//! and the incumbent were scored on, there are at least
//! [`Gate::min_origins`] of them and L3's mean CRPS is below the
//! incumbent's by at least [`Gate::margin`], as a share of the incumbent's.

use serde::Serialize;
use vega_quant::normal;
use vega_quant::paths::Normals;
use vega_quant::roots;

use crate::distribution::TerminalDistribution;
use crate::scoring::{ModelRecord, compare};

/// Why a calibrated distribution cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CalibrationError {
    #[error("the forward must be positive and finite")]
    BadForward,
    #[error("vols must be positive and finite")]
    BadVol,
    #[error("beta parameters must be positive and finite")]
    BadBeta,
    #[error("a pool needs at least one component")]
    EmptyPool,
    #[error("pool weights must be finite, not negative, and not all zero")]
    BadWeights,
}

/// Standard normal points for expectations over a distribution through its
/// quantile function: Simpson's rule on z in [−10, 10].
const Z_SPAN: f64 = 10.0;
const Z_STEPS: usize = 2_000;

/// E[g(X)] for X with quantile function `quantile`, as ∫ g(Q(Φ(z))) φ(z) dz.
fn expectation(quantile: impl Fn(f64) -> f64, g: impl Fn(f64) -> f64) -> f64 {
    let h = 2.0 * Z_SPAN / Z_STEPS as f64;
    let term = |i: usize| {
        let z = -Z_SPAN + i as f64 * h;
        let p = normal::cdf(z);
        if p <= 0.0 || p >= 1.0 {
            return 0.0;
        }
        g(quantile(p)) * normal::pdf(z)
    };
    let inner: f64 = (1..Z_STEPS)
        .map(|i| if i % 2 == 1 { 4.0 } else { 2.0 } * term(i))
        .sum();
    (term(0) + inner + term(Z_STEPS)) * h / 3.0
}

/// Draws by inverse transform of one M3-01 normal stream.
fn inverse_samples(quantile: impl Fn(f64) -> f64, seed: u64, n: usize) -> Vec<f64> {
    let mut normals = Normals::new(seed, 0);
    (0..n)
        .map(|_| quantile(normal::cdf(normals.next_normal())))
        .collect()
}

// --- Variance rescale -------------------------------------------------------

/// `inner` with its variance rescaled by (forecast vol / implied vol)²,
/// about the forward, keeping the mean at the forward.
///
/// An outcome x of `inner` maps to y = F·exp(s·ln(x/F) + c), with s the
/// vol ratio and c = −ln E[(X/F)^s], so the log variance is s² times the
/// original and E[Y] = F.
#[derive(Debug, Clone, Copy)]
pub struct Rescaled<D> {
    inner: D,
    forward: f64,
    scale: f64,
    shift: f64,
}

impl<D: TerminalDistribution> Rescaled<D> {
    pub fn new(
        inner: D,
        forward: f64,
        implied_vol: f64,
        forecast_vol: f64,
    ) -> Result<Self, CalibrationError> {
        if !(forward.is_finite() && forward > 0.0) {
            return Err(CalibrationError::BadForward);
        }
        let positive = |v: f64| v.is_finite() && v > 0.0;
        if !(positive(implied_vol) && positive(forecast_vol)) {
            return Err(CalibrationError::BadVol);
        }
        let scale = forecast_vol / implied_vol;
        let moment = expectation(|p| inner.quantile(p), |x| (x / forward).powf(scale));
        Ok(Self {
            inner,
            forward,
            scale,
            shift: -moment.ln(),
        })
    }

    /// What the implied variance is multiplied by: (forecast / implied)².
    pub fn variance_factor(&self) -> f64 {
        self.scale * self.scale
    }

    /// The outcome of `inner` that maps to `y`.
    fn back(&self, y: f64) -> f64 {
        self.forward * (((y / self.forward).ln() - self.shift) / self.scale).exp()
    }

    fn forth(&self, x: f64) -> f64 {
        self.forward * (self.scale * (x / self.forward).ln() + self.shift).exp()
    }
}

impl<D: TerminalDistribution> TerminalDistribution for Rescaled<D> {
    fn pdf(&self, y: f64) -> f64 {
        if y.is_nan() || y <= 0.0 {
            return 0.0;
        }
        let x = self.back(y);
        self.inner.pdf(x) * x / (self.scale * y)
    }

    fn cdf(&self, y: f64) -> f64 {
        if y.is_nan() || y <= 0.0 {
            return 0.0;
        }
        self.inner.cdf(self.back(y))
    }

    fn sf(&self, y: f64) -> f64 {
        if y.is_nan() || y <= 0.0 {
            return 1.0;
        }
        self.inner.sf(self.back(y))
    }

    fn quantile(&self, p: f64) -> f64 {
        self.forth(self.inner.quantile(p))
    }

    fn mean(&self) -> f64 {
        self.forward
    }

    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        self.inner
            .sample(seed, n)
            .into_iter()
            .map(|x| self.forth(x))
            .collect()
    }
}

// --- Beta calibration -------------------------------------------------------

/// `inner` with its CDF passed through a Beta(a, b) CDF: G = B(F; a, b).
#[derive(Debug, Clone, Copy)]
pub struct BetaCalibrated<D> {
    inner: D,
    a: f64,
    b: f64,
}

impl<D: TerminalDistribution> BetaCalibrated<D> {
    pub fn new(inner: D, a: f64, b: f64) -> Result<Self, CalibrationError> {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        if !(positive(a) && positive(b)) {
            return Err(CalibrationError::BadBeta);
        }
        Ok(Self { inner, a, b })
    }

    pub fn parameters(&self) -> (f64, f64) {
        (self.a, self.b)
    }
}

impl<D: TerminalDistribution> TerminalDistribution for BetaCalibrated<D> {
    fn pdf(&self, x: f64) -> f64 {
        beta_pdf(self.inner.cdf(x), self.a, self.b) * self.inner.pdf(x)
    }

    fn cdf(&self, x: f64) -> f64 {
        incomplete_beta(self.inner.cdf(x), self.a, self.b)
    }

    /// 1 − B(u; a, b) = B(1 − u; b, a), read from the inner upper tail.
    fn sf(&self, x: f64) -> f64 {
        incomplete_beta(self.inner.sf(x), self.b, self.a)
    }

    fn quantile(&self, p: f64) -> f64 {
        self.inner
            .quantile(inverse_incomplete_beta(p, self.a, self.b))
    }

    fn mean(&self) -> f64 {
        expectation(|p| self.quantile(p), |x| x)
    }

    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        inverse_samples(|p| self.quantile(p), seed, n)
    }
}

/// The regularised incomplete beta function I_x(a, b): the Beta(a, b)
/// CDF at x, by its continued fraction (Lentz), on whichever side
/// converges.
pub fn incomplete_beta(x: f64, a: f64, b: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let front =
        (libm::lgamma(a + b) - libm::lgamma(a) - libm::lgamma(b) + a * x.ln() + b * (1.0 - x).ln())
            .exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        front * beta_fraction(x, a, b) / a
    } else {
        1.0 - front * beta_fraction(1.0 - x, b, a) / b
    }
}

/// The continued fraction of I_x(a, b).
fn beta_fraction(x: f64, a: f64, b: f64) -> f64 {
    const TINY: f64 = 1e-300;
    const EPSILON: f64 = 1e-16;
    let guard = |v: f64| if v.abs() < TINY { TINY } else { v };
    let (sum, plus, minus) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 / guard(1.0 - sum * x / plus);
    let mut h = d;
    for m in 1..=500 {
        let m = f64::from(m);
        let m2 = 2.0 * m;
        let even = m * (b - m) * x / ((minus + m2) * (a + m2));
        d = 1.0 / guard(1.0 + even * d);
        c = guard(1.0 + even / c);
        h *= d * c;
        let odd = -(a + m) * (sum + m) * x / ((a + m2) * (plus + m2));
        d = 1.0 / guard(1.0 + odd * d);
        c = guard(1.0 + odd / c);
        let step = d * c;
        h *= step;
        if (step - 1.0).abs() < EPSILON {
            break;
        }
    }
    h
}

/// The x with I_x(a, b) = p.
pub fn inverse_incomplete_beta(p: f64, a: f64, b: f64) -> f64 {
    if p.is_nan() || p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    let mut f = |x: f64| incomplete_beta(x, a, b) - p;
    roots::brent(&mut f, (0.0, -p), (1.0, 1.0 - p), 0.0, 1e-15, 300).unwrap_or(p)
}

/// The Beta(a, b) density at u in [0, 1].
pub fn beta_pdf(u: f64, a: f64, b: f64) -> f64 {
    if !(0.0..=1.0).contains(&u) {
        return 0.0;
    }
    let term = |power: f64, base: f64| if power == 0.0 { 0.0 } else { power * base.ln() };
    let log_beta = libm::lgamma(a) + libm::lgamma(b) - libm::lgamma(a + b);
    (term(a - 1.0, u) + term(b - 1.0, 1.0 - u) - log_beta).exp()
}

/// Beta parameters matching the mean and variance of past PIT values, or
/// `None` when they cannot be matched (fewer than two values, or a
/// variance at or above m(1 − m)).
pub fn fit_beta(pits: &[f64]) -> Option<(f64, f64)> {
    if pits.len() < 2 || pits.iter().any(|u| !(0.0..=1.0).contains(u)) {
        return None;
    }
    let n = pits.len() as f64;
    let mean = pits.iter().sum::<f64>() / n;
    let variance = pits.iter().map(|u| (u - mean).powi(2)).sum::<f64>() / n;
    let common = mean * (1.0 - mean) / variance - 1.0;
    (variance > 0.0 && common > 0.0).then_some((mean * common, (1.0 - mean) * common))
}

// --- Linear pool ------------------------------------------------------------

/// A linear opinion pool: Σ wᵢ·Fᵢ, weights summing to one.
pub struct Pool<'a> {
    components: Vec<(f64, &'a dyn TerminalDistribution)>,
}

impl<'a> Pool<'a> {
    /// A pool with weights in proportion to the ones given.
    pub fn new(
        components: Vec<(f64, &'a dyn TerminalDistribution)>,
    ) -> Result<Self, CalibrationError> {
        if components.is_empty() {
            return Err(CalibrationError::EmptyPool);
        }
        let total: f64 = components.iter().map(|(w, _)| *w).sum();
        let valid = components.iter().all(|(w, _)| w.is_finite() && *w >= 0.0);
        if !valid || !(total.is_finite() && total > 0.0) {
            return Err(CalibrationError::BadWeights);
        }
        Ok(Self {
            components: components
                .into_iter()
                .map(|(w, d)| (w / total, d))
                .collect(),
        })
    }

    /// The normalised weights, in component order.
    pub fn weights(&self) -> Vec<f64> {
        self.components.iter().map(|(w, _)| *w).collect()
    }

    fn mix(&self, f: impl Fn(&dyn TerminalDistribution) -> f64) -> f64 {
        self.components.iter().map(|(w, d)| w * f(*d)).sum()
    }
}

impl TerminalDistribution for Pool<'_> {
    fn pdf(&self, x: f64) -> f64 {
        self.mix(|d| d.pdf(x))
    }

    fn cdf(&self, x: f64) -> f64 {
        self.mix(|d| d.cdf(x))
    }

    fn sf(&self, x: f64) -> f64 {
        self.mix(|d| d.sf(x))
    }

    /// Between the smallest and largest component quantiles at `p`, where
    /// the pooled CDF must cross `p`.
    fn quantile(&self, p: f64) -> f64 {
        let quantiles: Vec<f64> = self.components.iter().map(|(_, d)| d.quantile(p)).collect();
        let low = quantiles.iter().copied().fold(f64::INFINITY, f64::min);
        let high = quantiles.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if low.is_nan() || high.is_nan() || low >= high {
            return low;
        }
        let mut f = |x: f64| self.cdf(x) - p;
        let (f_low, f_high) = (f(low), f(high));
        roots::brent(&mut f, (low, f_low), (high, f_high), 0.0, 1e-14, 300).unwrap_or(low)
    }

    fn mean(&self) -> f64 {
        self.mix(|d| d.mean())
    }

    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        inverse_samples(|p| self.quantile(p), seed, n)
    }
}

// --- Default gating ---------------------------------------------------------

/// When L3 takes over as an underlying's default model: when it has
/// scored better than the incumbent by more than chance explains.
///
/// The test is Diebold and Mariano's on the CRPS differences at the
/// origins both were scored on, incumbent minus candidate
/// ([`crate::scoring::compare`]): their mean over its standard error,
/// against a one-sided critical value. A margin on the means (the rule
/// before M11-06) promoted a model that was better by luck over a few
/// volatile origins and refused one that was a little better every time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Gate {
    /// What the statistic must exceed: 1.645 is one-sided 5%.
    pub critical: f64,
    /// Origins both models must have been scored on.
    pub min_origins: usize,
}

impl Default for Gate {
    /// One-sided 5%, over at least 12 shared origins: about a year of
    /// non-overlapping 21-day forecasts.
    fn default() -> Self {
        Self {
            critical: 1.645,
            min_origins: 12,
        }
    }
}

/// What the gate decided, and on what.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GateDecision {
    /// Whether the candidate becomes the default.
    pub candidate_is_default: bool,
    /// Origins both were scored on.
    pub origins: usize,
    /// Mean CRPS over those origins; `None` with none.
    pub incumbent_crps: Option<f64>,
    pub candidate_crps: Option<f64>,
    /// The Diebold–Mariano statistic, positive where the candidate scored
    /// better; `None` where there is none to compute (fewer than two
    /// shared origins, or the same score at every one). Infinite where the
    /// candidate differs by the same amount at every origin.
    pub statistic: Option<f64>,
}

impl Gate {
    /// Whether `candidate` (L3) should replace `incumbent` as the default.
    pub fn decide(&self, incumbent: &ModelRecord, candidate: &ModelRecord) -> GateDecision {
        let compared = compare(incumbent, candidate);
        let beats = compared.statistic.is_some_and(|dm| dm > self.critical);
        GateDecision {
            candidate_is_default: compared.origins >= self.min_origins && beats,
            origins: compared.origins,
            incumbent_crps: compared.first_crps,
            candidate_crps: compared.second_crps,
            statistic: compared.statistic,
        }
    }
}
