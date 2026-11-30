//! The trade journal: which fills make which strategy (docs/DESIGN.md
//! section 8).
//!
//! Alpaca reports positions per contract, so a calendar would come back as
//! two unrelated legs. The journal keeps what Vega knows at entry instead:
//! every order sent, with its legs and the [`Analysis`] bytes shown when you
//! confirmed it, and every execution the trade stream reports. Each
//! execution becomes one *lot* per order leg, `ratio × units` contracts,
//! signed by side.
//!
//! - A multi-leg order's lots form one strategy, made when the order is
//!   recorded; a replacement's join the order it replaced.
//! - A single-leg order's lots stay ungrouped: one leg says nothing about
//!   what it belongs with. You can group lots by hand, and ungroup any
//!   strategy back into its lots.
//! - A strategy's position is its lots netted per instrument, in the order
//!   they were first filled; legs that net to zero drop out, and a strategy
//!   with nothing left is closed.
//!
//! Closing and rolling orders name the strategy their fills belong to
//! (M4-08); fills of orders the journal never saw are left to M4-06's
//! reconciliation. Everything is in the archive's SQLite file, under the
//! same migrations, and each change is one transaction.
//!
//! [`Analysis`]: vega_app::analysis::Analysis

use std::path::Path;
use std::str::FromStr;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use vega_domain::{
    Decimal, Instrument, Intent, Leg, OrderUpdate, Quantity, Side, Strategy, SubmittedOrder,
    Symbol, Timestamp, TradeEvent,
};

use crate::store::{StoreError, nanos, open_connection};

pub type StrategyId = i64;
pub type LotId = i64;

/// Why the journal could not do what was asked.
#[derive(Debug, thiserror::Error)]
pub enum JournalError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("lot {0} is not in the journal")]
    UnknownLot(LotId),
    #[error("strategy {0} is not in the journal")]
    UnknownStrategy(StrategyId),
    #[error("lot {0} already belongs to a strategy; ungroup it first")]
    AlreadyGrouped(LotId),
    #[error("a strategy holds one underlying; these lots are on several")]
    MixedUnderlyings,
    #[error("a group needs at least one lot")]
    EmptyGroup,
    #[error("an execution of {units} units is not a whole number of units")]
    PartUnit { units: Decimal },
    #[error("journal {field} `{value}` is not valid")]
    Corrupt { field: &'static str, value: String },
}

impl From<rusqlite::Error> for JournalError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Store(StoreError::Sqlite(e))
    }
}

/// How a strategy came to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The fills of one multi-leg order.
    Order,
    /// Grouped by hand.
    Manual,
}

/// One order leg's share of one execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lot {
    pub id: LotId,
    pub instrument: Instrument,
    /// Contracts (or shares), negative when sold.
    pub quantity: i64,
    pub broker_id: String,
    pub execution_id: String,
}

/// A strategy and the lots it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct JournalStrategy {
    pub id: StrategyId,
    pub underlying: Symbol,
    pub origin: Origin,
    pub lots: Vec<Lot>,
    /// The lots netted per instrument; `None` once every leg nets to zero.
    pub position: Option<Strategy>,
}

/// The journal, on the archive's SQLite file.
#[derive(Debug)]
pub struct Journal {
    conn: Connection,
}

fn corrupt(field: &'static str, value: impl ToString) -> JournalError {
    JournalError::Corrupt {
        field,
        value: value.to_string(),
    }
}

fn underlying_of(instrument: &Instrument) -> &Symbol {
    match instrument {
        Instrument::Option(contract) => &contract.underlying,
        Instrument::Shares(symbol) => symbol,
    }
}

fn instrument_text(instrument: &Instrument) -> String {
    serde_json::to_string(instrument).expect("an instrument serialises")
}

fn instrument_of(text: &str) -> Result<Instrument, JournalError> {
    serde_json::from_str(text).map_err(|_| corrupt("instrument", text))
}

impl Journal {
    /// Opens the journal in the database at `path`, creating and migrating
    /// it as the archive does.
    pub fn open(path: &Path) -> Result<Self, JournalError> {
        Ok(Self {
            conn: open_connection(path)?,
        })
    }

    /// Records an order the broker accepted, with the analysis shown when
    /// it was confirmed. Its fills will join `into` when given (a close or
    /// a roll); otherwise a replacement's join the order it replaced, a
    /// multi-leg order's a new strategy, and a single-leg order's none.
    /// Recording the same order again changes nothing. Returns the strategy
    /// its fills will join.
    pub fn record_order(
        &mut self,
        order: &SubmittedOrder,
        at: Timestamp,
        analysis: Option<&[u8]>,
        into: Option<StrategyId>,
    ) -> Result<Option<StrategyId>, JournalError> {
        let tx = self.conn.transaction()?;
        if let Some(existing) = tx
            .query_row(
                "SELECT strategy_id FROM journal_orders WHERE broker_id = ?1",
                [&order.broker_id],
                |r| r.get::<_, Option<StrategyId>>(0),
            )
            .optional()?
        {
            return Ok(existing);
        }
        let draft = order.order.order();
        let underlying = draft.underlying().to_string();
        let at_ns = nanos(at)?;
        if let Some(id) = into {
            exists(&tx, id)?;
        }
        let replaced = match &order.replaces {
            Some(old) => tx
                .query_row(
                    "SELECT strategy_id FROM journal_orders WHERE broker_id = ?1",
                    [old],
                    |r| r.get::<_, Option<StrategyId>>(0),
                )
                .optional()?
                .flatten(),
            None => None,
        };
        let strategy = match (into, replaced) {
            (Some(id), _) | (None, Some(id)) => Some(id),
            (None, None) if draft.legs().len() > 1 => {
                Some(new_strategy(&tx, &underlying, at_ns, "order")?)
            }
            (None, None) => None,
        };
        tx.execute(
            "INSERT INTO journal_orders (broker_id, client_order_id, underlying, quantity,
                limit_price, submitted_at_ns, replaces, strategy_id, analysis)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                order.broker_id,
                order.client_order_id,
                underlying,
                draft.quantity(),
                order.order.limit().to_string(),
                at_ns,
                order.replaces,
                strategy,
                analysis,
            ],
        )?;
        for (i, leg) in draft.legs().iter().enumerate() {
            tx.execute(
                "INSERT INTO journal_order_legs (broker_id, leg, instrument, side, intent, ratio)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    order.broker_id,
                    i as i64,
                    instrument_text(&leg.instrument),
                    match leg.side {
                        Side::Buy => "buy",
                        Side::Sell => "sell",
                    },
                    match leg.intent {
                        Intent::Open => "open",
                        Intent::Close => "close",
                    },
                    leg.ratio,
                ],
            )?;
        }
        tx.commit()?;
        Ok(strategy)
    }

    /// Records a fill from the trade stream. Returns whether it was new:
    /// an execution already recorded, an update that is not a fill, and a
    /// fill of an order the journal never saw change nothing.
    pub fn apply(&mut self, update: &OrderUpdate) -> Result<bool, JournalError> {
        let execution = match &update.event {
            TradeEvent::Fill { execution } | TradeEvent::PartialFill { execution } => execution,
            _ => return Ok(false),
        };
        let units = execution.qty;
        if units.fract() != Decimal::ZERO {
            return Err(JournalError::PartUnit { units });
        }
        let units = i64::try_from(units).map_err(|_| JournalError::PartUnit { units })?;
        let tx = self.conn.transaction()?;
        let Some(strategy) = tx
            .query_row(
                "SELECT strategy_id FROM journal_orders WHERE broker_id = ?1",
                [&update.broker_id],
                |r| r.get::<_, Option<StrategyId>>(0),
            )
            .optional()?
        else {
            return Ok(false);
        };
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO journal_executions (execution_id, broker_id, units, price, at_ns)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                execution.id,
                update.broker_id,
                execution.qty.to_string(),
                execution.price.to_string(),
                nanos(execution.at)?,
            ],
        )?;
        if inserted == 0 {
            return Ok(false);
        }
        let legs: Vec<(i64, String, String, i64)> = tx
            .prepare(
                "SELECT leg, instrument, side, ratio FROM journal_order_legs
                 WHERE broker_id = ?1 ORDER BY leg",
            )?
            .query_map([&update.broker_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<_, _>>()?;
        for (leg, instrument, side, ratio) in legs {
            let sign = match side.as_str() {
                "buy" => 1,
                "sell" => -1,
                other => return Err(corrupt("side", other)),
            };
            tx.execute(
                "INSERT INTO journal_lots (execution_id, leg, instrument, quantity, strategy_id)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    execution.id,
                    leg,
                    instrument,
                    sign * ratio * units,
                    strategy
                ],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Every strategy, oldest first.
    pub fn strategies(&self) -> Result<Vec<JournalStrategy>, JournalError> {
        let rows: Vec<(StrategyId, String, String)> = self
            .conn
            .prepare("SELECT id, underlying, origin FROM journal_strategies ORDER BY id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        rows.into_iter()
            .map(|(id, underlying, origin)| {
                let lots = self.lots_where(Some(id))?;
                Ok(JournalStrategy {
                    id,
                    underlying: Symbol::parse(&underlying)
                        .map_err(|_| corrupt("underlying", &underlying))?,
                    origin: origin.parse()?,
                    position: position(&lots)?,
                    lots,
                })
            })
            .collect()
    }

    /// Lots that belong to no strategy, oldest first.
    pub fn ungrouped(&self) -> Result<Vec<Lot>, JournalError> {
        self.lots_where(None)
    }

    /// Groups ungrouped lots, all on one underlying, into a new strategy.
    pub fn group(&mut self, lots: &[LotId]) -> Result<StrategyId, JournalError> {
        if lots.is_empty() {
            return Err(JournalError::EmptyGroup);
        }
        let tx = self.conn.transaction()?;
        let mut underlying: Option<Symbol> = None;
        // A hand-made strategy dates from its latest fill.
        let mut created = i64::MIN;
        for &lot in lots {
            let (instrument, strategy, at_ns): (String, Option<StrategyId>, i64) = tx
                .query_row(
                    "SELECT l.instrument, l.strategy_id, e.at_ns
                     FROM journal_lots l JOIN journal_executions e USING (execution_id)
                     WHERE l.id = ?1",
                    [lot],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .ok_or(JournalError::UnknownLot(lot))?;
            created = created.max(at_ns);
            if strategy.is_some() {
                return Err(JournalError::AlreadyGrouped(lot));
            }
            let on = underlying_of(&instrument_of(&instrument)?).clone();
            match &underlying {
                Some(u) if *u != on => return Err(JournalError::MixedUnderlyings),
                _ => underlying = Some(on),
            }
        }
        let underlying = underlying.expect("at least one lot").to_string();
        let id = new_strategy(&tx, &underlying, created, "manual")?;
        for &lot in lots {
            tx.execute(
                "UPDATE journal_lots SET strategy_id = ?1 WHERE id = ?2",
                params![id, lot],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Dissolves a strategy: its lots become ungrouped, and later fills of
    /// the orders that fed it stay ungrouped too. Returns the lots freed.
    pub fn ungroup(&mut self, id: StrategyId) -> Result<Vec<LotId>, JournalError> {
        let tx = self.conn.transaction()?;
        exists(&tx, id)?;
        let lots: Vec<LotId> = tx
            .prepare("SELECT id FROM journal_lots WHERE strategy_id = ?1 ORDER BY id")?
            .query_map([id], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        tx.execute(
            "UPDATE journal_lots SET strategy_id = NULL WHERE strategy_id = ?1",
            [id],
        )?;
        tx.execute(
            "UPDATE journal_orders SET strategy_id = NULL WHERE strategy_id = ?1",
            [id],
        )?;
        tx.execute("DELETE FROM journal_strategies WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(lots)
    }

    /// The analysis bytes stored when the order that founded strategy `id`
    /// was confirmed, exactly as given; `None` for a strategy grouped by
    /// hand or an order recorded without one.
    pub fn entry_analysis(&self, id: StrategyId) -> Result<Option<Vec<u8>>, JournalError> {
        exists(&self.conn, id)?;
        Ok(self
            .conn
            .query_row(
                "SELECT analysis FROM journal_orders WHERE strategy_id = ?1
                 ORDER BY submitted_at_ns, broker_id LIMIT 1",
                [id],
                |r| r.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()?
            .flatten())
    }

    /// The analysis bytes stored with one order.
    pub fn order_analysis(&self, broker_id: &str) -> Result<Option<Vec<u8>>, JournalError> {
        Ok(self
            .conn
            .query_row(
                "SELECT analysis FROM journal_orders WHERE broker_id = ?1",
                [broker_id],
                |r| r.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()?
            .flatten())
    }

    fn lots_where(&self, strategy: Option<StrategyId>) -> Result<Vec<Lot>, JournalError> {
        let mut stmt = self.conn.prepare(
            "SELECT l.id, l.instrument, l.quantity, e.broker_id, l.execution_id
             FROM journal_lots l JOIN journal_executions e USING (execution_id)
             WHERE l.strategy_id IS ?1 ORDER BY l.id",
        )?;
        let rows: Vec<(LotId, String, i64, String, String)> = stmt
            .query_map([strategy], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<_, _>>()?;
        rows.into_iter()
            .map(|(id, instrument, quantity, broker_id, execution_id)| {
                Ok(Lot {
                    id,
                    instrument: instrument_of(&instrument)?,
                    quantity,
                    broker_id,
                    execution_id,
                })
            })
            .collect()
    }
}

fn exists(conn: &Connection, id: StrategyId) -> Result<(), JournalError> {
    conn.query_row(
        "SELECT 1 FROM journal_strategies WHERE id = ?1",
        [id],
        |_| Ok(()),
    )
    .optional()?
    .ok_or(JournalError::UnknownStrategy(id))
}

fn new_strategy(
    tx: &Transaction<'_>,
    underlying: &str,
    at_ns: i64,
    origin: &str,
) -> Result<StrategyId, JournalError> {
    tx.execute(
        "INSERT INTO journal_strategies (underlying, created_at_ns, origin) VALUES (?1, ?2, ?3)",
        params![underlying, at_ns, origin],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Lots netted per instrument, in the order each was first filled.
fn position(lots: &[Lot]) -> Result<Option<Strategy>, JournalError> {
    let mut net: Vec<(Instrument, i64)> = Vec::new();
    for lot in lots {
        match net.iter_mut().find(|(i, _)| *i == lot.instrument) {
            Some((_, n)) => *n += lot.quantity,
            None => net.push((lot.instrument.clone(), lot.quantity)),
        }
    }
    let legs: Vec<Leg> = net
        .into_iter()
        .filter(|(_, n)| *n != 0)
        .map(|(instrument, n)| {
            let n = i32::try_from(n).map_err(|_| corrupt("quantity", n))?;
            let quantity = Quantity::new(n).map_err(|_| corrupt("quantity", n))?;
            Ok(Leg::new(instrument, quantity))
        })
        .collect::<Result<_, JournalError>>()?;
    if legs.is_empty() {
        return Ok(None);
    }
    Strategy::new(legs)
        .map(Some)
        .map_err(|e| corrupt("strategy", e))
}

impl FromStr for Origin {
    type Err = JournalError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "order" => Ok(Self::Order),
            "manual" => Ok(Self::Manual),
            other => Err(corrupt("origin", other)),
        }
    }
}
