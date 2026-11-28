//! The `analyze_strategy` use case: fetch, analyse, publish the latest.
//!
//! Requests are numbered as they arrive. When a slower, older request
//! finishes after a newer one has started, its result is dropped as
//! [`AppError::Superseded`] instead of overwriting the newer one on screen.

use std::sync::Mutex;

use crate::AppError;
use crate::analysis::{Analysis, AnalysisRequest, analyze};
use crate::ports::{AnalysisSink, ChainSource, Clock};

/// Runs analyses against the ports and publishes only the latest.
pub struct Analyzer<C, K, S> {
    chains: C,
    clock: K,
    sink: S,
    /// The generation of the most recent request.
    latest: Mutex<u64>,
}

impl<C: ChainSource, K: Clock, S: AnalysisSink> Analyzer<C, K, S> {
    pub fn new(chains: C, clock: K, sink: S) -> Self {
        Self {
            chains,
            clock,
            sink,
            latest: Mutex::new(0),
        }
    }

    pub fn chains(&self) -> &C {
        &self.chains
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    pub fn clock(&self) -> &K {
        &self.clock
    }

    /// Analyses `request` on a fresh chain and publishes the result, unless a
    /// newer request arrived meanwhile.
    pub async fn analyze_strategy(&self, request: &AnalysisRequest) -> Result<Analysis, AppError> {
        let generation = {
            let mut latest = self.lock();
            *latest += 1;
            *latest
        };

        let strategy = &request.strategy;
        let chain = self
            .chains
            .chain(strategy.underlying(), &strategy.expiries())
            .await
            .map_err(|e| AppError::Data(e.message))?;
        if *self.lock() != generation {
            return Err(AppError::Superseded);
        }

        let analysis = analyze(request, &chain, self.clock.now())?;

        // Checking and publishing under one lock: no newer request can start
        // between the check and the publish.
        let latest = self.lock();
        if *latest != generation {
            return Err(AppError::Superseded);
        }
        self.sink.publish(&analysis);
        drop(latest);
        Ok(analysis)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, u64> {
        // The guarded value is a plain counter, valid even if a holder panicked.
        self.latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
