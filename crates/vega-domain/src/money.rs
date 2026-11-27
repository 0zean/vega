//! Prices, cash amounts and contract multipliers. Decimal throughout: floats
//! belong inside numerics, not at the boundary where money is shown or sent.

use std::fmt;
use std::iter::Sum;
use std::num::NonZeroU32;
use std::ops::{Add, Neg, Sub};
use std::str::FromStr;

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};

use crate::{DomainError, Quantity};

/// A per-share or per-contract-unit price. Never negative.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "Decimal", into = "Decimal")]
pub struct Price(Decimal);

impl Price {
    pub const ZERO: Self = Self(Decimal::ZERO);

    pub fn new(value: Decimal) -> Result<Self, DomainError> {
        if value < Decimal::ZERO {
            return Err(DomainError::InvalidPrice(value.to_string()));
        }
        Ok(Self(value))
    }

    pub fn parse(text: &str) -> Result<Self, DomainError> {
        let value =
            Decimal::from_str(text).map_err(|_| DomainError::InvalidPrice(text.to_string()))?;
        Self::new(value)
    }

    pub fn value(&self) -> Decimal {
        self.0
    }

    /// The price as a float, for numerics only.
    pub fn as_f64(&self) -> f64 {
        self.0.to_f64().unwrap_or(f64::NAN)
    }
}

impl fmt::Display for Price {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl TryFrom<Decimal> for Price {
    type Error = DomainError;

    fn try_from(value: Decimal) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Price> for Decimal {
    fn from(price: Price) -> Self {
        price.0
    }
}

/// How many deliverable units one contract controls. 100 for a standard
/// equity option, 1 for shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Multiplier(NonZeroU32);

impl Multiplier {
    /// A standard US equity option contract.
    pub const STANDARD_OPTION: Self = Self(NonZeroU32::new(100).unwrap());
    /// Shares, which need no scaling.
    pub const SHARES: Self = Self(NonZeroU32::new(1).unwrap());

    pub fn new(value: u32) -> Result<Self, DomainError> {
        NonZeroU32::new(value)
            .map(Self)
            .ok_or(DomainError::ZeroMultiplier)
    }

    pub fn get(&self) -> u32 {
        self.0.get()
    }
}

impl TryFrom<u32> for Multiplier {
    type Error = DomainError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Multiplier> for u32 {
    fn from(multiplier: Multiplier) -> Self {
        multiplier.get()
    }
}

/// A signed amount of cash. Positive is value held or received.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Money(Decimal);

impl Money {
    pub const ZERO: Self = Self(Decimal::ZERO);

    pub fn new(amount: Decimal) -> Self {
        Self(amount)
    }

    pub fn parse(text: &str) -> Result<Self, DomainError> {
        Decimal::from_str(text)
            .map(Self)
            .map_err(|_| DomainError::InvalidMoney(text.to_string()))
    }

    /// Market value of a position: price × multiplier × signed quantity.
    /// A short position has negative value.
    pub fn of_position(price: Price, multiplier: Multiplier, quantity: Quantity) -> Self {
        Self(price.value() * Decimal::from(multiplier.get()) * Decimal::from(quantity.get()))
    }

    pub fn amount(&self) -> Decimal {
        self.0
    }

    /// The amount as a float, for numerics only.
    pub fn as_f64(&self) -> f64 {
        self.0.to_f64().unwrap_or(f64::NAN)
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Add for Money {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }
}

impl Sub for Money {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }
}

impl Neg for Money {
    type Output = Self;

    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl Sum for Money {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::ZERO, Add::add)
    }
}
