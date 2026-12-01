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
//!
//! Those prices are only as good as they are recent, so a ticket is also
//! checked for [`freshness`] on the clock: the chain must have been fetched
//! within [`CHAIN_MAX_AGE`], and every option leg's quote must be two-sided
//! and, while the market is open, no older than [`QUOTE_MAX_AGE`]. Outside
//! the session nothing is quoting, so an order can be staged for the next
//! one from the market's last quotes: a leg's quote then need only be
//! within [`CLOSED_QUOTE_MAX_AGE`] of the chain's newest.

use vega_domain::{
    ChainSnapshot, Contract, Decimal, Instrument, Intent, OrderDraft, Price, QuoteQuality, Side,
    Strategy, TimeDelta, Timestamp, in_regular_session,
};

/// How long ago a chain may have been fetched and still price a ticket.
pub const CHAIN_MAX_AGE: TimeDelta = TimeDelta::seconds(60);

/// How old, on the clock, a leg's quote may be and still price a ticket
/// while the market is open.
pub const QUOTE_MAX_AGE: TimeDelta = TimeDelta::seconds(30);

/// Outside the session, how far behind the chain's newest quote a leg's
/// may be: one last quoted well before the close is not a closing price.
pub const CLOSED_QUOTE_MAX_AGE: TimeDelta = TimeDelta::minutes(15);

/// Said on a ticket priced outside the regular session.
pub const MARKET_CLOSED: &str = "The market is closed, so these are its last quotes, not live ones. Check the prices again before the order can fill.";

/// [`MARKET_CLOSED`] when `now` is outside the regular session.
pub fn session_note(now: Timestamp) -> Option<&'static str> {
    (!in_regular_session(now)).then_some(MARKET_CLOSED)
}

/// Why a ticket's prices cannot be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unfresh {
    /// The chain was fetched `age` ago, or never by the clock.
    #[error(
        "The chain was loaded {} ago, so its prices may have moved. Reload it to price this order.",
        age_text(*age)
    )]
    StaleChain { age: Option<TimeDelta> },
    /// Leg `leg`, counting from 0, has a quote that is not two-sided and
    /// recent.
    #[error("Leg {}'s quote is {}, so the order cannot be priced from it.", leg + 1, quality_text(*quality))]
    Quote { leg: usize, quality: QuoteQuality },
}

impl Unfresh {
    /// `stale_chain`, or the quote's quality: `quote_crossed`,
    /// `quote_one_sided`, `quote_empty` or `quote_stale`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::StaleChain { .. } => "stale_chain",
            Self::Quote { quality, .. } => quality.reason_code(),
        }
    }
}

fn age_text(age: Option<TimeDelta>) -> String {
    match age {
        None => "an unknown time".to_string(),
        Some(age) if age < TimeDelta::minutes(2) => format!("{} seconds", age.num_seconds()),
        Some(age) if age < TimeDelta::hours(2) => format!("{} minutes", age.num_minutes()),
        Some(age) => format!("{} hours", age.num_hours()),
    }
}

fn quality_text(quality: QuoteQuality) -> &'static str {
    match quality {
        QuoteQuality::TwoSided => "two-sided",
        QuoteQuality::Crossed => "crossed (bid above ask)",
        QuoteQuality::OneSided => "one-sided",
        QuoteQuality::Empty => "empty (no bid or ask)",
        QuoteQuality::Stale => "stale (too old to price an order from)",
    }
}

/// What is wrong with pricing `draft` from `chain` at `now`, if anything:
/// the chain was fetched (at `fetched`) more than [`CHAIN_MAX_AGE`] ago, or
/// the first option leg whose quote is not two-sided and recent. In the
/// regular session recent is within [`QUOTE_MAX_AGE`] of `now`: a quote's
/// age is its age on the clock, not against the chain's newest quote.
/// Outside it, recent is within [`CLOSED_QUOTE_MAX_AGE`] of the chain's
/// newest quote, so an order can be staged from the last quotes of the
/// day. A leg the chain does not list is left to [`prices`] to report.
pub fn freshness(
    draft: &OrderDraft,
    chain: &ChainSnapshot,
    fetched: Option<Timestamp>,
    now: Timestamp,
) -> Result<(), Unfresh> {
    let age = fetched.map(|at| now - at);
    if age.is_none_or(|age| age > CHAIN_MAX_AGE) {
        return Err(Unfresh::StaleChain { age });
    }
    for (leg, order_leg) in draft.legs().iter().enumerate() {
        let Instrument::Option(contract) = &order_leg.instrument else {
            continue;
        };
        let Some(row) = chain
            .get(contract.expiry, contract.strike, contract.right)
            .filter(|row| row.contract == contract)
        else {
            continue;
        };
        let quality = if in_regular_session(now) {
            row.quote.quality(now, QUOTE_MAX_AGE)
        } else {
            row.quote.quality(chain.as_of(), CLOSED_QUOTE_MAX_AGE)
        };
        if quality != QuoteQuality::TwoSided {
            return Err(Unfresh::Quote { leg, quality });
        }
    }
    Ok(())
}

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
