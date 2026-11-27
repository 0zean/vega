//! Plan unit M0-10: exact expiry payoff, extrema and breakevens. Check
//! numbers refer to docs/PLAN.md.

use std::str::FromStr;

use proptest::prelude::*;
use proptest::strategy::Strategy as Generator;
use proptest::test_runner::TestRunner;
use vega_analytics::payoff::{ExpiryPayoff, Extreme, PayoffError};
use vega_domain::Right::{Call, Put};
use vega_domain::{Decimal, Leg, Money, Strategy};
use vega_testkit::strategies::{dec_expiry, f1, f2, f4, leg, qty, symbol};

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn money(text: &str) -> Money {
    Money::parse(text).unwrap()
}

fn bounded(amount: &str, at: &str) -> Extreme {
    Extreme::Bounded {
        amount: money(amount),
        at: dec(at),
    }
}

fn decs(texts: &[&str]) -> Vec<Decimal> {
    texts.iter().map(|t| dec(t)).collect()
}

/// A single-expiry strategy on `TEST`.
fn test_strategy(legs: impl IntoIterator<Item = Leg>) -> Strategy {
    Strategy::new(legs).unwrap()
}

fn option(strike: &str, right: vega_domain::Right, n: i32) -> Leg {
    leg("TEST", dec_expiry(), strike, right, n)
}

// Check 1: F1, the iron condor, entered for a credit of 1.50 a share.

#[test]
fn m0_10_iron_condor() {
    let payoff = ExpiryPayoff::new(&f1(), money("-150")).unwrap();
    assert_eq!(payoff.max_profit(), bounded("150.00", "95"));
    assert_eq!(payoff.max_loss(), bounded("-350.00", "0"));
    assert_eq!(payoff.breakevens(), decs(&["93.50", "106.50"]));

    assert_eq!(payoff.pnl_at(dec("100")), money("150"));
    assert_eq!(payoff.pnl_at(dec("90")), money("-350"));
    assert_eq!(payoff.pnl_at(dec("110")), money("-350"));
    assert_eq!(payoff.pnl_at(dec("500")), money("-350"));
    assert_eq!(payoff.kinks(), decs(&["0", "90", "95", "105", "110"]));
}

// Check 2: F2, the long straddle, entered for a debit of 8.00 a share.

#[test]
fn m0_10_long_straddle() {
    let payoff = ExpiryPayoff::new(&f2(), money("800")).unwrap();
    assert_eq!(payoff.max_profit(), Extreme::Unbounded);
    assert_eq!(payoff.max_loss(), bounded("-800.00", "100"));
    assert_eq!(payoff.breakevens(), decs(&["92.00", "108.00"]));
    // On the downside it is bounded, by the put's value at zero.
    assert_eq!(payoff.pnl_at(dec("0")), money("9200"));
}

// Check 3

#[test]
fn m0_10_short_straddle() {
    let strategy = test_strategy([option("100", Call, -1), option("100", Put, -1)]);
    let payoff = ExpiryPayoff::new(&strategy, money("-800")).unwrap();
    assert_eq!(payoff.max_profit(), bounded("800.00", "100"));
    assert_eq!(payoff.max_loss(), Extreme::Unbounded);
    assert_eq!(payoff.breakevens(), decs(&["92", "108"]));
}

// Check 4

#[test]
fn m0_10_call_back_ratio_in_one_expiry() {
    let strategy = test_strategy([option("100", Call, -1), option("110", Call, 2)]);
    let payoff = ExpiryPayoff::new(&strategy, money("-50")).unwrap();
    assert_eq!(payoff.max_loss(), bounded("-950.00", "110"));
    assert_eq!(payoff.max_profit(), Extreme::Unbounded);
    assert_eq!(payoff.breakevens(), decs(&["100.50", "119.50"]));
    assert_eq!(
        payoff.pnl_at(dec("90")),
        money("50"),
        "keeps the credit below 100"
    );
}

// Check 5

#[test]
fn m0_10_long_put() {
    let strategy = test_strategy([option("50", Put, 1)]);
    let payoff = ExpiryPayoff::new(&strategy, money("200")).unwrap();
    assert_eq!(payoff.max_profit(), bounded("4800.00", "0"));
    assert_eq!(payoff.max_loss(), bounded("-200.00", "50"));
    assert_eq!(payoff.breakevens(), decs(&["48.00"]));
}

// Check 6

#[test]
fn m0_10_covered_call() {
    // 100 shares bought at 50.00, one 55 call sold for 1.00: 5,000 - 100 paid.
    let strategy = test_strategy([
        Leg::shares(symbol("TEST"), qty(100)),
        option("55", Call, -1),
    ]);
    let payoff = ExpiryPayoff::new(&strategy, money("4900")).unwrap();
    assert_eq!(payoff.max_profit(), bounded("600.00", "55"));
    assert_eq!(payoff.max_loss(), bounded("-4900.00", "0"));
    assert_eq!(payoff.breakevens(), decs(&["49.00"]));
}

#[test]
fn m0_10_shares_alone_have_one_breakeven_at_cost() {
    let long = test_strategy([Leg::shares(symbol("TEST"), qty(100))]);
    let payoff = ExpiryPayoff::new(&long, money("5000")).unwrap();
    assert_eq!(payoff.max_profit(), Extreme::Unbounded);
    assert_eq!(payoff.max_loss(), bounded("-5000", "0"));
    assert_eq!(payoff.breakevens(), decs(&["50"]));

    let short = test_strategy([Leg::shares(symbol("TEST"), qty(-100))]);
    let payoff = ExpiryPayoff::new(&short, money("-5000")).unwrap();
    assert_eq!(payoff.max_profit(), bounded("5000", "0"));
    assert_eq!(payoff.max_loss(), Extreme::Unbounded);
    assert_eq!(payoff.breakevens(), decs(&["50"]));
}

#[test]
fn m0_10_a_payoff_that_never_crosses_zero_has_no_breakeven() {
    // A debit call spread somehow entered for a credit: profit everywhere.
    let strategy = test_strategy([option("100", Call, 1), option("105", Call, -1)]);
    let payoff = ExpiryPayoff::new(&strategy, money("-10")).unwrap();
    assert!(payoff.breakevens().is_empty());
    assert_eq!(payoff.max_loss(), bounded("10", "0"));
    assert_eq!(payoff.max_profit(), bounded("510", "105"));
}

#[test]
fn m0_10_a_breakeven_exactly_on_a_strike_is_reported_once() {
    // Long 100 call for free: zero up to the strike, profit above it.
    let strategy = test_strategy([option("100", Call, 1)]);
    let payoff = ExpiryPayoff::new(&strategy, Money::ZERO).unwrap();
    assert_eq!(
        payoff.breakevens(),
        decs(&["0", "100"]),
        "the ends of the flat stretch"
    );

    // A vertical whose debit puts the breakeven on the upper strike.
    let strategy = test_strategy([option("100", Call, 1), option("105", Call, -1)]);
    let payoff = ExpiryPayoff::new(&strategy, money("500")).unwrap();
    assert_eq!(payoff.breakevens(), decs(&["105"]));
}

// Check 7

#[test]
fn m0_10_strategies_spanning_expiries_are_refused() {
    let result = ExpiryPayoff::new(&f4(), money("113.85"));
    assert_eq!(result.unwrap_err(), PayoffError::MultipleExpiries);
}

// Check 8

fn any_single_expiry_strategy() -> impl Generator<Value = (Strategy, Money)> {
    let strike = prop_oneof![Just("40"), Just("45"), Just("50"), Just("55"), Just("60")];
    let right = prop_oneof![Just(Call), Just(Put)];
    let size = (-3..=3i32).prop_filter("non-zero", |n| *n != 0);
    let option_leg =
        (strike, right, size.clone()).prop_map(|(k, r, n)| leg("TEST", dec_expiry(), k, r, n));
    let share_leg = size.prop_map(|n| Leg::shares(symbol("TEST"), qty(n * 100)));
    let legs = prop::collection::vec(prop_oneof![6 => option_leg, 1 => share_leg], 1..6);
    // Cost in whole cents, debit or credit.
    let cost = (-500_000..=500_000i64).prop_map(|cents| Money::new(Decimal::new(cents, 2)));

    (legs, cost).prop_filter_map("legs cancelled out", |(legs, cost)| {
        Strategy::new(legs).ok().map(|strategy| (strategy, cost))
    })
}

#[test]
fn m0_10_property_bounds_hold_on_a_dense_grid_and_breakevens_are_zeros() {
    let zero = Decimal::ZERO;
    // 0 to 150 in steps of 0.25, far beyond the highest strike of 60.
    let grid: Vec<Decimal> = (0..=600).map(|i| Decimal::new(i * 25, 2)).collect();
    // Breakevens come from a division, so allow its last decimal place.
    let rounding = Decimal::new(1, 18);

    let mut runner = TestRunner::deterministic();
    runner
        .run(&any_single_expiry_strategy(), |(strategy, cost)| {
            let payoff = ExpiryPayoff::new(&strategy, cost).unwrap();
            let on_grid: Vec<Decimal> = grid.iter().map(|&s| payoff.pnl_at(s).amount()).collect();
            let far = |spot: i64| payoff.pnl_at(Decimal::from(spot)).amount();

            match payoff.max_profit() {
                Extreme::Bounded { amount, at } => {
                    prop_assert!(on_grid.iter().all(|&p| p <= amount.amount()));
                    prop_assert_eq!(payoff.pnl_at(at), amount, "attained where reported");
                    prop_assert!(far(1_000_000) <= amount.amount());
                }
                Extreme::Unbounded => prop_assert!(far(1_000_000) > far(100_000)),
                Extreme::ModelDependent { .. } => prop_assert!(false, "never produced here"),
            }
            match payoff.max_loss() {
                Extreme::Bounded { amount, at } => {
                    prop_assert!(on_grid.iter().all(|&p| p >= amount.amount()));
                    prop_assert_eq!(payoff.pnl_at(at), amount, "attained where reported");
                    prop_assert!(far(1_000_000) >= amount.amount());
                }
                Extreme::Unbounded => prop_assert!(far(1_000_000) < far(100_000)),
                Extreme::ModelDependent { .. } => prop_assert!(false, "never produced here"),
            }
            prop_assert!(
                !(payoff.max_profit() == Extreme::Unbounded
                    && payoff.max_loss() == Extreme::Unbounded)
            );

            let breakevens = payoff.breakevens();
            for &price in &breakevens {
                prop_assert!(price >= zero);
                prop_assert!(payoff.pnl_at(price).amount().abs() <= rounding);
            }
            prop_assert!(
                breakevens.windows(2).all(|w| w[0] < w[1]),
                "ascending, no repeats"
            );

            // No crossing is missed: wherever the grid changes sign, a
            // breakeven lies inside that step.
            for (step, pnl) in grid.windows(2).zip(on_grid.windows(2)) {
                if (pnl[0] < zero && pnl[1] > zero) || (pnl[0] > zero && pnl[1] < zero) {
                    prop_assert!(
                        breakevens.iter().any(|&b| step[0] <= b && b <= step[1]),
                        "sign change between {} and {} has no breakeven",
                        step[0],
                        step[1]
                    );
                }
            }
            Ok(())
        })
        .unwrap();
}
