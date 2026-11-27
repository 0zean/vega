//! Ticker symbols.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::DomainError;

/// A ticker or option root: one to six characters, starting with a letter,
/// then letters, digits or `.` (`UVXY`, `BRK.B`, `UVXY1`). Always upper case.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Symbol(String);

impl Symbol {
    /// Longest root the OCC symbology allows.
    pub const MAX_LEN: usize = 6;

    /// Validates and upper-cases `text`. Whitespace is never trimmed away:
    /// a symbol with a space in it is a mistake to surface, not to repair.
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        let invalid = || DomainError::InvalidSymbol(text.to_string());
        let upper = text.to_ascii_uppercase();
        let mut chars = upper.chars();

        let first = chars.next().ok_or_else(invalid)?;
        if !first.is_ascii_uppercase() {
            return Err(invalid());
        }
        if !chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '.') {
            return Err(invalid());
        }
        if upper.len() > Self::MAX_LEN {
            return Err(invalid());
        }
        Ok(Self(upper))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for Symbol {
    type Error = DomainError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<Symbol> for String {
    fn from(symbol: Symbol) -> Self {
        symbol.0
    }
}
