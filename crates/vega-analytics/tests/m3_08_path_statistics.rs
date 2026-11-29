//! Plan unit M3-08: POP, expected value, CVaR and touch from simulated
//! paths. Check numbers refer to docs/PLAN.md. Paths are GBM at each
//! fixture's stated market (L0); positions are valued through M3-07 grids.
//! Quadrature goldens are `m3_08` in `fixtures/goldens/anchors.json`.

use std::str::FromStr;

use vega_analytics::forward::CarryCurve;
use vega_analytics::path_stats::{
    Estimate, GridPosition, Outcomes, PathStatsError, touch_probability,
};
use vega_analytics::pricer::BlackScholes;
use vega_domain::{Decimal, Money, NaiveDate};
use vega_quant::paths::{Gbm, PathSpec, simulate};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::anchors;
use vega_testkit::strategies::{f1, f2, f4};

const PATHS: usize = 200_000;

fn date(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn money(dollars: f64) -> Money {
    Money::new(Decimal::try_from(dollars).unwrap())
}

/// `PATHS` GBM terminal prices after `days` calendar days.
fn terminal(spot: f64, drift: f64, vol: f64, days: u32, seed: u64) -> Vec<f64> {
    let spec = PathSpec {
        paths: PATHS,
        steps: 1,
        years: f64::from(days) / 365.0,
        seed,
        antithetic: false,
    };
    simulate(&Gbm { spot, drift, vol }, &spec, 8)
        .unwrap()
        .terminal()
        .collect()
}

/// TEST on 2026-11-18: spot 100, no rate, vol 0.20.
fn test_position(strategy: &vega_domain::Strategy, cost: f64) -> GridPosition {
    GridPosition::build(
        strategy,
        money(cost),
        date("2026-11-18"),
        100.0,
        &RateCurve::flat(0.0).unwrap(),
        &CarryCurve::flat(0.0),
        0.20,
        &BlackScholes,
    )
    .unwrap()
}

/// F4 on 2026-11-27: spot 23.41, rate 4%, vol 1.00, entered at the model
/// debit.
fn f4_position() -> GridPosition {
    GridPosition::build(
        &f4(),
        money(anchors().number("f4.net_debit")),
        date("2026-11-27"),
        23.41,
        &RateCurve::flat(0.04).unwrap(),
        &CarryCurve::flat(0.0),
        1.00,
        &BlackScholes,
    )
    .unwrap()
}

fn within(estimate: Estimate, truth: f64, what: &str) {
    let gap = estimate.errors_from(truth);
    eprintln!(
        "m3_08: {what} {:.6} ± {:.6} against {truth:.6} ({gap:+.2} SE)",
        estimate.value, estimate.error
    );
    assert!(gap.abs() <= 4.0, "{what}: {gap:+.2} SE");
}

fn f1_outcomes(credit: f64, seed: u64) -> Outcomes {
    let spots = terminal(100.0, 0.0, 0.20, 30, seed);
    let (outcomes, clamped) = test_position(&f1(), -credit * 100.0)
        .outcomes(spots.into_iter(), date("2026-12-18"), 0.20)
        .unwrap();
    assert_eq!(clamped, 0);
    outcomes
}

// Check 1

#[test]
fn m3_08_f1_pop_by_simulation_matches_l0() {
    let outcomes = f1_outcomes(1.50, 1);
    within(
        outcomes.probability_of_profit(),
        anchors().number("f1.pop_l0"),
        "F1 POP",
    );
}

// Check 2

#[test]
fn m3_08_f4_pop_at_front_expiry_matches_l0() {
    let spots = terminal(23.41, 0.04, 1.00, 21, 2);
    let (outcomes, clamped) = f4_position()
        .outcomes(spots.into_iter(), date("2026-12-18"), 1.00)
        .unwrap();
    eprintln!("m3_08: F4, {clamped} of {PATHS} paths outside the Jan grid");
    assert!(clamped < PATHS / 1_000);
    within(
        outcomes.probability_of_profit(),
        anchors().number("f4.pop_l0_at_front_expiry"),
        "F4 POP at front expiry",
    );
}

// Check 3

#[test]
fn m3_08_expected_value_matches_quadrature_and_is_zero_at_model_entry() {
    let a = anchors();
    let spots = terminal(100.0, 0.0, 0.20, 30, 3);
    let (f2_outcomes, _) = test_position(&f2(), 800.0)
        .outcomes(spots.into_iter(), date("2026-12-18"), 0.20)
        .unwrap();
    within(
        f2_outcomes.expected_value(),
        a.number("m3_08.f2_at_expiry.ev"),
        "F2 EV at expiry",
    );

    let spots = terminal(23.41, 0.04, 1.00, 21, 4);
    let (f4_outcomes, _) = f4_position()
        .outcomes(spots.into_iter(), date("2026-12-18"), 1.00)
        .unwrap();
    let golden = a.number("m3_08.f4_at_front_expiry.ev");
    // The quadrature agrees with the closed form: entered at the model
    // debit, the position grows at the rate to the front expiry.
    let closed = a.number("f4.net_debit") * ((0.04_f64 * 21.0 / 365.0).exp() - 1.0);
    assert!((golden - closed).abs() < 0.005, "{golden} vs {closed}");
    within(
        f4_outcomes.expected_value(),
        golden,
        "F4 EV at front expiry",
    );

    // F1 entered at its model credit under a driftless forward.
    let model_credit = a.number("f1.model_credit_per_share");
    within(
        f1_outcomes(model_credit, 5).expected_value(),
        0.0,
        "F1 EV at model entry",
    );
}

// Check 4

#[test]
fn m3_08_cvar_matches_the_quadrature_golden() {
    let a = anchors();
    let spots = terminal(100.0, 0.0, 0.20, 30, 6);
    let (f2_outcomes, _) = test_position(&f2(), 800.0)
        .outcomes(spots.into_iter(), date("2026-12-18"), 0.20)
        .unwrap();
    within(
        f2_outcomes.cvar(0.95).unwrap(),
        a.number("m3_08.f2_at_expiry.cvar_95"),
        "F2 CVaR 95%",
    );

    let spots = terminal(23.41, 0.04, 1.00, 21, 7);
    let (f4_outcomes, _) = f4_position()
        .outcomes(spots.into_iter(), date("2026-12-18"), 1.00)
        .unwrap();
    let cvar = f4_outcomes.cvar(0.95).unwrap();
    within(
        cvar,
        a.number("m3_08.f4_at_front_expiry.cvar_95"),
        "F4 CVaR 95%",
    );
    // CVaR is the mean beyond VaR, so never above it.
    assert!(cvar.value <= f4_outcomes.value_at_risk(0.95).unwrap());
}

// Check 5

#[test]
fn m3_08_touch_probability_with_daily_monitoring() {
    let spec = PathSpec {
        paths: PATHS,
        steps: 30,
        years: 30.0 / 365.0,
        seed: 8,
        antithetic: false,
    };
    let gbm = Gbm {
        spot: 100.0,
        drift: 0.0,
        vol: 0.20,
    };
    let paths = simulate(&gbm, &spec, 8).unwrap();
    let touch = touch_probability(&paths, 110.0, 0.20).unwrap();
    let gap = (touch.value - 0.091948).abs();
    eprintln!(
        "m3_08: touch {:.6} ± {:.6} against 0.091948",
        touch.value, touch.error
    );
    assert!(gap <= 4.0 * touch.error + 0.002);
    // Counting only the daily closes misses crossings in between.
    let closes_only =
        Estimate::share((0..paths.len()).map(|i| paths.path(i).iter().any(|&s| s >= 110.0)));
    assert!(closes_only.value < touch.value - 0.005);

    let above = Estimate::share(paths.terminal().map(|s| s > 110.0));
    within(above, 0.045427, "P(S_T > 110)");

    // A barrier below spot is touched from above: the mirror case.
    let down = touch_probability(&paths, 100.0 / 1.1, 0.20).unwrap();
    assert!(down.value > 0.05 && down.value < 0.15);
}

#[test]
fn m3_08_bad_inputs_are_refused() {
    assert_eq!(Outcomes::new(vec![1.0]), Err(PathStatsError::BadOutcomes));
    assert_eq!(
        Outcomes::new(vec![1.0, f64::NAN]),
        Err(PathStatsError::BadOutcomes)
    );
    let outcomes = Outcomes::new(vec![-3.0, -1.0, 2.0, 5.0]).unwrap();
    assert_eq!(outcomes.cvar(1.0), Err(PathStatsError::BadLevel));
    assert_eq!(outcomes.cvar(0.5).unwrap().value, -2.0);
    assert_eq!(outcomes.value_at_risk(0.5).unwrap(), -1.0);
    assert_eq!(outcomes.probability_of_profit().value, 0.5);
    let position = test_position(&f1(), -150.0);
    assert_eq!(
        position.pnl_at(100.0, date("2026-12-19"), 0.2),
        Err(PathStatsError::BadHorizon)
    );
    assert_eq!(
        position.pnl_at(100.0, date("2026-11-17"), 0.2),
        Err(PathStatsError::BadHorizon)
    );
    // Today at spot, the grid reproduces the fixture's P&L.
    let today = position.pnl_at(100.0, date("2026-11-18"), 0.2).unwrap();
    assert!(!today.clamped);
    assert!((today.pnl - anchors().number("f1.pnl_today_at_spot")).abs() < 0.01);
}
