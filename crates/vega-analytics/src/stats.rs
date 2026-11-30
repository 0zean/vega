//! Baseline statistics (L0): what other platforms show, kept for
//! comparability. Everything is closed form, so the same inputs always give
//! bitwise-identical results.
//!
//! The distribution here is the lognormal centred on the forward; working
//! out the forward and ATM vol from a live chain is a later unit's job, so
//! callers pass them in.

use vega_domain::{ChainSnapshot, Decimal, Expiry, Price, Right, Stat, Strike, TimeDelta};
pub use vega_quant::lognormal::{Lognormal, LognormalError};
/// Φ, the standard normal cdf.
pub use vega_quant::normal::cdf as normal_cdf;

use crate::distribution::TerminalDistribution;
use crate::payoff::ExpiryPayoff;

/// Reason code: the chain has no slice for the requested expiry.
pub const NO_SUCH_EXPIRY: &str = "no_such_expiry";
/// Reason code: the ATM call or put lacks a fresh two-sided quote.
pub const NO_ATM_QUOTE: &str = "no_atm_quote";
/// Reason code: a strangle strike is missing or lacks a fresh two-sided quote.
pub const NO_STRANGLE_QUOTE: &str = "no_strangle_quote";

/// Probability that profit and loss on the distribution's date is strictly
/// positive.
///
/// `breakevens` must be every zero of `pnl_at`, ascending; between two
/// neighbouring ones the sign cannot change, so one test point per interval
/// decides it and the probability of each profitable interval is exact.
pub fn probability_of_profit(
    breakevens: &[f64],
    pnl_at: impl Fn(f64) -> f64,
    distribution: &(impl TerminalDistribution + ?Sized),
) -> f64 {
    let Some((&first, &last)) = breakevens.first().zip(breakevens.last()) else {
        // One sign everywhere: test at the mean.
        return if pnl_at(distribution.mean()) > 0.0 {
            1.0
        } else {
            0.0
        };
    };
    let mut pop = 0.0;
    if pnl_at(0.5 * first) > 0.0 {
        pop += distribution.cdf(first);
    }
    for pair in breakevens.windows(2) {
        let (low, high) = (pair[0], pair[1]);
        if pnl_at(0.5 * (low + high)) > 0.0 {
            pop += distribution.cdf(high) - distribution.cdf(low);
        }
    }
    if pnl_at(2.0 * last) > 0.0 {
        pop += distribution.sf(last);
    }
    pop
}

/// Probability of profit at expiry for a single-expiry payoff, using its
/// exact breakevens.
pub fn pop_at_expiry(
    payoff: &ExpiryPayoff,
    distribution: &(impl TerminalDistribution + ?Sized),
) -> f64 {
    let breakevens: Vec<f64> = payoff
        .breakevens()
        .iter()
        .map(|b| f64::try_from(*b).expect("a breakeven fits in an f64"))
        .collect();
    let pnl_at = |spot: f64| match Decimal::try_from(spot) {
        Ok(spot) => payoff.pnl_at(spot).as_f64(),
        Err(_) => f64::NAN,
    };
    probability_of_profit(&breakevens, pnl_at, distribution)
}

/// The market-implied expected move, by tastytrade's published formula.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ExpectedMove {
    /// The listed strike nearest spot, on both calls and puts.
    pub atm_strike: Strike,
    /// 0.6 × ATM straddle + 0.3 × first OTM strangle + 0.1 × second OTM
    /// strangle, from mids, per share.
    pub amount: Price,
}

/// The expected move to `expiry`, from fresh two-sided mids.
///
/// The ATM strike is the one nearest spot listed for both rights (the lower
/// one on a tie). The strangles use the next listed call strikes above it and
/// put strikes below it. A quote counts if it is two-sided and no older than
/// `stale_after` at the chain's as-of time.
pub fn expected_move(
    chain: &ChainSnapshot,
    expiry: Expiry,
    stale_after: TimeDelta,
) -> Stat<ExpectedMove> {
    let Some(slice) = chain.slice(expiry) else {
        return Stat::unavailable(NO_SUCH_EXPIRY);
    };
    let spot = chain.spot().value();
    let call_strikes: Vec<Strike> = slice.calls().strikes().collect();
    let put_strikes: Vec<Strike> = slice.puts().strikes().collect();

    let atm = call_strikes
        .iter()
        .filter(|strike| put_strikes.binary_search(strike).is_ok())
        .min_by_key(|strike| ((strike.value() - spot).abs(), **strike))
        .copied();
    let Some(atm) = atm else {
        return Stat::unavailable(NO_ATM_QUOTE);
    };

    let mid = |right: Right, strike: Strike| -> Option<Decimal> {
        let row = slice.side(right).get(strike)?;
        row.quote
            .mark(chain.as_of(), stale_after)
            .value()
            .map(Price::value)
    };
    let (Some(atm_call), Some(atm_put)) = (mid(Right::Call, atm), mid(Right::Put, atm)) else {
        return Stat::unavailable(NO_ATM_QUOTE);
    };

    let calls_above = call_strikes.iter().filter(|s| **s > atm);
    let puts_below = put_strikes.iter().rev().filter(|s| **s < atm);
    let strangles: Vec<Option<Decimal>> = calls_above
        .zip(puts_below)
        .take(2)
        .map(|(&call, &put)| Some(mid(Right::Call, call)? + mid(Right::Put, put)?))
        .collect();
    let [Some(first), Some(second)] = strangles[..] else {
        return Stat::unavailable(NO_STRANGLE_QUOTE);
    };

    let weight = |tenths: i64| Decimal::new(tenths, 1);
    let amount = weight(6) * (atm_call + atm_put) + weight(3) * first + weight(1) * second;
    Stat::Value(ExpectedMove {
        atm_strike: atm,
        amount: Price::new(amount).expect("a weighted sum of mids is non-negative"),
    })
}
