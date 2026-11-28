//! Types that cross the IPC boundary, and their TypeScript twins.
//!
//! These are the shell's own wire types, kept apart from the engine's types
//! so the engine never bends to the UI. Field names are camelCase on the
//! wire. Amounts the UI only displays are plain numbers; it does no
//! financial arithmetic with them.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vega_analytics::payoff::Extreme;
use vega_app::AppError;
use vega_app::analysis::{Analysis, Distribution, PricerModel, VolDynamics};
use vega_app::ports::Balances;
use vega_domain::{Decimal, Environment, Instrument, Right, Stat, Strategy, market_date};

use crate::fixtures::Fixture;

/// Asks for an analysis of one preset on one fixture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeRequest {
    pub fixture: String,
    pub preset: String,
    /// Calendar days after the chain's date to evaluate on; 0 is today.
    pub evaluate_days: u32,
}

/// A strategy the UI can offer on a fixture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PresetView {
    pub id: String,
    pub label: String,
}

/// An offline market as the symbol bar and date control need it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FixtureView {
    pub id: String,
    pub underlying: String,
    pub spot: f64,
    /// RFC 3339, UTC.
    pub as_of: String,
    /// The New York date of `asOf`, `YYYY-MM-DD`.
    pub as_of_date: String,
    pub presets: Vec<PresetView>,
}

impl FixtureView {
    pub fn of(fixture: &Fixture) -> Self {
        Self {
            id: fixture.id.to_string(),
            underlying: fixture.chain.underlying().to_string(),
            spot: fixture.chain.spot().as_f64(),
            as_of: rfc3339(fixture.chain.as_of()),
            as_of_date: market_date(fixture.chain.as_of()).to_string(),
            presets: fixture
                .presets
                .iter()
                .map(|p| PresetView {
                    id: p.id.to_string(),
                    label: p.label.to_string(),
                })
                .collect(),
        }
    }
}

/// A decimal for display; every value sent is far inside `f64` range.
fn to_f64(value: Decimal) -> f64 {
    f64::try_from(value).unwrap_or(f64::NAN)
}

fn rfc3339(at: vega_domain::Timestamp) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Call or put.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RightView {
    Call,
    Put,
}

/// One leg, as a chip in the strategy bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LegView {
    /// Signed: negative is short.
    pub quantity: i32,
    /// `YYYY-MM-DD`; absent for shares.
    pub expiry: Option<String>,
    pub strike: Option<f64>,
    pub right: Option<RightView>,
}

impl LegView {
    pub fn all(strategy: &Strategy) -> Vec<Self> {
        strategy
            .legs()
            .iter()
            .map(|leg| match &leg.instrument {
                Instrument::Option(c) => Self {
                    quantity: leg.quantity.get(),
                    expiry: Some(c.expiry.to_string()),
                    strike: Some(c.strike.as_f64()),
                    right: Some(match c.right {
                        Right::Call => RightView::Call,
                        Right::Put => RightView::Put,
                    }),
                },
                Instrument::Shares(_) => Self {
                    quantity: leg.quantity.get(),
                    expiry: None,
                    strike: None,
                    right: None,
                },
            })
            .collect()
    }
}

/// The best or worst outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExtremeView {
    Bounded { amount: f64, at: f64 },
    Unbounded,
    ModelDependent { low: f64, high: f64 },
}

impl From<Extreme> for ExtremeView {
    fn from(extreme: Extreme) -> Self {
        match extreme {
            Extreme::Bounded { amount, at } => Self::Bounded {
                amount: amount.as_f64(),
                at: to_f64(at),
            },
            Extreme::Unbounded => Self::Unbounded,
            Extreme::ModelDependent { low, high } => Self::ModelDependent {
                low: low.as_f64(),
                high: high.as_f64(),
            },
        }
    }
}

/// The model choices behind every number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AssumptionsView {
    pub distribution: String,
    pub vol_dynamics: String,
    pub pricer: String,
    pub as_of: String,
    pub vol: f64,
    pub rate: f64,
    pub carry_yield: f64,
}

/// Position sensitivities in screen units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GreeksView {
    /// Shares.
    pub delta: f64,
    /// Shares per $1.
    pub gamma: f64,
    /// Dollars per vol point.
    pub vega: f64,
    /// Dollars per calendar day.
    pub theta: f64,
}

/// The ±1σ lines and median at the horizon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PercentilesView {
    pub low: f64,
    pub median: f64,
    pub high: f64,
}

/// The expected move, or why there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ExpectedMoveView {
    Value { atm_strike: f64, amount: f64 },
    Unavailable { reason: String },
}

/// Everything about an analysis except its curves, which follow it as
/// binary arrays (see `payload`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisView {
    pub fixture: String,
    pub preset: String,
    pub underlying: String,
    pub spot: f64,
    pub legs: Vec<LegView>,
    pub assumptions: AssumptionsView,
    pub computed_at: String,
    /// Net amount paid to enter, in dollars: negative is a credit.
    pub entry_cost: f64,
    /// `YYYY-MM-DD`.
    pub horizon: String,
    /// `YYYY-MM-DD`: the date the evaluated curve, P&L and Greeks are for.
    pub evaluated_on: String,
    pub evaluate_days: u32,
    /// Calendar days from the chain's date to the horizon: the date
    /// control's range.
    pub days_to_horizon: u32,
    pub max_profit: ExtremeView,
    pub max_loss: ExtremeView,
    /// At the horizon, exact.
    pub breakevens: Vec<f64>,
    /// On the evaluated curve.
    pub breakevens_evaluated: Vec<f64>,
    pub pnl_at_spot: f64,
    pub greeks: GreeksView,
    pub pop: f64,
    pub percentiles: PercentilesView,
    pub expected_move: ExpectedMoveView,
    /// Length of each curve array.
    pub points: u32,
}

impl AnalysisView {
    pub fn of(analysis: &Analysis, strategy: &Strategy, request: &AnalyzeRequest) -> Self {
        let a = &analysis.assumptions;
        Self {
            fixture: request.fixture.clone(),
            preset: request.preset.clone(),
            underlying: analysis.underlying.to_string(),
            spot: analysis.spot.as_f64(),
            legs: LegView::all(strategy),
            assumptions: AssumptionsView {
                distribution: match a.distribution {
                    Distribution::L0 => "L0 lognormal".into(),
                },
                vol_dynamics: match a.vol_dynamics {
                    VolDynamics::StickyStrike => "Sticky strike".into(),
                },
                pricer: match a.pricer {
                    PricerModel::Black76 => "Black-76".into(),
                },
                as_of: rfc3339(a.as_of),
                vol: a.vol,
                rate: a.rate,
                carry_yield: a.carry_yield,
            },
            computed_at: rfc3339(analysis.computed_at),
            entry_cost: analysis.entry_cost.as_f64(),
            horizon: analysis.horizon.to_string(),
            evaluated_on: analysis.evaluated.date.to_string(),
            evaluate_days: request.evaluate_days,
            days_to_horizon: u32::try_from((analysis.horizon - market_date(a.as_of)).num_days())
                .unwrap_or(0),
            max_profit: analysis.max_profit.into(),
            max_loss: analysis.max_loss.into(),
            breakevens: analysis.breakevens.iter().map(|b| to_f64(*b)).collect(),
            breakevens_evaluated: analysis.breakevens_evaluated.clone(),
            pnl_at_spot: analysis.pnl_at_spot,
            greeks: GreeksView {
                delta: analysis.greeks.delta_shares,
                gamma: analysis.greeks.gamma_shares_per_dollar,
                vega: analysis.greeks.vega_per_point,
                theta: analysis.greeks.theta_per_day,
            },
            pop: analysis.pop,
            percentiles: PercentilesView {
                low: analysis.percentiles.low,
                median: analysis.percentiles.median,
                high: analysis.percentiles.high,
            },
            expected_move: match &analysis.expected_move {
                Stat::Value(m) => ExpectedMoveView::Value {
                    atm_strike: m.atm_strike.as_f64(),
                    amount: m.amount.as_f64(),
                },
                Stat::Unavailable(reason) => ExpectedMoveView::Unavailable {
                    reason: reason.code().to_string(),
                },
            },
            points: u32::try_from(analysis.grid.len()).expect("a grid has a few hundred points"),
        }
    }
}

/// Why a command failed, for the UI to show or ignore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, thiserror::Error)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum IpcError {
    /// A newer request replaced this one; the UI drops it silently.
    #[error("superseded")]
    Superseded,
    #[error("{message}")]
    Data { message: String },
    #[error("{message}")]
    Invalid { message: String },
    #[error("no fixture or preset called {name}")]
    NotFound { name: String },
}

impl From<AppError> for IpcError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::Superseded => Self::Superseded,
            AppError::Data(message) => Self::Data { message },
            AppError::Invalid(message) => Self::Invalid { message },
        }
    }
}

/// Paper or live, as the badge shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum EnvironmentView {
    Paper,
    Live,
}

impl From<Environment> for EnvironmentView {
    fn from(environment: Environment) -> Self {
        match environment {
            Environment::Paper => Self::Paper,
            Environment::Live => Self::Live,
        }
    }
}

/// The account's figures, for display only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BalancesView {
    pub net_liquidation: f64,
    pub day_pnl: f64,
    pub cash: f64,
    pub buying_power: f64,
    /// Null when the broker does not report it.
    pub options_buying_power: Option<f64>,
}

impl BalancesView {
    pub fn of(balances: &Balances) -> Self {
        Self {
            net_liquidation: balances.net_liquidation.as_f64(),
            day_pnl: balances.day_pnl.as_f64(),
            cash: balances.cash.as_f64(),
            buying_power: balances.buying_power.as_f64(),
            options_buying_power: balances.options_buying_power.value().map(|m| m.as_f64()),
        }
    }
}

/// What the top bar shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub environment: EnvironmentView,
    /// Null when no API keys are saved for this environment.
    pub balances: Option<BalancesView>,
}
