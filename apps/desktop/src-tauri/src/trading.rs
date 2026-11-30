//! The review ticket and the guard on live orders (docs/DESIGN.md
//! section 11).
//!
//! **Flow.** `ticket` prices a strategy's order from the chain (natural,
//! mid and opposite, exactly), checks the limit against the natural price,
//! estimates buying power and runs every local check, changing nothing.
//! `review_order` does the same and, if it passes, keeps the
//! [`ReviewedOrder`] under a fresh review id, with the analysis bytes the
//! screen last showed for that strategy. `submit_order` takes only such an
//! id: there is no other way to send an order. A review is used once; a
//! failed submission keeps it, and resending it cannot place a second order
//! (M4-03's client order id).
//!
//! **Environment.** The session's environment is fixed at start, paper by
//! default. On live, nothing is sent until live trading is enabled for the
//! session with [`LIVE_CONFIRMATION`]; the account view says when it is on,
//! and the top bar shows it for as long as it is.
//!
//! **Review ids** are the session's start time in nanoseconds in the high
//! 64 bits and a counter in the low, so they are unique across sessions
//! without randomness.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vega_analytics::buying_power;
use vega_analytics::payoff::ExpiryPayoff;
use vega_app::ports::{Clock, OrderGateway};
use vega_app::tickets;
use vega_domain::{
    ChainSnapshot, Decimal, Environment, Instrument, Intent, Money, OccSymbol, OrderDraft,
    OrderState, OrderTracker, OrderUpdate, Permissions, ReviewId, ReviewedOrder, RiskSummary, Side,
    Strategy, SubmittedOrder, Timestamp,
};

use crate::commands::{Shell, resolve};
use crate::dto::{
    AnalysisSource, AnalyzeRequest, IpcError, MaxLossView, ModelRequest, OrderStatusView,
    ReviewedView, SubmittedView, TicketLegView, TicketRequest, TicketView, TradeRequest,
};

/// What must be sent to enable live trading for the session.
pub const LIVE_CONFIRMATION: &str = "enable live trading";

/// What the shell assumes the account may trade until it reads the
/// approval level from the account: Alpaca's level 3, which paper
/// accounts have. Alpaca checks again at submission.
pub const ASSUMED_PERMISSIONS: Permissions = Permissions {
    options_level: 3,
    shares_held: 0,
};

/// A review waiting to be submitted.
#[derive(Debug, Clone)]
struct Pending {
    order: ReviewedOrder,
    /// The analysis message the screen showed for this strategy.
    analysis: Option<Vec<u8>>,
}

/// Reviews, orders sent, and the live-trading switch.
#[derive(Debug)]
pub struct Trading {
    live_enabled: AtomicBool,
    session: u64,
    next: AtomicU64,
    reviews: Mutex<HashMap<u128, Pending>>,
    submitted: Mutex<HashMap<String, SubmittedOrder>>,
    tracker: Mutex<OrderTracker>,
    /// The last analysis sent to the screen, and its request.
    shown: Mutex<Option<(AnalyzeRequest, Vec<u8>)>>,
}

impl Trading {
    pub fn new(started: &Timestamp) -> Self {
        Self {
            live_enabled: AtomicBool::new(false),
            session: started.timestamp_nanos_opt().unwrap_or_default() as u64,
            next: AtomicU64::new(1),
            reviews: Mutex::default(),
            submitted: Mutex::default(),
            tracker: Mutex::default(),
            shown: Mutex::default(),
        }
    }

    pub fn live_enabled(&self) -> bool {
        self.live_enabled.load(Ordering::SeqCst)
    }

    fn next_id(&self) -> ReviewId {
        let n = self.next.fetch_add(1, Ordering::SeqCst);
        ReviewId::new((u128::from(self.session) << 64) | u128::from(n))
    }

    /// Remembers what the screen was last sent.
    pub fn record_shown(&self, request: &AnalyzeRequest, bytes: &[u8]) {
        *lock(&self.shown) = Some((request.clone(), bytes.to_vec()));
    }

    fn shown_for(&self, source: &AnalysisSource) -> Option<Vec<u8>> {
        lock(&self.shown)
            .as_ref()
            .filter(|(request, _)| request.source == *source)
            .map(|(_, bytes)| bytes.clone())
    }

    /// The order tracker the trade stream feeds.
    pub fn tracker(&self) -> &Mutex<OrderTracker> {
        &self.tracker
    }

    /// An order sent this session, by broker id.
    pub fn submitted(&self, broker_id: &str) -> Option<SubmittedOrder> {
        lock(&self.submitted).get(broker_id).cloned()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn invalid(message: impl Into<String>) -> IpcError {
    IpcError::Invalid {
        message: message.into(),
    }
}

/// A ticket, and what review needs from it.
struct Built {
    draft: OrderDraft,
    view: TicketView,
    risk: RiskSummary,
}

/// The order ticket for `request`, changing nothing.
pub fn ticket<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &TicketRequest,
) -> Result<TicketView, IpcError> {
    Ok(build(shell, request)?.view)
}

fn build<K: Clock, A>(shell: &Shell<K, A>, request: &TicketRequest) -> Result<Built, IpcError> {
    let (strategy, chain) = strategy_and_chain(shell, &request.source)?;
    let draft = match &request.trades {
        None => OrderDraft::open(&strategy),
        Some(trades) => trade_draft(&strategy, &chain, trades)?,
    };
    let prices = tickets::prices(&draft, &chain).map_err(|e| invalid(e.to_string()))?;
    let limit = match request.limit.as_deref().map(str::trim) {
        None | Some("") => to_cent(prices.mid),
        Some(text) => {
            Decimal::from_str(text).map_err(|_| invalid(format!("`{text}` is not a price")))?
        }
    };
    let draft = draft.with_limit(limit);
    let permissions = ASSUMED_PERMISSIONS;
    let problem = if limit.round_dp(2) != limit {
        Some(format!("The limit {limit} is finer than a cent."))
    } else {
        draft.validate(&permissions).err().map(|e| e.to_string())
    };
    let estimate = buying_power::estimate(&draft, &permissions).ok();
    let (max_loss, max_loss_view) = if request.trades.is_some() {
        (None, MaxLossView::NotShown)
    } else {
        max_loss(&strategy, &draft, limit, estimate.map(|e| e.amount()))
    };
    let view = TicketView {
        underlying: draft.underlying().to_string(),
        legs: draft
            .legs()
            .iter()
            .map(|leg| TicketLegView {
                symbol: symbol_of(&leg.instrument),
                side: match leg.side {
                    Side::Buy => "buy".into(),
                    Side::Sell => "sell".into(),
                },
                intent: match leg.intent {
                    Intent::Open => "open".into(),
                    Intent::Close => "close".into(),
                },
                ratio: leg.ratio,
            })
            .collect(),
        quantity: draft.quantity(),
        natural: prices.natural.normalize().to_string(),
        mid: prices.mid.normalize().to_string(),
        opposite: prices.opposite.normalize().to_string(),
        limit: limit.to_string(),
        warning: tickets::limit_warning(limit, &prices).map(|w| w.to_string()),
        buying_power: estimate.map(|e| e.amount().to_string()),
        max_loss: max_loss_view,
        problem,
        environment: shell.environment().into(),
    };
    Ok(Built {
        draft,
        view,
        risk: RiskSummary {
            max_loss,
            buying_power: estimate.map(|e| e.amount()),
        },
    })
}

/// To the nearest cent, halves away from zero.
fn to_cent(price: Decimal) -> Decimal {
    let cents = price * Decimal::ONE_HUNDRED;
    let half = Decimal::new(5, 1);
    let rounded = if cents >= Decimal::ZERO {
        (cents + half).floor()
    } else {
        (cents - half).ceil()
    };
    rounded / Decimal::ONE_HUNDRED
}

/// The most the position can lose, and whether that is only a bound:
/// exact at expiry when every option expires together, and otherwise the
/// buying-power estimate, the worst at the first expiry with later legs at
/// intrinsic value. `None` when the loss has no bound.
fn max_loss(
    strategy: &Strategy,
    draft: &OrderDraft,
    limit: Decimal,
    estimate: Option<Money>,
) -> (Option<Money>, MaxLossView) {
    let cost = Money::new(limit * Decimal::from(draft.quantity()) * Decimal::ONE_HUNDRED);
    let (amount, bound) = match ExpiryPayoff::new(strategy, cost) {
        Ok(payoff) => (payoff.max_loss().amount().map(|loss| -loss), false),
        Err(_) => (estimate, true),
    };
    let view = match (amount, bound) {
        (None, _) => MaxLossView::Unbounded,
        (Some(m), false) => MaxLossView::Exact {
            amount: m.to_string(),
        },
        (Some(m), true) => MaxLossView::Bound {
            amount: m.to_string(),
        },
    };
    (amount, view)
}

/// An order of `trades` against `position`, held: each option symbol must
/// be in the chain; a leg that reduces a holding closes it.
fn trade_draft(
    position: &Strategy,
    chain: &ChainSnapshot,
    trades: &[TradeRequest],
) -> Result<OrderDraft, IpcError> {
    if trades.is_empty() {
        return Err(invalid("there is nothing to trade"));
    }
    let underlying = position.underlying().clone();
    let mut legs = Vec::with_capacity(trades.len());
    for trade in trades {
        if trade.quantity == 0 {
            return Err(invalid(format!(
                "{}: a trade needs a quantity",
                trade.symbol
            )));
        }
        let instrument = if trade.symbol.trim() == underlying.as_str() {
            Instrument::Shares(underlying.clone())
        } else {
            let symbol = OccSymbol::parse(trade.symbol.trim())
                .map_err(|e| invalid(format!("{}: {e}", trade.symbol)))?;
            let row = chain
                .get(symbol.expiry(), symbol.strike(), symbol.right())
                .filter(|row| row.contract.underlying == underlying)
                .ok_or_else(|| invalid(format!("{symbol} is not in the chain")))?;
            Instrument::Option(row.contract.clone())
        };
        let n = i64::from(trade.quantity);
        let held: i64 = position
            .legs()
            .iter()
            .filter(|l| l.instrument == instrument)
            .map(|l| i64::from(l.quantity.get()))
            .sum();
        let intent = if held != 0 && held.signum() != n.signum() && n.abs() <= held.abs() {
            Intent::Close
        } else {
            Intent::Open
        };
        let side = if n > 0 { Side::Buy } else { Side::Sell };
        legs.push((instrument, side, intent, n.unsigned_abs()));
    }
    Ok(OrderDraft::of_counts(underlying, legs).with_holding(position))
}

fn symbol_of(instrument: &vega_domain::Instrument) -> String {
    match instrument {
        vega_domain::Instrument::Option(c) => {
            vega_domain::OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike)
                .map(|s| s.to_string())
                .unwrap_or_else(|_| format!("{c:?}"))
        }
        vega_domain::Instrument::Shares(symbol) => symbol.to_string(),
    }
}

pub(crate) fn strategy_and_chain<K: Clock, A>(
    shell: &Shell<K, A>,
    source: &AnalysisSource,
) -> Result<(Strategy, std::sync::Arc<ChainSnapshot>), IpcError> {
    let resolved = resolve(
        shell,
        &AnalyzeRequest {
            source: source.clone(),
            evaluate_days: 0,
            model: ModelRequest::default(),
        },
    )?;
    let chain = match (&resolved.live_chain, source) {
        (Some(chain), _) => chain.clone(),
        (None, AnalysisSource::Fixture { fixture, .. }) => std::sync::Arc::new(
            shell
                .fixtures()
                .get(fixture)
                .expect("resolve found the fixture")
                .chain
                .clone(),
        ),
        (None, AnalysisSource::Live { .. }) => unreachable!("a live source resolves a chain"),
    };
    Ok((resolved.request.strategy, chain))
}

/// Reviews the ticket: every check, then a review id to submit with.
pub fn review_order<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &TicketRequest,
) -> Result<ReviewedView, IpcError> {
    let built = build(shell, request)?;
    if let Some(problem) = &built.view.problem {
        return Err(invalid(problem.clone()));
    }
    let id = shell.trading().next_id();
    let order = built
        .draft
        .review(&ASSUMED_PERMISSIONS, built.risk, id)
        .map_err(|e| invalid(e.to_string()))?;
    let analysis = shell.trading().shown_for(&request.source);
    lock(&shell.trading().reviews).insert(id.value(), Pending { order, analysis });
    Ok(ReviewedView {
        review_id: format!("{:032x}", id.value()),
        ticket: built.view,
    })
}

/// Sends a reviewed order. Refused for an id that is not a review waiting
/// to be sent, and on live until live trading is enabled this session.
pub async fn submit_order<K: Clock, A: OrderGateway>(
    shell: &Shell<K, A>,
    review_id: &str,
) -> Result<SubmittedView, IpcError> {
    let id = u128::from_str_radix(review_id.trim(), 16)
        .map_err(|_| invalid("that is not a review id"))?;
    if shell.environment() == Environment::Live && !shell.trading().live_enabled() {
        return Err(invalid(
            "Live trading is not enabled for this session, so nothing was sent.",
        ));
    }
    let account = shell.account().ok_or_else(|| IpcError::Data {
        message: "no brokerage account is connected".into(),
    })?;
    let pending = lock(&shell.trading().reviews)
        .remove(&id)
        .ok_or_else(|| invalid("No reviewed order has that id: review the ticket first."))?;
    match account.submit(&pending.order).await {
        Ok(submitted) => {
            lock(&shell.trading().tracker).track(&submitted);
            if let Some(journal) = shell.journal() {
                let mut journal = lock(journal);
                if let Err(e) = journal.record_order(
                    &submitted,
                    shell.clock().now(),
                    pending.analysis.as_deref(),
                    None,
                ) {
                    eprintln!("vega: the journal could not record the order: {e}");
                }
            }
            let view = SubmittedView {
                broker_id: submitted.broker_id.clone(),
                client_order_id: submitted.client_order_id.clone(),
            };
            lock(&shell.trading().submitted).insert(submitted.broker_id.clone(), submitted);
            Ok(view)
        }
        Err(e) => {
            // Resending this review is safe, so keep it for a retry.
            lock(&shell.trading().reviews).insert(id, pending);
            Err(IpcError::Data { message: e.message })
        }
    }
}

/// Asks the broker to cancel an order sent this session.
pub async fn cancel_order<K: Clock, A: OrderGateway>(
    shell: &Shell<K, A>,
    broker_id: &str,
) -> Result<(), IpcError> {
    if shell.trading().submitted(broker_id).is_none() {
        return Err(invalid("No order with that id was sent this session."));
    }
    let account = shell.account().ok_or_else(|| IpcError::Data {
        message: "no brokerage account is connected".into(),
    })?;
    account
        .cancel(broker_id)
        .await
        .map_err(|e| IpcError::Data { message: e.message })
}

/// Where an order sent this session stands.
pub fn order_status<K, A>(
    shell: &Shell<K, A>,
    broker_id: &str,
) -> Result<OrderStatusView, IpcError> {
    let tracker = lock(&shell.trading().tracker);
    let order = tracker
        .get(broker_id)
        .ok_or_else(|| invalid("No order with that id was sent this session."))?;
    let (state, detail) = match &order.state {
        OrderState::Working => ("working", None),
        OrderState::PartiallyFilled => ("partiallyFilled", None),
        OrderState::Filled => ("filled", None),
        OrderState::Canceled => ("canceled", None),
        OrderState::Expired => ("expired", None),
        OrderState::Rejected { reason } => ("rejected", Some(reason.clone())),
        OrderState::Replaced { by } => ("replaced", Some(by.clone())),
    };
    Ok(OrderStatusView {
        broker_id: broker_id.to_string(),
        state: state.to_string(),
        filled: order.filled().normalize().to_string(),
        detail,
    })
}

/// Applies a trade-stream update to the tracker and the journal.
pub fn apply_update<K, A>(shell: &Shell<K, A>, update: &OrderUpdate) {
    lock(&shell.trading().tracker).apply(update);
    if let Some(journal) = shell.journal()
        && let Err(e) = lock(journal).apply(update)
    {
        eprintln!("vega: the journal could not record a fill: {e}");
    }
}

/// Enables live trading for this session. Only on the live environment,
/// and only with [`LIVE_CONFIRMATION`] typed exactly.
pub fn enable_live_trading<K, A>(shell: &Shell<K, A>, confirmation: &str) -> Result<(), IpcError> {
    if shell.environment() != Environment::Live {
        return Err(invalid(
            "This session is on paper; there is no live trading to enable.",
        ));
    }
    if confirmation != LIVE_CONFIRMATION {
        return Err(invalid(format!(
            "Type \"{LIVE_CONFIRMATION}\" to enable live trading."
        )));
    }
    shell.trading().live_enabled.store(true, Ordering::SeqCst);
    Ok(())
}
