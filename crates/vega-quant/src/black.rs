//! European option values in closed form.
//!
//! [`black76`] prices on a forward and a discount factor, which is the form
//! the rest of the engine uses once it has an implied forward per expiry.
//! [`price`] and [`greeks`] are the same model stated in spot terms
//! (Black-Scholes with a continuous rate and carry yield), which is what
//! sensitivities to the underlying are naturally expressed in.
//!
//! All inputs are plain numbers and must be positive where a price, strike
//! or forward is meant. Volatility and time may be zero.

use vega_domain::Right;

use crate::normal;

/// Value of a European option on a forward.
///
/// `discount` is the price today of one unit paid at expiry. With no time or
/// no volatility left, the value is the discounted intrinsic on the forward.
pub fn black76(
    right: Right,
    forward: f64,
    strike: f64,
    vol: f64,
    years: f64,
    discount: f64,
) -> f64 {
    let sd = vol * years.max(0.0).sqrt();
    if sd <= 0.0 {
        return discount * intrinsic(right, forward, strike);
    }
    let d1 = ((forward / strike).ln() + 0.5 * sd * sd) / sd;
    let d2 = d1 - sd;
    match right {
        Right::Call => discount * (forward * normal::cdf(d1) - strike * normal::cdf(d2)),
        Right::Put => discount * (strike * normal::cdf(-d2) - forward * normal::cdf(-d1)),
    }
}

fn intrinsic(right: Right, level: f64, strike: f64) -> f64 {
    match right {
        Right::Call => (level - strike).max(0.0),
        Right::Put => (strike - level).max(0.0),
    }
}

/// Spot, financing rate and carry yield, all continuously compounded.
///
/// The carry yield is whatever the holder of the underlying earns or pays
/// relative to cash: dividends, less the cost of borrowing the shares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Market {
    pub spot: f64,
    pub rate: f64,
    pub carry_yield: f64,
}

impl Market {
    /// Forward price of the underlying for delivery in `years`.
    pub fn forward(&self, years: f64) -> f64 {
        self.spot * ((self.rate - self.carry_yield) * years).exp()
    }

    /// Price today of one unit of cash paid in `years`.
    pub fn discount(&self, years: f64) -> f64 {
        (-self.rate * years).exp()
    }
}

/// Black-Scholes value of a European option.
pub fn price(right: Right, market: &Market, strike: f64, vol: f64, years: f64) -> f64 {
    let years = years.max(0.0);
    black76(
        right,
        market.forward(years),
        strike,
        vol,
        years,
        market.discount(years),
    )
}

/// First- and second-order sensitivities, in raw model units.
///
/// Conversions to the units shown on screen (vega per vol point, theta per
/// day, position scaling) happen where positions are analysed, not here.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Greeks {
    /// Change in value per 1.00 change in spot.
    pub delta: f64,
    /// Change in delta per 1.00 change in spot.
    pub gamma: f64,
    /// Change in value per 1.00 (100 points) change in volatility.
    pub vega: f64,
    /// Change in value per year of time passing. Usually negative.
    pub theta: f64,
    /// Change in value per 1.00 (100 percentage points) change in the rate.
    pub rho: f64,
}

/// Black-Scholes sensitivities of a European option.
///
/// With no time or no volatility left the value is piecewise linear in spot:
/// delta is the slope of the discounted intrinsic and the rest are zero.
pub fn greeks(right: Right, market: &Market, strike: f64, vol: f64, years: f64) -> Greeks {
    let years = years.max(0.0);
    let Market {
        spot,
        rate,
        carry_yield,
    } = *market;
    let carry_discount = (-carry_yield * years).exp();
    let discount = market.discount(years);
    let sd = vol * years.sqrt();

    if sd <= 0.0 {
        let forward = market.forward(years);
        let in_the_money = match right {
            Right::Call => forward > strike,
            Right::Put => forward < strike,
        };
        let sign = match right {
            Right::Call => 1.0,
            Right::Put => -1.0,
        };
        return Greeks {
            delta: if in_the_money {
                sign * carry_discount
            } else {
                0.0
            },
            ..Greeks::default()
        };
    }

    let d1 = ((spot / strike).ln() + (rate - carry_yield + 0.5 * vol * vol) * years) / sd;
    let d2 = d1 - sd;
    let density = normal::pdf(d1);

    let gamma = carry_discount * density / (spot * sd);
    let vega = spot * carry_discount * density * years.sqrt();
    let decay = -spot * carry_discount * density * vol / (2.0 * years.sqrt());

    match right {
        Right::Call => Greeks {
            delta: carry_discount * normal::cdf(d1),
            gamma,
            vega,
            theta: decay - rate * strike * discount * normal::cdf(d2)
                + carry_yield * spot * carry_discount * normal::cdf(d1),
            rho: strike * years * discount * normal::cdf(d2),
        },
        Right::Put => Greeks {
            delta: -carry_discount * normal::cdf(-d1),
            gamma,
            vega,
            theta: decay + rate * strike * discount * normal::cdf(-d2)
                - carry_yield * spot * carry_discount * normal::cdf(-d1),
            rho: -strike * years * discount * normal::cdf(-d2),
        },
    }
}
