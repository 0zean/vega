//! The Positions drawer: the journal's strategies with their profit and
//! loss (plan unit M10-03; docs/DESIGN.md sections 6 and 8).
//!
//! Each strategy's lots, in the order they filled and each at its own
//! leg's price, go through M4-07's ledger: cost and realised P&L at
//! average cost. The open legs are then marked on the live chain last
//! loaded for the underlying, at the mid of a fresh two-sided quote. A leg
//! without one is unavailable, with the quote's reason, and the total says
//! which legs it leaves out. With no chain loaded, no leg has a mark.
//!
//! A lot whose leg price the broker never reported (a multi-leg fill
//! recorded before M10-03, or reread from an order report that gave no
//! leg averages) leaves the strategy's cost and P&L unknown,
//! `no_fill_price`, rather than worked out from the net price by a guess.
//!
//! Lots that belong to no strategy are listed apart, and can be grouped
//! into one by hand; the journal keeps the grouping.

use vega_analytics::pnl::{Fill, Ledger};
use vega_app::ports::Clock;
use vega_domain::{ChainSnapshot, Decimal, Instrument, Price, Stat, Strategy};

use crate::commands::{STALE_AFTER, Shell};
use crate::dto::{IpcError, LegView, LotView, PositionLegView, PositionView, PositionsView};
use crate::journal::{
    ExitLevels, JournalError, JournalStrategy, Lot, LotId, Origin, StrategyId, broker_symbol,
};

/// Why a position's cost and P&L are not known: the price some leg of one
/// of its fills traded at was never reported.
pub const NO_FILL_PRICE: &str = "no_fill_price";

/// Why a leg has no mark: no live chain is loaded for its underlying.
pub const NO_CHAIN: &str = "no_chain";

/// Why a leg has no mark: the chain loaded does not list its contract.
pub const NOT_IN_CHAIN: &str = "not_in_chain";

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn unreadable(e: &JournalError) -> IpcError {
    IpcError::Data {
        message: format!("The journal could not be read: {e}"),
    }
}

/// The mark of `instrument` on `chain`: an option's fresh two-sided mid,
/// the stock's last price, or why there is none.
pub fn mark(chain: Option<&ChainSnapshot>, instrument: &Instrument) -> Stat<Price> {
    let Some(chain) = chain else {
        return Stat::unavailable(NO_CHAIN);
    };
    match instrument {
        Instrument::Shares(_) => Stat::Value(chain.spot()),
        Instrument::Option(contract) => {
            match chain
                .get(contract.expiry, contract.strike, contract.right)
                .filter(|row| row.contract == contract)
            {
                Some(row) => row.quote.mark(chain.as_of(), STALE_AFTER),
                None => Stat::unavailable(NOT_IN_CHAIN),
            }
        }
    }
}

/// `lots` through the ledger, in order; `None` when one has no price.
pub fn ledger(lots: &[Lot]) -> Option<Ledger> {
    let mut ledger = Ledger::new();
    for lot in lots {
        let price = Price::new(lot.price?).ok()?;
        ledger.apply(&Fill {
            instrument: lot.instrument.clone(),
            quantity: lot.quantity,
            price,
        });
    }
    Some(ledger)
}

fn text(amount: Decimal) -> String {
    amount.normalize().to_string()
}

fn count(quantity: i64) -> i32 {
    i32::try_from(quantity).unwrap_or(if quantity < 0 { i32::MIN } else { i32::MAX })
}

fn id_view(id: i64) -> Result<u32, IpcError> {
    u32::try_from(id).map_err(|_| IpcError::Data {
        message: format!("the journal's id {id} is out of range"),
    })
}

fn position_view(
    strategy: &JournalStrategy,
    chain: Option<&ChainSnapshot>,
    marks_as_of: Option<String>,
) -> Result<PositionView, IpcError> {
    let mut view = PositionView {
        id: id_view(strategy.id)?,
        underlying: strategy.underlying.to_string(),
        origin: match strategy.origin {
            Origin::Order => "order".into(),
            Origin::Manual => "manual".into(),
        },
        open: strategy.position.is_some(),
        legs: Vec::new(),
        cost: None,
        realised: None,
        unrealised: None,
        missing: Vec::new(),
        problem: None,
        marks_as_of,
        target: strategy.exits.target,
        limit: strategy.exits.limit,
    };
    let leg_view = |instrument: &Instrument, quantity: i64| {
        let marked = mark(chain, instrument);
        PositionLegView {
            symbol: broker_symbol(instrument),
            leg: LegView::of(instrument, count(quantity)),
            entry: None,
            cost: None,
            mark: marked.value().map(|p| text(p.value())),
            mark_problem: marked.reason().map(|r| r.code().to_string()),
            unrealised: None,
        }
    };
    let Some(ledger) = ledger(&strategy.lots) else {
        // What is held is still known; what it cost is not.
        view.problem = Some(NO_FILL_PRICE.into());
        view.legs = strategy
            .position
            .iter()
            .flat_map(Strategy::legs)
            .map(|leg| leg_view(&leg.instrument, i64::from(leg.quantity.get())))
            .collect();
        return Ok(view);
    };
    let pnl = ledger.marked(|instrument| mark(chain, instrument));
    view.legs = pnl
        .legs
        .iter()
        .map(|leg| {
            let shares =
                Decimal::from(leg.quantity) * Decimal::from(leg.instrument.multiplier().get());
            PositionLegView {
                entry: Some(text(leg.cost.amount() / shares)),
                cost: Some(text(leg.cost.amount())),
                unrealised: leg.unrealised.value().map(|m| text(m.amount())),
                ..leg_view(&leg.instrument, leg.quantity)
            }
        })
        .collect();
    view.cost = Some(text(pnl.cost.amount()));
    view.realised = Some(text(pnl.realised.amount()));
    view.unrealised = Some(text(pnl.unrealised.amount.amount()));
    view.missing = pnl.unrealised.missing.iter().map(broker_symbol).collect();
    Ok(view)
}

/// Every strategy the journal holds, oldest first, at the marks of the
/// chains loaded now; and the lots that belong to none.
pub fn positions<K: Clock, A>(shell: &Shell<K, A>) -> Result<PositionsView, IpcError> {
    let journal = shell.journal().ok_or_else(|| IpcError::Data {
        message: "No journal is open, so no positions are recorded.".into(),
    })?;
    let (strategies, ungrouped) = {
        let journal = lock(journal);
        (
            journal.strategies().map_err(|e| unreadable(&e))?,
            journal.ungrouped().map_err(|e| unreadable(&e))?,
        )
    };
    let positions = strategies
        .iter()
        .map(|strategy| {
            let chain = shell.live().latest(&strategy.underlying);
            let fetched = shell.live().fetched(&strategy.underlying).map(|at| {
                at.with_timezone(&chrono_tz::America::New_York)
                    .format("%H:%M:%S ET")
                    .to_string()
            });
            position_view(
                strategy,
                chain.as_deref(),
                fetched.filter(|_| chain.is_some()),
            )
        })
        .collect::<Result<_, _>>()?;
    let ungrouped = ungrouped
        .iter()
        .map(|lot| {
            Ok(LotView {
                id: id_view(lot.id)?,
                underlying: lot.instrument.underlying().to_string(),
                symbol: broker_symbol(&lot.instrument),
                quantity: count(lot.quantity),
                price: lot.price.map(text),
            })
        })
        .collect::<Result<_, IpcError>>()?;
    Ok(PositionsView {
        positions,
        ungrouped,
        journal_problem: shell.trading().journal_problem(),
    })
}

/// Keeps a profit target and a loss limit with position `id`, in place of
/// whatever it had, and answers the positions as they then stand. Both are
/// profit and loss in dollars: the target above zero, the limit below.
pub fn set_exits<K: Clock, A>(
    shell: &Shell<K, A>,
    id: u32,
    target: Option<f64>,
    limit: Option<f64>,
) -> Result<PositionsView, IpcError> {
    if target.is_some_and(|t| !(t.is_finite() && t > 0.0)) {
        return Err(IpcError::Invalid {
            message: "The profit target must be an amount above zero.".into(),
        });
    }
    if limit.is_some_and(|l| !(l.is_finite() && l < 0.0)) {
        return Err(IpcError::Invalid {
            message: "The loss limit must be an amount below zero: -150 for a $150 loss.".into(),
        });
    }
    let journal = shell.journal().ok_or_else(|| IpcError::Data {
        message: "No journal is open, so nothing can be kept with a position.".into(),
    })?;
    let kept = lock(journal).set_exits(StrategyId::from(id), ExitLevels { target, limit });
    kept.map_err(|e| match e {
        JournalError::UnknownStrategy(_) => IpcError::Invalid {
            message: format!("The journal holds no position {id}."),
        },
        other => IpcError::Data {
            message: shell.trading().note_journal_problem(format!(
                "The journal could not keep the target and limit: {other}"
            )),
        },
    })?;
    positions(shell)
}

/// A held position against its own exits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Standing {
    /// Realised and unrealised together, at the marks of the chain loaded
    /// now; `None` when a fill has no price or a leg has no mark, since
    /// part of a P&L is not the position's.
    pub pnl: Option<f64>,
    pub exits: ExitLevels,
}

/// Where position `id` stands against its target and limit; `None` when
/// the journal holds no such position.
pub fn standing<K: Clock, A>(shell: &Shell<K, A>, id: u32) -> Option<Standing> {
    let strategies = lock(shell.journal()?).strategies().ok()?;
    let held = strategies
        .into_iter()
        .find(|s| s.id == StrategyId::from(id))?;
    let chain = shell.live().latest(&held.underlying);
    let pnl = ledger(&held.lots).and_then(|ledger| {
        let marked = ledger.marked(|instrument| mark(chain.as_deref(), instrument));
        marked
            .unrealised
            .missing
            .is_empty()
            .then(|| marked.realised.amount() + marked.unrealised.amount.amount())
            .and_then(|total| total.to_string().parse::<f64>().ok())
    });
    Some(Standing {
        pnl,
        exits: held.exits,
    })
}

/// Groups ungrouped lots, all on one underlying, into a strategy, and
/// answers the positions as they then stand.
pub fn group_lots<K: Clock, A>(
    shell: &Shell<K, A>,
    lots: &[u32],
) -> Result<PositionsView, IpcError> {
    let journal = shell.journal().ok_or_else(|| IpcError::Data {
        message: "No journal is open, so there is nothing to group.".into(),
    })?;
    let ids: Vec<LotId> = lots.iter().map(|&id| LotId::from(id)).collect();
    let grouped = lock(journal).group(&ids);
    grouped.map_err(|e| match e {
        JournalError::Store(_) | JournalError::Corrupt { .. } => IpcError::Data {
            message: shell
                .trading()
                .note_journal_problem(format!("The journal could not group the fills: {e}")),
        },
        refused => IpcError::Invalid {
            message: refused.to_string(),
        },
    })?;
    positions(shell)
}

/// The open position the journal holds as strategy `id`.
pub fn open_position<K: Clock, A>(
    shell: &Shell<K, A>,
    id: u32,
) -> Result<(StrategyId, Strategy), IpcError> {
    let journal = shell.journal().ok_or_else(|| IpcError::Data {
        message: "No journal is open, so no positions are recorded.".into(),
    })?;
    let strategies = lock(journal).strategies().map_err(|e| unreadable(&e))?;
    let held = strategies
        .into_iter()
        .find(|s| s.id == StrategyId::from(id))
        .ok_or_else(|| IpcError::Invalid {
            message: format!("The journal holds no position {id}."),
        })?;
    let position = held.position.ok_or_else(|| IpcError::Invalid {
        message: format!("Position {id} is closed: there is nothing left to trade."),
    })?;
    Ok((held.id, position))
}
