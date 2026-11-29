//! American option values on a Leisen–Reimer binomial tree.
//!
//! Leisen and Reimer (1996) choose the up and down probabilities with the
//! Peizer–Pratt inversion of the normal distribution, so the tree's
//! terminal distribution matches Black-Scholes' `d1` and `d2` closely and
//! European values converge smoothly, at second order in the step count.
//! Early exercise is checked at every node.
//!
//! Each step's node prices are `spot · dⁱ · (u/d)ʲ`, with the powers of
//! `u/d` computed once per valuation, so no node depends on the one before
//! it and the inner loop vectorises.
//!
//! Where early exercise is never optimal the American value is the European
//! one, and [`value`] returns Black-Scholes in closed form: a call with no
//! carry yield (or a negative one), or a put with no interest rate (or a
//! negative one). [`tree`] always walks one tree.

use vega_domain::Right;

use crate::black::{self, Greeks, Market};
use crate::implied_vol::{self, ImpliedVolError, Solution};

/// Value of an American option, per share: the [`extrapolated`] tree value,
/// and never less than the European or the intrinsic value.
///
/// `steps` is the finer tree's step count, rounded up to an odd number as
/// Leisen–Reimer requires; a second tree of about half as many steps is
/// walked too. With no time left the value is the intrinsic value; with no
/// volatility, the better of exercising now and holding to expiry.
pub fn value(right: Right, market: &Market, strike: f64, vol: f64, years: f64, steps: u32) -> f64 {
    let years = years.max(0.0);
    let now = intrinsic(right, market.spot, strike);
    if years == 0.0 {
        return now;
    }
    let european = black::price(right, market, strike, vol, years);
    if vol <= 0.0 {
        return now.max(european);
    }
    if never_early(right, market) {
        return european;
    }
    // A tree too lopsided to walk is the deterministic limit, where the
    // better of exercising now and holding to expiry is the value.
    extrapolated(right, market, strike, vol, years, steps)
        .unwrap_or(f64::NEG_INFINITY)
        .max(european)
        .max(now)
}

/// Richardson extrapolation of two trees, `steps` and about half as many.
///
/// With early exercise the tree's error falls roughly as 1/n, because the
/// exercise boundary cuts between nodes; so (n·V(n) − m·V(m)) / (n − m)
/// cancels most of it. On the M2-02 grid this takes the worst error at 201
/// steps from 1.3e-2 to 1.8e-3 per 100 of spot. The extrapolated value can
/// fall a hair below the European or intrinsic value it must exceed, so
/// [`value`] floors it at both. `None` when either tree is [`Lopsided`].
pub fn extrapolated(
    right: Right,
    market: &Market,
    strike: f64,
    vol: f64,
    years: f64,
    steps: u32,
) -> Option<f64> {
    let fine = odd(steps);
    let coarse = odd(fine / 2);
    let (n, m) = (f64::from(fine), f64::from(coarse));
    let at = |steps| tree(right, market, strike, vol, years, steps).ok();
    Some((n * at(fine)? - m * at(coarse)?) / (n - m))
}

/// A tree whose branch probabilities round to certainty: the option is so
/// far in or out of the money for its volatility that the down move cannot
/// be solved for. The value is then the deterministic limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the tree's branch probabilities round to certainty")]
pub struct Lopsided;

/// Branch probabilities closer than this to 0 or 1 are [`Lopsided`].
const CERTAIN: f64 = 1e-9;

/// `steps` rounded up to an odd count, at least 3.
fn odd(steps: u32) -> u32 {
    steps.max(3) | 1
}

/// True when holding is always worth at least exercising.
fn never_early(right: Right, market: &Market) -> bool {
    match right {
        Right::Call => market.carry_yield <= 0.0,
        Right::Put => market.rate <= 0.0,
    }
}

fn intrinsic(right: Right, spot: f64, strike: f64) -> f64 {
    match right {
        Right::Call => (spot - strike).max(0.0),
        Right::Put => (strike - spot).max(0.0),
    }
}

/// The Peizer–Pratt inversion, method 2: the probability a binomial with
/// `n` steps assigns to the event a normal assigns `N(z)`.
fn peizer_pratt(z: f64, n: f64) -> f64 {
    let x = z / (n + 1.0 / 3.0 + 0.1 / (n + 1.0));
    let root = (0.25 - 0.25 * (-(x * x) * (n + 1.0 / 6.0)).exp()).sqrt();
    if z >= 0.0 { 0.5 + root } else { 0.5 - root }
}

/// The Leisen–Reimer tree's American value, with early exercise checked at
/// every node. `vol` and `years` must be positive.
pub fn tree(
    right: Right,
    market: &Market,
    strike: f64,
    vol: f64,
    years: f64,
    steps: u32,
) -> Result<f64, Lopsided> {
    let n = odd(steps) as usize;
    let nf = n as f64;
    let Market {
        spot,
        rate,
        carry_yield,
    } = *market;
    let dt = years / nf;
    let sd = vol * years.sqrt();
    let d1 = ((spot / strike).ln() + (rate - carry_yield + 0.5 * vol * vol) * years) / sd;
    let d2 = d1 - sd;
    let p = peizer_pratt(d2, nf);
    let p_bar = peizer_pratt(d1, nf);
    let uncertain = |q: f64| q > CERTAIN && q < 1.0 - CERTAIN;
    if !(uncertain(p) && uncertain(p_bar)) {
        return Err(Lopsided);
    }
    let growth = ((rate - carry_yield) * dt).exp();
    let up = growth * p_bar / p;
    let down = (growth - p * up) / (1.0 - p);
    if !(down > 0.0 && up > down && up.is_finite()) {
        return Err(Lopsided);
    }
    let discount = (-rate * dt).exp();
    let (hold_up, hold_down) = (discount * p, discount * (1.0 - p));

    // (u/d)ʲ for every node index.
    let ratio = up / down;
    let mut powers = Vec::with_capacity(n + 1);
    let mut power = 1.0;
    for _ in 0..=n {
        powers.push(power);
        power *= ratio;
    }
    // Exercise value at a node: sign · (price − strike).
    let sign = match right {
        Right::Call => 1.0,
        Right::Put => -1.0,
    };

    let base = spot * down.powi(n as i32);
    let mut current: Vec<f64> = powers
        .iter()
        .map(|&pw| (sign * (base * pw - strike)).max(0.0))
        .collect();
    let mut next = vec![0.0; n + 1];
    for i in (0..n).rev() {
        let base = spot * down.powi(i as i32);
        let width = i + 1;
        for (((slot, &stay), &rise), &pw) in next[..width]
            .iter_mut()
            .zip(&current[..width])
            .zip(&current[1..=width])
            .zip(&powers[..width])
        {
            let hold = hold_up * rise + hold_down * stay;
            let exercise = sign * (base * pw - strike);
            // A plain comparison, not `f64::max`, whose NaN rule keeps the
            // loop from vectorising; neither side can be NaN here.
            *slot = if hold > exercise { hold } else { exercise };
        }
        std::mem::swap(&mut current, &mut next);
    }
    Ok(current[0])
}

/// Sensitivities of an American option by finite differences on
/// [`value`], in the same units as [`black::greeks`].
///
/// Spot moves by ½% either way, vol by one point, the rate by one basis
/// point, and theta is the value lost over one calendar day (or what is
/// left of the life, if less).
pub fn greeks(
    right: Right,
    market: &Market,
    strike: f64,
    vol: f64,
    years: f64,
    steps: u32,
) -> Greeks {
    let years = years.max(0.0);
    let at = |m: &Market, v: f64, t: f64| value(right, m, strike, v, t, steps);
    let base = at(market, vol, years);

    let h = 0.005 * market.spot;
    let up = at(
        &Market {
            spot: market.spot + h,
            ..*market
        },
        vol,
        years,
    );
    let down = at(
        &Market {
            spot: market.spot - h,
            ..*market
        },
        vol,
        years,
    );

    let dv = 0.01;
    let vega = (at(market, vol + dv, years) - at(market, (vol - dv).max(0.0), years))
        / (vol + dv - (vol - dv).max(0.0));

    let dr = 1e-4;
    let rho = (at(
        &Market {
            rate: market.rate + dr,
            ..*market
        },
        vol,
        years,
    ) - at(
        &Market {
            rate: market.rate - dr,
            ..*market
        },
        vol,
        years,
    )) / (2.0 * dr);

    let day = (1.0 / 365.0_f64).min(years);
    let theta = if day > 0.0 {
        (at(market, vol, years - day) - base) / day
    } else {
        0.0
    };

    Greeks {
        delta: (up - down) / (2.0 * h),
        gamma: (up - 2.0 * base + down) / (h * h),
        vega,
        theta,
        rho,
    }
}

/// Hard ceiling on American valuations per implied-vol solve.
pub const MAX_IV_EVALUATIONS: u32 = 40;

/// Volatilities outside this range are not searched.
const IV_FLOOR: f64 = 1e-6;
const IV_CEILING: f64 = 20.0;

/// The volatility at which [`value`] reproduces `price`, with `steps` as
/// in [`value`].
///
/// The European implied vol of the same price is an upper bound, since an
/// American option is worth at least its European twin; one Newton step
/// down from it with the European vega usually lands just below the root.
/// Brent's method then closes the bracket. A price at or below the value
/// at no volatility has no time value to imply a vol from.
pub fn implied_vol(
    right: Right,
    price: f64,
    market: &Market,
    strike: f64,
    years: f64,
    steps: u32,
) -> Result<Solution, ImpliedVolError> {
    let Market {
        spot,
        rate,
        carry_yield,
    } = *market;
    let inputs = [price, spot, strike, years, rate, carry_yield];
    if inputs.iter().any(|x| !x.is_finite()) || spot <= 0.0 || strike <= 0.0 {
        return Err(ImpliedVolError::InvalidInput);
    }
    if years <= 0.0 {
        return Err(ImpliedVolError::Expired);
    }
    // An American call is worth less than the share, a put less than the
    // strike, at any volatility.
    let upper = match right {
        Right::Call => spot,
        Right::Put => strike,
    };
    if price >= upper {
        return Err(ImpliedVolError::AboveUpperBound);
    }
    if price < intrinsic(right, spot, strike) {
        return Err(ImpliedVolError::BelowIntrinsic);
    }

    let mut evaluations = 0;
    let mut excess = |vol: f64| {
        evaluations += 1;
        value(right, market, strike, vol, years, steps) - price
    };
    // Prices agree to this, scaled to the option's size.
    let tolerance = 1e-10 * spot.max(strike);

    let floor = excess(IV_FLOOR);
    if floor >= -tolerance {
        return Err(ImpliedVolError::NoTimeValue);
    }

    // Bracket: `low` prices below `price`, `high` at or above it.
    let (mut low, mut f_low) = (IV_FLOOR, floor);
    let european = implied_vol::implied_vol(
        right,
        price,
        market.forward(years),
        strike,
        years,
        market.discount(years),
    )
    .ok()
    .filter(|v| *v > IV_FLOOR && *v < IV_CEILING);
    let mut high = european.unwrap_or(1.0);
    let mut f_high = excess(high);
    if f_high.abs() <= tolerance {
        return Ok(Solution {
            vol: high,
            evaluations,
        });
    }
    if f_high > 0.0 {
        // One Newton step down with the European vega, then step on down,
        // doubling, until the price falls below.
        let vega = black::greeks(right, market, strike, high, years).vega;
        let mut step = if vega > 0.0 {
            f_high / vega
        } else {
            0.1 * high
        };
        loop {
            let vol = (high - step).max(IV_FLOOR);
            if vol <= IV_FLOOR {
                break;
            }
            let f = excess(vol);
            if f < 0.0 {
                (low, f_low) = (vol, f);
                break;
            }
            (high, f_high) = (vol, f);
            if f <= tolerance {
                break;
            }
            step *= 2.0;
        }
    } else {
        // Below the price even at the European vol (it had none, or the
        // floors bind): step up, doubling, to the ceiling.
        (low, f_low) = (high, f_high);
        loop {
            high = (high * 2.0).min(IV_CEILING);
            f_high = excess(high);
            if f_high >= 0.0 {
                break;
            }
            (low, f_low) = (high, f_high);
            if high >= IV_CEILING {
                return Err(ImpliedVolError::AboveUpperBound);
            }
        }
    }
    brent(&mut excess, (low, f_low), (high, f_high), tolerance)
        .map(|vol| Solution { vol, evaluations })
        .ok_or(ImpliedVolError::NoConvergence)
}

/// Brent's method on a bracket whose ends straddle zero. `None` if the
/// evaluation budget runs out first.
fn brent(
    f: &mut impl FnMut(f64) -> f64,
    (mut a, mut fa): (f64, f64),
    (mut b, mut fb): (f64, f64),
    tolerance: f64,
) -> Option<f64> {
    let mut evaluations = 0;
    if fa.abs() < fb.abs() {
        std::mem::swap(&mut a, &mut b);
        std::mem::swap(&mut fa, &mut fb);
    }
    let (mut c, mut fc) = (a, fa);
    let mut bisected = true;
    let mut d = 0.0;
    while evaluations < MAX_IV_EVALUATIONS {
        if fb.abs() <= tolerance || (b - a).abs() <= 1e-12 * b.abs() {
            return Some(b);
        }
        let mut s = if fa != fc && fb != fc {
            // Inverse quadratic interpolation.
            a * fb * fc / ((fa - fb) * (fa - fc))
                + b * fa * fc / ((fb - fa) * (fb - fc))
                + c * fa * fb / ((fc - fa) * (fc - fb))
        } else {
            b - fb * (b - a) / (fb - fa)
        };
        let between = {
            let edge = (3.0 * a + b) / 4.0;
            (s > edge.min(b)) && (s < edge.max(b))
        };
        let slow = if bisected {
            (s - b).abs() >= (b - c).abs() / 2.0
        } else {
            (s - b).abs() >= (c - d).abs() / 2.0
        };
        if !between || slow {
            s = 0.5 * (a + b);
            bisected = true;
        } else {
            bisected = false;
        }
        let fs = f(s);
        evaluations += 1;
        d = c;
        (c, fc) = (b, fb);
        if fa * fs < 0.0 {
            (b, fb) = (s, fs);
        } else {
            (a, fa) = (s, fs);
        }
        if fa.abs() < fb.abs() {
            std::mem::swap(&mut a, &mut b);
            std::mem::swap(&mut fa, &mut fb);
        }
    }
    None
}
