//! The vol assumption for legs that are still alive at the horizon
//! (docs/DESIGN.md section 6.4).
//!
//! A [`VolDynamics`] answers: if spot is `spot` on date `at`, what implied
//! vol does this contract carry? It reads today's vols through
//! [`ImpliedVols`], which a [`VolSurface`] provides through [`SurfaceVols`]
//! and a closure provides directly.
//!
//! | Model | The vol of strike K expiring at T, with spot S on date t |
//! |---|---|
//! | [`StickyStrike`] | Today's vol of K at T |
//! | [`StickyMoneyness`] | Today's vol at strike K·S₀/S, at T: the smile travels with spot |
//! | [`SpotVolBeta`] | Sticky moneyness plus β(τ)·ln(S / S₀), τ the days left at t |
//! | [`TermRoll`] | Today's vol of K at the tenor T − t, read along today's term structure |
//! | [`Manual`] | Sticky strike plus a hand-set offset per expiry |
//!
//! S₀ is today's spot. Every model's result is floored at [`MIN_VOL`]; a
//! floored value, or one that came out not finite, is flagged.

use std::collections::BTreeMap;

use vega_domain::{Expiry, NaiveDate};
use vega_quant::rates::RateCurve;
use vega_quant::surface::VolSurface;

/// No model returns a vol below this.
pub const MIN_VOL: f64 = 0.01;

/// Today's implied vols.
pub trait ImpliedVols {
    /// The date the vols were observed.
    fn today(&self) -> NaiveDate;
    /// Spot when they were observed.
    fn spot(&self) -> f64;
    /// The vol of `strike` at `days` calendar days to expiry.
    fn vol(&self, strike: f64, days: f64) -> f64;
}

/// Today's vols from a closure `vol(strike, days)`.
#[derive(Debug, Clone, Copy)]
pub struct VolFn<F> {
    pub today: NaiveDate,
    pub spot: f64,
    pub vol: F,
}

impl<F: Fn(f64, f64) -> f64> ImpliedVols for VolFn<F> {
    fn today(&self) -> NaiveDate {
        self.today
    }

    fn spot(&self) -> f64 {
        self.spot
    }

    fn vol(&self, strike: f64, days: f64) -> f64 {
        (self.vol)(strike, days)
    }
}

/// Today's vols read from a surface, at log-moneyness ln(K / F) on the
/// forward F = S·e^((r − q)t), with r from `rates` at the tenor.
#[derive(Debug, Clone, Copy)]
pub struct SurfaceVols<'a> {
    pub surface: &'a VolSurface,
    pub rates: &'a RateCurve,
    pub carry_yield: f64,
    pub today: NaiveDate,
    pub spot: f64,
}

impl ImpliedVols for SurfaceVols<'_> {
    fn today(&self) -> NaiveDate {
        self.today
    }

    fn spot(&self) -> f64 {
        self.spot
    }

    fn vol(&self, strike: f64, days: f64) -> f64 {
        let years = days / Expiry::DAYS_PER_YEAR;
        let forward = self.spot * ((self.rates.rate(days) - self.carry_yield) * years).exp();
        self.surface.at((strike / forward).ln(), years).vol
    }
}

/// One contract, with spot and the date it is valued on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolQuery {
    pub strike: f64,
    pub expiry: Expiry,
    pub spot: f64,
    pub at: NaiveDate,
}

impl VolQuery {
    /// Days to expiry from today.
    fn days_today(&self, vols: &dyn ImpliedVols) -> f64 {
        self.expiry.days_from(vols.today()) as f64
    }

    /// Days to expiry from the valuation date.
    fn days_left(&self) -> f64 {
        self.expiry.days_from(self.at) as f64
    }
}

/// A model's vol for one contract.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegVol {
    pub vol: f64,
    /// The model gave less than [`MIN_VOL`], or no number at all.
    pub floored: bool,
}

impl LegVol {
    fn new(raw: f64) -> Self {
        if raw.is_finite() && raw >= MIN_VOL {
            Self {
                vol: raw,
                floored: false,
            }
        } else {
            Self {
                vol: MIN_VOL,
                floored: true,
            }
        }
    }
}

/// How a surviving leg's implied vol moves with spot and time.
pub trait VolDynamics {
    fn vol(&self, query: &VolQuery, vols: &dyn ImpliedVols) -> LegVol;
}

/// Each contract keeps today's vol.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StickyStrike;

impl VolDynamics for StickyStrike {
    fn vol(&self, q: &VolQuery, vols: &dyn ImpliedVols) -> LegVol {
        LegVol::new(vols.vol(q.strike, q.days_today(vols)))
    }
}

/// Today's vol at the same strike-to-spot ratio.
fn moneyness_vol(q: &VolQuery, vols: &dyn ImpliedVols) -> f64 {
    vols.vol(q.strike * vols.spot() / q.spot, q.days_today(vols))
}

/// The smile travels with spot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StickyMoneyness;

impl VolDynamics for StickyMoneyness {
    fn vol(&self, q: &VolQuery, vols: &dyn ImpliedVols) -> LegVol {
        LegVol::new(moneyness_vol(q, vols))
    }
}

/// The smile travels with spot and its level moves by β(τ)·ln(S / S₀), with
/// β(τ) = `beta_30_days`·√(30 / τ) and τ the days left at the valuation
/// date (at least one): shorter tenors move more. Negative for equities,
/// strongly positive for volatility ETPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotVolBeta {
    pub beta_30_days: f64,
}

impl SpotVolBeta {
    pub fn beta(&self, days: f64) -> f64 {
        self.beta_30_days * (30.0 / days.max(1.0)).sqrt()
    }
}

impl VolDynamics for SpotVolBeta {
    fn vol(&self, q: &VolQuery, vols: &dyn ImpliedVols) -> LegVol {
        let shift = self.beta(q.days_left()) * (q.spot / vols.spot()).ln();
        LegVol::new(moneyness_vol(q, vols) + shift)
    }
}

/// As time passes a contract's vol rolls along today's term structure to its
/// new, shorter tenor, at the same strike.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TermRoll;

impl VolDynamics for TermRoll {
    fn vol(&self, q: &VolQuery, vols: &dyn ImpliedVols) -> LegVol {
        LegVol::new(vols.vol(q.strike, q.days_left().max(0.0)))
    }
}

/// Today's vol plus an offset per expiry, in vol (0.05 is five points).
/// Expiries without one keep today's vol.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Manual {
    pub offsets: BTreeMap<Expiry, f64>,
}

impl VolDynamics for Manual {
    fn vol(&self, q: &VolQuery, vols: &dyn ImpliedVols) -> LegVol {
        let offset = self.offsets.get(&q.expiry).copied().unwrap_or(0.0);
        LegVol::new(vols.vol(q.strike, q.days_today(vols)) + offset)
    }
}
