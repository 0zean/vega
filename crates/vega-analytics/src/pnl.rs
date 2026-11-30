//! Profit and loss of a position from its fills and current marks
//! (docs/DESIGN.md sections 6 and 8).
//!
//! A [`Ledger`] holds one strategy's fills, leg by leg, at average cost:
//!
//! - A fill that adds to a position (or opens one) adds its cash to the
//!   cost: `quantity × price × multiplier`, so a sale's cost is negative.
//! - A fill that reduces a position realises the difference between what
//!   the reduced part brings and its share of the average cost; any part of
//!   the fill beyond flat opens a position the other way.
//!
//! Unrealised P&L marks each open leg at its quote's mark (the mid of a
//! fresh two-sided quote). A leg without one is `Unavailable`, with the
//! quote's reason, never priced at zero or at a stale mid; the total then
//! sums the legs that have a mark and says which are missing, so a partial
//! figure cannot pass for a whole one.

use vega_domain::{Decimal, Instrument, Money, Price, Stat};

/// One leg's share of a fill: `quantity` units (positive bought, negative
/// sold) at `price` per share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fill {
    pub instrument: Instrument,
    pub quantity: i64,
    pub price: Price,
}

/// An open leg: its signed quantity and what it cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenLeg {
    pub instrument: Instrument,
    pub quantity: i64,
    /// Cash paid to open, negative for a credit.
    pub cost: Money,
}

/// One open leg, marked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedLeg {
    pub instrument: Instrument,
    pub quantity: i64,
    pub cost: Money,
    /// What closing at the mark would bring: `quantity × mark × multiplier`.
    pub value: Stat<Money>,
    pub unrealised: Stat<Money>,
}

/// The sum of the legs that have a mark, and the instruments that do not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Total {
    pub amount: Money,
    /// Legs left out of `amount` for want of a mark.
    pub missing: Vec<Instrument>,
}

impl Total {
    /// Some legs are left out: the amount is not the position's.
    pub fn is_partial(&self) -> bool {
        !self.missing.is_empty()
    }
}

/// A strategy's P&L at its marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pnl {
    /// Net cost of what is open.
    pub cost: Money,
    pub realised: Money,
    pub legs: Vec<MarkedLeg>,
    pub unrealised: Total,
}

/// One strategy's fills at average cost.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ledger {
    open: Vec<OpenLeg>,
    realised: Money,
}

fn cash(quantity: i64, price: Price, instrument: &Instrument) -> Decimal {
    Decimal::from(quantity) * price.value() * Decimal::from(instrument.multiplier().get())
}

impl Ledger {
    pub fn new() -> Self {
        Self::default()
    }

    /// The ledger after `fills`, in order.
    pub fn of(fills: impl IntoIterator<Item = Fill>) -> Self {
        let mut ledger = Self::new();
        fills.into_iter().for_each(|f| ledger.apply(&f));
        ledger
    }

    pub fn apply(&mut self, fill: &Fill) {
        if fill.quantity == 0 {
            return;
        }
        let index = match self
            .open
            .iter()
            .position(|l| l.instrument == fill.instrument)
        {
            Some(i) => i,
            None => {
                self.open.push(OpenLeg {
                    instrument: fill.instrument.clone(),
                    quantity: 0,
                    cost: Money::ZERO,
                });
                self.open.len() - 1
            }
        };
        let leg = &mut self.open[index];
        let mut rest = fill.quantity;
        // The part that reduces the position, up to flat.
        if leg.quantity != 0 && leg.quantity.signum() != rest.signum() {
            let closing = -rest.signum() * rest.abs().min(leg.quantity.abs());
            let basis = leg.cost.amount() * Decimal::from(closing) / Decimal::from(leg.quantity);
            let proceeds = cash(closing, fill.price, &leg.instrument);
            self.realised = self.realised + Money::new(proceeds - basis);
            leg.quantity -= closing;
            leg.cost = Money::new(leg.cost.amount() - basis);
            rest += closing;
        }
        // Whatever is left adds to the position, or opens it the other way.
        if rest != 0 {
            leg.quantity += rest;
            leg.cost = Money::new(leg.cost.amount() + cash(rest, fill.price, &leg.instrument));
        }
        if leg.quantity == 0 {
            self.open.remove(index);
        }
    }

    /// The open legs, in the order first filled.
    pub fn open(&self) -> &[OpenLeg] {
        &self.open
    }

    /// Net cost of the open legs.
    pub fn cost(&self) -> Money {
        self.open.iter().map(|l| l.cost).sum()
    }

    pub fn realised(&self) -> Money {
        self.realised
    }

    /// P&L with each open leg marked by `mark`, typically its quote's
    /// [`vega_domain::Quote::mark`].
    pub fn marked(&self, mut mark: impl FnMut(&Instrument) -> Stat<Price>) -> Pnl {
        let legs: Vec<MarkedLeg> = self
            .open
            .iter()
            .map(|leg| {
                let value = mark(&leg.instrument)
                    .map(|price| Money::new(cash(leg.quantity, price, &leg.instrument)));
                let unrealised = value.clone().map(|v| v - leg.cost);
                MarkedLeg {
                    instrument: leg.instrument.clone(),
                    quantity: leg.quantity,
                    cost: leg.cost,
                    value,
                    unrealised,
                }
            })
            .collect();
        let unrealised = Total {
            amount: legs
                .iter()
                .filter_map(|l| l.unrealised.value().copied())
                .sum(),
            missing: legs
                .iter()
                .filter(|l| !l.unrealised.is_available())
                .map(|l| l.instrument.clone())
                .collect(),
        };
        Pnl {
            cost: self.cost(),
            realised: self.realised,
            legs,
            unrealised,
        }
    }
}
