//! Path statistics for an analysis: expected value, CVaR, touch, P50 and
//! P(target) from simulated paths (docs/DESIGN.md sections 6.5 and 7,
//! "Paths, P50 and touch").
//!
//! Like the analysis it is a pure function of a request and a chain. It
//! takes longer, so it is asked for apart from the curves and answers
//! after them.
//!
//! **Paths.** One step per calendar day from the chain's date to the first
//! expiry, GBM at the analysis vol with the forward's drift: L0's own
//! paths. Under any other level the same paths are weighted so that their
//! terminal prices follow the chosen distribution (M3-10); when that
//! leaves an effective sample under a tenth of the paths, the weighted
//! figures are withheld as [`LOW_EFFECTIVE_SAMPLE`].
//!
//! **Valuation.** Along a path each leg is valued from its price grid at
//! the vol the chosen `VolDynamics` gives that contract at that close's
//! spot and date, on the market the analysis prices on: the chain's own
//! model and the American pricer when the request has one, the stated
//! flat vol and Black-76 otherwise.
//!
//! **What is weighted.** POP, expected value, CVaR, touch and P(target)
//! are under the chosen distribution and dynamics. P50 is the comparable
//! figure other platforms show, so it is neither: GBM paths counted
//! equally, each leg kept at today's vol, half the max profit, no other
//! exit.

use vega_analytics::distribution::Lognormal;
use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::multi_expiry::{MultiExpiryProfile, RateCurve, SurfaceMarket};
use vega_analytics::p50::{ExitRules, Target, TargetOdds, exits};
use vega_analytics::path_stats::{
    DailyGbm, DynamicVols, Estimate, GridPosition, Paths, touch_by_path,
};
use vega_analytics::payoff::{ExpiryPayoff, Extreme};
use vega_analytics::pricer::{BlackScholes, LeisenReimer, Pricer};
use vega_analytics::weights::{PathWeights, WeightError};
use vega_domain::{ChainSnapshot, Instrument, Money, NaiveDate, Right, Stat, Strategy};

use crate::AppError;
use crate::analysis::{
    AnalysisRequest, Distribution, Frame, MarketParams, calibrated, etp, european_model,
    historical, implied, invalid, no_model, rescaled, why_no_l3,
};

/// Paths in the statistics the screen shows, and their seed.
pub const PATHS: usize = 20_000;
pub const SEED: u64 = 20261202;
/// CVaR's level: the mean of the worst 5%.
pub const CVAR_LEVEL: f64 = 0.95;
/// Reason code: the chosen distribution puts the weight on too few paths.
pub const LOW_EFFECTIVE_SAMPLE: &str = "low_effective_sample";
/// How a refusal begins when the first expiry is the chain's own date:
/// there is no close before it to step a path to.
pub const EXPIRES_TODAY: &str = "expires_today";

/// Simulation threads. One is inside the budget, and the result does not
/// depend on the number.
const THREADS: usize = 1;

/// An analysis request, and what its path statistics need besides.
#[derive(Debug, Clone, PartialEq)]
pub struct StatisticsRequest {
    pub analysis: AnalysisRequest,
    /// A profit target in dollars, for P(target).
    pub target: Option<f64>,
    /// A loss limit as profit and loss in dollars: below zero, so −150
    /// closes the position at a $150 loss. With a target it gives the
    /// managed figures (M10-08); alone it gives nothing.
    pub limit: Option<f64>,
    pub paths: usize,
    pub seed: u64,
}

impl StatisticsRequest {
    /// The statistics the screen shows for `analysis`.
    pub fn standard(analysis: AnalysisRequest, target: Option<f64>) -> Self {
        Self {
            analysis,
            target,
            limit: None,
            paths: PATHS,
            seed: SEED,
        }
    }

    /// The same request with a loss limit.
    pub fn with_limit(self, limit: Option<f64>) -> Self {
        Self { limit, ..self }
    }
}

/// The chance the underlying trades through a short strike before the
/// horizon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    pub strike: f64,
    pub right: Right,
    pub probability: Estimate,
}

/// The chance profit and loss reaches a target at some daily close before
/// the horizon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetChance {
    pub dollars: f64,
    pub probability: Estimate,
}

/// The chance a position managed to a target and a loss limit reaches the
/// target first: before the limit, and before the horizon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Managed {
    pub target: f64,
    /// As profit and loss: negative.
    pub limit: f64,
    pub probability: Estimate,
    /// The median of the days to target among paths that reached it;
    /// `None` when none did.
    pub median_days: Option<u32>,
}

/// The figures under the chosen distribution and vol dynamics.
#[derive(Debug, Clone, PartialEq)]
pub struct Weighted {
    /// P(profit and loss at the horizon > 0), from the paths. The
    /// analysis's own POP is the closed form; this one checks it.
    pub pop: Estimate,
    pub expected_value: Estimate,
    /// At [`CVAR_LEVEL`], as profit and loss: negative for a loss.
    pub cvar: Estimate,
    /// One per short strike, ascending.
    pub touches: Vec<Touch>,
    /// For the request's target, when it has one.
    pub target: Option<TargetChance>,
    /// For the request's target and limit, when it has both.
    pub managed: Option<Managed>,
}

/// Everything simulated for one analysis.
#[derive(Debug, Clone, PartialEq)]
pub struct PathStatistics {
    pub distribution: Distribution,
    pub paths: usize,
    /// Daily steps: calendar days from the chain's date to the horizon.
    pub days: u32,
    /// 1 / Σ w² of the path weights: `paths` under L0.
    pub effective_sample: f64,
    /// Unavailable as [`LOW_EFFECTIVE_SAMPLE`] when the weights rest on
    /// under a tenth of the paths.
    pub weighted: Stat<Weighted>,
    /// P50 in comparable mode; unavailable for a max profit that is not
    /// one amount.
    pub p50: Stat<TargetOdds>,
    /// Lookups outside a leg's price grid, over every path and close.
    pub clamped: usize,
}

/// Simulates `request`'s position on `chain`.
pub fn path_statistics(
    request: &StatisticsRequest,
    chain: &ChainSnapshot,
) -> Result<PathStatistics, AppError> {
    let analysis = &request.analysis;
    let frame = Frame::of(analysis, chain)?;
    let MarketParams {
        vol,
        rate,
        carry_yield,
    } = analysis.market;
    let l0 = Lognormal::new(frame.forward, vol, frame.years).map_err(invalid)?;
    let days = u32::try_from((frame.horizon - frame.today).num_days()).unwrap_or(0);
    if days == 0 {
        return Err(invalid(format!(
            "{EXPIRES_TODAY}: the first expiry, {}, is today, and path statistics step to a \
             close before it",
            frame.first
        )));
    }
    if request.target.is_some_and(|t| !t.is_finite()) {
        return Err(invalid("the profit target must be a finite amount"));
    }
    if request.limit.is_some_and(|l| !(l.is_finite() && l < 0.0)) {
        return Err(invalid(
            "the loss limit must be an amount below zero: -150 for a $150 loss",
        ));
    }

    // L0's own paths: their terminal prices are L0's, to the minute.
    let gbm = DailyGbm {
        spot: frame.spot,
        drift: rate - carry_yield,
        vol,
        days,
        years: frame.years,
    };
    let paths = gbm
        .simulate(request.paths, request.seed, THREADS)
        .map_err(invalid)?;
    let terminal: Vec<f64> = paths.terminal().collect();

    let chosen = analysis.model.distribution;
    let weights = match chosen {
        Distribution::L0 => PathWeights::uniform(terminal.len()),
        Distribution::L1 => {
            let european = european_model(analysis, chain);
            let l1 = implied(analysis, european.as_ref(), &frame)
                .ok_or_else(|| no_model(chosen, crate::analysis::NO_SURFACE))?;
            PathWeights::match_terminal(&terminal, &l0, &l1)
        }
        Distribution::L2 => {
            let l2 = match historical(analysis, &frame) {
                Stat::Value(l2) => l2,
                Stat::Unavailable(reason) => return Err(no_model(chosen, reason.code())),
            };
            PathWeights::match_terminal(&terminal, &l0, &l2)
        }
        Distribution::L3 => {
            let european = european_model(analysis, chain);
            let l1 = implied(analysis, european.as_ref(), &frame);
            let l2 = historical(analysis, &frame);
            let l3_implied = rescaled(analysis, l1.as_ref(), &frame);
            let l3 = calibrated(l3_implied.as_ref(), l2.value())
                .ok_or_else(|| no_model(chosen, why_no_l3(l1.is_some(), &l2)))?;
            PathWeights::match_terminal(&terminal, &l0, &l3)
        }
        Distribution::L4 => {
            let l4 = match etp(analysis, &frame) {
                Stat::Value(l4) => l4,
                Stat::Unavailable(reason) => return Err(no_model(chosen, reason.code())),
            };
            PathWeights::match_terminal(&terminal, &l0, &l4)
        }
    };
    let (weights, effective_sample) = match weights {
        Ok(weights) => {
            let effective = weights.effective_sample_size();
            (Some(weights), effective)
        }
        Err(WeightError::LowEffectiveSample { effective, .. }) => (None, effective),
        Err(other) => return Err(invalid(other)),
    };

    let dynamics = analysis.model.vol_dynamics.model();
    let run = Run {
        strategy: &analysis.strategy,
        cost: frame.cost,
        horizon: frame.horizon,
        path_vol: vol,
        paths: &paths,
        terminal: &terminal,
        weights: weights.as_ref(),
        target: request.target,
        limit: request.limit,
    };
    let figures = match &analysis.market_model {
        None => {
            let rates = RateCurve::flat(rate).map_err(invalid)?;
            let carry = CarryCurve::flat(carry_yield);
            let vols = VolFn {
                today: frame.today,
                spot: frame.spot,
                vol: move |_: f64, _: f64| vol,
            };
            let market = SurfaceMarket {
                rates: &rates,
                carry: &carry,
                vols: &vols,
                dynamics: dynamics.as_ref(),
            };
            run.figures(market, BlackScholes)?
        }
        Some(model) => {
            let market = SurfaceMarket {
                rates: model.rates(),
                carry: model.carry(),
                vols: model.as_ref(),
                dynamics: dynamics.as_ref(),
            };
            run.figures(market, LeisenReimer::default())?
        }
    };
    Ok(PathStatistics {
        distribution: chosen,
        paths: paths.len(),
        days,
        effective_sample,
        weighted: figures.weighted,
        p50: figures.p50,
        clamped: figures.clamped,
    })
}

/// The simulation, before it is valued on a market.
struct Run<'a> {
    strategy: &'a Strategy,
    cost: Money,
    horizon: NaiveDate,
    /// The GBM's vol: the paths' reach, and the touch correction's.
    path_vol: f64,
    paths: &'a Paths,
    terminal: &'a [f64],
    /// `None` when the effective sample is too small to use.
    weights: Option<&'a PathWeights>,
    target: Option<f64>,
    limit: Option<f64>,
}

struct Figures {
    weighted: Stat<Weighted>,
    p50: Stat<TargetOdds>,
    clamped: usize,
}

impl Run<'_> {
    fn figures<P: Pricer>(
        &self,
        market: SurfaceMarket<'_>,
        pricer: P,
    ) -> Result<Figures, AppError> {
        let Self {
            strategy,
            cost,
            horizon,
            paths,
            ..
        } = *self;
        let today = market.vols.today();
        let position = GridPosition::on_market(strategy, cost, &market, self.path_vol, &pricer)
            .map_err(invalid)?;
        let max_profit = self.max_profit(market, pricer)?;

        // Comparable mode: every path counted equally, each leg at today's vol.
        let sticky = DynamicVols {
            vols: market.vols,
            dynamics: &StickyStrike,
        };
        let comparable = exits(
            &position,
            paths,
            today,
            horizon,
            &sticky,
            &ExitRules::P50,
            &max_profit,
        )
        .map_err(invalid)?;
        let mut clamped = comparable.value().map_or(0, |e| e.clamped);
        let p50 = comparable.map(|e| e.odds());

        let Some(weights) = self.weights else {
            return Ok(Figures {
                weighted: Stat::unavailable(LOW_EFFECTIVE_SAMPLE),
                p50,
                clamped,
            });
        };
        let chosen = DynamicVols {
            vols: market.vols,
            dynamics: market.dynamics,
        };
        let (outcomes, outside) = position
            .outcomes_with(self.terminal.iter().copied(), horizon, &chosen)
            .map_err(invalid)?;
        clamped += outside;
        let pnl = outcomes.values();
        let profit: Vec<bool> = pnl.iter().map(|v| *v > 0.0).collect();

        let touches = short_strikes(strategy)
            .into_iter()
            .map(|(strike, right)| {
                let by_path = touch_by_path(paths, strike, self.path_vol).map_err(invalid)?;
                Ok(Touch {
                    strike,
                    right,
                    probability: weights.estimate(&by_path),
                })
            })
            .collect::<Result<Vec<_>, AppError>>()?;

        let target = match self.target {
            None => None,
            Some(dollars) => {
                let rules = ExitRules {
                    target: Target::Dollars(dollars),
                    ..ExitRules::P50
                };
                let reached = exits(
                    &position,
                    paths,
                    today,
                    horizon,
                    &chosen,
                    &rules,
                    &max_profit,
                )
                .map_err(invalid)?;
                // A dollar target needs no max profit, so it always has odds.
                reached.value().map(|each| {
                    clamped += each.clamped;
                    TargetChance {
                        dollars,
                        probability: weights.probability(&each.reached()),
                    }
                })
            }
        };

        // Managed to the target and the limit: whichever comes first ends
        // the path, and the horizon ends the rest.
        let managed = match (self.target, self.limit) {
            (Some(dollars), Some(limit)) => {
                let rules = ExitRules {
                    target: Target::Dollars(dollars),
                    stop_loss: Some(-limit),
                    ..ExitRules::P50
                };
                let ended = exits(
                    &position,
                    paths,
                    today,
                    horizon,
                    &chosen,
                    &rules,
                    &max_profit,
                )
                .map_err(invalid)?;
                ended.value().map(|each| {
                    clamped += each.clamped;
                    Managed {
                        target: dollars,
                        limit,
                        probability: weights.probability(&each.reached()),
                        median_days: each.odds().median_days,
                    }
                })
            }
            _ => None,
        };

        Ok(Figures {
            weighted: Stat::Value(Weighted {
                pop: weights.probability(&profit),
                expected_value: weights.estimate(pnl),
                cvar: weights.cvar(pnl, CVAR_LEVEL).map_err(invalid)?,
                touches,
                target,
                managed,
            }),
            p50,
            clamped,
        })
    }

    /// The max profit the analysis reports: exact for one expiry, under
    /// the chosen dynamics for more.
    fn max_profit<P: Pricer>(
        &self,
        market: SurfaceMarket<'_>,
        pricer: P,
    ) -> Result<Extreme, AppError> {
        if self.strategy.expiries().len() == 1 {
            return Ok(ExpiryPayoff::new(self.strategy, self.cost)
                .map_err(invalid)?
                .max_profit());
        }
        let profile =
            MultiExpiryProfile::new(self.strategy, self.cost, market, pricer).map_err(invalid)?;
        Ok(profile.at(self.horizon).map_err(invalid)?.max_profit())
    }
}

/// The strikes the position is short an option at, ascending, puts before
/// calls at one strike.
fn short_strikes(strategy: &Strategy) -> Vec<(f64, Right)> {
    let mut strikes: Vec<(f64, Right)> = strategy
        .legs()
        .iter()
        .filter(|leg| leg.quantity.get() < 0)
        .filter_map(|leg| match &leg.instrument {
            Instrument::Option(c) => Some((c.strike.as_f64(), c.right)),
            Instrument::Shares(_) => None,
        })
        .collect();
    let rank = |right: Right| u8::from(right == Right::Call);
    strikes.sort_by(|a, b| a.0.total_cmp(&b.0).then(rank(a.1).cmp(&rank(b.1))));
    strikes.dedup();
    strikes
}
