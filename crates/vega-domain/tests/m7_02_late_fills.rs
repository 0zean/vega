//! Plan unit M7-02, check 6: a fill that arrives after an order's final
//! state still counts. Check numbers refer to docs/PLAN.md; the journal's
//! side of this check, and the other checks, are in
//! `apps/desktop/src-tauri/tests/m7_02_fills.rs`.

use std::str::FromStr;

use vega_domain::{
    Decimal, Execution, OrderState, OrderTracker, OrderUpdate, Timestamp, TrackedOrder, TradeEvent,
};

fn execution(id: &str, units: i64) -> Execution {
    Execution {
        id: id.to_string(),
        qty: Decimal::from(units),
        price: Decimal::from_str("1.14").unwrap(),
        at: Timestamp::from_str("2026-11-30T15:00:01Z").unwrap(),
        legs: Vec::new(),
    }
}

fn update(event: TradeEvent) -> OrderUpdate {
    OrderUpdate {
        broker_id: "order-1".to_string(),
        client_order_id: "vega-1".to_string(),
        event,
    }
}

fn partial(id: &str, units: i64) -> OrderUpdate {
    update(TradeEvent::PartialFill {
        execution: execution(id, units),
    })
}

fn fill(id: &str, units: i64) -> OrderUpdate {
    update(TradeEvent::Fill {
        execution: execution(id, units),
    })
}

fn filled(tracker: &OrderTracker) -> Decimal {
    tracker.get("order-1").unwrap().filled()
}

// Check 6

#[test]
fn m7_02_a_partial_fill_after_the_final_fill_still_counts() {
    // Three units in two fills, the final one reported first.
    let mut tracker = OrderTracker::new();
    assert!(tracker.apply(&fill("exec-b", 2)));
    assert_eq!(tracker.get("order-1").unwrap().state, OrderState::Filled);
    assert_eq!(filled(&tracker), Decimal::from(2));

    assert!(tracker.apply(&partial("exec-a", 1)));
    assert_eq!(filled(&tracker), Decimal::from(3));
    // The state is settled: the late partial does not reopen the order.
    assert_eq!(tracker.get("order-1").unwrap().state, OrderState::Filled);
}

#[test]
fn m7_02_filled_is_the_sum_of_distinct_executions() {
    let mut tracker = OrderTracker::new();
    tracker.apply(&fill("exec-b", 2));
    assert!(tracker.apply(&partial("exec-a", 1)));
    // Each again, as a stream that reconnects replays them: nothing changes.
    assert!(!tracker.apply(&partial("exec-a", 1)));
    assert!(!tracker.apply(&fill("exec-b", 2)));
    assert_eq!(filled(&tracker), Decimal::from(3));
    assert_eq!(tracker.get("order-1").unwrap().executions.len(), 2);
}

#[test]
fn m7_02_a_fill_after_a_cancel_counts_and_the_order_stays_cancelled() {
    let mut tracker = OrderTracker::new();
    tracker.apply(&update(TradeEvent::Working));
    tracker.apply(&update(TradeEvent::Canceled));
    assert!(tracker.apply(&partial("exec-a", 1)));
    assert_eq!(filled(&tracker), Decimal::from(1));
    assert_eq!(tracker.get("order-1").unwrap().state, OrderState::Canceled);
    // Anything but a fill still changes nothing after the end.
    assert!(!tracker.apply(&update(TradeEvent::Working)));
    assert!(!tracker.apply(&update(TradeEvent::Expired)));
    assert_eq!(tracker.get("order-1").unwrap().state, OrderState::Canceled);
}

#[test]
fn m7_02_restoring_an_order_adds_what_is_missing_and_never_reopens_it() {
    let known = |state: OrderState, executions: Vec<Execution>| TrackedOrder {
        client_order_id: "vega-1".to_string(),
        state,
        executions,
        replaces: None,
    };
    // An order from an earlier session, as the journal has it.
    let mut tracker = OrderTracker::new();
    tracker.restore(
        "order-1",
        known(OrderState::PartiallyFilled, vec![execution("exec-a", 1)]),
    );
    assert_eq!(
        tracker.get("order-1").unwrap().state,
        OrderState::PartiallyFilled
    );
    assert_eq!(filled(&tracker), Decimal::from(1));

    // The broker's report moves it on; the execution held is not doubled.
    tracker.restore(
        "order-1",
        known(
            OrderState::Filled,
            vec![execution("exec-a", 1), execution("exec-b", 2)],
        ),
    );
    assert_eq!(tracker.get("order-1").unwrap().state, OrderState::Filled);
    assert_eq!(filled(&tracker), Decimal::from(3));

    // An older view of it does not take it back.
    tracker.restore("order-1", known(OrderState::Working, Vec::new()));
    assert_eq!(tracker.get("order-1").unwrap().state, OrderState::Filled);
    assert_eq!(filled(&tracker), Decimal::from(3));
}
