//! The central analysis: a pure function of a request and a chain snapshot.
//!
//! No clock, no I/O: the time of computation is passed in, so the same
//! inputs always give the same [`Analysis`] (docs/DESIGN.md section 4).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;
use vega_analytics::dynamics::{self, ImpliedVols, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::grid::SpotGrid;
use vega_analytics::market::{ExpiryMarket, MarketModel};
use vega_analytics::multi_expiry::{
    ExpiryGreeks, Horizon, MultiExpiryProfile, RateCurve, SurfaceMarket, TENOR_WEIGHT_DAYS,
};
use vega_analytics::payoff::{ExpiryPayoff, Extreme};
use vega_analytics::pricer::{BlackScholes, LeisenReimer, Pricer};
use vega_analytics::profile::{FlatMarket, PositionGreeks, RiskProfile};
use vega_analytics::stats::{
    ExpectedMove, Lognormal, expected_move, pop_at_expiry, probability_of_profit,
};
use vega_domain::{
    ChainSnapshot, Decimal, Expiry, Instrument, Money, NaiveDate, Price, Stat, Strategy, Symbol,
    TimeDelta, Timestamp, market_date,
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
    /// How surviving legs' vols move, and the IV band around them.
    pub model: ModelChoice,
    /// The chain's own forwards, carry and vol surface. With one, every
    /// option is priced on it with the American pricer, and `market` sets
    /// only the distribution and the grid; without one, `market`'s flat vol
    /// and carry value everything with Black-76.
    pub market_model: Option<Arc<MarketModel>>,
}

/// The default IV band: 15 vol points either side.
pub const DEFAULT_BAND: f64 = 0.15;

/// The vol assumption for legs still alive at the horizon. It matters only
/// for strategies with more than one expiry.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelChoice {
    pub vol_dynamics: VolDynamics,
    /// Half-width of the IV band, in vol (0.15 is 15 points); zero for none.
    pub band: f64,
}

impl Default for ModelChoice {
    fn default() -> Self {
        Self {
            vol_dynamics: VolDynamics::StickyStrike,
            band: DEFAULT_BAND,
        }
    }
}

/// Which distribution the probabilities come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Distribution {
    /// Lognormal centred on the forward.
    L0,
}

/// How surviving legs' volatility moves as spot and time move
/// (`vega_analytics::dynamics`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VolDynamics {
    /// Each contract keeps today's volatility.
    StickyStrike,
    /// The smile travels with spot.
    StickyMoneyness,
    /// Sticky moneyness plus β(τ)·ln(S / S₀), β(τ) = β₃₀·√(30 / τ).
    SpotVolBeta { beta_30_days: f64 },
    /// Each leg's vol rolls along today's term structure to its shorter tenor.
    TermRoll,
    /// Today's vol plus a hand-set offset per expiry, in vol.
    Manual { offsets: BTreeMap<Expiry, f64> },
}

impl VolDynamics {
    fn model(&self) -> Box<dyn dynamics::VolDynamics> {
        match self {
            Self::StickyStrike => Box::new(dynamics::StickyStrike),
            Self::StickyMoneyness => Box::new(dynamics::StickyMoneyness),
            Self::SpotVolBeta { beta_30_days } => Box::new(dynamics::SpotVolBeta {
                beta_30_days: *beta_30_days,
            }),
            Self::TermRoll => Box::new(dynamics::TermRoll),
            Self::Manual { offsets } => Box::new(dynamics::Manual {
                offsets: offsets.clone(),
            }),
        }
    }
}

/// Which model values the options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PricerModel {
    /// European closed form on the forward (equivalently Black-Scholes in
    /// spot terms with a rate and carry yield).
    Black76,
    /// The American binomial tree of M2-02.
    LeisenReimer,
}

/// How every number in an [`Analysis`] was produced.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelAssumptions {
    pub distribution: Distribution,
    pub vol_dynamics: VolDynamics,
    /// The IV band's half-width, in vol, when it applies.
    pub band: Option<f64>,
    pub pricer: PricerModel,
    /// The instant of the chain the analysis used.
    pub as_of: Timestamp,
    pub vol: f64,
    pub rate: f64,
    pub carry_yield: f64,
    /// Each expiry's forward, carry and smile, when the chain's own market
    /// model priced the analysis.
    pub market: Option<Vec<ExpiryMarket>>,
}

/// Profit and loss across the grid on one date.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DatedCurve {
    pub date: NaiveDate,
    /// Aligned with [`Analysis::grid`].
    pub pnl: Vec<f64>,
}

/// Profit and loss at the horizon with surviving vols `width` lower and
/// higher.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BandCurves {
    pub width: f64,
    /// Aligned with [`Analysis::grid`].
    pub low: Vec<f64>,
    pub high: Vec<f64>,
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
    /// The date the position is analysed to: its first expiry.
    pub horizon: NaiveDate,
    /// Under the chosen vol dynamics.
    pub max_profit: Extreme,
    pub max_loss: Extreme,
    /// Across the IV band, when legs survive the horizon: a range.
    pub max_profit_range: Option<Extreme>,
    pub max_loss_range: Option<Extreme>,
    /// At the horizon: exact for one expiry; located on the grid, to six
    /// decimals, for more.
    pub breakevens: Vec<Decimal>,
    /// Located on the evaluation date's curve, within the grid.
    pub breakevens_evaluated: Vec<f64>,
    pub grid: Vec<f64>,
    /// On the evaluation date: today unless the request named another.
    pub evaluated: DatedCurve,
    pub at_horizon: DatedCurve,
    /// The IV band at the horizon, when legs survive it.
    pub band: Option<BandCurves>,
    /// On the evaluation date, at the chain's spot.
    pub pnl_at_spot: f64,
    /// On the evaluation date, at the chain's spot.
    pub greeks: PositionGreeks,
    /// The same Greeks by expiry, earliest first; with the shares' delta
    /// they sum to [`Analysis::greeks`].
    pub greeks_by_expiry: Vec<ExpiryGreeks>,
    /// Vega weighted by √(30 / days) per expiry.
    pub tenor_weighted_vega: f64,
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
    let expiries = strategy.expiries();
    let Some(&first) = expiries.first() else {
        return Err(invalid("the strategy holds no options"));
    };
    let cost = match request.entry {
        Entry::Cost(cost) => cost,
        Entry::LegPrices => strategy
            .entry_cost()
            .ok_or_else(|| invalid("a leg has no entry price"))?,
        Entry::Mid => cost_at_mid(strategy, chain, request.stale_after)?,
    };

    let today = market_date(chain.as_of());
    let horizon = first.date();
    let years = first.year_fraction(today);
    let spot = chain.spot().as_f64();
    let MarketParams {
        vol,
        rate,
        carry_yield,
    } = request.market;
    let grid = SpotGrid::for_strategy(strategy, spot, vol, years).map_err(invalid)?;
    let evaluated_on = request.evaluate_on.unwrap_or(today);
    let forward = spot * ((rate - carry_yield) * years).exp();
    let distribution = Lognormal::new(forward, vol, years).map_err(invalid)?;
    let (low, high) = distribution.sigma_lines();

    let inputs = Inputs {
        strategy,
        cost,
        request,
        chain,
        horizon,
        grid: &grid,
        distribution: &distribution,
    };
    let (shape, pricer) = match (&request.market_model, expiries.len()) {
        (None, 1) => (single_expiry(&inputs)?, PricerModel::Black76),
        (None, _) => {
            let rates = RateCurve::flat(rate).map_err(invalid)?;
            let carry = CarryCurve::flat(carry_yield);
            let vols = VolFn {
                today,
                spot,
                vol: move |_: f64, _: f64| vol,
            };
            let valuation = Valuation {
                vols: &vols,
                carry: &carry,
                rates: &rates,
            };
            (
                on_surface(&inputs, valuation, BlackScholes)?,
                PricerModel::Black76,
            )
        }
        (Some(model), n) => {
            let valuation = Valuation {
                vols: model.as_ref(),
                carry: model.carry(),
                rates: model.rates(),
            };
            let mut shape = on_surface(&inputs, valuation, LeisenReimer::default())?;
            if n == 1 {
                exact_at_expiry(&mut shape, &inputs)?;
            }
            (shape, PricerModel::LeisenReimer)
        }
    };

    Ok(Analysis {
        assumptions: ModelAssumptions {
            distribution: Distribution::L0,
            vol_dynamics: request.model.vol_dynamics.clone(),
            band: shape.band.as_ref().map(|b| b.width),
            pricer,
            as_of: chain.as_of(),
            vol,
            rate,
            carry_yield,
            market: request.market_model.as_ref().map(|m| m.expiries().to_vec()),
        },
        computed_at,
        underlying: strategy.underlying().clone(),
        spot: chain.spot(),
        entry_cost: cost,
        horizon,
        max_profit: shape.max_profit,
        max_loss: shape.max_loss,
        max_profit_range: shape.max_profit_range,
        max_loss_range: shape.max_loss_range,
        breakevens: shape.breakevens,
        breakevens_evaluated: shape.breakevens_evaluated,
        grid: grid.points().to_vec(),
        evaluated: DatedCurve {
            date: evaluated_on,
            pnl: shape.evaluated,
        },
        at_horizon: DatedCurve {
            date: horizon,
            pnl: shape.at_horizon,
        },
        band: shape.band,
        pnl_at_spot: shape.pnl_at_spot,
        greeks: shape.greeks,
        tenor_weighted_vega: tenor_weighted(&shape.greeks_by_expiry),
        greeks_by_expiry: shape.greeks_by_expiry,
        pop: shape.pop,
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
        expected_move: expected_move(chain, first, request.stale_after),
    })
}

/// What differs between one expiry and several.
struct Shape {
    max_profit: Extreme,
    max_loss: Extreme,
    max_profit_range: Option<Extreme>,
    max_loss_range: Option<Extreme>,
    breakevens: Vec<Decimal>,
    breakevens_evaluated: Vec<f64>,
    evaluated: Vec<f64>,
    at_horizon: Vec<f64>,
    band: Option<BandCurves>,
    pnl_at_spot: f64,
    greeks: PositionGreeks,
    greeks_by_expiry: Vec<ExpiryGreeks>,
    pop: f64,
}

/// Every option expires together: the payoff is exact and one flat vol
/// values what is left before then.
fn single_expiry(inputs: &Inputs<'_>) -> Result<Shape, AppError> {
    let Inputs {
        strategy,
        cost,
        request,
        chain,
        horizon,
        grid,
        distribution,
    } = *inputs;
    let MarketParams {
        vol,
        rate,
        carry_yield,
    } = request.market;
    let today = market_date(chain.as_of());
    let spot = chain.spot().as_f64();
    let payoff = ExpiryPayoff::new(strategy, cost).map_err(invalid)?;
    let market = FlatMarket {
        as_of: today,
        rate,
        carry_yield,
        vol,
    };
    let profile = RiskProfile::new(strategy, cost, market, BlackScholes).map_err(invalid)?;
    let evaluated_on = request.evaluate_on.unwrap_or(today);
    let now = profile.at(evaluated_on).map_err(invalid)?;
    let later = profile.at(horizon).map_err(invalid)?;
    let greeks = now.greeks_at(spot);
    let expiry = strategy.expiries()[0];
    let shares = shares_delta(strategy);
    let options = PositionGreeks {
        delta_shares: greeks.delta_shares - shares,
        ..greeks
    };
    Ok(Shape {
        max_profit: payoff.max_profit(),
        max_loss: payoff.max_loss(),
        max_profit_range: None,
        max_loss_range: None,
        breakevens: payoff.breakevens(),
        breakevens_evaluated: now.breakevens(grid),
        evaluated: now.curve(grid).pnl().to_vec(),
        at_horizon: later.curve(grid).pnl().to_vec(),
        band: None,
        pnl_at_spot: now.pnl_at(spot),
        greeks,
        greeks_by_expiry: vec![ExpiryGreeks {
            expiry,
            days: expiry.days_from(evaluated_on).max(0),
            greeks: options,
        }],
        pop: pop_at_expiry(&payoff, distribution),
    })
}

/// What every analysis path is given.
#[derive(Clone, Copy)]
struct Inputs<'a> {
    strategy: &'a Strategy,
    cost: Money,
    request: &'a AnalysisRequest,
    chain: &'a ChainSnapshot,
    horizon: NaiveDate,
    grid: &'a SpotGrid,
    distribution: &'a Lognormal,
}

/// Today's vols, carry and rates for [`on_surface`].
#[derive(Clone, Copy)]
struct Valuation<'a> {
    vols: &'a dyn ImpliedVols,
    carry: &'a CarryCurve,
    rates: &'a RateCurve,
}

/// The horizon is the first expiry, and the legs still alive then are
/// valued with the chosen vol dynamics on today's vols, with the IV band
/// around them.
fn on_surface<P: Pricer>(
    inputs: &Inputs<'_>,
    valuation: Valuation<'_>,
    pricer: P,
) -> Result<Shape, AppError> {
    let Inputs {
        strategy,
        cost,
        request,
        chain,
        horizon,
        grid,
        distribution,
    } = *inputs;
    let today = market_date(chain.as_of());
    let spot = chain.spot().as_f64();
    let model = request.model.vol_dynamics.model();
    let market = SurfaceMarket {
        rates: valuation.rates,
        carry: valuation.carry,
        vols: valuation.vols,
        dynamics: model.as_ref(),
    };
    let profile = MultiExpiryProfile::new(strategy, cost, market, pricer).map_err(invalid)?;
    let evaluated_on = request.evaluate_on.unwrap_or(today);
    let now = profile.at(evaluated_on).map_err(invalid)?;
    let later = profile.at(horizon).map_err(invalid)?;
    let curve = |h: &Horizon<'_, P>| h.curve(grid).pnl().to_vec();
    let width = request.model.band;
    let banded = width > 0.0 && later.has_surviving_legs();
    let band = banded.then(|| {
        let (low, high) = later.band(width);
        BandCurves {
            width,
            low: curve(&low),
            high: curve(&high),
        }
    });
    let breakevens = later.breakevens(grid);
    let greeks = now.greeks_at(spot);
    Ok(Shape {
        max_profit: later.max_profit(),
        max_loss: later.max_loss(),
        max_profit_range: banded.then(|| later.max_profit_over(width)),
        max_loss_range: banded.then(|| later.max_loss_over(width)),
        breakevens: breakevens
            .iter()
            .map(|b| Decimal::try_from(*b).map(|d| d.round_dp(6)))
            .collect::<Result<_, _>>()
            .map_err(invalid)?,
        breakevens_evaluated: now.breakevens(grid),
        evaluated: curve(&now),
        at_horizon: curve(&later),
        band,
        pnl_at_spot: now.pnl_at(spot),
        greeks: greeks.net,
        greeks_by_expiry: greeks.by_expiry,
        pop: probability_of_profit(&breakevens, |s| later.pnl_at(s), distribution),
    })
}

/// One expiry on the market model: at expiry the payoff needs no model, so
/// its extremes, breakevens and probability stay exact.
fn exact_at_expiry(shape: &mut Shape, inputs: &Inputs<'_>) -> Result<(), AppError> {
    let payoff = ExpiryPayoff::new(inputs.strategy, inputs.cost).map_err(invalid)?;
    shape.max_profit = payoff.max_profit();
    shape.max_loss = payoff.max_loss();
    shape.breakevens = payoff.breakevens();
    shape.pop = pop_at_expiry(&payoff, inputs.distribution);
    Ok(())
}

/// Dollars per $1 from the strategy's shares.
fn shares_delta(strategy: &Strategy) -> f64 {
    strategy
        .legs()
        .iter()
        .filter(|leg| matches!(leg.instrument, Instrument::Shares(_)))
        .map(|leg| f64::from(leg.quantity.get()) * f64::from(leg.instrument.multiplier().get()))
        .sum()
}

fn tenor_weighted(buckets: &[ExpiryGreeks]) -> f64 {
    buckets
        .iter()
        .filter(|b| b.days > 0)
        .map(|b| b.greeks.vega_per_point * (TENOR_WEIGHT_DAYS / b.days as f64).sqrt())
        .sum()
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
