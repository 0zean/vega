//! Baseline statistics of a live chain: ATM implied vol per expiry, the
//! 30-day constant-maturity IV, and the expected move, as the chain drawer
//! and the snapshot archive show them.
//!
//! There are two ways to an expiry's ATM vol, and every figure says which
//! it came by ([`AtmSource`], [`Baseline::iv_method`]):
//!
//! - [`baseline`], the first method: a European (Black-76) vol solved from
//!   the two quotes around a forward built from spot and a rate and carry
//!   the caller assumes. On American options with a real carry it misreads
//!   the forward and the early-exercise value: on a chain made at σ = 1.00
//!   with a 30% borrow cost it reads 0.925 to 1.102 as spot moves between
//!   strikes.
//! - [`baseline_on`], the second: the market model's own surface, read at
//!   the forward the chain implies, fitted to American vols on the implied
//!   carry. It reads 1.00 on that chain wherever spot sits.

use serde::Serialize;
use vega_domain::{ChainSnapshot, Expiry, Right, Stat, Strike, TimeDelta, market_date};
use vega_quant::implied_vol::implied_vol;

use crate::market::{MarketModel, SurfaceQuality};
use crate::stats::{ExpectedMove, NO_ATM_QUOTE, NO_SUCH_EXPIRY, expected_move};

/// Reason code: the expiry is today or past, so it has no time value to
/// imply a vol from.
pub const EXPIRED: &str = "expired";
/// Reason code: an ATM mid has no implied vol (below intrinsic, or above
/// the most the option can be worth).
pub const NO_IMPLIED_VOL: &str = "no_implied_vol";
/// Reason code: no expiry has an ATM implied vol.
pub const NO_ATM_IV: &str = "no_atm_iv";

/// [`Baseline::iv_method`] of [`baseline`]: quotes around an assumed
/// forward, solved as European.
pub const IV_METHOD_QUOTES: u8 = 1;
/// [`Baseline::iv_method`] of [`baseline_on`]: the market model's surface.
pub const IV_METHOD_MODEL: u8 = 2;

/// Where one expiry's ATM vol came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AtmSource {
    /// The two quotes around a forward on an assumed rate and carry.
    Quotes,
    /// The market model's surface at the implied forward.
    Surface,
    /// The expiry is not on the surface, so its two quotes around the
    /// forward on its own implied carry: flagged wherever it is shown.
    QuotesOnImpliedCarry,
}

/// The constant maturity the headline IV is quoted at.
pub const CONSTANT_MATURITY_DAYS: i64 = 30;

/// Rates the forward is built from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rates {
    /// Continuously compounded risk-free rate.
    pub rate: f64,
    /// Continuously compounded dividend or borrow yield.
    pub carry_yield: f64,
}

/// An expiry's at-the-money implied vol.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AtmIv {
    /// The forward the vol is read at.
    pub forward: f64,
    pub vol: f64,
}

/// Calendar days from the chain's New York date to `expiry`.
pub fn days_to(chain: &ChainSnapshot, expiry: Expiry) -> i64 {
    expiry.days_from(market_date(chain.as_of()))
}

/// The ATM implied vol of `expiry`, interpolated linearly in strike at the
/// forward.
///
/// It reads the out-of-the-money side: the put at the highest strike at or
/// below the forward, and the call at the lowest strike at or above it.
/// Where the forward is a listed strike, both are that strike and the vol is
/// the mean of the two. Each needs a fresh two-sided mid, or the result is
/// `NO_ATM_QUOTE`, as it is when the forward lies outside the strikes.
pub fn atm_iv(
    chain: &ChainSnapshot,
    expiry: Expiry,
    rates: Rates,
    stale_after: TimeDelta,
) -> Stat<AtmIv> {
    let Some(slice) = chain.slice(expiry) else {
        return Stat::unavailable(NO_SUCH_EXPIRY);
    };
    let years = expiry.years_from(chain.as_of());
    if years <= 0.0 {
        return Stat::unavailable(EXPIRED);
    }
    let forward = chain.spot().as_f64() * ((rates.rate - rates.carry_yield) * years).exp();
    let discount = (-rates.rate * years).exp();

    let below = slice
        .puts()
        .strikes()
        .filter(|k| k.as_f64() <= forward)
        .last();
    let above = slice.calls().strikes().find(|k| k.as_f64() >= forward);
    let (Some(low), Some(high)) = (below, above) else {
        return Stat::unavailable(NO_ATM_QUOTE);
    };

    let vol_at = |right: Right, strike: Strike| -> Result<f64, &'static str> {
        let row = slice.side(right).get(strike).ok_or(NO_ATM_QUOTE)?;
        let mid = row
            .quote
            .mark(chain.as_of(), stale_after)
            .value()
            .copied()
            .ok_or(NO_ATM_QUOTE)?;
        implied_vol(
            right,
            mid.as_f64(),
            forward,
            strike.as_f64(),
            years,
            discount,
        )
        .map_err(|_| NO_IMPLIED_VOL)
    };
    let vols = vol_at(Right::Put, low).and_then(|put| Ok((put, vol_at(Right::Call, high)?)));
    let (put_vol, call_vol) = match vols {
        Ok(pair) => pair,
        Err(reason) => return Stat::unavailable(reason),
    };

    let vol = if low == high {
        0.5 * (put_vol + call_vol)
    } else {
        let (k_low, k_high) = (low.as_f64(), high.as_f64());
        put_vol + (forward - k_low) / (k_high - k_low) * (call_vol - put_vol)
    };
    Stat::Value(AtmIv { forward, vol })
}

/// The vol at `target_days`, from vols at listed maturities, interpolated
/// linearly in total variance (σ²·t) against time.
///
/// `points` are (days, vol) in any order; maturities of zero days or fewer
/// are ignored. Outside the listed maturities the nearest one's vol is used
/// unchanged. With no usable point the result is `NO_ATM_IV`.
pub fn constant_maturity_iv(points: &[(i64, f64)], target_days: i64) -> Stat<f64> {
    let mut points: Vec<(i64, f64)> = points.iter().copied().filter(|(d, _)| *d > 0).collect();
    points.sort_by_key(|(d, _)| *d);
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return Stat::unavailable(NO_ATM_IV);
    };
    if target_days <= first.0 {
        return Stat::Value(first.1);
    }
    if target_days >= last.0 {
        return Stat::Value(last.1);
    }
    let after = points
        .iter()
        .position(|(d, _)| *d >= target_days)
        .expect("the target is inside the listed maturities");
    let ((d1, v1), (d2, v2)) = (points[after - 1], points[after]);
    let variance = |days: i64, vol: f64| vol * vol * days as f64;
    let (w1, w2) = (variance(d1, v1), variance(d2, v2));
    let w = w1 + (target_days - d1) as f64 / (d2 - d1) as f64 * (w2 - w1);
    Stat::Value((w / target_days as f64).sqrt())
}

/// One expiry's baseline figures.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpiryBaseline {
    pub expiry: Expiry,
    /// Calendar days from the chain's date.
    pub days: i64,
    pub atm_iv: Stat<AtmIv>,
    /// How `atm_iv` was reached.
    pub source: AtmSource,
    pub expected_move: Stat<ExpectedMove>,
}

/// A chain's baseline figures.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Baseline {
    /// In expiry order.
    pub expiries: Vec<ExpiryBaseline>,
    /// The 30-day constant-maturity IV, from every expiry's ATM IV.
    pub iv30: Stat<f64>,
    /// [`IV_METHOD_QUOTES`] or [`IV_METHOD_MODEL`]. Figures of different
    /// methods are not comparable, so a history ranks within one.
    pub iv_method: u8,
}

/// Every baseline figure of `chain`.
pub fn baseline(chain: &ChainSnapshot, rates: Rates, stale_after: TimeDelta) -> Baseline {
    let expiries: Vec<ExpiryBaseline> = chain
        .expiries()
        .map(|expiry| ExpiryBaseline {
            expiry,
            days: days_to(chain, expiry),
            atm_iv: atm_iv(chain, expiry, rates, stale_after),
            source: AtmSource::Quotes,
            expected_move: expected_move(chain, expiry, stale_after),
        })
        .collect();
    finish(expiries, IV_METHOD_QUOTES)
}

/// Every baseline figure of `chain`, on its market model: each expiry's
/// ATM vol is the surface's at that expiry's implied forward. An expiry the
/// surface does not hold takes [`atm_iv`] on the model's rate and that
/// expiry's implied carry instead, and says so in its `source`.
pub fn baseline_on(chain: &ChainSnapshot, model: &MarketModel, stale_after: TimeDelta) -> Baseline {
    let expiries: Vec<ExpiryBaseline> = chain
        .expiries()
        .map(|expiry| {
            let days = days_to(chain, expiry);
            let held = model.expiries().iter().find(|e| e.expiry == expiry);
            let (atm_iv, source) = match held {
                Some(e)
                    if expiry.years_from(chain.as_of()) > 0.0
                        && e.quality != SurfaceQuality::Missing =>
                {
                    let years = expiry.years_from(chain.as_of());
                    let vol = model.surface().at(0.0, years).vol;
                    (
                        Stat::Value(AtmIv {
                            forward: e.forward,
                            vol,
                        }),
                        AtmSource::Surface,
                    )
                }
                _ => {
                    let rates = Rates {
                        rate: model.rates().rate(days as f64),
                        carry_yield: held
                            .and_then(|e| e.carry_yield.value().copied())
                            .unwrap_or(0.0),
                    };
                    (
                        atm_iv(chain, expiry, rates, stale_after),
                        AtmSource::QuotesOnImpliedCarry,
                    )
                }
            };
            ExpiryBaseline {
                expiry,
                days,
                atm_iv,
                source,
                expected_move: expected_move(chain, expiry, stale_after),
            }
        })
        .collect();
    finish(expiries, IV_METHOD_MODEL)
}

fn finish(expiries: Vec<ExpiryBaseline>, iv_method: u8) -> Baseline {
    let points: Vec<(i64, f64)> = expiries
        .iter()
        .filter_map(|e| Some((e.days, e.atm_iv.value()?.vol)))
        .collect();
    Baseline {
        iv30: constant_maturity_iv(&points, CONSTANT_MATURITY_DAYS),
        expiries,
        iv_method,
    }
}
