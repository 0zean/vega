//! Risk-free rates read from outside the app (plan unit M8-07).
//!
//! A [`RateSource`] gives the latest Treasury yields, one per tenor, as they
//! are published: in percent, on a bond-equivalent basis. [`table`] turns
//! them into the continuously compounded rates the engine prices with.

use std::fmt;
use std::future::Future;

use vega_domain::NaiveDate;

use crate::ports::{PortError, SecretStore};

/// One Treasury constant-maturity yield as published.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreasuryYield {
    /// The tenor it is read at, in calendar days.
    pub tenor_days: u32,
    /// The day it was observed.
    pub date: NaiveDate,
    /// In percent, bond-equivalent: 4.25 is 4.25%.
    pub percent: f64,
}

/// Where Treasury yields come from.
pub trait RateSource {
    /// The latest yield at each tenor the source keeps. A tenor it cannot
    /// give is an error: a table with a hole in it is not a table.
    fn latest_yields(&self) -> impl Future<Output = Result<Vec<TreasuryYield>, PortError>> + Send;
}

/// The continuously compounded rate of a bond-equivalent yield in percent.
///
/// A bond-equivalent yield y compounds twice a year, so a dollar grows to
/// (1 + y/2)² in one: the continuous rate is 2·ln(1 + y/2).
pub fn continuous_rate(percent: f64) -> f64 {
    2.0 * (1.0 + percent / 200.0).ln()
}

/// A rate table read from a source.
#[derive(Debug, Clone, PartialEq)]
pub struct FetchedRates {
    /// The latest day any of its yields was observed.
    pub as_of: NaiveDate,
    /// (tenor in days, continuously compounded rate), ascending by tenor.
    pub rates: Vec<(u32, f64)>,
}

/// The table `yields` make, or why they make none.
pub fn table(yields: &[TreasuryYield]) -> Result<FetchedRates, String> {
    let as_of = yields
        .iter()
        .map(|y| y.date)
        .max()
        .ok_or("the source gave no yields")?;
    let mut rates: Vec<(u32, f64)> = Vec::with_capacity(yields.len());
    for y in yields {
        if !y.percent.is_finite() {
            return Err(format!(
                "the yield at {} days is not a number",
                y.tenor_days
            ));
        }
        if rates.iter().any(|&(days, _)| days == y.tenor_days) {
            return Err(format!(
                "the source gave {} days more than once",
                y.tenor_days
            ));
        }
        rates.push((y.tenor_days, continuous_rate(y.percent)));
    }
    rates.sort_by_key(|&(days, _)| days);
    Ok(FetchedRates { as_of, rates })
}

/// The key the rate source is asked with.
///
/// Like [`crate::secrets::Credentials`] it never prints and cannot be
/// serialised; the only way out is [`FredKey::expose`], read by the adapter
/// that builds the request.
#[derive(Clone, PartialEq, Eq)]
pub struct FredKey(String);

impl FredKey {
    /// Where the key lives in the secret store.
    pub const STORE_KEY: &'static str = "fred.api_key";

    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    /// The key, for the adapter's request. Never log it.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The key saved in `store`, if any.
    pub fn load(store: &impl SecretStore) -> Result<Option<Self>, PortError> {
        Ok(store.get(Self::STORE_KEY)?.map(Self))
    }

    /// Saves the key, replacing any already there.
    pub fn save(&self, store: &impl SecretStore) -> Result<(), PortError> {
        store.set(Self::STORE_KEY, &self.0)
    }
}

impl fmt::Debug for FredKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl fmt::Display for FredKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Plan unit M8-07, check 7: the key cannot be serialised. This doctest
/// must fail to compile:
///
/// ```compile_fail
/// fn serialisable<T: serde::Serialize>() {}
/// serialisable::<vega_app::rates::FredKey>();
/// ```
#[allow(dead_code)]
fn m8_07_the_key_cannot_be_serialised() {}
