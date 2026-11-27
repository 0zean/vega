//! Contracts, legs, strategies, quotes and money. No I/O.
//!
//! Every type here is built through a constructor that checks its invariant,
//! so a value that exists is a value that is valid. Deserialisation goes
//! through the same constructors.
//!
//! See `docs/DESIGN.md` section 4 for what this crate may depend on.

mod error;
mod money;
mod occ;
mod quantity;
mod stat;
mod strategy;
mod symbol;
mod terms;

pub use chrono::NaiveDate;
pub use rust_decimal::Decimal;

pub use error::DomainError;
pub use money::{Money, Multiplier, Price};
pub use occ::{OccError, OccSymbol};
pub use quantity::Quantity;
pub use stat::{Reason, Stat};
pub use strategy::{Contract, Deliverable, Instrument, Leg, Strategy, StrategyError};
pub use symbol::Symbol;
pub use terms::{ExerciseStyle, Expiry, Right, Strike};
