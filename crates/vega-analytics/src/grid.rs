//! The spot prices a risk profile is evaluated at.
//!
//! Points are evenly spaced in log price, so the grid is as fine in relative
//! terms below spot as above it, and centred exactly on spot. Each strike in
//! range is inserted exactly, so the kinks in an expiry payoff are sampled at
//! their corners rather than rounded off (docs/DESIGN.md section 6.3).

use vega_domain::{Instrument, Strategy};

/// Points in the standard grid: an odd number, so spot is the middle point.
pub const STANDARD_POINTS: usize = 301;

/// Half-width of the standard grid, in standard deviations of log price.
pub const STANDARD_WIDTH: f64 = 3.5;

/// Why a grid cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GridError {
    #[error("a grid needs an odd number of points, at least 3, so spot is the middle one")]
    PointCount,
    #[error("spot must be positive and finite")]
    InvalidSpot,
    /// Volatility, time or width is zero, negative or not finite, so the
    /// grid would have no width.
    #[error("volatility, time and width must all be positive and finite")]
    NoWidth,
}

/// Strictly increasing spot prices.
#[derive(Debug, Clone, PartialEq)]
pub struct SpotGrid {
    points: Vec<f64>,
}

impl SpotGrid {
    /// `points` prices evenly spaced in log price across
    /// `spot · exp(±width · vol · √years)`. The middle point is `spot` exactly.
    pub fn log_spaced(
        spot: f64,
        vol: f64,
        years: f64,
        points: usize,
        width: f64,
    ) -> Result<Self, GridError> {
        if points < 3 || points.is_multiple_of(2) {
            return Err(GridError::PointCount);
        }
        if !(spot.is_finite() && spot > 0.0) {
            return Err(GridError::InvalidSpot);
        }
        let half_width = width * vol * years.sqrt();
        if !(half_width.is_finite() && half_width > 0.0) {
            return Err(GridError::NoWidth);
        }
        let half = (points - 1) / 2;
        let step = half_width / half as f64;
        let half = half as i64;
        let points = (-half..=half)
            .map(|k| spot * (k as f64 * step).exp())
            .collect();
        Ok(Self { points })
    }

    /// The standard grid for a strategy: 301 points across ±3.5 standard
    /// deviations, with the strategy's strikes inserted.
    pub fn for_strategy(
        strategy: &Strategy,
        spot: f64,
        vol: f64,
        years: f64,
    ) -> Result<Self, GridError> {
        Ok(
            Self::log_spaced(spot, vol, years, STANDARD_POINTS, STANDARD_WIDTH)?
                .with_strikes_of(strategy),
        )
    }

    /// Inserts every strike of `strategy` that lies within the grid. Strikes
    /// outside it are left out, so a far wing cannot stretch the range.
    pub fn with_strikes_of(mut self, strategy: &Strategy) -> Self {
        let (low, high) = (self.points[0], self.points[self.points.len() - 1]);
        let strikes = strategy
            .legs()
            .iter()
            .filter_map(|leg| match &leg.instrument {
                Instrument::Option(contract) => Some(contract.strike.as_f64()),
                Instrument::Shares(_) => None,
            });
        self.points
            .extend(strikes.filter(|strike| (low..=high).contains(strike)));
        self.points.sort_by(f64::total_cmp);
        self.points.dedup();
        self
    }

    pub fn points(&self) -> &[f64] {
        &self.points
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Always false: a grid has at least three points.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}
