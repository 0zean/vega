//! The risk-free curve: a short table of continuously compounded rates by
//! tenor, read linearly in rate between tenors and flat beyond the ends.
//!
//! Tenors are calendar days and year fractions are ACT/365, the convention
//! the rest of the engine uses.

/// Days in the year of an ACT/365 year fraction.
const DAYS_PER_YEAR: f64 = 365.0;

/// Why a rate table cannot make a curve.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum RateCurveError {
    #[error("the rate table is empty")]
    Empty,
    #[error("tenor {days} days appears more than once")]
    DuplicateTenor { days: u32 },
    #[error("the rate at {days} days is not a finite number")]
    NonFiniteRate { days: u32 },
}

/// Continuously compounded risk-free rates by tenor.
#[derive(Debug, Clone, PartialEq)]
pub struct RateCurve {
    /// Ascending, distinct tenors in days, each with its rate.
    points: Vec<(u32, f64)>,
}

impl RateCurve {
    /// A curve through `table`'s (tenor days, rate) points, in any order.
    pub fn new(table: impl IntoIterator<Item = (u32, f64)>) -> Result<Self, RateCurveError> {
        let mut points: Vec<(u32, f64)> = table.into_iter().collect();
        if points.is_empty() {
            return Err(RateCurveError::Empty);
        }
        if let Some(&(days, _)) = points.iter().find(|(_, rate)| !rate.is_finite()) {
            return Err(RateCurveError::NonFiniteRate { days });
        }
        points.sort_by_key(|&(days, _)| days);
        if let Some(pair) = points.windows(2).find(|pair| pair[0].0 == pair[1].0) {
            return Err(RateCurveError::DuplicateTenor { days: pair[0].0 });
        }
        Ok(Self { points })
    }

    /// One rate for every tenor.
    pub fn flat(rate: f64) -> Result<Self, RateCurveError> {
        Self::new([(0, rate)])
    }

    /// The table, ascending by tenor.
    pub fn points(&self) -> &[(u32, f64)] {
        &self.points
    }

    /// The continuously compounded rate to `days` from today.
    pub fn rate(&self, days: f64) -> f64 {
        let first = self.points[0];
        let last = self.points[self.points.len() - 1];
        if days <= f64::from(first.0) {
            return first.1;
        }
        if days >= f64::from(last.0) {
            return last.1;
        }
        // The first point at or beyond `days`; one before it exists, since
        // `days` is past the first tenor.
        let i = self.points.partition_point(|&(t, _)| f64::from(t) < days);
        let (t0, r0) = self.points[i - 1];
        let (t1, r1) = self.points[i];
        let (t0, t1) = (f64::from(t0), f64::from(t1));
        let w = (days - t0) / (t1 - t0);
        r0 + w * (r1 - r0)
    }

    /// The value today of $1 paid `days` from now: e^(−r·t), with t on
    /// ACT/365.
    pub fn discount(&self, days: f64) -> f64 {
        (-self.rate(days) * days / DAYS_PER_YEAR).exp()
    }
}
