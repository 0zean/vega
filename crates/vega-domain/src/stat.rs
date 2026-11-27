//! A statistic that may be unavailable, with the reason attached.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Why a statistic has no value. A short machine-readable code such as
/// `no_atm_quote`; the UI maps codes to wording.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Reason(String);

impl Reason {
    pub fn new(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    pub fn code(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A value, or the reason there is none.
///
/// Used instead of `NaN`, infinity or a silent zero. It serialises as
/// `{"value": …}` or `{"unavailable": "<code>"}`, so a missing statistic can
/// never reach the screen looking like a number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stat<T> {
    Value(T),
    Unavailable(Reason),
}

impl<T> Stat<T> {
    pub fn unavailable(code: impl Into<String>) -> Self {
        Self::Unavailable(Reason::new(code))
    }

    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Unavailable(_) => None,
        }
    }

    pub fn reason(&self) -> Option<&Reason> {
        match self {
            Self::Value(_) => None,
            Self::Unavailable(reason) => Some(reason),
        }
    }

    pub fn is_available(&self) -> bool {
        matches!(self, Self::Value(_))
    }

    /// Transforms the value, carrying an unavailable reason through untouched.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Stat<U> {
        match self {
            Self::Value(value) => Stat::Value(f(value)),
            Self::Unavailable(reason) => Stat::Unavailable(reason),
        }
    }
}
