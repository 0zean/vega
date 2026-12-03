//! P50 and managed exits: the chance a position reaches a profit target at
//! some daily close before the horizon (docs/DESIGN.md section 7, "Paths,
//! P50 and touch").
//!
//! **Managed mode** ([`managed`]) walks each simulated path one calendar
//! day at a time, from the as-of date's next close to the horizon's,
//! valuing the position through its M3-07 grids at that close's spot and
//! vol, net of the cost of closing it. The path ends at the first close
//! where any exit rule fires: the profit target, the stop, or the time
//! exit. It counts towards P(target) only when the target fired first.
//!
//! **Comparable mode** ([`comparable`]) is managed mode with what tastytrade
//! is generally described as using (their method is not published): GBM
//! at the rate, the entry vol held constant, a target of half the max
//! profit, no stop, no time exit and no exit cost.
//!
//! Both are monotone path by path: a higher target, a tighter stop, an
//! earlier time exit or a larger exit cost can only bring the target
//! later or an exit sooner, so none of them can raise P(target).

use vega_domain::{NaiveDate, Stat, TimeDelta};
use vega_quant::paths::{Gbm, PathSpec, Paths, simulate};

use crate::path_stats::{Estimate, GridPnl, GridPosition, LegVols, PathStatsError};
use crate::payoff::Extreme;

/// Reason code: the max profit is unbounded, so a share of it is no target.
pub const UNBOUNDED_PROFIT: &str = "unbounded_profit";
/// Reason code: the max profit is a model-dependent range, not one amount.
pub const MODEL_DEPENDENT_PROFIT: &str = "model_dependent_profit";

/// Why the odds cannot be computed.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum P50Error {
    #[error("paths must step once per calendar day from the as-of date to the horizon")]
    PathsDoNotMatchHorizon,
    #[error("the stop and the exit cost must be finite and not negative")]
    BadRule,
    #[error(transparent)]
    Position(#[from] PathStatsError),
    #[error(transparent)]
    Paths(#[from] vega_quant::paths::PathError),
}

/// A profit target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    /// A share of max profit: 0.5 is P50's.
    ShareOfMaxProfit(f64),
    /// Profit and loss in dollars.
    Dollars(f64),
}

impl Target {
    /// The target in dollars, given the position's max profit.
    pub fn dollars(&self, max_profit: &Extreme) -> Stat<f64> {
        match (*self, max_profit) {
            (Self::Dollars(amount), _) => Stat::Value(amount),
            (Self::ShareOfMaxProfit(share), Extreme::Bounded { amount, .. }) => {
                Stat::Value(share * amount.as_f64())
            }
            (Self::ShareOfMaxProfit(_), Extreme::Unbounded) => Stat::unavailable(UNBOUNDED_PROFIT),
            (Self::ShareOfMaxProfit(_), Extreme::ModelDependent { .. }) => {
                Stat::unavailable(MODEL_DEPENDENT_PROFIT)
            }
        }
    }
}

/// When a managed position is closed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExitRules {
    pub target: Target,
    /// Close when the loss, net of the exit cost, reaches this many dollars.
    pub stop_loss: Option<f64>,
    /// Close after this many calendar days at the latest.
    pub time_exit: Option<u32>,
    /// Dollars it costs to close at a realistic fill, taken off every
    /// close's profit and loss.
    pub exit_cost: f64,
}

impl ExitRules {
    /// P50's rules: half the max profit, nothing else.
    pub const P50: Self = Self {
        target: Target::ShareOfMaxProfit(0.5),
        stop_loss: None,
        time_exit: None,
        exit_cost: 0.0,
    };
}

/// Each path's vol for the position's live options at each close.
pub trait PathVols {
    fn vol(&self, path: usize, day: u32) -> f64;
}

/// One vol for every path and day.
impl PathVols for f64 {
    fn vol(&self, _: usize, _: u32) -> f64 {
        *self
    }
}

/// How the simulated paths ended.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetOdds {
    /// The share of paths that reached the target before any other exit.
    pub probability: Estimate,
    pub hits: usize,
    pub paths: usize,
    /// The median of the days to target among paths that reached it (the
    /// lower one of an even count).
    pub median_days: Option<u32>,
    /// Paths stopped out.
    pub stopped: usize,
    /// Lookups outside a leg's grid, summed over paths and closes.
    pub clamped: usize,
}

/// How each simulated path ended, in path order.
#[derive(Debug, Clone, PartialEq)]
pub struct Exits {
    /// The close, in days from the as-of date, at which a path reached the
    /// target before any other exit; `None` where it did not.
    pub target_day: Vec<Option<u32>>,
    /// Paths stopped out.
    pub stopped: usize,
    /// Lookups outside a leg's grid, summed over paths and closes.
    pub clamped: usize,
}

impl Exits {
    /// Whether each path reached the target, in path order.
    pub fn reached(&self) -> Vec<bool> {
        self.target_day.iter().map(Option::is_some).collect()
    }

    /// The odds with every path counted equally.
    pub fn odds(&self) -> TargetOdds {
        let mut hit_days: Vec<u32> = self.target_day.iter().flatten().copied().collect();
        let hits = hit_days.len();
        hit_days.sort_unstable();
        let median_days = (!hit_days.is_empty()).then(|| hit_days[hit_days.len().div_ceil(2) - 1]);
        let paths = self.target_day.len();
        TargetOdds {
            probability: Estimate::share((0..paths).map(|i| i < hits)),
            hits,
            paths,
            median_days,
            stopped: self.stopped,
            clamped: self.clamped,
        }
    }
}

/// P(target before stop or time exit) on `paths`, whose step d is the
/// close d calendar days after `as_of`; the last step is `horizon`'s.
pub fn managed(
    position: &GridPosition,
    paths: &Paths,
    as_of: NaiveDate,
    horizon: NaiveDate,
    vols: &impl PathVols,
    rules: &ExitRules,
    max_profit: &Extreme,
) -> Result<Stat<TargetOdds>, P50Error> {
    let exits = walk(
        paths,
        as_of,
        horizon,
        rules,
        max_profit,
        |i, day, spot, date| position.pnl_at(spot, date, vols.vol(i, day)),
    )?;
    Ok(exits.map(|e| e.odds()))
}

/// [`managed`] with each leg at the vol `vols` gives it at each close's
/// spot and date, such as a `VolDynamics`'s, and every path's own exit
/// returned so the paths can be weighted.
pub fn exits(
    position: &GridPosition,
    paths: &Paths,
    as_of: NaiveDate,
    horizon: NaiveDate,
    vols: &impl LegVols,
    rules: &ExitRules,
    max_profit: &Extreme,
) -> Result<Stat<Exits>, P50Error> {
    walk(
        paths,
        as_of,
        horizon,
        rules,
        max_profit,
        |_, _, spot, date| position.pnl_with(spot, date, vols),
    )
}

/// Walks each path a close at a time to its first exit. `pnl(path, day,
/// spot, date)` is the position's profit and loss at that close.
fn walk(
    paths: &Paths,
    as_of: NaiveDate,
    horizon: NaiveDate,
    rules: &ExitRules,
    max_profit: &Extreme,
    pnl: impl Fn(usize, u32, f64, NaiveDate) -> Result<GridPnl, PathStatsError>,
) -> Result<Stat<Exits>, P50Error> {
    let days = (horizon - as_of).num_days();
    if days < 1 || paths.spec().steps as i64 != days {
        return Err(P50Error::PathsDoNotMatchHorizon);
    }
    let stop_ok = rules.stop_loss.is_none_or(|s| s.is_finite() && s >= 0.0);
    if !(stop_ok && rules.exit_cost.is_finite() && rules.exit_cost >= 0.0) {
        return Err(P50Error::BadRule);
    }
    let target = match rules.target.dollars(max_profit) {
        Stat::Value(target) => target,
        Stat::Unavailable(reason) => return Ok(Stat::Unavailable(reason)),
    };
    let last = rules.time_exit.map_or(days as u32, |t| t.min(days as u32));
    let dates: Vec<NaiveDate> = (0..=last)
        .map(|day| as_of + TimeDelta::days(i64::from(day)))
        .collect();
    let (mut target_day, mut stopped, mut clamped) = (vec![None; paths.len()], 0, 0);
    for (i, reached) in target_day.iter_mut().enumerate() {
        let path = paths.path(i);
        for day in 1..=last {
            let at = pnl(i, day, path[day as usize], dates[day as usize])?;
            clamped += usize::from(at.clamped);
            let net = at.pnl - rules.exit_cost;
            if net >= target {
                *reached = Some(day);
                break;
            }
            if rules.stop_loss.is_some_and(|s| net <= -s) {
                stopped += 1;
                break;
            }
        }
    }
    Ok(Stat::Value(Exits {
        target_day,
        stopped,
        clamped,
    }))
}

/// The market comparable mode simulates in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComparableMarket {
    pub spot: f64,
    /// The GBM drift per year: the rate less any carry yield.
    pub drift: f64,
    /// The entry vol, held constant on every path.
    pub vol: f64,
}

/// The GBM paths comparable mode uses: one step per calendar day.
pub fn comparable_paths(
    market: &ComparableMarket,
    days: u32,
    paths: usize,
    seed: u64,
    threads: usize,
) -> Result<Paths, P50Error> {
    let spec = PathSpec {
        paths,
        steps: days as usize,
        years: f64::from(days) / 365.0,
        seed,
        antithetic: false,
    };
    let gbm = Gbm {
        spot: market.spot,
        drift: market.drift,
        vol: market.vol,
    };
    Ok(simulate(&gbm, &spec, threads)?)
}

/// P50 as other platforms show it: GBM, constant vol, half the max
/// profit, no other exit.
#[allow(clippy::too_many_arguments)]
pub fn comparable(
    position: &GridPosition,
    market: &ComparableMarket,
    as_of: NaiveDate,
    horizon: NaiveDate,
    max_profit: &Extreme,
    paths: usize,
    seed: u64,
    threads: usize,
) -> Result<Stat<TargetOdds>, P50Error> {
    let days = u32::try_from((horizon - as_of).num_days())
        .map_err(|_| P50Error::PathsDoNotMatchHorizon)?;
    let simulated = comparable_paths(market, days, paths, seed, threads)?;
    managed(
        position,
        &simulated,
        as_of,
        horizon,
        &market.vol,
        &ExitRules::P50,
        max_profit,
    )
}
