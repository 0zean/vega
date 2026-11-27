//! Plan unit M0-03: domain primitives. Check numbers refer to docs/PLAN.md.

use vega_domain::{
    Decimal, DomainError, Expiry, Money, Multiplier, NaiveDate, Price, Quantity, Stat, Strike,
    Symbol,
};

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

// Check 1

#[test]
fn m0_03_symbol_accepts_tickers_class_shares_and_adjusted_roots() {
    for text in ["UVXY", "BRK.B", "UVXY1", "F"] {
        assert_eq!(Symbol::parse(text).unwrap().as_str(), text);
    }
}

#[test]
fn m0_03_symbol_is_normalised_to_upper_case() {
    assert_eq!(
        Symbol::parse("uvxy").unwrap(),
        Symbol::parse("UVXY").unwrap()
    );
    assert_eq!(Symbol::parse("brk.b").unwrap().as_str(), "BRK.B");
}

#[test]
fn m0_03_symbol_rejects_malformed_text() {
    for text in [
        "", "TOOLONG7", "UV XY", "1ABC", " UVXY", "UVXY ", ".A", "UV-XY",
    ] {
        assert_eq!(
            Symbol::parse(text),
            Err(DomainError::InvalidSymbol(text.to_string())),
            "{text:?} should be rejected"
        );
    }
}

#[test]
fn m0_03_symbol_cannot_be_deserialised_around_its_invariant() {
    assert!(serde_json::from_str::<Symbol>(r#""UV XY""#).is_err());
    let symbol: Symbol = serde_json::from_str(r#""uvxy""#).unwrap();
    assert_eq!(symbol.as_str(), "UVXY");
}

// Check 2

#[test]
fn m0_03_quantity_zero_is_rejected() {
    assert_eq!(Quantity::new(0), Err(DomainError::ZeroQuantity));
    assert!(serde_json::from_str::<Quantity>("0").is_err());
}

#[test]
fn m0_03_quantity_sign_is_the_side() {
    let short = Quantity::new(-2).unwrap();
    assert!(short.is_short());
    assert!(!short.is_long());
    assert_eq!(short.abs(), 2);
    assert_eq!(short.get(), -2);

    let long = Quantity::new(3).unwrap();
    assert!(long.is_long());
    assert!(!long.is_short());
    assert_eq!(long.abs(), 3);
}

#[test]
fn m0_03_quantity_handles_the_extreme_negative_value() {
    assert_eq!(Quantity::new(i32::MIN).unwrap().abs(), 2_147_483_648);
}

// Check 3

#[test]
fn m0_03_strike_ignores_trailing_zeros() {
    assert_eq!(
        Strike::parse("25").unwrap(),
        Strike::parse("25.000").unwrap()
    );
    assert_eq!(Strike::parse("25.000").unwrap().to_string(), "25");
    assert_eq!(Strike::parse("412.5").unwrap().as_f64(), 412.5);
}

#[test]
fn m0_03_strike_rejects_non_positive_too_fine_and_out_of_range() {
    for text in ["0", "-1", "25.0001", "100000", "abc", ""] {
        assert_eq!(
            Strike::parse(text),
            Err(DomainError::InvalidStrike(text.to_string())),
            "{text:?} should be rejected"
        );
    }
    assert!(Strike::parse("0.001").is_ok());
    assert!(Strike::parse("99999.999").is_ok());
}

// Check 4

#[test]
fn m0_03_money_adds_decimals_exactly() {
    let sum = Money::parse("0.10").unwrap() + Money::parse("0.20").unwrap();
    assert_eq!(sum, Money::parse("0.30").unwrap());
    // The float sum this type exists to avoid:
    assert_ne!(0.10_f64 + 0.20_f64, 0.30_f64);
}

#[test]
fn m0_03_money_of_position_is_price_times_multiplier_times_quantity() {
    let price = Price::parse("1.15").unwrap();
    let long = Money::of_position(
        price,
        Multiplier::STANDARD_OPTION,
        Quantity::new(2).unwrap(),
    );
    assert_eq!(long, Money::parse("230.00").unwrap());

    let short = Money::of_position(
        price,
        Multiplier::STANDARD_OPTION,
        Quantity::new(-2).unwrap(),
    );
    assert_eq!(short, -long);
    assert_eq!(long + short, Money::ZERO);
}

#[test]
fn m0_03_money_sums_and_subtracts() {
    let parts = ["100.25", "-40.10", "0.05"].map(|t| Money::parse(t).unwrap());
    let total: Money = parts.into_iter().sum();
    assert_eq!(total, Money::parse("60.20").unwrap());
    assert_eq!(total - Money::parse("60.20").unwrap(), Money::ZERO);
}

#[test]
fn m0_03_price_and_multiplier_reject_invalid_values() {
    assert!(Price::parse("-0.01").is_err());
    assert_eq!(Price::parse("0").unwrap(), Price::ZERO);
    assert_eq!(Multiplier::new(0), Err(DomainError::ZeroMultiplier));
    assert_eq!(Multiplier::STANDARD_OPTION.get(), 100);
    assert_eq!(Multiplier::SHARES.get(), 1);
}

// Check 5

#[test]
fn m0_03_expiry_counts_calendar_days() {
    let as_of = date(2026, 11, 27);
    assert_eq!(Expiry::from_ymd(2026, 12, 18).unwrap().days_from(as_of), 21);
    assert_eq!(Expiry::from_ymd(2027, 1, 15).unwrap().days_from(as_of), 49);
    assert_eq!(Expiry::from_ymd(2026, 11, 27).unwrap().days_from(as_of), 0);
    assert_eq!(Expiry::from_ymd(2026, 11, 20).unwrap().days_from(as_of), -7);
}

#[test]
fn m0_03_expiry_year_fraction_is_days_over_365_exactly() {
    let as_of = date(2026, 11, 27);
    let dec = Expiry::from_ymd(2026, 12, 18).unwrap();
    let jan = Expiry::from_ymd(2027, 1, 15).unwrap();
    assert_eq!(
        dec.year_fraction(as_of).to_bits(),
        (21.0_f64 / 365.0).to_bits()
    );
    assert_eq!(
        jan.year_fraction(as_of).to_bits(),
        (49.0_f64 / 365.0).to_bits()
    );
}

#[test]
fn m0_03_expiry_rejects_impossible_dates() {
    assert_eq!(
        Expiry::from_ymd(2026, 13, 18),
        Err(DomainError::InvalidDate {
            year: 2026,
            month: 13,
            day: 18
        })
    );
    assert!(Expiry::from_ymd(2027, 2, 29).is_err());
    assert!(Expiry::from_ymd(2028, 2, 29).is_ok());
}

// Check 6

#[test]
fn m0_03_stat_unavailable_serialises_with_its_reason() {
    let stat: Stat<f64> = Stat::unavailable("no_atm_quote");
    let json = serde_json::to_value(&stat).unwrap();
    assert_eq!(json, serde_json::json!({ "unavailable": "no_atm_quote" }));
    assert_eq!(stat.reason().unwrap().code(), "no_atm_quote");
    assert!(!stat.is_available());
}

#[test]
fn m0_03_stat_never_serialises_as_a_bare_number() {
    let missing: Stat<f64> = Stat::unavailable("no_atm_quote");
    let present: Stat<f64> = Stat::Value(0.7437);
    for stat in [missing, present] {
        let json = serde_json::to_value(&stat).unwrap();
        assert!(json.is_object(), "got {json}");
        assert!(!json.is_number() && !json.is_null());
    }
    assert_eq!(
        serde_json::to_value(Stat::Value(0.7437)).unwrap(),
        serde_json::json!({ "value": 0.7437 })
    );
}

#[test]
fn m0_03_stat_round_trips_and_maps() {
    for stat in [
        Stat::Value(Decimal::from(150)),
        Stat::unavailable("unbounded"),
    ] {
        let json = serde_json::to_string(&stat).unwrap();
        assert_eq!(serde_json::from_str::<Stat<Decimal>>(&json).unwrap(), stat);
    }
    assert_eq!(Stat::Value(2).map(|n| n * 10), Stat::Value(20));
    assert_eq!(
        Stat::<i32>::unavailable("x").map(|n| n * 10),
        Stat::unavailable("x")
    );
}

#[test]
fn m0_03_expiry_displays_as_iso_date() {
    assert_eq!(
        Expiry::from_ymd(2026, 12, 18).unwrap().to_string(),
        "2026-12-18"
    );
}
