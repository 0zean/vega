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
//! **The journal** records an order before it is sent, so a fill that beats
//! the broker's reply has an order to belong to (M7-02). A journal write
//! that fails before the order goes stops it going; one that fails after
//! is kept and shown with every order view until the app restarts, never
//! only printed. [`reread_orders`] asks the broker again about every order
//! that could have changed while nobody was listening.
//!
//! **One review, one order (M7-04).** A submission the broker never
//! clearly answered may or may not have placed an order. It is held as
//! unresolved under its client order id, and no new review of that
//! strategy is issued until [`resolve_order`] has asked the broker for it:
//! found, it is tracked and journalled like any other; not found, nothing
//! was sent and the hold is cleared. What the broker's order format cannot
//! express is refused at review, before there is an id to submit.
//!
//! **Positions (M10-03).** A ticket may be on one of the journal's
//! positions instead: M4-08's close, or a roll of one leg. Its review
//! remembers the position, and the order is journalled as joining it, so
//! its fills net against the position's and found no second strategy.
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
use vega_app::ports::{
    AccountSource, AssetRecord, Clock, HeldInstrument, OrderGateway, PositionLeg,
};

use crate::journal::{
    JournalError, JournalOrder, JournalState, REREAD_PREFIX, StrategyId, broker_symbol,
};
use vega_app::tickets;
use vega_domain::{
    ChainSnapshot, Decimal, Environment, Instrument, Intent, Money, OccSymbol, OrderDraft,
    OrderState, OrderTracker, OrderUpdate, Permissions, ReviewId, ReviewedOrder, RiskSummary, Side,
    Strategy, SubmittedOrder, Symbol, TimeDelta, Timestamp,
};

use crate::commands::{Shell, resolve};
use crate::dto::{
    AnalysisSource, AnalyzeRequest, IpcError, MaxLossView, ModelRequest, OpenOrderView,
    OpenOrdersView, OrderStatusView, PlanOrderView, PlanView, PositionTicket, ResolvedView,
    ReviewedView, SubmittedView, TicketLegView, TicketRequest, TicketView, TradeRequest,
};

/// What must be sent to enable live trading for the session.
pub const LIVE_CONFIRMATION: &str = "enable live trading";

/// What the shell assumes the account may trade until it reads the
/// approval level from the account: Alpaca's level 3, which paper
/// accounts have. Alpaca checks again at submission. The shares come from
/// the account's holdings ([`permissions`]).
pub const ASSUMED_PERMISSIONS: Permissions = Permissions {
    options_level: 3,
    shares_held: 0,
};

/// How old the holdings a ticket or the hedge strip reads may be before
/// they are read again. A review always reads them again.
pub const HOLDINGS_MAX_AGE: TimeDelta = TimeDelta::seconds(5);

/// What the account holds, as last read from the broker.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Holdings {
    /// Never read: no account is connected, or nothing has asked yet.
    #[default]
    NotRead,
    /// The last read failed, and why.
    Unreadable(String),
    Read {
        at: Timestamp,
        legs: Vec<PositionLeg>,
    },
}

impl Holdings {
    /// The holdings, or why there are none to go by.
    pub fn legs(&self) -> Result<&[PositionLeg], TradeError> {
        match self {
            Self::Read { legs, .. } => Ok(legs),
            Self::NotRead => Err(TradeError::HoldingsNotRead {
                why: "no account is connected".into(),
            }),
            Self::Unreadable(why) => Err(TradeError::HoldingsNotRead { why: why.clone() }),
        }
    }
}

/// Why a ticket is refused before any order check runs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TradeError {
    #[error("An offline fixture cannot be traded. Load a live chain and add the legs from it.")]
    OfflineSource,
    #[error(
        "The account's positions could not be read ({why}), so nothing can be traded against them."
    )]
    HoldingsNotRead { why: String },
    /// Leg `leg` of the position on screen, counting from 0, is not in the
    /// account, or not in that size or on that side.
    #[error(
        "The account does not hold leg {} of the position on screen, so there is nothing to adjust.",
        leg + 1
    )]
    NotHeld { leg: usize },
    #[error("The account holds {held} and the trade would close {asked}.")]
    ExceedsHolding { held: u64, asked: u64 },
    /// An order for this strategy was sent and never clearly answered.
    #[error(
        "An order for this strategy went out as {client_order_id} and the broker has not said whether it holds it. Ask the broker about it before reviewing another."
    )]
    UnresolvedOrder { client_order_id: String },
    /// The submission got no clear answer.
    #[error(
        "The broker gave no clear answer, so order {client_order_id} may or may not exist ({why}). Ask the broker about it before doing anything else with this strategy."
    )]
    Unanswered {
        client_order_id: String,
        why: String,
    },
}

impl TradeError {
    /// The code the UI can tell refusals apart by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::OfflineSource => "offline_source",
            Self::HoldingsNotRead { .. } => "holdings_not_read",
            Self::NotHeld { .. } => "not_held",
            Self::ExceedsHolding { .. } => "exceeds_holding",
            Self::UnresolvedOrder { .. } => "unresolved_order",
            Self::Unanswered { .. } => "unanswered",
        }
    }
}

impl From<TradeError> for IpcError {
    fn from(error: TradeError) -> Self {
        IpcError::Refused {
            code: error.code().to_string(),
            message: error.to_string(),
        }
    }
}

/// What the account holds of `instrument`, signed. An adjusted series
/// trades under a root its contract does not keep, so it is never matched.
pub fn held_quantity(holdings: &[PositionLeg], instrument: &Instrument) -> i64 {
    let wanted = match instrument {
        Instrument::Shares(symbol) => HeldInstrument::Shares(symbol.clone()),
        Instrument::Option(c) if c.is_standard() => {
            match OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike) {
                Ok(symbol) => HeldInstrument::Option(symbol),
                Err(_) => return 0,
            }
        }
        Instrument::Option(_) => return 0,
    };
    holdings
        .iter()
        .filter(|h| h.instrument == wanted)
        .map(|h| h.quantity)
        .sum()
}

/// Whether the account holds every leg of `position`, on its side and in at
/// least its size.
pub fn check_held(position: &Strategy, holdings: &[PositionLeg]) -> Result<(), TradeError> {
    for (leg, held) in position.legs().iter().enumerate() {
        let wanted = i64::from(held.quantity.get());
        let have = held_quantity(holdings, &held.instrument);
        if have.signum() != wanted.signum() || have.abs() < wanted.abs() {
            return Err(TradeError::NotHeld { leg });
        }
    }
    Ok(())
}

/// The shares of `underlying` free to cover a new short call: those held
/// long, less 100 for every call on it the account is already short. Longer
/// calls that cover those shorts are not counted back, so this errs low.
pub fn free_shares(holdings: &[PositionLeg], underlying: &Symbol) -> i64 {
    let mut shares = 0i64;
    let mut short_calls = 0i64;
    for h in holdings {
        match &h.instrument {
            HeldInstrument::Shares(symbol) if symbol == underlying => shares += h.quantity,
            HeldInstrument::Option(symbol)
                if symbol.root() == underlying
                    && symbol.right() == vega_domain::Right::Call
                    && h.quantity < 0 =>
            {
                short_calls -= h.quantity;
            }
            _ => {}
        }
    }
    (shares - 100 * short_calls).max(0)
}

/// What the account may trade in `underlying`: the assumed level, and the
/// shares its holdings leave free. With no holdings read, no shares.
pub fn permissions(holdings: &Holdings, underlying: &Symbol) -> Permissions {
    Permissions {
        shares_held: holdings
            .legs()
            .map(|legs| free_shares(legs, underlying))
            .unwrap_or(0),
        ..ASSUMED_PERMISSIONS
    }
}

/// A review waiting to be submitted.
#[derive(Debug, Clone)]
struct Pending {
    order: ReviewedOrder,
    /// The analysis message the screen showed for this strategy.
    analysis: Option<Vec<u8>>,
    /// The strategy it is an order for.
    source: AnalysisSource,
    /// The journal's position its fills join: a close or a roll.
    into: Option<StrategyId>,
}

/// A review whose submission got no clear answer.
#[derive(Debug, Clone)]
struct Unresolved {
    review: u128,
    client_order_id: String,
    pending: Pending,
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
    /// The account's positions, as last read.
    holdings: Mutex<Holdings>,
    /// Submissions the broker never clearly answered.
    unresolved: Mutex<Vec<Unresolved>>,
    /// The broker's record of each underlying as something to sell short,
    /// once read.
    assets: Mutex<HashMap<Symbol, AssetRecord>>,
    /// Why the journal's record may be incomplete, once something has
    /// gone wrong with it.
    journal_problem: Mutex<Option<String>>,
    /// Why the last reread of the open orders was incomplete; cleared by
    /// the next one that is not.
    reread_problem: Mutex<Option<String>>,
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
            holdings: Mutex::default(),
            unresolved: Mutex::default(),
            assets: Mutex::default(),
            journal_problem: Mutex::default(),
            reread_problem: Mutex::default(),
        }
    }

    /// Why the journal's record of orders and fills may be incomplete: a
    /// write that failed, which stays for the session, or else a reread of
    /// the open orders that could not finish, until one does.
    pub fn journal_problem(&self) -> Option<String> {
        lock(&self.journal_problem)
            .clone()
            .or_else(|| lock(&self.reread_problem).clone())
    }

    /// Keeps `problem` to show with every order view. The first one stays:
    /// it is where the record began to be in doubt.
    pub fn note_journal_problem(&self, problem: impl Into<String>) -> String {
        lock(&self.journal_problem)
            .get_or_insert_with(|| problem.into())
            .clone()
    }

    /// How many fills the order tracker holds: this session's, and those
    /// of earlier orders taken up from the journal.
    pub fn fills(&self) -> u32 {
        u32::try_from(lock(&self.tracker).executions()).unwrap_or(u32::MAX)
    }

    /// The broker's record of `symbol` as something to sell short, if it
    /// has been read this session.
    pub fn asset(&self, symbol: &Symbol) -> Option<AssetRecord> {
        lock(&self.assets).get(symbol).copied()
    }

    /// Forgets the positions read: the next thing that needs them reads
    /// them again.
    pub fn forget_holdings(&self) {
        *lock(&self.holdings) = Holdings::default();
    }

    /// The account's positions, as last read.
    pub fn holdings(&self) -> Holdings {
        lock(&self.holdings).clone()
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

/// Reads the account's positions again unless they were read within
/// `max_age` on the shell's clock. A failure is kept as the reason, and
/// whatever was read before is dropped: a ticket never trades against
/// holdings older than it was told to accept.
pub async fn refresh_holdings<K: Clock, A: AccountSource>(shell: &Shell<K, A>, max_age: TimeDelta) {
    let Some(account) = shell.account() else {
        return;
    };
    let now = shell.clock().now();
    if let Holdings::Read { at, .. } = &*lock(&shell.trading().holdings)
        && now - *at < max_age
    {
        return;
    }
    let read = match account.positions().await {
        Ok(legs) => Holdings::Read { at: now, legs },
        Err(e) => Holdings::Unreadable(e.message),
    };
    *lock(&shell.trading().holdings) = read;
}

/// Reads the broker's record of `underlying` as something to sell short,
/// once a session: it does not change by the minute. A broker that cannot
/// be asked leaves it unknown, and the hedge strip then goes by what its
/// request says.
pub async fn refresh_asset<K: Clock, A: AccountSource>(shell: &Shell<K, A>, underlying: &Symbol) {
    if shell.trading().asset(underlying).is_some() {
        return;
    }
    let Some(account) = shell.account() else {
        return;
    };
    if let Ok(record) = account.asset(underlying).await {
        lock(&shell.trading().assets).insert(underlying.clone(), record);
    }
}

/// A ticket, and what review needs from it.
struct Built {
    draft: OrderDraft,
    view: TicketView,
    risk: RiskSummary,
    permissions: Permissions,
    /// The journal's position the order is on, if it is on one.
    into: Option<StrategyId>,
}

/// The order ticket for `request`, changing nothing.
pub fn ticket<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &TicketRequest,
) -> Result<TicketView, IpcError> {
    Ok(build(shell, request)?.view)
}

fn build<K: Clock, A>(shell: &Shell<K, A>, request: &TicketRequest) -> Result<Built, IpcError> {
    if matches!(request.source, AnalysisSource::Fixture { .. }) {
        return Err(TradeError::OfflineSource.into());
    }
    let holdings = shell.trading().holdings();
    let (strategy, chain, draft, into) = match (&request.position, &request.trades) {
        (Some(_), Some(_)) => {
            return Err(invalid(
                "a ticket is on a position or a set of trades, not both",
            ));
        }
        (Some(on), None) => {
            let (id, position, chain, draft) = position_draft(shell, on, holdings.legs()?)?;
            (position, chain, draft, Some(id))
        }
        (None, trades) => {
            let (strategy, chain) = strategy_and_chain(shell, &request.source)?;
            let draft = match trades {
                None => OrderDraft::open(&strategy),
                Some(trades) => trade_draft(&strategy, holdings.legs()?, &chain, trades)?,
            };
            (strategy, chain, draft, None)
        }
    };
    // How old the prices are, on the clock: review refuses an order priced
    // from a chain fetched too long ago or from a leg with no fresh,
    // two-sided quote.
    let fetched = shell.live().fetched(strategy.underlying());
    let unfresh = tickets::freshness(&draft, &chain, fetched, shell.clock().now()).err();
    let prices = tickets::prices(&draft, &chain).map_err(|e| match unfresh {
        // A leg with no market on its side is first of all a bad quote.
        Some(quote @ tickets::Unfresh::Quote { .. }) => invalid(quote.to_string()),
        _ => invalid(e.to_string()),
    })?;
    let limit = match request.limit.as_deref().map(str::trim) {
        None | Some("") => to_cent(prices.mid),
        Some(text) => {
            Decimal::from_str(text).map_err(|_| invalid(format!("`{text}` is not a price")))?
        }
    };
    let draft = draft.with_limit(limit);
    let permissions = permissions(&holdings, strategy.underlying());
    let unsound = draft.validate(&permissions).err();
    // A structure too large for one order comes with how to enter it as
    // several, whatever else is wrong with the ticket.
    let plan = match &unsound {
        Some(vega_domain::OrderError::TooManyLegs {
            plan: Some(plan), ..
        }) => Some(PlanView {
            orders: plan
                .orders
                .iter()
                .map(|order| PlanOrderView {
                    legs: order.legs().iter().map(leg_view).collect(),
                    quantity: order.quantity(),
                })
                .collect(),
            warning: plan.warning.clone(),
        }),
        _ => None,
    };
    let (problem, problem_code) = if let Some(unfresh) = unfresh {
        (Some(unfresh.to_string()), Some(unfresh.code().to_string()))
    } else if limit.round_dp(2) != limit {
        (
            Some(format!("The limit {limit} is finer than a cent.")),
            None,
        )
    } else {
        (unsound.as_ref().map(|e| e.to_string()), None)
    };
    let estimate = buying_power::estimate(&draft, &permissions).ok();
    // An order validation refuses is not one whose loss can be stated.
    let (max_loss, max_loss_view) =
        if request.trades.is_some() || into.is_some() || unsound.is_some() {
            (None, MaxLossView::NotShown)
        } else {
            max_loss(&strategy, &draft, limit, estimate.map(|e| e.amount()))
        };
    let view = TicketView {
        underlying: draft.underlying().to_string(),
        legs: draft.legs().iter().map(leg_view).collect(),
        quantity: draft.quantity(),
        natural: prices.natural.normalize().to_string(),
        mid: prices.mid.normalize().to_string(),
        opposite: prices.opposite.normalize().to_string(),
        limit: limit.to_string(),
        warning: tickets::limit_warning(limit, &prices).map(|w| w.to_string()),
        buying_power: estimate.map(|e| e.amount().to_string()),
        max_loss: max_loss_view,
        problem,
        problem_code,
        quotes_as_of: fetched.map(|at| {
            at.with_timezone(&chrono_tz::America::New_York)
                .format("%H:%M:%S ET")
                .to_string()
        }),
        session_note: tickets::session_note(shell.clock().now()).map(str::to_string),
        plan,
        environment: shell.environment().into(),
    };
    Ok(Built {
        draft,
        view,
        risk: RiskSummary {
            max_loss,
            buying_power: estimate.map(|e| e.amount()),
        },
        permissions,
        into,
    })
}

/// The order `on` asks for on one of the journal's positions (M10-03):
/// M4-08's close or roll of it, priced on the live chain of its
/// underlying. The account must hold every leg of the position, as for
/// any trade against one; a roll's target must be in the chain.
fn position_draft<K: Clock, A>(
    shell: &Shell<K, A>,
    on: &PositionTicket,
    holdings: &[PositionLeg],
) -> Result<
    (
        StrategyId,
        Strategy,
        std::sync::Arc<ChainSnapshot>,
        OrderDraft,
    ),
    IpcError,
> {
    let (id, position) = crate::positions::open_position(shell, on.strategy())?;
    let underlying = position.underlying().clone();
    let chain = shell
        .live()
        .latest(&underlying)
        .ok_or_else(|| IpcError::Data {
            message: format!("no live chain is loaded for {underlying}; open the chain first"),
        })?;
    check_held(&position, holdings)?;
    let draft = match on {
        PositionTicket::Close { .. } => tickets::close(&position),
        PositionTicket::Roll { leg, to, .. } => {
            let held = position
                .legs()
                .iter()
                .find(|l| broker_symbol(&l.instrument) == leg.trim())
                .ok_or_else(|| invalid(format!("the position holds no {leg}")))?;
            let symbol = OccSymbol::parse(to.trim()).map_err(|e| invalid(format!("{to}: {e}")))?;
            let row = chain
                .get(symbol.expiry(), symbol.strike(), symbol.right())
                .filter(|row| row.contract.underlying == underlying && symbol.root() == &underlying)
                .ok_or_else(|| invalid(format!("{symbol} is not in the chain")))?;
            tickets::roll(&position, &held.instrument, row.contract.clone())
                .map_err(|e| invalid(e.to_string()))?
        }
    };
    Ok((id, position, chain, draft))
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

/// An order of `trades` against `position`, which the account must hold:
/// each option symbol must be in the chain; a leg that reduces what the
/// account holds closes it, and none may close more than is held. The
/// order's cover is every option the account holds in this chain, not only
/// the position's.
pub fn trade_draft(
    position: &Strategy,
    holdings: &[PositionLeg],
    chain: &ChainSnapshot,
    trades: &[TradeRequest],
) -> Result<OrderDraft, IpcError> {
    if trades.is_empty() {
        return Err(invalid("there is nothing to trade"));
    }
    check_held(position, holdings)?;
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
        let held = held_quantity(holdings, &instrument);
        let intent = if held != 0 && held.signum() != n.signum() {
            if n.abs() > held.abs() {
                return Err(TradeError::ExceedsHolding {
                    held: held.unsigned_abs(),
                    asked: n.unsigned_abs(),
                }
                .into());
            }
            Intent::Close
        } else {
            Intent::Open
        };
        let side = if n > 0 { Side::Buy } else { Side::Sell };
        legs.push((instrument, side, intent, n.unsigned_abs()));
    }
    let draft = OrderDraft::of_counts(underlying, legs);
    Ok(match held_in_chain(holdings, chain) {
        Some(held) => draft.with_holding(&held),
        None => draft,
    })
}

/// The options the account holds that `chain` lists, as one position;
/// `None` when it holds none of them.
fn held_in_chain(holdings: &[PositionLeg], chain: &ChainSnapshot) -> Option<Strategy> {
    let legs: Vec<vega_domain::Leg> = holdings
        .iter()
        .filter_map(|h| {
            let HeldInstrument::Option(symbol) = &h.instrument else {
                return None;
            };
            let row = chain
                .get(symbol.expiry(), symbol.strike(), symbol.right())
                .filter(|row| row.contract.underlying == *symbol.root())?;
            let quantity = vega_domain::Quantity::new(i32::try_from(h.quantity).ok()?).ok()?;
            Some(vega_domain::Leg::new(
                Instrument::Option(row.contract.clone()),
                quantity,
            ))
        })
        .collect();
    Strategy::new(legs).ok()
}

fn leg_view(leg: &vega_domain::OrderLeg) -> TicketLegView {
    TicketLegView {
        symbol: broker_symbol(&leg.instrument),
        side: match leg.side {
            Side::Buy => "buy".into(),
            Side::Sell => "sell".into(),
        },
        intent: match leg.intent {
            Intent::Open => "open".into(),
            Intent::Close => "close".into(),
        },
        ratio: leg.ratio,
    }
}

pub(crate) fn strategy_and_chain<K: Clock, A>(
    shell: &Shell<K, A>,
    source: &AnalysisSource,
) -> Result<(Strategy, std::sync::Arc<ChainSnapshot>), IpcError> {
    // A live position is its legs on the chain, with nothing analysed: an
    // order prices from quotes, whatever the state of the vols.
    if let AnalysisSource::Live { underlying, legs } = source {
        let (_, strategy, chain) = crate::commands::live_position(shell, underlying, legs)?;
        return Ok((strategy, chain));
    }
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
/// Refused while an earlier order for the same strategy is unresolved, and
/// for an order the broker's format cannot express; neither issues an id.
pub fn review_order<K: Clock, A: OrderGateway>(
    shell: &Shell<K, A>,
    request: &TicketRequest,
) -> Result<ReviewedView, IpcError> {
    if let Some(held) = lock(&shell.trading().unresolved)
        .iter()
        .find(|u| u.pending.source == request.source)
    {
        return Err(TradeError::UnresolvedOrder {
            client_order_id: held.client_order_id.clone(),
        }
        .into());
    }
    let built = build(shell, request)?;
    if let Some(problem) = &built.view.problem {
        return Err(invalid(problem.clone()));
    }
    let id = shell.trading().next_id();
    let order = built
        .draft
        .review(&built.permissions, built.risk, id)
        .map_err(|e| invalid(e.to_string()))?;
    if let Some(account) = shell.account() {
        account.check(&order).map_err(|e| invalid(e.message))?;
    }
    let analysis = shell.trading().shown_for(&request.source);
    lock(&shell.trading().reviews).insert(
        id.value(),
        Pending {
            order,
            analysis,
            source: request.source.clone(),
            into: built.into,
        },
    );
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
    // The journal first: a fill can arrive before the broker's reply does,
    // and it needs an order to belong to.
    let client_order_id = account.client_order_id(&pending.order);
    if let Some(journal) = shell.journal() {
        let recorded = lock(journal).record_pending(
            &pending.order,
            &client_order_id,
            shell.clock().now(),
            pending.analysis.as_deref(),
            pending.into,
        );
        if let Err(e) = recorded {
            lock(&shell.trading().reviews).insert(id, pending);
            return Err(IpcError::Data {
                message: format!("The journal could not record the order, so it was not sent: {e}"),
            });
        }
    }
    match account.submit(&pending.order).await {
        Ok(submitted) => {
            lock(&shell.trading().tracker).track(&submitted);
            let journal_problem =
                match shell.journal() {
                    Some(journal) => {
                        let acknowledged = lock(journal).acknowledge(&submitted);
                        acknowledged.err().map(|e| {
                            shell.trading().note_journal_problem(format!(
                                "The order was sent, but the journal could not record the broker's \
                             answer: {e}"
                            ))
                        })
                    }
                    None => Some(shell.trading().note_journal_problem(
                        "No journal is open, so this order is not recorded.",
                    )),
                };
            let view = SubmittedView {
                broker_id: submitted.broker_id.clone(),
                client_order_id: submitted.client_order_id.clone(),
                journal_problem,
            };
            lock(&shell.trading().submitted).insert(submitted.broker_id.clone(), submitted);
            Ok(view)
        }
        Err(e) if e.unanswered => {
            // It may be at the broker. Nothing more for this strategy
            // until the broker has been asked.
            lock(&shell.trading().unresolved).push(Unresolved {
                review: id,
                client_order_id: client_order_id.clone(),
                pending,
            });
            Err(TradeError::Unanswered {
                client_order_id,
                why: e.message,
            }
            .into())
        }
        Err(e) => {
            // Resending this review is safe, so keep it for a retry.
            lock(&shell.trading().reviews).insert(id, pending);
            Err(IpcError::Data { message: e.message })
        }
    }
}

/// Asks the broker for the order a submission left unanswered, by the id
/// of its review. Found, it is tracked, journalled and can be cancelled
/// like any order sent. Not found, nothing was sent: the journal marks it
/// unsent, and the strategy can be reviewed again. Either way the hold is
/// cleared; if the broker cannot be asked, it stays.
pub async fn resolve_order<K: Clock, A: OrderGateway>(
    shell: &Shell<K, A>,
    review_id: &str,
) -> Result<ResolvedView, IpcError> {
    let id = u128::from_str_radix(review_id.trim(), 16)
        .map_err(|_| invalid("that is not a review id"))?;
    let held = lock(&shell.trading().unresolved)
        .iter()
        .find(|u| u.review == id)
        .cloned()
        .ok_or_else(|| invalid("No order of that review is waiting on the broker."))?;
    let account = shell.account().ok_or_else(|| IpcError::Data {
        message: "no brokerage account is connected".into(),
    })?;
    let report = account
        .report(&held.client_order_id)
        .await
        .map_err(|e| IpcError::Data { message: e.message })?;
    let mut journal_problem = None;
    let broker_id = match report {
        Some(report) => {
            let submitted = SubmittedOrder {
                order: held.pending.order.clone(),
                broker_id: report.broker_id.clone(),
                client_order_id: held.client_order_id.clone(),
                replaces: None,
            };
            lock(&shell.trading().tracker).track(&submitted);
            if let Some(journal) = shell.journal() {
                let now = shell.clock().now();
                let settled = {
                    let mut journal = lock(journal);
                    journal
                        .acknowledge(&submitted)
                        .and_then(|_| journal.reconcile(&report, now))
                        .and_then(|_| journal.order(&held.client_order_id))
                };
                match settled {
                    Ok(Some(order)) => restore(shell, &order),
                    Ok(None) => {}
                    Err(e) => {
                        journal_problem = Some(shell.trading().note_journal_problem(format!(
                            "The order is at the broker, but the journal could not record it: {e}"
                        )));
                    }
                }
            }
            lock(&shell.trading().submitted).insert(submitted.broker_id.clone(), submitted);
            Some(report.broker_id)
        }
        None => {
            if let Some(journal) = shell.journal() {
                let marked = lock(journal).mark_unsent(&held.client_order_id);
                if let Err(e) = marked {
                    journal_problem = Some(shell.trading().note_journal_problem(format!(
                        "The journal could not mark order {} unsent: {e}",
                        held.client_order_id
                    )));
                }
            }
            None
        }
    };
    lock(&shell.trading().unresolved).retain(|u| u.review != id);
    Ok(ResolvedView {
        client_order_id: held.client_order_id,
        broker_id,
        journal_problem,
    })
}

/// Whether `broker_id` is an order Vega sent, in this session or, by the
/// journal, an earlier one.
fn sent_by_vega<K, A>(shell: &Shell<K, A>, broker_id: &str) -> bool {
    shell.trading().submitted(broker_id).is_some()
        || shell.journal().is_some_and(|journal| {
            matches!(lock(journal).order_by_broker_id(broker_id), Ok(Some(_)))
        })
}

/// Asks the broker to cancel an order Vega sent, in this session or an
/// earlier one.
pub async fn cancel_order<K: Clock, A: OrderGateway>(
    shell: &Shell<K, A>,
    broker_id: &str,
) -> Result<(), IpcError> {
    if !sent_by_vega(shell, broker_id) {
        return Err(invalid("Vega sent no order with that id."));
    }
    let account = shell.account().ok_or_else(|| IpcError::Data {
        message: "no brokerage account is connected".into(),
    })?;
    account
        .cancel(broker_id)
        .await
        .map_err(|e| IpcError::Data { message: e.message })
}

/// Where an order Vega sent stands: one from this session, or one from an
/// earlier session that [`reread_orders`] took up again.
pub fn order_status<K, A>(
    shell: &Shell<K, A>,
    broker_id: &str,
) -> Result<OrderStatusView, IpcError> {
    let tracker = lock(&shell.trading().tracker);
    let order = tracker
        .get(broker_id)
        .ok_or_else(|| invalid("Vega sent no order with that id."))?;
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
        journal_problem: shell.trading().journal_problem(),
    })
}

/// Applies a trade-stream update to the tracker and the journal. Returns
/// whether the open orders should be read again: the fill landed on an
/// order that also holds units a reread recorded, and only the broker can
/// say how many of those this fill accounts for.
pub fn apply_update<K, A>(shell: &Shell<K, A>, update: &OrderUpdate) -> bool {
    lock(&shell.trading().tracker).apply(update);
    let Some(journal) = shell.journal() else {
        return false;
    };
    let mut journal = lock(journal);
    let applied = journal.apply(update).and_then(|new| {
        if !new {
            return Ok(false);
        }
        Ok(journal
            .order_by_broker_id(&update.broker_id)?
            .is_some_and(|order| {
                order
                    .executions
                    .iter()
                    .any(|e| e.id.starts_with(REREAD_PREFIX))
            }))
    });
    applied.unwrap_or_else(|e| {
        shell.trading().note_journal_problem(format!(
            "The journal could not record an update to order {}: {e}",
            update.broker_id
        ));
        false
    })
}

fn journal_failed<K, A>(shell: &Shell<K, A>, what: &str, e: &JournalError) -> IpcError {
    IpcError::Data {
        message: shell.trading().note_journal_problem(format!("{what}: {e}")),
    }
}

/// Takes up every order the journal holds that could still change, and
/// asks the broker where each stands: at startup, and whenever the trade
/// stream starts listening again, since what it would have said meanwhile
/// is not replayed.
///
/// Each is first put before the order tracker as the journal has it, so an
/// order from an earlier session can be seen and cancelled even if the
/// broker cannot be reached. Then the broker's report settles it: filled
/// units the journal lacks are recorded, and its state follows. An order
/// still pending that the broker has never heard of was not sent.
///
/// Returns how many orders changed. Doing it again changes nothing.
pub async fn reread_orders<K: Clock, A: OrderGateway>(
    shell: &Shell<K, A>,
) -> Result<usize, IpcError> {
    let Some(journal) = shell.journal() else {
        return Ok(0);
    };
    let unsettled = lock(journal).unsettled();
    let orders =
        unsettled.map_err(|e| journal_failed(shell, "The journal could not be read", &e))?;
    for order in &orders {
        restore(shell, order);
    }
    let Some(account) = shell.account() else {
        return Ok(0);
    };
    let mut changed = 0;
    let mut unreachable = None;
    for order in &orders {
        let id = &order.client_order_id;
        match account.report(id).await {
            Ok(Some(report)) => {
                let now = shell.clock().now();
                let settled = {
                    let mut journal = lock(journal);
                    journal
                        .reconcile(&report, now)
                        .and_then(|moved| Ok((moved, journal.order(id)?)))
                };
                let (moved, held) = settled.map_err(|e| {
                    journal_failed(
                        shell,
                        "The journal could not record what the broker reports",
                        &e,
                    )
                })?;
                changed += usize::from(moved);
                if let Some(held) = held {
                    restore(shell, &held);
                }
            }
            Ok(None) if order.state == JournalState::Pending => {
                let marked = lock(journal).mark_unsent(id);
                changed += usize::from(marked.map_err(|e| {
                    journal_failed(shell, "The journal could not mark an order unsent", &e)
                })?);
            }
            Ok(None) => {}
            Err(e) => unreachable = Some(e.message),
        }
    }
    let problem = unreachable.map(|message| {
        format!("The broker could not be asked about every open order, so a fill may be missing: {message}")
    });
    lock(&shell.trading().reread_problem).clone_from(&problem);
    match problem {
        Some(message) => Err(IpcError::Data { message }),
        None => Ok(changed),
    }
}

/// Puts `order` before the tracker as the journal has it.
fn restore<K, A>(shell: &Shell<K, A>, order: &JournalOrder) {
    if let Some((broker_id, tracked)) = order.tracked() {
        lock(&shell.trading().tracker).restore(&broker_id, tracked);
    }
}

/// The orders that can still change, from the journal: this session's and
/// earlier ones'.
pub fn open_orders<K, A>(shell: &Shell<K, A>) -> Result<OpenOrdersView, IpcError> {
    let orders = match shell.journal() {
        None => Vec::new(),
        Some(journal) => {
            let open = lock(journal).open_orders();
            open.map_err(|e| journal_failed(shell, "The journal could not be read", &e))?
        }
    };
    Ok(OpenOrdersView {
        orders: orders
            .iter()
            .map(|order| OpenOrderView {
                client_order_id: order.client_order_id.clone(),
                broker_id: order.broker_id.clone(),
                underlying: order.underlying.to_string(),
                legs: order.legs.iter().map(leg_view).collect(),
                quantity: order.quantity,
                limit: order.limit.to_string(),
                state: match order.state {
                    JournalState::Pending => "pending",
                    JournalState::PartiallyFilled => "partiallyFilled",
                    _ => "working",
                }
                .to_string(),
                filled: order.filled().normalize().to_string(),
            })
            .collect(),
        journal_problem: shell.trading().journal_problem(),
        fills: shell.trading().fills(),
    })
}

/// Whether the trade stream has started listening since last asked: when
/// it has, the open orders are read again.
#[derive(Debug, Default)]
pub struct ListenWatch {
    seen: u64,
}

impl ListenWatch {
    /// `listens` is the stream's count so far. True once for each time it
    /// has moved.
    pub fn moved(&mut self, listens: u64) -> bool {
        let moved = listens != self.seen;
        self.seen = listens;
        moved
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
