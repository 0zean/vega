//! The underlying's own price history: what L2 is built from and what the
//! scoreboard scores on.
//!
//! Bars come through the [`History`](crate::ports::History) port as traded.
//! Here they are put on one share basis across the splits, as
//! `vega_analytics::history` does it (plan unit M3-04), and their returns
//! run through the HAR filter. Whatever goes wrong is said with a reason
//! code and never guessed around:
//!
//! - [`NO_HISTORY`]: there are no bars at all.
//! - [`HISTORY_UNUSABLE`]: there are bars, and the filter cannot use them:
//!   out of date order, a close that is not a positive price, or a fit
//!   that does not come out.
//! - [`HISTORY_TOO_SHORT`]: fewer than about a year of returns (M11-04).

use std::sync::Arc;

use vega_analytics::etp::{self, EtpError, EtpFit};
/// Returns a history needs before L2 will fit it.
pub use vega_analytics::historical::MIN_RETURNS;
use vega_analytics::historical::{FilteredHistory, HistoricalError};
use vega_analytics::history::DailyBars;
use vega_domain::{Bar, Decimal, NaiveDate, Split, Stat, Symbol};

pub use crate::analysis::{
    HISTORY_TOO_SHORT, HISTORY_UNUSABLE, NO_HISTORY, NOT_VOLATILITY_ETP, is_volatility_etp,
};
use crate::ports::{History, PortError};

/// The first day asked for: Alpaca's stock bars begin in 2016
/// (docs/DESIGN.md section 9).
pub fn history_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2016, 1, 1).expect("a valid date")
}

/// One underlying's daily closes on today's share basis, with their
/// returns filtered.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceHistory {
    /// Trading days, ascending: one per close.
    pub dates: Vec<NaiveDate>,
    pub closes: Vec<f64>,
    /// ln(close[i + 1] / close[i]).
    pub returns: Vec<f64>,
    pub filtered: Arc<FilteredHistory>,
}

/// `bars` as traded, adjusted for `splits` and filtered; or why not.
pub fn price_history(symbol: &Symbol, bars: Vec<Bar>, splits: &[Split]) -> Stat<PriceHistory> {
    if bars.is_empty() {
        return Stat::unavailable(NO_HISTORY);
    }
    // A close of zero has no return, and dividing by it would panic.
    if bars.iter().any(|b| b.close.value() <= Decimal::ZERO) {
        return Stat::unavailable(HISTORY_UNUSABLE);
    }
    let Ok(series) = DailyBars::new(symbol.clone(), bars) else {
        return Stat::unavailable(HISTORY_UNUSABLE);
    };
    let adjusted = series.adjusted(splits);
    let filtered = match FilteredHistory::from_bars(&adjusted) {
        Ok(filtered) => filtered,
        Err(HistoricalError::HistoryTooShort { .. }) => {
            return Stat::unavailable(HISTORY_TOO_SHORT);
        }
        Err(_) => return Stat::unavailable(HISTORY_UNUSABLE),
    };
    let bars = adjusted.bars();
    Stat::Value(PriceHistory {
        dates: bars.iter().map(|b| b.date).collect(),
        closes: bars.iter().map(|b| b.close.as_f64()).collect(),
        returns: adjusted.log_returns().into_iter().map(|(_, r)| r).collect(),
        filtered: Arc::new(filtered),
    })
}

/// L4 fitted to `symbol`'s closes, a trading day apart, for an analysis
/// request: unavailable as [`NOT_VOLATILITY_ETP`] for a symbol not marked
/// one, for the history's own reason where there is none, as
/// [`HISTORY_TOO_SHORT`] under `vega_analytics::etp::MIN_PRICES` closes,
/// and as [`HISTORY_UNUSABLE`] where the fit refuses them.
pub fn etp_fit(symbol: &Symbol, history: &Stat<Arc<PriceHistory>>) -> Stat<Arc<EtpFit>> {
    if !is_volatility_etp(symbol) {
        return Stat::unavailable(NOT_VOLATILITY_ETP);
    }
    let history = match history {
        Stat::Value(history) => history,
        Stat::Unavailable(reason) => return Stat::Unavailable(reason.clone()),
    };
    let logs: Vec<f64> = history.closes.iter().map(|c| c.ln()).collect();
    match etp::fit(&logs, 1.0 / etp::TRADING_DAYS) {
        Ok(fit) => Stat::Value(Arc::new(fit)),
        Err(EtpError::TooShort { .. }) => Stat::unavailable(HISTORY_TOO_SHORT),
        Err(_) => Stat::unavailable(HISTORY_UNUSABLE),
    }
}

/// What one fetch brings: the bars asked for, and every split of the
/// symbol since [`history_start`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fetched {
    pub bars: Vec<Bar>,
    pub splits: Vec<Split>,
}

/// `symbol`'s bars as traded from `from` to `to` inclusive, and all its
/// splits from [`history_start`] to `to`: bars already held stay as traded,
/// so a later split still has to reach them.
pub async fn fetch(
    source: &(impl History + ?Sized),
    symbol: &Symbol,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Fetched, PortError> {
    let bars = if from <= to {
        source.daily_bars(symbol, from, to).await?
    } else {
        Vec::new()
    };
    let splits = source.splits(symbol, history_start(), to).await?;
    Ok(Fetched { bars, splits })
}
