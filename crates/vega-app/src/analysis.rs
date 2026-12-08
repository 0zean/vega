//! The central analysis: a pure function of a request and a chain snapshot.
//!
//! No clock, no I/O: the time of computation is passed in, so the same
//! inputs always give the same [`Analysis`] (docs/DESIGN.md section 4).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;
use vega_analytics::calibrated::{Pool, Rescaled};
use vega_analytics::distribution::TerminalDistribution;
use vega_analytics::dynamics::{self, ImpliedVols, VolFn};
use vega_analytics::empirical::Empirical;
use vega_analytics::etp::{EtpFit, EtpModel};
use vega_analytics::forward::CarryCurve;
use vega_analytics::grid::SpotGrid;
use vega_analytics::historical::{FilteredHistory, Historical, HistoricalModel, TRADING_DAYS};
use vega_analytics::implied::MarketImplied;
use vega_analytics::market::{ExpiryMarket, MarketModel};
use vega_analytics::multi_expiry::{
    ExpiryGreeks, Horizon, MultiExpiryProfile, RateCurve, SurfaceMarket, TENOR_WEIGHT_DAYS,
};
use vega_analytics::payoff::{ExpiryPayoff, Extreme};
use vega_analytics::pricer::{BlackScholes, LeisenReimer, Pricer};
use vega_analytics::profile::{FlatMarket, PositionGreeks, RiskProfile};
use vega_analytics::stats::{
    ExpectedMove, Lognormal, expected_move, normal_cdf, pop_at_expiry, probability_of_profit,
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
    /// The underlying's daily returns run through the HAR filter: what L2
    /// is built from. Without it L2 is unavailable, for the reason given:
    /// [`NO_HISTORY`] or [`HISTORY_UNUSABLE`].
    pub history: Stat<Arc<FilteredHistory>>,
    /// L4 fitted to the underlying's closes, for an underlying marked a
    /// volatility ETP ([`is_volatility_etp`]). For any other it is
    /// unavailable as [`NOT_VOLATILITY_ETP`], and L4 is not offered.
    pub etp: Stat<Arc<EtpFit>>,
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
    /// The distribution POP, the ±1σ lines and the density come from.
    pub distribution: Distribution,
}

impl Default for ModelChoice {
    fn default() -> Self {
        Self {
            vol_dynamics: VolDynamics::StickyStrike,
            band: DEFAULT_BAND,
            distribution: Distribution::L0,
        }
    }
}

/// Which distribution the probabilities come from (docs/DESIGN.md
/// section 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Distribution {
    /// Lognormal centred on the forward, at the analysis vol.
    L0,
    /// Market-implied: Breeden–Litzenberger on the chain's vol surface.
    L1,
    /// Historical: HAR scale and filtered historical residuals.
    L2,
    /// Calibrated: L1 with its variance rescaled to the forecast realised
    /// vol, pooled with L2.
    L3,
    /// The volatility-ETP model: a decaying trend, reversion to it and
    /// upward jumps, fitted to the underlying's closes.
    L4,
}

impl Distribution {
    /// Every level, in order.
    pub const ALL: [Self; 5] = [Self::L0, Self::L1, Self::L2, Self::L3, Self::L4];

    /// Whether the level is read from option prices, which exist only from
    /// 2024, so its scores start there.
    pub fn implied_based(&self) -> bool {
        matches!(self, Self::L1 | Self::L3)
    }
}

/// The underlyings marked volatility ETPs, the ones L4 is offered for:
/// long VIX-futures products, whose price decays in contango and spikes
/// upward. Inverse products are not among them: their jumps are down,
/// which L4 does not have.
pub const VOLATILITY_ETPS: [&str; 6] = ["UVXY", "UVIX", "VXX", "VIXY", "VIXM", "VXZ"];

/// Whether `symbol` is marked a volatility ETP.
pub fn is_volatility_etp(symbol: &Symbol) -> bool {
    VOLATILITY_ETPS.contains(&symbol.as_str())
}

/// L3's weight on the rescaled implied distribution; the rest is on L2.
/// Equal until the archive has the history to estimate one.
pub const L3_IMPLIED_WEIGHT: f64 = 0.5;

/// Reason code: no vol surface could be fitted, so L1 is unavailable.
pub const NO_SURFACE: &str = "no_surface";
/// Reason code: no price history, so L2 is unavailable.
pub const NO_HISTORY: &str = "no_history";
/// Reason code: there is a price history, but L2 cannot be built from it:
/// too short for the filter, a close that is not a price, or a model that
/// does not come out of it at this horizon.
pub const HISTORY_UNUSABLE: &str = "history_unusable";
/// Reason code: the price history has fewer returns than L2 is fitted to
/// (`vega_analytics::historical::MIN_RETURNS`).
pub const HISTORY_TOO_SHORT: &str = vega_analytics::historical::HISTORY_TOO_SHORT;
/// Reason code: the underlying is not marked a volatility ETP, so L4 is not
/// offered for it.
pub const NOT_VOLATILITY_ETP: &str = "not_volatility_etp";
/// How a refusal begins when the first expiry's close has passed: there
/// is no time left to analyse over.
pub const FRONT_EXPIRED: &str = "front_expired";

/// L2's simulation: paths, and the seed that makes it reproducible.
pub const L2_PATHS: usize = 10_000;
pub const L2_SEED: u64 = 20261129;
/// L4's simulation: as many paths, on a seed of its own.
pub const L4_PATHS: usize = L2_PATHS;
pub const L4_SEED: u64 = 20261206;

/// Probability of profit under one distribution.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelPop {
    pub distribution: Distribution,
    pub pop: Stat<f64>,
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
    /// The dynamics themselves, for valuing a position as its analysis does.
    pub fn model(&self) -> Box<dyn dynamics::VolDynamics> {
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
    /// Under the chosen distribution.
    pub pop: f64,
    /// POP under every distribution, L0 first, with why where one is
    /// unavailable.
    pub comparison: Vec<ModelPop>,
    pub percentiles: Percentiles,
    /// Density of the chosen distribution at the horizon at each grid
    /// point, per $1.
    pub density: Vec<f64>,
    pub expected_move: Stat<ExpectedMove>,
}

pub(crate) fn invalid(error: impl std::fmt::Display) -> AppError {
    AppError::Invalid(error.to_string())
}

/// What an analysis and its path statistics both start from: the entry
/// cost, and where and when the position is analysed to.
pub(crate) struct Frame {
    pub cost: Money,
    pub first: Expiry,
    /// The chain's date.
    pub today: NaiveDate,
    /// The first expiry's date.
    pub horizon: NaiveDate,
    /// From the instant the chain was read to the first expiry's close, to
    /// the minute. A chain stamped at the close gives whole days.
    pub years: f64,
    pub spot: f64,
    /// At the horizon, on the request's rate and carry.
    pub forward: f64,
}

impl Frame {
    pub(crate) fn of(request: &AnalysisRequest, chain: &ChainSnapshot) -> Result<Self, AppError> {
        let strategy = &request.strategy;
        if chain.underlying() != strategy.underlying() {
            return Err(AppError::Invalid(format!(
                "the chain is for {}, the strategy for {}",
                chain.underlying(),
                strategy.underlying()
            )));
        }
        let Some(&first) = strategy.expiries().first() else {
            return Err(invalid("the strategy holds no options"));
        };
        let cost = match request.entry {
            Entry::Cost(cost) => cost,
            Entry::LegPrices => strategy
                .entry_cost()
                .ok_or_else(|| invalid("a leg has no entry price"))?,
            Entry::Mid => cost_at_mid(strategy, chain, request.stale_after)?,
        };
        let years = first.years_from(chain.as_of());
        if years <= 0.0 {
            return Err(invalid(format!(
                "{FRONT_EXPIRED}: the first expiry, {first}, has passed"
            )));
        }
        let spot = chain.spot().as_f64();
        let MarketParams {
            rate, carry_yield, ..
        } = request.market;
        Ok(Self {
            cost,
            first,
            today: market_date(chain.as_of()),
            horizon: first.date(),
            years,
            spot,
            forward: spot * ((rate - carry_yield) * years).exp(),
        })
    }
}

/// What `request`'s position cost to enter, as its analysis counts it: the
/// figure its profit and loss is measured from.
pub fn entry_cost(request: &AnalysisRequest, chain: &ChainSnapshot) -> Result<Money, AppError> {
    Frame::of(request, chain).map(|frame| frame.cost)
}

/// The model L1 reads when the request brings none of its own: for a chain
/// of European values on stated parameters (the offline fixtures), a
/// surface fitted to them.
pub(crate) fn european_model(
    request: &AnalysisRequest,
    chain: &ChainSnapshot,
) -> Option<MarketModel> {
    let MarketParams {
        rate, carry_yield, ..
    } = request.market;
    match &request.market_model {
        Some(_) => None,
        None => MarketModel::european(chain, rate, carry_yield, request.stale_after).ok(),
    }
}

/// L1 at the horizon, on the chain's own surface or else `european`'s.
pub(crate) fn implied<'a>(
    request: &'a AnalysisRequest,
    european: Option<&'a MarketModel>,
    frame: &Frame,
) -> Option<MarketImplied<'a>> {
    request
        .market_model
        .as_deref()
        .or(european)
        .map(MarketModel::surface)
        .and_then(|s| MarketImplied::new(s, frame.forward, frame.years).ok())
}

/// L2 at the horizon, when the request carries the underlying's history;
/// otherwise why not.
pub(crate) fn historical(request: &AnalysisRequest, frame: &Frame) -> Stat<Historical> {
    let MarketParams {
        rate, carry_yield, ..
    } = request.market;
    let history = match &request.history {
        Stat::Value(history) => history,
        Stat::Unavailable(reason) => return Stat::Unavailable(reason.clone()),
    };
    let days = trading_days(frame.first.days_from(frame.today));
    match HistoricalModel::from_history(history, frame.spot, rate - carry_yield, days)
        .and_then(|m| m.distribution(L2_SEED, L2_PATHS))
    {
        Ok(l2) => Stat::Value(l2),
        Err(_) => Stat::unavailable(HISTORY_UNUSABLE),
    }
}

/// The forecast realised vol over the horizon, per year: the history's HAR
/// forecast variances, summed and annualised.
fn forecast_vol(history: &FilteredHistory, days: usize) -> f64 {
    let variance: f64 = history.forecast_variances(days).iter().sum();
    (variance * TRADING_DAYS / days as f64).sqrt()
}

/// L3's implied half: L1 with its variance rescaled by (forecast realised
/// vol / the analysis vol)², about the forward. `None` without L1 or the
/// history the forecast comes from.
pub(crate) fn rescaled<'a>(
    request: &AnalysisRequest,
    l1: Option<&'a MarketImplied<'a>>,
    frame: &Frame,
) -> Option<Rescaled<&'a MarketImplied<'a>>> {
    let history = request.history.value()?;
    let days = trading_days(frame.first.days_from(frame.today));
    Rescaled::new(
        l1?,
        frame.forward,
        request.market.vol,
        forecast_vol(history, days),
    )
    .ok()
}

/// L3: the rescaled implied distribution and L2, pooled at
/// [`L3_IMPLIED_WEIGHT`].
pub(crate) fn calibrated<'a>(
    rescaled: Option<&'a Rescaled<&'a MarketImplied<'a>>>,
    l2: Option<&'a Historical>,
) -> Option<Pool<'a>> {
    Pool::new(vec![
        (L3_IMPLIED_WEIGHT, rescaled? as &dyn TerminalDistribution),
        (1.0 - L3_IMPLIED_WEIGHT, l2? as &dyn TerminalDistribution),
    ])
    .ok()
}

/// L4 at the horizon, when the request carries the fit; otherwise why not.
/// The fitted model is started at the chain's spot and stepped a trading
/// day at a time.
pub(crate) fn etp(request: &AnalysisRequest, frame: &Frame) -> Stat<Empirical> {
    let fit = match &request.etp {
        Stat::Value(fit) => fit,
        Stat::Unavailable(reason) => return Stat::Unavailable(reason.clone()),
    };
    let days = trading_days(frame.first.days_from(frame.today));
    let model = EtpModel {
        spot: frame.spot,
        ..fit.model
    };
    match model.distribution(days, L4_PATHS, L4_SEED) {
        Ok(l4) => Stat::Value(l4),
        Err(_) => Stat::unavailable(HISTORY_UNUSABLE),
    }
}

/// Why L3 cannot be built: it needs L1 and L2, and gives the first of
/// their reasons. With both, it is the rescaling that failed, on a
/// forecast vol the history does not give.
pub(crate) fn why_no_l3(l1: bool, l2: &Stat<Historical>) -> &str {
    match l2.reason() {
        _ if !l1 => NO_SURFACE,
        Some(reason) => reason.code(),
        None => HISTORY_UNUSABLE,
    }
}

/// The refusal for a chosen distribution that cannot be built here, for
/// `reason`.
pub(crate) fn no_model(chosen: Distribution, reason: &str) -> AppError {
    let name = match chosen {
        Distribution::L0 => "L0",
        Distribution::L1 => "L1",
        Distribution::L2 => "L2",
        Distribution::L3 => "L3",
        Distribution::L4 => "L4",
    };
    invalid(match reason {
        NO_SURFACE => {
            format!("{name} needs a vol surface, and none could be fitted to this chain")
        }
        NOT_VOLATILITY_ETP => {
            format!("{name} is a model of volatility ETPs, and this underlying is not marked one")
        }
        NO_HISTORY => {
            format!("{name} needs the underlying's price history, and there is none")
        }
        HISTORY_TOO_SHORT if chosen == Distribution::L4 => {
            format!("{name} needs more of the underlying's price history than there is")
        }
        HISTORY_TOO_SHORT => {
            format!(
                "{name} needs about a year of the underlying's price history, and there is less"
            )
        }
        HISTORY_UNUSABLE => {
            format!("{name} cannot be built from this underlying's price history")
        }
        other => {
            format!(
                "{name} needs the underlying's price history, and it could not be had ({other})"
            )
        }
    })
}

/// Analyses `request` against `chain`, stamping the result `computed_at`.
pub fn analyze(
    request: &AnalysisRequest,
    chain: &ChainSnapshot,
    computed_at: Timestamp,
) -> Result<Analysis, AppError> {
    let strategy = &request.strategy;
    let frame = Frame::of(request, chain)?;
    let Frame {
        cost,
        first,
        today,
        horizon,
        years,
        spot,
        forward,
    } = frame;
    let expiries = strategy.expiries();
    let MarketParams {
        vol,
        rate,
        carry_yield,
    } = request.market;
    let grid = SpotGrid::for_strategy(strategy, spot, vol, years).map_err(invalid)?;
    let evaluated_on = request.evaluate_on.unwrap_or(today);
    let l0 = Lognormal::new(forward, vol, years).map_err(invalid)?;
    let european = european_model(request, chain);
    let l1 = implied(request, european.as_ref(), &frame);
    let l2 = historical(request, &frame);
    let l3_implied = rescaled(request, l1.as_ref(), &frame);
    let l3 = calibrated(l3_implied.as_ref(), l2.value());
    let l4 = etp(request, &frame);
    let models: Vec<(Distribution, Option<&dyn TerminalDistribution>)> = vec![
        (Distribution::L0, Some(&l0)),
        (
            Distribution::L1,
            l1.as_ref().map(|d| d as &dyn TerminalDistribution),
        ),
        (
            Distribution::L2,
            l2.value().map(|d| d as &dyn TerminalDistribution),
        ),
        (
            Distribution::L3,
            l3.as_ref().map(|d| d as &dyn TerminalDistribution),
        ),
        (
            Distribution::L4,
            l4.value().map(|d| d as &dyn TerminalDistribution),
        ),
    ];
    let why_not = |d: Distribution| match d {
        Distribution::L2 => l2.reason().map_or(NO_HISTORY, |r| r.code()),
        Distribution::L3 => why_no_l3(l1.is_some(), &l2),
        Distribution::L4 => l4.reason().map_or(HISTORY_UNUSABLE, |r| r.code()),
        Distribution::L0 | Distribution::L1 => NO_SURFACE,
    };
    let chosen = request.model.distribution;
    let Some(chosen_index) = models
        .iter()
        .filter(|(_, m)| m.is_some())
        .position(|(d, _)| *d == chosen)
    else {
        return Err(no_model(chosen, why_not(chosen)));
    };
    let available: Vec<&dyn TerminalDistribution> = models.iter().filter_map(|(_, m)| *m).collect();
    let distribution = available[chosen_index];
    let percentiles = match chosen {
        // L0's lines are exact at ±1 log-sd, as M0-12 has them.
        Distribution::L0 => {
            let (low, high) = l0.sigma_lines();
            Percentiles {
                low,
                median: l0.median(),
                high,
            }
        }
        _ => Percentiles {
            low: distribution.quantile(normal_cdf(-1.0)),
            median: distribution.quantile(0.5),
            high: distribution.quantile(normal_cdf(1.0)),
        },
    };

    let inputs = Inputs {
        strategy,
        cost,
        request,
        chain,
        horizon,
        grid: &grid,
        distributions: &available,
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
            distribution: chosen,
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
        pop: shape.pops[chosen_index],
        comparison: {
            let mut pops = shape.pops.iter();
            models
                .iter()
                .map(|(d, m)| ModelPop {
                    distribution: *d,
                    pop: match m {
                        Some(_) => Stat::Value(*pops.next().expect("one POP per model")),
                        None => Stat::unavailable(why_not(*d)),
                    },
                })
                .collect()
        },
        percentiles,
        density: grid.points().iter().map(|&s| distribution.pdf(s)).collect(),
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
    /// One per available distribution, in [`Inputs::distributions`] order.
    pops: Vec<f64>,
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
        distributions,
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
        pops: distributions
            .iter()
            .map(|d| pop_at_expiry(&payoff, *d))
            .collect(),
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
    /// Every available distribution, L0 first.
    distributions: &'a [&'a dyn TerminalDistribution],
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
        distributions,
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
    // Evaluated today is evaluated now, with the hours to the close still
    // to run; on a later date, at that date's close.
    let now = if evaluated_on == today {
        profile.now()
    } else {
        profile.at(evaluated_on).map_err(invalid)?
    };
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
        pops: distributions
            .iter()
            .map(|d| probability_of_profit(&breakevens, |s| later.pnl_at(s), *d))
            .collect(),
    })
}

/// One expiry on the market model: at expiry the payoff needs no model, so
/// its extremes, breakevens and probability stay exact.
fn exact_at_expiry(shape: &mut Shape, inputs: &Inputs<'_>) -> Result<(), AppError> {
    let payoff = ExpiryPayoff::new(inputs.strategy, inputs.cost).map_err(invalid)?;
    shape.max_profit = payoff.max_profit();
    shape.max_loss = payoff.max_loss();
    shape.breakevens = payoff.breakevens();
    shape.pops = inputs
        .distributions
        .iter()
        .map(|d| pop_at_expiry(&payoff, *d))
        .collect();
    Ok(())
}

/// Trading days in `calendar` calendar days, for L2's daily steps.
fn trading_days(calendar: i64) -> usize {
    ((calendar.max(1) as f64 * TRADING_DAYS / 365.0).round() as usize).max(1)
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
