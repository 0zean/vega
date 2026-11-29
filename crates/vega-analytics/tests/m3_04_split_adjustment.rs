//! Plan unit M3-04 checks 1 and 2: bars adjusted across splits. Check 3 is
//! a `vega-alpaca` test.

use std::str::FromStr;

use vega_analytics::history::{DailyBars, HistoryError};
use vega_domain::{Bar, Decimal, NaiveDate, Price, Split, Symbol};

fn date(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn price(text: &str) -> Price {
    Price::parse(text).unwrap()
}

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

/// A bar whose open, high and low sit around its close.
fn bar(day: &str, close: &str, volume: i64) -> Bar {
    let c = price(close);
    let wiggle = Decimal::from_str("0.01").unwrap();
    let up = Price::new(c.value() + wiggle).unwrap();
    let down = Price::new(c.value() - wiggle).unwrap();
    Bar::new(date(day), c, up, down, c, Decimal::from(volume)).unwrap()
}

/// UVXY around a 1-for-10 reverse split with ex-date 2024-04-11: before it,
/// shares trade near 2; from it, near 20.
fn as_traded() -> DailyBars {
    DailyBars::new(
        uvxy(),
        vec![
            bar("2024-04-08", "2.00", 50_000_000),
            bar("2024-04-09", "2.10", 40_000_000),
            bar("2024-04-10", "2.05", 45_000_000),
            bar("2024-04-11", "20.90", 4_000_000),
            bar("2024-04-12", "21.20", 3_500_000),
        ],
    )
    .unwrap()
}

fn reverse_split() -> Split {
    Split::new(
        uvxy(),
        date("2024-04-11"),
        Decimal::from(10),
        Decimal::from(1),
    )
    .unwrap()
}

// Check 1

#[test]
fn m3_04_a_reverse_split_multiplies_earlier_prices_and_keeps_true_returns() {
    let raw = as_traded();
    let adjusted = raw.adjusted(&[reverse_split()]);
    let closes: Vec<Price> = adjusted.bars().iter().map(|b| b.close).collect();
    assert_eq!(
        closes,
        ["20.00", "21.00", "20.50", "20.90", "21.20"].map(price)
    );
    for (before, after) in raw.bars().iter().zip(adjusted.bars()) {
        let factor = if before.date < date("2024-04-11") {
            10
        } else {
            1
        };
        let k = Decimal::from(factor);
        assert_eq!(after.open.value(), before.open.value() * k);
        assert_eq!(after.high.value(), before.high.value() * k);
        assert_eq!(after.low.value(), before.low.value() * k);
        assert_eq!(after.volume, before.volume / k);
    }

    // Across the ex-date: what a holder actually made, 20.90 on ten old
    // shares bought at 2.05.
    let truth = (20.90_f64 / (10.0 * 2.05)).ln();
    let returns = adjusted.log_returns();
    let (day, across) = returns[2];
    assert_eq!(day, date("2024-04-11"));
    assert!((across - truth).abs() <= 1e-15, "{across} vs {truth}");
    // Unadjusted, the split shows as a 230% day.
    assert!(raw.log_returns()[2].1 > 2.0);
    // Returns not spanning the split are untouched.
    assert_eq!(returns[0], raw.log_returns()[0]);
    assert_eq!(returns[3], raw.log_returns()[3]);
}

// Check 2

#[test]
fn m3_04_adjusting_twice_changes_nothing() {
    let once = as_traded().adjusted(&[reverse_split()]);
    let twice = once.adjusted(&[reverse_split()]);
    assert_eq!(once, twice);
    assert_eq!(once.applied(), [reverse_split()]);
    // Nor does listing the split twice in one call.
    assert_eq!(
        as_traded().adjusted(&[reverse_split(), reverse_split()]),
        once
    );
}

#[test]
fn m3_04_other_symbols_and_forward_splits() {
    // Another symbol's split does not touch UVXY.
    let other = Split::new(
        Symbol::parse("SRE").unwrap(),
        date("2024-04-10"),
        Decimal::from(1),
        Decimal::from(2),
    )
    .unwrap();
    assert_eq!(as_traded().adjusted(&[other]), as_traded());

    // A 2-for-1 forward split halves earlier prices and doubles volume.
    let forward = Split::new(
        uvxy(),
        date("2024-04-10"),
        Decimal::from(1),
        Decimal::from(2),
    )
    .unwrap();
    let halved = as_traded().adjusted(&[forward]);
    assert_eq!(halved.bars()[0].close, price("1.00"));
    assert_eq!(halved.bars()[0].volume, Decimal::from(100_000_000));
    assert_eq!(halved.bars()[2].close, price("2.05"));
}

#[test]
fn m3_04_bars_out_of_order_or_bad_splits_are_refused() {
    let bars = vec![bar("2024-04-09", "2.10", 1), bar("2024-04-08", "2.00", 1)];
    assert_eq!(
        DailyBars::new(uvxy(), bars),
        Err(HistoryError::Unordered(date("2024-04-08")))
    );
    assert!(Split::new(uvxy(), date("2024-04-11"), Decimal::ZERO, Decimal::from(1)).is_err());
    assert!(
        Bar::new(
            date("2024-04-08"),
            price("2"),
            price("1.9"),
            price("1.8"),
            price("2"),
            Decimal::ZERO
        )
        .is_err(),
        "a high below the open"
    );
}
