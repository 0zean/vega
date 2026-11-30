//! Plan unit M4-07: P&L from fills and marks. Check numbers refer to
//! docs/PLAN.md.

use std::str::FromStr;

use vega_analytics::pnl::{Fill, Ledger};
use vega_domain::{
    Decimal, Instrument, Money, Price, Quote, Right, Stat, Symbol, TimeDelta, Timestamp,
};
use vega_testkit::strategies::{dec_expiry, jan_expiry, option};

fn money(text: &str) -> Money {
    Money::parse(text).unwrap()
}

fn price(text: &str) -> Price {
    Price::parse(text).unwrap()
}

fn dec25() -> Instrument {
    Instrument::Option(option("UVXY", dec_expiry(), "25", Right::Call))
}

fn jan30() -> Instrument {
    Instrument::Option(option("UVXY", jan_expiry(), "30", Right::Call))
}

fn fill(instrument: Instrument, quantity: i64, at: &str) -> Fill {
    Fill {
        instrument,
        quantity,
        price: price(at),
    }
}

/// F4: 2 Dec 25 calls sold at 1.62, 3 Jan 30 calls bought at 1.46.
fn f4() -> Ledger {
    Ledger::of([fill(dec25(), -2, "1.62"), fill(jan30(), 3, "1.46")])
}

/// Dec at 1.20 and Jan at 1.60.
fn marks(instrument: &Instrument) -> Stat<Price> {
    if *instrument == dec25() {
        Stat::Value(price("1.20"))
    } else {
        Stat::Value(price("1.60"))
    }
}

// Check 1

#[test]
fn m4_07_f4_filled_at_1_62_and_1_46_costs_114() {
    let ledger = f4();
    assert_eq!(ledger.cost(), money("114.00"));
    assert_eq!(ledger.realised(), Money::ZERO);
    let costs: Vec<_> = ledger.open().iter().map(|l| l.cost).collect();
    assert_eq!(costs, [money("-324"), money("438")]);
}

// Check 2

#[test]
fn m4_07_marked_at_1_20_and_1_60_f4_is_up_126() {
    let pnl = f4().marked(marks);
    assert_eq!(pnl.unrealised.amount, money("126.00"));
    assert!(!pnl.unrealised.is_partial());
    let legs: Vec<_> = pnl.legs.iter().map(|l| l.unrealised.clone()).collect();
    assert_eq!(legs, [Stat::Value(money("84")), Stat::Value(money("42"))]);
    assert_eq!(pnl.legs[0].value, Stat::Value(money("-240")));
}

// Check 3

#[test]
fn m4_07_closing_at_the_marks_realises_126() {
    let mut ledger = f4();
    ledger.apply(&fill(dec25(), 2, "1.20"));
    ledger.apply(&fill(jan30(), -3, "1.60"));
    assert_eq!(ledger.realised(), money("126.00"));
    assert!(ledger.open().is_empty());
    let pnl = ledger.marked(marks);
    assert_eq!(pnl.unrealised.amount, Money::ZERO);
    assert_eq!(pnl.cost, Money::ZERO);

    // Closing in pieces realises in proportion and keeps the average cost.
    let mut ledger = f4();
    ledger.apply(&fill(jan30(), -1, "1.60"));
    assert_eq!(ledger.realised(), money("14"));
    assert_eq!(ledger.open()[1].cost, money("292"));
    // Selling past flat opens a short at the fill price.
    ledger.apply(&fill(jan30(), -3, "1.60"));
    assert_eq!(ledger.realised(), money("42"));
    assert_eq!(
        (ledger.open()[1].quantity, ledger.open()[1].cost),
        (-1, money("-160"))
    );
}

// Check 4

#[test]
fn m4_07_a_one_sided_mark_leaves_that_leg_unavailable_and_the_total_partial() {
    let as_of = Timestamp::from_str("2026-11-30T15:00:00Z").unwrap();
    let one_sided = Quote::new(Decimal::ZERO, Decimal::from_str("1.25").unwrap(), as_of).unwrap();
    let pnl = f4().marked(|instrument| {
        if *instrument == dec25() {
            one_sided.mark(as_of, TimeDelta::minutes(15))
        } else {
            Stat::Value(price("1.60"))
        }
    });
    assert_eq!(pnl.legs[0].unrealised, Stat::unavailable("quote_one_sided"));
    assert_eq!(pnl.legs[0].value, Stat::unavailable("quote_one_sided"));
    assert!(pnl.unrealised.is_partial());
    assert_eq!(pnl.unrealised.missing, [dec25()]);
    // The amount is the Jan leg alone, never the Dec leg at zero.
    assert_eq!(pnl.unrealised.amount, money("42"));
    // Shares mark at a multiplier of one.
    let shares = Instrument::Shares(Symbol::parse("UVXY").unwrap());
    let pnl = Ledger::of([fill(shares, -200, "25.00")]).marked(|_| Stat::Value(price("24.50")));
    assert_eq!(pnl.unrealised.amount, money("100"));
}
