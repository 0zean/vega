//! The terms that identify an option: right, exercise style, expiry, strike.

use std::fmt;
use std::str::FromStr;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};

use crate::{DomainError, Timestamp};

/// Call or put.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Right {
    Call,
    Put,
}

/// When the holder may exercise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExerciseStyle {
    American,
    European,
}

/// The date an option expires: 16:00 America/New_York on this date.
///
/// Time to expiry is measured from an instant to that moment, in whole
/// minutes on the New York wall clock over the 525,600 of a 365-day year
/// ([`Expiry::years_from`]). On the wall clock a daylight-saving change adds
/// or removes nothing, so from 16:00 New York `n` days before expiry it is
/// exactly `n / 365`: a chain stamped at the close measures as it did when
/// whole days were the unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Expiry(NaiveDate);

impl Expiry {
    /// Days in a year under the ACT/365 fixed convention used everywhere.
    pub const DAYS_PER_YEAR: f64 = 365.0;

    pub fn new(date: NaiveDate) -> Self {
        Self(date)
    }

    pub fn from_ymd(year: i32, month: u32, day: u32) -> Result<Self, DomainError> {
        NaiveDate::from_ymd_opt(year, month, day)
            .map(Self)
            .ok_or(DomainError::InvalidDate { year, month, day })
    }

    pub fn date(&self) -> NaiveDate {
        self.0
    }

    /// Calendar days from `as_of` to expiry. Negative once expired.
    pub fn days_from(&self, as_of: NaiveDate) -> i64 {
        (self.0 - as_of).num_days()
    }

    /// Time to expiry in years: calendar days divided by 365.
    pub fn year_fraction(&self, as_of: NaiveDate) -> f64 {
        self.days_from(as_of) as f64 / Self::DAYS_PER_YEAR
    }

    /// Whole minutes from `at` to 16:00 New York on the expiry date, on New
    /// York's wall clock. Negative once expired.
    pub fn minutes_from(&self, at: Timestamp) -> i64 {
        let local = at
            .with_timezone(&chrono_tz::America::New_York)
            .naive_local();
        let close = self
            .0
            .and_hms_opt(CLOSE_HOUR, 0, 0)
            .expect("16:00 is a time of day");
        (close - local).num_minutes()
    }

    /// Time to expiry in years from the instant `at`: [`Self::minutes_from`]
    /// over the minutes of a 365-day year.
    pub fn years_from(&self, at: Timestamp) -> f64 {
        self.minutes_from(at) as f64 / MINUTES_PER_YEAR
    }

    /// Whether the expiry's 16:00 has come by `at`.
    pub fn has_passed(&self, at: Timestamp) -> bool {
        self.minutes_from(at) <= 0
    }
}

/// The hour of the New York close, when options expire.
const CLOSE_HOUR: u32 = 16;
const MINUTES_PER_DAY: f64 = 1_440.0;
const MINUTES_PER_YEAR: f64 = 525_600.0;

/// How far `at` is from 16:00 New York on its own New York date, in days:
/// positive before the close (a quarter at 10:00), zero at it, negative
/// after. Whole minutes, on the wall clock. Time to any expiry from `at` is
/// the calendar days to it plus this.
pub fn days_to_close(at: Timestamp) -> f64 {
    Expiry(crate::market_date(at)).minutes_from(at) as f64 / MINUTES_PER_DAY
}

impl fmt::Display for Expiry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `NaiveDate` displays as ISO 8601 (`2026-12-18`).
        write!(f, "{}", self.0)
    }
}

/// A strike price: positive, at most three decimal places, below 100,000
/// (the range the OCC symbology can express).
///
/// Stored normalised, so `25` and `25.000` are the same strike however they
/// were written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "Decimal", into = "Decimal")]
pub struct Strike(Decimal);

impl Strike {
    /// Finest strike increment the OCC symbology can express.
    pub const MAX_DECIMALS: u32 = 3;

    pub fn new(value: Decimal) -> Result<Self, DomainError> {
        let value = value.normalize();
        let in_range = value > Decimal::ZERO && value < Decimal::from(100_000);
        if !in_range || value.scale() > Self::MAX_DECIMALS {
            return Err(DomainError::InvalidStrike(value.to_string()));
        }
        Ok(Self(value))
    }

    pub fn parse(text: &str) -> Result<Self, DomainError> {
        let value =
            Decimal::from_str(text).map_err(|_| DomainError::InvalidStrike(text.to_string()))?;
        Self::new(value).map_err(|_| DomainError::InvalidStrike(text.to_string()))
    }

    pub fn value(&self) -> Decimal {
        self.0
    }

    /// The strike as a float, for numerics only.
    pub fn as_f64(&self) -> f64 {
        self.0
            .to_f64()
            .expect("a strike below 100,000 always fits in an f64")
    }
}

impl fmt::Display for Strike {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl TryFrom<Decimal> for Strike {
    type Error = DomainError;

    fn try_from(value: Decimal) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Strike> for Decimal {
    fn from(strike: Strike) -> Self {
        strike.0
    }
}
