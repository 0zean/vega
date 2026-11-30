//! Reviewed orders as Alpaca `POST /v2/orders` bodies (docs/DESIGN.md
//! section 9). Field names follow Alpaca's documentation and the M1-11
//! probe; M4-10 confirms them against recorded replies.
//!
//! Only a [`ReviewedOrder`] can be mapped, so a body exists only for an
//! order that passed every local check and whose risk you confirmed.
//!
//! - Several legs make one `mleg` order: `qty` is the number of units and
//!   each leg's `ratio_qty` its share of a unit. `limit_price` is the net
//!   per unit, positive a debit and negative a credit, as the review set it.
//! - One leg makes a simple order on that symbol: `qty` is the contracts
//!   (or shares), and `limit_price` the price per share, never negative;
//!   the side says which way the cash goes.
//! - Every option leg carries its `position_intent`: `buy_to_open`,
//!   `sell_to_open`, `buy_to_close` or `sell_to_close`.
//! - Orders are `limit` and `day`.
//! - `client_order_id` is made from the review's id alone, so resending the
//!   same review is refused by Alpaca as a duplicate rather than placed
//!   twice, while a new review of the same draft is a new order.

use serde::Serialize;
use vega_domain::{
    Decimal, Deliverable, Instrument, Intent, OccSymbol, OrderLeg, ReviewId, ReviewedOrder, Side,
};

/// Why a reviewed order cannot be written as an Alpaca order.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OrderMappingError {
    /// Alpaca's multi-leg orders hold options only.
    #[error("leg {leg} is shares, which a multi-leg order cannot hold")]
    SharesInMultiLeg { leg: usize },
    /// An adjusted contract trades under its own root (`UVXY1`), which the
    /// domain contract does not keep; writing its terms under the plain root
    /// would name a different series.
    #[error("leg {leg} is an adjusted contract, whose option symbol is not known here")]
    AdjustedSymbolUnknown { leg: usize },
    #[error("leg {leg}'s terms cannot be written as an option symbol")]
    NoSymbol { leg: usize },
    #[error("the limit {limit} is finer than a cent")]
    SubPenny { limit: Decimal },
    /// A single buy at a credit, or a single sell at a debit.
    #[error("a single {side} cannot have a limit of {limit}")]
    WrongWay { side: &'static str, limit: Decimal },
}

/// The body of `POST /v2/orders`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrderRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_class: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_intent: Option<&'static str>,
    pub qty: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub limit_price: String,
    pub time_in_force: &'static str,
    pub client_order_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legs: Option<Vec<LegRequest>>,
}

/// One leg of an `mleg` order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LegRequest {
    pub symbol: String,
    pub ratio_qty: String,
    pub side: &'static str,
    pub position_intent: &'static str,
}

/// The client order id for a review: `vega-` and the id in 32 hex digits.
pub fn client_order_id(id: ReviewId) -> String {
    format!("vega-{:032x}", id.value())
}

/// The request that places `order`.
pub fn order_request(order: &ReviewedOrder) -> Result<OrderRequest, OrderMappingError> {
    let draft = order.order();
    let limit = order.limit();
    if limit.round_dp(2) != limit {
        return Err(OrderMappingError::SubPenny { limit });
    }
    let client_order_id = client_order_id(order.id());

    if let [leg] = draft.legs() {
        let (symbol, intent) = match &leg.instrument {
            Instrument::Shares(symbol) => (symbol.to_string(), None),
            Instrument::Option(_) => (option_symbol(0, leg)?, Some(intent(leg))),
        };
        let wrong_way = match leg.side {
            Side::Buy => limit < Decimal::ZERO,
            Side::Sell => limit > Decimal::ZERO,
        };
        if wrong_way {
            return Err(OrderMappingError::WrongWay {
                side: side(leg),
                limit,
            });
        }
        return Ok(OrderRequest {
            order_class: None,
            symbol: Some(symbol),
            side: Some(side(leg)),
            position_intent: intent,
            qty: (u64::from(leg.ratio) * u64::from(draft.quantity())).to_string(),
            kind: "limit",
            limit_price: cents(limit.abs()),
            time_in_force: "day",
            client_order_id,
            legs: None,
        });
    }

    let legs = draft
        .legs()
        .iter()
        .enumerate()
        .map(|(i, leg)| {
            if let Instrument::Shares(_) = leg.instrument {
                return Err(OrderMappingError::SharesInMultiLeg { leg: i });
            }
            Ok(LegRequest {
                symbol: option_symbol(i, leg)?,
                ratio_qty: leg.ratio.to_string(),
                side: side(leg),
                position_intent: intent(leg),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(OrderRequest {
        order_class: Some("mleg"),
        symbol: None,
        side: None,
        position_intent: None,
        qty: draft.quantity().to_string(),
        kind: "limit",
        limit_price: cents(limit),
        time_in_force: "day",
        client_order_id,
        legs: Some(legs),
    })
}

/// Two decimal places, as Alpaca prices are written.
fn cents(price: Decimal) -> String {
    format!("{price:.2}")
}

fn side(leg: &OrderLeg) -> &'static str {
    match leg.side {
        Side::Buy => "buy",
        Side::Sell => "sell",
    }
}

fn intent(leg: &OrderLeg) -> &'static str {
    match (leg.side, leg.intent) {
        (Side::Buy, Intent::Open) => "buy_to_open",
        (Side::Sell, Intent::Open) => "sell_to_open",
        (Side::Buy, Intent::Close) => "buy_to_close",
        (Side::Sell, Intent::Close) => "sell_to_close",
    }
}

fn option_symbol(i: usize, leg: &OrderLeg) -> Result<String, OrderMappingError> {
    let Instrument::Option(contract) = &leg.instrument else {
        unreachable!("only option legs are given symbols here");
    };
    if contract.deliverable == Deliverable::NonStandard {
        return Err(OrderMappingError::AdjustedSymbolUnknown { leg: i });
    }
    OccSymbol::new(
        contract.underlying.clone(),
        contract.expiry,
        contract.right,
        contract.strike,
    )
    .map(|s| s.to_string())
    .map_err(|_| OrderMappingError::NoSymbol { leg: i })
}
