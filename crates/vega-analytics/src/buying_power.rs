//! A local estimate of an order's buying-power effect (docs/DESIGN.md
//! sections 6 and 9).
//!
//! Alpaca offers no order preview, so the review ticket shows this instead,
//! labelled as an estimate and reconciled against the account after the
//! fill. Hence every result is an [`Estimate`], never a bare amount.
//!
//! **Rule.** The opening legs are grouped as validation matches them, each
//! short with the longs that cover it, and each group belongs to the first
//! expiry among its legs. The requirement is the net cash paid plus, for
//! each expiry, the worst its groups can be worth together, when that is a
//! loss:
//!
//! ```text
//! requirement = net debit + Σ over expiries of max(0, −min over S of V_e(S))
//! ```
//!
//! Groups in one expiry settle at one price, so they are worst-cased at one
//! price: an iron condor can lose on one wing only. Groups in different
//! expiries settle at different prices, so their worst cases are summed: a
//! December call spread and a January put spread can both finish at full
//! loss.
//!
//! `V_e(S)` values every opening option at intrinsic, `max(S − K, 0)` or
//! `max(K − S, 0)` times contracts × multiplier, signed by side, and shares
//! at `S`. A long that expires later is worth at least its intrinsic value,
//! so this is the strike-based rule brokers use for spreads, calendars and
//! diagonals: a debit spread needs its debit, a credit spread its width less
//! the credit, an iron condor its wider wing less the credit, a same-strike
//! calendar its debit, and a diagonal its strike gap on the shorts plus its
//! debit. A lone short put is cash-secured: strike × 100 less the credit.
//!
//! `V` is piecewise linear with kinks at the strikes, so its minimum is at
//! zero or at a strike unless it falls without limit as the price rises,
//! which an uncovered short call does: that is [`BuyingPowerError::Unbounded`].
//!
//! Short calls covered by shares already held carry no requirement and are
//! left out, 100 shares a contract across the order's quantity. Closing legs
//! carry none either: their cash is in the net, and what they release is the
//! account's to recompute. A roll whose new short is covered by a long held
//! outside the order is therefore overstated here; the reconciliation after
//! the fill corrects it.

use std::fmt;

use serde::Serialize;
use vega_domain::{Decimal, Instrument, Intent, Money, OrderDraft, Permissions, Right, Side};

/// An amount computed locally by rule, not reported by the broker. The
/// ticket shows it as an estimate; the account's own figure replaces it
/// after the fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Estimate(Money);

impl Estimate {
    /// The estimated amount: positive is buying power used, negative freed.
    pub fn amount(&self) -> Money {
        self.0
    }
}

impl fmt::Display for Estimate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "≈ {} (estimate)", self.0)
    }
}

/// Why no estimate can be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BuyingPowerError {
    #[error("the order has no limit price, so its cash is unknown")]
    NoLimit,
    #[error("the order's opening legs can lose without limit as the price rises")]
    Unbounded,
    /// Validation refuses the order, so there is nothing to estimate.
    #[error("the order would be refused, so it has no estimate")]
    Refused,
}

/// One opening leg, in dollars of value per $1 of the underlying.
#[derive(Debug, Clone, Copy)]
enum Term {
    Call { strike: Decimal, size: Decimal },
    Put { strike: Decimal, size: Decimal },
    Shares { size: Decimal },
}

impl Term {
    fn value_at(&self, spot: Decimal) -> Decimal {
        match *self {
            Self::Call { strike, size } => size * (spot - strike).max(Decimal::ZERO),
            Self::Put { strike, size } => size * (strike - spot).max(Decimal::ZERO),
            Self::Shares { size } => size * spot,
        }
    }

    /// Dollars per $1 once the price is above every strike.
    fn upside_slope(&self) -> Decimal {
        match *self {
            Self::Call { size, .. } | Self::Shares { size } => size,
            Self::Put { .. } => Decimal::ZERO,
        }
    }
}

/// The estimated buying-power effect of `order` at its limit.
pub fn estimate(
    order: &OrderDraft,
    permissions: &Permissions,
) -> Result<Estimate, BuyingPowerError> {
    let limit = order.limit().ok_or(BuyingPowerError::NoLimit)?;
    let quantity = Decimal::from(order.quantity());

    // The net limit is per share of one unit; an order with options is
    // priced per contract share, so its cash scales by the multiplier.
    let multiplier = order
        .legs()
        .iter()
        .find_map(|leg| match &leg.instrument {
            Instrument::Option(contract) => Some(contract.multiplier.get()),
            Instrument::Shares(_) => None,
        })
        .unwrap_or(1);
    let debit = limit * quantity * Decimal::from(multiplier);

    let mut at_risk = Decimal::ZERO;
    for terms in by_expiry(order, permissions) {
        at_risk += worst_loss(&terms)?;
    }
    // A loss without limit is said as that. Anything else validation
    // refuses has a figure that would describe an order nobody can send.
    if order.validate(permissions).is_err() {
        return Err(BuyingPowerError::Refused);
    }
    Ok(Estimate(Money::new(debit + at_risk)))
}

/// The most `terms` can lose together at one price: zero when they cannot.
fn worst_loss(terms: &[Term]) -> Result<Decimal, BuyingPowerError> {
    let slope: Decimal = terms.iter().map(Term::upside_slope).sum();
    if slope < Decimal::ZERO {
        return Err(BuyingPowerError::Unbounded);
    }
    let mut kinks: Vec<Decimal> = std::iter::once(Decimal::ZERO)
        .chain(terms.iter().filter_map(|t| match *t {
            Term::Call { strike, .. } | Term::Put { strike, .. } => Some(strike),
            Term::Shares { .. } => None,
        }))
        .collect();
    kinks.sort();
    kinks.dedup();
    let worst = kinks
        .iter()
        .map(|&spot| terms.iter().map(|t| t.value_at(spot)).sum::<Decimal>())
        .min()
        .expect("zero is always a kink");
    Ok((-worst).max(Decimal::ZERO))
}

/// The opening legs' terms, one set for each expiry that settles on its
/// own: a leg goes with the first expiry in its cover group, so a later
/// long stays with the short it covers. Shares have no expiry and go with
/// the first set, where the calls they cover are worst-cased with them.
fn by_expiry(order: &OrderDraft, permissions: &Permissions) -> Vec<Vec<Term>> {
    let expiry_of = |leg: usize| match &order.legs()[leg].instrument {
        Instrument::Option(contract) => Some(contract.expiry),
        Instrument::Shares(_) => None,
    };
    let mut settles = vec![None; order.legs().len()];
    for group in order.cover_groups(permissions) {
        let first = group.iter().filter_map(|&leg| expiry_of(leg)).min();
        for leg in group {
            settles[leg] = first;
        }
    }
    let mut expiries: Vec<_> = settles.iter().flatten().copied().collect();
    expiries.sort();
    expiries.dedup();
    let mut sets: Vec<Vec<Term>> = vec![Vec::new(); expiries.len().max(1)];
    for (leg, term) in terms(order, permissions) {
        let set = settles[leg]
            .and_then(|expiry| expiries.iter().position(|e| *e == expiry))
            .unwrap_or(0);
        sets[set].push(term);
    }
    sets
}

fn opening(order: &OrderDraft) -> impl Iterator<Item = (usize, &vega_domain::OrderLeg)> {
    order
        .legs()
        .iter()
        .enumerate()
        .filter(|(_, leg)| leg.intent == Intent::Open)
}

/// The opening legs as value terms over the whole quantity, each with its
/// leg's place in the order, less the short calls that held shares cover.
fn terms(order: &OrderDraft, permissions: &Permissions) -> Vec<(usize, Term)> {
    let quantity = Decimal::from(order.quantity());
    let mut held = Decimal::from(permissions.shares_held.max(0));

    // Held shares cover the lowest strikes first: those calls cost most.
    let mut legs: Vec<_> = opening(order).collect();
    legs.sort_by_key(|(_, leg)| match &leg.instrument {
        Instrument::Option(contract) => Some(contract.strike),
        Instrument::Shares(_) => None,
    });

    let mut terms = Vec::with_capacity(legs.len());
    for (index, leg) in legs {
        let sign = match leg.side {
            Side::Buy => Decimal::ONE,
            Side::Sell => -Decimal::ONE,
        };
        let units = Decimal::from(leg.ratio) * quantity;
        match &leg.instrument {
            Instrument::Shares(_) => terms.push((index, Term::Shares { size: sign * units })),
            Instrument::Option(contract) => {
                let per = Decimal::from(contract.multiplier.get());
                let mut contracts = units;
                if leg.side == Side::Sell && contract.right == Right::Call {
                    let covered = (held / per).floor().min(contracts);
                    held -= covered * per;
                    contracts -= covered;
                }
                let size = sign * contracts * per;
                let strike = contract.strike.value();
                terms.push((
                    index,
                    match contract.right {
                        Right::Call => Term::Call { strike, size },
                        Right::Put => Term::Put { strike, size },
                    },
                ));
            }
        }
    }
    terms
}
