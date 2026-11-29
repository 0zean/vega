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
