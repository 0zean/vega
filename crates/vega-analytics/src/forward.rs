//! The implied forward of each expiry, and the carry yield behind it.
//!
//! For American options put-call parity is only an inequality, so the carry
//! cannot be read off `C − P`. Instead, for each near-the-money put-call
//! pair it is the carry yield q at which the call's and the put's American
//! implied vols agree. Raising q lowers the call's value and raises the
//! put's at any vol, so the call's implied vol rises and the put's falls:
//! their gap is monotone in q and has one root. The expiry's carry is the
//! median of its pairs' roots, so one bad quote cannot move it.
//!
//! The carry absorbs dividends and the cost of borrowing the shares; a
//! hard-to-borrow name like UVXY shows a large positive q, and a forward
//! below what spot and the rate alone would give.

use serde::Serialize;
use vega_domain::{ChainSnapshot, Expiry, QuoteQuality, Right, Stat, TimeDelta, market_date};
use vega_quant::american;
use vega_quant::black::Market;
use vega_quant::implied_vol::ImpliedVolError;
use vega_quant::rates::RateCurve;
use vega_quant::roots;

use crate::baseline::days_to;

/// Reason code: fewer than [`MIN_PAIRS`] pairs had a carry.
pub const TOO_FEW_PAIRS: &str = "too_few_pairs";

/// Pairs nearest the forward that are tried per expiry.
pub const PAIRS: usize = 6;
/// Pairs that must each yield a carry for the expiry to have one.
pub const MIN_PAIRS: usize = 3;

/// Tree steps for the implied vols the carry is solved from.
pub const STEPS: u32 = 201;

/// Carry yields searched, as a yield per year.
const CARRY_RANGE: (f64, f64) = (-5.0, 5.0);
/// A pair's carry is found to this.
const CARRY_TOLERANCE: f64 = 1e-6;
/// Evaluations of one pair's vol gap allowed.
const MAX_GAP_EVALUATIONS: u32 = 60;

/// An expiry's forward and the carry yield implied by its quotes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpiryForward {
    pub expiry: Expiry,
    /// Calendar days from the chain's New York date.
    pub days: i64,
    /// The risk-free rate to this expiry, from the curve.
    pub rate: f64,
    /// Dividends less borrow cost as a continuous yield, or why there is
    /// none.
    pub carry_yield: Stat<f64>,
    /// spot · e^((r − q)·t) with the implied q; spot · e^(r·t) when there
    /// is none.
    pub forward: f64,
    /// True when the forward assumes no carry because none could be
    /// implied.
    pub assumed: bool,
    /// Pairs whose carry entered the median.
    pub pairs: usize,
}

/// The implied forward of every expiry of `chain`, in expiry order.
pub fn implied_forwards(
    chain: &ChainSnapshot,
    curve: &RateCurve,
    stale_after: TimeDelta,
) -> Vec<ExpiryForward> {
    chain
        .expiries()
        .map(|expiry| implied_forward(chain, expiry, curve, stale_after))
        .collect()
}

/// One expiry's implied forward.
pub fn implied_forward(
    chain: &ChainSnapshot,
    expiry: Expiry,
    curve: &RateCurve,
    stale_after: TimeDelta,
) -> ExpiryForward {
    let days = days_to(chain, expiry);
    let rate = curve.rate(days as f64);
    let years = expiry.year_fraction(market_date(chain.as_of()));
    let spot = chain.spot().as_f64();
    let assumed = |reason: &str| ExpiryForward {
        expiry,
        days,
        rate,
        carry_yield: Stat::unavailable(reason),
        forward: spot * (rate * years.max(0.0)).exp(),
        assumed: true,
        pairs: 0,
    };
    if years <= 0.0 {
        return assumed(TOO_FEW_PAIRS);
    }

    let pairs = pairs(chain, expiry, stale_after);
    // Centre on the European parity forward of each pair, a guess that
    // ignores early exercise: K + e^(rt)·(C − P). The median is robust.
    let growth = (rate * years).exp();
    let guesses: Vec<f64> = pairs
        .iter()
        .map(|p| p.strike + growth * (p.call - p.put))
        .filter(|f| *f > 0.0)
        .collect();
    let Some(centre) = median(guesses) else {
        return assumed(TOO_FEW_PAIRS);
    };
    let first_guess = rate - (centre / spot).ln() / years;

    let mut nearest = pairs;
    nearest.sort_by(|a, b| {
        (a.strike - centre)
            .abs()
            .total_cmp(&(b.strike - centre).abs())
    });
    nearest.truncate(PAIRS);

    let carries: Vec<f64> = nearest
        .iter()
        .filter_map(|pair| pair_carry(pair, spot, rate, years, first_guess))
        .collect();
    if carries.len() < MIN_PAIRS {
        return assumed(TOO_FEW_PAIRS);
    }
    let used = carries.len();
    let q = median(carries).expect("at least three carries");
    ExpiryForward {
        expiry,
        days,
        rate,
        carry_yield: Stat::Value(q),
        forward: spot * ((rate - q) * years).exp(),
        assumed: false,
        pairs: used,
    }
}

/// A call and a put at one strike, both quoted on both sides and fresh.
#[derive(Debug, Clone, Copy)]
struct Pair {
    strike: f64,
    call: f64,
    put: f64,
}

fn pairs(chain: &ChainSnapshot, expiry: Expiry, stale_after: TimeDelta) -> Vec<Pair> {
    let Some(slice) = chain.slice(expiry) else {
        return Vec::new();
    };
    let as_of = chain.as_of();
    let fresh = |q: &vega_domain::Quote| q.quality(as_of, stale_after) == QuoteQuality::TwoSided;
    slice
        .calls()
        .rows()
        .filter(|call| fresh(&call.quote))
        .filter_map(|call| {
            let strike = call.contract.strike;
            let put = slice.puts().get(strike).filter(|p| fresh(&p.quote))?;
            Some(Pair {
                strike: strike.as_f64(),
                call: call.quote.mid().as_f64(),
                put: put.quote.mid().as_f64(),
            })
        })
        .collect()
}

/// The carry at which the pair's call and put have the same American
/// implied vol, or `None` if the pair has no such carry.
fn pair_carry(pair: &Pair, spot: f64, rate: f64, years: f64, guess: f64) -> Option<f64> {
    // A price at or below what no volatility gives says the carry is too
    // extreme for that side: too low for the call (it is worth more than
    // the quote even at no vol) and too high for the put. Those count as a
    // gap of the right sign, so the bracket still closes.
    const FAR: f64 = 1e3;
    let gap = |q: f64| -> Option<f64> {
        let market = Market {
            spot,
            rate,
            carry_yield: q,
        };
        let vol =
            |right, price| american::implied_vol(right, price, &market, pair.strike, years, STEPS);
        let call = match vol(Right::Call, pair.call) {
            Ok(s) => s.vol,
            Err(ImpliedVolError::NoTimeValue) => -FAR,
            Err(_) => return None,
        };
        let put = match vol(Right::Put, pair.put) {
            Ok(s) => s.vol,
            Err(ImpliedVolError::NoTimeValue) => FAR,
            Err(_) => return None,
        };
        Some(call - put)
    };

    // Bracket from the parity guess outward, doubling.
    let guess = guess.clamp(CARRY_RANGE.0, CARRY_RANGE.1);
    let mut width = 0.02;
    let (mut low, mut high) = (guess - width, guess + width);
    let (mut f_low, mut f_high) = (gap(low)?, gap(high)?);
    while f_low > 0.0 || f_high < 0.0 {
        width *= 2.0;
        if f_low > 0.0 {
            if low <= CARRY_RANGE.0 {
                return None;
            }
            low = (guess - width).max(CARRY_RANGE.0);
            f_low = gap(low)?;
        }
        if f_high < 0.0 {
            if high >= CARRY_RANGE.1 {
                return None;
            }
            high = (guess + width).min(CARRY_RANGE.1);
            f_high = gap(high)?;
        }
    }
    let mut failed = false;
    let mut f = |q: f64| {
        gap(q).unwrap_or_else(|| {
            failed = true;
            0.0
        })
    };
    let q = roots::brent(
        &mut f,
        (low, f_low),
        (high, f_high),
        1e-10,
        CARRY_TOLERANCE,
        MAX_GAP_EVALUATIONS,
    )?;
    (!failed).then_some(q)
}

/// Carry yields by tenor: each expiry's implied carry (zero where it was
/// assumed), linear in calendar days between expiries and flat beyond them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CarryCurve {
    /// (days, carry yield), days ascending; never empty.
    points: Vec<(f64, f64)>,
}

impl CarryCurve {
    /// One carry yield at every tenor.
    pub fn flat(carry_yield: f64) -> Self {
        Self {
            points: vec![(0.0, carry_yield)],
        }
    }

    /// From implied forwards; expiries already past are left out.
    pub fn of(forwards: &[ExpiryForward]) -> Self {
        let mut points: Vec<(f64, f64)> = forwards
            .iter()
            .filter(|f| f.days > 0)
            .map(|f| (f.days as f64, f.carry_yield.value().copied().unwrap_or(0.0)))
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        if points.is_empty() {
            points.push((0.0, 0.0));
        }
        Self { points }
    }

    /// The carry yield to a tenor of `days`.
    pub fn at(&self, days: f64) -> f64 {
        let (first, last) = (self.points[0], self.points[self.points.len() - 1]);
        if days <= first.0 {
            return first.1;
        }
        if days >= last.0 {
            return last.1;
        }
        let i = self.points.partition_point(|&(d, _)| d <= days);
        let ((d1, q1), (d2, q2)) = (self.points[i - 1], self.points[i]);
        q1 + (days - d1) / (d2 - d1) * (q2 - q1)
    }
}

/// The median, or `None` for no values.
fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[mid]
    } else {
        0.5 * (values[mid - 1] + values[mid])
    })
}
