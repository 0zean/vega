//! Profit and loss across spot at a chosen date, for a strategy whose options
//! all expire together, under one flat volatility.
//!
//! At a horizon `H` each option is worth its intrinsic value if it has
//! expired by `H`, and otherwise its model value with the time left from `H`
//! to expiry. Profit and loss is the position's value less the entry cost.
//! Cash paid or received at entry earns nothing in between, matching the
//! fixtures in docs/PLAN.md.
//!
//! Positions with more than one expiry need an explicit assumption about how
//! the surviving legs' volatility moves; they arrive with that seam.

use vega_domain::{ExerciseStyle, Expiry, Instrument, Money, NaiveDate, Right, Strategy};

use crate::grid::SpotGrid;
use crate::pricer::{MarketPoint, OptionTerms, Pricer};

/// Why a risk profile cannot be built or evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    #[error("the strategy's options expire on more than one date")]
    MultipleExpiries,
    #[error("rate, carry yield and volatility must be finite, and volatility not negative")]
    InvalidMarket,
    #[error("the entry cost is not a finite number")]
    InvalidCost,
    #[error("the horizon is before the as-of date")]
    HorizonBeforeAsOf,
    #[error("the horizon is after the options expire")]
    HorizonPastExpiry,
}

/// Everything except spot that a flat-volatility valuation needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatMarket {
    /// The date the market is observed and the position entered.
    pub as_of: NaiveDate,
    pub rate: f64,
    pub carry_yield: f64,
    pub vol: f64,
}

/// One leg, reduced to what its value depends on.
#[derive(Debug, Clone, Copy)]
enum Holding {
    Option {
        right: Right,
        style: ExerciseStyle,
        strike: f64,
        expiry: Expiry,
        /// Signed quantity times multiplier.
        size: f64,
    },
    Shares {
        size: f64,
    },
}

/// A strategy's profit and loss as a function of spot and date.
#[derive(Debug, Clone)]
pub struct RiskProfile<P> {
    holdings: Vec<Holding>,
    cost: f64,
    market: FlatMarket,
    expiry: Option<Expiry>,
    pricer: P,
}

impl<P: Pricer> RiskProfile<P> {
    /// `cost` is the net amount paid to enter: positive for a debit, negative
    /// for a credit. [`Strategy::entry_cost`] derives it from leg prices.
    pub fn new(
        strategy: &Strategy,
        cost: Money,
        market: FlatMarket,
        pricer: P,
    ) -> Result<Self, ProfileError> {
        let expiries = strategy.expiries();
        if expiries.len() > 1 {
            return Err(ProfileError::MultipleExpiries);
        }
        let valid_market = market.rate.is_finite()
            && market.carry_yield.is_finite()
            && market.vol.is_finite()
            && market.vol >= 0.0;
        if !valid_market {
            return Err(ProfileError::InvalidMarket);
        }
        let cost = cost.as_f64();
        if !cost.is_finite() {
            return Err(ProfileError::InvalidCost);
        }

        let holdings = strategy
            .legs()
            .iter()
            .map(|leg| {
                let size =
                    f64::from(leg.quantity.get()) * f64::from(leg.instrument.multiplier().get());
                match &leg.instrument {
                    Instrument::Option(contract) => Holding::Option {
                        right: contract.right,
                        style: contract.style,
                        strike: contract.strike.as_f64(),
                        expiry: contract.expiry,
                        size,
                    },
                    Instrument::Shares(_) => Holding::Shares { size },
                }
            })
            .collect();

        Ok(Self {
            holdings,
            cost,
            market,
            expiry: expiries.first().copied(),
            pricer,
        })
    }

    /// The profile on one date, from the as-of date up to and including expiry.
    pub fn at(&self, horizon: NaiveDate) -> Result<HorizonProfile<'_, P>, ProfileError> {
        if horizon < self.market.as_of {
            return Err(ProfileError::HorizonBeforeAsOf);
        }
        if self.expiry.is_some_and(|expiry| horizon > expiry.date()) {
            return Err(ProfileError::HorizonPastExpiry);
        }
        Ok(HorizonProfile {
            profile: self,
            horizon,
        })
    }
}

/// A risk profile fixed to one date: profit and loss as a function of spot.
#[derive(Debug, Clone, Copy)]
pub struct HorizonProfile<'a, P> {
    profile: &'a RiskProfile<P>,
    horizon: NaiveDate,
}

impl<P: Pricer> HorizonProfile<'_, P> {
    pub fn horizon(&self) -> NaiveDate {
        self.horizon
    }

    /// Profit (positive) or loss (negative) if the underlying is at `spot`
    /// on the horizon date.
    pub fn pnl_at(&self, spot: f64) -> f64 {
        let RiskProfile {
            holdings,
            cost,
            market,
            pricer,
            ..
        } = self.profile;
        let point = MarketPoint {
            spot,
            rate: market.rate,
            carry_yield: market.carry_yield,
            vol: market.vol,
        };
        let value: f64 = holdings
            .iter()
            .map(|holding| match *holding {
                Holding::Shares { size } => size * spot,
                Holding::Option {
                    right,
                    style,
                    strike,
                    expiry,
                    size,
                } => {
                    let years = expiry.year_fraction(self.horizon);
                    let per_share = if years <= 0.0 {
                        intrinsic(right, spot, strike)
                    } else {
                        let terms = OptionTerms {
                            right,
                            style,
                            strike,
                            years,
                        };
                        pricer.value(&terms, &point)
                    };
                    size * per_share
                }
            })
            .sum();
        value - cost
    }

    /// Profit and loss at every point of `grid`.
    pub fn curve(&self, grid: &SpotGrid) -> Curve {
        Curve {
            spots: grid.points().to_vec(),
            pnl: grid.points().iter().map(|&s| self.pnl_at(s)).collect(),
        }
    }

    /// Spot prices within `grid` at which profit and loss is zero, ascending.
    ///
    /// Each sign change between neighbouring grid points is refined by
    /// bisection on the exact profit and loss. Where it is exactly zero along
    /// a run of grid points, the run's two ends are reported.
    pub fn breakevens(&self, grid: &SpotGrid) -> Vec<f64> {
        let curve = self.curve(grid);
        let (spots, pnl) = (&curve.spots, &curve.pnl);
        let mut found: Vec<f64> = Vec::new();
        for i in 0..spots.len() {
            if pnl[i] == 0.0 {
                let starts_run = i == 0 || pnl[i - 1] != 0.0;
                let ends_run = i + 1 == spots.len() || pnl[i + 1] != 0.0;
                if starts_run || ends_run {
                    found.push(spots[i]);
                }
            } else if i + 1 < spots.len()
                && pnl[i + 1] != 0.0
                && (pnl[i] < 0.0) != (pnl[i + 1] < 0.0)
            {
                found.push(self.bisect(spots[i], spots[i + 1], pnl[i]));
            }
        }
        found
    }

    /// A zero of profit and loss between `low` and `high`, where the sign at
    /// `low` is that of `pnl_low` and the sign at `high` is the opposite.
    fn bisect(&self, mut low: f64, mut high: f64, pnl_low: f64) -> f64 {
        let low_negative = pnl_low < 0.0;
        for _ in 0..200 {
            let mid = 0.5 * (low + high);
            if mid <= low || mid >= high {
                break;
            }
            let pnl_mid = self.pnl_at(mid);
            if pnl_mid == 0.0 {
                return mid;
            }
            if (pnl_mid < 0.0) == low_negative {
                low = mid;
            } else {
                high = mid;
            }
        }
        0.5 * (low + high)
    }
}

fn intrinsic(right: Right, spot: f64, strike: f64) -> f64 {
    match right {
        Right::Call => (spot - strike).max(0.0),
        Right::Put => (strike - spot).max(0.0),
    }
}

/// Profit and loss sampled at a grid of spot prices.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    spots: Vec<f64>,
    pnl: Vec<f64>,
}

impl Curve {
    /// Spot prices, strictly increasing.
    pub fn spots(&self) -> &[f64] {
        &self.spots
    }

    /// Profit and loss at each spot, in dollars.
    pub fn pnl(&self) -> &[f64] {
        &self.pnl
    }
}
