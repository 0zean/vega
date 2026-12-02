//! The risk-free rate table behind the live market model (docs/DESIGN.md
//! section 6; plan unit M8-01).
//!
//! The rates are yours to keep: a small JSON file, `rates.json`, in the
//! app's config folder, with the date it was last brought up to date and a
//! continuously compounded rate for each tenor in calendar days:
//!
//! ```json
//! { "as_of": "2026-12-02", "rates": [{ "days": 30, "rate": 0.04 }] }
//! ```
//!
//! Without that file, or with one that cannot be read, the table built into
//! the app is used instead and every figure that rests on it says the rate
//! is assumed. A table more than [`STALE_AFTER_DAYS`] days old is used all
//! the same, and flagged.

use std::path::Path;

use serde::Deserialize;
use vega_analytics::baseline::Rates;
use vega_analytics::multi_expiry::RateCurve;
use vega_domain::{Expiry, NaiveDate, Timestamp, market_date};

/// The table used when there is no `rates.json`: committed with the app.
pub const DEFAULT: &str = include_str!("../rates.default.json");

/// The file's name in the app's config folder.
pub const FILE: &str = "rates.json";

/// How old a table may be before it is flagged.
pub const STALE_AFTER_DAYS: i64 = 90;

/// The tenor the single rate of a baseline is read at, until each expiry's
/// figures use the rate at its own tenor (M8-02).
const BASELINE_TENOR_DAYS: f64 = 30.0;

/// Where the table in use came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// `rates.json`, as you keep it.
    File,
    /// The built-in table, and why the file was not used.
    BuiltIn { why: String },
}

/// The rate table in use.
#[derive(Debug, Clone, PartialEq)]
pub struct RateTable {
    /// The day the table says its rates are for.
    pub as_of: NaiveDate,
    pub curve: RateCurve,
    pub source: Source,
}

#[derive(Deserialize)]
struct File {
    as_of: NaiveDate,
    rates: Vec<Point>,
}

#[derive(Deserialize)]
struct Point {
    days: u32,
    rate: f64,
}

/// The date and curve a table file states, or why it cannot be used.
pub fn parse(text: &str) -> Result<(NaiveDate, RateCurve), String> {
    let file: File = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if let Some(wild) = file
        .rates
        .iter()
        .find(|p| !(-0.05..=0.25).contains(&p.rate))
    {
        return Err(format!(
            "the rate at {} days is {}, which is not a rate as a fraction (4% is 0.04)",
            wild.days, wild.rate
        ));
    }
    let curve =
        RateCurve::new(file.rates.iter().map(|p| (p.days, p.rate))).map_err(|e| e.to_string())?;
    Ok((file.as_of, curve))
}

impl RateTable {
    /// The built-in table, used because of `why`.
    pub fn built_in(why: impl Into<String>) -> Self {
        let (as_of, curve) = parse(DEFAULT).expect("the committed default table is valid");
        Self {
            as_of,
            curve,
            source: Source::BuiltIn { why: why.into() },
        }
    }

    /// The table in `dir`'s `rates.json`, or the built-in one when that
    /// file is missing or cannot be used.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Self::built_in(format!("there is no {}", path.display()));
            }
            Err(e) => return Self::built_in(format!("{} could not be read: {e}", path.display())),
        };
        match parse(&text) {
            Ok((as_of, curve)) => Self {
                as_of,
                curve,
                source: Source::File,
            },
            Err(why) => Self::built_in(format!("{} is not a rate table: {why}", path.display())),
        }
    }

    /// Whether the rates are the built-in ones rather than yours.
    pub fn assumed(&self) -> bool {
        matches!(self.source, Source::BuiltIn { .. })
    }

    /// Whether the table is more than [`STALE_AFTER_DAYS`] days old at
    /// `now`, by New York's date.
    pub fn stale(&self, now: Timestamp) -> bool {
        (market_date(now) - self.as_of).num_days() > STALE_AFTER_DAYS
    }

    /// The rate to `expiry`, `today` being the day the chain was read.
    pub fn rate_to(&self, expiry: Expiry, today: NaiveDate) -> f64 {
        let days = (expiry.date() - today).num_days().max(0);
        self.curve.rate(days as f64)
    }

    /// One rate for a whole chain's baseline, with no carry.
    pub fn baseline(&self) -> Rates {
        Rates {
            rate: self.curve.rate(BASELINE_TENOR_DAYS),
            carry_yield: 0.0,
        }
    }

    /// `assumed` and `stale_rates`, whichever apply at `now`.
    pub fn flags(&self, now: Timestamp) -> Vec<String> {
        let mut flags = Vec::new();
        if self.assumed() {
            flags.push("assumed".to_string());
        }
        if self.stale(now) {
            flags.push("stale_rates".to_string());
        }
        flags
    }
}
