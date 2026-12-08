//! Use cases and port traits.
//!
//! See `docs/DESIGN.md` section 4 for what this crate may depend on.

pub mod analysis;
pub mod chain;
pub mod history;
pub mod market;
pub mod ports;
pub mod prompts;
pub mod rates;
pub mod reconcile;
pub mod secrets;
pub mod service;
pub mod statistics;
pub mod tickets;

/// Why a use case did not produce a result.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    /// A port failed; the message is the adapter's own.
    #[error("data: {0}")]
    Data(String),
    /// The request cannot be analysed as asked.
    #[error("cannot analyse: {0}")]
    Invalid(String),
    /// Not a failure: a newer request replaced this one before it finished.
    #[error("superseded by a newer request")]
    Superseded,
}
