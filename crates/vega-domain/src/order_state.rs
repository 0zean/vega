//! What happens to an order after it is sent: its state, and the tracker
//! that folds the broker's updates into it (docs/DESIGN.md section 8).
//!
//! Updates can arrive twice (a stream that reconnects and replays), out of
//! order (a late "new" after the first fill) or before the submission's own
//! reply. The tracker is built for that: every execution is applied once,
//! by its id; a state never moves back; and a final state is final. A fill
//! that arrives after the final state is still counted: the state stays,
//! and `filled()` is the sum of the distinct executions.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde::Serialize;

use crate::{SubmittedOrder, Timestamp};

/// Where an order stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum OrderState {
    /// Accepted and open, nothing filled yet.
    Working,
    /// Some units filled, the rest still open.
    PartiallyFilled,
    Filled,
    Canceled,
    /// Ended unfilled at the close of its time in force.
    Expired,
    Rejected {
        reason: String,
    },
    /// Replaced by the order with broker id `by`.
    Replaced {
        by: String,
    },
}

impl OrderState {
    /// No further update can change it.
    pub fn is_final(&self) -> bool {
        !matches!(self, Self::Working | Self::PartiallyFilled)
    }
}

/// What one leg traded at: the instrument as the broker names it (an OCC
/// option symbol, or the stock's) and its own price per share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LegPrice {
    pub symbol: String,
    pub price: Decimal,
}

/// One fill: `qty` units at `price` (the net per unit, as the order's limit).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Execution {
    /// The broker's id for this execution, unique per fill.
    pub id: String,
    pub qty: Decimal,
    pub price: Decimal,
    pub at: Timestamp,
    /// What each leg traded at, where the broker says; empty where it
    /// does not. The net price alone cannot be split between legs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legs: Vec<LegPrice>,
}

/// What the broker says happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub enum TradeEvent {
    /// Accepted or routed: open, nothing new filled.
    Working,
    PartialFill {
        execution: Execution,
    },
    Fill {
        execution: Execution,
    },
    Canceled,
    Expired,
    Rejected {
        reason: String,
    },
    Replaced {
        by: String,
    },
    /// Pending cancels and replaces, refused cancels, and the like: the
    /// order's state does not change.
    Other {
        name: String,
    },
}

/// One update to one order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrderUpdate {
    pub broker_id: String,
    pub client_order_id: String,
    pub event: TradeEvent,
}

/// An order as the tracker knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrackedOrder {
    pub client_order_id: String,
    pub state: OrderState,
    /// Each execution once, in the order applied.
    pub executions: Vec<Execution>,
    /// The order this one replaced, if any.
    pub replaces: Option<String>,
}

impl TrackedOrder {
    fn new(client_order_id: &str) -> Self {
        Self {
            client_order_id: client_order_id.to_string(),
            state: OrderState::Working,
            executions: Vec::new(),
            replaces: None,
        }
    }

    /// Units filled so far.
    pub fn filled(&self) -> Decimal {
        self.executions.iter().map(|e| e.qty).sum()
    }
}

/// Every order sent, by broker id, and what has happened to each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OrderTracker {
    orders: BTreeMap<String, TrackedOrder>,
}

impl OrderTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts tracking an order the broker accepted. A replacement marks
    /// the order it replaces as replaced.
    pub fn track(&mut self, order: &SubmittedOrder) {
        let tracked = self
            .orders
            .entry(order.broker_id.clone())
            .or_insert_with(|| TrackedOrder::new(&order.client_order_id));
        tracked.replaces.clone_from(&order.replaces);
        if let Some(old) = &order.replaces {
            self.mark(
                old,
                OrderState::Replaced {
                    by: order.broker_id.clone(),
                },
            );
        }
    }

    /// Takes up an order as it was last known, from the journal or the
    /// broker's own report: one sent in an earlier session, or one whose
    /// updates were missed. Executions not yet held are added, and the
    /// state moves to `order`'s unless the one held is already final.
    pub fn restore(&mut self, broker_id: &str, order: TrackedOrder) {
        let held = self
            .orders
            .entry(broker_id.to_string())
            .or_insert_with(|| TrackedOrder::new(&order.client_order_id));
        for execution in order.executions {
            if !held.executions.iter().any(|e| e.id == execution.id) {
                held.executions.push(execution);
            }
        }
        if held.replaces.is_none() {
            held.replaces = order.replaces;
        }
        if !held.state.is_final() {
            held.state = order.state;
        }
    }

    /// How many executions are held across every order. It only grows
    /// while orders are tracked, so a change in it means a fill.
    pub fn executions(&self) -> usize {
        self.orders.values().map(|o| o.executions.len()).sum()
    }

    pub fn get(&self, broker_id: &str) -> Option<&TrackedOrder> {
        self.orders.get(broker_id)
    }

    /// Folds `update` in. Returns whether anything changed: false for a
    /// repeated execution, a state that would move back, or anything but a
    /// new execution after a final state. An update for an order not yet tracked starts
    /// tracking it, since the stream can beat the submission's reply.
    pub fn apply(&mut self, update: &OrderUpdate) -> bool {
        let fresh = !self.orders.contains_key(&update.broker_id);
        let order = self
            .orders
            .entry(update.broker_id.clone())
            .or_insert_with(|| TrackedOrder::new(&update.client_order_id));
        if order.state.is_final() {
            // The state is settled, but a fill is a fact whenever it is
            // reported: one that arrives late still counts towards
            // `filled()`.
            let late = match &update.event {
                TradeEvent::PartialFill { execution } | TradeEvent::Fill { execution } => {
                    let repeated = order.executions.iter().any(|e| e.id == execution.id);
                    if !repeated {
                        order.executions.push(execution.clone());
                    }
                    !repeated
                }
                _ => false,
            };
            return fresh || late;
        }
        let changed = match &update.event {
            TradeEvent::Working | TradeEvent::Other { .. } => false,
            TradeEvent::PartialFill { execution } | TradeEvent::Fill { execution } => {
                let filled = matches!(update.event, TradeEvent::Fill { .. });
                let repeated = order.executions.iter().any(|e| e.id == execution.id);
                if !repeated {
                    order.executions.push(execution.clone());
                }
                let next = if filled {
                    OrderState::Filled
                } else {
                    OrderState::PartiallyFilled
                };
                let moved = order.state != next;
                order.state = next;
                !repeated || moved
            }
            TradeEvent::Canceled => set(order, OrderState::Canceled),
            TradeEvent::Expired => set(order, OrderState::Expired),
            TradeEvent::Rejected { reason } => set(
                order,
                OrderState::Rejected {
                    reason: reason.clone(),
                },
            ),
            TradeEvent::Replaced { by } => set(order, OrderState::Replaced { by: by.clone() }),
        };
        if let TradeEvent::Replaced { by } = &update.event {
            let old = update.broker_id.clone();
            if let Some(new) = self.orders.get_mut(by) {
                new.replaces.get_or_insert(old);
            }
        }
        fresh || changed
    }

    fn mark(&mut self, broker_id: &str, state: OrderState) {
        if let Some(order) = self.orders.get_mut(broker_id)
            && !order.state.is_final()
        {
            order.state = state;
        }
    }
}

fn set(order: &mut TrackedOrder, state: OrderState) -> bool {
    order.state = state;
    true
}
