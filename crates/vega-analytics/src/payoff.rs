//! Exact profit and loss at expiry for a strategy whose options all expire
//! together.
//!
//! Such a payoff is piecewise linear in the underlying's price, with a kink
//! at each strike. That makes everything here exact decimal arithmetic: the
//! extremes can only occur at zero, at a strike, or off toward infinity, and
//! each breakeven is where a straight segment crosses zero.

use vega_domain::{Decimal, Instrument, Money, Right, Strategy};

/// Why a payoff cannot be computed exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PayoffError {
    /// Options expiring on different dates have no payoff "at expiry": when
    /// the first expires the rest still carry time value, which needs a model.
    #[error("the strategy's options expire on more than one date")]
    MultipleExpiries,
}

/// The best or worst outcome of a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Extreme {
    /// A definite amount, first reached at this price of the underlying.
    Bounded { amount: Money, at: Decimal },
    /// Grows without limit as the underlying rises.
    Unbounded,
    /// Depends on a model assumption, so it is a range. Used by multi-expiry
    /// positions; never produced in this module.
    ModelDependent { low: Money, high: Money },
}

impl Extreme {
    /// The amount, when there is a single definite one.
    pub fn amount(&self) -> Option<Money> {
        match self {
            Self::Bounded { amount, .. } => Some(*amount),
            _ => None,
        }
    }
}

/// One leg, reduced to what its value at expiry depends on.
#[derive(Debug, Clone, Copy)]
enum Term {
    /// `size * max(spot - strike, 0)`
    Call { strike: Decimal, size: Decimal },
    /// `size * max(strike - spot, 0)`
    Put { strike: Decimal, size: Decimal },
    /// `size * spot`
    Shares { size: Decimal },
}

/// Profit and loss at expiry as an exact function of the underlying's price.
#[derive(Debug, Clone)]
pub struct ExpiryPayoff {
    terms: Vec<Term>,
    cost: Money,
    /// Zero and every strike, ascending, without repeats.
    kinks: Vec<Decimal>,
    /// Dollars per $1 of underlying above the highest strike.
    upside_slope: Decimal,
}

impl ExpiryPayoff {
    /// `cost` is the net amount paid to enter: positive for a debit,
    /// negative for a credit received.
    pub fn new(strategy: &Strategy, cost: Money) -> Result<Self, PayoffError> {
        if strategy.expiries().len() > 1 {
            return Err(PayoffError::MultipleExpiries);
        }
        let mut kinks = vec![Decimal::ZERO];
        let terms = strategy
            .legs()
            .iter()
            .map(|leg| {
                let size = Decimal::from(leg.quantity.get())
                    * Decimal::from(leg.instrument.multiplier().get());
                match &leg.instrument {
                    Instrument::Shares(_) => Term::Shares { size },
                    Instrument::Option(contract) => {
                        let strike = contract.strike.value();
                        kinks.push(strike);
                        match contract.right {
                            Right::Call => Term::Call { strike, size },
                            Right::Put => Term::Put { strike, size },
                        }
                    }
                }
            })
            .collect();
        kinks.sort();
        kinks.dedup();

        Ok(Self {
            terms,
            cost,
            kinks,
            upside_slope: Decimal::from(strategy.upside_slope()),
        })
    }

    /// Profit (positive) or loss (negative) if the underlying expires at `spot`.
    pub fn pnl_at(&self, spot: Decimal) -> Money {
        let value: Decimal = self
            .terms
            .iter()
            .map(|term| match *term {
                Term::Call { strike, size } => size * (spot - strike).max(Decimal::ZERO),
                Term::Put { strike, size } => size * (strike - spot).max(Decimal::ZERO),
                Term::Shares { size } => size * spot,
            })
            .sum();
        Money::new(value) - self.cost
    }

    /// Prices at which the slope of the payoff can change: zero and each strike.
    pub fn kinks(&self) -> &[Decimal] {
        &self.kinks
    }

    /// The most that can be made.
    pub fn max_profit(&self) -> Extreme {
        if self.upside_slope > Decimal::ZERO {
            return Extreme::Unbounded;
        }
        self.extreme_at_kinks(|candidate, best| candidate > best)
    }

    /// The most that can be lost, as a negative amount.
    pub fn max_loss(&self) -> Extreme {
        if self.upside_slope < Decimal::ZERO {
            return Extreme::Unbounded;
        }
        self.extreme_at_kinks(|candidate, best| candidate < best)
    }

    /// The best kink under `better`, taking the lowest price on a tie.
    fn extreme_at_kinks(&self, better: impl Fn(Money, Money) -> bool) -> Extreme {
        let mut at = self.kinks[0];
        let mut amount = self.pnl_at(at);
        for &kink in &self.kinks[1..] {
            let candidate = self.pnl_at(kink);
            if better(candidate, amount) {
                (amount, at) = (candidate, kink);
            }
        }
        Extreme::Bounded { amount, at }
    }

    /// Prices at which profit and loss is exactly zero, ascending.
    ///
    /// Where the payoff runs along zero for a whole segment, the segment's
    /// two ends are reported.
    pub fn breakevens(&self) -> Vec<Decimal> {
        let zero = Decimal::ZERO;
        let mut found = Vec::new();
        let mut note = |price: Decimal| {
            if found.last() != Some(&price) {
                found.push(price);
            }
        };

        for pair in self.kinks.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (pnl_a, pnl_b) = (self.pnl_at(a).amount(), self.pnl_at(b).amount());
            if pnl_a == zero {
                note(a);
            }
            if (pnl_a < zero) != (pnl_b < zero) && pnl_a != zero && pnl_b != zero {
                note(a - pnl_a * (b - a) / (pnl_b - pnl_a));
            }
        }

        // Beyond the highest strike the payoff is one straight line.
        let last = *self.kinks.last().expect("zero is always a kink");
        let pnl_last = self.pnl_at(last).amount();
        if pnl_last == zero {
            note(last);
        } else if self.upside_slope != zero && (pnl_last < zero) == (self.upside_slope > zero) {
            note(last - pnl_last / self.upside_slope);
        }
        found
    }
}
