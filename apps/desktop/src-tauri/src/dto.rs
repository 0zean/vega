//! Types that cross the IPC boundary, and their TypeScript twins.
//!
//! These are the shell's own wire types, kept apart from the engine's types
//! so the engine never bends to the UI. Field names are camelCase on the
//! wire. Amounts the UI only displays are plain numbers; it does no
//! financial arithmetic with them.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vega_analytics::baseline::{Baseline, Rates};
use vega_analytics::market::SurfaceQuality;
use vega_analytics::payoff::Extreme;
use vega_app::AppError;
use vega_app::analysis::{
    Analysis, DEFAULT_BAND, Distribution, ModelChoice, PricerModel, VolDynamics,
};
use vega_app::chain::{ListedEntry, LiveChain};
use vega_app::ports::Balances;
use vega_domain::{
    ChainSide, Decimal, Environment, Expiry, Instrument, OccSymbol, Quote, Right, Stat, Strategy,
    market_date,
};

use crate::fixtures::{Fixture, Fixtures};

/// Asks for an analysis of a strategy from `source`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeRequest {
    pub source: AnalysisSource,
    /// Calendar days after the chain's date to evaluate on; 0 is today.
    pub evaluate_days: u32,
    /// The vol assumption for legs alive at the horizon.
    pub model: ModelRequest,
}

/// How surviving legs' vols move, and the IV band around them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelRequest {
    pub dynamics: DynamicsRequest,
    /// Half-width of the IV band, in vol points; 0 for none.
    pub band_points: f64,
    /// The distribution POP, the ±1σ lines and the density come from.
    pub distribution: DistributionKey,
}

impl Default for ModelRequest {
    fn default() -> Self {
        Self {
            dynamics: DynamicsRequest::StickyStrike,
            band_points: DEFAULT_BAND * 100.0,
            distribution: DistributionKey::L0,
        }
    }
}

/// A distribution level, as the UI names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum DistributionKey {
    L0,
    L1,
    L2,
    L3,
    L4,
}

impl DistributionKey {
    pub fn of(distribution: Distribution) -> Self {
        match distribution {
            Distribution::L0 => Self::L0,
            Distribution::L1 => Self::L1,
            Distribution::L2 => Self::L2,
            Distribution::L3 => Self::L3,
            Distribution::L4 => Self::L4,
        }
    }

    pub fn distribution(self) -> Distribution {
        match self {
            Self::L0 => Distribution::L0,
            Self::L1 => Distribution::L1,
            Self::L2 => Distribution::L2,
            Self::L3 => Distribution::L3,
            Self::L4 => Distribution::L4,
        }
    }
}

/// How the screen names a distribution level.
pub fn distribution_label(distribution: Distribution) -> &'static str {
    match distribution {
        Distribution::L0 => "L0 lognormal",
        Distribution::L1 => "L1 market-implied",
        Distribution::L2 => "L2 historical",
        Distribution::L3 => "L3 calibrated",
        Distribution::L4 => "L4 volatility ETP",
    }
}

/// The vol-dynamics control's choices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DynamicsRequest {
    StickyStrike,
    StickyMoneyness,
    /// β at a 30-day tenor; shorter tenors move by √(30 / days) more.
    SpotVolBeta {
        beta: f64,
    },
    TermRoll,
    /// Vol points added per expiry; expiries left out keep today's vol.
    Manual {
        offsets: Vec<OffsetRequest>,
    },
}

/// One manual vol offset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OffsetRequest {
    /// `YYYY-MM-DD`.
    pub expiry: String,
    pub points: f64,
}

impl ModelRequest {
    /// The engine's model choice, or why the request is not one.
    pub fn choice(&self) -> Result<ModelChoice, String> {
        if !(self.band_points.is_finite() && self.band_points >= 0.0) {
            return Err("the IV band must be zero or more vol points".into());
        }
        let vol_dynamics = match &self.dynamics {
            DynamicsRequest::StickyStrike => VolDynamics::StickyStrike,
            DynamicsRequest::StickyMoneyness => VolDynamics::StickyMoneyness,
            DynamicsRequest::SpotVolBeta { beta } if beta.is_finite() => VolDynamics::SpotVolBeta {
                beta_30_days: *beta,
            },
            DynamicsRequest::SpotVolBeta { .. } => {
                return Err("spot-vol beta must be a number".into());
            }
            DynamicsRequest::TermRoll => VolDynamics::TermRoll,
            DynamicsRequest::Manual { offsets } => VolDynamics::Manual {
                offsets: offsets
                    .iter()
                    .map(|o| {
                        let expiry = o
                            .expiry
                            .parse::<vega_domain::NaiveDate>()
                            .map(Expiry::new)
                            .map_err(|_| format!("{} is not a date", o.expiry))?;
                        if !o.points.is_finite() {
                            return Err(format!("the {} offset is not a number", o.expiry));
                        }
                        Ok((expiry, o.points / 100.0))
                    })
                    .collect::<Result<_, String>>()?,
            },
        };
        Ok(ModelChoice {
            vol_dynamics,
            band: self.band_points / 100.0,
            distribution: self.distribution.distribution(),
        })
    }
}

/// Where the strategy and its chain come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AnalysisSource {
    /// One of an offline fixture's presets, at the preset's own entry; or,
    /// with `legs`, those legs on the fixture's chain, entered at its mids:
    /// what the preset becomes once a leg of it is edited.
    Fixture {
        fixture: String,
        preset: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        legs: Option<Vec<LegRequest>>,
    },
    /// Explicit legs on the live chain last loaded for `underlying`,
    /// entered at the chain's mids.
    Live {
        underlying: String,
        legs: Vec<LegRequest>,
    },
}

/// One leg of a live strategy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LegRequest {
    /// The OCC symbol, as the chain drawer shows it.
    pub symbol: String,
    /// Contracts, signed: negative is short.
    pub quantity: i32,
    /// What the leg was entered at, per share, as decimal text: a held
    /// position's. When every leg of a live strategy has one, it is
    /// analysed at that cost and not at the chain's mids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub entry: Option<String>,
}

/// A strategy the UI can offer on a fixture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PresetView {
    pub id: String,
    pub label: String,
    /// One of the six templates, placed by its defaults on this chain and
    /// entered at mid; false for the fixture's own strategy with its
    /// stated entry.
    pub template: bool,
    /// Why this template has no default on this chain; null when it has.
    pub reason: Option<String>,
}

/// One leg of a template on a live chain, as the chain drawer would add it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TemplateLegView {
    /// The OCC symbol.
    pub symbol: String,
    pub leg: LegView,
}

/// A template with its defaults on a live chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TemplateView {
    pub id: String,
    pub label: String,
    /// Empty when the template has no default on this chain.
    pub legs: Vec<TemplateLegView>,
    /// Why not; null when it has.
    pub reason: Option<String>,
}

/// An offline market the symbol bar can switch to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FixtureChoice {
    pub id: String,
    pub underlying: String,
}

/// An offline market as the symbol bar and date control need it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FixtureView {
    pub id: String,
    /// Every offline market, this one included.
    pub fixtures: Vec<FixtureChoice>,
    pub underlying: String,
    pub spot: f64,
    /// RFC 3339, UTC.
    pub as_of: String,
    /// The New York date of `asOf`, `YYYY-MM-DD`.
    pub as_of_date: String,
    pub presets: Vec<PresetView>,
    /// Every contract the fixture's chain lists, expiries ascending: what a
    /// leg can be edited onto.
    pub expiries: Vec<ListedExpiryView>,
}

/// The contracts one expiry lists, strikes ascending.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ListedExpiryView {
    /// `YYYY-MM-DD`.
    pub expiry: String,
    pub strikes: Vec<StrikeRowView>,
}

impl FixtureView {
    pub fn of(fixture: &Fixture, all: &Fixtures) -> Self {
        Self {
            id: fixture.id.to_string(),
            fixtures: all
                .iter()
                .map(|f| FixtureChoice {
                    id: f.id.to_string(),
                    underlying: f.chain.underlying().to_string(),
                })
                .collect(),
            underlying: fixture.chain.underlying().to_string(),
            spot: fixture.chain.spot().as_f64(),
            as_of: rfc3339(fixture.chain.as_of()),
            as_of_date: market_date(fixture.chain.as_of()).to_string(),
            expiries: fixture
                .chain
                .slices()
                .iter()
                .map(|slice| ListedExpiryView {
                    expiry: slice.expiry().to_string(),
                    strikes: strike_rows(
                        fixture.chain.underlying(),
                        slice.expiry(),
                        slice.calls(),
                        slice.puts(),
                        fixture.chain.as_of(),
                    ),
                })
                .collect(),
            presets: fixture
                .presets
                .iter()
                .map(|p| PresetView {
                    id: p.id.to_string(),
                    label: p.label.to_string(),
                    template: false,
                    reason: None,
                })
                .chain(
                    vega_analytics::templates::TemplateKind::ALL
                        .into_iter()
                        .map(|kind| PresetView {
                            id: kind.id().to_string(),
                            label: kind.label().to_string(),
                            template: true,
                            reason: fixture.template_reason(kind),
                        }),
                )
                .collect(),
        }
    }
}

/// A decimal for display; every value sent is far inside `f64` range.
fn to_f64(value: Decimal) -> f64 {
    f64::try_from(value).unwrap_or(f64::NAN)
}

pub(crate) fn rfc3339(at: vega_domain::Timestamp) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Call or put.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RightView {
    Call,
    Put,
}

impl From<Right> for RightView {
    fn from(right: Right) -> Self {
        match right {
            Right::Call => Self::Call,
            Right::Put => Self::Put,
        }
    }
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
            .map(|leg| Self::of(&leg.instrument, leg.quantity.get()))
            .collect()
    }

    pub fn of(instrument: &Instrument, quantity: i32) -> Self {
        match instrument {
            Instrument::Option(c) => Self {
                quantity,
                expiry: Some(c.expiry.to_string()),
                strike: Some(c.strike.as_f64()),
                right: Some(c.right.into()),
            },
            Instrument::Shares(_) => Self {
                quantity,
                expiry: None,
                strike: None,
                right: None,
            },
        }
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

/// One expiry of the market model behind a live analysis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ExpiryMarketView {
    /// `YYYY-MM-DD`.
    pub expiry: String,
    /// `fitted`, `fallback` (the smile is its quotes) or `missing` (not on
    /// the surface).
    pub quality: String,
    /// The implied carry; zero when assumed.
    pub carry_yield: f64,
    pub carry_assumed: bool,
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
    /// The chain's own surface and carries, expiry by expiry; null when the
    /// analysis used the fixture's flat parameters.
    pub market: Option<Vec<ExpiryMarketView>>,
    /// The risk-free rate table behind a live analysis; null for a fixture,
    /// whose rate is its own.
    pub rates: Option<RatesView>,
}

/// The rate the table gives at one expiry's tenor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TenorRateView {
    /// `YYYY-MM-DD`.
    pub expiry: String,
    /// Calendar days from the chain's date to the expiry.
    pub days: u32,
    /// Continuously compounded, as a fraction.
    pub rate: f64,
}

/// The risk-free rates a live analysis used, and how far to trust them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RatesView {
    /// `YYYY-MM-DD`: the day the table says its rates are for.
    pub as_of: String,
    /// The rate at each of the strategy's expiries, earliest first.
    pub tenors: Vec<TenorRateView>,
    /// `assumed` when the built-in table stands in for yours, and
    /// `stale_rates` when the table is more than 90 days old.
    pub flags: Vec<String>,
    /// Why the built-in table is in use; null when the rates are yours or
    /// FRED's.
    pub why_assumed: Option<String>,
    /// Whose table it is.
    pub source: RateSourceView,
}

/// Where a rate table came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RateSourceView {
    /// Your own `rates.json`.
    Yours,
    /// Treasury yields as last read from FRED.
    Fred,
    /// The table built into the app.
    BuiltIn,
}

impl From<&crate::rates::Source> for RateSourceView {
    fn from(source: &crate::rates::Source) -> Self {
        match source {
            crate::rates::Source::File => Self::Yours,
            crate::rates::Source::Fred => Self::Fred,
            crate::rates::Source::BuiltIn { .. } => Self::BuiltIn,
        }
    }
}

impl RatesView {
    /// `table` as `strategy` uses it on a chain read at `chain_as_of`,
    /// judged for age at `now`.
    pub fn of(
        table: &crate::rates::RateTable,
        strategy: &Strategy,
        chain_as_of: vega_domain::Timestamp,
        now: vega_domain::Timestamp,
    ) -> Self {
        let today = vega_domain::market_date(chain_as_of);
        Self {
            as_of: table.as_of.to_string(),
            tenors: strategy
                .expiries()
                .iter()
                .map(|&expiry| TenorRateView {
                    expiry: expiry.to_string(),
                    days: u32::try_from((expiry.date() - today).num_days()).unwrap_or(0),
                    rate: table.rate_to(expiry, today),
                })
                .collect(),
            flags: table.flags(now),
            why_assumed: match &table.source {
                crate::rates::Source::File | crate::rates::Source::Fred => None,
                crate::rates::Source::BuiltIn { why } => Some(why.clone()),
            },
            source: (&table.source).into(),
        }
    }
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

/// One expiry's Greeks, in the units of [`GreeksView`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ExpiryGreeksView {
    /// `YYYY-MM-DD`.
    pub expiry: String,
    /// Calendar days from the evaluation date; 0 once expired.
    pub days: i64,
    pub greeks: GreeksView,
}

impl From<vega_analytics::profile::PositionGreeks> for GreeksView {
    fn from(g: vega_analytics::profile::PositionGreeks) -> Self {
        Self {
            delta: g.delta_shares,
            gamma: g.gamma_shares_per_dollar,
            vega: g.vega_per_point,
            theta: g.theta_per_day,
        }
    }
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

/// POP under one distribution, for the comparison row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ModelPopView {
    pub key: DistributionKey,
    pub label: String,
    /// Null when the model is unavailable here.
    pub pop: Option<f64>,
    /// Why it is unavailable: `no_surface` for L1; for L2 `no_history`
    /// (no bars), `history_too_short` (fewer than 250 daily returns),
    /// `history_unusable` (bars the filter cannot use) or `history_failed`
    /// (the bars could not be fetched; asked again at the next analysis).
    /// L3 needs L1 and L2 and gives the first of their reasons. L4 gives
    /// `not_volatility_etp` for an underlying not marked one, where it is
    /// not offered, and otherwise L2's reasons.
    pub reason: Option<String>,
}

/// One model's record on the scoreboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScoreRowView {
    pub key: DistributionKey,
    pub label: String,
    /// 1 for the best CRPS; rows that tie have the same rank.
    pub rank: u32,
    /// Whether another row has this rank.
    pub tied: bool,
    /// Mean CRPS over the origins every row was scored on (the board's
    /// `common_origins`), as a share of the price at each origin; lower is
    /// better.
    pub crps: f64,
    pub crps_error: f64,
    /// Mean log score over the same origins, per unit of relative price;
    /// higher is better.
    pub log_score: f64,
    /// Every origin this model was scored on.
    pub origins: u32,
    /// Of those, the origins the best row was scored on too.
    pub shared_origins: u32,
    /// Origins where a forecast was due and the model could not be fitted.
    pub unfitted: u32,
    /// How many of this model's outcomes fell in each tenth of its own
    /// forecast distribution, lowest first, over all its origins. Even
    /// counts are a calibrated model's.
    pub pit_tenths: Vec<u32>,
    /// The Kolmogorov–Smirnov statistic of those PITs against uniform: the
    /// largest gap between their share and the diagonal.
    pub ks: f64,
    /// `YYYY-MM-DD` of the first scored origin, for implied-based models,
    /// which can only be scored from when option history begins.
    pub scored_from: Option<String>,
}

/// Every model's past forecasts scored on what happened, best CRPS first,
/// on the origins all of them were scored on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScoreboardView {
    /// Trading days between a forecast and its outcome.
    pub horizon_days: u32,
    /// Origins every row was scored on: what each row's CRPS and log score
    /// are over. Zero when the rows have none in common; the scores are
    /// then each row's own and the ranks compare different periods.
    pub common_origins: u32,
    /// Where the scored prices came from: "synthetic history" for a
    /// fixture, or the live underlying's own closes and their first day.
    pub source: String,
    pub rows: Vec<ScoreRowView>,
    /// Whether L3 has earned the default on this board; null where the
    /// board has no L3 row.
    pub gate: Option<GateView>,
}

/// M11-06's gate between L0 and L3 on one board: L3 is the default only
/// when both were scored on at least `min_origins` origins and the
/// Diebold-Mariano statistic on their CRPS differences exceeds `critical`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GateView {
    pub l3_is_default: bool,
    /// Origins L0 and L3 were both scored on.
    pub origins: u32,
    pub min_origins: u32,
    /// Positive where L3 scored better; null where there is none to
    /// compute, or it is not finite.
    pub statistic: Option<f64>,
    pub critical: f64,
}

/// Everything about an analysis except its curves, which follow it as
/// binary arrays (see `payload`): the grid, the evaluated curve, the horizon
/// curve and the density, then the band's low and high edges when
/// `band_points` is set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisView {
    /// The request's source, echoed.
    pub source: AnalysisSource,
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
    /// Under the chosen vol dynamics.
    pub max_profit: ExtremeView,
    pub max_loss: ExtremeView,
    /// Across the IV band, when legs survive the horizon.
    pub max_profit_range: Option<ExtremeView>,
    pub max_loss_range: Option<ExtremeView>,
    /// The IV band's half-width in vol points; null when there is no band.
    pub band_points: Option<f64>,
    /// At the horizon: exact for one expiry, located on the grid for more.
    pub breakevens: Vec<f64>,
    /// On the evaluated curve.
    pub breakevens_evaluated: Vec<f64>,
    pub pnl_at_spot: f64,
    pub greeks: GreeksView,
    /// The same Greeks by expiry, earliest first; with any shares' delta
    /// they sum to `greeks`.
    pub greeks_by_expiry: Vec<ExpiryGreeksView>,
    /// Vega weighted by √(30 / days) per expiry, in dollars per vol point.
    pub tenor_weighted_vega: f64,
    /// Under the chosen distribution.
    pub pop: f64,
    /// POP under every distribution, L0 first.
    pub comparison: Vec<ModelPopView>,
    /// The model this underlying's analysis starts on: L3 where the
    /// scoreboard's gate says it has earned it, and otherwise L0.
    pub default_distribution: DistributionKey,
    pub percentiles: PercentilesView,
    pub expected_move: ExpectedMoveView,
    /// The underlying's scoreboard; null where there is no history to
    /// score on.
    pub scoreboard: Option<ScoreboardView>,
    /// Length of each curve array.
    pub points: u32,
}

impl AnalysisView {
    pub fn of(analysis: &Analysis, strategy: &Strategy, request: &AnalyzeRequest) -> Self {
        let a = &analysis.assumptions;
        Self {
            source: request.source.clone(),
            underlying: analysis.underlying.to_string(),
            spot: analysis.spot.as_f64(),
            legs: LegView::all(strategy),
            assumptions: AssumptionsView {
                distribution: distribution_label(a.distribution).into(),
                vol_dynamics: match &a.vol_dynamics {
                    VolDynamics::StickyStrike => "Sticky strike".into(),
                    VolDynamics::StickyMoneyness => "Sticky moneyness".into(),
                    VolDynamics::SpotVolBeta { beta_30_days } => {
                        format!("Spot-vol beta {beta_30_days:+.2}")
                    }
                    VolDynamics::TermRoll => "Term roll".into(),
                    VolDynamics::Manual { .. } => "Manual offsets".into(),
                },
                pricer: match a.pricer {
                    PricerModel::Black76 => "Black-76".into(),
                    PricerModel::LeisenReimer => "Leisen–Reimer".into(),
                },
                as_of: rfc3339(a.as_of),
                vol: a.vol,
                rate: a.rate,
                carry_yield: a.carry_yield,
                market: a.market.as_ref().map(|expiries| {
                    expiries
                        .iter()
                        .map(|e| ExpiryMarketView {
                            expiry: e.expiry.to_string(),
                            quality: match e.quality {
                                SurfaceQuality::Fitted => "fitted",
                                SurfaceQuality::Fallback => "fallback",
                                SurfaceQuality::Missing => "missing",
                            }
                            .into(),
                            carry_yield: e.carry_yield.value().copied().unwrap_or(0.0),
                            carry_assumed: e.carry_assumed,
                        })
                        .collect()
                }),
                rates: None,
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
            max_profit_range: analysis.max_profit_range.map(Into::into),
            max_loss_range: analysis.max_loss_range.map(Into::into),
            band_points: analysis.band.as_ref().map(|b| b.width * 100.0),
            breakevens: analysis.breakevens.iter().map(|b| to_f64(*b)).collect(),
            breakevens_evaluated: analysis.breakevens_evaluated.clone(),
            pnl_at_spot: analysis.pnl_at_spot,
            greeks: analysis.greeks.into(),
            greeks_by_expiry: analysis
                .greeks_by_expiry
                .iter()
                .map(|b| ExpiryGreeksView {
                    expiry: b.expiry.to_string(),
                    days: b.days,
                    greeks: b.greeks.into(),
                })
                .collect(),
            tenor_weighted_vega: analysis.tenor_weighted_vega,
            pop: analysis.pop,
            comparison: analysis
                .comparison
                .iter()
                .map(|m| ModelPopView {
                    key: DistributionKey::of(m.distribution),
                    label: distribution_label(m.distribution).into(),
                    pop: m.pop.value().copied(),
                    reason: m.pop.reason().map(|r| r.code().to_string()),
                })
                .collect(),
            default_distribution: DistributionKey::L0,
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
            scoreboard: None,
            points: u32::try_from(analysis.grid.len()).expect("a grid has a few hundred points"),
        }
    }
}

impl ScoreboardView {
    pub fn of(rows: &[crate::history::ScoreRow], horizon_days: usize, source: &str) -> Self {
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Self {
            horizon_days: count(horizon_days),
            common_origins: count(rows.first().map_or(0, |row| row.common)),
            source: source.into(),
            gate: crate::history::gate(rows).map(|decision| {
                let gate = vega_analytics::calibrated::Gate::default();
                GateView {
                    l3_is_default: decision.candidate_is_default,
                    origins: count(decision.origins),
                    min_origins: count(gate.min_origins),
                    statistic: decision.statistic.filter(|s| s.is_finite()),
                    critical: gate.critical,
                }
            }),
            rows: rows
                .iter()
                .map(|row| ScoreRowView {
                    key: DistributionKey::of(row.distribution),
                    label: distribution_label(row.distribution).into(),
                    rank: count(row.standing.rank),
                    tied: row.standing.tied,
                    crps: row.standing.crps.value,
                    crps_error: row.standing.crps.error,
                    log_score: row.standing.log_score.value,
                    origins: count(row.record.scores.len()),
                    shared_origins: count(row.standing.shared_with_best),
                    unfitted: count(row.record.unfitted.len()),
                    pit_tenths: row
                        .record
                        .pit_histogram(10)
                        .into_iter()
                        .map(count)
                        .collect(),
                    ks: row.record.ks_statistic(),
                    scored_from: row
                        .distribution
                        .implied_based()
                        .then(|| row.scored_from.map(|d| d.to_string()))
                        .flatten(),
                })
                .collect(),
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
    /// A ticket refused before any order check ran: `offline_source`,
    /// `holdings_not_read`, `not_held` or `exceeds_holding`; a review
    /// refused for `unresolved_order`; or a submission left `unanswered`.
    #[error("{message}")]
    Refused { code: String, message: String },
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

/// A pair of API keys to save, as typed in Settings. It comes in and never
/// goes out: it cannot be serialised, and prints without its keys.
///
/// ```compile_fail
/// fn serialisable<T: serde::Serialize>() {}
/// serialisable::<vega_desktop::dto::SaveKeysRequest>();
/// ```
///
/// The same lines compile for a reply, so the failure above is about the
/// request and nothing else:
///
/// ```
/// fn serialisable<T: serde::Serialize>() {}
/// serialisable::<vega_desktop::dto::SettingsView>();
/// ```
#[derive(Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SaveKeysRequest {
    pub environment: EnvironmentView,
    pub key_id: String,
    pub secret_key: String,
}

impl std::fmt::Debug for SaveKeysRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SaveKeysRequest({:?}, ***)", self.environment)
    }
}

/// A FRED API key to save, as typed in Settings. Like [`SaveKeysRequest`]
/// it comes in and never goes out (plan unit M8-07, check 7):
///
/// ```compile_fail
/// fn serialisable<T: serde::Serialize>() {}
/// serialisable::<vega_desktop::dto::SaveFredKeyRequest>();
/// ```
#[derive(Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SaveFredKeyRequest {
    pub key: String,
}

impl std::fmt::Debug for SaveFredKeyRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SaveFredKeyRequest(***)")
    }
}

/// The rate table in use, as Settings shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RatesStatusView {
    pub source: RateSourceView,
    /// `YYYY-MM-DD`: the day the table's rates are for.
    pub as_of: String,
    /// The last attempt to update the rates from FRED failed: that they
    /// were not updated, and why. Null when it worked or none was made.
    pub problem: Option<String>,
}

/// What the Settings drawer shows. Of a key it says only whether one is
/// saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    /// The environment this session is on, fixed since it started.
    pub environment: EnvironmentView,
    /// A pair is saved in the keychain for paper, and for live.
    pub paper_keys: bool,
    pub live_keys: bool,
    /// An account is connected for this session's environment.
    pub connected: bool,
    /// The environment the next session starts on. Live is offered only
    /// while `liveKeys` is true.
    pub next_environment: EnvironmentView,
    /// No account is connected: the app opens on this drawer.
    pub needs_keys: bool,
    /// A FRED API key is saved in the keychain.
    pub fred_key: bool,
    /// The risk-free rates in use.
    pub rates: RatesStatusView,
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
    /// Live orders may be sent: only on the live environment, and only once
    /// enabled for this session. The top bar shows it whenever it is on.
    pub live_trading: bool,
}

/// Asks for an order ticket on `source`'s strategy, opening it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TicketRequest {
    pub source: AnalysisSource,
    /// The net limit per unit, dollars per share, positive a debit, as
    /// typed. Null for the default: the mid, to the cent.
    pub limit: Option<String>,
    /// A trade against the position `source` names, such as an adjustment
    /// the explorer suggests, instead of opening it. Legs that reduce what
    /// is held close it.
    pub trades: Option<Vec<TradeRequest>>,
    /// An order on one of the journal's positions, instead of opening
    /// `source`'s strategy: its fills join that position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub position: Option<PositionTicket>,
}

/// An order on a position the journal holds, by its id in the Positions
/// drawer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PositionTicket {
    /// Every leg reversed, closing.
    Close { strategy: u32 },
    /// The whole of `leg` closed and the same quantity opened in `to`,
    /// both OCC symbols.
    Roll {
        strategy: u32,
        leg: String,
        to: String,
    },
}

impl PositionTicket {
    pub fn strategy(&self) -> u32 {
        match self {
            Self::Close { strategy } | Self::Roll { strategy, .. } => *strategy,
        }
    }
}

/// One open leg of a position, at its mark.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PositionLegView {
    /// The OCC symbol, or the stock's.
    pub symbol: String,
    pub leg: LegView,
    /// The average price it was entered at, per share, as decimal text;
    /// null when a fill's price for this leg is not known.
    pub entry: Option<String>,
    /// What it cost to open, negative for a credit.
    pub cost: Option<String>,
    /// The mid of a fresh two-sided quote; null without one.
    pub mark: Option<String>,
    /// Why there is no mark, as a code such as `quote_one_sided`.
    pub mark_problem: Option<String>,
    pub unrealised: Option<String>,
}

/// One of the journal's strategies with its profit and loss. Amounts are
/// decimal text, in dollars.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PositionView {
    pub id: u32,
    pub underlying: String,
    /// `order` (the fills of one multi-leg order) or `manual` (grouped by
    /// hand).
    pub origin: String,
    /// False once every leg nets to zero.
    pub open: bool,
    pub legs: Vec<PositionLegView>,
    /// Net cost of what is open; null with `problem`.
    pub cost: Option<String>,
    pub realised: Option<String>,
    /// The legs that have a mark, summed.
    pub unrealised: Option<String>,
    /// Legs left out of `unrealised` for want of a mark: with any, it is
    /// not the position's.
    pub missing: Vec<String>,
    /// Why cost and P&L are not known: `no_fill_price` when a fill's price
    /// for some leg was never reported.
    pub problem: Option<String>,
    /// When the marks' quotes were fetched, as `HH:MM:SS ET`; null when no
    /// chain is loaded for the underlying.
    pub marks_as_of: Option<String>,
    /// The profit target and loss limit kept with the position, as profit
    /// and loss in dollars: the target above zero, the limit below. Null
    /// where none is set.
    pub target: Option<f64>,
    pub limit: Option<f64>,
}

/// One leg's share of one fill that belongs to no strategy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LotView {
    pub id: u32,
    pub underlying: String,
    pub symbol: String,
    /// Contracts or shares, negative when sold.
    pub quantity: i32,
    pub price: Option<String>,
}

/// The Positions drawer: every strategy the journal holds, and the fills
/// that belong to none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PositionsView {
    pub positions: Vec<PositionView>,
    pub ungrouped: Vec<LotView>,
    pub journal_problem: Option<String>,
}

/// One instrument traded: an OCC option symbol or the underlying's, and
/// the quantity, positive bought.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TradeRequest {
    pub symbol: String,
    pub quantity: i32,
}

/// Asks for the hedge strip and explorer for `source`'s strategy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HedgeRequest {
    pub source: AnalysisSource,
    /// The chart's grid, on which each candidate's P&L change is returned.
    pub grid: Vec<f64>,
    /// Proportional cost of trading the hedge: 0.002 is 20 basis points.
    pub cost: f64,
    /// Risk aversion: higher is a tighter band ("tight ↔ loose").
    pub risk_aversion: f64,
    /// Expected change in IV per $1 move at the 30-day tenor (M5-02): what
    /// is used when no response has been fitted for the underlying.
    pub spot_vol_per_dollar: f64,
    pub hard_to_borrow: bool,
    /// The journal's position the strategy on screen was loaded from, when
    /// it was: its P&L against its own target and loss limit raises
    /// `targetReached` and `stopReached` (M10-08). Null for anything else.
    #[serde(default)]
    pub position: Option<u32>,
}

/// One adjustment, ranked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CandidateView {
    /// `shares`, `rollDown`, `rollUp`, `addLong`, `removeLong`,
    /// `closeHalf` or `closeAll`.
    pub kind: String,
    pub label: String,
    /// What to trade: what a ticket is pre-filled with.
    pub trades: Vec<TradeRequest>,
    /// Dollars paid at a realistic fill, negative when received, and what
    /// that fill costs over mid; exact decimal text.
    pub cash: String,
    pub friction: String,
    /// CVaR of the position afterwards, and the change from now: positive
    /// when tail risk falls.
    pub cvar: f64,
    pub cvar_reduction: f64,
    /// CVaR removed per dollar of friction; null when there is no friction.
    pub per_dollar: Option<f64>,
    /// Added to the P&L at the first expiry, point by point on the request's
    /// grid, cash included: the candidate's curve is the current one plus
    /// this.
    pub change: Vec<f64>,
}

/// The implied vol's response to spot as fitted for the underlying, from
/// the archive's 30-day IV and the bar history (M10-05, M11-03).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SpotVolView {
    /// β: the change in 30-day IV for a rise of 100% in spot, after
    /// shrinkage. What the adjusted delta uses, as β / spot per dollar.
    pub beta: f64,
    /// The fitted slope before shrinkage.
    pub raw: f64,
    /// Daily changes fitted.
    pub days: u32,
    /// The weight the fit keeps: days / (days + 60).
    pub shrinkage: f64,
    /// β / spot: the change in IV per $1 at today's spot.
    pub per_dollar: f64,
}

/// The scenario grid (M5-01): the position's value with spot moved and IV
/// shocked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScenarioView {
    /// Spot moves as shares of today's spot: −0.20 is 20% lower.
    pub spot_moves: Vec<f64>,
    /// IV shocks at the 30-day tenor, in vol; each leg's is scaled by
    /// √(30 / days to its expiry).
    pub iv_shocks: Vec<f64>,
    /// The underlying's price in each column.
    pub spots: Vec<f64>,
    /// `values[i][j]`: dollars under `ivShocks[i]` with spot at `spots[j]`.
    pub values: Vec<Vec<f64>>,
    /// The position's value now.
    pub current: f64,
}

/// One band width in the policy simulation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PolicyRowView {
    /// The band's half-width in shares; null is never hedging.
    pub half_width: Option<f64>,
    /// Mean dollars paid in trading costs per path.
    pub mean_cost: f64,
    /// Mean and variance of the hedged P&L to the first expiry.
    pub hedged_mean: f64,
    pub hedged_variance: f64,
    /// Mean trades per path.
    pub trades: f64,
}

/// The policy simulation (M5-05): the band replayed over simulated paths
/// to the first expiry at five widths, narrowest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PolicyView {
    pub paths: u32,
    /// Times the hedge is looked at on each path.
    pub steps: u32,
    /// Mean and variance of the P&L left unhedged.
    pub unhedged_mean: f64,
    pub unhedged_variance: f64,
    /// The band on the strip, for marking its row.
    pub half_width: f64,
    pub rows: Vec<PolicyRowView>,
}

/// Asks for the hedge plan of `analysis`'s strategy (M10-09), on that
/// analysis's evaluation date and vol dynamics. The rest is as
/// [`HedgeRequest`] has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HedgePlanRequest {
    pub analysis: AnalyzeRequest,
    /// Proportional cost of trading the hedge: 0.002 is 20 basis points.
    pub cost: f64,
    /// Risk aversion: higher is a tighter band.
    pub risk_aversion: f64,
    /// Expected change in IV per $1 move at the 30-day tenor, used when no
    /// response has been fitted for the underlying.
    pub spot_vol_per_dollar: f64,
    pub hard_to_borrow: bool,
}

/// One step of the hedge plan: the price at which adjusted delta reaches
/// the band's edge, and what to do there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanStepView {
    pub price: f64,
    /// The move from spot, as a fraction: −0.099 is 9.9% down.
    pub change: f64,
    /// Adjusted delta there, in shares, before the trade and after it.
    pub delta: f64,
    pub delta_after: f64,
    /// `shares`, or an explorer candidate's kind where shares would have
    /// to be sold short and cannot be: `rollDown`, `rollUp`, `addLong`,
    /// `removeLong`, `closeHalf` or `closeAll`.
    pub kind: String,
    /// The trade in words: "Sell 6 UVXY".
    pub label: String,
    pub trades: Vec<TradeRequest>,
    /// What the trade costs, in dollars: shares × price × the proportional
    /// cost, or an option trade's friction over mid.
    pub cost: f64,
    /// The position's profit or loss on arriving, on the evaluation date,
    /// less the cost of the steps before this one. The hedges' own gains
    /// and losses are not in it.
    pub pnl: f64,
}

/// The steps on one side of spot, nearest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanSideView {
    pub steps: Vec<PlanStepView>,
    /// Why there is no further step: `complete` (it has three), `noCrossing`
    /// (adjusted delta does not reach an edge of the band again across the
    /// grid), `noGamma` (no gamma, so no band), `noTrade` (nothing to name
    /// at the next edge: no whole share, or no shares to sell and no option
    /// candidate that brings delta inside the band) or `closed` (the last
    /// step closed the position).
    pub ended: String,
}

/// The hedge plan (M10-09): what to do, and at what price, if the
/// underlying falls and if it rises.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HedgePlanView {
    pub spot: f64,
    /// The date the plan is drawn up for.
    pub evaluated_on: String,
    /// Adjusted delta at spot on that date, and the band's half-width, in
    /// shares.
    pub adjusted_delta: f64,
    pub half_width: f64,
    pub hard_to_borrow: bool,
    pub below: PlanSideView,
    pub above: PlanSideView,
}

/// The hedge strip: deltas, band, triggers and prompts, and the explorer's
/// candidates, best first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HedgeView {
    /// Black-Scholes and adjusted delta, in shares.
    pub delta: f64,
    pub adjusted_delta: f64,
    /// The no-trade band's half-width, in shares.
    pub half_width: f64,
    /// The spot prices at which adjusted delta reaches the band's edge;
    /// null when it does not within half to one and a half times spot.
    pub trigger_below: Option<f64>,
    pub trigger_above: Option<f64>,
    /// `hedgeDelta`, `targetReached`, `stopReached`, `expiryRisk`,
    /// `assignmentShortStock` or `volOutsideBand`; and on the afternoon a leg expires, from
    /// 15:00, 15:15 and 15:30 New York, `expiryExerciseClosed`,
    /// `expiryOpeningStopped` and `expiryLiquidation`.
    pub prompts: Vec<String>,
    /// CVaR of the position as it stands, to the first expiry.
    pub cvar_before: f64,
    /// Adjustments to a position the account holds; empty for anything
    /// else, with `explorer_note` saying why.
    pub candidates: Vec<CandidateView>,
    /// Why there are no candidates; null when there are.
    pub explorer_note: Option<String>,
    /// Short shares are not a practical hedge: the broker's record of the
    /// stock says it is hard to borrow or cannot be sold short, or the
    /// request said so. No candidate sells shares short then.
    pub hard_to_borrow: bool,
    /// The fitted IV response the adjusted delta used; null when there is
    /// no archive or history to fit one on, and the request's own figure
    /// was used.
    pub spot_vol: Option<SpotVolView>,
    /// Today's scenario grid.
    pub scenarios: ScenarioView,
}

/// The most an order's position can lose, as the ticket states it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MaxLossView {
    /// Exact at expiry: every leg expires together.
    Exact {
        amount: String,
    },
    /// A bound, for legs on several expiries: the loss at the first expiry
    /// if the later legs were worth only their intrinsic value, which is
    /// what buying power is held against. The analysis gives the loss on
    /// the model.
    Bound {
        amount: String,
    },
    Unbounded,
    /// Not stated: an adjustment changes a position, and its effect is
    /// the candidate's curve on the chart.
    NotShown,
}

/// One leg of a ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TicketLegView {
    pub symbol: String,
    /// `buy` or `sell`.
    pub side: String,
    /// `open` or `close`.
    pub intent: String,
    /// Per unit, in lowest terms.
    pub ratio: u32,
}

/// One order of a sequenced plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanOrderView {
    pub legs: Vec<TicketLegView>,
    pub quantity: u32,
}

/// A structure too large for one order, as several, in sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    pub orders: Vec<PlanOrderView>,
    /// What entering in pieces risks.
    pub warning: String,
}

/// What asking the broker about an unanswered order found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedView {
    pub client_order_id: String,
    /// The order's id at the broker; null when the broker holds no such
    /// order, so nothing was sent and the ticket can be reviewed again.
    pub broker_id: Option<String>,
    pub journal_problem: Option<String>,
}

/// An order ticket: the order, its market, and what review will check.
/// Prices are exact decimal text, dollars per share of one unit, positive
/// a debit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TicketView {
    pub underlying: String,
    pub legs: Vec<TicketLegView>,
    /// Units of the leg ratio.
    pub quantity: u32,
    /// Buying at the ask and selling at the bid.
    pub natural: String,
    pub mid: String,
    /// Buying at the bid and selling at the ask.
    pub opposite: String,
    pub limit: String,
    /// Raised before review, e.g. a limit beyond the natural price.
    pub warning: Option<String>,
    /// The local buying-power estimate at the limit, in dollars; null when
    /// it cannot be made.
    pub buying_power: Option<String>,
    pub max_loss: MaxLossView,
    /// Why review would refuse the order; null when it would pass.
    pub problem: Option<String>,
    /// Set when the problem is the age or quality of the prices:
    /// `stale_chain` (reload the chain and price again), `quote_crossed`,
    /// `quote_one_sided`, `quote_empty` or `quote_stale`. Null otherwise.
    pub problem_code: Option<String>,
    /// When the chain these prices come from was fetched, as New York
    /// time, `HH:MM:SS ET`; null if it was never fetched by the clock.
    pub quotes_as_of: Option<String>,
    /// Said when the ticket is priced outside the regular session, from
    /// the market's last quotes; null while the market is open.
    pub session_note: Option<String>,
    /// For a structure of more legs than one order holds: how to enter it
    /// as several orders. Null otherwise, and when it cannot be split.
    pub plan: Option<PlanView>,
    pub environment: EnvironmentView,
}

/// A ticket that passed review: `reviewId` is what submit takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReviewedView {
    pub review_id: String,
    pub ticket: TicketView,
}

/// Where an order sent this session stands, as the trade stream reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OrderStatusView {
    pub broker_id: String,
    /// `working`, `partiallyFilled`, `filled`, `canceled`, `expired`,
    /// `rejected` or `replaced`.
    pub state: String,
    /// Units filled so far, as decimal text.
    pub filled: String,
    /// Why it was rejected, or what replaced it.
    pub detail: Option<String>,
    /// Why the journal's record of orders and fills may be incomplete;
    /// null while it is keeping up.
    pub journal_problem: Option<String>,
}

/// An order the broker accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SubmittedView {
    pub broker_id: String,
    pub client_order_id: String,
    /// Set when the order was sent but the journal could not record it.
    pub journal_problem: Option<String>,
}

/// An order that can still change, from this session or an earlier one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OpenOrderView {
    pub client_order_id: String,
    /// What cancel takes; null until the broker has answered.
    pub broker_id: Option<String>,
    pub underlying: String,
    pub legs: Vec<TicketLegView>,
    /// Units of the leg ratio.
    pub quantity: u32,
    /// The net limit per unit, as decimal text.
    pub limit: String,
    /// `pending` (recorded, no answer from the broker yet), `working` or
    /// `partiallyFilled`.
    pub state: String,
    /// Units filled so far, as decimal text.
    pub filled: String,
}

/// The orders still open, and whether the journal is keeping up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OpenOrdersView {
    pub orders: Vec<OpenOrderView>,
    pub journal_problem: Option<String>,
    /// How many fills this session knows of, on open orders and finished
    /// ones. When it moves, the account's balances have changed.
    pub fills: u32,
}

/// Asks for the live chain of one underlying.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChainRequest {
    pub underlying: String,
    /// Also return adjusted (non-standard) series, flagged.
    pub include_nonstandard: bool,
}

/// What the screen is showing live, for the quote stream: an underlying
/// and the OCC symbols of the legs on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct QuoteWatchRequest {
    pub underlying: String,
    pub legs: Vec<String>,
}

/// What the quote stream tells the screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum QuoteEvent {
    /// The quotes that moved in the last window, at most ten times a
    /// second. The chain the shell holds already has them.
    Quotes {
        underlying: String,
        /// RFC 3339, UTC: the latest moment any quote of the chain
        /// describes now.
        as_of: String,
        quotes: Vec<QuoteCellView>,
    },
    /// Whether quotes are being streamed. When they are not, the chain is
    /// only as fresh as its last reload.
    Status { streaming: bool },
}

/// One contract's market in a chain row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct QuoteCellView {
    /// The OCC symbol: what identifies a leg added from this cell.
    pub symbol: String,
    pub bid: f64,
    pub ask: f64,
    /// Older than the chain's staleness limit when the chain was read.
    pub stale: bool,
}

/// The call and put at one strike of one expiry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StrikeRowView {
    pub strike: f64,
    /// Null when no call is listed at this strike.
    pub call: Option<QuoteCellView>,
    pub put: Option<QuoteCellView>,
}

/// Every strike of one expiry, ascending, with its baseline figures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ExpiryView {
    /// `YYYY-MM-DD`.
    pub expiry: String,
    /// Calendar days from the chain's New York date.
    pub days: i32,
    /// At-the-money implied vol at the forward; null when the ATM quotes
    /// are missing, one-sided or stale.
    pub atm_iv: Option<f64>,
    /// True when the expiry is not on the model's surface, so its ATM vol
    /// is read from the two quotes around its forward instead.
    pub atm_from_quotes: bool,
    /// Per share; null when a needed quote is missing.
    pub expected_move: Option<f64>,
    pub strikes: Vec<StrikeRowView>,
}

/// An adjusted series: it delivers something other than 100 shares, prices
/// differently, and Alpaca accepts only closing orders on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct NonstandardView {
    /// The OCC symbol, whose root (`UVXY1`) marks the adjustment.
    pub symbol: String,
    /// `YYYY-MM-DD`.
    pub expiry: String,
    pub strike: f64,
    pub right: RightView,
    pub bid: f64,
    pub ask: f64,
}

/// IV rank and percentile of the 30-day IV.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IvStandingView {
    /// (IV − low) / (high − low) over the lookback and today, in [0, 1].
    pub rank: f64,
    /// The share of lookback days with a lower IV, in [0, 1].
    pub percentile: f64,
    /// Trading days of history used, at most 252.
    pub lookback_days: u32,
}

impl IvStandingView {
    pub fn of(standing: &vega_analytics::iv_history::IvStanding) -> Self {
        Self {
            rank: standing.rank,
            percentile: standing.percentile,
            lookback_days: u32::try_from(standing.lookback_days).unwrap_or(u32::MAX),
        }
    }
}

/// A live chain as the chain drawer shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChainView {
    pub underlying: String,
    pub spot: f64,
    /// RFC 3339, UTC: the latest moment any quote describes.
    pub as_of: String,
    /// The 30-day constant-maturity implied vol; null when no expiry has
    /// an ATM vol.
    pub iv30: Option<f64>,
    /// Where IV30 stands against the archived history; null with no
    /// archive, no history or no IV30.
    pub iv_standing: Option<IvStandingView>,
    /// The risk-free rate the forwards, and so the vols, assume.
    pub assumed_rate: f64,
    /// Standard contracts only, expiries ascending.
    pub expiries: Vec<ExpiryView>,
    /// The six templates with their defaults on this chain, in the
    /// picker's order.
    pub templates: Vec<TemplateView>,
    /// Adjusted series, flagged by being here; empty unless asked for.
    pub nonstandard: Vec<NonstandardView>,
}

fn cell(symbol: OccSymbol, quote: Quote, as_of: vega_domain::Timestamp) -> QuoteCellView {
    QuoteCellView {
        symbol: symbol.to_string(),
        bid: quote.bid().as_f64(),
        ask: quote.ask().as_f64(),
        stale: as_of - quote.at() > crate::commands::STALE_AFTER,
    }
}

/// Calls and puts side by side, one row per strike either lists.
fn strike_rows(
    underlying: &vega_domain::Symbol,
    expiry: Expiry,
    calls: &ChainSide,
    puts: &ChainSide,
    as_of: vega_domain::Timestamp,
) -> Vec<StrikeRowView> {
    let mut calls = calls.rows().peekable();
    let mut puts = puts.rows().peekable();
    let mut rows = Vec::with_capacity(calls.len().max(puts.len()));
    let symbol = |right, strike| {
        OccSymbol::new(underlying.clone(), expiry, right, strike)
            .expect("a listed contract's expiry is writable in OCC form")
    };
    loop {
        let strike = match (calls.peek(), puts.peek()) {
            (None, None) => return rows,
            (Some(c), None) => c.contract.strike,
            (None, Some(p)) => p.contract.strike,
            (Some(c), Some(p)) => c.contract.strike.min(p.contract.strike),
        };
        let call = calls
            .next_if(|r| r.contract.strike == strike)
            .map(|r| cell(symbol(Right::Call, strike), r.quote, as_of));
        let put = puts
            .next_if(|r| r.contract.strike == strike)
            .map(|r| cell(symbol(Right::Put, strike), r.quote, as_of));
        rows.push(StrikeRowView {
            strike: strike.as_f64(),
            call,
            put,
        });
    }
}

impl ChainView {
    /// `figures` must be `chain`'s baseline, computed with `rates`.
    pub fn of(chain: &LiveChain, figures: &Baseline, rates: Rates) -> Self {
        let snapshot = &chain.snapshot;
        Self {
            underlying: snapshot.underlying().to_string(),
            spot: snapshot.spot().as_f64(),
            as_of: rfc3339(snapshot.as_of()),
            iv30: figures.iv30.value().copied(),
            iv_standing: None,
            assumed_rate: rates.rate,
            expiries: snapshot
                .slices()
                .iter()
                .zip(&figures.expiries)
                .map(|(slice, figures)| ExpiryView {
                    expiry: slice.expiry().to_string(),
                    days: i32::try_from(figures.days).unwrap_or(i32::MAX),
                    atm_iv: figures.atm_iv.value().map(|a| a.vol),
                    atm_from_quotes: figures.source
                        == vega_analytics::baseline::AtmSource::QuotesOnImpliedCarry,
                    expected_move: figures.expected_move.value().map(|m| m.amount.as_f64()),
                    strikes: strike_rows(
                        snapshot.underlying(),
                        slice.expiry(),
                        slice.calls(),
                        slice.puts(),
                        snapshot.as_of(),
                    ),
                })
                .collect(),
            templates: Vec::new(),
            nonstandard: chain.nonstandard.iter().map(NonstandardView::of).collect(),
        }
    }
}

impl NonstandardView {
    fn of(entry: &ListedEntry) -> Self {
        let c = &entry.contract;
        Self {
            symbol: entry.symbol.to_string(),
            expiry: c.expiry.to_string(),
            strike: c.strike.as_f64(),
            right: c.right.into(),
            bid: entry.quote.bid().as_f64(),
            ask: entry.quote.ask().as_f64(),
        }
    }
}

/// Asks for the path statistics of the strategy `analysis` names, on the
/// same model. They take longer than the curves, so the screen asks for
/// them once the curves are drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StatisticsRequest {
    pub analysis: AnalyzeRequest,
    /// A profit target in dollars, above zero, for P(target). Null for
    /// none.
    pub target: Option<f64>,
    /// A loss limit as profit and loss in dollars, below zero: −150 closes
    /// at a $150 loss. With a target it gives the managed figures. Null
    /// for none.
    #[serde(default)]
    pub limit: Option<f64>,
}

/// A simulated figure and its Monte Carlo standard error.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EstimateView {
    pub value: f64,
    pub error: f64,
}

impl From<vega_analytics::path_stats::Estimate> for EstimateView {
    fn from(estimate: vega_analytics::path_stats::Estimate) -> Self {
        Self {
            value: estimate.value,
            error: estimate.error,
        }
    }
}

/// The chance the underlying trades through a short strike before the
/// horizon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TouchView {
    pub strike: f64,
    pub right: RightView,
    pub probability: EstimateView,
}

/// The chance profit and loss reaches `dollars` at some daily close before
/// the horizon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TargetView {
    pub dollars: f64,
    pub probability: EstimateView,
}

/// The chance a position managed to `target` and `limit` reaches the
/// target first: before the limit, and before the horizon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ManagedView {
    pub target: f64,
    /// As profit and loss: negative.
    pub limit: f64,
    pub probability: EstimateView,
    /// The median days to the target among paths that reached it. Null
    /// when none did.
    pub median_days: Option<u32>,
}

/// The figures under the chosen distribution and vol dynamics, or why
/// there are none: `low_effective_sample` when the distribution puts the
/// weight on under a tenth of the paths.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WeightedView {
    Value {
        /// POP from the paths: a check on the analysis's closed form, not
        /// the figure on screen.
        pop: EstimateView,
        expected_value: EstimateView,
        /// CVaR 95% as profit and loss: negative for a loss.
        cvar: EstimateView,
        /// One per short strike, ascending.
        touches: Vec<TouchView>,
        /// For the request's target, when it had one.
        target: Option<TargetView>,
        /// For the request's target and limit, when it had both.
        managed: Option<ManagedView>,
    },
    Unavailable {
        reason: String,
    },
}

/// P50 in comparable mode, or why there is none: `unbounded_profit` when
/// half the max profit is no amount, and the screen offers a target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum P50View {
    Value {
        probability: EstimateView,
        /// The median days to half the max profit among paths that got
        /// there. Null when none did.
        median_days: Option<u32>,
    },
    Unavailable {
        reason: String,
    },
}

/// Path statistics for one analysis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StatisticsView {
    pub distribution: DistributionKey,
    pub paths: u32,
    /// Daily steps: calendar days to the horizon.
    pub days: u32,
    /// How many equally weighted paths the weighted ones are worth: `paths`
    /// under L0.
    pub effective_sample: f64,
    pub weighted: WeightedView,
    pub p50: P50View,
    /// Lookups that fell outside a leg's price grid and were read at its
    /// edge, over every path and close.
    pub clamped: u32,
}

impl StatisticsView {
    pub fn of(statistics: &vega_app::statistics::PathStatistics) -> Self {
        let weighted = match &statistics.weighted {
            Stat::Value(w) => WeightedView::Value {
                pop: w.pop.into(),
                expected_value: w.expected_value.into(),
                cvar: w.cvar.into(),
                touches: w
                    .touches
                    .iter()
                    .map(|t| TouchView {
                        strike: t.strike,
                        right: t.right.into(),
                        probability: t.probability.into(),
                    })
                    .collect(),
                target: w.target.map(|t| TargetView {
                    dollars: t.dollars,
                    probability: t.probability.into(),
                }),
                managed: w.managed.map(|m| ManagedView {
                    target: m.target,
                    limit: m.limit,
                    probability: m.probability.into(),
                    median_days: m.median_days,
                }),
            },
            Stat::Unavailable(reason) => WeightedView::Unavailable {
                reason: reason.code().to_string(),
            },
        };
        let p50 = match &statistics.p50 {
            Stat::Value(odds) => P50View::Value {
                probability: odds.probability.into(),
                median_days: odds.median_days,
            },
            Stat::Unavailable(reason) => P50View::Unavailable {
                reason: reason.code().to_string(),
            },
        };
        Self {
            distribution: DistributionKey::of(statistics.distribution),
            paths: statistics.paths as u32,
            days: statistics.days,
            effective_sample: statistics.effective_sample,
            weighted,
            p50,
            clamped: statistics.clamped as u32,
        }
    }
}

/// A rule to replay over the underlying's history (M11-08): the source's
/// strategy, opened `entry_dte` days before its first expiry and closed at
/// the first exit that fires.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BacktestRequest {
    pub source: AnalysisSource,
    /// Days to the first expiry at entry: 45 for "enter at 45 DTE".
    pub entry_dte: u32,
    /// Close at this share of max profit: 0.5 for 50%. Null for no target.
    pub profit_target: Option<f64>,
    /// Close this many days before the first expiry. Null to hold to it.
    pub exit_dte: Option<u32>,
    /// Replay only this many of the latest closes. Null for all of them.
    pub lookback_days: Option<u32>,
}

/// How far a backtest has got, in closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BacktestProgress {
    pub done: u32,
    pub total: u32,
}

/// Where a backtest's option prices came from (DESIGN section 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FidelityView {
    /// Recorded quotes.
    Quoted,
    /// Closing trades from daily option bars.
    TradeBased,
    /// A vol model driven by realised vol: no option was ever quoted at
    /// these prices.
    Synthetic,
}

/// One trade of a backtest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BacktestTradeView {
    /// `YYYY-MM-DD`.
    pub entered: String,
    /// `YYYY-MM-DD`; null while still open at the end of the history.
    pub exited: Option<String>,
    /// `profitTarget`, `stopLoss`, `daysToExpiry`, `signal` or `expiry`.
    pub reason: Option<String>,
    /// A settlement that did not have the closing spot.
    pub approximate: bool,
    pub legs: Vec<LegView>,
    /// Decimal text, in dollars: negative is a credit.
    pub entry_cost: String,
    /// Decimal text: the closed profit and loss, or for a trade still
    /// open what closing at the last fills would give. Null when an open
    /// trade cannot be valued.
    pub pnl: Option<String>,
}

/// A backtest (M11-08). Amounts are decimal text, in dollars.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BacktestView {
    pub fidelity: FidelityView,
    pub underlying: String,
    /// The first and last close replayed, `YYYY-MM-DD`.
    pub from: String,
    pub to: String,
    /// Closes replayed, and how many of them had no chain.
    pub days: u32,
    pub skipped: u32,
    /// Implied vol over trailing realised vol, held constant.
    pub ratio: f64,
    /// Closes the realised vol is taken over.
    pub realised_days: u32,
    pub closed: u32,
    pub wins: u32,
    /// Wins over closed trades; null with none closed.
    pub win_rate: Option<f64>,
    /// Per closed trade, to the cent; null with none closed.
    pub average_pnl: Option<String>,
    pub total_pnl: String,
    pub best: Option<String>,
    pub worst: Option<String>,
    /// The largest fall of cumulative closed profit from an earlier high.
    pub max_drawdown: String,
    /// Closes at which an exit was called for and could not be filled.
    pub could_not_exit: u32,
    /// Closes at which the rule wanted to open and could not be filled.
    pub could_not_enter: u32,
    /// What must be read before the totals, in words.
    pub caveats: Vec<String>,
    pub trades: Vec<BacktestTradeView>,
}

/// One bin of a calibration table.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationRowView {
    /// Mean forecast in the bin.
    pub predicted: f64,
    /// Share that came true.
    pub realised: f64,
    pub count: u32,
}

/// Forecasts against what happened (M6-04).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationView {
    pub rows: Vec<CalibrationRowView>,
    /// Mean squared error of the forecasts; null with none scored.
    pub brier: Option<f64>,
}

/// The journal's closed trades against what the screen showed at entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JournalReportView {
    /// Closed strategies with a price for every fill.
    pub trades: u32,
    /// Closed with a profit above zero.
    pub wins: u32,
    /// Decimal text, in dollars.
    pub realised_pnl: String,
    /// POP against profit at the horizon.
    pub pop: CalibrationView,
    /// P50 against reaching the target before any other exit.
    pub p50: CalibrationView,
    /// Closed trades with no analysis stored at entry: not scored.
    pub no_forecast: u32,
    /// Closed before the horizon, so what POP predicted is not known: not
    /// scored.
    pub closed_early: u32,
    /// Closed strategies left out because a fill has no price.
    pub unpriced: u32,
}
