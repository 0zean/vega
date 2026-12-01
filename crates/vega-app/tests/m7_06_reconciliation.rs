//! Plan unit M7-06: reconciliation arithmetic. Check numbers refer to
//! docs/PLAN.md. Check 4, that M4-06's four checks stand, is
//! `m4_06_reconciliation.rs` passing as it was written.

use std::str::FromStr;

use vega_app::reconcile::{Activity, ActivityKind, Book, Cause, Holding, Realised};
use vega_domain::{Decimal, Instrument, Money, NaiveDate, Right, Symbol};
use vega_testkit::strategies::{dec_expiry, jan_expiry, option};

const F4: Option<i64> = Some(1);

fn money(text: &str) -> Money {
    Money::parse(text).unwrap()
}

fn call(expiry: vega_domain::Expiry, strike: &str) -> Instrument {
    Instrument::Option(option("UVXY", expiry, strike, Right::Call))
}

fn put(expiry: vega_domain::Expiry, strike: &str) -> Instrument {
    Instrument::Option(option("UVXY", expiry, strike, Right::Put))
}

fn shares() -> Instrument {
    Instrument::Shares(Symbol::parse("UVXY").unwrap())
}

fn holding(strategy: Option<i64>, instrument: Instrument, quantity: i64, cost: &str) -> Holding {
    Holding {
        strategy,
        instrument,
        quantity,
        cost: money(cost),
    }
}

fn activity(id: &str, code: &str, day: u32, symbol: &str, qty: &str) -> Activity {
    Activity {
        id: id.to_string(),
        kind: ActivityKind::from_code(code).unwrap(),
        date: NaiveDate::from_ymd_opt(2026, 12, day).unwrap(),
        symbol: symbol.to_string(),
        qty: Decimal::from_str(qty).unwrap(),
    }
}

/// What closing shares realised, with the strategy and the shares closed.
fn share_closings(realised: &[Realised]) -> Vec<(Option<i64>, i64, Money)> {
    realised
        .iter()
        .filter(|r| r.cause == Cause::SharesClosed)
        .map(|r| (r.strategy, r.quantity, r.amount))
        .collect()
}

// Check 1

#[test]
fn m7_06_a_covered_call_assigned_leaves_no_shares_and_realises_the_gain() {
    // 100 shares bought at 50 and a 55 call sold against them for 1.20.
    let covered = Some(7);
    let mut book = Book::new(
        vec![
            holding(covered, shares(), 100, "5000"),
            holding(covered, call(dec_expiry(), "55"), -1, "-120"),
        ],
        [],
    );
    let done = book.reconcile(&[activity("a-1", "OPASN", 18, "UVXY261218C00055000", "1")]);
    assert!(done.unmatched.is_empty());
    // Called away at 55: nothing is left, long or short.
    assert_eq!(book.holdings(), []);
    assert_eq!(
        share_closings(&done.realised),
        [(covered, 100, money("500.00"))]
    );
    // The call's credit is realised beside it, as before.
    let premium: Vec<_> = done
        .realised
        .iter()
        .filter(|r| r.cause == Cause::Assigned)
        .map(|r| r.amount)
        .collect();
    assert_eq!(premium, [money("120")]);
}

#[test]
fn m7_06_shares_held_outside_the_strategy_are_closed_too() {
    // The same shares, ungrouped: the account is flat either way, so the
    // book must not show a long and a short side by side.
    let mut book = Book::new(
        vec![
            holding(None, shares(), 100, "5000"),
            holding(Some(7), call(dec_expiry(), "55"), -1, "-120"),
        ],
        [],
    );
    let done = book.reconcile(&[activity("a-1", "OPASN", 18, "UVXY261218C00055000", "1")]);
    assert_eq!(book.holdings(), []);
    assert_eq!(share_closings(&done.realised), [(None, 100, money("500"))]);
}

#[test]
fn m7_06_a_delivery_closes_its_own_strategys_shares_before_any_others() {
    let mut book = Book::new(
        vec![
            holding(None, shares(), 100, "4000"),
            holding(Some(7), shares(), 100, "5000"),
            holding(Some(7), call(dec_expiry(), "55"), -1, "-120"),
        ],
        [],
    );
    let done = book.reconcile(&[activity("a-1", "OPASN", 18, "UVXY261218C00055000", "1")]);
    assert_eq!(book.holdings(), [holding(None, shares(), 100, "4000")]);
    assert_eq!(
        share_closings(&done.realised),
        [(Some(7), 100, money("500"))]
    );
}

#[test]
fn m7_06_a_short_put_assigned_against_short_shares_covers_them() {
    // Short 100 at 30, and a 25 put assigned: bought back at 25.
    let mut book = Book::new(
        vec![
            holding(Some(3), shares(), -100, "-3000"),
            holding(Some(3), put(dec_expiry(), "25"), -1, "-80"),
        ],
        [],
    );
    let done = book.reconcile(&[activity("a-1", "OPASN", 18, "UVXY261218P00025000", "1")]);
    assert_eq!(book.holdings(), []);
    assert_eq!(
        share_closings(&done.realised),
        [(Some(3), -100, money("500"))]
    );
}

#[test]
fn m7_06_a_delivery_smaller_than_the_shares_held_closes_part_at_its_share_of_the_cost() {
    // 300 shares costing 15,000 (50 each); one 55 call assigned.
    let mut book = Book::new(
        vec![
            holding(Some(7), shares(), 300, "15000"),
            holding(Some(7), call(dec_expiry(), "55"), -1, "-120"),
        ],
        [],
    );
    let done = book.reconcile(&[activity("a-1", "OPASN", 18, "UVXY261218C00055000", "1")]);
    assert_eq!(book.holdings(), [holding(Some(7), shares(), 200, "10000")]);
    assert_eq!(
        share_closings(&done.realised),
        [(Some(7), 100, money("500"))]
    );
}

// Check 2

/// F4 as filled: 2 Dec 25 calls sold at 1.62, 3 Jan 30 calls bought at 1.46.
fn f4_book() -> Book {
    Book::new(
        vec![
            holding(F4, call(dec_expiry(), "25"), -2, "-324"),
            holding(F4, call(jan_expiry(), "30"), 3, "438"),
        ],
        [],
    )
}

#[test]
fn m7_06_f4_assigned_then_exercised_is_long_100_at_30_and_has_lost_1000_on_the_shares() {
    let mut book = f4_book();
    let assigned = book.reconcile(&[activity("a-1", "OPASN", 18, "UVXY261218C00025000", "2")]);
    assert_eq!(
        book.holdings(),
        [
            holding(F4, call(jan_expiry(), "30"), 3, "438"),
            holding(F4, shares(), -200, "-5000"),
        ]
    );
    assert_eq!(share_closings(&assigned.realised), []);

    // The three Jan 30 calls are exercised: 300 shares at 30. Two hundred
    // of them cover the short from 25.
    let exercised = book.reconcile(&[activity("a-2", "OPEXC", 21, "UVXY270115C00030000", "3")]);
    assert!(exercised.unmatched.is_empty());
    assert_eq!(book.holdings(), [holding(F4, shares(), 100, "3000.00")]);
    assert_eq!(
        share_closings(&exercised.realised),
        [(F4, -200, money("-1000.00"))]
    );
    // Applied in one go, the result is the same.
    let mut at_once = f4_book();
    at_once.reconcile(&[
        activity("a-2", "OPEXC", 21, "UVXY270115C00030000", "3"),
        activity("a-1", "OPASN", 18, "UVXY261218C00025000", "2"),
    ]);
    assert_eq!(at_once.holdings(), book.holdings());
    assert_eq!(at_once.realised(), book.realised());
}

// Check 3

fn two_short_calls() -> Book {
    Book::new(
        vec![holding(Some(5), call(dec_expiry(), "25"), -2, "-324")],
        [],
    )
}

#[test]
fn m7_06_one_assigned_and_one_expired_the_same_day_come_out_right_in_either_id_order() {
    const CALL: &str = "UVXY261218C00025000";
    // The id decides which is applied first when the date is the same.
    for (assignment, expiry) in [("a-1", "a-2"), ("a-2", "a-1")] {
        let mut book = two_short_calls();
        let done = book.reconcile(&[
            activity(assignment, "OPASN", 18, CALL, "1"),
            activity(expiry, "OPEXP", 18, CALL, "1"),
        ]);
        assert!(done.unmatched.is_empty(), "{assignment} first: {done:?}");
        assert_eq!(done.applied.len(), 2);
        // −100 shares at 25, and no option left.
        assert_eq!(
            book.holdings(),
            [holding(Some(5), shares(), -100, "-2500")],
            "assignment as {assignment}"
        );
        let expired: Vec<_> = done
            .realised
            .iter()
            .filter(|r| r.cause == Cause::Expired)
            .map(|r| (r.quantity, r.amount))
            .collect();
        assert_eq!(expired, [(-1, money("162"))]);
        let assigned: Vec<_> = done
            .realised
            .iter()
            .filter(|r| r.cause == Cause::Assigned)
            .map(|r| (r.quantity, r.amount))
            .collect();
        assert_eq!(assigned, [(-1, money("162"))]);
    }
}

#[test]
fn m7_06_an_expiry_removes_only_the_quantity_it_states() {
    let mut book = two_short_calls();
    book.reconcile(&[activity("a-1", "OPEXP", 18, "UVXY261218C00025000", "1")]);
    assert_eq!(
        book.holdings(),
        [holding(Some(5), call(dec_expiry(), "25"), -1, "-162")]
    );
    // Stated with a sign, as Alpaca may: only the size is read.
    let mut book = two_short_calls();
    book.reconcile(&[activity("a-1", "OPEXP", 18, "UVXY261218C00025000", "-2")]);
    assert_eq!(book.holdings(), []);
}

#[test]
fn m7_06_an_expiry_of_more_than_is_held_is_left_unmatched() {
    let mut book = two_short_calls();
    let done = book.reconcile(&[activity("a-1", "OPEXP", 18, "UVXY261218C00025000", "3")]);
    assert_eq!(done.unmatched, ["a-1"]);
    assert_eq!(book.holdings(), two_short_calls().holdings());
}

#[test]
fn m7_06_an_expiry_spread_over_two_holdings_takes_the_oldest_first() {
    let mut book = Book::new(
        vec![
            holding(Some(5), call(dec_expiry(), "25"), -2, "-324"),
            holding(None, call(dec_expiry(), "25"), -1, "-150"),
        ],
        [],
    );
    let done = book.reconcile(&[activity("a-1", "OPEXP", 18, "UVXY261218C00025000", "3")]);
    assert_eq!(book.holdings(), []);
    let expired: Vec<_> = done
        .realised
        .iter()
        .map(|r| (r.strategy, r.quantity, r.amount))
        .collect();
    assert_eq!(
        expired,
        [(Some(5), -2, money("324")), (None, -1, money("150"))]
    );
}
