//! An option chain at one moment: immutable, timestamped, sorted.

use crate::{Contract, Expiry, Price, Quote, Right, Strike, Symbol, Timestamp};

/// One contract and its quote, as fed into a snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainEntry {
    pub contract: Contract,
    pub quote: Quote,
}

/// A borrowed view of one row of the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChainRow<'a> {
    pub contract: &'a Contract,
    pub quote: Quote,
}

/// Why a set of entries is not a chain.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChainError {
    #[error("{right:?} {strike} expiring {expiry} appears more than once")]
    DuplicateContract {
        expiry: Expiry,
        strike: Strike,
        right: Right,
    },
    #[error("contract on {found} does not belong in a chain for {expected}")]
    WrongUnderlying { expected: Symbol, found: Symbol },
}

/// All calls, or all puts, of one expiry: parallel columns ordered by strike.
///
/// Quotes are held as columns rather than a list of records so that numerics
/// can walk bids and asks without touching contract metadata.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChainSide {
    contracts: Vec<Contract>,
    quotes: Vec<Quote>,
}

impl ChainSide {
    pub fn len(&self) -> usize {
        self.contracts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.contracts.is_empty()
    }

    /// Strikes in ascending order.
    pub fn strikes(&self) -> impl ExactSizeIterator<Item = Strike> + '_ {
        self.contracts.iter().map(|c| c.strike)
    }

    /// Quotes in strike order, aligned with [`ChainSide::strikes`].
    pub fn quotes(&self) -> &[Quote] {
        &self.quotes
    }

    /// Rows in strike order.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = ChainRow<'_>> + '_ {
        self.contracts
            .iter()
            .zip(&self.quotes)
            .map(|(contract, quote)| ChainRow {
                contract,
                quote: *quote,
            })
    }

    pub fn get(&self, strike: Strike) -> Option<ChainRow<'_>> {
        let index = self
            .contracts
            .binary_search_by(|c| c.strike.cmp(&strike))
            .ok()?;
        Some(ChainRow {
            contract: &self.contracts[index],
            quote: self.quotes[index],
        })
    }
}

/// Every contract of one expiry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpirySlice {
    expiry: Expiry,
    calls: ChainSide,
    puts: ChainSide,
}

impl ExpirySlice {
    pub fn expiry(&self) -> Expiry {
        self.expiry
    }

    pub fn calls(&self) -> &ChainSide {
        &self.calls
    }

    pub fn puts(&self) -> &ChainSide {
        &self.puts
    }

    pub fn side(&self, right: Right) -> &ChainSide {
        match right {
            Right::Call => &self.calls,
            Right::Put => &self.puts,
        }
    }
}

/// The chain for one underlying as of one instant.
///
/// There is no way to change a snapshot once built: a newer market is a new
/// snapshot. Analysis is a pure function of a snapshot, which is what makes
/// results reproducible and lets backtests reuse the live code path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainSnapshot {
    underlying: Symbol,
    as_of: Timestamp,
    spot: Price,
    slices: Vec<ExpirySlice>,
}

impl ChainSnapshot {
    /// Builds a snapshot from entries in any order. Expiries and strikes are
    /// stored ascending. Each (expiry, strike, right) may appear once.
    pub fn new(
        underlying: Symbol,
        as_of: Timestamp,
        spot: Price,
        entries: impl IntoIterator<Item = ChainEntry>,
    ) -> Result<Self, ChainError> {
        let mut entries: Vec<ChainEntry> = entries.into_iter().collect();
        if let Some(stray) = entries.iter().find(|e| e.contract.underlying != underlying) {
            return Err(ChainError::WrongUnderlying {
                expected: underlying,
                found: stray.contract.underlying.clone(),
            });
        }

        let key = |c: &Contract| (c.expiry, c.right, c.strike);
        entries.sort_by_key(|e| key(&e.contract));
        if let Some(pair) = entries
            .windows(2)
            .find(|pair| key(&pair[0].contract) == key(&pair[1].contract))
        {
            let c = &pair[0].contract;
            return Err(ChainError::DuplicateContract {
                expiry: c.expiry,
                strike: c.strike,
                right: c.right,
            });
        }

        let mut slices: Vec<ExpirySlice> = Vec::new();
        for entry in entries {
            let expiry = entry.contract.expiry;
            if slices.last().is_none_or(|s| s.expiry != expiry) {
                slices.push(ExpirySlice {
                    expiry,
                    calls: ChainSide::default(),
                    puts: ChainSide::default(),
                });
            }
            let slice = slices.last_mut().expect("a slice was just ensured");
            let side = match entry.contract.right {
                Right::Call => &mut slice.calls,
                Right::Put => &mut slice.puts,
            };
            side.contracts.push(entry.contract);
            side.quotes.push(entry.quote);
        }

        Ok(Self {
            underlying,
            as_of,
            spot,
            slices,
        })
    }

    pub fn underlying(&self) -> &Symbol {
        &self.underlying
    }

    /// The instant this snapshot describes.
    pub fn as_of(&self) -> Timestamp {
        self.as_of
    }

    /// Price of the underlying at `as_of`.
    pub fn spot(&self) -> Price {
        self.spot
    }

    /// Expiries in ascending order.
    pub fn expiries(&self) -> impl ExactSizeIterator<Item = Expiry> + '_ {
        self.slices.iter().map(|s| s.expiry)
    }

    /// Slices in ascending order of expiry.
    pub fn slices(&self) -> &[ExpirySlice] {
        &self.slices
    }

    pub fn slice(&self, expiry: Expiry) -> Option<&ExpirySlice> {
        let index = self
            .slices
            .binary_search_by(|s| s.expiry.cmp(&expiry))
            .ok()?;
        Some(&self.slices[index])
    }

    pub fn get(&self, expiry: Expiry, strike: Strike, right: Right) -> Option<ChainRow<'_>> {
        self.slice(expiry)?.side(right).get(strike)
    }

    /// Number of contracts.
    pub fn len(&self) -> usize {
        self.slices
            .iter()
            .map(|s| s.calls.len() + s.puts.len())
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
