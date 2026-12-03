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
//!
//! **Vols along a path.** A lookup takes each live option's vol from a
//! [`LegVols`]: one number for every leg, or through [`DynamicVols`] the
//! vol a `VolDynamics` gives that contract at that spot and date, as the
//! risk profile values it. [`GridPosition::on_market`] builds each leg's
//! grid wide enough in vol for the dynamics it is to be read with.

use vega_domain::{Expiry, Instrument, Money, NaiveDate, Strategy, TimeDelta};
use vega_quant::paths::{Gbm, PathSpec, Summary, simulate};
pub use vega_quant::paths::{PathError, Paths};
use vega_quant::rates::RateCurve;

use crate::dynamics::{ImpliedVols, MIN_VOL, StickyStrike, VolDynamics, VolQuery, days_from_now};
use crate::forward::CarryCurve;
use crate::multi_expiry::SurfaceMarket;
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
    Ok(Estimate::mean(
        touch_by_path(paths, barrier, vol)?.into_iter(),
    ))
}

/// Each path's probability of having touched `barrier`, in path order:
/// what [`touch_probability`] averages, kept apart so the paths can be
/// weighted.
pub fn touch_by_path(paths: &Paths, barrier: f64, vol: f64) -> Result<Vec<f64>, PathStatsError> {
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
    Ok(per_path.collect())
}

/// L0's own paths: geometric Brownian motion from `spot` over `years`, in
/// `days` equal steps, one per calendar day to the horizon. Their terminal
/// prices are lognormal about the forward `spot`·e^(`drift`·`years`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DailyGbm {
    pub spot: f64,
    /// Per year: the rate less the carry yield.
    pub drift: f64,
    pub vol: f64,
    pub days: u32,
    pub years: f64,
}

impl DailyGbm {
    /// `paths` paths from `seed`, the same on any number of threads.
    pub fn simulate(&self, paths: usize, seed: u64, threads: usize) -> Result<Paths, PathError> {
        let spec = PathSpec {
            paths,
            steps: self.days as usize,
            years: self.years,
            seed,
            antithetic: false,
        };
        let gbm = Gbm {
            spot: self.spot,
            drift: self.drift,
            vol: self.vol,
        };
        simulate(&gbm, &spec, threads)
    }
}

/// The vol each live option carries at a lookup.
pub trait LegVols {
    /// The vol of the option at `strike` expiring at `expiry`, with the
    /// underlying at `spot` on `date`.
    fn vol(&self, strike: f64, expiry: Expiry, spot: f64, date: NaiveDate) -> f64;
}

/// One vol for every leg, spot and date.
impl LegVols for f64 {
    fn vol(&self, _: f64, _: Expiry, _: f64, _: NaiveDate) -> f64 {
        *self
    }
}

/// Each leg at the vol `dynamics` gives it from today's `vols`: what the
/// multi-expiry profile values a surviving leg at.
#[derive(Clone, Copy)]
pub struct DynamicVols<'a> {
    pub vols: &'a dyn ImpliedVols,
    pub dynamics: &'a dyn VolDynamics,
}

impl LegVols for DynamicVols<'_> {
    fn vol(&self, strike: f64, expiry: Expiry, spot: f64, date: NaiveDate) -> f64 {
        let query = VolQuery {
            strike,
            expiry,
            spot,
            at: date,
        };
        self.dynamics.vol(&query, self.vols).vol.max(MIN_VOL)
    }
}

/// One leg as [`GridPosition`] values it.
#[derive(Debug, Clone, PartialEq)]
enum GridLeg {
    Shares {
        size: f64,
    },
    Option {
        strike: f64,
        expiry: Expiry,
        /// Signed quantity times multiplier.
        size: f64,
        grid: LegGrid,
    },
}

/// Spots a leg's vol is sampled at, across the reach of the paths, to
/// size its grid's vol axis.
const VOL_PROBES: usize = 9;
/// Vol nodes are this many times closer than the standard spec's: a vol
/// that moves along a path is read between nodes, where the standard
/// spacing is out by more than a cent on a position.
const VOL_REFINEMENT: f64 = 2.0;
/// The most vol nodes a leg's grid is given, however far its vol moves.
const MAX_VOL_POINTS: usize = 81;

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
                            strike: c.strike.as_f64(),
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

    /// Builds each option leg's grid on `market`, to be read with its
    /// dynamics through [`DynamicVols`] on paths of vol `path_vol` from
    /// today to the first expiry.
    ///
    /// The spot axis spans what such paths reach: ±4.5 standard deviations
    /// of log price over the days to the first expiry. Each leg's vol axis
    /// spans the vols the dynamics give that leg across those spots, today
    /// and at the first expiry, and its sticky-strike vol, widened by the
    /// standard factor either side, with nodes at half the standard spec's
    /// spacing. Rates and each leg's carry are the profile's.
    pub fn on_market(
        strategy: &Strategy,
        cost: Money,
        market: &SurfaceMarket<'_>,
        path_vol: f64,
        pricer: &impl Pricer,
    ) -> Result<Self, PathStatsError> {
        let (as_of, spot) = (market.vols.today(), market.vols.spot());
        let cost = cost.as_f64();
        let sound = |x: f64| x.is_finite() && x > 0.0;
        if !(cost.is_finite() && sound(spot) && sound(path_vol)) {
            return Err(PathStatsError::BadMarket);
        }
        let first_expiry = strategy.expiries().first().copied();
        let horizon = first_expiry.map_or(as_of, |e| e.date());
        let reach_days = u32::try_from((horizon - as_of).num_days())
            .map_err(|_| PathStatsError::BadHorizon)?
            .max(1);
        let reach = GridSpec::around(spot, path_vol, reach_days);
        let probes: Vec<f64> = (0..VOL_PROBES)
            .map(|i| {
                let t = i as f64 / (VOL_PROBES - 1) as f64;
                reach.spot_low * (reach.spot_high / reach.spot_low).powf(t)
            })
            .collect();
        let vol_step =
            2.0 * GridSpec::VOL_FACTOR.ln() / (GridSpec::VOL_POINTS - 1) as f64 / VOL_REFINEMENT;
        let legs = strategy
            .legs()
            .iter()
            .map(|leg| {
                let size =
                    f64::from(leg.quantity.get()) * f64::from(leg.instrument.multiplier().get());
                Ok(match &leg.instrument {
                    Instrument::Shares(_) => GridLeg::Shares { size },
                    Instrument::Option(c) => {
                        let strike = c.strike.as_f64();
                        let days = u32::try_from(c.expiry.days_from(as_of))
                            .map_err(|_| PathStatsError::BadHorizon)?;
                        let at = |dynamics: &dyn VolDynamics, spot: f64, date: NaiveDate| {
                            DynamicVols {
                                vols: market.vols,
                                dynamics,
                            }
                            .vol(strike, c.expiry, spot, date)
                        };
                        let sticky = at(&StickyStrike, spot, as_of);
                        let (mut low, mut high) = (sticky, sticky);
                        for date in [as_of, horizon] {
                            for &probe in &probes {
                                let vol = at(market.dynamics, probe, date);
                                low = low.min(vol);
                                high = high.max(vol);
                            }
                        }
                        let (vol_low, vol_high) =
                            (low / GridSpec::VOL_FACTOR, high * GridSpec::VOL_FACTOR);
                        let steps = ((vol_high / vol_low).ln() / vol_step).ceil() as usize;
                        let spec = GridSpec {
                            vol_low,
                            vol_high,
                            vol_points: (steps + 1).min(MAX_VOL_POINTS),
                            ..reach
                        };
                        let grid = LegGrid::build(
                            c.right,
                            c.style,
                            strike,
                            days,
                            market.rates,
                            market.carry.at(days_from_now(c.expiry, market.vols)),
                            &spec,
                            pricer,
                        )?;
                        GridLeg::Option {
                            strike,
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
            first_expiry,
            legs,
        })
    }

    /// The date `day` calendar days after the as-of date.
    pub fn date_after(&self, day: u32) -> NaiveDate {
        self.as_of + TimeDelta::days(i64::from(day))
    }

    /// Profit and loss on `date` with the underlying at `spot` and every
    /// live option at `vol`. `date` runs from the as-of date to the first
    /// expiry, on which an expiring option is worth its payoff.
    pub fn pnl_at(&self, spot: f64, date: NaiveDate, vol: f64) -> Result<GridPnl, PathStatsError> {
        self.pnl_with(spot, date, &vol)
    }

    /// [`Self::pnl_at`] with each live option at the vol `vols` gives it.
    pub fn pnl_with(
        &self,
        spot: f64,
        date: NaiveDate,
        vols: &impl LegVols,
    ) -> Result<GridPnl, PathStatsError> {
        if date < self.as_of || self.first_expiry.is_some_and(|e| date > e.date()) {
            return Err(PathStatsError::BadHorizon);
        }
        let mut value = 0.0;
        let mut clamped = false;
        for leg in &self.legs {
            match leg {
                GridLeg::Shares { size } => value += size * spot,
                GridLeg::Option {
                    strike,
                    expiry,
                    size,
                    grid,
                } => {
                    let left = u32::try_from(expiry.days_from(date))
                        .expect("no leg expires before the first expiry");
                    // An option expiring on `date` is its payoff: no vol.
                    let vol = if left == 0 {
                        MIN_VOL
                    } else {
                        vols.vol(*strike, *expiry, spot, date)
                    };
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
        self.outcomes_with(terminal, date, &vol)
    }

    /// [`Self::outcomes`] with each live option at the vol `vols` gives it.
    pub fn outcomes_with(
        &self,
        terminal: impl Iterator<Item = f64>,
        date: NaiveDate,
        vols: &impl LegVols,
    ) -> Result<(Outcomes, usize), PathStatsError> {
        let mut clamped = 0;
        let mut pnl = Vec::new();
        for spot in terminal {
            let at = self.pnl_with(spot, date, vols)?;
            clamped += usize::from(at.clamped);
            pnl.push(at.pnl);
        }
        Ok((Outcomes::new(pnl)?, clamped))
    }
}
