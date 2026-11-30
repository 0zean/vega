//! Close and roll tickets for a position held (docs/DESIGN.md section 8).
//!
//! Both build an [`OrderDraft`] that knows the position it acts on
//! ([`OrderDraft::with_holding`]), so validation can count the longs the
//! order leaves in place as cover: a roll that sells a new short against
//! longs already held passes, and one that would leave a short with
//! nothing behind it is refused with `UncoveredShort`, as before review.

use vega_domain::{Contract, Instrument, Intent, OrderDraft, Side, Strategy};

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
