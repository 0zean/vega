//! The lognormal distribution of a price at one future date, centred on the
//! forward: the risk-neutral terminal distribution of Black-Scholes.

use crate::normal;

/// Why a lognormal cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LognormalError {
    #[error("the forward must be positive and finite")]
    InvalidForward,
    #[error("volatility and time must be positive and finite")]
    NoSpread,
}

/// A price whose logarithm is normal, with mean equal to `forward`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lognormal {
    forward: f64,
    /// Standard deviation of the log price: vol × √years.
    sd: f64,
}

impl Lognormal {
    pub fn new(forward: f64, vol: f64, years: f64) -> Result<Self, LognormalError> {
        if !(forward.is_finite() && forward > 0.0) {
            return Err(LognormalError::InvalidForward);
        }
        let sd = vol * years.sqrt();
        if !(sd.is_finite() && sd > 0.0) {
            return Err(LognormalError::NoSpread);
        }
        Ok(Self { forward, sd })
    }

    pub fn forward(&self) -> f64 {
        self.forward
    }

    /// Probability the price ends at or below `level`.
    pub fn prob_below(&self, level: f64) -> f64 {
        if level <= 0.0 {
            return 0.0;
        }
        normal::cdf(((level / self.forward).ln() + 0.5 * self.sd * self.sd) / self.sd)
    }

    /// Probability the price ends above `level`. Computed directly rather
    /// than as `1 - prob_below`, so a small upper tail keeps its precision.
    pub fn prob_above(&self, level: f64) -> f64 {
        if level <= 0.0 {
            return 1.0;
        }
        normal::cdf(((self.forward / level).ln() - 0.5 * self.sd * self.sd) / self.sd)
    }

    /// Probability density at `level`, per $1 of price. Zero at or below zero.
    pub fn density(&self, level: f64) -> f64 {
        if level <= 0.0 {
            return 0.0;
        }
        let z = ((level / self.forward).ln() + 0.5 * self.sd * self.sd) / self.sd;
        normal::pdf(z) / (level * self.sd)
    }

    /// The price below which the outcome falls with probability `p`.
    pub fn quantile(&self, p: f64) -> f64 {
        self.at_z(normal::inv_cdf(p))
    }

    pub fn median(&self) -> f64 {
        self.at_z(0.0)
    }

    /// The prices one standard deviation of log price below and above the
    /// median: the 15.87th and 84.13th percentiles.
    pub fn sigma_lines(&self) -> (f64, f64) {
        (self.at_z(-1.0), self.at_z(1.0))
    }

    /// The price `z` standard deviations of log price from the median: a
    /// standard normal draw `z` becomes a draw of the price.
    pub fn at_z(&self, z: f64) -> f64 {
        self.forward * (-0.5 * self.sd * self.sd + z * self.sd).exp()
    }

    /// Standard deviation of the log price: vol × √years.
    pub fn log_sd(&self) -> f64 {
        self.sd
    }
}
