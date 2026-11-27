//! The central analysis: a pure function of a request and a chain snapshot.
//!
//! No clock, no I/O: the time of computation is passed in, so the same
//! inputs always give the same [`Analysis`] (docs/DESIGN.md section 4).

use serde::Serialize;
use vega_analytics::grid::SpotGrid;
use vega_analytics::payoff::{ExpiryPayoff, Extreme};
use vega_analytics::pricer::BlackScholes;
use vega_analytics::profile::{FlatMarket, PositionGreeks, RiskProfile};
use vega_analytics::stats::{ExpectedMove, Lognormal, expected_move, pop_at_expiry};
use vega_domain::{
    ChainSnapshot, Decimal, Instrument, Money, NaiveDate, Price, Stat, Strategy, Symbol, TimeDelta,
    Timestamp, market_date,
};

use crate::AppError;

/// How the entry cost of the position is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// The net amount paid: positive for a debit, negative for a credit.
    Cost(Money),
    /// From each leg's entry price; every leg must have one.
    LegPrices,
    /// At the chain's current mids: what a proposed trade would cost there.
    /// Every option leg needs a fresh two-sided quote.
    Mid,
}

/// Market parameters the caller assumes until they are derived from the chain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarketParams {
    /// One volatility for every contract and the distribution.
    pub vol: f64,
    pub rate: f64,
    pub carry_yield: f64,
}

/// Everything an analysis needs besides the chain.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisRequest {
    pub strategy: Strategy,
    pub entry: Entry,
    pub market: MarketParams,
    /// Quotes older than this at the chain's as-of time are not used.
    pub stale_after: TimeDelta,
    /// The date to evaluate the position on, from the chain's date to the
    /// horizon. `None` means the chain's date: today.
    pub evaluate_on: Option<NaiveDate>,
}

/// Which distribution the probabilities come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Distribution {
    /// Lognormal centred on the forward.
    L0,
}

/// How surviving legs' volatility moves as spot and time move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VolDynamics {
    /// Each contract keeps today's volatility.
    StickyStrike,
}

/// Which model values the options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PricerModel {
    /// European closed form on the forward (equivalently Black-Scholes in
    /// spot terms with a rate and carry yield).
    Black76,
}

/// How every number in an [`Analysis`] was produced.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ModelAssumptions {
    pub distribution: Distribution,
    pub vol_dynamics: VolDynamics,
    pub pricer: PricerModel,
    /// The instant of the chain the analysis used.
    pub as_of: Timestamp,
    pub vol: f64,
    pub rate: f64,
    pub carry_yield: f64,
}

/// Profit and loss across the grid on one date.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DatedCurve {
    pub date: NaiveDate,
    /// Aligned with [`Analysis::grid`].
    pub pnl: Vec<f64>,
}

/// The ±1σ lines and median of the distribution at the horizon.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Percentiles {
    pub low: f64,
    pub median: f64,
    pub high: f64,
}

/// Everything the screen shows for one strategy on one chain.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Analysis {
    pub assumptions: ModelAssumptions,
    pub computed_at: Timestamp,
    pub underlying: Symbol,
    pub spot: Price,
    pub entry_cost: Money,
    /// The date the position is analysed to: its expiry.
    pub horizon: NaiveDate,
    pub max_profit: Extreme,
    pub max_loss: Extreme,
    /// Exact, at the horizon.
    pub breakevens: Vec<Decimal>,
    /// Located on the evaluation date's curve, within the grid.
    pub breakevens_evaluated: Vec<f64>,
    pub grid: Vec<f64>,
    /// On the evaluation date: today unless the request named another.
    pub evaluated: DatedCurve,
    pub at_horizon: DatedCurve,
    /// On the evaluation date, at the chain's spot.
    pub pnl_at_spot: f64,
    /// On the evaluation date, at the chain's spot.
    pub greeks: PositionGreeks,
    pub pop: f64,
    pub percentiles: Percentiles,
    /// Density of the distribution at the horizon at each grid point, per $1.
    pub density: Vec<f64>,
    pub expected_move: Stat<ExpectedMove>,
}

fn invalid(error: impl std::fmt::Display) -> AppError {
    AppError::Invalid(error.to_string())
}

/// Analyses `request` against `chain`, stamping the result `computed_at`.
pub fn analyze(
    request: &AnalysisRequest,
    chain: &ChainSnapshot,
    computed_at: Timestamp,
) -> Result<Analysis, AppError> {
    let strategy = &request.strategy;
    if chain.underlying() != strategy.underlying() {
        return Err(AppError::Invalid(format!(
            "the chain is for {}, the strategy for {}",
            chain.underlying(),
            strategy.underlying()
        )));
    }
    let expiry = match strategy.expiries()[..] {
        [expiry] => expiry,
        [] => return Err(invalid("the strategy holds no options")),
        _ => {
            return Err(invalid(
                "strategies with more than one expiry are not analysed yet",
            ));
        }
    };
    let cost = match request.entry {
        Entry::Cost(cost) => cost,
        Entry::LegPrices => strategy
            .entry_cost()
            .ok_or_else(|| invalid("a leg has no entry price"))?,
        Entry::Mid => cost_at_mid(strategy, chain, request.stale_after)?,
    };

    let today = market_date(chain.as_of());
    let horizon = expiry.date();
    let years = expiry.year_fraction(today);
    let spot = chain.spot().as_f64();
    let MarketParams {
        vol,
        rate,
        carry_yield,
    } = request.market;

    let payoff = ExpiryPayoff::new(strategy, cost).map_err(invalid)?;
    let market = FlatMarket {
        as_of: today,
        rate,
        carry_yield,
        vol,
    };
    let profile = RiskProfile::new(strategy, cost, market, BlackScholes).map_err(invalid)?;
    let grid = SpotGrid::for_strategy(strategy, spot, vol, years).map_err(invalid)?;
    let evaluated_on = request.evaluate_on.unwrap_or(today);
    let now = profile.at(evaluated_on).map_err(invalid)?;
    let later = profile.at(horizon).map_err(invalid)?;

    let forward = spot * ((rate - carry_yield) * years).exp();
    let distribution = Lognormal::new(forward, vol, years).map_err(invalid)?;
    let (low, high) = distribution.sigma_lines();

    Ok(Analysis {
        assumptions: ModelAssumptions {
            distribution: Distribution::L0,
            vol_dynamics: VolDynamics::StickyStrike,
            pricer: PricerModel::Black76,
            as_of: chain.as_of(),
            vol,
            rate,
            carry_yield,
        },
        computed_at,
        underlying: strategy.underlying().clone(),
        spot: chain.spot(),
        entry_cost: cost,
        horizon,
        max_profit: payoff.max_profit(),
        max_loss: payoff.max_loss(),
        breakevens: payoff.breakevens(),
        breakevens_evaluated: now.breakevens(&grid),
        grid: grid.points().to_vec(),
        evaluated: DatedCurve {
            date: evaluated_on,
            pnl: now.curve(&grid).pnl().to_vec(),
        },
        at_horizon: DatedCurve {
            date: horizon,
            pnl: later.curve(&grid).pnl().to_vec(),
        },
        pnl_at_spot: now.pnl_at(spot),
        greeks: now.greeks_at(spot),
        pop: pop_at_expiry(&payoff, &distribution),
        percentiles: Percentiles {
            low,
            median: distribution.median(),
            high,
        },
        density: grid
            .points()
            .iter()
            .map(|&s| distribution.density(s))
            .collect(),
        expected_move: expected_move(chain, expiry, request.stale_after),
    })
}

/// What entering every leg at its current mid would cost.
fn cost_at_mid(
    strategy: &Strategy,
    chain: &ChainSnapshot,
    stale_after: TimeDelta,
) -> Result<Money, AppError> {
    strategy
        .legs()
        .iter()
        .map(|leg| {
            let price = match &leg.instrument {
                Instrument::Option(c) => {
                    let row = chain.get(c.expiry, c.strike, c.right).ok_or_else(|| {
                        AppError::Invalid(format!(
                            "{:?} {} expiring {} is not in the chain",
                            c.right, c.strike, c.expiry
                        ))
                    })?;
                    match row.quote.mark(chain.as_of(), stale_after) {
                        Stat::Value(mid) => mid,
                        Stat::Unavailable(reason) => {
                            return Err(AppError::Invalid(format!(
                                "no mid for {:?} {} expiring {}: {reason}",
                                c.right, c.strike, c.expiry
                            )));
                        }
                    }
                }
                Instrument::Shares(_) => chain.spot(),
            };
            Ok(Money::of_position(
                price,
                leg.instrument.multiplier(),
                leg.quantity,
            ))
        })
        .sum()
}
