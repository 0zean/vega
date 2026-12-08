//! Renders `apps/desktop/ui/src/bindings.ts`: the TypeScript side of the
//! IPC contract, generated so the two sides cannot drift.

use ts_rs::{Config, TS};

use crate::dto::{
    AccountView, AnalysisSource, AnalysisView, AnalyzeRequest, AssumptionsView, BalancesView,
    CandidateView, ChainRequest, ChainView, DistributionKey, DynamicsRequest, EnvironmentView,
    ExpectedMoveView, ExpiryGreeksView, ExpiryMarketView, ExpiryView, ExtremeView, FixtureChoice,
    FixtureView, GateView, GreeksView, HedgeRequest, HedgeView, IpcError, IvStandingView,
    LegRequest, LegView, ListedExpiryView, LotView, MaxLossView, ModelPopView, ModelRequest,
    NonstandardView, OffsetRequest, OpenOrderView, OpenOrdersView, OrderStatusView,
    PercentilesView, PlanOrderView, PlanView, PositionLegView, PositionTicket, PositionView,
    PositionsView, PresetView, QuoteCellView, RateSourceView, RatesStatusView, RatesView,
    ResolvedView, ReviewedView, RightView, SaveFredKeyRequest, SaveKeysRequest, ScoreRowView,
    ScoreboardView, SettingsView, StrikeRowView, SubmittedView, TemplateLegView, TemplateView,
    TenorRateView, TicketLegView, TicketRequest, TicketView, TradeRequest,
};
use crate::dto::{
    EstimateView, ManagedView, P50View, StatisticsRequest, StatisticsView, TargetView, TouchView,
    WeightedView,
};
use crate::payload;
use crate::trading::LIVE_CONFIRMATION;

/// Where the file lives, relative to the workspace root.
pub const PATH: &str = "apps/desktop/ui/src/bindings.ts";

/// What each statistic on screen means. The UI shows these on hover, so a
/// definition is written once, here.
pub const STAT_DEFINITIONS: &[(&str, &str)] = &[
    (
        "pop",
        "Probability of profit: the chance that profit and loss at the horizon is above zero, under the selected distribution.",
    ),
    (
        "maxProfit",
        "Maximum profit: the most the position can make at the horizon. Unlimited when profit keeps growing as the price rises.",
    ),
    (
        "maxLoss",
        "Maximum loss: the most the position can lose at the horizon. Unlimited when losses keep growing as the price rises. With legs still alive at the horizon it depends on their vol, so the range across the IV band is shown beneath.",
    ),
    (
        "breakevens",
        "Breakevens: underlying prices at which profit and loss at the horizon is exactly zero.",
    ),
    (
        "entryCost",
        "Entry: the net amount paid to open the position. A credit is money received.",
    ),
    (
        "pnlAtSpot",
        "P&L at spot: profit or loss on the evaluation date if the underlying stays where it is now.",
    ),
    (
        "expectedMove",
        "Expected move: 0.6 × the at-the-money straddle + 0.3 × the first out-of-the-money strangle + 0.1 × the second, from mid prices.",
    ),
    (
        "popByModel",
        "POP by model: the probability of profit under each distribution, side by side. L0 is the lognormal other platforms show; L1 reads the market's own smile; L2 the underlying's own history. A model left blank cannot be built here.",
    ),
    (
        "percentiles",
        "±1σ: the 15.9th and 84.1st percentiles of the underlying's price at the horizon under the selected distribution.",
    ),
    (
        "delta",
        "Delta: dollars gained per $1 rise in the underlying, which is the position's exposure in shares.",
    ),
    (
        "gamma",
        "Gamma: the change in delta, in shares, per $1 rise in the underlying.",
    ),
    (
        "theta",
        "Theta: dollars gained per calendar day that passes, all else equal.",
    ),
    (
        "vega",
        "Vega: dollars gained per one-point rise in implied volatility.",
    ),
    (
        "p50",
        "P50: the chance that profit reaches half the max profit at some daily close before the horizon. Comparable mode, as other platforms are generally described: lognormal paths at the analysis vol, each leg kept at today's implied vol, no other exit, whatever distribution is selected. Beneath it, the median days to get there. Where the max profit is unlimited there is no half of it: set a target instead.",
    ),
    (
        "target",
        "P(target): the chance that profit reaches the target you set at some daily close before the horizon, under the selected distribution, with each leg at the vol the selected dynamics give it.",
    ),
    (
        "managed",
        "Managed P50: the chance that profit reaches your target at a daily close before the loss reaches your limit, and before the horizon, under the selected distribution with each leg at the vol the selected dynamics give it. A path that touches the limit first is closed there and does not count.",
    ),
    (
        "expectedValue",
        "Expected value: mean profit and loss at the horizon over simulated paths weighted to the selected distribution, before costs. ± is the simulation's standard error.",
    ),
    (
        "cvar",
        "CVaR 95%: mean profit and loss in the worst 5% of outcomes at the horizon, under the selected distribution.",
    ),
    (
        "touch",
        "Probability of touch: for each short strike, the chance the underlying trades through it at any time before the horizon, under the selected distribution. Daily steps are corrected for crossings between closes.",
    ),
    (
        "greeksByExpiry",
        "Greeks by expiry: each expiry's share of the position's sensitivities, and the net. Tenor-weighted vega scales each expiry's vega by √(30 / days to expiry), since front and back vols do not move one-for-one.",
    ),
];

fn declare<T: TS>(cfg: &Config, out: &mut String) {
    let doc = T::docs()
        .map(|d| format!("{}\n", d.trim_end()))
        .unwrap_or_default();
    out.push_str(&doc);
    out.push_str("export ");
    out.push_str(&T::decl(cfg));
    out.push_str("\n\n");
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("a string always serialises")
}

/// The full text of `bindings.ts`.
pub fn render() -> String {
    let cfg = Config::new();
    let mut out = String::from(
        "// Generated by `cargo xtask bindings` from apps/desktop/src-tauri. Do not edit.\n\n",
    );
    declare::<AnalyzeRequest>(&cfg, &mut out);
    declare::<AnalysisSource>(&cfg, &mut out);
    declare::<LegRequest>(&cfg, &mut out);
    declare::<ModelRequest>(&cfg, &mut out);
    declare::<DistributionKey>(&cfg, &mut out);
    declare::<DynamicsRequest>(&cfg, &mut out);
    declare::<OffsetRequest>(&cfg, &mut out);
    declare::<PresetView>(&cfg, &mut out);
    declare::<FixtureChoice>(&cfg, &mut out);
    declare::<ListedExpiryView>(&cfg, &mut out);
    declare::<FixtureView>(&cfg, &mut out);
    declare::<RightView>(&cfg, &mut out);
    declare::<LegView>(&cfg, &mut out);
    declare::<ExtremeView>(&cfg, &mut out);
    declare::<ExpiryMarketView>(&cfg, &mut out);
    declare::<TenorRateView>(&cfg, &mut out);
    declare::<RateSourceView>(&cfg, &mut out);
    declare::<RatesView>(&cfg, &mut out);
    declare::<AssumptionsView>(&cfg, &mut out);
    declare::<GreeksView>(&cfg, &mut out);
    declare::<ExpiryGreeksView>(&cfg, &mut out);
    declare::<PercentilesView>(&cfg, &mut out);
    declare::<ExpectedMoveView>(&cfg, &mut out);
    declare::<ModelPopView>(&cfg, &mut out);
    declare::<ScoreRowView>(&cfg, &mut out);
    declare::<GateView>(&cfg, &mut out);
    declare::<ScoreboardView>(&cfg, &mut out);
    declare::<AnalysisView>(&cfg, &mut out);
    declare::<EnvironmentView>(&cfg, &mut out);
    declare::<BalancesView>(&cfg, &mut out);
    declare::<AccountView>(&cfg, &mut out);
    declare::<ChainRequest>(&cfg, &mut out);
    declare::<QuoteCellView>(&cfg, &mut out);
    declare::<StrikeRowView>(&cfg, &mut out);
    declare::<ExpiryView>(&cfg, &mut out);
    declare::<IvStandingView>(&cfg, &mut out);
    declare::<NonstandardView>(&cfg, &mut out);
    declare::<TemplateLegView>(&cfg, &mut out);
    declare::<TemplateView>(&cfg, &mut out);
    declare::<ChainView>(&cfg, &mut out);
    declare::<TradeRequest>(&cfg, &mut out);
    declare::<PositionTicket>(&cfg, &mut out);
    declare::<TicketRequest>(&cfg, &mut out);
    declare::<MaxLossView>(&cfg, &mut out);
    declare::<TicketLegView>(&cfg, &mut out);
    declare::<PlanOrderView>(&cfg, &mut out);
    declare::<PlanView>(&cfg, &mut out);
    declare::<TicketView>(&cfg, &mut out);
    declare::<ResolvedView>(&cfg, &mut out);
    declare::<ReviewedView>(&cfg, &mut out);
    declare::<SubmittedView>(&cfg, &mut out);
    declare::<OrderStatusView>(&cfg, &mut out);
    declare::<OpenOrderView>(&cfg, &mut out);
    declare::<OpenOrdersView>(&cfg, &mut out);
    declare::<PositionLegView>(&cfg, &mut out);
    declare::<PositionView>(&cfg, &mut out);
    declare::<LotView>(&cfg, &mut out);
    declare::<PositionsView>(&cfg, &mut out);
    declare::<SaveKeysRequest>(&cfg, &mut out);
    declare::<SaveFredKeyRequest>(&cfg, &mut out);
    declare::<RatesStatusView>(&cfg, &mut out);
    declare::<SettingsView>(&cfg, &mut out);
    declare::<HedgeRequest>(&cfg, &mut out);
    declare::<CandidateView>(&cfg, &mut out);
    declare::<crate::dto::SpotVolView>(&cfg, &mut out);
    declare::<crate::dto::ScenarioView>(&cfg, &mut out);
    declare::<HedgeView>(&cfg, &mut out);
    declare::<crate::dto::PolicyRowView>(&cfg, &mut out);
    declare::<crate::dto::PolicyView>(&cfg, &mut out);
    declare::<crate::dto::HedgePlanRequest>(&cfg, &mut out);
    declare::<crate::dto::PlanStepView>(&cfg, &mut out);
    declare::<crate::dto::PlanSideView>(&cfg, &mut out);
    declare::<crate::dto::HedgePlanView>(&cfg, &mut out);
    declare::<crate::dto::BacktestRequest>(&cfg, &mut out);
    declare::<crate::dto::BacktestProgress>(&cfg, &mut out);
    declare::<crate::dto::FidelityView>(&cfg, &mut out);
    declare::<crate::dto::BacktestTradeView>(&cfg, &mut out);
    declare::<crate::dto::BacktestView>(&cfg, &mut out);
    declare::<crate::dto::CalibrationRowView>(&cfg, &mut out);
    declare::<crate::dto::CalibrationView>(&cfg, &mut out);
    declare::<crate::dto::JournalReportView>(&cfg, &mut out);
    declare::<StatisticsRequest>(&cfg, &mut out);
    declare::<EstimateView>(&cfg, &mut out);
    declare::<TouchView>(&cfg, &mut out);
    declare::<TargetView>(&cfg, &mut out);
    declare::<ManagedView>(&cfg, &mut out);
    declare::<WeightedView>(&cfg, &mut out);
    declare::<P50View>(&cfg, &mut out);
    declare::<StatisticsView>(&cfg, &mut out);
    declare::<crate::dto::QuoteWatchRequest>(&cfg, &mut out);
    declare::<crate::dto::QuoteEvent>(&cfg, &mut out);
    declare::<IpcError>(&cfg, &mut out);

    out.push_str("/** What must be sent to enable live trading for the session. */\n");
    out.push_str(&format!(
        "export const LIVE_CONFIRMATION = {};\n\n",
        quoted(LIVE_CONFIRMATION)
    ));

    out.push_str("/** What each statistic on screen means. */\n");
    out.push_str("export const STAT_DEFINITIONS = {\n");
    for (key, text) in STAT_DEFINITIONS {
        out.push_str(&format!("  {key}: {},\n", quoted(text)));
    }
    out.push_str("} as const;\n\n");
    out.push_str("export type StatKey = keyof typeof STAT_DEFINITIONS;\n\n");

    out.push_str("/** Binary payload layout; see apps/desktop/src-tauri/src/payload.rs. */\n");
    out.push_str("export const PAYLOAD = {\n");
    out.push_str(&format!(
        "  curveMagic: {},\n",
        quoted(std::str::from_utf8(payload::CURVE_MAGIC).expect("ASCII"))
    ));
    out.push_str(&format!(
        "  analysisMagic: {},\n",
        quoted(std::str::from_utf8(payload::ANALYSIS_MAGIC).expect("ASCII"))
    ));
    out.push_str(&format!(
        "  curveHeaderBytes: {},\n",
        payload::CURVE_HEADER_BYTES
    ));
    out.push_str("  analysisCurves: [\"grid\", \"evaluated\", \"horizon\", \"density\"],\n");
    out.push_str("  bandCurves: [\"bandLow\", \"bandHigh\"],\n");
    out.push_str("} as const;\n\n");

    out.push_str("/** Commands the shell answers. */\n");
    out.push_str("export const COMMANDS = {\n");
    out.push_str("  loadFixture: \"load_fixture\",\n");
    out.push_str("  analyze: \"analyze\",\n");
    out.push_str("  loadAccount: \"load_account\",\n");
    out.push_str("  loadChain: \"load_chain\",\n");
    out.push_str("  ticket: \"ticket\",\n");
    out.push_str("  reviewOrder: \"review_order\",\n");
    out.push_str("  submitOrder: \"submit_order\",\n");
    out.push_str("  cancelOrder: \"cancel_order\",\n");
    out.push_str("  orderStatus: \"order_status\",\n");
    out.push_str("  openOrders: \"open_orders\",\n");
    out.push_str("  resolveOrder: \"resolve_order\",\n");
    out.push_str("  enableLiveTrading: \"enable_live_trading\",\n");
    out.push_str("  hedge: \"hedge\",\n");
    out.push_str("  policy: \"policy\",\n");
    out.push_str("  hedgePlan: \"hedge_plan\",\n");
    out.push_str("  backtest: \"backtest\",\n");
    out.push_str("  cancelBacktest: \"cancel_backtest\",\n");
    out.push_str("  journalReport: \"journal_report\",\n");
    out.push_str("  statistics: \"statistics\",\n");
    out.push_str("  positions: \"positions\",\n");
    out.push_str("  groupLots: \"group_lots\",\n");
    out.push_str("  setPositionExits: \"set_position_exits\",\n");
    out.push_str("  settings: \"settings\",\n");
    out.push_str("  saveKeys: \"save_keys\",\n");
    out.push_str("  chooseEnvironment: \"choose_environment\",\n");
    out.push_str("  saveFredKey: \"save_fred_key\",\n");
    out.push_str("  updateRates: \"update_rates\",\n");
    out.push_str("  watchQuotes: \"watch_quotes\",\n");
    out.push_str("  unwatchQuotes: \"unwatch_quotes\",\n");
    out.push_str("} as const;\n");
    out
}
