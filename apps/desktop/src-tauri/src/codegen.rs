//! Files generated from the shell and committed: the TypeScript bindings and
//! the IPC payload fixtures the UI tests decode. `cargo xtask bindings`
//! writes them; `cargo xtask bindings --check` and the M0-15 tests fail if
//! any committed byte differs.
//!
//! Byte for byte on Windows, where the files are generated. The payloads
//! are floating-point output, and another platform's maths library (`exp`,
//! `log`) differs from Windows' in the last bits, so there a payload
//! matches when it decodes to the same structure and strings with every
//! number within [`TOLERANCE`], relative above 1 ([`same_payload`]). The
//! bindings are text and always match exactly.

use std::path::PathBuf;

use vega_app::chain::ChainListing;
use vega_app::ports::{AccountSource, Balances, Clock, LiveChainSource, OrderGateway, PortError};
use vega_domain::{Environment, ReviewedOrder, SubmittedOrder, Symbol, Timestamp};

use crate::bindings;
use crate::commands::{self, Shell};
use crate::dto::{
    AccountView, AnalysisSource, AnalyzeRequest, ChainRequest, ChainView, HedgeRequest, HedgeView,
    LegRequest, ModelRequest, TicketRequest, TicketView,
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
}

/// The Alpaca account payload under `fixtures/alpaca/`, mapped by the
/// adapter: the same path a live account takes, minus the network.
pub fn fixture_account() -> FixedAccount {
    let payload = include_str!("../../../../fixtures/alpaca/account.json");
    let figures = vega_alpaca::mapping::account(payload).expect("the account fixture maps");
    FixedAccount(vega_alpaca::mapping::balances_of(&figures))
}

/// A broker that reports fixed balances and lists one fixed chain.
#[derive(Debug, Clone)]
pub struct FixedBroker {
    pub balances: Balances,
    pub chain: ChainListing,
    /// Orders accepted so far.
    pub sent: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl AccountSource for FixedBroker {
    async fn balances(&self) -> Result<Balances, PortError> {
        Ok(self.balances.clone())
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
    async fn submit(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
        let n = self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        Ok(SubmittedOrder {
            order: order.clone(),
            broker_id: format!("order-{n}"),
            client_order_id: vega_alpaca::orders::client_order_id(order.id()),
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
        chain: fixture_chain_listing(),
        sent: Default::default(),
    }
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

fn fixture_as_of() -> Timestamp {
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
            fixture: fixture.into(),
            preset: preset.into(),
        },
        evaluate_days: 0,
        model: ModelRequest::default(),
    }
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

/// The ticket request for F4 on the UVXY fixture, at `limit`.
pub fn f4_ticket_request(limit: Option<&str>) -> TicketRequest {
    TicketRequest {
        source: fixture_request("uvxy", "calendar_back_ratio").source,
        limit: limit.map(str::to_string),
        trades: None,
    }
}

/// F4's ticket on F3's quotes at the default limit, the mid to the cent.
pub fn f4_ticket() -> TicketView {
    trading::ticket(
        &Shell::new(StoppedClock(fixture_as_of())),
        &f4_ticket_request(None),
    )
    .expect("F4 prices from the fixture chain")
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

    vec![
        (bindings::PATH, bindings::render().into_bytes()),
        ("fixtures/ipc/f1_curves.bin", curve_block),
        ("fixtures/ipc/f1_curves.json", curve_json.into_bytes()),
        ("fixtures/ipc/f1_analysis.bin", f1),
        ("fixtures/ipc/f2_analysis.bin", f2),
        ("fixtures/ipc/account.json", account_json.into_bytes()),
        ("fixtures/ipc/chain.json", chain_json.into_bytes()),
        ("fixtures/ipc/f4_ticket.json", ticket_json.into_bytes()),
        ("fixtures/ipc/f4_hedge.json", hedge_json.into_bytes()),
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

/// How closely payload numbers must agree off Windows: absolute up to 1,
/// relative above. macOS's maths library moved an implied carry yield,
/// backed out over a short expiry, by 3e-12; this leaves wide room for
/// that noise and none for a real change.
pub const TOLERANCE: f64 = 1e-9;

/// Whether committed payloads must match byte for byte on this platform.
pub const BYTE_EXACT: bool = cfg!(windows);

/// Paths whose committed contents differ from what would be generated.
pub fn stale() -> Vec<&'static str> {
    let root = workspace_root();
    outputs()
        .into_iter()
        .filter(|(path, bytes)| {
            std::fs::read(root.join(path)).map_or(true, |committed| {
                !same_payload(path, &committed, bytes, BYTE_EXACT)
            })
        })
        .map(|(path, _)| path)
        .collect()
}

/// Whether a committed file at `path` matches freshly generated bytes:
/// exactly, or, unless `byte_exact`, as decoded numbers within
/// [`TOLERANCE`] (curve blocks, analysis messages and JSON).
pub fn same_payload(path: &str, committed: &[u8], fresh: &[u8], byte_exact: bool) -> bool {
    committed == fresh || (!byte_exact && payload_difference(path, committed, fresh).is_none())
}

/// For each stale path, the first value beyond [`TOLERANCE`], with both
/// values: what a failing check reports.
pub fn stale_details() -> Vec<String> {
    let root = workspace_root();
    outputs()
        .into_iter()
        .filter_map(|(path, fresh)| {
            let committed = match std::fs::read(root.join(path)) {
                Ok(bytes) => bytes,
                Err(_) => return Some(format!("{path} is missing")),
            };
            if same_payload(path, &committed, &fresh, BYTE_EXACT) {
                return None;
            }
            let detail = payload_difference(path, &committed, &fresh)
                .unwrap_or_else(|| "within the tolerance but not byte for byte".into());
            Some(format!("{path}: {detail}"))
        })
        .collect()
}

/// The first place committed and fresh payloads differ beyond
/// [`TOLERANCE`], or `None` if they agree within it.
fn payload_difference(path: &str, committed: &[u8], fresh: &[u8]) -> Option<String> {
    if committed == fresh {
        return None;
    }
    if path.ends_with(".json") {
        let parse = |b: &[u8]| serde_json::from_slice::<serde_json::Value>(b).ok();
        return match (parse(committed), parse(fresh)) {
            (Some(a), Some(b)) => json_difference(&a, &b, ""),
            _ => Some("not JSON".into()),
        };
    }
    if !path.ends_with(".bin") {
        return Some("differs byte for byte".into());
    }
    if let (Ok(a), Ok(b)) = (
        payload::decode_curves(committed),
        payload::decode_curves(fresh),
    ) {
        return curves_difference(&a, &b);
    }
    match (
        payload::decode_message::<serde_json::Value>(committed),
        payload::decode_message::<serde_json::Value>(fresh),
    ) {
        (Ok((ha, ca)), Ok((hb, cb))) => {
            json_difference(&ha, &hb, "header").or_else(|| curves_difference(&ca, &cb))
        }
        _ => Some("does not decode".into()),
    }
}

fn close(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= TOLERANCE * b.abs().max(1.0)
}

fn curves_difference(a: &[Vec<f64>], b: &[Vec<f64>]) -> Option<String> {
    if a.len() != b.len() {
        return Some(format!("{} curves against {}", a.len(), b.len()));
    }
    a.iter().zip(b).enumerate().find_map(|(c, (x, y))| {
        if x.len() != y.len() {
            return Some(format!("curve {c}: {} points against {}", x.len(), y.len()));
        }
        x.iter()
            .zip(y)
            .position(|(p, q)| !close(*p, *q))
            .map(|i| format!("curve {c} point {i}: {} against {}", x[i], y[i]))
    })
}

/// The first place two JSON values differ beyond [`TOLERANCE`], by dotted
/// path, with both values.
fn json_difference(a: &serde_json::Value, b: &serde_json::Value, at: &str) -> Option<String> {
    use serde_json::Value;
    let here = || format!("{at}: {a} against {b}");
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(p), Some(q)) if close(p, q) => None,
            _ if x == y => None,
            _ => Some(here()),
        },
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (a, b))| json_difference(a, b, &format!("{at}.{i}"))),
        (Value::Object(x), Value::Object(y)) if x.len() == y.len() => {
            x.iter().find_map(|(key, a)| match y.get(key) {
                Some(b) => json_difference(a, b, &format!("{at}.{key}")),
                None => Some(format!("{at}.{key} is missing")),
            })
        }
        _ if a == b => None,
        _ => Some(here()),
    }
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
