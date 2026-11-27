//! Plan unit M0-05: contracts, legs and strategies. Check numbers refer to
//! docs/PLAN.md; F1, F2 and F4 are the shared fixtures defined there.

use std::collections::HashMap;

use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use vega_domain::{
    Contract, Deliverable, Expiry, Instrument, Leg, Price, Quantity, Right, Strategy,
    StrategyError, Strike, Symbol,
};

fn symbol(text: &str) -> Symbol {
    Symbol::parse(text).unwrap()
}

fn qty(n: i32) -> Quantity {
    Quantity::new(n).unwrap()
}

fn option(underlying: &str, (y, m, d): (i32, u32, u32), strike: &str, right: Right) -> Contract {
    Contract::standard(
        symbol(underlying),
        Expiry::from_ymd(y, m, d).unwrap(),
        Strike::parse(strike).unwrap(),
        right,
    )
}

const DEC: (i32, u32, u32) = (2026, 12, 18);
const JAN: (i32, u32, u32) = (2027, 1, 15);

fn dec_25_call() -> Contract {
    option("UVXY", DEC, "25", Right::Call)
}

fn jan_30_call() -> Contract {
    option("UVXY", JAN, "30", Right::Call)
}

/// F4: the UVXY calendar back ratio, scaled by `units`.
fn f4(units: i32) -> Strategy {
    Strategy::new([
        Leg::option(dec_25_call(), qty(-2 * units)),
        Leg::option(jan_30_call(), qty(3 * units)),
    ])
    .unwrap()
}

/// F1: the iron condor on TEST.
fn f1() -> Strategy {
    Strategy::new([
        Leg::option(option("TEST", DEC, "90", Right::Put), qty(1)),
        Leg::option(option("TEST", DEC, "95", Right::Put), qty(-1)),
        Leg::option(option("TEST", DEC, "105", Right::Call), qty(-1)),
        Leg::option(option("TEST", DEC, "110", Right::Call), qty(1)),
    ])
    .unwrap()
}

/// F2: the long straddle on TEST.
fn f2() -> Strategy {
    Strategy::new([
        Leg::option(option("TEST", DEC, "100", Right::Call), qty(1)),
        Leg::option(option("TEST", DEC, "100", Right::Put), qty(1)),
    ])
    .unwrap()
}

// Check 1

#[test]
fn m0_05_f4_builds_as_one_unit_of_minus_two_plus_three() {
    let strategy = f4(1);
    assert_eq!(strategy.underlying(), &symbol("UVXY"));
    assert_eq!(strategy.legs().len(), 2);
    assert_eq!(strategy.units(), 1);
    assert_eq!(strategy.ratio(), [-2, 3]);
}

// Check 2

#[test]
fn m0_05_doubling_the_quantities_doubles_units_and_keeps_the_ratio() {
    let strategy = f4(2);
    assert_eq!(strategy.legs()[0].quantity, qty(-4));
    assert_eq!(strategy.legs()[1].quantity, qty(6));
    assert_eq!(strategy.units(), 2);
    assert_eq!(strategy.ratio(), [-2, 3]);
}

// Check 3

#[test]
fn m0_05_legs_that_cancel_leave_nothing() {
    let result = Strategy::new([
        Leg::option(dec_25_call(), qty(1)),
        Leg::option(dec_25_call(), qty(-1)),
    ]);
    assert_eq!(result, Err(StrategyError::Empty));
}

#[test]
fn m0_05_no_legs_is_not_a_strategy() {
    assert_eq!(Strategy::new([]), Err(StrategyError::Empty));
}

#[test]
fn m0_05_a_cancelled_leg_disappears_and_the_rest_remain() {
    let strategy = Strategy::new([
        Leg::option(dec_25_call(), qty(2)),
        Leg::option(jan_30_call(), qty(3)),
        Leg::option(dec_25_call(), qty(-2)),
    ])
    .unwrap();
    assert_eq!(strategy.legs().len(), 1);
    assert_eq!(
        strategy.legs()[0].instrument,
        Instrument::Option(jan_30_call())
    );
}

// Check 4

#[test]
fn m0_05_duplicate_contracts_are_netted_into_one_leg() {
    let strategy = Strategy::new([
        Leg::option(dec_25_call(), qty(1)),
        Leg::option(dec_25_call(), qty(2)),
    ])
    .unwrap();
    assert_eq!(strategy.legs().len(), 1);
    assert_eq!(strategy.legs()[0].quantity, qty(3));
}

#[test]
fn m0_05_netting_averages_entry_prices_on_the_same_side_only() {
    let price = |text| Price::parse(text).unwrap();

    let same_side = Strategy::new([
        Leg::option(dec_25_call(), qty(1)).with_entry(price("1.00")),
        Leg::option(dec_25_call(), qty(3)).with_entry(price("2.00")),
    ])
    .unwrap();
    assert_eq!(same_side.legs()[0].entry, Some(price("1.75")));

    let one_unpriced = Strategy::new([
        Leg::option(dec_25_call(), qty(1)).with_entry(price("1.00")),
        Leg::option(dec_25_call(), qty(3)),
    ])
    .unwrap();
    assert_eq!(one_unpriced.legs()[0].entry, None);

    let opposite_sides = Strategy::new([
        Leg::option(dec_25_call(), qty(3)).with_entry(price("1.00")),
        Leg::option(dec_25_call(), qty(-1)).with_entry(price("2.00")),
    ])
    .unwrap();
    assert_eq!(opposite_sides.legs()[0].quantity, qty(2));
    assert_eq!(opposite_sides.legs()[0].entry, None);
}

#[test]
fn m0_05_netting_that_overflows_is_an_error() {
    let result = Strategy::new([
        Leg::option(dec_25_call(), qty(i32::MAX)),
        Leg::option(dec_25_call(), qty(1)),
    ]);
    assert_eq!(result, Err(StrategyError::QuantityOverflow));
}

// Check 5

#[test]
fn m0_05_legs_on_two_underlyings_are_rejected() {
    let result = Strategy::new([
        Leg::option(dec_25_call(), qty(1)),
        Leg::option(option("TEST", DEC, "100", Right::Call), qty(1)),
    ]);
    assert_eq!(
        result,
        Err(StrategyError::MixedUnderlying {
            first: symbol("UVXY"),
            other: symbol("TEST"),
        })
    );
}

#[test]
fn m0_05_shares_of_another_underlying_are_rejected_too() {
    let result = Strategy::new([
        Leg::option(dec_25_call(), qty(-1)),
        Leg::shares(symbol("SPY"), qty(100)),
    ]);
    assert!(matches!(result, Err(StrategyError::MixedUnderlying { .. })));
}

// Check 6

#[test]
fn m0_05_upside_slope_in_dollars_per_dollar() {
    assert_eq!(f4(1).upside_slope(), 100, "F4: net one long call");
    assert_eq!(f1().upside_slope(), 0, "F1: the call spread cancels");
    assert_eq!(
        f2().upside_slope(),
        100,
        "F2: one long call, the put is worthless"
    );

    let covered_call = Strategy::new([
        Leg::shares(symbol("TEST"), qty(100)),
        Leg::option(option("TEST", DEC, "55", Right::Call), qty(-1)),
    ])
    .unwrap();
    assert_eq!(covered_call.upside_slope(), 0, "covered call: capped");

    let short_straddle = Strategy::new([
        Leg::option(option("TEST", DEC, "100", Right::Call), qty(-1)),
        Leg::option(option("TEST", DEC, "100", Right::Put), qty(-1)),
    ])
    .unwrap();
    assert_eq!(
        short_straddle.upside_slope(),
        -100,
        "short call: unbounded loss"
    );

    assert_eq!(f4(2).upside_slope(), 200);
}

#[test]
fn m0_05_expiries_are_distinct_and_sorted() {
    let dec = Expiry::from_ymd(2026, 12, 18).unwrap();
    let jan = Expiry::from_ymd(2027, 1, 15).unwrap();

    let reversed = Strategy::new([
        Leg::option(jan_30_call(), qty(3)),
        Leg::option(dec_25_call(), qty(-2)),
    ])
    .unwrap();
    assert_eq!(reversed.expiries(), [dec, jan]);
    assert_eq!(f1().expiries(), [dec]);

    let shares_only = Strategy::new([Leg::shares(symbol("TEST"), qty(100))]).unwrap();
    assert!(shares_only.expiries().is_empty());
}

// Check 7

#[test]
fn m0_05_a_non_standard_deliverable_is_reported() {
    let standard = dec_25_call();
    assert!(standard.is_standard());

    let adjusted = Contract {
        deliverable: Deliverable::NonStandard,
        ..dec_25_call()
    };
    assert!(!adjusted.is_standard());
    assert_ne!(standard, adjusted, "they are different series");

    // Different series are not netted against each other.
    let strategy = Strategy::new([
        Leg::option(standard, qty(1)),
        Leg::option(adjusted, qty(-1)),
    ])
    .unwrap();
    assert_eq!(strategy.legs().len(), 2);
}

#[test]
fn m0_05_serde_cannot_build_an_invalid_strategy() {
    let json = serde_json::to_string(&f4(1)).unwrap();
    assert_eq!(serde_json::from_str::<Strategy>(&json).unwrap(), f4(1));
    assert!(serde_json::from_str::<Strategy>("[]").is_err());
}

// Check 8

/// A small pool, so generated legs collide often enough to exercise netting.
fn any_instrument() -> impl Strategy_<Value = Instrument> {
    let underlying = prop_oneof![4 => Just("UVXY"), 1 => Just("TEST")];
    let option = (
        underlying.clone(),
        prop_oneof![Just(DEC), Just(JAN)],
        prop_oneof![Just("25"), Just("30")],
        prop_oneof![Just(Right::Call), Just(Right::Put)],
    )
        .prop_map(|(u, e, k, r)| Instrument::Option(option(u, e, k, r)));
    let shares = underlying.prop_map(|u| Instrument::Shares(symbol(u)));
    prop_oneof![5 => option, 1 => shares]
}

// proptest's `Strategy` trait shares its name with the type under test.
use proptest::strategy::Strategy as Strategy_;

fn any_legs() -> impl Strategy_<Value = Vec<Leg>> {
    let quantity = (-5..=5i32).prop_filter("non-zero", |n| *n != 0);
    prop::collection::vec(
        (any_instrument(), quantity).prop_map(|(i, n)| Leg::new(i, qty(n))),
        0..8,
    )
}

#[test]
fn m0_05_property_every_strategy_that_builds_is_valid() {
    let mut runner = TestRunner::deterministic();
    runner
        .run(&any_legs(), |legs| {
            // The answer netting should reach, worked out independently.
            let mut expected: HashMap<Instrument, i32> = HashMap::new();
            for leg in &legs {
                *expected.entry(leg.instrument.clone()).or_default() += leg.quantity.get();
            }
            expected.retain(|_, net| *net != 0);

            match Strategy::new(legs.clone()) {
                Ok(strategy) => {
                    prop_assert!(!strategy.legs().is_empty());
                    for leg in strategy.legs() {
                        prop_assert_eq!(leg.instrument.underlying(), strategy.underlying());
                        prop_assert_eq!(
                            expected.get(&leg.instrument).copied(),
                            Some(leg.quantity.get())
                        );
                    }
                    // Unique instruments: as many legs as distinct instruments.
                    prop_assert_eq!(strategy.legs().len(), expected.len());

                    let units = strategy.units();
                    prop_assert!(units >= 1);
                    for (leg, per_unit) in strategy.legs().iter().zip(strategy.ratio()) {
                        prop_assert_eq!(per_unit * units as i32, leg.quantity.get());
                    }
                }
                Err(StrategyError::Empty) => prop_assert!(expected.is_empty()),
                Err(StrategyError::MixedUnderlying { first, other }) => {
                    prop_assert_ne!(&first, &other);
                    let has = |s: &Symbol| legs.iter().any(|l| l.instrument.underlying() == s);
                    prop_assert!(has(&first) && has(&other));
                }
                Err(StrategyError::QuantityOverflow) => {
                    prop_assert!(false, "quantities this small cannot overflow");
                }
            }
            Ok(())
        })
        .unwrap();
}
