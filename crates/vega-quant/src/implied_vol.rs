//! Implied volatility of a European option: the volatility at which
//! [`black76`](crate::black::black76) reproduces a given price.

use std::f64::consts::PI;

use vega_domain::Right;

use crate::normal;

/// Hard ceiling on pricer evaluations per solve.
pub const MAX_EVALUATIONS: u32 = 64;

/// Volatilities outside this range are not searched.
const VOL_FLOOR: f64 = 1e-9;
const VOL_CEILING: f64 = 1e3;

/// Why a price has no implied volatility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImpliedVolError {
    #[error("price is below intrinsic value")]
    BelowIntrinsic,
    #[error("price is at or above the most the option can be worth")]
    AboveUpperBound,
    #[error("price equals intrinsic value, so any volatility near zero fits")]
    NoTimeValue,
    #[error("no time to expiry")]
    Expired,
    #[error("inputs must be finite, with positive forward, strike and discount")]
    InvalidInput,
    #[error("did not converge within the evaluation budget")]
    NoConvergence,
}

/// A solved volatility and what it cost to find.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Solution {
    pub vol: f64,
    /// Pricer evaluations used. Never more than [`MAX_EVALUATIONS`].
    pub evaluations: u32,
}

/// The volatility implied by `price`.
pub fn implied_vol(
    right: Right,
    price: f64,
    forward: f64,
    strike: f64,
    years: f64,
    discount: f64,
) -> Result<f64, ImpliedVolError> {
    solve(right, price, forward, strike, years, discount).map(|solution| solution.vol)
}

/// As [`implied_vol`], also reporting the number of pricer evaluations.
pub fn solve(
    right: Right,
    price: f64,
    forward: f64,
    strike: f64,
    years: f64,
    discount: f64,
) -> Result<Solution, ImpliedVolError> {
    let inputs = [price, forward, strike, years, discount];
    if inputs.iter().any(|x| !x.is_finite()) || forward <= 0.0 || strike <= 0.0 || discount <= 0.0 {
        return Err(ImpliedVolError::InvalidInput);
    }
    if years <= 0.0 {
        return Err(ImpliedVolError::Expired);
    }

    let (intrinsic, upper) = match right {
        Right::Call => (discount * (forward - strike).max(0.0), discount * forward),
        Right::Put => (discount * (strike - forward).max(0.0), discount * strike),
    };
    if price >= upper {
        return Err(ImpliedVolError::AboveUpperBound);
    }
    if price < intrinsic {
        return Err(ImpliedVolError::BelowIntrinsic);
    }
    // Solve for the out-of-the-money option with the same strike. By put-call
    // parity it has the same volatility and its whole value is time value, so
    // nothing is lost to the intrinsic part when prices are compared.
    let target = price - intrinsic;
    if target <= 0.0 {
        return Err(ImpliedVolError::NoTimeValue);
    }
    let call_is_otm = strike >= forward;

    let root_t = years.sqrt();
    let log_moneyness = (forward / strike).ln();
    // Value and vega of the out-of-the-money option, in one evaluation, plus
    // the rounding noise in that value. The value is a difference of two
    // products, so its noise scales with their size, not with the result.
    let evaluate = |vol: f64| -> (f64, f64, f64) {
        let sd = vol * root_t;
        let d1 = (log_moneyness + 0.5 * sd * sd) / sd;
        let d2 = d1 - sd;
        let (long, short) = if call_is_otm {
            (forward * normal::cdf(d1), strike * normal::cdf(d2))
        } else {
            (strike * normal::cdf(-d2), forward * normal::cdf(-d1))
        };
        let value = discount * (long - short);
        let noise = discount * (long + short) * f64::EPSILON;
        let vega = discount * forward * normal::pdf(d1) * root_t;
        (value, vega, noise)
    };

    // Start at the inflection point of price in volatility (Manaster and
    // Koehler). At the money that point is zero, so use the at-the-money
    // approximation instead.
    let mut vol = (2.0 * log_moneyness.abs() / years).sqrt();
    if vol < 1e-4 {
        vol = (2.0 * PI / years).sqrt() * target / (discount * forward);
    }
    vol = vol.clamp(VOL_FLOOR, VOL_CEILING);

    // Newton's method, on whichever form of the price is well behaved on the
    // root's side of the inflection point (decided by the first evaluation):
    //
    // - Root below it: price is so flat in volatility that plain Newton
    //   crawls. The logarithm of the price is close to a polynomial in
    //   1 / vol, and converges in a handful of steps even at 1e-100.
    // - Root above it: price is concave and approaching its ceiling, where
    //   the logarithm flattens instead. Plain Newton is monotone there.
    //
    // The root stays bracketed, so a step that leaves the bracket falls back
    // to bisection.
    let log_target = target.ln();
    let (mut low, mut high) = (VOL_FLOOR, VOL_CEILING);
    let mut best = (f64::INFINITY, vol);
    let mut evaluations = 0;
    let mut in_log_space = true;

    while evaluations < MAX_EVALUATIONS {
        let (value, vega, noise) = evaluate(vol);
        evaluations += 1;

        let residual = (value - target).abs();
        if residual < best.0 {
            best = (residual, vol);
        }
        // Closer than the pricer can resolve: further steps would chase noise.
        if residual <= 2.0 * noise {
            break;
        }
        if evaluations == 1 {
            in_log_space = value > target;
        }
        if value > target {
            high = vol;
        } else {
            low = vol;
        }

        // d/dvol of ln(value) is vega / value. A value that has underflowed
        // to zero gives no usable slope, so bisect.
        let newton = if in_log_space {
            vol - (value.ln() - log_target) * value / vega
        } else {
            vol - (value - target) / vega
        };
        let next = if value > 0.0 && vega > 0.0 && newton > low && newton < high {
            newton
        } else {
            0.5 * (low + high)
        };
        // Converged once a step no longer moves the volatility, or the
        // bracket has closed to rounding.
        if (next - vol).abs() <= 4.0 * f64::EPSILON * vol || high - low <= 4.0 * f64::EPSILON * high
        {
            break;
        }
        vol = next;
    }

    let (residual, vol) = best;
    // Accept only if the price is reproduced to the precision the option's
    // own magnitude allows.
    if residual <= 1e-12 * forward.max(strike) {
        Ok(Solution { vol, evaluations })
    } else {
        Err(ImpliedVolError::NoConvergence)
    }
}
