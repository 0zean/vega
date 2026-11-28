//! What the app layer needs from the outside world, as small traits.
//!
//! Adapters implement these against real services; tests implement them
//! with in-memory fakes (docs/DESIGN.md section 4). Async methods return
//! `Send` futures so a use case can run on any executor thread.

use std::future::Future;
use std::sync::Arc;

use vega_domain::{ChainSnapshot, Expiry, Money, Stat, Symbol, Timestamp};

use crate::analysis::Analysis;
use crate::chain::ChainListing;

/// A failure reported by an adapter, in its own words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct PortError {
    pub message: String,
}

impl PortError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Option chains for an underlying.
pub trait ChainSource {
    /// The chain for `underlying`, covering at least `expiries`.
    fn chain(
        &self,
        underlying: &Symbol,
        expiries: &[Expiry],
    ) -> impl Future<Output = Result<ChainSnapshot, PortError>> + Send;
}

/// Everything a broker lists for an underlying, with quotes and spot: the
/// raw material of a live chain (`chain::LiveChains::load`).
pub trait LiveChainSource {
    fn listing(
        &self,
        underlying: &Symbol,
    ) -> impl Future<Output = Result<ChainListing, PortError>> + Send;
}

/// The only way the current time enters the app.
pub trait Clock {
    fn now(&self) -> Timestamp;
}

/// Where finished analyses go: the screen, in the desktop shell.
pub trait AnalysisSink {
    fn publish(&self, analysis: &Analysis);
}

/// Where live market snapshots go: the screen and the analyses behind it.
pub trait SnapshotSink {
    fn publish(&self, snapshot: Arc<ChainSnapshot>);
}

/// Somewhere to keep secrets: the operating system's keychain in the app.
///
/// Values are returned as given and must never be logged. Deleting a key
/// that is not there succeeds.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, PortError>;
    fn set(&self, key: &str, value: &str) -> Result<(), PortError>;
    fn delete(&self, key: &str) -> Result<(), PortError>;
}

/// The account's figures, as the top bar shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balances {
    /// Net liquidation value: what the account is worth now.
    pub net_liquidation: Money,
    /// Net liquidation now less at the previous close.
    pub day_pnl: Money,
    pub cash: Money,
    pub buying_power: Money,
    /// Unavailable when the broker does not report it, as for an account
    /// not approved for options.
    pub options_buying_power: Stat<Money>,
}

/// The reason code when the broker leaves a figure out.
pub const NOT_REPORTED: &str = "not_reported";

/// The brokerage account's balances.
pub trait AccountSource {
    fn balances(&self) -> impl Future<Output = Result<Balances, PortError>> + Send;
}
