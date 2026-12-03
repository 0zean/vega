//! Contracts, legs, strategies, quotes and money. No I/O.
//!
//! Every type here is built through a constructor that checks its invariant,
//! so a value that exists is a value that is valid. Deserialisation goes
//! through the same constructors.
//!
//! See `docs/DESIGN.md` section 4 for what this crate may depend on.

mod chain;
mod environment;
mod error;
mod history;
mod money;
mod occ;
mod order;
mod order_state;
mod quantity;
mod quote;
mod stat;
mod strategy;
mod symbol;
mod terms;

pub use chrono::{NaiveDate, TimeDelta};
pub use rust_decimal::Decimal;

pub use chain::{ChainEntry, ChainError, ChainRow, ChainSide, ChainSnapshot, ExpirySlice};
pub use environment::Environment;
pub use error::DomainError;
pub use history::{Bar, Split};
pub use money::{Money, Multiplier, Price};
pub use occ::{OccError, OccSymbol};
pub use order::{
    Intent, MAX_LEGS, OrderDraft, OrderError, OrderLeg, Permissions, ReviewId, ReviewedOrder,
    RiskSummary, SequencedPlan, Side, SubmittedOrder,
};
pub use order_state::{
    Execution, LegPrice, OrderState, OrderTracker, OrderUpdate, TrackedOrder, TradeEvent,
};
pub use quantity::Quantity;
pub use quote::{
    Quote, QuoteQuality, QuoteUpdate, Timestamp, in_regular_session, is_weekday, market_date,
    new_york_time,
};
pub use stat::{Reason, Stat};
pub use strategy::{Contract, Deliverable, Instrument, Leg, Strategy, StrategyError};
pub use symbol::Symbol;
pub use terms::{ExerciseStyle, Expiry, Right, Strike, days_to_close};
