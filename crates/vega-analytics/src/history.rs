//! Daily bars put on one share basis across splits, so returns are true
//! returns (docs/DESIGN.md section 9: UVXY's history must be adjusted for
//! its reverse splits).
//!
//! Every bar before a split's ex-date has its prices multiplied by the
//! split's price factor and its volume divided by it; bars on and after the
//! ex-date are already on the new basis. A series records the splits it
//! carries, so adjusting it again for the same split changes nothing.

use vega_domain::{Bar, NaiveDate, Price, Split, Symbol};

/// Why bars are not a series.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HistoryError {
    #[error("bars must be in date order with one per day; {0} is out of place")]
    Unordered(NaiveDate),
}

/// One underlying's daily bars, dates ascending, and the splits they have
/// been adjusted for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyBars {
    symbol: Symbol,
    bars: Vec<Bar>,
    applied: Vec<Split>,
}

impl DailyBars {
    /// Bars as traded, adjusted for nothing yet.
    pub fn new(symbol: Symbol, bars: Vec<Bar>) -> Result<Self, HistoryError> {
        if let Some(pair) = bars.windows(2).find(|p| p[1].date <= p[0].date) {
            return Err(HistoryError::Unordered(pair[1].date));
        }
        Ok(Self {
            symbol,
            bars,
            applied: Vec::new(),
        })
    }

    pub fn symbol(&self) -> &Symbol {
        &self.symbol
    }

    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    /// The splits these bars are on the basis of, in the order applied.
    pub fn applied(&self) -> &[Split] {
        &self.applied
    }

    /// The bars on the basis after every one of `splits` for this symbol.
    /// Splits of other symbols, and ones already applied, are passed over.
    pub fn adjusted(&self, splits: &[Split]) -> Self {
        let mut out = self.clone();
        for split in splits {
            if split.symbol() != &self.symbol || out.applied.contains(split) {
                continue;
            }
            let factor = split.price_factor();
            let scale = |p: Price| {
                Price::new(p.value() * factor)
                    .expect("a positive factor keeps a price non-negative")
            };
            for bar in out.bars.iter_mut().filter(|b| b.date < split.ex_date()) {
                *bar = Bar {
                    date: bar.date,
                    open: scale(bar.open),
                    high: scale(bar.high),
                    low: scale(bar.low),
                    close: scale(bar.close),
                    volume: bar.volume / factor,
                };
            }
            out.applied.push(split.clone());
        }
        out
    }

    /// Close-to-close log returns, each dated by the later close.
    pub fn log_returns(&self) -> Vec<(NaiveDate, f64)> {
        self.bars
            .windows(2)
            .map(|p| {
                let ratio = p[1].close.value() / p[0].close.value();
                (p[1].date, f64::try_from(ratio).unwrap_or(f64::NAN).ln())
            })
            .collect()
    }
}
