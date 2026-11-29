//! L1: the market-implied distribution of the price at a horizon, read off
//! the vol surface (Breeden and Litzenberger, 1978).
//!
//! The density is the second derivative in strike of the undiscounted call
//! price. Written in total implied variance w(k) at log-moneyness
//! k = ln(K / F) it has a closed form (Gatheral and Jacquier, 2014):
//!
//! p(K) = φ(d₋) · g(k) / (K · √w),  d₋ = −k/√w − √w/2,
//!
//! g(k) = (1 − k·w′ / (2w))² − (w′²/4)·(1/w + 1/4) + w″/2,
//!
//! and the cumulative probability is one plus the first derivative,
//! P(S ≤ K) = N(−d₋) + φ(d₋) · w′ / (2√w). A flat smile has w′ = w″ = 0 and
//! g = 1, which is exactly the lognormal. The derivatives of w are central
//! differences of the surface at the horizon.
//!
//! Beyond the quoted strikes the surface is its fitted eSSVI wings, so the
//! tails come from the fit, not from a flat extrapolation. g is negative
//! only where the smile has butterfly arbitrage, which a gated eSSVI slice
//! does not; a fallback slice's kinks can make it so, and there the density
//! is taken as zero.

use vega_quant::normal;
use vega_quant::paths::Normals;
use vega_quant::roots;
use vega_quant::surface::VolSurface;

use crate::distribution::TerminalDistribution;

/// Step in log-moneyness for the derivatives of w.
const H: f64 = 1e-4;
/// Quantiles are searched within this many standard deviations of log
/// price either side of the forward, and solved to this in log-moneyness.
const QUANTILE_SPAN: f64 = 12.0;
const QUANTILE_TOLERANCE: f64 = 1e-13;

/// The distribution the vol surface implies at one horizon.
#[derive(Debug, Clone, Copy)]
pub struct MarketImplied<'a> {
    surface: &'a VolSurface,
    forward: f64,
    years: f64,
}

/// Why no implied distribution can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImpliedError {
    #[error("the forward must be positive and finite")]
    InvalidForward,
    #[error("the horizon must be positive and finite")]
    InvalidHorizon,
}

/// w, w′ and w″ at one log-moneyness.
struct Smile {
    w: f64,
    slope: f64,
    curvature: f64,
}

impl<'a> MarketImplied<'a> {
    /// The distribution at `years`, of a price whose forward to then is
    /// `forward`.
    pub fn new(surface: &'a VolSurface, forward: f64, years: f64) -> Result<Self, ImpliedError> {
        if !(forward.is_finite() && forward > 0.0) {
            return Err(ImpliedError::InvalidForward);
        }
        if !(years.is_finite() && years > 0.0) {
            return Err(ImpliedError::InvalidHorizon);
        }
        Ok(Self {
            surface,
            forward,
            years,
        })
    }

    pub fn forward(&self) -> f64 {
        self.forward
    }

    fn w(&self, k: f64) -> f64 {
        self.surface.at(k, self.years).total_variance
    }

    fn smile(&self, k: f64) -> Smile {
        let (down, at, up) = (self.w(k - H), self.w(k), self.w(k + H));
        Smile {
            w: at,
            slope: (up - down) / (2.0 * H),
            curvature: (up - 2.0 * at + down) / (H * H),
        }
    }

    /// Gatheral's density factor at `k`: zero or more where there is no
    /// butterfly arbitrage.
    pub fn density_factor(&self, k: f64) -> f64 {
        let s = self.smile(k);
        let a = 1.0 - k * s.slope / (2.0 * s.w);
        a * a - 0.25 * s.slope * s.slope * (1.0 / s.w + 0.25) + 0.5 * s.curvature
    }

    fn d_minus(k: f64, w: f64) -> f64 {
        -k / w.sqrt() - 0.5 * w.sqrt()
    }

    /// The probability the price ends at or below `forward · e^k`.
    fn cdf_at(&self, k: f64) -> f64 {
        let s = self.smile(k);
        let d = Self::d_minus(k, s.w);
        (normal::cdf(-d) + normal::pdf(d) * s.slope / (2.0 * s.w.sqrt())).clamp(0.0, 1.0)
    }

    /// The log price's standard deviation at the money, for search ranges.
    fn atm_sd(&self) -> f64 {
        self.w(0.0).sqrt()
    }
}

impl TerminalDistribution for MarketImplied<'_> {
    fn pdf(&self, x: f64) -> f64 {
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        let k = (x / self.forward).ln();
        let s = self.smile(k);
        let g = self.density_factor(k);
        let d = Self::d_minus(k, s.w);
        (normal::pdf(d) * g / (x * s.w.sqrt())).max(0.0)
    }

    fn cdf(&self, x: f64) -> f64 {
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        self.cdf_at((x / self.forward).ln())
    }

    fn quantile(&self, p: f64) -> f64 {
        if !(p > 0.0 && p < 1.0) {
            return if p >= 1.0 { f64::INFINITY } else { 0.0 };
        }
        let span = QUANTILE_SPAN * self.atm_sd().max(1e-6);
        let mut f = |k: f64| self.cdf_at(k) - p;
        let (low, high) = (-span, span);
        let (f_low, f_high) = (f(low), f(high));
        let k = roots::brent(
            &mut f,
            (low, f_low),
            (high, f_high),
            0.0,
            QUANTILE_TOLERANCE,
            200,
        )
        .unwrap_or(if f_low > 0.0 { low } else { high });
        self.forward * k.exp()
    }

    /// The forward. The call price curve the density comes from is worth
    /// the forward at a zero strike, so the density's mean is the forward
    /// wherever the surface is free of arbitrage.
    fn mean(&self) -> f64 {
        self.forward
    }

    /// Inverse transform: one M3-01 normal stream, each draw's normal
    /// probability mapped through the quantile.
    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        let mut normals = Normals::new(seed, 0);
        (0..n)
            .map(|_| self.quantile(normal::cdf(normals.next_normal())))
            .collect()
    }
}
