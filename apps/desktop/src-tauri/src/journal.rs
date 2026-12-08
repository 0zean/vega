//! The trade journal: which fills make which strategy (docs/DESIGN.md
//! section 8).
//!
//! Alpaca reports positions per contract, so a calendar would come back as
//! two unrelated legs. The journal keeps what Vega knows at entry instead:
//! every order sent, with its legs and the [`Analysis`] bytes shown when you
//! confirmed it, and every execution the trade stream reports. Each
//! execution becomes one *lot* per order leg, `ratio × units` contracts,
//! signed by side, at the price that leg traded at where the broker says
//! (M10-03): a strategy's cost and realised P&L are its lots' through
//! M4-07's ledger. A lot whose leg price nobody reported has none, and
//! the strategy's cost is then not known rather than guessed.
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
//! (M4-08).
//!
//! **Assignment, exercise and expiry (M10-04)** are no order's fill: the
//! broker reports them as account activities. Each one applied is kept by
//! its id, so it is applied once, and becomes lots of its own: the option
//! leaving at a price of nothing, and any shares delivered arriving at the
//! strike, in the strategy that held the option. The ledger then treats
//! them as it does any other lot (`crate::activities`).
//!
//! **No fill is lost (M7-02).** An order is recorded before it is sent,
//! under the client order id it goes out under, and takes the broker's id
//! when the reply arrives. So a fill that beats the reply finds its order;
//! one for an order the journal does not know at all is parked and applied
//! when the order is recorded (what stays parked is an order Vega did not
//! send, which M4-06's reconciliation shows). An order keeps its state, and
//! the ones still open are read again from the broker at startup and
//! whenever the trade stream has been away ([`Journal::unsettled`],
//! [`Journal::reconcile`]): filled units the journal lacks are recorded
//! then, as an execution marked `reread`.
//!
//! Everything is in the archive's SQLite file, under the same migrations,
//! and each change is one transaction.
//!
//! [`Analysis`]: vega_app::analysis::Analysis

use std::path::Path;
use std::str::FromStr;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use vega_app::ports::OrderReport;
use vega_app::reconcile::{Activity, ActivityKind};
use vega_domain::{
    Decimal, Execution, Instrument, Intent, Leg, LegPrice, OccSymbol, OrderLeg, OrderState,
    OrderUpdate, Quantity, ReviewedOrder, Side, Strategy, SubmittedOrder, Symbol, Timestamp,
    TrackedOrder, TradeEvent,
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
    #[error("order {0} is not in the journal")]
    UnknownOrder(String),
    #[error("journal {field} `{value}` is not valid")]
    Corrupt { field: &'static str, value: String },
}

/// Where an order stands, as the journal keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalState {
    /// Recorded and about to be sent, or sent with no answer yet.
    Pending,
    /// The broker holds no order under its id: it was never sent.
    Unsent,
    Working,
    PartiallyFilled,
    Filled,
    Canceled,
    Expired,
    Rejected,
    Replaced,
}

impl JournalState {
    const ALL: [Self; 9] = [
        Self::Pending,
        Self::Unsent,
        Self::Working,
        Self::PartiallyFilled,
        Self::Filled,
        Self::Canceled,
        Self::Expired,
        Self::Rejected,
        Self::Replaced,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Unsent => "unsent",
            Self::Working => "working",
            Self::PartiallyFilled => "partially_filled",
            Self::Filled => "filled",
            Self::Canceled => "canceled",
            Self::Expired => "expired",
            Self::Rejected => "rejected",
            Self::Replaced => "replaced",
        }
    }

    /// A state moves only to one of a higher rank, so it never moves back
    /// and an end is an end.
    fn rank(self) -> u8 {
        match self {
            Self::Pending | Self::Unsent => 0,
            Self::Working => 1,
            Self::PartiallyFilled => 2,
            _ => 3,
        }
    }
}

impl FromStr for JournalState {
    type Err = JournalError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|state| state.as_str() == text)
            .ok_or_else(|| corrupt("state", text))
    }
}

/// An order as the journal holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct JournalOrder {
    /// The id it was sent under.
    pub client_order_id: String,
    /// The broker's id, once the broker has answered or reported a fill.
    pub broker_id: Option<String>,
    pub underlying: Symbol,
    /// Units ordered.
    pub quantity: u32,
    /// The net limit per unit.
    pub limit: Decimal,
    pub state: JournalState,
    /// Why it was rejected, or the broker id of what replaced it.
    pub detail: Option<String>,
    /// The broker id of the order it replaced.
    pub replaces: Option<String>,
    pub legs: Vec<OrderLeg>,
    /// Each execution once, oldest first.
    pub executions: Vec<Execution>,
}

impl JournalOrder {
    /// Units filled: the sum of its executions.
    pub fn filled(&self) -> Decimal {
        self.executions.iter().map(|e| e.qty).sum()
    }

    /// The order for the tracker, once the broker has given it an id.
    pub fn tracked(&self) -> Option<(String, TrackedOrder)> {
        let state = match self.state {
            JournalState::Pending | JournalState::Unsent => return None,
            JournalState::Working => OrderState::Working,
            JournalState::PartiallyFilled => OrderState::PartiallyFilled,
            JournalState::Filled => OrderState::Filled,
            JournalState::Canceled => OrderState::Canceled,
            JournalState::Expired => OrderState::Expired,
            JournalState::Rejected => OrderState::Rejected {
                reason: self.detail.clone().unwrap_or_default(),
            },
            JournalState::Replaced => OrderState::Replaced {
                by: self.detail.clone().unwrap_or_default(),
            },
        };
        Some((
            self.broker_id.clone()?,
            TrackedOrder {
                client_order_id: self.client_order_id.clone(),
                state,
                executions: self.executions.clone(),
                replaces: self.replaces.clone(),
            },
        ))
    }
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

/// One order leg's share of one execution, or one instrument's share of
/// an account activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lot {
    pub id: LotId,
    pub instrument: Instrument,
    /// Contracts (or shares), negative when sold.
    pub quantity: i64,
    /// What it traded at, per share; `None` when the broker reported only
    /// the order's net price.
    pub price: Option<Decimal>,
    /// The order's and the execution's ids; empty for an activity's lot.
    pub broker_id: String,
    pub execution_id: String,
    /// The activity that made it, when it is not an order's fill.
    pub activity: Option<String>,
    /// When it filled, or when its activity was applied.
    pub at_ns: i64,
}

/// One change an account activity makes to what is held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityLot {
    /// The strategy it is in; `None` for a holding that is ungrouped.
    pub strategy: Option<StrategyId>,
    pub instrument: Instrument,
    /// Contracts (or shares) added, negative when taken away.
    pub quantity: i64,
    /// Per share: nothing for an option that left, the strike for shares.
    pub price: Decimal,
}

/// When a position is to be closed: its profit target and loss limit, as
/// profit and loss in dollars (M10-08). The target is above zero and the
/// limit below; either may be unset.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ExitLevels {
    pub target: Option<f64>,
    pub limit: Option<f64>,
}

/// A strategy and the lots it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct JournalStrategy {
    pub id: StrategyId,
    pub underlying: Symbol,
    pub origin: Origin,
    pub exits: ExitLevels,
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

/// `instrument` as a broker names it: an option's OCC symbol, or the
/// stock's own.
pub fn broker_symbol(instrument: &Instrument) -> String {
    match instrument {
        Instrument::Option(c) => OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike)
            .map(|s| s.to_string())
            .unwrap_or_else(|_| format!("{c:?}")),
        Instrument::Shares(symbol) => symbol.to_string(),
    }
}

fn leg_prices_text(legs: &[LegPrice]) -> String {
    let pairs: Vec<(&str, String)> = legs
        .iter()
        .map(|l| (l.symbol.as_str(), l.price.to_string()))
        .collect();
    serde_json::to_string(&pairs).expect("pairs of text serialise")
}

fn leg_prices_of(text: Option<&str>) -> Result<Vec<LegPrice>, JournalError> {
    let Some(text) = text else {
        return Ok(Vec::new());
    };
    let pairs: Vec<(String, String)> =
        serde_json::from_str(text).map_err(|_| corrupt("leg_prices", text))?;
    pairs
        .into_iter()
        .map(|(symbol, price)| {
            Ok(LegPrice {
                symbol,
                price: Decimal::from_str(&price).map_err(|_| corrupt("leg_prices", &price))?,
            })
        })
        .collect()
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

    /// Records an order about to be sent, under the id it will be sent
    /// under, with the analysis shown when it was confirmed. It is
    /// `pending` until [`Journal::acknowledge`] gives it the broker's id.
    /// Its fills will join `into` when given (a close or a roll);
    /// otherwise a multi-leg order's found a new strategy, and a
    /// single-leg order's none. Recording the same order again changes
    /// nothing, except that one marked unsent is pending once more.
    /// Returns the strategy its fills will join.
    pub fn record_pending(
        &mut self,
        order: &ReviewedOrder,
        client_order_id: &str,
        at: Timestamp,
        analysis: Option<&[u8]>,
        into: Option<StrategyId>,
    ) -> Result<Option<StrategyId>, JournalError> {
        let tx = self.conn.transaction()?;
        let strategy = match known(&tx, "", client_order_id)? {
            Some(held) => {
                tx.execute(
                    "UPDATE journal_orders SET state = 'pending'
                     WHERE client_order_id = ?1 AND state = 'unsent'",
                    [client_order_id],
                )?;
                held.strategy
            }
            None => {
                let new = NewOrder {
                    order,
                    client_order_id,
                    broker_id: None,
                    replaces: None,
                    state: JournalState::Pending,
                };
                let strategy = insert_order(&tx, &new, at, analysis, into)?;
                unpark(&tx, client_order_id)?;
                strategy
            }
        };
        tx.commit()?;
        Ok(strategy)
    }

    /// Gives a recorded order the broker's id, now that the broker has
    /// answered, and applies any fill that was waiting for it. Returns how
    /// many were.
    pub fn acknowledge(&mut self, order: &SubmittedOrder) -> Result<usize, JournalError> {
        let tx = self.conn.transaction()?;
        let held = known(&tx, "", &order.client_order_id)?
            .ok_or_else(|| JournalError::UnknownOrder(order.client_order_id.clone()))?;
        adopt(&tx, &held, &order.broker_id)?;
        if let Some(replaces) = &order.replaces {
            tx.execute(
                "UPDATE journal_orders SET replaces = ?1
                 WHERE client_order_id = ?2 AND replaces IS NULL",
                params![replaces, held.client_order_id],
            )?;
        }
        advance(&tx, &held, JournalState::Working, None)?;
        let applied = unpark(&tx, &held.client_order_id)?;
        tx.commit()?;
        Ok(applied)
    }

    /// Records an order the broker accepted, in one step: what
    /// [`Journal::record_pending`] and [`Journal::acknowledge`] do between
    /// them, for an order that was not recorded before it was sent. A
    /// replacement's fills join the order it replaced. Recording the same
    /// order again changes nothing. Returns the strategy its fills will
    /// join.
    pub fn record_order(
        &mut self,
        order: &SubmittedOrder,
        at: Timestamp,
        analysis: Option<&[u8]>,
        into: Option<StrategyId>,
    ) -> Result<Option<StrategyId>, JournalError> {
        let tx = self.conn.transaction()?;
        let strategy = match known(&tx, &order.broker_id, &order.client_order_id)? {
            Some(held) => {
                adopt(&tx, &held, &order.broker_id)?;
                advance(&tx, &held, JournalState::Working, None)?;
                held.strategy
            }
            None => {
                let new = NewOrder {
                    order: &order.order,
                    client_order_id: &order.client_order_id,
                    broker_id: Some(&order.broker_id),
                    replaces: order.replaces.as_deref(),
                    state: JournalState::Working,
                };
                insert_order(&tx, &new, at, analysis, into)?
            }
        };
        unpark(&tx, &order.client_order_id)?;
        tx.commit()?;
        Ok(strategy)
    }

    /// Folds in an update from the trade stream. Returns whether it was a
    /// fill not recorded before.
    ///
    /// The order is found by its broker id or, failing that, by its client
    /// order id: a fill can arrive before the submission's own reply, and
    /// the journal then learns the broker id from the fill. A fill of an
    /// order the journal does not know at all is parked, and applied when
    /// the order is recorded. Other updates move the order's state forward.
    ///
    /// A fill is recorded whatever state the order is in. If a reread had
    /// already counted units this fill also reports, so that the order
    /// would hold more than its quantity, the reread's share gives way.
    pub fn apply(&mut self, update: &OrderUpdate) -> Result<bool, JournalError> {
        let fill = match &update.event {
            TradeEvent::Fill { execution } | TradeEvent::PartialFill { execution } => {
                Some((execution, whole_units(execution.qty)?))
            }
            _ => None,
        };
        let tx = self.conn.transaction()?;
        let Some(held) = known(&tx, &update.broker_id, &update.client_order_id)? else {
            if let Some((execution, units)) = fill {
                tx.execute(
                    "INSERT OR IGNORE INTO journal_parked
                        (execution_id, broker_id, client_order_id, units, price, at_ns,
                         leg_prices)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        execution.id,
                        update.broker_id,
                        update.client_order_id,
                        units,
                        execution.price.to_string(),
                        nanos(execution.at)?,
                        leg_prices_text(&execution.legs),
                    ],
                )?;
                tx.commit()?;
            }
            return Ok(false);
        };
        adopt(&tx, &held, &update.broker_id)?;
        let new = match fill {
            Some((execution, units)) => {
                let new = record_execution(
                    &tx,
                    &held,
                    &execution.id,
                    units,
                    execution.price,
                    &execution.legs,
                    nanos(execution.at)?,
                    "stream",
                )?;
                if new {
                    trim_rereads(&tx, &held.client_order_id, held.quantity)?;
                }
                new
            }
            None => false,
        };
        if let Some((state, detail)) = state_after(&update.event) {
            advance(&tx, &held, state, detail.as_deref())?;
        }
        tx.commit()?;
        Ok(new)
    }

    /// Brings an order in line with the broker's own report of it: its
    /// broker id and state, and any filled units the journal lacks, which
    /// are recorded as one execution at the price that makes the order's
    /// average the broker's, each leg likewise at the price that makes its
    /// average the broker's for it. If the journal holds more than the broker
    /// reports, units an earlier reread recorded give way. Returns whether
    /// anything changed; a second reconcile with the same report changes
    /// nothing.
    pub fn reconcile(
        &mut self,
        report: &OrderReport,
        now: Timestamp,
    ) -> Result<bool, JournalError> {
        let filled = whole_units(report.filled)?;
        let tx = self.conn.transaction()?;
        let Some(held) = known(&tx, &report.broker_id, &report.client_order_id)? else {
            return Ok(false);
        };
        let mut changed = adopt(&tx, &held, &report.broker_id)?;
        let executions = executions_of(&tx, &held.client_order_id)?;
        let have: i64 = executions.iter().map(|e| e.units).sum();
        if filled > have {
            let lacking = filled - have;
            let price = match report.average_price {
                Some(average) => {
                    let paid: Decimal = executions
                        .iter()
                        .map(|e| e.price * Decimal::from(e.units))
                        .sum();
                    ((average * Decimal::from(filled) - paid) / Decimal::from(lacking)).normalize()
                }
                None => held.limit,
            };
            let legs = lacking_leg_prices(&tx, &held, &report.leg_prices, filled, lacking)?;
            let id = format!("{REREAD_PREFIX}{}:{filled}", report.broker_id);
            let at = nanos(report.filled_at.unwrap_or(now))?;
            changed |= record_execution(&tx, &held, &id, lacking, price, &legs, at, "reread")?;
        } else if filled < have {
            changed |= trim_rereads(&tx, &held.client_order_id, filled)?;
        }
        let (state, detail) = journal_state(&report.state);
        changed |= advance(&tx, &held, state, detail.as_deref())?;
        tx.commit()?;
        Ok(changed)
    }

    /// Marks a pending order as never sent: the broker holds no order under
    /// its id. Sending the same review again makes it pending once more.
    pub fn mark_unsent(&mut self, client_order_id: &str) -> Result<bool, JournalError> {
        Ok(self.conn.execute(
            "UPDATE journal_orders SET state = 'unsent'
             WHERE client_order_id = ?1 AND state = 'pending'",
            [client_order_id],
        )? > 0)
    }

    /// Orders that can still change: pending, working or partly filled.
    /// Oldest first.
    pub fn open_orders(&self) -> Result<Vec<JournalOrder>, JournalError> {
        self.orders_where(OPEN, "")
    }

    /// Orders to read again from the broker: the open ones, and any marked
    /// filled whose recorded executions fall short of its quantity (the
    /// final fill was seen and an earlier one missed).
    pub fn unsettled(&self) -> Result<Vec<JournalOrder>, JournalError> {
        self.orders_where(
            "o.state IN ('pending', 'working', 'partially_filled')
             OR (o.state = 'filled' AND o.quantity > (SELECT COALESCE(SUM(e.units), 0)
                 FROM journal_executions e WHERE e.client_order_id = o.client_order_id))",
            "",
        )
    }

    /// One order, by the id it was sent under.
    pub fn order(&self, client_order_id: &str) -> Result<Option<JournalOrder>, JournalError> {
        Ok(self
            .orders_where("o.client_order_id = ?1", client_order_id)?
            .pop())
    }

    /// The order the broker knows as `broker_id`, if the journal holds it.
    pub fn order_by_broker_id(
        &self,
        broker_id: &str,
    ) -> Result<Option<JournalOrder>, JournalError> {
        Ok(self.orders_where("o.broker_id = ?1", broker_id)?.pop())
    }

    /// How many fills are waiting for an order the journal does not know.
    pub fn parked(&self) -> Result<usize, JournalError> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM journal_parked", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// Orders matching `condition`, which may use `?1` for `key`.
    fn orders_where(&self, condition: &str, key: &str) -> Result<Vec<JournalOrder>, JournalError> {
        let rows: Vec<OrderRow> = self
            .conn
            .prepare(&format!(
                "SELECT o.client_order_id, o.broker_id, o.underlying, o.quantity, o.limit_price,
                    o.state, o.detail, o.replaces
                 FROM journal_orders o WHERE (?1 = ?1) AND ({condition})
                 ORDER BY o.submitted_at_ns, o.client_order_id"
            ))?
            .query_map([key], |r| {
                Ok(OrderRow {
                    client_order_id: r.get(0)?,
                    broker_id: r.get(1)?,
                    underlying: r.get(2)?,
                    quantity: r.get(3)?,
                    limit: r.get(4)?,
                    state: r.get(5)?,
                    detail: r.get(6)?,
                    replaces: r.get(7)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        rows.into_iter().map(|row| self.order_of(row)).collect()
    }

    fn order_of(&self, row: OrderRow) -> Result<JournalOrder, JournalError> {
        let legs: Vec<(String, String, String, u32)> = self
            .conn
            .prepare(
                "SELECT instrument, side, intent, ratio FROM journal_order_legs
                 WHERE client_order_id = ?1 ORDER BY leg",
            )?
            .query_map([&row.client_order_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<_, _>>()?;
        let legs = legs
            .into_iter()
            .map(|(instrument, side, intent, ratio)| {
                Ok(OrderLeg {
                    instrument: instrument_of(&instrument)?,
                    side: match side.as_str() {
                        "buy" => Side::Buy,
                        "sell" => Side::Sell,
                        other => return Err(corrupt("side", other)),
                    },
                    intent: match intent.as_str() {
                        "open" => Intent::Open,
                        "close" => Intent::Close,
                        other => return Err(corrupt("intent", other)),
                    },
                    ratio,
                })
            })
            .collect::<Result<Vec<_>, JournalError>>()?;
        let executions = executions_of(&self.conn, &row.client_order_id)?
            .into_iter()
            .map(|e| Execution {
                id: e.id,
                qty: Decimal::from(e.units),
                price: e.price,
                at: Timestamp::from_timestamp_nanos(e.at_ns),
                // An order's executions are kept at their net price; each
                // leg's is on its lot.
                legs: Vec::new(),
            })
            .collect();
        Ok(JournalOrder {
            underlying: Symbol::parse(&row.underlying)
                .map_err(|_| corrupt("underlying", &row.underlying))?,
            quantity: u32::try_from(row.quantity).map_err(|_| corrupt("quantity", row.quantity))?,
            limit: Decimal::from_str(&row.limit).map_err(|_| corrupt("limit", &row.limit))?,
            state: row.state.parse()?,
            client_order_id: row.client_order_id,
            broker_id: row.broker_id,
            detail: row.detail,
            replaces: row.replaces,
            legs,
            executions,
        })
    }

    /// Every strategy, oldest first.
    pub fn strategies(&self) -> Result<Vec<JournalStrategy>, JournalError> {
        type Row = (StrategyId, String, String, Option<f64>, Option<f64>);
        let rows: Vec<Row> = self
            .conn
            .prepare(
                "SELECT id, underlying, origin, profit_target, loss_limit
                 FROM journal_strategies ORDER BY id",
            )?
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<_, _>>()?;
        rows.into_iter()
            .map(|(id, underlying, origin, target, limit)| {
                let lots = self.lots_where(Some(id))?;
                Ok(JournalStrategy {
                    id,
                    underlying: Symbol::parse(&underlying)
                        .map_err(|_| corrupt("underlying", &underlying))?,
                    origin: origin.parse()?,
                    exits: ExitLevels { target, limit },
                    position: position(&lots)?,
                    lots,
                })
            })
            .collect()
    }

    /// Keeps `exits` with strategy `id`, in place of whatever it had.
    pub fn set_exits(&mut self, id: StrategyId, exits: ExitLevels) -> Result<(), JournalError> {
        exists(&self.conn, id)?;
        self.conn.execute(
            "UPDATE journal_strategies SET profit_target = ?1, loss_limit = ?2 WHERE id = ?3",
            params![exits.target, exits.limit, id],
        )?;
        Ok(())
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
                    "SELECT l.instrument, l.strategy_id, COALESCE(e.at_ns, a.applied_at_ns)
                     FROM journal_lots l
                        LEFT JOIN journal_executions e ON e.execution_id = l.execution_id
                        LEFT JOIN journal_activities a ON a.activity_id = l.activity_id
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
                 ORDER BY submitted_at_ns, broker_id, client_order_id LIMIT 1",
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
            "SELECT l.id, l.instrument, l.quantity, COALESCE(o.broker_id, ''),
                COALESCE(l.execution_id, ''), l.price, l.activity_id,
                COALESCE(e.at_ns, a.applied_at_ns)
             FROM journal_lots l
                LEFT JOIN journal_executions e ON e.execution_id = l.execution_id
                LEFT JOIN journal_orders o ON o.client_order_id = e.client_order_id
                LEFT JOIN journal_activities a ON a.activity_id = l.activity_id
             WHERE l.strategy_id IS ?1 ORDER BY l.id",
        )?;
        type Row = (
            LotId,
            String,
            i64,
            String,
            String,
            Option<String>,
            Option<String>,
            i64,
        );
        let rows: Vec<Row> = stmt
            .query_map([strategy], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        rows.into_iter()
            .map(
                |(id, instrument, quantity, broker_id, execution_id, price, activity, at_ns)| {
                    Ok(Lot {
                        id,
                        instrument: instrument_of(&instrument)?,
                        quantity,
                        price: price
                            .map(|p| Decimal::from_str(&p).map_err(|_| corrupt("price", &p)))
                            .transpose()?,
                        broker_id,
                        execution_id,
                        activity,
                        at_ns,
                    })
                },
            )
            .collect()
    }

    /// The id of every account activity applied so far.
    pub fn applied_activities(&self) -> Result<Vec<String>, JournalError> {
        Ok(self
            .conn
            .prepare("SELECT activity_id FROM journal_activities ORDER BY activity_id")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// Records `activity` as applied at `at_ns`, with the lots it makes.
    /// Returns whether it was new: one already applied changes nothing.
    pub fn apply_activity(
        &mut self,
        activity: &Activity,
        lots: &[ActivityLot],
        at_ns: i64,
    ) -> Result<bool, JournalError> {
        let tx = self.conn.transaction()?;
        let kind = match activity.kind {
            ActivityKind::Assignment => "assignment",
            ActivityKind::Exercise => "exercise",
            ActivityKind::Expiry => "expiry",
            ActivityKind::ShareTrade => "share_trade",
        };
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO journal_activities
                (activity_id, kind, day, symbol, quantity, applied_at_ns)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                activity.id,
                kind,
                activity.date.to_string(),
                activity.symbol,
                activity.qty.to_string(),
                at_ns
            ],
        )?;
        if inserted == 0 {
            return Ok(false);
        }
        for (leg, lot) in lots.iter().enumerate() {
            if let Some(strategy) = lot.strategy {
                exists(&tx, strategy)?;
            }
            tx.execute(
                "INSERT INTO journal_lots
                    (activity_id, leg, instrument, quantity, strategy_id, price)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    activity.id,
                    leg as i64,
                    instrument_text(&lot.instrument),
                    lot.quantity,
                    lot.strategy,
                    lot.price.normalize().to_string(),
                ],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// When the account's activities were last read, if they ever were.
    pub fn activities_polled(&self) -> Result<Option<i64>, JournalError> {
        Ok(self
            .conn
            .query_row(
                "SELECT at_ns FROM journal_activity_polls WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Notes that the account's activities were read at `at_ns`.
    pub fn note_activities_polled(&mut self, at_ns: i64) -> Result<(), JournalError> {
        self.conn.execute(
            "INSERT INTO journal_activity_polls (id, at_ns) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET at_ns = excluded.at_ns",
            [at_ns],
        )?;
        Ok(())
    }
}

/// How the id of an execution a reread recorded begins. The broker's own
/// execution ids are UUIDs, so the two never meet.
pub const REREAD_PREFIX: &str = "reread:";

/// The states an order can still leave.
const OPEN: &str = "o.state IN ('pending', 'working', 'partially_filled')";

/// A row of `journal_orders`, as stored.
struct OrderRow {
    client_order_id: String,
    broker_id: Option<String>,
    underlying: String,
    quantity: i64,
    limit: String,
    state: String,
    detail: Option<String>,
    replaces: Option<String>,
}

/// What the journal needs of an order to act on it.
struct Held {
    client_order_id: String,
    broker_id: Option<String>,
    strategy: Option<StrategyId>,
    quantity: i64,
    limit: Decimal,
    state: JournalState,
}

/// A [`Held`] as stored: the limit and the state are still text.
type HeldRow = (
    String,
    Option<String>,
    Option<StrategyId>,
    i64,
    String,
    String,
);

/// The order with this broker id or, failing that, this client order id.
/// An empty id matches nothing.
fn known(
    conn: &Connection,
    broker_id: &str,
    client_order_id: &str,
) -> Result<Option<Held>, JournalError> {
    let row: Option<HeldRow> = conn
        .query_row(
            "SELECT client_order_id, broker_id, strategy_id, quantity, limit_price, state
             FROM journal_orders
             WHERE (?1 <> '' AND broker_id = ?1) OR (?2 <> '' AND client_order_id = ?2)
             ORDER BY (broker_id IS ?1) DESC LIMIT 1",
            params![broker_id, client_order_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?;
    row.map(
        |(client_order_id, broker_id, strategy, quantity, limit, state)| {
            Ok(Held {
                client_order_id,
                broker_id,
                strategy,
                quantity,
                limit: Decimal::from_str(&limit).map_err(|_| corrupt("limit", &limit))?,
                state: state.parse()?,
            })
        },
    )
    .transpose()
}

/// Gives `held` the broker's id if it has none. Returns whether it did.
fn adopt(conn: &Connection, held: &Held, broker_id: &str) -> Result<bool, JournalError> {
    if held.broker_id.is_some() || broker_id.is_empty() {
        return Ok(false);
    }
    conn.execute(
        "UPDATE journal_orders SET broker_id = ?1 WHERE client_order_id = ?2",
        params![broker_id, held.client_order_id],
    )?;
    Ok(true)
}

/// Moves `held` to `state` if that is forward. Returns whether it moved.
fn advance(
    conn: &Connection,
    held: &Held,
    state: JournalState,
    detail: Option<&str>,
) -> Result<bool, JournalError> {
    if state.rank() <= held.state.rank() {
        return Ok(false);
    }
    conn.execute(
        "UPDATE journal_orders SET state = ?1, detail = ?2 WHERE client_order_id = ?3",
        params![state.as_str(), detail, held.client_order_id],
    )?;
    Ok(true)
}

/// The state an update leaves an order in, if it says.
fn state_after(event: &TradeEvent) -> Option<(JournalState, Option<String>)> {
    Some(match event {
        TradeEvent::Working => (JournalState::Working, None),
        TradeEvent::PartialFill { .. } => (JournalState::PartiallyFilled, None),
        TradeEvent::Fill { .. } => (JournalState::Filled, None),
        TradeEvent::Canceled => (JournalState::Canceled, None),
        TradeEvent::Expired => (JournalState::Expired, None),
        TradeEvent::Rejected { reason } => (JournalState::Rejected, Some(reason.clone())),
        TradeEvent::Replaced { by } => (JournalState::Replaced, Some(by.clone())),
        TradeEvent::Other { .. } => return None,
    })
}

fn journal_state(state: &OrderState) -> (JournalState, Option<String>) {
    match state {
        OrderState::Working => (JournalState::Working, None),
        OrderState::PartiallyFilled => (JournalState::PartiallyFilled, None),
        OrderState::Filled => (JournalState::Filled, None),
        OrderState::Canceled => (JournalState::Canceled, None),
        OrderState::Expired => (JournalState::Expired, None),
        OrderState::Rejected { reason } => (JournalState::Rejected, Some(reason.clone())),
        OrderState::Replaced { by } => (JournalState::Replaced, Some(by.clone())),
    }
}

fn whole_units(units: Decimal) -> Result<i64, JournalError> {
    if units.fract() != Decimal::ZERO {
        return Err(JournalError::PartUnit { units });
    }
    i64::try_from(units).map_err(|_| JournalError::PartUnit { units })
}

/// An order to write.
struct NewOrder<'a> {
    order: &'a ReviewedOrder,
    client_order_id: &'a str,
    broker_id: Option<&'a str>,
    replaces: Option<&'a str>,
    state: JournalState,
}

/// Writes `new` and its legs. Returns the strategy its fills will join.
fn insert_order(
    tx: &Transaction<'_>,
    new: &NewOrder<'_>,
    at: Timestamp,
    analysis: Option<&[u8]>,
    into: Option<StrategyId>,
) -> Result<Option<StrategyId>, JournalError> {
    let draft = new.order.order();
    let underlying = draft.underlying().to_string();
    let at_ns = nanos(at)?;
    if let Some(id) = into {
        exists(tx, id)?;
    }
    let replaced = match new.replaces {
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
            Some(new_strategy(tx, &underlying, at_ns, "order")?)
        }
        (None, None) => None,
    };
    tx.execute(
        "INSERT INTO journal_orders (client_order_id, broker_id, underlying, quantity,
            limit_price, submitted_at_ns, replaces, strategy_id, analysis, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            new.client_order_id,
            new.broker_id,
            underlying,
            draft.quantity(),
            new.order.limit().to_string(),
            at_ns,
            new.replaces,
            strategy,
            analysis,
            new.state.as_str(),
        ],
    )?;
    for (i, leg) in draft.legs().iter().enumerate() {
        tx.execute(
            "INSERT INTO journal_order_legs
                (client_order_id, leg, instrument, side, intent, ratio)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                new.client_order_id,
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
    Ok(strategy)
}

/// One recorded execution.
struct Recorded {
    id: String,
    units: i64,
    price: Decimal,
    at_ns: i64,
    reread: bool,
}

/// An order's executions, oldest first.
fn executions_of(conn: &Connection, client_order_id: &str) -> Result<Vec<Recorded>, JournalError> {
    let rows: Vec<(String, i64, String, i64, String)> = conn
        .prepare(
            "SELECT execution_id, units, price, at_ns, source FROM journal_executions
             WHERE client_order_id = ?1 ORDER BY at_ns, execution_id",
        )?
        .query_map([client_order_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<Result<_, _>>()?;
    rows.into_iter()
        .map(|(id, units, price, at_ns, source)| {
            Ok(Recorded {
                id,
                units,
                price: Decimal::from_str(&price).map_err(|_| corrupt("price", &price))?,
                at_ns,
                reread: source == "reread",
            })
        })
        .collect()
}

/// What each leg of the `lacking` units a reread found must have traded
/// at, for the leg's average over all `filled` units to be the broker's
/// `averages`. A leg the broker gives no average for, or whose earlier
/// lots have no price, is left out: its price is not known.
fn lacking_leg_prices(
    conn: &Connection,
    held: &Held,
    averages: &[LegPrice],
    filled: i64,
    lacking: i64,
) -> Result<Vec<LegPrice>, JournalError> {
    let legs: Vec<(i64, String)> = conn
        .prepare(
            "SELECT leg, instrument FROM journal_order_legs
             WHERE client_order_id = ?1 ORDER BY leg",
        )?
        .query_map([&held.client_order_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (leg, instrument) in legs {
        let symbol = broker_symbol(&instrument_of(&instrument)?);
        let Some(average) = averages.iter().find(|a| a.symbol == symbol) else {
            continue;
        };
        let had: Vec<(Option<String>, i64)> = conn
            .prepare(
                "SELECT l.price, e.units FROM journal_lots l
                    JOIN journal_executions e USING (execution_id)
                 WHERE e.client_order_id = ?1 AND l.leg = ?2",
            )?
            .query_map(params![held.client_order_id, leg], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<_, _>>()?;
        let mut paid = Decimal::ZERO;
        let mut known = true;
        for (price, units) in had {
            match price {
                Some(p) => {
                    let p = Decimal::from_str(&p).map_err(|_| corrupt("price", &p))?;
                    paid += p * Decimal::from(units);
                }
                None => known = false,
            }
        }
        if known {
            let price = ((average.price * Decimal::from(filled) - paid) / Decimal::from(lacking))
                .normalize();
            out.push(LegPrice { symbol, price });
        }
    }
    Ok(out)
}

/// Records one execution of `held` and its lots, one per order leg, each
/// at its own price from `leg_prices`. A single-leg order's net `price` is
/// its leg's. Returns whether it was new.
#[allow(clippy::too_many_arguments)]
fn record_execution(
    conn: &Connection,
    held: &Held,
    execution_id: &str,
    units: i64,
    price: Decimal,
    leg_prices: &[LegPrice],
    at_ns: i64,
    source: &str,
) -> Result<bool, JournalError> {
    let inserted = conn.execute(
        "INSERT OR IGNORE INTO journal_executions
            (execution_id, client_order_id, units, price, at_ns, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            execution_id,
            held.client_order_id,
            units,
            price.to_string(),
            at_ns,
            source
        ],
    )?;
    if inserted == 0 {
        return Ok(false);
    }
    let legs: Vec<(i64, String, String, i64)> = conn
        .prepare(
            "SELECT leg, instrument, side, ratio FROM journal_order_legs
             WHERE client_order_id = ?1 ORDER BY leg",
        )?
        .query_map([&held.client_order_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<Result<_, _>>()?;
    let single = legs.len() == 1;
    for (leg, instrument, side, ratio) in legs {
        let sign = match side.as_str() {
            "buy" => 1,
            "sell" => -1,
            other => return Err(corrupt("side", other)),
        };
        let symbol = broker_symbol(&instrument_of(&instrument)?);
        let own = leg_prices
            .iter()
            .find(|l| l.symbol == symbol)
            .map(|l| l.price)
            // One leg: the order's price per unit is `ratio` of it.
            .or_else(|| single.then(|| (price.abs() / Decimal::from(ratio)).normalize()));
        conn.execute(
            "INSERT INTO journal_lots
                (execution_id, leg, instrument, quantity, strategy_id, price)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                execution_id,
                leg,
                instrument,
                sign * ratio * units,
                held.strategy,
                own.map(|p| p.to_string()),
            ],
        )?;
    }
    Ok(true)
}

/// Brings an order's recorded units down to `cap` by taking them from the
/// executions a reread recorded, newest first; those the stream reported
/// are never touched. Returns whether anything was taken.
fn trim_rereads(conn: &Connection, client_order_id: &str, cap: i64) -> Result<bool, JournalError> {
    let executions = executions_of(conn, client_order_id)?;
    let mut excess = executions.iter().map(|e| e.units).sum::<i64>() - cap;
    let mut trimmed = false;
    for execution in executions.iter().rev().filter(|e| e.reread) {
        if excess <= 0 {
            break;
        }
        let keep = (execution.units - excess).max(0);
        excess -= execution.units - keep;
        trimmed = true;
        if keep == 0 {
            conn.execute(
                "DELETE FROM journal_lots WHERE execution_id = ?1",
                [&execution.id],
            )?;
            conn.execute(
                "DELETE FROM journal_executions WHERE execution_id = ?1",
                [&execution.id],
            )?;
        } else {
            // A lot is its leg's ratio times the units, signed.
            conn.execute(
                "UPDATE journal_lots SET quantity = quantity / ?1 * ?2 WHERE execution_id = ?3",
                params![execution.units, keep, execution.id],
            )?;
            conn.execute(
                "UPDATE journal_executions SET units = ?1 WHERE execution_id = ?2",
                params![keep, execution.id],
            )?;
        }
    }
    Ok(trimmed)
}

/// Applies the fills parked for an order now known. Returns how many.
fn unpark(conn: &Connection, client_order_id: &str) -> Result<usize, JournalError> {
    let Some(held) = known(conn, "", client_order_id)? else {
        return Ok(0);
    };
    let broker_id = held.broker_id.clone().unwrap_or_default();
    let parked: Vec<(String, i64, String, i64, Option<String>)> = conn
        .prepare(
            "SELECT execution_id, units, price, at_ns, leg_prices FROM journal_parked
             WHERE (?1 <> '' AND broker_id = ?1) OR client_order_id = ?2
             ORDER BY at_ns, execution_id",
        )?
        .query_map(params![broker_id, held.client_order_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<Result<_, _>>()?;
    for (id, units, price, at_ns, legs) in &parked {
        let price = Decimal::from_str(price).map_err(|_| corrupt("price", price))?;
        let legs = leg_prices_of(legs.as_deref())?;
        record_execution(conn, &held, id, *units, price, &legs, *at_ns, "stream")?;
        conn.execute("DELETE FROM journal_parked WHERE execution_id = ?1", [id])?;
    }
    if !parked.is_empty() {
        trim_rereads(conn, &held.client_order_id, held.quantity)?;
        let filled: i64 = executions_of(conn, &held.client_order_id)?
            .iter()
            .map(|e| e.units)
            .sum();
        let state = if filled >= held.quantity {
            JournalState::Filled
        } else {
            JournalState::PartiallyFilled
        };
        advance(conn, &held, state, None)?;
    }
    Ok(parked.len())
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
