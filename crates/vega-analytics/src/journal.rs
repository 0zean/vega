//! Journal analytics: were the probabilities shown at entry borne out?
//! (docs/DESIGN.md section 10, "Predicted against realised").
//!
//! Each closed trade in the journal carries the POP and P50 its analysis
//! showed at entry, and what happened: its realised profit and loss, and
//! whether it reached half its max profit at a close before it was closed.
//! A trade is a win for POP when it closed with a profit above zero.
//!
//! **Calibration** sorts the forecasts into ten bins of width 0.1 (the
//! last including 1) and gives, for each bin that has any, the mean
//! forecast, the share that came true and the count. A calibrated model
//! has the first two equal. **The Brier score** is the mean of
//! (forecast − outcome)², outcome 1 or 0: 0 is perfect, 0.25 is a
//! constant 0.5. Sums are compensated (Neumaier), so ten forecasts of 0.6
//! average to exactly 0.6.
//!
//! The analysis is pure: the desktop shell reads the journal and its
//! ledger and hands this module the closed trades.

use serde::Serialize;
use vega_domain::Money;

/// Bins in a calibration table.
pub const BINS: usize = 10;

/// One closed trade, as the journal recorded it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosedTrade {
    /// The POP shown at entry, if there was one.
    pub pop: Option<f64>,
    /// The P50 shown at entry, if there was one.
    pub p50: Option<f64>,
    /// Realised profit and loss.
    pub pnl: Money,
    /// Whether it reached half its max profit at a close before it was
    /// closed, if known.
    pub reached_half_profit: Option<bool>,
}

/// Why the journal cannot be analysed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum JournalError {
    #[error("trade {0} has a probability outside [0, 1]")]
    BadProbability(usize),
}

/// One bin of a calibration table.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CalibrationRow {
    /// The mean forecast in the bin.
    pub predicted: f64,
    /// The share of the bin's forecasts that came true.
    pub realised: f64,
    pub count: usize,
}

/// How well one kind of forecast did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Calibration {
    /// Forecasts scored: trades that had both the forecast and its outcome.
    pub forecasts: usize,
    /// Non-empty bins, lowest first.
    pub rows: Vec<CalibrationRow>,
    /// `None` with no forecasts.
    pub brier: Option<f64>,
}

/// The journal's predicted-against-realised report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JournalReport {
    /// Closed trades analysed.
    pub trades: usize,
    /// Trades closed with a profit above zero.
    pub wins: usize,
    pub realised_pnl: Money,
    /// POP against closing with a profit.
    pub pop: Calibration,
    /// P50 against reaching half the max profit.
    pub p50: Calibration,
}

impl JournalReport {
    /// No trades, so nothing to report.
    pub fn is_empty(&self) -> bool {
        self.trades == 0
    }
}

/// The report on `trades`.
pub fn report(trades: &[ClosedTrade]) -> Result<JournalReport, JournalError> {
    for (i, trade) in trades.iter().enumerate() {
        let valid = |p: Option<f64>| p.is_none_or(|p| (0.0..=1.0).contains(&p));
        if !valid(trade.pop) || !valid(trade.p50) {
            return Err(JournalError::BadProbability(i));
        }
    }
    let won = |t: &ClosedTrade| t.pnl > Money::ZERO;
    let pop: Vec<(f64, bool)> = trades
        .iter()
        .filter_map(|t| t.pop.map(|p| (p, won(t))))
        .collect();
    let p50: Vec<(f64, bool)> = trades
        .iter()
        .filter_map(|t| Some((t.p50?, t.reached_half_profit?)))
        .collect();
    Ok(JournalReport {
        trades: trades.len(),
        wins: trades.iter().filter(|t| won(t)).count(),
        realised_pnl: trades.iter().map(|t| t.pnl).sum(),
        pop: calibration(&pop),
        p50: calibration(&p50),
    })
}

/// Calibration table and Brier score of (forecast, came true) pairs, each
/// forecast in [0, 1].
pub fn calibration(forecasts: &[(f64, bool)]) -> Calibration {
    let outcome = |hit: bool| if hit { 1.0 } else { 0.0 };
    let mut bins: Vec<Vec<(f64, bool)>> = vec![Vec::new(); BINS];
    for &(p, hit) in forecasts {
        bins[bin(p)].push((p, hit));
    }
    let rows = bins
        .iter()
        .filter(|b| !b.is_empty())
        .map(|b| {
            let count = b.len();
            let hits = b.iter().filter(|(_, hit)| *hit).count();
            CalibrationRow {
                predicted: sum(b.iter().map(|(p, _)| *p)) / count as f64,
                realised: hits as f64 / count as f64,
                count,
            }
        })
        .collect();
    let brier = (!forecasts.is_empty()).then(|| {
        let squares = forecasts.iter().map(|&(p, hit)| (p - outcome(hit)).powi(2));
        sum(squares) / forecasts.len() as f64
    });
    Calibration {
        forecasts: forecasts.len(),
        rows,
        brier,
    }
}

/// The bin of a forecast in [0, 1]: [0, 0.1) is 0, …, [0.9, 1] is 9.
fn bin(p: f64) -> usize {
    ((p * BINS as f64).floor() as usize).min(BINS - 1)
}

/// Neumaier's compensated sum.
fn sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut total, mut carry) = (0.0_f64, 0.0_f64);
    for v in values {
        let t = total + v;
        carry += if total.abs() >= v.abs() {
            (total - t) + v
        } else {
            (v - t) + total
        };
        total = t;
    }
    total + carry
}
