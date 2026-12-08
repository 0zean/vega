//! The `load_chain` use case: a live chain for one underlying, built from
//! what a broker lists and kept current by later refreshes.
//!
//! A broker's listing can hold adjusted series (after a reverse split UVXY
//! also lists `UVXY1` contracts) that share expiry, strike and right with a
//! standard one. A [`ChainSnapshot`] holds one contract per terms, so it
//! holds the standard series only. Adjusted ones are returned beside it,
//! flagged by their deliverable, and only when asked for: they price
//! differently and Alpaca accepts only closing orders on them
//! (docs/DESIGN.md sections 5 and 9).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use vega_domain::{
    ChainEntry, ChainSnapshot, Contract, OccSymbol, Price, Quote, Symbol, Timestamp,
};

use crate::AppError;
use crate::ports::LiveChainSource;

/// One listed contract with its quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedEntry {
    pub symbol: OccSymbol,
    pub contract: Contract,
    pub quote: Quote,
}

/// Everything a broker lists for an underlying, in any order, standard and
/// adjusted series mixed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainListing {
    pub underlying: Symbol,
    /// The latest moment any quote describes.
    pub as_of: Timestamp,
    pub spot: Price,
    pub entries: Vec<ListedEntry>,
}

/// Which series to return.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Series {
    /// Standard contracts only: 100 shares of the underlying.
    #[default]
    Standard,
    /// Standard contracts, and the non-standard ones beside them.
    All,
}

/// A live chain as the screen receives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveChain {
    /// Standard contracts: expiries ascending, strikes ascending within each.
    pub snapshot: Arc<ChainSnapshot>,
    /// Non-standard contracts, each carrying its deliverable as the flag,
    /// ordered by expiry, strike, right, then symbol. Empty unless
    /// [`Series::All`] was asked for.
    pub nonstandard: Vec<ListedEntry>,
}

/// Splits a listing into the standard chain and the non-standard rest.
pub fn build_chain(listing: ChainListing, series: Series) -> Result<LiveChain, AppError> {
    let (standard, mut nonstandard): (Vec<_>, Vec<_>) = listing
        .entries
        .into_iter()
        .partition(|e| e.contract.is_standard());
    let snapshot = ChainSnapshot::new(
        listing.underlying,
        listing.as_of,
        listing.spot,
        standard.into_iter().map(|e| ChainEntry {
            contract: e.contract,
            quote: e.quote,
        }),
    )
    .map_err(|e| AppError::Data(e.to_string()))?;

    match series {
        Series::Standard => nonstandard.clear(),
        Series::All => nonstandard.sort_by(|a, b| {
            let key = |e: &ListedEntry| (e.contract.expiry, e.contract.strike, e.contract.right);
            key(a)
                .cmp(&key(b))
                .then_with(|| a.symbol.to_string().cmp(&b.symbol.to_string()))
        }),
    }
    Ok(LiveChain {
        snapshot: Arc::new(snapshot),
        nonstandard,
    })
}

/// Merges a refreshed chain into the one held.
///
/// The result lists exactly the contracts of `fresh`, so a contract that
/// has disappeared is gone and a new one appears in its place in the order.
/// A contract in both keeps whichever quote is later, as streamed updates
/// do (`market::MarketState::apply`): a poll can be older than a quote
/// already received. Rows stay in chain order, so the screen never sees
/// them move. Spot is the refresh's.
pub fn merge(held: &ChainSnapshot, fresh: &ChainSnapshot) -> ChainSnapshot {
    let mut as_of = fresh.as_of();
    let mut entries = Vec::with_capacity(fresh.len());
    for slice in fresh.slices() {
        for side in [slice.calls(), slice.puts()] {
            for row in side.rows() {
                let c = row.contract;
                let quote = match held.get(c.expiry, c.strike, c.right) {
                    Some(old) if old.contract == c && old.quote.at() > row.quote.at() => old.quote,
                    _ => row.quote,
                };
                as_of = as_of.max(quote.at());
                entries.push(ChainEntry {
                    contract: c.clone(),
                    quote,
                });
            }
        }
    }
    ChainSnapshot::new(fresh.underlying().clone(), as_of, fresh.spot(), entries)
        .expect("the entries are a valid snapshot's, with some quotes swapped")
}

/// The live chains loaded so far, one per underlying.
#[derive(Debug, Default)]
pub struct LiveChains {
    held: Mutex<HashMap<Symbol, Arc<ChainSnapshot>>>,
    /// When each was last fetched, on the caller's clock.
    fetched: Mutex<HashMap<Symbol, Timestamp>>,
}

impl LiveChains {
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads `underlying`'s chain from `source`. The first load is held as
    /// is; every later one is a refresh, merged into what is held.
    pub async fn load<S: LiveChainSource>(
        &self,
        source: &S,
        underlying: &Symbol,
        series: Series,
    ) -> Result<LiveChain, AppError> {
        let listing = source
            .listing(underlying)
            .await
            .map_err(|e| AppError::Data(e.message))?;
        if listing.underlying != *underlying {
            return Err(AppError::Data(format!(
                "asked for {underlying}, the broker listed {}",
                listing.underlying
            )));
        }
        let mut chain = build_chain(listing, series)?;

        // Locked only after the fetch: nothing waits on the network here.
        let mut held = self.lock();
        let snapshot = match held.get(underlying) {
            Some(old) => Arc::new(merge(old, &chain.snapshot)),
            None => chain.snapshot,
        };
        held.insert(underlying.clone(), Arc::clone(&snapshot));
        chain.snapshot = snapshot;
        Ok(chain)
    }

    /// [`LiveChains::load`], remembering that the chain was fetched at
    /// `now`. A chain's own `as_of` is the latest moment a quote describes,
    /// which after the close can be hours ago however recently it was
    /// fetched; an order ticket needs to know how old its prices are on the
    /// clock, and this is what it measures from ([`crate::tickets::freshness`]).
    pub async fn load_at<S: LiveChainSource>(
        &self,
        source: &S,
        underlying: &Symbol,
        series: Series,
        now: Timestamp,
    ) -> Result<LiveChain, AppError> {
        let chain = self.load(source, underlying, series).await?;
        self.fetched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(underlying.clone(), now);
        Ok(chain)
    }

    /// When `underlying`'s chain was last fetched with
    /// [`LiveChains::load_at`].
    pub fn fetched(&self, underlying: &Symbol) -> Option<Timestamp> {
        self.fetched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(underlying)
            .copied()
    }

    /// Takes a snapshot of streamed quotes into the chain held for its
    /// underlying, and returns the chain then held; `None` when none is.
    ///
    /// The chain held keeps its contracts and its spot, which are a load's
    /// to say, and each contract takes the streamed quote where that is
    /// the later one. So a load that finished while the stream's snapshot
    /// was being put together is not undone by it, and a load after it
    /// does not put back the quotes it replaced ([`merge`]).
    pub fn streamed(&self, snapshot: &ChainSnapshot) -> Option<Arc<ChainSnapshot>> {
        let mut held = self.lock();
        let current = held.get(snapshot.underlying())?;
        let merged = Arc::new(merge(snapshot, current));
        held.insert(snapshot.underlying().clone(), Arc::clone(&merged));
        Some(merged)
    }

    /// The chain last loaded for `underlying`.
    pub fn latest(&self, underlying: &Symbol) -> Option<Arc<ChainSnapshot>> {
        self.lock().get(underlying).cloned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Symbol, Arc<ChainSnapshot>>> {
        // Each value is replaced whole, so the map is valid even if a
        // holder panicked.
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
