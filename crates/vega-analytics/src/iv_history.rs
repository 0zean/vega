//! IV history, IV rank and IV percentile (docs/DESIGN.md sections 7 and
//! 10).
//!
//! **The figure** is M1-09's 30-day constant-maturity ATM IV. Its history
//! comes from two sources: the snapshot archive from the day Vega is
//! installed, and before that, reconstruction from daily option bars
//! (Alpaca's begin in February 2024).
//!
//! **Rank** is (IV − low) / (high − low), with the low and high over the
//! lookback and today. **Percentile** is the share of the lookback's days
//! whose IV was strictly below today's; a tie counts as not below. The
//! lookback is the last [`LOOKBACK_DAYS`] trading days with an IV, or as
//! many as there are, and is reported. IVs are display figures, so rank is
//! worked in decimal on each IV's shortest printed form: 1.04 between 0.60
//! and 1.60 is a rank of exactly 0.44, which binary arithmetic misses by a
//! unit in the last place.
//!
//! **Reconstruction.** A daily bar's close is a trade, not a quote, and may
//! be stale or thin. A bar is used only with at least
//! [`BarRules::min_volume`] contracts traded and its last trade at or after
//! [`BarRules::last_trade_from`] New York time, so its close is near the
//! underlying's. The surviving bars become a chain snapshot as of the
//! close whose quotes are their closing trades (bid = ask = close), and
//! M1-09's ATM IV and constant-maturity interpolation read it exactly as
//! they read a live chain: reconstructed and archived history are one
//! method.

use std::str::FromStr;

use chrono::{NaiveTime, TimeZone};
use serde::Serialize;
use vega_domain::{
    ChainEntry, ChainError, ChainSnapshot, Contract, Decimal, NaiveDate, Price, Quote, Stat,
    Symbol, TimeDelta, Timestamp,
};

use crate::baseline::{Rates, baseline};

/// Trading days in the lookback: a year.
pub const LOOKBACK_DAYS: usize = 252;

/// Reason code: no IV today, or no day of history with one.
pub const NO_IV_HISTORY: &str = "no_iv_history";
/// Reason code: every IV in the window is the same, so rank is undefined.
pub const FLAT_IV_HISTORY: &str = "flat_iv_history";

/// Where today's IV stands against its history.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct IvStanding {
    pub current: f64,
    /// The lowest and highest IV over the lookback and today.
    pub low: f64,
    pub high: f64,
    /// In [0, 1].
    pub rank: f64,
    /// The share of lookback days with a lower IV, in [0, 1].
    pub percentile: f64,
    /// Days in the lookback that had an IV.
    pub lookback_days: usize,
}

/// The decimal a vol prints as.
fn shortest(v: f64) -> Decimal {
    Decimal::from_str(&v.to_string())
        .unwrap_or_else(|_| Decimal::try_from(v).expect("a finite vol converts to a decimal"))
}

/// Today's IV `current` against `history`, one entry per trading day
/// before today, oldest first; `None` marks a day without an IV.
pub fn iv_standing(history: &[Option<f64>], current: Option<f64>) -> Stat<IvStanding> {
    let Some(current) = current.filter(|v| v.is_finite()) else {
        return Stat::unavailable(NO_IV_HISTORY);
    };
    let window = &history[history.len().saturating_sub(LOOKBACK_DAYS)..];
    let days: Vec<f64> = window
        .iter()
        .flatten()
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    if days.is_empty() {
        return Stat::unavailable(NO_IV_HISTORY);
    }
    let low = days.iter().copied().fold(current, f64::min);
    let high = days.iter().copied().fold(current, f64::max);
    if low == high {
        return Stat::unavailable(FLAT_IV_HISTORY);
    }
    let rank = (shortest(current) - shortest(low)) / (shortest(high) - shortest(low));
    let below = days.iter().filter(|v| **v < current).count();
    Stat::Value(IvStanding {
        current,
        low,
        high,
        rank: f64::try_from(rank).expect("a rank is a small decimal"),
        percentile: below as f64 / days.len() as f64,
        lookback_days: days.len(),
    })
}

/// One option's trading on one day, as daily bars report it.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionBar {
    pub contract: Contract,
    pub close: Price,
    /// Contracts traded.
    pub volume: u64,
    /// When the day's last trade printed.
    pub last_trade: Timestamp,
}

/// Which bars are trusted to price an option at the close.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarRules {
    pub min_volume: u64,
    /// New York time the last trade must be at or after.
    pub last_trade_from: NaiveTime,
}

impl Default for BarRules {
    /// At least 10 contracts, the last at or after 15:00.
    fn default() -> Self {
        Self {
            min_volume: 10,
            last_trade_from: NaiveTime::from_hms_opt(15, 0, 0).expect("15:00 is a time"),
        }
    }
}

/// Why a bar is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Excluded {
    /// Fewer contracts traded than the threshold.
    ThinVolume,
    /// The last trade was before the cut-off, or on another day.
    EarlyLastTrade,
    /// A close of zero is no price.
    NoPrice,
    /// Not a standard contract: one adjusted for a split or a merger
    /// delivers something other than 100 shares, and its price is not
    /// comparable with the rest of the chain.
    NonStandard,
}

impl BarRules {
    /// Whether `bar`, for the session on `date`, is usable.
    pub fn check(&self, bar: &OptionBar, date: NaiveDate) -> Result<(), Excluded> {
        if !bar.contract.is_standard() {
            return Err(Excluded::NonStandard);
        }
        if bar.volume < self.min_volume {
            return Err(Excluded::ThinVolume);
        }
        let local = bar.last_trade.with_timezone(&chrono_tz::America::New_York);
        if local.date_naive() != date || local.time() < self.last_trade_from {
            return Err(Excluded::EarlyLastTrade);
        }
        if bar.close.value().is_zero() {
            return Err(Excluded::NoPrice);
        }
        Ok(())
    }
}

/// 16:00 New York time on `date`: the close.
pub fn close_of(date: NaiveDate) -> Timestamp {
    let four = NaiveTime::from_hms_opt(16, 0, 0).expect("16:00 is a time");
    chrono_tz::America::New_York
        .from_local_datetime(&date.and_time(four))
        .single()
        .expect("16:00 New York is never skipped or repeated")
        .to_utc()
}

/// One session's closing trades as a chain, with the bars left out and why.
pub fn closing_chain(
    underlying: Symbol,
    date: NaiveDate,
    spot: Price,
    bars: &[OptionBar],
    rules: &BarRules,
) -> Result<(ChainSnapshot, Vec<(Contract, Excluded)>), ChainError> {
    let mut excluded = Vec::new();
    let mut entries = Vec::new();
    for bar in bars {
        match rules.check(bar, date) {
            Ok(()) => entries.push(ChainEntry {
                contract: bar.contract.clone(),
                quote: Quote::new(bar.close.value(), bar.close.value(), bar.last_trade)
                    .expect("a close is not negative"),
            }),
            Err(why) => excluded.push((bar.contract.clone(), why)),
        }
    }
    let chain = ChainSnapshot::new(underlying, close_of(date), spot, entries)?;
    Ok((chain, excluded))
}

/// The 30-day ATM IV of one session, from its option bars and the
/// underlying's close. Bars that pass `rules` are fresh by construction,
/// so no further staleness test applies.
pub fn reconstructed_iv30(
    underlying: Symbol,
    date: NaiveDate,
    spot: Price,
    bars: &[OptionBar],
    rules: &BarRules,
    rates: Rates,
) -> Result<Stat<f64>, ChainError> {
    let (chain, _) = closing_chain(underlying, date, spot, bars, rules)?;
    Ok(baseline(&chain, rates, TimeDelta::days(1)).iv30)
}
