//! The pricing seam: one option's value and sensitivities at one market point.
//!
//! Analysis code prices legs only through [`Pricer`], so the closed-form
//! European model used here and the American tree that arrives later are
//! interchangeable (docs/DESIGN.md sections 4 and 6.2).

use vega_domain::{ExerciseStyle, Right};
pub use vega_quant::black::Greeks;
use vega_quant::black::{self, Market};

/// What an option's value depends on besides the market.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OptionTerms {
    pub right: Right,
    pub style: ExerciseStyle,
    pub strike: f64,
    /// Time left to expiry, in years (ACT/365).
    pub years: f64,
}

/// Where in the market an option is valued. All rates continuously compounded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarketPoint {
    pub spot: f64,
    pub rate: f64,
    /// Dividends less borrow cost, as a yield.
    pub carry_yield: f64,
    pub vol: f64,
}

/// Values one option per share. Greeks are in raw model units
/// (see [`Greeks`]); screen units are applied by the caller.
pub trait Pricer {
    fn value(&self, terms: &OptionTerms, at: &MarketPoint) -> f64;
    fn greeks(&self, terms: &OptionTerms, at: &MarketPoint) -> Greeks;
}

/// Closed-form Black-Scholes, treating every option as European.
///
/// Exact for American calls when the carry yield is zero or negative, since
/// early exercise is then never optimal; an approximation otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlackScholes;

fn market(at: &MarketPoint) -> Market {
    Market {
        spot: at.spot,
        rate: at.rate,
        carry_yield: at.carry_yield,
    }
}

impl Pricer for BlackScholes {
    fn value(&self, terms: &OptionTerms, at: &MarketPoint) -> f64 {
        black::price(terms.right, &market(at), terms.strike, at.vol, terms.years)
    }

    fn greeks(&self, terms: &OptionTerms, at: &MarketPoint) -> Greeks {
        black::greeks(terms.right, &market(at), terms.strike, at.vol, terms.years)
    }
}
