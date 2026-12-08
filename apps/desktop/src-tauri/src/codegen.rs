//! Files generated from the shell and committed: the TypeScript bindings and
//! the IPC payload fixtures the UI tests decode. `cargo xtask bindings`
//! writes them; `cargo xtask bindings --check` and the M0-15 tests fail if
//! any committed byte differs.
//!
//! The payload fixtures are generated, and checked, on Windows only. They
//! are floating-point output, and another platform's maths library (`exp`,
//! `log`) gives different last bits, which a finite-difference Greek or an
//! implied carry magnifies past any useful tolerance. Whether they are
//! current is a property of the commit, which the Windows check settles;
//! the UI tests on every platform decode the committed files. The
//! bindings are text and are checked everywhere.

use std::path::PathBuf;

use vega_app::chain::{ChainListing, ListedEntry};
use vega_app::ports::{
    AccountSource, AssetRecord, Balances, Clock, HeldInstrument, LiveChainSource, OrderGateway,
    OrderReport, PortError, PositionLeg,
};
use vega_domain::{
    Environment, OccSymbol, Price, ReviewedOrder, SubmittedOrder, Symbol, TimeDelta, Timestamp,
};

use crate::bindings;
use crate::commands::{self, Shell};
use crate::dto::{
    AccountView, AnalysisSource, AnalyzeRequest, ChainRequest, ChainView, HedgeRequest, HedgeView,
    LegRequest, ModelRequest, StatisticsRequest, StatisticsView, TicketRequest, TicketView,
};
use crate::payload;
use crate::trading;

/// A clock stopped at one instant, so generated payloads are reproducible.
#[derive(Debug, Clone, Copy)]
pub struct StoppedClock(pub Timestamp);

impl Clock for StoppedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// An account that always reports the same balances.
#[derive(Debug, Clone)]
pub struct FixedAccount(pub Balances);

impl AccountSource for FixedAccount {
    async fn balances(&self) -> Result<Balances, PortError> {
        Ok(self.0.clone())
    }

    async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
        Ok(Vec::new())
    }
}

/// The Alpaca account payload under `fixtures/alpaca/`, mapped by the
/// adapter: the same path a live account takes, minus the network.
pub fn fixture_account() -> FixedAccount {
    let payload = include_str!("../../../../fixtures/alpaca/account.json");
    let figures = vega_alpaca::mapping::account(payload).expect("the account fixture maps");
    FixedAccount(vega_alpaca::mapping::balances_of(&figures))
}

/// A broker that reports fixed balances and holdings and lists one fixed
/// chain.
#[derive(Debug, Clone)]
pub struct FixedBroker {
    pub balances: Balances,
    pub positions: Vec<PositionLeg>,
    pub chain: ChainListing,
    /// Orders accepted so far.
    pub sent: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// What it says of selling the chain's underlying short; `None` for a
    /// broker that keeps no such record.
    pub asset: Option<AssetRecord>,
}

impl AccountSource for FixedBroker {
    async fn balances(&self) -> Result<Balances, PortError> {
        Ok(self.balances.clone())
    }

    async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
        Ok(self.positions.clone())
    }

    async fn asset(&self, symbol: &Symbol) -> Result<AssetRecord, PortError> {
        self.asset
            .filter(|_| *symbol == self.chain.underlying)
            .ok_or_else(|| PortError::new(format!("no asset record for {symbol}")))
    }
}

impl LiveChainSource for FixedBroker {
    async fn listing(&self, underlying: &Symbol) -> Result<ChainListing, PortError> {
        if *underlying == self.chain.underlying {
            Ok(self.chain.clone())
        } else {
            Err(PortError::new(format!("no chain listed for {underlying}")))
        }
    }
}

/// It accepts every order, numbering them `order-1`, `order-2`, … in turn
/// under the client order id M4-03 makes from the review.
impl OrderGateway for FixedBroker {
    fn client_order_id(&self, order: &ReviewedOrder) -> String {
        vega_alpaca::orders::client_order_id(order.id())
    }

    /// It keeps no orders, so it has nothing to report.
    async fn report(&self, _: &str) -> Result<Option<OrderReport>, PortError> {
        Ok(None)
    }

    async fn submit(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
        let n = self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        Ok(SubmittedOrder {
            order: order.clone(),
            broker_id: format!("order-{n}"),
            client_order_id: self.client_order_id(order),
            replaces: None,
        })
    }

    async fn cancel(&self, _: &str) -> Result<(), PortError> {
        Ok(())
    }
}

/// The UVXY chain payloads under `fixtures/alpaca/`, mapped and joined by
/// the adapter as a live chain is.
pub fn fixture_chain_listing() -> ChainListing {
    use vega_alpaca::mapping;
    let snapshots = mapping::snapshots_page(include_str!(
        "../../../../fixtures/alpaca/chain_snapshots.json"
    ))
    .expect("the chain snapshots fixture maps");
    let contracts = mapping::contracts_page(include_str!(
        "../../../../fixtures/alpaca/chain_contracts.json"
    ))
    .expect("the chain contracts fixture maps");
    let spot = mapping::stock_snapshot(include_str!(
        "../../../../fixtures/alpaca/stock_snapshot.json"
    ))
    .expect("the stock snapshot fixture maps");
    let underlying = Symbol::parse("UVXY").expect("a valid symbol");
    mapping::chain_listing(underlying, spot, snapshots.items, contracts.items).0
}

/// The fixture broker: the account and chain payloads, mapped.
pub fn fixture_broker() -> FixedBroker {
    FixedBroker {
        balances: fixture_account().0,
        positions: Vec::new(),
        chain: fixture_chain_listing(),
        sent: Default::default(),
        asset: None,
    }
}

/// F3, the synthetic UVXY chain, as a broker would list it: orders are
/// priced and checked on a live chain only (M7-01), and this is the live
/// chain whose quotes the plan's ticket figures are stated on.
pub fn f3_listing() -> ChainListing {
    let fixtures = crate::fixtures::Fixtures::load();
    let chain = &fixtures.get("uvxy").expect("the UVXY fixture exists").chain;
    let mut entries = Vec::with_capacity(chain.len());
    for slice in chain.slices() {
        for side in [slice.calls(), slice.puts()] {
            for row in side.rows() {
                let c = row.contract;
                entries.push(ListedEntry {
                    symbol: OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike)
                        .expect("a fixture contract has an OCC symbol"),
                    contract: c.clone(),
                    quote: row.quote,
                });
            }
        }
    }
    ChainListing {
        underlying: chain.underlying().clone(),
        as_of: chain.as_of(),
        spot: chain.spot(),
        entries,
    }
}

/// One holding, for a fixed broker: an OCC symbol or `UVXY`, signed.
pub fn holding(symbol: &str, quantity: i64, entry: &str) -> PositionLeg {
    let instrument = match OccSymbol::parse(symbol) {
        Ok(option) => HeldInstrument::Option(option),
        Err(_) => HeldInstrument::Shares(Symbol::parse(symbol).expect("a valid symbol")),
    };
    PositionLeg {
        instrument,
        quantity,
        average_entry: Price::parse(entry).expect("a valid price"),
    }
}

/// F4 as the account holds it after M4-07's fills at 1.62 and 1.46.
pub fn f4_holdings() -> Vec<PositionLeg> {
    vec![
        holding("UVXY261218C00025000", -2, "1.62"),
        holding("UVXY270115C00030000", 3, "1.46"),
    ]
}

/// A shell on a broker that lists F3 and holds `positions`, with the chain
/// loaded and the holdings read: where a ticket can be priced.
pub fn f3_shell(
    environment: Environment,
    positions: Vec<PositionLeg>,
) -> Shell<StoppedClock, FixedBroker> {
    f3_shell_on(environment, f3_broker(positions))
}

/// The broker of [`f3_shell`]: it lists F3 and holds `positions`.
pub fn f3_broker(positions: Vec<PositionLeg>) -> FixedBroker {
    FixedBroker {
        balances: fixture_account().0,
        positions,
        chain: f3_listing(),
        sent: Default::default(),
        asset: None,
    }
}

/// [`f3_shell`] on any broker that lists F3, with the chain loaded and the
/// holdings read.
pub fn f3_shell_on<A: AccountSource + LiveChainSource>(
    environment: Environment,
    broker: A,
) -> Shell<StoppedClock, A> {
    let shell = Shell::with_account(StoppedClock(f3_listing().as_of), environment, Some(broker));
    tauri::async_runtime::block_on(async {
        commands::load_chain(
            &shell,
            &ChainRequest {
                underlying: "UVXY".into(),
                include_nonstandard: false,
            },
        )
        .await
        .expect("the broker lists F3");
        trading::refresh_holdings(&shell, TimeDelta::zero()).await;
    });
    shell
}

/// A paper shell on the fixture broker, before any chain is loaded. Its
/// clock reads the broker's chain time.
pub fn live_shell() -> Shell<StoppedClock, FixedBroker> {
    Shell::with_account(
        StoppedClock(fixture_chain_listing().as_of),
        Environment::Paper,
        Some(fixture_broker()),
    )
}

/// The chain drawer's request for the fixture chain, adjusted series
/// included.
pub fn chain_request() -> ChainRequest {
    ChainRequest {
        underlying: "UVXY".into(),
        include_nonstandard: true,
    }
}

/// What `load_chain` answers for the fixture chain, adjusted series included.
pub fn chain_view() -> ChainView {
    let mut view =
        tauri::async_runtime::block_on(commands::load_chain(&live_shell(), &chain_request()))
            .expect("the fixture broker lists UVXY");
    let standing = vega_analytics::iv_history::iv_standing(&fixture_iv_history(), view.iv30);
    view.iv_standing = standing.value().map(crate::dto::IvStandingView::of);
    view
}

/// A year of made-up 30-day IVs for the UI fixture chain, so the drawer's
/// IV rank and percentile are drawn: 252 days spread evenly over 0.60 to
/// 1.60, in a scrambled order, one of them missing.
pub fn fixture_iv_history() -> Vec<Option<f64>> {
    (0..252u32)
        .map(|i| {
            let j = (i * 97) % 252;
            (j != 100).then(|| 0.60 + f64::from(j) / 251.0)
        })
        .collect()
}

/// The live legs the UI fixture analyses: a Dec-18 25/30 call spread.
pub const LIVE_LEGS: &[(&str, i32)] = &[("UVXY261218C00025000", 1), ("UVXY261218C00030000", -1)];

/// The analyze request for `legs` on the live UVXY chain, today.
pub fn live_request(legs: &[(&str, i32)]) -> AnalyzeRequest {
    AnalyzeRequest {
        source: AnalysisSource::Live {
            underlying: "UVXY".into(),
            legs: legs
                .iter()
                .map(|&(symbol, quantity)| LegRequest {
                    symbol: symbol.into(),
                    quantity,
                    entry: None,
                })
                .collect(),
        },
        evaluate_days: 0,
        model: ModelRequest::default(),
    }
}

/// The live legs of an F4-shaped calendar back ratio on the fixture chain.
pub const LIVE_F4_LEGS: &[(&str, i32)] = &[("UVXY261218C00025000", -2), ("UVXY270115C00030000", 3)];

/// The analysis message for `legs` after the chain drawer loads.
pub fn live_analysis_of(legs: &[(&str, i32)]) -> Vec<u8> {
    let shell = live_shell();
    tauri::async_runtime::block_on(async {
        commands::load_chain(&shell, &chain_request())
            .await
            .expect("the fixture broker lists UVXY");
        commands::analyze(&shell, &live_request(legs)).await
    })
    .expect("the fixture legs analyse")
}

/// The analysis message for [`LIVE_LEGS`] after the chain drawer loads.
pub fn live_analysis() -> Vec<u8> {
    live_analysis_of(LIVE_LEGS)
}

/// What `load_account` answers for the fixture account on paper.
pub fn account_view() -> AccountView {
    let shell = Shell::with_account(
        StoppedClock(fixture_as_of()),
        Environment::Paper,
        Some(fixture_account()),
    );
    tauri::async_runtime::block_on(commands::load_account(&shell)).expect("a fixed account answers")
}

pub fn fixture_as_of() -> Timestamp {
    crate::fixtures::Fixtures::load()
        .get("test")
        .expect("the test fixture exists")
        .chain
        .as_of()
}

/// The workspace root.
pub fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// A shell whose clock reads the fixture chain's own as-of time.
pub fn fixture_shell() -> Shell<StoppedClock> {
    let as_of = crate::fixtures::Fixtures::load()
        .get("test")
        .expect("the test fixture exists")
        .chain
        .as_of();
    Shell::new(StoppedClock(as_of))
}

/// The analyze request for a preset on the `test` fixture, today.
pub fn request(preset: &str) -> AnalyzeRequest {
    fixture_request("test", preset)
}

/// The analyze request for a preset on any fixture, today, with the
/// default model: sticky strike and a ±15-point band.
pub fn fixture_request(fixture: &str, preset: &str) -> AnalyzeRequest {
    AnalyzeRequest {
        source: AnalysisSource::Fixture {
            legs: None,
            fixture: fixture.into(),
            preset: preset.into(),
        },
        evaluate_days: 0,
        model: ModelRequest::default(),
    }
}

/// The path statistics of a preset on the `test` fixture, with `target`.
pub fn statistics_of(preset: &str, target: Option<f64>) -> StatisticsView {
    managed_statistics_of(preset, target, None)
}

/// [`statistics_of`], managed to a loss limit as well (M10-08).
pub fn managed_statistics_of(
    preset: &str,
    target: Option<f64>,
    limit: Option<f64>,
) -> StatisticsView {
    commands::statistics(
        &fixture_shell(),
        &StatisticsRequest {
            analysis: request(preset),
            target,
            limit,
        },
    )
    .unwrap_or_else(|e| panic!("the {preset} preset's paths simulate: {e}"))
}

/// F4's analysis message: the calendar back ratio on the UVXY fixture.
pub fn f4_analysis() -> Vec<u8> {
    f4_analysis_under(crate::dto::DistributionKey::L0)
}

/// F4's analysis message with the probabilities, ±1σ lines and density
/// from `distribution`.
pub fn f4_analysis_under(distribution: crate::dto::DistributionKey) -> Vec<u8> {
    let shell = Shell::new(StoppedClock(fixture_as_of()));
    let mut request = fixture_request("uvxy", "calendar_back_ratio");
    request.model.distribution = distribution;
    tauri::async_runtime::block_on(commands::analyze(&shell, &request)).expect("F4 analyses")
}

/// The ticket request for F4's legs on the live chain, at `limit`.
pub fn f4_ticket_request(limit: Option<&str>) -> TicketRequest {
    TicketRequest {
        source: live_request(LIVE_F4_LEGS).source,
        limit: limit.map(str::to_string),
        trades: None,
        position: None,
    }
}

/// F4's ticket on F3's quotes at the default limit, the mid to the cent.
pub fn f4_ticket() -> TicketView {
    trading::ticket(
        &f3_shell(Environment::Paper, Vec::new()),
        &f4_ticket_request(None),
    )
    .expect("F4 prices from F3's quotes")
}

/// The hedge request for F4 on the UVXY fixture: 20 basis points to trade
/// shares, risk aversion 0.001, 0.02 of IV per $ at 30 days, borrowable,
/// on F4's own analysis grid.
pub fn f4_hedge_request() -> HedgeRequest {
    let (_, curves): (serde_json::Value, _) =
        payload::decode_message(&f4_analysis()).expect("F4's analysis decodes");
    HedgeRequest {
        source: fixture_request("uvxy", "calendar_back_ratio").source,
        grid: curves[0].clone(),
        cost: 0.002,
        risk_aversion: 0.001,
        spot_vol_per_dollar: 0.02,
        hard_to_borrow: false,
        position: None,
    }
}

/// F4's hedge strip and explorer.
pub fn f4_hedge() -> HedgeView {
    crate::hedging::hedge(
        &Shell::new(StoppedClock(fixture_as_of())),
        &f4_hedge_request(),
    )
    .expect("F4 hedges on the fixture chain")
}

/// F4's policy table: the simulated bands of the hedge controls (M10-05).
pub fn f4_policy() -> crate::dto::PolicyView {
    crate::hedging::policy(
        &Shell::new(StoppedClock(fixture_as_of())),
        &f4_hedge_request(),
    )
    .expect("F4's bands simulate on the fixture chain")
}

/// The hedge plan request for F4 on the UVXY fixture: the analysis on
/// screen as it opens, and [`f4_hedge_request`]'s settings.
pub fn f4_hedge_plan_request() -> crate::dto::HedgePlanRequest {
    let hedge = f4_hedge_request();
    crate::dto::HedgePlanRequest {
        analysis: fixture_request("uvxy", "calendar_back_ratio"),
        cost: hedge.cost,
        risk_aversion: hedge.risk_aversion,
        spot_vol_per_dollar: hedge.spot_vol_per_dollar,
        hard_to_borrow: hedge.hard_to_borrow,
    }
}

/// [`f4_hedge_plan_request`] with a band ten times looser in risk
/// aversion: wide enough that F4's delta today is inside it, so the plan
/// has steps on both sides.
pub fn f4_loose_hedge_plan_request() -> crate::dto::HedgePlanRequest {
    crate::dto::HedgePlanRequest {
        risk_aversion: 0.0001,
        ..f4_hedge_plan_request()
    }
}

/// The hedge plan `request` asks for, on the offline fixtures (M10-09).
pub fn hedge_plan_of(request: &crate::dto::HedgePlanRequest) -> crate::dto::HedgePlanView {
    crate::hedging::plan(&Shell::new(StoppedClock(fixture_as_of())), request)
        .expect("F4's plan is drawn up on the fixture chain")
}

/// "Enter at 45 DTE, exit at 50% or 21 DTE" for F1's iron condor.
pub fn f1_backtest_request() -> crate::dto::BacktestRequest {
    crate::dto::BacktestRequest {
        source: fixture_request("test", "iron_condor").source,
        entry_dte: 45,
        profit_target: Some(0.5),
        exit_dte: Some(21),
        lookback_days: Some(BACKTEST_DAYS),
    }
}

/// Closes the golden backtest replays: about three years.
pub const BACKTEST_DAYS: u32 = 756;

/// The golden backtest (M11-08): [`f1_backtest_request`] on model replay
/// over the test fixture's synthetic history.
pub fn f1_backtest() -> crate::dto::BacktestView {
    crate::backtests::backtest(&fixture_shell(), &f1_backtest_request())
        .expect("F1's rule replays on the fixture's history")
}

/// The hedge request for F4 held in the account, on the live F3 chain: the
/// same settings as [`f4_hedge_request`], on that analysis's own grid.
pub fn f4_held_hedge_request(shell: &Shell<StoppedClock, FixedBroker>) -> HedgeRequest {
    let request = live_request(LIVE_F4_LEGS);
    let analysis = tauri::async_runtime::block_on(commands::analyze(shell, &request))
        .expect("F4's legs analyse on F3");
    let (_, curves): (serde_json::Value, _) =
        payload::decode_message(&analysis).expect("the analysis decodes");
    HedgeRequest {
        source: request.source,
        grid: curves[0].clone(),
        cost: 0.002,
        risk_aversion: 0.001,
        spot_vol_per_dollar: 0.02,
        hard_to_borrow: false,
        position: None,
    }
}

/// The hedge strip and explorer for F4 held in the account: the explorer
/// has candidates only for a position the account holds.
pub fn f4_held_hedge() -> HedgeView {
    let shell = f3_shell(Environment::Paper, f4_holdings());
    crate::hedging::hedge(&shell, &f4_held_hedge_request(&shell))
        .expect("F4 held hedges on the live chain")
}

/// Every generated file: path relative to the workspace root, and contents.
pub fn outputs() -> Vec<(&'static str, Vec<u8>)> {
    let shell = fixture_shell();
    let message = |preset: &str| {
        tauri::async_runtime::block_on(commands::analyze(&shell, &request(preset)))
            .unwrap_or_else(|e| panic!("the {preset} preset analyses: {e}"))
    };
    let f1 = message("iron_condor");
    let f2 = message("straddle");

    let (_, curves): (serde_json::Value, _) =
        payload::decode_message(&f1).expect("a message just encoded decodes");
    let refs: Vec<&[f64]> = curves.iter().map(Vec::as_slice).collect();
    let curve_block = payload::encode_curves(&refs).expect("equal-length curves");
    let mut curve_json = serde_json::to_string(&serde_json::json!({
        "grid": curves[0],
        "evaluated": curves[1],
        "horizon": curves[2],
        "density": curves[3],
    }))
    .expect("finite numbers serialise");
    curve_json.push('\n');

    let mut account_json =
        serde_json::to_string_pretty(&account_view()).expect("an account view serialises");
    account_json.push('\n');

    let mut chain_json =
        serde_json::to_string_pretty(&chain_view()).expect("a chain view serialises");
    chain_json.push('\n');

    let mut ticket_json =
        serde_json::to_string_pretty(&f4_ticket()).expect("a ticket view serialises");
    ticket_json.push('\n');

    let mut hedge_json =
        serde_json::to_string_pretty(&f4_hedge()).expect("a hedge view serialises");
    hedge_json.push('\n');

    let mut policy_json =
        serde_json::to_string_pretty(&f4_policy()).expect("a policy view serialises");
    policy_json.push('\n');

    let plan_json = |request: &crate::dto::HedgePlanRequest| {
        let mut json =
            serde_json::to_string_pretty(&hedge_plan_of(request)).expect("a hedge plan serialises");
        json.push('\n');
        json.into_bytes()
    };

    let mut backtest_json =
        serde_json::to_string_pretty(&f1_backtest()).expect("a backtest view serialises");
    backtest_json.push('\n');

    let mut held_hedge_json =
        serde_json::to_string_pretty(&f4_held_hedge()).expect("a hedge view serialises");
    held_hedge_json.push('\n');

    // The UVXY fixture as the screen loads it: its presets and every
    // contract its chain lists, for the leg-editing tests (M9-03).
    let mut uvxy_json = serde_json::to_string(
        &commands::load_fixture(&fixture_shell(), "uvxy").expect("the UVXY fixture loads"),
    )
    .expect("a fixture view serialises");
    uvxy_json.push('\n');

    // F1's and F2's path statistics as the stats column receives them
    // (M10-01): F2's with a $200 target, since it has no P50.
    let statistics_json = |view: StatisticsView| {
        let mut json = serde_json::to_string_pretty(&view).expect("a statistics view serialises");
        json.push('\n');
        json.into_bytes()
    };

    vec![
        (bindings::PATH, bindings::render().into_bytes()),
        (
            "fixtures/ipc/f1_statistics.json",
            statistics_json(statistics_of("iron_condor", None)),
        ),
        (
            "fixtures/ipc/f2_statistics.json",
            statistics_json(statistics_of("straddle", None)),
        ),
        (
            "fixtures/ipc/f2_target_statistics.json",
            statistics_json(statistics_of("straddle", Some(200.0))),
        ),
        // F1 managed to half its max profit and a $150 loss (M10-08).
        (
            "fixtures/ipc/f1_managed_statistics.json",
            statistics_json(managed_statistics_of(
                "iron_condor",
                Some(75.0),
                Some(-150.0),
            )),
        ),
        ("fixtures/ipc/uvxy_fixture.json", uvxy_json.into_bytes()),
        ("fixtures/ipc/f1_curves.bin", curve_block),
        ("fixtures/ipc/f1_curves.json", curve_json.into_bytes()),
        ("fixtures/ipc/f1_analysis.bin", f1),
        ("fixtures/ipc/f2_analysis.bin", f2),
        ("fixtures/ipc/account.json", account_json.into_bytes()),
        ("fixtures/ipc/chain.json", chain_json.into_bytes()),
        ("fixtures/ipc/f4_ticket.json", ticket_json.into_bytes()),
        ("fixtures/ipc/f4_hedge.json", hedge_json.into_bytes()),
        ("fixtures/ipc/f4_policy.json", policy_json.into_bytes()),
        (
            "fixtures/ipc/f4_hedge_plan.json",
            plan_json(&f4_hedge_plan_request()),
        ),
        (
            "fixtures/ipc/f4_loose_hedge_plan.json",
            plan_json(&f4_loose_hedge_plan_request()),
        ),
        ("fixtures/ipc/f1_backtest.json", backtest_json.into_bytes()),
        (
            "fixtures/ipc/f4_held_hedge.json",
            held_hedge_json.into_bytes(),
        ),
        ("fixtures/ipc/live_analysis.bin", live_analysis()),
        (
            "fixtures/ipc/f4_l2_analysis.bin",
            f4_analysis_under(crate::dto::DistributionKey::L2),
        ),
        ("fixtures/ipc/f4_analysis.bin", f4_analysis()),
        (
            "fixtures/ipc/live_f4_analysis.bin",
            live_analysis_of(LIVE_F4_LEGS),
        ),
    ]
}

/// Whether this platform checks the payload fixtures against the code.
pub const PAYLOADS_CHECKED: bool = cfg!(windows);

/// Paths whose committed contents differ from what would be generated:
/// the bindings everywhere, the payload fixtures on Windows only.
pub fn stale() -> Vec<&'static str> {
    let root = workspace_root();
    outputs()
        .into_iter()
        .filter(|(path, _)| PAYLOADS_CHECKED || !path.starts_with("fixtures/"))
        .filter(|(path, bytes)| std::fs::read(root.join(path)).ok().as_ref() != Some(bytes))
        .map(|(path, _)| path)
        .collect()
}

/// Writes every generated file.
pub fn write() -> std::io::Result<Vec<&'static str>> {
    let root = workspace_root();
    let mut written = Vec::new();
    for (path, bytes) in outputs() {
        let target = root.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(target, bytes)?;
        written.push(path);
    }
    Ok(written)
}
