//! Plan unit M0-04: OCC option symbols. Check numbers refer to docs/PLAN.md.

use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use vega_domain::{Decimal, Expiry, OccError, OccSymbol, Right, Strike, Symbol};

fn expiry(year: i32, month: u32, day: u32) -> Expiry {
    Expiry::from_ymd(year, month, day).unwrap()
}

// Check 1

#[test]
fn m0_04_parses_a_call_and_formats_it_back() {
    let text = "UVXY261218C00025000";
    let symbol = OccSymbol::parse(text).unwrap();
    assert_eq!(symbol.root().as_str(), "UVXY");
    assert_eq!(symbol.expiry(), expiry(2026, 12, 18));
    assert_eq!(symbol.right(), Right::Call);
    assert_eq!(symbol.strike(), Strike::parse("25.000").unwrap());
    assert!(!symbol.is_adjusted_root());
    assert_eq!(symbol.to_string(), text);
}

#[test]
fn m0_04_formats_from_terms() {
    let symbol = OccSymbol::new(
        Symbol::parse("UVXY").unwrap(),
        expiry(2027, 1, 15),
        Right::Call,
        Strike::parse("30").unwrap(),
    )
    .unwrap();
    assert_eq!(symbol.to_string(), "UVXY270115C00030000");
}

// Check 2

#[test]
fn m0_04_parses_a_put_with_a_fractional_strike() {
    let symbol = OccSymbol::parse("SPY270115P00412500").unwrap();
    assert_eq!(symbol.root().as_str(), "SPY");
    assert_eq!(symbol.expiry(), expiry(2027, 1, 15));
    assert_eq!(symbol.right(), Right::Put);
    assert_eq!(symbol.strike(), Strike::parse("412.500").unwrap());
    assert_eq!(symbol.to_string(), "SPY270115P00412500");
}

// Check 3

#[test]
fn m0_04_reads_from_the_right_so_a_root_ending_in_a_digit_survives() {
    let symbol = OccSymbol::parse("UVXY1261218C00025000").unwrap();
    assert_eq!(symbol.root().as_str(), "UVXY1");
    assert_eq!(symbol.expiry(), expiry(2026, 12, 18));
    assert!(symbol.is_adjusted_root());
    assert_eq!(symbol.to_string(), "UVXY1261218C00025000");
}

// Check 4

#[test]
fn m0_04_names_the_field_that_is_wrong() {
    let cases = [
        ("UVXY261218X00025000", OccError::BadRight),
        ("UVXY261318C00025000", OccError::BadDate),
        ("UVXY261218C0002500", OccError::BadLength),
        ("UVXY261218C00000000", OccError::ZeroStrike),
    ];
    for (text, expected) in cases {
        assert_eq!(OccSymbol::parse(text), Err(expected), "{text}");
    }
}

#[test]
fn m0_04_rejects_other_malformed_text() {
    let cases = [
        ("", OccError::BadLength),
        ("261218C00025000", OccError::BadLength), // no root
        ("TOOLONG261218C00025000", OccError::BadLength), // root over six characters
        ("UVXY261218C000250000", OccError::BadLength), // one digit too many
        ("UVXY260230C00025000", OccError::BadDate), // 30 February
        ("UVXY26121AC00025000", OccError::BadDate),
        ("UVXY261218c00025000", OccError::BadRight),
        ("uvxy261218C00025000", OccError::BadRoot),
        ("1VXY261218C00025000", OccError::BadRoot),
        ("UVXÝ261218C00025000", OccError::BadLength), // not ASCII
    ];
    for (text, expected) in cases {
        assert_eq!(OccSymbol::parse(text), Err(expected), "{text}");
    }
}

#[test]
fn m0_04_years_outside_2000_to_2099_cannot_be_written() {
    let build = |year| {
        OccSymbol::new(
            Symbol::parse("UVXY").unwrap(),
            expiry(year, 6, 15),
            Right::Put,
            Strike::parse("25").unwrap(),
        )
    };
    assert_eq!(build(1999), Err(OccError::YearOutOfRange));
    assert_eq!(build(2100), Err(OccError::YearOutOfRange));
    assert!(build(2000).is_ok());
    assert!(build(2099).is_ok());
}

#[test]
fn m0_04_extremes_round_trip() {
    for text in [
        "A000101C00000001",      // shortest root, first date, smallest strike
        "ABCDEF991231P99999999", // longest root, last date, largest strike
        "BRK.B280229C00500000",  // class share, leap day
    ] {
        assert_eq!(OccSymbol::parse(text).unwrap().to_string(), text);
    }
}

#[test]
fn m0_04_serde_goes_through_the_parser() {
    let symbol: OccSymbol = serde_json::from_str(r#""UVXY261218C00025000""#).unwrap();
    assert_eq!(
        serde_json::to_string(&symbol).unwrap(),
        r#""UVXY261218C00025000""#
    );
    assert!(serde_json::from_str::<OccSymbol>(r#""UVXY261218X00025000""#).is_err());
}

// Check 5

/// Any terms an OCC symbol can express: roots of one to six characters,
/// dates from 2000 to 2099, both rights, strikes on a 0.001 grid below 100,000.
fn any_terms() -> impl Strategy<Value = OccSymbol> {
    let root = "[A-Z][A-Z0-9.]{0,5}";
    let date = (2000..=2099i32, 1..=12u32, 1..=31u32)
        .prop_filter_map("not a calendar date", |(y, m, d)| {
            Expiry::from_ymd(y, m, d).ok()
        });
    let right = prop_oneof![Just(Right::Call), Just(Right::Put)];
    let strike = (1..100_000_000i64).prop_map(|n| Strike::new(Decimal::new(n, 3)).unwrap());

    (root, date, right, strike).prop_map(|(root, expiry, right, strike)| {
        OccSymbol::new(Symbol::parse(&root).unwrap(), expiry, right, strike).unwrap()
    })
}

#[test]
fn m0_04_property_parse_inverts_format() {
    // `deterministic` fixes the seed, so the same 256 cases run every time.
    let mut runner = TestRunner::deterministic();
    runner
        .run(&any_terms(), |symbol| {
            let text = symbol.to_string();
            prop_assert!(text.len() >= 16 && text.len() <= 21, "{text}");
            prop_assert_eq!(OccSymbol::parse(&text), Ok(symbol));
            Ok(())
        })
        .unwrap();
}
