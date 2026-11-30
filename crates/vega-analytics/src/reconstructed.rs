//! The bar-reconstructed source: daily chains rebuilt from option bars, for
//! the stretch before the snapshot archive starts (docs/DESIGN.md section
//! 10, "Reconstructed from Alpaca bars"). Its results are labelled
//! [`Fidelity::TradeBased`], always.
//!
//! Each trading day of the underlying is one session. Its option bars go
//! through M3-11's [`BarRules`] and become a closing chain whose quotes are
//! the closing trades (bid = ask = close), from which M3-11's
//! `reconstructed_iv30` method reads the day's 30-day ATM IV. A session
//! with no option bars, or none that pass the rules, has no chain: it is
//! skipped and counted, never filled in.
//!
//! A closing trade is no quote, so backtests on these chains trade on a
//! deliberately wide one: each close is given a spread of
//! [`TRADE_BASED_SPREAD`] either side (max(0.05, 5% of the close)) and,
//! since the rules have already required a late last trade, is quoted at
//! the session's close. With M6-01's default fills, buys pay the close plus
//! that much and sells receive the close less it.

use std::collections::BTreeMap;

use serde::Serialize;
use vega_domain::{ChainEntry, ChainSnapshot, Decimal, NaiveDate, Reason, Right, Stat, TimeDelta};

use crate::backtest::{self, BacktestError, Config, Fidelity, Report, Rule};
use crate::baseline::{Rates, baseline};
use crate::history::DailyBars;
use crate::iv_history::{BarRules, OptionBar, closing_chain};
use crate::replay::{SkippedDay, Spread};

/// Reason code: the session has no option bars.
pub const MISSING_BARS: &str = "missing_bars";
/// Reason code: no option bar of the session passed the rules.
pub const NO_USABLE_BARS: &str = "no_usable_bars";
/// Reason code: the bars do not make a chain (a contract twice, or on
/// another underlying).
pub const BAD_CHAIN: &str = "bad_chain";

/// The spread backtests on closing trades assume by default:
/// max(0.05, 5% of the close) either side.
pub const TRADE_BASED_SPREAD: Spread = Spread {
    relative: Decimal::from_parts(5, 0, 0, false, 2),
    minimum: Decimal::from_parts(5, 0, 0, false, 2),
};

/// One session rebuilt from its option bars.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReconstructedDay {
    /// Always [`Fidelity::TradeBased`].
    pub fidelity: Fidelity,
    pub date: NaiveDate,
    /// The 30-day ATM IV, by M3-11's method.
    pub iv30: Stat<f64>,
    /// Bars used and bars the rules left out.
    pub used: usize,
    pub excluded: usize,
    /// The closing trades as a chain: bid = ask = close.
    #[serde(skip)]
    pub snapshot: ChainSnapshot,
}

/// A backtest over reconstructed chains.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReconstructedReport {
    /// Always [`Fidelity::TradeBased`], as is the backtest's.
    pub fidelity: Fidelity,
    /// The spread the closes were widened by.
    pub spread: Spread,
    /// Sessions with no chain, in date order.
    pub skipped: Vec<SkippedDay>,
    pub backtest: Report,
}

/// One underlying's daily bars and its option bars by session date.
pub struct BarHistory<'a> {
    underlying: &'a DailyBars,
    options: &'a BTreeMap<NaiveDate, Vec<OptionBar>>,
    rules: BarRules,
    rates: Rates,
}

impl<'a> BarHistory<'a> {
    /// Sessions are the underlying's bars; `options` holds each session's
    /// option bars, and a date it lacks is a session with none.
    pub fn new(
        underlying: &'a DailyBars,
        options: &'a BTreeMap<NaiveDate, Vec<OptionBar>>,
        rules: BarRules,
        rates: Rates,
    ) -> Self {
        Self {
            underlying,
            options,
            rules,
            rates,
        }
    }

    /// Number of sessions.
    pub fn len(&self) -> usize {
        self.underlying.bars().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Session `index` rebuilt, or why it cannot be.
    pub fn day(&self, index: usize) -> Result<ReconstructedDay, SkippedDay> {
        let bar = &self.underlying.bars()[index];
        let skip = |code: &str| SkippedDay {
            date: bar.date,
            reason: Reason::new(code),
        };
        let bars = match self.options.get(&bar.date) {
            Some(bars) if !bars.is_empty() => bars,
            _ => return Err(skip(MISSING_BARS)),
        };
        let (snapshot, excluded) = closing_chain(
            self.underlying.symbol().clone(),
            bar.date,
            bar.close,
            bars,
            &self.rules,
        )
        .map_err(|_| skip(BAD_CHAIN))?;
        if snapshot.is_empty() {
            return Err(skip(NO_USABLE_BARS));
        }
        // Bars that pass the rules are fresh by construction (M3-11).
        let iv30 = baseline(&snapshot, self.rates, TimeDelta::days(1)).iv30;
        Ok(ReconstructedDay {
            fidelity: Fidelity::TradeBased,
            date: bar.date,
            iv30,
            used: snapshot.len(),
            excluded: excluded.len(),
            snapshot,
        })
    }

    /// Every session rebuilt or skipped, in date order.
    pub fn days(&self) -> impl Iterator<Item = Result<ReconstructedDay, SkippedDay>> + '_ {
        (0..self.len()).map(|i| self.day(i))
    }

    /// The 30-day ATM IV of every session, `None` where it was skipped or
    /// has no IV: the shape M3-11's `iv_standing` takes.
    pub fn iv_series(&self) -> Vec<(NaiveDate, Option<f64>)> {
        self.days()
            .zip(self.underlying.bars())
            .map(|(day, bar)| {
                let iv = day.ok().and_then(|d| d.iv30.value().copied());
                (bar.date, iv)
            })
            .collect()
    }

    /// Backtests `rule` over the rebuilt sessions, each close widened by
    /// `spread`. Skipped sessions are listed.
    pub fn backtest(
        &self,
        rule: &impl Rule,
        config: &Config,
        spread: Spread,
    ) -> Result<ReconstructedReport, BacktestError> {
        let mut skipped = Vec::new();
        let snapshots = self.days().filter_map(|day| match day {
            Ok(day) => Some(widened(&day.snapshot, &spread)),
            Err(day) => {
                skipped.push(day);
                None
            }
        });
        let backtest = backtest::run(snapshots, Fidelity::TradeBased, rule, config)?;
        Ok(ReconstructedReport {
            fidelity: Fidelity::TradeBased,
            spread,
            skipped,
            backtest,
        })
    }
}

/// `chain` with each closing trade turned into a quote `spread` wide at
/// the chain's close.
pub fn widened(chain: &ChainSnapshot, spread: &Spread) -> ChainSnapshot {
    let entries = chain.slices().iter().flat_map(|slice| {
        [Right::Call, Right::Put]
            .into_iter()
            .flat_map(move |right| {
                slice.side(right).rows().map(|row| ChainEntry {
                    contract: row.contract.clone(),
                    quote: spread.around(row.quote.mid().value(), chain.as_of()),
                })
            })
    });
    ChainSnapshot::new(
        chain.underlying().clone(),
        chain.as_of(),
        chain.spot(),
        entries,
    )
    .expect("the same contracts as a valid chain")
}
