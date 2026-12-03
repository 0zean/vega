//! What the app layer needs from the outside world, as small traits.
//!
//! Adapters implement these against real services; tests implement them
//! with in-memory fakes (docs/DESIGN.md section 4). Async methods return
//! `Send` futures so a use case can run on any executor thread.

use std::future::Future;
use std::sync::Arc;

use vega_domain::{
    Bar, ChainSnapshot, Decimal, Expiry, LegPrice, Money, NaiveDate, OrderState, ReviewedOrder,
    Split, Stat, SubmittedOrder, Symbol, Timestamp,
};

use crate::analysis::Analysis;
use crate::chain::ChainListing;
use crate::reconcile::Activity;

/// A failure reported by an adapter, in its own words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct PortError {
    pub message: String,
    /// A submission that got no clear answer: the order may or may not
    /// exist, and only asking for it by its client order id can tell.
    pub unanswered: bool,
}

impl PortError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unanswered: false,
        }
    }

    /// A submission left without a clear answer.
    pub fn unanswered(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unanswered: true,
        }
    }
}

/// Option chains for an underlying.
pub trait ChainSource {
    /// The chain for `underlying`, covering at least `expiries`.
    fn chain(
        &self,
        underlying: &Symbol,
        expiries: &[Expiry],
    ) -> impl Future<Output = Result<ChainSnapshot, PortError>> + Send;
}

/// Everything a broker lists for an underlying, with quotes and spot: the
/// raw material of a live chain (`chain::LiveChains::load`).
pub trait LiveChainSource {
    fn listing(
        &self,
        underlying: &Symbol,
    ) -> impl Future<Output = Result<ChainListing, PortError>> + Send;
}

/// An underlying's past: its daily bars and the splits that changed what
/// one share is (`history::price_history` puts the two together).
pub trait History {
    /// One bar per trading day from `from` to `to` inclusive, in date
    /// order, as traded: adjusted for nothing.
    fn daily_bars(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> impl Future<Output = Result<Vec<Bar>, PortError>> + Send;

    /// `symbol`'s forward and reverse splits with ex-dates from `from` to
    /// `to` inclusive, in ex-date order.
    fn splits(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> impl Future<Output = Result<Vec<Split>, PortError>> + Send;
}

/// A shared source is a source: one connection can serve several users.
impl<H: History + Send + Sync> History for Arc<H> {
    fn daily_bars(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> impl Future<Output = Result<Vec<Bar>, PortError>> + Send {
        self.as_ref().daily_bars(symbol, from, to)
    }

    fn splits(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> impl Future<Output = Result<Vec<Split>, PortError>> + Send {
        self.as_ref().splits(symbol, from, to)
    }
}

/// The only way the current time enters the app.
pub trait Clock {
    fn now(&self) -> Timestamp;
}

/// Where finished analyses go: the screen, in the desktop shell.
pub trait AnalysisSink {
    fn publish(&self, analysis: &Analysis);
}

/// Where live market snapshots go: the screen and the analyses behind it.
pub trait SnapshotSink {
    fn publish(&self, snapshot: Arc<ChainSnapshot>);
}

/// Somewhere to keep secrets: the operating system's keychain in the app.
///
/// Values are returned as given and must never be logged. Deleting a key
/// that is not there succeeds.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, PortError>;
    fn set(&self, key: &str, value: &str) -> Result<(), PortError>;
    fn delete(&self, key: &str) -> Result<(), PortError>;
}

/// The account's figures, as the top bar shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balances {
    /// Net liquidation value: what the account is worth now.
    pub net_liquidation: Money,
    /// Net liquidation now less at the previous close.
    pub day_pnl: Money,
    pub cash: Money,
    pub buying_power: Money,
    /// Unavailable when the broker does not report it, as for an account
    /// not approved for options.
    pub options_buying_power: Stat<Money>,
}

/// The reason code when the broker leaves a figure out.
pub const NOT_REPORTED: &str = "not_reported";

/// What a holding is in: an option, by its OCC symbol, or shares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeldInstrument {
    Option(vega_domain::OccSymbol),
    Shares(vega_domain::Symbol),
}

/// One holding as the broker reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionLeg {
    pub instrument: HeldInstrument,
    /// Contracts or shares, signed: negative is short. Never zero.
    pub quantity: i64,
    /// What it was entered at on average, per share.
    pub average_entry: vega_domain::Price,
}

/// What the broker says about selling a stock short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetRecord {
    /// It can be sold short at all.
    pub shortable: bool,
    /// Shares to borrow are readily had. When false, a short sale may not
    /// be filled, and an assigned short call leaves a short that is costly
    /// to carry.
    pub easy_to_borrow: bool,
}

impl AssetRecord {
    /// Whether short shares are a practical hedge.
    pub fn borrowable(&self) -> bool {
        self.shortable && self.easy_to_borrow
    }
}

/// The brokerage account's balances and holdings.
pub trait AccountSource {
    fn balances(&self) -> impl Future<Output = Result<Balances, PortError>> + Send;

    /// Every position the account holds now.
    fn positions(&self) -> impl Future<Output = Result<Vec<PositionLeg>, PortError>> + Send;

    /// The broker's record of `symbol` as something to sell short. A
    /// broker that keeps none says so.
    fn asset(
        &self,
        symbol: &Symbol,
    ) -> impl Future<Output = Result<AssetRecord, PortError>> + Send {
        let symbol = symbol.clone();
        async move {
            Err(PortError::new(format!(
                "the broker gives no asset record for {symbol}"
            )))
        }
    }

    /// The option events (assignment, exercise, expiry, and the share
    /// trades they make) the account's activities record, dated `since` or
    /// later, oldest first. A broker that reports none says so.
    fn activities(
        &self,
        _since: NaiveDate,
    ) -> impl Future<Output = Result<Vec<Activity>, PortError>> + Send {
        async { Err(PortError::new("the broker reports no account activities")) }
    }
}

/// An order as the broker holds it: how fills missed on the trade stream
/// are found again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderReport {
    pub broker_id: String,
    pub client_order_id: String,
    pub state: OrderState,
    /// Units filled so far.
    pub filled: Decimal,
    /// The average net price per unit of what has filled.
    pub average_price: Option<Decimal>,
    /// When it last filled, if the broker says.
    pub filled_at: Option<Timestamp>,
    /// The average price each leg has filled at, where the broker says.
    pub leg_prices: Vec<LegPrice>,
}

/// Where orders go. `submit` takes only a [`ReviewedOrder`]: an order that
/// passed every local check and carries the risk you confirmed
/// (docs/DESIGN.md section 5). A draft does not type-check.
pub trait OrderGateway {
    /// The id `order` is sent under, the same every time it is asked: what
    /// the journal records the order by before it is sent.
    fn client_order_id(&self, order: &ReviewedOrder) -> String;

    /// The order sent under `client_order_id` as the broker holds it now,
    /// or `None` when it holds no such order.
    fn report(
        &self,
        client_order_id: &str,
    ) -> impl Future<Output = Result<Option<OrderReport>, PortError>> + Send;

    /// Whether `order` can be written as an order this broker takes: what
    /// can be known before sending is said at review, not at submission.
    /// A gateway with no such limits accepts everything.
    fn check(&self, _order: &ReviewedOrder) -> Result<(), PortError> {
        Ok(())
    }

    /// Sends `order`. An error with [`PortError::unanswered`] set means it
    /// may have reached the broker all the same.
    fn submit(
        &self,
        order: &ReviewedOrder,
    ) -> impl Future<Output = Result<SubmittedOrder, PortError>> + Send;

    /// Asks the broker to cancel an order; the trade stream reports when
    /// it is cancelled.
    fn cancel(&self, broker_id: &str) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// Plan unit M4-01 check 1, as doctests: handing `submit` an `OrderDraft`
/// does not compile, and the same call with a `ReviewedOrder` does, so the
/// first fails for the type and nothing else.
///
/// ```compile_fail
/// use vega_app::ports::OrderGateway;
/// use vega_domain::OrderDraft;
///
/// fn send(gateway: &impl OrderGateway, draft: &OrderDraft) {
///     let _ = gateway.submit(draft);
/// }
/// ```
///
/// ```
/// use vega_app::ports::OrderGateway;
/// use vega_domain::ReviewedOrder;
///
/// fn send(gateway: &impl OrderGateway, reviewed: &ReviewedOrder) {
///     let _ = gateway.submit(reviewed);
/// }
/// ```
///
/// Nor can a reviewed order be made without review:
///
/// ```compile_fail
/// use vega_domain::{OrderDraft, ReviewId, ReviewedOrder, RiskSummary};
///
/// fn forge(draft: OrderDraft) -> ReviewedOrder {
///     let risk = RiskSummary { max_loss: None, buying_power: None };
///     ReviewedOrder { draft, risk, id: ReviewId::new(1) }
/// }
/// ```
#[cfg(doctest)]
pub mod m4_01_submit_takes_only_a_reviewed_order {}
