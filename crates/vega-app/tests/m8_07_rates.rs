//! Plan unit M8-07: yields into rates. Check numbers refer to docs/PLAN.md.
//! The FRED adapter's checks are `crates/vega-fred/tests/m8_07_fred.rs` and
//! the shell's `apps/desktop/src-tauri/tests/m8_07_fred_rates.rs`.

use std::str::FromStr;

use vega_app::rates::{FredKey, TreasuryYield, continuous_rate, table};
use vega_domain::NaiveDate;

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

// Check 2

#[test]
fn m8_07_a_four_percent_yield_is_twice_the_log_of_one_point_oh_two() {
    assert!((continuous_rate(4.0) - 0.039_605_254_6).abs() < 1e-9);
    assert!((continuous_rate(4.0) - 2.0 * 1.02_f64.ln()).abs() < 1e-15);
    assert_eq!(continuous_rate(0.0), 0.0);
}

#[test]
fn m8_07_each_yield_lands_at_its_own_tenor_and_the_table_takes_the_latest_date() {
    let yields = [
        TreasuryYield {
            tenor_days: 365,
            date: day("2026-12-04"),
            percent: 3.5,
        },
        TreasuryYield {
            tenor_days: 30,
            date: day("2026-12-03"),
            percent: 4.0,
        },
    ];
    let fetched = table(&yields).unwrap();
    assert_eq!(fetched.as_of, day("2026-12-04"));
    assert_eq!(fetched.rates.len(), 2);
    assert_eq!(fetched.rates[0].0, 30);
    assert!((fetched.rates[0].1 - 0.039_605_254_6).abs() < 1e-9);
    assert_eq!(fetched.rates[1].0, 365);
    assert!((fetched.rates[1].1 - 2.0 * 1.0175_f64.ln()).abs() < 1e-15);
}

// Check 5: what cannot make a table makes none.

#[test]
fn m8_07_no_yields_a_repeated_tenor_or_a_yield_that_is_no_number_make_no_table() {
    assert!(table(&[]).is_err());
    let one = TreasuryYield {
        tenor_days: 30,
        date: day("2026-12-04"),
        percent: 4.0,
    };
    assert!(table(&[one, one]).unwrap_err().contains("30 days"));
    let wild = TreasuryYield {
        percent: f64::NAN,
        ..one
    };
    assert!(table(&[wild]).is_err());
}

// Check 7

#[test]
fn m8_07_the_key_prints_as_stars() {
    let key = FredKey::new("0123456789abcdef0123456789abcdef");
    assert_eq!(format!("{key:?} {key}"), "*** ***");
}
