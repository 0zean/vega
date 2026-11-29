//! The underlying's price history: daily bars, and the splits that change
//! what one share is.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{DomainError, NaiveDate, Price, Symbol};

/// One trading day of the underlying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bar {
    pub date: NaiveDate,
    pub open: Price,
    pub high: Price,
    pub low: Price,
    pub close: Price,
    /// Shares traded; fractional once adjusted for a split.
    pub volume: Decimal,
}

impl Bar {
    pub fn new(
        date: NaiveDate,
        open: Price,
        high: Price,
        low: Price,
        close: Price,
        volume: Decimal,
    ) -> Result<Self, DomainError> {
        let ordered = low <= open && low <= close && open <= high && close <= high;
        if !ordered || volume < Decimal::ZERO {
            return Err(DomainError::InvalidBar(date.to_string()));
        }
        Ok(Self {
            date,
            open,
            high,
            low,
            close,
            volume,
        })
    }
}

/// A forward or reverse split: from its ex-date, every `old_rate` shares
/// are `new_rate` shares. A 1-for-10 reverse split has old rate 10 and new
/// rate 1.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Split {
    symbol: Symbol,
    ex_date: NaiveDate,
    old_rate: Decimal,
    new_rate: Decimal,
}

impl Split {
    pub fn new(
        symbol: Symbol,
        ex_date: NaiveDate,
        old_rate: Decimal,
        new_rate: Decimal,
    ) -> Result<Self, DomainError> {
        if old_rate <= Decimal::ZERO || new_rate <= Decimal::ZERO {
            return Err(DomainError::InvalidSplit(format!(
                "{symbol} on {ex_date}: {old_rate} for {new_rate}"
            )));
        }
        Ok(Self {
            symbol,
            ex_date,
            old_rate,
            new_rate,
        })
    }

    pub fn symbol(&self) -> &Symbol {
        &self.symbol
    }

    /// The first day the shares trade on the new basis.
    pub fn ex_date(&self) -> NaiveDate {
        self.ex_date
    }

    pub fn old_rate(&self) -> Decimal {
        self.old_rate
    }

    pub fn new_rate(&self) -> Decimal {
        self.new_rate
    }

    /// What a price before the split is multiplied by to be on the new
    /// basis: old rate over new rate, 10 for a 1-for-10 reverse split.
    pub fn price_factor(&self) -> Decimal {
        self.old_rate / self.new_rate
    }
}
