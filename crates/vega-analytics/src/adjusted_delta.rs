//! Delta adjusted for implied vol moving with spot (docs/DESIGN.md
//! section 8.2).
//!
//! `Δ_adj = Δ_BS + Vega × c`, where `c` is the expected change in implied
//! vol per $1 move in the underlying. Black-Scholes delta holds vol fixed;
//! when vol moves with spot, a position's dollar exposure is its delta plus
//! its vega times that move. For equities `c` is negative and the
//! adjustment lowers call deltas; for volatility ETPs it is positive, so a
//! Black-Scholes delta-neutral UVXY position is not neutral.
//!
//! **Tenor.** Front-month vol moves more than back-month. With
//! [`Scaling::TenorScaled`] each expiry's vega is multiplied by
//! `c · √(30 / days)`, so `c` is the response at the 30-day tenor, as the
//! scenario grid's shocks are (M5-01). This is the time dependence of Hull
//! and White's (2017) minimum-variance delta, whose vol response falls with
//! the square root of time to expiry, with their dependence on moneyness
//! left out.
//!
//! **Estimate.** What is fitted per underlying, on its own daily history,
//! is β: the least-squares slope, through the origin, of each day's change
//! in implied vol on the same day's relative change in spot, ΔS / S, as
//! Hull and White fit it. Per dollar the response is then `c = β / spot`
//! at today's spot ([`SpotVol::relative`]). A slope fitted per dollar
//! instead is an average over whatever prices the history passed through:
//! for an underlying that has halved, it is the response at a price long
//! gone. β is also the spot-vol beta of [`SpotVolBeta`], whose vol moves by
//! β·ln(S / S₀): one number serves both ([`SpotVolFit::dynamics`]).
//!
//! Spot must be split adjusted (M3-04), or a reverse split reads as a huge
//! move with no vol response. A short history is shrunk toward zero by
//! `n / (n + 60)`, with `n` the number of daily changes, so 60 days of
//! evidence count half.

use vega_domain::NaiveDate;

use crate::dynamics::SpotVolBeta;
use crate::multi_expiry::{GreeksByExpiry, TENOR_WEIGHT_DAYS};

/// The `n` at which a fitted coefficient is shrunk by half.
pub const SHRINKAGE_DAYS: f64 = 60.0;

/// How the coefficient applies across expiries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scaling {
    /// The same response at every tenor.
    Uniform,
    /// The response at 30 days, scaled by `√(30 / days)` for each expiry.
    TenorScaled,
}

/// The expected implied-vol response to spot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotVol {
    /// Change in implied vol (1.00 is 100 points) per $1 rise in spot.
    pub per_dollar: f64,
    pub scaling: Scaling,
}

impl SpotVol {
    /// The response per dollar at `spot` of a response `beta` to a relative
    /// move: the change in implied vol for a rise of 100% in spot.
    pub fn relative(beta: f64, spot: f64, scaling: Scaling) -> Self {
        Self {
            per_dollar: beta / spot,
            scaling,
        }
    }

    /// The vol response for an expiry `days` away.
    pub fn at(&self, days: i64) -> f64 {
        match self.scaling {
            Scaling::Uniform => self.per_dollar,
            Scaling::TenorScaled => self.per_dollar * (TENOR_WEIGHT_DAYS / days as f64).sqrt(),
        }
    }
}

/// Black-Scholes and adjusted delta side by side, in shares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Deltas {
    pub black_scholes: f64,
    pub adjusted: f64,
}

/// The position's adjusted delta: its net delta plus, for each expiry still
/// alive, its vega times the vol response at that expiry.
pub fn adjusted_delta(greeks: &GreeksByExpiry, response: &SpotVol) -> Deltas {
    let black_scholes = greeks.net.delta_shares;
    let adjustment: f64 = greeks
        .by_expiry
        .iter()
        .filter(|e| e.days > 0)
        // Vega per point is per 0.01 of vol; the response is in vol.
        .map(|e| e.greeks.vega_per_point * 100.0 * response.at(e.days))
        .sum();
    Deltas {
        black_scholes,
        adjusted: black_scholes + adjustment,
    }
}

/// The weight a fit on `n` daily changes keeps: `n / (n + 60)`.
pub fn shrinkage(n: usize) -> f64 {
    let n = n as f64;
    n / (n + SHRINKAGE_DAYS)
}

/// Why no coefficient can be fitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FitError {
    #[error("spot and implied vol histories differ in length")]
    Mismatched,
    #[error("a spot or implied vol in the history is not a finite positive number")]
    BadValue,
    #[error("spot never moved, so its effect on vol cannot be measured")]
    NoMoves,
}

/// A fitted spot-vol response, in relative terms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotVolFit {
    /// The least-squares slope of the change in vol on ΔS / S, before
    /// shrinkage.
    pub raw: f64,
    /// Daily changes used.
    pub changes: usize,
    /// `changes / (changes + 60)`.
    pub weight: f64,
    /// `raw × weight`: what to use. The change in implied vol for a rise
    /// of 100% in spot.
    pub beta: f64,
}

impl SpotVolFit {
    /// The response per dollar with spot at `spot`: β / spot.
    pub fn per_dollar(&self, spot: f64) -> f64 {
        self.beta / spot
    }

    /// The response to use in an adjusted delta with spot at `spot`.
    pub fn response(&self, spot: f64, scaling: Scaling) -> SpotVol {
        SpotVol::relative(self.beta, spot, scaling)
    }

    /// The spot-vol beta dynamics with this β at 30 days: their default.
    pub fn dynamics(&self) -> SpotVolBeta {
        SpotVolBeta {
            beta_30_days: self.beta,
        }
    }
}

/// Fits β on daily closes of split-adjusted spot and the same days'
/// implied vol (in vol, 1.00 is 100 points), oldest first.
pub fn fit(spots: &[f64], vols: &[f64]) -> Result<SpotVolFit, FitError> {
    if spots.len() != vols.len() {
        return Err(FitError::Mismatched);
    }
    if spots
        .iter()
        .chain(vols)
        .any(|x| !(x.is_finite() && *x > 0.0))
    {
        return Err(FitError::BadValue);
    }
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (s, v) in spots.windows(2).zip(vols.windows(2)) {
        let (ds, dv) = ((s[1] - s[0]) / s[0], v[1] - v[0]);
        sxy += ds * dv;
        sxx += ds * ds;
    }
    if sxx == 0.0 {
        return Err(FitError::NoMoves);
    }
    let changes = spots.len().saturating_sub(1);
    let raw = sxy / sxx;
    let weight = shrinkage(changes);
    Ok(SpotVolFit {
        raw,
        changes,
        weight,
        beta: raw * weight,
    })
}

/// Fits β from two dated series, each ascending: the underlying's
/// split-adjusted daily closes, and its 30-day implied vol on the days one
/// was recorded (`None` where a day's chain had none). Only days in both
/// are used, and each change is from one such day to the next, however
/// many days lie between.
pub fn fit_dated(
    closes: &[(NaiveDate, f64)],
    vols: &[(NaiveDate, Option<f64>)],
) -> Result<SpotVolFit, FitError> {
    let (mut spots, mut ivs) = (Vec::new(), Vec::new());
    let mut close = closes.iter().peekable();
    for &(day, vol) in vols {
        let Some(vol) = vol else { continue };
        while close.next_if(|(d, _)| *d < day).is_some() {}
        if let Some(&&(d, spot)) = close.peek()
            && d == day
        {
            spots.push(spot);
            ivs.push(vol);
        }
    }
    fit(&spots, &ivs)
}
