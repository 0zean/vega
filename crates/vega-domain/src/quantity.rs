//! Signed position sizes.

use std::fmt;
use std::num::NonZeroI32;

use serde::{Deserialize, Serialize};

use crate::DomainError;

/// A signed, non-zero count of contracts or shares.
///
/// The sign is the side: positive is long, negative is short. There is no
/// separate side field that could disagree with it, and no zero-sized leg.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "i32", into = "i32")]
pub struct Quantity(NonZeroI32);

impl Quantity {
    pub fn new(value: i32) -> Result<Self, DomainError> {
        NonZeroI32::new(value)
            .map(Self)
            .ok_or(DomainError::ZeroQuantity)
    }

    /// The signed count.
    pub fn get(&self) -> i32 {
        self.0.get()
    }

    /// The unsigned count.
    pub fn abs(&self) -> u32 {
        self.0.get().unsigned_abs()
    }

    pub fn is_long(&self) -> bool {
        self.0.get() > 0
    }

    pub fn is_short(&self) -> bool {
        self.0.get() < 0
    }
}

impl fmt::Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:+}", self.0.get())
    }
}

impl TryFrom<i32> for Quantity {
    type Error = DomainError;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Quantity> for i32 {
    fn from(quantity: Quantity) -> Self {
        quantity.get()
    }
}
