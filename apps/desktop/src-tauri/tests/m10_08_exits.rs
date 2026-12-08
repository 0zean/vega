//! Plan unit M10-08, the shell's side: the managed figures as they cross
//! to the screen, a held position's target and limit in the journal, and
//! the prompts they raise. Check numbers refer to docs/PLAN.md. The figures
//! themselves are `crates/vega-app/tests/m10_08_exits.rs`; the lines and the
//! fields are `apps/desktop/ui/tests/exits.test.tsx`.
//!
//! The journal is a temporary SQLite file and the broker is in memory, as
//! in `m10_03_positions.rs`, whose harness this repeats.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use vega_app::chain::ChainListing;
use vega_app::ports::{
    AccountSource, Balances, LiveChainSource, OrderGateway, OrderReport, PortError, PositionLeg,
};
use vega_desktop::codegen::{
    LIVE_F4_LEGS, StoppedClock, f3_listing, f4_holdings, fixture_account, fixture_shell,
    live_request, managed_statistics_of, request, statistics_of,
};
use vega_desktop::commands::{self, Shell, analyze, load_chain};
use vega_desktop::dto::{
    ChainRequest, HedgeRequest, IpcError, PositionView, PositionsView, StatisticsRequest,
    StatisticsView, TicketRequest, WeightedView,
};
use vega_desktop::hedging::hedge;
use vega_desktop::journal::{ExitLevels, Journal};
use vega_desktop::payload::decode_message;
use vega_desktop::positions::{positions, set_exits, standing};
use vega_desktop::store::SCHEMA_VERSION;
use vega_desktop::trading::{apply_update, refresh_holdings, review_order, submit_order};
use vega_domain::{
    Decimal, Environment, Execution, LegPrice, OrderUpdate, Quote, ReviewedOrder, SubmittedOrder,
    Symbol, TimeDelta, Timestamp, TradeEvent,
};

const DEC_25: &str = "UVXY261218C00025000";
const JAN_30: &str = "UVXY270115C00030000";

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

// A broker whose quotes, holdings and order reports the test sets.

#[derive(Clone)]
struct Desk {
    balances: Balances,
    listing: Arc<Mutex<ChainListing>>,
    holdings: Arc<Mutex<Vec<PositionLeg>>>,
    reports: Arc<Mutex<BTreeMap<String, OrderReport>>>,
    sent: Arc<AtomicU64>,
}

impl Desk {
    fn new() -> Self {
        Self {
            balances: fixture_account().0,
            listing: Arc::new(Mutex::new(f3_listing())),
            holdings: Arc::default(),
            reports: Arc::default(),
            sent: Arc::default(),
        }
    }

    /// The contract is now quoted `bid` at `ask`, at the chain's own time.
    fn quote(&self, symbol: &str, bid: &str, ask: &str) {
        let mut listing = self.listing.lock().unwrap();
        let at = listing.as_of;
        let entry = listing
            .entries
            .iter_mut()
            .find(|e| e.symbol.to_string() == symbol)
            .unwrap_or_else(|| panic!("{symbol} is not listed"));
        entry.quote = Quote::new(dec(bid), dec(ask), at).unwrap();
    }

    fn holds(&self, legs: Vec<PositionLeg>) {
        *self.holdings.lock().unwrap() = legs;
    }
}

impl AccountSource for Desk {
    async fn balances(&self) -> Result<Balances, PortError> {
        Ok(self.balances.clone())
    }

    async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
        Ok(self.holdings.lock().unwrap().clone())
    }
}

impl LiveChainSource for Desk {
    async fn listing(&self, _: &Symbol) -> Result<ChainListing, PortError> {
        Ok(self.listing.lock().unwrap().clone())
    }
}

impl OrderGateway for Desk {
    fn client_order_id(&self, order: &ReviewedOrder) -> String {
        vega_alpaca::orders::client_order_id(order.id())
    }

    async fn report(&self, client_order_id: &str) -> Result<Option<OrderReport>, PortError> {
        Ok(self.reports.lock().unwrap().get(client_order_id).cloned())
    }

    async fn submit(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
        let n = self.sent.fetch_add(1, Ordering::SeqCst) + 1;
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

// Shells with a journal.

struct TempDb {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn temp_db() -> TempDb {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vega.sqlite");
    TempDb { _dir: dir, path }
}

type TestShell = Shell<StoppedClock, Desk>;

fn uvxy() -> ChainRequest {
    ChainRequest {
        underlying: "UVXY".into(),
        include_nonstandard: false,
    }
}

/// Loads the chain again and reads the holdings again, as the drawer and
/// a ticket do.
fn refresh(shell: &TestShell) {
    block(async {
        load_chain(shell, &uvxy()).await.unwrap();
        refresh_holdings(shell, TimeDelta::zero()).await;
    });
}

/// A paper shell on `desk` with F3 loaded and the journal at `path`.
fn shell_on(desk: Desk, path: &Path) -> TestShell {
    let shell = Shell::with_account(
        StoppedClock(f3_listing().as_of),
        Environment::Paper,
        Some(desk),
    );
    shell
        .attach_journal(Journal::open(path).unwrap())
        .expect("the shell has no journal yet");
    refresh(&shell);
    shell
}

fn opening(legs: &[(&str, i32)]) -> TicketRequest {
    TicketRequest {
        source: live_request(legs).source,
        limit: None,
        trades: None,
        position: None,
    }
}
/// Reviews and sends `request`. Returns the broker's id and the id it
/// was sent under.
fn send(shell: &TestShell, request: &TicketRequest) -> (String, String) {
    let reviewed = review_order(shell, request).unwrap();
    let sent = block(submit_order(shell, &reviewed.review_id)).unwrap();
    assert_eq!(sent.journal_problem, None);
    (sent.broker_id, sent.client_order_id)
}

/// One unit filled at the net `price`, each leg at its own.
fn fill(order: &(String, String), id: &str, price: &str, legs: &[(&str, &str)]) -> OrderUpdate {
    OrderUpdate {
        broker_id: order.0.clone(),
        client_order_id: order.1.clone(),
        event: TradeEvent::Fill {
            execution: Execution {
                id: id.to_string(),
                qty: Decimal::ONE,
                price: dec(price),
                at: Timestamp::from_str("2026-11-30T15:00:01Z").unwrap(),
                legs: legs
                    .iter()
                    .map(|&(symbol, price)| LegPrice {
                        symbol: symbol.to_string(),
                        price: dec(price),
                    })
                    .collect(),
            },
        },
    }
}

/// F4 opened and filled at 1.62 and 1.46, and held by the account.
fn open_f4(shell: &TestShell, desk: &Desk) {
    let order = send(shell, &opening(LIVE_F4_LEGS));
    let filled = fill(
        &order,
        "exec-1",
        "1.14",
        &[(DEC_25, "1.62"), (JAN_30, "1.46")],
    );
    apply_update(shell, &filled);
    desk.holds(f4_holdings());
    refresh(shell);
}

/// The market moves: the Dec 25 call's mid to 1.20, the Jan 30 call's to
/// 1.60.
fn move_marks(shell: &TestShell, desk: &Desk) {
    desk.quote(DEC_25, "1.15", "1.25");
    desk.quote(JAN_30, "1.55", "1.65");
    refresh(shell);
}

fn only(view: &PositionsView) -> &PositionView {
    assert_eq!(view.positions.len(), 1, "{:?}", view.positions);
    &view.positions[0]
}

/// F4 held, its hedge strip asked for as the screen asks once the position
/// is loaded from the drawer: with the position's id.
fn strip_prompts(shell: &TestShell, position: Option<u32>) -> Vec<String> {
    let asked = live_request(LIVE_F4_LEGS);
    let bytes = block(analyze(shell, &asked)).unwrap();
    let (_, curves): (serde_json::Value, _) = decode_message(&bytes).unwrap();
    let view = hedge(
        shell,
        &HedgeRequest {
            source: asked.source,
            grid: curves[0].clone(),
            cost: 0.002,
            risk_aversion: 0.001,
            spot_vol_per_dollar: 0.02,
            hard_to_borrow: false,
            position,
        },
    )
    .unwrap();
    view.prompts
}

fn exits_of(view: &PositionsView) -> (Option<f64>, Option<f64>) {
    let held = only(view);
    (held.target, held.limit)
}

fn weighted(view: &StatisticsView) -> (Option<f64>, Option<&vega_desktop::dto::ManagedView>) {
    let WeightedView::Value {
        target, managed, ..
    } = &view.weighted
    else {
        panic!("the weighted figures are available: {view:?}");
    };
    (target.as_ref().map(|t| t.dollars), managed.as_ref())
}

// Check 3, the shell's half

#[test]
fn m10_08_a_target_sent_with_statistics_comes_back_with_its_chance() {
    // F1 at half its max profit, as the screen opens it.
    let view = statistics_of("iron_condor", Some(75.0));
    let (target, managed) = weighted(&view);
    assert_eq!(target, Some(75.0));
    assert!(managed.is_none(), "no limit was sent");

    // F2 has no half of an unlimited profit: it takes dollars.
    let f2 = statistics_of("straddle", Some(200.0));
    assert_eq!(weighted(&f2).0, Some(200.0));
    assert!(weighted(&statistics_of("straddle", None)).0.is_none());
}

// Check 4, as it crosses to the screen

#[test]
fn m10_08_managed_p50_crosses_with_its_target_limit_and_median_days() {
    let view = managed_statistics_of("iron_condor", Some(75.0), Some(-150.0));
    let (target, managed) = weighted(&view);
    let managed = managed.expect("a target and a limit were sent");
    assert_eq!(target, Some(75.0));
    assert_eq!((managed.target, managed.limit), (75.0, -150.0));

    let golden: serde_json::Value =
        serde_json::from_str(include_str!("../../../../fixtures/goldens/anchors.json")).unwrap();
    let golden = &golden["m10_08"];
    let error = managed
        .probability
        .error
        .hypot(golden["error"].as_f64().unwrap());
    let gap = (managed.probability.value - golden["probability"].as_f64().unwrap()).abs();
    assert!(gap <= 4.0 * error, "{gap} apart, standard error {error}");
    let median = i64::from(managed.median_days.expect("most paths reach the target"));
    assert!((median - golden["median_days"].as_i64().unwrap()).abs() <= 1);

    // Field names on the wire, and the request as the screen sends it.
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json["weighted"]["managed"]["limit"], -150.0);
    assert!(json["weighted"]["managed"]["medianDays"].is_number());
    assert!(json["weighted"]["managed"]["probability"]["error"].is_number());
    let read: StatisticsRequest = serde_json::from_value(serde_json::json!({
        "analysis": request("iron_condor"),
        "target": 75.0,
        "limit": -150.0,
    }))
    .unwrap();
    assert_eq!(commands::statistics(&fixture_shell(), &read).unwrap(), view);
    // A request from before there were limits still reads: no limit.
    let old: StatisticsRequest = serde_json::from_value(serde_json::json!({
        "analysis": request("iron_condor"),
        "target": 75.0,
    }))
    .unwrap();
    assert_eq!(old.limit, None);
}

// Check 5, behind the field

#[test]
fn m10_08_a_limit_that_is_not_a_loss_is_refused_by_the_command_too() {
    let refused = commands::statistics(
        &fixture_shell(),
        &StatisticsRequest {
            analysis: request("iron_condor"),
            target: Some(75.0),
            limit: Some(150.0),
        },
    )
    .unwrap_err();
    assert!(
        matches!(&refused, IpcError::Invalid { message } if message.contains("loss limit")),
        "{refused:?}"
    );
}

// Check 7

#[test]
fn m10_08_a_positions_target_and_limit_are_saved_survive_a_restart_and_load_with_it() {
    let db = temp_db();
    let desk = Desk::new();
    let id = {
        let shell = shell_on(desk.clone(), &db.path);
        open_f4(&shell, &desk);
        let before = positions(&shell).unwrap();
        assert_eq!(exits_of(&before), (None, None));
        let id = only(&before).id;

        let view = set_exits(&shell, id, Some(60.0), Some(-90.0)).unwrap();
        assert_eq!(exits_of(&view), (Some(60.0), Some(-90.0)));
        // On the wire, as the drawer and the stats column read them.
        let json = serde_json::to_value(only(&view)).unwrap();
        assert_eq!(
            (&json["target"], &json["limit"]),
            (&60.0.into(), &(-90.0).into())
        );
        id
    };

    // Another session on the same file.
    let shell = shell_on(desk, &db.path);
    let view = positions(&shell).unwrap();
    assert_eq!(only(&view).id, id);
    assert_eq!(exits_of(&view), (Some(60.0), Some(-90.0)));
    let kept = shell
        .journal()
        .unwrap()
        .lock()
        .unwrap()
        .strategies()
        .unwrap()[0]
        .exits;
    assert_eq!(
        kept,
        ExitLevels {
            target: Some(60.0),
            limit: Some(-90.0)
        }
    );

    // Each can be changed or cleared on its own.
    assert_eq!(
        exits_of(&set_exits(&shell, id, Some(80.0), None).unwrap()),
        (Some(80.0), None)
    );
    assert_eq!(
        exits_of(&set_exits(&shell, id, None, None).unwrap()),
        (None, None)
    );
}

#[test]
fn m10_08_what_is_not_a_target_or_a_limit_is_not_saved() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    open_f4(&shell, &desk);
    let id = only(&positions(&shell).unwrap()).id;
    set_exits(&shell, id, Some(60.0), Some(-90.0)).unwrap();

    for (target, limit, says) in [
        (Some(0.0), None, "profit target"),
        (Some(-5.0), None, "profit target"),
        (Some(f64::NAN), None, "profit target"),
        (None, Some(0.0), "loss limit"),
        (None, Some(90.0), "loss limit"),
        (None, Some(f64::NEG_INFINITY), "loss limit"),
    ] {
        let refused = set_exits(&shell, id, target, limit).unwrap_err();
        assert!(
            matches!(&refused, IpcError::Invalid { message } if message.contains(says)),
            "{target:?} {limit:?}: {refused:?}"
        );
    }
    let nobody = set_exits(&shell, id + 100, Some(60.0), None).unwrap_err();
    assert!(matches!(nobody, IpcError::Invalid { .. }), "{nobody:?}");
    // What was kept is untouched.
    assert_eq!(
        exits_of(&positions(&shell).unwrap()),
        (Some(60.0), Some(-90.0))
    );
}

#[test]
fn m10_08_a_journal_from_before_gains_the_two_columns_empty() {
    let db = temp_db();
    let desk = Desk::new();
    {
        let shell = shell_on(desk.clone(), &db.path);
        open_f4(&shell, &desk);
    }
    // As version 7 left it: no such columns.
    {
        let conn = Connection::open(&db.path).unwrap();
        conn.execute_batch(
            "ALTER TABLE journal_strategies DROP COLUMN profit_target;
             ALTER TABLE journal_strategies DROP COLUMN loss_limit;",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 7).unwrap();
    }
    let shell = shell_on(desk, &db.path);
    let version: i64 = Connection::open(&db.path)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!((version, SCHEMA_VERSION), (8, 8));
    let view = positions(&shell).unwrap();
    assert_eq!(exits_of(&view), (None, None));
    assert!(only(&view).open);
}

// Check 8

#[test]
fn m10_08_a_held_position_at_its_target_or_its_limit_raises_the_prompt() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    open_f4(&shell, &desk);
    let id = only(&positions(&shell).unwrap()).id;
    let raised = |position: Option<u32>| -> Vec<String> {
        strip_prompts(&shell, position)
            .into_iter()
            .filter(|p| p == "targetReached" || p == "stopReached")
            .collect()
    };

    // The marks move: the position is up $126.
    move_marks(&shell, &desk);
    let at = standing(&shell, id).unwrap();
    assert_eq!(at.pnl, Some(126.0));

    // With neither set, neither is raised.
    assert!(raised(Some(id)).is_empty());

    // Short of the target, and nowhere near the limit: still nothing.
    set_exits(&shell, id, Some(126.01), Some(-90.0)).unwrap();
    assert!(raised(Some(id)).is_empty());

    // At the target, to the cent.
    set_exits(&shell, id, Some(126.0), Some(-90.0)).unwrap();
    assert_eq!(raised(Some(id)), ["targetReached"]);
    // The same strategy on screen, but not loaded from the journal, has
    // no target of its own to reach.
    assert!(raised(None).is_empty());
    assert!(raised(Some(id + 100)).is_empty());

    // The marks move the other way: the Dec 25 call to 2.40, the Jan 30 to
    // 1.50. Short two at 1.62: -156. Long three at 1.46: +12. Down $144.
    desk.quote(DEC_25, "2.35", "2.45");
    desk.quote(JAN_30, "1.45", "1.55");
    refresh(&shell);
    assert_eq!(standing(&shell, id).unwrap().pnl, Some(-144.0));
    assert_eq!(raised(Some(id)), ["stopReached"]);
    // A limit not yet reached raises nothing.
    set_exits(&shell, id, Some(126.0), Some(-144.01)).unwrap();
    assert!(raised(Some(id)).is_empty());
    set_exits(&shell, id, Some(126.0), Some(-144.0)).unwrap();
    assert_eq!(raised(Some(id)), ["stopReached"]);
}

#[test]
fn m10_08_a_position_whose_pnl_is_not_known_raises_neither() {
    let db = temp_db();
    let desk = Desk::new();
    let shell = shell_on(desk.clone(), &db.path);
    open_f4(&shell, &desk);
    let id = only(&positions(&shell).unwrap()).id;
    move_marks(&shell, &desk);
    set_exits(&shell, id, Some(1.0), Some(-1.0)).unwrap();
    assert_eq!(
        strip_prompts(&shell, Some(id))
            .iter()
            .filter(|p| *p == "targetReached")
            .count(),
        1
    );

    // One leg loses its bid: its mark is gone, and part of a P&L is not
    // the position's. There is then no P&L to hold against either level.
    desk.quote(JAN_30, "0", "1.65");
    refresh(&shell);
    let at = standing(&shell, id).unwrap();
    assert_eq!(at.pnl, None);
    assert_eq!((at.exits.target, at.exits.limit), (Some(1.0), Some(-1.0)));
    assert_eq!(standing(&shell, id + 100), None);
}
