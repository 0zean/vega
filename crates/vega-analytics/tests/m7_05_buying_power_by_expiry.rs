//! Plan unit M7-05: loss bound and buying power by expiry. Check numbers
//! refer to docs/PLAN.md. Check 2, that every M4-02 figure is unchanged,
//! is `m4_02_buying_power.rs` still passing as it stood, and is restated
//! here in one place; the ticket's side of check 5 is
//! `apps/desktop/src-tauri/tests/m7_05_ticket.rs`.

use std::str::FromStr;

use proptest::prelude::*;
use proptest::strategy::{Strategy as Generator, ValueTree};
use proptest::test_runner::TestRunner;
use vega_analytics::buying_power::{BuyingPowerError, estimate};
use vega_domain::Right::{Call, Put};
use vega_domain::{
    Decimal, Expiry, Instrument, Leg, Money, OrderDraft, Permissions, Right, Side, Strategy,
};
use vega_testkit::strategies::{dec_expiry, f1, f2, f4, jan_expiry, leg};

const LEVEL_3: Permissions = Permissions {
    options_level: 3,
    shares_held: 0,
};

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn dollars(text: &str) -> Money {
    Money::parse(text).unwrap()
}

fn open(legs: impl IntoIterator<Item = Leg>, net: &str) -> OrderDraft {
    OrderDraft::open(&Strategy::new(legs).unwrap()).with_limit(dec(net))
}

fn bp(legs: impl IntoIterator<Item = Leg>, net: &str) -> Money {
    estimate(&open(legs, net), &LEVEL_3).unwrap().amount()
}

// Check 1

#[test]
fn m7_05_a_call_spread_in_december_and_a_put_spread_in_january_are_summed() {
    // Each is 5 wide: $500 at risk in December, $500 in January, and the
    // two expiries settle at their own prices, so both can be lost. Less
    // the $150 credit.
    let amount = bp(
        [
            leg("TEST", dec_expiry(), "105", Call, -1),
            leg("TEST", dec_expiry(), "110", Call, 1),
            leg("TEST", jan_expiry(), "95", Put, -1),
            leg("TEST", jan_expiry(), "90", Put, 1),
        ],
        "-1.50",
    );
    assert_eq!(amount, dollars("850.00"));
}

// Check 3

#[test]
fn m7_05_the_same_four_strikes_in_one_expiry_are_worst_cased_at_one_price() {
    // An iron condor: one price cannot be above 110 and below 90.
    let amount = bp(
        [
            leg("TEST", dec_expiry(), "105", Call, -1),
            leg("TEST", dec_expiry(), "110", Call, 1),
            leg("TEST", dec_expiry(), "95", Put, -1),
            leg("TEST", dec_expiry(), "90", Put, 1),
        ],
        "-1.50",
    );
    assert_eq!(amount, dollars("350.00"));
}

// Check 2

#[test]
fn m7_05_every_m4_02_figure_is_unchanged() {
    let call = |expiry, strike, n| leg("TEST", expiry, strike, Call, n);
    // A long call, a debit vertical, a credit vertical.
    assert_eq!(
        bp([call(dec_expiry(), "100", 1)], "1.46"),
        dollars("146.00")
    );
    assert_eq!(
        bp(
            [call(dec_expiry(), "100", 1), call(dec_expiry(), "105", -1)],
            "2.00"
        ),
        dollars("200.00")
    );
    assert_eq!(
        bp(
            [call(dec_expiry(), "100", -1), call(dec_expiry(), "105", 1)],
            "-1.00"
        ),
        dollars("400.00")
    );
    // The fixtures: condor, straddle, F4.
    let fixture = |strategy: &Strategy, net: &str| {
        estimate(&OrderDraft::open(strategy).with_limit(dec(net)), &LEVEL_3)
            .unwrap()
            .amount()
    };
    assert_eq!(fixture(&f1(), "-1.50"), dollars("350.00"));
    assert_eq!(fixture(&f2(), "8.00"), dollars("800.00"));
    assert_eq!(fixture(&f4(), "1.14"), dollars("1114.00"));
    // A same-strike calendar: the later long stays with the short it covers.
    assert_eq!(
        bp(
            [call(dec_expiry(), "100", -1), call(jan_expiry(), "100", 1)],
            "0.90"
        ),
        dollars("90.00")
    );
}

#[test]
fn m7_05_a_later_long_stays_with_the_short_it_covers() {
    // A diagonal beside a January put spread: the diagonal settles in
    // December (5 between its strikes), the put spread in January (5 wide).
    let amount = bp(
        [
            leg("TEST", dec_expiry(), "100", Call, -1),
            leg("TEST", jan_expiry(), "105", Call, 1),
            leg("TEST", jan_expiry(), "95", Put, -1),
            leg("TEST", jan_expiry(), "90", Put, 1),
        ],
        "0.50",
    );
    assert_eq!(amount, dollars("1050.00"));
    // A long alone in another expiry cannot lose more than was paid.
    let amount = bp(
        [
            leg("TEST", dec_expiry(), "105", Call, -1),
            leg("TEST", dec_expiry(), "110", Call, 1),
            leg("TEST", jan_expiry(), "100", Put, 1),
        ],
        "2.00",
    );
    assert_eq!(amount, dollars("700.00"));
}

// Check 5, the estimate's side

#[test]
fn m7_05_an_order_validation_refuses_has_no_estimate() {
    // A short put with nothing behind it, beside a long call: refused as an
    // uncovered short in a multi-leg order, though its loss has a limit.
    let order = open(
        [
            leg("TEST", dec_expiry(), "95", Put, -1),
            leg("TEST", dec_expiry(), "105", Call, 1),
        ],
        "0.20",
    );
    assert!(order.validate(&LEVEL_3).is_err());
    assert_eq!(estimate(&order, &LEVEL_3), Err(BuyingPowerError::Refused));
    // An account without the level for spreads is refused the same way.
    let spread = open(
        [
            leg("TEST", dec_expiry(), "105", Call, -1),
            leg("TEST", dec_expiry(), "110", Call, 1),
        ],
        "-1.00",
    );
    let level_2 = Permissions {
        options_level: 2,
        shares_held: 0,
    };
    assert_eq!(estimate(&spread, &level_2), Err(BuyingPowerError::Refused));
    assert!(estimate(&spread, &LEVEL_3).is_ok());
}

// Check 4

const STRIKES: [i64; 6] = [90, 95, 100, 105, 110, 115];

fn any_leg() -> impl Generator<Value = Leg> {
    (
        prop::bool::ANY,
        0..STRIKES.len(),
        prop::bool::ANY,
        prop_oneof![-3..=-1i32, 1..=3i32],
    )
        .prop_map(|(december, strike, call, n)| {
            let expiry = if december { dec_expiry() } else { jan_expiry() };
            let right = if call { Call } else { Put };
            leg("TEST", expiry, &STRIKES[strike].to_string(), right, n)
        })
}

/// An order of one to four legs at a limit between −3 and 3 dollars.
fn any_order() -> impl Generator<Value = Option<OrderDraft>> {
    (prop::collection::vec(any_leg(), 1..=4), -300..=300i64).prop_map(|(legs, cents)| {
        let strategy = Strategy::new(legs).ok()?;
        Some(OrderDraft::open(&strategy).with_limit(Decimal::new(cents, 2)))
    })
}

fn intrinsic(right: Right, strike: Decimal, price: Decimal) -> Decimal {
    match right {
        Call => (price - strike).max(Decimal::ZERO),
        Put => (strike - price).max(Decimal::ZERO),
    }
}

/// What the order loses, in dollars, if December settles at `december` and
/// January at `january`: its debit, less the value of every leg. A cover
/// group settles at its first expiry, where its expired legs are at
/// intrinsic and its surviving longs are taken at no more than that, the
/// least they can be worth.
fn loss(order: &OrderDraft, december: Decimal, january: Decimal) -> Decimal {
    let price_at = |expiry: Expiry| {
        if expiry == dec_expiry() {
            december
        } else {
            january
        }
    };
    let quantity = Decimal::from(order.quantity());
    let hundred = Decimal::ONE_HUNDRED;
    let mut value = Decimal::ZERO;
    for group in order.cover_groups(&LEVEL_3) {
        let contracts: Vec<_> = group
            .iter()
            .map(|&i| {
                let leg = &order.legs()[i];
                let Instrument::Option(contract) = &leg.instrument else {
                    unreachable!("the generator makes options only");
                };
                (leg, contract)
            })
            .collect();
        let settles = contracts.iter().map(|(_, c)| c.expiry).min().unwrap();
        let price = price_at(settles);
        for (leg, contract) in contracts {
            let sign = match leg.side {
                Side::Buy => Decimal::ONE,
                Side::Sell => -Decimal::ONE,
            };
            value += sign
                * Decimal::from(leg.ratio)
                * quantity
                * hundred
                * intrinsic(contract.right, contract.strike.value(), price);
        }
    }
    order.limit().unwrap() * quantity * hundred - value
}

#[test]
fn m7_05_the_estimate_is_at_least_the_worst_loss_over_a_price_for_each_expiry() {
    // Prices at, between and beyond the strikes.
    let grid: Vec<Decimal> = (0..=40).map(|i| Decimal::from(i * 5)).collect();
    let mut runner = TestRunner::deterministic();
    let mut checked = 0;
    let mut multi_expiry = 0;
    let mut attained = 0;
    while checked < 256 {
        let Some(order) = any_order().new_tree(&mut runner).unwrap().current() else {
            continue;
        };
        if order.validate(&LEVEL_3).is_err() {
            continue;
        }
        let amount = estimate(&order, &LEVEL_3)
            .expect("a validated order has an estimate")
            .amount()
            .amount();
        let mut worst = Decimal::MIN;
        for &december in &grid {
            for &january in &grid {
                let lost = loss(&order, december, january);
                assert!(
                    amount >= lost,
                    "{order:?}: estimate {amount} is under a loss of {lost} at {december} and {january}"
                );
                worst = worst.max(lost);
            }
        }
        // The bound is tight where there is something to lose: the grid
        // holds every strike, and the worst case is at one of them.
        if amount == worst {
            attained += 1;
        }
        let expiries: std::collections::BTreeSet<_> = order
            .legs()
            .iter()
            .filter_map(|l| match &l.instrument {
                Instrument::Option(c) => Some(c.expiry),
                Instrument::Shares(_) => None,
            })
            .collect();
        multi_expiry += usize::from(expiries.len() > 1);
        checked += 1;
    }
    assert_eq!(checked, 256);
    // The run is not all single-expiry orders, nor all slack bounds.
    assert!(
        multi_expiry >= 32,
        "{multi_expiry} of 256 span two expiries"
    );
    assert!(attained >= 128, "{attained} of 256 attain the bound");
}
