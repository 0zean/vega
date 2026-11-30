//! Plan unit M4-06: account activities reconciled into the book. Check
//! numbers refer to docs/PLAN.md.

use std::str::FromStr;

use vega_app::reconcile::{Activity, ActivityKind, Book, Cause, Holding};
use vega_domain::{Decimal, Instrument, Money, NaiveDate, Right, Symbol};
use vega_testkit::strategies::{dec_expiry, jan_expiry, option};

const F4: Option<i64> = Some(1);

fn money(text: &str) -> Money {
    Money::parse(text).unwrap()
}

fn call(expiry: vega_domain::Expiry, strike: &str) -> Instrument {
    Instrument::Option(option("UVXY", expiry, strike, Right::Call))
}

fn holding(strategy: Option<i64>, instrument: Instrument, quantity: i64, cost: &str) -> Holding {
    Holding {
        strategy,
        instrument,
        quantity,
        cost: money(cost),
    }
}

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

fn activity(id: &str, code: &str, date: (i32, u32, u32), symbol: &str, qty: &str) -> Activity {
    Activity {
        id: id.to_string(),
        kind: ActivityKind::from_code(code).unwrap(),
        date: NaiveDate::from_ymd_opt(date.0, date.1, date.2).unwrap(),
        symbol: symbol.to_string(),
        qty: Decimal::from_str(qty).unwrap(),
    }
}

fn uvxy_shares() -> Instrument {
    Instrument::Shares(Symbol::parse("UVXY").unwrap())
}

// Check 1

#[test]
fn m4_06_assignment_of_f4s_short_calls_books_short_shares_in_the_strategy() {
    let mut book = f4_book();
    let activities = [
        activity("a-1", "OPASN", (2026, 12, 18), "UVXY261218C00025000", "2"),
        activity("a-2", "OPTRD", (2026, 12, 18), "UVXY", "-200"),
    ];
    let done = book.reconcile(&activities);
    assert_eq!(done.applied, ["a-1", "a-2"]);
    assert_eq!(
        book.holdings(),
        [
            holding(F4, call(jan_expiry(), "30"), 3, "438"),
            holding(F4, uvxy_shares(), -200, "-5000"),
        ]
    );
    // −200 shares at 25.00.
    let shares = &book.holdings()[1];
    assert_eq!(
        shares.cost.amount() / Decimal::from(shares.quantity),
        Decimal::from(25)
    );
    // The calls' credit is realised.
    assert_eq!(done.realised.len(), 1);
    let r = &done.realised[0];
    assert_eq!(
        (r.strategy, r.quantity, r.cause, r.amount),
        (F4, -2, Cause::Assigned, money("324"))
    );
}

// Check 2

#[test]
fn m4_06_a_worthless_expiry_removes_the_legs_and_realises_their_premium() {
    // F1, entered for a 1.50 credit, every leg expiring worthless.
    let condor = Some(7);
    let test_option =
        |strike: &str, right| Instrument::Option(option("TEST", dec_expiry(), strike, right));
    let mut book = Book::new(
        vec![
            holding(condor, test_option("90", Right::Put), 1, "40"),
            holding(condor, test_option("95", Right::Put), -1, "-110"),
            holding(condor, test_option("105", Right::Call), -1, "-100"),
            holding(condor, test_option("110", Right::Call), 1, "20"),
        ],
        [],
    );
    let activities = [
        activity("e-1", "OPEXP", (2026, 12, 18), "TEST261218P00090000", "-1"),
        activity("e-2", "OPEXP", (2026, 12, 18), "TEST261218P00095000", "1"),
        activity("e-3", "OPEXP", (2026, 12, 18), "TEST261218C00105000", "1"),
        activity("e-4", "OPEXP", (2026, 12, 18), "TEST261218C00110000", "-1"),
    ];
    let done = book.reconcile(&activities);
    assert!(book.holdings().is_empty());
    assert_eq!(
        done.realised.iter().map(|r| r.amount).collect::<Vec<_>>(),
        [money("-40"), money("110"), money("100"), money("-20")]
    );
    assert!(done.realised.iter().all(|r| r.cause == Cause::Expired));
    // In all, the credit: F1's max profit.
    let total: Money = book.realised().iter().map(|r| r.amount).sum();
    assert_eq!(total, money("150"));

    // F4's short calls expiring worthless leave the long calls alone.
    let mut book = f4_book();
    book.reconcile(&[activity(
        "e-5",
        "OPEXP",
        (2026, 12, 18),
        "UVXY261218C00025000",
        "-2",
    )]);
    assert_eq!(
        book.holdings(),
        [holding(F4, call(jan_expiry(), "30"), 3, "438")]
    );
    assert_eq!(book.realised()[0].amount, money("324"));
}

// Check 3

#[test]
fn m4_06_processing_the_same_activities_twice_changes_nothing() {
    let activities = [
        activity("a-1", "OPASN", (2026, 12, 18), "UVXY261218C00025000", "2"),
        activity("a-2", "OPTRD", (2026, 12, 18), "UVXY", "-200"),
        // A contract the book does not hold: left unmatched.
        activity("x-1", "OPEXP", (2026, 12, 18), "UVXY261218P00020000", "-1"),
    ];
    let mut book = f4_book();
    let first = book.reconcile(&activities);
    assert!(first.changed());
    assert_eq!(first.unmatched, ["x-1"]);
    let after_first = book.clone();

    let second = book.reconcile(&activities);
    assert!(!second.changed());
    assert!(second.realised.is_empty());
    assert_eq!(second.unmatched, ["x-1"]);
    assert_eq!(book, after_first);

    // The same page twice in one call is applied once.
    let mut book = f4_book();
    let doubled: Vec<_> = activities.iter().chain(&activities).cloned().collect();
    book.reconcile(&doubled);
    assert_eq!(book.holdings(), after_first.holdings());

    // A book rebuilt from the journal with the ids already applied skips
    // them.
    let mut rebuilt = Book::new(
        after_first.holdings().to_vec(),
        after_first.applied().iter().cloned(),
    );
    assert!(!rebuilt.reconcile(&activities).changed());
    assert_eq!(rebuilt.holdings(), after_first.holdings());
}

// Check 4

#[test]
fn m4_06_both_exercise_codes_are_accepted() {
    assert_eq!(
        ActivityKind::from_code("OPEXC"),
        Some(ActivityKind::Exercise)
    );
    assert_eq!(
        ActivityKind::from_code("OPXRC"),
        Some(ActivityKind::Exercise)
    );
    assert_eq!(ActivityKind::from_code("FILL"), None);

    for code in ["OPEXC", "OPXRC"] {
        let mut book = f4_book();
        let done = book.reconcile(&[activity(
            "x-1",
            code,
            (2027, 1, 15),
            "UVXY270115C00030000",
            "-3",
        )]);
        assert_eq!(done.applied, ["x-1"], "{code}");
        // Three long calls exercised: +300 shares at the 30 strike.
        assert_eq!(
            book.holdings(),
            [
                holding(F4, call(dec_expiry(), "25"), -2, "-324"),
                holding(F4, uvxy_shares(), 300, "9000"),
            ],
            "{code}"
        );
        assert_eq!(
            (done.realised[0].cause, done.realised[0].amount),
            (Cause::Exercised, money("-438"))
        );
    }
}
