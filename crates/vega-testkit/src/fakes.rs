//! In-memory implementations of the app's ports.

use std::collections::VecDeque;
use std::sync::Mutex;

use tokio::sync::oneshot;
use vega_app::analysis::Analysis;
use vega_app::ports::{AnalysisSink, ChainSource, Clock, PortError};
use vega_domain::{ChainSnapshot, Expiry, Symbol, Timestamp};

/// A clock that always reads the same instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedClock(pub Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// Serves one fixed chain, or fails every call with one message.
///
/// [`FakeChainSource::hold_next`] parks the next call at a barrier the test
/// controls, which is how request races are made deterministic.
#[derive(Debug)]
pub struct FakeChainSource {
    response: Result<ChainSnapshot, PortError>,
    holds: Mutex<VecDeque<Barrier>>,
}

#[derive(Debug)]
struct Barrier {
    reached: oneshot::Sender<()>,
    release: oneshot::Receiver<()>,
}

/// The test's side of a barrier set with [`FakeChainSource::hold_next`].
#[derive(Debug)]
pub struct Hold {
    reached: oneshot::Receiver<()>,
    release: oneshot::Sender<()>,
}

impl Hold {
    /// Resolves once the held call is waiting at the barrier.
    pub async fn reached(&mut self) {
        (&mut self.reached)
            .await
            .expect("the held call was dropped before reaching the barrier");
    }

    /// Lets the held call return.
    pub fn release(self) {
        // An error means the call was dropped, which leaves nothing to release.
        let _ = self.release.send(());
    }
}

impl FakeChainSource {
    pub fn new(chain: ChainSnapshot) -> Self {
        Self {
            response: Ok(chain),
            holds: Mutex::new(VecDeque::new()),
        }
    }

    /// Every call fails with `message`.
    pub fn failing(message: &str) -> Self {
        Self {
            response: Err(PortError::new(message)),
            holds: Mutex::new(VecDeque::new()),
        }
    }

    /// The next call not already held waits until the returned hold is released.
    pub fn hold_next(&self) -> Hold {
        let (reached_tx, reached_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        self.holds
            .lock()
            .expect("the hold queue is never poisoned")
            .push_back(Barrier {
                reached: reached_tx,
                release: release_rx,
            });
        Hold {
            reached: reached_rx,
            release: release_tx,
        }
    }
}

impl ChainSource for FakeChainSource {
    async fn chain(
        &self,
        underlying: &Symbol,
        _expiries: &[Expiry],
    ) -> Result<ChainSnapshot, PortError> {
        let barrier = self
            .holds
            .lock()
            .expect("the hold queue is never poisoned")
            .pop_front();
        if let Some(barrier) = barrier {
            let _ = barrier.reached.send(());
            // A dropped hold releases the call too.
            let _ = barrier.release.await;
        }
        let chain = self.response.clone()?;
        if chain.underlying() != underlying {
            return Err(PortError::new(format!("no chain for {underlying}")));
        }
        Ok(chain)
    }
}

/// Keeps every published analysis, in order.
#[derive(Debug, Default)]
pub struct RecordingSink {
    published: Mutex<Vec<Analysis>>,
}

impl RecordingSink {
    pub fn published(&self) -> Vec<Analysis> {
        self.published
            .lock()
            .expect("the sink is never poisoned")
            .clone()
    }
}

impl AnalysisSink for RecordingSink {
    fn publish(&self, analysis: &Analysis) {
        self.published
            .lock()
            .expect("the sink is never poisoned")
            .push(analysis.clone());
    }
}
