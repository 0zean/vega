//! Plan unit M10-05, the engine's pieces: the fit on dated series behind
//! check 1, and the table the policy simulation of check 4 reads. The
//! checks themselves are `apps/desktop/src-tauri/tests/
//! m10_05_hedge_controls.rs`.

use std::str::FromStr;

use vega_analytics::adjusted_delta::{FitError, fit, fit_dated};
use vega_analytics::policy::{Hedged, Tabulated};
use vega_domain::NaiveDate;

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

// Check 1

#[test]
fn m10_05_the_dated_fit_uses_only_days_in_both_series() {
    let closes = [
        (day("2026-11-23"), 20.0),
        (day("2026-11-24"), 21.0),
        (day("2026-11-25"), 19.5),
        (day("2026-11-27"), 22.0),
        (day("2026-11-30"), 23.0),
    ];
    let vols = [
        // No bar that day.
        (day("2026-11-20"), Some(1.30)),
        (day("2026-11-23"), Some(1.10)),
        // A chain with no IV30.
        (day("2026-11-24"), None),
        (day("2026-11-25"), Some(1.14)),
        // A holiday chain: no bar.
        (day("2026-11-26"), Some(1.50)),
        (day("2026-11-27"), Some(1.02)),
        (day("2026-11-30"), Some(0.97)),
    ];
    let got = fit_dated(&closes, &vols).unwrap();
    let want = fit(&[20.0, 19.5, 22.0, 23.0], &[1.10, 1.14, 1.02, 0.97]).unwrap();
    assert_eq!(got, want);
    assert_eq!(got.changes, 3);
    assert!(got.beta < 0.0);
}

#[test]
fn m10_05_the_dated_fit_refuses_what_the_fit_refuses() {
    let closes = [(day("2026-11-23"), 20.0), (day("2026-11-24"), 21.0)];
    // Nothing in common: no change to fit on.
    let apart = [(day("2026-11-25"), Some(1.0))];
    assert_eq!(fit_dated(&closes, &apart), Err(FitError::NoMoves));
    assert_eq!(fit_dated(&closes, &[]), Err(FitError::NoMoves));
    let bad = [
        (day("2026-11-23"), Some(1.0)),
        (day("2026-11-24"), Some(-0.2)),
    ];
    assert_eq!(fit_dated(&closes, &bad), Err(FitError::BadValue));
}

// Check 4

#[test]
fn m10_05_a_table_reads_between_its_prices_and_holds_beyond_them() {
    // Linear in spot at each step, so reading between points is exact.
    let table = Tabulated::build(3, (10.0, 30.0), 5, |step, s| {
        let k = step as f64;
        Some((k * 100.0 + 2.0 * s, k - 0.1 * s))
    })
    .unwrap();
    for step in 0..=3 {
        let k = step as f64;
        for s in [10.0, 12.5, 17.3, 20.0, 29.99, 30.0] {
            assert!((table.value(step, s) - (k * 100.0 + 2.0 * s)).abs() <= 1e-9);
            assert!((table.delta(step, s) - (k - 0.1 * s)).abs() <= 1e-9);
        }
        // Past either end it holds the end's figure.
        assert_eq!(table.value(step, 5.0), table.value(step, 10.0));
        assert_eq!(table.value(step, 90.0), table.value(step, 30.0));
        assert_eq!(table.delta(step, 90.0), table.delta(step, 30.0));
    }
}

#[test]
fn m10_05_a_table_stops_when_its_source_does() {
    let mut asked = 0;
    let stopped = Tabulated::build(4, (10.0, 30.0), 5, |step, s| {
        asked += 1;
        (step < 2).then_some((s, 0.0))
    });
    assert_eq!(stopped, None);
    // Two whole steps, and the one refusal.
    assert_eq!(asked, 11);
}
