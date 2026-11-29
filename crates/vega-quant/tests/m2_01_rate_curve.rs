//! Plan unit M2-01: the risk-free rate curve. Check numbers refer to
//! docs/PLAN.md.

use vega_quant::rates::{RateCurve, RateCurveError};

fn table() -> RateCurve {
    RateCurve::new([(30, 0.040), (90, 0.042)]).unwrap()
}

fn close(got: f64, want: f64, tolerance: f64) {
    assert!((got - want).abs() <= tolerance, "{got} vs {want}");
}

// Check 1

#[test]
fn m2_01_rate_is_linear_between_tenors_and_flat_beyond_the_ends() {
    let curve = table();
    close(curve.rate(30.0), 0.040, 1e-15);
    close(curve.rate(60.0), 0.041, 1e-15);
    close(curve.rate(10.0), 0.040, 1e-15);
    close(curve.rate(365.0), 0.042, 1e-15);
    close(curve.rate(90.0), 0.042, 1e-15);
    close(curve.rate(0.0), 0.040, 1e-15);
}

#[test]
fn m2_01_rate_runs_through_every_point_of_a_longer_table() {
    let points = [
        (7, 0.0410),
        (30, 0.0402),
        (91, 0.0395),
        (182, 0.0388),
        (365, 0.0371),
    ];
    let curve = RateCurve::new(points).unwrap();
    for (days, rate) in points {
        assert_eq!(curve.rate(f64::from(days)), rate, "at {days} days");
    }
    // Between two points the rate stays between them, and moves one way.
    let mut previous = curve.rate(91.0);
    for day in 92..=182 {
        let rate = curve.rate(f64::from(day));
        assert!((0.0388..=0.0395).contains(&rate), "at {day} days");
        assert!(rate <= previous, "at {day} days");
        previous = rate;
    }
    close(curve.rate(1.0), 0.0410, 0.0);
    close(curve.rate(3650.0), 0.0371, 0.0);
}

// Check 2

#[test]
fn m2_01_discount_factor_compounds_continuously_on_act_365() {
    let curve = table();
    close(curve.discount(60.0), 0.993282934988, 1e-12);
    close(
        curve.discount(60.0),
        (-0.041_f64 * 60.0 / 365.0).exp(),
        1e-15,
    );
    assert_eq!(curve.discount(0.0), 1.0);
    close(
        RateCurve::flat(0.05).unwrap().discount(365.0),
        (-0.05_f64).exp(),
        1e-15,
    );
}

// Check 3

#[test]
fn m2_01_empty_and_duplicate_tables_are_errors_and_unsorted_input_is_sorted() {
    assert_eq!(RateCurve::new([]), Err(RateCurveError::Empty));
    assert_eq!(
        RateCurve::new([(30, 0.040), (90, 0.042), (30, 0.041)]),
        Err(RateCurveError::DuplicateTenor { days: 30 })
    );
    assert_eq!(
        RateCurve::new([(30, f64::NAN)]),
        Err(RateCurveError::NonFiniteRate { days: 30 })
    );

    let unsorted = RateCurve::new([(90, 0.042), (30, 0.040)]).unwrap();
    assert_eq!(unsorted, table());
    assert_eq!(unsorted.points(), [(30, 0.040), (90, 0.042)]);
    close(unsorted.rate(60.0), 0.041, 1e-15);
}
