//! Plan unit M4-05: the trade journal and strategy grouping. Check numbers
//! refer to docs/PLAN.md. Every test runs on a temporary SQLite file.

use std::path::PathBuf;
use std::str::FromStr;

use vega_desktop::journal::{Journal, JournalError, Origin};
use vega_desktop::store::Archive;
use vega_domain::{
    Decimal, Execution, Leg, OrderDraft, OrderUpdate, Permissions, ReviewId, Right, RiskSummary,
    Strategy, SubmittedOrder, Timestamp, TradeEvent,
};
use vega_testkit::strategies::{dec_expiry, f4, jan_expiry, leg, qty};

/// F4's analysis as the shell sends it to the UI.
const F4_ANALYSIS: &[u8] = include_bytes!("../../../../fixtures/ipc/f4_analysis.bin");

struct TempDb {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn temp_db() -> TempDb {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vega.sqlite");
    TempDb { _dir: dir, path }
}

fn time(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

/// `strategy` opened at `limit`, accepted as `broker_id`.
fn submitted(strategy: &Strategy, limit: &str, review: u128, broker_id: &str) -> SubmittedOrder {
    let order = OrderDraft::open(strategy)
        .with_limit(dec(limit))
        .review(
            &Permissions {
                options_level: 3,
                shares_held: 0,
            },
            RiskSummary {
                max_loss: None,
                buying_power: None,
            },
            ReviewId::new(review),
        )
        .unwrap();
    SubmittedOrder {
        client_order_id: format!("vega-{review:032x}"),
        order,
        broker_id: broker_id.to_string(),
        replaces: None,
    }
}

fn fill(order: &SubmittedOrder, execution: &str, units: &str, price: &str) -> OrderUpdate {
    OrderUpdate {
        broker_id: order.broker_id.clone(),
        client_order_id: order.client_order_id.clone(),
        event: TradeEvent::Fill {
            execution: Execution {
                id: execution.to_string(),
                qty: dec(units),
                price: dec(price),
                at: time("2026-11-30T15:00:01Z"),
                legs: Vec::new(),
            },
        },
    }
}

fn single(right: Right, strike: &str, n: i32) -> Strategy {
    Strategy::new([leg("UVXY", dec_expiry(), strike, right, n)]).unwrap()
}

const AT: &str = "2026-11-30T15:00:00Z";

// Check 1

#[test]
fn m4_05_fills_of_one_multi_leg_order_form_f4() {
    let db = temp_db();
    let mut journal = Journal::open(&db.path).unwrap();
    let order = submitted(&f4(), "1.14", 1, "order-1");
    let id = journal
        .record_order(&order, time(AT), Some(F4_ANALYSIS), None)
        .unwrap()
        .expect("a multi-leg order founds a strategy");
    assert!(journal.apply(&fill(&order, "exec-1", "1", "1.14")).unwrap());
    // The stream replaying the fill changes nothing.
    assert!(!journal.apply(&fill(&order, "exec-1", "1", "1.14")).unwrap());

    let strategies = journal.strategies().unwrap();
    assert_eq!(strategies.len(), 1);
    let s = &strategies[0];
    assert_eq!((s.id, s.origin), (id, Origin::Order));
    assert_eq!(s.position, Some(f4()));
    assert_eq!(s.lots.len(), 2);
    assert!(journal.ungrouped().unwrap().is_empty());

    // Two units in two fills: −4/+6, still one strategy.
    let doubled = Strategy::new([
        leg("UVXY", dec_expiry(), "25", Right::Call, -4),
        leg("UVXY", jan_expiry(), "30", Right::Call, 6),
    ])
    .unwrap();
    let order = submitted(&doubled, "1.10", 2, "order-2");
    let id = journal
        .record_order(&order, time(AT), None, None)
        .unwrap()
        .unwrap();
    journal.apply(&fill(&order, "exec-2", "1", "1.10")).unwrap();
    journal.apply(&fill(&order, "exec-3", "1", "1.10")).unwrap();
    let s = journal
        .strategies()
        .unwrap()
        .into_iter()
        .find(|s| s.id == id)
        .unwrap();
    assert_eq!(s.position, Some(doubled));

    // A fill of an order the journal never saw is left for reconciliation.
    let stranger = submitted(&f4(), "1.14", 9, "order-9");
    assert!(
        !journal
            .apply(&fill(&stranger, "exec-9", "1", "1.14"))
            .unwrap()
    );
}

// Check 2

#[test]
fn m4_05_single_leg_fills_stay_ungrouped_until_grouped_by_hand() {
    let db = temp_db();
    let mut journal = Journal::open(&db.path).unwrap();
    let put = submitted(&single(Right::Put, "20", -1), "-0.45", 1, "order-1");
    let call = submitted(&single(Right::Call, "30", 2), "0.60", 2, "order-2");
    // One put, then two calls in one fill.
    for (order, execution, units) in [(&put, "exec-1", "1"), (&call, "exec-2", "2")] {
        assert_eq!(
            journal.record_order(order, time(AT), None, None).unwrap(),
            None
        );
        journal
            .apply(&fill(order, execution, units, "0.50"))
            .unwrap();
    }
    assert!(journal.strategies().unwrap().is_empty());
    let lots = journal.ungrouped().unwrap();
    assert_eq!(lots.iter().map(|l| l.quantity).collect::<Vec<_>>(), [-1, 2]);

    // Grouped by hand, and the grouping survives reopening.
    let ids: Vec<_> = lots.iter().map(|l| l.id).collect();
    let group = journal.group(&ids).unwrap();
    assert!(matches!(
        journal.group(&ids[..1]),
        Err(JournalError::AlreadyGrouped(_))
    ));
    drop(journal);
    let mut journal = Journal::open(&db.path).unwrap();
    let strategies = journal.strategies().unwrap();
    assert_eq!(strategies.len(), 1);
    assert_eq!(strategies[0].origin, Origin::Manual);
    assert_eq!(
        strategies[0].position,
        Some(
            Strategy::new([
                leg("UVXY", dec_expiry(), "20", Right::Put, -1),
                leg("UVXY", dec_expiry(), "30", Right::Call, 2),
            ])
            .unwrap()
        )
    );
    assert!(journal.ungrouped().unwrap().is_empty());
    assert_eq!(journal.entry_analysis(group).unwrap(), None);

    // Ungrouped, and that survives reopening too.
    assert_eq!(journal.ungroup(group).unwrap(), ids);
    drop(journal);
    let mut journal = Journal::open(&db.path).unwrap();
    assert!(journal.strategies().unwrap().is_empty());
    assert_eq!(journal.ungrouped().unwrap(), lots);
    assert!(matches!(
        journal.ungroup(group),
        Err(JournalError::UnknownStrategy(_))
    ));

    // One strategy, one underlying.
    let spy = Strategy::new([Leg::option(
        vega_testkit::strategies::option("SPY", dec_expiry(), "600", Right::Call),
        qty(1),
    )])
    .unwrap();
    let spy = submitted(&spy, "5.00", 3, "order-3");
    journal.record_order(&spy, time(AT), None, None).unwrap();
    journal.apply(&fill(&spy, "exec-3", "1", "5.00")).unwrap();
    let all: Vec<_> = journal.ungrouped().unwrap().iter().map(|l| l.id).collect();
    assert!(matches!(
        journal.group(&all),
        Err(JournalError::MixedUnderlyings)
    ));
}

// Check 3

#[test]
fn m4_05_the_analysis_stored_at_entry_comes_back_byte_identical() {
    let db = temp_db();
    let mut journal = Journal::open(&db.path).unwrap();
    let order = submitted(&f4(), "1.14", 1, "order-1");
    let id = journal
        .record_order(&order, time(AT), Some(F4_ANALYSIS), None)
        .unwrap()
        .unwrap();
    assert_eq!(
        journal.entry_analysis(id).unwrap().as_deref(),
        Some(F4_ANALYSIS)
    );
    assert_eq!(
        journal.order_analysis("order-1").unwrap().as_deref(),
        Some(F4_ANALYSIS)
    );
}

// Check 4

#[test]
fn m4_05_reopening_the_database_preserves_the_journal() {
    let db = temp_db();
    let mut journal = Journal::open(&db.path).unwrap();
    let f4_order = submitted(&f4(), "1.14", 1, "order-1");
    let id = journal
        .record_order(&f4_order, time(AT), Some(F4_ANALYSIS), None)
        .unwrap()
        .unwrap();
    journal
        .apply(&fill(&f4_order, "exec-1", "1", "1.14"))
        .unwrap();
    let put = submitted(&single(Right::Put, "20", -1), "-0.45", 2, "order-2");
    let call = submitted(&single(Right::Call, "30", 2), "0.60", 3, "order-3");
    let lone = submitted(&single(Right::Put, "15", 1), "0.20", 4, "order-4");
    for (order, execution, units) in [
        (&put, "exec-2", "1"),
        (&call, "exec-3", "2"),
        (&lone, "exec-4", "1"),
    ] {
        journal.record_order(order, time(AT), None, None).unwrap();
        journal
            .apply(&fill(order, execution, units, "0.50"))
            .unwrap();
    }
    let lots = journal.ungrouped().unwrap();
    let group = journal.group(&[lots[0].id, lots[1].id]).unwrap();
    let strategies = journal.strategies().unwrap();
    let ungrouped = journal.ungrouped().unwrap();
    drop(journal);

    // The file also opens as the archive, at the same schema.
    drop(Archive::open(&db.path).unwrap());
    let mut journal = Journal::open(&db.path).unwrap();
    assert_eq!(journal.strategies().unwrap(), strategies);
    assert_eq!(journal.ungrouped().unwrap(), ungrouped);
    assert_eq!(ungrouped.len(), 1);
    assert_eq!(strategies[0].position, Some(f4()));
    assert_eq!(strategies[1].id, group);
    assert_eq!(
        journal.entry_analysis(id).unwrap().as_deref(),
        Some(F4_ANALYSIS)
    );
    // Recorded fills stay applied once after reopening.
    assert!(
        !journal
            .apply(&fill(&f4_order, "exec-1", "1", "1.14"))
            .unwrap()
    );
    assert_eq!(
        journal
            .record_order(&f4_order, time(AT), None, None)
            .unwrap(),
        Some(id)
    );
}
