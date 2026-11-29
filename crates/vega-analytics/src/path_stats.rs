//! Statistics from simulated paths: probability of profit, expected value,
//! CVaR and touch probability, each with its Monte Carlo standard error
//! (docs/DESIGN.md section 7, "Paths, P50 and touch").
//!
//! A position is valued on each path through M3-07's per-leg grids
//! ([`GridPosition`]), so a simulation costs table lookups, not pricer
//! calls. Every sum runs in path order, so a seed always gives the same
//! numbers.
//!
//! **Touch.** A path simulated at daily steps can cross a barrier between
//! two steps and come back. Under a lognormal step with known vol the
//! chance of that is exact (the Brownian bridge): from x to y, both short
//! of barrier B, it is exp(−2·ln(B/x)·ln(B/y) / (σ²Δt)). Each path
//! contributes its probability of having touched, one minus the product of
//! its steps' chances of not touching, so the estimate is of continuous
//! monitoring with no discretisation bias.

use vega_domain::{Expiry, Instrument, Money, NaiveDate, Strategy};
use vega_quant::paths::{Paths, Summary};
use vega_quant::rates::RateCurve;

use crate::forward::CarryCurve;
use crate::price_grid::{GridSpec, LegGrid, PriceGridError};
use crate::pricer::Pricer;

/// Why statistics cannot be computed.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum PathStatsError {
    #[error("statistics need at least two outcomes, all finite")]
    BadOutcomes,
    #[error("a tail level must lie strictly between 0 and 1")]
    BadLevel,
    #[error("the barrier and vol must be positive and finite")]
    BadBarrier,
    #[error("the entry cost, spot and vol must be finite, spot and vol positive")]
    BadMarket,
    #[error("the horizon must lie from the as-of date to the first expiry")]
    BadHorizon,
    #[error(transparent)]
    Grid(#[from] PriceGridError),
}

/// A Monte Carlo estimate and its standard error.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    pub value: f64,
    pub error: f64,
}

impl Estimate {
    /// The sample mean of `values` and its standard error.
    pub fn mean(values: impl Iterator<Item = f64> + Clone) -> Self {
        let summary = Summary::of(values);
        Self {
            value: summary.mean,
            error: summary.mean_error(),
        }
    }

    /// The share of `events` that are true, with error √(p(1 − p)/n).
    pub fn share(events: impl Iterator<Item = bool>) -> Self {
        let (n, hits) = events.fold((0usize, 0usize), |(n, h), e| (n + 1, h + usize::from(e)));
        let p = hits as f64 / n as f64;
        Self {
            value: p,
            error: (p * (1.0 - p) / n as f64).sqrt(),
        }
    }

    /// How many standard errors `self` lies from `truth`.
    pub fn errors_from(&self, truth: f64) -> f64 {
        (self.value - truth) / self.error
    }
}

/// Profit and loss in dollars, one per path, in path order.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcomes {
    pnl: Vec<f64>,
}

impl Outcomes {
    pub fn new(pnl: Vec<f64>) -> Result<Self, PathStatsError> {
        if pnl.len() < 2 || pnl.iter().any(|v| !v.is_finite()) {
            return Err(PathStatsError::BadOutcomes);
        }
        Ok(Self { pnl })
    }

    pub fn values(&self) -> &[f64] {
        &self.pnl
    }

    /// The share of paths that end with a profit, strictly above zero.
    pub fn probability_of_profit(&self) -> Estimate {
        Estimate::share(self.pnl.iter().map(|v| *v > 0.0))
    }

    /// The mean profit and loss.
    pub fn expected_value(&self) -> Estimate {
        Estimate::mean(self.pnl.iter().copied())
    }

    /// The worst share 1 − `level` of outcomes, ascending: the ⌈(1 −
    /// level)·n⌉ smallest.
    fn tail(&self, level: f64) -> Result<Vec<f64>, PathStatsError> {
        if !(level > 0.0 && level < 1.0) {
            return Err(PathStatsError::BadLevel);
        }
        let mut sorted = self.pnl.clone();
        sorted.sort_by(f64::total_cmp);
        let k = (((1.0 - level) * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
        sorted.truncate(k);
        Ok(sorted)
    }

    /// Value at risk at `level` (0.95 for 95%), as profit and loss: the
    /// best outcome among the worst 1 − `level` of paths.
    pub fn value_at_risk(&self, level: f64) -> Result<f64, PathStatsError> {
        Ok(*self.tail(level)?.last().expect("a tail holds a path"))
    }

    /// CVaR (expected shortfall) at `level`, as profit and loss: the mean
    /// of the worst 1 − `level` of paths, negative for a loss.
    ///
    /// Its standard error is the asymptotic one,
    /// √([Var(tail) + level·(CVaR − VaR)²] / (n·(1 − level))).
    pub fn cvar(&self, level: f64) -> Result<Estimate, PathStatsError> {
        let tail = self.tail(level)?;
        let k = tail.len() as f64;
        let es = tail.iter().sum::<f64>() / k;
        let var = tail[tail.len() - 1];
        let spread = tail.iter().map(|v| (v - es) * (v - es)).sum::<f64>() / k;
        let q = 1.0 - level;
        let n = self.pnl.len() as f64;
        Ok(Estimate {
            value: es,
            error: ((spread + level * (es - var) * (es - var)) / (n * q)).sqrt(),
        })
    }
}

/// The probability each path touches `barrier` at any time, not only at a
/// step, given the paths' lognormal `vol` per √year. A barrier above the
/// start is touched from below, one below it from above.
pub fn touch_probability(
    paths: &Paths,
    barrier: f64,
    vol: f64,
) -> Result<Estimate, PathStatsError> {
    if !(barrier.is_finite() && barrier > 0.0 && vol.is_finite() && vol > 0.0) {
        return Err(PathStatsError::BadBarrier);
    }
    let variance = vol * vol * paths.spec().dt();
    let per_path = (0..paths.len()).map(|i| {
        let path = paths.path(i);
        let up = barrier >= path[0];
        let beyond = |x: f64| if up { x >= barrier } else { x <= barrier };
        let mut untouched = 1.0;
        for step in path.windows(2) {
            let (x, y) = (step[0], step[1]);
            if beyond(x) || beyond(y) {
                return 1.0;
            }
            let crossing = (-2.0 * (barrier / x).ln() * (barrier / y).ln() / variance).exp();
            untouched *= 1.0 - crossing;
        }
        1.0 - untouched
    });
    Ok(Estimate::mean(per_path.collect::<Vec<_>>().into_iter()))
}

/// One leg as [`GridPosition`] values it.
#[derive(Debug, Clone, PartialEq)]
enum GridLeg {
    Shares {
        size: f64,
    },
    Option {
        expiry: Expiry,
        /// Signed quantity times multiplier.
        size: f64,
        grid: LegGrid,
    },
}

/// A strategy valued from per-leg price grids, at any spot, date and vol
/// up to its first expiry.
#[derive(Debug, Clone, PartialEq)]
pub struct GridPosition {
    as_of: NaiveDate,
    cost: f64,
    first_expiry: Option<Expiry>,
    legs: Vec<GridLeg>,
}

/// Profit and loss from a grid lookup.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridPnl {
    /// Dollars.
    pub pnl: f64,
    /// Some leg's lookup was outside its grid and moved to the edge.
    pub clamped: bool,
}

impl GridPosition {
    /// Builds a grid for each option leg with the standard spec around
    /// `spot` at `vol`. `cost` is the net amount paid to enter, negative
    /// for a credit. Each leg's carry is the curve's at its expiry.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        strategy: &Strategy,
        cost: Money,
        as_of: NaiveDate,
        spot: f64,
        rates: &RateCurve,
        carry: &CarryCurve,
        vol: f64,
        pricer: &impl Pricer,
    ) -> Result<Self, PathStatsError> {
        let cost = cost.as_f64();
        if !(cost.is_finite() && spot.is_finite() && spot > 0.0 && vol.is_finite() && vol > 0.0) {
            return Err(PathStatsError::BadMarket);
        }
        let legs = strategy
            .legs()
            .iter()
            .map(|leg| {
                let size =
                    f64::from(leg.quantity.get()) * f64::from(leg.instrument.multiplier().get());
                Ok(match &leg.instrument {
                    Instrument::Shares(_) => GridLeg::Shares { size },
                    Instrument::Option(c) => {
                        let days = c.expiry.days_from(as_of);
                        let days = u32::try_from(days).map_err(|_| PathStatsError::BadHorizon)?;
                        let grid = LegGrid::build(
                            c.right,
                            c.style,
                            c.strike.as_f64(),
                            days,
                            rates,
                            carry.at(f64::from(days)),
                            &GridSpec::around(spot, vol, days),
                            pricer,
                        )?;
                        GridLeg::Option {
                            expiry: c.expiry,
                            size,
                            grid,
                        }
                    }
                })
            })
            .collect::<Result<_, PathStatsError>>()?;
        Ok(Self {
            as_of,
            cost,
            first_expiry: strategy.expiries().first().copied(),
            legs,
        })
    }

    /// Profit and loss on `date` with the underlying at `spot` and every
    /// live option at `vol`. `date` runs from the as-of date to the first
    /// expiry, on which an expiring option is worth its payoff.
    pub fn pnl_at(&self, spot: f64, date: NaiveDate, vol: f64) -> Result<GridPnl, PathStatsError> {
        if date < self.as_of || self.first_expiry.is_some_and(|e| date > e.date()) {
            return Err(PathStatsError::BadHorizon);
        }
        let mut value = 0.0;
        let mut clamped = false;
        for leg in &self.legs {
            match leg {
                GridLeg::Shares { size } => value += size * spot,
                GridLeg::Option { expiry, size, grid } => {
                    let left = u32::try_from(expiry.days_from(date))
                        .expect("no leg expires before the first expiry");
                    let looked_up = grid.value(spot, left, vol);
                    clamped |= looked_up.clamped();
                    value += size * looked_up.value;
                }
            }
        }
        Ok(GridPnl {
            pnl: value - self.cost,
            clamped,
        })
    }

    /// Each path's profit and loss on `date` from its terminal value, with
    /// the number of paths whose lookup was clamped.
    pub fn outcomes(
        &self,
        terminal: impl Iterator<Item = f64>,
        date: NaiveDate,
        vol: f64,
    ) -> Result<(Outcomes, usize), PathStatsError> {
        let mut clamped = 0;
        let mut pnl = Vec::new();
        for spot in terminal {
            let at = self.pnl_at(spot, date, vol)?;
            clamped += usize::from(at.clamped);
            pnl.push(at.pnl);
        }
        Ok((Outcomes::new(pnl)?, clamped))
    }
}
