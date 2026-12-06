//! The backtest engine: a trading rule replayed over a history of chain
//! snapshots (docs/DESIGN.md section 10).
//!
//! The engine walks the snapshots once, in time order, and decides at each
//! one from that snapshot and what it has already done, never from a later
//! one. It takes the history as an iterator and never holds more than the
//! snapshot in hand, so a decision cannot depend on the future by
//! construction: changing snapshot n changes nothing decided before it.
//!
//! **Fills.** A leg opens or closes at its quote's mid moved against the
//! trader by a share of the half-spread: buys at mid + s × (ask − bid) / 2,
//! sells at mid − s × (ask − bid) / 2. The default share is 1, the full
//! half-spread, so buys fill at the ask and sells at the bid. A leg fills
//! only on a quote no older than the configured age. Shares fill at the
//! snapshot's spot. To open, the quote must be two-sided. To close, a
//! quote with an ask and no bid will also do (M11-07): a short leg is
//! bought back at the ask, and a long leg, which nobody bids for, is sold
//! at zero, whatever the share of the half-spread. A far wing worth a cent
//! has no bid, and a trade must not be stuck open because of it.
//!
//! **Exits.** While a trade is open the rule is shown its profit and loss
//! if closed at that snapshot's fills, its max profit at expiry and the
//! days left to its front expiry, and may close it. A trade still open at
//! or after its front expiry's close (16:00 New York) is settled as of
//! that close: the expired options at intrinsic value against the last
//! spot seen at or before the close, any other leg at its closing fill in
//! the snapshot in hand. Only a snapshot at the close itself gives the
//! closing spot; settled on an earlier one, or with legs closed on a
//! later one, the exit is marked `approximate`. A close that could not be
//! filled leaves the trade open, and the summary counts those.
//!
//! **Held contracts.** A source that builds its chains as it goes (a
//! model replay) is told which contracts the open trade holds
//! ([`run_fed`]), so it can keep quoting them until they expire, wherever
//! its grid of strikes has moved to.
//!
//! **Fidelity.** Every report carries the fidelity of the history it ran
//! on: quoted snapshots, chains reconstructed from trades, or synthetic
//! prices from a model.
//!
//! Money stays in `Decimal` throughout, so the same history always gives
//! the same report, to the byte.

use std::borrow::Borrow;

use chrono::{NaiveTime, TimeZone};
use serde::Serialize;
use vega_domain::{
    ChainSnapshot, Contract, Decimal, Expiry, Instrument, Leg, Money, NaiveDate, Price, Quantity,
    QuoteQuality, Reason, Right, Stat, Strategy, Symbol, TimeDelta, Timestamp, market_date,
};

use crate::payoff::{ExpiryPayoff, Extreme, PayoffError};

/// Reason code: the chain has no quote for one of the legs.
pub const NO_QUOTE: &str = "no_quote";
/// Reason code: the rule chose legs on another underlying.
pub const WRONG_UNDERLYING: &str = "wrong_underlying";
/// Reason code: max profit is unbounded.
pub const UNBOUNDED_PROFIT: &str = "unbounded_profit";
/// Reason code: the legs expire on more than one date, so max profit at
/// expiry needs a model.
pub const MULTIPLE_EXPIRIES: &str = "multiple_expiries";

/// Where a history's option prices came from (docs/DESIGN.md section 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fidelity {
    /// Real two-sided quotes, archived as they were shown.
    Quoted,
    /// Reconstructed from trades and bars.
    TradeBased,
    /// Priced by a model from the underlying's history.
    Synthetic,
}

/// How far from mid a leg fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Fills {
    /// The share of the half-spread paid on every leg, from 0 (mid) to 1
    /// (the far side of the quote).
    pub share_of_half_spread: Decimal,
}

impl Default for Fills {
    /// The full half-spread: buys at the ask, sells at the bid.
    fn default() -> Self {
        Self {
            share_of_half_spread: Decimal::ONE,
        }
    }
}

/// How a backtest is run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub fills: Fills,
    /// A quote older than this, at its snapshot, is not traded on.
    pub stale_after: TimeDelta,
}

impl Default for Config {
    /// Full half-spread fills; quotes up to 15 minutes old, as on the live
    /// screen.
    fn default() -> Self {
        Self {
            fills: Fills::default(),
            stale_after: TimeDelta::minutes(15),
        }
    }
}

/// Why a history cannot be replayed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BacktestError {
    #[error("snapshots must be in strictly increasing time order; {0} is out of place")]
    Unordered(Timestamp),
    #[error("the history mixes underlyings: {first} and {other}")]
    MixedUnderlying { first: Symbol, other: Symbol },
    #[error("the share of the half-spread must be between 0 and 1")]
    BadFills,
}

/// Why a trade was closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitReason {
    /// Profit reached the target share of max profit.
    ProfitTarget,
    /// The loss reached the stop.
    StopLoss,
    /// The front expiry came within the rule's days.
    DaysToExpiry,
    /// The rule's own signal.
    Signal,
    /// The front expiry passed and the engine settled the trade.
    Expiry,
}

/// An open trade as a rule sees it at one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position<'a> {
    /// The legs, each with its entry fill as its entry price.
    pub strategy: &'a Strategy,
    pub entered: Timestamp,
    /// Paid to enter: positive for a debit, negative for a credit.
    pub entry_cost: Money,
    /// At expiry, given the entry fills.
    pub max_profit: &'a Stat<Money>,
    /// Profit and loss if closed at this snapshot's fills.
    pub pnl: Stat<Money>,
    /// Calendar days from this snapshot's market date to the front expiry.
    pub days_to_expiry: Option<i64>,
}

/// A trading rule: what to open when flat and when to close.
///
/// A rule sees one snapshot at a time and keeps no state of its own, so
/// what it decides depends only on that snapshot and the open trade.
pub trait Rule {
    /// The strategy to open at this snapshot, if any. Entry prices on its
    /// legs are ignored: the engine fills them.
    fn enter(&self, snapshot: &ChainSnapshot) -> Option<Strategy>;

    /// Whether to close the open trade at this snapshot.
    fn exit(&self, position: &Position<'_>, snapshot: &ChainSnapshot) -> Option<ExitReason>;
}

/// The common exits: a profit target, a stop and a days-to-expiry exit,
/// checked in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExitPlan {
    /// Close once profit reaches this share of max profit (0.5 for 50%).
    pub profit_target: Option<Decimal>,
    /// Close once the loss reaches this many dollars.
    pub stop_loss: Option<Money>,
    /// Close once the front expiry is this many calendar days away or fewer.
    pub days_to_expiry: Option<i64>,
}

impl ExitPlan {
    /// "Exit at 50% of max profit or 21 DTE".
    pub fn half_profit_or_21_dte() -> Self {
        Self {
            profit_target: Some(Decimal::new(5, 1)),
            stop_loss: None,
            days_to_expiry: Some(21),
        }
    }

    /// The first exit that fires for `position`, if any. Profit and loss
    /// rules need a profit and loss; the target also needs a max profit.
    pub fn check(&self, position: &Position<'_>) -> Option<ExitReason> {
        if let Stat::Value(pnl) = position.pnl {
            if let (Some(share), Stat::Value(max)) = (self.profit_target, position.max_profit)
                && pnl.amount() >= share * max.amount()
            {
                return Some(ExitReason::ProfitTarget);
            }
            if let Some(stop) = self.stop_loss
                && pnl.amount() <= -stop.amount()
            {
                return Some(ExitReason::StopLoss);
            }
        }
        match (self.days_to_expiry, position.days_to_expiry) {
            (Some(limit), Some(days)) if days <= limit => Some(ExitReason::DaysToExpiry),
            _ => None,
        }
    }
}

/// A rule from an entry choice and an [`ExitPlan`].
pub struct Managed<F> {
    /// What to open, given a snapshot, when flat.
    pub entry: F,
    pub exits: ExitPlan,
}

impl<F: Fn(&ChainSnapshot) -> Option<Strategy>> Rule for Managed<F> {
    fn enter(&self, snapshot: &ChainSnapshot) -> Option<Strategy> {
        (self.entry)(snapshot)
    }

    fn exit(&self, position: &Position<'_>, _: &ChainSnapshot) -> Option<ExitReason> {
        self.exits.check(position)
    }
}

/// What the engine did at one snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "action")]
pub enum Action {
    /// No trade open and the rule opened none.
    Flat,
    /// Opened trade `trade` (an index into the report's trades).
    Entered { trade: usize },
    /// The rule wanted to open a trade that could not be filled.
    CouldNotEnter { why: Reason },
    /// Kept the open trade; its profit and loss if closed here.
    Held { trade: usize, pnl: Stat<Money> },
    /// Closed the open trade.
    Exited { trade: usize, reason: ExitReason },
    /// The rule or the expiry called for a close that could not be filled.
    CouldNotExit {
        trade: usize,
        reason: ExitReason,
        why: Reason,
    },
}

/// One snapshot's decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Decision {
    pub as_of: Timestamp,
    pub spot: Price,
    #[serde(flatten)]
    pub action: Action,
}

/// One leg of a trade, with its fills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TradeLeg {
    pub instrument: Instrument,
    pub quantity: Quantity,
    pub entry: Price,
    /// The closing fill, or the intrinsic value at expiry.
    pub exit: Option<Price>,
}

/// How a trade was closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TradeExit {
    /// When it closed: the snapshot's time, or for a settlement the front
    /// expiry's close.
    pub at: Timestamp,
    pub reason: ExitReason,
    /// A settlement that did not have the closing spot: the last snapshot
    /// at or before the expiry's close was earlier than the close, or the
    /// legs that had not expired were closed on a later snapshot. Never
    /// set on an exit the rule called.
    pub approximate: bool,
    /// Received to close: positive when closing brings cash in.
    pub value: Money,
    /// `value − entry_cost`.
    pub pnl: Money,
}

/// One trade, from entry to exit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trade {
    pub entered: Timestamp,
    pub legs: Vec<TradeLeg>,
    /// Paid to enter: positive for a debit, negative for a credit.
    pub entry_cost: Money,
    pub max_profit: Stat<Money>,
    /// `None` while still open at the end of the history.
    pub exit: Option<TradeExit>,
    /// For a trade still open at the end, its profit and loss if closed at
    /// the last snapshot's fills.
    pub open_pnl: Option<Stat<Money>>,
}

/// Totals over the closed trades, in the order they closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub closed: usize,
    /// Closed with a profit above zero.
    pub wins: usize,
    pub total_pnl: Money,
    pub best: Option<Money>,
    pub worst: Option<Money>,
    /// The largest fall of cumulative closed profit and loss from a
    /// previous high (zero included as the starting high), as a
    /// non-negative amount.
    pub max_drawdown: Money,
    /// Snapshots at which a close was called for and could not be filled.
    /// The trade stayed open past its rule each time, so its result is not
    /// the rule's.
    pub could_not_exit: usize,
    /// What a reader of the totals must know first, in words: empty when
    /// there is nothing.
    pub caveats: Vec<String>,
}

/// Everything a backtest produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub fidelity: Fidelity,
    pub fills: Fills,
    /// One per snapshot, in order.
    pub decisions: Vec<Decision>,
    pub trades: Vec<Trade>,
    pub summary: Summary,
}

/// The trade being held, with its strategy at entry fills.
struct Open {
    index: usize,
    strategy: Strategy,
    front: Option<Expiry>,
    /// Its profit and loss if closed at the latest snapshot's fills.
    pnl: Stat<Money>,
    /// The spot of the last snapshot at or before the front expiry's
    /// close, and whether that snapshot was at the close itself.
    settle: (Price, bool),
    /// The option contracts it holds.
    contracts: Vec<Contract>,
}

impl Open {
    /// Notes `snapshot`'s spot if it is at or before the front's close.
    fn see(&mut self, snapshot: &ChainSnapshot) {
        if let Some(front) = self.front {
            let close = expiry_close(front);
            if snapshot.as_of() <= close {
                self.settle = (snapshot.spot(), snapshot.as_of() == close);
            }
        }
    }
}

/// Replays `rule` over `history`, which must be one underlying's snapshots
/// in strictly increasing time order.
pub fn run<I>(
    history: I,
    fidelity: Fidelity,
    rule: &impl Rule,
    config: &Config,
) -> Result<Report, BacktestError>
where
    I: IntoIterator,
    I::Item: Borrow<ChainSnapshot>,
{
    let mut history = history.into_iter();
    run_fed(|_| history.next(), fidelity, rule, config)
}

/// [`run`] over a source asked for one snapshot at a time and told the
/// option contracts the open trade holds, so that it can keep them in the
/// chain it builds. It sees nothing else of the run, and what it is told
/// was decided on earlier snapshots alone.
pub fn run_fed<S: Borrow<ChainSnapshot>>(
    mut next: impl FnMut(&[Contract]) -> Option<S>,
    fidelity: Fidelity,
    rule: &impl Rule,
    config: &Config,
) -> Result<Report, BacktestError> {
    let share = config.fills.share_of_half_spread;
    if share < Decimal::ZERO || share > Decimal::ONE {
        return Err(BacktestError::BadFills);
    }
    let mut decisions = Vec::new();
    let mut trades: Vec<Trade> = Vec::new();
    let mut open: Option<Open> = None;
    let mut last: Option<(Timestamp, Symbol)> = None;

    while let Some(item) = next(open.as_ref().map_or(&[], |held| &held.contracts)) {
        let snapshot: &ChainSnapshot = item.borrow();
        if let Some((at, symbol)) = &last {
            if snapshot.as_of() <= *at {
                return Err(BacktestError::Unordered(snapshot.as_of()));
            }
            if snapshot.underlying() != symbol {
                return Err(BacktestError::MixedUnderlying {
                    first: symbol.clone(),
                    other: snapshot.underlying().clone(),
                });
            }
        }
        last = Some((snapshot.as_of(), snapshot.underlying().clone()));

        let action = match open.take() {
            Some(held) => {
                let (action, still_open) = step_open(held, snapshot, rule, config, &mut trades);
                open = still_open;
                action
            }
            None => match rule.enter(snapshot) {
                None => Action::Flat,
                Some(strategy) => match fill_entry(&strategy, snapshot, config) {
                    Ok(filled) => {
                        let index = trades.len();
                        let trade = new_trade(&filled, snapshot.as_of());
                        let pnl = match closing_prices(&filled, snapshot, config, None) {
                            Ok(prices) => {
                                Stat::Value(close_value(&filled, &prices) - trade.entry_cost)
                            }
                            Err(why) => Stat::Unavailable(why),
                        };
                        trades.push(trade);
                        let contracts = filled
                            .legs()
                            .iter()
                            .filter_map(|leg| match &leg.instrument {
                                Instrument::Option(contract) => Some(contract.clone()),
                                Instrument::Shares(_) => None,
                            })
                            .collect();
                        let mut held = Open {
                            index,
                            front: filled.expiries().first().copied(),
                            strategy: filled,
                            pnl,
                            settle: (snapshot.spot(), false),
                            contracts,
                        };
                        held.see(snapshot);
                        open = Some(held);
                        Action::Entered { trade: index }
                    }
                    Err(why) => Action::CouldNotEnter { why },
                },
            },
        };
        decisions.push(Decision {
            as_of: snapshot.as_of(),
            spot: snapshot.spot(),
            action,
        });
    }

    if let Some(held) = open {
        trades[held.index].open_pnl = Some(held.pnl);
    }
    let summary = summarise(&trades, &decisions);
    Ok(Report {
        fidelity,
        fills: config.fills,
        decisions,
        trades,
        summary,
    })
}

/// One snapshot with a trade open: settle at expiry, or ask the rule.
fn step_open(
    mut held: Open,
    snapshot: &ChainSnapshot,
    rule: &impl Rule,
    config: &Config,
    trades: &mut [Trade],
) -> (Action, Option<Open>) {
    let trade = held.index;
    held.see(snapshot);
    // Past the front's close: settle, on the last spot at or before it.
    let settlement = held
        .front
        .filter(|front| snapshot.as_of() >= expiry_close(*front))
        .map(|front| Settlement {
            front,
            spot: held.settle.0,
            // The closing spot, and every leg closed at that same moment.
            exact: held.settle.1 && snapshot.as_of() == expiry_close(front),
        });
    let expired = settlement.is_some();
    let closing = closing_prices(&held.strategy, snapshot, config, settlement.as_ref());
    let entry_cost = trades[trade].entry_cost;
    let pnl = match &closing {
        Ok(prices) => Stat::Value(close_value(&held.strategy, prices) - entry_cost),
        Err(why) => Stat::Unavailable(why.clone()),
    };

    let reason = if expired {
        Some(ExitReason::Expiry)
    } else {
        let position = Position {
            strategy: &held.strategy,
            entered: trades[trade].entered,
            entry_cost,
            max_profit: &trades[trade].max_profit,
            pnl: pnl.clone(),
            days_to_expiry: held
                .front
                .map(|front| front.days_from(market_date(snapshot.as_of()))),
        };
        rule.exit(&position, snapshot)
    };

    held.pnl = pnl.clone();
    match (reason, closing) {
        (None, _) => (Action::Held { trade, pnl }, Some(held)),
        (Some(reason), Err(why)) => (Action::CouldNotExit { trade, reason, why }, Some(held)),
        (Some(reason), Ok(prices)) => {
            let value = close_value(&held.strategy, &prices);
            let record = &mut trades[trade];
            for (leg, price) in record.legs.iter_mut().zip(&prices) {
                leg.exit = Some(*price);
            }
            record.exit = Some(TradeExit {
                at: settlement
                    .as_ref()
                    .map_or(snapshot.as_of(), |s| expiry_close(s.front)),
                reason,
                approximate: settlement.as_ref().is_some_and(|s| !s.exact),
                value,
                pnl: value - entry_cost,
            });
            (Action::Exited { trade, reason }, None)
        }
    }
}

/// A trade's front expiry being settled.
struct Settlement {
    front: Expiry,
    /// The spot the expired legs are worth their intrinsic value against.
    spot: Price,
    /// Whether that is the spot at the close itself.
    exact: bool,
}

/// 16:00 New York on the expiry date: when the expiry's options stop
/// trading.
fn expiry_close(expiry: Expiry) -> Timestamp {
    market_close(expiry.date())
}

/// 16:00 New York on `date`, the close: when a daily snapshot is taken.
pub fn market_close(date: NaiveDate) -> Timestamp {
    let close = date.and_time(NaiveTime::from_hms_opt(16, 0, 0).expect("a valid time"));
    chrono_tz::America::New_York
        .from_local_datetime(&close)
        .earliest()
        .expect("16:00 exists on every New York date")
        .to_utc()
}

/// The strategy with each leg's opening fill as its entry price.
fn fill_entry(
    strategy: &Strategy,
    snapshot: &ChainSnapshot,
    config: &Config,
) -> Result<Strategy, Reason> {
    if strategy.underlying() != snapshot.underlying() {
        return Err(Reason::new(WRONG_UNDERLYING));
    }
    let legs = strategy
        .legs()
        .iter()
        .map(|leg| {
            let price = fill(leg, leg.quantity.is_long(), snapshot, config, false)?;
            Ok(Leg::new(leg.instrument.clone(), leg.quantity).with_entry(price))
        })
        .collect::<Result<Vec<_>, Reason>>()?;
    Ok(Strategy::new(legs).expect("the legs of a valid strategy, refilled, are valid"))
}

/// The price each leg closes at, in leg order: its closing fill, or, at a
/// settlement, the intrinsic value of an option of the expiry settled (or
/// an earlier one) against the settlement's spot.
fn closing_prices(
    strategy: &Strategy,
    snapshot: &ChainSnapshot,
    config: &Config,
    settlement: Option<&Settlement>,
) -> Result<Vec<Price>, Reason> {
    strategy
        .legs()
        .iter()
        .map(|leg| match (&leg.instrument, settlement) {
            (Instrument::Option(contract), Some(settled))
                if contract.expiry.date() <= settled.front.date() =>
            {
                let (spot, strike) = (settled.spot.value(), contract.strike.value());
                let intrinsic = match contract.right {
                    Right::Call => spot - strike,
                    Right::Put => strike - spot,
                };
                Ok(Price::new(intrinsic.max(Decimal::ZERO)).expect("not negative"))
            }
            _ => fill(leg, leg.quantity.is_short(), snapshot, config, true),
        })
        .collect()
}

/// The price a trade in `leg`'s instrument fills at: a buy when `buying`.
/// A trade that closes a leg (`closing`) also fills on a fresh quote with
/// an ask and no bid: a buy at the ask, a sale at zero.
fn fill(
    leg: &Leg,
    buying: bool,
    snapshot: &ChainSnapshot,
    config: &Config,
    closing: bool,
) -> Result<Price, Reason> {
    let contract = match &leg.instrument {
        Instrument::Shares(_) => return Ok(snapshot.spot()),
        Instrument::Option(contract) => contract,
    };
    let row = snapshot
        .get(contract.expiry, contract.strike, contract.right)
        .filter(|row| row.contract == contract)
        .ok_or_else(|| Reason::new(NO_QUOTE))?;
    let quote = row.quote;
    match quote.quality(snapshot.as_of(), config.stale_after) {
        QuoteQuality::TwoSided => {}
        QuoteQuality::OneSided
            if closing
                && quote.bid() == Price::ZERO
                && snapshot.as_of() - quote.at() <= config.stale_after =>
        {
            return Ok(if buying { quote.ask() } else { Price::ZERO });
        }
        other => return Err(Reason::new(other.reason_code())),
    }
    let half = (quote.ask().value() - quote.bid().value()) / Decimal::TWO;
    let shift = config.fills.share_of_half_spread * half;
    let mid = quote.mid().value();
    let price = if buying { mid + shift } else { mid - shift };
    Ok(Price::new(price).expect("between the bid and the ask"))
}

/// Cash received for closing every leg at `prices`: a long leg sells and
/// brings cash in, a short leg buys back and pays it out.
fn close_value(strategy: &Strategy, prices: &[Price]) -> Money {
    strategy
        .legs()
        .iter()
        .zip(prices)
        .map(|(leg, price)| Money::of_position(*price, leg.instrument.multiplier(), leg.quantity))
        .sum()
}

fn new_trade(filled: &Strategy, at: Timestamp) -> Trade {
    let entry_cost = filled.entry_cost().expect("every leg has just been filled");
    let max_profit = match ExpiryPayoff::new(filled, entry_cost) {
        Ok(payoff) => match payoff.max_profit() {
            Extreme::Bounded { amount, .. } => Stat::Value(amount),
            _ => Stat::unavailable(UNBOUNDED_PROFIT),
        },
        Err(PayoffError::MultipleExpiries) => Stat::unavailable(MULTIPLE_EXPIRIES),
    };
    Trade {
        entered: at,
        legs: filled
            .legs()
            .iter()
            .map(|leg| TradeLeg {
                instrument: leg.instrument.clone(),
                quantity: leg.quantity,
                entry: leg.entry.expect("filled"),
                exit: None,
            })
            .collect(),
        entry_cost,
        max_profit,
        exit: None,
        open_pnl: None,
    }
}

fn summarise(trades: &[Trade], decisions: &[Decision]) -> Summary {
    let could_not_exit = decisions
        .iter()
        .filter(|d| matches!(d.action, Action::CouldNotExit { .. }))
        .count();
    let mut caveats = Vec::new();
    if could_not_exit > 0 {
        let stuck = decisions
            .iter()
            .filter_map(|d| match d.action {
                Action::CouldNotExit { trade, .. } => Some(trade),
                _ => None,
            })
            .collect::<std::collections::BTreeSet<usize>>()
            .len();
        caveats.push(format!(
            "A close could not be filled at {could_not_exit} {} ({stuck} {}). Those trades stayed open past their rule, so these totals are not the rule's.",
            if could_not_exit == 1 { "snapshot" } else { "snapshots" },
            if stuck == 1 { "trade" } else { "trades" },
        ));
    }
    let mut closed: Vec<&TradeExit> = trades.iter().filter_map(|t| t.exit.as_ref()).collect();
    closed.sort_by_key(|exit| exit.at);
    let pnls: Vec<Money> = closed.iter().map(|exit| exit.pnl).collect();
    let (mut cumulative, mut high, mut drawdown) = (Money::ZERO, Money::ZERO, Money::ZERO);
    for pnl in &pnls {
        cumulative = cumulative + *pnl;
        high = high.max(cumulative);
        drawdown = drawdown.max(high - cumulative);
    }
    Summary {
        closed: pnls.len(),
        wins: pnls.iter().filter(|p| p.amount() > Decimal::ZERO).count(),
        total_pnl: cumulative,
        best: pnls.iter().copied().max(),
        worst: pnls.iter().copied().min(),
        max_drawdown: drawdown,
        could_not_exit,
        caveats,
    }
}
