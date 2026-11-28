//! What the app layer needs from the outside world, as small traits.
//!
//! Adapters implement these against real services; tests implement them
//! with in-memory fakes (docs/DESIGN.md section 4). Async methods return
//! `Send` futures so a use case can run on any executor thread.

use std::future::Future;
use std::sync::Arc;

use vega_domain::{ChainSnapshot, Expiry, Symbol, Timestamp};

use crate::analysis::Analysis;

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
