//! Two-sided quotes and how far they can be trusted.

use chrono::{DateTime, TimeDelta, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::{DomainError, OccSymbol, Price, Stat};

/// A point in time, in UTC.
pub type Timestamp = DateTime<Utc>;

/// A bid and an ask at a moment in time.
///
/// Prices are never negative. Whether the pair is usable is a separate
/// question, answered by [`Quote::quality`]: a crossed or one-sided market is
/// a fact about the world to handle, not a malformed value to reject.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quote {
    bid: Price,
    ask: Price,
    at: Timestamp,
}

/// How usable a quote is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuoteQuality {
    /// A positive bid no higher than the ask, and recent.
    TwoSided,
    /// Bid above ask.
    Crossed,
    /// Exactly one of bid and ask is zero.
    OneSided,
    /// Both are zero: no market.
    Empty,
    /// Well formed, but older than the caller's threshold.
    Stale,
}

impl QuoteQuality {
    /// The code carried by `Stat::Unavailable` when a mark is refused.
    pub fn reason_code(&self) -> &'static str {
        match self {
            Self::TwoSided => "quote_two_sided",
            Self::Crossed => "quote_crossed",
            Self::OneSided => "quote_one_sided",
            Self::Empty => "quote_empty",
            Self::Stale => "quote_stale",
        }
    }
}

impl Quote {
    /// Fails only if a price is negative.
    pub fn new(bid: Decimal, ask: Decimal, at: Timestamp) -> Result<Self, DomainError> {
        Ok(Self {
            bid: Price::new(bid)?,
            ask: Price::new(ask)?,
            at,
        })
    }

    pub fn bid(&self) -> Price {
        self.bid
    }

    pub fn ask(&self) -> Price {
        self.ask
    }

    pub fn at(&self) -> Timestamp {
        self.at
    }

    /// Halfway between bid and ask, whatever the quality. Use [`Quote::mark`]
    /// when the answer will be shown or traded on.
    pub fn mid(&self) -> Price {
        Price::new((self.bid.value() + self.ask.value()) / Decimal::TWO)
            .expect("the mean of two non-negative prices is non-negative")
    }

    /// Classifies the quote as seen at `as_of`.
    ///
    /// Structural problems win over age: a crossed quote is `Crossed` however
    /// old it is. A quote is stale once it is strictly older than `stale_after`.
    pub fn quality(&self, as_of: Timestamp, stale_after: TimeDelta) -> QuoteQuality {
        let no_bid = self.bid == Price::ZERO;
        let no_ask = self.ask == Price::ZERO;
        match (no_bid, no_ask) {
            (true, true) => QuoteQuality::Empty,
            (true, false) | (false, true) => QuoteQuality::OneSided,
            (false, false) if self.bid > self.ask => QuoteQuality::Crossed,
            (false, false) if as_of - self.at > stale_after => QuoteQuality::Stale,
            (false, false) => QuoteQuality::TwoSided,
        }
    }

    /// The price to value a position at: the mid of a two-sided, fresh quote,
    /// and otherwise nothing, with the quality as the reason.
    pub fn mark(&self, as_of: Timestamp, stale_after: TimeDelta) -> Stat<Price> {
        match self.quality(as_of, stale_after) {
            QuoteQuality::TwoSided => Stat::Value(self.mid()),
            other => Stat::unavailable(other.reason_code()),
        }
    }
}

/// The calendar date in New York at `at`: the date that day counts and
/// expiries are measured from. A UTC date would be a day ahead every evening
/// after 19:00 or 20:00 New York time.
/// Whether `at` falls in the regular trading session: Monday to Friday,
/// 09:30 up to but not including 16:00 in New York. Holidays and early
/// closes are not known here, so on those days this still says yes.
pub fn in_regular_session(at: Timestamp) -> bool {
    use chrono::{Datelike, Timelike, Weekday};
    let local = at.with_timezone(&chrono_tz::America::New_York);
    let minute = local.hour() * 60 + local.minute();
    !matches!(local.weekday(), Weekday::Sat | Weekday::Sun) && (570..960).contains(&minute)
}

pub fn market_date(at: Timestamp) -> chrono::NaiveDate {
    at.with_timezone(&chrono_tz::America::New_York).date_naive()
}

/// Whether `date` is Monday to Friday. Holidays are not known here.
pub fn is_weekday(date: chrono::NaiveDate) -> bool {
    use chrono::{Datelike, Weekday};
    !matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
}

/// The instant New York's clocks read `hour`:`minute` on `date`; `None`
/// for a time that is not on a clock, or that the clocks skip or repeat
/// that night (between 01:00 and 03:00 on the two days they change).
pub fn new_york_time(date: chrono::NaiveDate, hour: u32, minute: u32) -> Option<Timestamp> {
    use chrono::TimeZone;
    chrono_tz::America::New_York
        .from_local_datetime(&date.and_hms_opt(hour, minute, 0)?)
        .single()
        .map(|at| at.with_timezone(&chrono::Utc))
}

/// A new quote for one contract, as a stream delivers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteUpdate {
    pub symbol: OccSymbol,
    pub quote: Quote,
}
