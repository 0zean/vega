//! Reasons a domain value could not be built.

/// Every way constructing a domain primitive can fail.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    #[error("`{0}` is not a valid symbol")]
    InvalidSymbol(String),
    #[error("quantity cannot be zero")]
    ZeroQuantity,
    #[error("`{0}` is not a valid strike")]
    InvalidStrike(String),
    #[error("`{0}` is not a valid price")]
    InvalidPrice(String),
    #[error("`{0}` is not a valid amount of money")]
    InvalidMoney(String),
    #[error("{year:04}-{month:02}-{day:02} is not a calendar date")]
    InvalidDate { year: i32, month: u32, day: u32 },
    #[error("multiplier cannot be zero")]
    ZeroMultiplier,
    #[error("a split's rates must both be positive: {0}")]
    InvalidSplit(String),
    #[error("a bar's prices must satisfy low ≤ open, close ≤ high: {0}")]
    InvalidBar(String),
}
