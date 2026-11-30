//! Plan unit M4-02: buying-power estimate. Check numbers refer to
//! docs/PLAN.md.

use std::str::FromStr;

use vega_analytics::buying_power::{BuyingPowerError, Estimate, estimate};
use vega_domain::Right::{Call, Put};
use vega_domain::{Decimal, Leg, Money, OrderDraft, Permissions, Strategy};
use vega_testkit::strategies::{dec_expiry, f1, f2, f4, jan_expiry, leg};

const LEVEL_3: Permissions = Permissions {
    options_level: 3,
    shares_held: 0,
};

fn test_strategy(legs: impl IntoIterator<Item = Leg>) -> Strategy {
    Strategy::new(legs).unwrap()
}

/// Opens `strategy` at a net per-share limit, positive a debit.
fn bp(strategy: &Strategy, net: &str) -> Estimate {
    bp_with(strategy, net, &LEVEL_3)
}

fn bp_with(strategy: &Strategy, net: &str, permissions: &Permissions) -> Estimate {
    let order = OrderDraft::open(strategy).with_limit(Decimal::from_str(net).unwrap());
    estimate(&order, permissions).unwrap()
}

fn dollars(text: &str) -> Money {
    Money::parse(text).unwrap()
}

// Check 1

#[test]
fn m4_02_a_long_call_needs_its_debit() {
    let call = test_strategy([leg("TEST", dec_expiry(), "100", Call, 1)]);
    let result: Estimate = bp(&call, "1.46");
    assert_eq!(result.amount(), dollars("146.00"));
    assert_eq!(result.to_string(), "≈ 146.00 (estimate)");
}

// Check 2

#[test]
fn m4_02_a_debit_vertical_needs_its_debit() {
    let vertical = test_strategy([
        leg("TEST", dec_expiry(), "100", Call, 1),
        leg("TEST", dec_expiry(), "105", Call, -1),
    ]);
    assert_eq!(bp(&vertical, "2.00").amount(), dollars("200.00"));
}

// Check 3

#[test]
fn m4_02_a_credit_vertical_needs_its_width_less_the_credit() {
    let vertical = test_strategy([
        leg("TEST", dec_expiry(), "95", Put, -1),
        leg("TEST", dec_expiry(), "90", Put, 1),
    ]);
    assert_eq!(bp(&vertical, "-1.00").amount(), dollars("400.00"));
}

// Check 4

#[test]
fn m4_02_the_condor_and_straddle_fixtures() {
    assert_eq!(bp(&f1(), "-1.50").amount(), dollars("350.00"));
    assert_eq!(bp(&f2(), "8.00").amount(), dollars("800.00"));
}

// Check 5

#[test]
fn m4_02_a_same_strike_calendar_needs_its_debit() {
    let calendar = test_strategy([
        leg("UVXY", dec_expiry(), "25", Call, -1),
        leg("UVXY", jan_expiry(), "25", Call, 1),
    ]);
    assert_eq!(bp(&calendar, "0.90").amount(), dollars("90.00"));
}

// Check 6

#[test]
fn m4_02_f4_needs_its_strike_gap_on_the_shorts_plus_its_debit() {
    // 2 × (30 − 25) × 100 + 114.00
    assert_eq!(bp(&f4(), "1.14").amount(), dollars("1114.00"));
    // Twice the size, twice the requirement.
    let doubled = test_strategy([
        leg("UVXY", dec_expiry(), "25", Call, -4),
        leg("UVXY", jan_expiry(), "30", Call, 6),
    ]);
    assert_eq!(bp(&doubled, "1.14").amount(), dollars("2228.00"));
}

// The rule's edges, beyond the numbered checks.

#[test]
fn m4_02_a_lone_short_put_is_cash_secured() {
    let put = test_strategy([leg("TEST", dec_expiry(), "95", Put, -1)]);
    assert_eq!(bp(&put, "-1.20").amount(), dollars("9380.00"));
}

#[test]
fn m4_02_held_shares_cover_short_calls() {
    let calls = test_strategy([leg("TEST", dec_expiry(), "105", Call, -2)]);
    let holding = |shares| Permissions {
        options_level: 1,
        shares_held: shares,
    };
    // Covered, the credit frees buying power.
    assert_eq!(
        bp_with(&calls, "-0.80", &holding(200)).amount(),
        dollars("-160.00")
    );
    // One contract short of cover, the loss has no limit.
    let order = OrderDraft::open(&calls).with_limit(Decimal::from_str("-0.80").unwrap());
    assert_eq!(
        estimate(&order, &holding(199)),
        Err(BuyingPowerError::Unbounded)
    );
}

#[test]
fn m4_02_closing_legs_carry_only_their_cash() {
    let close = OrderDraft::close(&f1()).with_limit(Decimal::from_str("0.40").unwrap());
    assert_eq!(
        estimate(&close, &LEVEL_3).unwrap().amount(),
        dollars("40.00")
    );
}

#[test]
fn m4_02_an_order_without_a_limit_has_no_estimate() {
    assert_eq!(
        estimate(&OrderDraft::open(&f1()), &LEVEL_3),
        Err(BuyingPowerError::NoLimit)
    );
}
