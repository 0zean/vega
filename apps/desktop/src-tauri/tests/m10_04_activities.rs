//! Plan unit M10-04: activity polling and expiry-day warnings. Check
//! numbers refer to docs/PLAN.md. The schedule and the warnings as plain
//! functions are `crates/vega-app/tests/m10_04_schedule.rs`; Alpaca's
//! activities endpoint is `crates/vega-alpaca/tests/m10_04_activities.rs`.
//!
//! Every test runs on a temporary SQLite file, with a clock the test sets
//! and a broker in memory whose activities the test writes.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use vega_app::chain::{ChainListing, ListedEntry};
use vega_app::ports::{
    AccountSource, Balances, Clock, LiveChainSource, OrderGateway, OrderReport, PortError,
    PositionLeg,
};
use vega_app::reconcile::{Activity, ActivityKind};
use vega_desktop::activities::{Applied, Poll, apply, poll_if_due};
use vega_desktop::codegen::{
    FixedBroker, LIVE_F4_LEGS, f3_broker, f3_listing, fixture_account, holding, live_request,
};
use vega_desktop::commands::{Shell, load_chain};
use vega_desktop::dto::{ChainRequest, HedgeRequest, PositionView, PositionsView, TicketRequest};
use vega_desktop::hedging::hedge;
use vega_desktop::journal::Journal;
use vega_desktop::positions::positions;
use vega_desktop::store::SCHEMA_VERSION;
use vega_desktop::trading::{apply_update, refresh_holdings, review_order, submit_order};
use vega_domain::Right::{Call, Put};
use vega_domain::{
    Contract, Decimal, Environment, Execution, Expiry, LegPrice, NaiveDate, OccSymbol, OrderUpdate,
    Price, Quote, ReviewedOrder, Strike, SubmittedOrder, Symbol, TimeDelta, Timestamp, TradeEvent,
};
use vega_quant::american;
use vega_quant::black::Market;

const DEC_25: &str = "UVXY261218C00025000";
const JAN_30: &str = "UVXY270115C00030000";

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn utc(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

/// A clock the test sets.
#[derive(Clone)]
struct Hands(Arc<Mutex<Timestamp>>);

impl Hands {
    fn at(now: Timestamp) -> Self {
        Self(Arc::new(Mutex::new(now)))
    }

    fn set(&self, now: &str) {
        *self.0.lock().unwrap() = utc(now);
    }
}

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        *self.0.lock().unwrap()
    }
}

// A broker that lists F3 and reports the activities the test gives it.

#[derive(Clone)]
struct Desk {
    balances: Balances,
    activities: Arc<Mutex<Vec<Activity>>>,
    /// The day each read asked from.
    asked: Arc<Mutex<Vec<NaiveDate>>>,
    /// While set, a read fails.
    down: Arc<Mutex<bool>>,
    sent: Arc<AtomicU64>,
}

impl Desk {
    fn new() -> Self {
        Self {
            balances: fixture_account().0,
            activities: Arc::default(),
            asked: Arc::default(),
            down: Arc::default(),
            sent: Arc::default(),
        }
    }

    fn reports(&self, activities: Vec<Activity>) {
        *self.activities.lock().unwrap() = activities;
    }

    fn reads(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

impl AccountSource for Desk {
    async fn balances(&self) -> Result<Balances, PortError> {
        Ok(self.balances.clone())
    }

    async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
        Ok(Vec::new())
    }

    async fn activities(&self, since: NaiveDate) -> Result<Vec<Activity>, PortError> {
        self.asked.lock().unwrap().push(since);
        if *self.down.lock().unwrap() {
            return Err(PortError::new("the activities could not be reached"));
        }
        Ok(self.activities.lock().unwrap().clone())
    }
}

impl LiveChainSource for Desk {
    async fn listing(&self, _: &Symbol) -> Result<ChainListing, PortError> {
        Ok(f3_listing())
    }
}

impl OrderGateway for Desk {
    fn client_order_id(&self, order: &ReviewedOrder) -> String {
        vega_alpaca::orders::client_order_id(order.id())
    }

    async fn report(&self, _: &str) -> Result<Option<OrderReport>, PortError> {
        Ok(None)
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

type TestShell = Shell<Hands, Desk>;

fn uvxy_chain() -> ChainRequest {
    ChainRequest {
        underlying: "UVXY".into(),
        include_nonstandard: false,
    }
}

/// A paper shell on `desk` at F3's own moment, 30 November, with F3
/// loaded and the journal at `path`.
fn shell_on(desk: Desk, path: &Path) -> (TestShell, Hands) {
    let hands = Hands::at(f3_listing().as_of);
    let shell = Shell::with_account(hands.clone(), Environment::Paper, Some(desk));
    shell
        .attach_journal(Journal::open(path).unwrap())
        .expect("the shell has no journal yet");
    block(load_chain(&shell, &uvxy_chain())).unwrap();
    (shell, hands)
}

/// Sends `legs` as an opening order and fills one unit, each leg at its
/// own price.
fn open(shell: &TestShell, legs: &[(&str, i32)], id: &str, net: &str, prices: &[(&str, &str)]) {
    let request = TicketRequest {
        source: live_request(legs).source,
        limit: None,
        trades: None,
        position: None,
    };
    let reviewed = review_order(shell, &request).unwrap();
    let sent = block(submit_order(shell, &reviewed.review_id)).unwrap();
    assert_eq!(sent.journal_problem, None);
    apply_update(
        shell,
        &OrderUpdate {
            broker_id: sent.broker_id,
            client_order_id: sent.client_order_id,
            event: TradeEvent::Fill {
                execution: Execution {
                    id: id.to_string(),
                    qty: Decimal::ONE,
                    price: dec(net),
                    at: utc("2026-11-30T15:00:01Z"),
                    legs: prices
                        .iter()
                        .map(|&(symbol, price)| LegPrice {
                            symbol: symbol.to_string(),
                            price: dec(price),
                        })
                        .collect(),
                },
            },
        },
    );
}

/// F4 opened on 30 November and filled at 1.62 and 1.46: short two Dec 25
/// calls for a $324 credit, long three Jan 30 calls for $438.
fn open_f4(shell: &TestShell) {
    open(
        shell,
        LIVE_F4_LEGS,
        "exec-1",
        "1.14",
        &[(DEC_25, "1.62"), (JAN_30, "1.46")],
    );
}

fn activity(id: &str, kind: ActivityKind, date: &str, symbol: &str, qty: i64) -> Activity {
    Activity {
        id: id.to_string(),
        kind,
        date: day(date),
        symbol: symbol.to_string(),
        qty: Decimal::from(qty),
    }
}

/// The two short Dec 25 calls assigned on their expiry, and the share
/// trade Alpaca posts beside it.
fn assigned() -> Vec<Activity> {
    vec![
        activity("a-1", ActivityKind::Assignment, "2026-12-18", DEC_25, 2),
        activity("a-2", ActivityKind::ShareTrade, "2026-12-18", "UVXY", -200),
    ]
}

/// The three Jan 30 calls exercised on theirs.
fn exercised() -> Vec<Activity> {
    vec![
        activity("b-1", ActivityKind::Exercise, "2027-01-15", JAN_30, -3),
        activity("b-2", ActivityKind::ShareTrade, "2027-01-15", "UVXY", 300),
    ]
}

fn poll(shell: &TestShell) -> Poll {
    block(poll_if_due(shell)).expect("the activities are read")
}

fn only(view: &PositionsView) -> &PositionView {
    assert_eq!(view.positions.len(), 1, "{:?}", view.positions);
    &view.positions[0]
}

fn money(text: &Option<String>) -> Decimal {
    dec(text.as_deref().expect("an amount"))
}

fn legs_of(position: &PositionView) -> Vec<(&str, i32)> {
    position
        .legs
        .iter()
        .map(|l| (l.symbol.as_str(), l.leg.quantity))
        .collect()
}

fn lots_in(path: &Path) -> i64 {
    Connection::open(path)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM journal_lots", [], |r| r.get(0))
        .unwrap()
}

// Check 1

#[test]
fn m10_04_activities_are_read_at_the_open_and_at_2115_on_an_expiry_day_and_at_no_other_time() {
    let db = temp_db();
    let desk = Desk::new();
    let (shell, hands) = shell_on(desk.clone(), &db.path);
    open_f4(&shell);

    // New York is five hours behind UTC all through. Friday 18 December is
    // the day the Dec 25 calls expire; the Jan 30 calls expire in January.
    // Each row is a moment the app looks, and the reads there have been by
    // then.
    let table: &[(&str, usize, &str)] = &[
        ("2026-12-18T14:00:00Z", 0, "Friday 09:00"),
        ("2026-12-18T14:29:59Z", 0, "a second before the open"),
        ("2026-12-18T14:30:00Z", 1, "the open"),
        ("2026-12-18T14:31:00Z", 1, "a minute after"),
        ("2026-12-18T17:00:00Z", 1, "noon"),
        ("2026-12-18T21:00:00Z", 1, "the close"),
        ("2026-12-19T02:00:00Z", 1, "21:00"),
        ("2026-12-19T02:14:59Z", 1, "a second before 21:15"),
        ("2026-12-19T02:15:00Z", 2, "21:15 on the expiry day"),
        ("2026-12-19T02:16:00Z", 2, "a minute after"),
        ("2026-12-19T04:59:00Z", 2, "23:59"),
        ("2026-12-19T14:30:00Z", 2, "Saturday 09:30: no open"),
        ("2026-12-20T02:15:00Z", 2, "Saturday 21:15"),
        ("2026-12-20T14:30:00Z", 2, "Sunday 09:30"),
        ("2026-12-21T14:29:00Z", 2, "Monday before the open"),
        ("2026-12-21T14:30:00Z", 3, "Monday's open"),
        ("2026-12-21T20:00:00Z", 3, "Monday afternoon"),
        (
            "2026-12-22T02:15:00Z",
            3,
            "Monday 21:15: nothing held expires",
        ),
        ("2026-12-22T14:30:00Z", 4, "Tuesday's open"),
    ];
    for &(at, reads, what) in table {
        hands.set(at);
        let polled = poll(&shell);
        assert_eq!(desk.reads(), reads, "{what} ({at})");
        // A read happens when one is counted, and only then.
        let read_now = matches!(polled, Poll::Read(_));
        let before = table
            .iter()
            .take_while(|row| row.0 != at)
            .last()
            .map_or(0, |row| row.1);
        assert_eq!(read_now, reads > before, "{what} ({at})");
    }
    // Every read asked from the day the oldest option held was opened.
    assert!(
        desk.asked
            .lock()
            .unwrap()
            .iter()
            .all(|d| *d == day("2026-11-30"))
    );
}

#[test]
fn m10_04_on_a_day_nothing_held_expires_only_the_open_reads() {
    let db = temp_db();
    let desk = Desk::new();
    let (shell, hands) = shell_on(desk.clone(), &db.path);
    open_f4(&shell);

    // Thursday 17 December, through to midnight.
    for (at, reads) in [
        ("2026-12-17T14:30:00Z", 1),
        ("2026-12-18T02:15:00Z", 1),
        ("2026-12-18T04:59:00Z", 1),
    ] {
        hands.set(at);
        poll(&shell);
        assert_eq!(desk.reads(), reads, "{at}");
    }
}

#[test]
fn m10_04_a_time_that_passed_while_the_app_was_closed_is_answered_once_when_it_opens() {
    let db = temp_db();
    let desk = Desk::new();
    {
        let (shell, hands) = shell_on(desk.clone(), &db.path);
        open_f4(&shell);
        // Thursday's open, and then the app is closed.
        hands.set("2026-12-17T14:30:00Z");
        assert!(matches!(poll(&shell), Poll::Read(_)));
    }
    // Opened again on Saturday: Friday's open and Friday's 21:15 both
    // passed. One read answers them, and the next look finds nothing due.
    let (shell, hands) = shell_on(desk.clone(), &db.path);
    hands.set("2026-12-19T16:00:00Z");
    assert!(matches!(poll(&shell), Poll::Read(_)));
    assert_eq!(poll(&shell), Poll::NotDue);
    assert_eq!(desk.reads(), 2);
}

#[test]
fn m10_04_a_read_that_fails_is_asked_again_and_one_with_nothing_held_is_not_asked_at_all() {
    let db = temp_db();
    let desk = Desk::new();
    let (shell, hands) = shell_on(desk.clone(), &db.path);

    // Nothing held: the open comes and nothing is asked of the broker.
    hands.set("2026-12-17T14:30:00Z");
    assert_eq!(poll(&shell), Poll::NothingHeld);
    assert_eq!(poll(&shell), Poll::NotDue);
    assert_eq!(desk.reads(), 0);
    drop(shell);

    let db = temp_db();
    let (shell, hands) = shell_on(desk.clone(), &db.path);
    open_f4(&shell);
    *desk.down.lock().unwrap() = true;
    hands.set("2026-12-18T14:30:00Z");
    let failed = block(poll_if_due(&shell)).unwrap_err();
    assert!(failed.contains("could not be reached"), "{failed}");
    // Not counted as read: a minute later it is asked again, and answered.
    *desk.down.lock().unwrap() = false;
    hands.set("2026-12-18T14:31:00Z");
    assert!(matches!(poll(&shell), Poll::Read(_)));
    assert_eq!(poll(&shell), Poll::NotDue);
    assert_eq!(desk.reads(), 2);
}

// Check 2

#[test]
fn m10_04_an_assignment_then_an_exercise_change_the_drawer_as_m7_06_check_2() {
    let db = temp_db();
    let desk = Desk::new();
    let (shell, hands) = shell_on(desk.clone(), &db.path);
    open_f4(&shell);
    let before = positions(&shell).unwrap();
    assert_eq!(legs_of(only(&before)), [(DEC_25, -2), (JAN_30, 3)]);
    assert_eq!(money(&only(&before).cost), dec("114"));

    // In paper the assignment shows the next trading day: Monday's open.
    desk.reports(assigned());
    hands.set("2026-12-21T14:30:00Z");
    let read = poll(&shell);
    assert_eq!(
        read,
        Poll::Read(Applied {
            applied: vec!["a-1".into(), "a-2".into()],
            unmatched: Vec::new(),
        })
    );

    // F4 assigned: the short calls are gone and the strategy is short 200
    // shares at 25.00. Still one position, and nothing ungrouped.
    let view = positions(&shell).unwrap();
    assert!(view.ungrouped.is_empty());
    let held = only(&view);
    assert!(held.open);
    assert_eq!(legs_of(held), [(JAN_30, 3), ("UVXY", -200)]);
    let shares = &held.legs[1];
    assert_eq!(shares.entry.as_deref(), Some("25"));
    assert_eq!(money(&shares.cost), dec("-5000"));
    // The calls' $324 credit is now realised.
    assert_eq!(money(&held.realised), dec("324"));
    assert_eq!(money(&held.cost), dec("438") - dec("5000"));
    // The shares are marked at the chain's spot, as any leg is marked.
    assert_eq!(shares.mark_problem, None);
    assert!(held.missing.is_empty() && held.problem.is_none());

    // Then the three Jan 30 calls are exercised: 300 shares at 30.00, of
    // which 200 close the short.
    let mut all = assigned();
    all.extend(exercised());
    desk.reports(all);
    hands.set("2027-01-18T14:30:00Z");
    let read = poll(&shell);
    assert_eq!(
        read,
        Poll::Read(Applied {
            applied: vec!["b-1".into(), "b-2".into()],
            unmatched: Vec::new(),
        })
    );

    // M7-06 check 2: +100 shares costing $3,000.00, and −$1,000.00
    // realised on the 200 that were short at 25 and bought in at 30.
    let view = positions(&shell).unwrap();
    let held = only(&view);
    assert!(held.open);
    assert_eq!(legs_of(held), [("UVXY", 100)]);
    assert_eq!(held.legs[0].entry.as_deref(), Some("30"));
    assert_eq!(money(&held.legs[0].cost), dec("3000"));
    assert_eq!(money(&held.cost), dec("3000"));
    // With the premiums: +324 for the calls assigned, −438 for the calls
    // exercised, −1,000 on the shares.
    assert_eq!(money(&held.realised), dec("324") - dec("438") - dec("1000"));
}

#[test]
fn m10_04_an_expiry_closes_the_leg_and_a_position_wholly_expired_is_closed() {
    let db = temp_db();
    let desk = Desk::new();
    let (shell, hands) = shell_on(desk.clone(), &db.path);
    open_f4(&shell);

    // Both of F4's legs expire worthless, each on its day.
    desk.reports(vec![
        activity("e-1", ActivityKind::Expiry, "2026-12-18", DEC_25, -2),
        activity("e-2", ActivityKind::Expiry, "2027-01-15", JAN_30, 3),
    ]);
    hands.set("2027-01-18T14:30:00Z");
    assert!(matches!(poll(&shell), Poll::Read(_)));

    let view = positions(&shell).unwrap();
    let held = only(&view);
    assert!(!held.open);
    assert!(held.legs.is_empty());
    // The credit kept and the debit lost: 324 − 438.
    assert_eq!(money(&held.realised), dec("-114"));
    // Nothing is held now, so the next open asks nothing.
    hands.set("2027-01-19T14:30:00Z");
    assert_eq!(poll(&shell), Poll::NothingHeld);
}

#[test]
fn m10_04_an_ungrouped_long_call_exercised_leaves_ungrouped_shares() {
    let db = temp_db();
    let desk = Desk::new();
    let (shell, hands) = shell_on(desk.clone(), &db.path);
    // One leg: a single-leg order's fill belongs to no strategy.
    open(&shell, &[(DEC_25, 1)], "exec-1", "1.62", &[]);
    let mut journal = Journal::open(&db.path).unwrap();
    assert_eq!(journal.ungrouped().unwrap().len(), 1);

    // The long call exercised: 100 shares at 25, ungrouped as it was.
    let exercise = [activity(
        "x-1",
        ActivityKind::Exercise,
        "2026-12-18",
        DEC_25,
        1,
    )];
    let done = apply(&mut journal, &exercise, 1).unwrap();
    assert_eq!(done.applied, ["x-1"]);
    drop(journal);

    hands.set("2026-12-21T14:00:00Z");
    let view = positions(&shell).unwrap();
    assert!(view.positions.is_empty());
    let lots: Vec<_> = view
        .ungrouped
        .iter()
        .map(|l| (l.symbol.as_str(), l.quantity, l.price.as_deref()))
        .collect();
    assert_eq!(
        lots,
        [
            (DEC_25, 1, Some("1.62")),
            (DEC_25, -1, Some("0")),
            ("UVXY", 100, Some("25")),
        ]
    );
}

// Check 3

#[test]
fn m10_04_the_same_page_applied_twice_changes_nothing() {
    let db = temp_db();
    let desk = Desk::new();
    let (shell, hands) = shell_on(desk.clone(), &db.path);
    open_f4(&shell);
    desk.reports(assigned());

    hands.set("2026-12-21T14:30:00Z");
    assert!(matches!(poll(&shell), Poll::Read(applied) if applied.applied.len() == 2));
    let once = positions(&shell).unwrap();
    let lots = lots_in(&db.path);
    // Two fills, the two calls leaving, the shares arriving.
    assert_eq!(lots, 4);

    // The same page at the next read, and at the one after.
    for at in ["2026-12-22T14:30:00Z", "2026-12-23T14:30:00Z"] {
        hands.set(at);
        assert_eq!(poll(&shell), Poll::Read(Applied::default()), "{at}");
        assert_eq!(positions(&shell).unwrap(), once, "{at}");
        assert_eq!(lots_in(&db.path), lots, "{at}");
    }
    assert_eq!(desk.reads(), 3);

    // And handed straight to the journal twice more, in a session of its
    // own: what was applied is remembered by the file, not by the app.
    drop(shell);
    let mut journal = Journal::open(&db.path).unwrap();
    let mut twice = assigned();
    twice.extend(assigned());
    assert_eq!(apply(&mut journal, &twice, 9).unwrap(), Applied::default());
    assert_eq!(journal.applied_activities().unwrap(), ["a-1", "a-2"]);
    drop(journal);
    assert_eq!(lots_in(&db.path), lots);
}

#[test]
fn m10_04_an_activity_for_a_contract_not_held_is_left_and_tried_again() {
    let db = temp_db();
    let desk = Desk::new();
    let (shell, hands) = shell_on(desk.clone(), &db.path);
    open_f4(&shell);
    // Three contracts assigned where two are short, and one never held.
    desk.reports(vec![
        activity("u-1", ActivityKind::Assignment, "2026-12-18", DEC_25, 3),
        activity(
            "u-2",
            ActivityKind::Expiry,
            "2026-12-18",
            "UVXY261218P00020000",
            -1,
        ),
    ]);

    let before = positions(&shell).unwrap();
    for at in ["2026-12-21T14:30:00Z", "2026-12-22T14:30:00Z"] {
        hands.set(at);
        let read = poll(&shell);
        assert_eq!(
            read,
            Poll::Read(Applied {
                applied: Vec::new(),
                unmatched: vec!["u-1".into(), "u-2".into()],
            }),
            "{at}"
        );
    }
    assert_eq!(positions(&shell).unwrap(), before);
    let journal = Journal::open(&db.path).unwrap();
    assert!(journal.applied_activities().unwrap().is_empty());
}

#[test]
fn m10_04_a_version_6_journal_keeps_its_lots_and_takes_an_activity() {
    let db = temp_db();
    let desk = Desk::new();
    {
        let (shell, _) = shell_on(desk.clone(), &db.path);
        open_f4(&shell);
    }
    // The file as the last schema left it: every lot an execution's, and
    // no activity tables.
    let conn = Connection::open(&db.path).unwrap();
    conn.execute_batch(
        "CREATE TEMP TABLE kept AS SELECT id, execution_id, leg, instrument, quantity,
            strategy_id, price FROM journal_lots;
         DROP TABLE journal_lots;
         DROP TABLE journal_activities;
         DROP TABLE journal_activity_polls;
         CREATE TABLE journal_lots (
            id INTEGER PRIMARY KEY,
            execution_id TEXT NOT NULL REFERENCES journal_executions (execution_id),
            leg INTEGER NOT NULL,
            instrument TEXT NOT NULL,
            quantity INTEGER NOT NULL CHECK (quantity <> 0),
            strategy_id INTEGER REFERENCES journal_strategies (id),
            price TEXT,
            UNIQUE (execution_id, leg)
         );
         INSERT INTO journal_lots SELECT * FROM kept;
         DROP TABLE kept;
         CREATE INDEX journal_lots_by_strategy ON journal_lots (strategy_id);
         ALTER TABLE journal_strategies DROP COLUMN profit_target;
         ALTER TABLE journal_strategies DROP COLUMN loss_limit;
         PRAGMA user_version = 6;",
    )
    .unwrap();
    drop(conn);

    let mut journal = Journal::open(&db.path).unwrap();
    let version: i64 = Connection::open(&db.path)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    let lots = journal.strategies().unwrap().remove(0).lots;
    let kept: Vec<_> = lots
        .iter()
        .map(|l| (l.id, l.quantity, l.price, l.execution_id.as_str()))
        .collect();
    assert_eq!(
        kept,
        [
            (1, -2, Some(dec("1.62")), "exec-1"),
            (2, 3, Some(dec("1.46")), "exec-1"),
        ]
    );
    assert!(lots.iter().all(|l| l.activity.is_none()));
    assert_eq!(journal.activities_polled().unwrap(), None);

    let done = apply(&mut journal, &assigned(), 7).unwrap();
    assert_eq!(done.applied, ["a-1", "a-2"]);
    let lots = journal.strategies().unwrap().remove(0).lots;
    assert_eq!(lots.len(), 4);
    assert_eq!(lots[2].activity.as_deref(), Some("a-1"));
    assert_eq!(lots[3].activity.as_deref(), Some("a-1"));
}

// Check 4: the strip, on the December expiry's own day. The chain is UVXY
// at σ = 1.00 as M8-03's is, read at the moment the strip is asked for.

fn dec18() -> Expiry {
    Expiry::from_ymd(2026, 12, 18).unwrap()
}

fn jan15() -> Expiry {
    Expiry::from_ymd(2027, 1, 15).unwrap()
}

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn listing(as_of: Timestamp, expiries: &[Expiry]) -> ChainListing {
    let market = Market {
        spot: 23.41,
        rate: 0.04,
        carry_yield: 0.0,
    };
    let mut entries = Vec::new();
    for &expiry in expiries {
        let years = expiry.years_from(as_of);
        for half in 40..=54 {
            let strike = f64::from(half) / 2.0;
            for right in [Call, Put] {
                // Nothing is quoted under two cents: with minutes left,
                // that is every contract out of the money, and the strip
                // needs the ones either side of spot.
                let mid = american::value(right, &market, strike, 1.0, years, 201).max(0.02);
                // A cent either side, or a twentieth of the price where
                // that is less: with minutes left the options near the
                // money are worth a few cents and quoted tightly.
                let half = (mid * 0.05).min(0.01);
                let cents = |x: f64| Decimal::from_str(&format!("{x:.6}")).unwrap();
                let text = Strike::parse(&format!("{strike}")).unwrap();
                entries.push(ListedEntry {
                    symbol: OccSymbol::new(uvxy(), expiry, right, text).unwrap(),
                    contract: Contract::standard(uvxy(), expiry, text, right),
                    quote: Quote::new(cents(mid - half), cents(mid + half), as_of).unwrap(),
                });
            }
        }
    }
    ChainListing {
        underlying: uvxy(),
        as_of,
        spot: Price::parse("23.41").unwrap(),
        entries,
    }
}

/// Short two of the calls expiring on 18 December, in the money so that
/// they are quoted to the close, and long three January calls.
const EXPIRING: &[(&str, i32)] = &[("UVXY261218C00023000", -2), ("UVXY270115C00024000", 3)];

/// Long and short January calls: nothing that expires in December.
const LATER: &[(&str, i32)] = &[("UVXY270115C00023000", -2), ("UVXY270115C00024000", 3)];

const CLOSED: &str = "expiryExerciseClosed";
const STOPPED: &str = "expiryOpeningStopped";
const LIQUIDATION: &str = "expiryLiquidation";

/// The expiry-day warnings on the strip for `legs`, held by the account,
/// with the chain read at `read` and the clock at `now`.
fn warnings(read: &str, now: &str, legs: &[(&str, i32)]) -> Vec<String> {
    let chain = listing(utc(read), &[dec18(), jan15()]);
    let broker = FixedBroker {
        chain,
        positions: legs
            .iter()
            .map(|&(symbol, quantity)| holding(symbol, i64::from(quantity), "1.00"))
            .collect(),
        ..f3_broker(Vec::new())
    };
    let hands = Hands::at(utc(read));
    let shell = Shell::with_account(hands.clone(), Environment::Paper, Some(broker));
    block(load_chain(&shell, &uvxy_chain())).expect("the broker lists the chain");
    block(refresh_holdings(&shell, TimeDelta::zero()));
    hands.set(now);
    let strip = hedge(
        &shell,
        &HedgeRequest {
            source: live_request(legs).source,
            grid: (36..=60).map(|half| f64::from(half) / 2.0).collect(),
            cost: 0.002,
            risk_aversion: 0.001,
            spot_vol_per_dollar: 0.02,
            hard_to_borrow: false,
            position: None,
        },
    )
    .unwrap_or_else(|e| panic!("the strip at {now}: {e:?}"));
    // The position is one the account holds.
    assert_eq!(strip.explorer_note, None, "{now}");
    strip
        .prompts
        .into_iter()
        .filter(|p| [CLOSED, STOPPED, LIQUIDATION].contains(&p.as_str()))
        .collect()
}

#[test]
fn m10_04_on_an_expiry_day_the_strip_raises_its_warnings_at_1500_1515_and_1530() {
    // Friday 18 December 2026, New York five hours behind UTC.
    let table: &[(&str, &[&str], &str)] = &[
        ("2026-12-18T15:00:00Z", &[], "10:00"),
        ("2026-12-18T19:59:00Z", &[], "14:59"),
        ("2026-12-18T20:00:00Z", &[CLOSED], "15:00"),
        ("2026-12-18T20:14:00Z", &[CLOSED], "15:14"),
        ("2026-12-18T20:15:00Z", &[CLOSED, STOPPED], "15:15"),
        ("2026-12-18T20:29:00Z", &[CLOSED, STOPPED], "15:29"),
        (
            "2026-12-18T20:30:00Z",
            &[CLOSED, STOPPED, LIQUIDATION],
            "15:30",
        ),
        (
            "2026-12-18T20:45:00Z",
            &[CLOSED, STOPPED, LIQUIDATION],
            "15:45",
        ),
    ];
    for &(at, expected, what) in table {
        assert_eq!(warnings(at, at, EXPIRING), expected, "{what}");
        // The same moment for a position with nothing expiring that day.
        assert!(warnings(at, at, LATER).is_empty(), "{what}, later legs");
    }
}

#[test]
fn m10_04_the_warnings_go_by_the_clock_and_only_on_the_expiry_day() {
    // A chain read at 14:58 does not hold back the 15:00 warning.
    assert_eq!(
        warnings("2026-12-18T19:58:00Z", "2026-12-18T20:01:00Z", EXPIRING),
        [CLOSED]
    );
    // The day before, at 15:30: nothing expires today.
    assert!(warnings("2026-12-17T20:30:00Z", "2026-12-17T20:30:00Z", EXPIRING).is_empty());
}
