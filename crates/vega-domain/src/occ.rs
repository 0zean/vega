//! OCC option symbols in the compact form Alpaca uses: `UVXY261218C00025000`.
//!
//! Layout, read from the right: eight digits of strike in thousandths, one
//! letter for the right, six digits of date as `yymmdd`, and whatever is left
//! is the root. Reading from the right matters because roots vary in length
//! and may end in a digit (`UVXY1`).

use std::fmt;

use chrono::Datelike;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};

use crate::{Expiry, Right, Strike, Symbol};

/// Why text is not an OCC option symbol, or why terms cannot be written as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OccError {
    #[error("wrong length or shape for an option symbol")]
    BadLength,
    #[error("the right must be `C` or `P`")]
    BadRight,
    #[error("the date is not a valid `yymmdd`")]
    BadDate,
    #[error("the root is not a valid symbol")]
    BadRoot,
    #[error("the strike is zero")]
    ZeroStrike,
    #[error("option symbols can only express years 2000 to 2099")]
    YearOutOfRange,
}

/// The four terms an OCC symbol encodes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct OccSymbol {
    root: Symbol,
    expiry: Expiry,
    right: Right,
    strike: Strike,
}

const STRIKE_DIGITS: usize = 8;
const DATE_DIGITS: usize = 6;
/// Date, right and strike: everything after the root.
const TAIL_LEN: usize = DATE_DIGITS + 1 + STRIKE_DIGITS;

impl OccSymbol {
    /// Fails only when the expiry year cannot be written in two digits.
    pub fn new(
        root: Symbol,
        expiry: Expiry,
        right: Right,
        strike: Strike,
    ) -> Result<Self, OccError> {
        if !(2000..=2099).contains(&expiry.date().year()) {
            return Err(OccError::YearOutOfRange);
        }
        Ok(Self {
            root,
            expiry,
            right,
            strike,
        })
    }

    pub fn parse(text: &str) -> Result<Self, OccError> {
        let bytes = text.as_bytes();
        let max_len = Symbol::MAX_LEN + TAIL_LEN;
        if !text.is_ascii() || bytes.len() <= TAIL_LEN || bytes.len() > max_len {
            return Err(OccError::BadLength);
        }
        let (root, tail) = text.split_at(bytes.len() - TAIL_LEN);
        let (date, rest) = tail.split_at(DATE_DIGITS);
        let (right, strike) = rest.split_at(1);

        // Shape first: if the strike field is not eight digits the text is
        // misaligned, and naming any other field as the culprit would mislead.
        if !strike.bytes().all(|b| b.is_ascii_digit()) {
            return Err(OccError::BadLength);
        }
        let right = match right {
            "C" => Right::Call,
            "P" => Right::Put,
            // A digit where the letter belongs means the fields are shifted.
            digit if digit.bytes().all(|b| b.is_ascii_digit()) => {
                return Err(OccError::BadLength);
            }
            _ => return Err(OccError::BadRight),
        };
        let expiry = parse_date(date)?;

        // `Symbol::parse` would upper-case a lower-case root; an option symbol
        // must already be upper case, or formatting would not give it back.
        if root.bytes().any(|b| b.is_ascii_lowercase()) {
            return Err(OccError::BadRoot);
        }
        let root = Symbol::parse(root).map_err(|_| OccError::BadRoot)?;

        let thousandths: i64 = strike.parse().map_err(|_| OccError::BadLength)?;
        if thousandths == 0 {
            return Err(OccError::ZeroStrike);
        }
        let strike = Strike::new(Decimal::new(thousandths, Strike::MAX_DECIMALS))
            .expect("one to 99,999,999 thousandths is always a valid strike");

        Self::new(root, expiry, right, strike)
    }

    pub fn root(&self) -> &Symbol {
        &self.root
    }

    pub fn expiry(&self) -> Expiry {
        self.expiry
    }

    pub fn right(&self) -> Right {
        self.right
    }

    pub fn strike(&self) -> Strike {
        self.strike
    }

    /// True when the root ends in a digit, which is how the OCC marks a
    /// series adjusted for a corporate action (`UVXY1` after a reverse split).
    pub fn is_adjusted_root(&self) -> bool {
        self.root.as_str().ends_with(|c: char| c.is_ascii_digit())
    }
}

fn parse_date(yymmdd: &str) -> Result<Expiry, OccError> {
    if !yymmdd.bytes().all(|b| b.is_ascii_digit()) {
        return Err(OccError::BadDate);
    }
    let field =
        |range: std::ops::Range<usize>| -> u32 { yymmdd[range].parse().expect("two ASCII digits") };
    Expiry::from_ymd(2000 + field(0..2) as i32, field(2..4), field(4..6))
        .map_err(|_| OccError::BadDate)
}

impl fmt::Display for OccSymbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let date = self.expiry.date();
        let right = match self.right {
            Right::Call => 'C',
            Right::Put => 'P',
        };
        let thousandths = (self.strike.value() * Decimal::from(1000))
            .to_u64()
            .expect("a strike has at most three decimals and is below 100,000");
        write!(
            f,
            "{}{:02}{:02}{:02}{}{:08}",
            self.root,
            date.year() - 2000,
            date.month(),
            date.day(),
            right,
            thousandths
        )
    }
}

impl TryFrom<String> for OccSymbol {
    type Error = OccError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<OccSymbol> for String {
    fn from(symbol: OccSymbol) -> Self {
        symbol.to_string()
    }
}
