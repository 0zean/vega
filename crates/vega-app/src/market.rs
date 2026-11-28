//! The live market: a chain kept current by streamed quotes, handed to the
//! rest of the app as immutable snapshots at a bounded rate.
//!
//! [`MarketState`] is plain state: it applies updates and, when something
//! changed, builds a new [`ChainSnapshot`]. [`coalesce`] is the one task
//! that owns it, so the screen sees at most one snapshot per window however
//! fast quotes arrive (docs/DESIGN.md section 4, "Data flow").

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;
use vega_domain::{
    ChainEntry, ChainSnapshot, Expiry, QuoteUpdate, Right, Strike, Symbol, Timestamp,
};

use crate::ports::SnapshotSink;

/// The window [`coalesce`] uses in the app: about ten snapshots a second.
pub const SNAPSHOT_WINDOW: Duration = Duration::from_millis(100);

/// What happened to one update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    /// The contract's quote was replaced.
    Updated,
    /// The contract is not in the chain; the update was dropped.
    OutsideChain,
    /// The update is older than the quote already held; it was ignored.
    Older,
}

/// Counts of updates by outcome, since the state was created.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MarketStats {
    pub updated: u64,
    pub outside_chain: u64,
    pub older: u64,
}

/// How a streamed symbol finds its row: the OCC root, then the terms.
type Key = (Symbol, Expiry, Strike, Right);

/// A chain plus every quote applied to it since.
#[derive(Debug, Clone)]
pub struct MarketState {
    underlying: Symbol,
    spot: vega_domain::Price,
    /// The latest moment any quote describes.
    as_of: Timestamp,
    entries: Vec<ChainEntry>,
    index: HashMap<Key, usize>,
    changed: bool,
    stats: MarketStats,
}

impl MarketState {
    /// Starts from `chain`. Only standard contracts can be updated: their
    /// OCC root is the underlying's symbol. An adjusted series trades under
    /// a different root (`UVXY1`) that the chain does not record, so updates
    /// for it count as outside the chain.
    pub fn new(chain: &ChainSnapshot) -> Self {
        let mut entries = Vec::with_capacity(chain.len());
        for slice in chain.slices() {
            for side in [slice.calls(), slice.puts()] {
                entries.extend(side.rows().map(|row| ChainEntry {
                    contract: row.contract.clone(),
                    quote: row.quote,
                }));
            }
        }
        let index = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.contract.is_standard())
            .map(|(i, e)| {
                let c = &e.contract;
                ((c.underlying.clone(), c.expiry, c.strike, c.right), i)
            })
            .collect();
        Self {
            underlying: chain.underlying().clone(),
            spot: chain.spot(),
            as_of: chain.as_of(),
            entries,
            index,
            changed: false,
            stats: MarketStats::default(),
        }
    }

    /// Applies one update. A quote stamped earlier than the one held is
    /// ignored; one stamped at the same instant replaces it, so of two
    /// updates for the same moment the later to arrive wins.
    pub fn apply(&mut self, update: &QuoteUpdate) -> Applied {
        let s = &update.symbol;
        let key = (s.root().clone(), s.expiry(), s.strike(), s.right());
        let Some(&i) = self.index.get(&key) else {
            self.stats.outside_chain += 1;
            return Applied::OutsideChain;
        };
        let held = &mut self.entries[i].quote;
        if update.quote.at() < held.at() {
            self.stats.older += 1;
            return Applied::Older;
        }
        *held = update.quote;
        self.as_of = self.as_of.max(update.quote.at());
        self.changed = true;
        self.stats.updated += 1;
        Applied::Updated
    }

    /// A snapshot of the market now, if anything changed since the last
    /// one. Its `as_of` is the latest moment any quote in it describes.
    /// Spot is the chain's until the underlying is streamed too.
    pub fn snapshot(&mut self) -> Option<Arc<ChainSnapshot>> {
        if !self.changed {
            return None;
        }
        self.changed = false;
        let snapshot = ChainSnapshot::new(
            self.underlying.clone(),
            self.as_of,
            self.spot,
            self.entries.iter().cloned(),
        )
        .expect("the entries came from a valid snapshot and only quotes changed");
        Some(Arc::new(snapshot))
    }

    pub fn stats(&self) -> MarketStats {
        self.stats
    }
}

/// Owns `state`: applies every update from `updates` and publishes at most
/// one snapshot per `window`.
///
/// The first update that changes something opens a window; when it closes,
/// one snapshot holding everything applied meanwhile is published. Updates
/// that change nothing (older, or outside the chain) open no window. When
/// the sender is dropped, any pending change is published and the state is
/// returned.
pub async fn coalesce<S: SnapshotSink>(
    mut state: MarketState,
    mut updates: mpsc::Receiver<QuoteUpdate>,
    window: Duration,
    sink: &S,
) -> MarketState {
    loop {
        let Some(update) = updates.recv().await else {
            return state;
        };
        if state.apply(&update) != Applied::Updated {
            continue;
        }

        let closes = Instant::now() + window;
        let open = loop {
            tokio::select! {
                biased;
                () = tokio::time::sleep_until(closes) => break true,
                next = updates.recv() => match next {
                    Some(update) => {
                        state.apply(&update);
                    }
                    None => break false,
                },
            }
        };
        if let Some(snapshot) = state.snapshot() {
            sink.publish(snapshot);
        }
        if !open {
            return state;
        }
    }
}
