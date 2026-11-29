//! Per-leg price grids, so repricing inside a simulation is a table lookup
//! (docs/DESIGN.md section 4).
//!
//! A [`LegGrid`] holds one option's value per share at every node of three
//! axes:
//!
//! - **Days left**, every whole day from the option's days to expiry today
//!   down to 1. A horizon date is a whole number of days, so this axis is
//!   exact: the rate at each node is the curve's rate for that many days,
//!   as the risk profile uses. At 0 days the value is the payoff, computed
//!   exactly rather than stored.
//! - **Spot**, evenly spaced in log price.
//! - **Vol**, evenly spaced in log vol.
//!
//! Between nodes, values are cubic Lagrange interpolation on the four
//! nearest nodes along each of spot and vol (the outer four at an edge).
//! A query outside the spot or vol range, or with more days left than the
//! grid holds, is moved to the nearest edge and flagged, never
//! extrapolated.

use vega_domain::{ExerciseStyle, Right};
use vega_quant::rates::RateCurve;

use crate::pricer::{MarketPoint, OptionTerms, Pricer};

/// Days per year for the option's remaining life, as the risk profile.
const DAYS_PER_YEAR: f64 = vega_domain::Expiry::DAYS_PER_YEAR;

/// Why a grid cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PriceGridError {
    #[error("a grid axis needs at least four points for cubic interpolation")]
    TooFewPoints,
    #[error("an axis's low end must be positive and below its high end")]
    BadRange,
    #[error("the option must have at least one day to expiry")]
    Expired,
    #[error("the pricer gave a value that is not finite")]
    BadValue,
}

/// The spot and vol axes of a grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridSpec {
    pub spot_low: f64,
    pub spot_high: f64,
    pub spot_points: usize,
    pub vol_low: f64,
    pub vol_high: f64,
    pub vol_points: usize,
}

impl GridSpec {
    /// Spot nodes in the standard spec.
    pub const SPOT_POINTS: usize = 201;
    /// Vol nodes in the standard spec.
    pub const VOL_POINTS: usize = 9;
    /// The standard vol range: the vol divided and multiplied by this.
    pub const VOL_FACTOR: f64 = 1.5;
    /// Half-width of the standard spot range, in standard deviations of
    /// log price over the option's life at the highest vol.
    pub const SPOT_WIDTH: f64 = 3.0;

    /// The standard spec for an option with `days` to expiry around `spot`
    /// at `vol`: vols from `vol` / 1.5 to 1.5 × `vol`, and spot across ±3
    /// standard deviations of log price at the highest vol, which is ±4.5
    /// at `vol` itself.
    pub fn around(spot: f64, vol: f64, days: u32) -> Self {
        let vol_high = Self::VOL_FACTOR * vol;
        let half_width = Self::SPOT_WIDTH * vol_high * (f64::from(days) / DAYS_PER_YEAR).sqrt();
        Self {
            spot_low: spot * (-half_width).exp(),
            spot_high: spot * half_width.exp(),
            spot_points: Self::SPOT_POINTS,
            vol_low: vol / Self::VOL_FACTOR,
            vol_high,
            vol_points: Self::VOL_POINTS,
        }
    }
}

/// An evenly spaced axis in the log of its values.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LogAxis {
    start: f64,
    step: f64,
    points: usize,
}

impl LogAxis {
    fn new(low: f64, high: f64, points: usize) -> Result<Self, PriceGridError> {
        if points < 4 {
            return Err(PriceGridError::TooFewPoints);
        }
        if !(low.is_finite() && high.is_finite() && low > 0.0 && low < high) {
            return Err(PriceGridError::BadRange);
        }
        let start = low.ln();
        Ok(Self {
            start,
            step: (high.ln() - start) / (points - 1) as f64,
            points,
        })
    }

    fn node(&self, i: usize) -> f64 {
        (self.start + i as f64 * self.step).exp()
    }

    fn low(&self) -> f64 {
        self.node(0)
    }

    fn high(&self) -> f64 {
        self.node(self.points - 1)
    }

    /// The first of the four stencil nodes for `x`, the cubic weights on
    /// them, and whether `x` was outside and moved to the edge.
    fn stencil(&self, x: f64) -> (usize, [f64; 4], bool) {
        let last = (self.points - 1) as f64;
        let raw = (x.ln() - self.start) / self.step;
        let clamped = raw.is_nan() || !(0.0..=last).contains(&raw);
        let position = if raw.is_nan() {
            0.0
        } else {
            raw.clamp(0.0, last)
        };
        // Nodes first..first + 3, with the position between the middle two
        // where it can be.
        let first = (position.floor() as usize)
            .saturating_sub(1)
            .min(self.points - 4);
        let t = position - first as f64;
        // Lagrange basis on nodes 0, 1, 2, 3 at t.
        let weights = [
            -(t - 1.0) * (t - 2.0) * (t - 3.0) / 6.0,
            t * (t - 2.0) * (t - 3.0) / 2.0,
            -t * (t - 1.0) * (t - 3.0) / 2.0,
            t * (t - 1.0) * (t - 2.0) / 6.0,
        ];
        (first, weights, clamped)
    }
}

/// A grid lookup.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridValue {
    /// Per share.
    pub value: f64,
    /// The spot was outside the grid and was moved to its edge.
    pub spot_clamped: bool,
    /// The vol was outside the grid and was moved to its edge.
    pub vol_clamped: bool,
    /// More days were left than the grid holds; the longest were used.
    pub days_clamped: bool,
}

impl GridValue {
    /// Whether any part of the query was moved to the grid's edge.
    pub fn clamped(&self) -> bool {
        self.spot_clamped || self.vol_clamped || self.days_clamped
    }
}

/// One option's values per share over days left × vol × spot.
#[derive(Debug, Clone, PartialEq)]
pub struct LegGrid {
    right: Right,
    strike: f64,
    days: u32,
    spot: LogAxis,
    vol: LogAxis,
    /// Indexed by (days left − 1, vol node, spot node), spot fastest.
    values: Vec<f64>,
}

impl LegGrid {
    /// Prices `right` at `strike` with `days` to expiry today at every
    /// node, through `pricer`. The rate at d days left is `rates.rate(d)`;
    /// the carry yield is the leg's, fixed.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        right: Right,
        style: ExerciseStyle,
        strike: f64,
        days: u32,
        rates: &RateCurve,
        carry_yield: f64,
        spec: &GridSpec,
        pricer: &impl Pricer,
    ) -> Result<Self, PriceGridError> {
        if days == 0 {
            return Err(PriceGridError::Expired);
        }
        let spot = LogAxis::new(spec.spot_low, spec.spot_high, spec.spot_points)?;
        let vol = LogAxis::new(spec.vol_low, spec.vol_high, spec.vol_points)?;
        let spots: Vec<f64> = (0..spot.points).map(|i| spot.node(i)).collect();
        let vols: Vec<f64> = (0..vol.points).map(|j| vol.node(j)).collect();
        let mut values = Vec::with_capacity(days as usize * vols.len() * spots.len());
        for left in 1..=days {
            let terms = OptionTerms {
                right,
                style,
                strike,
                years: f64::from(left) / DAYS_PER_YEAR,
            };
            let rate = rates.rate(f64::from(left));
            for &v in &vols {
                for &s in &spots {
                    let point = MarketPoint {
                        spot: s,
                        rate,
                        carry_yield,
                        vol: v,
                    };
                    values.push(pricer.value(&terms, &point));
                }
            }
        }
        if values.iter().any(|v| !v.is_finite()) {
            return Err(PriceGridError::BadValue);
        }
        Ok(Self {
            right,
            strike,
            days,
            spot,
            vol,
            values,
        })
    }

    /// The most days left the grid holds: the days to expiry it was built
    /// for.
    pub fn days(&self) -> u32 {
        self.days
    }

    /// The spot nodes, ascending.
    pub fn spots(&self) -> Vec<f64> {
        (0..self.spot.points).map(|i| self.spot.node(i)).collect()
    }

    /// The vol nodes, ascending.
    pub fn vols(&self) -> Vec<f64> {
        (0..self.vol.points).map(|j| self.vol.node(j)).collect()
    }

    /// The stored value at `days_left` (1 to [`Self::days`]), vol node `j`
    /// and spot node `i`.
    pub fn node(&self, days_left: u32, j: usize, i: usize) -> f64 {
        self.values[self.index(days_left, j, i)]
    }

    /// Bytes of values held.
    pub fn bytes(&self) -> usize {
        self.values.len() * std::mem::size_of::<f64>()
    }

    fn index(&self, days_left: u32, j: usize, i: usize) -> usize {
        ((days_left as usize - 1) * self.vol.points + j) * self.spot.points + i
    }

    /// The value per share with `days_left` to expiry, the underlying at
    /// `spot` and the option's vol at `vol`. At 0 days it is the payoff.
    pub fn value(&self, spot: f64, days_left: u32, vol: f64) -> GridValue {
        let days_clamped = days_left > self.days;
        if days_left == 0 {
            let payoff = match self.right {
                Right::Call => (spot - self.strike).max(0.0),
                Right::Put => (self.strike - spot).max(0.0),
            };
            return GridValue {
                value: payoff,
                spot_clamped: false,
                vol_clamped: false,
                days_clamped,
            };
        }
        let left = days_left.min(self.days);
        let (i0, wx, spot_clamped) = self.spot.stencil(spot);
        let (j0, wv, vol_clamped) = self.vol.stencil(vol);
        let mut value = 0.0;
        for (dj, w_vol) in wv.iter().enumerate() {
            let row = self.index(left, j0 + dj, i0);
            let along: f64 = wx
                .iter()
                .zip(&self.values[row..row + 4])
                .map(|(w, v)| w * v)
                .sum();
            value += w_vol * along;
        }
        GridValue {
            value,
            spot_clamped,
            vol_clamped,
            days_clamped,
        }
    }

    /// The spot range covered.
    pub fn spot_range(&self) -> (f64, f64) {
        (self.spot.low(), self.spot.high())
    }

    /// The vol range covered.
    pub fn vol_range(&self) -> (f64, f64) {
        (self.vol.low(), self.vol.high())
    }
}
