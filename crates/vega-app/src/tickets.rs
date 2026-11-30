//! Close and roll tickets for a position held (docs/DESIGN.md section 8).
//!
//! Both build an [`OrderDraft`] that knows the position it acts on
//! ([`OrderDraft::with_holding`]), so validation can count the longs the
//! order leaves in place as cover: a roll that sells a new short against
//! longs already held passes, and one that would leave a short with
//! nothing behind it is refused with `UncoveredShort`, as before review.
//!
//! The review ticket prices an order three ways from the chain's quotes,
//! exactly, in dollars per share of one unit, positive a debit:
//!
//! - **natural**: buying at the ask and selling at the bid, what crossing
//!   every spread would pay now;
//! - **mid**: every leg at its mid;
//! - **opposite**: buying at the bid and selling at the ask, the best a
//!   patient order could hope for.
//!
//! So natural ≥ mid ≥ opposite, and a limit above the natural price pays
//! more than the market asks: [`limit_warning`] says so before review.

use vega_domain::{
    ChainSnapshot, Contract, Decimal, Instrument, Intent, OrderDraft, Price, Side, Strategy,
};

/// Why a ticket cannot be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TicketError {
    #[error("the position holds no such leg")]
    NotHeld,
    #[error("a roll needs a different contract to roll to")]
    SameContract,
    #[error("a roll stays on the position's underlying")]
    OtherUnderlying,
    #[error("the position already holds the contract rolled to")]
    AlreadyHeld,
}

/// The order that closes `position`: every leg reversed, closing.
pub fn close(position: &Strategy) -> OrderDraft {
    OrderDraft::close(position).with_holding(position)
}

/// The order that rolls one leg of `position` into `to`: the whole leg is
/// closed and the same quantity opened in `to`, on the same side. The
/// other legs stay, and count as cover for the new contract.
pub fn roll(
    position: &Strategy,
    leg: &Instrument,
    to: Contract,
) -> Result<OrderDraft, TicketError> {
    let held = position
        .legs()
        .iter()
        .find(|l| l.instrument == *leg)
        .ok_or(TicketError::NotHeld)?;
    let to = Instrument::Option(to);
    if to == *leg {
        return Err(TicketError::SameContract);
    }
    if let Instrument::Option(contract) = &to
        && contract.underlying != *position.underlying()
    {
        return Err(TicketError::OtherUnderlying);
    }
    if position.legs().iter().any(|l| l.instrument == to) {
        return Err(TicketError::AlreadyHeld);
    }
    let count = u64::from(held.quantity.abs());
    let (close_side, open_side) = if held.quantity.is_long() {
        (Side::Sell, Side::Buy)
    } else {
        (Side::Buy, Side::Sell)
    };
    let draft = OrderDraft::of_counts(
        position.underlying().clone(),
        [
            (leg.clone(), close_side, Intent::Close, count),
            (to, open_side, Intent::Open, count),
        ],
    );
    Ok(draft.with_holding(position))
}

/// An order's net price per unit three ways, in dollars per share,
/// positive a debit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TicketPrices {
    pub natural: Decimal,
    pub mid: Decimal,
    pub opposite: Decimal,
}

/// Why an order cannot be priced from the chain.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PriceError {
    #[error("leg {leg} is not in the chain")]
    NotQuoted { leg: usize },
    /// The side the natural price needs is zero: nobody is bidding (for a
    /// sale) or offering (for a purchase).
    #[error("leg {leg} has no market on the side it trades")]
    NoMarket { leg: usize },
    #[error("leg {leg} is shares beside options, which one net price cannot hold")]
    Shares { leg: usize },
}

/// `draft` priced from `chain`'s quotes.
pub fn prices(draft: &OrderDraft, chain: &ChainSnapshot) -> Result<TicketPrices, PriceError> {
    let mut out = TicketPrices {
        natural: Decimal::ZERO,
        mid: Decimal::ZERO,
        opposite: Decimal::ZERO,
    };
    let only_shares = draft
        .legs()
        .iter()
        .all(|l| matches!(l.instrument, Instrument::Shares(_)));
    for (i, leg) in draft.legs().iter().enumerate() {
        let Instrument::Option(contract) = &leg.instrument else {
            // An order of shares alone is priced at the chain's spot, which
            // has no quoted spread; shares beside options would need a
            // price per contract share, which no order here asks for.
            if !only_shares {
                return Err(PriceError::Shares { leg: i });
            }
            let sign = match leg.side {
                Side::Buy => Decimal::ONE,
                Side::Sell => -Decimal::ONE,
            };
            let at = sign * Decimal::from(leg.ratio) * chain.spot().value();
            out.natural += at;
            out.mid += at;
            out.opposite += at;
            continue;
        };
        let row = chain
            .get(contract.expiry, contract.strike, contract.right)
            .filter(|row| row.contract == contract)
            .ok_or(PriceError::NotQuoted { leg: i })?;
        let (bid, ask) = (row.quote.bid(), row.quote.ask());
        let ratio = Decimal::from(leg.ratio);
        let (sign, near, far) = match leg.side {
            Side::Buy => (Decimal::ONE, ask, bid),
            Side::Sell => (-Decimal::ONE, bid, ask),
        };
        if near == Price::ZERO {
            return Err(PriceError::NoMarket { leg: i });
        }
        out.natural += sign * ratio * near.value();
        out.mid += sign * ratio * row.quote.mid().value();
        out.opposite += sign * ratio * far.value();
    }
    Ok(out)
}

/// What is wrong with a limit, before review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitWarning {
    /// The limit pays more than crossing every spread would.
    BeyondNatural { natural: Decimal },
}

impl std::fmt::Display for LimitWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BeyondNatural { natural } => write!(
                f,
                "The limit is beyond the natural price of {natural}: it would pay more than the market asks."
            ),
        }
    }
}

/// A warning for `limit` against `prices`, if it needs one.
pub fn limit_warning(limit: Decimal, prices: &TicketPrices) -> Option<LimitWarning> {
    (limit > prices.natural).then_some(LimitWarning::BeyondNatural {
        natural: prices.natural,
    })
}
