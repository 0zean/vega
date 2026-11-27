//! Contracts, legs, and the strategy that groups legs on one underlying.

use std::collections::BTreeSet;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{ExerciseStyle, Expiry, Money, Multiplier, Price, Quantity, Right, Strike, Symbol};

/// What a contract delivers on exercise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deliverable {
    /// 100 shares of the underlying.
    Standard,
    /// Anything else: the result of a split, reverse split, merger or special
    /// dividend. These series price differently and are close-only at Alpaca.
    NonStandard,
}

/// One option series.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Contract {
    pub underlying: Symbol,
    pub expiry: Expiry,
    pub strike: Strike,
    pub right: Right,
    pub style: ExerciseStyle,
    pub multiplier: Multiplier,
    pub deliverable: Deliverable,
}

impl Contract {
    /// A standard US equity or ETF option: American, 100 shares.
    pub fn standard(underlying: Symbol, expiry: Expiry, strike: Strike, right: Right) -> Self {
        Self {
            underlying,
            expiry,
            strike,
            right,
            style: ExerciseStyle::American,
            multiplier: Multiplier::STANDARD_OPTION,
            deliverable: Deliverable::Standard,
        }
    }

    pub fn is_standard(&self) -> bool {
        self.deliverable == Deliverable::Standard
    }
}

/// Something a leg can hold.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Instrument {
    Option(Contract),
    Shares(Symbol),
}

impl Instrument {
    pub fn underlying(&self) -> &Symbol {
        match self {
            Self::Option(contract) => &contract.underlying,
            Self::Shares(symbol) => symbol,
        }
    }

    /// Units of underlying one unit of this instrument controls.
    pub fn multiplier(&self) -> Multiplier {
        match self {
            Self::Option(contract) => contract.multiplier,
            Self::Shares(_) => Multiplier::SHARES,
        }
    }
}

/// A signed quantity of one instrument, with the price paid if known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leg {
    pub instrument: Instrument,
    pub quantity: Quantity,
    /// Per-share entry price. `None` for a proposed leg not yet priced.
    pub entry: Option<Price>,
}

impl Leg {
    pub fn new(instrument: Instrument, quantity: Quantity) -> Self {
        Self {
            instrument,
            quantity,
            entry: None,
        }
    }

    pub fn option(contract: Contract, quantity: Quantity) -> Self {
        Self::new(Instrument::Option(contract), quantity)
    }

    pub fn shares(symbol: Symbol, quantity: Quantity) -> Self {
        Self::new(Instrument::Shares(symbol), quantity)
    }

    pub fn with_entry(mut self, entry: Price) -> Self {
        self.entry = Some(entry);
        self
    }
}

/// Why a list of legs is not a strategy.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StrategyError {
    #[error("a strategy needs at least one leg with a non-zero net quantity")]
    Empty,
    #[error("legs are on different underlyings: {first} and {other}")]
    MixedUnderlying { first: Symbol, other: Symbol },
    #[error("netted quantity does not fit")]
    QuantityOverflow,
}

/// One or more legs on a single underlying.
///
/// Guaranteed by construction: at least one leg; one underlying; each
/// instrument appears once (duplicates are netted, and a leg that nets to
/// zero disappears); no zero quantity. Legs keep the order in which their
/// instrument first appeared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Leg>", into = "Vec<Leg>")]
pub struct Strategy {
    underlying: Symbol,
    legs: Vec<Leg>,
}

/// A leg being netted: the running signed quantity and what is known of entry.
struct Netting {
    instrument: Instrument,
    net: i32,
    entry: Entry,
}

/// Entry price of a netted leg.
enum Entry {
    /// Every merged leg so far had a price and the same side:
    /// total price × |quantity|, and total |quantity|.
    Averaging { weighted: Decimal, quantity: u32 },
    /// A merged leg lacked a price, or sides were mixed. An average would be
    /// meaningless, so the netted leg carries none.
    Unknown,
}

impl Strategy {
    pub fn new(legs: impl IntoIterator<Item = Leg>) -> Result<Self, StrategyError> {
        let mut netted: Vec<Netting> = Vec::new();

        for leg in legs {
            if let Some(first) = netted.first()
                && first.instrument.underlying() != leg.instrument.underlying()
            {
                return Err(StrategyError::MixedUnderlying {
                    first: first.instrument.underlying().clone(),
                    other: leg.instrument.underlying().clone(),
                });
            }
            let quantity = leg.quantity.get();
            let entry_of_leg = |entry: Option<Price>| match entry {
                Some(price) => Entry::Averaging {
                    weighted: price.value() * Decimal::from(leg.quantity.abs()),
                    quantity: leg.quantity.abs(),
                },
                None => Entry::Unknown,
            };

            match netted.iter_mut().find(|n| n.instrument == leg.instrument) {
                None => netted.push(Netting {
                    entry: entry_of_leg(leg.entry),
                    instrument: leg.instrument,
                    net: quantity,
                }),
                Some(existing) => {
                    let same_side = (existing.net > 0) == (quantity > 0) && existing.net != 0;
                    existing.entry = match (&existing.entry, entry_of_leg(leg.entry)) {
                        (
                            Entry::Averaging {
                                weighted: a,
                                quantity: qa,
                            },
                            Entry::Averaging {
                                weighted: b,
                                quantity: qb,
                            },
                        ) if same_side => Entry::Averaging {
                            weighted: a + b,
                            quantity: qa.checked_add(qb).ok_or(StrategyError::QuantityOverflow)?,
                        },
                        _ => Entry::Unknown,
                    };
                    existing.net = existing
                        .net
                        .checked_add(quantity)
                        .ok_or(StrategyError::QuantityOverflow)?;
                }
            }
        }

        let legs: Vec<Leg> = netted
            .into_iter()
            .filter_map(|n| {
                let quantity = Quantity::new(n.net).ok()?;
                let entry = match n.entry {
                    Entry::Averaging { weighted, quantity } => {
                        Price::new(weighted / Decimal::from(quantity)).ok()
                    }
                    Entry::Unknown => None,
                };
                Some(Leg {
                    instrument: n.instrument,
                    quantity,
                    entry,
                })
            })
            .collect();

        let underlying = legs
            .first()
            .ok_or(StrategyError::Empty)?
            .instrument
            .underlying()
            .clone();
        Ok(Self { underlying, legs })
    }

    pub fn underlying(&self) -> &Symbol {
        &self.underlying
    }

    pub fn legs(&self) -> &[Leg] {
        &self.legs
    }

    /// How many times the smallest whole version of this strategy it holds:
    /// the greatest common divisor of the leg quantities.
    pub fn units(&self) -> u32 {
        self.legs.iter().map(|leg| leg.quantity.abs()).fold(0, gcd)
    }

    /// Signed leg quantities for one unit, in leg order: `[-2, +3]` for a
    /// 3:2 back ratio however many units are held.
    pub fn ratio(&self) -> Vec<i32> {
        let units = i64::from(self.units());
        self.legs
            .iter()
            .map(|leg| (i64::from(leg.quantity.get()) / units) as i32)
            .collect()
    }

    /// Dollars gained per $1 rise in the underlying once it is above every
    /// strike: calls and shares count, puts are worthless up there.
    ///
    /// Positive means profit is unbounded on the upside, negative means loss
    /// is, and zero means the payoff flattens.
    pub fn upside_slope(&self) -> i64 {
        self.legs
            .iter()
            .map(|leg| {
                let per_unit = i64::from(leg.instrument.multiplier().get());
                match &leg.instrument {
                    Instrument::Option(contract) if contract.right == Right::Put => 0,
                    _ => i64::from(leg.quantity.get()) * per_unit,
                }
            })
            .sum()
    }

    /// Net amount paid to enter, from each leg's entry price: positive for a
    /// debit, negative for a credit. `None` if any leg has no entry price.
    pub fn entry_cost(&self) -> Option<Money> {
        self.legs
            .iter()
            .map(|leg| {
                leg.entry.map(|price| {
                    Money::of_position(price, leg.instrument.multiplier(), leg.quantity)
                })
            })
            .sum()
    }

    /// Distinct option expiries, earliest first. Empty for a shares-only strategy.
    pub fn expiries(&self) -> Vec<Expiry> {
        let distinct: BTreeSet<Expiry> = self
            .legs
            .iter()
            .filter_map(|leg| match &leg.instrument {
                Instrument::Option(contract) => Some(contract.expiry),
                Instrument::Shares(_) => None,
            })
            .collect();
        distinct.into_iter().collect()
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl TryFrom<Vec<Leg>> for Strategy {
    type Error = StrategyError;

    fn try_from(legs: Vec<Leg>) -> Result<Self, Self::Error> {
        Self::new(legs)
    }
}

impl From<Strategy> for Vec<Leg> {
    fn from(strategy: Strategy) -> Self {
        strategy.legs
    }
}
